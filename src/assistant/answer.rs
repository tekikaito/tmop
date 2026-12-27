//! What of a model's answer may be shown. Rules 128 to 131.
//!
//! The checks take the answer's text and what was sent ([`super::request::Prepared::sent`]), and give
//! types that hold nothing else. A suggestion here is only a word next to an item: nothing is ticked or
//! removed by it.

use super::amount::{amounts, check, Figure, Sent, Unsent, BYTES, DAYS, TIMES};
use super::request::{SentCandidate, SentFinding, AGE_WORDS, MAX_NEXT_STEPS, MAX_NOT_MEASURED, SIZE_WORDS};
use crate::findings::shorten;
use crate::mcp::pctext::hidden;
use crate::mcp::Cancel;
use serde_json::{Map, Value};
use std::cell::Cell;
use std::fmt;

/// The most characters of one text of an answer.
pub const MAX_TEXT: usize = 1_000;
/// The most statements. Of next steps and what was not measured TMOP shows no more than it asks for (rule 215).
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
    /// The model wrote a summary. Its text is not kept: no level of TMOP stands beside it, so nothing would set
    /// "all of them are safe to remove" right. TMOP writes that line itself (rule 205).
    pub summary_not_shown: bool,
    /// In the order in which they were sent, each at most once.
    pub items: Vec<ExplainedItem>,
    /// Entries about nothing that was sent, second entries for one item, and entries of the wrong form.
    pub entries_dropped: usize,
    /// Items without an explanation because of a number TMOP did not send for them (rule 130). An entry that is
    /// in `entries_dropped` is not in here.
    pub explanations_dropped: Unsents,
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
    /// those not shown.
    pub without_evidence: usize,
    /// How many of those with evidence hold a number that TMOP did not send for the findings they name
    /// (rule 130). The rest of those not shown have no text, or there are too many.
    pub with_other_number: Unsents,
    /// How many next steps and entries of what was not measured are not shown because of what is in them.
    pub others_dropped: usize,
    /// How many of them could be shown and are more than TMOP asks for (rule 215).
    pub others_too_many: usize,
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
    Unsent(Unsent),
}

/// A sentence of TMOP without the names in it. TMOP writes each name in curly quotes and none inside it
/// ([`crate::findings::quoted`]). `None` when a quote has no partner: then it is not known what is a name.
fn own_words(sentence: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = sentence;
    while let Some(at) = rest.find(['\u{201C}', '\u{201D}']) {
        let (before, from) = rest.split_at(at);
        let name = from.strip_prefix('\u{201C}')?;
        out.push_str(before);
        // Ends what stands before it, so that no figure is made of the two sides.
        out.push_str(" ; ");
        let end = name.find(['\u{201C}', '\u{201D}'])?;
        rest = name[end..].strip_prefix('\u{201D}')?;
    }
    out.push_str(rest);
    Some(out)
}

/// Every number in an entry as it was sent: the values and texts, names too, but no ids and nothing TMOP did
/// not say about the entry itself.
fn add_numbers(v: &Value, to: &mut Sent) {
    match v {
        Value::Number(n) => to.add(&n.to_string()),
        Value::String(s) => to.add(s),
        Value::Array(a) => a.iter().for_each(|v| add_numbers(v, to)),
        Value::Object(o) => o.iter().filter(|(k, _)| !matches!(k.as_str(), "id" | "rule" | "evidence_left_out")).for_each(|(_, v)| add_numbers(v, to)),
        Value::Null | Value::Bool(_) => {}
    }
}

/// What TMOP sent about a finding. Its figures are those of its sentence. Not those in a name or in the data
/// of a record, which any program can write, and not `count`: of a finding about how something is now that is a
/// number of things.
fn sent_of_finding(entry: &Value) -> Sent {
    let own = entry["text"]["pc_text"].as_str().and_then(own_words).unwrap_or_default();
    let has = |word: &str| own.split(|c: char| !c.is_alphanumeric()).any(|w| w == word);
    let words = [("once", 1), ("twice", 2)].into_iter().filter(|(w, _)| has(w)).map(|(_, n)| Figure::new(n, TIMES));
    let mut sent = Sent::of(amounts(&own).into_iter().flatten().chain(words).collect());
    add_numbers(entry, &mut sent);
    sent
}

