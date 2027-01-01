//! History over days (#338): one compact row per minute on disk, so "since yesterday" can be
//! answered.
//!
//! The sampler's samples are summed up per minute ([`Aggregator`], on the sampler thread, no
//! disk access) and the finished rows go over a channel to a writer thread ([`store`]), which
//! appends them to a day file in `history` under [`crate::platform::data_dir`]. The format is a
//! plain line format, described in [`format`]. [`read_range`] reads the rows of a time range,
//! also while TMOP writes. Nothing leaves the PC.
//!
//! The rules (rules 87-90 of the numbered list in TESTING.md):
//!
//! * **Rule 87, a row says only what was read.** A figure no sample of the minute had is no reading
//!   in the row (an empty field), never 0; an average is over the samples that had it. A process
//!   is named by its name alone, never its command line, and only with a figure. The writer adds
//!   no row for a minute that is not later than the last one in that day's file, so after the
//!   clock was set back the rows are left out until it has passed that point again (up to N days
//!   of rows after N days back); the range read gives at most one row per minute (the later one in the files wins).
//! * **Rule 88, damage stays local.** A line cut short, changed on disk, not UTF-8, too long, of
//!   another version or with a figure that is not a finite number is skipped, and so is a file
//!   that does not read: never a panic, never an error for the whole history.
//! * **Rule 89, the history stays small, and the newest is kept.** A day file older than the days
//!   to keep is deleted, also while the history is switched off; whatever its age, the files never
//!   take more than [`MAX_TOTAL`] together: before a row is added, the oldest files go until it
//!   fits (never the file it goes to). A file that cannot be deleted is passed over and the next
//!   oldest goes; the row is left out only when no room could be made. A day file never takes
//!   more than [`MAX_FILE`] (no row is added past it). Files are deleted by age only on a clock
//!   that has been steady for [`STEADY_SECS`] ([`ClockGuard`]): not in the first ten minutes after
//!   a start, nor in the ten minutes after the date moved by more than a day. That covers a short
//!   jump, not a clock that stays wrong: ten minutes on a date far ahead do delete the older
//!   files. A TMOP that never runs ten minutes in a row deletes none by age, and a file dated in
//!   the future is not old until its date has passed; the size limit and "Delete history" reach
//!   both. Switched off, TMOP adds no rows: in the settings, or by the marker file an off switch
//!   leaves. The marker holds against an older TMOP's settings and for every running TMOP: the
//!   writer looks for it before each row, stops and gives the lock up. Switching on in one TMOP
//!   does not switch on another that is running.
//! * **Rule 90, one writer.** Only the TMOP that holds the exclusive lock on `history/writer.lock`
//!   writes rows or deletes files by age or size; another TMOP (a second start, a test
//!   instance) writes nothing and tries again later, so it takes over when the first one
//!   closes. A writer checks before each write that the lock file in the folder is still the one
//!   it holds (its id file names it); when the folder was deleted or moved it gives the lock up
//!   and takes it again in the folder as it is now, so there are never two writers. Any TMOP
//!   may read, and "Delete history" removes the day files from any TMOP: a writer opens a file
//!   only for one append, so a deleted file is just started again.

pub mod days;
pub mod format;
pub mod store;

#[cfg(test)]
mod props;

use crate::metrics::Snapshot;
use crate::process::ProcessRow;
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;

pub use store::{read_range, read_range_in, read_report_in, read_report_with, Handle, RangeReport, Status};

/// The length of one row's interval.
pub const ROW_SECS: i64 = 60;
/// The most the history's files may take together (rule 89).
pub const MAX_TOTAL: u64 = 64 * 1024 * 1024;
/// The most one day file may take (rule 89): room for a whole day of lines twenty times the
/// typical one.
pub const MAX_FILE: u64 = 8 * 1024 * 1024;
/// Days kept when the settings say nothing.
pub const DEFAULT_KEEP_DAYS: u32 = 14;
/// The range [`Config::keep_days`] is held to.
/// 90 days of a typical day (about 300 kB) fit [`MAX_TOTAL`] well; on a PC with many disks the
/// size limit can decide earlier, and Settings says so.
pub const KEEP_DAYS_RANGE: std::ops::RangeInclusive<u32> = 1..=90;
/// How long the clock must be steady before files are deleted by age (rule 89).
pub const STEADY_SECS: f64 = 600.0;

/// `history` in [`crate::platform::data_dir`] (Windows: `%LOCALAPPDATA%\TMOP\history`).
pub fn default_dir() -> PathBuf {
    crate::platform::data_dir().join("history")
}

