//! What Disk Space removed in the last 30 days and how to get it back (#343): reads `deletions.log`, looks up which of the
//! items are still in the Recycle Bin / Trash, and moves them back to their old place. Nothing is ever overwritten, and
//! nothing moves unless [`restore`] is called, which only a click of the person does.
//!
//! A line of the log carries its job in the second field: `recycle candidates 2027-01-01T14:20:03`. Lines of older versions
//! have only `recycle` or `permanent` there; they are grouped by their time.

use super::cleanup::Category;
use super::diskdelete::{self, ItemMeta, Mode, Rules, Verdict};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

/// How far back the list goes.
pub const DAYS: i64 = 30;
/// The most of the log that is read, from its end.
const LOG_MAX: u64 = 8 << 20;
/// The clocks of the log and of the bin are not read at the same moment.
const SLACK: i64 = 2;
/// A line without a job has only the time its job began: how long after it the item may have gone to the bin.
const OLD_JOB: i64 = 6 * 3600;

/// False on macOS: its Trash may not be listed without a permission TMOP does not ask for. The Finder puts items back there.
pub const LISTS_BIN: bool = cfg!(any(windows, target_os = "linux"));

// ---------------------------------------------------------------- the job of a log line

/// Which view a job came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    Hand,
    CleanUp,
    Candidates,
}

/// One press of a delete button: every line of it carries the same origin and start.
#[derive(Clone, Debug)]
pub struct Job {
    origin: Origin,
    /// The category of Clean up the next items belong to.
    cat: Option<Category>,
    /// `YYYY-MM-DDTHH:MM:SS`, local.
    started: String,
}

impl Job {
    pub fn now(origin: Origin) -> Job {
        Job { origin, cat: None, started: super::display_stamp().replace(' ', "T") }
    }

    /// The same job, at a category of Clean up.
    pub fn at(&self, cat: Category) -> Job {
        Job { cat: Some(cat), ..self.clone() }
    }

    /// What stands behind the mode in a line of the log.
    fn tag(&self) -> String {
        let cat = self.cat.map(|c| format!(":{c:?}")).unwrap_or_default();
        let origin = match self.origin {
            Origin::Hand => "by-hand",
            Origin::CleanUp => "clean-up",
            Origin::Candidates => "candidates",
        };
        format!("{origin}{cat} {}", self.started)
    }
}

/// [`diskdelete::log_line`] of an item of `job`, which went at `stamp`.
pub fn job_line(stamp: &str, mode: Mode, job: &Job, size: u64, result: &Result<(), String>, path: &Path) -> String {
    diskdelete::log_fields(stamp, &format!("{} {}", mode.word(), job.tag()), size, result, path)
}

/// Seconds since 1970 of a local `YYYY-MM-DD HH:MM:SS` (or with a `T`), read as if it were UTC.
pub fn secs(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b' ' | b'T') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let n = |a: usize, z: usize| b[a..z].iter().try_fold(0i64, |n, d| d.is_ascii_digit().then(|| n * 10 + i64::from(d - b'0')));
    let day = crate::history::day_from_civil(n(0, 4)?, n(5, 7)? as u32, n(8, 10)? as u32)?;
    let (h, m, s) = (n(11, 13)?, n(14, 16)?, n(17, 19)?);
    (h < 24 && m < 60 && s < 61).then_some(day * 86_400 + h * 3600 + m * 60 + s)
}

/// The local time now, as [`secs`] counts it.
pub fn now_secs() -> i64 {
    secs(&super::display_stamp()).unwrap_or(0)
}

// ---------------------------------------------------------------- reading the log

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Recycled,
    Deleted,
    Restored,
}

/// A line of the log that says something went, or came back.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    at: i64,
    act: Act,
    origin: Option<Origin>,
    cat: Option<Category>,
    /// When the job began; for a restore the job it took back from.
    job: Option<i64>,
    size: u64,
    path: String,
}

