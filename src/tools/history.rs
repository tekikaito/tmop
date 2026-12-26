//! `get_history` and `get_busiest_processes`: results from the history's rows (rules 110 to 113).
//! Pure: the rows, and what is known about the history, are passed in ([`Read`]).

use super::time::{point, range, Range};
use super::{count, fit, limit, ToolError, LIST_BYTES};
use crate::history::{Config, RangeReport, Row, TopCpu, TopMem};
use crate::snapshot::{output, Figure, Gate, Privacy, Text};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::io::ErrorKind;

/// The range without arguments, in minutes.
pub const DEFAULT_MINUTES: i64 = 180;
pub const DEFAULT_ROWS: usize = 200;
pub const MAX_ROWS: usize = 500;
/// Minutes before and after the point of `get_busiest_processes`.
pub const DEFAULT_WINDOW: i64 = 10;
pub const MAX_WINDOW: i64 = 720;
pub const DEFAULT_PROCESSES: usize = 10;
pub const MAX_PROCESSES: usize = 20;

/// Whether TMOP is set to write the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recording {
    On,
    Off,
    /// The settings could not be read.
    Unknown,
}

/// What the history gave for a range.
#[derive(Clone, Debug)]
pub struct Read {
    pub recording: Recording,
    /// The days of history kept, where the settings could be read.
    pub keep_days: Option<u32>,
    /// The rows, or why the folder could not be read.
    pub rows: Result<RangeReport, ErrorKind>,
}

/// Whether the history is on, and the days it keeps: `marker` is whether the off marker is there
/// (`None`: could not tell), `settings` the settings file's answer (`Ok(None)`: it does not parse).
/// A marker switches it off whatever the settings say (rule 89); without a settings file the
/// defaults hold.
pub fn recording(marker: Option<bool>, settings: Result<Option<Config>, ErrorKind>) -> (Recording, Option<u32>) {
    let config = match settings {
        Ok(c) => c,
        Err(ErrorKind::NotFound) => Some(Config::default()),
        Err(_) => None,
    };
    let state = match (marker, config) {
        (Some(true), _) => Recording::Off,
        (_, Some(c)) if !c.enabled => Recording::Off,
        (Some(false), Some(_)) => Recording::On,
        _ => Recording::Unknown,
    };
    (state, config.map(|c| c.keep_days))
}

/// The arguments of `get_history`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    pub range: Range,
    pub step_minutes: i64,
    pub limit: usize,
}

impl Ask {
    pub fn from_args(args: &Map<String, Value>, now: i64) -> Result<Ask, ToolError> {
        let step_minutes = args.get("step_minutes").and_then(Value::as_i64).unwrap_or(1).clamp(1, 1440);
        Ok(Ask { range: range(args, now, DEFAULT_MINUTES)?, step_minutes, limit: limit(args, DEFAULT_ROWS, MAX_ROWS) })
    }
}

/// The arguments of `get_busiest_processes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Around {
    pub at: i64,
    pub range: Range,
    pub limit: usize,
}

impl Around {
    pub fn from_args(args: &Map<String, Value>, now: i64) -> Result<Around, ToolError> {
        let at = point(args, now)?;
        let window = args.get("window_minutes").and_then(Value::as_i64).unwrap_or(DEFAULT_WINDOW).clamp(1, MAX_WINDOW) * 60;
        // The minute the point lies in belongs to the window, and nothing after now does.
        let to = (at + window).min(now.max(at + 1));
        Ok(Around { at, range: Range { from: at - window, to }, limit: limit(args, DEFAULT_PROCESSES, MAX_PROCESSES) })
    }
}

