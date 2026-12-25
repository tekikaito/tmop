//! The history's files: the writer lock (rule 90), appending, deleting, the range read and the
//! writer thread. The decisions are the pure functions of [`super`] and [`super::format`]; this
//! file does the file system calls around them.
//!
//! Cost: the UI thread never touches these files. The sampler thread adds each sample to the
//! minute being summed up (a few map updates, no disk access) and, once a minute, sends the row
//! over a channel, which does not block. The writer thread appends one line of about 250 bytes a
//! minute, lists the folder (at most a few hundred files) and deletes what rule 89 says.

use super::format::{decode_file, encode, HEADER, MAX_LINE};
use super::{day_of, may_append, parse_file_name, plan_prune, select, Aggregator, Config, DayFile, Row, MAX_FILE, MAX_TOTAL};
use crate::metrics::Snapshot;
use crate::process::ProcessRow;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The lock file in the history folder (rule 90).
pub const LOCK_FILE: &str = "writer.lock";
/// How often a TMOP that is not the writer tries again to become it.
pub const RETRY: Duration = Duration::from_secs(60);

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

/// The history folder of one TMOP: the lock it may hold, and the files.
#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    /// The open lock file while this TMOP is the writer; the lock goes with it.
    lock: Option<File>,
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

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, lock: None }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn is_writer(&self) -> bool {
        self.lock.is_some()
    }

    /// Tries to become the writer (rule 90); a writer stays one.
    pub fn try_lock(&mut self) -> Role {
        if self.lock.is_some() {
            return Role::Writer;
        }
        let file = std::fs::create_dir_all(&self.dir).and_then(|_| OpenOptions::new().read(true).write(true).create(true).truncate(false).open(self.dir.join(LOCK_FILE)));
        let file = match file {
            Ok(f) => f,
            Err(e) => return Role::Failed(e.to_string()),
        };
        let role = role_of(file.try_lock());
        if role == Role::Writer {
            self.lock = Some(file);
        }
        role
    }

    /// Gives the lock up (the history was switched off).
    pub fn unlock(&mut self) {
        self.lock = None;
    }

    /// Appends `row` to its day file. `Ok(false)` when this TMOP is not the writer or a limit of
    /// rule 89 leaves no room. A file whose last line was cut short (a crash) gets a line end
    /// first, so the cut line stays one damaged line and the new one reads.
    pub fn append(&mut self, row: &Row) -> std::io::Result<bool> {
        self.append_within(row, MAX_FILE, MAX_TOTAL)
    }

    fn append_within(&mut self, row: &Row, max_file: u64, max_total: u64) -> std::io::Result<bool> {
        if self.lock.is_none() {
            return Ok(false);
        }
        let path = self.dir.join(super::file_name(day_of(row.start)));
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
        let total = size(&self.dir);
        if text.len() > MAX_LINE + HEADER.len() + 2 || !may_append(len, total, text.len() as u64, max_file, max_total) {
            return Ok(false);
        }
        f.write_all(text.as_bytes())?;
        Ok(true)
    }

    /// Deletes what rule 89 says, for `today`; only the writer deletes old files.
    pub fn prune(&self, today: super::Day, keep_days: u32) -> std::io::Result<()> {
        if self.lock.is_none() {
            return Ok(());
        }
        let files = list(&self.dir);
        let days: Vec<DayFile> = files.iter().map(|(f, _)| *f).collect();
        for day in plan_prune(&days, today, keep_days, MAX_TOTAL) {
            if let Some((_, path)) = files.iter().find(|(f, _)| f.day == day) {
                std::fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    /// Deletes every day file ("Delete history"). Other files and the lock stay.
    pub fn delete_all(&self) -> std::io::Result<()> {
        let mut first_error = None;
        for (_, path) in list(&self.dir) {
            if let Err(e) = std::fs::remove_file(&path) {
                first_error.get_or_insert(e);
            }
        }
        first_error.map_or(Ok(()), Err)
    }
}

/// The rows starting in `from..to` (seconds since 1970, UTC) in the history folder `dir`,
/// oldest first. Reads while a TMOP writes: a line still being written is left out (rule 88), and
/// so is a file that does not read. Runs on the caller's thread: call it off the UI thread for a
/// long range (about 400 kB a day).
pub fn read_range_in(dir: &Path, from: i64, to: i64) -> Vec<Row> {
    let days = super::days_for_range(from, to);
    let mut rows = Vec::new();
    let mut files: Vec<(DayFile, PathBuf)> = list(dir).into_iter().filter(|(f, _)| days.contains(&f.day)).collect();
    files.sort_by_key(|(f, _)| f.day);
    for (_, path) in files {
        let mut bytes = Vec::new();
        // A file larger than any TMOP writes is read only as far as that.
        if File::open(&path).and_then(|f| f.take(MAX_FILE + MAX_LINE as u64).read_to_end(&mut bytes)).is_ok() {
            rows.extend(decode_file(&bytes));
        }
    }
    select(rows, from, to)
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
    /// Switched off in the settings.
    Off,
    /// This TMOP writes.
    Writing,
    /// Another TMOP writes; this one does not.
    OtherTmop,
    /// Writing failed; the reason.
    Failed(String),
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
}

enum Cmd {
    Row(Row),
    Delete,
    /// The settings changed.
    Wake,
    Stop,
}

struct Shared {
    config: Mutex<Config>,
    status: Mutex<Status>,
    agg: Mutex<Aggregator>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Seconds since 1970 on the wall clock (the only clock the history uses).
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
    /// Starts the writer thread for TMOP's own folder.
    pub fn start(config: Config) -> Self {
        Self::start_in(super::default_dir(), config, RETRY)
    }

    /// Starts the writer thread for `dir`; a TMOP that is not the writer tries again every `retry`.
    pub fn start_in(dir: PathBuf, config: Config, retry: Duration) -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            config: Mutex::new(config),
            status: Mutex::new(Status { writing: Writing::Starting, bytes: 0, dir: dir.clone(), rows_written: 0 }),
            agg: Mutex::new(Aggregator::default()),
        });
        let s = shared.clone();
        let thread = std::thread::Builder::new().name("tmop-history".into()).spawn(move || run(Store::new(dir), rx, &s, retry)).ok();
        if thread.is_none() {
            lock(&shared.status).writing = Writing::Failed("the writer thread did not start".into());
        }
        Self { tx, shared, thread }
    }

    /// The sampler hook: sums each sample into the current minute and hands a finished row to
    /// the writer thread. Never touches the disk and never waits on the writer.
    pub fn hook(&self) -> impl Fn(&Snapshot, &[ProcessRow]) + Send + 'static {
        let (tx, shared) = (self.tx.clone(), self.shared.clone());
        move |snap, procs| {
            let enabled = lock(&shared.config).enabled;
            let mut agg = lock(&shared.agg);
            if !enabled {
                agg.clear();
                return;
            }
            if let Some(row) = agg.push(now_unix(), snap, procs) {
                drop(agg);
                let _ = tx.send(Cmd::Row(row));
            }
        }
    }

    /// Takes the settings; cheap when nothing changed (call it every frame).
    pub fn set_config(&self, config: Config) {
        let mut c = lock(&self.shared.config);
        if *c != config {
            *c = config;
            drop(c);
            let _ = self.tx.send(Cmd::Wake);
        }
    }

    /// Deletes the history's day files, on the writer thread.
    pub fn delete(&self) {
        let _ = self.tx.send(Cmd::Delete);
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.status).clone()
    }

    #[cfg(test)]
    fn send_row(&self, row: Row) {
        let _ = self.tx.send(Cmd::Row(row));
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
/// is not the writer.
fn run(mut store: Store, rx: Receiver<Cmd>, shared: &Shared, retry: Duration) {
    let mut written = 0u64;
    let mut error: Option<String> = None;
    let mut role = Role::Other;
    let mut first = true;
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
        let config = *lock(&shared.config);
        if config.enabled {
            role = store.try_lock();
        } else {
            store.unlock();
        }
        match cmd {
            Some(Cmd::Row(row)) if config.enabled && store.is_writer() => match store.append(&row) {
                Ok(true) => {
                    written += 1;
                    error = None;
                }
                Ok(false) => error = Some("the size limit is reached".into()),
                Err(e) => error = Some(e.to_string()),
            },
            Some(Cmd::Delete) => {
                if let Err(e) = store.delete_all() {
                    error = Some(format!("could not delete every file: {e}"));
                }
            }
            _ => {}
        }
        if store.is_writer() {
            if let Err(e) = store.prune(day_of(now_unix()), config.keep_days) {
                error = Some(format!("could not delete old files: {e}"));
            }
        }
        let writing = match (&role, &error) {
            _ if !config.enabled => Writing::Off,
            (Role::Writer, Some(e)) => Writing::Failed(e.clone()),
            (Role::Writer, None) => Writing::Writing,
            (Role::Other, _) => Writing::OtherTmop,
            (Role::Failed(e), _) => Writing::Failed(e.clone()),
        };
        let bytes = size(store.dir());
        let mut st = lock(&shared.status);
        st.writing = writing;
        st.bytes = bytes;
        st.rows_written = written;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    const T0: i64 = 1_766_620_800; // 2025-12-25 00:00:00 UTC, a made-up time

    /// A scratch folder of this test alone.
    fn scratch(tag: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("tmop-history-{}-{tag}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn row(start: i64, cpu: f32) -> Row {
        Row { start, span_secs: 60, samples: 60, cpu_avg_pct: Some(cpu), ..Default::default() }
    }

    /// Waits for what the writer thread reports, with a generous limit.
    fn wait_for(h: &Handle, what: &str, done: impl Fn(&Status) -> bool) -> Status {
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
        assert!(a.append(&row(T0, 1.0)).unwrap());
        assert!(!b.append(&row(T0 + 60, 2.0)).unwrap(), "the second writes nothing");
        let old = row(T0 - 30 * 86_400, 3.0);
        assert!(a.append(&old).unwrap());
        b.prune(day_of(T0), 14).unwrap();
        assert_eq!(list(&dir).len(), 2, "the second deletes nothing");
        drop(a);
        assert_eq!(b.try_lock(), Role::Writer, "the lock went with the first");
        assert!(b.append(&row(T0 + 60, 2.0)).unwrap());
        b.prune(day_of(T0), 14).unwrap();
        let got: Vec<i64> = read_range_in(&dir, i64::MIN, i64::MAX).iter().map(|r| r.start).collect();
        assert_eq!(got, [T0, T0 + 60]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rows_go_to_their_day_file_and_read_back_by_range() {
        let dir = scratch("range");
        let mut s = Store::new(dir.clone());
        assert_eq!(s.try_lock(), Role::Writer);
        for (i, start) in [T0 - 60, T0, T0 + 60, T0 + 86_400].into_iter().enumerate() {
            assert!(s.append(&row(start, i as f32)).unwrap());
        }
        let mut names: Vec<String> = list(&dir).iter().map(|(_, p)| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["2025-12-24.tmh", "2025-12-25.tmh", "2025-12-26.tmh"]);
        let text = std::fs::read_to_string(dir.join("2025-12-25.tmh")).unwrap();
        assert!(text.starts_with("# tmop-history 1\n") && text.lines().count() == 3, "{text}");
        let starts = |from, to| read_range_in(&dir, from, to).iter().map(|r| r.start).collect::<Vec<_>>();
        assert_eq!(starts(T0, T0 + 120), [T0, T0 + 60]);
        assert_eq!(starts(T0 - 3600, T0 + 1), [T0 - 60, T0]);
        assert_eq!(starts(T0, T0), Vec::<i64>::new());
        assert_eq!(starts(i64::MIN, i64::MAX), [T0 - 60, T0, T0 + 60, T0 + 86_400]);
        assert!(read_range_in(&dir.join("missing"), i64::MIN, i64::MAX).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 88 on disk: a crash cut the last line; the next row starts a new line and reads,
    /// a damaged file and a file of another name do not stop the read.
    #[test]
    fn a_cut_line_on_disk_costs_only_itself() {
        let dir = scratch("cut");
        let mut s = Store::new(dir.clone());
        s.try_lock();
        assert!(s.append(&row(T0, 1.0)).unwrap());
        let path = dir.join("2025-12-25.tmh");
        let line = encode(&row(T0 + 60, 2.0));
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(&line.as_bytes()[..20]).unwrap();
        // A reader while the line is half there sees the rows before it.
        assert_eq!(read_range_in(&dir, T0, T0 + 3600).len(), 1);
        assert!(s.append(&row(T0 + 120, 3.0)).unwrap());
        let got: Vec<i64> = read_range_in(&dir, T0, T0 + 3600).iter().map(|r| r.start).collect();
        assert_eq!(got, [T0, T0 + 120]);
        std::fs::write(dir.join("2025-12-24.tmh"), [0xffu8; 300]).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        std::fs::create_dir_all(dir.join("2025-12-23.tmh")).unwrap();
        assert_eq!(read_range_in(&dir, i64::MIN, i64::MAX).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rule 89 on disk: old files go, other files stay, and nothing is appended past the limits.
    #[test]
    fn old_files_go_and_the_limits_hold() {
        let dir = scratch("prune");
        let mut s = Store::new(dir.clone());
        s.try_lock();
        for age in [0, 1, 14, 15, 30] {
            assert!(s.append(&row(T0 - age * 86_400, 1.0)).unwrap());
        }
        std::fs::write(dir.join("keep-me.txt"), "x").unwrap();
        s.prune(day_of(T0), 14).unwrap();
        let mut days: Vec<i64> = list(&dir).iter().map(|(f, _)| day_of(T0) - f.day).collect();
        days.sort();
        assert_eq!(days, [0, 1, 14]);
        assert!(dir.join("keep-me.txt").exists() && dir.join(LOCK_FILE).exists());
        let len = size(&dir);
        assert!(!s.append_within(&row(T0 + 60, 1.0), MAX_FILE, len + 10).unwrap(), "the whole is full");
        assert!(!s.append_within(&row(T0 + 60, 1.0), 10, MAX_TOTAL).unwrap(), "the day file is full");
        assert_eq!(size(&dir), len, "nothing was written");
        s.delete_all().unwrap();
        assert!(list(&dir).is_empty());
        assert!(dir.join("keep-me.txt").exists(), "Delete history deletes only day files");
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
        // Rows of a recent day, so the retention keeps them whatever today is.
        let now = now_unix() / 60 * 60;
        first.send_row(row(now, 1.0));
        second.send_row(row(now + 60, 2.0));
        wait_for(&first, "the first wrote its row", |s| s.rows_written == 1 && s.bytes > 0);
        // The second's row was dropped: give it time to have been handled, then check.
        second.send_row(row(now + 120, 3.0));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(second.status().rows_written, 0);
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

    /// The hook sums samples up and hands only finished minutes on; switched off, it keeps
    /// nothing.
    #[test]
    fn the_hook_hands_on_finished_minutes_only() {
        let dir = scratch("hook");
        let h = Handle::start_in(dir.clone(), Config { enabled: false, keep_days: 14 }, Duration::from_millis(20));
        let hook = h.hook();
        let snap = Snapshot { seq: 1, ..Default::default() };
        hook(&snap, &[]);
        assert!(lock(&h.shared.agg).take().is_none(), "off: nothing summed up");
        h.set_config(Config::default());
        hook(&snap, &[]);
        assert!(lock(&h.shared.agg).take().is_some(), "on: the minute is being summed up");
        h.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
