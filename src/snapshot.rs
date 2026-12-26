//! The machine-readable snapshot (#340): the facts of `TMOP --dump` as one JSON document with a
//! documented, versioned shape. `TMOP --dump --json` prints it.
//!
//! The document is built by [`build`], a pure function of one sample, its processes, the OS, a
//! privacy level and an [`Identity`], so every rule below is tested on made-up input. The only
//! parts that read the machine are [`Identity::current`] and `main.rs`, which takes the samples.
//!
//! # The shape (version 1)
//!
//! ```text
//! version            1 (a number)
//! privacy            "numbers" | "names" | "paths"
//! system             os, arch, tmop_version, uptime_seconds, process_count, thread_count, handle_count
//! cpu                name, logical_processors, usage_pct, kernel_pct, per_core_pct (list),
//!                    clock_mhz, base_mhz, max_mhz, package_power_w (an estimate)
//! memory             total_bytes, used_bytes, available_bytes, used_pct, swap_total_bytes,
//!                    swap_used_bytes, commit_used_bytes, commit_limit_bytes
//! disks              active_pct, read_bytes_per_s, write_bytes_per_s,
//!                    drives (list): title, model, firmware, used_bytes, total_bytes, active_pct,
//!                    read_bytes_per_s, write_bytes_per_s, temperature_c
//! gpu                utilization_pct,
//!                    adapters (list): name, state, utilization_pct, dedicated_used_bytes,
//!                    dedicated_total_bytes, shared_used_bytes, shared_total_bytes, unified_memory,
//!                    temperature_c, power_w, clock_mhz
//! network            rx_bytes_per_s, tx_bytes_per_s, link_bits_per_s, utilization_pct
//! health             level, based_on[], headline, bottleneck, busiest_app, busiest_app_cpu_pct
//! processes          top_by_memory (list): pid, name, path, cpu_pct, memory_bytes
//! ```
//!
//! The names carry their unit (`_pct`, `_bytes`, `_bytes_per_s`, `_mhz`, `_c`, `_w`). The shape is
//! the same at every privacy level: a field that the level leaves out is still there, marked
//! `withheld`.
//!
//! # A value without a reading
//!
//! Every value that can be missing is a [`Figure`], an object with exactly two keys:
//!
//! ```text
//! { "reading": "measured",     "value": 12.5 }
//! { "reading": "estimated",    "value": 20.0 }      a model's figure (the CPU package power)
//! { "reading": "at least",     "value": 12.0 }      a lower bound: parts could not be read
//! { "reading": "not readable", "value": null }      no source, no second sample, no rights
//! { "reading": "withheld",     "value": null }      left out by the privacy level
//! ```
//!
//! `value` is `null` exactly when `reading` is `not readable` or `withheld`; a value without a
//! reading is never written as 0 (rule 79). A zero the system reported is `0`.
//!
//! A list (`per_core_pct`, `drives`, `adapters`, `top_by_memory`) is a figure as well, its value an
//! array: `{"reading": "measured", "value": [ ... ]}`. An empty array that was read means that
//! none exist; when the source could not be read the list is `{"reading": "not readable",
//! "value": null}`, never `[]`. A PC without a GPU gives a not readable `adapters`, as TMOP cannot
//! tell it from a GPU it could not read (rule 42).
//!
//! The health `level` is a figure too: not readable when none of memory, CPU and disk could be
//! read (nothing could be read, or the first readings are not taken yet). `based_on` names the
//! resources that had a reading; the verdict says nothing of the others. `bottleneck` is `null`
//! both when no resource is under pressure and when nothing was read: check `level` first.
//! `busiest_app_cpu_pct` is `at least` when a process of that app could not be read (rule 47).
//!
//! # Rules
//!
//! 79. Every value that may be missing is a [`Figure`], in a list item as at the top; "not
//!     readable" is `null` with `"reading": "not readable"`, never 0, never an empty string, never
//!     an empty list and never left out. A value that is not finite is not readable. `drives`,
//!     `adapters`, `per_core_pct` and `top_by_memory` are judged by their own list: empty is not
//!     readable. A lower bound is `at least`, never `measured`. The health level is not readable
//!     when nothing was read: "good" is said only of what was read. Checked below.
//! 80. Three privacy levels. `numbers`: measurements, sizes and counts only; no process, app,
//!     device or drive name, no path. `names` (the default of `--dump --json`): adds process and
//!     app names, the CPU and GPU model, drive titles, models and firmware; a process or app
//!     name or a drive title that is itself a path is withheld. `paths`: `names` plus the program
//!     paths of the processes, and those names. At `names` and `paths` every name and path has the
//!     user name, the profile folder, the computer name and serial numbers replaced by fixed
//!     placeholders (rule 81, with its limits). A command line, a window title and the account a
//!     process runs as are in no level. The shape is the same at every level. The levels fail
//!     closed: at `names` and `paths` a snapshot is made only when the user name and the computer
//!     name were read from the system (the environment only adds candidates, never an answer the
//!     system did not give); else [`build`] returns [`Unreadable`] and the start option prints a
//!     message and exits with 1 ([`run`]), and never prints a snapshot with nothing replaced.
//! 81. The replacement ([`redact`], pure; inputs: the text and an [`Identity`]) is one left-to-right
//!     pass, the longest match first, so a placeholder is never replaced again. The profile folder
//!     is replaced as a whole (`<profile>`), case-insensitively on Windows and macOS and with `/`
//!     for `\`; on Windows its 8.3 short form too (`C:\Users\ANNSMI~1`), when the system gives
//!     one, and that folder name as a user name. The user name (`<user>`) is replaced where it
//!     stands alone: a whole word (neighbours are no letter, digit, `_` or `-`; a dot inside the
//!     name `ann.exe` counts as part of it, a dot that ends a sentence does not). The computer
//!     name (`<computer>`) is replaced as the whole host name and as its first label,
//!     case-insensitively, and a `.domain` part after it belongs to the match
//!     (`ANN-PC.corp.example`, `Ann.local`); followed by a file or unit ending (`nas.exe`,
//!     `nas.service`) it is a file, not the computer, and stays. On macOS the plain computer name
//!     of System Settings is replaced as well. A name that is a common word (`admin`, `user`,
//!     `test`, ...) or shorter than 3 characters, and a computer name that is often part of a
//!     product name (`studio`, `nas`, `server`, ...) and has no domain after it, is replaced only
//!     where it is a whole path component, so `Administrator: Command Prompt`, `Alpha` and
//!     `Visual Studio Code` stay as they are. A serial number of at least 4 characters is replaced
//!     wherever it occurs (`<serial>`), case-insensitively. Known limits: a name joined to other
//!     text (`ann-tool.exe`, `AnnBackup.exe`) is not replaced; a computer name that is not in the
//!     lists above is replaced inside a longer product name that has it as a word of its own; an
//!     8.3 short name other than the profile folder's is not matched; with `doas`, `pkexec` or
//!     Windows' "run as another account" TMOP knows the account it runs as, not the name of the
//!     person, which is then not replaced.
//! 82. `version` is 1 and changes only when a field is renamed, removed or changes its meaning. A
//!     new section is a new optional field of [`Document`] (`Option`, skipped when `None`), added
//!     without a new version; a reader ignores keys it does not know. The field names are pinned
//!     by a golden test. Every string of the document is a [`Text`], which only the privacy gate
//!     (redacted) or a fixed `&'static str` makes (with numbers and times filled in): a `String`
//!     field in an output type does not compile ([`Safe`]). The tools of the MCP server
//!     ([`crate::tools`]) build their results from the same types and the same gate.

use crate::metrics::reading::{Reading, Value};
use crate::metrics::{GpuRead, Snapshot};
use crate::platform::Os;
use crate::process::ProcessRow;
use crate::ui::health::{self, Bottleneck, Level, Lasting};
use serde::Serialize;

/// The version of the shape (rule 82).
pub const VERSION: u32 = 1;

/// How many processes `processes.top_by_memory` lists.
pub const TOP_PROCESSES: usize = 10;

/// What replaces the profile folder, the user name, the computer name and a serial number.
pub const PROFILE: &str = "<profile>";
pub const USER: &str = "<user>";
pub const COMPUTER: &str = "<computer>";
pub const SERIAL: &str = "<serial>";

/// What a snapshot may contain (rule 80).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Privacy {
    /// Measurements, sizes and counts.
    Numbers,
    /// Plus names, with the user name, computer name and serial numbers replaced.
    #[default]
    Names,
    /// Plus full paths as they are.
    Paths,
}

impl Privacy {
    pub const ALL: [Privacy; 3] = [Privacy::Numbers, Privacy::Names, Privacy::Paths];

    /// The word on the command line.
    pub fn word(self) -> &'static str {
        match self {
            Privacy::Numbers => "numbers",
            Privacy::Names => "names",
            Privacy::Paths => "paths",
        }
    }

    /// The level a word names (any letter case), `None` for anything else.
    pub fn from_word(s: &str) -> Option<Privacy> {
        Privacy::ALL.into_iter().find(|p| p.word().eq_ignore_ascii_case(s.trim()))
    }
}

/// Whether a figure has a value (rule 79).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Status {
    #[serde(rename = "measured")]
    Measured,
    #[serde(rename = "estimated")]
    Estimated,
    /// A lower bound: parts of what is added up could not be read.
    #[serde(rename = "at least")]
    AtLeast,
    #[serde(rename = "not readable")]
    NotReadable,
    #[serde(rename = "withheld")]
    Withheld,
}

/// One value that may be missing: the value and how it stands (rule 79).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Figure<T> {
    pub reading: Status,
    pub value: Option<T>,
}

impl<T> Figure<T> {
    /// A value that is there (a word, a text, a list that was read), measured.
    pub fn known(value: T) -> Self {
        Figure { reading: Status::Measured, value: Some(value) }
    }

    /// The same figure as a lower bound; one without a value stays as it is.
    pub fn at_least(mut self) -> Self {
        if self.value.is_some() {
            self.reading = Status::AtLeast;
        }
        self
    }

    /// No value for this figure at this level.
    pub fn withheld() -> Self {
        Figure { reading: Status::Withheld, value: None }
    }

    /// The system gave no value.
    pub fn not_readable() -> Self {
        Figure { reading: Status::NotReadable, value: None }
    }
}

impl<T: Value> Figure<T> {
    /// A measurement, or not readable for `None` or a value that is not finite.
    pub fn measured(v: Option<T>) -> Self {
        Self::of(Reading::measured(v).value(), Status::Measured)
    }

    /// A model's figure, or not readable.
    pub fn estimated(v: Option<T>) -> Self {
        Self::of(Reading::estimated(v).value(), Status::Estimated)
    }

    fn of(v: Option<T>, status: Status) -> Self {
        match v {
            Some(value) => Figure { reading: status, value: Some(value) },
            None => Self::not_readable(),
        }
    }
}

/// A list: `items` when `readable`, else not readable. An empty list that was read means that none
/// exist; one that could not be read is not readable, never `[]` (rule 79).
fn list<I>(readable: bool, items: Vec<I>) -> Figure<Vec<I>> {
    if readable {
        Figure::known(items)
    } else {
        Figure::not_readable()
    }
}

/// A count: the OS's `usize` as a `u64`.
fn count(v: Option<usize>) -> Figure<u64> {
    Figure::measured(v.map(|n| n as u64))
}

/// A measured figure of a value that may be missing.
fn measured<T: Value>(v: Option<T>) -> Figure<T> {
    Figure::measured(v)
}

// ---------------------------------------------------------------------------------------------
// Replacing what identifies the person or the PC (rule 81).

/// What [`redact`] looks for. All of it is text the system gave; an empty string is "not known".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    /// The account name.
    pub user: String,
    /// The user profile folder (`C:\Users\ann`, `/home/ann`).
    pub profile: String,
    /// The computer's host name, with its domain where it has one (`ANN-PC`, `Ann.local`,
    /// `ann-pc.corp.example`). Its first label is replaced too, with a `.domain` part after it.
    pub computer: String,
    /// Further account names, profile folders and computer names to replace the same way: the
    /// environment's answers where they differ from the system's, the account `sudo` was started
    /// from, the plain computer name on macOS.
    pub extra_users: Vec<String>,
    pub extra_profiles: Vec<String>,
    pub extra_computers: Vec<String>,
    /// Serial numbers seen in the text TMOP reads (disks, boards). The snapshot reads none today;
    /// the list lets a reader that gets one hand it to [`redact`].
    pub serials: Vec<String>,
    /// Letter case does not matter in paths (Windows, macOS). The computer name and serials are
    /// matched without regard to case always.
    pub ignore_case: bool,
}

/// What the system said about the user and the PC, before it is checked ([`Identity::from_raw`]).
/// `None` is "the system gave no answer".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawIdentity {
    /// The account of the process, from the system (not from the environment).
    pub user: Option<String>,
    /// Its profile folder, from the system.
    pub profile: Option<String>,
    /// The host name, from the system.
    pub computer: Option<String>,
    /// Candidates that may add to the system's answers but never replace them: the environment's
    /// `USERNAME`/`USER`/`LOGNAME`, `USERPROFILE`/`HOME`, `COMPUTERNAME`/`HOSTNAME`, the account
    /// `sudo` was started from and its home, the plain computer name (macOS), the NetBIOS name
    /// (Windows).
    pub extra_users: Vec<String>,
    pub extra_profiles: Vec<String>,
    pub extra_computers: Vec<String>,
    pub ignore_case: bool,
}

/// A snapshot with names cannot be made: what must be replaced is not known (rule 80).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub user: bool,
    pub computer: bool,
}

