//! Findings (#336): short, numbered facts about real problems a PC recorded, each with a time, a
//! source and a severity ("Disk 0 reported a bad block 14 times").
//!
//! The core here knows nothing about where a finding comes from. A source (the Windows Event Log
//! in [`eventlog`]; later device problems, CPU limits, drive health, history) implements
//! [`Source`]: it reads what it can and hands back a [`SourceReport`], its state and the
//! [`Observation`]s it made. [`collect`] runs the sources, and [`Report::build`] turns their
//! observations into findings: one per rule and subject, with a count and the first and last
//! time ([`group`]), in a fixed order ([`order`]). A new source needs no change here.
//!
//! Rule 57 (TESTING.md), the findings core:
//!
//! - A source that was not read says so: its state is [`SourceState::NotReadable`] with the reason,
//!   or [`SourceState::NotAvailable`] where the system has no such source. Such a source has no
//!   findings. A source that was read but stopped at its limit or could not decode some records
//!   was read only in part ([`SourceStatus::complete`]). No part of TMOP says "no problems" or
//!   "none found" unless every source was read completely ([`Report::complete`],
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
//!   source's own message.
//!
//! Times are seconds since 1970-01-01 UTC. Nothing here reads a clock: the caller passes the time.

pub mod eventlog;
pub mod privacy;

use serde::Serialize;
use std::collections::BTreeMap;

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
    /// A severity that overrides the rule's, for rules whose events carry their own level.
    pub severity: Option<Severity>,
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
    /// The time range the source covered, in days back from the read.
    pub days: u32,
}

impl SourceReport {
    /// A report for a source that could not be read or is not there.
    pub fn without(source: SourceId, state: SourceState, days: u32) -> Self {
        Self { source, state, observations: Vec::new(), examined: 0, skipped: 0, capped: false, days }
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
}

/// The state of one source, as the page and the snapshot show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceStatus {
    pub source: SourceId,
    pub state: SourceState,
    pub examined: u32,
    pub skipped: u32,
    pub capped: bool,
    pub days: u32,
}

impl SourceStatus {
    /// Read, and read completely: not stopped at the limit, no record left out (rule 57).
    pub fn complete(&self) -> bool {
        self.state == SourceState::Readable && !self.capped && self.skipped == 0
    }

    /// Read, but only in part (stopped at the limit, or records left out).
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
            sources.push(SourceStatus { source: r.source, state: r.state, examined: r.examined, skipped: r.skipped, capped: r.capped, days: r.days });
        }
        order(&mut findings);
        Self { findings, sources, read_at }
    }

    /// Every source was read completely. Only then can "nothing found" be said without a "but".
    pub fn complete(&self) -> bool {
        !self.sources.is_empty() && self.sources.iter().all(SourceStatus::complete)
    }

    /// How many sources were read only in part, and how many not at all.
    pub fn gaps(&self) -> (usize, usize) {
        (self.sources.iter().filter(|s| s.partial()).count(), self.sources.iter().filter(|s| s.state != SourceState::Readable).count())
    }

    /// A copy safe to hand to another program: every finding redacted (rule 59).
    pub fn redacted(&self, known: &privacy::Known) -> Report {
        Report { findings: self.findings.iter().map(|f| f.redacted(known)).collect(), ..self.clone() }
    }

    /// The worst severity among the findings.
    pub fn worst(&self) -> Option<Severity> {
        self.findings.iter().map(|f| f.severity).max()
    }

    /// One short line about the report (rule 57): the number of findings, and the sources read
    /// only in part or not at all. "No problems" only when every source was read completely.
    pub fn summary(&self) -> String {
        let (partial, unread) = self.gaps();
        let read = self.sources.len() - unread;
        let found = counted(self.findings.len() as u64, "finding", "findings");
        if self.sources.is_empty() {
            return "No sources to read".into();
        }
        if read == 0 {
            return "No source could be read".into();
        }
        if self.complete() {
            return if self.findings.is_empty() { "No problems found in the sources read".into() } else { found };
        }
        let mut parts = vec![found];
        if partial > 0 {
            parts.push(format!("{} read in part", counted(partial as u64, "source", "sources")));
        }
        if unread > 0 {
            parts.push(format!("{} not read", counted(unread as u64, "source", "sources")));
        }
        parts.join(" \u{b7} ")
    }
}

