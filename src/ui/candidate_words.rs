//! The words of the Candidates view for what [`crate::pro::candidates`] says in English: the groups, the levels, why an item is
//! offered and what was left out. The rules, the saved list and what the assistant is sent keep the English, only the page says
//! it in the language (#398, rule 264). A sentence that is not known stays whole, in English: no half of a reason goes missing.

use super::disk_words;
use crate::i18n::{sentences, Lang};
use crate::pro::candidates::{GroupKind, Level};
use crate::tr;

pub(super) fn level(lang: Lang, level: Level) -> &'static str {
    match level {
        Level::SafeToRemove => tr!(lang, cand_safe),
        Level::CheckFirst => tr!(lang, cand_check),
        Level::YourDecision => tr!(lang, cand_decide),
    }
}

pub(super) fn title(lang: Lang, kind: GroupKind) -> &'static str {
    match kind {
        GroupKind::Leftovers => tr!(lang, cand_leftovers),
        GroupKind::OldInstallers => tr!(lang, cand_installers),
        GroupKind::LargeUntouched => tr!(lang, cand_large),
        GroupKind::Duplicates => tr!(lang, cand_duplicates),
    }
}

pub(super) fn detail(lang: Lang, kind: GroupKind) -> &'static str {
    match kind {
        GroupKind::Leftovers => tr!(lang, cand_leftovers_warning),
        GroupKind::OldInstallers => tr!(lang, cand_installers_detail),
        GroupKind::LargeUntouched => tr!(lang, cand_large_detail),
        GroupKind::Duplicates => tr!(lang, cand_duplicates_warning),
    }
}

/// "45 days", "14 months", "3 years" of [`crate::pro::candidates::age_text`].
fn age(lang: Lang, english: &str) -> Option<String> {
    let (n, unit) = english.split_once(' ')?;
    let n: u64 = n.parse().ok()?;
    Some(match unit {
        "day" | "days" => tr!(lang, cand_age_days, n = n),
        "month" | "months" => tr!(lang, cand_age_months, n = n),
        "year" | "years" => tr!(lang, cand_age_years, n = n),
        _ => return None,
    })
}

fn between<'a>(text: &'a str, before: &str, after: &str) -> Option<&'a str> {
    text.strip_prefix(before)?.strip_suffix(after)
}

/// Why an item is offered.
pub(super) fn reason(lang: Lang, english: &str) -> String {
    let (own, warnings) = match english.rsplit_once(". The delete check warns: ") {
        Some((own, warnings)) => (own, Some(warnings)),
        None => (english, None),
    };
    let Some(own) = leftover(lang, own).or_else(|| matched_setup(lang, own)).or_else(|| old_file(lang, own)).or_else(|| untouched(lang, own)).or_else(|| duplicate(lang, own)) else { return english.into() };
    match warnings {
        Some(all) => tr!(lang, cand_delete_check_warning, reason = own, warnings = all.split("; ").map(|w| disk_words::reason(lang, w)).collect::<Vec<_>>().join("; ")),
        None => own,
    }
}

fn leftover(lang: Lang, text: &str) -> Option<String> {
    let idle = text.strip_prefix(LEFTOVER)?;
    Some(tr!(lang, cand_leftover_warning, age = age(lang, idle)?))
}

const LEFTOVER: &str = "TMOP found no installed app, service, startup entry or running program for this folder. It does not check scheduled tasks, Store apps or other users' apps. The folder may still hold an app's data (saves, mail, keys). Nothing in it changed for ";

/// "Setup file for App, version 1. Version 2 is installed already (compared by name and version, not by publisher)".
fn matched_setup(lang: Lang, text: &str) -> Option<String> {
    let rest = between(text, "Setup file for ", " (compared by name and version, not by publisher)")?;
    if let Some(rest) = rest.strip_suffix(". The same version is installed already") {
        let (app, version) = rest.rsplit_once(", version ")?;
        return Some(tr!(lang, cand_setup_same, app = app, version = version));
    }
    let (rest, installed) = rest.strip_suffix(" is installed already")?.rsplit_once(". Version ")?;
    let (app, version) = rest.rsplit_once(", version ")?;
    Some(tr!(lang, cand_setup_older, app = app, version = version, installed = installed))
}

