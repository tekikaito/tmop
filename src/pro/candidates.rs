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
//!     from a finished scan: a stopped or partial one gives none. Folders the scan could not read
//!     are counted in the rows; a few records an administrator (MFT) scan could not decode are not
//!     (the scan's own note has them). Each row says what was left out ([`area::Skips`]).
//! 74. A candidate is never safer than the delete classifier allows ([`capped`]): a Blocked item
//!     is never a candidate, a Warn item is at most *Check first*, with the classifier's reasons
//!     added to its own. Links and junctions are never offered: they have no creation time here
//!     ([`item_facts`]). Right before an item goes it is measured again ([`live::check`]): another
//!     kind, size, time or file count than when it was listed and it stays (a
//!     folder is walked when it is listed, too: an administrator scan counts differently). All of a removal must fit into
//!     the Recycle Bin next to what is in it already ([`super::trash::Budget`]).
//! 75. Possible leftovers of removed apps ([`leftover_call`]): a folder directly in ProgramData or
//!     the current user's Roaming, Local or LocalLow folder (never Program Files or
//!     Local\Programs) that no uninstall entry (hidden system components and entries without a
//!     name included: install folder, uninstaller and icon), service, driver, startup entry or
//!     running program points into or out of, whose name matches no app, publisher or startup entry
//!     ([`names::folder_app`]), that is no well-known shared, licence, key, mail, browser, game or
//!     tool folder ([`shared_name`]), that holds nothing keep-worthy by name ([`keep`]), that was
//!     fully read, that was created and last changed more than [`LEFTOVER_IDLE_DAYS`] ago. An
//!     install folder that is a drive, a profile or another broad folder counts for nothing
//!     ([`area::broad_folder`]). Always *Check first*; the reason says what was checked and what
//!     was not. No leftovers at all when the services, drivers or startup entries could not be
//!     read. Windows only.
//! 76. Old installers and archives ([`installer_call`]) in Downloads and on the Desktop: setup
//!     files, archives and disk images neither changed nor created within [`INSTALLER_OLD_DAYS`]
//!     are *Check first*. *Safe to remove* after [`INSTALLER_MATCHED_DAYS`] only when all of this
//!     holds: a setup-like name ("setup" or "installer" as a word, or a Windows package); the rest
//!     of the name, without architecture and version, equals exactly one installed app's
//!     ([`names::match_installer`]); an architecture in the file name is the app's; major and minor
//!     version are equal and the file's version is not newer than the registry's nor than one in the
//!     app's name ([`names::pair`]); the app's uninstaller, or its folder with a program in it, is
//!     on disk ([`app_is_at`]). Files in program and tool folders are left out. The publisher
//!     is not compared (that needs the file's signature), and the reason says so. AppImages are
//!     programs, not setup files.
//! 77. Large files not touched for a long time ([`untouched_call`]): at least [`LARGE_MIN`] bytes,
//!     in the user area ([`area::Area`]), no program file and in no program folder
//!     ([`area::program_folders`]), not changed for [`LARGE_IDLE_DAYS`], and not opened within that
//!     time where the system recorded an access. A missing or possibly stale last-access day never
//!     means "never used"; it only keeps the wording careful. The scan record stays 32 bytes.
//! 78. Duplicates ([`dupes`]): only when the user starts it. Compare reads the contents of files of
//!     the same size on this PC (a std hash in chunks, then byte by byte) and stores, logs and
//!     sends nothing. Never read: keys, wallets, password databases and mail stores (by name),
//!     cloud placeholders and offline files (nothing is downloaded), programs. Also left out, and
//!     counted by reason: unreadable files, files with extra data streams or a resource fork, other
//!     hard links to the same file, files that changed and Blocked files. Equal files that take
//!     different space on disk (sparse or compressed, off Windows) are not found. One copy of each
//!     set always stays ([`dupes::keeper`], [`dupes::protect_kept`]), also when a folder holding it
//!     is selected; right before deleting, the kept copy must still exist and both files must be
//!     unchanged ([`dupes::check_guard`]).

