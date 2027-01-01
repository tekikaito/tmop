//! The history's files: the writer lock (rule 90), appending, deleting, the range read and the
//! writer thread. The decisions are the pure functions of [`super`] and [`super::format`]; this
//! file does the file system calls around them.
//!
//! Cost: the UI thread never touches these files (it only reads the status, and an off switch
//! sets a flag). The sampler thread adds each sample to the minute being summed up (a few map
//! updates, no disk access) and, once a minute, sends the row over a channel, which does not
//! block. The writer thread checks its lock, appends one line of about 200 bytes a minute, lists
//! the folder (at most a few hundred files) and deletes what rule 89 says.

use super::format::{decode_counted, decode_file, encode, HEADER, MAX_LINE};
use super::{day_of, effective_enabled, may_append, parse_file_name, plan_prune, select, Aggregator, ClockGuard, Config, Day, DayFile, Row, Why, MAX_FILE, MAX_TOTAL};
use crate::metrics::Snapshot;
use crate::platform::open_regular;
use crate::process::ProcessRow;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The lock file in the history folder (rule 90).
pub const LOCK_FILE: &str = "writer.lock";
/// Names the writer holding [`LOCK_FILE`]: a token of its own, written when it takes the lock.
/// A writer that finds another token there (or none) no longer holds the lock of this folder.
pub const ID_FILE: &str = "writer.id";
/// Left by switching the history off in Settings (rule 89); while it is there, nothing is
/// written, whatever the settings file says (an older TMOP drops the `history` key when it
/// saves, and the newer one would read the default, on).
pub const OFF_MARKER: &str = "history-off";
/// How often a TMOP that is not the writer tries again to become it.
pub const RETRY: Duration = Duration::from_secs(60);
/// How often a TMOP with the history off deletes files that are too old.
pub const OFF_PRUNE: Duration = Duration::from_secs(3600);

/// Whether this TMOP writes the history (rule 90).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Role {
    /// It holds the lock: it writes and deletes old files.
    Writer,
    /// Another TMOP holds it: this one writes nothing.
    Other,
    /// The lock could not be taken for another reason (a file system without locks, no access):
    /// nobody is known to write, and this one does not either.
    Failed(String),
}

/// The role a lock attempt gives (rule 90). Pure: only a lock held means writing.
pub fn role_of(attempt: Result<(), TryLockError>) -> Role {
    match attempt {
        Ok(()) => Role::Writer,
        Err(TryLockError::WouldBlock) => Role::Other,
        Err(TryLockError::Error(e)) => Role::Failed(e.to_string()),
    }
}

/// What became of a row given to [`Store::append`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Append {
    Written,
    /// Another TMOP writes (or the lock failed): nothing was written.
    NotWriter,
    /// Its minute is not later than the last one in its day file (rule 87): left out.
    Duplicate,
    /// The day file is full (rule 89), or nothing could be freed.
    Full,
}

/// The size limits (rule 89); smaller ones in tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_file: u64,
    pub max_total: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_file: MAX_FILE, max_total: MAX_TOTAL }
    }
}

/// The history folder of one TMOP: the lock it may hold, and the files.
#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    /// The open lock file while this TMOP is the writer; the lock goes with it.
    lock: Option<File>,
    /// This store's token in [`ID_FILE`] while it is the writer.
    token: String,
    limits: Limits,
    /// The newest minute known to be in one day file: (day, start).
    last: Option<(Day, i64)>,
    /// A file was deleted for size since the start or the last Delete history.
    size_limited: bool,
    /// The last day file that could not be deleted, and why; until it is gone.
    undeleted: Option<(PathBuf, String)>,
    /// Deletes a day file; another function only in tests (a file that cannot be deleted).
    remove: fn(&Path) -> std::io::Result<()>,
}

/// The day files in `dir` (other names are left out, and so left alone), with their paths.
pub fn list(dir: &Path) -> Vec<(DayFile, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.filter_map(|e| e.ok())
        .filter_map(|e| {
            let day = parse_file_name(e.file_name().to_str()?)?;
            let md = e.metadata().ok().filter(|m| m.is_file())?;
            Some((DayFile { day, size: md.len() }, e.path()))
        })
        .collect()
}

/// What the day files in `dir` take on disk together.
pub fn size(dir: &Path) -> u64 {
    list(dir).iter().fold(0u64, |t, (f, _)| t.saturating_add(f.size))
}

/// Whether the off marker is in `dir`.
pub fn off_marked(dir: &Path) -> bool {
    dir.join(OFF_MARKER).is_file()
}

