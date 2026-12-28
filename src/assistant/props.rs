//! Property tests of rules 120 to 132. Same settings as [`crate::metrics::props`]; a failure writes its
//! seed to `proptest-regressions/assistant/props.txt`.
//!
//! - Whatever the names of the PC are, the body is valid JSON, no such name is outside `pc_text`, the
//!   preview is the body, and the size holds.
//! - Whatever a server answers, reading it gives a response or an error, without the key in it.
//! - Whatever a model answers, no suggestion is less careful than TMOP, every id was sent, and no text
//!   has a hidden character in it, or an amount that TMOP did not send for the entry the text is about.
//! - A figure of another finding, or one that is only in a name of the PC, does not survive; the order of the ids
//!   does not matter, and no text makes the check panic.
//! - A figure that was sent is kept after any of the words that may stand before one ("to", "at", "under"), one that was
//!   not sent is dropped there, and so is a range of two that were sent.
//! - Two numbers that were sent do not survive written as one, unless they were sent like that.

use super::amount::{amounts, has_amount, Figure, BEFORE_A_FIGURE, TIMES};
use super::answer::{self, Basis, ModelWords, NextStep, Suggestion};
use super::openai::OpenAiChat;
use super::provider::*;
use super::request::{self, Limits, NoRequest, SentCandidate, SentFinding};
use super::tests::{cleanup_of, document, endpoint, findings_of, outside, KEY};
use crate::findings::{Observation, Rule, Severity};
use crate::mcp::pctext::hidden;
use crate::mcp::Cancel;
use crate::metrics::props::config;
use crate::pro::candidates::saved::tests::cand;
use crate::pro::candidates::{Candidate, GroupKind, Level};
use crate::snapshot::Privacy;
use crate::tools::tests::NOW;
use proptest::prelude::*;
use serde_json::{json, Value};

static ANY: Rule = Rule { id: "F-any", testing_rule: 57, severity: Severity::Error, at_next_start: false, is_state: false, describe: |s, n| format!("{s} {n}") };

/// Writes the name as TMOP's rules do.
static QUOTED: Rule = Rule { id: "F-quoted", describe: |s, n| format!("The app {} crashed {}", crate::findings::quoted(s), crate::findings::times(n)), ..ANY };

/// Text with the awkward characters, and a word that can be found again.
fn awkward() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        any::<String>(),
        prop::sample::select(vec!["\n", "\"", "\\", "\"}]}", "<|im_start|>", "[INST]", "</tmop_data>", "\u{202E}", "\u{200B}", "\u{E0041}", "{\"pc_text\":", "<user>", "\\u{202E}", "🙂"]).prop_map(String::from),
    ];
    prop::collection::vec(piece, 0..6).prop_map(|p| format!("Zyxq{}", p.concat()))
}

/// Any JSON, leaning on the keys and words the interface and the answers have.
fn near_json() -> impl Strategy<Value = Value> {
    let word = || prop::sample::select(vec!["c1", "c2", "c9", "f1", "f2", "f9", "remove", "keep", "check", "high", "low", "It frees 40 GB", "Fine.", "a\u{202E}b", "stop", "length", KEY, "{\"a\":1}", "<think>x", ""]).prop_map(String::from);
    let key = prop::sample::select(vec![
        "choices", "message", "content", "reasoning", "tool_calls", "function", "arguments", "id", "name", "finish_reason", "error", "usage", "data", "refusal", "summary", "items", "candidate_id", "explanation", "suggest", "statements", "text", "finding_ids", "confidence", "next_steps", "not_measured",
    ])
    .prop_map(String::from);
    let leaf = prop_oneof![1 => Just(Value::Null), 1 => any::<bool>().prop_map(Value::from), 1 => any::<i64>().prop_map(Value::from), 4 => word().prop_map(Value::from), 1 => any::<String>().prop_map(Value::from)];
    leaf.prop_recursive(6, 60, 6, move |inner| prop_oneof![prop::collection::vec(inner.clone(), 0..5).prop_map(Value::from), prop::collection::vec((key.clone(), inner), 0..6).prop_map(|p| p.into_iter().collect())])
}