impl std::fmt::Display for Unreadable {
    /// The message for stderr.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match (self.user, self.computer) {
            (true, true) => "the user name and the computer name",
            (true, false) => "the user name",
            _ => "the computer name",
        };
        writeln!(f, "tmop: cannot make a snapshot with names: {what} of this PC could not be read, so TMOP cannot replace it. Use --json-level numbers, which holds no names.")
    }
}

impl std::error::Error for Unreadable {}

fn known(s: &Option<String>) -> Option<String> {
    s.as_ref().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// The candidates of `extra` that are not `main` (letter case aside) and not repeated.
fn extras(main: &str, extra: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in extra.iter().map(|e| e.trim()).filter(|e| !e.is_empty() && !e.eq_ignore_ascii_case(main)) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(e)) {
            out.push(e.to_string());
        }
    }
    out
}

impl Identity {
    /// The identity from what the system answered, or the error when the user name or the computer
    /// name is not among the answers. Pure; the environment's candidates only add (rule 80).
    pub fn from_raw(raw: &RawIdentity) -> Result<Identity, Unreadable> {
        let (user, computer) = (known(&raw.user), known(&raw.computer));
        let (Some(user), Some(computer)) = (user.clone(), computer.clone()) else {
            return Err(Unreadable { user: user.is_none(), computer: computer.is_none() });
        };
        let profile = known(&raw.profile).unwrap_or_default();
        Ok(Identity {
            extra_users: extras(&user, &raw.extra_users),
            extra_profiles: extras(&profile, &raw.extra_profiles),
            extra_computers: extras(&computer, &raw.extra_computers),
            user,
            profile,
            computer,
            serials: Vec::new(),
            ignore_case: raw.ignore_case,
        })
    }

    /// Whether the user name and the computer name are known: without them nothing is replaced,
    /// so no snapshot with names is made.
    pub fn check(&self) -> Result<(), Unreadable> {
        let (user, computer) = (self.user.trim().is_empty(), self.computer.trim().is_empty());
        if user || computer {
            Err(Unreadable { user, computer })
        } else {
            Ok(())
        }
    }

    /// The identity of the running user and PC, from the system (not tested: it asks the system;
    /// [`Identity::from_raw`] is).
    pub fn current() -> Result<Identity, Unreadable> {
        Identity::from_raw(&raw_current())
    }
}

fn env_text(n: &str) -> Option<String> {
    std::env::var(n).ok().filter(|v| !v.trim().is_empty())
}

/// What the system calls answered, apart from the environment ([`raw_from`] joins them).
#[derive(Clone, Debug, Default)]
struct SystemAnswers {
    user: Option<String>,
    profile: Option<String>,
    computer: Option<String>,
    more_users: Vec<String>,
    more_profiles: Vec<String>,
    more_computers: Vec<String>,
    ignore_case: bool,
}

/// The system's answers stay the identity; the environment's only add candidates, so an answer the
/// system did not give stays unknown. Pure.
fn raw_from(system: SystemAnswers, env: impl Fn(&str) -> Option<String>) -> RawIdentity {
    let from = |names: &[&str]| names.iter().filter_map(|n| env(n)).collect::<Vec<_>>();
    let mut raw = RawIdentity {
        user: system.user,
        profile: system.profile,
        computer: system.computer,
        extra_users: system.more_users,
        extra_profiles: system.more_profiles,
        extra_computers: system.more_computers,
        ignore_case: system.ignore_case,
    };
    raw.extra_users.extend(from(&["USERNAME", "USER", "LOGNAME"]));
    raw.extra_profiles.extend(from(&["USERPROFILE", "HOME"]));
    raw.extra_computers.extend(from(&["COMPUTERNAME", "HOSTNAME"]));
    raw
}

fn raw_current() -> RawIdentity {
    raw_from(system_answers(), env_text)
}

/// The short (8.3) form of the profile folder as further profile folder, and its last part
/// (`ANNSMI~1`) as further user name, where the system gives one that differs.
#[cfg(any(windows, test))]
fn short_forms(profile: &str, short: Option<String>) -> (Vec<String>, Vec<String>) {
    let Some(short) = short.filter(|s| !s.eq_ignore_ascii_case(profile)) else { return Default::default() };
    let folder = short.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().filter(|f| f.contains('~')).map(str::to_string);
    (vec![short], folder.into_iter().collect())
}

#[cfg(windows)]
fn system_answers() -> SystemAnswers {
    use windows::core::PWSTR;
    use windows::Win32::System::SystemInformation::{ComputerNameDnsHostname, ComputerNameNetBIOS, GetComputerNameExW};
    use windows::Win32::System::WindowsProgramming::GetUserNameW;
    let computer = |kind| {
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        // SAFETY: the buffer is valid for `n` characters; the call sets `n` to the length written.
        unsafe { GetComputerNameExW(kind, Some(PWSTR(buf.as_mut_ptr())), &mut n) }.ok().map(|()| String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())]))
    };
    let user = {
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        // SAFETY: as above; `n` counts the terminating NUL.
        unsafe { GetUserNameW(Some(PWSTR(buf.as_mut_ptr())), &mut n) }.ok().map(|()| String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1).min(buf.len())]))
    };
    let folder = crate::pro::winutil::known_folder(&windows::Win32::UI::Shell::FOLDERID_Profile);
    let short = folder.as_deref().and_then(crate::pro::winutil::short_path).map(|p| p.to_string_lossy().into_owned());
    let profile = folder.map(|p| p.to_string_lossy().into_owned());
    let (more_profiles, more_users) = short_forms(profile.as_deref().unwrap_or(""), short);
    SystemAnswers {
        user,
        profile,
        computer: computer(ComputerNameDnsHostname),
        more_users,
        more_profiles,
        more_computers: computer(ComputerNameNetBIOS).into_iter().collect(),
        ignore_case: true,
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn system_answers() -> SystemAnswers {
    let account = crate::platform::account();
    let (mut more_users, mut more_profiles) = (Vec::new(), Vec::new());
    // `sudo` runs as root; the person is the account it was started from.
    if let Some(sudo) = env_text("SUDO_USER") {
        if let Some((_, Some(home))) = crate::platform::account_named(&sudo) {
            more_profiles.push(home);
        }
        more_users.push(sudo);
    }
    #[cfg(target_os = "macos")]
    // The name in System Settings ("Ann's MacBook"); `gethostname` gives "Ann-s-MacBook.local".
    let more_computers: Vec<String> = output_within(std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]), std::time::Duration::from_secs(3)).into_iter().collect();
    #[cfg(not(target_os = "macos"))]
    let more_computers = Vec::new();
    SystemAnswers {
        user: account.as_ref().map(|(n, _)| n.clone()),
        profile: account.and_then(|(_, h)| h),
        computer: crate::platform::system_hostname(),
        more_users,
        more_profiles,
        more_computers,
        ignore_case: cfg!(target_os = "macos"),
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn system_answers() -> SystemAnswers {
    // Nothing is asked of the system here: no answer, so no snapshot with names.
    SystemAnswers::default()
}

/// What `cmd` prints, trimmed, when it ends well within `limit`; `None` for a program that is
/// missing, fails, prints nothing or takes longer (it is ended then).
#[cfg(any(target_os = "macos", all(test, unix)))]
fn output_within(cmd: &mut std::process::Command, limit: std::time::Duration) -> Option<String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(std::time::Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut out = Vec::new();
    child.stdout.take()?.read_to_end(&mut out).ok()?;
    let text = String::from_utf8_lossy(&out).trim().to_string();
    (status.success() && !text.is_empty()).then_some(text)
}

/// Names that stand for a role, not a person: as a user or computer name they are replaced only as
/// a whole path component (rule 81).
const COMMON_WORDS: &[&str] = &[
    "admin", "administrator", "administrators", "user", "users", "test", "guest", "default", "public", "system", "root", "owner", "home", "pc", "computer", "desktop", "laptop", "windows", "temp", "tmp", "data", "work", "main", "me", "none", "unknown",
];

/// Words that are computer names as often as parts of a product name ("Visual Studio Code"):
/// replaced like [`COMMON_WORDS`], unless a domain part follows.
const COMMON_HOSTS: &[&str] = &["studio", "nas", "server", "office", "media", "code", "backup", "router", "station", "workstation", "mac", "book", "linux", "ubuntu", "dev", "lab", "game", "gaming"];

/// Endings that make `name.ending` a file or unit, not a computer name with a domain.
const FILE_ENDINGS: &[&str] = &[
    "exe", "dll", "sys", "bat", "cmd", "msi", "scr", "lnk", "ps1", "sh", "py", "js", "jar", "so", "dylib", "app", "desktop", "plist", "service", "socket", "timer", "target", "mount", "scope", "slice", "json", "xml", "ini", "cfg", "conf", "txt", "log", "md", "dat", "db", "tmp", "zip",
    "gz", "pdf", "png", "jpg",
];

/// The shortest serial number that is replaced.
const MIN_SERIAL: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    /// Neighbours are no part of a name.
    Word,
    /// Neighbours are a path separator or the end of the text.
    Component,
    /// Anywhere.
    Any,
}

struct Rule {
    needle: Vec<char>,
    placeholder: &'static str,
    edge: Edge,
    ignore_case: bool,
    /// A computer name: a `.domain` part after it belongs to the match.
    host: bool,
}

fn fold(c: char, ignore_case: bool) -> char {
    if ignore_case {
        if c == '/' {
            return '\\';
        }
        c.to_lowercase().next().unwrap_or(c)
    } else {
        c
    }
}

fn folded(s: &str, ignore_case: bool) -> Vec<char> {
    s.chars().map(|c| fold(c, ignore_case)).collect()
}

fn is_separator(c: char) -> bool {
    c == '\\' || c == '/'
}

/// A character that belongs to a name: a letter, digit, `_` or `-`.
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

/// Whether the text at `i` (before it) and `end` (after it) is set off from the characters next to
/// it. A dot joins to a name only when a letter or digit follows it (`ann.exe`), not when it ends
/// a sentence.
fn word_edges(text: &[char], i: usize, end: usize) -> bool {
    let before = match i.checked_sub(1).map(|p| text[p]) {
        None => true,
        Some('.') => i < 2 || !is_name_char(text[i - 2]),
        Some(c) => !is_name_char(c),
    };
    let after = match text.get(end) {
        None => true,
        Some('.') => text.get(end + 1).is_none_or(|c| !is_name_char(*c)),
        Some(c) => !is_name_char(*c),
    };
    before && after
}

fn component_edges(text: &[char], i: usize, end: usize) -> bool {
    i.checked_sub(1).is_none_or(|p| is_separator(text[p])) && text.get(end).is_none_or(|c| is_separator(*c))
}

fn rules(id: &Identity) -> Vec<Rule> {
    let mut out = Vec::new();
    let mut push = |text: &str, ignore_case: bool, placeholder: &'static str, edge: Edge, host: bool| {
        let needle = folded(text, ignore_case);
        if !needle.is_empty() {
            out.push(Rule { needle, placeholder, edge, ignore_case, host });
        }
    };
    for p in std::iter::once(&id.profile).chain(&id.extra_profiles) {
        push(p.trim().trim_end_matches(['\\', '/']), id.ignore_case, PROFILE, Edge::Word, false);
    }
    let edge_of = |name: &str| if name.chars().count() < 3 || COMMON_WORDS.iter().any(|w| w.eq_ignore_ascii_case(name)) { Edge::Component } else { Edge::Word };
    for name in std::iter::once(&id.user).chain(&id.extra_users) {
        push(name.trim(), id.ignore_case, USER, edge_of(name.trim()), false);
    }
    for name in std::iter::once(&id.computer).chain(&id.extra_computers) {
        let name = name.trim();
        // The whole host name and its first label: `ANN-PC.corp.example` and `ANN-PC`.
        let label = name.split('.').next().unwrap_or(name);
        let host_edge = |n: &str| if COMMON_HOSTS.iter().any(|w| w.eq_ignore_ascii_case(n)) { Edge::Component } else { edge_of(n) };
        push(name, true, COMPUTER, host_edge(name), true);
        push(label, true, COMPUTER, host_edge(label), true);
    }
    for s in &id.serials {
        if s.trim().chars().count() >= MIN_SERIAL {
            push(s.trim(), true, SERIAL, Edge::Any, false);
        }
    }
    // The longest first, so the profile folder wins over the user name inside it.
    out.sort_by_key(|r| std::cmp::Reverse(r.needle.len()));
    out
}

/// Whether the last `.label` of `tail` is a file ending.
fn is_file_ending(tail: &[char]) -> bool {
    let last: String = tail.rsplit(|c| *c == '.').next().unwrap_or_default().iter().collect();
    FILE_ENDINGS.iter().any(|e| e.eq_ignore_ascii_case(&last))
}

/// The end of a host name at `end`: any `.label` parts after it (`.local`, `.corp.example`) belong
/// to it; a dot that ends a sentence does not.
fn host_end(text: &[char], mut end: usize) -> usize {
    while text.get(end) == Some(&'.') && text.get(end + 1).is_some_and(|c| is_name_char(*c)) {
        end += 1;
        while text.get(end).is_some_and(|c| is_name_char(*c)) {
            end += 1;
        }
    }
    end
}

