//! Break schedule, the same rules as in Sources/main.swift. Works on local wall clock time.

use chrono::{Datelike, Days, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Timelike, Weekday};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    M5010,
    M4515,
    M4020,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::M5010, Mode::M4515, Mode::M4020];

    pub fn break_minute(self) -> i32 {
        match self {
            Mode::M5010 => 50,
            Mode::M4515 => 45,
            Mode::M4020 => 40,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Mode::M5010 => "50/10",
            Mode::M4515 => "45/15",
            Mode::M4020 => "40/20",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub mode: Mode,
    pub start_hour: i32,
    pub end_hour: i32,
    pub work_weekends: bool,
    pub lunch_enabled: bool,
    /// Minutes since midnight.
    pub lunch_start: i32,
    pub lunch_end: i32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            mode: Mode::M5010,
            start_hour: 9,
            end_hour: 18,
            work_weekends: false,
            lunch_enabled: false,
            lunch_start: 13 * 60,
            lunch_end: 14 * 60,
        }
    }
}

impl Config {
    /// The settings file can be edited by hand, so out-of-range values fall back to the defaults.
    pub fn sanitized(mut self) -> Self {
        let d = Config::default();
        if !(0..=23).contains(&self.start_hour) || !(1..=24).contains(&self.end_hour) || self.start_hour >= self.end_hour {
            (self.start_hour, self.end_hour) = (d.start_hour, d.end_hour);
        }
        let day = 0..=1440;
        if !day.contains(&self.lunch_start) || !day.contains(&self.lunch_end) || self.lunch_start >= self.lunch_end {
            (self.lunch_start, self.lunch_end) = (d.lunch_start, d.lunch_end);
        }
        self
    }

    pub fn is_day_off(&self, day: NaiveDate) -> bool {
        !self.work_weekends && matches!(day.weekday(), Weekday::Sat | Weekday::Sun)
    }

    /// Start of the break in the given hour, or None if there is none: in the last work hour, in the hour
    /// before lunch, or when the break overlaps lunch (including one that is running when lunch ends).
    fn break_at(&self, day: NaiveDate, hour: i32) -> Option<NaiveDateTime> {
        if hour < self.start_hour || hour > self.end_hour - 2 {
            return None;
        }
        let start = hour * 60 + self.mode.break_minute();
        let end = (hour + 1) * 60;
        if self.lunch_enabled && start < self.lunch_end && end > self.lunch_start - 60 {
            return None;
        }
        Some(at(day, start))
    }

    /// First break of the day at `from_hour` or later.
    fn first_break(&self, day: NaiveDate, from_hour: i32) -> Option<NaiveDateTime> {
        (from_hour.max(self.start_hour)..self.end_hour).find_map(|h| self.break_at(day, h))
    }

    /// First break on the nearest work day after `day`.
    fn next_day_break(&self, day: NaiveDate) -> NaiveDateTime {
        let mut d = day + Days::new(1);
        while self.is_day_off(d) {
            d = d + Days::new(1);
        }
        self.first_break(d, 0).unwrap_or_else(|| at(d, self.start_hour * 60 + self.mode.break_minute()))
    }
}

