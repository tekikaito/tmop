//! What the two panels say (rules 208 to 213). Pure, as [`super::words`]. TMOP's sentences are made from TMOP's own data
//! only. What a model or a server wrote is never in one of them: it stands alone, under its label.

use super::state::Stopped;
use super::words::{self, Line, Tone};
use crate::assistant::answer::{Confidence, Diagnosis, Explained, ExplainedItem, ModelWords, Suggestion};
use crate::assistant::ask::{About, Asks, Checked, Kind, NotTested, Sent, Sheet, Span, Stop, MAX_CHARS};
use crate::assistant::config::Assistant;
use crate::assistant::provider::{Failure, NetError, ProviderError};
use crate::assistant::request::{NoRequest, SentFinding};
use crate::findings::Finding;
use crate::mcp::pctext::make_visible;
use crate::pro::candidates::saved::Row;
use crate::pro::candidates::Level;
use crate::process::format_bytes;
use crate::snapshot::Privacy;
use crate::tools::{cleanup, findings};
use crate::ui::findings_page::{clock, source_line, Tone as PageTone};
use crate::ui::widgets::counted;
use std::time::Duration;

fn line(tone: Tone, text: impl Into<String>) -> Line {
    Line { tone, text: text.into() }
}

fn plain(text: impl Into<String>) -> Line {
    line(Tone::Plain, text)
}

fn warn(text: impl Into<String>) -> Line {
    line(Tone::Warn, text)
}

/// 7500 as "7,500".
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let head = digits.len() % 3;
    let mut out = digits[..head].to_string();
    for (i, c) in digits[head..].char_indices() {
        if i % 3 == 0 && !out.is_empty() {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn is(n: u64) -> &'static str {
    if n == 1 { "is" } else { "are" }
}

pub fn title(kind: Kind) -> &'static str {
    match kind {
        Kind::Cleanup => "Explain these candidates",
        Kind::Findings => "Diagnose these findings",
    }
}

fn page(kind: Kind) -> &'static str {
    match kind {
        Kind::Cleanup => "Candidates",
        Kind::Findings => "Findings",
    }
}

// ---------------------------------------------------------------------------------------------
// The button of the page, and one request at a time.

/// What the button of the page says. `asking`: its request runs. `answered`: there is an answer that is not shown.
pub fn button(kind: Kind, asking: bool, answered: bool) -> &'static str {
    match kind {
        _ if asking => "Assistant is answering\u{2026}",
        _ if answered => "Show the model's answer",
        Kind::Cleanup => "Explain with the assistant",
        Kind::Findings => "Diagnose with the assistant",
    }
}

pub const BUTTON_TIP: &str = "Shows what would be sent to the model you set up. Nothing is sent before you press Send.";
pub const STILL_TESTING: &str = "The test in Settings, Assistant is still running. TMOP asks the model one thing at a time.";
pub const STILL_ENDING: &str = "A request that was cancelled is still ending.";

pub fn still_asking(kind: Kind) -> String {
    format!("The model is still answering the question of the page {}. TMOP asks it one thing at a time.", page(kind))
}

// ---------------------------------------------------------------------------------------------
// Before anything is sent.

pub const PREPARING: &str = "Preparing the question. Nothing is sent yet. The key store may want you to unlock it.";
pub const NOTHING_SENT: &str = "Nothing has been sent yet.";
pub const SPANS: [(Span, &str); 2] = [(Span::Day, "Last 24 hours"), (Span::Week, "Last 7 days")];

/// Where the question goes, for an address on this PC. For any other the notice of the header is shown.
pub fn here(settings: &Assistant) -> Option<Line> {
    let address = settings.base_url.address()?;
    address.notice().is_none().then(|| plain(format!("{} is on this PC. {}", address.host(), words::ON_THIS_PC)))
}

pub fn model(settings: &Assistant) -> String {
    format!("Model: {}", make_visible(&settings.model))
}

pub fn privacy(level: Privacy) -> String {
    let (name, what) = words::privacy_words(level);
    format!("What may be sent: {name} ({what}). {}", words::NEVER_SENT)
}