/// Leaves (`off`) or removes the off marker.
pub fn set_off_marker(dir: &Path, off: bool) -> std::io::Result<()> {
    let path = dir.join(OFF_MARKER);
    if off {
        std::fs::create_dir_all(dir)?;
        std::fs::write(path, "The TMOP history was switched off in Settings; switching it on there removes this file.\n")
    } else {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// The newest start of a row in `path`; `None` without a file or a row that reads.
fn last_start(path: &Path) -> Option<i64> {
    let mut bytes = Vec::new();
    open_regular(path).and_then(|f| f.take(MAX_FILE + MAX_LINE as u64).read_to_end(&mut bytes)).ok()?;
    decode_file(&bytes).iter().map(|r| r.start).max()
}

fn new_token() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{}-{nanos}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self::with_limits(dir, Limits::default())
    }

    pub fn with_limits(dir: PathBuf, limits: Limits) -> Self {
        Self { dir, lock: None, token: new_token(), limits, last: None, size_limited: false, undeleted: None, remove: |p| std::fs::remove_file(p) }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn is_writer(&self) -> bool {
        self.lock.is_some()
    }

    /// A file was deleted for size (rule 89) since the start or the last Delete history.
    pub fn size_limited(&self) -> bool {
        self.size_limited
    }

    /// The day file that could not be deleted, while it is there: its name and the reason.
    pub fn undeleted(&self) -> Option<Problem> {
        self.undeleted.as_ref().map(|(p, e)| Problem::NotDeleted { file: p.file_name().unwrap_or_default().to_string_lossy().into_owned(), error: e.clone() })
    }

    /// Whether the lock this store holds is still the lock of its folder: the lock file is
    /// there and the id file names this store (rule 90). False after the folder was deleted,
    /// moved, or made again by another TMOP.
    fn still_ours(&self) -> bool {
        self.dir.join(LOCK_FILE).is_file() && std::fs::read_to_string(self.dir.join(ID_FILE)).is_ok_and(|t| t == self.token)
    }

    /// Tries to become (or stay) the writer (rule 90). A writer whose lock is no longer its
    /// folder's gives it up and tries again in the folder as it is now (making it again).
    pub fn try_lock(&mut self) -> Role {
        if self.lock.is_some() {
            if self.still_ours() {
                return Role::Writer;
            }
            self.unlock();
        }
        let file = std::fs::create_dir_all(&self.dir).and_then(|_| OpenOptions::new().read(true).write(true).create(true).truncate(false).open(self.dir.join(LOCK_FILE)));
        let file = match file {
            Ok(f) => f,
            Err(e) => return Role::Failed(e.to_string()),
        };
        let role = role_of(file.try_lock());
        if role == Role::Writer {
            if let Err(e) = std::fs::write(self.dir.join(ID_FILE), &self.token) {
                return Role::Failed(e.to_string());
            }
            self.lock = Some(file);
            self.last = None;
        }
        role
    }

    /// Gives the lock up (the history was switched off, or the folder is not the one locked).
    pub fn unlock(&mut self) {
        self.lock = None;
        self.last = None;
    }

    /// Appends `row` to its day file (rule 87, 89, 90) for `today`; `keep_days` is `None` while
    /// the clock is not steady. First checks the lock; leaves out a row whose minute is not later
    /// than the last one in its file; deletes the oldest files until the line fits the total
    /// (never the file it goes to; one that cannot be deleted is passed over); refuses only when
    /// that file is full or no room could be made. A file whose last line
    /// was cut short (a crash) gets a line end first, so the cut line stays one damaged line.
    pub fn append(&mut self, row: &Row, today: Day, keep_days: Option<u32>) -> std::io::Result<Append> {
        if self.try_lock() != Role::Writer {
            return Ok(Append::NotWriter);
        }
        let day = day_of(row.start);
        let path = self.dir.join(super::file_name(day));
        if self.last.is_none_or(|(d, _)| d != day) {
            self.last = last_start(&path).map(|s| (day, s));
        }
        if self.last.is_some_and(|(_, s)| row.start <= s) {
            return Ok(Append::Duplicate);
        }
        let mut f = OpenOptions::new().read(true).append(true).create(true).open(&path)?;
        let len = f.metadata()?.len();
        let mut text = String::new();
        if len == 0 {
            text.push_str(HEADER);
            text.push('\n');
        } else {
            let mut last = [0u8];
            f.seek(SeekFrom::Start(len - 1))?;
            f.read_exact(&mut last)?;
            if last[0] != b'\n' {
                text.push('\n');
            }
        }
        text.push_str(&encode(row));
        let n = text.len() as u64;
        if text.len() > MAX_LINE + HEADER.len() + 2 || len.saturating_add(n) > self.limits.max_file {
            return Ok(Append::Full);
        }
        self.prune_within(today, keep_days, self.limits.max_total.saturating_sub(n), Some(day));
        if !may_append(len, size(&self.dir), n, self.limits.max_file, self.limits.max_total) {
            return Ok(Append::Full);
        }
        f.write_all(text.as_bytes())?;
        self.last = Some((day, row.start));
        Ok(Append::Written)
    }

    /// Deletes what rule 89 says for `today` (by age only with `keep_days`); only the writer
    /// deletes by age or size.
    pub fn prune(&mut self, today: Day, keep_days: Option<u32>) {
        if self.try_lock() == Role::Writer {
            self.prune_within(today, keep_days, self.limits.max_total, None);
        }
    }

    /// Deletes what [`plan_prune`] says. A file that cannot be deleted (held open by another
    /// program, no access) is noted and passed over, and the plan is made again without it, so
    /// the next oldest makes the room instead.
    fn prune_within(&mut self, today: Day, keep_days: Option<u32>, max_total: u64, target: Option<Day>) {
        let mut spared: Vec<Day> = target.into_iter().collect();
        loop {
            let files = list(&self.dir);
            let days: Vec<DayFile> = files.iter().map(|(f, _)| *f).collect();
            let mut failed = false;
            for (day, why) in plan_prune(&days, today, keep_days, max_total, &spared) {
                let Some((_, path)) = files.iter().find(|(f, _)| f.day == day) else { continue };
                match (self.remove)(path) {
                    Ok(()) => self.size_limited |= why == Why::Size,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        self.undeleted = Some((path.clone(), e.to_string()));
                        spared.push(day);
                        failed = true;
                    }
                }
            }
            if !failed {
                break;
            }
        }
        if self.undeleted.as_ref().is_some_and(|(p, _)| !p.exists()) {
            self.undeleted = None;
        }
    }

    /// Deletes every day file ("Delete history", from any TMOP). The lock, its id and the off
    /// marker stay.
    pub fn delete_all(&mut self) -> std::io::Result<()> {
        self.size_limited = false;
        self.last = None;
        let mut first_error = None;
        for (_, path) in list(&self.dir) {
            if let Err(e) = (self.remove)(&path) {
                first_error.get_or_insert(e);
            }
        }
        first_error.map_or(Ok(()), Err)
    }
}

/// The rows starting in `from..to` (seconds since 1970, UTC) in the history folder `dir`,
/// oldest first, one per minute (rule 87). Reads while a TMOP writes: a line still being written
/// is left out (rule 88), and so is a file that does not read. Runs on the caller's thread: call
/// it off the UI thread for a long range (about 300 kB a day).
pub fn read_range_in(dir: &Path, from: i64, to: i64) -> Vec<Row> {
    read_report_in(dir, from, to).map(|r| r.rows).unwrap_or_default()
}

/// What [`read_report_in`] read, and what it could not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RangeReport {
    /// The history folder is there.
    pub folder: bool,
    /// As [`read_range_in`] gives them.
    pub rows: Vec<Row>,
    /// Day files of the range that could not be read, or only in part.
    pub files_not_read: u32,
    /// Those of them left out because the newer files reached the total ([`MAX_TOTAL`]).
    pub files_over_total: u32,
    /// Damaged lines in the day files of the range (rule 88); their time is not known.
    pub damaged_lines: u32,
}

/// [`read_range_in`] with what could not be read, so that "no rows" is not mistaken for "not read".
/// The error is that of listing the folder; a folder that is not there is no error.
/// Together the files are read up to [`MAX_TOTAL`], the most TMOP keeps (64 MB; 91 usual days take
/// about 27 MB): the newest first, the rest counted.
pub fn read_report_in(dir: &Path, from: i64, to: i64) -> std::io::Result<RangeReport> {
    read_report_with(dir, from, to, MAX_TOTAL, &|| false).map(Option::unwrap_or_default)
}

/// [`read_report_in`] with another total; `stop` is asked before each file, and once it says yes the
/// answer is `None`.
pub fn read_report_with(dir: &Path, from: i64, to: i64, total: u64, stop: &dyn Fn() -> bool) -> std::io::Result<Option<RangeReport>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Some(RangeReport::default())),
        Err(e) => return Err(e),
    };
    let days = super::days_for_range(from, to);
    let mut out = RangeReport { folder: true, ..Default::default() };
    let mut files: Vec<(Day, PathBuf)> = Vec::new();
    for e in entries {
        let e = e?;
        let name = e.file_name();
        if let Some(day) = name.to_str().and_then(parse_file_name).filter(|d| days.contains(d)) {
            files.push((day, e.path()));
        }
    }
    files.sort_by_key(|(d, _)| std::cmp::Reverse(*d));
    // A file larger than any TMOP writes is read only as far as that.
    let most = MAX_FILE + MAX_LINE as u64;
    let mut left = total;
    let mut by_file: Vec<Vec<Row>> = Vec::new();
    for (_, path) in files {
        if stop() {
            return Ok(None);
        }
        if out.files_over_total > 0 {
            out.files_over_total += 1;
            continue;
        }
        let mut bytes = Vec::new();
        match open_regular(&path).and_then(|f| f.take(most.min(left.saturating_add(1))).read_to_end(&mut bytes)) {
            Ok(n) if n as u64 > left => out.files_over_total += 1,
            Ok(n) => {
                left -= n as u64;
                let (mut r, damaged) = decode_counted(&bytes);
                r.retain(|r| r.start >= from && r.start < to);
                by_file.push(r);
                out.damaged_lines = out.damaged_lines.saturating_add(damaged);
                out.files_not_read += u32::from(n as u64 >= most);
            }
            Err(_) => out.files_not_read += 1,
        }
    }
    out.files_not_read += out.files_over_total;
    // In file order, oldest first, as `select` wants them.
    out.rows = select(by_file.into_iter().rev().flatten().collect(), from, to);
    Ok(Some(out))
}

/// [`read_range_in`] for TMOP's own history folder ([`super::default_dir`]).
pub fn read_range(from: i64, to: i64) -> Vec<Row> {
    read_range_in(&super::default_dir(), from, to)
}

