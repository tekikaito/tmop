//! The candidates of the last scan as a small file in TMOP's data folder (#341), so that
//! `TMOP --mcp` can say what the Candidates view worked out without looking at a disk.
//!
//! Rule 115 (TESTING.md), the file:
//!
//! - It is kept only while the person has switched it on ([`SWITCH`], off by default). What the
//!   settings file says counts, so also for a TMOP that was open before. Off: nothing is written, and
//!   a list that is there is deleted with its temporary files.
//! - It is a plain snapshot: what the Candidates view last worked out for one scan. The app writes it when
//!   the view has worked out the candidates of a finished scan, which it does again for the same scan
//!   after TMOP deleted something, and when a comparison of that scan ended; at no other time
//!   ([`Recorder`]). The reader looks whether each item is still there (rule 116). The last finished
//!   result wins: in one TMOP never one of an earlier scan, between two TMOPs the last write. It is one
//!   JSON document with a format name, a format [`VERSION`] of its own, the time the scan finished, what
//!   the scan covered and how many folders it could not read. A file of a newer version is left alone.
//! - It is written beside its place and then renamed ([`write`]), so a reader finds the old file
//!   or the new one, never half of one.
//! - It is bounded: of each category and level at most the [`ROWS_PER_LEVEL`] largest items, so at
//!   most [`MAX_ROWS`] rows, and at most [`MAX_BYTES`]; when long names would take more, fewer rows
//!   of each. The count and bytes of each category and level are those of all items, and the file
//!   says how many rows of them it has.
//! - [`decode`] is pure and takes any bytes. What is too large, damaged, cut short, of a newer
//!   version, or not what the rules can give ([`Saved::holds`]) is an error with its reason ([`Why`]),
//!   never a list without candidates. *Safe to remove* for anything but a setup file, or for an item
//!   the delete check warns about, is such a thing.

use super::{file_kind, FileKind, Group, GroupKind, GroupState, Level};
use crate::pro::diskspace::ScanProgress;
use serde::{Deserialize, Serialize};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE_NAME: &str = "cleanup-candidates.json";
/// The name of the switch in Settings, History.
pub const SWITCH: &str = "Keep the list of clean-up candidates";
/// What the file says it is.
pub const FORMAT: &str = "tmop-cleanup-candidates";
/// The version of the format. A reader of version 1 refuses every other one.
pub const VERSION: u64 = 1;
/// The most rows of one category and level.
pub const ROWS_PER_LEVEL: usize = 200;
/// The most rows of the file.
pub const MAX_ROWS: usize = ROWS_PER_LEVEL * GroupKind::ALL.len() * Level::ALL.len();
/// The most bytes of the file.
pub const MAX_BYTES: usize = 4 << 20;
/// 9999-12-31T23:59:59Z, the last time a result can write.
const MAX_TIME: i64 = 253_402_300_799;

/// The file's content.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    pub format: String,
    pub version: u64,
    /// When the scan finished, seconds since 1970 UTC.
    pub scan_finished: i64,
    /// The folder that was scanned.
    pub root: String,
    /// It is a whole drive or file system, not a folder of one.
    pub whole_drive: bool,
    /// Folders the scan could not read.
    pub folders_not_read: u64,
    pub categories: Vec<Category>,
    /// The largest first.
    pub rows: Vec<Row>,
}

/// One group of candidates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub category: GroupKind,
    pub state: State,
    /// Why it was not worked out; empty when it was.
    pub why: String,
    /// What was not looked at ([`Group::note`]).
    pub note: String,
    /// Items the delete check blocks, which are never candidates.
    pub protected: u64,
    /// One for each level when it was worked out, none otherwise.
    pub totals: Vec<Total>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    WorkedOut,
    /// The duplicates: the comparison did not end before this was written, or was never started.
    NotCompared,
    /// The duplicates: the comparison was stopped.
    Cancelled,
    /// The duplicates: the comparison failed.
    Failed,
    NotAvailable,
    NotRead,
}

/// All items of one category and level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Total {
    pub level: Level,
    pub count: u64,
    pub bytes: u64,
    /// How many of them, the largest, are in [`Saved::rows`].
    pub rows: u64,
}

/// One candidate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub category: GroupKind,
    pub level: Level,
    /// The delete check warns about it, so it is *Check first* (rule 74).
    pub warned: bool,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// The newest change, seconds since 1970 UTC; `None` when not known.
    pub changed: Option<i64>,
    pub reason: String,
    /// The copy of a duplicate that was to stay.
    pub kept: Option<String>,
}

/// The file or folder name in `path` as this system splits it: a `\` is part of a name on Linux and
/// macOS.
pub fn name_of(path: &str) -> &str {
    Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or_default()
}

impl Row {
    /// Whether the rules of its category can give it.
    fn holds(&self) -> bool {
        let kind = file_kind(name_of(&self.path));
        let of_category = match self.category {
            GroupKind::Leftovers => self.is_dir,
            GroupKind::OldInstallers => !self.is_dir && kind.is_some(),
            GroupKind::LargeUntouched | GroupKind::Duplicates => !self.is_dir,
        };
        of_category
            && self.kept.is_some() == (self.category == GroupKind::Duplicates)
            && self.kept.as_ref() != Some(&self.path)
            && self.changed.is_none_or(|t| (0..=MAX_TIME).contains(&t))
            && (!self.warned || self.level == Level::CheckFirst)
            && (self.level != Level::SafeToRemove || (self.category == GroupKind::OldInstallers && kind == Some(FileKind::Installer)))
    }
}

/// Why the file could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Denied,
    /// The system reported another error.
    System,
    /// Something else than a file has its name.
    NotAFile,
    TooLarge,
    /// Not what TMOP writes: damaged, cut short or changed.
    Damaged,
    /// Written by a newer TMOP.
    Newer,
    /// The settings could not be read, so it is not known whether the list is kept.
    Settings,
}

/// What there is about the last scan.
#[derive(Clone, Debug, PartialEq)]
pub enum LastScan {
    /// The person has not switched the list on.
    Off,
    /// No file: no candidates were worked out yet.
    None,
    NotReadable(Why),
    Scan(Saved),
}

/// The scan the candidates are from.
#[derive(Clone, Debug, PartialEq)]
pub struct Scan {
    /// The scanner's generation of its tree.
    pub gen: u64,
    pub finished: SystemTime,
    pub root: PathBuf,
    pub folders_not_read: u64,
}

