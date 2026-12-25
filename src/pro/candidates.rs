//! Clean-up candidates (#339): what TMOP works out from the last scan and from what it knows
//! about the PC, each item with a reason in plain English and a level. Nothing here deletes:
//! removing goes through the Disk Space confirm dialog and [`super::diskdelete::run`], to the
//! Recycle Bin / Trash only.
//!
//! The rules (TESTING.md, rules 73-78):
//!
//! 73. Every candidate has a reason and one of three levels: *Safe to remove*, *Check first* or
//!     *Your decision*. Personal files (documents, pictures, videos, music, recordings, or anything
//!     in those user folders) are *Your decision*: TMOP does not judge them ([`is_personal`]).
//! 74. A candidate is never safer than the delete classifier allows ([`capped`]): a Blocked item
//!     is never a candidate, a Warn item is at most *Check first*, with the classifier's reasons
//!     added to its own.
//! 75. Leftovers of removed apps ([`leftover_call`]): a folder directly in a per-user app data
//!     folder (Roaming, Local, LocalLow, Local\Programs) or a per-machine one (Program Files,
//!     ProgramData) that no installed app, service, startup entry or running program points into
//!     or out of, whose name matches no installed app or publisher ([`names::folder_app`]), that is
//!     no well-known shared folder, that was fully read, and in which no file changed for
//!     [`LEFTOVER_IDLE_DAYS`]. Always *Check first*. Windows only.
//! 76. Old installers and archives ([`installer_call`]) in Downloads and on the Desktop: setup
//!     files, archives and disk images not changed for [`INSTALLER_OLD_DAYS`] are *Check first*;
//!     an installer whose name matches exactly one installed app ([`names::match_installer`]) with
//!     the same or a newer installed version is *Safe to remove* after [`INSTALLER_MATCHED_DAYS`].
//! 77. Large files not touched for a long time ([`untouched_call`]): at least [`LARGE_MIN`] bytes,
//!     outside program and app data folders ([`in_user_area`]), not changed for
//!     [`LARGE_IDLE_DAYS`], and not opened within that time where the system recorded an access.
//!     A missing or possibly stale last-access day never means "never used"; it only keeps the
//!     wording careful. The scan record stays 32 bytes.
//! 78. Duplicates ([`dupes`]): only when the user starts it; same size first, then the content is
//!     compared on this PC (a std hash in chunks, then byte by byte), never stored, logged or sent.
//!     Unreadable files, cloud placeholders and offline files (never opened, so nothing is
//!     downloaded), other hard links to the same file and Blocked files are skipped. One copy of
//!     each set always stays ([`dupes::keeper`], [`dupes::protect_kept`]). Nothing is pre-ticked.

pub mod dupes;
pub mod names;

use super::diskdelete::{ItemMeta, Rules, SystemPaths, Target, Verdict};
use super::diskspace::{ext_of, Tree, F_HIDDEN, F_REPARSE, NO_PARENT};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A leftover's files all older than this many days.
pub const LEFTOVER_IDLE_DAYS: u64 = 180;
/// Leftovers smaller than this are not worth a line.
pub const LEFTOVER_MIN: u64 = 1 << 20;
/// Setup files, archives and disk images older than this many days.
pub const INSTALLER_OLD_DAYS: u64 = 90;
/// An installer of an app installed in the same or a newer version, older than this many days.
pub const INSTALLER_MATCHED_DAYS: u64 = 7;
/// "Large": at least this many bytes.
pub const LARGE_MIN: u64 = 256 << 20;
/// Not changed (nor, where recorded, opened) for this many days.
pub const LARGE_IDLE_DAYS: u64 = 365;
/// At most this many large files are listed (the biggest).
pub const LARGE_LIMIT: usize = 500;

// ---------------------------------------------------------------- levels (rules 73, 74)