/// The lines of `text` that say something worked. Others, also broken ones, are left out.
fn parse(text: &str) -> Vec<Entry> {
    let line = |l: &str| -> Option<Entry> {
        let mut f = l.trim_end_matches('\r').splitn(5, '\t');
        let (at, what, size, result, path) = (secs(f.next()?)?, f.next()?, f.next()?.parse().ok()?, f.next()?, f.next()?);
        if result != "ok" || path.is_empty() {
            return None;
        }
        let mut w = what.split(' ');
        let act = match w.next()? {
            "recycle" => Act::Recycled,
            "permanent" => Act::Deleted,
            "restore" => Act::Restored,
            _ => return None,
        };
        let (mut origin, mut cat, mut job) = (None, None, None);
        if act == Act::Restored {
            job = Some(secs(w.next()?)?);
        } else if let Some(tag) = w.next() {
            let (name, c) = tag.split_once(':').map_or((tag, None), |(n, c)| (n, Some(c)));
            origin = Some(match name {
                "by-hand" => Origin::Hand,
                "clean-up" => Origin::CleanUp,
                "candidates" => Origin::Candidates,
                _ => return None,
            });
            cat = c.and_then(|c| Category::all().iter().copied().find(|k| format!("{k:?}") == c));
            job = Some(secs(w.next()?)?);
        }
        w.next().is_none().then(|| Entry { at, act, origin, cat, job, size, path: path.into() })
    };
    text.lines().filter_map(line).collect()
}

/// The end of the log at `path`, from a whole line on. No log is an empty one.
fn read_log(path: &Path) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(diskdelete::short_error(&e)),
    };
    let read = |f: &mut std::fs::File| -> std::io::Result<String> {
        let skip = f.metadata()?.len().saturating_sub(LOG_MAX);
        f.seek(SeekFrom::Start(skip))?;
        let mut b = Vec::new();
        f.take(LOG_MAX).read_to_end(&mut b)?;
        let from = if skip > 0 { b.iter().position(|c| *c == b'\n').map_or(b.len(), |i| i + 1) } else { 0 };
        Ok(String::from_utf8_lossy(&b[from..]).into_owned())
    };
    read(&mut f).map_err(|e| diskdelete::short_error(&e))
}

// ---------------------------------------------------------------- what is in the bin

/// An item in the bin: where it came from, when it went (local, see [`secs`]), and the two files that hold it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub original: PathBuf,
    pub deleted: i64,
    /// The item itself (`$R…`, `files/…`).
    pub item: PathBuf,
    /// Its record (`$I…`, `info/….trashinfo`).
    pub record: PathBuf,
}

/// The bins the items of the log went to.
#[derive(Default)]
struct Bins {
    items: Vec<Held>,
    /// Items (as [`key`]) whose bin could not be read, or not all of it.
    unread: HashSet<String>,
    /// Another name of an item of the log: with the links in its path followed.
    real: HashMap<String, String>,
}

/// `path` as the system is asked for it: on Windows in the form that no name is folded in.
fn exact(path: &Path) -> PathBuf {
    if cfg!(windows) {
        diskdelete::verbatim(path)
    } else {
        path.to_path_buf()
    }
}

/// A path as it is compared: how the log writes it, and on Windows without regard to case.
fn key(path: &Path) -> String {
    let s = diskdelete::log_path(path);
    if cfg!(windows) {
        // A short name ("PROGRA~1") is the same folder as its long one.
        if s.contains('~') {
            return diskdelete::norm_path_long(path);
        }
        return diskdelete::norm_path_win(&s);
    }
    s
}

/// The nearest folder above `path` that exists, with links followed, and what of `path` is below it.
fn near(path: &Path) -> Option<(PathBuf, PathBuf)> {
    path.ancestors().skip(1).find_map(|a| {
        let real = std::fs::canonicalize(exact(a)).ok()?;
        Some((diskdelete::strip_verbatim(real), path.strip_prefix(a).ok()?.to_path_buf()))
    })
}

#[cfg(windows)]
mod windows_bin {
    use super::{key, Bins, Held};
    use crate::pro::diskdelete::verbatim;
    use crate::pro::winutil::{from_wide, wide};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use windows::core::PCWSTR;

