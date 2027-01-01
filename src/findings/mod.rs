//! Findings (#336): short, numbered facts about real problems a PC recorded, each with a time, a
//! source and a severity ("Disk 0 reported a bad block 14 times").
//!
//! The core here knows nothing about where a finding comes from. A source (the Windows Event Log
//! in [`eventlog`], devices with a problem in [`devices`], the CPU held below its limit in
//! [`cpulimit`], drive health in [`drives`], the journal of systemd in [`journal`]; later history) implements
//! [`Source`]: it reads what it can and hands back a [`SourceReport`], its state and the
//! [`Observation`]s it made. [`collect`] runs the sources, and [`Report::build`] turns their
//! observations into findings: one per rule and subject, with a count and the first and last
//! time ([`group`]), in a fixed order ([`order`]). A new source needs no change here.
//!
//! Rule 57 (TESTING.md), the findings core:
//!
//! - A source that was not read says so: its state is [`SourceState::NotReadable`] with the reason,
//!   or [`SourceState::NotAvailable`] where the system has no such source. Such a source has no
//!   findings. A source that stopped at its limit, stopped early ([`SourceStatus::stopped`]) or
//!   could not decode some records was read only in part ([`SourceStatus::complete`]). A source
//!   also counts the errors and warnings no rule of TMOP judges ([`SourceStatus::unjudged`]).
//!   TMOP never says "no problems": with nothing found it says "none of the problems TMOP looks
//!   for", and only when every source was read completely ([`Report::complete`],
//!   [`Report::summary`]).
//! - Observations of the same rule about the same subject from the same source are one finding:
//!   its count is the number of observations (saturating, never wrapping), its first and last time
//!   the earliest and latest of theirs, its severity the worst of theirs, its data that of the
//!   latest one (of two at the same time, the one whose data sorts last, so the input order does
//!   not matter). Different subjects or rules are never merged.
//! - Findings are ordered by severity (worst first), then by the last time (newest first), then by
//!   rule id and subject, so the order is total and does not depend on the order the sources or
//!   observations came in.
//! - A finding's text is built by TMOP from the data ([`Rule::text`]), never copied from the
//!   source's own message. A name that comes from a record stands in quotes, without control,
//!   direction or invisible characters and quotes of its own, and is cut to [`MAX_NAME`]
//!   characters ([`quoted`]), so a name cannot pass for a sentence of TMOP. What the latest
//!   observation measured ([`Observation::detail`], also built by TMOP) follows at the end.
//! - A finding says when an ordinary desktop program could have written the record it rests on
//!   ([`Finding::forgeable`]), and when its time is the next start of the computer and not the
//!   moment of the problem ([`Finding::at_next_start`]). A finding about how something is at the
//!   time of the read ([`Finding::is_state`]) has no other time and is not "seen N times".
//! - A source that can hang runs on a thread of its own with a time limit ([`Timed`]): without an
//!   answer it is not readable and the others are shown. While it still hangs, it is not asked
//!   again, so no more than one thread waits per source.
//! - What is missing only because TMOP does not read it, or could not judge it yet
//!   ([`SourceStatus::by_design`]) still makes a source read in part, but nothing went wrong.
//!
//! Times are seconds since 1970-01-01 UTC. Nothing here reads a clock: the caller passes the time.

pub mod cpulimit;
pub mod devices;
pub mod drives;
pub mod eventlog;
pub mod journal;
pub mod macos;
pub mod privacy;
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))] // only their sources start a program
pub(crate) mod program;
pub mod udisks;

use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::Duration;

/// How bad a finding is. Ordered from the least to the worst.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Worth knowing, nothing failed.
    Info,
    /// Something went wrong and recovered, or may go wrong.
    Warning,
    /// Something failed.
    Error,
    /// The system stopped or lost data.
    Critical,
}

impl Severity {
    /// The word the page shows.
    pub fn label(self) -> &'static str {
        match self {
            Severity::Info => "Info",
            Severity::Warning => "Warning",
            Severity::Error => "Error",
            Severity::Critical => "Critical",
        }
    }
}

/// Which source a finding or a state belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct SourceId {
    /// Stable id, for tools and the snapshot ("windows-event-log/system").
    pub id: &'static str,
    /// Name the page shows ("Windows Event Log (System)").
    pub name: &'static str,
}

/// Whether a source could be read (rule 57).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "reason", rename_all = "snake_case")]
pub enum SourceState {
    /// It was read; its findings are all there is to say (within its limits, see [`SourceReport`]).
    Readable,
    /// It exists but could not be read; the reason in plain words ("access denied").
    NotReadable(String),
    /// This system has no such source, or TMOP cannot read it here yet.
    #[serde(rename = "not_available_on_this_system")]
    NotAvailable,
}

impl SourceState {
    /// The state in the page's words.
    pub fn text(&self) -> String {
        match self {
            SourceState::Readable => "read".into(),
            SourceState::NotReadable(why) if why.trim().is_empty() => "not readable".into(),
            SourceState::NotReadable(why) => format!("not readable: {}", why.trim()),
            SourceState::NotAvailable => "not available on this system yet".into(),
        }
    }
}