pub mod area;
pub mod dupes;
pub mod keep;
pub mod live;
pub mod names;
pub mod saved;

use super::diskdelete::{norm_path, ItemMeta, Rules, SystemPaths, Target, Verdict};
use super::diskspace::{ext_of, Tree, F_REPARSE, NO_PARENT};
use area::{broad_folder, Picker};
use keep::{document_like, keep_worthy_dir, keep_worthy_file, wireguard_parts, KEEP_DOCS};
use serde::{Deserialize, Serialize};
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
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
    /// In the order of the variants.
    pub const ALL: [Level; 3] = [Level::SafeToRemove, Level::CheckFirst, Level::YourDecision];

    /// Its name for a tool, as it is written in JSON.
    pub fn id(self) -> &'static str {
        match self {
            Level::SafeToRemove => "safe_to_remove",
            Level::CheckFirst => "check_first",
            Level::YourDecision => "your_decision",
        }
    }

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    Leftovers,
    OldInstallers,
    LargeUntouched,
    Duplicates,
}

impl GroupKind {
    pub const ALL: [GroupKind; 4] = [GroupKind::Leftovers, GroupKind::OldInstallers, GroupKind::LargeUntouched, GroupKind::Duplicates];

    /// Its name for a tool, as it is written in JSON.
    pub fn id(self) -> &'static str {
        match self {
            GroupKind::Leftovers => "leftovers",
            GroupKind::OldInstallers => "old_installers",
            GroupKind::LargeUntouched => "large_untouched",
            GroupKind::Duplicates => "duplicates",
        }
    }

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
    /// Files at or below it in the scan (1 for a file), and the newest change: what
    /// [`live::check`] compares right before it goes.
    #[serde(skip)]
    pub files: u64,
    #[serde(skip)]
    pub newest: Option<SystemTime>,
    /// Scan tree node (folders) or index into `Tree::files` (files) of the tree it was found in.
    #[serde(skip)]
    pub node: Option<u32>,
    #[serde(skip)]
    pub file: Option<usize>,
    /// The delete classifier warned about it ([`Group::ready`]).
    #[serde(skip)]
    pub warned: bool,
    /// The copy of a duplicate that stays.
    #[serde(skip)]
    pub kept: Option<PathBuf>,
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
    /// What was not looked at, for the row ("Not compared: cloud files (12)"); empty: nothing.
    pub note: String,
}

impl Group {
    pub fn new(kind: GroupKind, state: GroupState) -> Group {
        Group { kind, state, items: Vec::new(), bytes: 0, blocked: 0, note: String::new() }
    }

