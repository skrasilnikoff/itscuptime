//! Linux user interface: a tray icon (StatusNotifierItem) and desktop notifications with buttons.
//! The desktop decides how both look, so they work on X11 and Wayland alike.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::NaiveDateTime;
use futures_util::StreamExt;
use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, Submenu};
use zbus::{Connection, Proxy, Variant};
use zruntime::block_on;

use crate::app::Plaque;
use crate::core::{Action, Core, Entry, RELEASES};
use crate::icon::Pixels;
use crate::{now, until_next_second};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

enum Event {
    Act(Action),
    /// A button of the notification with this number.
    Button(u32, String),
    /// The user has dismissed the notification with this number.
    Dismissed(u32),
}

struct Tray {
    core: Arc<Mutex<Core>>,
    events: Sender<Event>,
}

fn lock(core: &Mutex<Core>) -> MutexGuard<'_, Core> {
    core.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tray {
    fn items(&self, entries: Vec<Entry>) -> Vec<MenuItem<Self>> {
        let send = |action| {
            let events = self.events.clone();
            Box::new(move |_: &mut Self, _: Option<String>| {
                let _ = events.send(Event::Act(action));
            })
        };
        let item = |entry| match entry {
            Entry::Separator => MenuItem::Separator,
            Entry::Note(label) => StandardItem { label, enabled: false, ..Default::default() }.into(),
            Entry::Item { title: label, action, enabled } => {
                StandardItem { label, enabled, activate: send(action), ..Default::default() }.into()
            }
            Entry::Check { title: label, action, enabled, checked } => {
                CheckmarkItem { label, enabled, checked, activate: send(action), ..Default::default() }.into()
            }
            Entry::Sub { title: label, entries } => {
                Submenu { label, submenu: self.items(entries), ..Default::default() }.into()
            }
        };
        entries.into_iter().map(item).collect()
    }
}

impl ksni::Tray for Tray {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "itscuptime".into()
    }

    fn title(&self) -> String {
        "It's Cup Time".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let image = lock(&self.core).tray_icon(now()).draw();
        let data = image.rgba.iter().flat_map(|&[r, g, b, a]| [a, r, g, b]).collect();
        vec![ksni::Icon { width: image.size as i32, height: image.size as i32, data }]
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let description = lock(&self.core).headline(now(), false);
        ksni::ToolTip { title: "It's Cup Time".into(), description, ..Default::default() }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let entries = lock(&self.core).menu(now(), false);
        self.items(entries)
    }
}

/// What a notification says.
struct Note {
    heading: String,
    body: String,
    /// Keys and labels of the buttons in turn.
    actions: Vec<String>,
    picture: Pixels,
    work: bool,
}

/// None when there is nothing to show.
fn note(core: &Core, now: NaiveDateTime) -> Option<Note> {
    let text = core.panel_text()?;
    let mut body = text.subtitle;
    if let Some(end) = core.app.rest_end(now) {
        body += &format!("\n{}–{}", now.format("%H:%M"), end.format("%H:%M"));
    }
    let mut actions = vec![];
    if let Some(snooze) = text.snooze {
        actions.extend(["snooze".into(), snooze]);
    }
    actions.extend(["close".into(), text.close]);
    let work = core.app.plaque == Plaque::Work;
    Some(Note { heading: text.heading, body, actions, picture: core.picture(64), work })
}

/// The notification on screen, if any.
///
/// `block_on` also runs the tray's tasks on this thread, and they lock `Core`: never call these
/// functions while it is locked.
struct Notifier {
    proxy: Proxy<'static>,
    id: u32,
}

