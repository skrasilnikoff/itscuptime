//! What the app does and when, without any UI: the same behaviour as AppDelegate in Sources/main.swift.

use chrono::{NaiveDateTime, TimeDelta};

use crate::l10n::Strings;
use crate::schedule::{Config, Phase, lunch_end, lunch_start, mmss, phase};
use crate::settings::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plaque {
    Hidden,
    Break,
    Lunch,
    Work,
}

/// What the tray icon shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Paused,
    DayOff,
    /// Nothing to count down to today.
    Idle,
    /// Seconds until the next break or lunch.
    Next(i64),
    /// Seconds until the end of a break or lunch.
    Rest(i64),
}

pub struct App {
    pub s: Settings,
    pub plaque: Plaque,
    work_close_at: Option<NaiveDateTime>,
    /// Events whose sound has already played, so that it is not repeated after "5 more minutes".
    sounded_break: Option<NaiveDateTime>,
    last_tick: NaiveDateTime,
}

const WORK_AUTO_CLOSE: TimeDelta = TimeDelta::seconds(15);
const SNOOZE: TimeDelta = TimeDelta::minutes(5);

/// Whole seconds until `t`, rounded up.
fn left(t: NaiveDateTime, now: NaiveDateTime) -> i64 {
    ((t - now).num_milliseconds() + 999).div_euclid(1000).max(0)
}

impl App {
    /// Restores the state after a restart, so that it does not bring back a closed plaque.
    pub fn new(mut s: Settings, now: NaiveDateTime) -> Self {
        s.preview_end = s.preview_end.filter(|&t| t > now && t - now <= TimeDelta::hours(1));
        let (break_shown, work_shown) = (s.break_shown, s.work_shown);
        let mut app = App { s, plaque: Plaque::Hidden, work_close_at: None, sounded_break: None, last_tick: now };
        let key = app.current_key(now);
        let s = &mut app.s;
        s.closed = s.closed.filter(|_| s.closed == key);
        s.snooze_until = s.snooze_until.filter(|&t| s.snoozed == key && now < t);
        s.snoozed = s.snoozed.filter(|_| s.snooze_until.is_some());
        // the break ended while the app was not running and its plaque was open: say "Back to work"
        let ended = s.tracked.filter(|&t| break_shown && now >= t && now - t < TimeDelta::hours(12));
        s.tracked = key.or(ended);
        if work_shown {
            app.show_work(now);
        }
        app
    }

    fn cfg(&self) -> &Config {
        &self.s.cfg
    }

    pub fn paused(&self, now: NaiveDateTime) -> bool {
        self.s.paused_day == Some(now.date())
    }

    /// End of the scheduled break or lunch that is running now.
    fn scheduled_end(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        match phase(now, self.cfg()) {
            Phase::OnBreak { end } => Some(end),
            _ => lunch_end(now, self.cfg()),
        }
    }

    fn current_key(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        self.scheduled_end(now).or(self.s.preview_end.filter(|&t| now < t))
    }

    fn show_work(&mut self, now: NaiveDateTime) {
        self.plaque = Plaque::Work;
        self.work_close_at = Some(now + WORK_AUTO_CLOSE);
    }

    fn forget_break(&mut self) {
        self.s.tracked = None;
        self.s.closed = None;
        self.s.snoozed = None;
        self.s.snooze_until = None;
    }