output! {
    /// What is known about the history for the range asked for: the same in both results.
    pub struct Source {
        /// "on", "off" or "not readable": whether TMOP is set to record.
        pub recording: Text,
        /// The days of history kept.
        pub keep_days: Figure<u32>,
        /// "rows", "rows, read in part", "no rows", "switched off, no rows", "no history yet" or
        /// "not readable".
        pub state: Text,
        /// The state in words, with what it does not mean.
        pub explanation: Text,
        pub minutes_in_range: u64,
        /// The minutes that have a row; the others were not recorded.
        pub minutes_with_rows: Figure<u64>,
        /// Day files that could not be read, or only in part.
        pub files_not_read: u32,
        /// Damaged lines left out, in the day files of the range.
        pub damaged_lines: u32,
    }

    /// The result of `get_history`.
    pub struct History {
        pub privacy: Privacy,
        pub read_at_utc: Text,
        pub from_utc: Text,
        pub to_utc: Text,
        pub source: Source,
        pub step_minutes: u32,
        /// How many rows the range has at this step, and how many of them are here.
        pub total: u64,
        pub shown: u64,
        pub cut: bool,
        /// Which rows are here, when it was cut.
        pub note: Option<Text>,
        pub null_means: Text,
        /// Oldest first; not readable when the history could not be read.
        pub rows: Figure<Vec<Line>>,
    }

    /// One row: a minute, or several combined. `null`: no reading in that time.
    pub struct Line {
        pub start_utc: Text,
        /// How many recorded minutes the row combines.
        pub minutes: u32,
        pub cpu_avg_pct: Option<f32>,
        pub cpu_max_pct: Option<f32>,
        pub memory_used_avg_bytes: Option<u64>,
        pub memory_used_max_bytes: Option<u64>,
        pub memory_total_bytes: Option<u64>,
        /// The hottest of CPU, graphics and board.
        pub hottest_max_c: Option<f32>,
        pub cpu_max_c: Option<f32>,
        pub gpu_max_c: Option<f32>,
        /// The process with the highest average CPU share of a minute.
        pub top_cpu: Option<TopCpuLine>,
        pub top_memory: Option<TopMemoryLine>,
        pub disks: Option<Vec<Disk>>,
    }

    pub struct TopCpuLine {
        pub name: Figure<Text>,
        pub avg_pct: f32,
    }

    pub struct TopMemoryLine {
        pub name: Figure<Text>,
        pub max_bytes: u64,
    }

    pub struct Disk {
        pub title: Figure<Text>,
        pub active_avg_pct: Option<f32>,
        pub active_max_pct: Option<f32>,
        pub read_avg_bytes_per_s: Option<f64>,
        pub write_avg_bytes_per_s: Option<f64>,
        pub temperature_max_c: Option<f32>,
    }

    /// The result of `get_busiest_processes`.
    pub struct Busiest {
        pub privacy: Privacy,
        pub read_at_utc: Text,
        pub around_utc: Text,
        pub from_utc: Text,
        pub to_utc: Text,
        pub source: Source,
        /// What these lists cannot say.
        pub limits: Text,
        pub by_cpu: ByCpu,
        pub by_memory: ByMemory,
    }

    /// The processes that had the highest CPU share of a minute, the highest share first.
    pub struct ByCpu {
        pub total: u64,
        pub shown: u64,
        pub cut: bool,
        pub note: Option<Text>,
        pub processes: Figure<Vec<BusyCpu>>,
    }

    pub struct BusyCpu {
        pub name: Figure<Text>,
        /// In how many minutes it was the busiest.
        pub minutes_on_top: u32,
        pub highest_avg_pct: f32,
        /// The minute of that figure.
        pub highest_at_utc: Text,
    }

    /// The processes that had the most memory in a minute, the most first.
    pub struct ByMemory {
        pub total: u64,
        pub shown: u64,
        pub cut: bool,
        pub note: Option<Text>,
        pub processes: Figure<Vec<BusyMemory>>,
    }

    pub struct BusyMemory {
        pub name: Figure<Text>,
        pub minutes_on_top: u32,
        pub highest_bytes: u64,
        pub highest_at_utc: Text,
    }
}

pub const SWITCHED_OFF: &str = "The history is switched off in TMOP's settings and there are no rows for this range: nothing is known about it, which does not mean that nothing happened.";
pub const NO_ROWS: &str = "There are no rows for this range: TMOP was not running then, or its history was off or has been deleted since. Nothing is known about it, which does not mean that nothing happened.";
pub const NO_FOLDER: &str = "There is no history on this computer yet: TMOP writes one row per minute while it runs.";
pub const ROWS: &str = "A minute without a row was not recorded (TMOP was not running, or its history was off).";
pub const ROWS_OFF: &str = "The history is switched off in TMOP's settings now, so newer minutes are missing. A minute without a row was not recorded.";
pub const IN_PART: &str = "Part of the history could not be read (see files_not_read and damaged_lines), so rows can be missing here that were recorded.";
pub const DENIED: &str = "The history could not be read: access denied.";
pub const UNREAD: &str = "The history could not be read: the system reported an error.";
pub const FILES_UNREAD: &str = "Part of the history files of these days could not be read, and the rest has no row for this range, so it is not known what was recorded.";
const NULL_MEANS: &str = "no reading in that time (not 0)";
const LIMITS: &str = "Each minute of the history has only the one process with the highest CPU share and the one with the most memory; others that were busy too were not recorded.";

