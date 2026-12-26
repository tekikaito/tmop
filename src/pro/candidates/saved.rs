//! The candidates of the last scan as a small file in TMOP's data folder (#341), so that
//! `TMOP --mcp` can say what the Candidates view worked out without looking at a disk.
//!
//! Rule 115 (TESTING.md), the file:
//!
//! - The app writes it when the candidates of a finished scan are worked out, again when the
//!   duplicates were compared, and again when it removed something ([`Recorder`]). It is one JSON
//!   document with a format name, a format [`VERSION`] of its own, the time the scan finished, what
//!   the scan covered and how many folders it could not read.
//! - It is written beside its place and then renamed ([`write`]), so a reader finds the old file
//!   or the new one, never half of one.
//! - It is bounded: of each category and level the [`ROWS_PER_LEVEL`] largest items, so at most
//!   [`MAX_ROWS`] rows, and at most [`MAX_BYTES`]; when long names would take more, fewer rows of
//!   each. The count and bytes of each category and level are always those of all items, and the
//!   file says how many rows of each it keeps at most.
//! - [`decode`] is pure and takes any bytes. What is too large, damaged, cut short, of a newer
//!   version, or contradicts itself ([`Saved::holds`]) is an error with its reason ([`Why`]), never
//!   a list without candidates. A level the rules cannot give (*Safe to remove* for anything but a
//!   setup file, or for an item the delete check warns about) is such a contradiction.

use super::{Group, GroupKind, GroupState, Level};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE_NAME: &str = "cleanup-candidates.json";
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
    /// The most rows kept of one category and level.
    pub rows_per_level: usize,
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
    /// The duplicates, before the person started the comparison.
    NotCompared,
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
}

/// One candidate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub category: GroupKind,
    pub level: Level,
    /// The delete check warns about it, so it is at most *Check first* (rule 74).
    pub warned: bool,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// The newest change, seconds since 1970 UTC; `None` when not known.
    pub changed: Option<i64>,
    pub reason: String,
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
}