/// How sure TMOP is about removing a candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// TMOP knows what it is and that nothing needs it.
    SafeToRemove,
    /// Probably not needed, but TMOP can't be sure: look before removing.
    CheckFirst,
    /// A personal file: TMOP does not judge it.
    YourDecision,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::SafeToRemove => "Safe to remove",
            Level::CheckFirst => "Check first",
            Level::YourDecision => "Your decision",
        }
    }

    /// Ticked when the list is shown. Nothing is: every candidate is a conclusion TMOP drew, not
    /// a fixed cache location, so even *Safe to remove* waits for the user's tick.
    pub fn preticked(self) -> bool {
        false
    }
}

/// The level a candidate may have once the delete classifier has spoken: `None` (not a
/// candidate) for Blocked, *Check first* for Warn (whatever the rule proposed: the classifier's
/// concern outranks both "safe" and "not judged"), the proposed level for Allowed. Rule 74.
pub fn capped(proposed: Level, verdict: &Verdict) -> Option<Level> {
    match verdict {
        Verdict::Blocked(_) => None,
        Verdict::Warn(_) => Some(Level::CheckFirst),
        Verdict::Allowed => Some(proposed),
    }
}

/// The rule's reason with the classifier's warnings added ("...; the delete check warns: ...").
pub fn with_warnings(reason: &str, verdict: &Verdict) -> String {
    match verdict {
        Verdict::Warn(w) if !w.is_empty() => format!("{reason}. The delete check warns: {}", w.join("; ")),
        _ => reason.to_string(),
    }
}

// ---------------------------------------------------------------- groups

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    Leftovers,
    OldInstallers,
    LargeUntouched,
    Duplicates,
}

impl GroupKind {
    pub const ALL: [GroupKind; 4] = [GroupKind::Leftovers, GroupKind::OldInstallers, GroupKind::LargeUntouched, GroupKind::Duplicates];

    pub fn title(self) -> &'static str {
        match self {
            GroupKind::Leftovers => "Leftovers of removed apps",
            GroupKind::OldInstallers => "Old installers and archives",
            GroupKind::LargeUntouched => "Large files not changed for a year",
            GroupKind::Duplicates => "Duplicate files",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            GroupKind::Leftovers => "App data and program folders that nothing installed or running uses, unchanged for 6 months",
            GroupKind::OldInstallers => "Setup files, archives and disk images in Downloads and on the Desktop",
            GroupKind::LargeUntouched => "Files of 256 MB or more outside program and app data folders",
            GroupKind::Duplicates => "Same size and same content; one copy always stays. Compares file contents on this PC",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Candidate {
    pub path: PathBuf,
    pub size: u64,
    pub is_dir: bool,
    pub level: Level,
    pub reason: String,
    /// Scan tree node (folders) or index into `Tree::files` (files) of the tree it was found in.
    #[serde(skip)]
    pub node: Option<u32>,
    #[serde(skip)]
    pub file: Option<usize>,
}

impl Candidate {
    pub fn target(&self) -> Target {
        Target { path: self.path.clone(), size: self.size, is_dir: self.is_dir, node: self.node, file: self.file }
    }
}

/// Whether a group could be worked out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "why", rename_all = "snake_case")]
pub enum GroupState {
    Ready,
    /// This OS has no source for it yet.
    NotAvailable(String),
    /// A source could not be read or is outside the scan; the reason is shown, never "nothing found".
    NotRead(String),
}

pub const NOT_AVAILABLE: &str = "Not available on this system yet";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Group {
    pub kind: GroupKind,
    pub state: GroupState,
    /// Biggest first.
    pub items: Vec<Candidate>,
    pub bytes: u64,
    /// Items the rule found that the delete classifier blocks (not listed).
    pub blocked: usize,
}

impl Group {
    pub fn new(kind: GroupKind, state: GroupState) -> Group {
        Group { kind, state, items: Vec::new(), bytes: 0, blocked: 0 }
    }

    /// A ready group of what `found` (rule level, reason, item) leaves after the classifier.
    pub fn ready(kind: GroupKind, found: Vec<(Level, String, Candidate)>, classify: &dyn Fn(&Path, ItemMeta) -> Verdict) -> Group {
        let mut g = Group::new(kind, GroupState::Ready);
        for (proposed, reason, mut c) in found {
            let v = classify(&c.path, ItemMeta { is_dir: c.is_dir, size: c.size, is_reparse: false });
            match capped(proposed, &v) {
                Some(level) => {
                    c.level = level;
                    c.reason = with_warnings(&reason, &v);
                    g.items.push(c);
                }
                None => g.blocked += 1,
            }
        }
        g.items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
        g.bytes = g.items.iter().map(|c| c.size).sum();
        g
    }

    /// Drops the items at `gone` (deleted meanwhile).
    pub fn forget(&mut self, gone: &std::collections::HashSet<&Path>) {
        self.items.retain(|c| !gone.contains(c.path.as_path()));
        self.bytes = self.items.iter().map(|c| c.size).sum();
    }
}

// ---------------------------------------------------------------- what TMOP knows about the PC

/// An installed app as the candidates need it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AppRef {
    pub name: String,
    pub publisher: String,
    pub version: String,
}

/// A path something on the PC uses: an app's install folder (`dir`), a service or driver image,
/// a startup entry's target, a running program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsedPath {
    /// Normalised ([`super::diskdelete::norm_path`]).
    pub path: String,
    pub what: String,
    pub dir: bool,
}

