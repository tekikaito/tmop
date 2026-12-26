//! The candidates of the last scan as a small file in TMOP's data folder (#341), so that
//! `TMOP --mcp` can say what the Candidates view worked out without looking at a disk.
//!
//! Rule 115 (TESTING.md), the file:
//!
//! - It is kept only while the person has switched it on ([`SWITCH`], off by default). What the
//!   settings file says counts, so also for a TMOP that was open before. Off: nothing is written, and
//!   a list that is there is deleted with its temporary files.
//! - The app writes it when the candidates of a finished scan are worked out, again when the
//!   duplicates were compared, and again when it removed something ([`Recorder`]). It is one JSON
//!   document with a format name, a format [`VERSION`] of its own, the time the scan finished, what
//!   the scan covered and how many folders it could not read.
//! - A newer scan is never replaced by an older one. What the app removed goes from the list that is
//!   on disk, whichever TMOP wrote it and whether or not this one knows the scan, and stays out of
//!   all that is written of that scan later. A duplicate goes with the copy that was to stay. A list
//!   that something has to go from and that cannot be read or written is deleted.
//! - It is written beside its place and then renamed ([`write`]), so a reader finds the old file
//!   or the new one, never half of one. A lock file keeps two TMOPs from writing at once.
//! - It is bounded: of each category and level at most the [`ROWS_PER_LEVEL`] largest items, so at
//!   most [`MAX_ROWS`] rows, and at most [`MAX_BYTES`]; when long names would take more, fewer rows
//!   of each. The count and bytes of each category and level are those of all items, and the file
//!   says how many rows of them it has.
//! - [`decode`] is pure and takes any bytes. What is too large, damaged, cut short, of a newer
//!   version, or not what the rules can give ([`Saved::holds`]) is an error with its reason ([`Why`]),
//!   never a list without candidates. *Safe to remove* for anything but a setup file, or for an item
//!   the delete check warns about, is such a thing.

use super::{file_kind, FileKind, Group, GroupKind, GroupState, Level};
use crate::pro::diskdelete::norm_path;
use crate::pro::diskspace::ScanProgress;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
    /// The app removed something later that the list does not name: the totals may still count it.
    pub totals_may_count_removed: bool,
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

/// The last part of a path, whichever way the slashes go.
pub fn last_part(path: &str) -> &str {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default()
}

impl Row {
    /// Whether the rules of its category can give it.
    fn holds(&self) -> bool {
        let kind = file_kind(last_part(&self.path));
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

    /// The copy that was to stay is the last one now, or the item itself is gone.
    fn gone(&self, gone: &Gone) -> bool {
        gone.covers(&self.path) || self.kept.as_deref().is_some_and(|k| gone.covers(k))
    }
}

/// Paths the app removed, in the comparison form of this OS.
#[derive(Clone, Debug, Default)]
struct Gone(Vec<String>);

impl Gone {
    /// `path` is one of them or inside one.
    fn covers(&self, path: &str) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let path = norm_path(Path::new(path));
        self.0.iter().any(|g| inside(&path, g))
    }
}

/// `path` is `of` or in it; both in the comparison form.
fn inside(path: &str, of: &str) -> bool {
    path.strip_prefix(of).is_some_and(|rest| rest.is_empty() || rest.starts_with(super::SEP) || of.ends_with(super::SEP))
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
    pub started: Instant,
    pub finished: SystemTime,
    pub root: PathBuf,
    pub folders_not_read: u64,
}

impl Scan {
    /// The finished scan `progress` tells of; `None` when it did not finish.
    pub fn of(progress: &ScanProgress, gen: u64, root: &Path) -> Option<Scan> {
        Some(Scan { gen, started: progress.started?, finished: progress.finished_at?, root: root.to_path_buf(), folders_not_read: progress.denied })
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
        Saved::without_rows(scan, groups, compared, &|_| false)
    }

