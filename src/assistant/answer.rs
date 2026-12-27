//! What of a model's answer may be shown. Rules 128 to 131.
//!
//! The checks take the answer's text and what was sent ([`super::request::Prepared::sent`]), and give
//! types that hold nothing else. A suggestion here is only a word next to an item: nothing is ticked or
//! removed by it.

use super::amount::has_amount;
use super::request::{SentCandidate, SentFinding};
use crate::findings::shorten;
use crate::mcp::pctext::hidden;
use crate::mcp::Cancel;
use serde_json::{Map, Value};
use std::fmt;

/// The most characters of one text of an answer.
pub const MAX_TEXT: usize = 1_000;
/// The most statements, next steps and entries of what was not measured, each.
pub const MAX_ENTRIES: usize = 30;
/// The longest answer that is looked at, in bytes. One with every entry at its longest is far shorter.
pub const MAX_ANSWER_BYTES: usize = 256 * 1024;
/// How many bytes are looked at in all, when several places could be the beginning of the JSON object.
const MAX_BYTES_TRIED: usize = 4 * MAX_ANSWER_BYTES;
/// How deep objects and lists may stand in each other; the answers have four.
const MAX_DEPTH: usize = 12;

/// Why nothing of an answer can be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// It is not the JSON that was asked for, so nothing in it can be checked.
    NotCheckable,
    Cancelled,
}

impl fmt::Display for NoAnswer {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            NoAnswer::NotCheckable => "The model gave no checkable answer",
            NoAnswer::Cancelled => "Cancelled",
        })
    }
}

impl std::error::Error for NoAnswer {}

/// Text of the model that rests on no reading of TMOP, or whose meaning TMOP did not check. A page has to
/// show it with [`ModelWords::LABEL`] and never as a finding (rule 129).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelWords(String);

impl ModelWords {
    pub const LABEL: &str = "The model's own words, not a reading of TMOP";

    pub fn text(&self) -> &str {
        &self.0
    }
}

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
    /// `None`: the model gave none, or it was dropped (rules 128 and 130). What it says about safety is
    /// not checked: show TMOP's own level next to it.
    pub explanation: Option<ModelWords>,
    pub suggestion: Suggestion,
    /// The model suggested something less careful than TMOP allows, or no known word.
    pub set_back: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Explained {
    pub summary: Option<ModelWords>,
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

/// What a next step rests on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Basis {
    /// At least one finding that was sent.
    Findings(Vec<SentFinding>),
    /// Nothing TMOP read. A page has to say so with [`Basis::GENERAL`].
    GeneralAdvice,
}

impl Basis {
    pub const GENERAL: &str = "General advice, not based on a reading";
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextStep {
    pub text: String,
    pub basis: Basis,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diagnosis {
    pub statements: Vec<Statement>,
    pub next_steps: Vec<NextStep>,
    /// What the model says was not measured. Not what TMOP could not read: that is in the sources of the
    /// [`crate::tools::findings::Findings`], and the two must never be one list.
    pub model_says_not_measured: Vec<ModelWords>,
    /// How many statements are not shown.
    pub statements_dropped: usize,
    /// How many of the answer's statements name no finding, or one that was not sent. Each of them is one of
    /// those not shown; the others are not shown because of their text, or because there are too many.
    pub without_evidence: usize,
    /// How many next steps and entries of what was not measured are not shown.
    pub others_dropped: usize,
}

/// The length of the JSON object or list `s` begins with, going by its brackets and strings; `Err` with how
/// much was looked at when it does not end or is deeper than [`MAX_DEPTH`].
fn extent(s: &str) -> Result<usize, usize> {
    let (mut depth, mut inside, mut escaped) = (0usize, false, false);
    for (at, b) in s.bytes().enumerate() {
        if inside {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => inside = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => inside = true,
            b'{' | b'[' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(at + 1);
                }
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Ok(at + 1);
                }
            }
            _ => {}
        }
    }
    Err(s.len())
}

/// The first JSON object in `text` that has every key of `keys`: some models put words around it. What it
/// costs is bounded ([`MAX_ANSWER_BYTES`], [`MAX_BYTES_TRIED`]).
fn object(text: &str, keys: &[&str], cancel: &Cancel) -> Result<Map<String, Value>, NoAnswer> {
    if text.len() > MAX_ANSWER_BYTES {
        return Err(NoAnswer::NotCheckable);
    }
    let mut left = MAX_BYTES_TRIED;
    for (at, _) in text.match_indices('{') {
        if cancel.is_cancelled() {
            return Err(NoAnswer::Cancelled);
        }
        let found = extent(&text[at..]);
        let (Ok(cost) | Err(cost)) = found;
        left = left.checked_sub(cost).ok_or(NoAnswer::NotCheckable)?;
        if let Some(Value::Object(o)) = found.ok().and_then(|n| serde_json::from_str(&text[at..at + n]).ok()) {
            if keys.iter().all(|k| o.contains_key(*k)) {
                return Ok(o);
            }
        }
    }
    Err(if cancel.is_cancelled() { NoAnswer::Cancelled } else { NoAnswer::NotCheckable })
}

fn list<'a>(o: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, NoAnswer> {
    o.get(key).and_then(Value::as_array).ok_or(NoAnswer::NotCheckable)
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
pub fn explained(content: &str, sent: &[SentCandidate], cancel: &Cancel) -> Result<Explained, NoAnswer> {
    let o = object(content, &["summary", "items"], cancel)?;
    let mut out = Explained::default();
    let mut keep = |v: Option<&Value>| match text(v) {
        Ok(t) => Some(ModelWords(t)),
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
        // With a suggestion that was set back the text argues for the one TMOP does not allow.
        let explanation = if set_back { None } else { keep(v.get("explanation")) };
        let new = ExplainedItem { index: sent[at].index, explanation, suggestion, set_back };
        items[at] = Some(match items[at].take() {
            None => new,
            Some(first) => {
                out.entries_dropped += 1;
                let set_back = first.set_back || set_back;
                // The text goes with its suggestion.
                let (mut holds, other) = if new.suggestion > first.suggestion { (new, None) } else { let same = new.suggestion == first.suggestion; (first, same.then_some(new)) };
                holds.explanation = holds.explanation.or(other.and_then(|o| o.explanation));
                ExplainedItem { set_back, ..holds }
            }
        });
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
pub fn diagnosis(content: &str, sent: &[SentFinding], cancel: &Cancel) -> Result<Diagnosis, NoAnswer> {
    let o = object(content, &["statements", "next_steps", "not_measured"], cancel)?;
    let based = |v: &Value| evidence(v.get("finding_ids"), sent).filter(|e| !e.is_empty());
    let all = list(&o, "statements")?;
    let without_evidence = all.iter().filter(|v| based(v).is_none()).count();
    let (statements, statements_dropped) = kept(all, |v| {
        let evidence = based(v)?;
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
        let basis = if evidence.is_empty() { Basis::GeneralAdvice } else { Basis::Findings(evidence) };
        Some(NextStep { text: text(v.get("text")).ok()?, basis })
    });
    let (model_says_not_measured, others) = kept(list(&o, "not_measured")?, |v| text(Some(v)).ok().map(ModelWords));
    Ok(Diagnosis { statements, next_steps, model_says_not_measured, statements_dropped, without_evidence, others_dropped: steps_dropped + others })
}
