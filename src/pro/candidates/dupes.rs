//! Duplicate files (#339, rule 78). Started by the user only; runs on a worker thread with
//! progress and cancel. Files of the same size are compared by content on this PC: a hash of the
//! first 64 KiB, then of the whole file ([`std::hash::DefaultHasher`] in 1 MiB chunks), then the
//! members of each equal-hash set byte by byte against its first file. Only equality is kept:
//! no content, hash or excerpt is stored, logged or sent.
//!
//! Never opened: cloud placeholders and offline files (opening could download them), reparse
//! points. Skipped: files that cannot be read, that changed size since the scan, that the delete
//! classifier blocks, and further hard links to a file already seen (one file, not a duplicate).

use super::{inside, is_personal, Candidate, Group, GroupKind, Level, SEP};
use crate::pro::diskdelete::{norm_path, ItemMeta, SystemPaths, Target, Verdict};
use crate::pro::diskspace::{Tree, F_HIDDEN, F_REPARSE};
use serde::Serialize;
use std::collections::HashMap;
use std::hash::Hasher;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

/// Files smaller than this are not compared.
pub const DUP_MIN: u64 = 1 << 20;
const HEAD: u64 = 64 << 10;
const CHUNK: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DupFile {
    pub path: PathBuf,
    pub size: u64,
    #[serde(skip)]
    pub modified: Option<SystemTime>,
}

/// Files with the same content. `files[keep]` stays.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DupSet {
    pub size: u64,
    pub files: Vec<DupFile>,
    pub keep: usize,
    /// Why that copy stays, as the end of "Kept: ...".
    pub keep_why: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_read: u64,
    pub sets: usize,
    /// Files left out (unreadable, placeholder, hard link, blocked, changed).
    pub skipped: u64,
}

/// The scanned files that may have a duplicate: at least [`DUP_MIN`], in the user area
/// ([`super::in_user_area`]), neither hidden nor a reparse point (cloud placeholders are), grouped
/// by size, only sizes with two or more files, biggest size first.
pub fn same_size(t: &Tree, sys: &SystemPaths, windows: bool) -> Vec<Vec<DupFile>> {
    let mut by: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, f) in t.files.iter().enumerate() {
        if f.size >= DUP_MIN && f.flags & (F_HIDDEN | F_REPARSE) == 0 {
            by.entry(f.size).or_default().push(i);
        }
    }
    let mut out: Vec<Vec<DupFile>> = by
        .into_values()
        .filter(|v| v.len() >= 2)
        .map(|v| {
            v.into_iter()
                .map(|i| {
                    let f = &t.files[i];
                    DupFile { path: t.file_path(f), size: f.size, modified: f.modified() }
                })
                .filter(|d| super::in_user_area(&norm_path(&d.path), sys, SEP, windows))
                .collect::<Vec<_>>()
        })
        .filter(|v| v.len() >= 2)
        .collect();
    for g in &mut out {
        g.sort_by(|a, b| a.path.cmp(&b.path));
    }
    out.sort_by(|a, b| b[0].size.cmp(&a[0].size).then_with(|| a[0].path.cmp(&b[0].path)));
    out
}

// ---------------------------------------------------------------- which copy stays (pure)

/// In Downloads or a temp folder: the copy there goes first.
fn in_transit(norm: &str, sys: &SystemPaths, sep: char) -> bool {
    sys.known.iter().any(|(k, l)| *l == "Downloads" && inside(norm, k, sep)) || inside(norm, &sys.temp, sep) || sys.unix.temp.iter().any(|t| inside(norm, t, sep))
}

/// The copy that stays and why. The first of: a copy outside Downloads and temp folders, the
/// oldest modification time (a copy with a date before one without), the fewest path parts, the
/// first path in alphabetical order. The reason names the first of these that told the kept copy
/// from the next best one. `None` for an empty list.
pub fn keeper(files: &[DupFile], sys: &SystemPaths, sep: char) -> Option<(usize, String)> {
    let key = |f: &DupFile| {
        let norm = norm_path(&f.path);
        (in_transit(&norm, sys, sep), f.modified.is_none(), f.modified, f.path.components().count(), f.path.clone())
    };
    let keys: Vec<_> = files.iter().map(key).collect();
    let best = (0..keys.len()).min_by(|&a, &b| keys[a].cmp(&keys[b]))?;
    let next = (0..keys.len()).filter(|&i| i != best).min_by(|&a, &b| keys[a].cmp(&keys[b]));
    let why = match next.map(|n| (&keys[best], &keys[n])) {
        None => "the only copy",
        Some((k, n)) if k.0 != n.0 => "it is outside Downloads and temp folders",
        Some((k, n)) if (k.1, k.2) != (n.1, n.2) => "it is the oldest copy",
        Some((k, n)) if k.3 != n.3 => "it has the shortest path",
        Some(_) => "it comes first in alphabetical order",
    };
    Some((best, why.to_string()))
}