fn all_of(about: &About) -> u64 {
    match about {
        About::Cleanup(l) => l.result.total_worked_out.value.unwrap_or(0).saturating_sub(l.result.left_out_gone.value.unwrap_or(0)),
        About::Findings(l, _) => l.result.total + l.result.as_it_is_now.total,
    }
}

/// How many entries are in the request, and what was left out of it.
pub fn counts(about: &About, asks: &Asks) -> Vec<Line> {
    let (one, many, first) = match about {
        About::Cleanup(_) => ("candidate", "candidates", "the largest"),
        About::Findings(..) => ("finding", "findings", "the worst"),
    };
    let (sent, all) = (asks.sent.count() as u64, all_of(about).max(asks.sent.count() as u64));
    let mut out = Vec::new();
    out.push(if sent == all {
        plain(if all == 1 { format!("The one {one} is in the request.") } else { format!("All {all} {many} are in the request.") })
    } else {
        let left = all - sent;
        warn(format!("{sent} of {all} {many} {} in the request, {first} first. {left} {} left out: TMOP keeps a request below {} characters, because many models on a PC cannot read more.", is(sent), is(left), thousands(MAX_CHARS)))
    });
    let short = asks.trimmed.shortened as u64;
    if short > 0 {
        out.push(plain(format!("{short} of them {} sent without the longest texts, for the same reason.", is(short))));
    }
    let sources = asks.trimmed.sources_shortened as u64;
    if sources > 0 {
        out.push(plain(format!("Why {} could not be read in full is too long and not in the request.", counted(sources, "source", "sources"))));
    }
    out
}

/// What is said about the key: `true` for a warning that must not be missed.
pub fn key(asks: &Asks) -> Option<(bool, String)> {
    match asks.key_warning {
        Some(w) => Some((true, format!("{w}. An address with https:// avoids that."))),
        None => asks.has_key.then(|| (false, "Your key for this address goes with it. In what is shown here it is hidden.".into())),
    }
}

/// Said before a question to a model that thought in its test although it was asked not to.
pub fn thinks(settings: &Assistant) -> Option<Line> {
    settings.known().filter(|p| p.thinks_anyway).map(|_| plain(format!("In its test this model thought before it answered, although TMOP asked it not to. Thinking counts towards the {} tokens an answer may have, so there may be none left for the answer.", thousands(settings.max_tokens as usize))))
}

/// Why there is nothing to send.
pub fn no_request(about: &About, why: NoRequest) -> Line {
    match (about, why) {
        (_, NoRequest::NoRoom) => warn(format!("Nothing can be sent: not even one entry fits below the {} characters of a request.", thousands(MAX_CHARS))),
        (About::Cleanup(l), _) if l.result.privacy == Privacy::Numbers => warn("Nothing can be sent: at the level Numbers the list of candidates is left out. Another level can be chosen in Settings, Assistant."),
        (About::Cleanup(_), _) => plain("There is no candidate to ask about."),
        // What TMOP can say of the read; never "no problems".
        (About::Findings(l, _), _) => plain(format!("There is no finding to ask about. {}", l.result.conclusion.as_str())),
    }
}

/// What TMOP could not read or did not look at. TMOP says it whatever the model wrote (rule 213).
pub fn gaps(about: &About) -> Vec<Line> {
    match about {
        About::Cleanup(l) => cleanup_gaps(&l.result),
        About::Findings(l, _) => findings_gaps(l),
    }
}

fn cleanup_gaps(c: &cleanup::Cleanup) -> Vec<Line> {
    let mut parts = Vec::new();
    match c.scan.as_ref().map(|s| s.folders_not_read) {
        Some(0) => {}
        Some(n) => parts.push(format!("{} could not be read in this scan", counted(n, "folder", "folders"))),
        None => parts.push("nothing is known of the scan".into()),
    }
    for k in c.categories.value.iter().flatten() {
        if k.state.as_str() != "worked out" {
            parts.push(format!("{}: {}", k.title.as_str(), k.state.as_str()));
        } else if let Some(note) = &k.left_out {
            let what = note.value.as_ref().map(|t| format!(" ({})", make_visible(t.as_str()))).unwrap_or_default();
            parts.push(format!("{}: not everything was looked at{what}", k.title.as_str()));
        }
    }
    let mut out = Vec::new();
    if !parts.is_empty() {
        out.push(warn(format!("TMOP did not look at everything, so there can be more candidates than these. {}.", parts.join("; "))));
    }
    if let Some(gone) = c.left_out_gone.value.filter(|n| *n > 0) {
        out.push(warn(format!("{} of the list on this page {} not there any more, so TMOP left {} out.", counted(gone, "candidate", "candidates"), is(gone), if gone == 1 { "it" } else { "them" })));
    }
    if c.not_checked > 0 {
        out.push(warn(format!("Of {} TMOP could not find out whether {} still there.", counted(c.not_checked, "candidate", "candidates"), if c.not_checked == 1 { "it is" } else { "they are" })));
    }
    out
}