/// How the reasons of [`crate::pro::candidates`] that say an age begin. No name stands before the age.
const AGE_AFTER: &[&str] = &[
    "Not changed for ",
    "Setup file not changed for ",
    "Archive not changed for ",
    "Disk image not changed for ",
    "TMOP found no installed app, service, startup entry or running program for this folder. It does not check scheduled tasks, Store apps or other users' apps. The folder may still hold an app's data (saves, mail, keys). Nothing in it changed for ",
];

/// What TMOP sent about a candidate. Its figures are its size and its age, as numbers and in words, and the age in
/// the words of the reason ([`AGE_AFTER`]). Not those in its name, its path or the rest of a reason, which can
/// hold names.
fn sent_of_candidate(entry: &Value) -> Sent {
    let size = entry["size_bytes"].as_u64().map(|n| Figure::new(n, BYTES));
    let days = entry["unchanged_days_at_scan"].as_u64().map(|n| Figure::new(n, DAYS));
    let words = [SIZE_WORDS, AGE_WORDS].into_iter().filter_map(|k| entry[k].as_str());
    let reason = entry["reason_in_full"]["pc_text"].as_str().unwrap_or_default();
    let age = AGE_AFTER.iter().find_map(|a| reason.strip_prefix(a)).map(|r| r.split([';', '.']).next().unwrap_or(r));
    let plain = |a: &&str| a.split_once(' ').is_some_and(|(n, unit)| n.bytes().all(|b| b.is_ascii_digit()) && unit.bytes().all(|b| b.is_ascii_lowercase()));
    let mut sent = Sent::of(size.into_iter().chain(days).chain(words.chain(age.filter(plain)).flat_map(amounts).flatten()).collect());
    add_numbers(entry, &mut sent);
    sent
}

/// A text of the answer as it may be shown: one line, nothing hidden, not longer than [`MAX_TEXT`]. Every
/// amount in it has to be one of `figures`, and every other number one of `numbers`, or `cited` before
/// "problems" (rule 130). They are looked for
/// before the cut.
fn text(v: Option<&Value>, figures: &[&Sent], numbers: &[&Sent], cited: Option<usize>) -> Result<String, NoText> {
    let raw = v.and_then(Value::as_str).ok_or(NoText::Missing)?;
    check(raw, figures, numbers, cited).map_err(NoText::Unsent)?;
    let visible: String = raw.chars().map(|c| if c.is_whitespace() || c.is_control() { ' ' } else { c }).filter(|c| !hidden(*c)).collect();
    let words = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        return Err(NoText::Missing);
    }
    Ok(shorten(&words, MAX_TEXT))
}

/// How many texts were dropped for a number that TMOP did not send for what the text is about, each counted
/// once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unsents {
    /// For an amount, a number with a unit.
    pub figure: usize,
    /// For a number without one.
    pub number: usize,
}

impl Unsents {
    fn add(&mut self, why: Unsent) {
        match why {
            Unsent::Figure => self.figure += 1,
            Unsent::Number => self.number += 1,
        }
    }
}

/// Checks an answer to [`super::request::explain`].
pub fn explained(content: &str, sent: &[SentCandidate], cancel: &Cancel) -> Result<Explained, NoAnswer> {
    let o = object(content, &["summary", "items"], cancel)?;
    let summary_not_shown = o.get("summary").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty());
    let mut out = Explained { summary_not_shown, ..Default::default() };
    let numbers: Vec<Sent> = sent.iter().map(|s| sent_of_candidate(&s.entry)).collect();
    // Each with why it has no explanation, when that is a number.
    let mut items: Vec<Option<(ExplainedItem, Option<Unsent>)>> = vec![None; sent.len()];
    for v in list(&o, "items")? {
        let id = v.get("candidate_id").and_then(Value::as_str);
        let Some(at) = sent.iter().position(|s| Some(s.id.as_str()) == id) else {
            out.entries_dropped += 1;
            continue;
        };
        let (suggestion, set_back) = suggestion(v.get("suggest").and_then(Value::as_str), sent[at].may_remove);
        // With a suggestion that was set back the text argues for the one TMOP does not allow.
        let explanation = if set_back { Err(NoText::Missing) } else { text(v.get("explanation"), &[&numbers[at]], &[&numbers[at]], None) };
        let why = match explanation {
            Err(NoText::Unsent(why)) => Some(why),
            _ => None,
        };
        let new = (ExplainedItem { index: sent[at].index, explanation: explanation.ok().map(ModelWords), suggestion, set_back }, why);
        items[at] = Some(match items[at].take() {
            None => new,
            Some(first) => {
                out.entries_dropped += 1;
                let set_back = first.0.set_back || set_back;
                // The text goes with its suggestion.
                let ((mut holds, mut why), other) = if new.0.suggestion > first.0.suggestion { (new, None) } else { let same = new.0.suggestion == first.0.suggestion; (first, same.then_some(new)) };
                if let (None, Some((other, other_why))) = (&holds.explanation, other) {
                    why = if other.explanation.is_some() { None } else { why.or(other_why) };
                    holds.explanation = other.explanation;
                }
                (ExplainedItem { set_back, ..holds }, why)
            }
        });
    }
    for (item, why) in items.into_iter().flatten() {
        why.into_iter().for_each(|w| out.explanations_dropped.add(w));
        out.items.push(item);
    }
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

