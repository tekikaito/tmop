//! What the two panels say (rules 208 to 213). Pure, as [`super::words`]. TMOP's sentences are made from TMOP's own data
//! only. What a model or a server wrote is never in one of them: it stands alone, under its label. The language is the one of
//! the page; what is sent to a model is made in [`crate::assistant`] and stays English.

use crate::i18n::{label, said_in_english, Id, Label, Lang};
use crate::tr;
use super::state::{NotNow, Stopped};
use super::words::{self, Line, Tone};
use crate::assistant::answer::{Confidence, Diagnosis, Explained, ExplainedItem, Suggestion};
use crate::assistant::ask::{About, Asks, Checked, Kind, NotTested, Sent, Sheet, Span, Stop, MAX_CHARS};
use crate::assistant::config::Assistant;
use crate::assistant::provider::{Failure, NetError, ProviderError};
use crate::assistant::request::{NoRequest, SentFinding};
use crate::findings::Finding;
use crate::mcp::pctext::make_visible;
use crate::pro::candidates::saved::Row;
use crate::pro::candidates::{GroupKind, Level};
use crate::process::format_bytes;
use crate::snapshot::Privacy;
use crate::tools::{cleanup, findings};
use crate::ui::candidate_words;
use crate::ui::findings_page::{clock, source_line, Tone as PageTone};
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

pub fn title(lang: Lang, kind: Kind) -> &'static str {
    match kind {
        Kind::Cleanup => tr!(lang, panel_explain),
        Kind::Findings => tr!(lang, panel_diagnose),
    }
}

// ---------------------------------------------------------------------------------------------
// The button of the page, and one request at a time.

/// What the button of the page says. `asking`: its request runs. `answered`: there is an answer that is not shown.
pub fn button(lang: Lang, kind: Kind, asking: bool, answered: bool) -> &'static str {
    match kind {
        _ if asking => tr!(lang, panel_button_asking),
        _ if answered => tr!(lang, panel_button_answer),
        Kind::Cleanup => tr!(lang, panel_button_explain),
        Kind::Findings => tr!(lang, panel_button_diagnose),
    }
}

/// Why *Send* cannot be pressed now.
pub fn not_now(lang: Lang, why: NotNow) -> &'static str {
    match why {
        NotNow::PageReads => tr!(lang, panel_page_reads),
        NotNow::NothingReady => tr!(lang, panel_nothing_ready),
        NotNow::Testing => tr!(lang, panel_still_testing),
        NotNow::KeyStoreBusy => tr!(lang, key_store_busy),
        NotNow::Running(r) => words::running_text(lang, r),
    }
}

// ---------------------------------------------------------------------------------------------
// Before anything is sent.

pub const SPANS: [(Span, Label); 2] = [(Span::Day, label::panel_last_day), (Span::Week, label::panel_last_week)];

/// Where the question goes, for an address on this PC. For any other the notice of the header is shown.
pub fn here(lang: Lang, settings: &Assistant) -> Option<Line> {
    let address = settings.base_url.address()?;
    address.notice().is_none().then(|| plain(tr!(lang, address_on_this_pc, host = address.host())))
}

pub fn model(lang: Lang, settings: &Assistant) -> String {
    tr!(lang, panel_model, model = make_visible(&settings.model))
}

pub fn privacy(lang: Lang, level: Privacy) -> String {
    let (name, what) = words::privacy_words(lang, level);
    crate::i18n::in_a_row([tr!(lang, panel_may_be_sent_warning, level = name, what = what).as_str(), tr!(lang, assistant_never_sent)])
}

fn all_of(about: &About) -> u64 {
    match about {
        About::Cleanup(l) => l.result.total_worked_out.value.unwrap_or(0).saturating_sub(l.result.left_out_gone.value.unwrap_or(0)),
        About::Findings(l, _) => l.result.total + l.result.as_it_is_now.total,
    }
}