impl Scan {
    /// The finished scan `progress` tells of; `None` when it did not finish.
    pub fn of(progress: &ScanProgress, gen: u64, root: &Path) -> Option<Scan> {
        Some(Scan { gen, finished: progress.finished_at?, root: root.to_path_buf(), folders_not_read: progress.denied })
    }
}

/// How the comparison for duplicates ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Compared {
    Done(Group),
    Cancelled,
    Failed(String),
}

fn secs(t: SystemTime) -> Option<i64> {
    t.duration_since(UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok()).filter(|s| *s <= MAX_TIME)
}

impl Saved {
    /// The file for the groups of `scan`; without `compared` the duplicates were not compared.
    pub fn new(scan: &Scan, groups: &[Group], compared: Option<&Compared>) -> Saved {
        let mut out = Saved {
            format: FORMAT.into(),
            version: VERSION,
            scan_finished: secs(scan.finished).unwrap_or(0),
            root: scan.root.to_string_lossy().into_owned(),
            whole_drive: scan.root.parent().is_none(),
            folders_not_read: scan.folders_not_read,
            categories: Vec::new(),
            rows: Vec::new(),
        };
        for kind in GroupKind::ALL {
            let group = match compared {
                Some(Compared::Done(g)) if kind == GroupKind::Duplicates => Some(g),
                _ => groups.iter().find(|g| g.kind == kind),
            };
            let (state, why) = match (group.map(|g| &g.state), compared) {
                (Some(GroupState::Ready), _) => (State::WorkedOut, String::new()),
                (Some(GroupState::NotAvailable(why)), _) => (State::NotAvailable, why.clone()),
                (Some(GroupState::NotRead(why)), _) => (State::NotRead, why.clone()),
                (None, _) if kind != GroupKind::Duplicates => (State::NotRead, String::new()),
                (None, Some(Compared::Cancelled)) => (State::Cancelled, String::new()),
                (None, Some(Compared::Failed(why))) => (State::Failed, why.clone()),
                (None, _) => (State::NotCompared, String::new()),
            };
            let items = group.filter(|_| state == State::WorkedOut).map(|g| g.items.as_slice()).unwrap_or_default();
            let rows: Vec<Row> = items
                .iter()
                .map(|c| Row {
                    category: kind,
                    level: c.level,
                    warned: c.warned,
                    path: c.path.to_string_lossy().into_owned(),
                    is_dir: c.is_dir,
                    size: c.size,
                    changed: c.newest.and_then(secs),
                    reason: c.reason.clone(),
                    kept: c.kept.as_ref().map(|k| k.to_string_lossy().into_owned()),
                })
                // Two names that differ only in what is no Unicode are the same text here, and a reader
                // could not tell them apart: such an item is not in the file.
                .filter(|r| r.kept.as_ref() != Some(&r.path))
                .collect();
            let total = |level: Level| {
                let of = rows.iter().filter(|r| r.level == level);
                let count = of.clone().count() as u64;
                Total { level, count, bytes: of.fold(0, |n, r| n.saturating_add(r.size)), rows: count }
            };
            out.categories.push(Category {
                category: kind,
                state,
                why,
                note: group.map(|g| g.note.clone()).unwrap_or_default(),
                protected: group.map_or(0, |g| g.blocked as u64),
                totals: if state == State::WorkedOut { Level::ALL.map(total).into() } else { Vec::new() },
            });
            out.rows.extend(rows);
        }
        out.rows.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| (a.category as u8, &a.path).cmp(&(b.category as u8, &b.path))));
        out.keep(ROWS_PER_LEVEL);
        out
    }

    /// Itself, when it is what the rules can give: the same check as when the file is read.
    pub fn checked(self) -> Option<Saved> {
        self.holds().then_some(self)
    }

    /// Keeps the first (largest) `most` rows of each category and level.
    fn keep(&mut self, most: usize) {
        let mut kept = [[0usize; Level::ALL.len()]; GroupKind::ALL.len()];
        self.rows.retain(|r| {
            let n = &mut kept[r.category as usize][r.level as usize];
            *n += 1;
            *n <= most
        });
        for c in &mut self.categories {
            for t in &mut c.totals {
                t.rows = t.rows.min(most as u64);
            }
        }
    }

    /// The bytes of the file, with fewer rows when they would be more than `max`. What [`decode`]
    /// would refuse is an error here.
    fn encode(mut self, max: usize) -> io::Result<Vec<u8>> {
        let wrong = |what| io::Error::new(ErrorKind::InvalidData, what);
        if !self.holds() {
            return Err(wrong("the candidates are not what the rules can give"));
        }
        for most in [ROWS_PER_LEVEL, 100, 50, 20, 5, 0] {
            self.keep(most);
            let bytes = serde_json::to_vec(&self)?;
            if bytes.len() <= max {
                return Ok(bytes);
            }
        }
        Err(wrong("the candidates do not fit into their file"))
    }

    /// Whether the content is one the rules can give: every category once, totals for every level of a
    /// category that was worked out, exactly the rows they name, and no row or level that the rules
    /// of its category rule out.
    fn holds(&self) -> bool {
        let states = |c: &Category| match c.state {
            State::NotCompared | State::Cancelled | State::Failed => c.category == GroupKind::Duplicates,
            _ => true,
        };
        let once = |c: &Category| {
            let levels = if c.state == State::WorkedOut { &Level::ALL[..] } else { &[] };
            c.totals.iter().map(|t| t.level).eq(levels.iter().copied())
        };
        let rows_fit = |c: &Category, t: &Total| {
            let rows = self.rows.iter().filter(|r| r.category == c.category && r.level == t.level);
            let n = rows.clone().count() as u64;
            // What is not listed is not larger than what is.
            let most = rows.clone().next_back().map_or(u64::MAX, |r| r.size.saturating_mul(t.count - n.min(t.count)));
            let bytes = rows.fold(0u64, |n, r| n.saturating_add(r.size));
            let level = t.level != Level::SafeToRemove || t.count == 0 || c.category == GroupKind::OldInstallers;
            level && n == t.rows && n <= t.count && n <= ROWS_PER_LEVEL as u64 && if n == t.count { bytes == t.bytes } else { bytes <= t.bytes && t.bytes - bytes <= most }
        };
        let worked_out = |k: GroupKind| self.categories.iter().any(|c| c.category == k && c.state == State::WorkedOut);
        (0..=MAX_TIME).contains(&self.scan_finished)
            && self.rows.len() <= MAX_ROWS
            && self.rows.is_sorted_by(|a, b| a.size >= b.size)
            && self.categories.iter().map(|c| c.category).eq(GroupKind::ALL)
            && self.categories.iter().all(|c| states(c) && once(c) && c.totals.iter().all(|t| rows_fit(c, t)))
            && self.rows.iter().all(|r| worked_out(r.category) && r.holds())
    }
}