    /// Call at least once a second. Returns true when it is time to play the sound.
    pub fn tick(&mut self, now: NaiveDateTime) -> bool {
        if now < self.last_tick - TimeDelta::seconds(2) {
            // the clock was set back: rebind the saved break to the current one
            let key = self.scheduled_end(now);
            self.s.preview_end = None;
            self.s.closed = self.s.closed.and(key);
            self.s.snoozed = None;
            self.s.snooze_until = None;
            self.s.tracked = self.s.tracked.and(key);
        }
        self.last_tick = now;
        if self.work_close_at.is_some_and(|t| now >= t) {
            self.close(now);
        }

        let paused = self.paused(now);
        let mut sound = false;
        if self.scheduled_end(now).is_some() || self.s.preview_end.is_some_and(|t| now >= t) {
            self.s.preview_end = None;
        }
        let mut key = self.current_key(now);
        let resting = matches!(self.plaque, Plaque::Break | Plaque::Lunch);
        if self.cfg().is_day_off(now.date()) {
            key = None;
            self.s.preview_end = None;
            self.forget_break();
            if resting {
                self.plaque = Plaque::Hidden;
            }
        }

        if let Some(key) = key {
            let want = if lunch_end(now, self.cfg()).is_some() { Plaque::Lunch } else { Plaque::Break };
            if paused {
                if resting {
                    self.plaque = Plaque::Hidden;
                }
            } else {
                self.s.tracked.get_or_insert(key);
                let closed = self.s.closed == Some(key);
                let snoozed = self.s.snoozed == Some(key) && self.s.snooze_until.is_some_and(|t| now < t);
                if self.plaque != want && !closed && !snoozed {
                    self.plaque = want;
                    self.work_close_at = None;
                    sound = self.sounded_break.replace(key) != Some(key);
                }
            }
        } else if self.s.tracked.is_some_and(|t| now < t) {
            // the settings changed, so this is no longer a break, but its end has not come yet
        } else if self.s.tracked.is_some() {
            if !paused && self.plaque != Plaque::Work {
                self.show_work(now);
                sound = true;
            } else if paused && resting {
                self.plaque = Plaque::Hidden;
            }
            self.forget_break();
        }

        self.s.break_shown = matches!(self.plaque, Plaque::Break | Plaque::Lunch);
        self.s.work_shown = self.plaque == Plaque::Work;
        sound && self.s.sound
    }