/// The state of the history for the range (rule 113), and whether its rows can be shown.
fn source(read: &Read, range: &Range) -> (Source, bool) {
    let empty = RangeReport::default();
    let report = read.rows.as_ref().unwrap_or(&empty);
    let in_part = report.files_not_read > 0 || report.damaged_lines > 0;
    let off = read.recording == Recording::Off;
    let (state, explanation, readable) = match &read.rows {
        Err(ErrorKind::PermissionDenied) => ("not readable", DENIED, false),
        Err(_) => ("not readable", UNREAD, false),
        Ok(r) if r.rows.is_empty() && in_part => ("not readable", FILES_UNREAD, false),
        Ok(_) if in_part => ("rows, read in part", IN_PART, true),
        Ok(r) if !r.rows.is_empty() => ("rows", if off { ROWS_OFF } else { ROWS }, true),
        Ok(_) if off => ("switched off, no rows", SWITCHED_OFF, true),
        Ok(r) if !r.folder => ("no history yet", NO_FOLDER, true),
        Ok(_) => ("no rows", NO_ROWS, true),
    };
    let recording = match read.recording {
        Recording::On => "on",
        Recording::Off => "off",
        Recording::Unknown => "not readable",
    };
    let with_rows = count(report.rows.len());
    let source = Source {
        recording: Text::fixed(recording),
        keep_days: Figure::measured(read.keep_days),
        state: Text::fixed(state),
        explanation: Text::fixed(explanation),
        minutes_in_range: range.minutes(),
        minutes_with_rows: match (readable, in_part) {
            (false, _) => Figure::not_readable(),
            (true, true) => Figure::known(with_rows).at_least(),
            (true, false) => Figure::known(with_rows),
        },
        files_not_read: report.files_not_read,
        damaged_lines: report.damaged_lines,
    };
    (source, readable)
}

/// Rows combined into one, and of how many minutes.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    row: Row,
    minutes: u32,
}

/// The average of `values` weighted by the samples behind each; one without a reading does not count.
fn average(values: impl Iterator<Item = (Option<f64>, u32)>) -> Option<f64> {
    let (sum, n) = values.fold((0.0, 0.0), |(s, n), (v, w)| match v.filter(|v| v.is_finite()) {
        Some(v) => (s + v * f64::from(w.max(1)), n + f64::from(w.max(1))),
        None => (s, n),
    });
    (n > 0.0).then_some(sum / n).filter(|v| v.is_finite())
}

/// The highest of the readings.
fn highest(values: impl Iterator<Item = Option<f32>>) -> Option<f32> {
    values.flatten().filter(|v| v.is_finite()).reduce(f32::max)
}

/// `rows` (oldest first) combined into steps of `step` minutes counted from `from`: averages by the
/// samples behind them, peaks the highest, the top processes those of the minute with the highest
/// figure (the earliest of equals). A step without a row is not there.
fn condense(rows: Vec<Row>, from: i64, step: i64) -> Vec<Step> {
    if step <= 1 {
        return rows.into_iter().map(|row| Step { row, minutes: 1 }).collect();
    }
    let len = step * 60;
    let mut groups: Vec<(i64, Vec<Row>)> = Vec::new();
    for r in rows {
        let start = from + (r.start - from).div_euclid(len) * len;
        match groups.last_mut() {
            Some((s, g)) if *s == start => g.push(r),
            _ => groups.push((start, vec![r])),
        }
    }
    groups.into_iter().map(|(start, g)| Step { minutes: u32::try_from(g.len()).unwrap_or(u32::MAX), row: combine(start, &g) }).collect()
}