    /// [`Saved::new`] without the items `gone` says are gone.
    fn without_rows(scan: &Scan, groups: &[Group], compared: Option<&Compared>, gone: &dyn Fn(&Row) -> bool) -> Saved {
        let mut out = Saved {
            format: FORMAT.into(),
            version: VERSION,
            scan_finished: secs(scan.finished).unwrap_or(0),
            root: scan.root.to_string_lossy().into_owned(),
            whole_drive: scan.root.parent().is_none(),
            folders_not_read: scan.folders_not_read,
            totals_may_count_removed: false,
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
                .filter(|r| !gone(r))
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

    /// The content and the bytes of the file, with fewer rows when they would be more than `max`.
    /// What [`decode`] would refuse is an error here.
    fn encode(mut self, max: usize) -> io::Result<(Saved, Vec<u8>)> {
        let wrong = |what| io::Error::new(ErrorKind::InvalidData, what);
        if !self.holds() {
            return Err(wrong("the candidates are not what the rules can give"));
        }
        for most in [ROWS_PER_LEVEL, 100, 50, 20, 5, 0] {
            self.keep(most);
            let bytes = serde_json::to_vec(&self)?;
            if bytes.len() <= max {
                return Ok((self, bytes));
            }
        }
        Err(wrong("the candidates do not fit into their file"))
    }

    /// The same scan without what is `gone`; `None` when that changes nothing. A total of which the
    /// file has not all rows can only lose what is listed.
    fn without(&self, gone: &Gone) -> Option<Saved> {
        let mut out = self.clone();
        let (left, lost): (Vec<Row>, Vec<Row>) = out.rows.drain(..).partition(|r| !r.gone(gone));
        out.rows = left;
        let root = norm_path(Path::new(&self.root));
        for c in &mut out.categories {
            for t in &mut c.totals {
                for r in lost.iter().filter(|r| r.category == c.category && r.level == t.level) {
                    t.count = t.count.saturating_sub(1);
                    t.rows = t.rows.saturating_sub(1);
                    t.bytes = t.bytes.saturating_sub(r.size);
                }
                let listed = out.rows.iter().filter(|r| r.category == c.category && r.level == t.level).fold(0u64, |n, r| n.saturating_add(r.size));
                t.bytes = if t.rows == t.count { listed } else { t.bytes.max(listed) };
                out.totals_may_count_removed |= t.rows < t.count && gone.0.iter().any(|g| inside(g, &root) || inside(&root, g));
            }
        }
        (out != *self).then_some(out)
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

fn lock_path(list: &Path) -> PathBuf {
    list.with_extension("lock")
}

/// Keeps other TMOPs from changing `list` until it is dropped. Where a file cannot be locked the
/// list is written all the same.
fn lock(list: &Path) -> Option<std::fs::File> {
    let path = lock_path(list);
    // Something else of that name could make the open wait.
    if path.exists() && !path.is_file() {
        return None;
    }
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path).ok()?;
    f.lock().ok().map(|()| f)
}

/// Writes `saved` beside `path` and renames it into place; gives what was written. It holds paths, so
/// on Linux and macOS only the user can read it. Temporary files of a TMOP that ended are deleted.
pub fn write(path: &Path, saved: Saved) -> io::Result<Saved> {
    let (saved, bytes) = saved.encode(MAX_BYTES)?;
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
    })?;
    Ok(saved)
}

/// Whether a scan that finished at `mine` may take the place of what is on disk: not of a newer one.
/// One dated after `now` says nothing about which is newer: the clock was changed.
fn replaces(disk: &LastScan, mine: i64, now: i64) -> bool {
    !matches!(disk, LastScan::Scan(d) if d.scan_finished > mine && d.scan_finished <= now)
}

/// What to do with the file.
#[derive(Debug)]
enum Step {
    Leave,
    Write(Box<Saved>),
    Delete,
}

/// What this TMOP knows for the file.
#[derive(Debug, Default)]
struct Memory {
    /// The last scan whose groups are worked out.
    last: Option<(Scan, Vec<Group>)>,
    /// The last comparison and the scan it is for; it can end before the groups are worked out.
    compared: Option<(u64, Compared)>,
    /// What the app removed, and when.
    gone: Vec<(Instant, String)>,
    /// What of it still has to go from the file.
    pending: Vec<String>,
    /// What was last written, to see what another TMOP took out of it since.
    written: Option<Saved>,
    /// Rows of `last` that another TMOP took out.
    taken: HashSet<(GroupKind, String)>,
}

impl Memory {
    /// What to do with the file that is `disk` now; `on`: a new list may be written.
    fn step(&mut self, disk: &LastScan, on: bool, now: i64) -> Step {
        let pending = Gone(std::mem::take(&mut self.pending));
        let same = |a: &Saved, b: &Saved| (a.scan_finished, &a.root) == (b.scan_finished, &b.root);
        let written = self.written.as_ref().filter(|w| matches!(disk, LastScan::Scan(d) if same(d, w)));
        if let (LastScan::Scan(d), Some(w)) = (disk, written) {
            let there: HashSet<(GroupKind, &str)> = d.rows.iter().map(|r| (r.category, r.path.as_str())).collect();
            self.taken.extend(w.rows.iter().filter(|r| !there.contains(&(r.category, r.path.as_str()))).map(|r| (r.category, r.path.clone())));
        }
        if let Some((scan, groups)) = self.last.as_ref().filter(|(s, _)| on && replaces(disk, secs(s.finished).unwrap_or(0), now)) {
            // Older ones went when the scan came ([`Recorder::groups`]).
            let gone = Gone(self.gone.iter().map(|(_, p)| p.clone()).collect());
            let compared = self.compared.as_ref().filter(|(gen, _)| *gen == scan.gen).map(|(_, c)| c);
            let taken = |r: &Row| !self.taken.is_empty() && self.taken.contains(&(r.category, r.path.clone()));
            return Step::Write(Box::new(Saved::without_rows(scan, groups, compared, &|r| r.gone(&gone) || taken(r))));
        }
        match disk {
            LastScan::Scan(d) if !pending.0.is_empty() => d.without(&pending).map_or(Step::Leave, |s| Step::Write(Box::new(s))),
            LastScan::NotReadable(_) if !pending.0.is_empty() => Step::Delete,
            _ => Step::Leave,
        }
    }
}

#[derive(Debug)]
struct Files {
    list: PathBuf,
    settings: PathBuf,
    /// One change of the file at a time.
    turn: Mutex<()>,
    /// Threads that still have to bring the file in line.
    running: AtomicUsize,
}

/// Counts one of them until it is dropped, also when it could not be started.
struct Running(Arc<Files>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Keeps the file as the Candidates view and the removals have it. Its methods only note what
/// happened and write on a thread of their own, so a slow data folder holds nothing up. Each write
/// takes the newest there is, whatever the order. A file that cannot be written is no error for the
/// view: the old one stays, with the time of its own scan, unless something had to go from it.
#[derive(Clone, Debug)]
pub struct Recorder {
    /// `None`: nothing is written.
    files: Option<Arc<Files>>,
    memory: Arc<Mutex<Memory>>,
}

/// Where the list and the settings are; the tests of the pages must not touch those of this PC.
fn places(test: bool) -> Option<(PathBuf, PathBuf)> {
    (!test).then(|| (default_path(), crate::settings::default_path()))
}

impl Default for Recorder {
    /// The one of the app; in tests of the library one that writes nothing.
    fn default() -> Recorder {
        Recorder { files: places(cfg!(test)).map(|(list, settings)| Files { list, settings, turn: Mutex::default(), running: AtomicUsize::new(0) }.into()), memory: Arc::default() }
    }
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Recorder {
    /// For the list at `list`, kept when the settings file at `settings` says so.
    pub fn new(list: PathBuf, settings: PathBuf) -> Recorder {
        Recorder { files: Some(Files { list, settings, turn: Mutex::default(), running: AtomicUsize::new(0) }.into()), memory: Arc::default() }
    }

    /// The groups of a finished scan. Worked out again for the same scan, its comparison stays.
    pub fn groups(&self, scan: Scan, groups: &[Group]) {
        let mut m = locked(&self.memory);
        let known = m.last.as_ref().map(|(s, _)| s.gen);
        if known.is_some_and(|gen| gen > scan.gen) {
            return;
        }
        if known != Some(scan.gen) {
            m.taken.clear();
        }
        // What went before the scan began is not in it.
        m.gone.retain(|(t, _)| *t >= scan.started);
        m.last = Some((scan, groups.to_vec()));
        drop(m);
        self.later();
    }

    /// How the comparison of the scan `gen` ended, also before its groups are worked out.
    pub fn compared(&self, gen: u64, how: Compared) {
        let mut m = locked(&self.memory);
        if m.compared.as_ref().is_some_and(|(g, _)| *g > gen) || m.last.as_ref().is_some_and(|(s, _)| s.gen > gen) {
            return;
        }
        m.compared = Some((gen, how));
        // It read the files itself.
        m.taken.retain(|(kind, _)| *kind != GroupKind::Duplicates);
        if let Some(w) = &mut m.written {
            w.rows.retain(|r| r.category != GroupKind::Duplicates);
        }
        drop(m);
        self.later();
    }

    /// The app removed `gone`.
    pub fn removed<'a>(&self, gone: impl IntoIterator<Item = &'a Path>) {
        let gone: Vec<String> = gone.into_iter().map(norm_path).filter(|p| !p.is_empty()).collect();
        if gone.is_empty() {
            return;
        }
        let mut m = locked(&self.memory);
        let now = Instant::now();
        m.gone.extend(gone.iter().map(|p| (now, p.clone())));
        m.pending.extend(gone);
        drop(m);
        self.later();
    }

    /// Brings the file in line on a thread of its own: also when the switch was flipped and when the
    /// app starts.
    pub fn later(&self) {
        if let Some(f) = &self.files {
            f.running.fetch_add(1, Ordering::AcqRel);
            let (me, running) = (self.clone(), Running(f.clone()));
            let _ = std::thread::Builder::new().name("tmop-candidates-file".into()).spawn(move || {
                me.flush();
                drop(running);
            });
        }
    }

    /// Brings the file in line with the switch and what is known now.
    pub fn flush(&self) {
        let Some(f) = &self.files else { return };
        let _turn = locked(&f.turn);
        let there = || lock_path(&f.list).exists() || f.list.symlink_metadata().is_ok() || !temps(&f.list).is_empty();
        let work = |on: Option<bool>| {
            let m = locked(&self.memory);
            match on {
                Some(false) => there(),
                Some(true) => m.last.is_some() || !m.pending.is_empty(),
                None => !m.pending.is_empty() && there(),
            }
        };
        let on = is_on(&f.settings);
        if !work(on) {
            return locked(&self.memory).pending.clear();
        }
        if on == Some(true) {
            let _ = f.list.parent().map(std::fs::create_dir_all);
        }
        let _lock = lock(&f.list);
        // Asked again: another TMOP may have switched it off and deleted the list meanwhile.
        let on = is_on(&f.settings);
        if on == Some(false) {
            locked(&self.memory).pending.clear();
            return delete(&f.list);
        }
        let disk = read(&f.list);
        let now = secs(SystemTime::now()).unwrap_or(0);
        let (step, must) = {
            let mut m = locked(&self.memory);
            let must = !m.pending.is_empty();
            (m.step(&disk, on == Some(true), now), must)
        };
        match step {
            Step::Leave => {}
            Step::Delete => delete(&f.list),
            Step::Write(s) => match write(&f.list, *s) {
                Ok(s) => locked(&self.memory).written = Some(s),
                // Rather no list than one with what was removed.
                Err(_) if must => delete(&f.list),
                Err(_) => {}
            },
        }
    }

    /// Waits until the file is in line with all that happened, at most `limit`: when the app ends.
    pub fn finish(&self, limit: Duration) {
        let began = Instant::now();
        while self.files.as_ref().is_some_and(|f| f.running.load(Ordering::Acquire) > 0) && began.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(5));
        }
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
            c.kept = (kind == GroupKind::Duplicates).then(|| Path::new("kept").join(&c.path));
        }
        Group { bytes: items.iter().map(|c| c.size).sum(), items, ..Group::new(kind, GroupState::Ready) }
    }

    pub(crate) fn scan(gen: u64) -> Scan {
        Scan { gen, started: Instant::now(), finished: at(T0), root: if cfg!(windows) { "C:\\".into() } else { "/".into() }, folders_not_read: 3 }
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
        assert_eq!(decode(&s.clone().encode(MAX_BYTES).unwrap().1), Ok(s));
    }

    /// Names that take a lot of room: fewer rows of each, said in the file, and never over the size.
    #[test]
    fn the_file_stays_below_its_size() {
        let long = "\u{1}".repeat(30_000);
        let g = group(GroupKind::LargeUntouched, (0..400u64).map(|n| cand(&format!("{n}{long}"), n, Level::CheckFirst)).collect());
        let bytes = Saved::new(&scan(1), &[g], None).encode(MAX_BYTES).unwrap().1;
        assert!(bytes.len() <= MAX_BYTES);
        let s = decode(&bytes).unwrap();
        assert_eq!((s.rows.len(), s.categories[2].totals[1].rows, s.categories[2].totals[1].count), (20, 20, 400));
    }

    #[test]
    fn a_file_that_is_not_whole_or_not_ours_is_not_readable() {
        let good = saved().encode(MAX_BYTES).unwrap().1;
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
    }

    #[test]
    fn only_a_missing_file_is_no_scan() {
        assert_eq!(judge(Err(ErrorKind::NotFound)), LastScan::None);
        for (kind, why) in [(ErrorKind::PermissionDenied, Why::Denied), (ErrorKind::InvalidInput, Why::NotAFile), (ErrorKind::FileTooLarge, Why::TooLarge), (ErrorKind::Other, Why::System), (ErrorKind::TimedOut, Why::System)] {
            assert_eq!(judge(Err(kind)), LastScan::NotReadable(why));
        }
        assert_eq!(judge(Ok(vec![])), LastScan::NotReadable(Why::Damaged));
        assert!(matches!(judge(Ok(saved().encode(MAX_BYTES).unwrap().1)), LastScan::Scan(_)));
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

    /// The file is in line and no thread of `rec` is left that could still write into the folder.
    fn settle(rec: &Recorder) {
        rec.finish(Duration::from_secs(60));
        assert!(rec.files.as_ref().is_none_or(|f| f.running.load(Ordering::Acquire) == 0));
        rec.flush();
    }

    fn removed(rec: &Recorder, paths: &[&str]) {
        rec.removed(paths.iter().map(Path::new));
        settle(rec);
    }

    #[test]
    fn the_file_follows_what_the_view_worked_out() {
        let p = Place::new();
        let rec = p.tmop();
        rec.groups(scan(5), &some_groups());
        settle(&rec);
        assert_eq!((p.paths().len(), p.now().categories[3].state), (2, State::NotCompared));
        rec.compared(4, dup(&["x"]));
        settle(&rec);
        assert_eq!(p.now().categories[3].state, State::NotCompared, "of another scan");
        rec.compared(5, dup(&["x", "y"]));
        settle(&rec);
        assert_eq!(p.paths(), ["d/a.zip", "d/setup.exe", "x", "y"]);
        // Worked out again after a removal: the duplicates stay.
        rec.groups(scan(5), &some_groups());
        settle(&rec);
        assert_eq!(p.paths().len(), 4);
        removed(&rec, &["d", "x"]);
        assert_eq!(p.paths(), ["y"], "what the app removed is no candidate any more");
        assert_eq!(p.now().categories[1].totals[0].count, 0);
        rec.groups(scan(6), &some_groups());
        settle(&rec);
        assert_eq!(p.now().categories[3].state, State::NotCompared, "a new scan");
        rec.groups(Scan { finished: at(T0 + 9), ..scan(5) }, &[]);
        settle(&rec);
        assert_eq!(p.now().scan_finished, T0, "an older scan of this TMOP");
        // Without a place nothing is written.
        let off = Recorder { files: None, memory: Arc::default() };
        off.groups(scan(1), &some_groups());
        settle(&off);
        assert_eq!(p.others(), ["cleanup-candidates.lock"]);
    }

    /// The comparison may end before the groups are worked out, be stopped or fail.
    #[test]
    fn how_the_comparison_ended_is_kept_whatever_the_order() {
        let p = Place::new();
        let rec = p.tmop();
        rec.compared(5, dup(&["x"]));
        settle(&rec);
        assert_eq!(read(&p.list), LastScan::None, "nothing without a scan");
        rec.compared(4, Compared::Cancelled);
        rec.groups(scan(5), &some_groups());
        settle(&rec);
        assert_eq!((p.now().categories[3].state, p.paths().len()), (State::WorkedOut, 3));
        rec.compared(5, Compared::Cancelled);
        settle(&rec);
        assert_eq!((p.now().categories[3].state, p.now().categories[3].totals.len(), p.paths().len()), (State::Cancelled, 0, 2));
        rec.compared(5, Compared::Failed("no thread".into()));
        settle(&rec);
        assert_eq!((p.now().categories[3].state, p.now().categories[3].why.as_str()), (State::Failed, "no thread"));
    }

    /// After a restart TMOP knows nothing of the scan in the file.
    #[test]
    fn a_removal_goes_from_the_file_of_an_earlier_run() {
        let p = Place::new();
        let rec = p.tmop();
        rec.groups(scan(1), &some_groups());
        rec.compared(1, dup(&["x", "y"]));
        settle(&rec);
        removed(&p.tmop(), &["d/a.zip"]);
        assert_eq!(p.paths(), ["d/setup.exe", "x", "y"]);
        let c = p.now().categories[1].clone();
        assert_eq!((c.totals[1], p.now().totals_may_count_removed), (Total { level: Level::CheckFirst, count: 0, bytes: 0, rows: 0 }, false));
        removed(&p.tmop(), &["elsewhere"]);
        assert_eq!(p.paths().len(), 3);
        // The kept copy of the duplicates: each other one may be the last now.
        removed(&p.tmop(), &["kept/x"]);
        assert_eq!(p.paths(), ["d/setup.exe", "y"]);
        // The first TMOP, still open, does not bring them back.
        rec.groups(scan(1), &some_groups());
        settle(&rec);
        assert_eq!(p.paths(), ["d/setup.exe", "y"]);
        // Comparing again reads the files, so what it finds counts.
        rec.compared(1, dup(&["x"]));
        settle(&rec);
        assert_eq!(p.paths(), ["d/setup.exe", "x"]);
        if cfg!(windows) {
            removed(&p.tmop(), &["D\\SETUP.exe"]);
            assert_eq!(p.paths(), ["x"], "the same file, spelled otherwise");
        }
    }

    /// Of a total that is not listed in full TMOP cannot tell whether what went was counted.
    #[test]
    fn a_removal_past_the_listed_rows_is_said() {
        let p = Place::new();
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        let names: Vec<String> = (0..201).map(|n| format!("{root}f{n}")).collect();
        let rec = p.tmop();
        rec.groups(scan(1), &large(&names.iter().map(String::as_str).collect::<Vec<_>>()));
        settle(&rec);
        let gone = p.paths()[0].clone();
        assert_eq!((p.now().categories[2].totals[1], p.now().totals_may_count_removed), (Total { level: Level::CheckFirst, count: 201, bytes: 1005, rows: 200 }, false));
        removed(&p.tmop(), &[&gone]);
        assert_eq!((p.now().categories[2].totals[1], p.now().totals_may_count_removed), (Total { level: Level::CheckFirst, count: 200, bytes: 1000, rows: 199 }, true));
        // The one that knows the scan has the true totals.
        removed(&rec, &["other"]);
        assert_eq!((p.now().categories[2].totals[1], p.now().totals_may_count_removed), (Total { level: Level::CheckFirst, count: 200, bytes: 1000, rows: 200 }, false));
    }

    /// A removal while the groups are worked out or the files are compared.
    #[test]
    fn a_later_result_of_the_scan_does_not_bring_back_what_went() {
        let p = Place::new();
        let rec = p.tmop();
        removed(&rec, &["d/a.zip"]);
        rec.groups(scan(1), &some_groups());
        settle(&rec);
        assert_eq!(p.paths(), ["d/a.zip", "d/setup.exe"], "removed before the scan began, so it is there again");
        let old = Scan { started: Instant::now(), ..scan(2) };
        removed(&rec, &["d/a.zip", "x", "kept/y"]);
        rec.groups(old.clone(), &some_groups());
        rec.compared(2, dup(&["x", "y", "z"]));
        settle(&rec);
        assert_eq!(p.paths(), ["d/setup.exe", "z"]);
        rec.groups(old, &some_groups());
        settle(&rec);
        assert_eq!(p.paths(), ["d/setup.exe", "z"]);
    }

    #[test]
    fn a_list_that_something_must_go_from_and_cannot_be_read_is_deleted() {
        let p = Place::new();
        std::fs::write(&p.list, "{").unwrap();
        settle(&p.tmop());
        assert!(p.list.exists());
        removed(&p.tmop(), &["x"]);
        assert_eq!(read(&p.list), LastScan::None);
    }

    /// Two TMOPs: the newer scan stays, whoever writes last.
    #[test]
    fn an_older_scan_does_not_replace_a_newer_one() {
        let p = Place::new();
        let (a, b) = (p.tmop(), p.tmop());
        a.groups(scan(1), &large(&["old"]));
        settle(&a);
        b.groups(Scan { finished: at(T0 + 60), ..scan(1) }, &large(&["new", "new2"]));
        settle(&b);
        a.compared(1, dup(&["x"]));
        settle(&a);
        assert_eq!(p.paths(), ["new", "new2"]);
        removed(&a, &["new"]);
        assert_eq!(p.paths(), ["new2"], "a removal applies to the scan that is there");
        // Dated in the future (the clock was wrong), a file does not stay for ever.
        let disk = |t| LastScan::Scan(Saved { scan_finished: t, ..saved() });
        for (theirs, now, want) in [(T0, T0, true), (T0 + 1, T0 + 1, false), (T0 + 1, T0, true), (T0 - 1, T0, true)] {
            assert_eq!(replaces(&disk(theirs), T0, now), want, "{theirs} {now}");
        }
        assert!(replaces(&LastScan::None, T0, T0) && replaces(&LastScan::NotReadable(Why::Damaged), T0, T0));
    }

    #[test]
    fn switched_off_nothing_is_kept() {
        let p = Place::new();
        std::fs::remove_file(&p.settings).unwrap();
        assert_eq!(is_on(&p.settings), Some(false), "the default");
        let rec = p.tmop();
        rec.groups(scan(1), &some_groups());
        settle(&rec);
        removed(&rec, &["x"]);
        assert!(p.others().is_empty() && !p.list.exists());
        // Switched on, what the view has worked out already is written.
        p.switch(true);
        settle(&rec);
        assert_eq!((p.paths().len(), matches!(last_scan(&p.list, &p.settings), LastScan::Scan(_))), (2, true));
        for name in ["cleanup-candidates.json.tmp.12", "cleanup-candidates.json.tmp.a", "cleanup-candidates.json.tmp.1x", "cleanup-candidates.json.bak", "x.cleanup-candidates.json.tmp.1"] {
            std::fs::write(p.dir.join(name), "").unwrap();
        }
        p.switch(false);
        assert_eq!(last_scan(&p.list, &p.settings), LastScan::Off, "also while the file is there");
        // Another TMOP, that had it on when it started and knows no scan.
        settle(&p.tmop());
        assert!(!p.list.exists());
        assert_eq!(p.others(), ["cleanup-candidates.json.bak", "cleanup-candidates.json.tmp.1x", "cleanup-candidates.json.tmp.a", "cleanup-candidates.lock", "x.cleanup-candidates.json.tmp.1"], "only TMOP's own temporary files go");
        // Settings that cannot be read say nothing: no new list, and no word about an old one.
        p.switch(true);
        settle(&rec);
        std::fs::write(&p.settings, "{").unwrap();
        rec.compared(1, dup(&["y"]));
        settle(&rec);
        assert_eq!((is_on(&p.settings), last_scan(&p.list, &p.settings)), (None, LastScan::NotReadable(Why::Settings)));
        assert_eq!(p.now().categories[3].state, State::NotCompared);
        removed(&rec, &["d/a.zip"]);
        assert_eq!(p.paths(), ["d/setup.exe"]);
    }

    #[test]
    fn the_app_keeps_its_list_beside_its_settings_and_a_test_writes_nothing() {
        assert_eq!(places(false), Some((default_path(), crate::settings::default_path())));
        assert!(Recorder::default().files.is_none());
    }

    /// What is written is what the scan says of itself.
    #[test]
    fn a_scan_is_taken_from_its_progress() {
        let started = Instant::now();
        let p = ScanProgress { finished: true, finished_at: Some(at(T0)), started: Some(started), denied: 7, ..Default::default() };
        assert_eq!(Scan::of(&p, 3, Path::new("r")), Some(Scan { gen: 3, started, finished: at(T0), root: "r".into(), folders_not_read: 7 }));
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
