//! Duplicate files (#339, rule 78). Started by the user only; runs on a worker thread with
//! progress and cancel. Files of the same size are compared by content on this PC: a hash of the
//! first 64 KiB, then of the whole file ([`std::hash::DefaultHasher`] in 1 MiB chunks), then the
//! members of each equal-hash set byte by byte against its first file. Only equality is kept:
//! no content, hash or excerpt is stored, logged or sent.
//!
//! Never opened: cloud placeholders and offline files (opening could download them), reparse
//! points. Skipped, counted by reason ([`Skips`]): those, files that cannot be read, that changed
//! since the scan, that carry extra data the comparison does not see (alternate data streams, a
//! resource fork), that the delete classifier blocks, and further hard links to a file already
//! seen (one file, not a duplicate).

use super::{inside, Candidate, Group, GroupKind, Level, UsedPath, SEP};
use crate::pro::diskdelete::{norm_path, ItemMeta, SystemPaths, Target, Verdict};
use crate::pro::diskspace::{allocated, Tree, F_HIDDEN, F_REPARSE};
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
    /// As the scan counts it: allocated blocks off Windows, the length on Windows.
    pub size: u64,
    /// The file's length when it was compared (0 before that).
    pub len: u64,
    /// From the scan, then as it was when the file was compared.
    #[serde(skip)]
    pub modified: Option<SystemTime>,
    /// Carries the mark Windows puts on downloaded files.
    pub web_mark: bool,
}

/// Files left out of the comparison, by reason.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Skips {
    pub unreadable: u64,
    pub cloud: u64,
    pub extra_data: u64,
    pub hard_link: u64,
    pub blocked: u64,
    pub changed: u64,
}

impl Skips {
    pub fn total(&self) -> u64 {
        self.unreadable + self.cloud + self.extra_data + self.hard_link + self.blocked + self.changed
    }

    /// "4 not compared: 1 could not be read, 3 cloud or offline"; empty when nothing was skipped.
    pub fn text(&self) -> String {
        let parts: Vec<String> = [
            (self.cloud, "cloud or offline"),
            (self.unreadable, "could not be read"),
            (self.changed, "changed or gone since the scan"),
            (self.blocked, "protected"),
            (self.extra_data, "with extra data streams"),
            (self.hard_link, "other names of the same file"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, w)| format!("{n} {w}"))
        .collect();
        if parts.is_empty() {
            String::new()
        } else {
            format!("{} not compared: {}", self.total(), parts.join(", "))
        }
    }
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
    pub skips: Skips,
}

/// The scanned files that may have a duplicate: at least [`DUP_MIN`], in the user area
/// ([`super::in_user_area`]), neither hidden nor a reparse point (cloud placeholders are), grouped
/// by size, only sizes with two or more files, biggest size first.
pub fn same_size(t: &Tree, sys: &SystemPaths, used: &[UsedPath], windows: bool) -> Vec<Vec<DupFile>> {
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
                    DupFile { path: t.file_path(f), size: f.size, len: 0, modified: f.modified(), web_mark: false }
                })
                .filter(|d| super::in_user_area(&norm_path(&d.path), sys, used, SEP, windows))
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

/// Makes sure one copy of every set stays when `targets` go. A set is at risk when each of its
/// files is a target or lies in a target folder. Then the set's own items are taken out, the kept
/// copy first; if the copies still all go (every one lies in a target folder), the folders
/// holding the kept copy are taken out as well. Returns how many targets it took out.
pub fn protect_kept(targets: &mut Vec<Target>, sets: &[DupSet]) -> usize {
    let before = targets.len();
    let at_risk = |targets: &[Target], s: &DupSet| !s.files.is_empty() && s.files.iter().all(|f| targets.iter().any(|t| f.path.starts_with(&t.path)));
    for s in sets {
        let Some(k) = s.files.get(s.keep) else { continue };
        if at_risk(targets, s) {
            targets.retain(|t| t.path != k.path);
        }
        if at_risk(targets, s) {
            targets.retain(|t| !s.files.iter().any(|f| f.path == t.path));
        }
        if at_risk(targets, s) {
            targets.retain(|t| !k.path.starts_with(&t.path));
        }
    }
    before - targets.len()
}

// ---------------------------------------------------------------- the check right before deleting

/// What must still hold when a duplicate is removed: both files as they were when compared.
#[derive(Clone, Debug, PartialEq)]
pub struct DupGuard {
    pub item: DupFile,
    pub kept: DupFile,
}

