//! `list_findings`: the findings of a time range with the state of every source (rules 110 to 113).
//! Pure: what the sources gave is passed in.

use super::time::{range, Range};
use super::{count, cut_note, fit, limit, ToolError, LIST_BYTES};
use crate::findings::privacy::Known;
use crate::findings::{Finding, Observation, Report, Severity, SourceReport, SourceState, SourceStatus};
use crate::snapshot::{name_without_paths, output, without_paths, Figure, Gate, Identity, Privacy, Text};
use serde_json::{Map, Value};
use std::cmp::Reverse;

/// The range without arguments: what the Event Log source reads.
pub const DEFAULT_MINUTES: i64 = crate::findings::eventlog::DAYS as i64 * 1440;
pub const DEFAULT_LIMIT: usize = 50;
pub const MAX_LIMIT: usize = 200;
/// The most data values of one finding.
pub const MAX_DATA: usize = 24;
/// A range that ends less than this before the clock, in seconds, is meant to reach up to now: the
/// client took "now" from a clock of its own.
pub const UP_TO_NOW: i64 = 300;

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
        let mut range = range(args, now, DEFAULT_MINUTES)?;
        // Without a start it is where the log source begins, not a little before it.
        let begin = now - DEFAULT_MINUTES * 60;
        if !args.contains_key("from") && !args.contains_key("last_minutes") && range.to > begin {
            range.from = range.from.max(begin);
        }
        Ok(Ask { range, min_severity, limit: limit(args, DEFAULT_LIMIT, MAX_LIMIT) })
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
        /// Every source was read completely, for the whole range. It does not speak of what is dated
        /// after the end of the range ([`Findings::after_range`]).
        pub complete: bool,
        /// How things are, whatever the range: the first of the two lists, so it is not overlooked.
        pub as_it_is_now: AsItIsNow,
        /// What was read, read in part or not, and why.
        pub sources: Vec<SourceLine>,
        /// What was recorded in the range: how many findings the filters left, and how many of them
        /// are here.
        pub total: u64,
        pub shown: u64,
        pub cut: bool,
        pub note: Option<Text>,
        /// Findings of the range below min_severity, left out.
        pub below_min_severity: u64,
        /// Recorded problems dated after the end of the range, left out.
        pub after_range: u64,
        /// The worst first, of one severity those any program could have written last; not readable
        /// when no source that records was read.
        pub findings: Figure<Vec<Line>>,
    }

    /// Findings about how something is at the time of the read. The range does not apply to them.
    pub struct AsItIsNow {
        pub explanation: Text,
        pub read_at_utc: Text,
        pub total: u64,
        pub shown: u64,
        pub cut: bool,
        pub note: Option<Text>,
        pub below_min_severity: u64,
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
        /// "the last 7 days"; how far back it came when it stopped early; "as it is now" for a source
        /// without a past; `null` when not read.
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
        /// What it is about; `null` when the rule is about nothing in particular.
        pub about: Option<Figure<Text>>,
        pub count: u32,
        pub first_utc: Text,
        pub last_utc: Text,
        /// What the times are.
        pub times_are: Text,
        /// The last time is after the clock of this PC: the clock was changed, so the times are not
        /// to be relied on.
        pub dated_after_this_pcs_clock: bool,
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
    "ValuesAtLimit",
    "BadSectors",
    "MinutesSinceReading",
    "Seconds",
    "Priority",
    "AverageClockPercentOfBase",
    "BusyProcessorsPercent",
];

/// Reasons the sources give, `{}` for a number: TMOP's own words without a name in them, so shown
/// at every level. Any other reason is withheld at `numbers`.
const REASONS: &[&str] = &[
    "access denied (this account may not read this log)",
    "access denied",
    "no answer from the Event Log service",
    "this log does not exist on this PC",
    "Windows did not accept the query",
    "Windows error {}",
    "stopped after {} seconds",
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
    "only the entries of this account could be read; members of the group systemd-journal can read all",
    "this system keeps its journal only until the next restart",
    "some journal files could not be read",
    "this system keeps no journal",
    "journalctl did not answer in {} s",
    "journalctl ended with error {}",
    "it needs the service UDisks{}, which is not running",
    "UDisks{} did not answer in {} s",
    "UDisks{} has not read the health yet",
    "reading an NVMe drive needs UDisks{} {}.{} or newer",
    "UDisks{} listed no drive",
    "the system bus (D-Bus) could not be reached",
    "busctl ended with error {}",
    "the health check of the drive (SMART) is switched off",
    "some health values could not be read",
    "the figures are more than a day old (the drive sleeps or does not answer)",
    "not all reports of your own programs could be read",
    "not all reports of the system and of other accounts could be read; administrators can read them",
    "log did not answer in {} s",
    "log ended with error {}",
    "there were more entries than TMOP reads, and the newest are missing",
    "log showed this account no entry at all; administrators can read it",
    "diskutil did not answer in {} s",
    "diskutil ended with error {}",
    "macOS listed no drive",
    "the busctl of this system is too old (systemd {} or newer is needed)",
    super::live::NOT_WATCHED,
];

