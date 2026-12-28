//! Everything the user interfaces share: what to show, what is in the menu, and what a click does.

use std::path::PathBuf;

use chrono::NaiveDateTime;

use crate::app::{App, Plaque, Status};
use crate::icon::{self, Pixels, Rgb};
use crate::l10n::{LANGUAGES, Strings};
use crate::schedule::Mode;
use crate::settings::Settings;
use crate::system;

pub const RELEASES: &str = "https://github.com/skrasilnikoff/itscuptime/releases/latest";
/// Without the last zero, as in the names of the releases: "1.0".
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION_MAJOR"), ".", env!("CARGO_PKG_VERSION_MINOR"));

const ORANGE: Rgb = [255, 149, 0];
const GREEN: Rgb = [52, 199, 89];
const BLUE: Rgb = [0, 103, 192];
const GRAY: Rgb = [118, 118, 118];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Mode(Mode),
    StartHour(i32),
    EndHour(i32),
    ToggleLunch,
    LunchStart(i32),
    LunchEnd(i32),
    ShowBreak,
    TogglePause,
    ToggleSound,
    ToggleWeekends,
    /// None follows the system language.
    Language(Option<&'static str>),
    ToggleLogin,
    /// Opens `RELEASES` in the browser: the app itself never goes online.
    Releases,
    Close,
    Snooze,
    Quit,
}

