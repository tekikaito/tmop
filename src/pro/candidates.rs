//! Clean-up candidates (#339): what TMOP works out from the last scan and from what it knows
//! about the PC, each item with a reason in plain English and a level. Nothing here deletes:
//! removing goes through the Disk Space confirm dialog and [`super::diskdelete::run`], to the
//! Recycle Bin / Trash only.
//!
//! The rules (TESTING.md, rules 73-78). When in doubt a rule offers less: these are files
//! someone may still want.
//!
//! 73. Every candidate has a reason and one of three levels: *Safe to remove*, *Check first* or
//!     *Your decision*. Personal files (documents, pictures, videos, music, recordings, or anything
//!     in those user folders, the Desktop included) are *Your decision* in every group, through one
//!     function ([`judged`]). Nothing is ticked for the user ([`is_ticked`]). Candidates come only
//!     from a complete scan: a stopped or partial one gives none.
//! 74. A candidate is never safer than the delete classifier allows ([`capped`]): a Blocked item
//!     is never a candidate, a Warn item is at most *Check first*, with the classifier's reasons
//!     added to its own. The classifier sees whether the item is a link or junction.
//! 75. Possible leftovers of removed apps ([`leftover_call`]): a folder directly in ProgramData or
//!     the current user's Roaming, Local or LocalLow folder (never Program Files or
//!     Local\Programs) that no uninstall entry (hidden system components and entries without a
//!     name included: install folder, uninstaller and icon), service, startup entry or running
//!     program points into or out of, whose name matches no app or publisher
//!     ([`names::folder_app`]), that is no well-known shared, licence, key, mail, browser, game or
//!     tool folder ([`shared_name`]), that holds nothing keep-worthy ([`keep_worthy_dir`],
//!     [`keep_worthy_file`]), that was fully read, that was created and last changed more than
//!     [`LEFTOVER_IDLE_DAYS`] ago. Always *Check first*. Windows only.
//! 76. Old installers and archives ([`installer_call`]) in Downloads and on the Desktop: setup
//!     files, archives and disk images not changed for [`INSTALLER_OLD_DAYS`] are *Check first*. An
//!     installer is *Safe to remove* after [`INSTALLER_MATCHED_DAYS`] only when its product name
//!     equals exactly one installed app's ([`names::match_installer`]), an architecture in
//!     the file name is the app's, both versions read with the same major version and the installed one is the same or
//!     newer. An `.exe` is a setup file only by a setup-like name or such a match. AppImages are
//!     programs, not setup files.
//! 77. Large files not touched for a long time ([`untouched_call`]): at least [`LARGE_MIN`] bytes,
//!     in the user area ([`in_user_area`]: not program, app data, installed app, dot, tool or game
//!     library folders), not changed for [`LARGE_IDLE_DAYS`], and not opened within that time
//!     where the system recorded an access. A missing or possibly stale last-access day never
//!     means "never used"; it only keeps the wording careful. The scan record stays 32 bytes.
//! 78. Duplicates ([`dupes`]): only when the user starts it; same size first, then the content is
//!     compared on this PC (a std hash in chunks, then byte by byte), never stored, logged or sent.
//!     Unreadable files, cloud placeholders and offline files (never opened, so nothing is
//!     downloaded), files with extra data streams or a resource fork, other hard links to the same
//!     file, files that changed and Blocked files are skipped and counted by reason. One copy of
//!     each set always stays ([`dupes::keeper`], [`dupes::protect_kept`]), also when a folder
//!     holding it is selected; right before deleting, the kept copy must still exist and both
//!     files must be unchanged ([`dupes::check_guard`]).

pub mod dupes;
pub mod names;

use super::diskdelete::{norm_path, ItemMeta, Rules, SystemPaths, Target, Verdict};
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

/// Whether an item is ticked: the user's own choice, else [`Level::preticked`]. The one place
/// the Candidates view asks (rule 73).
pub fn is_ticked(level: Level, choice: Option<bool>) -> bool {
    choice.unwrap_or_else(|| level.preticked())
}

