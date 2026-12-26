//! Where the user's own files live (#339, rules 77 and 78) and what is left out, counted.

use super::keep::{sensitive_dir, sensitive_file};
use super::{file_kind, inside, FileKind, UsedPath, SEP};
use crate::pro::diskdelete::{norm_path, skip_broad, SystemPaths};
use crate::pro::diskspace::{ext_of, FileRec, Tree, F_HIDDEN, F_REPARSE, NO_PARENT};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Folders of tools, package stores and game libraries by a name that says so anywhere (compared
/// lower-case, whole name).
const TOOL_ANYWHERE: &[&str] = &[
    "steamapps", "steamlibrary", "epic games", "gog games", "gog galaxy", "origin games", "ea games", "ubisoft game launcher", "riot games", "rockstar games", "xboxgames", "windowsapps",
    "modifiablewindowsapps", "node_modules", "site-packages", "__pycache__", "venv", "ms-playwright", "program files", "program files (x86)", "programdata", "appdata", "$recycle.bin",
    "system volume information", "msocache", "virtualbox vms", "miniconda3", "anaconda3",
];

/// Names that mean a tool only at the top of a drive or of the user's profile: `C:\tools`,
/// `D:\Games`, `~/go`. Elsewhere (`Documents\models`) the folder is the user's own.
const TOOL_AT_TOP: &[&str] = &[
    "go", "cargo", "rustup", "models", "android", "sdk", "sdks", "android sdk", "envs", "pkgs", "conda", "anaconda", "miniconda", "docker", "wsl", "ollama", "tools", "games", "steam", "epic",
    "ea app", "ubisoft", "battle.net", "jetbrains", "unity", "unity hub", "vmware", "hyper-v", "vcpkg", "flutter", "scoop", "chocolatey", "nuget", "gradle", "maven", "playwright", "huggingface",
    "lm studio", "my games", "saved games", "recovery", "drivers", "msys64", "cygwin64", "onedrivetemp", "snap",
];

/// Parts of programs: never compared, never "large and untouched".
const PROGRAM_EXT: &[&str] = &[
    "exe", "dll", "sys", "ocx", "drv", "so", "dylib", "node", "pak", "bin", "com", "scr", "cpl", "mui", "efi", "ko", "pyd", "lib", "a", "o", "obj", "pdb", "rlib", "rmeta", "jar", "class", "wasm",
    "asar", "winmd", "appimage",
];

/// A program or a part of one by its name (`libx.so.6` too).
pub fn program_file(name: &str) -> bool {
    let n = name.to_lowercase();
    PROGRAM_EXT.contains(&ext_of(&n).as_str()) || n.contains(".so.")
}

/// A file that makes the folder it is in a program folder: an executable or library that is no
/// setup file, or the marker of a Python environment or build cache.
fn program_marker(name: &str) -> bool {
    let n = name.to_lowercase();
    match ext_of(&n).as_str() {
        "exe" => file_kind(&n) != Some(FileKind::Installer),
        "dll" | "so" | "dylib" => true,
        _ => matches!(n.as_str(), "pyvenv.cfg" | "cachedir.tag"),
    }
}

/// `dir` is too broad to be one app's folder: the delete classifier's own guard ([`skip_broad`]),
/// or a folder that is or holds the Windows folder, a profile, an AppData folder, Temp, a known
/// user folder or a mount point. One careless uninstall entry (install location `C:\`) must protect nothing.
pub fn broad_folder(dir: &str, sys: &SystemPaths, sep: char) -> bool {
    let d = if dir.len() > 1 && !dir.ends_with(':') && dir.split(sep).filter(|c| !c.is_empty()).count() > 1 { dir.trim_end_matches(sep) } else { dir };
    if skip_broad(d, sys) || d.split(sep).filter(|c| !c.is_empty()).count() < 2 {
        return true;
    }
    if sep == '/' && ["/usr/local", "/usr/bin", "/usr/lib", "/usr/share", "/opt/homebrew", "/usr/local/bin", "/snap/bin"].contains(&d) {
        return true;
    }
    let sub = |s: &str| -> Vec<String> { sys.appdata.iter().map(|a| format!("{a}{sep}{s}")).collect() };
    let (l, r, w) = (sub("local"), sub("roaming"), sub("locallow"));
    let programs: Vec<String> = sys.appdata_dirs().map(|a| format!("{a}{sep}programs")).collect();
    let mut held: Vec<&String> = vec![&sys.system_root, &sys.program_data, &sys.users_root, &sys.temp];
    held.extend(sys.appdata_dirs().chain(&programs));
    held.extend(sys.program_files.iter().chain(&sys.profiles).chain(&sys.appdata).chain(&sys.onedrive).chain(&sys.unix.homes).chain(&sys.unix.mounts));
    held.extend(l.iter().chain(&r).chain(&w).chain(sys.known.iter().map(|(k, _)| k)));
    // A portable app may keep a profile or temp folder of the environment inside its own folder:
    // that does not make the app's folder broad.
    let env_only = |p: &str| sys.env_only.iter().any(|e| inside(e, d, sep) && inside(p, e, sep));
    held.into_iter().any(|p| !p.is_empty() && (p == d || (inside(p, d, sep) && !env_only(p))))
}

/// The user area for one PC. Not in it: the Windows folder, Program Files, ProgramData, AppData, a
/// `$` folder at a drive's top, `Windows.old`; the folder of anything the inventory uses (install
/// folder; the folder an uninstaller, icon, service, driver, startup or running program lies in,
/// unless that folder is too broad: then the file alone); dot folders; tool folders by name
/// ([`TOOL_ANYWHERE`], [`TOOL_AT_TOP`]); off Windows also `Library` and the system trees.
pub struct Area<'a> {
    sys: &'a SystemPaths,
    protected: Vec<String>,
    sep: char,
    windows: bool,
}