fn at(day: NaiveDate, minutes: i32) -> NaiveDateTime {
    day.and_time(NaiveTime::MIN) + TimeDelta::minutes(minutes.into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Working { next_break: NaiveDateTime },
    OnBreak { end: NaiveDateTime },
    OffHours { next_break: NaiveDateTime },
    /// No more breaks today: work until the end of the day.
    LastHour { day_end: NaiveDateTime, next_break: NaiveDateTime },
}

/// Breaks start at HH:break_minute and end at (HH+1):00.
pub fn phase(now: NaiveDateTime, cfg: &Config) -> Phase {
    let (day, hour) = (now.date(), now.hour() as i32);
    if cfg.is_day_off(day) || hour >= cfg.end_hour {
        return Phase::OffHours { next_break: cfg.next_day_break(day) };
    }
    if hour < cfg.start_hour {
        let next_break = cfg.first_break(day, 0).unwrap_or_else(|| cfg.next_day_break(day));
        return Phase::OffHours { next_break };
    }
    if cfg.break_at(day, hour).is_some_and(|start| now >= start) {
        return Phase::OnBreak { end: at(day, (hour + 1) * 60) };
    }
    // a break in the current hour, if any, has not started yet
    match cfg.first_break(day, hour) {
        Some(next_break) => Phase::Working { next_break },
        None => Phase::LastHour { day_end: at(day, cfg.end_hour * 60), next_break: cfg.next_day_break(day) },
    }
}

/// End of lunch if it is lunchtime on a work day. Lunch entirely outside work hours does not count.
pub fn lunch_end(now: NaiveDateTime, cfg: &Config) -> Option<NaiveDateTime> {
    let day = now.date();
    let in_hours = cfg.lunch_start < cfg.end_hour * 60 && cfg.lunch_end > cfg.start_hour * 60;
    if !cfg.lunch_enabled || cfg.is_day_off(day) || !in_hours {
        return None;
    }
    let (start, end) = (at(day, cfg.lunch_start), at(day, cfg.lunch_end));
    (now >= start && now < end).then_some(end)
}

/// Start of today's lunch if it is the next event of the work day (it comes before the next break).
pub fn lunch_start(now: NaiveDateTime, cfg: &Config) -> Option<NaiveDateTime> {
    let start = at(now.date(), cfg.lunch_start);
    if !cfg.lunch_enabled || cfg.lunch_start >= cfg.end_hour * 60 || now >= start {
        return None;
    }
    match phase(now, cfg) {
        Phase::Working { next_break } => (start < next_break).then_some(start),
        Phase::LastHour { .. } => Some(start),
        Phase::OnBreak { .. } | Phase::OffHours { .. } => None,
    }
}

pub fn mmss(secs: i64) -> String {
    let s = secs.max(0);
    if s >= 3600 {
        return format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60);
    }
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// The same cases as `--selftest` of the Swift app: keep both in step.
#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
    }
    fn cfg(mode: Mode) -> Config {
        Config { mode, ..Default::default() }
    }
    fn until(mode: Mode, end_hour: i32) -> Config {
        Config { end_hour, ..cfg(mode) }
    }
    fn on_break(s: &str, c: &Config) -> bool {
        matches!(phase(t(s), c), Phase::OnBreak { .. })
    }
    fn next(s: &str, c: &Config) -> NaiveDateTime {
        match phase(t(s), c) {
            Phase::Working { next_break } | Phase::OffHours { next_break } | Phase::LastHour { next_break, .. } => next_break,
            Phase::OnBreak { .. } => panic!("{s}: unexpected break"),
        }
    }

    #[test]
    fn regular_day() {
        for mode in Mode::ALL {
            let c = cfg(mode);
            assert!(matches!(phase(t("2026-12-14 08:00:00"), &c), Phase::OffHours { .. }));
            assert!(matches!(phase(t("2026-12-14 09:10:00"), &c), Phase::Working { .. }));
            assert_eq!(on_break("2026-12-14 09:49:59", &c), mode != Mode::M5010);
            assert_eq!(phase(t("2026-12-14 09:55:00"), &c), Phase::OnBreak { end: t("2026-12-14 10:00:00") });
            assert!(matches!(phase(t("2026-12-14 17:58:00"), &c), Phase::LastHour { .. }));
            assert!(matches!(phase(t("2026-12-14 18:30:00"), &c), Phase::OffHours { .. }));
        }
    }

    #[test]
    fn break_boundaries_and_mode_switch() {
        let c = cfg(Mode::M4020);
        for (time, want) in [("09:39:59", false), ("09:40:00", true), ("16:59:59", true), ("17:00:00", false)] {
            assert_eq!(on_break(&format!("2026-12-14 {time}"), &c), want, "{time}");
        }
        let modes = |s: &str| Mode::ALL.map(|m| on_break(s, &cfg(m)));
        assert_eq!(modes("2026-12-14 09:42:00"), [false, false, true]);
        assert_eq!(modes("2026-12-14 09:47:00"), [false, true, true]);
        assert!(!on_break("2026-12-14 16:42:00", &until(Mode::M4020, 17)));
        assert!(!on_break("2026-12-14 17:42:00", &until(Mode::M4020, 17)));
    }

    #[test]
    fn weekends() {
        // 2026-12-18 is Friday
        for mode in Mode::ALL {
            let c = cfg(mode);
            let monday = t(&format!("2026-12-21 09:{}:00", mode.break_minute()));
            assert_eq!(next("2026-12-18 17:30:00", &until(mode, 17)), monday);
            assert_eq!(next("2026-12-19 10:45:00", &c), monday);
            assert_eq!(next("2026-12-20 10:45:00", &c), monday);
            let on = Config { work_weekends: true, ..c };
            assert!(on_break("2026-12-20 10:55:00", &on));
            assert!(matches!(phase(t("2026-12-20 10:30:00"), &on), Phase::Working { .. }));
        }
        let late = until(Mode::M4020, 24);
        assert_eq!(
            phase(t("2026-12-18 23:50:00"), &late),
            Phase::LastHour { day_end: t("2026-12-19 00:00:00"), next_break: t("2026-12-21 09:40:00") }
        );
        assert!(matches!(phase(t("2026-12-19 00:00:00"), &late), Phase::OffHours { .. }));
    }

    #[test]
    fn no_break_in_the_last_hour() {
        for mode in Mode::ALL {
            for end in [17, 18] {
                let (c, last, m) = (until(mode, end), end - 1, mode.break_minute());
                for minute in [m, 59] {
                    assert!(matches!(phase(t(&format!("2026-12-17 {last}:{minute}:00")), &c), Phase::LastHour { .. }));
                }
                assert!(on_break(&format!("2026-12-17 {}:{m}:00", last - 1), &c));
                assert_eq!(next(&format!("2026-12-17 {last}:05:00"), &c), t(&format!("2026-12-18 09:{m}:00")));
            }
        }
    }

    #[test]
    fn lunch() {
        for mode in Mode::ALL {
            let (c, m) = (Config { lunch_enabled: true, ..cfg(mode) }, mode.break_minute());
            for (h, want) in [(11, true), (12, false), (13, false), (14, true)] {
                assert_eq!(on_break(&format!("2026-12-17 {h}:{m}:30"), &c), want, "{mode:?} {h}");
            }
            assert_eq!(next("2026-12-17 12:05:00", &c), t(&format!("2026-12-17 14:{m}:00")));
        }
        let c = Config { lunch_enabled: true, lunch_start: 810, lunch_end: 870, ..Default::default() };
        assert!(!on_break("2026-12-17 12:55:00", &c));
        assert!(on_break("2026-12-17 14:55:00", &c));

        let c = Config { lunch_enabled: true, ..cfg(Mode::M4020) };
        assert_eq!(lunch_end(t("2026-12-17 13:06:00"), &c), Some(t("2026-12-17 14:00:00")));
        for s in ["2026-12-17 12:59:59", "2026-12-17 14:00:00", "2026-12-19 13:06:00"] {
            assert_eq!(lunch_end(t(s), &c), None, "{s}");
        }
        assert_eq!(lunch_end(t("2026-12-17 13:06:00"), &Config { end_hour: 13, ..c }), None);

        let c = Config { lunch_enabled: true, ..Default::default() };
        for s in ["2026-12-17 12:20:00", "2026-12-17 12:55:00"] {
            assert_eq!(lunch_start(t(s), &c), Some(t("2026-12-17 13:00:00")), "{s}");
        }
        let none = ["17 11:20:00", "17 11:55:00", "17 13:00:00", "17 14:05:00", "17 08:00:00", "19 12:20:00"];
        for s in none {
            assert_eq!(lunch_start(t(&format!("2026-12-{s}")), &c), None, "{s}");
        }
    }

    /// Not in the Swift self-test: there, the morning always promises a break in the first hour.
    #[test]
    fn morning_skips_a_break_hidden_by_lunch() {
        let c = Config { start_hour: 12, lunch_enabled: true, ..Default::default() };
        assert_eq!(next("2026-12-17 08:00:00", &c), t("2026-12-17 14:50:00"));
    }

    #[test]
    fn broken_settings() {
        for (start_hour, end_hour) in [(i32::MIN, i32::MIN + 1), (0, i32::MAX), (-5, 10), (18, 9)] {
            let c = Config { start_hour, end_hour, ..Default::default() }.sanitized();
            assert_eq!(c, Config::default());
        }
        for (lunch_start, lunch_end) in [(i32::MIN, i32::MAX), (0, i32::MAX), (840, 780)] {
            let c = Config { lunch_start, lunch_end, ..Default::default() }.sanitized();
            assert_eq!(c, Config::default());
        }
        let ok = Config { start_hour: 5, end_hour: 24, lunch_start: 660, lunch_end: 1020, ..Default::default() };
        assert_eq!(ok.sanitized(), ok);
    }

    #[test]
    fn countdown_format() {
        assert_eq!([mmss(-1), mmss(65), mmss(3600)], ["00:00", "01:05", "1:00:00"]);
    }
}