/// The first `most` entries of `all` that `check` lets through, how many it does not, and how many are too many.
fn kept<T>(all: &[Value], most: usize, check: impl Fn(&Value) -> Option<T>) -> (Vec<T>, usize, usize) {
    let mut good: Vec<T> = all.iter().filter_map(check).collect();
    let bad = all.len() - good.len();
    let too_many = good.len().saturating_sub(most);
    good.truncate(most);
    (good, bad, too_many)
}

/// Checks an answer to [`super::request::diagnose`].
pub fn diagnosis(content: &str, sent: &[SentFinding], cancel: &Cancel) -> Result<Diagnosis, NoAnswer> {
    let o = object(content, &["statements", "next_steps", "not_measured"], cancel)?;
    let based = |v: &Value| evidence(v.get("finding_ids"), sent).filter(|e| !e.is_empty());
    let all = list(&o, "statements")?;
    let without_evidence = all.iter().filter(|v| based(v).is_none()).count();
    let numbers: Vec<Sent> = sent.iter().map(|s| sent_of_finding(&s.entry)).collect();
    let of = |evidence: &[SentFinding]| -> Vec<&Sent> { sent.iter().zip(&numbers).filter(|(s, _)| evidence.contains(s)).map(|(_, n)| n).collect() };
    // What names no finding may name any number that was sent.
    let any: Vec<&Sent> = numbers.iter().collect();
    let with_other_number = Cell::new(Unsents::default());
    let (statements, bad, too_many) = kept(all, MAX_ENTRIES, |v| {
        let evidence = based(v)?;
        let confidence = match v.get("confidence").and_then(Value::as_str) {
            Some("high") => Confidence::High,
            Some("medium") => Confidence::Medium,
            _ => Confidence::Low,
        };
        let of_these = of(&evidence);
        let text = text(v.get("text"), &of_these, &of_these, Some(evidence.len()));
        if let Err(NoText::Unsent(why)) = text {
            let mut n = with_other_number.get();
            n.add(why);
            with_other_number.set(n);
        }
        Some(Statement { text: text.ok()?, evidence, confidence })
    });
    let (next_steps, bad_steps, more_steps) = kept(list(&o, "next_steps")?, MAX_NEXT_STEPS, |v| {
        // A step may come without the list of ids at all.
        let evidence = match v.get("finding_ids") {
            None | Some(Value::Null) => Vec::new(),
            ids => evidence(ids, sent)?,
        };
        let numbers = if evidence.is_empty() { any.clone() } else { of(&evidence) };
        let basis = if evidence.is_empty() { Basis::GeneralAdvice } else { Basis::Findings(evidence) };
        // What to do next is no reading: a figure in it ("wait 14 days") is the model's own.
        Some(NextStep { text: text(v.get("text"), &[], &numbers, None).ok()?, basis })
    });
    let (model_says_not_measured, bad_notes, more_notes) = kept(list(&o, "not_measured")?, MAX_NOT_MEASURED, |v| text(Some(v), &[], &any, None).ok().map(ModelWords));
    Ok(Diagnosis { statements, next_steps, model_says_not_measured, statements_dropped: bad + too_many, without_evidence, with_other_number: with_other_number.get(), others_dropped: bad_steps + bad_notes, others_too_many: more_steps + more_notes })
}