/// One minute of readings. Every figure is `None` where no sample of the interval had it (rule
/// 87). Serializes to JSON with `null` for no reading.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Row {
    /// Start of the interval, seconds since 1970 (UTC); a multiple of [`ROW_SECS`] when TMOP wrote it.
    pub start: i64,
    /// Length of the interval in seconds.
    pub span_secs: u32,
    /// Samples the row was made from.
    pub samples: u32,
    /// CPU busy share (%), the average and the peak of the samples.
    pub cpu_avg_pct: Option<f32>,
    pub cpu_max_pct: Option<f32>,
    /// Memory in use (bytes), average and peak, and the memory size.
    pub mem_used_avg: Option<u64>,
    pub mem_used_max: Option<u64>,
    pub mem_total: Option<u64>,
    /// The hottest reading of the CPU, a GPU core and the board (°C), its peak.
    pub temp_max_c: Option<f32>,
    /// The CPU's and the hottest GPU core's temperature (°C), peaks.
    pub cpu_temp_max_c: Option<f32>,
    pub gpu_temp_max_c: Option<f32>,
    /// The process with the highest average CPU share over the interval.
    pub top_cpu: Option<TopCpu>,
    /// The process with the highest private working set in the interval.
    pub top_mem: Option<TopMem>,
    /// The physical disks, in the order the system lists them.
    pub disks: Vec<DiskRow>,
    /// GPU utilisation (%), the busiest GPU's as on the pages, average and peak. This and what
    /// follows is in the files since 0.33.
    pub gpu_avg_pct: Option<f32>,
    pub gpu_max_pct: Option<f32>,
    /// In how many of the samples the system reported the CPU as held back
    /// ([`crate::metrics::cpu_limit`], rule 268); `None` when no sample told. It does not say why.
    pub cpu_held_samples: Option<u32>,
    /// The game that ran in the interval.
    pub game: Option<GameRow>,
}

/// A game in a row.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GameRow {
    /// The file name of its program.
    pub exe: String,
    /// Its name as the program file gives it, never a window title; empty when it gives none.
    pub title: String,
}

/// The busiest process by CPU in a row: its name only.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TopCpu {
    pub name: String,
    /// Its CPU share (%) averaged over the row's samples (a sample without it counts as idle).
    pub avg_pct: f32,
}

/// The largest process by memory in a row: its name only.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TopMem {
    pub name: String,
    /// Its highest private working set in the interval (bytes).
    pub max_bytes: u64,
}

/// One physical disk in a row.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DiskRow {
    /// The system's id for it (Windows: the disk number; Linux: the device name; macOS: the BSD
    /// name). Not stable over time: after a restart or when drives are plugged in or removed,
    /// the same id can name another drive. Compare with [`DiskRow::title`] and across a short
    /// span only.
    pub id: String,
    /// As the pages name it ("Disk 0 (C:)").
    pub title: String,
    /// Active time (%), average and peak.
    pub active_avg_pct: Option<f32>,
    pub active_max_pct: Option<f32>,
    /// Read and write rates (bytes/s), averages.
    pub read_avg_bps: Option<f64>,
    pub write_avg_bps: Option<f64>,
    /// The drive's own temperature (°C), peak.
    pub temp_max_c: Option<f32>,
}

/// What the settings say about the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub enabled: bool,
    pub keep_days: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self { enabled: true, keep_days: DEFAULT_KEEP_DAYS }
    }
}

impl Config {
    /// From the settings, the days held to [`KEEP_DAYS_RANGE`].
    pub fn from_settings(s: &crate::settings::History) -> Self {
        Self { enabled: s.enabled, keep_days: s.keep_days.clamp(*KEEP_DAYS_RANGE.start(), *KEEP_DAYS_RANGE.end()) }
    }
}

// ----- days ---------------------------------------------------------------------------------

/// A day as days since 1970-01-01 (UTC).
pub type Day = i64;

/// The UTC day of `unix` seconds.
pub fn day_of(unix: i64) -> Day {
    unix.div_euclid(86_400)
}

/// The civil date of a day (proleptic Gregorian, any day an `i64` holds without overflow in
/// the years TMOP sees). Howard Hinnant's `civil_from_days`.
pub fn civil(day: Day) -> (i64, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// The day of a civil date; `None` for a month or day out of range.
pub fn day_from_civil(y: i64, m: u32, d: u32) -> Option<Day> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let day = era * 146_097 + doe - 719_468;
    // 31 February and the like: the date must come back as given.
    (civil(day) == (if m <= 2 { y + 1 } else { y }, m, d)).then_some(day)
}

/// The day file's name: `YYYY-MM-DD.tmh`.
pub fn file_name(day: Day) -> String {
    let (y, m, d) = civil(day);
    format!("{y:04}-{m:02}-{d:02}.tmh")
}

/// The day of a day file's name; `None` for any other file (left alone by TMOP).
pub fn parse_file_name(name: &str) -> Option<Day> {
    let stem = name.strip_suffix(".tmh")?;
    let b = stem.as_bytes();
    if !stem.is_ascii() || b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !stem.chars().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return None;
    }
    day_from_civil(stem[..4].parse().ok()?, stem[5..7].parse().ok()?, stem[8..].parse().ok()?)
}

// ----- retention and the size limit (rule 89) -----------------------------------------------

/// A day file as listed: its day and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayFile {
    pub day: Day,
    pub size: u64,
}

/// Why a day file is deleted (rule 89).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Older than the days to keep.
    Age,
    /// The size limit.
    Size,
}

