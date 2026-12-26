//! `list_findings`: the findings of a time range with the state of every source (rules 110 to 113).
//! Pure: what the sources gave is passed in.

use super::time::{range, Range};
use super::{count, fit, limit, ToolError, LIST_BYTES};
use crate::findings::privacy::Known;
use crate::findings::{Finding, Report, Severity, SourceReport, SourceState, SourceStatus};
use crate::snapshot::{output, Figure, Gate, Identity, Privacy, Text};
use serde_json::{Map, Value};

/// The range without arguments: what the Event Log source reads.
pub const DEFAULT_MINUTES: i64 = crate::findings::eventlog::DAYS as i64 * 1440;
pub const DEFAULT_LIMIT: usize = 50;
pub const MAX_LIMIT: usize = 200;
/// The most data values of one finding.
pub const MAX_DATA: usize = 24;

/// The arguments of `list_findings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    pub range: Range,
    pub min_severity: Severity,
    pub limit: usize,
}

const SEVERITIES: [(&str, Severity); 4] = [("info", Severity::Info), ("warning", Severity::Warning), ("error", Severity::Error), ("critical", Severity::Critical)];

impl Ask {
    pub fn from_args(args: &Map<String, Value>, now: i64) -> Result<Ask, ToolError> {
        let min_severity = match args.get("min_severity") {
            None => Severity::Info,
            Some(v) => SEVERITIES.iter().find(|(w, _)| v.as_str() == Some(w)).map(|(_, s)| *s).ok_or_else(|| ToolError::new("min_severity must be info, warning, error or critical"))?,
        };
        Ok(Ask { range: range(args, now, DEFAULT_MINUTES)?, min_severity, limit: limit(args, DEFAULT_LIMIT, MAX_LIMIT) })
    }
}

output! {
    /// The result of `list_findings`.
    pub struct Findings {
        pub privacy: Privacy,
        pub read_at_utc: Text,
        pub from_utc: Text,
        pub to_utc: Text,
        /// What can be said from what was read, in words; never "no problems".
        pub conclusion: Text,
        /// Every source was read completely, for the whole range.
        pub complete: bool,
        /// What was read, read in part or not, and why.
        pub sources: Vec<SourceLine>,
        /// How many findings the filters left, and how many of them are here.
        pub total: u64,
        pub shown: u64,
        pub cut: bool,
        pub note: Option<Text>,
        /// Findings of the range below min_severity, left out.
        pub below_min_severity: u64,
        /// The worst first; not readable when no source was read.
        pub findings: Figure<Vec<Line>>,
    }

    /// One source of findings.
    pub struct SourceLine {
        pub id: Text,
        pub name: Text,
        /// "read", "read in part", "not readable" or "not available on this system".
        pub state: Text,
        /// Why it was not read, or only in part.
        pub reason: Option<Figure<Text>>,
        /// Nothing went wrong: what is missing is only what TMOP does not read, or not here.
        pub by_design: bool,
        /// "the last 7 days", or "as it is now" for a source without a past; `null` when not read.
        pub covers: Option<Text>,
        /// It covers the whole range asked for.
        pub covers_range: bool,
        /// Records looked at, those that could not be decoded, and errors or warnings that no rule
        /// of TMOP judges: all of the whole read, not only of the range.
        pub records_examined: Figure<u32>,
        pub records_not_decoded: Figure<u32>,
        pub other_errors_and_warnings: Figure<u32>,
        /// The read stopped at its limit: older records were not looked at.
        pub stopped_at_limit: bool,
    }

    /// One finding: a rule about one thing, seen `count` times.
    pub struct Line {
        /// TMOP's stable id of the rule ("F-disk-bad-block").
        pub rule: Text,
        pub severity: Text,
        pub source: Text,
        /// The finding in one sentence, built by TMOP; it can hold names of the PC.
        pub text: Figure<Text>,
        /// What it is about.
        pub about: Figure<Text>,
        pub count: u32,
        pub first_utc: Text,
        pub last_utc: Text,
        /// What the times are.
        pub times_are: Text,
        /// Any program could have written the record: a claim of the log, not a fact.
        pub any_program_could_have_written_it: bool,
        /// The data of the latest record.
        pub evidence: Vec<Datum>,
        /// Data values that are not in `evidence`: past the limit, or left out by the level.
        pub evidence_left_out: u64,
    }

    /// One data value of the record behind a finding.
    pub struct Datum {
        pub name: Text,
        pub value: Figure<Text>,
    }
}

