//! What a finding says, in the language of the page (#398). [`Finding::text`], the names of the sources and the reasons why one was
//! not read are English, and programs and the model read them so (rule 226). The page says the line itself, from the rule, the
//! subject and the count, and what follows the rule's text in the English line is what was measured. What is not known here is
//! shown in English as a whole, never half in each language.

use crate::findings::{cpulimit, devices, drives, eventlog, journal, macos, quoted, udisks, Finding, Rule, SourceId, SourceState};
use crate::i18n::{label, said_in_english, Id, Label, Lang, PROGRAMS};
use crate::tr;
use std::cell::Cell;

/// What a rule says about a finding, without what was measured. `None` when the subject is not one the rule gives.
type Says = fn(Lang, &Finding) -> Option<String>;

/// Every rule of every source with its words.
static RULES: [(&Rule, Says); 38] = [
    (&eventlog::UNEXPECTED_RESTART, restart),
    (&eventlog::DISK_BAD_BLOCK, |l, f| Some(on_disk(l, f)?.map_or_else(|| tr!(l, found_a_bad_block, n = f.count), |d| tr!(l, found_bad_block, disk = d, n = f.count)))),
    (&eventlog::DISK_CONTROLLER, |l, f| Some(on_disk(l, f)?.map_or_else(|| tr!(l, found_a_controller, n = f.count), |d| tr!(l, found_controller, disk = d, n = f.count)))),
    (&eventlog::DISK_PAGING, |l, f| Some(on_disk(l, f)?.map_or_else(|| tr!(l, found_a_paging, n = f.count), |d| tr!(l, found_paging, disk = d, n = f.count)))),
    (&eventlog::DISK_RETRIED, |l, f| Some(on_disk(l, f)?.map_or_else(|| tr!(l, found_a_retried, n = f.count), |d| tr!(l, found_retried, disk = d, n = f.count)))),
    (&eventlog::DISK_REMOVED, |l, f| Some(on_disk(l, f)?.map_or_else(|| tr!(l, found_a_disk_removed, n = f.count), |d| tr!(l, found_disk_removed, disk = d, n = f.count)))),
    (&eventlog::FILE_SYSTEM, |l, f| Some(name(&f.subject).map_or_else(|| tr!(l, found_a_file_system, n = f.count), |s| tr!(l, found_file_system, name = s, n = f.count)))),
    (&eventlog::HARDWARE_ERROR, |l, f| Some(tr!(l, found_hardware, n = f.count))),
    (&eventlog::HARDWARE_CORRECTED, |l, f| Some(tr!(l, found_hardware_corrected, n = f.count))),
    (&eventlog::APP_CRASH, |l, f| Some(name(&f.subject).map_or_else(|| tr!(l, found_an_app_crash, n = f.count), |s| tr!(l, found_app_crash, name = s, n = f.count)))),
    (&eventlog::SERVICE_CRASH, service_crash),
    (&eventlog::SERVICE_START, |l, f| Some(name(&f.subject).map_or_else(|| tr!(l, found_a_service_start, n = f.count), |s| tr!(l, found_service_start, name = s, n = f.count)))),
    (&eventlog::SERVICE_FAILED, |l, f| Some(name(&f.subject).map_or_else(|| tr!(l, found_a_service_failed, n = f.count), |s| tr!(l, found_service_failed, name = s, n = f.count)))),
    (&devices::DEVICE_PROBLEM, device),
    (&drives::CRITICAL_WARNING, |l, f| Some(tr!(l, found_drive_critical, disk = disk(l, &f.subject)?))),
    (&drives::SPARE_LOW, |l, f| Some(tr!(l, found_drive_spare, disk = disk(l, &f.subject)?))),
    (&drives::MEDIA_ERRORS, |l, f| Some(tr!(l, found_drive_media, disk = disk(l, &f.subject)?))),
    (&drives::WORN, |l, f| Some(tr!(l, found_drive_worn, disk = disk(l, &f.subject)?))),
    (&drives::WORN_OUT, |l, f| Some(tr!(l, found_drive_worn_out, disk = disk(l, &f.subject)?))),
    (&udisks::FAILING, |l, f| Some(tr!(l, found_drive_failing, disk = disk(l, &f.subject)?))),
    (&udisks::AT_LIMIT, |l, f| Some(tr!(l, found_drive_at_limit, disk = disk(l, &f.subject)?))),
    (&udisks::BAD_SECTORS, |l, f| Some(tr!(l, found_drive_bad_sectors, disk = disk(l, &f.subject)?))),
    (&cpulimit::HELD, cpu),
    (&cpulimit::HELD_BY_PLAN, cpu),
    (&cpulimit::HELD_WITH_STATE, cpu),
    (&cpulimit::HELD_BY_SYSTEM, cpu),
    (&journal::IO_ERROR, |l, f| Some(tr!(l, found_kernel_io, name = name(&f.subject)?, n = f.count))),
    (&journal::FILE_SYSTEM, |l, f| Some(tr!(l, found_kernel_file_system, name = name(&f.subject)?, n = f.count))),
    (&journal::HARDWARE_ERROR, |l, f| Some(tr!(l, found_kernel_hardware, n = f.count))),
    (&journal::HARDWARE_CORRECTED, |l, f| Some(tr!(l, found_kernel_corrected, n = f.count))),
    (&journal::OUT_OF_MEMORY, |l, f| Some(tr!(l, found_out_of_memory, name = name(&f.subject)?, n = f.count))),
    (&journal::JOURNAL_UNCLEAN, |l, f| Some(tr!(l, found_journal_unclean, n = f.count))),
    (&journal::UNIT, |l, f| Some(tr!(l, found_unit_failed, name = name(&f.subject)?, n = f.count))),
    (&journal::CRASH, |l, f| Some(tr!(l, found_program_crash, name = name(&f.subject)?, n = f.count))),
    (&macos::reports::CRASH, |l, f| Some(tr!(l, found_mac_crash, name = name(&f.subject)?, n = f.count))),
    (&macos::reports::PANIC, |l, f| Some(tr!(l, found_mac_panic, n = f.count))),
    (&macos::thermal::HOT, |l, _| Some(tr!(l, found_mac_hot).into())),
    (&macos::thermal::VERY_HOT, |l, _| Some(tr!(l, found_mac_very_hot).into())),
];