/// What the writer is doing, for Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Writing {
    /// The writer thread has not looked yet.
    Starting,
    /// Switched off (in the settings or by the off marker).
    Off,
    /// This TMOP writes.
    Writing,
    /// Another TMOP writes; this one does not.
    OtherTmop,
    /// Writing failed; the reason.
    Failed(NotWritten),
}

/// Why nothing is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotWritten {
    /// The writer thread did not start.
    NoThread,
    /// The size limit is reached.
    Full,
    /// What the system said.
    System(String),
}

/// What went wrong beside the writing, with what the system said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Switching on could not be saved.
    OnNotSaved(String),
    /// Switching off could not be saved: it may be on again after a restart.
    OffNotSaved(String),
    /// Not every file could be deleted when all of them should be.
    NotEmptied(String),
    /// A file that is too old is still there.
    NotDeleted { file: String, error: String },
}

/// The history as Settings shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub writing: Writing,
    /// What the day files take on disk.
    pub bytes: u64,
    pub dir: PathBuf,
    /// The rows this TMOP wrote since it started.
    pub rows_written: u64,
    /// The rows this TMOP had but did not write: another TMOP writes, the minute was in the
    /// file already, the day file is full, or writing failed.
    pub rows_dropped: u64,
    /// Something the user should know that does not stop the writing (or the being off): the off
    /// marker could not be written or removed, or a file could not be deleted.
    pub problem: Option<Problem>,
    /// The size limit, not the days to keep, deleted files (rule 89).
    pub size_limited: bool,
}

enum Cmd {
    Row(Box<Row>),
    Delete,
    /// The settings changed.
    Wake,
    /// The user switched the history on (`true`) or off in Settings: removes or leaves the marker.
    UserSwitch(bool),
    Stop,
}

/// The off marker as this TMOP knows it (rule 89). Pure: the caller looks at the disk.
#[derive(Clone, Copy, Debug, Default)]
struct OffSwitch {
    /// The marker is there, or is being left: the history is off whatever the settings say.
    off: bool,
    /// Switches by the user that the writer thread has not brought to the disk yet.
    pending: u32,
}

impl OffSwitch {
    /// The user flipped the switch in this TMOP.
    fn user(&mut self, on: bool) {
        self.off = !on;
        self.pending += 1;
    }

    /// The writer thread left or removed the marker for one [`OffSwitch::user`].
    fn done(&mut self) {
        self.pending = self.pending.saturating_sub(1);
    }

    /// The writer thread looked at the disk. A marker found there (another TMOP left it) switches
    /// off, except while a switch of this TMOP waits: the disk is behind the user then. A marker
    /// that is gone switches nothing on: only the user of this TMOP does.
    fn seen(&mut self, marker: bool) {
        self.off |= marker && self.pending == 0;
    }
}

struct Shared {
    config: Mutex<Config>,
    switch: Mutex<OffSwitch>,
    status: Mutex<Status>,
    agg: Mutex<Aggregator>,
    /// Look for games ([`Handle::watch_games`]).
    games: AtomicBool,
    /// See [`Handle::games_changed`].
    games_changed: AtomicU64,
}

impl Shared {
    fn enabled(&self) -> bool {
        effective_enabled(lock(&self.config).enabled, lock(&self.switch).off)
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Seconds since 1970 on the wall clock.
fn now_unix() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

/// The running history: the sampler hook, the writer thread and its status.
pub struct Handle {
    tx: Sender<Cmd>,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Handle {
    /// Starts the writer thread for TMOP's own folder. With the off marker there, `settings` is
    /// switched off, so Settings shows what is so.
    pub fn start(settings: &mut crate::settings::History) -> Self {
        Self::start_for(super::default_dir(), settings, RETRY)
    }

    fn start_for(dir: PathBuf, settings: &mut crate::settings::History, retry: Duration) -> Self {
        let h = Self::start_in(dir, Config::from_settings(settings), retry);
        h.sync(settings);
        h
    }

    /// Starts the writer thread for `dir`; a TMOP that is not the writer tries again every `retry`.
    /// Looks for the off marker first (one file check), so the history never runs while it is there.
    pub fn start_in(dir: PathBuf, config: Config, retry: Duration) -> Self {
        Self::start_with(dir, config, retry, ClockGuard::default())
    }

    fn start_with(dir: PathBuf, config: Config, retry: Duration, guard: ClockGuard) -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            config: Mutex::new(config),
            switch: Mutex::new(OffSwitch { off: off_marked(&dir), pending: 0 }),
            status: Mutex::new(Status { writing: Writing::Starting, bytes: 0, dir: dir.clone(), rows_written: 0, rows_dropped: 0, problem: None, size_limited: false }),
            agg: Mutex::new(Aggregator::default()),
            games: AtomicBool::new(false),
            games_changed: AtomicU64::new(0),
        });
        let s = shared.clone();
        let thread = std::thread::Builder::new().name("tmop-history".into()).spawn(move || run(Store::new(dir), rx, &s, retry, guard)).ok();
        if thread.is_none() {
            lock(&shared.status).writing = Writing::Failed(NotWritten::NoThread);
        }
        Self { tx, shared, thread }
    }

    /// Whether the off marker was found or left: Settings shows the switch off then.
    pub fn off_marked(&self) -> bool {
        lock(&self.shared.switch).off
    }

    /// Brings the settings and the history together; cheap when nothing changed (call it every
    /// frame). An off marker, also one another TMOP left since, switches `settings` off; the
    /// history then takes the settings. Returns whether `settings` changed (and should be saved).
    pub fn sync(&self, settings: &mut crate::settings::History) -> bool {
        let changed = settings.enabled && self.off_marked();
        settings.enabled &= !changed;
        self.set_config(Config::from_settings(settings));
        changed
    }

    /// The sampler hook: sums each sample into the current minute and hands a finished row to
    /// the writer thread. Never touches the disk and never waits on the writer.
    pub fn hook(&self) -> impl Fn(&Snapshot, &[ProcessRow]) + Send + 'static {
        self.hook_with(now_unix)
    }

    /// [`Handle::hook`] with the wall clock `clock` (seconds since 1970).
    fn hook_with(&self, clock: impl Fn() -> i64 + Send + 'static) -> impl Fn(&Snapshot, &[ProcessRow]) + Send + 'static {
        let (tx, shared) = (self.tx.clone(), self.shared.clone());
        move |snap, procs| {
            let enabled = shared.enabled();
            let mut agg = lock(&shared.agg);
            if !enabled {
                agg.clear();
                return;
            }
            let front = if shared.games.load(Ordering::Relaxed) {
                crate::platform::fullscreen_app()
            } else {
                agg.forget_games();
                None
            };
            if let Some(row) = agg.push_with(clock(), snap, procs, front) {
                drop(agg);
                let _ = tx.send(Cmd::Row(Box::new(row)));
            }
        }
    }

    fn set_config(&self, config: Config) {
        let mut c = lock(&self.shared.config);
        if *c != config {
            *c = config;
            drop(c);
            let _ = self.tx.send(Cmd::Wake);
        }
    }

    /// The user switched the history on or off in Settings: the off marker is removed or left
    /// (on the writer thread); the history follows at once.
    pub fn user_switched(&self, on: bool) {
        lock(&self.shared.switch).user(on);
        let _ = self.tx.send(Cmd::UserSwitch(on));
    }

    /// Deletes the history's day files, on the writer thread.
    pub fn delete(&self) {
        let _ = self.tx.send(Cmd::Delete);
    }

    /// Whether the rows say what was played ([`crate::games`]); off at first. Off, the window in front is not looked at.
    pub fn watch_games(&self, on: bool) {
        self.shared.games.store(on, Ordering::Relaxed);
    }

    /// Goes up each time the files may say something else about games: after a minute of play was written, and after the
    /// history was deleted.
    pub fn games_changed(&self) -> u64 {
        self.shared.games_changed.load(Ordering::Acquire)
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.status).clone()
    }

    #[cfg(test)]
    fn send_row(&self, row: Row) {
        let _ = self.tx.send(Cmd::Row(Box::new(row)));
    }

    /// Stops the writer thread and waits for it (tests; TMOP itself only drops the handle).
    pub fn stop_and_wait(mut self) {
        let _ = self.tx.send(Cmd::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
    }
}