/// The guards of the `targets` that are duplicates: each against its set's kept copy, or, when
/// the kept copy goes too (selected in another group), against a copy that stays.
pub fn guards_for(targets: &[Target], sets: &[DupSet]) -> Vec<DupGuard> {
    let goes = |f: &DupFile| targets.iter().any(|t| f.path.starts_with(&t.path));
    let mut v = Vec::new();
    for s in sets {
        let Some(stays) = s.files.get(s.keep).filter(|f| !goes(f)).or_else(|| s.files.iter().find(|f| !goes(f))).or_else(|| s.files.get(s.keep)) else { continue };
        v.extend(s.files.iter().filter(|f| f.path != stays.path && targets.iter().any(|t| t.path == f.path)).map(|f| DupGuard { item: f.clone(), kept: stays.clone() }));
    }
    v
}

/// A file's length and modification time.
pub type Stat = (u64, Option<SystemTime>);

/// Length and modification time of a regular file now, without opening it or following a link.
pub fn stat_now(p: &Path) -> Option<Stat> {
    let md = std::fs::symlink_metadata(p).ok()?;
    md.is_file().then(|| (md.len(), md.modified().ok()))
}

/// Whether the duplicate may still go: the kept copy exists, and both files have the length and
/// modification time they had when they were compared. `Err` is the plain reason to skip it.
pub fn check_guard(g: &DupGuard, stat: &dyn Fn(&Path) -> Option<Stat>) -> Result<(), String> {
    let same = |f: &DupFile, now: Stat| f.modified.is_some() && now == (f.len, f.modified);
    match stat(&g.kept.path) {
        None => return Err(format!("the copy to keep is gone ({}), so this one stays", g.kept.path.display())),
        Some(now) if !same(&g.kept, now) => return Err(format!("the copy to keep changed since the comparison ({}), so this one stays", g.kept.path.display())),
        Some(_) => {}
    }
    match stat(&g.item.path) {
        None => Err("no longer exists".into()),
        Some(now) if !same(&g.item, now) => Err("changed since the comparison, so it stays".into()),
        Some(_) => Ok(()),
    }
}

/// The reason `target` must be skipped now, if a guard for it no longer holds.
pub fn guard_reason(target: &Path, guards: &[DupGuard]) -> Option<String> {
    guards.iter().filter(|g| g.item.path == target).find_map(|g| check_guard(g, &stat_now).err())
}

/// The candidate group of `sets`: every copy but the kept one, *Check first*, then the personal
/// rule and the classifier ([`Group::ready`]).
pub fn group(sets: &[DupSet], sys: &SystemPaths, classify: &dyn Fn(&Path, ItemMeta) -> Verdict) -> Group {
    let mut found = Vec::new();
    for s in sets {
        let Some(k) = s.files.get(s.keep) else { continue };
        for f in s.files.iter().enumerate().filter(|(i, _)| *i != s.keep).map(|(_, f)| f) {
            let level = Level::CheckFirst;
            let mark = if f.web_mark == k.web_mark { "" } else { ". Only one of the two carries the mark Windows puts on downloads" };
            let reason = format!("Same content as {} (kept: {}){mark}", k.path.display(), s.keep_why);
            found.push((level, reason, Candidate { path: f.path.clone(), size: f.size, is_dir: false, level, reason: String::new(), reparse: false, node: None, file: None }));
        }
    }
    Group::ready(GroupKind::Duplicates, found, sys, classify)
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

/// Data of a file the comparison does not see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    None,
    /// Only the mark Windows puts on downloads: compared, and the reason says when the copies
    /// differ in it.
    WebMark,
    Other,
}

