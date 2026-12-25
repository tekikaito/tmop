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
//! resources that had a reading; the verdict says nothing of the others.
//!
//! # Rules
//!
//! 79. Every value that may be missing is a [`Figure`], in a list item as at the top; "not
//!     readable" is `null` with `"reading": "not readable"`, never 0, never an empty string, never
//!     an empty list and never left out. A value that is not finite is not readable. The health
//!     level is not readable when nothing was read: "good" is said only of what was read.
//!     Checked below.
//! 80. Three privacy levels. `numbers`: measurements, sizes and counts only; no process, app,
//!     device or drive name, no path. `names` (the default of `--dump --json`): adds process and
//!     app names, the CPU and GPU model, drive titles, models and firmware, with the user name,
//!     the computer name and serial numbers replaced by fixed placeholders. `paths`: `names` plus
//!     the full paths of the processes, which are the only text left as it is (their user name
//!     and computer name are not replaced; names are replaced as at `names`). A command line, a
//!     window title and the account a process runs as are in no level. The shape is the same at
//!     every level. The levels fail closed: at `names` and `paths` a snapshot is made only when the
//!     user name and the computer name were read from the system ([`Identity::from_raw`] takes the
//!     system's answer, the environment only adds candidates); else [`build`] returns
//!     [`Unreadable`] and the start option prints a message and exits with 1, and never prints a
//!     snapshot with nothing replaced.
//! 81. The replacement ([`redact`], pure; inputs: the text and an [`Identity`]) is one left-to-right
//!     pass, the longest match first, so a placeholder is never replaced again. The profile folder
//!     is replaced as a whole (`<profile>`), case-insensitively on Windows and macOS and with `/`
//!     for `\`. The user name (`<user>`) is replaced where it stands alone: a whole word
//!     (neighbours are no letter, digit, `_` or `-`; a dot inside the name `ann.exe` counts as part
//!     of it, a dot that ends a sentence does not). The computer name (`<computer>`) is replaced
//!     as the whole host name and as its first label, case-insensitively, and a `.domain` part
//!     after it belongs to the match (`ANN-PC.corp.example`, `Ann.local`); on macOS the plain
//!     computer name of System Settings is replaced as well. A name that is a common word
//!     (`admin`, `user`, `test`, ...) or shorter than 3 characters is replaced only where it is a
//!     whole path component, so `Administrator: Command Prompt` and `Alpha` stay as they are. A
//!     serial number of at least 4 characters is replaced wherever it occurs (`<serial>`),
//!     case-insensitively. Known limit: a profile folder written as an 8.3 short name
//!     (`C:\Users\ADMINI~1`) is not matched.
//! 82. `version` is 1 and changes only when a field is renamed, removed or changes its meaning. A
//!     new section is a new optional field of [`Document`] (`Option`, skipped when `None`), added
//!     without a new version; a reader ignores keys it does not know. The field names are pinned
//!     by a golden test.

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