/// How many entries are in the request, and what was left out of it.
pub fn counts(lang: Lang, about: &About, asks: &Asks) -> Vec<Line> {
    let (sent, all) = (asks.sent.count() as u64, all_of(about).max(asks.sent.count() as u64));
    let mut out = Vec::new();
    out.push(if sent == all {
        plain(match about {
            About::Cleanup(_) => tr!(lang, panel_all_candidates, n = all),
            About::Findings(..) => tr!(lang, panel_all_findings, n = all),
        })
    } else {
        let (in_it, total) = (sent.to_string(), all.to_string());
        let some = match (about, sent) {
            (About::Cleanup(_), 1) => tr!(lang, panel_one_candidate, all = total),
            (About::Cleanup(_), _) => tr!(lang, panel_some_candidates, sent = in_it, all = total),
            (About::Findings(..), 1) => tr!(lang, panel_one_finding, all = total),
            (About::Findings(..), _) => tr!(lang, panel_some_findings, sent = in_it, all = total),
        };
        warn(crate::i18n::in_a_row([some, tr!(lang, panel_left_out, limit = thousands(MAX_CHARS), n = all - sent)]))
    });
    let short = asks.trimmed.shortened as u64;
    if short > 0 {
        out.push(plain(tr!(lang, panel_shortened, n = short)));
    }
    let sources = asks.trimmed.sources_shortened as u64;
    if sources > 0 {
        out.push(plain(tr!(lang, panel_sources_shortened, n = sources)));
    }
    out
}

/// What is said about the key: `true` for a warning that must not be missed.
pub fn key(lang: Lang, asks: &Asks) -> Option<(bool, &'static str)> {
    match asks.key_warning {
        // There is one such warning, [`crate::assistant::connect::KEY_IN_THE_OPEN`].
        Some(_) => Some((true, tr!(lang, key_in_the_open))),
        None => asks.has_key.then(|| (false, tr!(lang, panel_key_goes_warning))),
    }
}

/// Said before a question to a model that thought in its test although it was asked not to.
pub fn thinks(lang: Lang, settings: &Assistant) -> Option<Line> {
    settings.known().filter(|p| p.thinks_anyway).map(|_| plain(tr!(lang, panel_thinks, tokens = thousands(settings.max_tokens as usize))))
}

/// Why there is nothing to send.
pub fn no_request(lang: Lang, about: &About, why: NoRequest) -> Line {
    match (about, why) {
        (_, NoRequest::NoRoom) => warn(tr!(lang, panel_no_room, limit = thousands(MAX_CHARS))),
        (About::Cleanup(l), _) if l.result.privacy == Privacy::Numbers => warn(tr!(lang, panel_only_numbers)),
        (About::Cleanup(_), _) => plain(tr!(lang, panel_no_candidate)),
        // What TMOP can say of the read; never "no problems".
        (About::Findings(l, _), _) => plain(crate::i18n::in_a_row([tr!(lang, panel_no_finding), conclusion(lang, l.result.conclusion.as_str()).as_str()])),
    }
}

/// What a read without a finding allows to say, as [`crate::tools::findings`] says it to programs. Whole in English when one of
/// its sentences is not known.
fn conclusion(lang: Lang, english: &str) -> String {
    const SENTENCES: &[Id] = &[Id::read_nothing, Id::read_none_found, Id::read_none_in_part, Id::read_after_range, Id::read_not_read, Id::read_in_part, Id::read_short];
    let sentences = english.split_inclusive(". ").map(|s| said_in_english(lang, s.trim_end(), SENTENCES, |_, value| value.into()));
    sentences.collect::<Option<Vec<_>>>().map_or_else(|| english.into(), crate::i18n::in_a_row)
}

/// What TMOP could not read or did not look at. TMOP says it whatever the model wrote (rule 213).
pub fn gaps(lang: Lang, about: &About) -> Vec<Line> {
    match about {
        About::Cleanup(l) => cleanup_gaps(lang, &l.result),
        About::Findings(l, _) => findings_gaps(lang, l),
    }
}

/// The state of a group, as [`crate::tools::cleanup`] says it to programs.
fn group_state(lang: Lang, english: &str) -> &str {
    match english {
        "not compared" => tr!(lang, gap_not_compared),
        "comparison stopped" => tr!(lang, gap_comparison_stopped),
        "comparison failed" => tr!(lang, gap_comparison_failed),
        "not available on this system" => tr!(lang, gap_not_available),
        "not readable" => tr!(lang, problems_not_readable),
        other => other,
    }
}