/// Whether the system keeps the last-access time of files up to date.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessClock {
    /// It does (Windows: last-access updates switched on).
    Kept,
    /// It does not (Windows: switched off, often the default on large drives).
    Off,
    /// Not known (Linux and macOS: depends on the mount options).
    #[default]
    Unknown,
}

/// Windows' `NtfsDisableLastAccessUpdate` value: bit 0 set means updates are off; the high bit
/// only says who manages it. No value is not known (older systems: updates on, but a guess).
pub fn access_clock_from(value: Option<u32>) -> AccessClock {
    match value {
        Some(v) if v & 1 == 1 => AccessClock::Off,
        Some(_) => AccessClock::Kept,
        None => AccessClock::Unknown,
    }
}

/// Everything the candidate rules read besides the scan tree.
#[derive(Clone, Debug)]
pub struct Inputs {
    pub sys: SystemPaths,
    /// The installed apps, or why they could not be read.
    pub apps: Result<Vec<AppRef>, String>,
    pub used: Vec<UsedPath>,
    pub access: AccessClock,
    /// The Windows inventory (services, startup entries, app data folders) the leftovers need.
    pub windows: bool,
    pub now: SystemTime,
}

impl Inputs {
    /// From the delete rules (system paths and inventory) plus the apps list.
    pub fn new(rules: &Rules, apps: Result<Vec<AppRef>, String>, access: AccessClock, windows: bool, now: SystemTime) -> Inputs {
        let inv = &rules.inv;
        let mut used = Vec::new();
        used.extend(inv.app_dirs.iter().map(|(p, n)| UsedPath { path: p.clone(), what: format!("installed app {n}"), dir: true }));
        used.extend(inv.service_images.iter().map(|(p, n)| UsedPath { path: p.clone(), what: format!("service or driver {n}"), dir: false }));
        used.extend(inv.startup_targets.iter().map(|(p, n)| UsedPath { path: p.clone(), what: format!("startup entry {n}"), dir: false }));
        used.extend(inv.process_exes.iter().map(|(p, _, n)| UsedPath { path: p.clone(), what: format!("running program {n}"), dir: false }));
        Inputs { sys: rules.sys.clone(), apps, used, access, windows, now }
    }
}

/// The installed apps from [`super::apps::read`]. Worker thread.
pub fn read_apps() -> Result<Vec<AppRef>, String> {
    super::apps::read().map(|v| v.into_iter().map(|a| AppRef { name: a.name, publisher: a.publisher, version: a.version }).collect())
}