/// The data values that are a number by definition: shown at every level when they are one.
/// An unexpected restart's stand behind the id of their event ("41.BugcheckCode").
const NUMBERS: &[&str] = &[
    "EventID",
    "Level",
    "EventRecordID",
    "BugcheckCode",
    "ProblemCode",
    "AvailableSparePercent",
    "AvailableSpareThresholdPercent",
    "PercentageUsed",
    "MediaErrors",
    "Seconds",
    "AverageClockPercentOfBase",
    "BusyProcessorsPercent",
];

/// Reasons the sources give, `{}` for a number: TMOP's own words without a name in them, so shown
/// at every level. Any other reason is withheld at `numbers`.
const REASONS: &[&str] = &[
    "access denied (this account may not read this log)",
    "access denied",
    "no answer from the Event Log service",
    "no answer from the Event Log service, after {} records had been read",
    "this log does not exist on this PC",
    "Windows did not accept the query",
    "Windows error {}",
    "Windows error {}, after {} records had been read",
    "stopped after {} seconds, when {} records had been read",
    "Windows did not answer in {} s",
    "Windows still has not answered an earlier read, so nothing was asked again",
    "one drive did not answer in {} s, and the others were not read because of it",
    "one drive still has not answered an earlier read, so nothing was asked again",
    "the read failed",
    "Windows listed no devices",
    "Windows gave no device's state",
    "the list ended early, access denied",
    "the list ended early, Windows error {}",
    "the drives could not be listed, access denied",
    "the drives could not be listed, Windows error {}",
    "Windows listed no drive",
    "TMOP does not read the health of SATA drives yet",
    "TMOP cannot read the health of this kind of drive",
    "the drive or its driver does not give its health",
    "the reply could not be decoded",
    "no reading (the drive's answer is not plausible)",
    "its available spare could not be read",
    "its media errors could not be read",
    super::live::NOT_WATCHED,
];

/// A reason of [`REASONS`], also several with a `·` between them and with the drives they are
/// about in front ("Disks 0, 2: "), written again from TMOP's own words; `None` for any other.
fn own_reason(reason: &str) -> Option<Text> {
    let mut parts = Vec::new();
    for part in reason.split(" \u{b7} ") {
        let bare = part.strip_prefix("Disk").and_then(|p| p.split_once(": ")).filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit() || matches!(c, 's' | ',' | ' ')));
        let part = bare.map_or(part, |(_, why)| why);
        let (mut shape, mut numbers, mut run) = (String::new(), Vec::new(), String::new());
        for c in part.chars().chain(['\0']) {
            if c.is_ascii_digit() {
                run.push(c);
                continue;
            }
            if !run.is_empty() {
                numbers.push(run.parse::<u64>().ok()?);
                shape.push_str("{}");
                run.clear();
            }
            if c != '\0' {
                shape.push(c);
            }
        }
        let template = REASONS.iter().find(|r| **r == shape)?;
        parts.push(Text::filled(template, &numbers));
    }
    Some(Text::joined(&parts, " \u{b7} "))
}

/// A reason at the level in force: TMOP's own words at every level; one that is not known to be
/// free of names is withheld at `numbers`.
fn reason(why: &str, g: &Gate) -> Figure<Text> {
    match own_reason(why) {
        Some(t) => Figure::known(t),
        None if why.trim().is_empty() => Figure::not_readable(),
        None => g.sentence(why),
    }
}