/// What there is about the last scan.
#[derive(Clone, Debug, PartialEq)]
pub enum LastScan {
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

fn secs(t: SystemTime) -> Option<i64> {
    t.duration_since(UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok()).filter(|s| *s <= MAX_TIME)
}

impl Saved {
    /// The file for the groups of `scan`; without `dupes` the duplicates were not compared.
    pub fn new(scan: &Scan, groups: &[Group], dupes: Option<&Group>) -> Saved {
        let mut out = Saved {
            format: FORMAT.into(),
            version: VERSION,
            scan_finished: secs(scan.finished).unwrap_or(0),
            root: scan.root.to_string_lossy().into_owned(),
            whole_drive: scan.root.parent().is_none(),
            folders_not_read: scan.folders_not_read,
            rows_per_level: ROWS_PER_LEVEL,
            categories: Vec::new(),
            rows: Vec::new(),
        };
        for kind in GroupKind::ALL {
            let group = groups.iter().chain(dupes).find(|g| g.kind == kind);
            let (state, why) = match group.map(|g| &g.state) {
                Some(GroupState::Ready) => (State::WorkedOut, String::new()),
                Some(GroupState::NotAvailable(why)) => (State::NotAvailable, why.clone()),
                Some(GroupState::NotRead(why)) => (State::NotRead, why.clone()),
                None => (State::NotCompared, String::new()),
            };
            let items = group.filter(|_| state == State::WorkedOut).map(|g| g.items.as_slice()).unwrap_or_default();
            let total = |level: Level| {
                let of = items.iter().filter(|c| c.level == level);
                Total { level, count: of.clone().count() as u64, bytes: of.fold(0, |n, c| n.saturating_add(c.size)) }
            };
            out.categories.push(Category {
                category: kind,
                state,
                why,
                note: group.map(|g| g.note.clone()).unwrap_or_default(),
                protected: group.map_or(0, |g| g.blocked as u64),
                totals: if state == State::WorkedOut { Level::ALL.map(total).into() } else { Vec::new() },
            });
            out.rows.extend(items.iter().map(|c| Row {
                category: kind,
                level: c.level,
                warned: c.warned(),
                path: c.path.to_string_lossy().into_owned(),
                is_dir: c.is_dir,
                size: c.size,
                changed: c.newest.and_then(secs),
                reason: c.reason.clone(),
            }));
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
        self.rows_per_level = most;
    }

    /// The bytes of the file, with fewer rows when they would be more than `max`.
    fn encode(mut self, max: usize) -> io::Result<Vec<u8>> {
        for most in [ROWS_PER_LEVEL, 100, 50, 20, 5, 0] {
            self.keep(most);
            let bytes = serde_json::to_vec(&self)?;
            if bytes.len() <= max {
                return Ok(bytes);
            }
        }
        Err(io::Error::new(ErrorKind::InvalidData, "the candidates do not fit into their file"))
    }

    /// Whether the content is one [`Saved::new`] can make: every category once, totals for every
    /// level of a category that was worked out, exactly the rows the limit leaves, and no level
    /// above what the rules allow.
    fn holds(&self) -> bool {
        let time = |t: i64| (0..=MAX_TIME).contains(&t);
        let once = |c: &Category| {
            let levels = if c.state == State::WorkedOut { &Level::ALL[..] } else { &[] };
            c.totals.iter().map(|t| t.level).eq(levels.iter().copied())
        };
        let rows_fit = |c: &Category, t: &Total| {
            let rows = self.rows.iter().filter(|r| r.category == c.category && r.level == t.level);
            let n = rows.clone().count() as u64;
            let bytes = rows.fold(0u64, |n, r| n.saturating_add(r.size));
            n == t.count.min(self.rows_per_level as u64) && if n == t.count { bytes == t.bytes } else { bytes <= t.bytes }
        };
        let worked_out = |k: GroupKind| self.categories.iter().any(|c| c.category == k && c.state == State::WorkedOut);
        time(self.scan_finished)
            && self.rows_per_level <= ROWS_PER_LEVEL
            && self.rows.len() <= MAX_ROWS
            && self.categories.iter().map(|c| c.category).eq(GroupKind::ALL)
            && self.categories.iter().all(|c| once(c) && c.totals.iter().all(|t| rows_fit(c, t)))
            && self.rows.iter().all(|r| worked_out(r.category) && r.changed.is_none_or(time) && (r.level != Level::SafeToRemove || (r.category == GroupKind::OldInstallers && !r.warned)))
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
        Err(ErrorKind::IsADirectory) => LastScan::NotReadable(Why::NotAFile),
        Err(_) => LastScan::NotReadable(Why::System),
    }
}

/// Reads the file at `path`, at most one byte more than it may have. Changes nothing.
pub fn read(path: &Path) -> LastScan {
    let bytes = || -> io::Result<Vec<u8>> {
        // Asked first: opening a pipe of that name would wait.
        if !std::fs::metadata(path)?.is_file() {
            return Err(ErrorKind::IsADirectory.into());
        }
        let mut out = Vec::new();
        std::fs::File::open(path)?.take(MAX_BYTES as u64 + 1).read_to_end(&mut out)?;
        Ok(out)
    };
    judge(bytes().map_err(|e| e.kind()))
}

/// `cleanup-candidates.json` in [`crate::platform::data_dir`].
pub fn default_path() -> PathBuf {
    crate::platform::data_dir().join(FILE_NAME)
}

/// Writes `saved` beside `path` and renames it into place. It holds paths, so on Linux and macOS
/// only the user can read it.
pub fn write(path: &Path, saved: Saved) -> io::Result<()> {
    let bytes = saved.encode(MAX_BYTES)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".tmp.{}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let done = || -> io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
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

/// What the file was last written from.
#[derive(Debug)]
struct Last {
    scan: Scan,
    groups: Vec<Group>,
    dupes: Option<Group>,
}

/// Writes the file whenever what the Candidates view worked out changes. Its methods run on worker
/// threads; the lock is held while writing, so the newest content is written last. A file that
/// cannot be written is no error for the view: the old one stays, with the time of its own scan.
#[derive(Clone, Debug, Default)]
pub struct Recorder {
    /// `None` (the default, so also in tests of the pages): nothing is written.
    path: Option<PathBuf>,
    last: Arc<Mutex<Option<Last>>>,
}

impl Recorder {
    pub fn new(path: PathBuf) -> Recorder {
        Recorder { path: Some(path), last: Arc::default() }
    }

    fn change(&self, f: impl FnOnce(&mut Option<Last>) -> bool) {
        let Some(path) = &self.path else { return };
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if f(&mut last) {
            if let Some(l) = last.as_ref() {
                let _ = write(path, Saved::new(&l.scan, &l.groups, l.dupes.as_ref()));
            }
        }
    }

    /// The groups of a finished scan. Worked out again for the same scan, its duplicates stay.
    pub fn groups(&self, scan: Scan, groups: &[Group]) {
        self.change(|last| {
            if last.as_ref().is_some_and(|l| l.scan.gen > scan.gen) {
                return false;
            }
            let dupes = last.take().filter(|l| l.scan.gen == scan.gen).and_then(|l| l.dupes);
            *last = Some(Last { scan, groups: groups.to_vec(), dupes });
            true
        });
    }

    /// The duplicates of the scan `gen`.
    pub fn dupes(&self, gen: u64, group: &Group) {
        self.change(|last| match last.as_mut().filter(|l| l.scan.gen == gen) {
            Some(l) => {
                l.dupes = Some(group.clone());
                true
            }
            None => false,
        });
    }

    /// The app removed `gone`; `dupes` is what is left of the duplicates, if they were compared.
    pub fn forget(&self, gone: &HashSet<&Path>, dupes: Option<Group>) {
        self.change(|last| {
            let Some(l) = last.as_mut().filter(|_| !gone.is_empty()) else { return false };
            l.groups.iter_mut().for_each(|g| g.forget(gone));
            if let Some(d) = &mut l.dupes {
                match dupes {
                    Some(left) => *d = left,
                    None => d.forget(gone),
                }
            }
            true
        });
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
        Candidate { path: path.into(), size, is_dir: false, level, reason: "why".into(), files: 1, newest: Some(at(T0 - 86_400 * 400)), node: None, file: None }
    }

    pub(crate) fn group(kind: GroupKind, items: Vec<Candidate>) -> Group {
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
        assert_eq!(back.categories[1].totals, [Total { level: Level::SafeToRemove, count: 1, bytes: 7 }, Total { level: Level::CheckFirst, count: 1, bytes: 9 }, Total { level: Level::YourDecision, count: 0, bytes: 0 }]);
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
        assert_eq!((s.rows.len(), s.rows_per_level), (400, 200));
        assert_eq!(s.categories[2].totals[1..], [Total { level: Level::CheckFirst, count: 501, bytes: 125_251 }, Total { level: Level::YourDecision, count: 500, bytes: 125_250 }]);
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
        assert_eq!((s.rows.len(), s.rows_per_level, s.categories[2].totals[1].count), (20, 20, 400));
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
            ("\"rows_per_level\":200", "\"rows_per_level\":201"),
            // The totals and the rows do not say the same.
            ("\"count\":1", "\"count\":2"),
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
    fn a_level_the_rules_cannot_give_is_a_damaged_file() {
        let of = |kind, warned| {
            let mut s = Saved::new(&scan(1), &[group(GroupKind::OldInstallers, vec![]), group(GroupKind::Leftovers, vec![]), group(GroupKind::LargeUntouched, vec![])], Some(&group(GroupKind::Duplicates, vec![])));
            s.categories.iter_mut().find(|c| c.category == kind).unwrap().totals[0] = Total { level: Level::SafeToRemove, count: 1, bytes: 5 };
            s.rows = vec![Row { category: kind, level: Level::SafeToRemove, warned, path: "d/x".into(), is_dir: false, size: 5, changed: None, reason: String::new() }];
            decode(&serde_json::to_vec(&s).unwrap()).map(|_| ())
        };
        assert_eq!(of(GroupKind::OldInstallers, false), Ok(()));
        assert_eq!(of(GroupKind::OldInstallers, true), Err(Why::Damaged));
        for kind in [GroupKind::Leftovers, GroupKind::LargeUntouched, GroupKind::Duplicates] {
            assert_eq!(of(kind, false), Err(Why::Damaged), "{kind:?}");
        }
    }

    #[test]
    fn only_a_missing_file_is_no_scan() {
        assert_eq!(judge(Err(ErrorKind::NotFound)), LastScan::None);
        for (kind, why) in [(ErrorKind::PermissionDenied, Why::Denied), (ErrorKind::IsADirectory, Why::NotAFile), (ErrorKind::Other, Why::System), (ErrorKind::TimedOut, Why::System)] {
            assert_eq!(judge(Err(kind)), LastScan::NotReadable(why));
        }
        assert_eq!(judge(Ok(vec![])), LastScan::NotReadable(Why::Damaged));
        assert!(matches!(judge(Ok(saved().encode(MAX_BYTES).unwrap())), LastScan::Scan(_)));
        // The read stops one byte past the limit, which is enough to refuse it.
        let dir = TempDir::new("saved");
        std::fs::File::create(dir.join("f")).unwrap().set_len(MAX_BYTES as u64 * 3).unwrap();
        assert_eq!(read(&dir.join("f")), LastScan::NotReadable(Why::TooLarge));
    }

    #[test]
    fn the_file_follows_what_the_view_worked_out() {
        let dir = TempDir::new("saved");
        let path = dir.join(FILE_NAME);
        let rec = Recorder::new(path.clone());
        let now = || match read(&path) {
            LastScan::Scan(s) => s,
            other => panic!("{other:?}"),
        };
        let paths = |s: &Saved| s.rows.iter().map(|r| r.path.clone()).collect::<Vec<_>>();
        let dup = |items: &[&str]| group(GroupKind::Duplicates, items.iter().map(|p| cand(p, 1, Level::CheckFirst)).collect());
        rec.dupes(1, &dup(&["x"]));
        assert_eq!(read(&path), LastScan::None, "nothing without a scan");
        rec.groups(scan(5), &some_groups());
        assert_eq!((paths(&now()).len(), now().categories[3].state), (2, State::NotCompared));
        rec.dupes(4, &dup(&["x"]));
        assert_eq!(now().categories[3].state, State::NotCompared, "of another scan");
        rec.dupes(5, &dup(&["x", "y"]));
        assert_eq!(paths(&now()), ["d/a.zip", "d/setup.exe", "x", "y"]);
        // Worked out again after a removal: the duplicates stay.
        rec.groups(scan(5), &some_groups());
        assert_eq!(paths(&now()).len(), 4);
        rec.forget(&HashSet::from([Path::new("d")]), Some(dup(&["y"])));
        assert_eq!(paths(&now()), ["y"], "what the app removed is no candidate any more");
        assert_eq!(now().categories[1].totals[0].count, 0);
        rec.forget(&HashSet::from([Path::new("y")]), None);
        assert!(paths(&now()).is_empty());
        rec.groups(scan(6), &some_groups());
        assert_eq!(now().categories[3].state, State::NotCompared, "a new scan");
        rec.groups(Scan { finished: at(T0 - 9), ..scan(5) }, &[]);
        assert_eq!(now().scan_finished, T0, "an older scan does not replace a newer one");
        // Without a path nothing is written.
        let off = Recorder::default();
        off.groups(scan(1), &some_groups());
        off.forget(&HashSet::from([Path::new("d")]), None);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    /// The delete check's warning is known from the reason the group gives.
    #[test]
    fn a_warned_item_is_marked() {
        use crate::pro::diskdelete::{SystemPaths, Verdict};
        let found = vec![(Level::SafeToRemove, "why".to_string(), cand("d/a", 1, Level::SafeToRemove)), (Level::SafeToRemove, "why".to_string(), cand("d/b", 2, Level::SafeToRemove))];
        let g = Group::ready(GroupKind::OldInstallers, found, &SystemPaths::default(), &|p, _| if p.ends_with("a") { Verdict::Warn(vec!["in use".into()]) } else { Verdict::Allowed });
        let s = Saved::new(&scan(1), &[g], None);
        assert_eq!(s.rows.iter().map(|r| (r.path.as_str(), r.level, r.warned)).collect::<Vec<_>>(), [("d/b", Level::SafeToRemove, false), ("d/a", Level::CheckFirst, true)]);
    }
}