/// The part every version has.
#[derive(Deserialize)]
struct Head {
    format: String,
    version: u64,
}

/// The file's content from its bytes, or why there is none. Pure.
pub fn decode(bytes: &[u8]) -> Result<Saved, Why> {
    if bytes.len() > MAX_BYTES {
        return Err(Why::TooLarge);
    }
    let head: Head = serde_json::from_slice(bytes).map_err(|_| Why::Damaged)?;
    match head.version {
        _ if head.format != FORMAT => return Err(Why::Damaged),
        VERSION => {}
        v if v > VERSION => return Err(Why::Newer),
        _ => return Err(Why::Damaged),
    }
    serde_json::from_slice::<Saved>(bytes).ok().filter(Saved::holds).ok_or(Why::Damaged)
}

/// What the read of the file means: only a file that is not there is "no scan". Pure.
pub fn judge(read: Result<Vec<u8>, ErrorKind>) -> LastScan {
    match read {
        Ok(bytes) => decode(&bytes).map_or_else(LastScan::NotReadable, LastScan::Scan),
        Err(ErrorKind::NotFound) => LastScan::None,
        Err(ErrorKind::PermissionDenied) => LastScan::NotReadable(Why::Denied),
        Err(ErrorKind::InvalidInput) => LastScan::NotReadable(Why::NotAFile),
        Err(ErrorKind::FileTooLarge) => LastScan::NotReadable(Why::TooLarge),
        Err(_) => LastScan::NotReadable(Why::System),
    }
}

/// Reads the file at `path`, at most one byte more than it may have. Changes nothing.
pub fn read(path: &Path) -> LastScan {
    judge(crate::platform::read_regular(path, MAX_BYTES).map_err(|e| e.kind()))
}

/// Whether the settings file at `settings` switches the list on; `None` when it cannot be read.
/// Without one the default holds, which is off.
pub fn is_on(settings: &Path) -> Option<bool> {
    match crate::settings::peek(settings) {
        Ok(s) => s.map(|s| s.candidates.keep_list),
        Err(ErrorKind::NotFound) => Some(false),
        Err(_) => None,
    }
}

/// What a reader may say about the last scan: nothing of a list that is switched off.
pub fn last_scan(list: &Path, settings: &Path) -> LastScan {
    match is_on(settings) {
        Some(true) => read(list),
        Some(false) => LastScan::Off,
        None => LastScan::NotReadable(Why::Settings),
    }
}

/// `cleanup-candidates.json` in [`crate::platform::data_dir`].
pub fn default_path() -> PathBuf {
    crate::platform::data_dir().join(FILE_NAME)
}

/// The temporary file of the process `pid`.
fn temp_of(list: &Path, pid: u32) -> PathBuf {
    let mut name = list.as_os_str().to_owned();
    name.push(format!(".tmp.{pid}"));
    name.into()
}

/// The temporary files beside `list`, by exactly their name: a TMOP that ended while writing left them.
fn temps(list: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (list.parent(), list.file_name().and_then(|n| n.to_str())) else { return Vec::new() };
    let is_temp = |n: &str| n.strip_prefix(name).and_then(|n| n.strip_prefix(".tmp.")).is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()));
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_name().to_str().is_some_and(is_temp)).map(|e| e.path()).collect()
}

/// Deletes the list and its temporary files.
fn delete(list: &Path) {
    for f in temps(list).into_iter().chain([list.to_path_buf()]) {
        let _ = std::fs::remove_file(f);
    }
}