/// The level of an item at `path` once the personal rule has spoken: *Your decision* for a
/// personal file or folder ([`is_personal`]), the rule's level otherwise. Every group goes
/// through here ([`Group::ready`]). Rule 73.
pub fn judged(proposed: Level, path: &Path, sys: &SystemPaths) -> Level {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if is_personal(&name, &norm_path(path), sys, SEP) {
        Level::YourDecision
    } else {
        proposed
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
            GroupKind::Leftovers => "Possible leftovers",
            GroupKind::OldInstallers => "Old installers and archives",
            GroupKind::LargeUntouched => "Large files not changed for a year",
            GroupKind::Duplicates => "Duplicate files",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            GroupKind::Leftovers => "App data folders that no installed app points to, unchanged for 6 months; they may still hold data",
            GroupKind::OldInstallers => "Setup files, archives and disk images in Downloads and on the Desktop",
            GroupKind::LargeUntouched => "Files of 256 MB or more outside program and app data folders",
            GroupKind::Duplicates => "Same content; one copy always stays. Freed space can be less on file systems that share blocks",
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
    /// A link, junction or other reparse point (the classifier is told).
    #[serde(skip)]
    pub reparse: bool,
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

    /// A ready group of what `found` (rule level, reason, item) leaves after the personal rule
    /// ([`judged`]) and the classifier ([`capped`]).
    pub fn ready(kind: GroupKind, found: Vec<(Level, String, Candidate)>, sys: &SystemPaths, classify: &dyn Fn(&Path, ItemMeta) -> Verdict) -> Group {
        let mut g = Group::new(kind, GroupState::Ready);
        for (proposed, reason, mut c) in found {
            let proposed = judged(proposed, &c.path, sys);
            let v = classify(&c.path, ItemMeta { is_dir: c.is_dir, size: c.size, is_reparse: c.reparse });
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

    /// Drops the items at or below `gone` (deleted meanwhile; a deleted folder takes what was in it).
    pub fn forget(&mut self, gone: &std::collections::HashSet<&Path>) {
        self.items.retain(|c| !gone_covers(gone, &c.path));
        self.bytes = self.items.iter().map(|c| c.size).sum();
    }
}

/// `path` is one of `gone` or inside one of them (whole components).
pub fn gone_covers(gone: &std::collections::HashSet<&Path>, path: &Path) -> bool {
    path.ancestors().any(|a| gone.contains(a))
}

// ---------------------------------------------------------------- what TMOP knows about the PC

/// An installed app as the candidates need it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AppRef {
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// The architecture its name or registry view names, if any.
    pub arch: Option<names::Arch>,
}

/// A path something on the PC uses: an app's install folder (`dir`), an uninstaller or icon, a
/// service or driver image, a startup entry's target, a running program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsedPath {
    /// Normalised ([`super::diskdelete::norm_path`]).
    pub path: String,
    pub what: String,
    pub dir: bool,
}

/// One entry of the system's list of installed software, as read: on Windows every `Uninstall`
/// key, hidden system components and entries without a display name included; elsewhere the
/// installed apps with their location.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UninstallEntry {
    /// The registry key name.
    pub key: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// "Machine (64-bit)", "Machine (32-bit)", "User" on Windows.
    pub scope: String,
    pub location: String,
    pub uninstall: String,
    pub icon: String,
}

/// The file a command line or icon reference names: the quoted part, else the text up to the
/// first `.exe`, `.dll`, `.ico`, `.bat` or `.cmd`, without an icon index (`,0`). `None` when
/// that is no absolute path (`MsiExec.exe /X{...}`).
pub fn command_file(s: &str) -> Option<String> {
    let s = s.trim();
    let s = if let Some(r) = s.strip_prefix('"') {
        r.split('"').next().unwrap_or("")
    } else {
        let s = match s.rsplit_once(',') {
            Some((a, b)) if !b.trim().is_empty() && b.trim().trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) => a,
            _ => s,
        };
        let low = s.to_ascii_lowercase();
        let cut = [".exe", ".dll", ".ico", ".bat", ".cmd"].iter().filter_map(|e| low.find(e).map(|i| i + e.len())).min();
        match cut {
            Some(e) if s.is_char_boundary(e) => &s[..e],
            _ => s,
        }
    };
    let s = s.trim();
    let b = s.as_bytes();
    let abs = s.starts_with('/') || s.starts_with("\\\\") || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'));
    abs.then(|| s.to_string())
}