/// Whether this system keeps last-access times (Windows registry; elsewhere not known).
pub fn read_access_clock() -> AccessClock {
    #[cfg(windows)]
    {
        use super::winutil::{Key, View};
        use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
        access_clock_from(Key::open(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\FileSystem", View::Default).and_then(|k| k.u32("NtfsDisableLastAccessUpdate")))
    }
    #[cfg(not(windows))]
    {
        AccessClock::Unknown
    }
}

// ---------------------------------------------------------------- path helpers (pure)

/// `n == dir` or `n` is below `dir`, whole components, both normalised with separator `sep`.
pub fn inside(n: &str, dir: &str, sep: char) -> bool {
    if dir.is_empty() {
        return false;
    }
    n == dir || (n.len() > dir.len() && n.starts_with(dir) && (dir.ends_with(sep) || n[dir.len()..].starts_with(sep)))
}

/// This OS's separator in normalised paths.
pub const SEP: char = if cfg!(windows) { '\\' } else { '/' };

/// Whole days from `then` to `now`; `None` without a time or for a time in the future.
pub fn days_since(then: Option<SystemTime>, now: SystemTime) -> Option<u64> {
    now.duration_since(then?).ok().map(|d| d.as_secs() / 86_400)
}

/// "45 days", "14 months", "3 years".
pub fn age_text(days: u64) -> String {
    let unit = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    match days {
        0..=59 => unit(days, "day", "days"),
        60..=729 => unit(days / 30, "month", "months"),
        _ => unit(days / 365, "year", "years"),
    }
}

const PERSONAL_EXT: &[&str] = &[
    // documents
    "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "pdf", "rtf", "pages", "numbers", "key", "epub",
    // pictures
    "jpg", "jpeg", "png", "gif", "heic", "heif", "webp", "bmp", "tif", "tiff", "raw", "cr2", "cr3", "nef", "arw", "dng", "orf", "rw2", "psd", "svg",
    // videos and recordings
    "mp4", "mov", "avi", "mkv", "wmv", "m4v", "mts", "m2ts", "3gp", "webm", "flv", "mpg", "mpeg", "vob",
    // music and audio recordings
    "mp3", "wav", "flac", "m4a", "aac", "ogg", "wma", "opus", "aiff", "aif", "alac",
];

/// The user folders whose contents are personal.
const PERSONAL_FOLDERS: &[&str] = &["Documents", "Pictures", "Videos", "Music", "Movies", "Desktop"];

/// A personal file or folder: a document, picture, video, recording or music file by its
/// extension, or anything in the user's Documents, Pictures, Videos, Music, Movies or Desktop
/// folder or OneDrive. `norm` is normalised with separator `sep`. Rule 73.
pub fn is_personal(name: &str, norm: &str, sys: &SystemPaths, sep: char) -> bool {
    PERSONAL_EXT.contains(&ext_of(name).as_str()) || sys.known.iter().any(|(k, label)| PERSONAL_FOLDERS.contains(label) && inside(norm, k, sep)) || sys.onedrive.iter().any(|o| inside(norm, o, sep))
}

/// Where the user's own files live: not in the Windows folder, Program Files, ProgramData, an
/// AppData folder, a `$` folder at a drive's top or `Windows.old`; off Windows not in a hidden
/// (dot) folder, `Library` or a system tree (`/usr`, `/etc`, `/var`, `/opt`...). `norm` is
/// normalised with separator `sep`; `windows` picks the rule set.
pub fn in_user_area(norm: &str, sys: &SystemPaths, sep: char, windows: bool) -> bool {
    let comps: Vec<&str> = norm.split(sep).filter(|c| !c.is_empty()).collect();
    if windows {
        let sys_dirs = std::iter::once(&sys.system_root).chain(sys.program_files.iter()).chain(std::iter::once(&sys.program_data)).chain(sys.appdata.iter());
        if sys_dirs.into_iter().any(|d| inside(norm, d, sep)) {
            return false;
        }
        let top = comps.get(1).copied().unwrap_or("");
        return !(top.starts_with('$') || top == "windows.old");
    }
    const SYSTEM: &[&str] = &["usr", "etc", "var", "opt", "bin", "sbin", "lib", "lib32", "lib64", "libx32", "boot", "snap", "proc", "sys", "dev", "srv", "system", "library", "applications", "private", "cores", "nix"];
    if comps.first().is_some_and(|c| SYSTEM.contains(&c.to_lowercase().as_str())) {
        return false;
    }
    !comps.iter().any(|c| c.starts_with('.') || c.eq_ignore_ascii_case("library"))
}

// ---------------------------------------------------------------- leftovers (rule 75)

/// Folder names that are never leftovers: shared by many apps, Windows, drivers, runtimes and
/// package caches of tools. Compared lower-case, whole name.
const SHARED: &[&str] = &[
    "microsoft", "windows", "windowsapps", "common files", "internet explorer", "microsoft.net", "dotnet", "reference assemblies", "msbuild", "modifiablewindowsapps", "uninstall information",
    "windows kits", "microsoft sdks", "iis", "iis express", "packages", "programs", "temp", "tmp", "crashdumps", "d3dscache", "connecteddevicesplatform", "comms", "publishers", "virtualstore",
    "history", "package cache", "packagemanagement", "nuget", "npm", "npm-cache", "pip", "pypa", "yarn", "pnpm", "cargo", "rustup", "go", "gradle", "maven", "java", "oracle", "nvidia",
    "nvidia corporation", "amd", "ati", "ati technologies", "intel", "intel corporation", "realtek", "dell", "hp", "hewlett-packard", "lenovo", "asus", "acer", "qualcomm", "synaptics", "drivers",
    "driverstore", "ssh", "gnupg", "fonts", "identities", "application data", "desktop", "documents", "downloads", "music", "pictures", "videos", "saved games", "usoshared", "usoprivate",
    "softwaredistribution", "data", "cache", "caches", "logs", "log", "config", "settings", "backup", "backups", "updates", "update", "updater", "plugins", "common", "shared", "users", "default",
    "public", "system", "runtime", "runtimes", "redist", "directx", "vcredist", "installer", "setup", "downloaded installations", "assembly", "symbols", "sources", "ssl", "certificates",
];

/// A shared folder by name (rule 75): [`SHARED`], or a name starting with "microsoft",
/// "windows", "regid." (software tags), a dot, `{` (installer GUIDs) or `$`.
pub fn shared_name(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    SHARED.contains(&n.as_str()) || ["microsoft", "windows", "regid.", ".", "{", "$"].iter().any(|p| n.starts_with(p))
}

/// The base folders whose direct sub-folders may be leftovers (normalised, this OS's form):
/// Program Files, ProgramData, and the current user's Roaming, Local, LocalLow and
/// Local\Programs. Empty off Windows.
pub fn leftover_bases(sys: &SystemPaths, sep: char) -> Vec<String> {
    let mut v: Vec<String> = sys.program_files.clone();
    if !sys.program_data.is_empty() {
        v.push(sys.program_data.clone());
    }
    if let Some((appdata, _)) = sys.local_appdata.rsplit_once(sep).filter(|_| !sys.local_appdata.is_empty()) {
        let j = |a: &str, b: &str| format!("{a}{sep}{b}");
        v.push(sys.local_appdata.clone());
        v.push(j(&sys.local_appdata, "programs"));
        v.push(j(appdata, "roaming"));
        v.push(j(appdata, "locallow"));
    }
    v.retain(|b| !b.is_empty());
    v.dedup();
    v
}

/// What the leftover rule knows about one folder.
#[derive(Clone, Debug)]
pub struct FolderFacts<'a> {
    pub name: &'a str,
    /// Normalised, separator `sep` of [`leftover_call`].
    pub norm: &'a str,
    pub size: u64,
    /// Newest modification time of any file at or below it.
    pub newest: Option<SystemTime>,
    /// Some folder at or below it could not be read.
    pub unreadable: bool,
}

/// Rule 75 for one folder directly in a base folder: `Ok(reason)` for a leftover (always *Check
/// first*), `Err(why not)` otherwise. Checked in this order: a shared name, a base folder itself
/// or one holding a base, a part that could not be read, a path something uses (an app's install
/// folder inside it or around it, a service image, startup target or running program inside it),
/// a name matching an installed app or publisher, no dated file, a change within
/// [`LEFTOVER_IDLE_DAYS`], less than [`LEFTOVER_MIN`].
pub fn leftover_call(f: &FolderFacts, bases: &[String], apps: &[AppRef], used: &[UsedPath], sep: char, now: SystemTime) -> Result<String, String> {
    if shared_name(f.name) || names::squash(f.name).chars().count() < 3 {
        return Err("a shared or generic folder name".into());
    }
    if bases.iter().any(|b| inside(b, f.norm, sep)) {
        return Err("an app data base folder".into());
    }
    if f.unreadable {
        return Err("part of it could not be read".into());
    }
    if let Some(u) = used.iter().find(|u| inside(&u.path, f.norm, sep) || (u.dir && inside(f.norm, &u.path, sep))) {
        return Err(format!("used by {}", u.what));
    }
    if let Some(app) = names::folder_app(f.name, apps) {
        return Err(format!("may belong to {app}"));
    }
    let Some(idle) = days_since(f.newest, now) else { return Err("no file with a date".into()) };
    if idle < LEFTOVER_IDLE_DAYS {
        return Err("changed recently".into());
    }
    if f.size < LEFTOVER_MIN {
        return Err("too small to list".into());
    }
    Ok(format!(
        "No installed app, service, startup entry or running program points here, and nothing in it changed for {}. TMOP can't be sure the app is gone",
        age_text(idle)
    ))
}

/// Newest file time (FILETIME ticks) at or below every node, and whether a folder at or below
/// it could not be read.
fn rollups(t: &Tree) -> (Vec<u64>, Vec<bool>) {
    let mut newest = vec![0u64; t.nodes.len()];
    let mut denied: Vec<bool> = t.nodes.iter().map(|n| n.denied).collect();
    for f in &t.files {
        if let Some(e) = newest.get_mut(f.dir as usize) {
            *e = (*e).max(f.mtime);
        }
    }
    for i in (1..t.nodes.len()).rev() {
        let p = t.nodes[i].parent;
        if p != NO_PARENT && (p as usize) < t.nodes.len() {
            newest[p as usize] = newest[p as usize].max(newest[i]);
            denied[p as usize] |= denied[i];
        }
    }
    (newest, denied)
}

fn leftovers(t: &Tree, inp: &Inputs, classify: &dyn Fn(&Path, ItemMeta) -> Verdict) -> Group {
    let kind = GroupKind::Leftovers;
    if !inp.windows {
        return Group::new(kind, GroupState::NotAvailable(NOT_AVAILABLE.into()));
    }
    let apps = match &inp.apps {
        Ok(a) => a,
        Err(e) => return Group::new(kind, GroupState::NotRead(format!("The installed apps could not be read: {e}"))),
    };
    let bases = leftover_bases(&inp.sys, SEP);
    let in_scan: Vec<u32> = bases.iter().filter_map(|b| t.find_node(Path::new(b))).collect();
    if in_scan.is_empty() {
        return Group::new(kind, GroupState::NotRead("The app data and program folders are not inside the scanned folder".into()));
    }
    let (newest, denied) = rollups(t);
    let mut found = Vec::new();
    for b in in_scan {
        for &k in &t.nodes[b as usize].children {
            let n = &t.nodes[k as usize];
            if n.removed {
                continue;
            }
            let path = t.path_of(k);
            let norm = super::diskdelete::norm_path(&path);
            let facts = FolderFacts { name: &n.name, norm: &norm, size: n.size, newest: super::diskspace::filetime_to_system(newest[k as usize]), unreadable: denied[k as usize] };
            if let Ok(reason) = leftover_call(&facts, &bases, apps, &inp.used, SEP, inp.now) {
                found.push((Level::CheckFirst, reason, Candidate { path, size: n.size, is_dir: true, level: Level::CheckFirst, reason: String::new(), node: Some(k), file: None }));
            }
        }
    }
    Group::ready(kind, found, classify)
}

// ---------------------------------------------------------------- old installers (rule 76)

/// What a file in Downloads is, by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Installer,
    Archive,
    DiskImage,
}