    /// A time of the bin in local time.
    fn local_secs(filetime: u64) -> Option<i64> {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        let ft = FILETIME { dwLowDateTime: filetime as u32, dwHighDateTime: (filetime >> 32) as u32 };
        let (mut utc, mut t) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        // SAFETY: plain structs, read and written during the calls.
        unsafe { FileTimeToSystemTime(&ft, &mut utc).and_then(|_| SystemTimeToTzSpecificLocalTime(None, &utc, &mut t)) }.ok()?;
        super::secs(&format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond))
    }

    /// The record `$I…` at `record`; `None` when it is not one.
    pub fn read_record(record: &Path) -> std::io::Result<Option<Held>> {
        use std::io::Read;
        let mut b = Vec::new();
        std::fs::File::open(verbatim(record))?.take(1 << 17).read_to_end(&mut b)?;
        let held = || {
            let (path, time) = super::decode_record(&b)?;
            let name = record.file_name()?.to_str()?.strip_prefix("$I")?.to_string();
            let original = PathBuf::from(<std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&path));
            Some(Held { original, deleted: local_secs(time)?, item: record.with_file_name(format!("$R{name}")), record: record.to_path_buf() })
        };
        Ok(held())
    }

    /// What the bin folder `dir` of one account holds, and whether all of it could be read.
    pub fn list(dir: &Path) -> std::io::Result<(Vec<Held>, bool)> {
        let (mut items, mut whole) = (Vec::new(), true);
        let entries = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((items, whole)),
            Err(e) => return Err(e),
        };
        for e in entries {
            let Ok(e) = e else {
                whole = false;
                continue;
            };
            if !e.file_name().to_string_lossy().starts_with("$I") {
                continue;
            }
            match read_record(&e.path()) {
                Ok(Some(held)) => match std::fs::symlink_metadata(verbatim(&held.item)) {
                    Ok(_) => items.push(held),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {} // a record without its item
                    Err(_) => whole = false,
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {} // gone meanwhile
                Ok(None) | Err(_) => whole = false,
            }
        }
        Ok((items, whole))
    }

    /// The root of the volume `path` is on, whether or not it exists.
    fn volume(path: &Path) -> Option<PathBuf> {
        use windows::Win32::Storage::FileSystem::GetVolumePathNameW;
        let mut root = vec![0u16; 1024];
        // SAFETY: NUL-terminated path, output buffer sized as passed.
        unsafe { GetVolumePathNameW(PCWSTR(wide(&path.to_string_lossy()).as_ptr()), &mut root) }.ok()?;
        Some(PathBuf::from(from_wide(&root)))
    }

    pub fn read(paths: &[&Path]) -> Bins {
        let mut bins = Bins::default();
        let sid = crate::engine::winreg::current_user_sid().ok();
        let mut roots: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();
        let mut whole: HashMap<PathBuf, bool> = HashMap::new();
        for path in paths {
            let parent = path.parent().unwrap_or(path);
            let root = roots.entry(parent.to_path_buf()).or_insert_with(|| volume(path)).clone();
            let ok = match (root, &sid) {
                (Some(root), Some(sid)) => *whole.entry(root.clone()).or_insert_with(|| {
                    // A drive that is not connected has no root: what its bin holds is not known.
                    if std::fs::metadata(&root).is_err() {
                        return false;
                    }
                    list(&root.join("$Recycle.Bin").join(sid)).is_ok_and(|(items, all)| {
                        bins.items.extend(items);
                        all
                    })
                }),
                _ => false,
            };
            if !ok {
                bins.unread.insert(key(path));
            }
        }
        bins
    }

    /// Moves the item to `to`, which must be free, and takes its record away.
    pub fn put_back(held: &Held, to: &Path) -> std::io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
        let z = |p: &Path| -> Vec<u16> { verbatim(p).as_os_str().encode_wide().chain([0]).collect() };
        let (from, to) = (z(&held.item), z(to));
        // SAFETY: both paths are NUL-terminated and outlive the call. No flag: an existing target is an error, and nothing is copied
        // to another volume.
        unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), MOVE_FILE_FLAGS(0)) }.map_err(|e| std::io::Error::from_raw_os_error(crate::pro::winutil::win32_code(&e) as i32))?;
        let _ = std::fs::remove_file(verbatim(&held.record)); // a record without its item is not shown by Windows
        Ok(())
    }
}

/// The old path (UTF-16) and the time (100 ns since 1601) in a `$I…` record of the Recycle Bin: version 2 since Windows 10
/// with the length of the path, version 1 with a field of 260 characters.
#[cfg(any(windows, test))]
fn decode_record(b: &[u8]) -> Option<(Vec<u16>, u64)> {
    let n = |at: usize| b.get(at..at + 8).and_then(|x| x.try_into().ok()).map(u64::from_le_bytes);
    let (version, time) = (n(0)?, n(16)?);
    let text = match version {
        1 => b.get(24..24 + 520)?,
        2 => {
            let len = u32::from_le_bytes(b.get(24..28)?.try_into().ok()?) as usize;
            b.get(28..28usize.checked_add(len.checked_mul(2)?)?)?
        }
        _ => return None,
    };
    let path: Vec<u16> = text.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
    (!path.is_empty()).then_some((path, time))
}

