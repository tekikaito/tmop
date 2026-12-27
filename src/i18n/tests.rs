//! The mechanism on made-up tables and files, and the real language files.

use super::file::{split, Part};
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
];

fn read(file: &str) -> Catalog {
    Catalog::read(file, T, ONE_OTHER)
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
    let c = Catalog::read(file, T, forms);
    fill(template(Lang::De, Some(&c), &T[at(key)], at(key), count), args).into_iter().map(|p| p.text).collect()
}

const WHOLE: &str = "\u{feff}# A comment\r\n\r\nplain = Einfach\r\n  named =   {size} bei {app}  \r\nthings.one = {app}: {n} Ding\nthings.other = {app}: {n} Dinge\nask.en = Delete {name}?\nask = {name} l\u{f6}schen?\nverdict = Alles *gut*.\n";

#[test]
fn a_whole_file_is_read() {
    let c = read(WHOLE);
    assert_eq!((&c.problems, &c.missing, &c.outdated), (&vec![], &vec![], &vec![]));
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
        ("things.one = {app}: ein Ding\nthings.other = {app}: {n}", vec![(1, "things", Placeholders)]),
        ("verdict = Alles gut.", vec![(1, "verdict", Mark)]),
        ("verdict = Alles *gut.", vec![(1, "verdict", Mark)]),
        ("plain = *a*", vec![(1, "plain", Mark)]),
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
    assert_eq!(read("plain = a").missing, ["named", "things", "ask", "verdict"]);
    assert_eq!(read("plain =").missing, ["named", "things", "ask", "verdict"], "an empty one is a mistake, not a gap");
}

/// Rule 225: a question before deleting whose English text changed is shown in the new English.
#[test]
fn an_outdated_question_is_not_shown() {
    let old = read("ask.en = Remove {name}?\nask = {name} entfernen?");
    assert_eq!((old.outdated.as_slice(), old.forms_of(at("ask")), old.problems.len()), (&["ask"][..], None, 0));
    assert_eq!(show("ask.en = Remove {name}?\nask = {name} entfernen?", ONE_OTHER, "ask", vec![("name", "x".into())], None), "Delete x?");
    assert_eq!(show(WHOLE, ONE_OTHER, "ask", vec![("name", "x".into())], None), "x l\u{f6}schen?");
}

#[test]
fn a_language_can_have_one_form() {
    let c = Catalog::read("things.other = {n} {app}", T, &[Form::Other]);
    assert_eq!((c.problems.len(), c.forms_of(at("things")).unwrap()), (0, &["{n} {app}".to_string()][..]));
    let c = Catalog::read("things.one = {n} {app}\nthings.other = {n} {app}", T, &[Form::Other]);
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

#[test]
fn a_marked_part() {
    assert_eq!(marked("Memory is *almost full*."), ("Memory is almost full.".into(), "almost full".into()));
    assert_eq!(marked("Nothing."), ("Nothing.".into(), String::new()));
    assert_eq!(marked("2 * 3"), ("2 * 3".into(), String::new()));
}

#[test]
fn texts_of_both_languages() {
    assert_eq!((tr!(Lang::En, cancel), tr!(Lang::De, cancel)), ("Cancel".into(), "Abbrechen".into()));
    assert_eq!([0u64, 1, 2, 1000].map(|n| tr!(Lang::En, processes, n = n)), ["0 processes", "1 process", "2 processes", "1000 processes"]);
    assert_eq!([0u64, 1, 2].map(|n| tr!(Lang::De, processes, n = n)), ["0 Prozesse", "1 Prozess", "2 Prozesse"]);
    // The order of the sentence is the language's own; an argument is still known by its name.
    let piece = |text: &str, arg| Piece { text: text.into(), arg };
    assert_eq!(tr_pieces!(Lang::De, doing_see, app = "Mail"), [piece("Prozesse von ", None), piece("Mail", Some("app")), piece(" anzeigen", None)]);
    assert_eq!(tr_pieces!(Lang::En, doing_see, app = "Mail"), [piece("See ", None), piece("Mail", Some("app")), piece("'s processes", None)]);
}

/// Rules 223 and 224: the English table, and every language file against it. A gap in German is written down here with its
/// reason, so that none comes by accident.
#[test]
fn the_language_files_have_no_mistakes() {
    const GERMAN_GAPS: &[&str] = &[];
    let mut keys = BTreeSet::new();
    for e in TABLE {
        assert!(keys.insert(e.key), "{} is there twice", e.key);
        let args: BTreeSet<&str> = e.args.iter().copied().collect();
        for text in e.english {
            let names: BTreeSet<&str> = split(text).unwrap_or_else(|| panic!("{}: {text}", e.key)).into_iter().filter_map(|p| if let Part::Arg(a) = p { Some(a) } else { None }).collect();
            assert_eq!(names, args, "{}: {text}", e.key);
            assert!(!text.trim().is_empty() && text.trim() == *text, "{}: {text:?}", e.key);
            assert_eq!(text.matches('*').count(), e.english[0].matches('*').count(), "{}", e.key);
            assert!(matches!(text.matches('*').count(), 0 | 2), "{}", e.key);
        }
        assert_eq!(e.english.len() == 2, e.args.contains(&"n"), "{}: a count is named n", e.key);
    }
    for lang in Lang::ALL {
        let Some(file) = lang.file() else { continue };
        let c = Catalog::read(file, TABLE, lang.forms());
        assert_eq!(c.problems, [], "{lang:?}");
        let gaps: Vec<&str> = c.missing.iter().chain(&c.outdated).copied().collect();
        match lang {
            Lang::De => assert_eq!(gaps, GERMAN_GAPS, "write the German text, or the gap into this test"),
            Lang::En => unreachable!("English has no file"),
        }
    }
}

/// The words agreed on in docs/translating/german-glossary.md that are easy to get wrong.
#[test]
fn german_keeps_to_its_glossary() {
    let c = Catalog::read(Lang::De.file().unwrap(), TABLE, Lang::De.forms());
    for (i, e) in TABLE.iter().enumerate() {
        for text in c.forms_of(i).unwrap_or_default() {
            let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric() && c != '-').collect();
            // "Speicher" alone may be memory or disk; "du" and "Sie" address the reader.
            for no in ["Speicher", "Platte", "Festplatte", "Sie", "Ihr", "Ihre", "du", "dein", "deine", "Bitte", "bitte", "Task-Leiste", "Flugschreiber"] {
                assert!(!words.contains(&no), "{}: {text}", e.key);
            }
        }
    }
    assert_eq!(tr!(Lang::De, nav_flight_recorder), "Flight Recorder");
}

#[test]
fn the_language_of_the_setting() {
    for (value, want) in [("en", Lang::En), ("de", Lang::De), ("zh-CN", Lang::En), ("DE", Lang::En), ("", Lang::En), ("klingon", Lang::En)] {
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
        (&[], Lang::En),
    ] {
        assert_eq!(Lang::of_tags(tags), want, "{tags:?}");
    }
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
        assert!(!used || name.starts_with("ui/") || name.starts_with("i18n/"), "{name} is not a page: its texts stay English");
    }
    assert!(seen > 100 && uses > 3, "{seen} files, {uses} with texts");
}