/// Installers: `.msi`, `.msix`, `.msixbundle`, `.appx`, `.appxbundle`, `.dmg`, `.pkg`, `.deb`,
/// `.rpm`, `.appimage`, and `.exe` named like a setup ("setup", "install") or carrying a version.
/// Archives: `.zip`, `.7z`, `.rar`, `.tar` and compressed tars. Disk images: `.iso`.
pub fn file_kind(name: &str) -> Option<FileKind> {
    let low = name.to_lowercase();
    let ext = ext_of(&low);
    match ext.as_str() {
        "msi" | "msix" | "msixbundle" | "appx" | "appxbundle" | "dmg" | "pkg" | "deb" | "rpm" | "appimage" => Some(FileKind::Installer),
        "exe" => {
            let stem = low.rsplit_once('.').map(|(s, _)| s).unwrap_or(&low);
            (stem.contains("setup") || stem.contains("install") || names::version_in(stem).is_some()).then_some(FileKind::Installer)
        }
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "tbz2" | "xz" | "txz" | "zst" => Some(FileKind::Archive),
        "iso" => Some(FileKind::DiskImage),
        _ => None,
    }
}

/// Rule 76 for one file in Downloads or on the Desktop: `(level, reason)` or `None`. `apps` is
/// `None` where the installed apps are not known (then only the age counts).
pub fn installer_call(name: &str, modified: Option<SystemTime>, now: SystemTime, apps: Option<&[AppRef]>) -> Option<(Level, String)> {
    let kind = file_kind(name)?;
    let age = days_since(modified, now)?;
    let matched = match (kind, apps) {
        (FileKind::Installer, Some(a)) => names::match_installer(name, a),
        _ => names::InstallerMatch::None,
    };
    if let names::InstallerMatch::One { app, installer: Some(iv), installed: Some(av) } = &matched {
        if names::cmp_version(av, iv) != std::cmp::Ordering::Less && age >= INSTALLER_MATCHED_DAYS {
            let same = if names::cmp_version(av, iv) == std::cmp::Ordering::Equal { "the same version" } else { "a newer version" };
            return Some((Level::SafeToRemove, format!("Installer of {app} {}; {same} ({}) is installed already", names::version_text(iv), names::version_text(av))));
        }
    }
    if age < INSTALLER_OLD_DAYS {
        return None;
    }
    let base = match kind {
        FileKind::Installer => format!("Setup file not changed for {}", age_text(age)),
        FileKind::Archive => format!("Archive not changed for {}; check that you have what you need from it", age_text(age)),
        FileKind::DiskImage => format!("Disk image not changed for {}", age_text(age)),
    };
    let note = match matched {
        names::InstallerMatch::One { app, installer: Some(iv), installed: Some(av) } => format!("; it is newer ({}) than the installed {app} {}", names::version_text(&iv), names::version_text(&av)),
        names::InstallerMatch::One { app, .. } => format!("; {app} is installed, but TMOP can't tell whether this is the same version"),
        names::InstallerMatch::Several => "; several installed apps have similar names".into(),
        names::InstallerMatch::None => String::new(),
    };
    Some((Level::CheckFirst, base + &note))
}