/// The day files to delete (rule 89), given today and the settings:
///
/// * with `keep_days` (`None` while the clock is not steady, see [`ClockGuard`]): a file more
///   than `keep_days` days before today (14: today and the 14 days before are kept, at least 14
///   whole days);
/// * then, while the rest take more than `max_total`, the oldest of the rest, but never
///   one of `spared` (the file the next row goes to, files that could not be deleted). A file dated after today (the clock was set
///   back) is not old, but it is not spared by the size limit.
///
/// Pure: the caller lists the folder and deletes. To make room for a line of `n` bytes, pass
/// `max_total - n`.
pub fn plan_prune(files: &[DayFile], today: Day, keep_days: Option<u32>, max_total: u64, spared: &[Day]) -> Vec<(Day, Why)> {
    let mut sorted = files.to_vec();
    sorted.sort_by_key(|f| f.day);
    let old = |f: &DayFile| keep_days.is_some_and(|k| today.saturating_sub(f.day) > i64::from(k)) && !spared.contains(&f.day);
    let (gone, mut kept): (Vec<DayFile>, Vec<DayFile>) = sorted.into_iter().partition(old);
    let mut out: Vec<(Day, Why)> = gone.iter().map(|f| (f.day, Why::Age)).collect();
    // Summed again each time: a saturated sum minus one size would be too small.
    let total = |k: &[DayFile]| k.iter().fold(0u64, |t, f| t.saturating_add(f.size));
    while total(&kept) > max_total {
        let Some(i) = kept.iter().position(|f| !spared.contains(&f.day)) else { break };
        out.push((kept.remove(i).day, Why::Size));
    }
    out
}

/// Whether files may be deleted by age now (rule 89): the clock has been steady for
/// [`STEADY_SECS`]. Pure: each look passes the time since TMOP started (a clock that only runs
/// forward) and today's date on the wall clock.
#[derive(Clone, Copy, Debug)]
pub struct ClockGuard {
    last_day: Option<Day>,
    /// Since when (seconds after the start) the date has moved by at most a day per look.
    steady_since: f64,
    /// How long that must be: [`STEADY_SECS`] (less in tests of the writer thread).
    steady: f64,
}

impl Default for ClockGuard {
    fn default() -> Self {
        Self::new(STEADY_SECS)
    }
}

impl ClockGuard {
    pub fn new(steady: f64) -> Self {
        Self { last_day: None, steady_since: 0.0, steady }
    }

    /// Notes a look at `secs` after the start, with `today` on the wall clock; true when files
    /// may be deleted by age. Not in the first [`STEADY_SECS`], and not for [`STEADY_SECS`] after
    /// a look at which the date moved by more than one day (either way) since the look before.
    pub fn look(&mut self, secs: f64, today: Day) -> bool {
        if self.last_day.is_some_and(|d| today.saturating_sub(d).unsigned_abs() > 1) {
            self.steady_since = secs;
        }
        self.last_day = Some(today);
        secs - self.steady_since >= self.steady
    }
}

/// Whether the history runs (rule 89): the setting is on and no off marker was left.
pub fn effective_enabled(setting: bool, off_marker: bool) -> bool {
    setting && !off_marker
}

/// Whether a line of `line_len` bytes may be appended to a day file of `file_size` while the
/// history takes `total` (that file included) (rule 89): neither the file nor the whole may go
/// past its limit.
pub fn may_append(file_size: u64, total: u64, line_len: u64, max_file: u64, max_total: u64) -> bool {
    file_size.saturating_add(line_len) <= max_file && total.saturating_add(line_len) <= max_total
}

// ----- the range read -----------------------------------------------------------------------

/// The days whose files can hold rows starting in `from..to` (empty for an empty range).
pub fn days_for_range(from: i64, to: i64) -> std::ops::RangeInclusive<Day> {
    if to <= from {
        #[allow(clippy::reversed_empty_ranges)]
        return 1..=0;
    }
    day_of(from)..=day_of(to - 1)
}

/// The rows starting in `from..to`, oldest first, one per start: of rows with the same start
/// the later one in `rows` (file order) wins (rule 87). Pure.
pub fn select(rows: Vec<Row>, from: i64, to: i64) -> Vec<Row> {
    let mut out: Vec<Row> = rows.into_iter().filter(|r| r.start >= from && r.start < to).collect();
    out.sort_by_key(|r| r.start);
    // Stable sort: equal starts are in file order; keep the last of each run.
    let mut keep: Vec<Row> = Vec::with_capacity(out.len());
    for r in out {
        match keep.last_mut() {
            Some(last) if last.start == r.start => *last = r,
            _ => keep.push(r),
        }
    }
    keep
}

// ----- what goes into a row (rule 87) -------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
struct Acc {
    sum: f64,
    n: u32,
    max: Option<f64>,
}

impl Acc {
    fn add(&mut self, v: Option<f64>) {
        if let Some(v) = v.filter(|v| v.is_finite()) {
            self.sum += v;
            self.n += 1;
            self.max = Some(self.max.map_or(v, |m| m.max(v)));
        }
    }

    fn avg(&self) -> Option<f64> {
        (self.n > 0).then(|| self.sum / f64::from(self.n))
    }
}

#[derive(Clone, Debug, Default)]
struct DiskAcc {
    id: String,
    title: String,
    active: Acc,
    read: Acc,
    write: Acc,
    temp: Acc,
}

#[derive(Clone, Debug)]
struct ProcAcc {
    name: String,
    cpu_sum: f64,
    mem_max: Option<u64>,
}

/// One interval being summed up.
#[derive(Clone, Debug, Default)]
struct Bucket {
    start: i64,
    samples: u32,
    cpu: Acc,
    mem: Acc,
    mem_total: Option<u64>,
    temp: Acc,
    cpu_temp: Acc,
    gpu_temp: Acc,
    gpu: Acc,
    /// Samples that told whether the CPU is held back, and those that said it is.
    held_told: u32,
    held: u32,
    disks: Vec<DiskAcc>,
    procs: HashMap<u32, ProcAcc>,
}