#[cfg(windows)]
fn raw_current() -> RawIdentity {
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
    let profile = crate::pro::winutil::known_folder(&windows::Win32::UI::Shell::FOLDERID_Profile).map(|p| p.to_string_lossy().into_owned());
    RawIdentity {
        user,
        profile,
        computer: computer(ComputerNameDnsHostname),
        extra_users: ["USERNAME"].iter().filter_map(|n| env_text(n)).collect(),
        extra_profiles: ["USERPROFILE"].iter().filter_map(|n| env_text(n)).collect(),
        extra_computers: ["COMPUTERNAME", "HOSTNAME"].iter().filter_map(|n| env_text(n)).chain(computer(ComputerNameNetBIOS)).collect(),
        ignore_case: true,
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn raw_current() -> RawIdentity {
    let account = crate::platform::account();
    let mut extra_users: Vec<String> = ["USER", "LOGNAME"].iter().filter_map(|n| env_text(n)).collect();
    let mut extra_profiles: Vec<String> = env_text("HOME").into_iter().collect();
    // `sudo` runs as root; the person is the account it was started from.
    if let Some(sudo) = env_text("SUDO_USER") {
        if let Some((_, Some(home))) = crate::platform::account_named(&sudo) {
            extra_profiles.push(home);
        }
        extra_users.push(sudo);
    }
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut extra_computers: Vec<String> = ["HOSTNAME"].iter().filter_map(|n| env_text(n)).collect();
    #[cfg(target_os = "macos")]
    {
        // The name in System Settings ("Ann's MacBook"); `gethostname` gives "Ann-s-MacBook.local".
        let out = std::process::Command::new("scutil").args(["--get", "ComputerName"]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
        if let Some(name) = out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|n| !n.is_empty()) {
            extra_computers.push(name);
        }
    }
    RawIdentity {
        user: account.as_ref().map(|(n, _)| n.clone()),
        profile: account.and_then(|(_, h)| h),
        computer: crate::platform::hostname(),
        extra_users,
        extra_profiles,
        extra_computers,
        ignore_case: cfg!(target_os = "macos"),
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn raw_current() -> RawIdentity {
    // Nothing is asked of the system here: no answer, so no snapshot with names.
    RawIdentity::default()
}

/// Names that stand for a role, not a person: as a user or computer name they are replaced only as
/// a whole path component (rule 81).
const COMMON_WORDS: &[&str] = &[
    "admin", "administrator", "administrators", "user", "users", "test", "guest", "default", "public", "system", "root", "owner", "home", "pc", "computer", "desktop", "laptop", "windows", "temp", "tmp", "data", "work", "main", "me", "none", "unknown",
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
        push(name, true, COMPUTER, edge_of(name), true);
        push(label, true, COMPUTER, edge_of(label), true);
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
            let end = if r.host { host_end(&chars, end) } else { end };
            let ok = match r.edge {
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
// The document.

/// The document `--dump --json` prints. New sections are added as `Option` fields that are
/// skipped when `None` (rule 82).
#[derive(Clone, Debug, PartialEq, Serialize)]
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

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct System {
    /// "Windows", "Linux", "macOS".
    pub os: &'static str,
    /// The CPU architecture TMOP was built for ("x86_64", "aarch64").
    pub arch: &'static str,
    pub tmop_version: &'static str,
    pub uptime_seconds: Figure<u64>,
    pub process_count: Figure<u64>,
    pub thread_count: Figure<u64>,
    /// Open handles (Windows) or open files; not readable where the OS has no system-wide count.
    pub handle_count: Figure<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cpu {
    /// The model name.
    pub name: Figure<String>,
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

#[derive(Clone, Debug, PartialEq, Serialize)]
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

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Disks {
    pub active_pct: Figure<f32>,
    pub read_bytes_per_s: Figure<f64>,
    pub write_bytes_per_s: Figure<f64>,
    /// Not readable when no disk was read; an empty list that was read means no drive.
    pub drives: Figure<Vec<Drive>>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Drive {
    /// "Disk 0 (C:)": the name with its drive letters.
    pub title: Figure<String>,
    pub model: Figure<String>,
    pub firmware: Figure<String>,
    /// Of the volumes that lie wholly on this drive.
    pub used_bytes: Figure<u64>,
    pub total_bytes: Figure<u64>,
    pub active_pct: Figure<f32>,
    pub read_bytes_per_s: Figure<f64>,
    pub write_bytes_per_s: Figure<f64>,
    pub temperature_c: Figure<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Gpu {
    pub utilization_pct: Figure<f32>,
    /// Not readable when no GPU is listed and none was read (a PC without a GPU gives the same).
    pub adapters: Figure<Vec<Adapter>>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Adapter {
    pub name: Figure<String>,
    /// "live", "held_temperatures" (its temperatures are the last reading), "held" (every figure is)
    /// or "asleep" (no figures).
    pub state: &'static str,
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

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Network {
    pub rx_bytes_per_s: Figure<f64>,
    pub tx_bytes_per_s: Figure<f64>,
    pub link_bits_per_s: Figure<f64>,
    pub utilization_pct: Figure<f32>,
}

/// The verdict of the Summary page (`ui::health`), from this one sample: it has no history, so a
/// CPU or disk load is at most "elevated".
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Health {
    /// "good", "elevated" or "critical"; not readable when no resource of `based_on` could be read
    /// (nothing could be read, or the first readings are not taken yet): never "good" for that.
    pub level: Figure<&'static str>,
    /// The resources the verdict is about: those with a reading, of "memory", "cpu" and "disk". The
    /// verdict says nothing of the others.
    pub based_on: Vec<&'static str>,
    /// "Everything looks good.", "Memory is getting full." Names no app.
    pub headline: String,
    /// "memory", "cpu", "disk", or `null` when no resource is under pressure.
    pub bottleneck: Option<&'static str>,
    /// The app using the most CPU; not readable when none used any or none could be read.
    pub busiest_app: Figure<String>,
    pub busiest_app_cpu_pct: Figure<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Processes {
    /// The largest by memory (private working set) first; a process whose memory could not be read
    /// after every one that could, and the pid as the tie-break. At most [`TOP_PROCESSES`].
    pub top_by_memory: Figure<Vec<Process>>,
}

/// A process: never its command line, window titles or the account it runs as.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Process {
    pub pid: u32,
    pub name: Figure<String>,
    /// The program's file, at `paths` only.
    pub path: Figure<String>,
    pub cpu_pct: Figure<f32>,
    pub memory_bytes: Figure<u64>,
}

/// What a level lets through (rule 80).
struct Gate<'a> {
    privacy: Privacy,
    id: &'a Identity,
}

impl Gate<'_> {
    /// A name: withheld at `numbers`, else replaced; empty text is no reading.
    fn name(&self, s: &str) -> Figure<String> {
        if self.privacy == Privacy::Numbers {
            return Figure::withheld();
        }
        text(s, |s| redact(s, self.id))
    }

    /// A path: only at `paths`, as it is.
    fn path(&self, s: Option<&str>) -> Figure<String> {
        if self.privacy != Privacy::Paths {
            return Figure::withheld();
        }
        text(s.unwrap_or(""), str::to_string)
    }
}

fn text(s: &str, f: impl FnOnce(&str) -> String) -> Figure<String> {
    if s.trim().is_empty() {
        Figure::not_readable()
    } else {
        Figure { reading: Status::Measured, value: Some(f(s)) }
    }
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
        os: os_name,
        arch: std::env::consts::ARCH,
        tmop_version: env!("CARGO_PKG_VERSION"),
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
        drives: list(s.disk.known() || !s.disk.drives.is_empty(), s
            .disk
            .drives
            .iter()
            .map(|d| Drive {
                title: g.name(&d.title),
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
        adapters: list(s.gpu.present(), s
            .gpu
            .adapters
            .iter()
            .map(|a| Adapter {
                name: g.name(&a.name),
                state: read_word(a.read),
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
    let verdict = health::health(s, procs, Lasting::default());
    let based_on: Vec<&'static str> = [("memory", s.memory.used().value().is_some()), ("cpu", s.cpu.total().value().is_some()), ("disk", s.disk.active().value().is_some())].into_iter().filter(|(_, read)| *read).map(|(n, _)| n).collect();
    let health = Health {
        level: if based_on.is_empty() { Figure::not_readable() } else { Figure::known(level_word(verdict.level)) },
        based_on,
        headline: verdict.headline,
        bottleneck: verdict.bottleneck.map(bottleneck_word),
        busiest_app_cpu_pct: if verdict.busiest.is_some() { measured(Some(verdict.busiest_cpu)) } else { Figure::not_readable() },
        busiest_app: match &verdict.busiest {
            Some(n) => g.name(n),
            None => Figure::not_readable(),
        },
    };
    let mut top: Vec<&ProcessRow> = procs.iter().collect();
    top.sort_by_key(|p| (std::cmp::Reverse(p.private_working_set), p.pid));
    let processes = Processes {
        top_by_memory: list(!procs.is_empty(), top
            .into_iter()
            .take(TOP_PROCESSES)
            .map(|p| Process { pid: p.pid, name: g.name(&p.name), path: g.path(p.path.as_deref()), cpu_pct: measured(p.cpu().value()), memory_bytes: measured(p.memory().value()) })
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

    /// A list that was read and is empty means none exist; it is not "not readable".
    #[test]
    fn an_empty_list_that_was_read_is_empty_not_unreadable() {
        let (mut s, _) = sample();
        s.cpu.per_core_pct = vec![];
        s.disk.drives = vec![];
        s.gpu.adapters = vec![];
        s.gpu.utilization_pct = Some(1.0);
        let d = serde_json::to_value(build(&s, &[], Os::Linux, Privacy::Names, &id()).unwrap()).unwrap();
        assert_eq!(d["disks"]["drives"], json!({"reading": "measured", "value": []}));
        assert_eq!(d["gpu"]["adapters"], json!({"reading": "measured", "value": []}));
        // Rule 79: a list without per-core shares and a process list without processes cannot be read.
        assert_eq!(d["cpu"]["per_core_pct"], not_readable());
        assert_eq!(d["processes"]["top_by_memory"], not_readable());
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
        assert_eq!(d.health.based_on, ["memory"]);
        assert_eq!(d.health.level.value, Some("good"));
        assert_eq!(d.health.headline, "Taking the first readings.");
        // Nothing read.
        let d = build(&Snapshot { seq: 1, ..Default::default() }, &[], Os::Linux, Privacy::Names, &id()).unwrap();
        assert_eq!((d.health.level.reading, d.health.level.value), (Status::NotReadable, None));
        assert_eq!(d.health.headline, "Taking the first readings.");
        let d = build(&Snapshot { seq: 5, ..Default::default() }, &[], Os::Linux, Privacy::Names, &id()).unwrap();
        assert_eq!((d.health.level.reading, d.health.level.value), (Status::NotReadable, None));
        assert_eq!(d.health.headline, "Nothing could be read.");
        assert!(d.health.based_on.is_empty());
    }

    #[test]
    fn a_value_is_there_exactly_when_the_reading_says_so() {
        for p in Privacy::ALL {
            let mut all = Vec::new();
            figures(&doc(p), "", &mut all);
            for (path, f) in all {
                let has = !f["value"].is_null();
                assert_eq!(has, matches!(f["reading"].as_str(), Some("measured" | "estimated")), "{path}: {f}");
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
    fn paths_adds_the_path_as_it_is() {
        let d = doc(Privacy::Paths);
        let top = &d["processes"]["top_by_memory"];
        assert_eq!(item(top, 0)["path"], json!({"reading": "measured", "value": r"C:\Users\ann\busy.exe"}));
        // A process without a path is not readable at this level.
        assert_eq!(item(top, 1)["path"], not_readable());
        // The names are still replaced.
        assert_eq!(item(top, 0)["name"]["value"], "busy (<user>).exe");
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
        assert_eq!((d.health.level.value, d.health.bottleneck), (Some("critical"), Some("memory")));
        assert_eq!(d.health.headline, "Memory is almost full.");
        // One sample is no history: a CPU at 99 % has not lasted long enough for "critical".
        s.memory.used_pct = Some(10.0);
        s.cpu.total_pct = Some(99.0);
        let d = build(&s, &rows, Os::Linux, Privacy::Names, &id()).unwrap();
        assert_eq!((d.health.level.value, d.health.bottleneck), (Some("elevated"), Some("cpu")));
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