fn combine(start: i64, g: &[Row]) -> Row {
    let avg = |of: fn(&Row) -> Option<f32>| average(g.iter().map(|r| (of(r).map(f64::from), r.samples))).map(|v| v as f32);
    let max = |of: fn(&Row) -> Option<f32>| highest(g.iter().map(of));
    let mut top_cpu: Option<&TopCpu> = None;
    let mut top_mem: Option<&TopMem> = None;
    for r in g {
        top_cpu = match (&r.top_cpu, top_cpu) {
            (Some(t), Some(best)) if t.avg_pct <= best.avg_pct => Some(best),
            (Some(t), _) => Some(t),
            (None, best) => best,
        };
        top_mem = match (&r.top_mem, top_mem) {
            (Some(t), Some(best)) if t.max_bytes <= best.max_bytes => Some(best),
            (Some(t), _) => Some(t),
            (None, best) => best,
        };
    }
    // A disk is the same one while its id and title stay the same.
    let mut names: Vec<(&str, &str)> = Vec::new();
    for d in g.iter().flat_map(|r| &r.disks) {
        if !names.contains(&(d.id.as_str(), d.title.as_str())) {
            names.push((&d.id, &d.title));
        }
    }
    let disks = names.into_iter().map(|(id, title)| {
        let of = || g.iter().flat_map(|r| r.disks.iter().filter(|d| d.id == id && d.title == title).map(|d| (d, r.samples)));
        crate::history::DiskRow {
            id: id.into(),
            title: title.into(),
            active_avg_pct: average(of().map(|(d, n)| (d.active_avg_pct.map(f64::from), n))).map(|v| v as f32),
            active_max_pct: highest(of().map(|(d, _)| d.active_max_pct)),
            read_avg_bps: average(of().map(|(d, n)| (d.read_avg_bps, n))),
            write_avg_bps: average(of().map(|(d, n)| (d.write_avg_bps, n))),
            temp_max_c: highest(of().map(|(d, _)| d.temp_max_c)),
        }
    });
    Row {
        start,
        span_secs: g.iter().fold(0, |n, r| n.saturating_add(r.span_secs)),
        samples: g.iter().fold(0, |n, r| n.saturating_add(r.samples)),
        cpu_avg_pct: avg(|r| r.cpu_avg_pct),
        cpu_max_pct: max(|r| r.cpu_max_pct),
        mem_used_avg: average(g.iter().map(|r| (r.mem_used_avg.map(|v| v as f64), r.samples))).map(|v| v as u64),
        mem_used_max: g.iter().filter_map(|r| r.mem_used_max).max(),
        mem_total: g.iter().rev().find_map(|r| r.mem_total),
        temp_max_c: max(|r| r.temp_max_c),
        cpu_temp_max_c: max(|r| r.cpu_temp_max_c),
        gpu_temp_max_c: max(|r| r.gpu_temp_max_c),
        top_cpu: top_cpu.cloned(),
        top_mem: top_mem.cloned(),
        disks: disks.collect(),
    }
}

fn line(s: &Step, g: &Gate) -> Line {
    let r = &s.row;
    Line {
        start_utc: Text::utc(r.start),
        minutes: s.minutes,
        cpu_avg_pct: r.cpu_avg_pct,
        cpu_max_pct: r.cpu_max_pct,
        memory_used_avg_bytes: r.mem_used_avg,
        memory_used_max_bytes: r.mem_used_max,
        memory_total_bytes: r.mem_total,
        hottest_max_c: r.temp_max_c,
        cpu_max_c: r.cpu_temp_max_c,
        gpu_max_c: r.gpu_temp_max_c,
        top_cpu: r.top_cpu.as_ref().map(|t| TopCpuLine { name: g.value(&t.name), avg_pct: t.avg_pct }),
        top_memory: r.top_mem.as_ref().map(|t| TopMemoryLine { name: g.value(&t.name), max_bytes: t.max_bytes }),
        disks: (!r.disks.is_empty()).then(|| {
            r.disks
                .iter()
                .map(|d| Disk {
                    title: g.name(if d.title.trim().is_empty() { &d.id } else { &d.title }),
                    active_avg_pct: d.active_avg_pct,
                    active_max_pct: d.active_max_pct,
                    read_avg_bytes_per_s: d.read_avg_bps,
                    write_avg_bytes_per_s: d.write_avg_bps,
                    temperature_max_c: d.temp_max_c,
                })
                .collect()
        }),
    }
}