/// Sums samples up into one [`Row`] per [`ROW_SECS`] of wall-clock time (rule 87). Pure: the
/// time of each sample is passed in.
#[derive(Debug, Default)]
pub struct Aggregator {
    bucket: Option<Bucket>,
    /// Whether the interval was one of play (rule 305).
    watch: crate::games::watch::Watch,
}

impl Aggregator {
    /// Adds a sample taken at `unix` seconds. Returns the row of the interval before when this
    /// sample starts a new one: the next minute, or a clock that went back (the interval so far
    /// is finished, not mixed with the other times). The placeholder before the first sample
    /// (`seq` 0) adds nothing.
    pub fn push(&mut self, unix: i64, snap: &Snapshot, procs: &[ProcessRow]) -> Option<Row> {
        self.push_with(unix, snap, procs, None)
    }

    /// [`Aggregator::push`] with the process whose window fills the screen in front, if any
    /// ([`crate::platform::fullscreen_app`]).
    pub fn push_with(&mut self, unix: i64, snap: &Snapshot, procs: &[ProcessRow], front: Option<u32>) -> Option<Row> {
        if snap.seq == 0 {
            return None;
        }
        let start = unix.div_euclid(ROW_SECS) * ROW_SECS;
        let done = if self.bucket.as_ref().is_some_and(|b| b.start != start) { self.take() } else { None };
        let b = self.bucket.get_or_insert_with(|| Bucket { start, ..Default::default() });
        b.add(snap, procs);
        self.watch.add(front, procs);
        done
    }

    /// Finishes the interval being summed up, if any.
    pub fn take(&mut self) -> Option<Row> {
        let game = self.watch.take();
        self.bucket.take().map(|b| Row { game, ..b.row() })
    }

    /// Drops the interval being summed up (the history was switched off).
    pub fn clear(&mut self) {
        self.bucket = None;
        self.watch.clear();
    }

    /// Forgets what was played (the reports about games were switched off).
    pub fn forget_games(&mut self) {
        self.watch.clear();
    }
}

impl Bucket {
    fn add(&mut self, s: &Snapshot, procs: &[ProcessRow]) {
        self.samples += 1;
        self.cpu.add(s.cpu.total().value().map(f64::from));
        let mem = s.memory.in_use().value();
        self.mem.add(mem.map(|v| v as f64));
        if mem.is_some() && s.memory.total > 0 {
            self.mem_total = Some(s.memory.total);
        }
        // Held GPU readings (rule 44) are not of this sample: left out.
        self.temp.add(s.thermal.hottest_now().map(|h| f64::from(h.c)));
        self.cpu_temp.add(s.thermal.cpu.as_ref().map(|c| f64::from(c.1)));
        let gpu = s.thermal.gpu.iter().filter(|g| g.kind == crate::metrics::GpuTempKind::Gpu && !g.held).map(|g| g.c).fold(None, |m: Option<f32>, c| Some(m.map_or(c, |m| m.max(c))));
        self.gpu_temp.add(gpu.map(f64::from));
        self.gpu.add(s.gpu.utilization().value().filter(|_| !s.gpu.utilization_held()).map(f64::from));
        if let Some(held) = s.cpu.limit.as_ref().and_then(|l| l.held()) {
            self.held_told += 1;
            self.held += u32::from(held);
        }
        for d in &s.disk.drives {
            let i = match self.disks.iter().position(|a| a.id == d.id) {
                Some(i) => i,
                None => {
                    self.disks.push(DiskAcc { id: d.id.clone(), title: d.title.clone(), ..Default::default() });
                    self.disks.len() - 1
                }
            };
            let a = &mut self.disks[i];
            a.active.add(d.active().value().map(f64::from));
            a.read.add(d.read().value());
            a.write.add(d.write().value());
            a.temp.add(d.temperature.as_ref().map(|t| f64::from(t.c)));
        }
        for p in procs.iter().filter(|p| p.pid != 0) {
            let (cpu, mem) = (p.cpu().value().filter(|v| v.is_finite()), p.memory().value());
            if cpu.is_none() && mem.is_none() {
                continue;
            }
            let a = self.procs.entry(p.pid).or_insert_with(|| ProcAcc { name: crate::process::name_or_pid(p.name.clone(), p.pid), cpu_sum: 0.0, mem_max: None });
            a.cpu_sum += f64::from(cpu.unwrap_or(0.0));
            if let Some(m) = mem {
                a.mem_max = Some(a.mem_max.map_or(m, |x| x.max(m)));
            }
        }
    }

