//! Interface strings, built in from the .strings files of the macOS app; the key is the English text.

use std::collections::HashMap;

use chrono::{Locale, NaiveDate};

macro_rules! languages {
    ($($code:literal $name:literal),* $(,)?) => {
        /// Code, the language's own name, contents of its .strings file.
        pub const LANGUAGES: &[(&str, &str, &str)] = &[$((
            $code, $name, include_str!(concat!("../../Resources/", $code, ".lproj/Localizable.strings")),
        )),*];
    };
}
languages! {
    "da" "Dansk", "de" "Deutsch", "en" "English", "es" "Español", "fr" "Français",
    "nb" "Norsk bokmål", "fi" "Suomi", "sv" "Svenska", "ru" "Русский", "uk" "Українська", "ja" "日本語",
}

pub struct Strings {
    code: &'static str,
    map: HashMap<&'static str, &'static str>,
}

impl Strings {
    /// Accepts a code or a system locale such as "ru-RU"; unknown languages give English.
    pub fn load(locale: &str) -> Self {
        let code = locale.split(['-', '_']).next().unwrap_or_default().to_lowercase();
        let code = if code == "no" { "nb" } else { &code };
        let find = |code| LANGUAGES.iter().find(|l| l.0 == code);
        let &(code, _, text) = find(code).or(find("en")).expect("English is built in");
        Strings { code, map: text.lines().filter_map(parse).collect() }
    }

    /// Short name of the weekday.
    pub fn weekday(&self, day: NaiveDate) -> String {
        let locale = match self.code {
            "da" => Locale::da_DK,
            "de" => Locale::de_DE,
            "es" => Locale::es_ES,
            "fi" => Locale::fi_FI,
            "fr" => Locale::fr_FR,
            "ja" => Locale::ja_JP,
            "nb" => Locale::nb_NO,
            "ru" => Locale::ru_RU,
            "sv" => Locale::sv_SE,
            "uk" => Locale::uk_UA,
            _ => Locale::en_US,
        };
        day.format_localized("%a", locale).to_string()
    }

    /// Replaces the %@ and %d placeholders with `args` in order.
    pub fn tr(&self, key: &str, args: &[&str]) -> String {
        let mut rest = self.map.get(key).copied().unwrap_or(key);
        let mut out = String::new();
        for arg in args {
            let Some(i) = rest.find("%@").into_iter().chain(rest.find("%d")).min() else { break };
            out += &rest[..i];
            out += arg;
            rest = &rest[i + 2..];
        }
        out + rest
    }
}

/// A line like `"key" = "value";`. The files use no escapes, which the tests check.
fn parse(line: &'static str) -> Option<(&'static str, &'static str)> {
    line.trim().strip_prefix('"')?.strip_suffix("\";")?.split_once("\" = \"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_match_english() {
        let formats = |s: &str| s.split('%').skip(1).map(|p| p.chars().next()).collect::<Vec<_>>();
        let en = Strings::load("en").map;
        assert_eq!(LANGUAGES.len(), 11);
        assert!(!en.is_empty());
        for (code, _, text) in LANGUAGES {
            assert!(!text.contains('\\'), "{code}: escapes are not supported");
            assert_eq!(text.matches("\" = \"").count(), en.len(), "{code}: number of lines");
            let s = Strings::load(code).map;
            assert_eq!(s.len(), en.len(), "{code}");
            for (k, v) in &s {
                assert!(en.contains_key(k), "{code}: extra key {k}");
                assert_eq!(formats(k), formats(v), "{code}: {k}");
            }
        }
    }

    #[test]
    fn lookup() {
        assert_eq!(Strings::load("ru-RU").tr("Break in %@", &["05:00"]), "До перерыва 05:00");
        let monday = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        assert_eq!(["ru", "ja"].map(|l| Strings::load(l).weekday(monday)), ["Пн", "月"]);
        assert_eq!(Strings::load("../../etc").tr("Close", &[]), "Close");
        let s = Strings::load("en").tr("Mode %@  (break at :%d, %d min)", &["50/10", "50", "10"]);
        assert_eq!(s, "Mode 50/10  (break at :50, 10 min)");
    }
}