/// `text` with the profile folder, user name, computer name and serial numbers of `id` replaced by
/// their placeholders (rule 81). Pure; any text is accepted and never panics.
pub fn redact(text: &str, id: &Identity) -> String {
    let rules = rules(id);
    if rules.is_empty() {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    // One copy of the text per way of comparing; each character stays one character, so the
    // indexes line up.
    let exact = folded(text, false);
    let ci = folded(text, true);
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'scan: while i < chars.len() {
        for r in &rules {
            let end = i + r.needle.len();
            if end > chars.len() || (if r.ignore_case { &ci } else { &exact })[i..end] != r.needle[..] {
                continue;
            }
            let mut edge = r.edge;
            let mut end = end;
            if r.host {
                let after = host_end(&chars, end);
                if after > end {
                    // `nas.exe` and `nas.service` are not the computer `nas`.
                    if is_file_ending(&chars[end..after]) {
                        continue;
                    }
                    // With its domain a common word is clearly a computer.
                    edge = Edge::Word;
                    end = after;
                }
            }
            let ok = match edge {
                Edge::Any => true,
                Edge::Word => word_edges(&chars, i, end),
                Edge::Component => component_edges(&chars, i, end),
            };
            if ok {
                out.push_str(r.placeholder);
                i = end;
                continue 'scan;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------------------------
// What may be in the document (rule 82).

/// A type the document may hold. A `String` or `&str` is not one, so text gets into a snapshot only
/// as a [`Text`]; the `output!` macro checks every field of every output type.
pub trait Safe: Serialize {
    /// The value for a model to read (the tools of [`crate::tools`]): the JSON it serializes to,
    /// except that text of the PC is a `pc_text` object ([`crate::mcp::pctext`], rule 85), so it
    /// cannot pass for TMOP's own words.
    fn marked(&self) -> serde_json::Value;
}

macro_rules! safe {
    ($($t:ty),*) => {$( impl Safe for $t {
        fn marked(&self) -> serde_json::Value {
            serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
        }
    } )*};
}
safe!(bool, u32, u64, f64, Privacy, Status);
impl Safe for f32 {
    /// The shortest number that reads back as this one: 12.3, as the printed document has it, and
    /// not the nearest `f64`, 12.300000190734863.
    fn marked(&self) -> serde_json::Value {
        self.to_string().parse::<f64>().map_or(serde_json::Value::Null, serde_json::Value::from)
    }
}
impl Safe for Text {
    fn marked(&self) -> serde_json::Value {
        match self.pc_limit() {
            Some(limit) => crate::mcp::pctext::pc_text(self.as_str(), limit),
            None => self.as_str().into(),
        }
    }
}
impl<T: Safe> Safe for Option<T> {
    fn marked(&self) -> serde_json::Value {
        self.as_ref().map_or(serde_json::Value::Null, Safe::marked)
    }
}
impl<T: Safe> Safe for Vec<T> {
    fn marked(&self) -> serde_json::Value {
        self.iter().map(Safe::marked).collect()
    }
}
impl<T: Safe> Safe for Figure<T> {
    fn marked(&self) -> serde_json::Value {
        serde_json::json!({"reading": self.reading.marked(), "value": self.value.marked()})
    }
}

/// Declares the output types: each is [`Safe`], and compiles only when every field is.
macro_rules! output {
    ($($(#[$meta:meta])* pub struct $name:ident { $($(#[$fmeta:meta])* pub $field:ident: $t:ty,)* })*) => {$(
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, serde::Serialize)]
        pub struct $name { $($(#[$fmeta])* pub $field: $t,)* }
        impl $crate::snapshot::Safe for $name {
            fn marked(&self) -> serde_json::Value {
                let mut out = serde_json::Map::new();
                $( out.insert(stringify!($field).to_string(), $crate::snapshot::Safe::marked(&self.$field)); )*
                serde_json::Value::Object(out)
            }
        }
        const _: fn() = || {
            fn safe<T: $crate::snapshot::Safe>() {}
            $( safe::<$t>(); )*
        };
    )*};
}
pub(crate) use output;

/// The only makers of text: a submodule, so nothing outside it can put a `String` into a [`Text`].
mod gate {
    use super::{is_path, redact, without_paths, Figure, Identity, Privacy};
    use crate::mcp::pctext::{NAME_LIMIT, TEXT_LIMIT};
    use serde::{Serialize, Serializer};

    /// A string of the document: fixed text of TMOP (with numbers and times in it), or text of the
    /// PC with its identity replaced.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Text {
        text: String,
        /// For text of the PC, how many characters of it a model is shown; `None` for TMOP's own.
        pc: Option<usize>,
    }

    /// As a plain string: the printed document does not tell the two apart.
    impl Serialize for Text {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_str(&self.text)
        }
    }

    impl Text {
        fn own(text: String) -> Text {
            Text { text, pc: None }
        }

        /// Text written in TMOP's source.
        pub fn fixed(s: &'static str) -> Text {
            Text::own(s.to_string())
        }

        /// Text written in TMOP's source, each `{}` of it replaced by the next number.
        pub fn filled(template: &'static str, numbers: &[u64]) -> Text {
            Text::fill(template, numbers, |n| n.to_string())
        }

        /// [`Text::filled`] for counts: 1912 is written "1,912".
        pub fn counts(template: &'static str, numbers: &[u64]) -> Text {
            Text::fill(template, numbers, |n| {
                let digits = n.to_string();
                let mut out = String::new();
                for (i, c) in digits.chars().enumerate() {
                    if i > 0 && (digits.len() - i) % 3 == 0 {
                        out.push(',');
                    }
                    out.push(c);
                }
                out
            })
        }

        fn fill(template: &'static str, numbers: &[u64], write: impl Fn(u64) -> String) -> Text {
            let mut out = String::new();
            let mut numbers = numbers.iter();
            for (i, part) in template.split("{}").enumerate() {
                if i > 0 {
                    out.push_str(&numbers.next().map_or("?".to_string(), |n| write(*n)));
                }
                out.push_str(part);
            }
            Text::own(out)
        }

        /// Texts of TMOP's own one after the other; text of the PC among them is left out.
        pub fn joined(parts: &[Text], between: &'static str) -> Text {
            Text::own(parts.iter().filter(|t| t.pc.is_none()).map(|t| t.text.as_str()).collect::<Vec<_>>().join(between))
        }

        /// A figure as text ("12.5"); `None` for one that is not finite.
        pub fn number(n: f64) -> Option<Text> {
            n.is_finite().then(|| Text::own(n.to_string()))
        }

        /// Seconds since 1970 as a time in UTC: "2025-12-25T18:00:00Z".
        pub fn utc(secs: i64) -> Text {
            let (y, m, d) = crate::history::civil(crate::history::day_of(secs));
            let s = secs.rem_euclid(86_400);
            Text::own(format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60))
        }

        pub fn as_str(&self) -> &str {
            &self.text
        }

        /// How many characters a model is shown of a text of the PC; `None` for TMOP's own text.
        pub fn pc_limit(&self) -> Option<usize> {
            self.pc
        }
    }

    /// What a level lets through (rule 80). Every text it lets through is replaced by [`redact`].
    pub struct Gate<'a> {
        pub privacy: Privacy,
        pub id: &'a Identity,
    }

    impl Gate<'_> {
        /// A name: withheld at `numbers`, else replaced; empty text is no reading.
        pub fn name(&self, s: &str) -> Figure<Text> {
            if self.privacy == Privacy::Numbers {
                return Figure::withheld();
            }
            self.redacted(s, NAME_LIMIT)
        }

        /// A sentence that can hold names and paths (a finding's text): withheld at `numbers`,
        /// with every path in it as `<path>` at `names`, whole at `paths`; always replaced.
        pub fn sentence(&self, s: &str) -> Figure<Text> {
            match self.privacy {
                Privacy::Numbers => Figure::withheld(),
                Privacy::Names => self.redacted(&without_paths(s), TEXT_LIMIT),
                Privacy::Paths => self.redacted(s, TEXT_LIMIT),
            }
        }

        /// A value whose kind is not known (a field of an event): withheld at `numbers`; one that
        /// holds a path only at `paths`, any other like a name.
        pub fn value(&self, s: &str) -> Figure<Text> {
            if is_path(s) {
                self.path(Some(s))
            } else {
                self.name(s)
            }
        }

        /// A path: only at `paths`, replaced like a name.
        pub fn path(&self, s: Option<&str>) -> Figure<Text> {
            if self.privacy != Privacy::Paths {
                return Figure::withheld();
            }
            self.redacted(s.unwrap_or(""), NAME_LIMIT)
        }

        fn redacted(&self, s: &str, limit: usize) -> Figure<Text> {
            if s.trim().is_empty() {
                Figure::not_readable()
            } else {
                Figure::known(Text { text: redact(s, self.id), pc: Some(limit) })
            }
        }
    }
}
pub use gate::{Gate, Text};

/// What stands for a path in a sentence at `names`.
pub const PATH: &str = "<path>";

/// Whether `s` holds a file or folder path: a backslash (also URL-encoded), a drive letter with a
/// name after it (`D:secret.txt`), or a slash with a name after it. When in doubt it is one: only
/// the forms of [`no_path`] are known not to be. The device names of whole disks and volumes
/// (`\Device\HarddiskVolume3`, `\Device\Harddisk1\DR1`) name a drive, not a file.
pub(crate) fn is_path(s: &str) -> bool {
    let rest = without_devices(s);
    let lower = rest.to_ascii_lowercase();
    if lower.contains('\\') || lower.contains("%5c") || lower.contains("%2f") {
        return true;
    }
    let c: Vec<char> = rest.chars().collect();
    let drive = |i: usize| {
        c[i] == ':' && i > 0 && c[i - 1].is_ascii_alphabetic() && !(i > 1 && (is_name_char(c[i - 2]) || c[i - 2] == '/')) && c.get(i + 1).is_some_and(|n| is_name_char(*n) || matches!(n, '.' | '~' | '$'))
    };
    let slash = |i: usize| c[i] == '/' && c.get(i + 1).is_some_and(|n| !n.is_whitespace()) && (i == 0 || !c[i - 1].is_alphanumeric());
    if (0..c.len()).any(|i| drive(i) || slash(i)) {
        return true;
    }
    // A slash behind a letter or digit: a relative path, or one of the known other forms.
    let joined = |w: &str| w.char_indices().any(|(i, x)| x == '/' && i > 0);
    if !rest.split_whitespace().any(joined) {
        return false;
    }
    let after = rest.rsplit('/').next().unwrap_or_default();
    has_ending(after) || rest.split_whitespace().filter(|w| joined(w)).any(|w| !no_path(w))
}

/// `s` without the device names of whole disks and volumes.
fn without_devices(s: &str) -> String {
    const DEVICE: &str = r"\device\harddisk";
    let lower = s.to_ascii_lowercase();
    let digits = |t: &str| t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (mut out, mut i) = (String::with_capacity(s.len()), 0);
    while let Some(at) = lower[i..].find(DEVICE).map(|n| n + i) {
        out.push_str(&s[i..at]);
        let mut end = at + DEVICE.len();
        if lower[end..].starts_with("volume") {
            end += "volume".len();
        }
        end += digits(&lower[end..]);
        if let Some(n) = lower[end..].strip_prefix(r"\dr").map(digits).filter(|n| *n > 0) {
            end += r"\dr".len() + n;
        }
        // With more of a name behind it, it is the start of a path.
        if lower[end..].starts_with(|c: char| c == '\\' || c == '/' || is_name_char(c)) {
            out.push_str(&s[at..end]);
        }
        i = end;
    }
    out.push_str(&s[i..]);
    out
}

/// Whether a word of `s` ends like a file name: a dot and up to 8 letters and digits, a letter among
/// them.
fn has_ending(s: &str) -> bool {
    s.split_whitespace().any(|w| {
        let w = w.trim_end_matches(|c: char| !c.is_alphanumeric());
        w.rsplit_once('.').is_some_and(|(name, e)| !name.is_empty() && (1..=8).contains(&e.chars().count()) && e.chars().all(char::is_alphanumeric) && e.chars().any(char::is_alphabetic))
    })
}

/// The kernel threads of Linux whose names have a slash ("kworker/0:1", "irq/9-acpi").
const KERNEL_THREADS: &[&str] = &[
    "kworker", "ksoftirqd", "migration", "cpuhp", "idle_inject", "irq", "irq_work", "ktimers", "rcuc", "rcuop", "rcuos", "rcuog", "rcuob", "watchdog", "napi", "backlog_napi", "jbd2", "xfsaild", "xfs-buf", "xfs-cil", "xfs-conv", "xfs-log", "xfs-sync", "kdmflush", "dmcrypt_write",
    "posixcputmr",
];

/// Words with a slash that are not a path: a kernel thread's name; a unit ("MB/s"); a few fixed
/// words; or parts that are all a number ("25/12/2025", "10/100/1000M"), one letter
/// ("802.11a/b/g") or an abbreviation of at most 5 capitals and digits ("TCP/IP").
fn no_path(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '/');
    if ["and/or", "input/output", "client/server", "read/write"].contains(&word.to_ascii_lowercase().as_str()) {
        return true;
    }
    if let Some((a, b)) = word.split_once('/').filter(|(_, b)| !b.contains('/')) {
        if KERNEL_THREADS.contains(&a) && (b.starts_with("R-") || b.contains(|c: char| c.is_ascii_digit())) {
            return true;
        }
        if a.len() <= 5 && ["s", "h", "min"].contains(&b) {
            return true;
        }
    }
    let part = |p: &str| {
        let n = p.chars().count();
        n == 1 || p.starts_with(|c: char| c.is_ascii_digit()) || ((2..=5).contains(&n) && p.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
    };
    word.split('/').all(part)
}

/// `s` with every path in it as [`PATH`]. In TMOP's sentences a name of the PC stands in curly
/// quotes, so a quoted part with a path is replaced as a whole; outside quotes, from the word the
/// path starts in to the end of that part, as a path can hold spaces: more is replaced, never less.
pub(crate) fn without_paths(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while !rest.is_empty() {
        let quoted = rest.starts_with('\u{201c}');
        let end = if quoted { rest.find('\u{201d}').map(|i| i + '\u{201d}'.len_utf8()) } else { rest.find('\u{201c}') }.unwrap_or(rest.len());
        let (part, after) = rest.split_at(end);
        rest = after;
        let inner = part.trim_matches(['\u{201c}', '\u{201d}']);
        if !is_path(inner) {
            out.push_str(part);
        } else if quoted {
            out.push_str(&format!("\u{201c}{PATH}\u{201d}"));
        } else {
            // The words before the first one that is a path by itself; without one, none.
            let words: Vec<&str> = part.split_inclusive(' ').collect();
            let before = words.iter().position(|w| is_path(w)).unwrap_or(0);
            words[..before].iter().for_each(|w| out.push_str(w));
            out.push_str(PATH);
            if !rest.is_empty() {
                out.push(' ');
            }
        }
    }
    out
}

/// A name on its own (what a finding is about) without paths: one without quotes that holds a path
/// is that path as a whole ("My Folder\tool.exe").
pub(crate) fn name_without_paths(s: &str) -> String {
    if !s.contains('\u{201c}') && is_path(s) {
        PATH.to_string()
    } else {
        without_paths(s)
    }
}

// ---------------------------------------------------------------------------------------------
// The document.

output! {
    /// The document `--dump --json` prints. New sections are added as `Option` fields that are
    /// skipped when `None` (rule 82).
    pub struct Document {
        pub version: u32,
        pub privacy: Privacy,
        pub system: System,
        pub cpu: Cpu,
        pub memory: Memory,
        pub disks: Disks,
        pub gpu: Gpu,
        pub network: Network,
        pub health: Health,
        pub processes: Processes,
    }

    pub struct System {
        /// "Windows", "Linux", "macOS".
        pub os: Text,
        /// The CPU architecture TMOP was built for ("x86_64", "aarch64").
        pub arch: Text,
        pub tmop_version: Text,
        pub uptime_seconds: Figure<u64>,
        pub process_count: Figure<u64>,
        pub thread_count: Figure<u64>,
        /// Open handles (Windows) or open files; not readable where the OS has no system-wide count.
        pub handle_count: Figure<u64>,
    }

    pub struct Cpu {
        /// The model name.
        pub name: Figure<Text>,
        pub logical_processors: Figure<u64>,
        pub usage_pct: Figure<f32>,
        pub kernel_pct: Figure<f32>,
        /// Not readable when no per-core share could be read.
        pub per_core_pct: Figure<Vec<Figure<f32>>>,
        /// The current clock; never the base clock.
        pub clock_mhz: Figure<u32>,
        pub base_mhz: Figure<u32>,
        pub max_mhz: Figure<u32>,
        /// The processor's own model: an estimate.
        pub package_power_w: Figure<f32>,
    }

    pub struct Memory {
        pub total_bytes: Figure<u64>,
        pub used_bytes: Figure<u64>,
        pub available_bytes: Figure<u64>,
        pub used_pct: Figure<f32>,
        pub swap_total_bytes: Figure<u64>,
        pub swap_used_bytes: Figure<u64>,
        pub commit_used_bytes: Figure<u64>,
        pub commit_limit_bytes: Figure<u64>,
    }

    pub struct Disks {
        pub active_pct: Figure<f32>,
        pub read_bytes_per_s: Figure<f64>,
        pub write_bytes_per_s: Figure<f64>,
        /// Not readable when no disk was read; an empty list that was read means no drive.
        pub drives: Figure<Vec<Drive>>,
    }

    pub struct Drive {
        /// "Disk 0 (C:)": the name with its drive letters.
        pub title: Figure<Text>,
        pub model: Figure<Text>,
        pub firmware: Figure<Text>,
        /// Of the volumes that lie wholly on this drive.
        pub used_bytes: Figure<u64>,
        pub total_bytes: Figure<u64>,
        pub active_pct: Figure<f32>,
        pub read_bytes_per_s: Figure<f64>,
        pub write_bytes_per_s: Figure<f64>,
        pub temperature_c: Figure<f32>,
    }

    pub struct Gpu {
        pub utilization_pct: Figure<f32>,
        /// Not readable when no GPU is listed and none was read (a PC without a GPU gives the same).
        pub adapters: Figure<Vec<Adapter>>,
    }

    pub struct Adapter {
        pub name: Figure<Text>,
        /// "live", "held_temperatures" (its temperatures are the last reading), "held" (every figure is)
        /// or "asleep" (no figures).
        pub state: Text,
        pub utilization_pct: Figure<f32>,
        pub dedicated_used_bytes: Figure<u64>,
        pub dedicated_total_bytes: Figure<u64>,
        pub shared_used_bytes: Figure<u64>,
        pub shared_total_bytes: Figure<u64>,
        /// Its memory is the system's (Apple Silicon): `shared_used_bytes` is what it uses of it.
        pub unified_memory: bool,
        pub temperature_c: Figure<f32>,
        pub power_w: Figure<f32>,
        pub clock_mhz: Figure<u32>,
    }

    pub struct Network {
        pub rx_bytes_per_s: Figure<f64>,
        pub tx_bytes_per_s: Figure<f64>,
        pub link_bits_per_s: Figure<f64>,
        pub utilization_pct: Figure<f32>,
    }

    /// The verdict of the Summary page (`ui::health`), from this one sample: it has no history, so a
    /// CPU or disk load is at most "elevated".
    pub struct Health {
        /// "good", "elevated" or "critical"; not readable when no resource of `based_on` could be read
        /// (nothing could be read, or the first readings are not taken yet): never "good" for that.
        pub level: Figure<Text>,
        /// The resources the verdict is about: those with a reading, of "memory", "cpu" and "disk". The
        /// verdict says nothing of the others.
        pub based_on: Vec<Text>,
        /// "Everything looks good.", "Memory is getting full." Names no app.
        pub headline: Text,
        /// "memory", "cpu", "disk", or `null` when no resource is under pressure.
        pub bottleneck: Option<Text>,
        /// The app using the most CPU; not readable when none used any or none could be read.
        pub busiest_app: Figure<Text>,
        pub busiest_app_cpu_pct: Figure<f32>,
    }

    pub struct Processes {
        /// The largest by memory (private working set) first; a process whose memory could not be read
        /// after every one that could, and the pid as the tie-break. At most [`TOP_PROCESSES`].
        pub top_by_memory: Figure<Vec<Process>>,
    }

    /// A process: never its command line, window titles or the account it runs as.
    pub struct Process {
        pub pid: u32,
        pub name: Figure<Text>,
        /// The program's file, at `paths` only.
        pub path: Figure<Text>,
        pub cpu_pct: Figure<f32>,
        pub memory_bytes: Figure<u64>,
    }
}

/// Every headline `ui::health` can give. The snapshot prints the one of this list that equals the
/// verdict's, so the text is fixed text of TMOP and can name nothing of the PC.
const HEADLINES: &[&str] = &[
    "Everything looks good.",
    "Memory looks good.",
    "CPU looks good.",
    "disk looks good.",
    "Memory and CPU look good.",
    "Memory and disk look good.",
    "CPU and disk look good.",
    "Taking the first readings.",
    "Nothing could be read.",
    "Memory is getting full.",
    "Memory is almost full.",
    "CPU is busy.",
    "CPU is under heavy load.",
    "Disk is busy.",
    "Disk is saturated.",
];

fn headline_text(headline: &str) -> Text {
    Text::fixed(HEADLINES.iter().copied().find(|h| *h == headline).unwrap_or("See the Summary page of TMOP."))
}

fn level_word(l: Level) -> &'static str {
    match l {
        Level::Good => "good",
        Level::Elevated => "elevated",
        Level::Critical => "critical",
    }
}