#[cfg(target_os = "linux")]
fn read_bins(paths: &[&Path]) -> Bins {
    use super::trash::fdo;
    let mut bins = Bins::default();
    let home = super::trash::home_trash();
    let mut seen: HashMap<PathBuf, bool> = HashMap::new();
    let mut read = |bins: &mut Bins, loc: &fdo::Loc| {
        *seen.entry(loc.dir.clone()).or_insert_with(|| match fdo::list(loc) {
            Ok((items, whole)) => {
                bins.items.extend(items.into_iter().filter_map(|(original, date, item, record)| Some(Held { original, deleted: secs(&date)?, item, record })));
                whole
            }
            Err(_) => false,
        })
    };
    let home_read = home.map(|dir| read(&mut bins, &fdo::Loc { dir, topdir: None }));
    let mut tops: HashMap<PathBuf, Option<(PathBuf, Vec<fdo::Loc>)>> = HashMap::new();
    for path in paths {
        let Some((folder, rest)) = near(path) else {
            bins.unread.insert(key(path));
            continue;
        };
        bins.real.insert(key(path), key(&folder.join(rest)));
        let at = tops.entry(folder.clone()).or_insert_with(|| fdo::volume_trashes(&folder));
        let mut ok = home_read != Some(false);
        match at {
            Some((top, locs)) => {
                for loc in locs.iter() {
                    ok &= read(&mut bins, loc);
                }
                // A drive that is not connected: only the folder it is mounted in is there.
                ok &= !["/media", "/run/media", "/mnt"].iter().any(|m| path.starts_with(m) && !top.starts_with(m));
            }
            None => ok = false,
        }
        if !ok {
            bins.unread.insert(key(path));
        }
    }
    bins
}

#[cfg(windows)]
use windows_bin::read as read_bins;

/// The bin of this system is not listed: nothing is known of any item.
#[cfg(not(any(windows, target_os = "linux")))]
fn read_bins(paths: &[&Path]) -> Bins {
    Bins { unread: paths.iter().map(|p| key(p)).collect(), ..Default::default() }
}

// ---------------------------------------------------------------- the list

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Still in the bin: it can be put back.
    InBin(Held),
    /// The bin was emptied, or the item was taken out of it elsewhere.
    Gone,
    /// Not in the bin, but there is something at its old place: put back elsewhere, or made anew. Not counted as lost.
    There,
    /// Never went to the bin.
    Permanent,
    /// Put back by TMOP.
    Restored,
    /// The bin could not be read.
    Unknown,
}

/// What a row names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Path(PathBuf),
    /// What Clean up deleted of a category, in one row.
    Category(Category),
    /// The bin was emptied.
    Bin,
    /// An entry of Windows Disk Cleanup, by its id.
    Handler(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub what: What,
    pub size: u64,
    /// Files and folders in the row.
    pub count: u64,
    pub state: State,
}

/// One press of a delete button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// Local, see [`secs`].
    pub started: i64,
    /// `None` for a log line of an older version.
    pub origin: Option<Origin>,
    pub items: Vec<Item>,
}

impl Run {
    fn bytes(&self, of: impl Fn(&Item) -> bool) -> u64 {
        self.items.iter().filter(|i| of(i)).map(|i| i.size).fold(0, u64::saturating_add)
    }

    pub fn total(&self) -> u64 {
        self.bytes(|_| true)
    }

    pub fn in_bin(&self) -> u64 {
        self.bytes(|i| matches!(i.state, State::InBin(_)))
    }

    /// Lost for good. An emptied bin does not count: what was in it is either a row of its own, or was not put there by TMOP.
    pub fn lost(&self) -> u64 {
        self.bytes(|i| matches!(i.state, State::Gone | State::Permanent) && i.what != What::Bin)
    }

    pub fn count(&self) -> u64 {
        self.items.iter().map(|i| i.count).sum()
    }
}

/// The path of a log line that is none: the emptied bin or an entry of Windows Disk Cleanup.
fn label(path: &str) -> Option<What> {
    if let Some(id) = path.strip_prefix("cleanmgr:") {
        return Some(if id.eq_ignore_ascii_case("Recycle Bin") { What::Bin } else { What::Handler(id.into()) });
    }
    (path == crate::platform::trash_word()).then_some(What::Bin)
}