/// An installer, an archive or a disk image by its age, and what is known of the installed app.
fn old_file(lang: Lang, text: &str) -> Option<String> {
    let (base, note) = match text.split_once(". ") {
        Some((base, note)) => (base, Some(note)),
        None => (text, None),
    };
    let base = if let Some(a) = base.strip_prefix("Setup file not changed for ") {
        tr!(lang, cand_setup_old, age = age(lang, a)?)
    } else if let Some(a) = between(base, "Archive not changed for ", "; check that you have what you need from it") {
        tr!(lang, cand_archive_old, age = age(lang, a)?)
    } else {
        tr!(lang, cand_image_old, age = age(lang, base.strip_prefix("Disk image not changed for ")?)?)
    };
    let Some(note) = note else { return Some(base) };
    let note = if note == "Several installed apps have this name" {
        tr!(lang, cand_several_apps).to_string()
    } else if let Some(app) = note.strip_suffix(" is listed as installed, but its files were not found: this may be the only copy") {
        tr!(lang, cand_only_copy_warning, app = app)
    } else if let Some(app) = note.strip_suffix(" is installed, but not known to be for the same processor type") {
        tr!(lang, cand_other_processor, app = app)
    } else if let Some(app) = note.strip_suffix(" is installed, but TMOP can't tell whether this is the same version") {
        tr!(lang, cand_version_unclear, app = app)
    } else if let Some(rest) = between(note, "It is version ", ": TMOP can't tell whether this setup is still needed") {
        let (file, rest) = rest.split_once(", the installed ")?;
        let (app, installed) = rest.rsplit_once(" is version ")?;
        tr!(lang, cand_other_line, version = file, app = app, installed = installed)
    } else {
        let (file, rest) = between(note, "It is version ", ")")?.split_once(", newer than the installed ")?;
        let (app, installed) = rest.rsplit_once(" (version ")?;
        tr!(lang, cand_newer, version = file, app = app, installed = installed)
    };
    Some(sentences(lang, base, note))
}

fn untouched(lang: Lang, text: &str) -> Option<String> {
    let (idle, used) = text.strip_prefix("Not changed for ")?.split_once("; ")?;
    let idle = age(lang, idle)?;
    Some(match used {
        "this PC does not record when files are opened, so it may still be in use" => tr!(lang, cand_use_unrecorded_warning, age = idle),
        "when it was last opened is not known" => tr!(lang, cand_use_unknown, age = idle),
        used => match between(used, "not opened for ", " either") {
            Some(opened) => tr!(lang, cand_not_opened, age = idle, opened = age(lang, opened)?),
            None => tr!(lang, cand_last_opened_warning, age = idle, opened = age(lang, between(used, "last opened ", " ago as far as the system records it, which may be out of date")?)?),
        },
    })
}

fn duplicate(lang: Lang, text: &str) -> Option<String> {
    let rest = text.strip_prefix("Same content as ")?;
    let (rest, mark) = match rest.strip_suffix(". Only one of the two carries the mark Windows puts on downloads") {
        Some(rest) => (rest, true),
        None => (rest, false),
    };
    let (path, why) = rest.strip_suffix(')')?.rsplit_once(" (kept: ")?;
    let why = match why {
        "the only copy" => tr!(lang, cand_kept_only),
        "it is outside Downloads and temp folders" => tr!(lang, cand_kept_place),
        "it is the oldest copy" => tr!(lang, cand_kept_oldest),
        "it has the shortest path" => tr!(lang, cand_kept_shortest),
        "it comes first in alphabetical order" => tr!(lang, cand_kept_first),
        _ => return None,
    };
    let same = tr!(lang, cand_same_content, path = path, why = why);
    Some(if mark { sentences(lang, same, tr!(lang, cand_one_mark)) } else { same })
}