fn bottleneck_word(b: Bottleneck) -> &'static str {
    match b {
        Bottleneck::Memory => "memory",
        Bottleneck::Cpu => "cpu",
        Bottleneck::Disk => "disk",
    }
}

fn read_word(r: GpuRead) -> &'static str {
    match r {
        GpuRead::Now => "live",
        GpuRead::HeldTemps => "held_temperatures",
        GpuRead::Held => "held",
        GpuRead::Asleep => "asleep",
    }
}

/// The document of sample `s` and its processes `procs` on `os` at `privacy`; `id` says what to
/// replace. Pure.
pub fn build(s: &Snapshot, procs: &[ProcessRow], os: Os, privacy: Privacy, id: &Identity) -> Result<Document, Unreadable> {
    // Names are replaced only when what to replace is known (rule 80): else no snapshot.
    if privacy != Privacy::Numbers {
        id.check()?;
    }
    let g = Gate { privacy, id };
    let os_name = match os {
        Os::Windows => "Windows",
        Os::Linux => "Linux",
        Os::MacOs => "macOS",
        Os::Other => std::env::consts::OS,
    };
    let system = System {
        os: Text::fixed(os_name),
        arch: Text::fixed(std::env::consts::ARCH),
        tmop_version: Text::fixed(env!("CARGO_PKG_VERSION")),
        uptime_seconds: measured(s.uptime.map(|d| d.as_secs())),
        process_count: count(s.process_count),
        thread_count: count(s.thread_count),
        handle_count: count(s.handle_count),
    };
    let cpu = Cpu {
        name: g.name(&s.cpu.name),
        logical_processors: measured((s.cpu.logical_count > 0).then_some(s.cpu.logical_count as u64)),
        usage_pct: measured(s.cpu.total().value()),
        kernel_pct: measured(s.cpu.kernel().value()),
        per_core_pct: list(!s.cpu.per_core_pct.is_empty(), s.cpu.per_core_pct.iter().map(|c| measured(*c)).collect()),
        clock_mhz: measured(s.cpu.clock().value()),
        base_mhz: measured(s.cpu.base_mhz),
        max_mhz: measured(s.cpu.max_mhz),
        package_power_w: Figure::estimated(s.cpu.package_power().value()),
    };
    let m = &s.memory;
    let memory = Memory {
        total_bytes: measured(m.total_bytes().value()),
        used_bytes: measured(m.in_use().value()),
        available_bytes: measured(m.available_bytes().value()),
        used_pct: measured(m.used().value()),
        swap_total_bytes: measured(m.swap_total),
        swap_used_bytes: measured(m.swap_used),
        commit_used_bytes: measured(m.commit_used),
        commit_limit_bytes: measured(m.commit_limit),
    };
    let disks = Disks {
        active_pct: measured(s.disk.active().value()),
        read_bytes_per_s: measured(s.disk.read().value()),
        write_bytes_per_s: measured(s.disk.write().value()),
        drives: list(!s.disk.drives.is_empty(), s
            .disk
            .drives
            .iter()
            .map(|d| Drive {
                title: g.value(&d.title),
                model: g.name(&d.model),
                firmware: g.name(&d.firmware),
                used_bytes: measured(d.space.map(|(used, _)| used)),
                total_bytes: measured(d.space.map(|(_, total)| total)),
                active_pct: measured(d.active().value()),
                read_bytes_per_s: measured(d.read().value()),
                write_bytes_per_s: measured(d.write().value()),
                temperature_c: measured(d.temperature.as_ref().map(|t| t.c)),
            })
            .collect()),
    };
    let gpu = Gpu {
        utilization_pct: measured(s.gpu.utilization().value()),
        adapters: list(!s.gpu.adapters.is_empty(), s
            .gpu
            .adapters
            .iter()
            .map(|a| Adapter {
                name: g.name(&a.name),
                state: Text::fixed(read_word(a.read)),
                utilization_pct: measured(a.utilization().value()),
                dedicated_used_bytes: measured(a.dedicated_used),
                dedicated_total_bytes: measured(a.dedicated_total),
                shared_used_bytes: measured(a.shared_used),
                shared_total_bytes: measured(a.shared_total),
                unified_memory: a.unified,
                temperature_c: measured(a.temperature_c),
                power_w: measured(a.power().value()),
                clock_mhz: measured(a.clock().value()),
            })
            .collect()),
    };
    let network = Network {
        rx_bytes_per_s: measured(s.network.rx().value()),
        tx_bytes_per_s: measured(s.network.tx().value()),
        link_bits_per_s: measured(s.network.link().value()),
        utilization_pct: measured(s.network.utilization_pct),
    };
    let busiest = health::busiest_app(procs);
    // Some process of the busiest app could not be read: its figure is "at least" (rule 47).
    let partial = busiest.as_ref().is_some_and(|(_, cpu)| cpu.partial());
    let verdict = health::health_with(s, busiest, Lasting::default());
    let based_on: Vec<Text> = [("memory", s.memory.used().value().is_some()), ("cpu", s.cpu.total().value().is_some()), ("disk", s.disk.active().value().is_some())].into_iter().filter(|(_, read)| *read).map(|(n, _)| Text::fixed(n)).collect();
    let health = Health {
        level: if based_on.is_empty() { Figure::not_readable() } else { Figure::known(Text::fixed(level_word(verdict.level))) },
        based_on,
        headline: headline_text(&verdict.headline),
        bottleneck: verdict.bottleneck.map(|b| Text::fixed(bottleneck_word(b))),
        busiest_app_cpu_pct: match (&verdict.busiest, partial) {
            (Some(_), true) => measured(Some(verdict.busiest_cpu)).at_least(),
            (Some(_), false) => measured(Some(verdict.busiest_cpu)),
            (None, _) => Figure::not_readable(),
        },
        busiest_app: match &verdict.busiest {
            Some(n) => g.value(n),
            None => Figure::not_readable(),
        },
    };
    let mut top: Vec<&ProcessRow> = procs.iter().collect();
    top.sort_by_key(|p| (std::cmp::Reverse(p.private_working_set), p.pid));
    let processes = Processes {
        top_by_memory: list(!procs.is_empty(), top
            .into_iter()
            .take(TOP_PROCESSES)
            .map(|p| Process { pid: p.pid, name: g.value(&p.name), path: g.path(p.path.as_deref()), cpu_pct: measured(p.cpu().value()), memory_bytes: measured(p.memory().value()) })
            .collect()),
    };
    Ok(Document { version: VERSION, privacy, system, cpu, memory, disks, gpu, network, health, processes })
}