    fn row(self) -> Row {
        let f32_of = |v: Option<f64>| v.map(|v| v as f32);
        let samples = self.samples.max(1);
        // The first of equals by pid, so the choice does not depend on the map's order.
        let mut procs: Vec<(&u32, &ProcAcc)> = self.procs.iter().collect();
        procs.sort_by_key(|(pid, _)| **pid);
        let top_cpu = procs
            .iter()
            .filter(|(_, a)| a.cpu_sum > 0.0)
            .fold(None::<&ProcAcc>, |best, (_, a)| match best {
                Some(b) if b.cpu_sum >= a.cpu_sum => Some(b),
                _ => Some(a),
            })
            .map(|a| TopCpu { name: a.name.clone(), avg_pct: (a.cpu_sum / f64::from(samples)) as f32 });
        let top_mem = procs
            .iter()
            .filter_map(|(_, a)| a.mem_max.map(|m| (a, m)))
            .fold(None::<(&ProcAcc, u64)>, |best, (a, m)| match best {
                Some(b) if b.1 >= m => Some(b),
                _ => Some((a, m)),
            })
            .map(|(a, m)| TopMem { name: a.name.clone(), max_bytes: m });
        Row {
            start: self.start,
            span_secs: ROW_SECS as u32,
            samples: self.samples,
            cpu_avg_pct: f32_of(self.cpu.avg()),
            cpu_max_pct: f32_of(self.cpu.max),
            mem_used_avg: self.mem.avg().map(|v| v.round() as u64),
            mem_used_max: self.mem.max.map(|v| v as u64),
            mem_total: self.mem_total,
            temp_max_c: f32_of(self.temp.max),
            cpu_temp_max_c: f32_of(self.cpu_temp.max),
            gpu_temp_max_c: f32_of(self.gpu_temp.max),
            top_cpu,
            top_mem,
            disks: self
                .disks
                .into_iter()
                .map(|d| DiskRow {
                    id: d.id,
                    title: d.title,
                    active_avg_pct: f32_of(d.active.avg()),
                    active_max_pct: f32_of(d.active.max),
                    read_avg_bps: d.read.avg(),
                    write_avg_bps: d.write.avg(),
                    temp_max_c: f32_of(d.temp.max),
                })
                .collect(),
            gpu_avg_pct: f32_of(self.gpu.avg()),
            gpu_max_pct: f32_of(self.gpu.max),
            cpu_held_samples: (self.held_told > 0).then_some(self.held),
            game: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::{DiskDrive, GpuTempKind, GpuThermal};

    const T0: i64 = 1_766_620_800; // 2025-12-25 00:00:00 UTC, a made-up time

    fn snap(seq: u64, cpu: Option<f32>) -> Snapshot {
        let mut s = Snapshot { seq, ..Default::default() };
        s.cpu.total_pct = cpu;
        s.memory.total = 16_000;
        s.memory.available = 6_000;
        s.memory.used_pct = Some(62.5);
        s
    }

    fn proc(pid: u32, name: &str, cpu: Option<f32>, mem: Option<u64>) -> ProcessRow {
        ProcessRow { pid, name: name.into(), cpu_pct: cpu, private_working_set: mem, command_line: Some("secret --token x".into()), ..Default::default() }
    }

    #[test]
    fn days_and_file_names() {
        assert_eq!(day_of(T0), 20_447);
        assert_eq!(day_of(T0 - 1), 20_446);
        assert_eq!(day_of(-1), -1, "before 1970 rounds down");
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(day_of(T0)), (2025, 12, 25));
        assert_eq!(file_name(day_of(T0)), "2025-12-25.tmh");
        assert_eq!(civil(day_from_civil(2024, 2, 29).unwrap()), (2024, 2, 29));
        for d in [0, 59, 10_000, 20_447, 2_000_000] {
            assert_eq!(parse_file_name(&file_name(d)), Some(d), "{d}");
        }
        for bad in ["2025-12-25.csv", "2025-13-01.tmh", "2025-02-30.tmh", "2023-02-29.tmh", "2025-1-01.tmh", "writer.lock", "25-12-2025.tmh", "2025-12-2x.tmh", "+025-12-25.tmh", "２０２５-12-25.tmh", ".tmh"] {
            assert_eq!(parse_file_name(bad), None, "{bad}");
        }
    }

    /// Rule 87: an average is over the samples that had the figure; a figure none had is no
    /// reading, never 0; a measured 0 stays 0.
    #[test]
    fn a_row_holds_only_what_was_read() {
        let mut agg = Aggregator::default();
        assert_eq!(agg.push(T0, &snap(0, Some(99.0)), &[]), None, "the placeholder adds nothing");
        assert_eq!(agg.push(T0 + 1, &snap(1, Some(10.0)), &[]), None);
        assert_eq!(agg.push(T0 + 2, &snap(2, None), &[]), None);
        assert_eq!(agg.push(T0 + 59, &snap(3, Some(30.0)), &[]), None);
        let row = agg.push(T0 + 60, &snap(4, Some(0.0)), &[]).expect("the next minute finishes the row");
        assert_eq!((row.start, row.span_secs, row.samples), (T0, 60, 3));
        assert_eq!((row.cpu_avg_pct, row.cpu_max_pct), (Some(20.0), Some(30.0)));
        assert_eq!((row.mem_used_avg, row.mem_used_max, row.mem_total), (Some(10_000), Some(10_000), Some(16_000)));
        assert_eq!((row.temp_max_c, row.cpu_temp_max_c, row.gpu_temp_max_c), (None, None, None), "no sensor, no temperature");
        assert_eq!((row.top_cpu, row.top_mem), (None, None));
        let next = agg.take().unwrap();
        assert_eq!((next.start, next.cpu_avg_pct, next.cpu_max_pct), (T0 + 60, Some(0.0), Some(0.0)), "a measured 0 stays 0");
        // No memory reading in any sample: none, not "0 B".
        let mut s = snap(5, None);
        s.memory.used_pct = None;
        agg.push(T0 + 120, &s, &[]);
        let row = agg.take().unwrap();
        assert_eq!((row.cpu_avg_pct, row.mem_used_avg, row.mem_total), (None, None, None));
        assert_eq!(agg.take(), None);
    }

    #[test]
    fn a_clock_set_back_finishes_the_interval() {
        let mut agg = Aggregator::default();
        agg.push(T0 + 3600, &snap(1, Some(5.0)), &[]);
        let row = agg.push(T0, &snap(2, Some(7.0)), &[]).unwrap();
        assert_eq!(row.start, T0 + 3600);
        assert_eq!(agg.take().unwrap().start, T0);
        // Before 1970: the minute still starts on a multiple of 60.
        agg.push(-1, &snap(3, Some(1.0)), &[]);
        assert_eq!(agg.take().unwrap().start, -60);
    }

    #[test]
    fn temperatures_and_disks() {
        let mut agg = Aggregator::default();
        let mut s = snap(1, Some(1.0));
        s.thermal.cpu = Some(("Package".into(), 55.0));
        s.thermal.gpu = vec![
            GpuThermal { label: "g".into(), kind: GpuTempKind::Gpu, c: 50.0, source: "x", held: false },
            GpuThermal { label: "g".into(), kind: GpuTempKind::Gpu, c: 90.0, source: "x", held: true },
            GpuThermal { label: "g".into(), kind: GpuTempKind::HotSpot, c: 80.0, source: "x", held: false },
        ];
        let drive = |id: &str, act: Option<f32>, read: Option<f64>| DiskDrive { id: id.into(), title: format!("Disk {id}"), active_pct: act, read_bps: read, write_bps: Some(0.0), ..Default::default() };
        s.disk.drives = vec![drive("0", Some(10.0), Some(100.0)), drive("1", None, None)];
        agg.push(T0, &s, &[]);
        s.seq = 2;
        s.thermal.cpu = Some(("Package".into(), 60.0));
        s.disk.drives = vec![drive("0", Some(30.0), None), drive("2", Some(1.0), Some(5.0))];
        agg.push(T0 + 1, &s, &[]);
        let row = agg.take().unwrap();
        assert_eq!(row.cpu_temp_max_c, Some(60.0));
        assert_eq!(row.gpu_temp_max_c, Some(50.0), "a held reading and the hot spot are left out");
        assert_eq!(row.temp_max_c, Some(60.0));
        let ids: Vec<&str> = row.disks.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["0", "1", "2"], "every disk seen in the minute, in first-seen order");
        assert_eq!((row.disks[0].active_avg_pct, row.disks[0].active_max_pct, row.disks[0].read_avg_bps), (Some(20.0), Some(30.0), Some(100.0)));
        assert_eq!((row.disks[1].active_avg_pct, row.disks[1].read_avg_bps, row.disks[1].write_avg_bps), (None, None, Some(0.0)));
        assert_eq!(row.disks[0].temp_max_c, None);
    }