impl<'a> Area<'a> {
    pub fn new(sys: &'a SystemPaths, used: &[UsedPath], sep: char, windows: bool) -> Area<'a> {
        let mut set = HashSet::new();
        for u in used {
            if u.dir {
                if !broad_folder(&u.path, sys, sep) {
                    set.insert(u.path.clone());
                }
            } else {
                let parent = u.path.rsplit_once(sep).map(|(p, _)| p.to_string()).unwrap_or_default();
                set.insert(if broad_folder(&parent, sys, sep) { u.path.clone() } else { parent });
            }
        }
        set.retain(|p| !p.is_empty());
        Area { sys, protected: set.into_iter().collect(), sep, windows }
    }

    /// `norm` (normalised) is in the user area.
    pub fn holds(&self, norm: &str) -> bool {
        let (sys, sep) = (self.sys, self.sep);
        let comps: Vec<&str> = norm.split(sep).filter(|c| !c.is_empty()).collect();
        if self.protected.iter().any(|p| inside(norm, p, sep)) {
            return false;
        }
        let first = usize::from(self.windows); // the drive
        if comps.iter().skip(first).any(|c| c.starts_with('.') || TOOL_ANYWHERE.contains(&c.to_lowercase().as_str())) {
            return false;
        }
        // The first name below the drive, a profile or a mount point.
        let tops = sys.profiles.iter().chain(&sys.unix.homes).chain(&sys.unix.mounts).filter(|p| inside(norm, p, sep)).map(|p| p.split(sep).filter(|c| !c.is_empty()).count());
        if std::iter::once(first).chain(tops).any(|i| comps.get(i).is_some_and(|c| TOOL_AT_TOP.contains(&c.to_lowercase().as_str()))) {
            return false;
        }
        if self.windows {
            let sys_dirs = std::iter::once(&sys.system_root).chain(&sys.program_files).chain(std::iter::once(&sys.program_data)).chain(&sys.appdata).chain(sys.appdata_dirs());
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
}

/// Sub-folders of a program that hold its executables or libraries: the program is the folder above.
const PROGRAM_PARTS: &[&str] = &["bin", "binaries", "x64", "x86", "win32", "win64", "lib", "libs"];

/// Per scan tree node: a program folder, that is one holding an executable, a library or an
/// environment marker, or anything below such a folder; for one called like
/// [`PROGRAM_PARTS`] (`Portable\bin`) also the folder above it. A broad folder (Downloads, the Desktop, a
/// drive) is none for one program lying in it.
pub fn program_folders(t: &Tree, sys: &SystemPaths) -> Vec<bool> {
    let mut v = vec![false; t.nodes.len()];
    for f in &t.files {
        if let Some(x) = v.get_mut(f.dir as usize) {
            *x = *x || program_marker(t.file_name(f));
        }
    }
    // Children come after their parent: upwards first (`Tool\bin\x64`), then down.
    for i in (0..v.len()).rev() {
        v[i] = v[i] && !broad_folder(&norm_path(&t.path_of(i as u32)), sys, SEP);
        let n = &t.nodes[i];
        if v[i] && n.parent != NO_PARENT && (n.parent as usize) < i && PROGRAM_PARTS.contains(&n.name.to_lowercase().as_str()) {
            v[n.parent as usize] = true;
        }
    }
    for i in 0..v.len() {
        let p = t.nodes[i].parent;
        if p != NO_PARENT && (p as usize) < i {
            v[i] = v[i] || v[p as usize];
        }
    }
    v
}

/// Files left out, by reason: before anything was compared (cloud, hidden, small, programs, keys)
/// and while comparing. Shown in the rows, so that "nothing found" is never more than was looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Skips {
    pub cloud: u64,
    pub hidden: u64,
    pub small: u64,
    pub program: u64,
    pub sensitive: u64,
    pub unreadable: u64,
    pub extra_data: u64,
    pub hard_link: u64,
    pub blocked: u64,
    pub changed: u64,
    /// Folders the scan could not read.
    pub folders: u64,
}

impl Skips {
    /// "cloud files (12), hidden files (3), files under 1 MB"; empty when nothing was left out.
    pub fn text(&self) -> String {
        let mut v: Vec<String> = Vec::new();
        for (n, what) in [
            (self.cloud, "cloud or offline files"),
            (self.hidden, "hidden files"),
            (self.program, "programs and files in program folders"),
            (self.sensitive, "keys, wallets, password databases and mail stores"),
            (self.unreadable, "files that could not be read"),
            (self.changed, "files changed since the scan"),
            (self.blocked, "protected files"),
            (self.extra_data, "files with extra data streams"),
            (self.hard_link, "other names of the same file"),
            (self.folders, "folders that could not be read"),
        ] {
            if n > 0 {
                v.push(format!("{what} ({n})"));
            }
        }
        if self.small > 0 {
            v.push("files under 1 MB".into());
        }
        v.join(", ")
    }

    pub fn add(&mut self, o: &Skips) {
        self.cloud += o.cloud;
        self.hidden += o.hidden;
        self.small += o.small;
        self.program += o.program;
        self.sensitive += o.sensitive;
        self.unreadable += o.unreadable;
        self.extra_data += o.extra_data;
        self.hard_link += o.hard_link;
        self.blocked += o.blocked;
        self.changed += o.changed;
        self.folders += o.folders;
    }
}

/// Picks the files the large and duplicate rules may look at and counts the others.
pub struct Picker<'a> {
    t: &'a Tree,
    area: Area<'a>,
    program: Vec<bool>,
    folders: HashMap<u32, (bool, bool)>,
    pub out: Skips,
}

impl<'a> Picker<'a> {
    pub fn new(t: &'a Tree, sys: &'a SystemPaths, used: &[UsedPath], windows: bool) -> Picker<'a> {
        let out = Skips { folders: t.nodes.iter().filter(|n| n.denied && !n.removed).count() as u64, ..Default::default() };
        Picker { t, area: Area::new(sys, used, SEP, windows), program: program_folders(t, sys), folders: HashMap::new(), out }
    }