/// The writer thread: waits for rows, settings changes and deletes; tries for the lock while it
/// is not the writer; with the history off, still deletes old files once an hour.
fn run(mut store: Store, rx: Receiver<Cmd>, shared: &Shared, retry: Duration, mut guard: ClockGuard) {
    let started = Instant::now();
    let (mut written, mut dropped) = (0u64, 0u64);
    // Why the last row was not written; the last trouble with the off marker; with Delete history.
    let (mut error, mut marker_error, mut delete_error) = (None::<NotWritten>, None::<Problem>, None::<Problem>);
    let mut role = Role::Other;
    let mut first = true;
    let mut off_pruned: Option<Instant> = None;
    loop {
        let cmd = if first {
            first = false;
            None
        } else {
            match rx.recv_timeout(retry) {
                Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
            }
        };
        let today = day_of(now_unix());
        let keep_days = lock(&shared.config).keep_days;
        let keep = guard.look(started.elapsed().as_secs_f64(), today).then_some(keep_days);
        if let Some(Cmd::UserSwitch(on)) = &cmd {
            marker_error = set_off_marker(store.dir(), !on).err().map(|e| match on {
                true => Problem::OnNotSaved(e.to_string()),
                false => Problem::OffNotSaved(e.to_string()),
            });
            lock(&shared.switch).done();
        }
        // Another TMOP may have switched the history off since the last look.
        let marker = off_marked(store.dir());
        lock(&shared.switch).seen(marker);
        let games = matches!(&cmd, Some(Cmd::Delete)) || matches!(&cmd, Some(Cmd::Row(r)) if r.game.is_some());
        match cmd {
            Some(Cmd::Row(row)) if shared.enabled() => match store.append(&row, today, keep) {
                Ok(Append::Written) => {
                    written += 1;
                    error = None;
                }
                Ok(Append::NotWriter | Append::Duplicate) => dropped += 1,
                Ok(Append::Full) => {
                    dropped += 1;
                    error = Some(NotWritten::Full);
                }
                Err(e) => {
                    dropped += 1;
                    error = Some(NotWritten::System(e.to_string()));
                }
            },
            Some(Cmd::Delete) => delete_error = store.delete_all().err().map(|e| Problem::NotEmptied(e.to_string())),
            _ => {}
        }
        if games {
            shared.games_changed.fetch_add(1, Ordering::Release);
        }
        let enabled = shared.enabled();
        if enabled {
            role = store.try_lock();
            store.prune(today, keep);
        } else {
            store.unlock();
            // Off: no rows, but what exists still ages out (rule 89), once the clock is steady and
            // at most once an hour, holding the lock only for that.
            if keep.is_some() && off_pruned.is_none_or(|t| t.elapsed() >= OFF_PRUNE) && !list(store.dir()).is_empty() {
                off_pruned = Some(Instant::now());
                store.prune(today, keep);
                store.unlock();
            }
        }
        let writing = match (&role, &error) {
            _ if !enabled => Writing::Off,
            (Role::Writer, Some(e)) => Writing::Failed(e.clone()),
            (Role::Writer, None) => Writing::Writing,
            (Role::Other, _) => Writing::OtherTmop,
            (Role::Failed(e), _) => Writing::Failed(NotWritten::System(e.clone())),
        };
        let bytes = size(store.dir());
        let mut st = lock(&shared.status);
        st.writing = writing;
        st.bytes = bytes;
        st.rows_written = written;
        st.rows_dropped = dropped;
        st.problem = marker_error.clone().or_else(|| delete_error.clone()).or_else(|| store.undeleted());
        st.size_limited = store.size_limited();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    const T0: i64 = 1_766_620_800; // 2025-12-25 00:00:00 UTC, a made-up time
    const TODAY: Day = 20_447; // its day
    const KEEP: Option<u32> = Some(14);

    /// A scratch folder of this test alone.
    fn scratch(tag: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("tmop-history-{}-{tag}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_files_together_are_read_up_to_a_total_the_newest_first() {
        let dir = crate::testenv::TempDir::new("history-total");
        let text = |t: i64| format!("{HEADER}\n{}", encode(&row(t, 1.0)));
        for d in 0..4 {
            std::fs::write(dir.join(super::super::file_name(TODAY - d)), text(T0 - d * 86_400)).unwrap();
        }
        let one = text(T0).len() as u64;
        let read = |total| read_report_with(&dir, T0 - 10 * 86_400, T0 + 60, total, &|| false).unwrap().unwrap();
        let all = read(MAX_TOTAL);
        assert_eq!((all.rows.len(), all.files_not_read, all.files_over_total), (4, 0, 0));
        assert_eq!(all.rows[0].start, T0 - 3 * 86_400, "oldest first");
        assert_eq!(read(4 * one).rows.len(), 4, "up to the total");
        let some = read(3 * one - 1);
        assert_eq!((some.rows.iter().map(|r| r.start).collect::<Vec<_>>(), some.files_not_read, some.files_over_total), (vec![T0 - 86_400, T0], 2, 2));
        // Stopped between two files.
        let asked = std::cell::Cell::new(0);
        let stop = || {
            asked.set(asked.get() + 1);
            asked.get() > 2
        };
        assert_eq!(read_report_with(&dir, T0 - 10 * 86_400, T0 + 60, MAX_TOTAL, &stop).unwrap(), None);
        assert_eq!(asked.get(), 3);
        // The longest range of usual days stays far below.
        const { assert!(91 * 300_000 * 2 < MAX_TOTAL) };
    }

    /// Of a day file larger than TMOP writes only the first part is read, and that is said.
    #[test]
    fn a_day_file_cut_at_its_limit_is_not_read_in_full() {
        let dir = crate::testenv::TempDir::new("history-cut");
        let path = dir.join(super::super::file_name(TODAY));
        let most = MAX_FILE + MAX_LINE as u64;
        for (len, not_read) in [(most - 1, 0), (most, 1), (most + 5000, 1)] {
            std::fs::write(&path, format!("{HEADER}\n{}", encode(&row(T0, 1.0)))).unwrap();
            std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(len).unwrap();
            let r = read_report_in(&dir, T0, T0 + 60).unwrap();
            assert_eq!((r.rows.len(), r.files_not_read), (1, not_read), "{len} bytes");
        }
    }

    #[test]
    fn a_range_report_says_what_was_not_read() {
        let dir = crate::testenv::TempDir::new("history-report");
        let read = |d: &Path| read_report_in(d, T0, T0 + 86_400).unwrap();
        assert_eq!(read(&dir.join("none")), RangeReport::default(), "no folder is no error");
        assert_eq!(read(&dir), RangeReport { folder: true, ..Default::default() });
        // A good line, a damaged one, a comment and one still being written.
        let good = encode(&row(T0, 1.0));
        std::fs::write(dir.join(super::super::file_name(TODAY)), format!("{HEADER}\n{good}{}\n\n{}", good.trim_end().replace("60", "61"), &good[..20])).unwrap();
        // The day before is not of the range.
        std::fs::write(dir.join(super::super::file_name(TODAY - 1)), "junk\n").unwrap();
        let r = read(&dir);
        assert_eq!((r.rows.len(), r.damaged_lines, r.files_not_read), (1, 1, 0));
        // A day file that cannot be read as a file.
        std::fs::remove_file(dir.join(super::super::file_name(TODAY))).unwrap();
        std::fs::create_dir(dir.join(super::super::file_name(TODAY))).unwrap();
        assert_eq!((read(&dir).rows.len(), read(&dir).files_not_read), (0, 1));
        // The folder itself.
        std::fs::write(dir.join("file"), "x").unwrap();
        assert!(read_report_in(&dir.join("file"), T0, T0 + 60).is_err());
    }

    fn row(start: i64, cpu: f32) -> Row {
        Row { start, span_secs: 60, samples: 60, cpu_avg_pct: Some(cpu), ..Default::default() }
    }

    fn add(s: &mut Store, r: &Row) -> Append {
        s.append(r, TODAY, KEEP).unwrap()
    }

    /// Waits for what the writer thread reports, with a generous limit.
    fn wait_for(h: &Handle, what: &str, mut done: impl FnMut(&Status) -> bool) -> Status {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            let s = h.status();
            if done(&s) {
                return s;
            }
            assert!(Instant::now() < until, "{what}: {s:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_role_follows_the_lock() {
        assert_eq!(role_of(Ok(())), Role::Writer);
        assert_eq!(role_of(Err(TryLockError::WouldBlock)), Role::Other);
        assert!(matches!(role_of(Err(TryLockError::Error(std::io::Error::other("no locks here")))), Role::Failed(e) if e.contains("no locks")));
    }

    /// Rule 90 on the files: the first store writes, a second on the same folder neither writes
    /// nor deletes, and takes over once the first is gone.
    #[test]
    fn only_one_store_writes() {
        let dir = scratch("one-writer");
        let mut a = Store::new(dir.clone());
        let mut b = Store::new(dir.clone());
        assert_eq!(a.try_lock(), Role::Writer);
        assert_eq!(a.try_lock(), Role::Writer, "a writer stays one");
        assert_eq!(b.try_lock(), Role::Other);
        assert_eq!(add(&mut a, &row(T0, 1.0)), Append::Written);
        assert_eq!(add(&mut b, &row(T0 + 60, 2.0)), Append::NotWriter, "the second writes nothing");
        assert_eq!(add(&mut a, &row(T0 - 30 * 86_400, 3.0)), Append::Written);
        b.prune(TODAY, KEEP);
        assert_eq!(list(&dir).len(), 2, "the second deletes nothing");
        drop(a);
        assert_eq!(b.try_lock(), Role::Writer, "the lock went with the first");
        assert_eq!(add(&mut b, &row(T0 + 60, 2.0)), Append::Written);
        b.prune(TODAY, KEEP);
        let got: Vec<i64> = read_range_in(&dir, i64::MIN, i64::MAX).iter().map(|r| r.start).collect();
        assert_eq!(got, [T0, T0 + 60]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 90 when the folder is deleted while a writer runs: a second TMOP that makes it again
    /// becomes the writer, and the first notices before its next write and stops being one, so
    /// there are never two; once the second is gone, the first takes over again.
    #[test]
    fn a_deleted_folder_never_makes_two_writers() {
        let dir = scratch("deleted");
        let mut a = Store::new(dir.clone());
        assert_eq!(a.try_lock(), Role::Writer);
        assert_eq!(add(&mut a, &row(T0, 1.0)), Append::Written);
        std::fs::remove_dir_all(&dir).expect("the folder can be deleted while the lock is held");
        let mut b = Store::new(dir.clone());
        assert_eq!(b.try_lock(), Role::Writer, "the second makes the folder and its lock again");
        assert_eq!(add(&mut a, &row(T0 + 60, 2.0)), Append::NotWriter, "the first sees the lock is not its folder's");
        assert!(!a.is_writer());
        assert_eq!(a.try_lock(), Role::Other);
        assert_eq!(add(&mut b, &row(T0 + 120, 3.0)), Append::Written);
        a.prune(TODAY, Some(0));
        assert_eq!(read_range_in(&dir, i64::MIN, i64::MAX).len(), 1, "only the second wrote, the first deleted nothing");
        drop(b);
        assert_eq!(add(&mut a, &row(T0 + 180, 4.0)), Append::Written, "the first takes over when the second is gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 90: a writer whose folder vanished, with no other TMOP, makes it again and goes on.
    #[test]
    fn a_writer_recovers_from_a_deleted_folder() {
        let dir = scratch("recover");
        let mut a = Store::new(dir.clone());
        assert_eq!(add(&mut a, &row(T0, 1.0)), Append::Written);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(add(&mut a, &row(T0 + 60, 2.0)), Append::Written);
        assert!(dir.join(LOCK_FILE).is_file() && dir.join(ID_FILE).is_file());
        // Moved away: the same. (Windows does not move a folder with a file open in it.)
        let moved = dir.with_extension("moved");
        let _ = std::fs::remove_dir_all(&moved);
        if std::fs::rename(&dir, &moved).is_ok() {
            assert_eq!(add(&mut a, &row(T0 + 120, 3.0)), Append::Written);
            assert_eq!(read_range_in(&dir, i64::MIN, i64::MAX).len(), 1, "the new folder has only the new row");
            let mut c = Store::new(moved.clone());
            assert_eq!(c.try_lock(), Role::Writer, "the moved folder's lock is free");
        }
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&moved);
    }

    #[test]
    fn rows_go_to_their_day_file_and_read_back_by_range() {
        let dir = scratch("range");
        let mut s = Store::new(dir.clone());
        for (i, start) in [T0 - 60, T0, T0 + 60, T0 + 86_400].into_iter().enumerate() {
            assert_eq!(add(&mut s, &row(start, i as f32)), Append::Written);
        }
        let mut names: Vec<String> = list(&dir).iter().map(|(_, p)| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["2025-12-24.tmh", "2025-12-25.tmh", "2025-12-26.tmh"]);
        let text = std::fs::read_to_string(dir.join("2025-12-25.tmh")).unwrap();
        assert!(text.starts_with("# tmop-history 2\n") && text.lines().count() == 3, "{text}");
        let starts = |from, to| read_range_in(&dir, from, to).iter().map(|r| r.start).collect::<Vec<_>>();
        assert_eq!(starts(T0, T0 + 120), [T0, T0 + 60]);
        assert_eq!(starts(T0 - 3600, T0 + 1), [T0 - 60, T0]);
        assert_eq!(starts(T0, T0), Vec::<i64>::new());
        assert_eq!(starts(i64::MIN, i64::MAX), [T0 - 60, T0, T0 + 60, T0 + 86_400]);
        assert!(read_range_in(&dir.join("missing"), i64::MIN, i64::MAX).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 87: a minute not later than the last one in its day file is left out, also for a
    /// new writer that takes over (it reads the file); the range read gives one row per minute.
    #[test]
    fn no_minute_is_written_twice() {
        let dir = scratch("dup");
        let mut a = Store::new(dir.clone());
        assert_eq!(add(&mut a, &row(T0 + 120, 1.0)), Append::Written);
        assert_eq!(add(&mut a, &row(T0 + 120, 2.0)), Append::Duplicate);
        assert_eq!(add(&mut a, &row(T0 + 60, 2.0)), Append::Duplicate, "a clock corrected back across a minute");
        assert_eq!(add(&mut a, &row(T0 - 86_400, 2.0)), Append::Written, "another day's file has its own last minute");
        drop(a);
        let mut b = Store::new(dir.clone());
        assert_eq!(add(&mut b, &row(T0 + 120, 3.0)), Append::Duplicate, "the new writer read the file");
        assert_eq!(add(&mut b, &row(T0 + 180, 3.0)), Append::Written);
        // Two copies of a minute that got into a file anyway: the later one is read.
        let path = dir.join("2025-12-25.tmh");
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(encode(&row(T0 + 180, 9.0)).as_bytes()).unwrap();
        let rows = read_range_in(&dir, T0, T0 + 3600);
        assert_eq!(rows.iter().map(|r| (r.start, r.cpu_avg_pct)).collect::<Vec<_>>(), [(T0 + 120, Some(1.0)), (T0 + 180, Some(9.0))]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 88 on disk: a crash cut the last line; the next row starts a new line and reads,
    /// a damaged file and a file of another name do not stop the read.
    #[test]
    fn a_cut_line_on_disk_costs_only_itself() {
        let dir = scratch("cut");
        let mut s = Store::new(dir.clone());
        assert_eq!(add(&mut s, &row(T0, 1.0)), Append::Written);
        let path = dir.join("2025-12-25.tmh");
        let line = encode(&row(T0 + 60, 2.0));
        OpenOptions::new().append(true).open(&path).unwrap().write_all(&line.as_bytes()[..20]).unwrap();
        // A reader while the line is half there sees the rows before it.
        assert_eq!(read_range_in(&dir, T0, T0 + 3600).len(), 1);
        assert_eq!(add(&mut s, &row(T0 + 120, 3.0)), Append::Written);
        let got: Vec<i64> = read_range_in(&dir, T0, T0 + 3600).iter().map(|r| r.start).collect();
        assert_eq!(got, [T0, T0 + 120]);
        std::fs::write(dir.join("2025-12-24.tmh"), [0xffu8; 300]).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        std::fs::create_dir_all(dir.join("2025-12-23.tmh")).unwrap();
        assert_eq!(read_range_in(&dir, i64::MIN, i64::MAX).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 89 on disk: old files go (not while the clock is not steady), other files stay, a
    /// full day file takes no more rows, and Delete history deletes only day files.
    #[test]
    fn old_files_go_and_the_day_limit_holds() {
        let dir = scratch("prune");
        let mut s = Store::new(dir.clone());
        for age in [0, 1, 14, 15, 30] {
            assert_eq!(s.append(&row(T0 - age * 86_400, 1.0), TODAY, None).unwrap(), Append::Written);
        }
        std::fs::write(dir.join("keep-me.txt"), "x").unwrap();
        s.prune(TODAY + 4000, None);
        assert_eq!(list(&dir).len(), 5, "no clock to trust: nothing goes by age");
        s.prune(TODAY, KEEP);
        let mut days: Vec<i64> = list(&dir).iter().map(|(f, _)| TODAY - f.day).collect();
        days.sort();
        assert_eq!(days, [0, 1, 14]);
        assert!(dir.join("keep-me.txt").exists() && dir.join(LOCK_FILE).exists());
        assert!(!s.size_limited(), "the days decided");
        let mut small = Store::with_limits(dir.clone(), Limits { max_file: 10, max_total: MAX_TOTAL });
        drop(s);
        let len = size(&dir);
        assert_eq!(add(&mut small, &row(T0 + 60, 1.0)), Append::Full, "the day file is full");
        assert_eq!(size(&dir), len, "nothing was written");
        small.delete_all().unwrap();
        assert!(list(&dir).is_empty());
        assert!(dir.join("keep-me.txt").exists(), "Delete history deletes only day files");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 89 at the total limit: appending goes on, the oldest days go to make room, the
    /// newest rows are all kept, and the total never passes the limit.
    #[test]
    fn at_the_total_limit_the_oldest_go_and_new_rows_are_written() {
        let dir = scratch("full");
        let line = encode(&row(T0, 1.0)).len() as u64;
        // Room for about 25 rows in all, at most 10 per day file.
        let limits = Limits { max_file: HEADER.len() as u64 + 1 + 10 * line, max_total: 25 * line };
        let mut s = Store::with_limits(dir.clone(), limits);
        let mut written = Vec::new();
        for d in (0..6).rev() {
            for m in 0..8 {
                let start = T0 - d * 86_400 + m * 60;
                assert_eq!(s.append(&row(start, 1.0), TODAY, KEEP).unwrap(), Append::Written, "day -{d}, minute {m}");
                written.push(start);
                assert!(size(&dir) <= limits.max_total, "the total stays within the limit");
            }
        }
        assert!(s.size_limited(), "the size, not the days, decided");
        let kept: Vec<i64> = read_range_in(&dir, i64::MIN, i64::MAX).iter().map(|r| r.start).collect();
        assert!(kept.len() >= 16, "{kept:?}");
        assert_eq!(kept[..], written[written.len() - kept.len()..], "what is kept is the newest, without a gap");
        let mut days: Vec<i64> = list(&dir).iter().map(|(f, _)| TODAY - f.day).collect();
        days.sort();
        assert_eq!(days.first(), Some(&0), "today is always kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 89: a file that cannot be deleted costs no row: the next oldest makes the room, and
    /// it is named until it is gone. When nothing can be deleted, the row does not fit.
    #[test]
    fn a_file_that_cannot_be_deleted_does_not_stop_the_writing() {
        fn stuck(p: &Path) -> std::io::Result<()> {
            if p.ends_with("2025-12-20.tmh") {
                return Err(std::io::Error::other("held open"));
            }
            std::fs::remove_file(p)
        }
        let dir = scratch("stuck");
        let line = encode(&row(T0, 1.0)).len() as u64;
        let mut s = Store::with_limits(dir.clone(), Limits { max_file: MAX_FILE, max_total: 5 * line });
        s.remove = stuck;
        for age in [5, 4, 3] {
            assert_eq!(s.append(&row(T0 - age * 86_400, 1.0), TODAY, None).unwrap(), Append::Written);
        }
        let ages = || {
            let mut a: Vec<i64> = list(&dir).iter().map(|(f, _)| TODAY - f.day).collect();
            a.sort();
            a
        };
        // By size: the stuck day 5 stays, day 4 goes instead.
        for m in 0..2 {
            assert_eq!(s.append(&row(T0 + m * 60, 1.0), TODAY, None).unwrap(), Append::Written, "minute {m}");
        }
        assert!(size(&dir) <= 5 * line && ages().contains(&5) && !ages().contains(&4), "{:?}", ages());
        assert_eq!(s.undeleted(), Some(Problem::NotDeleted { file: "2025-12-20.tmh".into(), error: "held open".into() }));
        // By age: the stuck file is passed over, the other old one goes, the row is written.
        assert_eq!(s.append(&row(T0 + 120, 1.0), TODAY, Some(1)).unwrap(), Append::Written);
        assert_eq!(ages(), [0, 5]);
        s.remove = |p| std::fs::remove_file(p);
        s.prune(TODAY, Some(1));
        assert_eq!((ages(), s.undeleted()), (vec![0], None), "no longer held");
        s.remove = |_| Err(std::io::Error::other("held open"));
        s.limits.max_total = size(&dir);
        assert_eq!(s.append(&row(T0 + 86_400, 1.0), TODAY, None).unwrap(), Append::Full, "the room decides");
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same with a file really held open without delete sharing.
    #[cfg(windows)]
    #[test]
    fn an_old_file_held_open_does_not_stop_the_writing() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = scratch("held");
        let mut s = Store::new(dir.clone());
        assert_eq!(s.append(&row(T0 - 30 * 86_400, 1.0), TODAY, None).unwrap(), Append::Written);
        let held = OpenOptions::new().read(true).share_mode(3).open(dir.join("2025-11-25.tmh")).unwrap();
        assert_eq!(add(&mut s, &row(T0, 1.0)), Append::Written);
        assert!(s.undeleted().is_some());
        drop(held);
        assert_eq!(add(&mut s, &row(T0 + 60, 1.0)), Append::Written);
        assert_eq!((list(&dir).len(), s.undeleted()), (1, None));
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 90: the id file alone does not make the lock ours: with the lock file gone, another
    /// TMOP could lock a new one. The writer makes and takes it again before it writes.
    #[test]
    fn a_missing_lock_file_is_made_and_locked_again() {
        let dir = scratch("no-lock-file");
        let mut a = Store::new(dir.clone());
        assert_eq!(add(&mut a, &row(T0, 1.0)), Append::Written);
        std::fs::remove_file(dir.join(LOCK_FILE)).unwrap();
        assert!(dir.join(ID_FILE).is_file());
        assert_eq!(add(&mut a, &row(T0 + 60, 1.0)), Append::Written);
        assert_eq!(Store::new(dir.clone()).try_lock(), Role::Other, "the lock file is there and held");
        drop(a);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 90: a writer that cannot leave its token is none (it could not tell later whether the
    /// lock is still its own), and it keeps no lock.
    #[test]
    fn without_its_token_a_store_is_no_writer() {
        let dir = scratch("no-token");
        std::fs::create_dir_all(dir.join(ID_FILE)).unwrap();
        let mut a = Store::new(dir.clone());
        assert!(matches!(a.try_lock(), Role::Failed(_)));
        assert!(!a.is_writer());
        assert_eq!(add(&mut a, &row(T0, 1.0)), Append::NotWriter);
        std::fs::remove_dir(dir.join(ID_FILE)).unwrap();
        assert_eq!(Store::new(dir.clone()).try_lock(), Role::Writer, "the lock was given back");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The off switch: a marker found on disk switches off, one that is gone switches nothing
    /// on, and the disk does not overrule a switch that has not reached it yet.
    #[test]
    fn the_disk_never_overrules_a_waiting_switch() {
        let mut s = OffSwitch::default();
        s.seen(false);
        assert!(!s.off);
        s.seen(true);
        assert!(s.off, "another TMOP switched off");
        s.seen(false);
        assert!(s.off, "another TMOP switched on: this one stays off");
        s.user(true);
        s.seen(true);
        assert!(!s.off, "the marker is about to be removed");
        s.done();
        s.seen(false);
        assert!(!s.off);
        s.seen(true);
        assert!(s.off, "the marker is there after all");
    }

    /// Rule 89 with two TMOPs: one switches the history off, and the running writer stops, gives
    /// the lock up and shows its switch off. It stays off when the other switches on again,
    /// until it is switched on itself.
    #[test]
    fn switched_off_in_one_tmop_stops_the_other() {
        use crate::settings::History;
        let dir = scratch("off-both");
        let tick = Duration::from_millis(20);
        let (mut sa, mut sb) = (History::default(), History::default());
        let a = Handle::start_for(dir.clone(), &mut sa, tick);
        wait_for(&a, "the first writes", |s| s.writing == Writing::Writing);
        let b = Handle::start_for(dir.clone(), &mut sb, tick);
        assert!(!a.sync(&mut sa) && sa.enabled);
        sb.enabled = false;
        b.user_switched(false);
        wait_for(&a, "the first stops", |s| s.writing == Writing::Off);
        assert!(a.sync(&mut sa) && !sa.enabled, "its own switch shows off, and is to be saved");
        assert!(!a.sync(&mut sa), "once");
        a.send_row(row(now_unix() / 60 * 60, 1.0));
        assert_eq!(Store::new(dir.clone()).try_lock(), Role::Writer, "nobody holds the lock");
        sb.enabled = true;
        b.user_switched(true);
        b.sync(&mut sb);
        wait_for(&b, "the second writes", |s| s.writing == Writing::Writing);
        assert!(!off_marked(&dir));
        assert_eq!(a.status().writing, Writing::Off, "the first stays off");
        assert_eq!((a.status().rows_written, list(&dir).len()), (0, 0));
        b.stop_and_wait();
        sa.enabled = true;
        a.user_switched(true);
        a.sync(&mut sa);
        wait_for(&a, "switched on in the first itself", |s| s.writing == Writing::Writing);
        a.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Started with the off marker there, the settings are switched off too (the App shows them).
    #[test]
    fn a_start_with_the_off_marker_switches_the_settings_off() {
        let dir = scratch("start-off");
        set_off_marker(&dir, true).unwrap();
        let mut s = crate::settings::History::default();
        let h = Handle::start_for(dir.clone(), &mut s, Duration::from_millis(20));
        assert!(!s.enabled);
        h.stop_and_wait();
        set_off_marker(&dir, false).unwrap();
        let mut s = crate::settings::History::default();
        let h = Handle::start_for(dir.clone(), &mut s, Duration::from_millis(20));
        assert!(s.enabled);
        h.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An off marker that cannot be left is said, although the history is off for now.
    #[test]
    fn an_off_switch_that_cannot_be_saved_is_said() {
        let dir = scratch("no-marker");
        std::fs::create_dir_all(dir.join(OFF_MARKER)).unwrap(); // a folder of that name
        let h = Handle::start_in(dir.clone(), Config::default(), Duration::from_millis(20));
        wait_for(&h, "on", |s| s.writing == Writing::Writing);
        h.user_switched(false);
        let s = wait_for(&h, "off", |s| s.writing == Writing::Off);
        assert!(s.problem.is_some_and(|p| matches!(p, Problem::OffNotSaved(_))));
        std::fs::remove_dir(dir.join(OFF_MARKER)).unwrap();
        h.user_switched(false);
        wait_for(&h, "saved now", |s| s.problem.is_none());
        assert!(off_marked(&dir));
        // Delete history leaves the marker: it deletes readings, not the switch.
        std::fs::write(dir.join("2025-12-25.tmh"), format!("{HEADER}\n")).unwrap();
        wait_for(&h, "a file", |s| s.bytes > 0);
        h.delete();
        wait_for(&h, "deleted", |s| s.bytes == 0);
        assert!(off_marked(&dir));
        h.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rows lost to an error or a full file count as dropped, and the reason shows.
    #[test]
    fn lost_rows_are_counted() {
        let dir = scratch("lost");
        let h = Handle::start_in(dir.clone(), Config::default(), Duration::from_millis(20));
        wait_for(&h, "on", |s| s.writing == Writing::Writing);
        let now = now_unix() / 60 * 60;
        let day = |n: i64| dir.join(super::super::file_name(day_of(now) + n));
        std::fs::create_dir(day(0)).unwrap(); // opening it as a file fails
        h.send_row(row(now, 1.0));
        wait_for(&h, "an error", |s| s.rows_dropped == 1 && matches!(s.writing, Writing::Failed(_)));
        File::create(day(1)).unwrap().set_len(MAX_FILE).unwrap(); // full
        h.send_row(row(now + 86_400, 1.0));
        let s = wait_for(&h, "full", |s| s.rows_dropped == 2);
        assert_eq!((s.rows_written, s.writing), (0, Writing::Failed(NotWritten::Full)));
        h.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 89 in the writer thread: before the clock was steady for ten minutes, a file older
    /// than the days to keep stays.
    #[test]
    fn the_writer_thread_waits_for_a_steady_clock() {
        let dir = scratch("guarded");
        let now = now_unix() / 60 * 60;
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join(super::super::file_name(day_of(now) - 30));
        std::fs::write(&old, format!("{HEADER}\n")).unwrap();
        let h = Handle::start_in(dir.clone(), Config::default(), Duration::from_millis(20));
        h.send_row(row(now, 1.0));
        wait_for(&h, "written", |s| s.rows_written == 1);
        assert!(old.exists());
        h.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_off_marker_is_left_and_removed() {
        let dir = scratch("marker");
        assert!(!off_marked(&dir));
        set_off_marker(&dir, true).unwrap();
        assert!(off_marked(&dir));
        set_off_marker(&dir, false).unwrap();
        assert!(!off_marked(&dir));
        set_off_marker(&dir, false).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 89: settings on (the default an older TMOP's save leaves) and an off marker in the
    /// folder: the history is off, nothing is summed up or written; the user switching it on
    /// removes the marker, switching it off leaves it.
    #[test]
    fn an_off_marker_keeps_the_history_off() {
        let dir = scratch("marker-run");
        set_off_marker(&dir, true).unwrap();
        let h = Handle::start_in(dir.clone(), Config::default(), Duration::from_millis(20));
        assert!(h.off_marked());
        wait_for(&h, "off", |s| s.writing == Writing::Off);
        let minutes = Arc::new(Mutex::new(vec![T0 + 60, T0]));
        let m = minutes.clone();
        let hook = h.hook_with(move || lock(&m).pop().unwrap_or(T0));
        let snap = Snapshot { seq: 1, ..Default::default() };
        hook(&snap, &[]);
        hook(&snap, &[]);
        assert!(lock(&h.shared.agg).take().is_none(), "nothing summed up");
        h.user_switched(true);
        wait_for(&h, "on", |s| s.writing == Writing::Writing);
        assert!(!off_marked(&dir) && !h.off_marked());
        h.user_switched(false);
        wait_for(&h, "off again", |s| s.writing == Writing::Off);
        assert!(off_marked(&dir));
        assert_eq!(h.status().rows_written, 0);
        h.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 89 while the history is off: no rows, but a file older than the days to keep still
    /// goes (once the clock is steady, here at once), and the lock is given back afterwards.
    #[test]
    fn switched_off_old_files_still_age_out() {
        let dir = scratch("off-prune");
        let today = day_of(now_unix());
        std::fs::create_dir_all(&dir).unwrap();
        for age in [0, 3, 30] {
            std::fs::write(dir.join(super::super::file_name(today - age)), format!("{HEADER}\n")).unwrap();
        }
        let h = Handle::start_with(dir.clone(), Config { enabled: false, keep_days: 14 }, Duration::from_millis(20), ClockGuard::new(0.0));
        wait_for(&h, "off", |s| s.writing == Writing::Off);
        let until = Instant::now() + Duration::from_secs(60);
        while list(&dir).len() == 3 {
            assert!(Instant::now() < until, "the old file was never deleted");
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut ages: Vec<i64> = list(&dir).iter().map(|(f, _)| today - f.day).collect();
        ages.sort();
        assert_eq!(ages, [0, 3]);
        let mut probe = Store::new(dir.clone());
        wait_for(&h, "the lock is free again", |_| probe.try_lock() == Role::Writer);
        drop(probe);
        assert_eq!(h.status().rows_written, 0);
        h.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 90 with the writer threads of two TMOPs on one folder: the second reports that
    /// another TMOP writes, adds nothing, and takes over when the first stops.
    #[test]
    fn a_second_tmop_does_not_write_and_takes_over_later() {
        let dir = scratch("threads");
        let on = Config { enabled: true, keep_days: 14 };
        let first = Handle::start_in(dir.clone(), on, Duration::from_millis(20));
        wait_for(&first, "the first writes", |s| s.writing == Writing::Writing);
        let second = Handle::start_in(dir.clone(), on, Duration::from_millis(20));
        wait_for(&second, "the second sees the first", |s| s.writing == Writing::OtherTmop);
        // Rows of a recent day, so they are not old whatever today is.
        let now = now_unix() / 60 * 60;
        first.send_row(row(now, 1.0));
        second.send_row(row(now + 60, 2.0));
        second.send_row(row(now + 120, 3.0));
        wait_for(&first, "the first wrote its row", |s| s.rows_written == 1 && s.bytes > 0);
        let st = wait_for(&second, "the second handled its rows", |s| s.rows_dropped == 2);
        assert_eq!(st.rows_written, 0);
        assert_eq!(read_range_in(&dir, now - 60, now + 3600).len(), 1);
        first.stop_and_wait();
        wait_for(&second, "the second takes over", |s| s.writing == Writing::Writing);
        second.send_row(row(now + 180, 4.0));
        wait_for(&second, "the second writes", |s| s.rows_written == 1);
        let got: Vec<i64> = read_range_in(&dir, now - 60, now + 3600).iter().map(|r| r.start).collect();
        assert_eq!(got, [now, now + 180]);
        // Switched off: it gives the lock up and writes nothing.
        second.set_config(Config { enabled: false, keep_days: 14 });
        wait_for(&second, "switched off", |s| s.writing == Writing::Off);
        let mut probe = Store::new(dir.clone());
        assert_eq!(probe.try_lock(), Role::Writer, "the lock was given up");
        drop(probe);
        second.delete();
        wait_for(&second, "deleted", |s| s.bytes == 0);
        assert!(list(&dir).is_empty());
        second.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The hook sums samples up and hands a finished minute to the writer, which writes it;
    /// switched off, it keeps nothing.
    #[test]
    fn the_hook_hands_on_finished_minutes_only() {
        let dir = scratch("hook");
        let h = Handle::start_in(dir.clone(), Config { enabled: false, keep_days: 14 }, Duration::from_millis(20));
        let now = now_unix() / 60 * 60;
        let times = Arc::new(Mutex::new(vec![now + 60, now + 1, now]));
        let t = times.clone();
        let hook = h.hook_with(move || lock(&t).pop().unwrap_or(now + 120));
        let snap = Snapshot { seq: 1, ..Default::default() };
        hook(&snap, &[]);
        assert!(lock(&h.shared.agg).take().is_none(), "off: nothing summed up");
        h.set_config(Config::default());
        wait_for(&h, "on", |s| s.writing == Writing::Writing);
        hook(&snap, &[]); // now
        hook(&snap, &[]); // now + 1: the same minute
        assert!(lock(&times).len() == 1 && h.status().rows_written == 0, "the minute is not finished");
        hook(&snap, &[]); // now + 60: the minute before is finished and handed on
        wait_for(&h, "the finished minute is written", |s| s.rows_written == 1);
        let rows = read_range_in(&dir, now - 60, now + 3600);
        assert_eq!(rows.iter().map(|r| (r.start, r.samples)).collect::<Vec<_>>(), [(now, 2)]);
        h.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_page_hears_of_a_minute_of_play() {
        let dir = scratch("games");
        let h = Handle::start_in(dir.clone(), Config::default(), Duration::from_millis(20));
        h.send_row(row(T0, 1.0));
        wait_for(&h, "a row without a game", |s| s.rows_written == 1);
        assert_eq!(h.games_changed(), 0);
        h.send_row(Row { game: Some(crate::history::GameRow { exe: "star.exe".into(), title: String::new() }), ..row(T0 + 60, 1.0) });
        wait_for(&h, "a minute of play", |s| s.rows_written == 2);
        assert_eq!(h.games_changed(), 1);
        h.delete();
        wait_for(&h, "deleted", |_| h.games_changed() == 2);
        h.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