/// A rule: what one kind of observation means. Sources keep their rules in fixed tables.
#[derive(Debug, Serialize)]
pub struct Rule {
    /// Stable id, for example "F-disk-bad-block".
    pub id: &'static str,
    /// The numbered rule of TESTING.md that says how it is decided.
    pub testing_rule: u32,
    pub severity: Severity,
    /// The record is written at the next start of the computer, so its time is not the time of
    /// the problem itself.
    pub at_next_start: bool,
    /// It describes how something is at the time of the read, not something that was recorded: its
    /// time is the read's, and its count is a number of things, not of sightings.
    pub is_state: bool,
    /// The one-line text from the subject and the count, see [`Rule::text`].
    #[serde(skip)]
    pub describe: fn(&str, u32) -> String,
}

impl Rule {
    /// The finding's text for `subject` seen `count` times.
    pub fn text(&self, subject: &str, count: u32) -> String {
        (self.describe)(subject, count)
    }
}

/// One thing a source saw once: an event, a reading. The core groups them into findings.
#[derive(Clone, Debug)]
pub struct Observation {
    pub rule: &'static Rule,
    /// What it is about ("Disk 0", "app.exe", "the Print Spooler service"); empty when the rule
    /// has no subject. Observations with the same rule and subject are one finding.
    pub subject: String,
    /// Seconds since 1970 UTC.
    pub time: i64,
    /// The raw data behind it, as (name, value) pairs: provider, event id, record id, fields.
    pub data: Vec<(String, String)>,
    /// What was measured, in TMOP's words (": 92 % used"): the finding's text ends with that of the
    /// latest observation, added as it is. Not part of what makes two observations one finding.
    pub detail: Option<String>,
    /// A severity that overrides the rule's, for rules whose events carry their own level.
    pub severity: Option<Severity>,
    /// An ordinary desktop program could have written the record ([`Finding::forgeable`]).
    pub forgeable: bool,
}

/// What one source returned.
#[derive(Clone, Debug)]
pub struct SourceReport {
    pub source: SourceId,
    pub state: SourceState,
    pub observations: Vec<Observation>,
    /// Records the source looked at (events, readings, entries), whether or not they made an
    /// observation.
    pub examined: u32,
    /// Records it could not decode and left out (rule 53).
    pub skipped: u32,
    /// The read stopped at its limit, so older records were not looked at.
    pub capped: bool,
    /// Errors and warnings that were read but that no rule of the source judges.
    pub unjudged: u32,
    /// Why the read ended early, with the records read until then kept; `None` when it did not.
    pub stopped: Option<String>,
    /// What is missing is only what TMOP never reads or could not judge yet, and nothing failed.
    pub by_design: bool,
    /// What the source looked at, in its own words ("read 3 drives"); `None` for `examined` records.
    pub scope: Option<String>,
    /// The time range the source covered, in days back from the read.
    pub days: u32,
    /// For a read that stopped early (newest first): the time of the last record read. It says nothing
    /// about what is older. `None` for a read to its end, or without a time that could be read.
    pub back_to: Option<i64>,
}

impl SourceReport {
    /// A report for a source that could not be read or is not there.
    pub fn without(source: SourceId, state: SourceState, days: u32) -> Self {
        Self { source, state, observations: Vec::new(), examined: 0, skipped: 0, capped: false, unjudged: 0, stopped: None, by_design: false, scope: None, days, back_to: None }
    }
}

/// A source of findings. Each reads off the UI thread; `now` is the time of the read.
pub trait Source: Send {
    fn id(&self) -> SourceId;
    fn read(&self, now: i64) -> SourceReport;
}

/// A finding: one rule about one subject, seen `count` times.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// Stable rule id ("F-disk-bad-block").
    pub rule: &'static str,
    /// The numbered rule of TESTING.md behind it.
    pub testing_rule: u32,
    pub severity: Severity,
    pub source: SourceId,
    pub subject: String,
    pub first: i64,
    pub last: i64,
    pub count: u32,
    /// One line, built by TMOP from the data. Can hold a path with the user's folder; see
    /// [`Finding::user_folders`] and [`privacy::redacted_text`].
    pub text: String,
    /// The data of the latest observation.
    pub data: Vec<(String, String)>,
    /// The user-profile folders found in the text and the data ("C:\Users\name"), so a later
    /// feature can replace them ([`privacy`]). Empty when there are none.
    pub user_folders: Vec<String>,
    /// An ordinary desktop program could have written the record this rests on, so it is a claim
    /// of the log and not a fact about the system.
    pub forgeable: bool,
    /// The times are those of the next start of the computer, not of the problem itself.
    pub at_next_start: bool,
    /// How something is at the time of the read ([`Rule::is_state`]).
    pub is_state: bool,
}

/// The state of one source, as the page and the snapshot show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceStatus {
    pub source: SourceId,
    pub state: SourceState,
    pub examined: u32,
    pub skipped: u32,
    pub capped: bool,
    /// Errors and warnings read that no rule judges.
    pub unjudged: u32,
    /// Why the read ended early; what was read until then is in the report.
    pub stopped: Option<String>,
    /// What is missing is only what TMOP never reads or could not judge yet.
    pub by_design: bool,
    /// What the source looked at, in its own words.
    pub scope: Option<String>,
    pub days: u32,
    /// The time of the last record read ([`SourceReport::back_to`]).
    pub back_to: Option<i64>,
}

