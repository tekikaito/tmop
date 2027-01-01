//! The mechanism on made-up tables and files, and the real language files.

use super::file::{arguments, marks, split, Part};
use super::*;
use crate::{tr, tr_pieces};
use std::collections::BTreeSet;
use Mistake::*;

const ONE_OTHER: &[Form] = &[Form::One, Form::Other];

/// A table of one text of each kind.
const T: &[Entry] = &[
    Entry { key: "plain", args: &[], english: &["Plain"], warning: false },
    Entry { key: "named", args: &["app", "size"], english: &["{app} holds {size}"], warning: false },
    Entry { key: "things", args: &["app", "n"], english: &["{app}: {n} thing", "{app}: {n} things"], warning: false },
    Entry { key: "ask", args: &["name"], english: &["Delete {name}?"], warning: true },
    Entry { key: "verdict", args: &[], english: &["All *good*."], warning: false },
    Entry { key: "move", args: &["bin", "n"], english: &["Move *this item* to {bin}?", "Move *{n} items* to {bin}?"], warning: false },
];

/// `file` with the fingerprints of the texts in `T`, where a name has none. A question has its English text instead.
fn stamped(file: &str) -> String {
    stamp(file, T)
}

/// Writes the missing fingerprints into a language file; one that is there stays, so an outdated one is still found.
fn stamp(file: &str, table: &[Entry]) -> String {
    let line = |l: &str| {
        let (name, text) = l.split_once('=')?;
        let key = name.trim().trim_start_matches('\u{feff}').split('.').next()?;
        let e = table.iter().find(|e| e.key == key && !e.warning && !name.contains('#'))?;
        Some(format!("{} #{} ={text}", name.trim_end(), fingerprint(e.english)))
    };
    file.split_inclusive('\n').map(|l| line(l).unwrap_or_else(|| l.to_string())).collect()
}

fn read(file: &str) -> Catalog {
    Catalog::read(&stamped(file), T, ONE_OTHER)
}

fn at(key: &str) -> usize {
    T.iter().position(|e| e.key == key).unwrap()
}

/// The mistakes of `file` as (line, name, mistake).
fn mistakes(file: &str) -> Vec<(usize, String, Mistake)> {
    read(file).problems.into_iter().map(|p| (p.line, p.key, p.mistake)).collect()
}