/// Every place in a command line where a drive path starts, up to the next quote: the arguments
/// of an uninstaller (`rundll32.exe C:\\x\\un.dll,Remove`) name folders in use as well. Text
/// after the path does no harm: only the folders at its start are looked at.
pub fn paths_in(cmd: &str) -> Vec<String> {
    let b = cmd.as_bytes();
    (0..b.len().saturating_sub(2))
        .filter(|&i| b[i].is_ascii_alphabetic() && b[i + 1] == b':' && matches!(b[i + 2], b'\\' | b'/') && (i == 0 || !b[i - 1].is_ascii_alphanumeric()))
        .map(|i| cmd[i..].split('"').next().unwrap_or("").trim().to_string())
        .collect()
}

/// The paths an entry points to, as written (environment variables expanded): its install
/// folder (`true`: a folder) and the files of its uninstaller and icon.
pub fn trace_paths(e: &UninstallEntry) -> Vec<(String, bool)> {
    let mut v = Vec::new();
    let loc = super::expand_env(e.location.trim().trim_matches('"'));
    if !loc.trim().is_empty() {
        v.push((loc.trim().trim_end_matches(['\\', '/']).to_string(), true));
    }
    for cmd in [&e.uninstall, &e.icon] {
        let cmd = super::expand_env(cmd);
        let mut files: Vec<String> = command_file(&cmd).into_iter().collect();
        files.extend(paths_in(&cmd));
        files.dedup();
        v.extend(files.into_iter().map(|f| (f, false)));
    }
    v
}

/// The name an entry goes by: its display name, else its key unless that is a GUID.
pub fn entry_label(e: &UninstallEntry) -> String {
    let n = e.name.trim();
    if !n.is_empty() {
        return n.to_string();
    }
    let k = e.key.trim();
    if k.starts_with('{') {
        String::new()
    } else {
        k.to_string()
    }
}

/// The apps (every entry with a name or a readable key) and the paths they point to.
pub fn entries_to_refs(entries: &[UninstallEntry]) -> (Vec<AppRef>, Vec<UsedPath>) {
    let mut apps = Vec::new();
    let mut used = Vec::new();
    for e in entries {
        let label = entry_label(e);
        if !label.is_empty() {
            let arch = names::arch_in(&label).or_else(|| (e.scope == "Machine (32-bit)").then_some(names::Arch::X86));
            apps.push(AppRef { name: label.clone(), publisher: e.publisher.trim().to_string(), version: e.version.trim().to_string(), arch });
        }
        let what = format!("uninstall entry {}", if label.is_empty() { e.key.as_str() } else { label.as_str() });
        for (p, dir) in trace_paths(e) {
            used.push(UsedPath { path: super::diskdelete::norm_path_long(Path::new(&p)), what: what.clone(), dir });
        }
    }
    (apps, used)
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
    /// When a folder was created (`None`: not known). The real one asks the file system.
    pub created: fn(&Path) -> Option<SystemTime>,
}

/// When the folder `p` was created, from the file system; `None` for anything but a real folder
/// (a link or junction is not followed).
pub fn folder_created(p: &Path) -> Option<SystemTime> {
    let md = std::fs::symlink_metadata(p).ok()?;
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(&md) & 0x400 != 0 {
        return None;
    }
    if md.is_dir() {
        md.created().ok()
    } else {
        None
    }
}

impl Inputs {
    /// From the delete rules (system paths and inventory) plus the uninstall entries.
    pub fn new(rules: &Rules, entries: Result<Vec<UninstallEntry>, String>, access: AccessClock, windows: bool, now: SystemTime) -> Inputs {
        let inv = &rules.inv;
        let mut used = Vec::new();
        used.extend(inv.app_dirs.iter().map(|(p, n)| UsedPath { path: p.clone(), what: format!("installed app {n}"), dir: true }));
        used.extend(inv.service_images.iter().map(|(p, n)| UsedPath { path: p.clone(), what: format!("service or driver {n}"), dir: false }));
        used.extend(inv.startup_targets.iter().map(|(p, n)| UsedPath { path: p.clone(), what: format!("startup entry {n}"), dir: false }));
        used.extend(inv.process_exes.iter().map(|(p, _, n)| UsedPath { path: p.clone(), what: format!("running program {n}"), dir: false }));
        let apps = entries.map(|e| {
            let (apps, traces) = entries_to_refs(&e);
            used.extend(traces);
            apps
        });
        Inputs { sys: rules.sys.clone(), apps, used, access, windows, now, created: folder_created }
    }
}