/// Takes the kept copy of a set out of `targets` when every copy of the set is in them (another
/// group listed it too, say): one copy always stays. Returns how many it took out.
pub fn protect_kept(targets: &mut Vec<Target>, sets: &[DupSet]) -> usize {
    let mut drop: Vec<&Path> = Vec::new();
    for s in sets {
        if s.files.iter().all(|f| targets.iter().any(|t| t.path == f.path)) {
            if let Some(k) = s.files.get(s.keep) {
                drop.push(&k.path);
            }
        }
    }
    let before = targets.len();
    targets.retain(|t| !drop.contains(&t.path.as_path()));
    before - targets.len()
}

/// The candidate group of `sets`: every copy but the kept one, *Your decision* for personal
/// files, *Check first* otherwise, then [`super::capped`] by the classifier.
pub fn group(sets: &[DupSet], sys: &SystemPaths, classify: &dyn Fn(&Path, ItemMeta) -> Verdict) -> Group {
    let mut found = Vec::new();
    for s in sets {
        let Some(k) = s.files.get(s.keep) else { continue };
        for f in s.files.iter().enumerate().filter(|(i, _)| *i != s.keep).map(|(_, f)| f) {
            let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let level = if is_personal(&name, &norm_path(&f.path), sys, SEP) { Level::YourDecision } else { Level::CheckFirst };
            let reason = format!("Same content as {} (kept: {})", k.path.display(), s.keep_why);
            found.push((level, reason, Candidate { path: f.path.clone(), size: f.size, is_dir: false, level, reason: String::new(), node: None, file: None }));
        }
    }
    Group::ready(GroupKind::Duplicates, found, classify)
}

// ---------------------------------------------------------------- reading (worker thread)

/// A cloud placeholder or offline file whose data opening it could fetch, or a reparse point.
#[cfg(windows)]
fn placeholder(md: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // REPARSE_POINT, OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS
    md.file_attributes() & (0x400 | 0x1000 | 0x4_0000 | 0x40_0000) != 0
}

/// A dataless (iCloud "optimized") file.
#[cfg(target_os = "macos")]
fn placeholder(md: &std::fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    const SF_DATALESS: u32 = 0x4000_0000;
    md.st_flags() & SF_DATALESS != 0
}

#[cfg(not(any(windows, target_os = "macos")))]
fn placeholder(_md: &std::fs::Metadata) -> bool {
    false
}

/// (volume, file id) of an open file: two names with the same identity are hard links.
#[cfg(windows)]
fn identity(f: &std::fs::File, _md: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: a valid open handle and a plain out-structure.
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut info) }.ok()?;
    Some((u64::from(info.dwVolumeSerialNumber), (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)))
}

#[cfg(unix)]
fn identity(_f: &std::fs::File, md: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((md.dev(), md.ino()))
}

#[cfg(not(any(windows, unix)))]
fn identity(_f: &std::fs::File, _md: &std::fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// Opens for reading. On Linux without updating the last access where the system allows it
/// (`O_NOATIME`, the owner's files only), so comparing does not make files look used.
fn open(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(f) = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOATIME).open(path) {
            return Ok(f);
        }
    }
    std::fs::File::open(path)
}

enum Stop {
    Cancelled,
    Unreadable,
}

struct Reader<'a> {
    buf: Vec<u8>,
    buf2: Vec<u8>,
    cancel: &'a AtomicBool,
    read: u64,
}

impl Reader<'_> {
    /// Hash of the first `limit` bytes (all with `None`).
    fn hash(&mut self, path: &Path, limit: Option<u64>) -> Result<u64, Stop> {
        let mut f = open(path).map_err(|_| Stop::Unreadable)?;
        let mut h = std::hash::DefaultHasher::new();
        let mut left = limit.unwrap_or(u64::MAX);
        while left > 0 {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            let want = (left.min(CHUNK as u64)) as usize;
            let n = f.read(&mut self.buf[..want]).map_err(|_| Stop::Unreadable)?;
            if n == 0 {
                break;
            }
            h.write(&self.buf[..n]);
            self.read += n as u64;
            left -= n as u64;
        }
        Ok(h.finish())
    }

    /// The two files hold the same bytes.
    fn same(&mut self, a: &Path, b: &Path) -> Result<bool, Stop> {
        let (mut fa, mut fb) = (open(a).map_err(|_| Stop::Unreadable)?, open(b).map_err(|_| Stop::Unreadable)?);
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            let na = read_full(&mut fa, &mut self.buf).map_err(|_| Stop::Unreadable)?;
            let nb = read_full(&mut fb, &mut self.buf2).map_err(|_| Stop::Unreadable)?;
            self.read += (na + nb) as u64;
            if na != nb || self.buf[..na] != self.buf2[..nb] {
                return Ok(false);
            }
            if na == 0 {
                return Ok(true);
            }
        }
    }
}