fn findings_gaps(l: &findings::Listed) -> Vec<Line> {
    let mut out = Vec::new();
    for (status, s) in l.sources.iter().zip(&l.result.sources) {
        if s.state.as_str() == "read" && s.covers_range {
            continue;
        }
        let (text, tone) = source_line(status);
        let short = if s.covers.is_some() && !s.covers_range { " \u{b7} does not cover the whole time range" } else { "" };
        out.push(line(if tone == PageTone::Muted { Tone::Plain } else { Tone::Warn }, format!("{}{short}", make_visible(&text))));
    }
    if !out.is_empty() {
        out.insert(0, warn("TMOP could not read everything, so there can be problems that are not listed here:"));
    }
    out
}

/// The time range of a diagnosis. `offset`: seconds east of UTC.
pub fn range(span: Span, read_at: i64, offset: i64) -> String {
    let back = match span {
        Span::Day => "24 hours",
        Span::Week => "7 days",
    };
    format!("What was recorded in the {back} before the read at {}, and how devices and drives were at that read.", clock(read_at, offset))
}

/// How long it takes.
pub fn patience(settings: &Assistant) -> String {
    format!("An answer can take minutes. TMOP waits at most {}.", elapsed(Duration::from_secs(settings.timeout_seconds.into())))
}

/// "45 s", "3 min 05 s".
pub fn elapsed(d: Duration) -> String {
    match (d.as_secs() / 60, d.as_secs() % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s:02} s"),
    }
}

// ---------------------------------------------------------------------------------------------
// The answer.

pub const FROM_A_MODEL: &str = "Answer from a model. It can be wrong.";

pub fn changed_nothing(kind: Kind) -> &'static str {
    match kind {
        Kind::Cleanup => "It ticked nothing and changed no level. Look at each file yourself before you remove it.",
        Kind::Findings => "What TMOP recorded stands under each statement. The model changed nothing on this PC.",
    }
}

/// Whose answer it is, and what could go with the question.
pub fn from(settings: &Assistant, about: &About, took: Duration) -> String {
    let host = settings.base_url.address().map_or("", |a| a.host());
    format!("From {} at {host}, after {}. What could be sent: {}.", make_visible(&settings.model), elapsed(took), words::privacy_words(about.privacy()).0)
}

/// The page has another list than the one the answer is about.
pub fn older(kind: Kind) -> Line {
    warn(match kind {
        Kind::Cleanup => "The list of candidates has changed since. This answer is about the list as it was.",
        Kind::Findings => "The sources were read again since. This answer is about the earlier read.",
    })
}

/// TMOP's own line in place of the model's summary: the candidates of the request by level, and their size.
pub fn own_summary(l: &cleanup::Listed, sent: &Sent) -> String {
    let Sent::Candidates(sent) = sent else { return String::new() };
    let rows: Vec<&Row> = sent.iter().filter_map(|s| l.rows.get(s.index)).collect();
    let levels: Vec<String> = Level::ALL.into_iter().map(|v| (v, rows.iter().filter(|r| r.level == v).count())).filter(|(_, n)| *n > 0).map(|(v, n)| format!("{n} \u{201c}{}\u{201d}", v.label())).collect();
    let bytes = rows.iter().fold(0u64, |n, r| n.saturating_add(r.size));
    format!("TMOP's own count of what was asked about: {}, {} in all (a file in two groups counts twice). By TMOP's level: {}.", counted(rows.len() as u64, "candidate", "candidates"), format_bytes(bytes as f64), levels.join(", "))
}