/// The installed software, every entry. Worker thread.
pub fn read_installed() -> Result<Vec<UninstallEntry>, String> {
    #[cfg(windows)]
    {
        use super::winutil::{Key, View};
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        const PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        let sources = [(HKEY_LOCAL_MACHINE, View::Wow64_64, "Machine (64-bit)"), (HKEY_LOCAL_MACHINE, View::Wow64_32, "Machine (32-bit)"), (HKEY_CURRENT_USER, View::Default, "User")];
        let mut out = Vec::new();
        let mut opened = false;
        for (root, view, scope) in sources {
            let Some(base) = Key::open(root, PATH, view) else { continue };
            opened = true;
            for sub in base.subkeys() {
                let Some(k) = base.subkey(&sub) else { continue };
                let s = |n: &str| k.string(n).unwrap_or_default();
                out.push(UninstallEntry { name: s("DisplayName"), publisher: s("Publisher"), version: s("DisplayVersion"), scope: scope.into(), location: s("InstallLocation"), uninstall: s("UninstallString"), icon: s("DisplayIcon"), key: sub });
            }
        }
        if opened {
            Ok(out)
        } else {
            Err("the list of installed programs could not be opened".into())
        }
    }
    #[cfg(not(windows))]
    {
        super::apps::read().map(|v| v.into_iter().map(|a| UninstallEntry { key: a.key, name: a.name, publisher: a.publisher, version: a.version, scope: a.scope.into(), location: a.location, ..Default::default() }).collect())
    }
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

/// Folder names (any level, compared lower-case) of tools, SDKs, package stores and game
/// libraries: what is in them is managed by a program, not the user's own files (rule 77).
const TOOL_DIRS: &[&str] = &[
    "steamapps", "steamlibrary", "steam", "epic games", "gog games", "gog galaxy", "origin games", "ea games", "ea app", "ubisoft game launcher", "ubisoft", "battle.net", "riot games",
    "rockstar games", "xboxgames", "windowsapps", "modifiablewindowsapps", "my games", "saved games", "node_modules", "site-packages", "__pycache__", "anaconda", "anaconda3", "miniconda",
    "miniconda3", "conda", "envs", "pkgs", "android", "sdk", "sdks", "android sdk", "jetbrains", "unity", "unity hub", "unreal projects", "epic", "program files", "program files (x86)",
    "programdata", "appdata", "$recycle.bin", "system volume information", "recovery", "msocache", "docker", "wsl", "ollama", "virtualbox vms", "vmware", "hyper-v", "vcpkg", "flutter", "go",
    "scoop", "chocolatey", "nuget", "gradle", "maven", "cargo", "rustup", "playwright", "ms-playwright", "huggingface", "lm studio", "models", "onedrivetemp",
];

/// Where the user's own files live (rules 77, 78). Not: the Windows folder, Program Files,
/// ProgramData, an AppData folder, a `$` folder at a drive's top, `Windows.old`, an installed
/// app's folder (`used` entries that are folders), a dot folder (on every system), a tool, SDK,
/// package or game library folder ([`TOOL_DIRS`]); off Windows also not `Library` or a system
/// tree (`/usr`, `/etc`, `/var`, `/opt`...). `norm` is normalised with separator `sep`;
/// `windows` picks the rule set.
pub fn in_user_area(norm: &str, sys: &SystemPaths, used: &[UsedPath], sep: char, windows: bool) -> bool {
    let comps: Vec<&str> = norm.split(sep).filter(|c| !c.is_empty()).collect();
    if used.iter().any(|u| u.dir && inside(norm, &u.path, sep)) {
        return false;
    }
    let skip = if windows { 1 } else { 0 }; // the drive
    if comps.iter().skip(skip).any(|c| c.starts_with('.') || TOOL_DIRS.contains(&c.to_lowercase().as_str())) {
        return false;
    }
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
    !comps.iter().any(|c| c.eq_ignore_ascii_case("library"))
}

// ---------------------------------------------------------------- leftovers (rule 75)

/// Folder names that are never leftovers, compared lower-case, whole name: shared by many apps,
/// Windows, drivers and runtimes; licence stores; wallets, key stores and password managers;
/// mail and browser profiles; package managers and tool stores; game launchers and saved games;
/// sync and backup tools. Generous on purpose.
const SHARED: &[&str] = &[
    // Windows, shared and generic
    "microsoft", "windows", "windowsapps", "common files", "internet explorer", "microsoft.net", "dotnet", "reference assemblies", "msbuild", "modifiablewindowsapps", "uninstall information",
    "windows kits", "microsoft sdks", "iis", "iis express", "packages", "programs", "temp", "tmp", "crashdumps", "d3dscache", "connecteddevicesplatform", "comms", "publishers", "virtualstore",
    "history", "package cache", "packagemanagement", "identities", "application data", "desktop", "documents", "downloads", "music", "pictures", "videos", "usoshared", "usoprivate",
    "softwaredistribution", "data", "cache", "caches", "logs", "log", "config", "settings", "backup", "backups", "updates", "update", "updater", "plugins", "common", "shared", "users", "default",
    "public", "system", "runtime", "runtimes", "redist", "directx", "vcredist", "installer", "setup", "downloaded installations", "assembly", "symbols", "sources", "ssl", "certificates", "fonts",
    "drivers", "driverstore", "ssh", "gnupg", "saved games", "profiles", "local", "roaming", "locallow", "low", "crypto", "protect", "credentials", "vault", "keys",
    // hardware vendors
    "nvidia", "nvidia corporation", "amd", "ati", "ati technologies", "intel", "intel corporation", "realtek", "dell", "hp", "hewlett-packard", "lenovo", "asus", "acer", "qualcomm", "synaptics",
    "logitech", "razer", "corsair", "samsung", "apple", "apple computer", "broadcom", "killer networking",
    // licence stores
    "flexnet", "flexnet publisher", "flexlm", "macrovision", "macrovision shared", "sentinel", "safenet", "safenet sentinel", "gemalto", "thales", "codemeter", "wibu", "wibu-systems", "hasp",
    "aladdin", "aladdin shared", "licenses", "license", "licence", "licences", "licensing", "activation", "reprise", "rlm",
    // wallets, key stores, password managers
    "keepass", "keepass password safe 2", "keepassxc", "1password", "bitwarden", "lastpass", "dashlane", "enpass", "roboform", "nordpass", "keeper", "electrum", "bitcoin", "ethereum", "exodus",
    "monero", "litecoin", "dogecoin", "ledger live", "trezor", "atomic", "atomic wallet", "metamask", "wasabi", "wasabiwallet", "sparrow", "wallets", "wallet", "yubico", "openssh", "putty",
    "winscp", "filezilla", "veracrypt", "truecrypt", "cryptomator", "boxcryptor", "gpg4win", "kleopatra",
    // mail and browsers
    "mozilla", "thunderbird", "firefox", "waterfox", "librewolf", "seamonkey", "opera software", "opera", "vivaldi", "brave software", "google", "chromium", "mailbird", "em client", "the bat!",
    "outlook", "windows mail", "postbox", "mailspring", "betterbird", "tor browser",
    // package managers and tool stores
    "chocolatey", "chocolateyhttpcache", "scoop", "npm", "npm-cache", "pip", "pipx", "pypa", "pypoetry", "poetry", "uv", "yarn", "pnpm", "cargo", "rustup", "go", "gradle", "maven", "java",
    "oracle", "nuget", "conda", "anaconda", "anaconda3", "miniconda3", "jupyter", "ipython", "ms-playwright", "playwright", "puppeteer", "cypress", "deno", "bun", "node-gyp", "composer", "gem",
    "vcpkg", "conan", "jetbrains", "android", "docker", "wsl", "ollama", "huggingface", "github", "git", "virtualbox", "vmware", "code", "vscode",
    // games, launchers, saves
    "steam", "epic", "epic games", "epicgameslauncher", "gog.com", "gog galaxy", "ubisoft", "ubisoft game launcher", "ea games", "electronic arts", "ea desktop", "origin", "battle.net",
    "blizzard entertainment", "riot games", "rockstar games", "my games", "savedgames", "saves", "save", "unity", "unreal engine",
    // sync, cloud, notes, chat history
    "onedrive", "dropbox", "google drive", "icloud", "icloud drive", "nextcloud", "owncloud", "mega", "megasync", "resilio sync", "syncthing", "zotero", "obsidian", "joplin", "signal",
    "whatsapp", "telegram desktop", "discord", "slack", "teams", "zoom", "skype",
];

/// A shared or keep-worthy folder by name (rule 75): [`SHARED`], or a name starting with
/// "microsoft", "windows", "regid." (software tags), a dot, `{` (installer GUIDs) or `$`.
pub fn shared_name(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    SHARED.contains(&n.as_str()) || ["microsoft", "windows", "regid.", ".", "{", "$"].iter().any(|p| n.starts_with(p))
}

/// Sub-folder names (lower-case, whole name) that mark data someone may still need: profiles
/// (browsers, mail), keys, wallets, licences, mail stores, saved games.
const KEEP_DIRS: &[&str] = &[
    "profiles", "profile", ".ssh", "ssh", ".gnupg", "gnupg", "wallets", "wallet", "keystore", "keystores", "keys", "keyring", "keyrings", "vault", "vaults", "saves", "save", "savegames",
    "savedgames", "saved games", "my games", "mail", "imapmail", "local folders", "licenses", "license", "licence", "licences", "flexnet", "sentinel", "hasp", "codemeter", "certificates",
    "certs", "chaindata", "chainstate", "backup", "backups", "projects", "documents",
];

/// File extensions that mark keep-worthy data: key and certificate files, password databases,
/// wallets, mail stores, saved games, licences, office documents.
const KEEP_EXT: &[&str] = &[
    "kdbx", "kdb", "keyx", "pem", "key", "ppk", "pfx", "p12", "jks", "keystore", "gpg", "pgp", "asc", "kbx", "pst", "ost", "mbox", "msf", "eml", "sav", "save", "lic", "license", "licence",
    "wallet", "1pux", "opvault", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp",
];

/// Whole file names (lower-case) that mark keep-worthy data.
const KEEP_FILES: &[&str] = &["wallet.dat", "id_rsa", "id_ed25519", "id_ecdsa", "id_dsa", "known_hosts", "authorized_keys", "key3.db", "key4.db", "logins.json", "cert9.db", "login data", "license.dat"];

/// A folder name that marks data someone may still need ([`KEEP_DIRS`]).
pub fn keep_worthy_dir(name: &str) -> bool {
    KEEP_DIRS.contains(&name.trim().to_lowercase().as_str())
}

/// A file name that marks data someone may still need ([`KEEP_EXT`], [`KEEP_FILES`]).
pub fn keep_worthy_file(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    KEEP_FILES.contains(&n.as_str()) || KEEP_EXT.contains(&ext_of(&n).as_str())
}

/// The base folders whose direct sub-folders may be leftovers (normalised, this OS's form):
/// ProgramData and the current user's Local, Roaming and LocalLow. Never Program Files or
/// Local\Programs: what is there is a program, and its uninstaller may be all that is left of
/// it in the registry. Empty off Windows.
pub fn leftover_bases(sys: &SystemPaths, sep: char) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if !sys.program_data.is_empty() {
        v.push(sys.program_data.clone());
    }
    if let Some((appdata, _)) = sys.local_appdata.rsplit_once(sep).filter(|_| !sys.local_appdata.is_empty()) {
        v.push(sys.local_appdata.clone());
        v.push(format!("{appdata}{sep}roaming"));
        v.push(format!("{appdata}{sep}locallow"));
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
    /// When the folder itself was created (`None`: not known).
    pub created: Option<SystemTime>,
    /// Some folder at or below it could not be read.
    pub unreadable: bool,
    /// Something at or below it looks keep-worthy ([`keep_worthy_dir`], [`keep_worthy_file`]).
    pub keep: bool,
}

/// Rule 75 for one folder directly in a base folder: `Ok(reason)` for a possible leftover
/// (always *Check first*), `Err(why not)` otherwise. Checked in this order: a shared name, a base
/// folder itself or one holding a base, a part that could not be read, a path something uses (an
/// app's install folder inside it or around it, an uninstaller, icon, service image, startup
/// target or running program inside it), a name matching an app or publisher, keep-worthy
/// contents, no dated file or no creation time, a change or creation within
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
    if f.keep {
        return Err("it holds keys, mail, saves, licences or documents".into());
    }
    let Some(changed) = days_since(f.newest, now) else { return Err("no file with a date".into()) };
    let Some(made) = days_since(f.created, now) else { return Err("its creation time is not known".into()) };
    let idle = changed.min(made);
    if idle < LEFTOVER_IDLE_DAYS {
        return Err("created or changed recently".into());
    }
    if f.size < LEFTOVER_MIN {
        return Err("too small to list".into());
    }
    Ok(format!("No installed app points here. It may still hold an app's data (saves, mail, keys). Nothing in it changed for {}", age_text(idle)))
}