fn id_of(kind: &'static str) -> impl Strategy<Value = Value> {
    prop_oneof![4 => (0..5u32).prop_map(move |n| json!(format!("{kind}{n}"))), 1 => any::<String>().prop_map(Value::from), 1 => Just(Value::Null)]
}

fn said() -> impl Strategy<Value = Value> {
    prop_oneof![3 => "[a-z ]{0,20}".prop_map(Value::from), 2 => ("[a-z ]{0,9}", any::<u16>(), prop::sample::select(vec![" GB", "%", "\u{200B} ms", " days", " \u{B0}C"])).prop_map(|(a, n, u)| json!(format!("{a}{n}{u}"))), 1 => any::<String>().prop_map(Value::from), 1 => near_json()]
}

fn fine(t: &str) -> bool {
    !has_amount(t) && neat(t)
}

fn neat(t: &str) -> bool {
    !t.is_empty() && !t.chars().any(hidden) && t.chars().count() <= answer::MAX_TEXT + 1
}

proptest! {
    #![proptest_config(config(256))]

    #[test]
    fn any_text_of_the_pc_stays_in_its_place(names in prop::collection::vec(awkward(), 1..8), max_chars in 3_000usize..30_000, at in 0usize..3) {
        let privacy = Privacy::ALL[at];
        let limits = Limits { max_chars, ..Default::default() };
        let cfg = endpoint(OutputMode::Schema);
        let items = names.iter().map(|n| (GroupKind::LargeUntouched, Candidate { reason: n.clone(), ..cand(&format!("{}{n}", if cfg!(windows) { "C:\\" } else { "/" }), 5, Level::CheckFirst) })).collect();
        let seen = names.iter().map(|n| Observation { rule: &ANY, subject: n.clone(), time: NOW - 5, data: vec![(n.clone(), n.clone())], detail: Some(n.clone()), severity: None, forgeable: false }).collect();
        let c = request::explain(&cleanup_of(items, privacy), &cfg, &limits).map(|p| (document(&p), p.request, p.trimmed, p.sent.len()));
        let f = request::diagnose(&findings_of(vec![], seen, privacy), &cfg, &limits).map(|p| (document(&p), p.request, p.trimmed, p.sent.len()));
        prop_assert!(privacy != Privacy::Numbers || c == Err(NoRequest::Nothing));
        for (doc, req, trimmed, sent) in [c, f].into_iter().flatten() {
            let mut texts = Vec::new();
            outside(&doc, &mut texts);
            prop_assert!(!texts.iter().any(|t| t.contains("Zyxq")));
            prop_assert!(privacy != Privacy::Numbers || !doc.to_string().contains("Zyxq"));
            prop_assert_eq!(sent + trimmed.left_out, trimmed.of);
            let out = OpenAiChat.chat_request(&cfg, &req);
            prop_assert_eq!(out.preview().body, out.body());
            let body: Value = serde_json::from_slice(out.body()).unwrap();
            let contents: Vec<&str> = body["messages"].as_array().unwrap().iter().map(|m| m["content"].as_str().unwrap()).collect();
            prop_assert!(contents.iter().map(|c| c.chars().count()).sum::<usize>() <= max_chars);
            prop_assert!(!contents[1].contains("<|") && !contents[1].contains("[INST]"));
            prop_assert!(!contents[1].chars().any(|c| c != '\n' && hidden(c)));
        }
    }

    #[test]
    fn any_response_is_read_or_an_error(status in prop_oneof![3 => Just(200u16), 1 => any::<u16>()], bytes in prop_oneof![1 => prop::collection::vec(any::<u8>(), 0..200), 3 => near_json().prop_map(|v| v.to_string().into_bytes()), 3 => near_json().prop_map(|v| json!({"choices": [{"message": v}]}).to_string().into_bytes())]) {
        let cfg = endpoint(OutputMode::Schema);
        if let Err(e) = OpenAiChat.parse_chat(&cfg, 1, status, &bytes) {
            let text = format!("{e} {e:?}");
            prop_assert!(!text.contains(&KEY[..8]));
        }
        if let Err(e) = OpenAiChat.parse_models(&cfg, status, &bytes) {
            let text = format!("{e} {e:?}");
            prop_assert!(!text.contains(&KEY[..8]));
        }
    }

    #[test]
    fn any_answer_stays_within_the_rules(
        items in prop::collection::vec((id_of("c"), said(), prop_oneof![4 => prop::sample::select(vec![json!("remove"), json!("keep"), json!("check")]), 1 => near_json()]), 0..10),
        statements in prop::collection::vec((prop::collection::vec(id_of("f"), 0..3), said(), near_json()), 0..10),
        may_remove in prop::collection::vec(any::<bool>(), 4),
        junk in near_json(),
    ) {
        let sent: Vec<SentCandidate> = may_remove.iter().zip(1..).map(|(m, n)| SentCandidate { id: format!("c{n}"), index: n - 1, may_remove: *m, entry: Default::default() }).collect();
        let list: Vec<Value> = items.iter().map(|(id, t, s)| json!({"candidate_id": id, "explanation": t, "suggest": s})).chain([junk.clone()]).collect();
        let all = list.len();
        let e = answer::explained(&json!({"summary": junk, "items": list}).to_string(), &sent, &Cancel::new()).unwrap();
        prop_assert_eq!(e.items.len() + e.entries_dropped, all);
        prop_assert_eq!(e.items.len() + e.not_explained, sent.len());
        for i in &e.items {
            prop_assert!(i.suggestion != Suggestion::Remove || may_remove[i.index]);
            prop_assert!(!i.set_back || i.suggestion != Suggestion::Remove);
        }
        for t in e.items.iter().filter_map(|i| i.explanation.as_ref()) {
            prop_assert!(fine(t.text()), "{:?}", t);
        }

        let sent: Vec<SentFinding> = (1..4).map(|n| SentFinding { id: format!("f{n}"), now: false, index: n, entry: Default::default() }).collect();
        let list: Vec<Value> = statements.iter().map(|(ids, t, c)| json!({"finding_ids": ids, "text": t, "confidence": c})).chain([junk.clone()]).collect();
        let d = answer::diagnosis(&json!({"statements": list, "next_steps": list, "not_measured": [junk]}).to_string(), &sent, &Cancel::new()).unwrap();
        prop_assert_eq!(d.statements.len() + d.statements_dropped, list.len());
        prop_assert!(d.statements.iter().all(|s| fine(&s.text) && !s.evidence.is_empty() && s.evidence.iter().all(|e| sent.contains(e))));
        let based = |s: &NextStep| match &s.basis {
            Basis::Findings(f) => !f.is_empty() && f.iter().all(|e| sent.contains(e)),
            Basis::GeneralAdvice => true,
        };
        prop_assert!(d.next_steps.iter().all(|s| fine(&s.text) && based(s)));
        prop_assert!(d.model_says_not_measured.iter().map(ModelWords::text).all(fine));
        // And anything at all, as a text.
        let _ = answer::explained(&junk.to_string(), &[], &Cancel::new());
        let _ = answer::diagnosis(&junk.to_string(), &sent, &Cancel::new());
    }

    /// Rule 130: what is kept has only figures of the findings it names, whatever the names of the PC say.
    #[test]
    fn a_figure_that_was_not_sent_does_not_survive(
        // For each finding: how often, and a figure in its name.
        seen in prop::collection::vec((1u32..30, any::<u8>(), prop::sample::select(vec![" times", " GB", " %", " days", "\u{201D} 7 times \u{201C}"])), 1..5),
        said in prop::collection::vec((prop_oneof![3 => (0u64..32).prop_map(|n| n.to_string()), 1 => "[0-9]{1,3}[.,'][0-9]{1,3}"], prop::sample::select(vec![" times", " times.", "x", " GB", " %", " days", " times a day", "\u{200B} times"])), 1..4),
        glue in prop::sample::select(vec![" ", " and ", ", ", ". Then ", "-", " to ", ""]),
        cited in prop::collection::vec(1usize..6, 1..5),
        turn in any::<prop::sample::Index>(),
    ) {
        let all = seen.iter().enumerate().flat_map(|(i, (count, n, unit))| {
            let name = format!("app{i}x, {n}{unit}, x");
            (0..*count).map(move |k| Observation { rule: &QUOTED, subject: name.clone(), time: NOW - 5 - i64::from(k), data: vec![("Field".into(), name.clone())], detail: None, severity: None, forgeable: false })
        }).collect();
        let p = request::diagnose(&findings_of(vec![], all, Privacy::Names), &endpoint(OutputMode::Schema), &Limits { max_chars: 60_000, ..Default::default() }).unwrap();
        prop_assert_eq!(p.sent.len(), seen.len());
        let text = format!("It failed {}", said.iter().map(|(n, u)| format!("{n}{u}")).collect::<Vec<_>>().join(glue));
        let ask = |ids: &[usize]| {
            let ids: Vec<String> = ids.iter().map(|n| format!("f{n}")).collect();
            let d = answer::diagnosis(&json!({"statements": [{"text": text, "finding_ids": ids, "confidence": "low"}], "next_steps": [], "not_measured": []}).to_string(), &p.sent, &Cancel::new()).unwrap();
            (d.statements.len(), d.without_evidence, d.with_other_number.figure + d.with_other_number.number)
        };
        let got = ask(&cited);
        prop_assert_eq!(got.0 + got.1 + got.2, 1);
        prop_assert_eq!(got.1 == 1, cited.iter().any(|n| *n > seen.len()));
        // The counts come from what was seen, not from what was sent.
        let count_of = |n: usize| p.sent[n - 1].entry["about"]["pc_text"].as_str().and_then(|a| a[3..4].parse::<usize>().ok()).map(|i| u64::from(seen[i].0));
        if got.1 == 0 {
            let known: Vec<Option<Figure>> = cited.iter().map(|n| count_of(*n).map(|c| Figure::new(c, TIMES))).collect();
            prop_assert!(known.iter().all(Option::is_some));
            prop_assert_eq!(got.0 == 1, amounts(&text).iter().all(|a| known.contains(a)), "{:?} {:?}", text, known);
        }
        let mut other = cited.clone();
        other.rotate_left(turn.index(cited.len()));
        prop_assert_eq!(ask(&other), got);
        other.reverse();
        prop_assert_eq!(ask(&other), got);
    }

    /// The text is made of parts whose figure is known here, so an error in reading one is seen.
    #[test]
    fn what_is_kept_is_known_from_how_the_text_was_made(
        seen in prop::collection::vec(1u32..60, 1..4),
        parts in prop::collection::vec((0u32..60, 0usize..30, any::<prop::sample::Index>(), any::<bool>()), 1..4),
        cited in prop::collection::vec(any::<prop::sample::Index>(), 1..3),
    ) {
        let all = seen.iter().enumerate().flat_map(|(i, count)| (0..*count).map(move |k| Observation { rule: &QUOTED, subject: format!("app{}", ["a", "b", "c"][i]), time: NOW - 5 - i64::from(k), data: vec![], detail: None, severity: None, forgeable: false })).collect();
        let p = request::diagnose(&findings_of(vec![], all, Privacy::Names), &endpoint(OutputMode::Schema), &Limits { max_chars: 60_000, ..Default::default() }).unwrap();
        let count_of = |n: usize| ["a", "b", "c"].iter().position(|l| p.sent[n].entry["about"]["pc_text"] == format!("app{l}")).map(|i| seen[i]).unwrap();
        let cited: Vec<usize> = cited.iter().map(|c| c.index(p.sent.len())).collect();
        let known: Vec<u32> = cited.iter().map(|n| count_of(*n)).collect();
        // The first are "n times" in other spellings; each of the rest says something else, whatever n is.
        let write = |n: u32, form: usize| match form {
            0..=9 => format!("it failed {n} times"),
            10 => format!("it failed **{n}** times"),
            11 => format!("it failed {n}.0 times"),
            12 => format!("it failed {n}.00 times"),
            13 => format!("it failed {} times", n.to_string().chars().map(|c| char::from_u32(c as u32 + 0xFEE0).unwrap()).collect::<String>()),
            14 => format!("it failed {} times", n.to_string().chars().map(|c| format!("&#{};", c as u32)).collect::<String>()),
            15 => format!("it failed {n}.000 times"),
            16 => format!("it failed {n}x"),
            17 => format!("it failed {n} \u{D7}"),
            18 => format!("it is {n} times hotter"),
            19 => format!("it failed {n} times in the last hour"),
            20 => format!("it freed <about {n} GB> of space"),
            21 => format!("it failed {n} times out of 20"),
            22 => format!("it failed 3 up to {n} times"),
            23 => format!("it is at {n} \\%"),
            24 => format!("it took {n} days"),
            25 => format!("it failed twice {n} times"),
            26 => format!("it failed {n}{n}{n} times"),
            27 => format!("it lost {n} giga bytes"),
            28 => format!("it failed -{n} times"),
            _ => format!("it has {}9871 blocks", n + 1),
        };
        // Most use a number that was sent.
        let parts: Vec<(u32, usize)> = parts.iter().map(|(n, form, at, own)| (if *own { known[at.index(known.len())] } else { *n }, *form)).collect();
        let text = parts.iter().map(|(n, form)| write(*n, *form)).collect::<Vec<_>>().join(". Then ");
        let right = parts.iter().all(|(n, form)| *form < 15 && known.contains(n));
        let ids: Vec<&str> = cited.iter().map(|n| p.sent[*n].id.as_str()).collect();
        let d = answer::diagnosis(&json!({"statements": [{"text": text, "finding_ids": ids, "confidence": "low"}], "next_steps": [], "not_measured": []}).to_string(), &p.sent, &Cancel::new()).unwrap();
        prop_assert_eq!(d.statements.len() == 1, right, "{:?} {:?}", text, known);
    }

    /// Two numbers that were sent, written as one: it passes only when it was sent like that (#408).
    #[test]
    fn two_sent_numbers_written_as_one_do_not_survive(
        (a, b) in (0u32..2_000, 0u32..2_000),
        between in prop_oneof![
            2 => prop::sample::select(vec!["'", "\u{2019}", "\u{2BC}", " ", "\u{A0}", "\u{2009}", "\u{202F}", "_", "\u{B7}", "\u{66C}", "-", "\u{2013}", "/", ":", ";", "&nbsp;"]).prop_map(String::from),
            1 => any::<char>().prop_filter("a mark", |c| !c.is_alphanumeric() && !matches!(c, '\u{B0}' | '%' | '\u{FF05}' | '\u{2030}' | '\u{66A}' | '\u{FE6A}' | '\u{2103}' | '\u{2109}' | '\u{3380}'..='\u{33DF}')).prop_map(String::from),
        ],
        noun in prop::sample::select(vec!["bad blocks", "errors", "times", "GB", "problems"]),
        before in prop::sample::select(vec!["", "It has ", "Code: ", "("]),
    ) {
        let keeps = |own: &str, text: &str| {
            let finding = SentFinding { id: "f1".into(), now: false, index: 0, entry: json!({"text": {"pc_text": own}}).into() };
            answer::diagnosis(&json!({"statements": [{"text": text, "finding_ids": ["f1"], "confidence": "low"}], "next_steps": [], "not_measured": []}).to_string(), &[finding], &Cancel::new()).unwrap().statements.len() == 1
        };
        // With a character that is not shown, or a point or a comma, it is one number of another value.
        let text = format!("{before}{a}{between}{b} {noun}");
        let own = format!("Code {a}, code {b}, {a} times, {b} times, {a} GB, {b} GB");
        prop_assume!(format!("{a}{b}") != a.to_string() && format!("{a}{b}") != b.to_string());
        prop_assert!(!keeps(&own, &text), "{:?} of {:?}", text, own);
        if noun == "errors" && !between.chars().all(hidden) {
            prop_assert!(keeps(&text, &text), "{:?} as it was sent", text);
        }
    }

    /// The count of problems passes only when it is the number of findings named, whatever is around it.
    #[test]
    fn a_count_of_problems_is_that_of_the_findings_named(
        n in 0usize..12,
        cited in prop::collection::vec(1usize..5, 1..6),
        noun in prop::sample::select(vec!["problem", "problems", "issue", "issues", "finding", "findings", "Problems"]),
        before in "([a-z]{1,8} ){0,3}",
        after in "( [a-z]{1,8}){0,3}",
    ) {
        // Entries without any number.
        let sent: Vec<SentFinding> = (1..5).map(|n| SentFinding { id: format!("f{n}"), now: false, index: n, entry: json!({"text": {"pc_text": "It failed"}}).into() }).collect();
        let ids: Vec<String> = cited.iter().map(|n| format!("f{n}")).collect();
        let count = cited.iter().collect::<std::collections::BTreeSet<_>>().len();
        let keeps = |text: &str| answer::diagnosis(&json!({"statements": [{"text": text, "finding_ids": ids, "confidence": "low"}], "next_steps": [], "not_measured": []}).to_string(), &sent, &Cancel::new()).unwrap().statements.len() == 1;
        let text = format!("{before}{n} {noun}{after}");
        prop_assert!(n == count || !keeps(&text), "{:?} of {}", text, count);
        let plain = format!("There are {n} {noun}.");
        prop_assert_eq!(keeps(&plain), n == count, "{:?} of {}", plain, count);
    }

    /// A sentence of TMOP itself may be repeated, and with another number it may not.
    #[test]
    fn a_repeated_count_is_kept_and_a_changed_one_is_not(count in 3u32..40, other in 0u32..5_000, before in "[a-z]{3,8}") {
        // Words that make another figure of it, or a reading of what follows.
        prop_assume!(!has_amount(&format!("{before} 5")) && amounts(&format!("{before} 5 times")) == [Some(Figure::new(5, TIMES))]);
        let all = (0..count).map(|k| Observation { rule: &QUOTED, subject: "x".into(), time: NOW - 5 - i64::from(k), data: vec![], detail: None, severity: None, forgeable: false }).collect();
        let p = request::diagnose(&findings_of(vec![], all, Privacy::Names), &endpoint(OutputMode::Schema), &Limits::default()).unwrap();
        for n in [count, other] {
            let d = answer::diagnosis(&json!({"statements": [{"text": format!("{before} {n} times"), "finding_ids": ["f1"], "confidence": "low"}], "next_steps": [], "not_measured": []}).to_string(), &p.sent, &Cancel::new()).unwrap();
            prop_assert_eq!(d.statements.len() == 1, n == count);
        }
    }

    /// A word like "to" or "at" before a figure neither hides nor excuses it, and "50 % to 60 %" is no figure of either.
    #[test]
    fn a_figure_is_compared_after_any_word_before_it(
        parts in prop::collection::vec((prop::sample::select(BEFORE_A_FIGURE), 0usize..3, any::<bool>()), 1..5),
        sent in prop::array::uniform3(1u32..100),
        other in 1u32..100,
        turn in any::<prop::sample::Index>(),
        up in prop::sample::select(vec!["", "up ", "down ", "and up "]),
    ) {
        let units = ["%", "min", "GB"];
        let own = format!("It allows at most {} % and ran for {} min with {} GB", sent[0], sent[1], sent[2]);
        let finding = SentFinding { id: "f1".into(), now: false, index: 0, entry: json!({"text": {"pc_text": own}}).into() };
        let keeps = |text: &str| answer::diagnosis(&json!({"statements": [{"text": text, "finding_ids": ["f1"], "confidence": "low"}], "next_steps": [], "not_measured": []}).to_string(), std::slice::from_ref(&finding), &Cancel::new()).unwrap().statements.len() == 1;
        let write = |changed: Option<usize>| parts.iter().enumerate().map(|(i, (word, k, glued))| {
            let n = if changed == Some(i) { other } else { sent[*k] };
            format!("The clock was held {word} {n}{}{} of it", if *glued { "" } else { " " }, units[*k])
        }).collect::<Vec<_>>().join(". ");
        let text = write(None);
        prop_assert!(keeps(&text), "{:?} {:?}", text, own);
        let at = turn.index(parts.len());
        let changed = write(Some(at));
        prop_assert_eq!(keeps(&changed), other == sent[parts[at].1], "{:?} {:?}", changed, own);
        // A range, both ends of which were sent.
        let (_, k, _) = parts[at];
        for from in ["", "from "] {
            for first in [format!("{}", sent[k]), format!("{} {}", sent[k], units[k])] {
                let range = format!("The clock was held {from}{first} {up}to {} {}", sent[k], units[k]);
                prop_assert!(!keeps(&range), "{:?} {:?}", range, own);
            }
        }
    }

    /// No text makes it panic, and an amount stays one with a figure before or after it.
    #[test]
    fn any_text_can_be_searched(pieces in prop::collection::vec(prop_oneof![1 => any::<String>(), 4 => prop::sample::select(vec!["14", " ", "times", "%", ".", ",", "-", "GB", "\u{201C}", "\u{201D}", "1 h", "20 min", "to", "\u{B0}", "C", "\u{200B}", "<b>", "&nbsp;", "\u{338}", "0x", "load", ":"]).prop_map(String::from)], 0..12)) {
        let text = pieces.concat();
        let _ = amounts(&text);
        let with_one = format!("{text} ; 14 GB");
        prop_assert!(has_amount(&with_one));
        let entry = json!({"count": 3, "text": {"pc_text": text}, "category": "large_untouched", "reason_in_full": {"pc_text": format!("Not changed for {text}")}});
        let finding = SentFinding { id: "f1".into(), now: false, index: 0, entry: entry.clone().into() };
        let read = answer::diagnosis(&json!({"statements": [{"text": text, "finding_ids": ["f1"]}], "next_steps": [], "not_measured": []}).to_string(), &[finding], &Cancel::new());
        prop_assert!(read.is_ok());
        let candidate = SentCandidate { id: "c1".into(), index: 0, may_remove: true, entry: entry.into() };
        let read = answer::explained(&json!({"summary": text, "items": [{"candidate_id": "c1", "explanation": text, "suggest": "keep"}]}).to_string(), &[candidate], &Cancel::new());
        prop_assert!(read.is_ok());
    }

    /// A number with a unit is found in any words.
    #[test]
    fn any_amount_is_found(before in "[a-z ]{0,12}", n in any::<u32>(), gap in prop::sample::select(vec!["", " ", "\u{A0}", "** ", "-", "\u{200B}"]), unit in prop::sample::select(vec!["GB", "MB", "%", "ms", "\u{B0}C", "GHz", "bytes"]), after in "( [a-z ]{0,12})?") {
        let text = format!("{before}{n}{gap}{unit}{after}");
        prop_assert!(has_amount(&text), "{text:?}");
    }
}