impl SourceStatus {
    /// Read, and read completely: not stopped at the limit or early, no record left out (rule 57).
    pub fn complete(&self) -> bool {
        self.state == SourceState::Readable && !self.capped && self.skipped == 0 && self.stopped.is_none()
    }

    /// Read, but only in part (stopped at the limit or early, or records left out).
    pub fn partial(&self) -> bool {
        self.state == SourceState::Readable && !self.complete()
    }
}

impl Finding {
    /// A copy safe to hand to another program: the user's folders and name replaced in every
    /// text field ([`privacy::redacted`], rule 59).
    pub fn redacted(&self, known: &privacy::Known) -> Finding {
        privacy::redacted(self, known)
    }
}

/// Every finding and the state of every source, at one time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub sources: Vec<SourceStatus>,
    /// When it was read, seconds since 1970 UTC.
    pub read_at: i64,
}

impl Report {
    /// Groups and orders the observations of `reports` (rule 57).
    pub fn build(reports: Vec<SourceReport>, read_at: i64) -> Self {
        let mut sources = Vec::with_capacity(reports.len());
        let mut findings = Vec::new();
        for r in reports {
            // A source that was not read has nothing to say, even if it returned something.
            if r.state == SourceState::Readable {
                findings.extend(group(r.source, r.observations));
            }
            sources.push(SourceStatus { source: r.source, state: r.state, examined: r.examined, skipped: r.skipped, capped: r.capped, unjudged: r.unjudged, stopped: r.stopped, by_design: r.by_design, scope: r.scope, days: r.days, back_to: r.back_to });
        }
        order(&mut findings);
        Self { findings, sources, read_at }
    }

    /// Every source was read completely. Only then can "nothing found" be said of all of it.
    pub fn complete(&self) -> bool {
        !self.sources.is_empty() && self.sources.iter().all(SourceStatus::complete)
    }

    /// How many sources were read only in part because something went wrong, and how many not at all.
    /// What TMOP does not read, or did not watch, is said in the source's line only.
    pub fn gaps(&self) -> (usize, usize) {
        (self.sources.iter().filter(|s| s.partial() && !s.by_design).count(), self.sources.iter().filter(|s| s.state != SourceState::Readable).count())
    }

    /// How many errors and warnings were read that no rule judges.
    pub fn unjudged(&self) -> u32 {
        self.sources.iter().fold(0, |n, s| n.saturating_add(s.unjudged))
    }

    /// A copy safe to hand to another program: every finding redacted (rule 59).
    pub fn redacted(&self, known: &privacy::Known) -> Report {
        Report { findings: self.findings.iter().map(|f| f.redacted(known)).collect(), ..self.clone() }
    }

    /// The worst severity among the findings.
    pub fn worst(&self) -> Option<Severity> {
        self.findings.iter().map(|f| f.severity).max()
    }

    /// One short line about the report (rule 57): the number of findings, the sources read only in
    /// part or not at all, and the records not judged. Never "no problems".
    pub fn summary(&self) -> String {
        let (partial, unread) = self.gaps();
        if self.sources.is_empty() {
            return "No sources to read".into();
        }
        if unread == self.sources.len() {
            return "No source could be read".into();
        }
        let mut parts = vec![if self.findings.is_empty() && self.complete() { "None of the problems TMOP looks for".to_string() } else { counted(self.findings.len() as u64, "finding", "findings") }];
        if partial > 0 {
            parts.push(format!("{} read in part", counted(partial as u64, "source", "sources")));
        }
        if unread > 0 {
            parts.push(format!("{} not read", counted(unread as u64, "source", "sources")));
        }
        if self.unjudged() > 0 {
            parts.push(not_judged(self.unjudged()));
        }
        parts.join(" \u{b7} ")
    }
}

/// "412 other warnings and errors not judged".
pub fn not_judged(n: u32) -> String {
    format!("{} not judged", counted(u64::from(n), "other warning or error", "other warnings and errors"))
}

/// The most characters of a name a finding's text shows.
pub const MAX_NAME: usize = 100;

/// Characters that show nothing or change the direction of the text around them.
pub(crate) fn invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// `s` on one line, without control, direction and invisible characters.
pub fn clean(s: &str) -> String {
    let kept: String = s.chars().filter(|c| !invisible(*c)).map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c }).collect();
    kept.trim().to_string()
}

/// `s` cut to at most `max` characters, with "\u{2026}" where it was cut. The cut goes back to the end
/// of a word, so a name is not left half (redaction finds only whole names); a single word longer
/// than `max` is cut inside.
pub fn shorten(s: &str, max: usize) -> String {
    let Some((end, next)) = s.char_indices().nth(max) else { return s.to_string() };
    let head = &s[..end];
    let head = if next.is_alphanumeric() {
        match head.char_indices().rev().find(|(_, c)| !c.is_alphanumeric()) {
            Some((i, c)) => &head[..i + c.len_utf8()],
            None => head,
        }
    } else {
        head
    };
    format!("{head}\u{2026}")
}