/// Reads until `buf` is full or the file ends.
fn read_full(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Splits `files` into classes of equal `key` (computed per file; `None` drops the file),
/// keeping only classes of two or more, in first-seen order.
fn split<K: Eq + std::hash::Hash + Clone>(files: Vec<DupFile>, mut key: impl FnMut(&DupFile) -> Result<Option<K>, Stop>) -> Result<Vec<Vec<DupFile>>, Stop> {
    let mut order: Vec<K> = Vec::new();
    let mut by: HashMap<K, Vec<DupFile>> = HashMap::new();
    for f in files {
        if let Some(k) = key(&f)? {
            if !by.contains_key(&k) {
                order.push(k.clone());
            }
            by.entry(k).or_default().push(f);
        }
    }
    Ok(order.into_iter().filter_map(|k| by.remove(&k)).filter(|v| v.len() >= 2).collect())
}

/// Finds the duplicate sets among `groups` (from [`same_size`]). `allowed(path, size)` is false
/// for a file the delete classifier blocks. `progress` is called after each file and each size
/// group. `None` when cancelled (nothing partial is kept).
pub fn find(groups: Vec<Vec<DupFile>>, sys: &SystemPaths, allowed: &dyn Fn(&Path, u64) -> bool, cancel: &AtomicBool, progress: &mut dyn FnMut(&Progress)) -> Option<Vec<DupSet>> {
    let mut p = Progress { files_total: groups.iter().map(|g| g.len() as u64).sum(), ..Default::default() };
    let mut r = Reader { buf: vec![0; CHUNK], buf2: vec![0; CHUNK], cancel, read: 0 };
    let mut sets = Vec::new();
    progress(&p);
    for g in groups {
        let n = g.len() as u64;
        match find_in(g, &mut r, allowed, &mut p.skipped) {
            Ok(found) => {
                for files in found {
                    if let Some((keep, keep_why)) = keeper(&files, sys, SEP) {
                        sets.push(DupSet { size: files[0].size, files, keep, keep_why });
                    }
                }
            }
            Err(Stop::Cancelled) => return None,
            Err(Stop::Unreadable) => p.skipped += n,
        }
        p.files_done += n;
        p.bytes_read = r.read;
        p.sets = sets.len();
        progress(&p);
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
    }
    Some(sets)
}

/// The duplicate sets of one size group.
fn find_in(g: Vec<DupFile>, r: &mut Reader, allowed: &dyn Fn(&Path, u64) -> bool, skipped: &mut u64) -> Result<Vec<Vec<DupFile>>, Stop> {
    // Who may be compared at all, before any content is read.
    let mut ids = std::collections::HashSet::new();
    let mut ok = Vec::new();
    for f in g {
        let usable = allowed(&f.path, f.size)
            && match std::fs::symlink_metadata(&f.path) {
                Ok(md) if md.is_file() && !placeholder(&md) && md.len() == f.size => match open(&f.path).ok().and_then(|h| identity(&h, &md)) {
                    Some(id) => ids.insert(id), // a second name of the same file is no duplicate
                    None => false, // no identity, no way to rule out a hard link
                },
                _ => false,
            };
        if usable {
            ok.push(f);
        } else {
            *skipped += 1;
        }
    }
    if ok.len() < 2 {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for class in split(ok, |f| unreadable_is_none(r.hash(&f.path, Some(HEAD)), skipped))? {
        for class in split(class, |f| unreadable_is_none(r.hash(&f.path, None), skipped))? {
            // Byte by byte against the first file: a hash is never taken as proof.
            let mut it = class.into_iter();
            let Some(first) = it.next() else { continue };
            let mut same = vec![first];
            for f in it {
                match r.same(&same[0].path, &f.path) {
                    Ok(true) => same.push(f),
                    Ok(false) => {}
                    Err(Stop::Unreadable) => *skipped += 1,
                    Err(Stop::Cancelled) => return Err(Stop::Cancelled),
                }
            }
            if same.len() >= 2 {
                out.push(same);
            }
        }
    }
    Ok(out)
}

/// An unreadable file drops out (counted); a cancel stops everything.
fn unreadable_is_none(r: Result<u64, Stop>, skipped: &mut u64) -> Result<Option<u64>, Stop> {
    match r {
        Ok(h) => Ok(Some(h)),
        Err(Stop::Unreadable) => {
            *skipped += 1;
            Ok(None)
        }
        Err(Stop::Cancelled) => Err(Stop::Cancelled),
    }
}