/// What [`privacy`](crate::findings::privacy) replaces, from the identity the gate has.
fn known(id: &Identity) -> Known {
    let some = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
    let mut computer: Vec<String> = Vec::new();
    for c in std::iter::once(&id.computer).chain(&id.extra_computers) {
        computer.extend([c.split('.').next().unwrap_or_default(), c].into_iter().filter_map(some));
    }
    Known { user_name: some(&id.user), profile: some(&id.profile), computer }
}

/// Whether the source has only the present, not a past: what it saw has the time of the read.
fn is_now_only(s: &SourceStatus) -> bool {
    use crate::findings::{devices, drives};
    [devices::SOURCE, drives::SOURCE].contains(&s.source)
}

/// The days back a log source reads. A source that did not answer gives none of its own.
fn days(s: &SourceStatus) -> i64 {
    i64::from(s.days.max(crate::findings::eventlog::DAYS))
}

fn covers_range(s: &SourceStatus, r: &Range, now: i64) -> bool {
    if is_now_only(s) {
        r.to >= now
    } else {
        r.from >= now - days(s) * 86_400
    }
}

fn source_line(s: &SourceStatus, r: &Range, now: i64, g: &Gate) -> SourceLine {
    let covers_range = covers_range(s, r, now);
    let read = s.state == SourceState::Readable;
    let figure = |n: u32| if read { Figure::known(n) } else { Figure::not_readable() };
    let (state, why) = match &s.state {
        SourceState::NotReadable(why) => ("not readable", Some(reason(why, g))),
        SourceState::NotAvailable => ("not available on this system", Some(Figure::known(Text::fixed("TMOP cannot read this source on this system yet")))),
        SourceState::Readable if s.complete() => ("read", None),
        SourceState::Readable => {
            let mut parts = Vec::new();
            if s.capped {
                parts.push(Text::fixed("stopped at the limit of records, so older ones were not looked at"));
            }
            if s.skipped > 0 {
                parts.push(Text::filled("{} records could not be read or decoded", &[u64::from(s.skipped)]));
            }
            let own = s.stopped.as_deref().map(|w| (own_reason(w), w));
            match own {
                Some((Some(t), _)) => {
                    parts.push(t);
                    ("read in part", Some(Figure::known(Text::joined(&parts, "; "))))
                }
                // Its words can hold a name: they go through the gate on their own.
                Some((None, w)) => ("read in part", Some(g.sentence(w))),
                None => ("read in part", Some(Figure::known(Text::joined(&parts, "; ")))),
            }
        }
    };
    SourceLine {
        id: Text::fixed(s.source.id),
        name: Text::fixed(s.source.name),
        state: Text::fixed(state),
        reason: why,
        by_design: s.by_design || s.state == SourceState::NotAvailable,
        covers: read.then(|| if is_now_only(s) { Text::fixed("as it is now") } else { Text::filled("the last {} days", &[days(s) as u64]) }),
        covers_range: covers_range && read,
        records_examined: figure(s.examined),
        records_not_decoded: figure(s.skipped),
        other_errors_and_warnings: figure(s.unjudged),
        stopped_at_limit: s.capped,
    }
}

fn severity_word(s: Severity) -> &'static str {
    SEVERITIES.iter().find(|(_, x)| *x == s).map_or("info", |(w, _)| w)
}

/// A number of [`NUMBERS`] as evidence: its name from the table, its value a number.
fn number(name: &str, value: &str) -> Option<Datum> {
    let (event, bare) = match name.split_once('.') {
        Some((id, rest)) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => (Some(id.parse::<u64>().ok()?), rest),
        _ => (None, name),
    };
    let known = Text::fixed(NUMBERS.iter().find(|n| **n == bare)?);
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let value = match value.parse::<u64>() {
        Ok(n) => Text::filled("{}", &[n]),
        Err(_) => Text::number(value.parse().ok()?)?,
    };
    let name = event.map_or(known.clone(), |id| Text::joined(&[Text::filled("{}", &[id]), known], "."));
    Some(Datum { name, value: Figure::known(value) })
}

