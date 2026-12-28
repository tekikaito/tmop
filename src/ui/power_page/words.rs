//! The words of the Power & Freq page that depend on the system or stand for a value of [`crate::pro::power`] (#398).

use crate::i18n::Lang;
use crate::platform::Os;
use crate::pro::power::{Note, PolicyValue, PolicyWord, Setting};
use crate::tr;

/// The line under the page's title.
pub(super) fn subtitle(lang: Lang, os: Os) -> &'static str {
    match os {
        Os::Linux => tr!(lang, power_page_about_profile),
        Os::MacOs => tr!(lang, power_page_about_mode),
        _ => tr!(lang, power_page_about_plan),
    }
}

/// What the system calls a power scheme.
pub(super) fn scheme(lang: Lang, os: Os) -> &'static str {
    match os {
        Os::Linux => tr!(lang, power_profile),
        Os::MacOs => tr!(lang, energy_mode),
        _ => tr!(lang, power_plan),
    }
}

pub(super) fn schemes(lang: Lang, os: Os) -> &'static str {
    match os {
        Os::Linux => tr!(lang, power_profiles),
        Os::MacOs => tr!(lang, energy_modes),
        _ => tr!(lang, power_plans),
    }
}

pub(super) fn none_offered(lang: Lang, os: Os) -> &'static str {
    match os {
        Os::Linux => tr!(lang, no_profiles_offered),
        Os::MacOs => tr!(lang, no_modes_offered),
        _ => tr!(lang, no_plans_offered),
    }
}

pub(super) fn installed(lang: Lang, os: Os, n: usize) -> String {
    let n = n as u64;
    match os {
        Os::Linux => tr!(lang, profiles_installed, n = n),
        Os::MacOs => tr!(lang, modes_installed, n = n),
        _ => tr!(lang, plans_installed, n = n),
    }
}

pub(super) fn policy_title(lang: Lang, os: Os) -> &'static str {
    match os {
        Os::Linux => tr!(lang, cpufreq_policy),
        Os::MacOs => tr!(lang, power_settings),
        _ => tr!(lang, processor_policy),
    }
}

/// What the policy card says when the read finished without any policy rows.
pub(super) fn no_policy(lang: Lang, os: Os) -> &'static str {
    match os {
        Os::Linux => tr!(lang, no_policy_linux),
        _ => tr!(lang, not_reported),
    }
}

/// The name of a scheme. Windows gives it in its own language; the ids of Linux and macOS have a word here, one that is not known
/// keeps the name made from it.
pub(super) fn scheme_name<'a>(lang: Lang, os: Os, id: &str, name: &'a str) -> &'a str {
    match (os, id) {
        (Os::Linux, "power-saver") => tr!(lang, profile_power_saver),
        (Os::Linux, "balanced") => tr!(lang, profile_balanced),
        (Os::Linux, "performance") => tr!(lang, profile_performance),
        (Os::Linux, "low-power") => tr!(lang, profile_low_power),
        (Os::Linux, "quiet") => tr!(lang, profile_quiet),
        (Os::Linux, "cool") => tr!(lang, profile_cool),
        (Os::Linux, "balanced-performance") => tr!(lang, profile_balanced_performance),
        (Os::MacOs, "automatic") => tr!(lang, mode_automatic),
        (Os::MacOs, "lowpower") => tr!(lang, mode_low_power),
        _ => name,
    }
}

pub(super) fn setting(lang: Lang, setting: Setting) -> &'static str {
    match setting {
        Setting::MinState => tr!(lang, min_processor_state),
        Setting::MaxState => tr!(lang, max_processor_state),
        Setting::EnergyPreference => tr!(lang, energy_preference),
        Setting::BoostMode => tr!(lang, boost_mode),
        Setting::Cooling => tr!(lang, cooling_policy),
        Setting::SleepAfter => tr!(lang, sleep_after),
        Setting::ScalingDriver => tr!(lang, scaling_driver),
        Setting::Governor => "Governor",
        Setting::MinFrequency => tr!(lang, min_frequency),
        Setting::MaxFrequency => tr!(lang, max_frequency),
        Setting::Boost => tr!(lang, performance_boost),
        Setting::DisplaySleepAfter => tr!(lang, display_sleep_after),
        Setting::DiskSleepAfter => tr!(lang, disk_sleep_after),
        Setting::LowPowerMode => tr!(lang, mac_low_power_mode),
        Setting::PowerNap => "Power Nap",
        Setting::WakeForNetwork => tr!(lang, wake_for_network),
    }
}

pub(super) fn value(lang: Lang, value: &PolicyValue) -> String {
    match value {
        PolicyValue::Word(word) => self::word(lang, *word).to_string(),
        PolicyValue::Preference(v) => {
            let value = format!("{v}%");
            match v {
                0..=25 => tr!(lang, preference_performance, value = value),
                26..=74 => tr!(lang, preference_balanced, value = value),
                _ => tr!(lang, preference_efficiency, value = value),
            }
        }
        PolicyValue::Empty | PolicyValue::Missing | PolicyValue::Figure(_) => value.text(),
    }
}