pub enum Entry {
    Separator,
    /// A line that cannot be clicked.
    Note(String),
    Item { title: String, action: Action, enabled: bool },
    Check { title: String, action: Action, enabled: bool, checked: bool },
    Sub { title: String, entries: Vec<Entry> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrayIcon {
    Cup(Rgb),
    Minutes(u32, Rgb),
}

impl TrayIcon {
    pub fn draw(self) -> Pixels {
        match self {
            TrayIcon::Cup(color) => icon::cup_badge(color),
            TrayIcon::Minutes(n, color) => icon::minutes(n, color),
        }
    }
}

pub struct PanelText {
    pub heading: String,
    pub subtitle: String,
    pub close: String,
    /// "Back to work" cannot be postponed.
    pub snooze: Option<String>,
}

pub struct Core {
    pub app: App,
    strings: Strings,
    file: Option<PathBuf>,
    saved: Settings,
}

fn load_strings(code: Option<&str>) -> Strings {
    match code {
        Some(code) => Strings::load(code),
        None => Strings::load(&sys_locale::get_locale().unwrap_or_default()),
    }
}

fn clock(minutes: i32) -> String {
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

impl Core {
    pub fn new(file: Option<PathBuf>, now: NaiveDateTime) -> Self {
        let saved = file.as_deref().map(Settings::load).unwrap_or_default();
        Core { strings: load_strings(saved.language.as_deref()), app: App::new(saved.clone(), now), file, saved }
    }

    /// Call at least once a second and after every action. Plays the sound when it is time.
    pub fn tick(&mut self, now: NaiveDateTime) {
        if self.app.tick(now) {
            system::play_chime();
        }
        if self.saved != self.app.s {
            self.saved = self.app.s.clone();
            if let Some(Err(e)) = self.file.as_ref().map(|f| self.saved.save(f)) {
                eprintln!("itscuptime: cannot save the settings: {e}");
            }
        }
    }

    /// `Releases` and `Quit` are up to the user interface.
    pub fn act(&mut self, action: Action, now: NaiveDateTime) {
        let app = &mut self.app;
        let c = &mut app.s.cfg;
        match action {
            Action::Mode(m) => c.mode = m,
            Action::StartHour(h) => c.start_hour = h,
            Action::EndHour(h) => c.end_hour = h,
            Action::ToggleLunch => c.lunch_enabled = !c.lunch_enabled,
            Action::LunchStart(t) => c.lunch_start = t,
            Action::LunchEnd(t) => c.lunch_end = t,
            Action::ToggleWeekends => c.work_weekends = !c.work_weekends,
            Action::ShowBreak => app.preview(now),
            Action::TogglePause => app.toggle_pause(now),
            Action::ToggleSound => app.s.sound = !app.s.sound,
            Action::Language(code) => {
                app.s.language = code.map(str::to_string);
                self.strings = load_strings(code);
            }
            Action::ToggleLogin => {
                if let Err(e) = system::set_login(!system::login_enabled()) {
                    eprintln!("itscuptime: launch at login: {e}");
                }
            }
            Action::Close => app.close(now),
            Action::Snooze => app.snooze(now),
            Action::Releases | Action::Quit => {}
        }
        self.tick(now);
    }

    pub fn panel_text(&self) -> Option<PanelText> {
        let (heading, subtitle) = match self.app.plaque {
            Plaque::Hidden => return None,
            Plaque::Break => ("It's cup time!", "Get up, stretch, look out the window"),
            Plaque::Lunch => ("Lunch time!", "Enjoy your meal, work can wait"),
            Plaque::Work => ("Back to work 💪", "Break is over · closes by itself"),
        };
        let tr = |key| self.strings.tr(key, &[]);
        Some(PanelText {
            // no emoji: not every system draws it in color, and there is a picture anyway
            heading: tr(heading).trim_end_matches('💪').trim_end().to_string(),
            subtitle: tr(subtitle),
            close: tr("Close"),
            snooze: (self.app.plaque != Plaque::Work).then(|| tr("5 more minutes")),
        })
    }

    pub fn picture(&self, size: u32) -> Pixels {
        match self.app.plaque {
            Plaque::Lunch => icon::fork_and_knife(size, ORANGE),
            Plaque::Work => icon::check(size, GREEN),
            Plaque::Break | Plaque::Hidden => icon::cup(size, ORANGE),
        }
    }

    pub fn tray_icon(&self, now: NaiveDateTime) -> TrayIcon {
        // two digits fit; with more to wait, a cup is enough
        let minutes = |secs: i64, color| match (secs + 59) / 60 {
            n @ 0..=99 => TrayIcon::Minutes(n as u32, color),
            _ => TrayIcon::Cup(color),
        };
        match self.app.status(now) {
            Status::Paused | Status::DayOff => TrayIcon::Cup(GRAY),
            Status::Idle => TrayIcon::Cup(BLUE),
            Status::Next(secs) => minutes(secs, BLUE),
            Status::Rest(secs) => minutes(secs, ORANGE),
        }
    }

    /// One line about what is going on. Without `seconds`, countdowns are rounded up to minutes.
    pub fn headline(&self, now: NaiveDateTime, seconds: bool) -> String {
        self.app.headline(now, &self.strings, seconds)
    }

    pub fn menu(&self, now: NaiveDateTime, seconds: bool) -> Vec<Entry> {
        let (s, c) = (&self.app.s, &self.app.s.cfg);
        let tr = |key| self.strings.tr(key, &[]);
        let check = |title, action, checked| Entry::Check { title, action, enabled: true, checked };
        let time = |t: i32, action, checked, enabled| Entry::Check { title: clock(t), action, enabled, checked };
        let sub = |title, entries| Entry::Sub { title, entries };

        let mut menu = vec![Entry::Note(self.headline(now, seconds)), Entry::Separator];
        menu.extend(Mode::ALL.map(|m| {
            let (at, len) = (m.break_minute().to_string(), (60 - m.break_minute()).to_string());
            let title = self.strings.tr("Mode %@  (break at :%d, %d min)", &[m.title(), &at, &len]);
            check(title, Action::Mode(m), m == c.mode)
        }));
        let hours = format!("{}–{}", clock(c.start_hour * 60), clock(c.end_hour * 60));
        let starts = (5..=12).map(|h| time(h * 60, Action::StartHour(h), h == c.start_hour, h < c.end_hour));
        let ends = (13..=23).map(|h| time(h * 60, Action::EndHour(h), h == c.end_hour, h > c.start_hour));
        menu.push(sub(
            self.strings.tr("Work hours: %@", &[&hours]),
            vec![sub(tr("Start"), starts.collect()), sub(tr("End"), ends.collect())],
        ));
        let lunch = format!("{}–{}", clock(c.lunch_start), clock(c.lunch_end));
        let half_hours = |from: i32, to: i32| (from..=to).step_by(30);
        let starts = half_hours(11 * 60, 16 * 60)
            .map(|t| time(t, Action::LunchStart(t), t == c.lunch_start, t < c.lunch_end));
        let ends = half_hours(11 * 60 + 30, 17 * 60)
            .map(|t| time(t, Action::LunchEnd(t), t == c.lunch_end, t > c.lunch_start));
        menu.push(sub(
            if c.lunch_enabled { self.strings.tr("Lunch: %@", &[&lunch]) } else { tr("Lunch: off") },
            vec![
                check(tr("Take lunch into account"), Action::ToggleLunch, c.lunch_enabled),
                Entry::Separator,
                sub(tr("Start"), starts.collect()),
                sub(tr("End"), ends.collect()),
            ],
        ));
        let languages = LANGUAGES.iter().map(|&(code, name, _)| {
            check(name.to_string(), Action::Language(Some(code)), s.language.as_deref() == Some(code))
        });
        let mut language =
            vec![check(tr("System default"), Action::Language(None), s.language.is_none()), Entry::Separator];
        language.extend(languages);
        menu.extend([
            Entry::Separator,
            Entry::Item { title: tr("Show break now"), action: Action::ShowBreak, enabled: !c.is_day_off(now.date()) },
            check(tr("Pause for today"), Action::TogglePause, self.app.paused(now)),
            check(tr("Sound"), Action::ToggleSound, s.sound),
            check(tr("Work on weekends"), Action::ToggleWeekends, c.work_weekends),
            sub(tr("Language"), language),
            check(tr("Launch at login"), Action::ToggleLogin, system::login_enabled()),
            Entry::Separator,
            Entry::Item {
                title: self.strings.tr("Version %@ · check for updates", &[VERSION]),
                action: Action::Releases,
                enabled: true,
            },
            Entry::Item { title: tr("Quit"), action: Action::Quit, enabled: true },
        ]);
        menu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(entries: &[Entry], out: &mut Vec<Action>) {
        for e in entries {
            match e {
                Entry::Check { action, checked: true, .. } => out.push(*action),
                Entry::Sub { entries, .. } => checked(entries, out),
                _ => {}
            }
        }
    }

    #[test]
    fn menu_follows_actions() {
        let now = "2026-12-17T10:10:00".parse().unwrap();
        let mut core = Core::new(None, now);
        for a in [
            Action::Mode(Mode::M4020), Action::StartHour(8), Action::EndHour(17), Action::ToggleLunch,
            Action::LunchStart(750), Action::LunchEnd(810), Action::ToggleSound, Action::ToggleWeekends,
            Action::Language(Some("ja")),
        ] {
            core.act(a, now);
        }
        let mut on = vec![];
        checked(&core.menu(now, true), &mut on);
        assert_eq!(on, [
            Action::Mode(Mode::M4020), Action::StartHour(8), Action::EndHour(17), Action::ToggleLunch,
            Action::LunchStart(750), Action::LunchEnd(810), Action::ToggleWeekends, Action::Language(Some("ja")),
        ]);
        assert!(matches!(&core.menu(now, true)[0], Entry::Note(t) if t == "休憩まで 30:00"));
        assert_eq!(core.tray_icon(now), TrayIcon::Minutes(30, BLUE));

        core.act(Action::ShowBreak, now);
        assert_eq!(core.tray_icon(now), TrayIcon::Minutes(20, ORANGE));
        assert!(core.panel_text().is_some_and(|t| t.snooze.is_some()));
        core.act(Action::Close, now);
        assert!(core.panel_text().is_none());
        core.act(Action::TogglePause, now);
        assert_eq!(core.tray_icon(now), TrayIcon::Cup(GRAY));
    }
}