    /// The countdown on the plaque. Notifications on Linux show the end time instead.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub fn countdown(&self, now: NaiveDateTime) -> String {
        let end = match self.plaque {
            Plaque::Work => self.work_close_at,
            _ => self.current_key(now).or(self.s.tracked),
        };
        mmss(end.map_or(0, |t| left(t, now)))
    }

    /// End of the break or lunch that is on now.
    #[cfg(target_os = "linux")]
    pub fn rest_end(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        self.current_key(now)
    }

    pub fn close(&mut self, now: NaiveDateTime) {
        if matches!(self.plaque, Plaque::Break | Plaque::Lunch) {
            self.s.closed = self.current_key(now);
        }
        self.work_close_at = None;
        self.plaque = Plaque::Hidden;
    }

    pub fn snooze(&mut self, now: NaiveDateTime) {
        let Some(key) = self.current_key(now) else { return };
        self.s.snoozed = Some(key);
        self.s.snooze_until = Some(now + SNOOZE);
        self.plaque = Plaque::Hidden;
    }

    /// "Show break now".
    pub fn preview(&mut self, now: NaiveDateTime) {
        if self.cfg().is_day_off(now.date()) {
            return;
        }
        self.s.paused_day = None;
        if self.current_key(now).is_none() {
            self.s.preview_end = Some(now + TimeDelta::minutes((60 - self.cfg().mode.break_minute()).into()));
        }
        self.s.closed = None;
        self.s.snoozed = None;
        self.s.snooze_until = None;
        if self.plaque == Plaque::Work {
            self.close(now);
        }
    }

    pub fn toggle_pause(&mut self, now: NaiveDateTime) {
        self.s.paused_day = if self.paused(now) { None } else { Some(now.date()) };
    }

    pub fn status(&self, now: NaiveDateTime) -> Status {
        if self.paused(now) {
            return Status::Paused;
        }
        if self.cfg().is_day_off(now.date()) {
            return Status::DayOff;
        }
        if let Some(end) = self.current_key(now) {
            return Status::Rest(left(end, now));
        }
        let next = lunch_start(now, self.cfg()).or(match phase(now, self.cfg()) {
            Phase::Working { next_break } => Some(next_break),
            Phase::OffHours { next_break } if next_break.date() == now.date() => Some(next_break),
            _ => None,
        });
        next.map_or(Status::Idle, |t| Status::Next(left(t, now)))
    }

    /// One line about what is going on. Without `seconds`, countdowns are rounded up to minutes.
    pub fn headline(&self, now: NaiveDateTime, strings: &Strings, seconds: bool) -> String {
        let count = |t| {
            let secs = left(t, now);
            mmss(if seconds { secs } else { (secs + 59) / 60 * 60 })
        };
        let tr = |key: &str, t| strings.tr(key, &[&count(t)]);
        let cfg = self.cfg();
        if self.paused(now) {
            return strings.tr("Paused for today", &[]);
        }
        if let Some(t) = lunch_end(now, cfg) {
            return tr("Lunch ends in %@", t);
        }
        if let Some(t) = self.current_key(now) {
            return tr("On break, %@ left", t);
        }
        if let Some(t) = lunch_start(now, cfg) {
            return tr("Lunch in %@", t);
        }
        match phase(now, cfg) {
            Phase::Working { next_break } => tr("Break in %@", next_break),
            Phase::OnBreak { end } => tr("On break, %@ left", end),
            Phase::LastHour { day_end, .. } => {
                strings.tr("Day ends at %@ · no more breaks", &[&day_end.format("%H:%M").to_string()])
            }
            Phase::OffHours { next_break } => {
                let label = if cfg.is_day_off(now.date()) { "Day off" } else { "Outside work hours" };
                let mut time = next_break.format("%H:%M").to_string();
                if next_break.date() != now.date() {
                    time = format!("{} {time}", strings.weekday(next_break.date()));
                }
                strings.tr("%@ · break at %@", &[&strings.tr(label, &[]), &time])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-17 is Thursday.
    fn t(time: &str) -> NaiveDateTime {
        format!("2026-12-17T{time}").parse().unwrap()
    }
    fn app(time: &str, cfg: Config) -> App {
        App::new(Settings { cfg, ..Default::default() }, t(time))
    }
    fn lunch() -> Config {
        Config { lunch_enabled: true, ..Default::default() }
    }

    #[test]
    fn whole_break() {
        let mut a = app("09:49:59", Config::default());
        assert!(!a.tick(t("09:49:59")));
        assert_eq!((a.plaque, a.status(t("09:49:59"))), (Plaque::Hidden, Status::Next(1)));
        assert!(a.tick(t("09:50:00")));
        assert_eq!((a.plaque, a.countdown(t("09:50:00")).as_str()), (Plaque::Break, "10:00"));
        assert!(!a.tick(t("09:50:01")), "one sound per break");
        assert!(a.tick(t("10:00:00")));
        assert_eq!((a.plaque, a.countdown(t("10:00:00")).as_str()), (Plaque::Work, "00:15"));
        assert!(!a.tick(t("10:00:15")));
        assert_eq!(a.plaque, Plaque::Hidden);
    }

    #[test]
    fn closed_break_stays_closed_until_its_end() {
        let mut a = app("09:50:00", Config::default());
        a.tick(t("09:50:00"));
        a.close(t("09:51:00"));
        a.tick(t("09:55:00"));
        assert_eq!(a.plaque, Plaque::Hidden);
        // also after a restart
        let mut a = App::new(a.s.clone(), t("09:56:00"));
        a.tick(t("09:56:00"));
        assert_eq!(a.plaque, Plaque::Hidden);
        a.tick(t("10:00:00"));
        assert_eq!(a.plaque, Plaque::Work);
    }

    #[test]
    fn snooze_returns_silently() {
        let mut a = app("09:50:00", Config::default());
        a.tick(t("09:50:00"));
        a.snooze(t("09:51:00"));
        a.tick(t("09:55:59"));
        assert_eq!(a.plaque, Plaque::Hidden);
        assert!(!a.tick(t("09:56:00")));
        assert_eq!(a.plaque, Plaque::Break);
    }

    #[test]
    fn lunch_day() {
        let mut a = app("12:20:00", lunch());
        a.tick(t("12:20:00"));
        assert_eq!(a.status(t("12:20:00")), Status::Next(40 * 60));
        a.tick(t("12:55:00"));
        assert_eq!(a.plaque, Plaque::Hidden);
        assert!(a.tick(t("13:00:00")));
        assert_eq!((a.plaque, a.status(t("13:00:00"))), (Plaque::Lunch, Status::Rest(3600)));
        a.close(t("13:01:00"));
        a.tick(t("13:55:00"));
        assert_eq!(a.plaque, Plaque::Hidden);
        assert!(a.tick(t("14:00:00")));
        assert_eq!((a.plaque, a.status(t("14:00:00"))), (Plaque::Work, Status::Next(50 * 60)));
    }

    #[test]
    fn preview_and_lunch_replacing_it() {
        let mut a = app("12:55:00", lunch());
        a.preview(t("12:55:00"));
        assert!(a.tick(t("12:55:00")));
        assert_eq!((a.plaque, a.status(t("12:55:00"))), (Plaque::Break, Status::Rest(600)));
        assert!(a.tick(t("13:00:00")));
        assert_eq!((a.plaque, a.countdown(t("13:00:00")).as_str()), (Plaque::Lunch, "1:00:00"));
        a.tick(t("14:00:00"));
        assert_eq!(a.plaque, Plaque::Work);
        a.preview(t("14:00:05"));
        assert!(a.tick(t("14:00:05")));
        assert_eq!(a.plaque, Plaque::Break);
    }

    #[test]
    fn pause_and_day_off() {
        let mut a = app("09:50:00", Config::default());
        a.tick(t("09:50:00"));
        a.toggle_pause(t("09:51:00"));
        assert!(!a.tick(t("09:51:00")));
        assert_eq!((a.plaque, a.status(t("09:51:00"))), (Plaque::Hidden, Status::Paused));
        assert!(!a.tick(t("10:00:00")));
        assert_eq!(a.plaque, Plaque::Hidden);
        a.preview(t("10:10:00"));
        a.tick(t("10:10:00"));
        assert_eq!(a.plaque, Plaque::Break, "showing a break ends the pause");

        let sunday = "2026-12-20T09:55:00".parse().unwrap();
        let mut a = App::new(Settings::default(), sunday);
        a.preview(sunday);
        assert!(!a.tick(sunday));
        assert_eq!((a.plaque, a.status(sunday)), (Plaque::Hidden, Status::DayOff));
    }

    #[test]
    fn restart() {
        let mut a = app("09:55:00", Config::default());
        a.tick(t("09:55:00"));
        // the break ended while the app was closed
        let mut b = App::new(a.s.clone(), t("10:20:00"));
        b.tick(t("10:20:00"));
        assert_eq!(b.plaque, Plaque::Work);
        // a manual break survives, a broken date does not
        let mut a = app("10:10:00", Config::default());
        a.preview(t("10:10:00"));
        assert_eq!(App::new(a.s.clone(), t("10:12:00")).status(t("10:12:00")), Status::Rest(480));
        a.s.preview_end = Some(t("23:00:00"));
        assert_eq!(App::new(a.s, t("10:12:00")).s.preview_end, None);
    }

    #[test]
    fn mode_change_and_clock_set_back() {
        let mut a = app("09:42:00", Config { mode: crate::schedule::Mode::M4020, ..Default::default() });
        a.tick(t("09:42:00"));
        a.s.cfg.mode = crate::schedule::Mode::M5010;
        a.tick(t("09:43:00"));
        assert_eq!((a.plaque, a.countdown(t("09:43:00")).as_str()), (Plaque::Break, "17:00"));

        let mut a = app("15:55:00", Config::default());
        a.tick(t("15:55:00"));
        a.close(t("15:55:00"));
        a.tick(t("10:20:00"));
        assert_eq!((a.s.tracked, a.s.closed), (None, None));
    }

    #[test]
    fn headlines() {
        let en = Strings::load("en");
        let line = |time: &str, cfg: Config, secs| app(time, cfg).headline(t(time), &en, secs);
        assert_eq!(line("09:10:30", Config::default(), true), "Break in 39:30");
        assert_eq!(line("09:10:30", Config::default(), false), "Break in 40:00");
        assert_eq!(line("12:20:00", lunch(), true), "Lunch in 40:00");
        assert_eq!(line("17:20:00", Config::default(), true), "Day ends at 18:00 · no more breaks");
        assert_eq!(line("19:00:00", Config::default(), true), "Outside work hours · break at Fri 09:50");
        assert_eq!(line("08:00:00", Config::default(), true), "Outside work hours · break at 09:50");
    }
}