    /// A ready group of what `found` (rule level, reason, item) leaves after the personal rule
    /// ([`judged`]) and the classifier ([`capped`]).
    pub fn ready(kind: GroupKind, found: Vec<(Level, String, Candidate)>, sys: &SystemPaths, classify: &dyn Fn(&Path, ItemMeta) -> Verdict) -> Group {
        let mut g = Group::new(kind, GroupState::Ready);
        for (proposed, reason, mut c) in found {
            let proposed = judged(proposed, &c.path, sys);
            let v = classify(&c.path, ItemMeta { is_dir: c.is_dir, size: c.size });
            match capped(proposed, &v) {
                Some(level) => {
                    c.level = level;
                    c.reason = with_warnings(&reason, &v);
                    c.warned = matches!(v, Verdict::Warn(_));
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
    /// Its install folder and uninstaller file: the app must be at one of them ([`app_is_at`]).
    #[serde(skip)]
    pub home: Vec<PathBuf>,
}

impl AppRef {
    /// The app is really on this PC, not only in a stale uninstall entry.
    pub fn present(&self, exists: &dyn Fn(&Path) -> bool) -> bool {
        self.home.iter().any(|p| exists(p))
    }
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
/// An install folder that is too broad for one app ([`broad_folder`]) counts for nothing.
pub fn entries_to_refs(entries: &[UninstallEntry], sys: &SystemPaths) -> (Vec<AppRef>, Vec<UsedPath>) {
    let mut apps = Vec::new();
    let mut used = Vec::new();
    for e in entries {
        let label = entry_label(e);
        let what = format!("uninstall entry {}", if label.is_empty() { e.key.as_str() } else { label.as_str() });
        let mut home = Vec::new();
        let uninstaller = command_file(&super::expand_env(&e.uninstall));
        for (p, dir) in trace_paths(e) {
            let path = super::diskdelete::norm_path_long(Path::new(&p));
            if dir && broad_folder(&path, sys, SEP) {
                continue;
            }
            // A shared system program (msiexec, rundll32) does not prove the app is there.
            if (dir || uninstaller.as_deref() == Some(p.as_str())) && !inside(&path, &sys.system_root, SEP) {
                home.push(PathBuf::from(&p));
            }
            used.push(UsedPath { path, what: what.clone(), dir });
        }
        if !label.is_empty() {
            let arch = names::arch_in(&label).or_else(|| (e.scope == "Machine (32-bit)").then_some(names::Arch::X86));
            apps.push(AppRef { name: label, publisher: e.publisher.trim().to_string(), version: e.version.trim().to_string(), arch, home });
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
    /// Names of startup entries: a Startup folder shortcut says no more than its name.
    pub hints: Vec<AppRef>,
    /// Lists that could not be read ("services"). Never taken as empty.
    pub unread: Vec<String>,
    /// [`item_facts`]; tests put made-up facts in its place.
    pub facts: fn(&Path) -> Option<Option<SystemTime>>,
    /// [`app_is_at`].
    pub exists: fn(&Path) -> bool,
    /// [`live::walk`].
    pub measure: fn(&Path) -> Option<live::Walked>,
}

/// A real file or folder at `p` and when it was created (`Some(None)`: not known). `None` for
/// nothing there, a link, a junction or another reparse point: those are never offered.
pub fn item_facts(p: &Path) -> Option<Option<SystemTime>> {
    let md = std::fs::symlink_metadata(p).ok()?;
    // Links and junctions fail the last line already; this is for every other reparse point.
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(&md) & 0x400 != 0 {
        return None;
    }
    (md.is_dir() || md.is_file()).then(|| md.created().ok())
}

/// An app is really at `p`: a file (its uninstaller), or a folder with at least one executable or
/// library in it, at most three levels down. The empty install folder of a removed app is no app.
pub fn app_is_at(p: &Path) -> bool {
    let Ok(md) = std::fs::symlink_metadata(p) else { return false };
    if md.is_file() {
        return true;
    }
    let mut todo = vec![(p.to_path_buf(), 0)];
    let mut looked = 0;
    while let Some((dir, depth)) = todo.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            looked += 1;
            if looked > 5000 {
                return false;
            }
            let Ok(kind) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_lowercase();
            if kind.is_file() && matches!(ext_of(&name).as_str(), "exe" | "dll" | "com" | "so" | "dylib" | "jar") {
                return true;
            }
            if kind.is_dir() && depth < 3 {
                todo.push((e.path(), depth + 1));
            }
        }
    }
    false
}

impl Inputs {
    /// From the delete rules (system paths and inventory) plus the uninstall entries.
    pub fn new(rules: &Rules, entries: Result<Vec<UninstallEntry>, String>, access: AccessClock, windows: bool, now: SystemTime) -> Inputs {
        let inv = &rules.inv;
        let mut used = Vec::new();
        used.extend(inv.app_dirs.iter().filter(|(p, _)| !broad_folder(p, &rules.sys, SEP)).map(|(p, n)| UsedPath { path: p.clone(), what: format!("installed app {n}"), dir: true }));
        used.extend(inv.service_images.iter().map(|(p, n)| UsedPath { path: p.clone(), what: format!("service or driver {n}"), dir: false }));
        used.extend(inv.startup_targets.iter().map(|(p, n)| UsedPath { path: p.clone(), what: format!("startup entry {n}"), dir: false }));
        used.extend(inv.process_exes.iter().map(|(p, _, n)| UsedPath { path: p.clone(), what: format!("running program {n}"), dir: false }));
        let apps = entries.map(|e| {
            let (apps, traces) = entries_to_refs(&e, &rules.sys);
            used.extend(traces);
            apps
        });
        Inputs { sys: rules.sys.clone(), apps, used, access, windows, now, hints: inv.startup_targets.iter().map(|(_, n)| AppRef { name: n.clone(), ..Default::default() }).chain(inv.startup_names.iter().map(|n| AppRef { name: n.clone(), ..Default::default() })).collect(), unread: inv.unread.clone(), facts: item_facts, exists: app_is_at, measure: live::walk }
    }

    /// The names a leftover must not match, or why there can be no leftovers now: a list that
    /// could not be read is never taken as empty.
    pub fn leftover_apps(&self) -> Result<Vec<AppRef>, String> {
        let apps = self.apps.as_ref().map_err(|e| format!("The installed apps could not be read: {e}"))?;
        if !self.unread.is_empty() {
            return Err(format!("Could not read: {}. Without it TMOP can't tell what is left over", self.unread.join(", ")));
        }
        Ok(apps.iter().chain(&self.hints).cloned().collect())
    }
}

/// Reads a string value of one registry key by its name.
pub type ValueOf = Box<dyn Fn(&str) -> Option<String>>;

/// The entries under one `Uninstall` key: every sub-key, also one marked `SystemComponent`, one
/// without a display name and one that could not be opened (its name still counts).
pub fn entries_from(scope: &str, subkeys: Vec<String>, open: &dyn Fn(&str) -> Option<ValueOf>) -> Vec<UninstallEntry> {
    subkeys
        .into_iter()
        .map(|sub| {
            let k = open(&sub);
            let s = |n: &str| k.as_ref().and_then(|k| k(n)).unwrap_or_default();
            UninstallEntry { name: s("DisplayName"), publisher: s("Publisher"), version: s("DisplayVersion"), scope: scope.into(), location: s("InstallLocation"), uninstall: s("UninstallString"), icon: s("DisplayIcon"), key: sub }
        })
        .collect()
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
            out.extend(entries_from(scope, base.subkeys(), &|sub| base.subkey(sub).map(|k| Box::new(move |n: &str| k.string(n)) as ValueOf)));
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

// ---------------------------------------------------------------- leftovers (rule 75)

/// Folder names that are never leftovers, compared lower-case, whole name: shared by many apps,
/// Windows, drivers and runtimes; licence stores; wallets, key stores and password managers;
/// mail and browser profiles; package managers and tool stores; game launchers and saved games;
/// sync and backup tools. Generous on purpose.
const SHARED: &[&str] = &[
    // Windows, shared and generic
    "microsoft", "windows", "windowsapps", "tmop", "tmog", "tmog-rs", "common files", "internet explorer", "microsoft.net", "dotnet", "reference assemblies", "msbuild", "modifiablewindowsapps", "uninstall information",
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

/// The base folders whose direct sub-folders may be leftovers (normalised, this OS's form):
/// ProgramData and the current user's Local, Roaming and LocalLow as the system has them, whatever
/// the environment says. Never Program Files or Local\Programs: what is there is a program, and
/// its uninstaller may be all that is left of it in the registry. Empty off Windows.
pub fn leftover_bases(sys: &SystemPaths, sep: char) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if !sys.program_data.is_empty() {
        v.push(sys.program_data.clone());
    }
    v.extend([&sys.local_appdata, &sys.roaming, &sys.local_low].map(String::clone));
    // Without the system's answer: beside Local.
    if let Some((appdata, _)) = sys.local_appdata.rsplit_once(sep) {
        for (known, name) in [(&sys.roaming, "roaming"), (&sys.local_low, "locallow")] {
            if known.is_empty() {
                v.push(format!("{appdata}{sep}{name}"));
            }
        }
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
    /// Something at or below it looks keep-worthy by name ([`keep`]).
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
    Ok(format!(
        "TMOP found no installed app, service, startup entry or running program for this folder. It does not check scheduled tasks, Store apps or other users' apps. The folder may still hold an app's data (saves, mail, keys). Nothing in it changed for {}",
        age_text(idle)
    ))
}

/// What [`rollups`] adds up per node, at or below it.
struct Rollups {
    /// Newest file time (FILETIME ticks).
    newest: Vec<u64>,
    /// A folder could not be read.
    denied: Vec<bool>,
    /// Something keep-worthy by name, or more than [`KEEP_DOCS`] personal files.
    keep: Vec<bool>,
}

fn rollups(t: &Tree) -> Rollups {
    let n = t.nodes.len();
    let mut newest = vec![0u64; n];
    let mut denied: Vec<bool> = t.nodes.iter().map(|n| n.denied).collect();
    let mut keep: Vec<bool> = t.nodes.iter().enumerate().map(|(i, n)| i > 0 && keep_worthy_dir(&n.name)).collect();
    let mut docs = vec![0u32; n];
    let mut wg = vec![(false, false); n];
    for f in &t.files {
        let d = f.dir as usize;
        if d < n {
            let name = t.file_name(f);
            newest[d] = newest[d].max(f.mtime);
            keep[d] |= keep_worthy_file(name);
            docs[d] += u32::from(document_like(name));
            let (conf, w) = wireguard_parts(name);
            wg[d] = (wg[d].0 || conf, wg[d].1 || w);
        }
    }
    for i in (0..n).rev() {
        keep[i] |= docs[i] > KEEP_DOCS || wg[i] == (true, true);
        let p = t.nodes[i].parent;
        if i > 0 && p != NO_PARENT && (p as usize) < n {
            newest[p as usize] = newest[p as usize].max(newest[i]);
            denied[p as usize] |= denied[i];
            keep[p as usize] |= keep[i];
            docs[p as usize] += docs[i];
        }
    }
    Rollups { newest, denied, keep }
}

/// Folders at or below `roots` that the scan could not read.
fn denied_under(t: &Tree, roots: &[u32]) -> usize {
    let mut below = vec![false; t.nodes.len()];
    let mut n = 0;
    for i in 0..t.nodes.len() {
        let x = &t.nodes[i];
        below[i] = roots.contains(&(i as u32)) || (x.parent != NO_PARENT && (x.parent as usize) < i && below[x.parent as usize]);
        n += usize::from(below[i] && x.denied && !x.removed);
    }
    n
}

/// "3 folders could not be read"; empty for none.
fn unread_note(n: usize) -> String {
    match n {
        0 => String::new(),
        1 => "1 folder could not be read".into(),
        n => format!("{n} folders could not be read"),
    }
}

fn leftovers(t: &Tree, inp: &Inputs, classify: &dyn Fn(&Path, ItemMeta) -> Verdict) -> Group {
    let kind = GroupKind::Leftovers;
    if !inp.windows {
        return Group::new(kind, GroupState::NotAvailable(NOT_AVAILABLE.into()));
    }
    let apps = match inp.leftover_apps() {
        Ok(a) => a,
        Err(e) => return Group::new(kind, GroupState::NotRead(e)),
    };
    let bases = leftover_bases(&inp.sys, SEP);
    let in_scan: Vec<u32> = bases.iter().filter_map(|b| t.find_node(Path::new(b))).collect();
    if in_scan.is_empty() {
        return Group::new(kind, GroupState::NotRead("The app data folders are not inside the scanned folder".into()));
    }
    let up = rollups(t);
    let note = unread_note(denied_under(t, &in_scan));
    let mut found = Vec::new();
    for b in in_scan {
        for &k in &t.nodes[b as usize].children {
            let n = &t.nodes[k as usize];
            if n.removed {
                continue;
            }
            let path = t.path_of(k);
            let norm = norm_path(&path);
            let mut facts = FolderFacts { name: &n.name, norm: &norm, size: n.size, newest: super::diskspace::filetime_to_system(up.newest[k as usize]), created: None, unreadable: up.denied[k as usize], keep: up.keep[k as usize] };
            // The creation time costs one look at the disk: only for folders that pass the rest.
            let far = SystemTime::UNIX_EPOCH;
            if leftover_call(&FolderFacts { created: Some(far), ..facts.clone() }, &bases, &apps, &inp.used, SEP, inp.now).is_err() {
                continue;
            }
            facts.created = (inp.facts)(&path).flatten();
            // Measured as the last look will measure it, and judged on that.
            let Some(w) = (inp.measure)(&path) else { continue };
            facts = FolderFacts { size: w.size, newest: w.newest, unreadable: w.denied, keep: w.keep || facts.keep, ..facts };
            if let Ok(reason) = leftover_call(&facts, &bases, &apps, &inp.used, SEP, inp.now) {
                found.push((Level::CheckFirst, reason, Candidate { path, size: w.size, is_dir: true, level: Level::CheckFirst, reason: String::new(), files: w.files, newest: facts.newest, node: Some(k), file: None, warned: false, kept: None }));
            }
        }
    }
    Group { note, ..Group::ready(kind, found, &inp.sys, classify) }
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
/// `.iso`. "uninstall" is no "install".
pub fn file_kind(name: &str) -> Option<FileKind> {
    let low = name.to_lowercase();
    let ext = ext_of(&low);
    match ext.as_str() {
        "msi" | "msix" | "msixbundle" | "appx" | "appxbundle" | "dmg" | "pkg" | "deb" | "rpm" => Some(FileKind::Installer),
        "exe" => {
            let stem = low.rsplit_once('.').map(|(s, _)| s).unwrap_or(&low);
            let stem = stem.replace("uninstall", "");
            (stem.contains("setup") || stem.contains("install")).then_some(FileKind::Installer)
        }
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "tbz2" | "xz" | "txz" | "zst" => Some(FileKind::Archive),
        "iso" => Some(FileKind::DiskImage),
        _ => None,
    }
}

/// Rule 76 for one file in Downloads or on the Desktop: `(level, reason)` or `None`. `since` is
/// the later of its creation and modification time. `apps` is `None` where the installed apps are
/// not known (then only the age counts). The personal rule is applied afterwards ([`judged`]).
pub fn installer_call(name: &str, since: Option<SystemTime>, now: SystemTime, apps: Option<&[AppRef]>, exists: &dyn Fn(&Path) -> bool) -> Option<(Level, String)> {
    use names::{InstallerMatch, Pair};
    let kind = file_kind(name)?;
    let matched = match apps {
        Some(a) if kind == FileKind::Installer => names::match_installer(name, a),
        _ => InstallerMatch::None,
    };
    let age = days_since(since, now)?;
    let pair = match &matched {
        InstallerMatch::One(app) => Some((app, names::pair(name, app))),
        _ => None,
    };
    if let Some((app, Pair::Covered { file, installed })) = &pair {
        if age >= INSTALLER_MATCHED_DAYS && app.present(exists) {
            let which = if names::cmp_version(file, installed) == std::cmp::Ordering::Equal { "The same version is installed already".to_string() } else { format!("Version {} is installed already", names::version_text(installed)) };
            return Some((Level::SafeToRemove, format!("Setup file for {}, version {}. {which} (compared by name and version, not by publisher)", app.name, names::version_text(file))));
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
    let note = match (&matched, pair) {
        (InstallerMatch::Several, _) => ". Several installed apps have this name".into(),
        (_, None) => String::new(),
        (_, Some((app, p))) => match p {
            Pair::Covered { .. } => format!(". {} is listed as installed, but its files were not found: this may be the only copy", app.name),
            Pair::Newer { file, installed } => format!(". It is version {}, newer than the installed {} (version {})", names::version_text(&file), app.name, names::version_text(&installed)),
            Pair::OtherLine { file, installed } => format!(". It is version {}, the installed {} is version {}: TMOP can't tell whether this setup is still needed", names::version_text(&file), app.name, names::version_text(&installed)),
            Pair::OtherArch => format!(". {} is installed, but not known to be for the same processor type", app.name),
            Pair::Unclear => format!(". {} is installed, but TMOP can't tell whether this is the same version", app.name),
        },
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
    let mut note = unread_note(denied_under(t, &places));
    let mut pick = Picker::new(t, &inp.sys, &inp.used, inp.windows);
    let mut in_programs = 0u64;
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for p in places {
        for i in t.files_under(p) {
            let f = &t.files[i];
            if f.flags & F_REPARSE != 0 || !seen.insert(i) {
                continue;
            }
            // The creation time costs one look at the disk: only for files that pass without it.
            // A copy keeps its old modification time, so both count.
            if installer_call(t.file_name(f), f.modified(), inp.now, apps, &inp.exists).is_none() {
                continue;
            }
            if !pick.outside_programs(f) {
                in_programs += 1;
                continue;
            }
            let path = t.file_path(f);
            let Some(created) = (inp.facts)(&path) else { continue };
            if let Some((level, reason)) = installer_call(t.file_name(f), f.modified().max(created), inp.now, apps, &inp.exists) {
                if level == Level::SafeToRemove && created.is_none() {
                    continue; // not known since when it is here
                }
                found.push((level, reason, Candidate { path, size: f.size, is_dir: false, level, reason: String::new(), files: 1, newest: f.modified(), node: None, file: Some(i), warned: false, kept: None }));
            }
        }
    }
    if in_programs > 0 {
        note = format!("Not looked at: files in program folders ({in_programs}){}{note}", if note.is_empty() { "" } else { ". " });
    }
    Group { note, ..Group::ready(kind, found, &inp.sys, classify) }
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
    let mut large: Vec<usize> = (0..t.files.len()).filter(|&i| t.files[i].size >= LARGE_MIN).collect();
    large.sort_by(|a, b| t.files[*b].size.cmp(&t.files[*a].size));
    let mut pick = Picker::new(t, &inp.sys, &inp.used, inp.windows);
    let mut found = Vec::new();
    let mut full = false;
    for i in large {
        let f = &t.files[i];
        if !pick.takes(f, false) {
            continue;
        }
        if let Some((level, reason)) = untouched_call(f.size, f.modified(), f.accessed(), inp.access, inp.now) {
            if found.len() >= LARGE_LIMIT {
                full = true;
                break;
            }
            found.push((level, reason, Candidate { path: t.file_path(f), size: f.size, is_dir: false, level, reason: String::new(), files: 1, newest: f.modified(), node: None, file: Some(i), warned: false, kept: None }));
        }
    }
    let mut note = pick.out.text();
    if !note.is_empty() {
        note = format!("Not looked at: {note}");
    }
    if full {
        note = format!("Only the biggest {LARGE_LIMIT} are listed{}{note}", if note.is_empty() { "" } else { ". " });
    }
    Group { note, ..Group::ready(GroupKind::LargeUntouched, found, &inp.sys, classify) }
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

/// The inputs of this moment, running programs included (the last look, [`live::Keeper`]). When the
/// programs cannot be listed there are no leftovers.
pub fn inputs_now() -> Inputs {
    let procs = crate::process::Enumerator::new().collect(1, None).map(|(rows, _)| rows.into_iter().map(|r| (r.pid, r.name, r.path)).collect());
    inputs_with(procs, read_installed(), SystemTime::now(), &super::diskdelete::build_rules)
}

/// Running programs as (pid, name, path).
type Programs = Vec<(u32, String, Option<String>)>;

fn inputs_with(procs: Result<Programs, String>, entries: Result<Vec<UninstallEntry>, String>, now: SystemTime, rules: &dyn Fn(Programs) -> Rules) -> Inputs {
    let (procs, failed) = match procs {
        Ok(p) => (p, None),
        Err(e) => (Vec::new(), Some(format!("running programs ({e})"))),
    };
    let mut rules = rules(procs);
    rules.inv.unread.extend(failed);
    Inputs::new(&rules, entries, AccessClock::Unknown, cfg!(windows), now)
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