fn old_installers(t: &Tree, inp: &Inputs, classify: &dyn Fn(&Path, ItemMeta) -> Verdict) -> Group {
    let kind = GroupKind::OldInstallers;
    let places: Vec<u32> = inp.sys.known.iter().filter(|(_, l)| matches!(*l, "Downloads" | "Desktop")).filter_map(|(p, _)| t.find_node(Path::new(p))).collect();
    if places.is_empty() {
        return Group::new(kind, GroupState::NotRead("Downloads and the Desktop are not inside the scanned folder".into()));
    }
    let apps = if inp.windows { inp.apps.as_ref().ok().map(|a| a.as_slice()) } else { None };
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for p in places {
        for i in t.files_under(p) {
            let f = &t.files[i];
            if f.flags & F_REPARSE != 0 || !seen.insert(i) {
                continue;
            }
            if let Some((level, reason)) = installer_call(t.file_name(f), f.modified(), inp.now, apps) {
                found.push((level, reason, Candidate { path: t.file_path(f), size: f.size, is_dir: false, level, reason: String::new(), node: None, file: Some(i) }));
            }
        }
    }
    Group::ready(kind, found, classify)
}

// ---------------------------------------------------------------- large untouched (rule 77)

/// Rule 77 for one file already known to be in the user area: `(level, reason)` or `None`.
pub fn untouched_call(size: u64, modified: Option<SystemTime>, accessed: Option<SystemTime>, access: AccessClock, personal: bool, now: SystemTime) -> Option<(Level, String)> {
    if size < LARGE_MIN {
        return None;
    }
    let idle = days_since(modified, now)?;
    if idle < LARGE_IDLE_DAYS {
        return None;
    }
    let opened = days_since(accessed, now);
    if opened.is_some_and(|d| d < LARGE_IDLE_DAYS) || (accessed.is_some() && opened.is_none()) {
        return None; // opened recently (or a last access in the future: not "untouched")
    }
    let use_note = match (access, opened) {
        (AccessClock::Kept, Some(d)) => format!("; not opened for {} either", age_text(d)),
        (AccessClock::Off, _) => "; this PC does not record when files are opened, so it may still be in use".into(),
        (_, Some(d)) => format!("; last opened {} ago as far as the system records it, which may be out of date", age_text(d)),
        (_, None) => "; when it was last opened is not known".into(),
    };
    let level = if personal { Level::YourDecision } else { Level::CheckFirst };
    Some((level, format!("Not changed for {}{use_note}", age_text(idle))))
}