fn word(lang: Lang, word: PolicyWord) -> &'static str {
    match word {
        PolicyWord::Disabled => tr!(lang, disabled),
        PolicyWord::Enabled => tr!(lang, enabled),
        PolicyWord::Aggressive => tr!(lang, boost_aggressive),
        PolicyWord::EfficientEnabled => tr!(lang, boost_efficient_enabled),
        PolicyWord::EfficientAggressive => tr!(lang, boost_efficient_aggressive),
        PolicyWord::AggressiveAtGuaranteed => tr!(lang, boost_aggressive_guaranteed),
        PolicyWord::EfficientAggressiveAtGuaranteed => tr!(lang, boost_efficient_guaranteed),
        PolicyWord::Unknown => tr!(lang, conn_unknown),
        PolicyWord::Passive => tr!(lang, cooling_passive),
        PolicyWord::Active => tr!(lang, cooling_active),
        PolicyWord::Never => tr!(lang, never),
        PolicyWord::On => tr!(lang, on),
        PolicyWord::Off => tr!(lang, off),
    }
}

pub(super) fn note(lang: Lang, note: Note) -> &'static str {
    match note {
        Note::None => "",
        Note::Windows => tr!(lang, power_note_windows),
        Note::Daemon => tr!(lang, power_note_daemon),
        Note::PlatformProfile => tr!(lang, power_note_acpi),
        Note::NoProfiles => tr!(lang, power_note_no_profiles),
        Note::Pmset => tr!(lang, power_note_pmset),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEMS: [Os; 4] = [Os::Windows, Os::Linux, Os::MacOs, Os::Other];

    /// The page's English is what the reader calls its settings, values and notes.
    #[test]
    fn the_english_is_the_reader_s() {
        for &s in Setting::ALL {
            assert_eq!(setting(Lang::En, s), s.name());
        }
        for &w in PolicyWord::ALL {
            assert_eq!(word(Lang::En, w), w.name());
        }
        for n in Note::ALL {
            assert_eq!(note(Lang::En, n), n.text());
        }
        for v in [0, 25, 26, 74, 75, 100] {
            let v = PolicyValue::Preference(v);
            assert_eq!(value(Lang::En, &v), v.text());
        }
        assert_eq!(value(Lang::En, &PolicyValue::Preference(25)), "25% (performance)");
        assert_eq!(value(Lang::En, &PolicyValue::Preference(26)), "26% (balanced)");
        assert_eq!(value(Lang::En, &PolicyValue::Preference(75)), "75% (efficiency)");
        assert_eq!(value(Lang::De, &PolicyValue::Figure("5.08 GHz".into())), "5.08 GHz");
        assert_eq!(value(Lang::De, &PolicyValue::Missing), crate::metrics::reading::NONE_TEXT);
        let (name, plural) = crate::pro::power::scheme_words();
        assert_eq!(scheme(Lang::En, crate::platform::OS), name);
        assert_eq!(schemes(Lang::En, crate::platform::OS), format!("{name}s"));
        assert_eq!(none_offered(Lang::En, crate::platform::OS), format!("No {plural} offered"));
    }

    /// A scheme with a known id has a word, and in English it is the name its id makes.
    #[test]
    fn scheme_names() {
        for id in ["power-saver", "balanced", "performance", "low-power", "quiet", "cool", "balanced-performance"] {
            let name = crate::pro::power::parse::profile_title(id);
            assert_eq!(scheme_name(Lang::En, Os::Linux, id, &name), name);
            assert_ne!(scheme_name(Lang::De, Os::Linux, id, &name), name);
            assert_eq!(scheme_name(Lang::De, Os::Windows, id, &name), name, "Windows names its plans itself");
        }
        assert_eq!(scheme_name(Lang::De, Os::Linux, "made-up", "Made up"), "Made up");
        assert_eq!([("automatic", "Automatic"), ("lowpower", "Low Power")].map(|(id, name)| scheme_name(Lang::En, Os::MacOs, id, name) == name), [true; 2]);
        assert_eq!(scheme_name(Lang::De, Os::MacOs, "lowpower", "Low Power"), "Stromsparmodus");
    }

    /// Every system has German words of its own, and the count of one is the singular.
    #[test]
    fn each_system_in_german() {
        for os in SYSTEMS {
            for of in [subtitle, scheme, schemes, none_offered, policy_title, no_policy] {
                assert_ne!(of(Lang::De, os), of(Lang::En, os), "{os:?}");
            }
            assert_ne!(installed(Lang::De, os, 1), installed(Lang::De, os, 2).replace('2', "1"), "{os:?}");
        }
        assert_eq!([Os::Windows, Os::Linux, Os::MacOs].map(|os| installed(Lang::En, os, 1)), ["1 plan installed", "1 profile installed", "1 mode installed"]);
        assert_eq!([Os::Windows, Os::Linux, Os::MacOs].map(|os| installed(Lang::En, os, 2)), ["2 plans installed", "2 profiles installed", "2 modes installed"]);
        assert_eq!([Os::Windows, Os::Linux, Os::MacOs].map(|os| subtitle(Lang::En, os)), ["plan", "profile", "mode"].map(|w| format!("clocks, battery and the active {} {w}", if w == "mode" { "energy" } else { "power" })));
    }
}
