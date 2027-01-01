//! What the Performance page says about where its figures come from (#398). The backends name their sources in English
//! ([`SOURCES`], which `--dump` prints too); the page says the same in its language, per system, as those texts differ by system.

use crate::docker::model::ContainerState;
use crate::i18n::Lang;
use crate::metrics::{GpuRead, GpuSample, GpuTempKind, GpuThermal, SOURCES};
use crate::platform::{Os, OS};
use crate::tr;

pub(super) fn disk(lang: Lang) -> &'static str {
    match OS {
        Os::Windows => tr!(lang, source_disk_windows),
        Os::Linux => tr!(lang, source_disk_linux),
        Os::MacOs => tr!(lang, source_disk_mac),
        Os::Other => SOURCES.disk,
    }
}

pub(super) fn network(lang: Lang) -> &'static str {
    match OS {
        Os::Windows => tr!(lang, source_network_windows),
        Os::Linux => tr!(lang, source_network_linux),
        Os::MacOs => tr!(lang, source_network_mac),
        Os::Other => SOURCES.network,
    }
}

pub(super) fn gpu(lang: Lang) -> &'static str {
    match OS {
        Os::Windows => tr!(lang, source_gpu_windows),
        Os::Linux => tr!(lang, source_gpu_linux),
        Os::MacOs => tr!(lang, source_gpu_mac),
        Os::Other => SOURCES.gpu,
    }
}

pub(super) fn no_gpu(lang: Lang) -> &'static str {
    match OS {
        Os::Windows => tr!(lang, no_gpu_windows),
        Os::Linux => tr!(lang, no_gpu_linux),
        Os::MacOs | Os::Other => tr!(lang, no_gpu_reading),
    }
}

pub(super) fn thermal(lang: Lang) -> &'static str {
    match OS {
        Os::Windows => tr!(lang, source_thermal_windows),
        Os::Linux => tr!(lang, source_thermal_linux),
        Os::MacOs => tr!(lang, source_thermal_mac),
        Os::Other => SOURCES.thermal,
    }
}

/// What to do for a temperature where there is none.
pub(super) fn thermal_hint(lang: Lang) -> &'static str {
    match OS {
        Os::Windows => tr!(lang, thermal_hint_windows),
        Os::Linux => tr!(lang, thermal_hint_linux),
        Os::MacOs => tr!(lang, thermal_hint_mac),
        Os::Other => SOURCES.thermal_hint,
    }
}

/// The source of a temperature: the name of a program or a driver as it is, only the ACPI zone is a word.
pub(super) fn temperature_source(lang: Lang, source: &str) -> &str {
    if OS == Os::Windows && source == SOURCES.sensor {
        tr!(lang, acpi_zone)
    } else {
        source
    }
}

/// The open handles of all processes; Linux and macOS call them open files.
pub(super) fn handles(lang: Lang) -> &'static str {
    match OS {
        Os::Windows => tr!(lang, col_handles),
        _ => tr!(lang, open_files),
    }
}

/// Where Windows, Linux or macOS puts memory that has no room: its name and the name of the part in use.
pub(super) fn swap(lang: Lang) -> (&'static str, &'static str) {
    match OS {
        Os::Windows => (tr!(lang, page_file), tr!(lang, page_file_in_use)),
        _ => (tr!(lang, swap), tr!(lang, swap_in_use)),
    }
}

pub(super) fn power_plan(lang: Lang) -> &'static str {
    match OS {
        Os::Linux => tr!(lang, power_profile),
        Os::MacOs => tr!(lang, energy_mode),
        Os::Windows | Os::Other => tr!(lang, power_plan),
    }
}

/// The hard faults: their name, the legend of their graph and what they are.
pub(super) fn hard_faults(lang: Lang) -> (&'static str, &'static str, &'static str) {
    match OS {
        Os::Windows => (tr!(lang, hard_faults), tr!(lang, hard_faults_rate), tr!(lang, hard_faults_about_windows)),
        Os::MacOs => (tr!(lang, page_ins), tr!(lang, page_ins_rate), tr!(lang, page_ins_about)),
        Os::Linux | Os::Other => (tr!(lang, hard_faults), tr!(lang, hard_faults_rate), tr!(lang, hard_faults_about_linux)),
    }
}

/// What a GPU temperature measures.
pub(super) fn gpu_kind(lang: Lang, kind: GpuTempKind) -> &'static str {
    match kind {
        GpuTempKind::Gpu => "GPU",
        GpuTempKind::HotSpot => tr!(lang, hot_spot),
        GpuTempKind::Memory => tr!(lang, gpu_memory_kind),
        GpuTempKind::MemoryJunction => tr!(lang, memory_junction),
    }
}