/// A name from a record as a finding's text shows it (rule 57): cleaned, its own quotes made
/// plain, cut to [`MAX_NAME`] characters, in quotes.
pub fn quoted(name: &str) -> String {
    let plain: String = clean(name).chars().map(|c| if matches!(c, '"' | '\u{201c}'..='\u{201f}' | '\u{ff02}' | '\u{ab}' | '\u{bb}') { '\'' } else { c }).collect();
    format!("\u{201c}{}\u{201d}", shorten(&plain, MAX_NAME))
}

/// How long a source that asks devices or drives may take.
pub const TIME_LIMIT: Duration = Duration::from_secs(10);

/// A source that may hang (a drive or a driver that does not answer), read on a thread of its own
/// with a time limit (rule 57).
pub struct Timed<S> {
    source: Arc<S>,
    limit: Duration,
    /// Who did not answer, and what that means for the rest.
    who: (&'static str, &'static str),
    /// A read of this source is still running. Static, because the sources are made anew per read.
    running: &'static AtomicBool,
}

impl<S: Source + Sync + 'static> Timed<S> {
    pub fn new(source: S, who: (&'static str, &'static str), running: &'static AtomicBool) -> Self {
        Self { source: Arc::new(source), limit: TIME_LIMIT, who, running }
    }
}

/// Clears the flag when the read ends, also by a panic.
struct Running(&'static AtomicBool);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl<S: Source + Sync + 'static> Source for Timed<S> {
    fn id(&self) -> SourceId {
        self.source.id()
    }

    fn read(&self, now: i64) -> SourceReport {
        let source = self.source.clone();
        within(self.limit, self.who, self.running, move || source.read(now)).unwrap_or_else(|why| SourceReport::without(self.source.id(), SourceState::NotReadable(why), 0))
    }
}

/// `read` on a thread of its own with a time limit, or why there is no answer (rule 57); `who` and
/// `running` as in [`Timed`].
fn within<T: Send + 'static>(limit: Duration, who: (&str, &str), running: &'static AtomicBool, read: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    if running.swap(true, Ordering::AcqRel) {
        return Err(format!("{} still has not answered an earlier read, so nothing was asked again", who.0));
    }
    let running = Running(running);
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("tmop-finding-source".into()).spawn(move || {
        let r = read();
        // Before the answer, so a read right after it is not refused.
        drop(running);
        let _ = tx.send(r);
    });
    if let Err(e) = spawned {
        return Err(format!("could not start a thread: {e}"));
    }
    match rx.recv_timeout(limit) {
        Ok(r) => Ok(r),
        Err(RecvTimeoutError::Timeout) => Err(format!("{} did not answer in {} s{}", who.0, limit.as_secs(), who.1)),
        Err(RecvTimeoutError::Disconnected) => Err("the read failed".into()),
    }
}

/// What asking the system for a list gave, before anything is decided about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked<T> {
    /// TMOP has no such reader on this system.
    NotAvailable,
    /// No answer in time, with the reason.
    NoAnswer(String),
    /// The list, or the system's error code.
    Answered(Result<T, u32>),
}

impl<T: Send + 'static> Asked<T> {
    #[cfg(windows)]
    fn of(who: (&str, &str), running: &'static AtomicBool, read: fn() -> Result<T, u32>) -> Asked<T> {
        within(TIME_LIMIT, who, running, read).map_or_else(Asked::NoAnswer, Asked::Answered)
    }
}

/// Runs each source and builds the report. Meant for a worker thread.
pub fn collect(sources: &[Box<dyn Source>], now: i64) -> Read {
    Read::of(sources.iter().map(|s| s.read(now)).collect(), now)
}

/// The sources TMOP reads on this system. One that only another system has is not in the list, so it is not "not read".
pub fn default_sources() -> Vec<Box<dyn Source>> {
    if cfg!(target_os = "linux") {
        return vec![Box::new(journal::Journal), Box::new(udisks::DriveHealth)];
    }
    if cfg!(target_os = "macos") {
        return macos::sources();
    }
    let mut all = eventlog::sources();
    all.push(Box::new(Timed::new(devices::Devices, devices::HANGS, &devices::RUNNING)));
    all.push(Box::new(cpulimit::CpuLimit));
    all.push(Box::new(Timed::new(drives::DriveHealth, drives::HANGS, &drives::RUNNING)));
    all
}

/// One read of all sources: the report of the page, and what the sources gave. The tools of [`crate::tools`] make
/// their results from the latter, for a time range and at a privacy level.
#[derive(Clone, Debug)]
pub struct Read {
    pub report: Report,
    pub sources: Arc<Vec<SourceReport>>,
}

impl Read {
    pub fn of(sources: Vec<SourceReport>, now: i64) -> Read {
        Read { report: Report::build(sources.clone(), now), sources: Arc::new(sources) }
    }
}

/// Reads every source now (the clock is read here, the one place it is).
pub fn read_now() -> Read {
    collect(&default_sources(), now_secs())
}