fn cleanup_gaps(lang: Lang, c: &cleanup::Cleanup) -> Vec<Line> {
    let mut parts = Vec::new();
    match c.scan.as_ref().map(|s| s.folders_not_read) {
        Some(0) => {}
        Some(n) => parts.push(tr!(lang, gap_folders, n = n)),
        None => parts.push(tr!(lang, gap_scan_unknown).into()),
    }
    for k in c.categories.value.iter().flatten() {
        let title = k.title.as_str();
        let title = GroupKind::ALL.into_iter().find(|g| g.title() == title).map_or(title, |g| candidate_words::title(lang, g));
        if k.state.as_str() != "worked out" {
            parts.push(format!("{title}: {}", group_state(lang, k.state.as_str())));
        } else if let Some(note) = &k.left_out {
            let what = match note.value.as_ref() {
                Some(t) => tr!(lang, gap_in_part_because, what = make_visible(&candidate_words::note(lang, t.as_str()))),
                None => tr!(lang, gap_in_part).into(),
            };
            parts.push(format!("{title}: {what}"));
        }
    }
    let mut out = Vec::new();
    if !parts.is_empty() {
        out.push(warn(tr!(lang, panel_not_all_candidates_warning, what = parts.join("; "))));
    }
    if let Some(gone) = c.left_out_gone.value.filter(|n| *n > 0) {
        out.push(warn(tr!(lang, gap_gone, n = gone)));
    }
    if c.not_checked > 0 {
        out.push(warn(tr!(lang, gap_not_checked, n = c.not_checked)));
    }
    out
}

fn findings_gaps(lang: Lang, l: &findings::Listed) -> Vec<Line> {
    let mut out = Vec::new();
    for (status, s) in l.sources.iter().zip(&l.result.sources) {
        if s.state.as_str() == "read" && s.covers_range {
            continue;
        }
        let (text, tone) = source_line(lang, status);
        let short = if s.covers.is_some() && !s.covers_range { format!(" \u{b7} {}", tr!(lang, gap_range)) } else { String::new() };
        out.push(line(if tone == PageTone::Muted { Tone::Plain } else { Tone::Warn }, format!("{}{short}", make_visible(&text))));
    }
    if !out.is_empty() {
        out.insert(0, warn(tr!(lang, panel_not_all_findings_warning)));
    }
    out
}

/// The time range of a diagnosis. `offset`: seconds east of UTC.
pub fn range(lang: Lang, span: Span, read_at: i64, offset: i64) -> String {
    let time = clock(lang, read_at, offset);
    match span {
        Span::Day => tr!(lang, panel_range_day, time = time),
        Span::Week => tr!(lang, panel_range_week, time = time),
    }
}

/// How long it takes.
pub fn patience(lang: Lang, settings: &Assistant) -> String {
    tr!(lang, panel_patience, time = elapsed(lang, Duration::from_secs(settings.timeout_seconds.into())))
}

/// "45 s", "3 min 05 s".
pub fn elapsed(lang: Lang, d: Duration) -> String {
    match (d.as_secs() / 60, d.as_secs() % 60) {
        (0, s) => tr!(lang, elapsed_seconds, seconds = s.to_string()),
        (m, 0) => tr!(lang, elapsed_minutes, minutes = m.to_string()),
        (m, s) => tr!(lang, elapsed_both, minutes = m.to_string(), seconds = format!("{s:02}")),
    }
}

// ---------------------------------------------------------------------------------------------
// The answer.

pub fn changed_nothing(lang: Lang, kind: Kind) -> &'static str {
    match kind {
        Kind::Cleanup => tr!(lang, panel_look_yourself_warning),
        Kind::Findings => tr!(lang, panel_recorded_under_warning),
    }
}

/// Whose answer it is, and what could go with the question.
pub fn from(lang: Lang, settings: &Assistant, about: &About, took: Duration) -> String {
    let host = settings.base_url.address().map_or("", |a| a.host());
    tr!(lang, panel_from_warning, model = make_visible(&settings.model), host = host, time = elapsed(lang, took), level = words::privacy_words(lang, about.privacy()).0)
}

/// The page has another list than the one the answer is about.
pub fn older(lang: Lang, kind: Kind) -> Line {
    warn(match kind {
        Kind::Cleanup => tr!(lang, panel_older_candidates),
        Kind::Findings => tr!(lang, panel_older_findings),
    })
}

/// TMOP's own line in place of the model's summary: the candidates of the request by level, and their size.
pub fn own_summary(lang: Lang, l: &cleanup::Listed, sent: &Sent) -> String {
    let Sent::Candidates(sent) = sent else { return String::new() };
    let rows: Vec<&Row> = sent.iter().filter_map(|s| l.rows.get(s.index)).collect();
    let levels = Level::ALL.into_iter().map(|v| (v, rows.iter().filter(|r| r.level == v).count())).filter(|(_, n)| *n > 0);
    let levels: Vec<String> = levels.map(|(v, n)| tr!(lang, panel_level_count, count = n.to_string(), level = candidate_words::level(lang, v))).collect();
    let bytes = rows.iter().fold(0u64, |n, r| n.saturating_add(r.size));
    tr!(lang, panel_own_summary, size = format_bytes(bytes as f64), levels = levels.join(", "), n = rows.len() as u64)
}