/// TMOP's own facts about a candidate.
pub fn own_facts(r: &Row) -> String {
    let warned = if r.warned { " \u{b7} TMOP's delete check warns about it" } else { "" };
    format!("{} \u{b7} {}{warned}", format_bytes(r.size as f64), r.category.title())
}

pub fn suggestion(i: &ExplainedItem) -> Line {
    let word = match i.suggestion {
        Suggestion::Remove => "remove it",
        Suggestion::Check => "check it first",
        Suggestion::Keep => "keep it",
    };
    if i.set_back {
        warn(format!("The model's suggestion was not one that TMOP allows here. TMOP set it back, and this holds: {word}."))
    } else {
        plain(format!("The model suggests: {word}."))
    }
}

pub fn no_explanation(i: &ExplainedItem) -> &'static str {
    if i.set_back { "Its explanation is not shown, because it goes with that suggestion." } else { "There is no explanation that TMOP can show." }
}

pub fn confidence(c: Confidence) -> &'static str {
    match c {
        Confidence::Low => "How sure the model says it is: low, or it did not say",
        Confidence::Medium => "How sure the model says it is: medium",
        Confidence::High => "How sure the model says it is: high",
    }
}

/// TMOP's own finding behind one that was sent.
pub fn own_finding<'a>(l: &'a findings::Listed, s: &SentFinding) -> Option<&'a Finding> {
    if s.now { &l.now } else { &l.recorded }.get(s.index)
}

/// How many texts of the answer are not shown, and why, in plain words. `None`: all of them are.
pub fn not_shown(checked: &Checked) -> Option<Line> {
    let mut why: Vec<(usize, &str)> = Vec::new();
    match checked {
        Checked::Cleanup(e) => {
            why.push((e.entries_dropped, "about a candidate that was not sent, or about one for the second time"));
            why.push((e.items.iter().filter(|i| i.set_back && i.explanation.is_none()).count(), "with a suggestion that TMOP does not allow"));
            why.push((e.explanations_dropped.figure, FIGURE));
            why.push((e.explanations_dropped.number, NUMBER));
            why.push((usize::from(e.summary_not_shown), "the model's summary, in place of which TMOP writes its own line"));
        }
        Checked::Findings(d) => {
            let of_known = d.without_evidence + d.with_other_number.figure + d.with_other_number.number;
            why.push((d.without_evidence, "without a finding that was sent as evidence"));
            why.push((d.with_other_number.figure, FIGURE));
            why.push((d.with_other_number.number, NUMBER));
            why.push((d.statements_dropped.saturating_sub(of_known), "without words, or more than TMOP shows"));
            why.push((d.others_dropped, "next steps or notes that name something TMOP did not send, or have no words"));
            why.push((d.others_too_many, "next steps or notes more than TMOP asks for"));
        }
    }
    why.retain(|(n, _)| *n > 0);
    let n = why.iter().map(|(n, _)| n).sum::<usize>() as u64;
    let why: Vec<String> = why.iter().map(|(n, w)| format!("{n} {w}")).collect();
    (n > 0).then(|| plain(format!("{} of the answer {} not shown: {}.", counted(n, "text", "texts"), is(n), why.join("; "))))
}

const FIGURE: &str = "with a figure that TMOP did not send for it";
const NUMBER: &str = "with a number that TMOP did not send for it";

/// Candidates of the request about which the answer says nothing.
pub fn not_explained(e: &Explained) -> Option<Line> {
    (e.not_explained > 0).then(|| plain(format!("The answer says nothing usable about {} of the request.", counted(e.not_explained as u64, "candidate", "candidates"))))
}

/// Said in place of the statements when none can be shown.
pub fn no_statement(d: &Diagnosis) -> Option<Line> {
    d.statements.is_empty().then(|| warn("There is no statement about the findings that TMOP can show. That does not mean that all is well."))
}

pub const NOT_MEASURED: &str = "What the model says was not measured";

// ---------------------------------------------------------------------------------------------
// No answer.

const LIMIT: &str = "The limit is maxTokens in the settings file";