/// Writes the document as indented JSON and a final newline.
pub fn write_json(out: &mut dyn std::io::Write, doc: &Document) -> std::io::Result<()> {
    serde_json::to_writer_pretty(&mut *out, doc).map_err(std::io::Error::other)?;
    writeln!(out)
}

// ---------------------------------------------------------------------------------------------
// The command line.

/// The exit code of a refused snapshot.
pub const REFUSED: i32 = 1;

/// Runs the start option at `level` and gives the exit code: `numbers` needs no identity; else the
/// identity comes from `current`, and without it `print` is not called, the reason goes to `err`
/// and the code is [`REFUSED`].
pub fn run(level: Privacy, current: impl FnOnce() -> Result<Identity, Unreadable>, print: impl FnOnce(&Identity) -> i32, err: &mut dyn std::io::Write) -> i32 {
    let id = match level {
        Privacy::Numbers => Ok(Identity::default()),
        _ => current(),
    };
    match id {
        Ok(id) => print(&id),
        Err(e) => {
            let _ = err.write_all(e.to_string().as_bytes());
            REFUSED
        }
    }
}

/// Reads `--json` and `--json-level` (as `--json-level=names` or `--json-level names`) from the
/// arguments after the program name: `Ok(None)` when no snapshot is asked for, the level
/// otherwise (`names` without `--json-level`), and the message for stderr when the level is
/// missing or unknown. `--json-level` alone asks for the snapshot as well.
pub fn parse_args(args: &[String]) -> Result<Option<Privacy>, String> {
    let mut asked = false;
    let mut level = None;
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        let value = if a == "--json" {
            asked = true;
            continue;
        } else if let Some(v) = a.strip_prefix("--json-level=") {
            Some(v.to_string())
        } else if a == "--json-level" {
            // The next argument, unless it is another option.
            it.next_if(|n| !n.starts_with("--")).cloned()
        } else {
            continue;
        };
        asked = true;
        let word = value.unwrap_or_default();
        let chosen = Privacy::from_word(&word).ok_or_else(|| unknown_level_text(&word))?;
        if level.replace(chosen).is_some() {
            return Err("tmop: --json-level is given more than once: choose one of numbers, names or paths\n".to_string());
        }
    }
    Ok(asked.then(|| level.unwrap_or_default()))
}