/// Per node: the newest file time (FILETIME ticks) at or below it, whether a folder at or below
/// it could not be read, and whether something keep-worthy is at or below it.
fn rollups(t: &Tree) -> (Vec<u64>, Vec<bool>, Vec<bool>) {
    let mut newest = vec![0u64; t.nodes.len()];
    let mut denied: Vec<bool> = t.nodes.iter().map(|n| n.denied).collect();
    let mut keep: Vec<bool> = t.nodes.iter().map(|n| keep_worthy_dir(&n.name)).collect();
    for f in &t.files {
        let d = f.dir as usize;
        if d < t.nodes.len() {
            newest[d] = newest[d].max(f.mtime);
            keep[d] |= keep_worthy_file(t.file_name(f));
        }
    }
    for i in (1..t.nodes.len()).rev() {
        let p = t.nodes[i].parent;
        if p != NO_PARENT && (p as usize) < t.nodes.len() {
            newest[p as usize] = newest[p as usize].max(newest[i]);
            denied[p as usize] |= denied[i];
            keep[p as usize] |= keep[i];
        }
    }
    (newest, denied, keep)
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
        return Group::new(kind, GroupState::NotRead("The app data folders are not inside the scanned folder".into()));
    }
    let (newest, denied, keep) = rollups(t);
    let mut found = Vec::new();
    for b in in_scan {
        for &k in &t.nodes[b as usize].children {
            let n = &t.nodes[k as usize];
            if n.removed {
                continue;
            }
            let path = t.path_of(k);
            let norm = norm_path(&path);
            let mut facts = FolderFacts { name: &n.name, norm: &norm, size: n.size, newest: super::diskspace::filetime_to_system(newest[k as usize]), created: None, unreadable: denied[k as usize], keep: keep[k as usize] };
            // The creation time costs one look at the disk: only for folders that pass the rest.
            let far = SystemTime::UNIX_EPOCH;
            if leftover_call(&FolderFacts { created: Some(far), ..facts.clone() }, &bases, apps, &inp.used, SEP, inp.now).is_err() {
                continue;
            }
            facts.created = (inp.created)(&path);
            if let Ok(reason) = leftover_call(&facts, &bases, apps, &inp.used, SEP, inp.now) {
                found.push((Level::CheckFirst, reason, Candidate { path, size: n.size, is_dir: true, level: Level::CheckFirst, reason: String::new(), reparse: false, node: Some(k), file: None }));
            }
        }
    }
    Group::ready(kind, found, &inp.sys, classify)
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
/// `.rpm`, and `.exe` named like a setup ("setup", "install"). Not an AppImage: that is the
/// program itself. Archives: `.zip`, `.7z`, `.rar`, `.tar` and compressed tars. Disk images:
/// `.iso`. An `.exe` that matches an installed app is a setup file as well ([`installer_call`]).
pub fn file_kind(name: &str) -> Option<FileKind> {
    let low = name.to_lowercase();
    let ext = ext_of(&low);
    match ext.as_str() {
        "msi" | "msix" | "msixbundle" | "appx" | "appxbundle" | "dmg" | "pkg" | "deb" | "rpm" => Some(FileKind::Installer),
        "exe" => {
            let stem = low.rsplit_once('.').map(|(s, _)| s).unwrap_or(&low);
            (stem.contains("setup") || stem.contains("install")).then_some(FileKind::Installer)
        }
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "tbz2" | "xz" | "txz" | "zst" => Some(FileKind::Archive),
        "iso" => Some(FileKind::DiskImage),
        _ => None,
    }
}