/// The newest runs first; in a run the items in the order they went, and what went for good at the end.
fn runs(entries: &[Entry], bins: &Bins, since: i64) -> Vec<Run> {
    let keys: Vec<String> = entries.iter().map(|e| key(Path::new(&e.path))).collect();
    let back: HashSet<(i64, &str)> = entries.iter().zip(&keys).filter(|(e, _)| e.act == Act::Restored).filter_map(|(e, k)| Some((e.job?, k.as_str()))).collect();
    let mut held: HashMap<String, Vec<(&Held, bool)>> = HashMap::new();
    for h in &bins.items {
        held.entry(key(&h.original)).or_default().push((h, false));
    }
    for list in held.values_mut() {
        list.sort_by_key(|(h, _)| h.deleted);
    }
    // When the same path went the next time: an item that went later belongs to that line.
    let mut next: HashMap<&str, i64> = HashMap::new();
    let mut until = vec![i64::MAX; entries.len()];
    for (i, e) in entries.iter().enumerate().rev().filter(|(_, e)| e.act == Act::Recycled) {
        until[i] = next.insert(&keys[i], e.job.unwrap_or(e.at)).unwrap_or(i64::MAX);
    }
    let mut found: Vec<Option<Held>> = vec![None; entries.len()];
    // First by the time; then by a time that is off by quarters of an hour, as after a change of the time zone: Windows keeps the
    // time of the bin in UTC, the log is in the local time of then.
    for shifted in [false, true] {
        for (i, e) in entries.iter().enumerate().filter(|(_, e)| e.act == Act::Recycled) {
            if found[i].is_some() || back.contains(&(e.job.unwrap_or(e.at), keys[i].as_str())) {
                continue;
            }
            let fits = |t: i64| {
                let off = t - e.at;
                match e.job {
                    _ if shifted => cfg!(windows) && off.abs() <= 26 * 3600 && (off + 5).rem_euclid(900) <= 10,
                    Some(job) => t >= job - SLACK && t <= e.at + SLACK,
                    None => (-SLACK..=OLD_JOB).contains(&off) && t < until[i],
                }
            };
            for name in [Some(&keys[i]), bins.real.get(&keys[i])].into_iter().flatten() {
                if let Some((h, used)) = held.get_mut(name).and_then(|l| l.iter_mut().find(|(h, used)| !used && fits(h.deleted))) {
                    *used = true;
                    found[i] = Some((*h).clone());
                    break;
                }
            }
        }
    }
    let mut all: BTreeMap<(i64, Option<Origin>), Vec<Item>> = BTreeMap::new();
    for (i, e) in entries.iter().enumerate().filter(|(_, e)| e.act != Act::Restored) {
        let started = e.job.unwrap_or(e.at);
        if started < since {
            continue;
        }
        let items = all.entry((started, e.origin)).or_default();
        let path = || What::Path(PathBuf::from(&e.path));
        let (what, state) = match e.act {
            Act::Deleted => (label(&e.path).or(e.cat.map(What::Category)).unwrap_or_else(path), State::Permanent),
            _ if back.contains(&(started, keys[i].as_str())) => (path(), State::Restored),
            _ => (path(), match found[i].take() {
                Some(h) => State::InBin(h),
                None if bins.unread.contains(&keys[i]) => State::Unknown,
                None => State::Gone,
            }),
        };
        match items.iter_mut().find(|x| matches!(what, What::Category(_)) && x.what == what) {
            Some(x) => {
                x.size = x.size.saturating_add(e.size);
                x.count += 1;
            }
            None => items.push(Item { what, size: e.size, count: 1, state }),
        }
    }
    let run = |((started, origin), mut items): ((i64, Option<Origin>), Vec<Item>)| {
        items.sort_by_key(|i| i.state == State::Permanent);
        Run { started, origin, items }
    };
    all.into_iter().rev().map(run).collect()
}

/// The runs of the last [`DAYS`] days. Reads the log and the bins: for a worker thread.
pub fn load() -> Result<Vec<Run>, String> {
    let since = now_secs() - DAYS * 86_400;
    let entries: Vec<Entry> = parse(&read_log(&diskdelete::default_log())?).into_iter().filter(|e| e.at >= since).collect();
    let paths: Vec<&Path> = entries.iter().filter(|e| e.act == Act::Recycled).map(|e| Path::new(&e.path)).collect();
    let mut runs = runs(&entries, &read_bins(&paths), since);
    look_at_old_places(&mut runs);
    Ok(runs)
}