fn large_untouched(t: &Tree, inp: &Inputs, classify: &dyn Fn(&Path, ItemMeta) -> Verdict) -> Group {
    let mut picked: Vec<usize> = (0..t.files.len()).filter(|&i| t.files[i].size >= LARGE_MIN && t.files[i].flags & (F_REPARSE | F_HIDDEN) == 0).collect();
    picked.sort_by(|a, b| t.files[*b].size.cmp(&t.files[*a].size));
    let mut found = Vec::new();
    for i in picked {
        if found.len() >= LARGE_LIMIT {
            break;
        }
        let f = &t.files[i];
        let path = t.file_path(f);
        let norm = super::diskdelete::norm_path(&path);
        if !in_user_area(&norm, &inp.sys, SEP, inp.windows) {
            continue;
        }
        let personal = is_personal(t.file_name(f), &norm, &inp.sys, SEP);
        if let Some((level, reason)) = untouched_call(f.size, f.modified(), f.accessed(), inp.access, personal, inp.now) {
            found.push((level, reason, Candidate { path, size: f.size, is_dir: false, level, reason: String::new(), node: None, file: Some(i) }));
        }
    }
    Group::ready(GroupKind::LargeUntouched, found, classify)
}

// ---------------------------------------------------------------- all groups

/// The scan-based groups (leftovers, installers, large files) for `tree`; the duplicates are
/// worked out separately when the user starts them ([`dupes`]). Worker thread: `classify` is
/// the delete classifier (it may look at the file system).
pub fn from_tree(tree: &Tree, inp: &Inputs, classify: &dyn Fn(&Path, ItemMeta) -> Verdict) -> Vec<Group> {
    if tree.nodes.is_empty() {
        let none = || GroupState::NotRead("Run a scan first".into());
        return vec![Group::new(GroupKind::Leftovers, none()), Group::new(GroupKind::OldInstallers, none()), Group::new(GroupKind::LargeUntouched, none())];
    }
    vec![leftovers(tree, inp, classify), old_installers(tree, inp, classify), large_untouched(tree, inp, classify)]
}

#[cfg(test)]
mod props;
#[cfg(test)]
mod tests;