/// The message for a missing or unknown level, on stderr.
pub fn unknown_level_text(word: &str) -> String {
    if word.trim().is_empty() {
        "tmop: --json-level needs a level: numbers, names or paths\n".to_string()
    } else {
        format!("tmop: unknown --json-level '{word}': use numbers, names or paths\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::cpu_power::CpuPower;
    use crate::metrics::{DiskDrive, GpuAdapter};
    use serde_json::{json, Value as Json};
    use std::collections::BTreeSet;

    fn id() -> Identity {
        Identity { user: "ann".into(), profile: r"C:\Users\ann".into(), computer: "ANN-PC".into(), serials: vec!["WX1234567".into()], ignore_case: true, ..Default::default() }
    }

    fn linux_id() -> Identity {
        Identity { user: "ann".into(), profile: "/home/ann".into(), computer: "annbox".into(), ..Default::default() }
    }

    // --- redact -------------------------------------------------------------------------------

    #[test]
    fn the_profile_folder_is_replaced_as_a_whole() {
        assert_eq!(redact(r"C:\Users\ann\AppData\Local\x.exe", &id()), r"<profile>\AppData\Local\x.exe");
        assert_eq!(redact(r"C:\Users\ann", &id()), "<profile>");
        assert_eq!(redact(r"\\?\C:\Users\ann\x", &id()), r"\\?\<profile>\x");
        // A longer folder name is another folder.
        assert_eq!(redact(r"C:\Users\ann2\x", &id()), r"C:\Users\ann2\x");
        assert_eq!(redact(r"C:\Users\ann.bak\x", &id()), r"C:\Users\ann.bak\x");
        // A trailing separator in the profile does not matter.
        let with_slash = Identity { profile: r"C:\Users\ann\".into(), ..id() };
        assert_eq!(redact(r"C:\Users\ann\x", &with_slash), r"<profile>\x");
    }

    #[test]
    fn letter_case_and_slashes_do_not_matter_on_windows() {
        assert_eq!(redact(r"c:\USERS\Ann\x.exe", &id()), r"<profile>\x.exe");
        assert_eq!(redact("C:/Users/ann/x.exe", &id()), r"<profile>/x.exe");
        assert_eq!(redact("Owner: ANN", &id()), "Owner: <user>");
    }

    #[test]
    fn letter_case_matters_where_paths_are_case_sensitive() {
        let l = linux_id();
        assert_eq!(redact("/home/ann/x", &l), "<profile>/x");
        assert_eq!(redact("/home/Ann/x", &l), "/home/Ann/x");
        assert_eq!(redact("/mnt/ann/x", &l), "/mnt/<user>/x");
        assert_eq!(redact("/mnt/Ann/x", &l), "/mnt/Ann/x");
        // The computer name does not care.
        assert_eq!(redact("ANNBOX", &l), "<computer>");
    }

    #[test]
    fn the_user_name_is_replaced_where_it_stands_alone() {
        assert_eq!(redact(r"D:\Backups\ann\x", &id()), r"D:\Backups\<user>\x");
        assert_eq!(redact("ann's notes", &id()), "<user>'s notes");
        assert_eq!(redact("notes of ann.", &id()), "notes of <user>.");
        assert_eq!(redact(r"CORP\ann", &id()), r"CORP\<user>");
        assert_eq!(redact("sync (ann)", &id()), "sync (<user>)");
        // Not inside another word or file name.
        for same in ["annex", "channel", "ann.exe", "joann", "ann-sync", "ann_sync", "Banner"] {
            assert_eq!(redact(same, &id()), same);
        }
    }

    #[test]
    fn a_user_name_that_is_a_common_word_is_replaced_only_as_a_path_component() {
        let admin = Identity { user: "Administrator".into(), profile: r"C:\Users\Administrator".into(), ..id() };
        assert_eq!(redact(r"C:\Users\Administrator\x.exe", &admin), r"<profile>\x.exe");
        assert_eq!(redact(r"D:\Administrator\x.exe", &admin), r"D:\<user>\x.exe");
        assert_eq!(redact("Administrator", &admin), "<user>");
        // Words in a title or a product name stay.
        assert_eq!(redact("Administrator: Command Prompt", &admin), "Administrator: Command Prompt");
        assert_eq!(redact("Windows Administrator Tools", &admin), "Windows Administrator Tools");
        let user = Identity { user: "user".into(), profile: String::new(), ..id() };
        assert_eq!(redact("System User Interface", &user), "System User Interface");
        assert_eq!(redact("/home/user/x", &Identity { ignore_case: false, ..user.clone() }), "/home/<user>/x");
        // A short name is treated alike.
        let al = Identity { user: "al".into(), profile: String::new(), ..id() };
        assert_eq!(redact("Alpha total al.exe", &al), "Alpha total al.exe");
        assert_eq!(redact(r"E:\al\x", &al), r"E:\<user>\x");
    }

    #[test]
    fn the_computer_name_is_replaced_in_names_and_unc_paths() {
        assert_eq!(redact(r"\\ann-pc\share\x", &id()), r"\\<computer>\share\x");
        assert_eq!(redact("Remote desktop on ANN-PC", &id()), "Remote desktop on <computer>");
        assert_eq!(redact("ann-pc2", &id()), "ann-pc2");
        // A generic computer name is a path component only.
        let pc = Identity { computer: "DESKTOP".into(), ..id() };
        assert_eq!(redact("Windows Desktop Manager", &pc), "Windows Desktop Manager");
        assert_eq!(redact(r"\\DESKTOP\c$", &pc), r"\\<computer>\c$");
    }

    #[test]
    fn a_serial_number_is_replaced_wherever_it_stands() {
        assert_eq!(redact("Disk wx1234567 SSD", &id()), "Disk <serial> SSD");
        assert_eq!(redact("SN:WX1234567_1", &id()), "SN:<serial>_1");
        // Too short to tell from other text.
        let short = Identity { serials: vec!["ab".into(), "  ".into(), String::new()], ..id() };
        assert_eq!(redact("abab", &short), "abab");
    }

    #[test]
    fn a_placeholder_is_never_replaced_again() {
        let odd = Identity { user: "profile".into(), profile: r"C:\Users\profile".into(), computer: "boxname".into(), ignore_case: true, ..Default::default() };
        assert_eq!(redact(r"C:\Users\profile\x", &odd), r"<profile>\x");
        assert_eq!(redact("profile and boxname", &odd), "<user> and <computer>");
    }

    #[test]
    fn nothing_known_changes_nothing_and_odd_text_is_safe() {
        let none = Identity::default();
        for t in ["", "C:\\Users\\ann", "ä\u{0}\u{1F600}ß", " "] {
            assert_eq!(redact(t, &none), t);
        }
        // Text with characters whose lower case is longer, empty and unicode names.
        let uni = Identity { user: "Ünal".into(), profile: String::new(), computer: "İSTANBUL".into(), ignore_case: true, ..Default::default() };
        assert_eq!(redact("ünal \u{130}", &uni), "<user> \u{130}");
        assert_eq!(redact("", &uni), "");
    }

    #[test]
    fn every_form_of_the_computer_name_is_replaced() {
        let id = Identity { computer: "ann-pc.corp.example".into(), ..id() };
        for (text, want) in [
            (r"\\ANN-PC\share", r"\\<computer>\share"),
            (r"\\ANN-PC.corp.example\share", r"\\<computer>\share"),
            (r"\\ann-pc.CORP.example\share", r"\\<computer>\share"),
            ("ANN-PC.local", "<computer>"),
            ("host ANN-PC.corp.", "host <computer>."),
            ("on ann-pc.", "on <computer>."),
            ("Remote on ANN-PC (ann-pc.corp.example)", "Remote on <computer> (<computer>)"),
            // Not a longer name, nor the middle of another host's name.
            ("ann-pc2", "ann-pc2"),
            ("ann-pc-old.local", "ann-pc-old.local"),
            ("mail.ann-pc.example", "mail.ann-pc.example"),
        ] {
            assert_eq!(redact(text, &id), want, "{text}");
        }
        // macOS: `gethostname` gives "Ann-s-MacBook.local"; the plain name is a candidate too.
        let mac = Identity { computer: "Ann-s-MacBook.local".into(), extra_computers: vec!["Ann's MacBook".into()], ignore_case: true, ..Default::default() };
        assert_eq!(redact("Ann-s-MacBook.local and Ann-s-MacBook and Ann's MacBook", &mac), "<computer> and <computer> and <computer>");
        // A generic first label stays a whole component, with or without its domain.
        let pc = Identity { computer: "desktop.corp.example".into(), ..Default::default() };
        assert_eq!(redact(r"\\DESKTOP.corp.example\c$ Desktop Manager", &pc), r"\\<computer>\c$ Desktop Manager");
    }

    #[test]
    fn a_file_or_a_product_name_is_not_the_computer() {
        let nas = Identity { computer: "nas".into(), ..Default::default() };
        for same in ["nas.exe", "nas.service", "NAS.EXE", "nas.tar.gz", r"C:\tools\nas.exe"] {
            assert_eq!(redact(same, &nas), same);
        }
        assert_eq!(redact(r"\\nas\share and nas.corp.example", &nas), r"\\<computer>\share and <computer>");
        let studio = Identity { computer: "Studio".into(), ignore_case: true, ..Default::default() };
        assert_eq!(redact("Visual Studio Code", &studio), "Visual Studio Code");
        assert_eq!(redact(r"\\STUDIO\share", &studio), r"\\<computer>\share");
        assert_eq!(redact("studio.local", &studio), "<computer>");
        // A name that is no common word is still replaced in ordinary text, but not as a file.
        let pc = Identity { computer: "ann-pc".into(), ..Default::default() };
        assert_eq!(redact("Remote on ANN-PC", &pc), "Remote on <computer>");
        assert_eq!(redact("ann-pc.exe ann-pc.local", &pc), "ann-pc.exe <computer>");
    }

    proptest::proptest! {
        #[test]
        fn redact_never_panics(text in ".{0,60}", user in ".{0,8}", computer in ".{0,8}") {
            let i = Identity { user, computer, serials: vec!["abcd".into()], ignore_case: true, ..Default::default() };
            let _ = redact(&text, &i);
            let j = Identity { ignore_case: false, ..i };
            let _ = redact(&text, &j);
        }

        /// A serial number is gone from the output wherever it stands in the text, in any case.
        #[test]
        fn redact_removes_a_serial_wherever_it_stands(before in ".{0,20}", after in ".{0,20}", upper in proptest::bool::ANY) {
            let serial = if upper { "ABCD" } else { "abcd" };
            let i = Identity { serials: vec!["abcd".into()], ..Default::default() };
            let out = redact(&format!("{before}{serial}{after}"), &i);
            proptest::prop_assert!(!out.to_lowercase().contains("abcd"), "{out}");
        }
    }

    // --- the figures --------------------------------------------------------------------------

    #[test]
    fn a_figure_without_a_value_says_so_and_is_never_zero() {
        assert_eq!(serde_json::to_value(Figure::<f32>::measured(None)).unwrap(), json!({"reading": "not readable", "value": null}));
        assert_eq!(serde_json::to_value(Figure::<f32>::measured(Some(f32::NAN))).unwrap(), json!({"reading": "not readable", "value": null}));
        assert_eq!(serde_json::to_value(Figure::<f64>::measured(Some(f64::INFINITY))).unwrap(), json!({"reading": "not readable", "value": null}));
        assert_eq!(serde_json::to_value(Figure::<String>::withheld()).unwrap(), json!({"reading": "withheld", "value": null}));
        // A zero the system reported is 0.
        assert_eq!(serde_json::to_value(Figure::<u64>::measured(Some(0))).unwrap(), json!({"reading": "measured", "value": 0}));
        assert_eq!(serde_json::to_value(Figure::<f32>::estimated(Some(20.0))).unwrap(), json!({"reading": "estimated", "value": 20.0}));
        assert_eq!(serde_json::to_value(Figure::<f32>::estimated(None)).unwrap(), json!({"reading": "not readable", "value": null}));
    }

    /// Every figure of a document: its path and the figure object.
    fn figures(v: &Json, path: &str, out: &mut Vec<(String, Json)>) {
        match v {
            Json::Object(m) if m.len() == 2 && m.contains_key("reading") && m.contains_key("value") => {
                out.push((path.to_string(), v.clone()));
                figures(&m["value"], &format!("{path}.value"), out);
            }
            Json::Object(m) => m.iter().for_each(|(k, v)| figures(v, &format!("{path}.{k}"), out)),
            Json::Array(a) => a.iter().for_each(|v| figures(v, &format!("{path}[]"), out)),
            _ => {}
        }
    }

    /// Every path of the document, arrays as `[]`, in one sorted set.
    fn paths(v: &Json, path: &str, out: &mut BTreeSet<String>) {
        match v {
            Json::Object(m) => m.iter().for_each(|(k, v)| paths(v, &if path.is_empty() { k.clone() } else { format!("{path}.{k}") }, out)),
            Json::Array(a) => {
                out.insert(format!("{path}[]"));
                a.iter().for_each(|v| paths(v, &format!("{path}[]"), out));
            }
            _ => {
                out.insert(path.to_string());
            }
        }
    }

    /// A sample with every figure there, a drive and an adapter, and made-up identity text in every
    /// field that carries a name.
    fn sample() -> (Snapshot, Vec<ProcessRow>) {
        let mut s = Snapshot { seq: 5, ..Default::default() };
        s.cpu.name = "Fancy CPU 9000 (ANN-PC)".into();
        s.cpu.total_pct = Some(25.0);
        s.cpu.kernel_pct = Some(5.5);
        s.cpu.per_core_pct = vec![Some(30.0), None];
        s.cpu.logical_count = 2;
        s.cpu.base_mhz = Some(3000);
        s.cpu.max_mhz = Some(4000);
        s.cpu.power = Some(CpuPower { watts: 20.0, packages: vec![(0, 20.0)], source: "RAPL" });
        s.memory.total = 16 << 30;
        s.memory.available = 12 << 30;
        s.memory.used_pct = Some(25.0);
        s.disk.active_pct = Some(3.25);
        s.disk.read_bps = Some(0.0);
        s.disk.drives = vec![DiskDrive {
            id: "0".into(),
            name: "Disk 0".into(),
            title: "Disk 0 (C:) of ann".into(),
            model: "Made-up SSD WX1234567".into(),
            firmware: "FW1 ann".into(),
            space: Some((100, 400)),
            active_pct: Some(3.25),
            ..Default::default()
        }];
        s.network.rx_bps = Some(500.0);
        s.gpu.adapters = vec![GpuAdapter { id: "g0".into(), name: "Fancy GPU of ann".into(), utilization_pct: Some(7.0), dedicated_used: Some(1 << 20), ..Default::default() }];
        s.uptime = Some(std::time::Duration::from_secs(3600));
        s.process_count = Some(3);
        let row = |pid: u32, name: &str, cpu: f32, kb: u64, path: &str| ProcessRow {
            pid,
            name: name.into(),
            cpu_pct: Some(cpu),
            private_working_set: Some(kb * 1024),
            path: Some(path.into()),
            user: Some("ann".into()),
            command_line: Some("busy.exe --secret".into()),
            ..Default::default()
        };
        let rows = vec![
            row(4, "System", 1.0, 100, ""),
            row(1200, "busy (ann).exe", 12.0, 250_000, r"C:\Users\ann\busy.exe"),
            ProcessRow { pid: 7, name: "locked.exe".into(), ..Default::default() },
        ];
        (s, rows)
    }

    fn doc(privacy: Privacy) -> Json {
        let (s, rows) = sample();
        serde_json::to_value(build(&s, &rows, Os::Windows, privacy, &id()).unwrap()).unwrap()
    }

    /// The first element of a list figure.
    fn item(list: &Json, i: usize) -> &Json {
        &list["value"][i]
    }

    const NOT_READABLE: Json = Json::Null;

    fn not_readable() -> Json {
        json!({"reading": "not readable", "value": null})
    }

    /// `{"pc_text": ...}` objects as the text they stand for (made-up text without a hidden character).
    fn unmarked(v: Json) -> Json {
        match v {
            Json::Object(m) if m.len() == 1 && m.contains_key("pc_text") => Json::String(m["pc_text"].as_str().unwrap().replace(r"\\", r"\")),
            Json::Object(m) => Json::Object(m.into_iter().map(|(k, v)| (k, unmarked(v))).collect()),
            Json::Array(a) => a.into_iter().map(unmarked).collect(),
            v => v,
        }
    }

    /// What a tool returns is the printed document, with the text of the PC marked as such.
    #[test]
    fn the_marked_document_is_the_printed_one() {
        let (s, rows) = sample();
        for level in Privacy::ALL {
            let d = build(&s, &rows, Os::Windows, level, &id()).unwrap();
            let mut printed = Vec::new();
            write_json(&mut printed, &d).unwrap();
            let marked = d.marked();
            assert_eq!(unmarked(marked.clone()), serde_json::from_slice::<Json>(&printed).unwrap());
            assert_eq!(marked["system"]["os"], "Windows", "TMOP's own word is a plain string");
            assert_eq!(marked["cpu"]["name"]["value"].get("pc_text").is_some(), level != Privacy::Numbers);
        }
        assert_eq!(12.3f32.marked().to_string(), "12.3");
    }

    #[test]
    fn a_sentence_shows_paths_only_at_paths() {
        let id = id();
        let at = |privacy, s: &str| Gate { privacy, id: &id }.sentence(s).value.map(|t| t.as_str().to_string());
        let s = "Crash of \u{201c}C:\\Users\\ann\\My Tools\\x.exe\u{201d} on \u{201c}ANN-PC\u{201d} twice";
        assert_eq!(at(Privacy::Numbers, s), None);
        assert_eq!(at(Privacy::Names, s).unwrap(), "Crash of \u{201c}<path>\u{201d} on \u{201c}<computer>\u{201d} twice");
        assert_eq!(at(Privacy::Paths, s).unwrap(), "Crash of \u{201c}<profile>\\My Tools\\x.exe\u{201d} on \u{201c}<computer>\u{201d} twice");
        for (s, want) in [
            ("no file D:\\a b\\c d.txt there", "no file <path>"),
            ("see /opt/x y \u{201c}tool\u{201d} ran", "see <path> \u{201c}tool\u{201d} ran"),
            ("file:%5CUsers%5Cbob", "<path>"),
            ("\u{201c}\\Device\\HarddiskVolume3\u{201d} is full, 5 of 10 TCP/IP", "\u{201c}\\Device\\HarddiskVolume3\u{201d} is full, 5 of 10 TCP/IP"),
            ("an open \u{201c}quote D:\\x", "an open \u{201c}<path>\u{201d}"),
            ("saved D:secret.txt twice", "saved <path>"),
            ("\\Device\\HarddiskVolume3 reported 5 errors", "\\Device\\HarddiskVolume3 reported 5 errors"),
            ("on \\Device\\HarddiskVolume3 in D:\\x", "on \\Device\\HarddiskVolume3 in <path>"),
        ] {
            assert_eq!(at(Privacy::Names, s).unwrap(), want);
        }
    }

    #[test]
    fn a_value_with_a_path_is_shown_only_at_paths() {
        let id = id();
        let at = |privacy, s: &str| Gate { privacy, id: &id }.value(s);
        for path in [r"C:\x\y.exe", r"\\server\share", "/opt/x", "arg=/opt/x", "a%2Fb", r"\Device\HarddiskVolume3\secret.txt", r"\Device\HarddiskVolume3x\y", "myfolder/secret plan.txt", "myfolder/plan", "my/own/plan", "myfolder/", "D:secret.txt", "D:.secret", "x D:2024 plan", "SECRET/PLAN.TXT", "SECRET/PLAN", "migration/plan", "2025/plan", "\u{e9}t\u{e9}/plan", "~/plan", "./plan", "../plan"] {
            assert_eq!(at(Privacy::Names, path), Figure::withheld(), "{path}");
            assert!(at(Privacy::Paths, path).value.is_some(), "{path}");
        }
        // The known forms with a slash or a colon that are not a path.
        for name in [
            "tool.exe",
            "TCP/IP",
            "TCP/IP NetBIOS Helper",
            "I/O error",
            "HDMI/DVI (2)",
            "kworker/0:1",
            "kworker/0:1H-kblockd",
            "kworker/u16:3-events_unbound",
            "kworker/u:1",
            "kworker/R-rcu_gp",
            "ksoftirqd/0",
            "irq/126-nvidia",
            "jbd2/sda1-8",
            "25/12/2025",
            "2025/12/25 10:30:00",
            "3/4 done",
            "10/100/1000M Ethernet",
            "802.11a/b/g/n",
            "120 MB/s",
            "and/or",
            "a / b",
            "C:",
            "Disk 0 (C: D:)",
            "Disk 0 (C:, D:)",
            r"\Device\HarddiskVolume3",
            r"\Device\Harddisk1\DR1",
        ] {
            assert!(at(Privacy::Names, name).value.is_some(), "{name}");
        }
        assert_eq!(at(Privacy::Numbers, "tool.exe"), Figure::withheld());
    }

    #[test]
    fn a_name_without_quotes_that_holds_a_path_is_the_path() {
        assert_eq!(name_without_paths(r"My Folder\tool.exe"), "<path>");
        assert_eq!(name_without_paths("My Folder/tool.exe"), "<path>");
        assert_eq!(name_without_paths("My Tool"), "My Tool");
        assert_eq!(name_without_paths("the \u{201c}D:\\x\u{201d} service"), "the \u{201c}<path>\u{201d} service");
    }

    /// A process name or a drive title can be a path too.
    #[test]
    fn a_name_that_is_a_path_is_withheld_at_names() {
        let (mut s, mut rows) = sample();
        rows[1].name = "/home/zq/project/x".into();
        s.disk.drives[0].title = "/mnt/zq".into();
        let at = |level| serde_json::to_value(build(&s, &rows, Os::Linux, level, &id()).unwrap()).unwrap();
        let names = at(Privacy::Names);
        assert!(!names.to_string().contains("zq"), "{names}");
        assert_eq!(names["disks"]["drives"]["value"][0]["title"]["reading"], "withheld");
        let paths = at(Privacy::Paths).to_string();
        assert!(paths.contains("/home/zq/project/x") && paths.contains("/mnt/zq"));
    }

    #[test]
    fn text_with_numbers_is_tmops_own() {
        assert_eq!(Text::counts("showing {} of {} rows", &[200, 1_912]).as_str(), "showing 200 of 1,912 rows");
        assert_eq!(Text::counts("{}", &[1_234_567]).as_str(), "1,234,567");
        assert_eq!(Text::counts("{}", &[100]).as_str(), "100");
        assert_eq!(Text::filled("error {}, {}", &[15007]).as_str(), "error 15007, ?");
        assert_eq!(Text::number(f64::NAN), None);
        let id = id();
        let pc = Gate { privacy: Privacy::Names, id: &id }.name("tool.exe").value.unwrap();
        assert_eq!(Text::joined(&[Text::fixed("a"), pc, Text::fixed("b")], "; ").as_str(), "a; b", "text of the PC does not become TMOP's own");
    }

    /// The golden test of the shape: a change of a field name, a removed or added field changes
    /// this list (rule 82). Change `VERSION` with a breaking change.
    #[test]
    fn the_field_names_are_stable() {
        let mut got = BTreeSet::new();
        paths(&doc(Privacy::Names), "", &mut got);
        let got: Vec<String> = got.into_iter().collect();
        let want = include_str!("snapshot_fields.txt").lines().collect::<Vec<_>>().join("\n");
        assert_eq!(got.join("\n"), want);
    }

    #[test]
    fn the_shape_is_the_same_at_every_level() {
        let sets: Vec<BTreeSet<String>> = Privacy::ALL
            .iter()
            .map(|p| {
                let mut s = BTreeSet::new();
                paths(&doc(*p), "", &mut s);
                s
            })
            .collect();
        assert_eq!(sets[0], sets[1]);
        assert_eq!(sets[1], sets[2]);
    }

    #[test]
    fn the_values_of_a_fixed_sample() {
        let d = doc(Privacy::Names);
        assert_eq!(d["version"], 1);
        assert_eq!(d["privacy"], "names");
        assert_eq!(d["system"]["os"], "Windows");
        assert_eq!(d["system"]["uptime_seconds"], json!({"reading": "measured", "value": 3600}));
        assert_eq!(d["cpu"]["usage_pct"], json!({"reading": "measured", "value": 25.0}));
        assert_eq!(d["cpu"]["per_core_pct"], json!({"reading": "measured", "value": [{"reading": "measured", "value": 30.0}, {"reading": "not readable", "value": null}]}));
        assert_eq!(d["cpu"]["package_power_w"], json!({"reading": "estimated", "value": 20.0}));
        assert_eq!(d["memory"]["used_bytes"], json!({"reading": "measured", "value": 4u64 << 30}));
        assert_eq!(d["memory"]["total_bytes"]["value"], 16u64 << 30);
        assert_eq!(d["disks"]["read_bytes_per_s"], json!({"reading": "measured", "value": 0.0}));
        assert_eq!(item(&d["disks"]["drives"], 0)["used_bytes"]["value"], 100);
        assert_eq!(d["health"]["level"], json!({"reading": "measured", "value": "good"}));
        assert_eq!(d["health"]["based_on"], json!(["memory", "cpu", "disk"]));
        assert_eq!(item(&d["gpu"]["adapters"], 0)["state"], "live");
        // Largest memory first; the unreadable one last.
        let top = &d["processes"]["top_by_memory"];
        let pids: Vec<u64> = top["value"].as_array().unwrap().iter().map(|p| p["pid"].as_u64().unwrap()).collect();
        assert_eq!(pids, [1200, 4, 7]);
        assert_eq!(item(top, 2)["memory_bytes"], not_readable());
        assert_eq!(item(top, 2)["cpu_pct"], not_readable());
    }

    #[test]
    fn a_sample_without_readings_is_not_readable_never_zero() {
        let s = Snapshot::default();
        let d = serde_json::to_value(build(&s, &[], Os::Linux, Privacy::Paths, &id()).unwrap()).unwrap();
        let mut all = Vec::new();
        figures(&d, "", &mut all);
        assert!(all.len() > 20);
        for (path, f) in &all {
            assert_eq!(f, &not_readable(), "{path}");
        }
        // The lists are not readable, not empty; the verdict is not "good".
        for list in [&d["cpu"]["per_core_pct"], &d["disks"]["drives"], &d["gpu"]["adapters"], &d["processes"]["top_by_memory"]] {
            assert_eq!(list, &not_readable());
        }
        assert_eq!(d["health"]["level"], not_readable());
        assert_eq!(d["health"]["based_on"], json!([]));
        assert_eq!(d["health"]["bottleneck"], NOT_READABLE);
        assert_eq!(d["health"]["busiest_app"]["reading"], "not readable");
    }

    /// A list is judged by its own source: a busy disk with no drive listed, or a GPU load with no
    /// GPU listed, is not readable, never `[]`.
    #[test]
    fn an_empty_list_is_not_readable_whatever_the_total_says() {
        let (mut s, _) = sample();
        s.cpu.per_core_pct = vec![];
        s.disk.drives = vec![];
        s.gpu.adapters = vec![];
        s.gpu.utilization_pct = Some(1.0);
        assert!(s.disk.active_pct.is_some());
        let d = serde_json::to_value(build(&s, &[], Os::Linux, Privacy::Names, &id()).unwrap()).unwrap();
        for list in [&d["disks"]["drives"], &d["gpu"]["adapters"], &d["cpu"]["per_core_pct"], &d["processes"]["top_by_memory"]] {
            assert_eq!(list, &not_readable());
        }
    }

    /// Rule 79 inside list items: a drive and an adapter without a temperature, power, clock or a
    /// size give not readable there, never 0.
    #[test]
    fn a_missing_figure_in_a_list_item_is_not_readable_never_zero() {
        let (mut s, _) = sample();
        s.disk.drives[0].temperature = None;
        s.disk.drives[0].space = None;
        s.disk.drives[0].read_bps = None;
        s.gpu.adapters[0].temperature_c = None;
        s.gpu.adapters[0].power_w = None;
        s.gpu.adapters[0].clock_mhz = None;
        s.gpu.adapters[0].dedicated_total = None;
        let rows = [ProcessRow { pid: 9, name: "x".into(), ..Default::default() }];
        let d = serde_json::to_value(build(&s, &rows, Os::Linux, Privacy::Names, &id()).unwrap()).unwrap();
        let drive = item(&d["disks"]["drives"], 0);
        for k in ["temperature_c", "used_bytes", "total_bytes", "read_bytes_per_s", "write_bytes_per_s"] {
            assert_eq!(drive[k], not_readable(), "drive {k}");
        }
        let gpu = item(&d["gpu"]["adapters"], 0);
        for k in ["temperature_c", "power_w", "clock_mhz", "dedicated_total_bytes", "shared_used_bytes", "shared_total_bytes"] {
            assert_eq!(gpu[k], not_readable(), "adapter {k}");
        }
        let p = item(&d["processes"]["top_by_memory"], 0);
        for k in ["cpu_pct", "memory_bytes"] {
            assert_eq!(p[k], not_readable(), "process {k}");
        }
        // And one that was read as 0 stays 0.
        assert_eq!(gpu["utilization_pct"]["value"], 7.0);
    }

    #[test]
    fn the_health_level_is_not_good_when_nothing_was_read() {
        // First sample: memory only.
        let mut s = Snapshot { seq: 1, ..Default::default() };
        s.memory.used_pct = Some(10.0);
        s.memory.total = 1 << 30;
        let d = build(&s, &[], Os::Linux, Privacy::Names, &id()).unwrap();
        assert_eq!(d.health.based_on, [Text::fixed("memory")]);
        assert_eq!(d.health.level.value, Some(Text::fixed("good")));
        assert_eq!(d.health.headline.as_str(), "Taking the first readings.");
        // Nothing read.
        let d = build(&Snapshot { seq: 1, ..Default::default() }, &[], Os::Linux, Privacy::Names, &id()).unwrap();
        assert_eq!((d.health.level.reading, d.health.level.value), (Status::NotReadable, None));
        assert_eq!(d.health.headline.as_str(), "Taking the first readings.");
        let d = build(&Snapshot { seq: 5, ..Default::default() }, &[], Os::Linux, Privacy::Names, &id()).unwrap();
        assert_eq!((d.health.level.reading, d.health.level.value), (Status::NotReadable, None));
        assert_eq!(d.health.headline.as_str(), "Nothing could be read.");
        assert!(d.health.based_on.is_empty());
    }

    #[test]
    fn a_value_is_there_exactly_when_the_reading_says_so() {
        for p in Privacy::ALL {
            let mut all = Vec::new();
            figures(&doc(p), "", &mut all);
            for (path, f) in all {
                let has = !f["value"].is_null();
                assert_eq!(has, matches!(f["reading"].as_str(), Some("measured" | "estimated" | "at least")), "{path}: {f}");
            }
        }
    }

    #[test]
    fn numbers_has_no_name_and_no_path() {
        let text = serde_json::to_string(&doc(Privacy::Numbers)).unwrap();
        for leak in ["busy", "System", "Fancy", "Made-up", "FW1", "Disk 0", "ann", "ANN", r"C:\\Users"] {
            assert!(!text.contains(leak), "{leak} in {text}");
        }
        let d = doc(Privacy::Numbers);
        assert_eq!(d["cpu"]["name"], json!({"reading": "withheld", "value": null}));
        assert_eq!(item(&d["processes"]["top_by_memory"], 0)["name"]["reading"], "withheld");
        assert_eq!(d["health"]["busiest_app"]["reading"], "withheld");
        // The numbers are all there.
        assert_eq!(item(&d["processes"]["top_by_memory"], 0)["memory_bytes"]["value"], 250_000u64 * 1024);
        assert_eq!(item(&d["processes"]["top_by_memory"], 0)["pid"], 1200);
    }

    /// Every field that carries a name holds identity text in the sample; at `names` each one of
    /// them must come out replaced. Taking the replacement out of one field fails its line.
    #[test]
    fn every_name_field_is_replaced_at_names() {
        let d = doc(Privacy::Names);
        let name = |v: &Json| v["value"].as_str().unwrap().to_string();
        let fields = [
            ("cpu.name", name(&d["cpu"]["name"]), "Fancy CPU 9000 (<computer>)"),
            ("gpu name", name(&item(&d["gpu"]["adapters"], 0)["name"]), "Fancy GPU of <user>"),
            ("drive title", name(&item(&d["disks"]["drives"], 0)["title"]), "Disk 0 (C:) of <user>"),
            ("drive model", name(&item(&d["disks"]["drives"], 0)["model"]), "Made-up SSD <serial>"),
            ("drive firmware", name(&item(&d["disks"]["drives"], 0)["firmware"]), "FW1 <user>"),
            ("process name", name(&item(&d["processes"]["top_by_memory"], 0)["name"]), "busy (<user>).exe"),
            ("busiest app", name(&d["health"]["busiest_app"]), "busy (<user>).exe"),
        ];
        for (field, got, want) in fields {
            assert_eq!(got, want, "{field}");
        }
        assert_eq!(item(&d["processes"]["top_by_memory"], 0)["path"], json!({"reading": "withheld", "value": null}));
        let text = serde_json::to_string(&d).unwrap();
        for leak in ["ann", "ANN", "WX1234567", "Users"] {
            assert!(!text.contains(leak), "{leak} in {text}");
        }
    }

    #[test]
    fn paths_adds_the_path_with_the_identity_replaced() {
        let d = doc(Privacy::Paths);
        let top = &d["processes"]["top_by_memory"];
        assert_eq!(item(top, 0)["path"], json!({"reading": "measured", "value": r"<profile>\busy.exe"}));
        // A process without a path is not readable at this level.
        assert_eq!(item(top, 1)["path"], not_readable());
        assert_eq!(item(top, 0)["name"]["value"], "busy (<user>).exe");
        let (s, mut rows) = sample();
        rows[1].path = Some(r"\\ANN-PC\share\ann\x.exe".into());
        let d = serde_json::to_value(build(&s, &rows, Os::Windows, Privacy::Paths, &id()).unwrap()).unwrap();
        assert_eq!(item(&d["processes"]["top_by_memory"], 0)["path"]["value"], r"\\<computer>\share\<user>\x.exe");
        let text = serde_json::to_string(&d).unwrap();
        assert!(!text.to_lowercase().contains("ann"), "{text}");
    }

    #[test]
    fn the_short_form_of_the_profile_folder_is_replaced() {
        let (profiles, users) = short_forms(r"C:\Users\annsmith", Some(r"C:\Users\ANNSMI~1".into()));
        assert_eq!((profiles.as_slice(), users.as_slice()), (&[r"C:\Users\ANNSMI~1".to_string()][..], &["ANNSMI~1".to_string()][..]));
        let id = Identity { user: "annsmith".into(), profile: r"C:\Users\annsmith".into(), computer: "ANN-PC".into(), extra_profiles: profiles, extra_users: users, ignore_case: true, ..Default::default() };
        assert_eq!(redact(r"C:\Users\ANNSMI~1\tool.exe", &id), r"<profile>\tool.exe");
        assert_eq!(redact(r"D:\Old\annsmi~1\tool.exe", &id), r"D:\Old\<user>\tool.exe");
        // No short form, or the same folder: nothing to add.
        assert_eq!(short_forms(r"C:\Users\ann", None), Default::default());
        assert_eq!(short_forms(r"C:\Users\ann", Some(r"C:\USERS\ANN".into())), Default::default());
        // A short form of a folder above the profile adds no user name.
        assert!(short_forms(r"C:\Long Folder\ann", Some(r"C:\LONGFO~1\ann".into())).1.is_empty());
    }

    /// A sentinel in every input that must never reach the output (the command line, the account of
    /// a process, a window title where TMOP has one): it is nowhere, at any level.
    #[test]
    fn a_command_line_a_title_or_an_account_is_in_no_level() {
        const SENTINEL: &str = "SENTINEL-8f3a";
        let (mut s, mut rows) = sample();
        for r in &mut rows {
            r.command_line = Some(format!("{SENTINEL} --arg"));
            r.user = Some(format!("{SENTINEL}-account"));
        }
        s.errors.push(SENTINEL.into());
        for p in Privacy::ALL {
            let text = serde_json::to_string(&build(&s, &rows, Os::Windows, p, &id()).unwrap()).unwrap();
            assert!(!text.contains(SENTINEL), "sentinel at {p:?}");
            assert!(!text.contains("--arg"), "command line at {p:?}");
        }
        // No key of the document is named for them either.
        let mut keys = BTreeSet::new();
        paths(&doc(Privacy::Paths), "", &mut keys);
        for k in &keys {
            assert!(!["user", "command", "cmdline", "title_of_window", "window"].iter().any(|bad| k.split('.').any(|part| part.trim_end_matches("[]") == *bad)), "{k}");
        }
    }

    #[test]
    fn at_most_ten_processes_are_listed() {
        let (s, _) = sample();
        let rows: Vec<ProcessRow> = (1..=30).map(|i| ProcessRow { pid: i, name: format!("p{i}"), private_working_set: Some(u64::from(i)), ..Default::default() }).collect();
        let d = build(&s, &rows, Os::Linux, Privacy::Names, &id()).unwrap();
        let top = d.processes.top_by_memory.value.unwrap();
        assert_eq!(top.len(), TOP_PROCESSES);
        assert_eq!(top[0].pid, 30);
    }

    #[test]
    fn the_health_verdict_is_the_summary_pages() {
        let (mut s, rows) = sample();
        s.memory.used_pct = Some(95.0);
        let d = build(&s, &rows, Os::Linux, Privacy::Names, &id()).unwrap();
        assert_eq!((d.health.level.value, d.health.bottleneck), (Some(Text::fixed("critical")), Some(Text::fixed("memory"))));
        assert_eq!(d.health.headline.as_str(), "Memory is almost full.");
        // One sample is no history: a CPU at 99 % has not lasted long enough for "critical".
        s.memory.used_pct = Some(10.0);
        s.cpu.total_pct = Some(99.0);
        let d = build(&s, &rows, Os::Linux, Privacy::Names, &id()).unwrap();
        assert_eq!((d.health.level.value, d.health.bottleneck), (Some(Text::fixed("elevated")), Some(Text::fixed("cpu"))));
    }

    #[test]
    fn the_document_is_json_that_parses_back() {
        let (s, rows) = sample();
        let mut out = Vec::new();
        write_json(&mut out, &build(&s, &rows, Os::MacOs, Privacy::Names, &id()).unwrap()).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.ends_with("}\n"));
        let back: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(back["system"]["os"], "macOS");
    }

    // --- the identity -------------------------------------------------------------------------

    fn raw() -> RawIdentity {
        RawIdentity { user: Some("ann".into()), profile: Some(r"C:\Users\ann".into()), computer: Some("ANN-PC".into()), ignore_case: true, ..Default::default() }
    }

    #[test]
    fn the_identity_comes_from_the_systems_answers() {
        let id = Identity::from_raw(&raw()).unwrap();
        assert_eq!((id.user.as_str(), id.profile.as_str(), id.computer.as_str()), ("ann", r"C:\Users\ann", "ANN-PC"));
        // The environment only adds: other answers are candidates, repeats and blanks are dropped.
        let more = RawIdentity {
            extra_users: vec!["ANN".into(), "bob".into(), "BOB".into(), "  ".into()],
            extra_profiles: vec![r"c:\users\ann".into(), "/home/bob".into()],
            extra_computers: vec!["ann-pc".into(), "Ann's MacBook".into()],
            ..raw()
        };
        let id = Identity::from_raw(&more).unwrap();
        assert_eq!(id.user, "ann");
        assert_eq!(id.extra_users, ["bob"]);
        assert_eq!(id.extra_profiles, ["/home/bob"]);
        assert_eq!(id.extra_computers, ["Ann's MacBook"]);
        assert_eq!(redact("/home/bob/x by bob on Ann's MacBook", &id), "<profile>/x by <user> on <computer>");
    }

    /// The refusal: without the system's user name or computer name (whatever the environment says)
    /// there is no identity and no snapshot with names; `numbers` needs none.
    #[test]
    fn without_a_user_or_computer_name_there_is_no_snapshot_with_names() {
        let env_only = RawIdentity { user: None, extra_users: vec!["ann".into()], extra_computers: vec!["ANN-PC".into()], computer: Some("  ".into()), ..raw() };
        assert_eq!(Identity::from_raw(&env_only), Err(Unreadable { user: true, computer: true }));
        assert_eq!(Identity::from_raw(&RawIdentity { user: Some(String::new()), ..raw() }), Err(Unreadable { user: true, computer: false }));
        assert_eq!(Identity::from_raw(&RawIdentity { computer: None, ..raw() }), Err(Unreadable { user: false, computer: true }));
        let (s, rows) = sample();
        let blank = Identity { user: "ann".into(), ..Default::default() };
        for p in [Privacy::Names, Privacy::Paths] {
            assert_eq!(build(&s, &rows, Os::Windows, p, &blank), Err(Unreadable { user: false, computer: true }), "{p:?}");
            assert_eq!(build(&s, &rows, Os::Windows, p, &Identity::default()), Err(Unreadable { user: true, computer: true }), "{p:?}");
        }
        assert!(build(&s, &rows, Os::Windows, Privacy::Numbers, &Identity::default()).is_ok());
        // The message names what is missing and the way out.
        let m = Unreadable { user: true, computer: false }.to_string();
        assert!(m.starts_with("tmop: ") && m.contains("the user name of this PC") && m.contains("--json-level numbers") && m.ends_with('\n'), "{m}");
        assert!(Unreadable { user: true, computer: true }.to_string().contains("the user name and the computer name"));
    }

    /// The environment only adds candidates: what the system did not answer stays unknown.
    #[test]
    fn the_environment_never_replaces_the_systems_answer() {
        let env = |n: &str| Some(format!("env-{n}"));
        let raw = raw_from(SystemAnswers { user: Some("ann".into()), profile: Some("/home/ann".into()), computer: Some("annbox".into()), ..Default::default() }, env);
        assert_eq!((raw.user.as_deref(), raw.profile.as_deref(), raw.computer.as_deref()), (Some("ann"), Some("/home/ann"), Some("annbox")));
        assert!(raw.extra_users.contains(&"env-USERNAME".to_string()) && raw.extra_computers.contains(&"env-HOSTNAME".to_string()) && raw.extra_profiles.contains(&"env-HOME".to_string()));
        let raw = raw_from(SystemAnswers::default(), env);
        assert_eq!((raw.user.clone(), raw.profile.clone(), raw.computer.clone()), (None, None, None));
        assert_eq!(Identity::from_raw(&raw), Err(Unreadable { user: true, computer: true }));
    }

    const CHILD: &str = "TMOP_TEST_IDENTITY_CHILD";
    const FAKE: &str = "zz-not-from-the-system";

    /// Runs in the child process of the test below, with every identity variable set to `FAKE`.
    /// Asserts without printing a value: the real ones name this PC.
    #[test]
    fn child_identity() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        let raw = raw_current();
        for (what, value) in [("user", &raw.user), ("profile", &raw.profile), ("computer", &raw.computer)] {
            assert!(value.as_deref().is_some_and(|v| !v.contains(FAKE)), "{what} is not the system's answer");
        }
        for (what, extra) in [("users", &raw.extra_users), ("profiles", &raw.extra_profiles), ("computers", &raw.extra_computers)] {
            assert!(extra.iter().any(|v| v.contains(FAKE)), "the environment's {what} are candidates");
        }
    }

    /// The system calls themselves, with the environment saying something else. A child process has
    /// that environment: this process's is shared by all tests.
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn the_identity_is_asked_of_the_system_not_the_environment() {
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["snapshot::tests::child_identity", "--exact", "--test-threads=1"]).env(CHILD, "1").env_remove("SUDO_USER");
        for n in ["USERNAME", "USER", "LOGNAME", "COMPUTERNAME", "HOSTNAME"] {
            cmd.env(n, FAKE);
        }
        for n in ["USERPROFILE", "HOME"] {
            cmd.env(n, format!("/{FAKE}"));
        }
        let out = cmd.output().expect("run the test binary");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && stdout.contains("1 passed"), "{stdout}");
    }

    /// A program that is missing, fails or takes too long gives no answer.
    #[cfg(unix)]
    #[test]
    fn a_helper_program_is_waited_for_only_so_long() {
        use std::time::Duration;
        let sh = |script: &str| {
            let mut c = std::process::Command::new("/bin/sh");
            c.args(["-c", script]);
            c
        };
        let long = Duration::from_secs(60);
        assert_eq!(output_within(&mut sh("echo Name"), long).as_deref(), Some("Name"));
        assert_eq!(output_within(&mut sh("echo Name; exit 1"), long), None);
        assert_eq!(output_within(&mut std::process::Command::new("/nonexistent/scutil"), long), None);
        // It has printed, but does not end: ended and not believed.
        assert_eq!(output_within(&mut sh("echo Name; exec sleep 30"), Duration::from_millis(200)), None);
    }

    /// The refusal ends the start option with a non-zero code and prints no snapshot.
    #[test]
    fn a_refused_snapshot_prints_nothing_and_exits_non_zero() {
        for level in [Privacy::Names, Privacy::Paths] {
            let mut err = Vec::new();
            let code = run(level, || Err(Unreadable { user: true, computer: false }), |_| panic!("printed a snapshot"), &mut err);
            assert_eq!(code, REFUSED);
            assert_ne!(code, 0);
            assert!(String::from_utf8(err).unwrap().contains("--json-level numbers"));
        }
        // `numbers` does not even ask.
        let mut err = Vec::new();
        assert_eq!(run(Privacy::Numbers, || panic!("asked"), |_| 0, &mut err), 0);
        assert!(err.is_empty());
    }

    /// Rule 82: a `String` is no [`Safe`] type, so a field of one in an output type does not
    /// compile (the `output!` macro checks each field). The inherent method wins when the bound
    /// holds.
    #[test]
    fn a_raw_string_cannot_be_a_field_of_the_document() {
        struct Probe<T>(std::marker::PhantomData<T>);
        trait Unsafe {
            fn is_safe(&self) -> bool {
                false
            }
        }
        impl<T> Unsafe for Probe<T> {}
        impl<T: Safe> Probe<T> {
            #[allow(dead_code)]
            fn is_safe(&self) -> bool {
                true
            }
        }
        macro_rules! is_safe {
            ($t:ty) => {
                Probe::<$t>(std::marker::PhantomData).is_safe()
            };
        }
        assert!(!is_safe!(String));
        assert!(!is_safe!(&'static str));
        assert!(!is_safe!(Option<String>));
        assert!(!is_safe!(Figure<String>));
        assert!(!is_safe!(Vec<String>));
        assert!(is_safe!(Text));
        assert!(is_safe!(Figure<Vec<Process>>));
    }

    /// Each headline the Summary page's verdict can give is printed as it is, from the fixed list.
    #[test]
    fn every_headline_of_the_verdict_is_fixed_text() {
        let levels = [None, Some(10.0), Some(82.0), Some(99.0)];
        let held = health::Lasting { cpu: health::CRITICAL_AFTER, disk: health::CRITICAL_AFTER, ..Default::default() };
        for i in 0..64 {
            let (mem, cpu, disk) = (levels[i % 4], levels[i / 4 % 4], levels[i / 16]);
            for seq in [1, 5] {
                for lasting in [Lasting::default(), held] {
                    let mut s = Snapshot { seq, ..Default::default() };
                    (s.memory.used_pct, s.cpu.total_pct, s.disk.active_pct) = (mem, cpu, disk);
                    let h = health::health(&s, &[], lasting).headline;
                    assert_eq!(headline_text(&h).as_str(), h);
                }
            }
        }
        assert_eq!(headline_text("ann's PC looks good.").as_str(), "See the Summary page of TMOP.");
    }

    /// Rule 47: the busiest app's figure is a lower bound when one of its processes is unread.
    #[test]
    fn a_lower_bound_is_not_called_measured() {
        let (s, mut rows) = sample();
        let whole = doc(Privacy::Names);
        assert_eq!(whole["health"]["busiest_app_cpu_pct"]["reading"], "measured");
        rows.push(ProcessRow { pid: 1201, name: "busy (ann).exe".into(), ..Default::default() });
        let d = serde_json::to_value(build(&s, &rows, Os::Windows, Privacy::Names, &id()).unwrap()).unwrap();
        assert_eq!(d["health"]["busiest_app_cpu_pct"], json!({"reading": "at least", "value": 12.0}));
    }

    // --- the command line ---------------------------------------------------------------------

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_options_choose_the_level() {
        assert_eq!(parse_args(&args(&["--dump"])), Ok(None));
        assert_eq!(parse_args(&args(&[])), Ok(None));
        assert_eq!(parse_args(&args(&["--dump", "--json"])), Ok(Some(Privacy::Names)));
        // `--json` and `--json-level` print the snapshot without `--dump` as well.
        assert_eq!(parse_args(&args(&["--json"])), Ok(Some(Privacy::Names)));
        assert_eq!(parse_args(&args(&["--json-level=paths"])), Ok(Some(Privacy::Paths)));
        assert_eq!(parse_args(&args(&["--dump", "--json", "--json-level=numbers"])), Ok(Some(Privacy::Numbers)));
        assert_eq!(parse_args(&args(&["--json-level=paths", "--dump"])), Ok(Some(Privacy::Paths)));
        assert_eq!(parse_args(&args(&["--dump", "--json", "--json-level", "Paths"])), Ok(Some(Privacy::Paths)));
        assert_eq!(parse_args(&args(&["--dump", "--json-level", "names", "--opaque"])), Ok(Some(Privacy::Names)));
    }

    #[test]
    fn an_unknown_missing_or_repeated_level_is_an_error_naming_the_choices() {
        for bad in [
            args(&["--dump", "--json", "--json-level=all"]),
            args(&["--json-level", "everything"]),
            args(&["--json-level="]),
            args(&["--dump", "--json-level"]),
            args(&["--json-level", "--dump"]),
            args(&["--json-level=numbers", "--json-level=paths"]),
            args(&["--json-level=names", "--json-level", "names"]),
        ] {
            let e = parse_args(&bad).expect_err("an error");
            assert!(e.starts_with("tmop: ") && e.contains("numbers, names or paths") && e.ends_with('\n'), "{e}");
        }
        assert!(parse_args(&args(&["--json-level=all"])).unwrap_err().contains("'all'"));
        assert!(parse_args(&args(&["--json-level=names", "--json-level=names"])).unwrap_err().contains("more than once"));
    }

    #[test]
    fn the_levels_have_their_words() {
        for p in Privacy::ALL {
            assert_eq!(Privacy::from_word(p.word()), Some(p));
            assert_eq!(serde_json::to_value(p).unwrap(), json!(p.word()));
        }
        assert_eq!(Privacy::from_word(" NAMES "), Some(Privacy::Names));
        assert_eq!(Privacy::from_word(""), None);
        assert_eq!(Privacy::default(), Privacy::Names);
    }
}