    /// Rule 305 in the rows: each minute has its own game.
    #[test]
    fn a_minute_of_play_is_in_its_row() {
        let mut agg = Aggregator::default();
        let game = [ProcessRow { gpu_pct: Some(80.0), description: Some("Star".into()), ..proc(7, "star.exe", Some(5.0), None) }];
        for (t, front) in [(0, Some(7)), (1, Some(7)), (60, None)] {
            if let Some(r) = agg.push_with(T0 + t, &snap(1, None), &game, front) {
                assert_eq!(r.game, Some(GameRow { exe: "star.exe".into(), title: "Star".into() }));
            }
        }
        agg.forget_games();
        assert_eq!(agg.push_with(T0 + 120, &snap(1, None), &game, None).unwrap().game, None);
        assert_eq!(agg.push(T0 + 180, &snap(1, None), &game).unwrap().game, None);
    }

    /// Rule 87 for the GPU and the CPU held back: only samples that told count, and "never held" is a
    /// 0 only when one did.
    #[test]
    fn the_gpu_and_the_cpu_held_back() {
        use crate::metrics::cpu_limit::CpuLimit;
        let mut agg = Aggregator::default();
        let mut add = |t: i64, gpu: Option<f32>, limit: Option<f64>| {
            let mut s = snap(1, None);
            s.gpu.utilization_pct = gpu;
            s.cpu.limit = CpuLimit::performance(limit, None);
            agg.push(T0 + t, &s, &[])
        };
        add(0, Some(20.0), Some(100.0));
        add(1, None, None);
        add(2, Some(60.0), Some(70.0));
        let row = add(60, None, None).unwrap();
        assert_eq!((row.gpu_avg_pct, row.gpu_max_pct, row.cpu_held_samples, row.samples), (Some(40.0), Some(60.0), Some(1), 3));
        let row = add(120, Some(0.0), Some(100.0)).unwrap();
        assert_eq!((row.gpu_avg_pct, row.gpu_max_pct, row.cpu_held_samples), (None, None, None));
        let row = agg.take().unwrap();
        assert_eq!((row.gpu_avg_pct, row.cpu_held_samples, row.game), (Some(0.0), Some(0), None));
        // The last reading of an idle GPU, repeated, is not one of this sample (rule 44).
        let mut s = snap(1, None);
        s.gpu.utilization_pct = Some(7.0);
        s.gpu.adapters = vec![crate::metrics::GpuAdapter { utilization_pct: Some(7.0), read: crate::metrics::GpuRead::Held, ..Default::default() }];
        agg.push(T0 + 180, &s, &[]);
        assert_eq!(agg.take().unwrap().gpu_avg_pct, None);
    }

