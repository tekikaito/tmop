//! The words of an alert's notification ([`crate::alerts::Notice`]).

use crate::alerts::{Metric, Notice};
use crate::i18n::Lang;
use crate::tr;

/// The title and the text: "Above 90% for 1 min. Busiest: chrome.exe (45%)", "Above 90°C for 30 s. Hottest: GPU 92°C (WDDM)".
pub fn notice_text(lang: Lang, n: &Notice) -> (String, String) {
    let title = match n.metric {
        Metric::Cpu => tr!(lang, alert_cpu_high),
        Metric::Memory => tr!(lang, alert_memory_high),
        Metric::Temperature => tr!(lang, alert_temperature_high),
    };
    let degrees = |c: f32| if n.fahrenheit { format!("{:.0}\u{b0}F", c * 9.0 / 5.0 + 32.0) } else { format!("{c:.0}\u{b0}C") };
    let limit = if n.metric == Metric::Temperature { degrees(n.limit) } else { format!("{:.0}%", n.limit) };
    let seconds = n.hold.as_secs();
    let time = if seconds >= 60 && seconds.is_multiple_of(60) { tr!(lang, alert_minutes, n_minutes = (seconds / 60).to_string()) } else { format!("{seconds} s") };
    let mut text = tr!(lang, alert_above, limit = limit, time = time);
    // Each is a sentence of its own.
    if let Some(h) = &n.hottest {
        text = crate::i18n::in_a_row([text, tr!(lang, alert_hottest, sensor = h.what.as_str(), temperature = degrees(h.c), source = h.source.as_str())]);
    }
    if let Some((name, what)) = &n.busiest {
        text = crate::i18n::in_a_row([text, tr!(lang, alert_busiest, name = name.as_str(), value = what.as_str())]);
    }
    (title.into(), text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::Hottest;
    use std::time::Duration;

    fn notice(metric: Metric, seconds: u64) -> Notice {
        Notice { metric, limit: 90.0, hold: Duration::from_secs(seconds), fahrenheit: false, hottest: None, busiest: None }
    }

    #[test]
    fn the_text_names_the_limit_the_time_and_the_busiest() {
        let cpu = Notice { busiest: Some(("chrome.exe".into(), "45%".into())), ..notice(Metric::Cpu, 60) };
        assert_eq!(notice_text(Lang::En, &cpu), ("CPU usage high".into(), "Above 90% for 1 min. Busiest: chrome.exe (45%)".into()));
        assert_eq!(notice_text(Lang::De, &cpu), ("Hohe CPU-Auslastung".into(), "Seit 1 Min. \u{fc}ber 90%. Am aktivsten: chrome.exe (45%)".into()));
        assert_eq!(notice_text(Lang::En, &notice(Metric::Memory, 90)), ("Memory usage high".into(), "Above 90% for 90 s.".into()));
        assert_eq!(notice_text(Lang::En, &notice(Metric::Memory, 120)).1, "Above 90% for 2 min.");
    }

    #[test]
    fn a_temperature_is_in_the_chosen_unit() {
        let gpu = Hottest { what: "GPU".into(), c: 92.0, source: "WDDM".into(), held: false };
        let n = Notice { hottest: Some(gpu), ..notice(Metric::Temperature, 30) };
        assert_eq!(notice_text(Lang::En, &n), ("Temperature high".into(), "Above 90\u{b0}C for 30 s. Hottest: GPU 92\u{b0}C (WDDM)".into()));
        assert_eq!(notice_text(Lang::En, &Notice { fahrenheit: true, ..n }).1, "Above 194\u{b0}F for 30 s. Hottest: GPU 198\u{b0}F (WDDM)");
    }
}