/// The result of `get_history`: of too many rows the newest are kept (rule 112).
pub fn build(read: Read, ask: &Ask, now: i64, g: &Gate) -> History {
    let (source, readable) = source(&read, &ask.range);
    let mut steps = condense(read.rows.map(|r| r.rows).unwrap_or_default(), ask.range.from, ask.step_minutes);
    let total = count(steps.len());
    // Newest first for the cut, then back in order.
    steps.reverse();
    steps.truncate(ask.limit);
    let mut rows = fit(steps.iter().map(|s| line(s, g)).collect(), ask.limit, LIST_BYTES);
    rows.reverse();
    let shown = count(rows.len());
    History {
        privacy: g.privacy,
        read_at_utc: Text::utc(now),
        from_utc: Text::utc(ask.range.from),
        to_utc: Text::utc(ask.range.to),
        source,
        step_minutes: u32::try_from(ask.step_minutes).unwrap_or(1),
        total,
        shown,
        cut: shown < total,
        note: (shown < total).then(|| Text::counts("showing the newest {} of {} rows; narrow the time range or use a larger step_minutes", &[shown, total])),
        null_means: Text::fixed(NULL_MEANS),
        rows: if readable { Figure::known(rows) } else { Figure::not_readable() },
    }
}

/// One process of `get_busiest_processes` while it is added up.
struct Busy<'a, T> {
    name: &'a str,
    minutes: u32,
    highest: T,
    at: i64,
}

/// The processes of `tops` (name, figure, minute; oldest first), the highest figure first, of
/// equals the one that had it first.
fn busy<'a, T: PartialOrd + Copy>(tops: impl Iterator<Item = (&'a str, T, i64)>) -> Vec<Busy<'a, T>> {
    let mut out: Vec<Busy<'a, T>> = Vec::new();
    let mut index: HashMap<&'a str, usize> = HashMap::new();
    for (name, v, at) in tops {
        match index.get(name) {
            Some(i) => {
                let b = &mut out[*i];
                b.minutes = b.minutes.saturating_add(1);
                if v > b.highest {
                    (b.highest, b.at) = (v, at);
                }
            }
            None => {
                index.insert(name, out.len());
                out.push(Busy { name, minutes: 1, highest: v, at });
            }
        }
    }
    out.sort_by(|a, b| b.highest.partial_cmp(&a.highest).unwrap_or(std::cmp::Ordering::Equal).then(a.at.cmp(&b.at)));
    out
}

const PROCESSES_CUT: &str = "showing {} of {} processes, the highest first; use a larger limit (at most 20) or a smaller window_minutes";