/// Runs each source and builds the report. Meant for a worker thread.
pub fn collect(sources: &[Box<dyn Source>], now: i64) -> Report {
    Report::build(sources.iter().map(|s| s.read(now)).collect(), now)
}

/// The sources TMOP reads on this system.
pub fn default_sources() -> Vec<Box<dyn Source>> {
    eventlog::sources()
}

/// Reads every source now (the clock is read here, the one place it is).
pub fn read_now() -> Report {
    collect(&default_sources(), now_secs())
}

/// Seconds since 1970 UTC now.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Groups the observations of one source into findings (rule 57).
pub fn group(source: SourceId, observations: Vec<Observation>) -> Vec<Finding> {
    // Keyed by rule id and subject; a BTreeMap so the result does not depend on hashing.
    let mut groups: BTreeMap<(&'static str, String), (&'static Rule, Finding)> = BTreeMap::new();
    for o in observations {
        let severity = o.severity.unwrap_or(o.rule.severity);
        let key = (o.rule.id, o.subject.clone());
        match groups.get_mut(&key) {
            Some((_, f)) => add_to(f, o, severity),
            None => {
                let f = Finding { rule: o.rule.id, testing_rule: o.rule.testing_rule, severity, source, subject: o.subject, first: o.time, last: o.time, count: 1, text: String::new(), data: o.data, user_folders: Vec::new() };
                groups.insert(key, (o.rule, f));
            }
        }
    }
    groups
        .into_values()
        .map(|(rule, mut f)| {
            f.text = rule.text(&f.subject, f.count);
            f.user_folders = privacy::user_folders([f.text.as_str(), f.subject.as_str()].into_iter().chain(f.data.iter().flat_map(|(k, v)| [k.as_str(), v.as_str()])));
            f
        })
        .collect()
}

/// Adds one more observation to a finding of its rule and subject (rule 57).
fn add_to(f: &mut Finding, o: Observation, severity: Severity) {
    f.count = f.count.saturating_add(1);
    f.first = f.first.min(o.time);
    f.severity = f.severity.max(severity);
    // The latest observation's data; of two at the same time the one whose data sorts last, so
    // the result does not depend on the order they came in.
    if o.time > f.last || (o.time == f.last && o.data > f.data) {
        f.last = o.time;
        f.data = o.data;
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

    static DISK: Rule = Rule { id: "F-a-disk", testing_rule: 57, severity: Severity::Error, describe: |s, n| format!("{s} failed {}", times(n)) };
    static NOTE: Rule = Rule { id: "F-b-note", testing_rule: 57, severity: Severity::Info, describe: |_, n| counted(u64::from(n), "note", "notes") };
    static CRASH: Rule = Rule { id: "F-c-crash", testing_rule: 57, severity: Severity::Critical, describe: |_, n| format!("crashed {}", times(n)) };
    const SRC: SourceId = SourceId { id: "test/one", name: "Test one" };
    const SRC2: SourceId = SourceId { id: "test/two", name: "Test two" };

    fn obs(rule: &'static Rule, subject: &str, time: i64) -> Observation {
        Observation { rule, subject: subject.into(), time, data: vec![("t".into(), time.to_string())], severity: None }
    }

    fn readable(source: SourceId, observations: Vec<Observation>) -> SourceReport {
        SourceReport { source, state: SourceState::Readable, observations, examined: 0, skipped: 0, capped: false, days: 7 }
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
        add_to(&mut f, obs(&DISK, "d", 2), Severity::Error);
        add_to(&mut f, obs(&DISK, "d", 3), Severity::Error);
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
        assert_eq!(ok.summary(), "No problems found in the sources read");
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
        assert_ne!(r.summary(), "No problems found in the sources read");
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
        let r = collect(&sources, 77);
        assert_eq!(r.read_at, 77);
        assert_eq!(r.findings.len(), 1);
        assert_eq!(r.findings[0].last, 77);
        assert_eq!(r.sources.len(), 2);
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