fn datum(name: &str, value: &str, g: &Gate) -> Option<Datum> {
    if let Some(d) = number(name, value) {
        return Some(d);
    }
    // Without its name a value says nothing: the pair is left out, and counted.
    let name = g.value(name).value?;
    // An empty value was recorded as empty; it is not one that could not be read.
    let value = if value.trim().is_empty() { Figure::known(Text::fixed("")) } else { g.value(value) };
    Some(Datum { name, value })
}

fn line(f: &Finding, known: &Known, g: &Gate) -> Line {
    let f = f.redacted(known);
    let evidence: Vec<Datum> = f.data.iter().filter_map(|(name, value)| datum(name, value, g)).take(MAX_DATA).collect();
    Line {
        rule: Text::fixed(f.rule),
        severity: Text::fixed(severity_word(f.severity)),
        source: Text::fixed(f.source.id),
        text: g.sentence(&f.text),
        about: g.sentence(&f.subject),
        count: f.count,
        first_utc: Text::utc(f.first),
        last_utc: Text::utc(f.last),
        times_are: Text::fixed(match (f.is_state, f.at_next_start) {
            (true, _) => "the time of this read: it describes how something is now",
            (_, true) => "the next start of the computer, not the moment of the problem",
            _ => "when it was recorded",
        }),
        any_program_could_have_written_it: f.forgeable,
        evidence_left_out: count(f.data.len() - evidence.len()),
        evidence,
    }
}

/// What the read allows to say (rule 113).
fn conclusion(report: &Report, complete: bool, total: u64, below: u64) -> Text {
    let read = report.sources.iter().filter(|s| s.state == SourceState::Readable).count();
    let sources = [count(read), count(report.sources.len())];
    if read == 0 {
        return Text::fixed("No source could be read, so nothing is known about problems of this computer.");
    }
    let mut parts = vec![match (total + below, complete) {
        (0, true) => Text::fixed("None of the problems TMOP looks for was found in this time range; it does not look for every problem."),
        (0, false) => Text::fixed("Nothing was found in what was read, which does not mean that there are no problems."),
        _ => Text::counts("{} found in this time range.", &[total + below]),
    }];
    if !complete {
        parts.push(Text::filled("Only {} of {} sources were read, or some not completely or not for the whole range: see sources.", &sources));
    }
    if below > 0 {
        parts.push(Text::counts("{} below min_severity left out.", &[below]));
    }
    Text::joined(&parts, " ")
}

/// The result: `reports` at `now`, only what was seen in the range (so a count and the first and
/// last time are of the range too), filtered and bounded.
pub fn build(mut reports: Vec<SourceReport>, ask: &Ask, now: i64, g: &Gate) -> Findings {
    let r = &ask.range;
    // A range up to now has what is so now, which the sources note with the time of the read.
    let last = if r.to >= now { r.to.max(now) } else { r.to - 1 };
    for s in &mut reports {
        s.observations.retain(|o| (r.from..=last).contains(&o.time));
    }
    let report = Report::build(reports, now);
    let complete = report.complete() && report.sources.iter().all(|s| covers_range(s, r, now));
    let known = known(g.id);
    let picked: Vec<&Finding> = report.findings.iter().filter(|f| f.severity >= ask.min_severity).collect();
    let (total, below) = (count(picked.len()), count(report.findings.len() - picked.len()));
    let list = fit(picked.iter().take(ask.limit).map(|f| line(f, &known, g)).collect(), ask.limit, LIST_BYTES);
    let shown = count(list.len());
    let any_read = report.sources.iter().any(|s| s.state == SourceState::Readable);
    Findings {
        privacy: g.privacy,
        read_at_utc: Text::utc(now),
        from_utc: Text::utc(r.from),
        to_utc: Text::utc(r.to),
        conclusion: conclusion(&report, complete, total, below),
        complete,
        sources: report.sources.iter().map(|s| source_line(s, r, now, g)).collect(),
        total,
        shown,
        cut: shown < total,
        note: (shown < total).then(|| Text::counts("showing {} of {} findings, the worst first; narrow the time range or raise min_severity", &[shown, total])),
        below_min_severity: below,
        findings: if any_read { Figure::known(list) } else { Figure::not_readable() },
    }
}
