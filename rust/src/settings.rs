//! Settings and the state kept between launches: a text file with one `key=value` per line.

use std::fmt::Write as _;
use std::path::Path;
use std::str::FromStr;

use chrono::{NaiveDate, NaiveDateTime};

use crate::schedule::{Config, Mode};

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub cfg: Config,
    pub sound: bool,
    /// None follows the system language.
    pub language: Option<String>,
    pub paused_day: Option<NaiveDate>,
    /// A break is identified by its end. The one closed by hand while it was running:
    pub closed: Option<NaiveDateTime>,
    /// The one postponed with "5 more minutes", and when to show it again.
    pub snoozed: Option<NaiveDateTime>,
    pub snooze_until: Option<NaiveDateTime>,
    /// The one the app has seen running, so that it can say "Back to work" at its end.
    pub tracked: Option<NaiveDateTime>,
    /// End of a break started with "Show break now".
    pub preview_end: Option<NaiveDateTime>,
    pub break_shown: bool,
    pub work_shown: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            cfg: Config::default(),
            sound: true,
            language: None,
            paused_day: None,
            closed: None,
            snoozed: None,
            snooze_until: None,
            tracked: None,
            preview_end: None,
            break_shown: false,
            work_shown: false,
        }
    }
}

/// Keeps the old value when the text cannot be read.
fn read<T: FromStr>(to: &mut T, text: &str) {
    if let Ok(v) = text.parse() {
        *to = v;
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    /// Writes a new file and renames it, so that a crash cannot leave half of the settings.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, self.to_text())?;
        std::fs::rename(tmp, path)
    }

    fn parse(text: &str) -> Self {
        let mut s = Settings::default();
        for (key, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let v = v.trim();
            match key.trim() {
                "mode" => {
                    if let Some(m) = Mode::ALL.into_iter().find(|m| m.title() == v) {
                        s.cfg.mode = m;
                    }
                }
                "start_hour" => read(&mut s.cfg.start_hour, v),
                "end_hour" => read(&mut s.cfg.end_hour, v),
                "work_weekends" => read(&mut s.cfg.work_weekends, v),
                "lunch_enabled" => read(&mut s.cfg.lunch_enabled, v),
                "lunch_start" => read(&mut s.cfg.lunch_start, v),
                "lunch_end" => read(&mut s.cfg.lunch_end, v),
                "sound" => read(&mut s.sound, v),
                "language" => s.language = Some(v.to_string()),
                "paused_day" => s.paused_day = v.parse().ok(),
                "closed" => s.closed = v.parse().ok(),
                "snoozed" => s.snoozed = v.parse().ok(),
                "snooze_until" => s.snooze_until = v.parse().ok(),
                "tracked" => s.tracked = v.parse().ok(),
                "preview_end" => s.preview_end = v.parse().ok(),
                "break_shown" => read(&mut s.break_shown, v),
                "work_shown" => read(&mut s.work_shown, v),
                _ => {}
            }
        }
        s.cfg = s.cfg.sanitized();
        s
    }

    fn to_text(&self) -> String {
        let c = &self.cfg;
        let mut t = format!(
            "mode={}\nstart_hour={}\nend_hour={}\nwork_weekends={}\nlunch_enabled={}\nlunch_start={}\nlunch_end={}\n\
             sound={}\nbreak_shown={}\nwork_shown={}\n",
            c.mode.title(), c.start_hour, c.end_hour, c.work_weekends, c.lunch_enabled, c.lunch_start, c.lunch_end,
            self.sound, self.break_shown, self.work_shown,
        );
        if let Some(l) = &self.language {
            let _ = writeln!(t, "language={l}");
        }
        if let Some(d) = self.paused_day {
            let _ = writeln!(t, "paused_day={d}");
        }
        let dates = [
            ("closed", self.closed),
            ("snoozed", self.snoozed),
            ("snooze_until", self.snooze_until),
            ("tracked", self.tracked),
            ("preview_end", self.preview_end),
        ];
        for (key, date) in dates {
            if let Some(d) = date {
                let _ = writeln!(t, "{key}={}", d.format("%Y-%m-%dT%H:%M:%S%.f"));
            }
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let at: NaiveDateTime = "2026-12-17T12:50:00.25".parse().unwrap();
        let s = Settings {
            cfg: Config { mode: Mode::M4020, start_hour: 8, lunch_enabled: true, ..Default::default() },
            sound: false,
            language: Some("ja".into()),
            paused_day: Some(at.date()),
            closed: Some(at),
            snoozed: Some(at),
            snooze_until: Some(at),
            tracked: Some(at),
            preview_end: Some(at),
            break_shown: true,
            work_shown: true,
        };
        assert_eq!(Settings::parse(&s.to_text()), s);
        assert_eq!(Settings::parse(&Settings::default().to_text()), Settings::default());
    }

    #[test]
    fn broken_file() {
        let s = Settings::parse("mode=1/1\nstart_hour=x\nend_hour=99\nsound\n=\nclosed=yesterday\nlunch_start=840\n");
        assert_eq!(s, Settings::default());
    }
}