/// A finding's line on the page: [`Finding::text`] in the language, or as it is.
pub(super) fn text(lang: Lang, f: &Finding) -> String {
    said(lang, f).unwrap_or_else(|| f.text.clone())
}

fn said(lang: Lang, f: &Finding) -> Option<String> {
    if lang == PROGRAMS {
        return None;
    }
    let (rule, says) = RULES.iter().find(|(r, _)| r.id == f.rule)?;
    let measured = f.text.strip_prefix(rule.text(&f.subject, f.count).as_str())?;
    let line = says(lang, f)?;
    if measured.is_empty() {
        return Some(line);
    }
    Some(tr!(lang, found_with_detail, finding = line, detail = detail(lang, measured.strip_prefix(": ")?)?))
}

/// The name in a finding's text without the quotes, which each language has its own of.
fn name(raw: &str) -> Option<String> {
    let quoted = quoted(raw);
    (!raw.is_empty()).then(|| quoted.trim_start_matches('\u{201c}').trim_end_matches('\u{201d}').to_string())
}

/// "Disk 3" or "Disk 3 (“model”)", on Linux "Disk sda".
fn disk(lang: Lang, subject: &str) -> Option<String> {
    let (number, model) = match subject.strip_prefix("Disk ")?.split_once(' ') {
        Some((number, model)) => (number, Some(model.strip_prefix("(\u{201c}")?.strip_suffix("\u{201d})")?)),
        None => (subject.strip_prefix("Disk ")?, None),
    };
    is_disk(number).then(|| match model {
        Some(model) => tr!(lang, found_disk_model, number = number, model = model),
        None => tr!(lang, found_disk, number = number),
    })
}

/// The disk of an event, if it names one.
fn on_disk(lang: Lang, f: &Finding) -> Option<Option<String>> {
    if f.subject.is_empty() { Some(None) } else { disk(lang, &f.subject).map(Some) }
}

fn restart(lang: Lang, f: &Finding) -> Option<String> {
    let n = f.count;
    Some(match f.subject.as_str() {
        "" => tr!(lang, found_unclean_restart, n = n),
        eventlog::POWER_BUTTON => tr!(lang, found_power_button, n = n),
        eventlog::BLUE_SCREEN => tr!(lang, found_blue_screen, n = n),
        s => tr!(lang, found_blue_screen_code, code = s.strip_prefix(eventlog::BLUE_SCREEN)?.strip_prefix(" (stop code ")?.strip_suffix(')')?, n = n),
    })
}

fn service_crash(lang: Lang, f: &Finding) -> Option<String> {
    let n = f.count;
    Some(match (f.subject.strip_suffix(eventlog::PER_USER), name(&f.subject)) {
        (Some(base), _) => tr!(lang, found_user_service_crash, name = name(base)?, n = n),
        (None, Some(s)) => tr!(lang, found_service_crash, name = s, n = n),
        (None, None) => tr!(lang, found_a_service_crash, n = n),
    })
}