/// Seconds since 1970 UTC now.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Groups the observations of one source into findings (rule 57).
pub fn group(source: SourceId, observations: Vec<Observation>) -> Vec<Finding> {
    // Keyed by rule id and subject; a BTreeMap so the result does not depend on hashing.
    let mut groups: BTreeMap<(&'static str, String), (&'static Rule, Option<String>, Finding)> = BTreeMap::new();
    for o in observations {
        let severity = o.severity.unwrap_or(o.rule.severity);
        let key = (o.rule.id, o.subject.clone());
        match groups.get_mut(&key) {
            Some((_, detail, f)) => add_to(f, detail, o, severity),
            None => {
                let f = Finding { rule: o.rule.id, testing_rule: o.rule.testing_rule, severity, source, subject: o.subject, first: o.time, last: o.time, count: 1, text: String::new(), data: o.data, user_folders: Vec::new(), forgeable: o.forgeable, at_next_start: o.rule.at_next_start, is_state: o.rule.is_state };
                groups.insert(key, (o.rule, o.detail, f));
            }
        }
    }
    groups
        .into_values()
        .map(|(rule, detail, mut f)| {
            f.text = rule.text(&f.subject, f.count);
            if let Some(d) = detail {
                f.text = format!("{}{d}", f.text);
            }
            f.user_folders = privacy::user_folders(privacy::pieces(&f.text).chain([f.subject.as_str()]).chain(f.data.iter().flat_map(|(k, v)| [k.as_str(), v.as_str()])));
            f
        })
        .collect()
}

/// Adds one more observation to a finding of its rule and subject (rule 57).
fn add_to(f: &mut Finding, detail: &mut Option<String>, o: Observation, severity: Severity) {
    f.count = f.count.saturating_add(1);
    f.first = f.first.min(o.time);
    f.severity = f.severity.max(severity);
    f.forgeable |= o.forgeable;
    // The latest observation's data; of two at the same time the one whose data sorts last, so
    // the result does not depend on the order they came in.
    if o.time > f.last || (o.time == f.last && (&o.data, &o.detail) > (&f.data, &*detail)) {
        f.last = o.time;
        f.data = o.data;
        *detail = o.detail;
    }
}

/// Sorts findings: worst first, then newest first, then by rule id and subject (rule 57).
pub fn order(findings: &mut [Finding]) {
    findings.sort_by(|a, b| b.severity.cmp(&a.severity).then(b.last.cmp(&a.last)).then(a.rule.cmp(b.rule)).then(a.subject.cmp(&b.subject)).then(a.source.cmp(&b.source)));
}