/// Why there is no answer, and what can be done about it.
pub fn stopped(settings: &Assistant, sent: Option<&Sheet>, why: &Stopped) -> Vec<Line> {
    let has_key = sent.and_then(|s| s.asks.as_ref().ok()).is_some_and(|a| a.has_key);
    let text = match why {
        Stopped::Why(stop) => why_stopped(settings, stop, has_key),
        Stopped::SettingsChanged => "The settings of the assistant or its key were changed, so what was prepared here is out of date.".into(),
        Stopped::ListChanged => "The list on this page has changed, so what was prepared here is out of date.".into(),
        Stopped::Moved => "Another address or model was set while the request ran. TMOP cancelled it and shows nothing of its answer.".into(),
        Stopped::Cancelled => "Cancelled.".into(),
        Stopped::Lost => "It ended without a result.".into(),
    };
    let mut out = vec![warn(text)];
    // The words of a refusal are not shown here: they would be an answer that nothing checked.
    if let Stopped::Why(Stop::Failed(f @ Failure::Provider { error: ProviderError::Status { .. }, .. })) = why {
        out.extend(words::foreign_words(f));
    }
    out.push(plain(reach(sent.is_some(), why).0));
    out
}

/// Whether the question got to the model, as far as TMOP knows, and what the button for its text says. `pressed`: *Send*
/// was pressed.
pub fn reach(pressed: bool, why: &Stopped) -> (&'static str, &'static str) {
    use NetError::*;
    match why {
        _ if !pressed => ("Nothing was sent.", WHAT_IS_SENT),
        Stopped::Why(Stop::Failed(Failure::Net(NoConnection | NetError::NotSent | NoCurl))) => ("The question was not sent.", WHAT_IS_SENT),
        Stopped::Why(Stop::Failed(Failure::Net(_)) | Stop::Cancelled) | Stopped::Cancelled | Stopped::Moved | Stopped::Lost => ("The question may have reached the model already.", WHAT_WAS_SENT),
        _ => ("The question had been sent.", WHAT_WAS_SENT),
    }
}

pub const WHAT_IS_SENT: &str = "What is sent?";
pub const WHAT_WAS_SENT: &str = "What was sent?";

fn why_stopped(settings: &Assistant, stop: &Stop, has_key: bool) -> String {
    let tokens = thousands(settings.max_tokens as usize);
    let cut = |thought: bool| {
        let thinking = if thought { " The model thought before it answered, and that counts too." } else { "" };
        format!("The answer reached the limit of {tokens} tokens before its end, so TMOP shows nothing of it.{thinking} {LIMIT}. A model that does not think needs less.")
    };
    match stop {
        Stop::NotReady(why) => format!("{why}."),
        Stop::NotTested(NotTested::Unknown) => "This model has not been tested at this address. Run the test first: Settings, Assistant, Test.".into(),
        Stop::NotTested(NotTested::NoAnswer) => "In its last test this model gave no answer. Run the test again: Settings, Assistant, Test.".into(),
        Stop::Identity(_) => "TMOP could not read the name of the user or of this PC, so it cannot leave them out of the texts. At the level Numbers, in Settings, Assistant, no names are sent.".into(),
        Stop::List => "TMOP could not put the list together in the form it passes on.".into(),
        Stop::NotSent => "There was nothing to send.".into(),
        Stop::Cancelled => "Cancelled.".into(),
        Stop::CutOff { thought } => cut(*thought),
        Stop::Failed(Failure::Provider { error: ProviderError::CutOffEmpty { thought }, .. }) => cut(*thought),
        Stop::Failed(f) => {
            let wait = match f {
                Failure::Provider { retry_after: Some(s), .. } => format!(" The service asks to wait {} before the next try.", elapsed(Duration::from_secs(*s))),
                _ => String::new(),
            };
            let words = settings.base_url.address().map_or_else(String::new, |a| words::failure_words(f, a, has_key));
            format!("{}{}{wait}", words, if words.ends_with(['.', '?', '!', '\u{2026}']) { "" } else { "." })
        }
        Stop::Filtered => "The service ended the answer with its content filter, so TMOP shows nothing of it.".into(),
        Stop::NotCheckable => "The model gave no answer that TMOP can check, so TMOP shows nothing of it. Another try, or another model, can help.".into(),
    }
}

/// The label over any text of the model.
pub const LABEL: &str = ModelWords::LABEL;

#[cfg(test)]
#[path = "panel_words_tests.rs"]
mod tests;