fn look_at_old_places(runs: &mut [Run]) {
    for i in runs.iter_mut().flat_map(|r| &mut r.items).filter(|i| i.state == State::Gone) {
        if matches!(&i.what, What::Path(p) if std::fs::symlink_metadata(exact(p)).is_ok()) {
            i.state = State::There;
        }
    }
}

// ---------------------------------------------------------------- putting back

/// The rules a place is judged by before something is put there. What is installed or runs now does not matter.
fn place_rules() -> Rules {
    Rules { sys: diskdelete::system_paths(), inv: Default::default() }
}

/// Puts `items` of the run that began at `started` back and writes a line for each into the log. What went last comes back
/// first, so that a folder is there again before what was taken out of it earlier. The results are in the order of `items`.
pub fn restore(started: i64, items: Vec<(Held, u64)>) -> Vec<(PathBuf, Result<(), String>)> {
    restore_with(started, items, Some(&diskdelete::default_log()), &place_rules())
}

fn restore_with(started: i64, items: Vec<(Held, u64)>, log: Option<&Path>, rules: &Rules) -> Vec<(PathBuf, Result<(), String>)> {
    let mut file = log.and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
    let mut out = Vec::new();
    for (held, size) in items.into_iter().rev() {
        let result = put_back(&held, rules);
        if let Some(f) = file.as_mut() {
            use std::io::Write;
            let _ = f.write_all((diskdelete::log_fields(&super::display_stamp(), &format!("restore {}", stamp(started)), size, &result, &held.original) + "\n").as_bytes());
        }
        out.push((held.original, result));
    }
    out.reverse();
    out
}

/// `YYYY-MM-DDTHH:MM:SS` of [`secs`].
fn stamp(t: i64) -> String {
    let ((y, m, d), s) = (crate::history::civil(t.div_euclid(86_400)), t.rem_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Moves one item back to where it was, never onto something that is there. A missing folder is made again.
fn put_back(held: &Held, rules: &Rules) -> Result<(), String> {
    let bin = crate::platform::trash_word();
    let gone = || format!("no longer in the {bin}");
    let to = &held.original;
    // The record is a file anyone with this account can write: a place TMOP would not delete from is none to put something.
    if !to.is_absolute() || to.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("refusing a relative path or a path with '..'".into());
    }
    if cfg!(windows) && diskdelete::folds_to_sibling(to) {
        return Err("the name ends with a dot or space".into());
    }
    if !same_record(held) {
        return Err(gone());
    }
    let md = std::fs::symlink_metadata(exact(&held.item)).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { gone() } else { diskdelete::short_error(&e) })?;
    let (folder, rest) = near(to).ok_or("no longer exists")?;
    let real = folder.join(rest);
    for place in [to, &real] {
        if let Verdict::Blocked(why) = diskdelete::classify_resolved(place, ItemMeta { is_dir: md.is_dir(), size: 0 }, rules) {
            return Err(format!("blocked ({why})"));
        }
    }
    let taken = |p: &Path| {
        std::fs::symlink_metadata(exact(p)).ok().map(|m| {
            if m.is_dir() {
                format!("a folder with this name is already at the old place; this one stays in the {bin}")
            } else {
                format!("a file with this name is already at the old place; this one stays in the {bin}")
            }
        })
    };
    if let Some(why) = taken(&real) {
        return Err(why);
    }
    if let Some(parent) = real.parent() {
        std::fs::create_dir_all(exact(parent)).map_err(|e| format!("could not create {}: {}", parent.display(), diskdelete::short_error(&e)))?;
    }
    move_back(held, &real).map_err(|e| match taken(&real) {
        Some(why) => why,
        None => diskdelete::short_error(&e),
    })
}

/// The record still says what it said when the list was made.
fn same_record(held: &Held) -> bool {
    #[cfg(windows)]
    {
        windows_bin::read_record(&held.record).is_ok_and(|now| now.as_ref() == Some(held))
    }
    #[cfg(target_os = "linux")]
    {
        super::trash::fdo::date_of(&held.record, &held.original).and_then(|d| secs(&d)) == Some(held.deleted)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = held;
        false
    }
}

#[cfg(windows)]
use windows_bin::put_back as move_back;

#[cfg(target_os = "linux")]
fn move_back(held: &Held, to: &Path) -> std::io::Result<()> {
    super::trash::fdo::put_back(&held.item, &held.record, to)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn move_back(_: &Held, _: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests;