    /// Rule 87 for processes: the name only, a process without a figure is never named, the
    /// average CPU counts samples without the process as idle.
    #[test]
    fn the_busiest_processes_by_name_only() {
        let mut agg = Aggregator::default();
        let s = snap(1, Some(50.0));
        agg.push(T0, &s, &[proc(0, "Idle", Some(90.0), None), proc(10, "a.exe", Some(40.0), Some(100)), proc(11, "b.exe", Some(30.0), Some(900)), proc(12, "hidden.exe", None, None)]);
        agg.push(T0 + 1, &s, &[proc(11, "b.exe", Some(30.0), Some(800)), proc(13, "", Some(1.0), Some(5))]);
        let row = agg.take().unwrap();
        assert_eq!(row.top_cpu, Some(TopCpu { name: "b.exe".into(), avg_pct: 30.0 }), "a.exe averages 20 over the two samples");
        assert_eq!(row.top_mem, Some(TopMem { name: "b.exe".into(), max_bytes: 900 }));
        let json = serde_json::to_string(&row).unwrap();
        assert!(!json.contains("secret") && !json.contains("hidden") && !json.contains("Idle"), "{json}");
        // Nobody with a figure: no name.
        agg.push(T0, &s, &[proc(12, "hidden.exe", None, None), proc(14, "zero.exe", Some(0.0), None)]);
        let row = agg.take().unwrap();
        assert_eq!((row.top_cpu, row.top_mem), (None, None));
        // Equal figures: the lower pid, whatever the map's order.
        agg.push(T0, &s, &[proc(21, "y.exe", Some(5.0), Some(7)), proc(20, "x.exe", Some(5.0), Some(7))]);
        let row = agg.take().unwrap();
        assert_eq!((row.top_cpu.unwrap().name, row.top_mem.unwrap().name), ("x.exe".to_string(), "x.exe".to_string()));
        // An empty name reads "Process N".
        agg.push(T0, &s, &[proc(13, " ", Some(1.0), None)]);
        assert_eq!(agg.take().unwrap().top_cpu.unwrap().name, "Process 13");
    }

    #[test]
    fn a_row_serializes_with_null_for_no_reading() {
        let row = Row { start: T0, span_secs: 60, samples: 1, cpu_avg_pct: Some(1.5), ..Default::default() };
        let v: serde_json::Value = serde_json::to_value(&row).unwrap();
        assert_eq!(v["cpuAvgPct"], serde_json::Value::Null, "snake_case field names, no rename");
        assert_eq!(v["cpu_avg_pct"], serde_json::json!(1.5));
        assert_eq!(v["cpu_max_pct"], serde_json::Value::Null);
        assert_eq!(v["disks"], serde_json::json!([]));
    }

    /// Rule 89: age first, then size, oldest first; files of other names are never listed here.
    #[test]
    fn retention_and_the_size_limit() {
        use Why::{Age, Size};
        let today = 20_447;
        let f = |age: i64, size: u64| DayFile { day: today - age, size };
        let files = [f(0, 10), f(1, 10), f(14, 10), f(15, 10), f(400, 10), f(-1, 10)];
        let k = Some(14);
        assert_eq!(plan_prune(&files, today, k, 1_000, &[]), vec![(today - 400, Age), (today - 15, Age)], "older than 14 days");
        assert_eq!(plan_prune(&files, today, Some(1), 1_000, &[]), vec![(today - 400, Age), (today - 15, Age), (today - 14, Age)]);
        // Size: the oldest of what is left go until the rest fits.
        assert_eq!(plan_prune(&files, today, k, 25, &[]), vec![(today - 400, Age), (today - 15, Age), (today - 14, Size), (today - 1, Size)]);
        // A file from the future is not old, but goes last when space is short.
        assert_eq!(plan_prune(&[f(-3, 50), f(0, 50)], today, k, 60, &[]), vec![(today, Size)]);
        assert_eq!(plan_prune(&[f(-3, 50), f(0, 50)], today, k, 10, &[]), vec![(today, Size), (today + 3, Size)]);
        assert!(plan_prune(&[], today, k, 0, &[]).is_empty());
        // Hostile sizes and days do not overflow.
        assert_eq!(plan_prune(&[f(0, u64::MAX), f(1, u64::MAX)], today, k, MAX_TOTAL, &[]), vec![(today - 1, Size), (today, Size)]);
        assert_eq!(plan_prune(&[DayFile { day: i64::MIN, size: 1 }, DayFile { day: i64::MAX, size: 1 }], today, k, MAX_TOTAL, &[]), vec![(i64::MIN, Age)]);
        assert!(plan_prune(&files, i64::MIN, k, 1_000, &[]).is_empty());
    }