/// Alternate data streams (Windows). `None` when it cannot be told.
#[cfg(windows)]
fn extra_data(p: &Path) -> Option<Extra> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_HANDLE_EOF;
    use windows::Win32::Storage::FileSystem::{FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard, WIN32_FIND_STREAM_DATA};
    let w = crate::pro::winutil::wide(&crate::pro::diskdelete::verbatim(p).to_string_lossy());
    let mut d = WIN32_FIND_STREAM_DATA::default();
    // SAFETY: `w` is NUL-terminated and `d` is the structure this information level fills.
    let h = match unsafe { FindFirstStreamW(PCWSTR(w.as_ptr()), FindStreamInfoStandard, &mut d as *mut _ as *mut _, None) } {
        Ok(h) => h,
        // No stream at all, or a file system without streams (FAT, exFAT: invalid parameter).
        Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() || e.code() == windows::Win32::Foundation::ERROR_INVALID_PARAMETER.to_hresult() => return Some(Extra::None),
        Err(_) => return None,
    };
    let mut out = Some(Extra::None);
    loop {
        let n = d.cStreamName.iter().position(|c| *c == 0).unwrap_or(d.cStreamName.len());
        let name = String::from_utf16_lossy(&d.cStreamName[..n]);
        match name.as_str() {
            "::$DATA" => {}
            ":Zone.Identifier:$DATA" => out = Some(Extra::WebMark),
            _ => {
                out = Some(Extra::Other);
                break;
            }
        }
        // SAFETY: `h` is an open find handle, `d` as above.
        if let Err(e) = unsafe { FindNextStreamW(h, &mut d as *mut _ as *mut _) } {
            if e.code() != ERROR_HANDLE_EOF.to_hresult() {
                out = None;
            }
            break;
        }
    }
    // SAFETY: closes the handle opened above, once.
    let _ = unsafe { FindClose(h) };
    out
}