    /// (in the user area and no program folder, a key, wallet or mail folder) for folder `dir`.
    fn folder(&mut self, dir: u32) -> (bool, bool) {
        *self.folders.entry(dir).or_insert_with(|| {
            let norm = norm_path(&self.t.path_of(dir));
            (!self.program[dir as usize] && self.area.holds(&norm), norm.split(SEP).any(sensitive_dir))
        })
    }

    /// Whether `f` is no part of a program by where it is (rule 76: a setup file is a program
    /// itself, so its name does not count).
    pub fn outside_programs(&mut self, f: &FileRec) -> bool {
        self.folder(f.dir).0 && self.area.holds(&norm_path(&self.t.file_path(f)))
    }

    /// Whether `f`, already known to be large enough, may be looked at. `read`: its content would
    /// be read (Compare), so keys, wallets, password databases and mail stores are left out.
    pub fn takes(&mut self, f: &FileRec, read: bool) -> bool {
        let name = self.t.file_name(f);
        if f.flags & F_REPARSE != 0 {
            self.out.cloud += 1;
            return false;
        }
        if f.flags & F_HIDDEN != 0 {
            self.out.hidden += 1;
            return false;
        }
        let (own, secret) = self.folder(f.dir);
        if !own || program_file(name) || !self.area.holds(&norm_path(&self.t.file_path(f))) {
            self.out.program += 1;
            return false;
        }
        if read && (secret || sensitive_file(name)) {
            self.out.sensitive += 1;
            return false;
        }
        true
    }
}