/// What the Event Log source adds to a reason: how far it had come.
const PROGRESS: &[&str] = &[", after {} records had been read", ", after {} record had been read", ", when {} records had been read", ", when {} record had been read"];

/// `s` with each number in it as `{}`, and the numbers.
pub(super) fn shape(s: &str) -> Option<(String, Vec<u64>)> {
    let (mut shape, mut numbers, mut run) = (String::new(), Vec::new(), String::new());
    for c in s.chars().chain(['\0']) {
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
    Some((shape, numbers))
}

/// The drives a reason is about ("Disk 3: ", "Disks 0, 2: ") and what follows them. The kernel's names on
/// Linux ("Disk sda: ") are only counted, and only when `unnamed` asks for it.
fn drives(part: &str, unnamed: bool) -> Option<(Vec<Text>, &str)> {
    let (list, why) = part.split_once(": ")?;
    let (word, list) = match list.strip_prefix("Disks ") {
        Some(l) => ("Disks ", l),
        None => ("Disk ", list.strip_prefix("Disk ")?),
    };
    let numbers: Option<Vec<Text>> = list.split(", ").map(|n| n.parse::<u64>().ok().filter(|_| n.bytes().all(|b| b.is_ascii_digit())).map(|n| Text::filled("{}", &[n]))).collect();
    let Some(numbers) = numbers else {
        let names = list.split(", ").filter(|n| *n == "?" || crate::findings::udisks::is_kernel_name(n)).count();
        let all = unnamed && names == list.split(", ").count();
        return all.then(|| (vec![counted(count(names), "{} disk: ", "{} disks: ")], why));
    };
    Some((vec![Text::fixed(word), Text::joined(&numbers, ", "), Text::fixed(": ")], why))
}

/// A reason of [`REASONS`], also several with a `·` between them, with the drives they are about in
/// front and [`PROGRESS`] behind, written again from TMOP's own words; `None` for any other.
fn own_reason(reason: &str, unnamed: bool) -> Option<Text> {
    let mut parts = Vec::new();
    for part in reason.split(" \u{b7} ") {
        let (mut words, why) = drives(part, unnamed).unwrap_or((Vec::new(), part));
        let (shape, numbers) = shape(why)?;
        let known = |s: &str| REASONS.iter().find(|r| **r == s).copied();
        let (template, progress) = match known(&shape) {
            Some(t) => (t, None),
            None => PROGRESS.iter().find_map(|p| Some((known(shape.strip_suffix(p)?)?, Some(*p))))?,
        };
        let (own, rest) = numbers.split_at(template.matches("{}").count().min(numbers.len()));
        words.push(Text::filled(template, own));
        words.extend(progress.map(|p| Text::filled(p, rest)));
        parts.push(Text::joined(&words, ""));
    }
    Some(Text::joined(&parts, " \u{b7} "))
}

/// [`own_reason`], at `numbers` without the names of disks.
fn said_reason(why: &str, g: &Gate) -> Option<Text> {
    own_reason(why, false).or_else(|| own_reason(why, true).filter(|_| g.privacy == Privacy::Numbers))
}

/// A reason at the level in force: TMOP's own words at every level; one that is not known to be
/// free of names is withheld at `numbers`.
pub(super) fn reason(why: &str, g: &Gate) -> Figure<Text> {
    match said_reason(why, g) {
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
    of_now(s.source.id)
}

/// Whether the source with this id gives [`Findings::as_it_is_now`], and not what was recorded.
pub(crate) fn of_now(id: &str) -> bool {
    use crate::findings::{devices, drives, macos};
    [devices::SOURCE, drives::SOURCE, macos::thermal::SOURCE].iter().any(|s| s.id == id)
}

/// Whether the range is meant to reach up to now ([`UP_TO_NOW`]).
fn reaches_now(r: &Range, now: i64) -> bool {
    r.to >= now - UP_TO_NOW
}

/// The read ended before the source's own limit in days: what is older was not looked at.
fn ended_early(s: &SourceStatus) -> bool {
    s.capped || s.stopped.is_some()
}

/// Whether the source, when it was read, looked at the whole range. The log is read newest first, so
/// one that ended early covers it only when its last record is not newer than the start.
fn covers_range(s: &SourceStatus, r: &Range, now: i64) -> bool {
    if is_now_only(s) {
        reaches_now(r, now)
    } else {
        r.from >= now - i64::from(s.days) * 86_400 && (!ended_early(s) || s.back_to.is_some_and(|t| t <= r.from))
    }
}

/// What the source looked at.
fn covers(s: &SourceStatus) -> Text {
    let days = [u64::from(s.days)];
    match s.back_to {
        _ if is_now_only(s) => Text::fixed("as it is now"),
        _ if !ended_early(s) => Text::filled("the last {} days", &days),
        Some(t) => Text::joined(&[Text::fixed("only back to"), Text::utc(t), Text::filled("(of the last {} days)", &days)], " "),
        None => Text::filled("an unknown part of the last {} days", &days),
    }
}

/// The state of a source in words, and why it was not read or only in part.
pub(super) fn state_of(s: &SourceStatus, g: &Gate) -> (&'static str, Option<Figure<Text>>) {
    match &s.state {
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
            let own = s.stopped.as_deref().map(|w| (said_reason(w, g), w));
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
    }
}

fn source_line(s: &SourceStatus, r: &Range, now: i64, g: &Gate) -> SourceLine {
    let covers_range = covers_range(s, r, now);
    let read = s.state == SourceState::Readable;
    let figure = |n: u32| if read { Figure::known(n) } else { Figure::not_readable() };
    let (state, why) = state_of(s, g);
    SourceLine {
        id: Text::fixed(s.source.id),
        name: Text::fixed(s.source.name),
        state: Text::fixed(state),
        reason: why,
        by_design: s.by_design || s.state == SourceState::NotAvailable,
        covers: read.then(|| covers(s)),
        covers_range: covers_range && read,
        records_examined: figure(s.examined),
        records_not_decoded: figure(s.skipped),
        other_errors_and_warnings: figure(s.unjudged),
        stopped_at_limit: s.capped,
    }
}

pub(super) fn severity_word(s: Severity) -> &'static str {
    SEVERITIES.iter().find(|(_, x)| *x == s).map_or("info", |(w, _)| w)
}

/// The severity behind the word of a result; the least one for any other word.
pub(crate) fn severity_of(word: &Text) -> Severity {
    SEVERITIES.iter().find(|(w, _)| *w == word.as_str()).map_or(Severity::Info, |(_, s)| *s)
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

fn line(f: &Finding, known: &Known, now: i64, g: &Gate) -> Line {
    // The paths go first: with a folder in them replaced already, their start would not be found.
    let bare;
    let f = if g.privacy == Privacy::Names {
        bare = Finding { text: without_paths(&f.text), subject: name_without_paths(&f.subject), ..f.clone() };
        &bare
    } else {
        f
    };
    let f = f.redacted(known);
    let evidence: Vec<Datum> = f.data.iter().filter_map(|(name, value)| datum(name, value, g)).take(MAX_DATA).collect();
    Line {
        rule: Text::fixed(f.rule),
        severity: Text::fixed(severity_word(f.severity)),
        source: Text::fixed(f.source.id),
        text: g.sentence(&f.text),
        about: (!f.subject.trim().is_empty()).then(|| g.sentence(&f.subject)),
        count: f.count,
        first_utc: Text::utc(f.first),
        last_utc: Text::utc(f.last),
        times_are: Text::fixed(match (f.is_state, f.at_next_start) {
            (true, _) => "the time of this read: it describes how something is now",
            (_, true) => "the next start of the computer, not the moment of the problem",
            _ => "when it was recorded",
        }),
        dated_after_this_pcs_clock: f.last > now,
        any_program_could_have_written_it: f.forgeable,
        evidence_left_out: count(f.data.len() - evidence.len()),
        evidence,
    }
}

/// What was found, for the sentence about it. The numbers include what is below min_severity.
struct Found {
    recorded: u64,
    now: u64,
    below: u64,
    after_range: u64,
    after_clock: u64,
}

/// "1 problem ..." or "N problems ...".
fn counted(n: u64, one: &'static str, many: &'static str) -> Text {
    Text::counts(if n == 1 { one } else { many }, &[n])
}

/// What the read allows to say (rule 113). It says that nothing was found only when both lists are
/// empty.
fn conclusion(report: &Report, r: &Range, now: i64, complete: bool, f: &Found) -> Text {
    let all = count(report.sources.len());
    let read: Vec<&SourceStatus> = report.sources.iter().filter(|s| s.state == SourceState::Readable).collect();
    if read.is_empty() {
        return Text::fixed("No source could be read, so nothing is known about problems of this computer.");
    }
    let mut parts = Vec::new();
    // Both lists are empty then, so this comes first.
    let all_below = f.below > 0 && f.below == f.recorded + f.now;
    if all_below {
        parts.push(counted(f.below, "{} problem was found, but it is below the severity asked for (min_severity), so it is not listed.", "{} problems were found, but all of them are below the severity asked for (min_severity), so none is listed."));
    }
    match (f.recorded, f.now, complete) {
        (0, 0, true) => parts.push(Text::fixed("None of the problems TMOP looks for was found in this time range; it does not look for every problem.")),
        (0, 0, false) => parts.push(Text::fixed("Nothing was found in what was read, which does not mean that there are no problems.")),
        _ => {
            parts.push(counted(f.recorded, "{} problem recorded in this time range.", "{} problems recorded in this time range."));
            // Without such a source, 0 would be said of what nobody looked at.
            parts.push(if report.sources.iter().any(|s| is_now_only(s) && s.state == SourceState::Readable) {
                counted(f.now, "{} problem as the computer is now, whatever the range (see as_it_is_now).", "{} problems as the computer is now, whatever the range (see as_it_is_now).")
            } else {
                Text::fixed(NOTHING_OF_NOW)
            });
        }
    }
    if f.after_clock > 0 {
        parts.push(counted(f.after_clock, "{} of them is dated after this PC's clock.", "{} of them are dated after this PC's clock."));
    }
    if f.after_range > 0 {
        parts.push(counted(f.after_range, "{} problem is dated after the end of this range and left out.", "{} problems are dated after the end of this range and left out."));
    }
    let not_read = all - count(read.len());
    if not_read > 0 {
        parts.push(Text::counts(if not_read == 1 { "{} of {} sources was not read." } else { "{} of {} sources were not read." }, &[not_read, all]));
    }
    let in_part = count(read.iter().filter(|s| !s.complete()).count());
    if in_part > 0 {
        parts.push(Text::counts(if in_part == 1 { "{} of {} sources was read only in part." } else { "{} of {} sources were read only in part." }, &[in_part, all]));
    }
    let short = count(read.iter().filter(|s| !covers_range(s, r, now)).count());
    if short > 0 {
        parts.push(Text::counts(if short == 1 { "{} of {} sources does not cover the whole range." } else { "{} of {} sources do not cover the whole range." }, &[short, all]));
    }
    if f.below > 0 && !all_below {
        parts.push(Text::counts(if f.below == 1 { "{} of the problems is below min_severity and left out." } else { "{} of the problems are below min_severity and left out." }, &[f.below]));
    }
    Text::joined(&parts, " ")
}

const NOTHING_OF_NOW: &str = "How this computer is now was not looked at.";
const NOW_EXPLAINED: &str = "How this computer is at the time of this read. The time range of the question does not apply: this does not say how it was in that range.";
const CUT: &str = "showing {} of {} findings, the worst first; narrow the time range or raise min_severity";
const NOW_CUT: &str = "showing {} of {} findings, the worst first; raise min_severity or limit";
const FIRST_TOO_LARGE: &str = "the first of {} findings alone is larger than this server sends in one list, so none is shown";

/// The observations of `reports` that `keep` says yes to, taken out of them.
fn take(reports: &mut [SourceReport], keep: impl Fn(&Observation) -> bool) -> Vec<SourceReport> {
    let mut out = Vec::new();
    for r in reports {
        let (taken, left) = std::mem::take(&mut r.observations).into_iter().partition(&keep);
        r.observations = left;
        out.push(SourceReport { observations: taken, ..r.clone() });
    }
    out
}

/// The result: `reports` at `now`, filtered and bounded. What describes a state is a list of its own
/// and never filtered by the range; of the recorded events only those in the range count (so a count
/// and the first and last time are of the range too). Events dated after the clock belong to a range
/// that reaches up to now; events after the end of any other range are counted.
pub fn build(reports: Vec<SourceReport>, ask: &Ask, now: i64, g: &Gate) -> Findings {
    build_listed(reports, ask, now, g).result
}

/// A result, and TMOP's own findings behind the lines of its two lists, in their order, with the state of each of its
/// sources. They have what the privacy level leaves out: they are for TMOP's window (rule 211) and never for a client or
/// a model.
pub struct Listed {
    pub result: Findings,
    pub now: Vec<Finding>,
    pub recorded: Vec<Finding>,
    pub sources: Vec<SourceStatus>,
    /// The time of the read, seconds since 1970 UTC.
    pub read_at: i64,
}

/// As [`build`], with the findings behind the result.
pub fn build_listed(mut reports: Vec<SourceReport>, ask: &Ask, now: i64, g: &Gate) -> Listed {
    let r = &ask.range;
    let to_now = reaches_now(r, now);
    // A range up to now includes the second that is running.
    let last = if r.to >= now { r.to.max(now) } else { r.to - 1 };
    let states = Report::build(take(&mut reports, |o| o.rule.is_state), now);
    let after = Report::build(take(&mut reports, |o| o.time > last && !(to_now && o.time > now)), now);
    for s in &mut reports {
        s.observations.retain(|o| o.time >= r.from);
    }
    let report = Report::build(reports, now);
    let complete = report.complete() && report.sources.iter().all(|s| covers_range(s, r, now));
    let known = known(g.id);
    let list = |all: &[Finding], bytes: usize| {
        let mut picked: Vec<&Finding> = all.iter().filter(|f| f.severity >= ask.min_severity).collect();
        // Before the cuts to the limit and to the bytes: of one severity, records any program could
        // have written come last, so they cannot push the others out. The sort is stable.
        picked.sort_by_key(|f| (Reverse(f.severity), f.forgeable));
        let lines = fit(picked.iter().take(ask.limit).map(|f| line(f, &known, now, g)).collect(), ask.limit, bytes);
        let own: Vec<Finding> = picked.iter().take(lines.len()).map(|f| (*f).clone()).collect();
        (count(picked.len()), count(all.len() - picked.len()), lines, own)
    };
    let read = |now_only: bool| report.sources.iter().any(|s| s.state == SourceState::Readable && is_now_only(s) == now_only);
    let figure = |lines: Vec<Line>, read: bool| if read || !lines.is_empty() { Figure::known(lines) } else { Figure::not_readable() };

    let (now_total, now_below, lines, own_now) = list(&states.findings, LIST_BYTES / 2);
    let shown = count(lines.len());
    let as_it_is_now = AsItIsNow {
        explanation: Text::fixed(NOW_EXPLAINED),
        read_at_utc: Text::utc(now),
        total: now_total,
        shown,
        cut: shown < now_total,
        note: cut_note(shown, now_total, NOW_CUT, FIRST_TOO_LARGE),
        below_min_severity: now_below,
        findings: figure(lines, read(true)),
    };
    let (total, below, lines, own_recorded) = list(&report.findings, LIST_BYTES);
    let shown = count(lines.len());
    let found = Found {
        recorded: total + below,
        now: now_total + now_below,
        below: below + now_below,
        after_range: count(after.findings.len()),
        after_clock: count(report.findings.iter().filter(|f| f.last > now).count()),
    };
    let result = Findings {
        privacy: g.privacy,
        read_at_utc: Text::utc(now),
        from_utc: Text::utc(r.from),
        to_utc: Text::utc(r.to),
        conclusion: conclusion(&report, r, now, complete, &found),
        complete,
        as_it_is_now,
        sources: report.sources.iter().map(|s| source_line(s, r, now, g)).collect(),
        total,
        shown,
        cut: shown < total,
        note: cut_note(shown, total, CUT, FIRST_TOO_LARGE),
        below_min_severity: below,
        after_range: found.after_range,
        findings: figure(lines, read(false)),
    };
    Listed { result, now: own_now, recorded: own_recorded, sources: report.sources, read_at: now }
}