/// A resource fork (macOS).
#[cfg(target_os = "macos")]
fn extra_data(p: &Path) -> Option<Extra> {
    match std::fs::metadata(p.join("..namedfork/rsrc")) {
        Ok(md) => Some(if md.len() > 0 { Extra::Other } else { Extra::None }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Extra::None),
        Err(_) => None,
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn extra_data(_: &Path) -> Option<Extra> {
    Some(Extra::None)
}

/// What the file system says about a file without opening it.
#[derive(Clone, Copy, Debug)]
pub struct Facts {
    pub is_file: bool,
    /// The size as the scan counts it ([`allocated`]).
    pub scan_size: u64,
    pub len: u64,
    pub modified: Option<SystemTime>,
    pub placeholder: bool,
}

/// A file opened for comparing: its bytes and its (volume, file id).
pub type Opened = (Box<dyn Read>, Option<(u64, u64)>);

/// The file system as the duplicate finder uses it (tests put a made-up one in its place).
pub trait Disk {
    fn facts(&self, p: &Path) -> std::io::Result<Facts>;
    /// See [`extra_data`]. Asked only for files that may be opened.
    fn extra_data(&self, p: &Path) -> Option<Extra>;
    fn open(&self, p: &Path) -> std::io::Result<Opened>;
}

/// The real file system.
pub struct RealDisk;

impl Disk for RealDisk {
    fn facts(&self, p: &Path) -> std::io::Result<Facts> {
        let md = std::fs::symlink_metadata(p)?;
        Ok(Facts { is_file: md.is_file(), scan_size: allocated(&md), len: md.len(), modified: md.modified().ok(), placeholder: placeholder(&md) })
    }

    fn extra_data(&self, p: &Path) -> Option<Extra> {
        extra_data(p)
    }

    fn open(&self, p: &Path) -> std::io::Result<Opened> {
        let f = open(p)?;
        let id = f.metadata().ok().and_then(|md| identity(&f, &md));
        Ok((Box::new(f), id))
    }
}

/// Makes a hasher (tests: one that makes every file collide).
pub type MakeHasher<'a> = &'a dyn Fn() -> Box<dyn Hasher>;

enum Stop {
    Cancelled,
    Unreadable,
}

struct Reader<'a> {
    buf: Vec<u8>,
    buf2: Vec<u8>,
    cancel: &'a AtomicBool,
    disk: &'a dyn Disk,
    hasher: MakeHasher<'a>,
    read: u64,
}

impl Reader<'_> {
    /// Hash of the first `limit` bytes (all with `None`).
    fn hash(&mut self, path: &Path, limit: Option<u64>) -> Result<u64, Stop> {
        let mut f = self.disk.open(path).map_err(|_| Stop::Unreadable)?.0;
        let mut h = (self.hasher)();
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
        let (mut fa, mut fb) = (self.disk.open(a).map_err(|_| Stop::Unreadable)?.0, self.disk.open(b).map_err(|_| Stop::Unreadable)?.0);
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            let na = read_full(fa.as_mut(), &mut self.buf).map_err(|_| Stop::Unreadable)?;
            let nb = read_full(fb.as_mut(), &mut self.buf2).map_err(|_| Stop::Unreadable)?;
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
fn read_full(f: &mut dyn Read, buf: &mut [u8]) -> std::io::Result<usize> {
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
    find_with(groups, sys, allowed, cancel, progress, &RealDisk, &|| Box::new(std::hash::DefaultHasher::new()))
}

/// [`find`] on a given file system and with a given hash.
pub fn find_with(groups: Vec<Vec<DupFile>>, sys: &SystemPaths, allowed: &dyn Fn(&Path, u64) -> bool, cancel: &AtomicBool, progress: &mut dyn FnMut(&Progress), disk: &dyn Disk, hasher: MakeHasher) -> Option<Vec<DupSet>> {
    let mut p = Progress { files_total: groups.iter().map(|g| g.len() as u64).sum(), ..Default::default() };
    let mut r = Reader { buf: vec![0; CHUNK], buf2: vec![0; CHUNK], cancel, disk, hasher, read: 0 };
    let mut sets = Vec::new();
    progress(&p);
    for g in groups {
        let n = g.len() as u64;
        match find_in(g, &mut r, allowed, &mut p.skips) {
            Ok(found) => {
                for files in found {
                    if let Some((keep, keep_why)) = keeper(&files, sys, SEP) {
                        sets.push(DupSet { size: files[0].size, files, keep, keep_why });
                    }
                }
            }
            Err(Stop::Cancelled) => return None,
            Err(Stop::Unreadable) => p.skips.unreadable += n,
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

/// Why a file is left out, or the file with its length and time as they are now. Nothing is
/// opened before the file system said it is a plain local file.
fn usable(mut f: DupFile, disk: &dyn Disk, allowed: &dyn Fn(&Path, u64) -> bool, ids: &mut std::collections::HashSet<(u64, u64)>, skips: &mut Skips) -> Option<DupFile> {
    if !allowed(&f.path, f.size) {
        skips.blocked += 1;
        return None;
    }
    let Ok(facts) = disk.facts(&f.path) else {
        skips.changed += 1;
        return None;
    };
    if facts.placeholder {
        skips.cloud += 1;
        return None;
    }
    // Like with like: the scan's size against the size counted the same way now.
    if !facts.is_file || facts.scan_size != f.size {
        skips.changed += 1;
        return None;
    }
    match disk.extra_data(&f.path) {
        Some(Extra::None) => {}
        Some(Extra::WebMark) => f.web_mark = true,
        Some(Extra::Other) => {
            skips.extra_data += 1;
            return None;
        }
        None => {
            skips.unreadable += 1;
            return None;
        }
    }
    // No identity, no way to rule out a hard link: counts as unreadable.
    let Some(id) = disk.open(&f.path).ok().and_then(|o| o.1) else {
        skips.unreadable += 1;
        return None;
    };
    if !ids.insert(id) {
        skips.hard_link += 1; // a second name of the same file is no duplicate
        return None;
    }
    f.len = facts.len;
    f.modified = facts.modified;
    Some(f)
}

/// The duplicate sets of one size group.
fn find_in(g: Vec<DupFile>, r: &mut Reader, allowed: &dyn Fn(&Path, u64) -> bool, skipped: &mut Skips) -> Result<Vec<Vec<DupFile>>, Stop> {
    // Who may be compared at all, before any content is read.
    let mut ids = std::collections::HashSet::new();
    let mut ok = Vec::new();
    for f in g {
        if r.cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        ok.extend(usable(f, r.disk, allowed, &mut ids, skipped));
    }
    if ok.len() < 2 {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    // The same length (off Windows the scan's size is in blocks) and the same head.
    for class in split(ok, |f| Ok(unreadable_is_none(r.hash(&f.path, Some(HEAD)), skipped)?.map(|h| (f.len, h))))? {
        for class in split(class, |f| unreadable_is_none(r.hash(&f.path, None), skipped))? {
            // Byte by byte against the first file: a hash is never taken as proof.
            let mut it = class.into_iter();
            let Some(first) = it.next() else { continue };
            let mut same = vec![first];
            for f in it {
                match r.same(&same[0].path, &f.path) {
                    Ok(true) => same.push(f),
                    Ok(false) => {}
                    Err(Stop::Unreadable) => skipped.unreadable += 1,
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
fn unreadable_is_none(r: Result<u64, Stop>, skipped: &mut Skips) -> Result<Option<u64>, Stop> {
    match r {
        Ok(h) => Ok(Some(h)),
        Err(Stop::Unreadable) => {
            skipped.unreadable += 1;
            Ok(None)
        }
        Err(Stop::Cancelled) => Err(Stop::Cancelled),
    }
}