/// Writes `saved` beside `path` and renames it into place. It holds paths, so on Linux and macOS
/// only the user can read it. Temporary files of a TMOP that ended are deleted.
pub fn write(path: &Path, saved: Saved) -> io::Result<()> {
    let bytes = saved.encode(MAX_BYTES)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    for old in temps(path) {
        let _ = std::fs::remove_file(old);
    }
    let tmp = temp_of(path, std::process::id());
    let done = || -> io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut f = options.open(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    };
    done().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// The groups of a scan.
type Groups = Arc<(Scan, Vec<Group>)>;

/// What there is to do with the file.
enum Job {
    /// Only what a switch that is off asks for.
    Tidy,
    Write(Groups, Option<Arc<Compared>>),
}

/// Brings the file at `list` in line. What the settings say now counts.
fn carry_out(list: &Path, settings: &Path, job: Job) {
    match (is_on(settings), job) {
        // What cannot be deleted now goes at the next start; a reader looks at the switch itself.
        (Some(false), _) => delete(list),
        (Some(true), Job::Write(of, compared)) if read(list) != LastScan::NotReadable(Why::Newer) => {
            // The old one stays when it cannot be written, with the time of its own scan.
            let _ = write(list, Saved::new(&of.0, &of.1, compared.as_deref()));
        }
        _ => {}
    }
}

/// What this TMOP knows for the file.
#[derive(Default)]
struct Memory {
    /// The last scan whose groups are worked out.
    last: Option<Groups>,
    /// The last comparison and the scan it is for; it can end before the groups are worked out.
    compared: Option<(u64, Arc<Compared>)>,
    /// The one job that waits for the writer.
    waiting: Option<Job>,
    /// There is a writer thread, and it takes what waits before it ends.
    writing: bool,
}

type Act = Arc<dyn Fn(Job) + Send + Sync>;

/// Runs a writer on a thread of its own; whether it could be started.
type Start = fn(Box<dyn FnOnce() + Send>) -> bool;

fn on_a_thread(writer: Box<dyn FnOnce() + Send>) -> bool {
    std::thread::Builder::new().name("tmop-candidates-file".into()).spawn(writer).is_ok()
}

/// Writes what the Candidates view worked out. Its methods only note the result and leave the rest to
/// one writer thread, which holds no lock while it works: a slow data folder holds nothing up, and a
/// newer result takes the place of one that waits.
#[derive(Clone)]
pub struct Recorder {
    /// Does a job; `None`: nothing is written.
    act: Option<Act>,
    start: Start,
    memory: Arc<Mutex<Memory>>,
}

/// Where the list and the settings are; the tests of the pages must not touch those of this PC.
fn places(test: bool) -> Option<(PathBuf, PathBuf)> {
    (!test).then(|| (default_path(), crate::settings::default_path()))
}

impl Default for Recorder {
    /// The one of the app; in tests of the library one that writes nothing.
    fn default() -> Recorder {
        places(cfg!(test)).map_or(Recorder { act: None, start: on_a_thread, memory: Arc::default() }, |(list, settings)| Recorder::new(list, settings))
    }
}

fn locked(m: &Mutex<Memory>) -> MutexGuard<'_, Memory> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Recorder {
    /// For the list at `list`, kept when the settings file at `settings` says so.
    pub fn new(list: PathBuf, settings: PathBuf) -> Recorder {
        Recorder::with(move |job| carry_out(&list, &settings, job))
    }

    fn with(act: impl Fn(Job) + Send + Sync + 'static) -> Recorder {
        Recorder { act: Some(Arc::new(act)), start: on_a_thread, memory: Arc::default() }
    }

    /// The groups of a finished scan, unless those of a later one are known. Worked out again for the
    /// same scan, its comparison stays.
    pub fn groups(&self, scan: Scan, groups: &[Group]) {
        let new: Groups = Arc::new((scan, groups.to_vec()));
        // What goes, the old or a refused new one, is dropped after the lock: it can be large.
        let mut old = None;
        self.note(|m| {
            let gen = new.0.gen;
            if m.last.as_ref().is_some_and(|l| l.0.gen > gen) {
                return None;
            }
            old = m.last.replace(new.clone());
            Some(Job::Write(new.clone(), m.compared.as_ref().filter(|(g, _)| *g == gen).map(|(_, c)| c.clone())))
        });
    }

    /// How the comparison of the scan `gen` ended, also before its groups are worked out.
    pub fn compared(&self, gen: u64, how: Compared) {
        let how = Arc::new(how);
        let mut old = None;
        self.note(|m| {
            if m.compared.as_ref().is_some_and(|(g, _)| *g > gen) {
                return None;
            }
            old = m.compared.replace((gen, how.clone()));
            m.last.as_ref().filter(|l| l.0.gen == gen).map(|l| Job::Write(l.clone(), Some(how.clone())))
        });
    }

    /// Deletes the list if the switch is off: when the app starts and when the switch was flipped.
    pub fn tidy(&self) {
        // A write that waits looks at the switch too.
        self.note(|m| m.waiting.is_none().then_some(Job::Tidy));
    }

    /// Notes something, and starts a writer when a job waits and there is none.
    fn note(&self, what: impl FnOnce(&mut Memory) -> Option<Job>) {
        let Some(act) = self.act.clone() else { return };
        let mut m = locked(&self.memory);
        let replaced = what(&mut m).and_then(|job| m.waiting.replace(job));
        let start = m.waiting.is_some() && !m.writing;
        m.writing |= start;
        drop(m);
        drop(replaced);
        let memory = self.memory.clone();
        if start && !(self.start)(Box::new(move || work(&memory, &act))) {
            // What waits is done when the next thing is noted.
            locked(&self.memory).writing = false;
        }
    }

    /// Waits until nothing waits and no thread writes, so that a test can look at its folder and let
    /// go of it.
    #[cfg(test)]
    pub(crate) fn settle(&self) {
        let began = std::time::Instant::now();
        while locked(&self.memory).writing {
            assert!(began.elapsed().as_secs() < 60, "the writer does not end");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

/// The writer thread: does what waits until nothing does.
fn work(memory: &Mutex<Memory>, act: &Act) {
    loop {
        let job = {
            let mut m = locked(memory);
            let job = m.waiting.take();
            m.writing = job.is_some();
            job
        };
        let Some(job) = job else { return };
        // A panic must not leave a writer that is none.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(job)));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::Candidate;
    use super::*;
    use crate::testenv::TempDir;
    use std::time::Duration;

    pub(crate) const T0: i64 = 1_766_620_800; // 2025-12-25 00:00:00 UTC, a made-up time

    pub(crate) fn at(t: i64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(t as u64)
    }

    pub(crate) fn cand(path: &str, size: u64, level: Level) -> Candidate {
        Candidate { path: path.into(), size, is_dir: false, level, reason: "why".into(), files: 1, newest: Some(at(T0 - 86_400 * 400)), node: None, file: None, warned: false, kept: None }
    }

    /// A group as the rules give it: leftovers are folders, a duplicate has the copy that stays.
    pub(crate) fn group(kind: GroupKind, mut items: Vec<Candidate>) -> Group {
        for c in &mut items {
            c.is_dir = kind == GroupKind::Leftovers;
            // Joining a whole path gives that path again.
            let other = if c.path.has_root() { c.path.with_extension("kept") } else { Path::new("kept").join(&c.path) };
            c.kept = (kind == GroupKind::Duplicates).then_some(other);
        }
        Group { bytes: items.iter().map(|c| c.size).sum(), items, ..Group::new(kind, GroupState::Ready) }
    }

    pub(crate) fn scan(gen: u64) -> Scan {
        Scan { gen, finished: at(T0), root: if cfg!(windows) { "C:\\".into() } else { "/".into() }, folders_not_read: 3 }
    }

    fn some_groups() -> Vec<Group> {
        vec![
            Group::new(GroupKind::Leftovers, GroupState::NotRead("a made-up reason".into())),
            Group { note: "1 folder could not be read".into(), blocked: 2, ..group(GroupKind::OldInstallers, vec![cand("d/setup.exe", 7, Level::SafeToRemove), cand("d/a.zip", 9, Level::CheckFirst)]) },
            group(GroupKind::LargeUntouched, vec![]),
        ]
    }

    pub(crate) fn saved() -> Saved {
        Saved::new(&scan(1), &some_groups(), None)
    }

    #[test]
    fn what_is_written_reads_back() {
        let dir = TempDir::new("saved");
        let path = dir.join("sub").join(FILE_NAME);
        assert_eq!(read(&path), LastScan::None);
        write(&path, saved()).unwrap();
        let LastScan::Scan(back) = read(&path) else { panic!("{:?}", read(&path)) };
        assert_eq!(back, saved());
        assert_eq!((back.scan_finished, back.whole_drive, back.folders_not_read), (T0, true, 3));
        assert_eq!(back.categories.iter().map(|c| c.state).collect::<Vec<_>>(), [State::NotRead, State::WorkedOut, State::WorkedOut, State::NotCompared]);
        assert_eq!(back.categories[1].totals, [Total { level: Level::SafeToRemove, count: 1, bytes: 7, rows: 1 }, Total { level: Level::CheckFirst, count: 1, bytes: 9, rows: 1 }, Total { level: Level::YourDecision, count: 0, bytes: 0, rows: 0 }]);
        assert_eq!((back.categories[1].protected, back.categories[1].note.as_str()), (2, "1 folder could not be read"));
        assert_eq!(back.rows.iter().map(|r| r.size).collect::<Vec<_>>(), [9, 7], "the largest first");
        // Written again over the old one, with nothing left beside it.
        write(&path, Saved::new(&scan(2), &[], None)).unwrap();
        assert!(matches!(read(&path), LastScan::Scan(s) if s.rows.is_empty()));
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("saved");
        write(&dir.join("f"), saved()).unwrap();
        assert_eq!(std::fs::metadata(dir.join("f")).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_write_that_fails_leaves_the_old_place_and_no_rest() {
        let dir = TempDir::new("saved");
        // A folder has the file's name.
        std::fs::create_dir_all(dir.join("f").join("x")).unwrap();
        assert!(write(&dir.join("f"), saved()).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        assert_eq!(read(&dir.join("f")), LastScan::NotReadable(Why::NotAFile));
    }

    #[test]
    fn of_each_category_and_level_the_largest_are_kept_and_the_totals_are_true() {
        let many = |level: Level| (1..=500u64).map(move |n| cand(&format!("d/{level:?}{n}"), n, level));
        let g = group(GroupKind::LargeUntouched, many(Level::CheckFirst).chain(many(Level::YourDecision)).chain([cand("one", 1, Level::CheckFirst)]).collect());
        let s = Saved::new(&scan(1), &[g], None);
        assert_eq!(s.rows.len(), 400);
        assert_eq!(s.categories[2].totals[1..], [Total { level: Level::CheckFirst, count: 501, bytes: 125_251, rows: 200 }, Total { level: Level::YourDecision, count: 500, bytes: 125_250, rows: 200 }]);
        for level in [Level::CheckFirst, Level::YourDecision] {
            assert_eq!(s.rows.iter().filter(|r| r.level == level).map(|r| r.size).collect::<Vec<_>>(), (301..=500).rev().collect::<Vec<_>>());
        }
        assert_eq!(decode(&s.clone().encode(MAX_BYTES).unwrap()), Ok(s));
    }

    /// Names that take a lot of room: fewer rows of each, said in the file, and never over the size.
    #[test]
    fn the_file_stays_below_its_size() {
        let long = "\u{1}".repeat(30_000);
        let g = group(GroupKind::LargeUntouched, (0..400u64).map(|n| cand(&format!("{n}{long}"), n, Level::CheckFirst)).collect());
        let bytes = Saved::new(&scan(1), &[g], None).encode(MAX_BYTES).unwrap();
        assert!(bytes.len() <= MAX_BYTES);
        let s = decode(&bytes).unwrap();
        assert_eq!((s.rows.len(), s.categories[2].totals[1].rows, s.categories[2].totals[1].count), (20, 20, 400));
    }

    #[test]
    fn a_file_that_is_not_whole_or_not_ours_is_not_readable() {
        let good = saved().encode(MAX_BYTES).unwrap();
        for n in 0..good.len() {
            assert_eq!(decode(&good[..n]), Err(Why::Damaged), "cut after {n} bytes");
        }
        let text = String::from_utf8(good.clone()).unwrap();
        let with = |from: &str, to: &str| {
            assert!(text.contains(from), "{from}");
            decode(text.replacen(from, to, 1).as_bytes())
        };
        assert_eq!(with("\"version\":1", "\"version\":2"), Err(Why::Newer));
        assert_eq!(decode(format!("{{\"format\":\"{FORMAT}\",\"version\":7,\"new\":[1]}}").as_bytes()), Err(Why::Newer), "whatever else a newer one has");
        for (from, to) in [
            ("\"version\":1", "\"version\":0"),
            ("\"version\":1", "\"version\":-1"),
            ("\"version\":1", "\"version\":1,\"version\":1"),
            (FORMAT, "something-else"),
            ("\"scan_finished\":1766620800,", ""),
            ("\"scan_finished\":1766620800", "\"scan_finished\":-5"),
            ("\"scan_finished\":1766620800", "\"scan_finished\":9223372036854775807"),
            ("\"scan_finished\":1766620800", "\"scan_finished\":1e999"),
            ("\"root\":", "\"extra\":1,\"root\":"),
            ("\"changed\":", "\"changed\":-"),
            ("\"changed\":1732", "\"changed\":9999999999991732"),
            ("\"kept\":null", "\"kept\":\"x\""),
            ("\"is_dir\":false", "\"is_dir\":true"),
            ("\"rows\":1", "\"rows\":0"),
            ("\"state\":\"not_read\"", "\"state\":\"not_compared\""),
            ("\"state\":\"not_read\"", "\"state\":\"cancelled\""),
            // The totals and the rows do not say the same.
            ("\"count\":1,\"bytes\":7", "\"count\":2,\"bytes\":15"),
            ("\"count\":1", "\"count\":0"),
            ("\"bytes\":7", "\"bytes\":8"),
            ("\"size\":9", "\"size\":10"),
            ("\"size\":9", "\"size\":99999999999999999999999"),
            ("\"category\":\"leftovers\"", "\"category\":\"duplicates\""),
            ("\"category\":\"leftovers\"", "\"category\":\"caches\""),
            ("\"state\":\"not_read\"", "\"state\":\"worked_out\""),
        ] {
            assert_eq!(with(from, to), Err(Why::Damaged), "{from} -> {to}");
        }
        for hostile in [&b""[..], b"null", b"[]", b"{}", b"\xff\xfe", b"\xef\xbb\xbf{}", &b"[".repeat(1_000_000), &vec![0; 5000]] {
            assert_eq!(decode(hostile), Err(Why::Damaged));
        }
        assert_eq!(decode(&vec![b' '; MAX_BYTES + 1]), Err(Why::TooLarge));
        let mut padded = good;
        padded.resize(MAX_BYTES, b' ');
        assert!(decode(&padded).is_ok());
    }

    /// Nothing in the file can make an item look safer than the rules allow.
    #[test]
    fn what_the_rules_cannot_give_is_a_damaged_file() {
        let of = |kind: GroupKind, level: Level, path: &str, warned: bool| {
            let c = Candidate { warned, ..cand(path, 5, level) };
            let g = |k| group(k, if k == kind { vec![c.clone()] } else { vec![] });
            let s = Saved::new(&scan(1), &GroupKind::ALL.map(g), None);
            assert_eq!(s.clone().encode(MAX_BYTES).is_ok(), s.holds(), "TMOP does not write what it would not read");
            decode(&serde_json::to_vec(&s).unwrap()).map(|_| ())
        };
        let (safe, check, yours) = (Level::SafeToRemove, Level::CheckFirst, Level::YourDecision);
        use GroupKind::*;
        for (kind, level, path, warned) in [(OldInstallers, safe, "d/setup.exe", false), (OldInstallers, safe, r"d\x.msi", false), (OldInstallers, check, "d/setup.exe", true), (OldInstallers, check, "d/x.iso", false), (Leftovers, check, "d/x", true), (LargeUntouched, yours, "d/x", false), (Duplicates, check, "d/x", true)] {
            assert_eq!(of(kind, level, path, warned), Ok(()), "{kind:?} {level:?} {path}");
        }
        for (kind, level, path, warned) in [
            (OldInstallers, safe, "d/setup.exe", true),
            (OldInstallers, yours, "d/setup.exe", true),
            (OldInstallers, safe, "d/photos.zip", false),
            (OldInstallers, safe, "d/x.iso", false),
            (OldInstallers, safe, "d/tax.pdf", false),
            (OldInstallers, check, "d/tax.pdf", false),
            (OldInstallers, safe, "d/tool.exe", false),
            (Leftovers, safe, "d/setup.exe", false),
            (LargeUntouched, safe, "d/setup.exe", false),
            (Duplicates, safe, "d/setup.exe", false),
        ] {
            assert_eq!(of(kind, level, path, warned), Err(Why::Damaged), "{kind:?} {level:?} {path}");
        }
        // Also a total without a row.
        let mut s = saved();
        s.categories[2].totals[0] = Total { level: safe, count: 1, bytes: 5, rows: 0 };
        assert!(!s.holds());
        // Rows that are not the largest first; the totals still fit.
        let mut s = saved();
        s.rows.reverse();
        assert!(saved().holds() && !s.holds());
        // One row more of a level than TMOP lists.
        let mut s = Saved::new(&scan(1), &[group(LargeUntouched, (0..201).map(|n| cand(&format!("d/{n}"), 5, check)).collect())], None);
        assert!(s.holds());
        s.rows.push(Row { path: "d/more".into(), ..s.rows[0].clone() });
        s.categories[2].totals[1].rows = 201;
        assert!(!s.holds());
        // A duplicate that is its own kept copy.
        let mut s = Saved::new(&scan(1), &[], Some(&dup(&["d/x"])));
        assert!(s.holds());
        s.rows[0].kept = Some("d/x".into());
        assert!(!s.holds());
    }

    #[test]
    fn only_a_missing_file_is_no_scan() {
        assert_eq!(judge(Err(ErrorKind::NotFound)), LastScan::None);
        for (kind, why) in [(ErrorKind::PermissionDenied, Why::Denied), (ErrorKind::InvalidInput, Why::NotAFile), (ErrorKind::FileTooLarge, Why::TooLarge), (ErrorKind::Other, Why::System), (ErrorKind::TimedOut, Why::System)] {
            assert_eq!(judge(Err(kind)), LastScan::NotReadable(why));
        }
        assert_eq!(judge(Ok(vec![])), LastScan::NotReadable(Why::Damaged));
        assert!(matches!(judge(Ok(saved().encode(MAX_BYTES).unwrap())), LastScan::Scan(_)));
        // The read stops one byte past the limit, which is enough to refuse it.
        let dir = TempDir::new("saved");
        std::fs::File::create(dir.join("f")).unwrap().set_len(MAX_BYTES as u64 * 3).unwrap();
        assert_eq!(read(&dir.join("f")), LastScan::NotReadable(Why::TooLarge));
    }

    /// Files of its own, with the switch on.
    struct Place {
        dir: TempDir,
        list: PathBuf,
        settings: PathBuf,
    }

    impl Place {
        fn new() -> Place {
            let dir = TempDir::new("recorder");
            let p = Place { list: dir.join(FILE_NAME), settings: dir.join("settings.json"), dir };
            p.switch(true);
            p
        }
        fn switch(&self, on: bool) {
            std::fs::write(&self.settings, format!("{{\"version\":1,\"candidates\":{{\"keepList\":{on}}}}}")).unwrap();
        }
        /// A TMOP window.
        fn tmop(&self) -> Recorder {
            Recorder::new(self.list.clone(), self.settings.clone())
        }
        fn now(&self) -> Saved {
            match read(&self.list) {
                LastScan::Scan(s) => s,
                other => panic!("{other:?}"),
            }
        }
        fn paths(&self) -> Vec<String> {
            self.now().rows.into_iter().map(|r| r.path).collect()
        }
        fn others(&self) -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(self.dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n != FILE_NAME && n != "settings.json").collect();
            v.sort();
            v
        }
    }

    fn dup(items: &[&str]) -> Compared {
        Compared::Done(group(GroupKind::Duplicates, items.iter().map(|p| cand(p, 1, Level::CheckFirst)).collect()))
    }

    fn large(items: &[&str]) -> Vec<Group> {
        vec![group(GroupKind::LargeUntouched, items.iter().map(|p| cand(p, 5, Level::CheckFirst)).collect())]
    }

    #[test]
    fn the_file_is_what_the_view_worked_out() {
        let p = Place::new();
        let rec = p.tmop();
        let then = |what: &dyn Fn(&Recorder)| {
            what(&rec);
            rec.settle();
            (p.paths().len(), p.now().categories[3].state)
        };
        assert_eq!(then(&|r| r.groups(scan(5), &some_groups())), (2, State::NotCompared));
        assert_eq!(then(&|r| r.compared(4, dup(&["x"]))), (2, State::NotCompared), "of another scan");
        assert_eq!(then(&|r| r.compared(5, dup(&["x", "y"]))), (4, State::WorkedOut));
        assert_eq!(p.paths(), ["d/a.zip", "d/setup.exe", "x", "y"]);
        assert_eq!(then(&|r| r.groups(scan(5), &large(&["z"]))), (3, State::WorkedOut), "worked out again, the comparison stays");
        assert_eq!(then(&|r| r.groups(scan(6), &some_groups())), (2, State::NotCompared), "a new scan");
        assert_eq!(then(&|r| r.groups(scan(5), &[])), (2, State::NotCompared), "an earlier scan of this TMOP");
        assert_eq!(then(&|r| r.compared(5, dup(&["x"]))), (2, State::NotCompared));
        // A scan is newer by its generation, not by a clock that was set back.
        rec.groups(Scan { finished: at(T0 - 60), ..scan(7) }, &[]);
        rec.settle();
        assert_eq!(p.now().scan_finished, T0 - 60);
        assert!(p.others().is_empty(), "nothing else is left in the folder: {:?}", p.others());
        // Without a place nothing is written.
        let off = Recorder { act: None, start: on_a_thread, memory: Arc::default() };
        off.groups(scan(1), &some_groups());
        off.settle();
    }

    /// The comparison may end before the groups are worked out, be stopped or fail.
    #[test]
    fn how_the_comparison_ended_is_kept_whatever_the_order() {
        let p = Place::new();
        let rec = p.tmop();
        rec.compared(5, dup(&["x"]));
        rec.settle();
        assert_eq!(read(&p.list), LastScan::None, "nothing without a scan");
        rec.compared(4, Compared::Cancelled);
        rec.groups(scan(5), &some_groups());
        rec.settle();
        assert_eq!((p.now().categories[3].state, p.paths().len()), (State::WorkedOut, 3));
        rec.compared(5, Compared::Cancelled);
        rec.settle();
        assert_eq!((p.now().categories[3].state, p.now().categories[3].totals.len(), p.paths().len()), (State::Cancelled, 0, 2));
        rec.compared(5, Compared::Failed("no thread".into()));
        rec.settle();
        assert_eq!((p.now().categories[3].state, p.now().categories[3].why.as_str()), (State::Failed, "no thread"));
    }

    /// Two TMOPs: the last write wins, and the file says of which scan it is.
    #[test]
    fn between_two_windows_the_last_write_wins() {
        let p = Place::new();
        let (a, b) = (p.tmop(), p.tmop());
        a.groups(Scan { finished: at(T0 + 60), ..scan(9) }, &large(&["a"]));
        a.settle();
        b.groups(scan(1), &large(&["b"]));
        b.settle();
        assert_eq!((p.paths(), p.now().scan_finished), (vec!["b".to_string()], T0));
    }

    #[test]
    fn a_file_of_a_newer_tmop_is_left_alone() {
        let p = Place::new();
        let newer = format!("{{\"format\":\"{FORMAT}\",\"version\":2}}");
        std::fs::write(&p.list, &newer).unwrap();
        let rec = p.tmop();
        rec.groups(scan(1), &some_groups());
        rec.settle();
        assert_eq!(std::fs::read_to_string(&p.list).unwrap(), newer);
        // One that is damaged is not.
        std::fs::write(&p.list, "{").unwrap();
        rec.compared(1, Compared::Cancelled);
        rec.settle();
        assert_eq!(p.paths().len(), 2);
    }

    #[test]
    fn switched_off_nothing_is_kept() {
        let p = Place::new();
        std::fs::remove_file(&p.settings).unwrap();
        assert_eq!(is_on(&p.settings), Some(false), "the default");
        let rec = p.tmop();
        rec.groups(scan(1), &some_groups());
        rec.settle();
        assert!(p.others().is_empty() && !p.list.exists());
        // Switched on, the next result is written.
        p.switch(true);
        rec.tidy();
        rec.settle();
        assert_eq!(read(&p.list), LastScan::None);
        rec.compared(1, dup(&["x"]));
        rec.settle();
        assert_eq!((p.paths().len(), matches!(last_scan(&p.list, &p.settings), LastScan::Scan(_))), (3, true));
        for name in ["cleanup-candidates.json.tmp.12", "cleanup-candidates.json.tmp.a", "cleanup-candidates.json.tmp.1x", "cleanup-candidates.json.bak", "x.cleanup-candidates.json.tmp.1"] {
            std::fs::write(p.dir.join(name), "").unwrap();
        }
        rec.tidy();
        rec.settle();
        assert_eq!((p.paths().len(), p.others().len()), (3, 5), "while it is on nothing goes");
        p.switch(false);
        assert_eq!(last_scan(&p.list, &p.settings), LastScan::Off, "also while the file is there");
        // A TMOP that starts.
        p.tmop().settle();
        let start = p.tmop();
        start.tidy();
        start.settle();
        assert!(!p.list.exists());
        assert_eq!(p.others(), ["cleanup-candidates.json.bak", "cleanup-candidates.json.tmp.1x", "cleanup-candidates.json.tmp.a", "x.cleanup-candidates.json.tmp.1"], "only TMOP's own temporary files go");
        // A result while it is off: nothing is written, and what is there goes.
        std::fs::write(&p.list, "x").unwrap();
        rec.compared(1, dup(&["y"]));
        rec.settle();
        assert!(!p.list.exists());
        // Settings that cannot be read say nothing: no new list, and an old one stays.
        std::fs::write(&p.settings, "{").unwrap();
        std::fs::write(&p.list, "x").unwrap();
        rec.compared(1, dup(&["y"]));
        rec.settle();
        assert_eq!((is_on(&p.settings), last_scan(&p.list, &p.settings)), (None, LastScan::NotReadable(Why::Settings)));
        assert_eq!(std::fs::read_to_string(&p.list).unwrap(), "x");
    }

    /// What a job is, for a writer that does nothing with it.
    fn name(job: &Job) -> String {
        match job {
            Job::Tidy => "tidy".into(),
            Job::Write(of, how) => format!("{} {}", of.0.gen, how.is_some()),
        }
    }

    /// A data folder that does not answer: the view goes on, there is one thread, and of all that
    /// came meanwhile the newest is written.
    #[test]
    fn a_write_that_hangs_holds_nothing_up() {
        let (did, done) = std::sync::mpsc::channel();
        let (free, held) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new(held);
        let rec = Recorder::with(move |job| {
            did.send((name(&job), std::thread::current().id())).unwrap();
            let _ = held.lock().unwrap().recv();
        });
        rec.groups(scan(1), &some_groups());
        let (first, thread) = done.recv().unwrap();
        assert_eq!(first, "1 false");
        // These would wait for ever if they waited for the write.
        rec.tidy();
        assert!(done.recv_timeout(Duration::from_millis(200)).is_err(), "a second writer");
        for gen in 1..200 {
            rec.compared(gen, Compared::Cancelled);
            rec.groups(scan(gen), &some_groups());
        }
        rec.tidy();
        rec.groups(scan(1), &[]);
        drop(free);
        rec.settle();
        let rest: Vec<_> = done.try_iter().collect();
        assert_eq!(rest, [("199 true".to_string(), thread)], "one job waited, for the same thread");
        // And the next one has a writer again, also after one that panicked.
        rec.tidy();
        rec.settle();
        assert_eq!(done.try_iter().map(|(n, _)| n).collect::<Vec<_>>(), ["tidy"]);
        let (did, done) = std::sync::mpsc::channel();
        let odd = Recorder::with(move |job| {
            did.send(name(&job)).unwrap();
            assert!(matches!(job, Job::Tidy), "a made-up fault");
        });
        odd.groups(scan(1), &[]);
        odd.settle();
        odd.tidy();
        odd.settle();
        assert_eq!(done.try_iter().collect::<Vec<_>>(), ["1 false", "tidy"]);
    }

    /// No thread could be started: what waits is done with the next thing, and off still deletes.
    #[test]
    fn a_writer_that_did_not_start_is_started_later() {
        let p = Place::new();
        let mut rec = p.tmop();
        rec.start = |_| false;
        std::fs::write(&p.list, "x").unwrap();
        rec.groups(scan(1), &some_groups());
        rec.settle();
        assert_eq!(std::fs::read_to_string(&p.list).unwrap(), "x");
        p.switch(false);
        rec.start = on_a_thread;
        rec.tidy();
        rec.settle();
        assert!(!p.list.exists());
    }

    /// Two names that differ only in what is no Unicode: the rest of the comparison is written.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn names_that_become_the_same_text_do_not_stop_the_rest() {
        #[cfg(windows)]
        let odd = |n: u8| -> PathBuf { PathBuf::from(<std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&[0xD800 + u16::from(n)])) };
        #[cfg(unix)]
        let odd = |n: u8| -> PathBuf { PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(vec![0xF0 + n])) };
        let p = Place::new();
        let rec = p.tmop();
        rec.groups(scan(1), &[]);
        let mut g = group(GroupKind::Duplicates, vec![cand("x", 5, Level::CheckFirst), cand("y", 4, Level::CheckFirst)]);
        (g.items[1].path, g.items[1].kept) = (odd(1), Some(odd(2)));
        rec.compared(1, Compared::Done(g));
        rec.settle();
        assert_eq!((p.paths(), p.now().categories[3].totals[1].count), (vec!["x".to_string()], 1));
    }

    /// A temporary file that is there and cannot be removed is not written into.
    #[cfg(windows)]
    #[test]
    fn a_temporary_file_of_someone_else_is_left_as_it_is() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = TempDir::new("saved");
        let tmp = temp_of(&dir.join("f"), std::process::id());
        std::fs::write(&tmp, "x").unwrap();
        // Others may read and write it, not delete it.
        let held = std::fs::OpenOptions::new().read(true).share_mode(3).open(&tmp).unwrap();
        assert!(write(&dir.join("f"), saved()).is_err());
        assert_eq!(std::fs::read_to_string(&tmp).unwrap(), "x");
        drop(held);
    }

    /// The file name as this system splits the path (a `\` is part of a name on Linux and macOS).
    #[test]
    fn the_name_is_the_one_the_rules_see() {
        assert_eq!((name_of("a/b.exe"), name_of("a/b/"), name_of("/"), name_of("")), ("b.exe", "b", "", ""));
        assert_eq!(name_of(r"d/MySetup\app.exe"), if cfg!(windows) { "app.exe" } else { r"MySetup\app.exe" });
        // The rules saw a setup file there only where the whole is the name.
        let g = group(GroupKind::OldInstallers, vec![cand(r"d/MySetup\app.exe", 1, Level::SafeToRemove)]);
        assert_eq!(Saved::new(&scan(1), &[g], None).encode(MAX_BYTES).is_ok(), !cfg!(windows));
    }

    #[test]
    fn the_app_keeps_its_list_beside_its_settings_and_a_test_writes_nothing() {
        assert_eq!(places(false), Some((default_path(), crate::settings::default_path())));
        assert!(Recorder::default().act.is_none());
    }

    /// What is written is what the scan says of itself.
    #[test]
    fn a_scan_is_taken_from_its_progress() {
        let p = ScanProgress { finished: true, finished_at: Some(at(T0)), denied: 7, ..Default::default() };
        assert_eq!(Scan::of(&p, 3, Path::new("r")), Some(Scan { gen: 3, finished: at(T0), root: "r".into(), folders_not_read: 7 }));
        assert_eq!(Scan::of(&ScanProgress { finished_at: None, ..p }, 3, Path::new("r")), None);
    }

    /// A reader that has the old file open keeps the old one: the new one takes its place.
    #[test]
    fn a_write_never_changes_the_old_file_itself() {
        let dir = TempDir::new("saved");
        write(&dir.join("f"), saved()).unwrap();
        let old = std::fs::read(dir.join("f")).unwrap();
        std::fs::hard_link(dir.join("f"), dir.join("old")).unwrap();
        // Left by a TMOP that ended while writing.
        std::fs::write(temp_of(&dir.join("f"), std::process::id()), "x").unwrap();
        std::fs::write(temp_of(&dir.join("f"), 1), "x").unwrap();
        write(&dir.join("f"), Saved::new(&scan(2), &[], None)).unwrap();
        assert_eq!(std::fs::read(dir.join("old")).unwrap(), old);
        assert_ne!(std::fs::read(dir.join("f")).unwrap(), old);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2, "no temporary file stays");
    }

    /// The warning is a flag of the item: words like it in the name of an app are none.
    #[test]
    fn a_warned_item_is_marked() {
        use crate::pro::diskdelete::{SystemPaths, Verdict};
        let why = "Setup file for X. The delete check warns: Y".to_string();
        let of = |p: &str, size| (Level::SafeToRemove, why.clone(), cand(p, size, Level::SafeToRemove));
        let found = vec![of("d/a-setup.exe", 1), of("d/b-setup.exe", 2), of("d/c-setup.exe", 3)];
        let g = Group::ready(GroupKind::OldInstallers, found, &SystemPaths::default(), &|p, _| match p.to_str().unwrap().as_bytes()[2] {
            b'a' => Verdict::Warn(vec!["in use".into()]),
            b'c' => Verdict::Warn(vec![]),
            _ => Verdict::Allowed,
        });
        let s = Saved::new(&scan(1), &[g], None);
        assert_eq!(s.rows.iter().map(|r| (r.size, r.level, r.warned)).collect::<Vec<_>>(), [(3, Level::CheckFirst, true), (2, Level::SafeToRemove, false), (1, Level::CheckFirst, true)]);
        assert!(s.holds());
    }
}