/// Rule 76 for one file in Downloads or on the Desktop: `(level, reason)` or `None`. `apps` is
/// `None` where the installed apps are not known (then only the age counts). The personal rule
/// is applied afterwards ([`judged`]).
pub fn installer_call(name: &str, modified: Option<SystemTime>, now: SystemTime, apps: Option<&[AppRef]>) -> Option<(Level, String)> {
    let matched = match apps {
        Some(a) => names::match_installer(name, a),
        None => names::InstallerMatch::None,
    };
    let kind = match file_kind(name) {
        Some(k) => k,
        // An .exe of no setup-like name is a setup file only when it names an installed app.
        None if ext_of(&name.to_lowercase()) == "exe" && matches!(matched, names::InstallerMatch::One { .. }) => FileKind::Installer,
        None => return None,
    };
    let matched = if kind == FileKind::Installer { matched } else { names::InstallerMatch::None };
    let age = days_since(modified, now)?;
    if let names::InstallerMatch::One { app, installer: Some(iv), installed: Some(av), arch_conflict: false } = &matched {
        let newer_or_same = names::cmp_version(av, iv) != std::cmp::Ordering::Less;
        if names::same_scheme(iv, av) && newer_or_same && age >= INSTALLER_MATCHED_DAYS {
            let which = if names::cmp_version(av, iv) == std::cmp::Ordering::Equal { "The same version is installed already".to_string() } else { format!("Version {} is installed already", names::version_text(av)) };
            return Some((Level::SafeToRemove, format!("Setup file for {app}, version {}. {which}", names::version_text(iv))));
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
        names::InstallerMatch::One { app, arch_conflict: true, .. } => format!(". {app} is installed, but not known to be for the same processor type"),
        names::InstallerMatch::One { app, installer: Some(iv), installed: Some(av), .. } if !names::same_scheme(&iv, &av) => {
            format!(". It is version {}, the installed {app} is version {}: TMOP can't tell whether this setup is still needed", names::version_text(&iv), names::version_text(&av))
        }
        names::InstallerMatch::One { app, installer: Some(iv), installed: Some(av), .. } => format!(". It is version {}, newer than the installed {app} (version {})", names::version_text(&iv), names::version_text(&av)),
        names::InstallerMatch::One { app, .. } => format!(". {app} is installed, but TMOP can't tell whether this is the same version"),
        names::InstallerMatch::Several => ". Several installed apps have similar names".into(),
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
                found.push((level, reason, Candidate { path: t.file_path(f), size: f.size, is_dir: false, level, reason: String::new(), reparse: f.flags & F_REPARSE != 0, node: None, file: Some(i) }));
            }
        }
    }
    Group::ready(kind, found, &inp.sys, classify)
}