/// `key` with `args` and `count` from `file`.
fn show(file: &str, forms: &[Form], key: &str, args: Vec<(&'static str, String)>, count: Option<u64>) -> String {
    joined(pieces(file, forms, key, args, count))
}

fn pieces(file: &str, forms: &[Form], key: &str, args: Vec<(&'static str, String)>, count: Option<u64>) -> Vec<Piece> {
    let c = Catalog::read(&stamped(file), T, forms);
    fill(Lang::De, template(Lang::De, Some(&c), &T[at(key)], at(key), count), args)
}

const WHOLE: &str = "\u{feff}# A comment\r\n\r\nplain = Einfach\r\n  named =   {size} bei {app}  \r\nthings.one = {app}: {n} Ding\nthings.other = {app}: {n} Dinge\nask.en = Delete {name}?\nask = {name} l\u{f6}schen?\nverdict = Alles *gut*.\nmove.one = *Dieses* in {bin}?\nmove.other = *{n}* in {bin}?\n";

#[test]
fn a_whole_file_is_read() {
    let c = read(WHOLE);
    assert_eq!((&c.problems, &c.missing, &c.outdated, &c.changed), (&vec![], &vec![], &vec![], &vec![]));
    assert_eq!(c.forms_of(at("plain")).unwrap(), ["Einfach"]);
    assert_eq!(c.forms_of(at("named")).unwrap(), ["{size} bei {app}"]);
    assert_eq!(c.forms_of(at("things")).unwrap(), ["{app}: {n} Ding", "{app}: {n} Dinge"]);
    assert_eq!(c.forms_of(at("ask")).unwrap(), ["{name} l\u{f6}schen?"]);
    assert_eq!(read("plain = a = b\\nc \\\\ d").forms_of(0).unwrap(), ["a = b\nc \\ d"], "only the first = divides, and the two escapes");
}

/// Rule 224: every mistake is found, with its line, and the text is then shown in English.
#[test]
fn every_mistake_is_found_and_shown_in_english() {
    for (file, want) in [
        ("plain Einfach", vec![(1, "plain Einfach", Syntax)]),
        ("= Einfach", vec![(1, "= Einfach", Syntax)]),
        ("# x\nplane = Einfach", vec![(2, "plane", UnknownKey)]),
        ("plain = a\n\nplain = b", vec![(3, "plain", Duplicate)]),
        ("things.one = {app} {n}\nthings.other = {app} {n}\nthings.one = {app} {n}", vec![(3, "things.one", Duplicate)]),
        ("plain =", vec![(1, "plain", Empty)]),
        ("plain = a\\tb", vec![(1, "plain", Escape)]),
        ("plain = a\\", vec![(1, "plain", Escape)]),
        ("named = {app {size}", vec![(1, "named", Braces)]),
        ("named = {app} {size} }", vec![(1, "named", Braces)]),
        ("named = {app} {}", vec![(1, "named", Braces)]),
        ("named = {app} {size:3}", vec![(1, "named", Braces)]),
        ("named = {app}", vec![(1, "named", Placeholders)]),
        ("named = {app} {size} {rate}", vec![(1, "named", Placeholders)]),
        ("named = {app} {sise}", vec![(1, "named", Placeholders)]),
        ("plain = {app}", vec![(1, "plain", Placeholders)]),
        ("things.one = {n}: ein Ding\nthings.other = {app}: {n}", vec![(1, "things", Placeholders)]),
        ("things.one = {app}: ein Ding\nthings.other = {app}: Dinge", vec![(2, "things", Placeholders)]),
        ("plain = a} b", vec![(1, "plain", Braces)]),
        ("verdict = Alles gut.", vec![(1, "verdict", Mark)]),
        ("verdict = Alles *gut.", vec![(1, "verdict", Mark)]),
        ("plain = *a*", vec![(1, "plain", Mark)]),
        ("verdict = Alles **gut**.", vec![(1, "verdict", Mark)]),
        ("verdict = *a* *b*", vec![(1, "verdict", Mark)]),
        ("plain.one = a", vec![(1, "plain", WrongForm)]),
        ("plain.many = a", vec![(1, "plain.many", WrongForm)]),
        ("things = {app} {n}", vec![(1, "things", WrongForm)]),
        ("things.one = {app} {n}", vec![(1, "things", WrongForm)]),
        ("\nthings.other = {app} {n}", vec![(2, "things", WrongForm)]),
        ("ask = {name}?", vec![(1, "ask", Source)]),
        ("plain = a\nplain.en = Plain", vec![(2, "plain", Source)]),
    ] {
        let want: Vec<(usize, String, Mistake)> = want.into_iter().map(|(l, k, m)| (l, k.to_string(), m)).collect();
        assert_eq!(mistakes(file), want, "{file:?}");
        // A repeated name leaves the first text; every other mistake leaves none.
        if want[0].2 != Duplicate {
            let c = read(file);
            assert!((0..T.len()).all(|i| c.forms_of(i).is_none()), "{file:?}");
        }
    }
    // The fingerprint: missing, and on a question.
    for (file, key) in [("plain = a", "plain"), ("ask.en = Delete {name}?\nask #1234 = {name}?", "ask")] {
        let c = Catalog::read(file, T, ONE_OTHER);
        assert_eq!((c.problems.len(), c.problems[0].mistake, c.forms_of(at(key))), (1, Fingerprint, None), "{file:?}");
    }
    // One wrong text does not take the others with it.
    let c = read("plain = {x}\nnamed = {app} {size}");
    assert_eq!((c.forms_of(at("plain")), c.forms_of(at("named")).is_some()), (None, true));
}

/// Rule 224: a text that is not there is the English one, in the form of the English count.
#[test]
fn a_missing_text_is_english() {
    let args = |n: u64| vec![("app", "Mail".to_string()), ("n", n.to_string())];
    assert_eq!(show("", ONE_OTHER, "plain", vec![], None), "Plain");
    assert_eq!(show("", ONE_OTHER, "things", args(1), Some(1)), "Mail: 1 thing");
    assert_eq!(show("things.one = {app} {n}", ONE_OTHER, "things", args(1), Some(1)), "Mail: 1 thing", "half a text is none");
    // Also in a language whose forms are not the English ones.
    assert_eq!(show("", &[Form::Other], "things", args(2), Some(2)), "Mail: 2 things");
    assert_eq!(read("plain = a").missing, ["named", "things", "ask", "verdict", "move"]);
    assert_eq!(read("plain =").missing, ["named", "things", "ask", "verdict", "move"], "an empty one is a mistake, not a gap");
}

/// Rule 225: a question before deleting whose English text changed is shown in the new English.
#[test]
fn an_outdated_question_is_not_shown() {
    let old = read("ask.en = Remove {name}?\nask = {name} entfernen?");
    assert_eq!((old.outdated.as_slice(), old.forms_of(at("ask")), old.problems.len()), (&["ask"][..], None, 0));
    assert_eq!(show("ask.en = Remove {name}?\nask = {name} entfernen?", ONE_OTHER, "ask", vec![("name", "x".into())], None), "Delete x?");
    assert_eq!(show(WHOLE, ONE_OTHER, "ask", vec![("name", "x".into())], None), "x l\u{f6}schen?");
}

/// The same with the real texts: when only the English of a warning changes, its translation is not shown, and that of an ordinary
/// text is.
#[test]
fn no_real_warning_outlives_its_english() {
    [Lang::De, Lang::ZhCn].into_iter().for_each(warnings_follow_their_english);
}

fn warnings_follow_their_english(lang: Lang) {
    let file = lang.file().unwrap();
    let mut seen = 0;
    for e in TABLE {
        let changed: Vec<&'static str> = e.english.iter().map(|t| &*format!("{t} Now it says more.").leak()).collect();
        let table = [Entry { key: e.key, args: e.args, english: changed.leak(), warning: e.warning }];
        let lines: String = file.lines().filter(|l| l.split([' ', '.', '=']).next() == Some(e.key)).map(|l| format!("{l}\n")).collect();
        let c = Catalog::read(&lines, &table, lang.forms());
        assert_eq!(c.problems, [], "{}", e.key);
        assert_eq!((c.forms_of(0).is_none(), c.outdated.len(), c.changed.len()), if e.warning { (true, 1, 0) } else { (false, 0, 1) }, "{}", e.key);
        if e.warning {
            // What the page shows then: the new English.
            let shown = template(lang, Some(&c), &table[0], 0, (e.english.len() == 2).then_some(2));
            assert!(shown.ends_with("Now it says more."), "{}: {shown}", e.key);
            seen += 1;
        }
    }
    assert!(seen > 60, "only {seen} warnings");
}

#[test]
fn a_language_can_have_one_form() {
    let c = Catalog::read(&stamped("things.other = {n} {app}"), T, &[Form::Other]);
    assert_eq!((c.problems.len(), c.forms_of(at("things")).unwrap()), (0, &["{n} {app}".to_string()][..]));
    let c = Catalog::read(&stamped("things.one = {n} {app}\nthings.other = {n} {app}"), T, &[Form::Other]);
    assert_eq!(c.problems[0].mistake, WrongForm, "a form the language does not have");
}

/// The words of an argument are not read as placeholders.
#[test]
fn arguments_go_in_as_they_are() {
    let args = vec![("app", "{size} *x* \\n".to_string()), ("size", "1 GB".to_string())];
    assert_eq!(show("named = {size}, {app}, {size}", ONE_OTHER, "named", args, None), "1 GB, {size} *x* \\n, 1 GB");
    assert_eq!(split("a{b}c"), Some(vec![Part::Words("a"), Part::Arg("b"), Part::Words("c")]));
    assert_eq!((split(""), split("{a}")), (Some(vec![]), Some(vec![Part::Arg("a")])));
}

/// Rule 263: the mark is read from the text, so a name with asterisks (or braces) in it changes nothing.
#[test]
fn a_marked_part() {
    let args = |n: u64| vec![("bin", "*Papier*{n}".to_string()), ("n", n.to_string())];
    let shown = |n| with_mark(pieces(WHOLE, ONE_OTHER, "move", args(n), Some(n)));
    assert_eq!(shown(1), ("Dieses in *Papier*{n}?".into(), "Dieses".into()), "the text for 1 can do without the number");
    assert_eq!(shown(7), ("7 in *Papier*{n}?".into(), "7".into()));
    assert_eq!(with_mark(pieces("", ONE_OTHER, "move", args(7), Some(7))), ("Move 7 items to *Papier*{n}?".into(), "7 items".into()), "in English too");
    assert_eq!(with_mark(tr_pieces!(Lang::De, health_memory_full)), ("Der Arbeitsspeicher ist fast voll.".into(), "fast voll".into()));
    assert_eq!((tr!(Lang::De, health_memory_full), tr!(Lang::En, health_memory_full)), ("Der Arbeitsspeicher ist fast voll.", "Memory is almost full."), "no asterisks in a plain text");
    let (text, part) = with_mark(tr_pieces!(Lang::En, clean_up_question, size = "*1* GB", n = 2u64));
    assert_eq!((text.as_str(), part.as_str()), ("Clean up *1* GB in 2 categories?", "*1* GB"));
}

#[test]
fn a_brace_can_be_written() {
    assert_eq!(show("plain = a {{b}} c", ONE_OTHER, "plain", vec![], None), "a {b} c");
    assert_eq!(pieces("plain = a {{b}} c", ONE_OTHER, "plain", vec![], None).len(), 1, "still one piece");
    assert_eq!(arguments(&split("{{app}} {app}").unwrap()), BTreeSet::from(["app"]));
    assert!(split("{{app}").is_none());
}

/// Rule 225: the fingerprint tells when the English text of an ordinary text has changed. The translation still shows.
#[test]
fn a_changed_english_text_is_reported() {
    let was = fingerprint(&["Old"]);
    let c = Catalog::read(&stamped(&format!("plain #{was} = Einfach\nverdict = Alles *gut*.")), T, ONE_OTHER);
    assert_eq!((c.changed.as_slice(), c.problems.len(), c.forms_of(at("plain")).unwrap()), (&["plain"][..], 0, &["Einfach".to_string()][..]));
    // One of two forms is enough, and the forms are told apart.
    let c = Catalog::read(&stamped(&format!("things.one #{was} = {{app}} {{n}}\nthings.other = {{app}} {{n}}")), T, ONE_OTHER);
    assert_eq!(c.changed, ["things"]);
    assert_eq!(fingerprint(&["Old"]).len(), 4);
    assert_ne!(fingerprint(&["ab", "c"]), fingerprint(&["a", "bc"]));
}

/// A text without arguments is not put together anew for each frame.
#[test]
fn a_plain_text_is_made_once() {
    for lang in [Lang::En, Lang::De, Lang::ZhCn, Lang::Marked] {
        assert!(std::ptr::eq(tr!(lang, cancel), label::cancel.show(lang)), "{lang:?}");
    }
    assert_eq!(label::cancel.show(Lang::Marked), "\u{ab}Cancel\u{bb}");
    assert_eq!(tr!(Lang::Marked, doing_end, app = "Mail"), "\u{ab}End Mail\u{2026}\u{bb}");
    assert!(!Lang::ALL.contains(&Lang::Marked) && Lang::of_setting("", Lang::De) == Lang::En);
}

#[test]
fn texts_of_both_languages() {
    assert_eq!((tr!(Lang::En, cancel), tr!(Lang::De, cancel)), ("Cancel", "Abbrechen"));
    assert_eq!([0u64, 1, 2, 1000].map(|n| tr!(Lang::En, processes, n = n)), ["0 processes", "1 process", "2 processes", "1000 processes"]);
    assert_eq!([0u64, 1, 2].map(|n| tr!(Lang::De, processes, n = n)), ["0 Prozesse", "1 Prozess", "2 Prozesse"]);
    // The order of the sentence is the language's own; an argument is still known by its name.
    let piece = |text: &str, arg| Piece { text: text.into(), arg, mark: false };
    assert_eq!(tr_pieces!(Lang::De, doing_see, app = "Mail"), [piece("Prozesse von ", None), piece("Mail", Some("app")), piece(" anzeigen", None)]);
    assert_eq!(tr_pieces!(Lang::En, doing_see, app = "Mail"), [piece("See ", None), piece("Mail", Some("app")), piece("'s processes", None)]);
}

/// Rules 223 and 224: the English table, and every language file against it. A gap in German is written down here with its
/// reason, so that none comes by accident.
#[test]
fn the_language_files_have_no_mistakes() {
    const GERMAN_GAPS: &[&str] = &[];
    // Texts somebody decides by before something is deleted, ended or replaced, whose names say something else.
    const WARNINGS: &[&str] = &[
        "goes_to_bin", "goes_to_bin_later", "dest_bin", "items_moved", "recent_restorable", "recent_part", "recent_for_good", "clean_old_downloads_windows_detail", "clean_old_downloads_detail", "clean_dev_artifacts_windows_detail", "clean_dev_artifacts_detail",
        "del_icloud", "del_cloud", "del_bin_off_advice", "del_bin_large_advice", "del_bad_end_advice", "cand_safe",
        "taskmgr_confirm", "taskmgr_confirm_copy", "taskmgr_confirm_admin", "taskmgr_confirm_foreign", "taskmgr_confirm_other", "taskmgr_risk_downloads", "taskmgr_risk_temporary", "taskmgr_risk_removable",
        "key_in_the_open", "assistant_never_sent", "privacy_numbers_what", "privacy_names_what", "privacy_paths_what", "address_on_this_pc", "badge_leaves", "end_all", "end_only", "svc_stop_button", "svc_restart_button", "address_in_your_network", "address_on_the_internet", "updates_source_default", "updates_source_fork", "key_would_be_open", "keep_list_hint",
        "docker_remove_dots", "docker_down_dots", "docker_prune_stopped_dots", "docker_prune_dangling_dots", "docker_prune_unused_dots", "docker_prune_dots", "docker_remove_anonymous", "docker_force", "docker_remove_container", "docker_remove_image", "docker_remove_volume", "docker_remove_network", "docker_down_stack", "docker_remove_volumes", "docker_prune_containers", "docker_prune_dangling", "docker_prune_images", "docker_prune_volumes", "docker_prune_networks", "docker_prune_cache", "docker_prune", "docker_down", "engine_remove_dots",
        // What a button ends, and that a value is not a current one.
        "end_process", "gpu_held", "header_gpu_held", "popout_gpu_held", "gpu_held_note",
    ];
    // What only such a text says.
    const SAYS: &[&str] = &["permanently", "for good", "cannot be undone", "is lost", "permanent delete", "can be restored", "goes to the recycle bin", "goes to the trash", "go to the {bin} and", "moved to the {bin}", "removes it from", "removes them", "safe to remove", "if it is deleted", "before moving or deleting", "this replaces"];
    let mut keys = BTreeSet::new();
    for e in TABLE {
        assert!(keys.insert(e.key), "{} is there twice", e.key);
        let args: BTreeSet<&str> = e.args.iter().copied().collect();
        for text in e.english {
            let parts = split(text).unwrap_or_else(|| panic!("{}: {text}", e.key));
            // The compiler checked the names; here that the reader of the files sees the same.
            assert!(arguments(&parts).is_subset(&args), "{}: {text}", e.key);
            assert!(!text.trim().is_empty() && text.trim() == *text, "{}: {text:?}", e.key);
            assert!(marks(&parts).is_some() && marks(&parts) == marks(&split(e.english[0]).unwrap()), "{}: one part is highlighted, or none", e.key);
        }
        assert_eq!(e.english.len() == 2, e.args.last() == Some(&"n"), "{}: a count is named n", e.key);
        // Rule 225: a question or warning is one by its name or is in the list, and what asks or warns before something is lost is one.
        let named = e.key.ends_with("_question") || e.key.ends_with("_warning") || WARNINGS.contains(&e.key);
        assert_eq!(e.warning, named, "{}: @warning belongs to the names that end in _question or _warning, and to the ones in WARNINGS", e.key);
        let deletes = |t: &str| {
            let t = t.to_lowercase();
            let verb = ["delete", "remove", "move", "clean up", "end", "stop", "prune", "discard"].iter().any(|v| t.split(|c: char| !c.is_alphabetic()).any(|w| *v == w) || (v.contains(' ') && t.contains(v)));
            (t.ends_with('?') && verb) || SAYS.iter().any(|w| t.contains(w))
        };
        assert!(named || !e.english.iter().any(|t| deletes(t)), "{} asks or warns before something is lost: name it _question or _warning, or put it into WARNINGS, and mark it", e.key);
    }
    assert!(WARNINGS.iter().all(|w| keys.contains(w)), "one in WARNINGS is gone");
    for lang in Lang::ALL {
        let Some(file) = lang.file() else { continue };
        let c = Catalog::read(file, TABLE, lang.forms());
        let expected = stamp(file, TABLE);
        let unstamped: Vec<&str> = expected.lines().filter(|l| !file.contains(l)).collect();
        assert!(unstamped.is_empty(), "{lang:?}: new texts without a fingerprint; cargo test --lib write_fingerprints -- --ignored writes them:\n{}", unstamped.join("\n"));
        assert_eq!(c.problems, [], "{lang:?}");
        let changed: Vec<String> = c.changed.iter().map(|k| TABLE.iter().find(|e| e.key == *k).unwrap()).map(|e| format!("{} #{}: {:?}", e.key, fingerprint(e.english), e.english)).collect();
        assert!(changed.is_empty(), "{lang:?}: the English text changed. Does the translation still fit? Then write the new fingerprint:\n{}", changed.join("\n"));
        let gaps: Vec<&str> = c.missing.iter().chain(&c.outdated).copied().collect();
        match lang {
            Lang::De => assert_eq!(gaps, GERMAN_GAPS, "write the German text, or the gap into this test"),
            // A release may ship with gaps here, and the English text shows. A question before something is lost is no such gap.
            Lang::ZhCn => assert!(c.missing.len() * 10 < TABLE.len() && !gaps.iter().any(|k| TABLE.iter().any(|e| e.key == *k && e.warning)), "{gaps:?}"),
            Lang::En | Lang::Marked => unreachable!("no file"),
        }
    }
}

/// Not a test: writes the fingerprints of new texts into the language files. An outdated one stays as it is.
#[test]
#[ignore = "writes the language files"]
fn write_fingerprints() {
    for lang in Lang::ALL {
        let Some(file) = lang.file() else { continue };
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/i18n").join(format!("{}.txt", lang.id()));
        std::fs::write(path, stamp(file, TABLE)).unwrap();
    }
}

/// The words agreed on in docs/translating/german-glossary.md that are easy to get wrong.
#[test]
fn german_keeps_to_its_glossary() {
    // "du" and "Sie" in all their forms. Not "ihr", "ihre", "ihnen" and "sie" in small letters: "the app and its memory".
    const ADDRESS: &[&str] = &["Sie", "Ihnen", "Ihr", "Ihre", "Ihrem", "Ihren", "Ihrer", "Ihres", "du", "dir", "dich", "dein", "deine", "deinem", "deinen", "deiner", "deines", "euch", "euer", "eure", "eurem", "euren", "eurer", "eures"];
    // "Speicher" alone may be memory or disk.
    const WORDS: &[&str] = &["Speicher", "Platte", "Platten", "Festplatte", "Festplatten", "Bitte", "bitte", "Task-Leiste", "Flugschreiber"];
    // Never in any form or compound: "Passw\u{f6}rter", "Hauptpasswort", "Registerkarten".
    const PARTS: &[&str] = &["passwort", "passw\u{f6}rt", "registerkarte", "dunkelmod", "dunklen modus", "dunkler modus", "hellmod", "hellen modus", "heller modus", "flugschreiber"];
    let wrong = |text: &str| -> Option<String> {
        // The word list has these: they say which memory.
        let text = ["Zugesicherter Speicher", "Dedizierter Speicher", "Gemeinsam genutzter Speicher"].iter().fold(text.to_string(), |t, known| t.replace(known, ""));
        let text = text.as_str();
        let small = text.to_lowercase();
        if let Some(part) = PARTS.iter().find(|p| small.contains(**p)) {
            return Some(part.to_string());
        }
        let mut start = true;
        for w in text.split_inclusive(|c: char| !c.is_alphanumeric() && c != '-') {
            let word = w.trim_end_matches(|c: char| !c.is_alphanumeric());
            if word.is_empty() {
                continue;
            }
            // At the start of a sentence "Sie" and "Ihr" can be "she", "they" and "her".
            let other = start && matches!(word, "Sie" | "Ihr" | "Ihre" | "Ihrem" | "Ihren" | "Ihrer" | "Ihres" | "Ihnen");
            let small = word.to_lowercase();
            if WORDS.contains(&word) || (!other && ADDRESS.contains(&word)) || (start && ADDRESS.contains(&small.as_str())) && !other {
                return Some(word.to_string());
            }
            start = w.ends_with(['.', '!', '?', ':', '\n']) || (start && w.ends_with('\u{201e}'));
        }
        None
    };
    for (text, want) in [("Das hilft Ihnen", Some("Ihnen")), ("Mit Ihrem PC", Some("Ihrem")), ("Ist dir das recht?", Some("dir")), ("Dein PC", Some("Dein")), ("Wer sucht, findet deinen Ordner", Some("deinen")), ("Apps und ihre Daten", None), ("Zugesicherter Speicher", None), ("Gemeinsam genutzter Speicher", None), ("Mehr Speicher", Some("Speicher")), ("Zwei Festplatten", Some("Festplatten")), ("Cookies und Passw\u{f6}rter", Some("passw\u{f6}rt")), ("PASSW\u{d6}RTER", Some("passw\u{f6}rt")), ("Das Hauptpasswort", Some("passwort")), ("Im Dunkelmodus", Some("dunkelmod")), ("Kennw\u{f6}rter im Dark Mode", None), ("Dateien. Sie werden neu erstellt", None)] {
        assert_eq!(wrong(text).as_deref(), want, "{text}");
    }
    let c = Catalog::read(Lang::De.file().unwrap(), TABLE, Lang::De.forms());
    for (i, e) in TABLE.iter().enumerate() {
        for text in c.forms_of(i).unwrap_or_default() {
            assert_eq!(wrong(text), None, "{}: {text}", e.key);
        }
    }
    assert_eq!(tr!(Lang::De, nav_flight_recorder), "Flight Recorder");
}

/// The rules of docs/translating/chinese-glossary.md that a program can check.
#[test]
fn chinese_keeps_to_its_rules() {
    let han = |c: char| ('\u{3400}'..='\u{9fff}').contains(&c);
    let full = |c: char| matches!(c, '\u{3001}' | '\u{3002}' | '\u{ff01}' | '\u{ff08}' | '\u{ff09}' | '\u{ff0c}' | '\u{ff1a}' | '\u{ff1b}' | '\u{ff1f}');
    let wrong = |text: &str| -> Option<&'static str> {
        // "you", in both forms. "mini" is written with one of them.
        if text.replace("\u{8ff7}\u{4f60}", "").contains(['\u{4f60}', '\u{60a8}']) {
            return Some("addresses the reader");
        }
        if text.contains("...") || text.contains("\u{2026}\u{2026}") {
            return Some("dots");
        }
        let chars: Vec<char> = text.chars().collect();
        chars.windows(2).find_map(|w| {
            let (a, b) = (w[0], w[1]);
            if han(a) && ",;:?!()".contains(b) || ",;?!".contains(a) && han(b) {
                Some("a half-width sign")
            } else if han(a) && b.is_ascii_alphanumeric() || a.is_ascii_alphanumeric() && han(b) {
                Some("no space")
            } else if full(a) && b == ' ' || a == ' ' && full(b) {
                Some("a space beside a full-width sign")
            } else {
                None
            }
        })
    };
    for (text, want) in [
        ("\u{5220}\u{9664} 3 \u{4e2a}\u{6587}\u{4ef6}\u{ff1f}", None),
        ("\u{5220}\u{9664}3 \u{4e2a}", Some("no space")),
        ("\u{5220}\u{9664}?", Some("a half-width sign")),
        ("\u{5220}\u{9664}\u{ff1f} A", Some("a space beside a full-width sign")),
        ("\u{6b63}\u{5728}\u{8bfb}\u{53d6}...", Some("dots")),
        ("\u{60a8}\u{7684}", Some("addresses the reader")),
    ] {
        assert_eq!(wrong(text), want, "{text}");
    }
    // ":tag" and ":/path" are as Docker writes them.
    let c = Catalog::read(Lang::ZhCn.file().unwrap(), TABLE, Lang::ZhCn.forms());
    let found: Vec<String> = TABLE.iter().enumerate().flat_map(|(i, e)| c.forms_of(i).unwrap_or_default().iter().filter_map(|t| wrong(&t.replace(":tag", "").replace(":/", "/")).map(|w| format!("{}: {w}: {t}", e.key)))).collect();
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn a_space_stands_between_sentences_but_not_behind_a_full_width_stop() {
    assert_eq!(in_a_row(["One.", "Two.", "Three."]), "One. Two. Three.");
    assert_eq!(in_a_row(["\u{4e00}\u{3002}", "\u{4e8c}\u{3002}"]), "\u{4e00}\u{3002}\u{4e8c}\u{3002}");
    assert_eq!(in_a_row(Vec::<String>::new()), "");
    assert_eq!(sentences(Lang::En, "One", "Two."), "One. Two.");
    assert_eq!(sentences(Lang::ZhCn, "\u{4e00}", "\u{4e8c}\u{3002}"), "\u{4e00}\u{3002}\u{4e8c}\u{3002}");
}

/// Two arguments that changed places read well and say something wrong ("L {write} \u{b7} S {read}"), which only somebody who knows
/// both languages sees. So a translation with its arguments in another order than the English text is written down here.
#[test]
fn arguments_in_another_order_are_meant() {
    // The Chinese ones are looked through in the same way.
    const CHINESE: &[&str] = &[
        // "{all} of them, {n}": the whole comes first. So do the month of a day and what a mode is switched on for.
        "clean_up_question", "done_mode_on", "done_mode_off", "root_mode_off", "day_and_time", "days_date",
        // These say {bin} once more or once less.
        "goes_to_bin_later", "items_moved", "recent_part", "recent_back", "del_is_bin", "del_bin_not_emptied",
        "panel_some_candidates", "panel_some_findings", "read_not_read", "read_in_part", "read_short", "panel_from_warning",
        // "{n} times an error of the disk {name}".
        "found_kernel_io",
    ];
    // "belegt mit 3 Prozessen 2 GB Arbeitsspeicher": the number of processes comes first. "Images: 3 entfernt": what was removed.
    const MEANT: &[&str] = &["doing_memory_across", "doing_cpu_across", "doing_disk_across", "alert_above", "game_day", "recent_day", "said_pruned_size", "said_pruned",
        // A date: "28.12.", in English "12-28". "{n}-mal ein Absturz von X": how often comes first. "75 Sekunden lang bei 50 %": so does how long.
        "found_blue_screen_code", "found_file_system", "found_app_crash", "found_kernel_io", "found_program_crash", "measured_plan_state", "measured_plan_clock", "measured_system_limit", "measured_no_cause"];
    let order = |t: &str| split(t).unwrap().into_iter().filter_map(|p| if let Part::Arg(a) = p { Some(a.to_string()) } else { None }).collect::<Vec<_>>();
    for (lang, meant) in [(Lang::De, MEANT), (Lang::ZhCn, CHINESE)] {
        let c = Catalog::read(lang.file().unwrap(), TABLE, lang.forms());
        let mut found = Vec::new();
        for (i, e) in TABLE.iter().enumerate() {
            let forms = c.forms_of(i).unwrap_or_default();
            // The last forms: those for any count.
            let same = match lang {
                Lang::ZhCn => forms.first().is_none_or(|t| order(t) == order(e.english.last().unwrap())),
                _ => !forms.iter().zip(e.english).any(|(de, en)| order(de) != order(en)),
            };
            if !same {
                found.push(e.key);
            }
        }
        assert_eq!(found, meant, "{lang:?}");
    }
}

/// What stands right behind an argument belongs to it: "{percent}%" is no figure without its sign, and "{size} GB" has a unit. So
/// a sign, a unit and a bracket behind an argument in English are behind it in German, too, or the text is written down here.
#[test]
fn units_and_signs_stay_with_their_argument() {
    const UNITS: &[&str] = &["%", "\u{b0}", "GB", "MB", "KB", "B", "GHz", "MHz", "W", "Wh", "s", "ms", "min", "h", "d", "m", "x", "\u{d7}", "/", "fps", "FPS", "RPM", "V", "K", "+"];
    // The German has the unit as a word ("Std.", "Min."), or says it in another place.
    const MEANT: &[&str] = &["frames_per_second", "lasted_minutes", "problems_age_hours", "gone_minutes_warning", "popout_disk_rates", "alert_minutes", "ago_minutes", "ago_hours", "ago_days", "game_hours", "game_minutes", "game_held", "age_minutes", "del_partly", "elapsed_minutes", "elapsed_both", "engine_minutes_ago", "engine_hours_ago", "said_no_prune", "watched_minutes", "watched_hours", "watched_hours_minutes"];
    // What is behind each argument: its unit or sign.
    let behind = |text: &str| -> BTreeSet<(String, String)> {
        let parts = split(text).unwrap();
        let mut out = BTreeSet::new();
        for (i, p) in parts.iter().enumerate() {
            let Part::Arg(name) = p else { continue };
            let Some(Part::Words(next)) = parts.get(i + 1) else { continue };
            let word: String = next.trim_start_matches(' ').chars().take_while(|c| !c.is_whitespace() && !",.;:)\u{201c}\u{201d}".contains(*c)).collect();
            if UNITS.contains(&word.as_str()) || next.starts_with(['%', '\u{b0}', '/', ')', '\u{d7}']) {
                out.insert((name.to_string(), if next.starts_with(')') { ")".into() } else if next.starts_with('%') { "%".into() } else { word }));
            }
        }
        out
    };
    let c = Catalog::read(Lang::De.file().unwrap(), TABLE, Lang::De.forms());
    let mut found = Vec::new();
    for (i, e) in TABLE.iter().enumerate() {
        let forms = c.forms_of(i).unwrap_or_default();
        if forms.iter().zip(e.english).any(|(de, en)| behind(de) != behind(en)) {
            found.push(e.key);
        }
    }
    assert_eq!(found, MEANT);
}

/// A sentence of the backend is found again among the texts: in English it stays as it is, whatever its arguments are.
#[test]
fn an_english_sentence_is_found_again() {
    let as_it_is = |_: &str, v: &str| v.to_string();
    for (i, e) in TABLE.iter().enumerate() {
        for n in [0, 1, 2, 1500] {
            let args = || e.args.iter().map(|&a| (a, if a == "n" { n.to_string() } else { format!("a {a}: \u{e4} (1). {{x}}") })).collect::<Vec<_>>();
            let count = (e.english.len() > 1).then_some(n);
            let english = joined(fill(Lang::En, template(Lang::En, None, e, i, count), args()));
            assert_eq!(again(Lang::En, i, &english, &as_it_is).as_deref(), Some(&*english), "{}", e.key);
            assert!(again(Lang::Marked, i, &english, &as_it_is).is_some_and(|t| t.starts_with('\u{ab}')), "{}", e.key);
        }
    }
    assert_eq!(said_in_english(Lang::De, "2 folders could not be read in this scan", &[Id::copy, Id::gap_folders], as_it_is).as_deref(), Some("2 Ordner waren in diesem Scan nicht lesbar"));
    // Another sentence, a wrong count, and one that only begins like it.
    for other in ["", "2 folders", "1 folders could not be read in this scan", "2 folder could not be read in this scan", "2 folders could not be read in this scan.", "x folders could not be read in this scan"] {
        assert_eq!(said_in_english(Lang::De, other, &[Id::copy, Id::gap_folders], as_it_is), None, "{other}");
    }
}

#[test]
fn the_language_of_the_setting() {
    for (value, want) in [("en", Lang::En), ("de", Lang::De), ("zh-CN", Lang::ZhCn), ("zh-TW", Lang::En), ("DE", Lang::En), ("", Lang::En), ("klingon", Lang::En)] {
        for system in Lang::ALL {
            assert_eq!(Lang::of_setting(value, system), want, "{value}");
        }
    }
    assert_eq!(Lang::of_setting(SYSTEM, Lang::De), Lang::De);
    assert_eq!(Lang::of_setting(SYSTEM, Lang::En), Lang::En);
}

#[test]
fn the_language_of_the_system() {
    for (tags, want) in [
        (&["de-DE", "en-US"][..], Lang::De),
        (&["en-US", "de-DE"], Lang::En),
        (&["fr-FR", "de-CH"], Lang::De),
        (&["fr-FR"], Lang::En),
        (&["de_AT.UTF-8"], Lang::De),
        (&["DE"], Lang::De),
        (&["de@euro"], Lang::De),
        // A program with the locale C speaks English, whatever LANGUAGE says.
        (&["de", "C.UTF-8"], Lang::En),
        (&["de", "POSIX"], Lang::En),
        (&["den"], Lang::En),
        (&["zh-Hans-CN", "de-DE"], Lang::ZhCn),
        (&["zh_CN.UTF-8"], Lang::ZhCn),
        // Traditional characters are not there, so the next language counts.
        (&["zh-Hant-TW", "de-DE"], Lang::De),
        (&[], Lang::En),
    ] {
        assert_eq!(Lang::of_tags(tags), want, "{tags:?}");
    }
}

/// The Chinese of the setting `zh-CN` is the one in simplified characters.
#[test]
fn the_setting_for_a_language_of_the_system() {
    for tag in ["zh-Hans-CN", "zh-Hans-HK", "zh-CN", "zh-SG", "zh_CN.UTF-8", "zh_SG", "ZH-cn", "zh"] {
        assert_eq!(id_of_tag(tag), Some("zh-CN"), "{tag}");
    }
    for tag in ["zh-TW", "zh-Hant-HK", "zh-HK", "zh_TW.UTF-8", "zh-Hant-CN", "zh-MO", "yue", "fr", "", "C"] {
        assert_eq!(id_of_tag(tag), None, "{tag}");
    }
    assert_eq!((id_of_tag("de_AT.UTF-8"), id_of_tag("en-GB")), (Some("de"), Some("en")));
}

/// Rule 226: what is always English does not use this module, so no translation can reach it. Only the pages may.
#[test]
fn only_the_pages_use_the_texts() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
            if e.path().is_dir() {
                walk(&e.path(), out);
            } else {
                out.push(e.path());
            }
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    walk(&src, &mut files);
    let (mut seen, mut uses) = (0, 0);
    for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == "rs")) {
        let name = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(f).unwrap();
        let word = |w: &str| text.match_indices(w).any(|(at, _)| !text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'));
        let used = ["i18n::", "tr!(", "tr_pieces!("].into_iter().any(word);
        seen += 1;
        uses += usize::from(used);
        let page = name.starts_with("ui/") && name != "ui/csv.rs";
        assert!(!used || page || name.starts_with("i18n/"), "{name} is not a page: its texts stay English");
        // On a page English is chosen by the reason for it, so that what is left to translate can be found.
        if page && !name.ends_with("tests.rs") {
            let code = text.split("\n#[cfg(test)]\nmod tests").next().unwrap();
            assert!(!code.contains("Lang::En"), "{name}: write i18n::NOT_YET or i18n::PROGRAMS");
        }
    }
    assert!(seen > 100 && uses > 3, "{seen} files, {uses} with texts");
    // What is asked of a model is put together here and in src/assistant/, without a language to put it in.
    for file in ["ui/assistant/asking.rs", "ui/assistant/state.rs"] {
        let text = std::fs::read_to_string(src.join(file)).unwrap();
        assert!(!text.contains("tr!(") && !text.contains(".lang()") && !text.contains("lang:"), "{file} asks the model: it stays English");
    }
}