/// TMOP's own facts about a candidate.
pub fn own_facts(lang: Lang, r: &Row) -> String {
    let warned = if r.warned { format!(" \u{b7} {}", tr!(lang, panel_check_warns_warning)) } else { String::new() };
    format!("{} \u{b7} {}{warned}", format_bytes(r.size as f64), candidate_words::title(lang, r.category))
}

pub fn suggestion(lang: Lang, i: &ExplainedItem) -> Line {
    let word = match i.suggestion {
        Suggestion::Remove => tr!(lang, panel_remove_it),
        Suggestion::Check => tr!(lang, panel_check_it),
        Suggestion::Keep => tr!(lang, panel_keep_it),
    };
    if i.set_back {
        warn(tr!(lang, panel_set_back_warning, word = word))
    } else {
        plain(tr!(lang, panel_suggests, word = word))
    }
}

pub fn no_explanation(lang: Lang, i: &ExplainedItem) -> &'static str {
    if i.set_back { tr!(lang, panel_explanation_dropped) } else { tr!(lang, panel_no_explanation) }
}

pub fn confidence(lang: Lang, c: Confidence) -> &'static str {
    match c {
        Confidence::Low => tr!(lang, panel_sure_low),
        Confidence::Medium => tr!(lang, panel_sure_medium),
        Confidence::High => tr!(lang, panel_sure_high),
    }
}

/// TMOP's own finding behind one that was sent.
pub fn own_finding<'a>(l: &'a findings::Listed, s: &SentFinding) -> Option<&'a Finding> {
    if s.now { &l.now } else { &l.recorded }.get(s.index)
}

/// How many texts of the answer are not shown, and why, in plain words. `None`: all of them are.
pub fn not_shown(lang: Lang, checked: &Checked) -> Option<Line> {
    let mut why: Vec<(usize, String)> = Vec::new();
    match checked {
        Checked::Cleanup(e) => {
            let not_allowed = e.items.iter().filter(|i| i.set_back && i.explanation.is_none()).count();
            why.push((e.entries_dropped, tr!(lang, dropped_not_sent, count = e.entries_dropped.to_string())));
            why.push((not_allowed, tr!(lang, dropped_not_allowed, count = not_allowed.to_string())));
            why.push((e.explanations_dropped.figure, tr!(lang, dropped_figure, count = e.explanations_dropped.figure.to_string())));
            why.push((e.explanations_dropped.number, tr!(lang, dropped_number, count = e.explanations_dropped.number.to_string())));
            why.push((usize::from(e.summary_not_shown), tr!(lang, dropped_summary, count = "1")));
        }
        Checked::Findings(d) => {
            let of_known = d.without_evidence + d.with_other_number.figure + d.with_other_number.number;
            let no_words = d.statements_dropped.saturating_sub(of_known);
            why.push((d.without_evidence, tr!(lang, dropped_no_evidence, count = d.without_evidence.to_string())));
            why.push((d.with_other_number.figure, tr!(lang, dropped_figure, count = d.with_other_number.figure.to_string())));
            why.push((d.with_other_number.number, tr!(lang, dropped_number, count = d.with_other_number.number.to_string())));
            why.push((no_words, tr!(lang, dropped_no_words, count = no_words.to_string())));
            why.push((d.others_dropped, tr!(lang, dropped_others, count = d.others_dropped.to_string())));
            why.push((d.others_too_many, tr!(lang, dropped_too_many, count = d.others_too_many.to_string())));
        }
    }
    why.retain(|(n, _)| *n > 0);
    let n = why.iter().map(|(n, _)| n).sum::<usize>() as u64;
    let why: Vec<String> = why.into_iter().map(|(_, w)| w).collect();
    (n > 0).then(|| plain(tr!(lang, panel_not_shown, why = why.join("; "), n = n)))
}

/// Candidates of the request about which the answer says nothing.
pub fn not_explained(lang: Lang, e: &Explained) -> Option<Line> {
    (e.not_explained > 0).then(|| plain(tr!(lang, panel_not_explained, n = e.not_explained as u64)))
}

