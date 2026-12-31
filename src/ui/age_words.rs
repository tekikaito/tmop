//! How a page says how old a sample is ([`Age`], rule 258). The mark is what keeps an old value from being read as one of now, so
//! its texts are warnings: without an up-to-date translation they are in English.

use crate::i18n::Lang;
use crate::metrics::age::{Age, Span};
use crate::tr;

pub trait AgeWords {
    /// "12 s ago" for a value that is marked as old.
    fn mark(self, lang: Lang) -> Option<String>;
    /// The same also for one that is gone, for the places that say when the last sample was.
    fn ago(self, lang: Lang) -> Option<String>;
    /// "No new readings for 30 s." in place of a statement made from readings that are gone.
    fn no_readings(self, lang: Lang) -> Option<String>;
    /// `title` with the mark after it.
    fn after(self, lang: Lang, title: &str) -> String;
    /// `text` with the mark in front, as "Held \u{b7} " goes in front of a held reading (rule 44).
    fn before(self, lang: Lang, text: &str) -> String;
}

impl AgeWords for Age {
    fn mark(self, lang: Lang) -> Option<String> {
        self.is_old().then(|| self.ago(lang)).flatten()
    }

    fn ago(self, lang: Lang) -> Option<String> {
        self.span().map(|s| match s {
            Span::Seconds(s) => tr!(lang, old_seconds_warning, seconds = s.to_string()),
            Span::Minutes(m) => tr!(lang, old_minutes_warning, minutes = m.to_string()),
        })
    }

    fn no_readings(self, lang: Lang) -> Option<String> {
        self.span().filter(|_| self.is_gone()).map(|s| match s {
            Span::Seconds(s) => tr!(lang, gone_seconds_warning, seconds = s.to_string()),
            Span::Minutes(m) => tr!(lang, gone_minutes_warning, minutes = m.to_string()),
        })
    }

    fn after(self, lang: Lang, title: &str) -> String {
        self.mark(lang).map_or_else(|| title.to_string(), |m| format!("{title} \u{b7} {m}"))
    }

    fn before(self, lang: Lang, text: &str) -> String {
        match self.mark(lang) {
            Some(m) if text.is_empty() => m,
            Some(m) => format!("{m} \u{b7} {text}"),
            None => text.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_time_is_said_in_minutes() {
        assert_eq!(Age::Gone(119).ago(Lang::En).as_deref(), Some("119 s ago"));
        assert_eq!(Age::Gone(120).ago(Lang::En).as_deref(), Some("2 min ago"));
        assert_eq!(Age::Gone(30).no_readings(Lang::En).as_deref(), Some("No new readings for 30 s."));
        assert_eq!(Age::Gone(180).no_readings(Lang::En).as_deref(), Some("No new readings for 3 min."));
        assert_eq!((Age::Old(5).no_readings(Lang::En), Age::Gone(30).mark(Lang::En), Age::Now.ago(Lang::En)), (None, None, None));
    }

    #[test]
    fn the_mark_goes_in_front() {
        assert_eq!(Age::Old(12).before(Lang::En, "R 1 B/s"), "12 s ago \u{b7} R 1 B/s");
        assert_eq!(Age::Old(12).before(Lang::En, ""), "12 s ago");
        assert_eq!((Age::Now.before(Lang::En, "a"), Age::Gone(9).before(Lang::En, "a")), ("a".to_string(), "a".to_string()));
    }

    /// In German an old value has its mark, too, and one that is gone is never said to be there.
    #[test]
    fn german_says_how_old() {
        assert_eq!(Age::Old(12).before(Lang::De, "R 1 B/s"), "vor 12 s \u{b7} R 1 B/s");
        assert_eq!(Age::Old(180).after(Lang::De, "CPU"), "CPU \u{b7} vor 3 min");
        assert_eq!(Age::Gone(30).no_readings(Lang::De).as_deref(), Some("Seit 30 s keine neuen Messwerte."));
        assert_eq!(Age::Gone(300).no_readings(Lang::De).as_deref(), Some("Seit 5 Min. keine neuen Messwerte."));
        assert_eq!(Age::Now.mark(Lang::De), None);
    }
}