/// The subject of a device is a sentence already, so its parts are taken from the data, when they make this subject.
fn device(lang: Lang, f: &Finding) -> Option<String> {
    let of = |key: &str| f.data.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
    let (raw, class, code, n) = (of("Name")?, of("Class")?, of("ProblemCode")?, f.count);
    let said = |lang| match (name(raw), name(class)) {
        (Some(name), Some(class)) => tr!(lang, found_device, name = name, class = class, code = code, n = n),
        (Some(name), None) => tr!(lang, found_device_no_class, name = name, code = code, n = n),
        (None, Some(class)) => tr!(lang, found_device_no_name, class = class, code = code, n = n),
        (None, None) => tr!(lang, found_device_only_code, code = code, n = n),
    };
    (said(PROGRAMS) == devices::DEVICE_PROBLEM.text(&f.subject, n)).then(|| said(lang))
}

fn cpu(lang: Lang, f: &Finding) -> Option<String> {
    match f.subject.as_str() {
        "" => Some(tr!(lang, found_cpu_held, n = f.count)),
        cpulimit::ON_BATTERY => Some(tr!(lang, found_cpu_held_battery, n = f.count)),
        _ => None,
    }
}

/// What the problem codes of a device mean, in the order of [`devices::TABLE`].
const CODES: [Label; 40] = [
    label::device_code_1, label::device_code_3, label::device_code_9, label::device_code_10, label::device_code_12, label::device_code_14, label::device_code_16, label::device_code_18, label::device_code_19, label::device_code_21,
    label::device_code_22, label::device_code_24, label::device_code_28, label::device_code_29, label::device_code_31, label::device_code_32, label::device_code_33, label::device_code_34, label::device_code_35, label::device_code_36,
    label::device_code_37, label::device_code_38, label::device_code_39, label::device_code_40, label::device_code_41, label::device_code_42, label::device_code_43, label::device_code_44, label::device_code_46, label::device_code_47,
    label::device_code_48, label::device_code_49, label::device_code_50, label::device_code_51, label::device_code_52, label::device_code_53, label::device_code_54, label::device_code_55, label::device_code_56, label::device_code_57,
];

/// What was measured, a specific sentence before a general one.
const MEASURED: &[Id] = &[
    Id::measured_plan_state, Id::measured_plan_clock, Id::measured_system_limit, Id::measured_no_cause, Id::measured_spare, Id::measured_spare_bit, Id::measured_media, Id::measured_used_up_more, Id::measured_used_up, Id::measured_used, Id::measured_at_limit, Id::measured_bad_sectors,
];

/// The critical warnings of a drive, which can come together.
const WARNINGS: &[Id] = &[Id::measured_temperature, Id::measured_reliability, Id::measured_read_only, Id::measured_backup, Id::measured_persistent, Id::measured_unknown_bit];

fn detail(lang: Lang, english: &str) -> Option<String> {
    let code = devices::TABLE.iter().position(|c| c.meaning == english);
    code.map(|i| CODES[i].show(lang).to_string()).or_else(|| find(lang, english, MEASURED)).or_else(|| each(english, "; ", |part| find(lang, part, WARNINGS)))
}

/// The parts of a list, when every one of them is known.
fn each(english: &str, between: &str, say: impl Fn(&str) -> Option<String>) -> Option<String> {
    Some(english.split(between).map(say).collect::<Option<Vec<_>>>()?.join(between))
}

/// Why a source was not read or only in part.
const REASONS: &[Id] = &[
    Id::unread_after, Id::unread_limit, Id::unread_windows_still, Id::unread_drive_still, Id::unread_windows_time, Id::unread_drive_time, Id::unread_thread, Id::unread_failed, Id::unread_log_denied, Id::unread_denied,
    Id::unread_log_time, Id::unread_log_missing, Id::unread_log_query, Id::unread_code, Id::unread_ended, Id::unread_no_devices, Id::unread_no_state, Id::unread_no_drive, Id::unread_drives, Id::unread_no_health, Id::unread_reply,
    Id::unread_sata, Id::unread_kind, Id::unread_not_asked, Id::unread_implausible, Id::unread_spare, Id::unread_media, Id::unread_cores, Id::unread_too_many, Id::unread_no_load, Id::unread_too_short, Id::unread_too_short_quiet,
    Id::unread_silent, Id::unread_paused, Id::unread_gap, Id::unread_never_busy, Id::unread_own_only, Id::unread_in_memory, Id::unread_ignored, Id::unread_no_journal, Id::unread_journal_time, Id::unread_journal_code, Id::unread_journal_start, Id::unread_udisks_none, Id::unread_udisks_time, Id::unread_udisks_never, Id::unread_udisks_old, Id::unread_udisks_empty, Id::unread_bus, Id::unread_busctl_code, Id::unread_busctl_start, Id::unread_smart_off, Id::unread_some_values, Id::unread_udisks_stale, Id::unread_busctl_old,
    Id::unread_reports_own, Id::unread_reports_all, Id::unread_log_time_mac, Id::unread_log_code, Id::unread_log_start, Id::unread_log_more, Id::unread_log_none, Id::unread_diskutil_time, Id::unread_diskutil_code, Id::unread_diskutil_start, Id::unread_mac_no_drive,
    Id::unread_disk, Id::unread_disks,
];