/// What the last look before a removal says of a candidate that stays ([`crate::pro::candidates::live`]).
pub(super) fn last_look(lang: Lang, english: &str) -> Option<String> {
    let known = match english {
        "the installed app it belongs to changed since the scan; scan again" => tr!(lang, cand_app_changed),
        "part of it could not be read" => tr!(lang, cand_part_unread),
        "not known from the scan; scan again" => tr!(lang, cand_unknown_size),
        "changed since the comparison, so it stays" => tr!(lang, cand_changed_compared),
        "a shared or generic folder name" => tr!(lang, cand_shared_name),
        "an app data base folder" => tr!(lang, cand_base_folder),
        "it holds keys, mail, saves, licences or documents" => tr!(lang, cand_keeps_data),
        "no file with a date" => tr!(lang, cand_no_date),
        "its creation time is not known" => tr!(lang, cand_no_creation),
        "created or changed recently" => tr!(lang, cand_recent),
        "too small to list" => tr!(lang, cand_small),
        _ => "",
    };
    if !known.is_empty() {
        return Some(known.into());
    }
    if let Some(why) = between(english, "changed since the scan; scan again (", ")") {
        return Some(tr!(lang, cand_changed_because, why = last_look(lang, why).unwrap_or_else(|| why.into())));
    }
    if let Some(path) = between(english, "the copy to keep is gone (", "), so this one stays") {
        return Some(tr!(lang, cand_kept_gone, path = path));
    }
    if let Some(path) = between(english, "the copy to keep changed since the comparison (", "), so this one stays") {
        return Some(tr!(lang, cand_kept_changed, path = path));
    }
    if let Some(what) = english.strip_prefix("used by ") {
        return Some(tr!(lang, cand_used_by, what = what));
    }
    english.strip_prefix("may belong to ").map(|app| tr!(lang, cand_belongs_to, app = app)).or_else(|| known_note(lang, english))
}

/// What a group says of itself: why it could not be worked out, or what was left out.
pub(super) fn note(lang: Lang, english: &str) -> String {
    known_note(lang, english).unwrap_or_else(|| english.into())
}

fn known_note(lang: Lang, english: &str) -> Option<String> {
    let known = match english {
        "Not available on this system yet" => tr!(lang, cand_not_available),
        "The app data folders are not inside the scanned folder" => tr!(lang, cand_no_app_data),
        "Downloads and the Desktop are not inside the scanned folder" => tr!(lang, cand_no_downloads),
        "Run a scan first" => tr!(lang, clean_scan_first),
        "the duplicate search stopped" => tr!(lang, cand_search_stopped),
        "the duplicate search stopped unexpectedly" => tr!(lang, cand_search_failed),
        _ => "",
    };
    if !known.is_empty() {
        return Some(known.into());
    }
    if let Some(e) = english.strip_prefix("The installed apps could not be read: ") {
        return Some(tr!(lang, cand_apps_unread, error = e));
    }
    if let Some(e) = english.strip_prefix("could not start: ") {
        return Some(tr!(lang, cand_not_started, error = e));
    }
    if let Some(lists) = between(english, "Could not read: ", ". Without it TMOP can't tell what is left over") {
        return Some(tr!(lang, cand_lists_unread, lists = lists));
    }
    if let Some(n) = english.strip_suffix(" folder could not be read").or_else(|| english.strip_suffix(" folders could not be read")).and_then(|n| n.parse::<u64>().ok()) {
        return Some(tr!(lang, cand_folders_unread, n = n));
    }
    if let Some(rest) = english.strip_prefix("Only the biggest ") {
        let (count, rest) = rest.split_once(" are listed")?;
        let first = tr!(lang, cand_only_biggest, count = count);
        return Some(match rest.strip_prefix(". ") {
            Some(rest) => sentences(lang, first, known_note(lang, rest)?),
            None => first,
        });
    }
    if let Some(what) = english.strip_prefix("Not compared: ") {
        return Some(tr!(lang, cand_not_compared, what = left_out(lang, what)?));
    }
    let what = english.strip_prefix("Not looked at: ")?;
    // Files in program folders, then a sentence about the folders.
    Some(match what.split_once(". ") {
        Some((what, rest)) => sentences(lang, tr!(lang, cand_not_looked_at, what = left_out(lang, what)?), known_note(lang, rest)?),
        None => tr!(lang, cand_not_looked_at, what = left_out(lang, what)?),
    })
}