/// Said in place of the statements when none can be shown.
pub fn no_statement(lang: Lang, d: &Diagnosis) -> Option<Line> {
    d.statements.is_empty().then(|| warn(tr!(lang, panel_no_statement_warning)))
}

// ---------------------------------------------------------------------------------------------
// No answer.

/// Why there is no answer, and what can be done about it.
pub fn stopped(lang: Lang, settings: &Assistant, sent: Option<&Sheet>, why: &Stopped) -> Vec<Line> {
    let has_key = sent.and_then(|s| s.asks.as_ref().ok()).is_some_and(|a| a.has_key);
    let text = match why {
        Stopped::Why(stop) => why_stopped(lang, settings, stop, has_key),
        Stopped::SettingsChanged => tr!(lang, panel_settings_changed).into(),
        Stopped::ListChanged => tr!(lang, panel_list_changed).into(),
        Stopped::Moved => tr!(lang, panel_moved).into(),
        Stopped::Cancelled => tr!(lang, panel_cancelled).into(),
        Stopped::Lost => tr!(lang, panel_lost).into(),
    };
    let mut out = vec![warn(text)];
    // The words of a refusal are not shown here: they would be an answer that nothing checked.
    if let Stopped::Why(Stop::Failed(f @ Failure::Provider { error: ProviderError::Status { .. }, .. })) = why {
        out.extend(words::foreign_words(lang, f));
    }
    out.push(plain(reach(sent.is_some(), why).0.show(lang)));
    out
}

/// Whether the question got to the model, as far as TMOP knows, and what the button for its text says. `pressed`: *Send*
/// was pressed.
pub fn reach(pressed: bool, why: &Stopped) -> (Label, Label) {
    use NetError::*;
    match why {
        _ if !pressed => (label::panel_sent_nothing_warning, label::panel_what_is_sent_question),
        Stopped::Why(Stop::Failed(Failure::Net(NoConnection | NetError::NotSent | NoCurl))) => (label::panel_not_sent_warning, label::panel_what_is_sent_question),
        Stopped::Why(Stop::Failed(Failure::Net(_)) | Stop::Cancelled) | Stopped::Cancelled | Stopped::Moved | Stopped::Lost => (label::panel_maybe_sent_warning, label::panel_what_was_sent_question),
        _ => (label::panel_was_sent_warning, label::panel_what_was_sent_question),
    }
}

fn why_stopped(lang: Lang, settings: &Assistant, stop: &Stop, has_key: bool) -> String {
    let cut = |thought: bool| {
        let mut all = vec![tr!(lang, panel_cut_off, tokens = thousands(settings.max_tokens as usize))];
        if thought {
            all.push(tr!(lang, panel_cut_off_thought).into());
        }
        all.push(tr!(lang, panel_token_limit).into());
        crate::i18n::in_a_row(all)
    };
    match stop {
        Stop::NotReady(why) => format!("{}.", words::not_ready(lang, why)),
        Stop::NotTested(NotTested::Unknown) => tr!(lang, panel_not_tested).into(),
        Stop::NotTested(NotTested::NoAnswer) => tr!(lang, panel_test_failed).into(),
        Stop::Identity(_) => tr!(lang, panel_no_identity).into(),
        Stop::List => tr!(lang, panel_no_list).into(),
        Stop::NotSent => tr!(lang, panel_nothing_to_send).into(),
        Stop::Cancelled => tr!(lang, panel_cancelled).into(),
        Stop::CutOff { thought } => cut(*thought),
        Stop::Failed(Failure::Provider { error: ProviderError::CutOffEmpty { thought }, .. }) => cut(*thought),
        Stop::Failed(f) => {
            let wait = match f {
                Failure::Provider { retry_after: Some(s), .. } => format!(" {}", tr!(lang, panel_wait, time = elapsed(lang, Duration::from_secs(*s)))),
                _ => String::new(),
            };
            let words = settings.base_url.address().map_or_else(String::new, |a| words::failure_words(lang, f, a, has_key));
            format!("{}{}{wait}", words, if words.ends_with(['.', '?', '!', '\u{2026}']) { "" } else { "." })
        }
        Stop::Filtered => tr!(lang, panel_filtered).into(),
        Stop::NotCheckable => tr!(lang, panel_not_checkable).into(),
    }
}

#[cfg(test)]
#[path = "panel_words_tests.rs"]
mod tests;