    /// Rule 89: the file the next row goes to is never deleted, by age or size; the others go
    /// oldest first until the row fits.
    #[test]
    fn the_file_being_written_is_never_pruned() {
        let today = 20_447;
        let f = |age: i64, size: u64| DayFile { day: today - age, size };
        let files = [f(0, 40), f(1, 40), f(2, 40)];
        assert_eq!(plan_prune(&files, today, Some(14), 50, &[today]), vec![(today - 2, Why::Size), (today - 1, Why::Size)]);
        assert_eq!(plan_prune(&files, today, Some(14), 0, &[today]).len(), 2, "today stays even when it alone is too big");
        // A row for an old day (the clock went back) is not deleted by age under it.
        assert!(plan_prune(&[f(30, 1)], today, Some(14), 100, &[today - 30]).is_empty());
    }

    /// Without a steady clock nothing goes by age; the size limit still applies.
    #[test]
    fn no_age_pruning_without_a_steady_clock() {
        let today = 20_447;
        let files = [DayFile { day: today - 4000, size: 10 }, DayFile { day: today, size: 10 }];
        assert!(plan_prune(&files, today, None, 1_000, &[]).is_empty());
        assert_eq!(plan_prune(&files, today, None, 15, &[]), vec![(today - 4000, Why::Size)]);
    }

    /// Rule 89, the clock guard: not in the first ten minutes, not for ten minutes after the
    /// date jumped by more than a day (either way), then again; a normal midnight changes nothing.
    #[test]
    fn a_clock_that_jumps_waits_ten_steady_minutes() {
        let mut g = ClockGuard::default();
        let day = 20_447;
        assert!(!g.look(0.0, day), "at the start");
        assert!(!g.look(599.0, day));
        assert!(g.look(600.0, day), "ten minutes after the start");
        assert!(g.look(700.0, day + 1), "midnight: one day on");
        assert!(!g.look(760.0, day + 1 + 365 * 5), "five years on at once");
        assert!(!g.look(1_300.0, day + 1 + 365 * 5));
        assert!(g.look(1_360.0, day + 1 + 365 * 5), "ten steady minutes later");
        assert!(!g.look(1_400.0, day), "back by years: wait again");
        assert!(g.look(2_000.0, day));
        // A PC that was off for weeks: the first look is at the start, so it waits ten minutes too.
        let mut g = ClockGuard::default();
        assert!(!g.look(5.0, day + 40));
        assert!(g.look(605.0, day + 40));
        assert!(!ClockGuard::default().look(0.0, i64::MIN), "no overflow");
        let mut g = ClockGuard::default();
        g.look(0.0, i64::MAX);
        assert!(!g.look(10.0, i64::MIN));
    }

    #[test]
    fn an_off_marker_wins_over_the_setting() {
        assert!(effective_enabled(true, false));
        assert!(!effective_enabled(true, true), "settings on (an older TMOP dropped the key), marker there: off");
        assert!(!effective_enabled(false, false));
        assert!(!effective_enabled(false, true));
    }

    /// 90 days of typical rows fit the size limit (the longest choice in Settings).
    #[test]
    fn the_longest_keep_fits_the_limit_for_typical_rows() {
        let line = format::encode(&format::tests::full()).len() as u64;
        assert!((*KEEP_DAYS_RANGE.end() as u64 + 1) * 1440 * line < MAX_TOTAL);
    }

    #[test]
    fn a_row_is_appended_only_within_both_limits() {
        assert!(may_append(0, 0, 200, MAX_FILE, MAX_TOTAL));
        assert!(may_append(MAX_FILE - 200, MAX_FILE - 200, 200, MAX_FILE, MAX_TOTAL), "up to the limit");
        assert!(!may_append(MAX_FILE - 199, 0, 200, MAX_FILE, MAX_TOTAL), "the file is full");
        assert!(!may_append(0, MAX_TOTAL - 199, 200, MAX_FILE, MAX_TOTAL), "the history is full");
        assert!(!may_append(u64::MAX, u64::MAX, u64::MAX, MAX_FILE, MAX_TOTAL));
    }

    #[test]
    fn the_range_read_selects_and_orders() {
        assert_eq!(days_for_range(T0, T0 + 86_400), day_of(T0)..=day_of(T0), "to is not part of the range");
        assert_eq!(days_for_range(T0 - 1, T0 + 1), day_of(T0) - 1..=day_of(T0));
        assert!(days_for_range(T0, T0).is_empty());
        assert!(days_for_range(T0, T0 - 5).is_empty());
        assert_eq!(days_for_range(i64::MIN, i64::MIN + 1).count(), 1, "no overflow");
        let r = |start: i64, samples: u32| Row { start, span_secs: 60, samples, ..Default::default() };
        let rows = vec![r(T0 + 120, 1), r(T0, 1), r(T0 + 60, 1), r(T0 + 180, 1), r(T0 - 60, 1), r(T0 + 60, 2)];
        let got: Vec<(i64, u32)> = select(rows, T0, T0 + 180).iter().map(|r| (r.start, r.samples)).collect();
        assert_eq!(got, [(T0, 1), (T0 + 60, 2), (T0 + 120, 1)], "one row per minute, the later one wins");
    }

    #[test]
    fn the_days_to_keep_are_held_to_their_range() {
        let s = |keep_days| crate::settings::History { enabled: true, keep_days };
        assert_eq!(Config::from_settings(&s(0)).keep_days, 1);
        assert_eq!(Config::from_settings(&s(14)).keep_days, 14);
        assert_eq!(Config::from_settings(&s(u32::MAX)).keep_days, 90);
        assert_eq!(Config::default(), Config::from_settings(&crate::settings::History::default()));
    }
}