/// "cloud or offline files (12), files under 1 MB" of [`crate::pro::candidates::dupes::Skips::text`]. A name in it can have a comma.
fn left_out(lang: Lang, english: &str) -> Option<String> {
    let names = [
        ("cloud or offline files", tr!(lang, cand_skip_cloud)),
        ("hidden files", tr!(lang, cand_skip_hidden)),
        ("programs and files in program folders", tr!(lang, cand_skip_programs)),
        ("files in program folders", tr!(lang, cand_skip_in_programs)),
        ("keys, wallets, password databases and mail stores", tr!(lang, cand_skip_sensitive)),
        ("files that could not be read", tr!(lang, cand_skip_unread)),
        ("files changed since the scan", tr!(lang, cand_skip_changed)),
        ("protected files", tr!(lang, cand_skip_protected)),
        ("files with extra data streams", tr!(lang, cand_skip_streams)),
        ("other names of the same file", tr!(lang, cand_skip_links)),
        ("folders that could not be read", tr!(lang, cand_skip_folders)),
        ("files under 1 MB", tr!(lang, cand_skip_small)),
    ];
    let mut out = Vec::new();
    let mut rest = english;
    while !rest.is_empty() {
        let (name, word) = names.iter().find(|(name, _)| rest.starts_with(name))?;
        rest = &rest[name.len()..];
        let count = match rest.strip_prefix(" (").and_then(|r| r.split_once(')')) {
            Some((n, after)) if n.parse::<u64>().is_ok() => {
                rest = after;
                format!(" ({n})")
            }
            _ => String::new(),
        };
        out.push(format!("{word}{count}"));
        rest = if rest.is_empty() { rest } else { rest.strip_prefix(", ")? };
    }
    Some(out.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pro::candidates::dupes::Skips;
    use crate::pro::candidates::{age_text, installer_call, untouched_call, AccessClock, AppRef, NOT_AVAILABLE};
    use std::time::{Duration, SystemTime};

    const NOW: Duration = Duration::from_secs(1 << 31);

    fn ago(days: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + NOW - Duration::from_secs(days * 86_400)
    }

    /// English back as it was, and nothing of it left where the text is marked.
    fn known(say: fn(Lang, &str) -> String, english: &str) {
        assert_eq!(say(Lang::En, english), english);
        let marked = say(Lang::Marked, english);
        assert!(marked.starts_with('\u{ab}'), "{english:?} has no text");
        assert_ne!(say(Lang::De, english), english);
    }

    /// What the rules themselves make, not copies of their sentences.
    #[test]
    fn the_reasons_of_the_rules_have_words() {
        let app = |name: &str, version: &str| AppRef { name: name.into(), version: version.into(), home: vec!["app".into()], ..Default::default() };
        let apps = [app("Example Photo Studio", "2.0.0")];
        let now = ago(0);
        let mut seen = std::collections::HashSet::new();
        for file in ["example-photo-studio-setup-1.0.0.exe", "example-photo-studio-setup-2.0.0.exe", "example-photo-studio-setup-3.0.0.exe", "example-photo-studio-setup.exe", "example-photo-studio-setup-2.0.0-arm64.exe", "other-setup.exe", "a.zip", "a.iso"] {
            for days in [45, 200, 1200] {
                for there in [true, false] {
                    if let Some((_, why)) = installer_call(file, Some(ago(days)), now, Some(&apps), &|_| there) {
                        known(reason, &why);
                        seen.insert(why);
                    }
                }
            }
        }
        assert!(seen.len() > 8, "{seen:?}");
        for (opened, clock) in [(Some(ago(500)), AccessClock::Kept), (Some(ago(500)), AccessClock::Off), (Some(ago(500)), AccessClock::Unknown), (None, AccessClock::Kept)] {
            let (_, why) = untouched_call(1 << 30, Some(ago(800)), opened, clock, now).unwrap();
            known(reason, &why);
            known(reason, &format!("{why}. The delete check warns: virtual machine disk; password database"));
        }
    }

    #[test]
    fn the_other_reasons_have_words() {
        for tail in [
            "Several installed apps have this name", "App 1.2 is listed as installed, but its files were not found: this may be the only copy", "It is version 3.1, newer than the installed App (x64) (version 2.0)",
            "It is version 3.1, the installed App is version 2.0: TMOP can't tell whether this setup is still needed", "App is installed, but not known to be for the same processor type", "App is installed, but TMOP can't tell whether this is the same version",
        ] {
            known(reason, &format!("Setup file not changed for 7 months. {tail}"));
        }
        known(reason, &format!("{LEFTOVER}{}", age_text(400)));
        // The sentence is the one of the rules.
        assert!(include_str!("../pro/candidates.rs").contains(LEFTOVER));
        for why in ["the only copy", "it is outside Downloads and temp folders", "it is the oldest copy", "it has the shortest path", "it comes first in alphabetical order"] {
            assert!(include_str!("../pro/candidates/dupes.rs").contains(why));
            known(reason, &format!("Same content as C:\\a (kept: b)\\c.zip (kept: {why})"));
            known(reason, &format!("Same content as C:\\c.zip (kept: {why}). Only one of the two carries the mark Windows puts on downloads"));
        }
        let german = reason(Lang::De, "Same content as C:\\c.zip (kept: it is the oldest copy). The delete check warns: mail store");
        assert_eq!(german, "Gleicher Inhalt wie C:\\c.zip (bleibt: \u{e4}lteste Kopie). Die L\u{f6}schpr\u{fc}fung warnt: E-Mail-Speicher");
        // Not known: whole and in English.
        assert_eq!(reason(Lang::Marked, "Not changed for ages; who knows"), "Not changed for ages; who knows");
    }

    #[test]
    fn what_was_left_out_has_words() {
        let all = Skips { cloud: 1, hidden: 2, small: 3, program: 4, sensitive: 5, unreadable: 6, extra_data: 7, hard_link: 8, blocked: 9, changed: 10, folders: 11 };
        let skipped = all.text();
        let folders = "3 folders could not be read";
        for text in [
            NOT_AVAILABLE.to_string(), format!("Not compared: {skipped}"), format!("Not looked at: {skipped}"), "Not looked at: files in program folders (3)".into(), format!("Not looked at: files in program folders (3). {folders}"),
            "Only the biggest 200 are listed".into(), format!("Only the biggest 200 are listed. Not looked at: {skipped}"), "1 folder could not be read".into(), folders.into(), "Run a scan first".into(),
            "The app data folders are not inside the scanned folder".into(), "Downloads and the Desktop are not inside the scanned folder".into(), "The installed apps could not be read: x".into(), "Could not read: drivers (x). Without it TMOP can't tell what is left over".into(),
            "the duplicate search stopped".into(), "the duplicate search stopped unexpectedly".into(), "could not start: x".into(),
        ] {
            known(note, &text);
        }
        for n in 1..=11 {
            assert!(note(Lang::De, &format!("Not compared: {skipped}")).contains(&format!("({n})")) || n == 3, "the count {n} is missing");
        }
        assert_eq!(note(Lang::Marked, "Not looked at: something new (3)"), "Not looked at: something new (3)");
    }

    /// Every fixed answer of the last look, read from its source, and those with a name.
    #[test]
    fn the_last_look_has_words() {
        let mut seen = 0;
        for source in [include_str!("../pro/candidates/live.rs"), include_str!("../pro/candidates/dupes.rs"), include_str!("../pro/candidates.rs").split("pub fn leftover_call").nth(1).unwrap().split("\n}\n").next().unwrap()] {
            for rest in source.split("Err(\"").skip(1) {
                known(disk_words::reason, rest.split('"').next().unwrap());
                seen += 1;
            }
        }
        assert!(seen > 10, "{seen}");
        for why in ["the copy to keep is gone (C:\\a (b).zip), so this one stays", "the copy to keep changed since the comparison (C:\\a.zip), so this one stays", "changed since the scan; scan again (used by service or driver x)", "may belong to App"] {
            known(disk_words::reason, why);
        }
    }

    #[test]
    fn levels_and_groups_keep_their_english() {
        for l in [Level::SafeToRemove, Level::CheckFirst, Level::YourDecision] {
            assert_eq!(level(Lang::En, l), l.label());
        }
        for k in GroupKind::ALL {
            assert_eq!((title(Lang::En, k), detail(Lang::En, k)), (k.title(), k.detail()));
        }
        assert_eq!([Level::SafeToRemove, Level::CheckFirst, Level::YourDecision].map(|l| level(Lang::De, l)), ["Unbedenklich entfernbar", "Erst pr\u{fc}fen", "Eigene Entscheidung"]);
    }
}