/// The result of `get_busiest_processes`.
pub fn busiest(read: Read, ask: &Around, now: i64, g: &Gate) -> Busiest {
    let (source, readable) = source(&read, &ask.range);
    let rows = read.rows.map(|r| r.rows).unwrap_or_default();
    let note = |shown: u64, total: u64| (shown < total).then(|| Text::counts(PROCESSES_CUT, &[shown, total]));

    let cpu = busy(rows.iter().filter_map(|r| r.top_cpu.as_ref().map(|t| (t.name.as_str(), t.avg_pct, r.start))));
    let total = count(cpu.len());
    let list = cpu.iter().map(|b| BusyCpu { name: g.value(b.name), minutes_on_top: b.minutes, highest_avg_pct: b.highest, highest_at_utc: Text::utc(b.at) }).collect();
    let list = fit(list, ask.limit, LIST_BYTES / 2);
    let shown = count(list.len());
    let by_cpu = ByCpu { total, shown, cut: shown < total, note: note(shown, total), processes: if readable { Figure::known(list) } else { Figure::not_readable() } };

    let mem = busy(rows.iter().filter_map(|r| r.top_mem.as_ref().map(|t| (t.name.as_str(), t.max_bytes, r.start))));
    let total = count(mem.len());
    let list = mem.iter().map(|b| BusyMemory { name: g.value(b.name), minutes_on_top: b.minutes, highest_bytes: b.highest, highest_at_utc: Text::utc(b.at) }).collect();
    let list = fit(list, ask.limit, LIST_BYTES / 2);
    let shown = count(list.len());
    let by_memory = ByMemory { total, shown, cut: shown < total, note: note(shown, total), processes: if readable { Figure::known(list) } else { Figure::not_readable() } };

    Busiest {
        privacy: g.privacy,
        read_at_utc: Text::utc(now),
        around_utc: Text::utc(ask.at),
        from_utc: Text::utc(ask.range.from),
        to_utc: Text::utc(ask.range.to),
        source,
        limits: Text::fixed(LIMITS),
        by_cpu,
        by_memory,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::DiskRow;

    const T0: i64 = 1_766_620_800; // 2025-12-25 00:00:00 UTC, a made-up time

    #[test]
    fn whether_the_history_is_recorded() {
        let on = Config { enabled: true, keep_days: 30 };
        let off = Config { enabled: false, keep_days: 7 };
        assert_eq!(recording(Some(false), Ok(Some(on))), (Recording::On, Some(30)));
        assert_eq!(recording(Some(false), Ok(Some(off))), (Recording::Off, Some(7)));
        // The marker wins over the settings (rule 89).
        assert_eq!(recording(Some(true), Ok(Some(on))), (Recording::Off, Some(30)));
        assert_eq!(recording(Some(true), Err(ErrorKind::PermissionDenied)), (Recording::Off, None));
        // No settings file: the defaults.
        assert_eq!(recording(Some(false), Err(ErrorKind::NotFound)), (Recording::On, Some(14)));
        // What could not be read is not "on".
        assert_eq!(recording(Some(false), Err(ErrorKind::PermissionDenied)), (Recording::Unknown, None));
        assert_eq!(recording(Some(false), Ok(None)), (Recording::Unknown, None));
        assert_eq!(recording(None, Ok(Some(on))), (Recording::Unknown, Some(30)));
    }

    fn row(minute: i64, samples: u32, cpu: Option<f32>, top: &str) -> Row {
        let disk = |id: &str, v| DiskRow { id: id.into(), title: format!("Disk {id}"), read_avg_bps: Some(v), active_max_pct: Some(v as f32), ..Default::default() };
        Row {
            start: T0 + minute * 60,
            span_secs: 60,
            samples,
            cpu_avg_pct: cpu,
            cpu_max_pct: cpu.map(|c| c * 2.0),
            mem_used_avg: Some(1000 * samples as u64),
            top_cpu: cpu.map(|c| TopCpu { name: top.into(), avg_pct: c }),
            disks: if minute == 1 { vec![disk("0", 10.0), disk("1", 5.0)] } else { vec![disk("0", 40.0)] },
            ..Default::default()
        }
    }

    #[test]
    fn a_step_averages_by_samples_and_keeps_the_peaks() {
        let rows = vec![row(0, 30, Some(10.0), "a"), row(1, 60, Some(40.0), "b"), row(2, 60, None, ""), row(6, 60, Some(7.0), "c")];
        let s = condense(rows.clone(), T0, 5);
        assert_eq!(s.iter().map(|s| (s.row.start - T0, s.minutes)).collect::<Vec<_>>(), [(0, 3), (300, 1)], "a step without rows is not there");
        let r = &s[0].row;
        assert_eq!((r.cpu_avg_pct, r.cpu_max_pct), (Some(30.0), Some(80.0)), "the minute without a reading does not count as 0");
        assert_eq!(r.mem_used_avg, Some((30 * 30_000 + 2 * 60 * 60_000) / 150));
        assert_eq!(r.top_cpu.as_ref().unwrap().name, "b");
        assert_eq!(r.temp_max_c, None);
        assert_eq!(r.disks.len(), 2);
        assert_eq!((r.disks[0].read_avg_bps, r.disks[0].active_max_pct), (Some((40.0 * 30.0 + 10.0 * 60.0 + 40.0 * 60.0) / 150.0), Some(40.0)));
        assert_eq!(r.disks[1].read_avg_bps, Some(5.0));
        // One minute per row: as recorded.
        let one = condense(rows.clone(), T0, 1);
        assert_eq!(one.into_iter().map(|s| s.row).collect::<Vec<_>>(), rows);
    }

    #[test]
    fn the_busiest_first_and_of_equals_the_earliest() {
        let b = busy([("a", 5, 1), ("b", 9, 2), ("a", 9, 3), ("c", 9, 4), ("b", 1, 5)].into_iter());
        assert_eq!(b.iter().map(|b| (b.name, b.minutes, b.highest, b.at)).collect::<Vec<_>>(), [("b", 2, 9, 2), ("a", 2, 9, 3), ("c", 1, 9, 4)]);
    }
}
