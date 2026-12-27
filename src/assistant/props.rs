//! Property tests of rules 120 to 132. Same settings as [`crate::metrics::props`]; a failure writes its
//! seed to `proptest-regressions/assistant/props.txt`.
//!
//! - Whatever the names of the PC are, the body is valid JSON, no such name is outside `pc_text`, the
//!   preview is the body, and the size holds.
//! - Whatever a server answers, reading it gives a response or an error, without the key in it.
//! - Whatever a model answers, no suggestion is less careful than TMOP, every id was sent, and no text
//!   has an amount or a hidden character in it.

use super::amount::has_amount;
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
    !t.is_empty() && !has_amount(t) && !t.chars().any(hidden) && t.chars().count() <= answer::MAX_TEXT + 1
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
            prop_assert_eq!(out.preview().body, &out.body[..]);
            let body: Value = serde_json::from_slice(&out.body).unwrap();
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
        let sent: Vec<SentCandidate> = may_remove.iter().zip(1..).map(|(m, n)| SentCandidate { id: format!("c{n}"), index: n - 1, may_remove: *m }).collect();
        let list: Vec<Value> = items.iter().map(|(id, t, s)| json!({"candidate_id": id, "explanation": t, "suggest": s})).chain([junk.clone()]).collect();
        let all = list.len();
        let e = answer::explained(&json!({"summary": junk, "items": list}).to_string(), &sent, &Cancel::new()).unwrap();
        prop_assert_eq!(e.items.len() + e.entries_dropped, all);
        prop_assert_eq!(e.items.len() + e.not_explained, sent.len());
        for i in &e.items {
            prop_assert!(i.suggestion != Suggestion::Remove || may_remove[i.index]);
            prop_assert!(!i.set_back || i.suggestion != Suggestion::Remove);
        }
        for t in e.items.iter().filter_map(|i| i.explanation.as_ref()).chain(&e.summary) {
            prop_assert!(fine(t.text()), "{:?}", t);
        }

        let sent: Vec<SentFinding> = (1..4).map(|n| SentFinding { id: format!("f{n}"), now: false, index: n }).collect();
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

    /// A number with a unit is found in any words.
    #[test]
    fn any_amount_is_found(before in "[a-z ]{0,12}", n in any::<u32>(), gap in prop::sample::select(vec!["", " ", "\u{A0}", "** ", "-", "\u{200B}"]), unit in prop::sample::select(vec!["GB", "MB", "%", "ms", "\u{B0}C", "GHz", "bytes"]), after in "( [a-z ]{0,12})?") {
        let text = format!("{before}{n}{gap}{unit}{after}");
        prop_assert!(has_amount(&text), "{text:?}");
    }
}