/// A temperature of a GPU on the Thermals page. The backend writes "RTX 5070 \u{b7} Hot spot (HWiNFO)"; the name and the source
/// stay, what was measured is said in the language.
pub(super) fn gpu_thermal(lang: Lang, g: &GpuThermal) -> String {
    let what = gpu_kind(lang, g.kind);
    match g.label.strip_suffix(&format!("{} ({})", g.kind.label(), g.source)) {
        Some(name) => format!("{name}{what} ({})", g.source),
        None => g.label.clone(),
    }
}

/// Why the figures of a GPU are not of now ([`GpuRead::note`]).
pub(super) fn gpu_read(lang: Lang, read: GpuRead) -> Option<&'static str> {
    match read {
        GpuRead::Now => None,
        GpuRead::HeldTemps => Some(tr!(lang, gpu_temps_held_note)),
        GpuRead::Held => Some(tr!(lang, gpu_held_note)),
        GpuRead::Asleep => Some(tr!(lang, gpu_asleep_note)),
    }
}

/// What the figures of the GPUs leave out ([`GpuSample::note`]): the one such note there is, about a GPU read in part.
pub(super) fn gpu_note(lang: Lang, gpu: &GpuSample) -> Option<&str> {
    let note = gpu.note.as_deref()?;
    Some(if gpu.adapters.iter().any(|a| a.partial) { tr!(lang, gpu_partial_note) } else { note })
}

pub(in crate::ui) fn container_state(lang: Lang, state: ContainerState) -> &'static str {
    match state {
        ContainerState::Unknown => tr!(lang, container_unknown),
        ContainerState::Created => tr!(lang, container_created),
        ContainerState::Running => tr!(lang, container_running),
        ContainerState::Paused => tr!(lang, container_paused),
        ContainerState::Restarting => tr!(lang, container_restarting),
        ContainerState::Removing => tr!(lang, container_removing),
        ContainerState::Exited => tr!(lang, container_exited),
        ContainerState::Dead => tr!(lang, container_dead),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_says_in_english_what_the_backend_says() {
        let en = Lang::En;
        assert_eq!((disk(en), network(en), gpu(en), no_gpu(en)), (SOURCES.disk, SOURCES.network, SOURCES.gpu, SOURCES.no_gpu));
        assert_eq!((thermal(en), thermal_hint(en), handles(en)), (SOURCES.thermal, SOURCES.thermal_hint, SOURCES.handles));
        assert_eq!(temperature_source(en, SOURCES.sensor), SOURCES.sensor);
        assert_eq!(temperature_source(Lang::De, "PawnIO"), "PawnIO", "a name");
        let word = crate::platform::swap_word();
        assert_eq!(swap(en), (word, format!("{word} in use").as_str()));
        assert_eq!(power_plan(en), crate::pro::power::scheme_words().0);
        if let Some(f) = SOURCES.hard_faults {
            assert_eq!(hard_faults(en), (f.label, format!("{} per second", f.label).as_str(), f.about));
            assert_eq!(f.pages_read.unwrap_or(tr!(en, pages_read_about)), tr!(en, pages_read_about));
        }
        for r in [GpuRead::Now, GpuRead::HeldTemps, GpuRead::Held, GpuRead::Asleep] {
            assert_eq!(gpu_read(en, r), r.note());
        }
        #[cfg(target_os = "linux")]
        assert_eq!(tr!(en, gpu_partial_note), crate::metrics::drm_clients::PARTIAL_NOTE);
    }

    #[test]
    fn a_gpu_temperature_keeps_its_name_and_source() {
        for (kind, de) in [(GpuTempKind::Gpu, "GPU"), (GpuTempKind::HotSpot, "Hotspot"), (GpuTempKind::Memory, "VRAM"), (GpuTempKind::MemoryJunction, "VRAM-Sperrschicht")] {
            let g = GpuThermal { label: format!("RTX 5070 \u{b7} {} (HWiNFO)", kind.label()), kind, c: 50.0, source: "HWiNFO", held: false };
            assert_eq!(gpu_thermal(Lang::En, &g), g.label);
            assert_eq!(gpu_thermal(Lang::De, &g), format!("RTX 5070 \u{b7} {de} (HWiNFO)"));
        }
    }

    #[test]
    fn a_container_state_has_the_words_of_the_engine() {
        for s in [ContainerState::Unknown, ContainerState::Created, ContainerState::Running, ContainerState::Paused, ContainerState::Restarting, ContainerState::Removing, ContainerState::Exited, ContainerState::Dead] {
            assert_eq!(container_state(Lang::En, s), s.label());
        }
    }

    #[test]
    fn the_note_of_the_gpus_is_about_the_one_read_in_part() {
        let mut g = GpuSample { note: Some("as the backend says it".into()), ..Default::default() };
        assert_eq!(gpu_note(Lang::De, &g), Some("as the backend says it"));
        g.adapters.push(crate::metrics::GpuAdapter { partial: true, ..Default::default() });
        assert_eq!(gpu_note(Lang::De, &g), Some(tr!(Lang::De, gpu_partial_note)));
        g.note = None;
        assert_eq!(gpu_note(Lang::De, &g), None);
    }
}