/// Why a source was not read, or why the read ended early, in the language or as it is.
pub(super) fn reason(lang: Lang, english: &str) -> String {
    known_reason(lang, english).unwrap_or_else(|| english.into())
}

fn known_reason(lang: Lang, english: &str) -> Option<String> {
    if lang == PROGRAMS {
        return None;
    }
    let one = |part: &str| find(lang, part, REASONS);
    // Drives are divided by a dot, what the CPU's source has to say by a semicolon.
    each(english, " \u{b7} ", |part| one(part).or_else(|| each(part, "; ", one)))
}

/// What a source looked at, as it says itself.
pub(super) fn scope(lang: Lang, english: &str) -> String {
    find(lang, english, &[Id::watched_cpu, Id::heat_normal, Id::heat_raised, Id::heat_high, Id::heat_critical]).unwrap_or_else(|| english.into())
}

/// The name of a source.
pub(super) fn source(lang: Lang, s: &SourceId) -> &'static str {
    match s.id {
        "windows-event-log/system" => tr!(lang, finds_log_system),
        "windows-event-log/application" => tr!(lang, finds_log_application),
        _ if *s == devices::SOURCE => tr!(lang, finds_devices),
        _ if *s == cpulimit::SOURCE => tr!(lang, finds_cpu),
        _ if *s == drives::SOURCE => tr!(lang, finds_drives),
        _ if *s == journal::SOURCE => tr!(lang, finds_journal),
        _ if *s == macos::reports::SOURCE => tr!(lang, finds_mac_reports),
        _ if *s == macos::log::SOURCE => tr!(lang, finds_mac_log),
        _ if *s == macos::thermal::SOURCE => tr!(lang, finds_mac_thermal),
        _ => s.name,
    }
}

/// The state of a source that was not read, as [`SourceState::text`] says it to programs.
pub(super) fn state(lang: Lang, state: &SourceState) -> String {
    match state {
        SourceState::Readable => tr!(lang, source_read).into(),
        SourceState::NotReadable(why) if why.trim().is_empty() => tr!(lang, problems_not_readable).into(),
        SourceState::NotReadable(why) => tr!(lang, source_not_readable, reason = reason(lang, why.trim())),
        SourceState::NotAvailable => tr!(lang, problems_unavailable).into(),
    }
}

/// A figure: "48", "0,1" stands for two disks.
fn is_figure(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// What tells a disk from the others: its number, or the kernel's name of it, "?" when it has none.
fn is_disk(s: &str) -> bool {
    is_figure(s) || udisks::is_kernel_name(s) || s == "?"
}

/// `english` in the language, when it is one of `ids` and each part of it is known.
fn find(lang: Lang, english: &str, ids: &[Id]) -> Option<String> {
    if lang == PROGRAMS {
        return None;
    }
    ids.iter().find_map(|&id| {
        let all_known = Cell::new(true);
        let known = |part: Option<String>, english: &str| part.unwrap_or_else(|| {
            all_known.set(false);
            english.into()
        });
        let arg = |name: &str, value: &str| match name {
            "what" | "why" => known(known_reason(lang, value), value),
            "time" | "busy" => known(length(lang, value), value),
            "number" | "numbers" => known(value.split(", ").all(is_disk).then(|| value.into()), value),
            // The system's own message.
            "error" => value.into(),
            _ => known(is_figure(value).then(|| value.into()), value),
        };
        said_in_english(lang, english, &[id], arg).filter(|_| all_known.get())
    })
}

/// A length of time: "75 seconds", "3 h 10 min".
fn length(lang: Lang, english: &str) -> Option<String> {
    find(lang, english, &[Id::measured_seconds, Id::measured_minutes, Id::watched_seconds, Id::watched_minutes, Id::watched_hours, Id::watched_hours_minutes])
}

#[cfg(test)]
#[path = "finding_words_tests.rs"]
mod tests;