// ---------------------------------------------------------------- large untouched (rule 77)

/// Rule 77 for one file already known to be in the user area: `(level, reason)` or `None`. The
/// personal rule is applied afterwards ([`judged`]).
pub fn untouched_call(size: u64, modified: Option<SystemTime>, accessed: Option<SystemTime>, access: AccessClock, now: SystemTime) -> Option<(Level, String)> {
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
    Some((Level::CheckFirst, format!("Not changed for {}{use_note}", age_text(idle))))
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
        if !in_user_area(&norm_path(&path), &inp.sys, &inp.used, SEP, inp.windows) {
            continue;
        }
        if let Some((level, reason)) = untouched_call(f.size, f.modified(), f.accessed(), inp.access, inp.now) {
            found.push((level, reason, Candidate { path, size: f.size, is_dir: false, level, reason: String::new(), reparse: f.flags & F_REPARSE != 0, node: None, file: Some(i) }));
        }
    }
    Group::ready(GroupKind::LargeUntouched, found, &inp.sys, classify)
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

/// What the Candidates view runs on its worker thread: the inputs from the delete rules and the
/// installed software, the groups with the delete classifier (following links and the parent
/// chain, [`super::diskdelete::classify_resolved`]) applied.
pub fn build_groups(tree: &Tree, rules: &Rules, entries: Result<Vec<UninstallEntry>, String>, access: AccessClock, windows: bool, now: SystemTime) -> Vec<Group> {
    let inp = Inputs::new(rules, entries, access, windows, now);
    from_tree(tree, &inp, &|p, m| super::diskdelete::classify_resolved(p, m, rules))
}

#[cfg(test)]
mod props;
#[cfg(test)]
mod tests;
