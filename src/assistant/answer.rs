//! What of a model's answer may be shown. Rules 128 to 131.
//!
//! The checks take the answer's text and what was sent ([`super::request::Prepared::sent`]), and give
//! types that hold nothing else. A suggestion here is only a word next to an item: nothing is ticked or
//! removed by it.

use super::amount::has_amount;
use super::request::{SentCandidate, SentFinding};
use crate::findings::shorten;
use crate::mcp::pctext::hidden;
use serde_json::{Map, Value};
use std::fmt;

/// The most characters of one text of an answer.
pub const MAX_TEXT: usize = 1_000;
/// The most statements, next steps and entries of what was not measured, each.
pub const MAX_ENTRIES: usize = 30;
/// How many places of an answer are tried for the JSON object.
const MAX_TRIES: usize = 200;

/// The answer is not the JSON that was asked for, so nothing in it can be checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotCheckable;

impl fmt::Display for NotCheckable {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("The model gave no checkable answer")
    }
}

impl std::error::Error for NotCheckable {}

/// What the model suggests for a candidate, the least careful first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Suggestion {
    Remove,
    Check,
    Keep,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExplainedItem {
    /// Its place in the list of the [`crate::tools::cleanup::Cleanup`].
    pub index: usize,
    /// `None`: the model gave none, or it was dropped (rule 130).
    pub explanation: Option<String>,
    pub suggestion: Suggestion,
    /// The model suggested something less careful than TMOP allows, or no known word.
    pub set_back: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Explained {
    pub summary: Option<String>,
    /// In the order in which they were sent, each at most once.
    pub items: Vec<ExplainedItem>,
    /// Entries about nothing that was sent, second entries for one item, and entries of the wrong form.
    pub entries_dropped: usize,
    /// Texts (a summary or an explanation) with a number with a unit.
    pub texts_dropped: usize,
    /// Candidates that were sent and that the answer says nothing about.
    pub not_explained: usize,
}

/// How sure the model says it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// A statement or a next step, with places in what was sent (never none for a statement).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    pub text: String,
    pub evidence: Vec<SentFinding>,
    pub confidence: Confidence,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextStep {
    pub text: String,
    /// Empty: it is general advice, not about a finding ([`NextStep::general`]).
    pub evidence: Vec<SentFinding>,
}

impl NextStep {
    pub fn general(&self) -> bool {
        self.evidence.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diagnosis {
    pub statements: Vec<Statement>,
    pub next_steps: Vec<NextStep>,
    /// The model's words; what TMOP itself could not read is in the sources of the findings.
    pub not_measured: Vec<String>,
    /// How many statements are not shown.
    pub statements_dropped: usize,
    /// How many next steps and entries of what was not measured are not shown.
    pub others_dropped: usize,
}

/// The first JSON object in `text` that has every key of `keys`: some models put words around it.
fn object(text: &str, keys: &[&str]) -> Result<Map<String, Value>, NotCheckable> {
    text.match_indices('{')
        .take(MAX_TRIES)
        .find_map(|(at, _)| match serde_json::Deserializer::from_str(&text[at..]).into_iter::<Value>().next() {
            Some(Ok(Value::Object(o))) if keys.iter().all(|k| o.contains_key(*k)) => Some(o),
            _ => None,
        })
        .ok_or(NotCheckable)
}

fn list<'a>(o: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, NotCheckable> {
    o.get(key).and_then(Value::as_array).ok_or(NotCheckable)
}

/// Why a text is not kept.
enum NoText {
    Missing,
    Amount,
}

/// A text of the answer as it may be shown: one line, nothing hidden, not longer than [`MAX_TEXT`].
/// The amount is looked for before the cut.
fn text(v: Option<&Value>) -> Result<String, NoText> {
    let raw = v.and_then(Value::as_str).ok_or(NoText::Missing)?;
    if has_amount(raw) {
        return Err(NoText::Amount);
    }
    let visible: String = raw.chars().map(|c| if c.is_whitespace() || c.is_control() { ' ' } else { c }).filter(|c| !hidden(*c)).collect();
    let words = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        return Err(NoText::Missing);
    }
    Ok(shorten(&words, MAX_TEXT))
}

/// Checks an answer to [`super::request::explain`].
pub fn explained(content: &str, sent: &[SentCandidate]) -> Result<Explained, NotCheckable> {
    let o = object(content, &["summary", "items"])?;
    let mut out = Explained::default();
    let mut keep = |v: Option<&Value>| match text(v) {
        Ok(t) => Some(t),
        Err(NoText::Missing) => None,
        Err(NoText::Amount) => {
            out.texts_dropped += 1;
            None
        }
    };
    out.summary = keep(o.get("summary"));
    let mut items: Vec<Option<ExplainedItem>> = vec![None; sent.len()];
    for v in list(&o, "items")? {
        let id = v.get("candidate_id").and_then(Value::as_str);
        let Some(at) = sent.iter().position(|s| Some(s.id.as_str()) == id) else {
            out.entries_dropped += 1;
            continue;
        };
        let (suggestion, set_back) = suggestion(v.get("suggest").and_then(Value::as_str), sent[at].may_remove);
        if let Some(first) = &mut items[at] {
            out.entries_dropped += 1;
            first.suggestion = first.suggestion.max(suggestion);
            first.set_back |= set_back;
            continue;
        }
        items[at] = Some(ExplainedItem { index: sent[at].index, explanation: keep(v.get("explanation")), suggestion, set_back });
    }
    out.items = items.into_iter().flatten().collect();
    out.not_explained = sent.len() - out.items.len();
    Ok(out)
}

/// The suggestion that holds for the model's word, and whether it was set back (rule 128).
fn suggestion(word: Option<&str>, may_remove: bool) -> (Suggestion, bool) {
    match word {
        Some("remove") if may_remove => (Suggestion::Remove, false),
        Some("keep") => (Suggestion::Keep, false),
        Some("check") => (Suggestion::Check, false),
        _ => (Suggestion::Check, true),
    }
}

/// The findings `v` names, each once; `None` when one of them was not sent or it is no list of ids.
fn evidence(v: Option<&Value>, sent: &[SentFinding]) -> Option<Vec<SentFinding>> {
    let mut out: Vec<SentFinding> = Vec::new();
    for id in v?.as_array()? {
        let id = id.as_str()?;
        let found = sent.iter().find(|s| s.id == id)?;
        if !out.contains(found) {
            out.push(found.clone());
        }
    }
    Some(out)
}

/// The entries of `all` that `check` keeps, at most [`MAX_ENTRIES`], and how many are not kept.
fn kept<T>(all: &[Value], check: impl Fn(&Value) -> Option<T>) -> (Vec<T>, usize) {
    let mut good: Vec<T> = all.iter().filter_map(check).collect();
    good.truncate(MAX_ENTRIES);
    let dropped = all.len() - good.len();
    (good, dropped)
}

/// Checks an answer to [`super::request::diagnose`].
pub fn diagnosis(content: &str, sent: &[SentFinding]) -> Result<Diagnosis, NotCheckable> {
    let o = object(content, &["statements", "next_steps", "not_measured"])?;
    let (statements, statements_dropped) = kept(list(&o, "statements")?, |v| {
        let evidence = evidence(v.get("finding_ids"), sent).filter(|e| !e.is_empty())?;
        let confidence = match v.get("confidence").and_then(Value::as_str) {
            Some("high") => Confidence::High,
            Some("medium") => Confidence::Medium,
            _ => Confidence::Low,
        };
        Some(Statement { text: text(v.get("text")).ok()?, evidence, confidence })
    });
    let (next_steps, steps_dropped) = kept(list(&o, "next_steps")?, |v| {
        // A step may come without the list of ids at all.
        let evidence = match v.get("finding_ids") {
            None | Some(Value::Null) => Vec::new(),
            ids => evidence(ids, sent)?,
        };
        Some(NextStep { text: text(v.get("text")).ok()?, evidence })
    });
    let (not_measured, others) = kept(list(&o, "not_measured")?, |v| text(Some(v)).ok());
    Ok(Diagnosis { statements, next_steps, not_measured, statements_dropped, others_dropped: steps_dropped + others })
}