impl Notifier {
    fn show(&mut self, note: Option<Note>) -> zbus::Result<()> {
        let Some(Note { heading, body, actions, picture, work }) = note else { return self.hide() };
        let size = picture.size as i32;
        // width, height, bytes per row, has alpha, bits per channel, channels, data
        let picture = (size, size, size * 4, true, 8, 4, picture.rgba.concat());
        let hints = HashMap::from([
            ("image-data", Variant::from(picture)),
            // only critical notifications stay on screen until the user closes them
            ("urgency", Variant::from(if work { 1u8 } else { 2u8 })),
            ("suppress-sound", Variant::from(true)),
        ]);
        let timeout = if work { 15_000 } else { 0 };
        let args = ("It's Cup Time", self.id, "", heading, body, actions, hints, timeout);
        self.id = block_on(self.proxy.call("Notify", &args))?;
        Ok(())
    }

    fn hide(&mut self) -> zbus::Result<()> {
        match std::mem::take(&mut self.id) {
            0 => Ok(()),
            id => block_on(self.proxy.call("CloseNotification", &id)),
        }
    }
}

/// Passes on clicks in notifications.
async fn listen(proxy: &Proxy<'static>, events: Sender<Event>) -> zbus::Result<()> {
    let mut signals = proxy.receive_all_signals().await?;
    let task = async move {
        const DISMISSED: u32 = 2;
        while let Some(message) = signals.next().await {
            let body = message.body();
            let event = match message.header().member().map(|m| m.as_str()) {
                Some("ActionInvoked") => body.deserialize::<(u32, String)>().ok().map(|(id, key)| Event::Button(id, key)),
                Some("NotificationClosed") => match body.deserialize::<(u32, u32)>() {
                    Ok((id, DISMISSED)) => Some(Event::Dismissed(id)),
                    _ => None,
                },
                _ => None,
            };
            if event.is_some_and(|e| events.send(e).is_err()) {
                return;
            }
        }
    };
    zruntime::spawn(task).detach();
    Ok(())
}

pub fn run(core: Core) -> Result<(), Box<dyn std::error::Error>> {
    let core = Arc::new(Mutex::new(core));
    let (sender, events): (_, Receiver<Event>) = channel();
    let proxy = block_on(async {
        let proxy = Proxy::new(&Connection::session().await?, SERVICE, PATH, SERVICE).await?;
        listen(&proxy, sender.clone()).await?;
        zbus::Result::Ok(proxy)
    })?;
    let mut notifier = Notifier { proxy, id: 0 };
    // the desktop's tray may start later than the app
    let tray = Tray { core: core.clone(), events: sender }.assume_sni_available(true).spawn()?;

    let (mut shown, mut drawn) = (Plaque::Hidden, None);
    loop {
        let now = now();
        let (plaque, note, state) = {
            let mut core = lock(&core);
            core.tick(now);
            let plaque = core.app.plaque;
            let note = (plaque != shown).then(|| note(&core, now));
            (plaque, note, (core.tray_icon(now), core.headline(now, false)))
        };
        if let Some(note) = note {
            if let Err(e) = notifier.show(note) {
                eprintln!("itscuptime: cannot show a notification: {e}");
            }
            shown = plaque;
        }
        // the icon and the menu change once a minute or after a click
        if drawn.as_ref() != Some(&state) {
            tray.update(|_| {});
            drawn = Some(state);
        }

        let action = match events.recv_timeout(until_next_second(now)) {
            Ok(Event::Act(action)) => action,
            Ok(Event::Button(id, key)) if id == notifier.id => match key.as_str() {
                "snooze" => Action::Snooze,
                "close" => Action::Close,
                _ => continue,
            },
            Ok(Event::Dismissed(id)) if id == notifier.id => Action::Close,
            Ok(_) | Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if action == Action::Quit {
            break;
        }
        if action == Action::Releases {
            // the thread waits for the command, so that no zombie process is left
            std::thread::spawn(|| std::process::Command::new("xdg-open").arg(RELEASES).status());
            continue;
        }
        lock(&core).act(action, crate::now());
        drawn = None;
    }
    let _ = notifier.hide();
    tray.shutdown().wait();
    Ok(())
}