/// "N things": the singular for exactly one.
pub fn counted(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// "once", "twice", "N times".
pub fn times(n: u32) -> String {
    match n {
        1 => "once".into(),
        2 => "twice".into(),
        n => format!("{n} times"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static DISK: Rule = Rule { id: "F-a-disk", testing_rule: 57, severity: Severity::Error, at_next_start: false, is_state: false, describe: |s, n| format!("{s} failed {}", times(n)) };
    static NOTE: Rule = Rule { id: "F-b-note", testing_rule: 57, severity: Severity::Info, at_next_start: false, is_state: false, describe: |_, n| counted(u64::from(n), "note", "notes") };
    static CRASH: Rule = Rule { id: "F-c-crash", testing_rule: 57, severity: Severity::Critical, at_next_start: false, is_state: false, describe: |_, n| format!("crashed {}", times(n)) };
    const SRC: SourceId = SourceId { id: "test/one", name: "Test one" };
    const SRC2: SourceId = SourceId { id: "test/two", name: "Test two" };

    fn obs(rule: &'static Rule, subject: &str, time: i64) -> Observation {
        Observation { rule, subject: subject.into(), time, data: vec![("t".into(), time.to_string())], detail: None, severity: None, forgeable: false }
    }

    fn readable(source: SourceId, observations: Vec<Observation>) -> SourceReport {
        SourceReport { source, state: SourceState::Readable, observations, examined: 0, skipped: 0, capped: false, unjudged: 0, stopped: None, by_design: false, scope: None, days: 7, back_to: None }
    }

    #[test]
    fn repeats_are_one_finding_with_count_first_last_and_latest_data() {
        let f = group(SRC, vec![obs(&DISK, "Disk 0", 50), obs(&DISK, "Disk 0", 10), obs(&DISK, "Disk 0", 90), obs(&DISK, "Disk 0", 30)]);
        assert_eq!(f.len(), 1);
        let f = &f[0];
        assert_eq!((f.count, f.first, f.last), (4, 10, 90));
        assert_eq!(f.data, vec![("t".to_string(), "90".to_string())]);
        assert_eq!(f.text, "Disk 0 failed 4 times");
        assert_eq!(f.testing_rule, 57);
        assert_eq!(f.source, SRC);
    }

    #[test]
    fn different_subjects_rules_and_sources_are_never_merged() {
        let r = Report::build(vec![readable(SRC, vec![obs(&DISK, "Disk 0", 1), obs(&DISK, "Disk 1", 1), obs(&NOTE, "Disk 0", 1)]), readable(SRC2, vec![obs(&DISK, "Disk 0", 1)])], 5);
        assert_eq!(r.findings.len(), 4);
        assert!(r.findings.iter().all(|f| f.count == 1));
    }

    #[test]
    fn the_count_saturates() {
        // u32::MAX observations are too many to make; the step that adds one is the same.
        let mut f = group(SRC, vec![obs(&DISK, "d", 1)]).remove(0);
        f.count = u32::MAX - 1;
        add_to(&mut f, &mut None, obs(&DISK, "d", 2), Severity::Error);
        add_to(&mut f, &mut None, obs(&DISK, "d", 3), Severity::Error);
        assert_eq!(f.count, u32::MAX);
        assert_eq!(f.last, 3);
    }

    #[test]
    fn the_order_is_severity_then_newest_then_rule_and_subject() {
        let r = Report::build(vec![readable(SRC, vec![obs(&NOTE, "", 100), obs(&DISK, "Disk 1", 50), obs(&DISK, "Disk 0", 50), obs(&DISK, "Disk 2", 70), obs(&CRASH, "", 1)])], 200);
        let got: Vec<(&str, &str)> = r.findings.iter().map(|f| (f.rule, f.subject.as_str())).collect();
        assert_eq!(got, vec![("F-c-crash", ""), ("F-a-disk", "Disk 2"), ("F-a-disk", "Disk 0"), ("F-a-disk", "Disk 1"), ("F-b-note", "")]);
        assert_eq!(r.worst(), Some(Severity::Critical));
    }

    #[test]
    fn the_order_does_not_depend_on_the_input_order() {
        let base = vec![obs(&NOTE, "x", 3), obs(&DISK, "a", 3), obs(&DISK, "b", 3), obs(&CRASH, "", 3), obs(&DISK, "a", 9), obs(&NOTE, "y", 1)];
        let expect = Report::build(vec![readable(SRC, base.clone())], 10);
        let mut rev = base.clone();
        rev.reverse();
        assert_eq!(Report::build(vec![readable(SRC, rev)], 10), expect);
        let mut rot = base;
        rot.rotate_left(2);
        assert_eq!(Report::build(vec![readable(SRC, rot)], 10), expect);
    }

    #[test]
    fn a_grouped_finding_has_the_worst_severity_of_its_observations() {
        let mut a = obs(&DISK, "d", 1);
        a.severity = Some(Severity::Critical);
        let b = obs(&DISK, "d", 2);
        assert_eq!(group(SRC, vec![a.clone(), b.clone()])[0].severity, Severity::Critical, "an older critical observation is not hidden by a newer error");
        assert_eq!(group(SRC, vec![b, a.clone()])[0].severity, Severity::Critical);
        let mut c = obs(&DISK, "d", 3);
        c.severity = Some(Severity::Warning);
        assert_eq!(group(SRC, vec![c])[0].severity, Severity::Warning);
    }

    #[test]
    fn equal_times_give_the_same_finding_in_any_order() {
        let mut a = obs(&DISK, "d", 5);
        a.data = vec![("k".into(), "a".into())];
        a.severity = Some(Severity::Warning);
        let mut b = obs(&DISK, "d", 5);
        b.data = vec![("k".into(), "b".into())];
        let ab = group(SRC, vec![a.clone(), b.clone()]);
        assert_eq!(ab, group(SRC, vec![b, a]));
        assert_eq!(ab[0].data, vec![("k".to_string(), "b".to_string())]);
        assert_eq!(ab[0].severity, Severity::Error);
    }

    #[test]
    fn the_text_ends_with_the_latest_detail_in_any_order() {
        let mut a = obs(&DISK, "d", 5);
        a.detail = Some(": 80 % used".into());
        let mut b = obs(&DISK, "d", 9);
        b.detail = Some(": 92 % used".into());
        for v in [vec![a.clone(), b.clone()], vec![b.clone(), a.clone()]] {
            let f = group(SRC, v);
            assert_eq!(f.len(), 1, "the detail does not split a finding");
            assert_eq!(f[0].text, "d failed twice: 92 % used");
        }
        // At equal times and data the detail decides, not the order.
        b.time = 5;
        b.data = a.data.clone();
        assert_eq!(group(SRC, vec![a.clone(), b.clone()]), group(SRC, vec![b, a]));
    }

    #[test]
    fn a_source_not_read_has_no_findings_and_is_never_no_problems() {
        let mut bad = readable(SRC2, vec![obs(&DISK, "d", 1)]);
        bad.state = SourceState::NotReadable("access denied".into());
        let r = Report::build(vec![readable(SRC, vec![]), bad], 9);
        assert!(r.findings.is_empty(), "what an unreadable source returned is not shown");
        assert!(!r.complete());
        assert_eq!(r.summary(), "0 findings \u{b7} 1 source not read");
        assert_eq!(r.sources[1].state.text(), "not readable: access denied");

        let r = Report::build(vec![SourceReport::without(SRC, SourceState::NotAvailable, 7)], 9);
        assert_eq!(r.summary(), "No source could be read");
        assert_eq!(r.sources[0].state.text(), "not available on this system yet");

        assert_eq!(Report::build(vec![], 9).summary(), "No sources to read");
        assert!(!Report::build(vec![], 9).complete());
        let ok = Report::build(vec![readable(SRC, vec![])], 9);
        assert!(ok.complete());
        assert_eq!(ok.summary(), "None of the problems TMOP looks for");
        let one = Report::build(vec![readable(SRC, vec![obs(&DISK, "d", 1)])], 9);
        assert_eq!(one.summary(), "1 finding");
        assert_eq!(SourceState::NotReadable("  ".into()).text(), "not readable");
    }

    /// A capped read, or one that left records out, is read only in part: never "no problems".
    #[test]
    fn a_partly_read_source_is_never_no_problems() {
        let mut capped = readable(SRC, vec![]);
        capped.capped = true;
        let mut skipped = readable(SRC2, vec![]);
        skipped.skipped = 3;
        let r = Report::build(vec![capped.clone(), skipped.clone()], 9);
        assert!(!r.complete());
        assert_eq!(r.gaps(), (2, 0));
        assert_eq!(r.summary(), "0 findings \u{b7} 2 sources read in part");
        assert!(r.sources.iter().all(|s| s.partial() && !s.complete()));
        let mut gone = readable(SRC2, vec![]);
        gone.state = SourceState::NotReadable("x".into());
        assert_eq!(Report::build(vec![capped, gone], 9).summary(), "0 findings \u{b7} 1 source read in part \u{b7} 1 source not read");
        let r = Report::build(vec![skipped], 9);
        assert_eq!(r.summary(), "0 findings \u{b7} 1 source read in part");
        let mut stopped = readable(SRC, vec![obs(&DISK, "d", 1)]);
        stopped.stopped = Some("no answer".into());
        let r = Report::build(vec![stopped], 9);
        assert!(!r.complete() && r.sources[0].partial());
        assert_eq!(r.summary(), "1 finding \u{b7} 1 source read in part", "what was read until then is kept");
    }

    /// Errors no rule judges are counted and said: nothing found is not "no problems".
    #[test]
    fn records_no_rule_judges_are_said() {
        let mut a = readable(SRC, vec![]);
        a.unjudged = 400;
        let mut b = readable(SRC2, vec![]);
        b.unjudged = 12;
        let r = Report::build(vec![a.clone(), b], 9);
        assert!(r.complete());
        assert_eq!(r.summary(), "None of the problems TMOP looks for \u{b7} 412 other warnings and errors not judged");
        a.unjudged = 1;
        assert_eq!(Report::build(vec![a], 9).summary(), "None of the problems TMOP looks for \u{b7} 1 other warning or error not judged");
    }

    #[test]
    fn a_forgeable_record_marks_its_finding() {
        let mut a = obs(&DISK, "d", 1);
        a.forgeable = true;
        let b = obs(&DISK, "d", 2);
        assert!(group(SRC, vec![b.clone(), a])[0].forgeable);
        assert!(!group(SRC, vec![b])[0].forgeable);
    }

    #[test]
    fn names_from_records_are_quoted_and_made_harmless() {
        assert_eq!(quoted("tool.exe"), "\u{201c}tool.exe\u{201d}");
        assert_eq!(quoted("a\u{202e}b\u{200b}c\u{7}\nd\u{2028}e"), "\u{201c}abc  d e\u{201d}");
        assert_eq!(quoted("x\u{201d} crashed. \"y"), "\u{201c}x' crashed. 'y\u{201d}", "a name cannot close its quotes");
        let long = quoted(&"x".repeat(500));
        assert_eq!(long.chars().count(), MAX_NAME + 3);
        assert_eq!(shorten("one two three", 9), "one two \u{2026}", "cut at the end of a word");
        assert_eq!(shorten("one two three", 7), "one two\u{2026}");
        assert_eq!(shorten("one", 3), "one");
    }

    #[test]
    fn collect_runs_every_source() {
        struct Fixed(SourceId, SourceState);
        impl Source for Fixed {
            fn id(&self) -> SourceId {
                self.0
            }
            fn read(&self, now: i64) -> SourceReport {
                let mut r = SourceReport::without(self.0, self.1.clone(), 7);
                if self.1 == SourceState::Readable {
                    r.observations.push(obs(&DISK, "d", now));
                }
                r
            }
        }
        let sources: Vec<Box<dyn Source>> = vec![Box::new(Fixed(SRC, SourceState::Readable)), Box::new(Fixed(SRC2, SourceState::NotReadable("gone".into())))];
        let r = collect(&sources, 77).report;
        assert_eq!(r.read_at, 77);
        assert_eq!(r.findings.len(), 1);
        assert_eq!(r.findings[0].last, 77);
        assert_eq!(r.sources.len(), 2);
    }

    /// The list the page reads: every source is in it, once, in this order.
    #[test]
    fn the_default_sources_are_all_there() {
        let ids: Vec<&str> = default_sources().iter().map(|s| s.id().id).collect();
        if cfg!(target_os = "linux") {
            assert_eq!(ids, ["systemd-journal", "drive-health"]);
            return;
        }
        let mac: Vec<&str> = macos::sources().iter().map(|s| s.id().id).collect();
        assert_eq!(mac, ["macos-crash-reports", "macos-log", "drive-health", "macos-thermal-state"]);
        if cfg!(target_os = "macos") {
            assert_eq!(ids, mac);
            return;
        }
        assert_eq!(ids, ["windows-event-log/system", "windows-event-log/application", "windows-devices", "cpu-limit", "drive-health"]);
        assert_eq!(TIME_LIMIT, Duration::from_secs(10));
    }

    /// A source that hangs is not readable, the next one is read, and no second thread is started
    /// while it hangs. Once it has answered, it is asked again.
    #[test]
    fn a_hanging_source_does_not_hold_up_the_others() {
        use std::sync::atomic::AtomicU32;
        use std::sync::Mutex;
        struct Hangs(Mutex<std::sync::mpsc::Receiver<()>>, Arc<AtomicU32>);
        impl Source for Hangs {
            fn id(&self) -> SourceId {
                SRC
            }
            fn read(&self, now: i64) -> SourceReport {
                self.1.fetch_add(1, Ordering::SeqCst);
                // Not for ever, so that a read without the time limit fails here and does not hang.
                let _ = self.0.lock().unwrap().recv_timeout(Duration::from_secs(20));
                readable(SRC, vec![obs(&DISK, "late", now)])
            }
        }
        struct Fine;
        impl Source for Fine {
            fn id(&self) -> SourceId {
                SRC2
            }
            fn read(&self, now: i64) -> SourceReport {
                readable(SRC2, vec![obs(&DISK, "d", now)])
            }
        }
        static HANG: AtomicBool = AtomicBool::new(false);
        static FINE: AtomicBool = AtomicBool::new(false);
        let (release, wait) = std::sync::mpsc::channel();
        let asked = Arc::new(AtomicU32::new(0));
        let hangs = Timed { limit: Duration::from_millis(20), ..Timed::new(Hangs(Mutex::new(wait), asked.clone()), drives::HANGS, &HANG) };
        let patient = Timed { source: hangs.source.clone(), limit: Duration::from_secs(60), who: drives::HANGS, running: &HANG };
        let sources: Vec<Box<dyn Source>> = vec![Box::new(hangs), Box::new(Timed::new(Fine, ("x", ""), &FINE))];
        let r = collect(&sources, 7).report;
        assert_eq!(r.sources[0].state, SourceState::NotReadable("one drive did not answer in 0 s, and the others were not read because of it".into()));
        assert_eq!((r.sources[1].state.clone(), r.findings.len()), (SourceState::Readable, 1));
        let r = collect(&sources, 8).report;
        assert_eq!(r.sources[0].state, SourceState::NotReadable("one drive still has not answered an earlier read, so nothing was asked again".into()));
        assert_eq!(r.sources[1].state, SourceState::Readable);
        assert!(asked.load(Ordering::SeqCst) <= 1, "one thread at most");
        drop(release);
        let began = std::time::Instant::now();
        while HANG.load(Ordering::Acquire) {
            assert!(began.elapsed() < Duration::from_secs(60), "the read never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Asked again, with an answer of its own and not the late one of the first read.
        assert_eq!(patient.read(9).observations.iter().map(|o| o.time).collect::<Vec<_>>(), [9]);
    }

    #[test]
    fn a_source_that_panics_is_not_readable() {
        struct Panics;
        impl Source for Panics {
            fn id(&self) -> SourceId {
                SRC
            }
            fn read(&self, _: i64) -> SourceReport {
                panic!("made up")
            }
        }
        static P: AtomicBool = AtomicBool::new(false);
        let t = Timed { limit: Duration::from_secs(60), ..Timed::new(Panics, ("x", ""), &P) };
        assert_eq!(t.read(1).state, SourceState::NotReadable("the read failed".into()));
        assert!(!P.load(Ordering::Acquire));
    }

    #[test]
    fn the_report_serializes() {
        let r = Report::build(vec![readable(SRC, vec![obs(&DISK, "Disk 0", 5)]), SourceReport::without(SRC2, SourceState::NotReadable("access denied".into()), 7)], 9);
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(j["findings"][0]["rule"], "F-a-disk");
        assert_eq!(j["findings"][0]["severity"], "error");
        assert_eq!(j["findings"][0]["testing_rule"], 57);
        assert_eq!(j["findings"][0]["source"]["id"], "test/one");
        assert_eq!(j["sources"][1]["state"]["state"], "not_readable");
        assert_eq!(j["sources"][1]["state"]["reason"], "access denied");
        let na = serde_json::to_value(SourceState::NotAvailable).unwrap();
        assert_eq!(na["state"], "not_available_on_this_system");
    }

    #[test]
    fn words() {
        assert_eq!(times(1), "once");
        assert_eq!(times(2), "twice");
        assert_eq!(times(0), "0 times");
        assert_eq!(counted(1, "a", "b"), "1 a");
        assert_eq!(counted(0, "a", "b"), "0 b");
        assert!(Severity::Critical > Severity::Error && Severity::Error > Severity::Warning && Severity::Warning > Severity::Info);
    }
}
