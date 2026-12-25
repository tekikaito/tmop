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
//! cpu                name, logical_processors, usage_pct, kernel_pct, per_core_pct[], clock_mhz,
//!                    base_mhz, max_mhz, package_power_w (an estimate)
//! memory             total_bytes, used_bytes, available_bytes, used_pct, swap_total_bytes,
//!                    swap_used_bytes, commit_used_bytes, commit_limit_bytes
//! disks              active_pct, read_bytes_per_s, write_bytes_per_s,
//!                    drives[]: title, model, firmware, used_bytes, total_bytes, active_pct,
//!                    read_bytes_per_s, write_bytes_per_s, temperature_c
//! gpu                utilization_pct,
//!                    adapters[]: name, state, utilization_pct, dedicated_used_bytes,
//!                    dedicated_total_bytes, shared_used_bytes, shared_total_bytes, unified_memory,
//!                    temperature_c, power_w, clock_mhz
//! network            rx_bytes_per_s, tx_bytes_per_s, link_bits_per_s, utilization_pct
//! health             level, headline, bottleneck, busiest_app, busiest_app_cpu_pct
//! processes          top_by_memory[]: pid, name, path, cpu_pct, memory_bytes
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
//! # Rules
//!
//! 79. Every value that may be missing is a [`Figure`]; "not readable" is `null` with
//!     `"reading": "not readable"`, never 0, never an empty string and never left out. A value
//!     that is not finite is not readable. Checked below.
//! 80. Three privacy levels. `numbers`: measurements, sizes and counts only; no process, app,
//!     device or drive name, no path. `names` (the default of `--dump --json`): adds process and
//!     app names, the CPU and GPU model, drive titles, models and firmware, with the user name,
//!     the computer name and serial numbers replaced by fixed placeholders. `paths`: adds the full
//!     paths of the processes as they are. A command line, a window title and the account a
//!     process runs as are in no level. The shape is the same at every level.
//! 81. The replacement ([`redact`], pure; inputs: the text and an [`Identity`]) is one left-to-right
//!     pass, so a placeholder is never replaced again. The profile folder is replaced as a whole
//!     (`<profile>`), case-insensitively on Windows and macOS and with `/` for `\`. The user name
//!     and the computer name (`<user>`, `<computer>`) are replaced where they stand alone: a whole
//!     word (neighbours are no letter, digit, `_` or `-`; a dot inside the name `ann.exe` counts
//!     as part of it, a dot that ends a sentence does not), and a name that is a common word
//!     (`admin`, `user`, `test`, ...) or shorter than 3 characters only where it is a whole path
//!     component, so `Administrator: Command Prompt` and `Alpha` stay as they are. A serial number
//!     of at least 4 characters is replaced wherever it occurs (`<serial>`), case-insensitively.
//!     Nothing is replaced at `paths`, whose paths are as they are.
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
    /// The computer name.
    pub computer: String,
    /// Serial numbers seen in the text TMOP reads (disks, boards). The snapshot reads none today;
    /// the list lets a reader that gets one hand it to [`redact`].
    pub serials: Vec<String>,
    /// Letter case does not matter in paths (Windows, macOS). The computer name and serials are
    /// matched without regard to case always.
    pub ignore_case: bool,
}

impl Identity {
    /// The identity of the running user and PC. Not tested (it reads the environment).
    pub fn current() -> Identity {
        let env = |n: &str| std::env::var(n).ok().filter(|v| !v.trim().is_empty());
        #[cfg(windows)]
        let (user, profile) = (env("USERNAME"), env("USERPROFILE"));
        #[cfg(not(windows))]
        let (user, profile) = (env("USER").or_else(|| env("LOGNAME")), crate::platform::home().map(|h| h.to_string_lossy().into_owned()));
        Identity {
            user: user.unwrap_or_default(),
            profile: profile.unwrap_or_default(),
            computer: crate::platform::hostname().unwrap_or_default(),
            serials: Vec::new(),
            ignore_case: cfg!(any(windows, target_os = "macos")),
        }
    }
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
    let mut push = |text: &str, ignore_case: bool, placeholder: &'static str, edge: Edge| {
        let needle = folded(text, ignore_case);
        if !needle.is_empty() {
            out.push(Rule { needle, placeholder, edge, ignore_case });
        }
    };
    // The profile folder first: it holds the user name, and the longest match must win.
    push(id.profile.trim().trim_end_matches(['\\', '/']), id.ignore_case, PROFILE, Edge::Word);
    for (name, placeholder, ignore_case) in [(id.user.trim(), USER, id.ignore_case), (id.computer.trim(), COMPUTER, true)] {
        let common = name.chars().count() < 3 || COMMON_WORDS.iter().any(|w| w.eq_ignore_ascii_case(name));
        push(name, ignore_case, placeholder, if common { Edge::Component } else { Edge::Word });
    }
    for s in &id.serials {
        if s.trim().chars().count() >= MIN_SERIAL {
            push(s.trim(), true, SERIAL, Edge::Any);
        }
    }
    out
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
    pub per_core_pct: Vec<Figure<f32>>,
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
    pub drives: Vec<Drive>,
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
    pub adapters: Vec<Adapter>,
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
    /// "good", "elevated" or "critical".
    pub level: &'static str,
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
    pub top_by_memory: Vec<Process>,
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
pub fn build(s: &Snapshot, procs: &[ProcessRow], os: Os, privacy: Privacy, id: &Identity) -> Document {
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
        per_core_pct: s.cpu.per_core_pct.iter().map(|c| measured(*c)).collect(),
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
        drives: s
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
            .collect(),
    };
    let gpu = Gpu {
        utilization_pct: measured(s.gpu.utilization().value()),
        adapters: s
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
            .collect(),
    };
    let network = Network {
        rx_bytes_per_s: measured(s.network.rx().value()),
        tx_bytes_per_s: measured(s.network.tx().value()),
        link_bits_per_s: measured(s.network.link().value()),
        utilization_pct: measured(s.network.utilization_pct),
    };
    let verdict = health::health(s, procs, Lasting::default());
    let health = Health {
        level: level_word(verdict.level),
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
        top_by_memory: top
            .into_iter()
            .take(TOP_PROCESSES)
            .map(|p| Process { pid: p.pid, name: g.name(&p.name), path: g.path(p.path.as_deref()), cpu_pct: measured(p.cpu().value()), memory_bytes: measured(p.memory().value()) })
            .collect(),
    };
    Document { version: VERSION, privacy, system, cpu, memory, disks, gpu, network, health, processes }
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
    let mut level = Privacy::default();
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
        level = Privacy::from_word(&word).ok_or_else(|| unknown_level_text(&word))?;
    }
    Ok(asked.then_some(level))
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
        Identity { user: "ann".into(), profile: r"C:\Users\ann".into(), computer: "ANN-PC".into(), serials: vec!["WX1234567".into()], ignore_case: true }
    }

    fn linux_id() -> Identity {
        Identity { user: "ann".into(), profile: "/home/ann".into(), computer: "annbox".into(), serials: vec![], ignore_case: false }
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
        let odd = Identity { user: "profile".into(), profile: r"C:\Users\profile".into(), computer: "boxname".into(), serials: vec![], ignore_case: true };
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
        let uni = Identity { user: "Ünal".into(), profile: String::new(), computer: "İSTANBUL".into(), serials: vec![], ignore_case: true };
        assert_eq!(redact("ünal \u{130}", &uni), "<user> \u{130}");
        assert_eq!(redact("", &uni), "");
    }

    proptest::proptest! {
        #[test]
        fn redact_never_panics_and_never_grows_a_name(text in ".{0,60}", user in ".{0,8}", computer in ".{0,8}") {
            let i = Identity { user, profile: String::new(), computer, serials: vec!["abcd".into()], ignore_case: true };
            let _ = redact(&text, &i);
            let j = Identity { ignore_case: false, ..i };
            let _ = redact(&text, &j);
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
            Json::Object(m) if m.len() == 2 && m.contains_key("reading") && m.contains_key("value") => out.push((path.to_string(), v.clone())),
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
            title: "Disk 0 (C:)".into(),
            model: "Made-up SSD WX1234567".into(),
            firmware: "FW1".into(),
            space: Some((100, 400)),
            active_pct: Some(3.25),
            ..Default::default()
        }];
        s.network.rx_bps = Some(500.0);
        s.gpu.adapters = vec![GpuAdapter { id: "g0".into(), name: "Fancy GPU".into(), utilization_pct: Some(7.0), dedicated_used: Some(1 << 20), ..Default::default() }];
        s.uptime = Some(std::time::Duration::from_secs(3600));
        s.process_count = Some(3);
        let row = |pid: u32, name: &str, cpu: f32, kb: u64, path: &str| ProcessRow {
            pid,
            name: name.into(),
            cpu_pct: Some(cpu),
            private_working_set: Some(kb * 1024),
            path: Some(path.into()),
            user: Some("ann".into()),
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
        serde_json::to_value(build(&s, &rows, Os::Windows, privacy, &id())).unwrap()
    }

    /// The golden test of the shape: a change of a field name, a removed or added field changes
    /// this list (rule 82). Change `VERSION` with a breaking change.
    #[test]
    fn the_field_names_are_stable() {
        let mut got = BTreeSet::new();
        paths(&doc(Privacy::Names), "", &mut got);
        let want = "\
cpu.base_mhz.reading
cpu.base_mhz.value
cpu.clock_mhz.reading
cpu.clock_mhz.value
cpu.kernel_pct.reading
cpu.kernel_pct.value
cpu.logical_processors.reading
cpu.logical_processors.value
cpu.max_mhz.reading
cpu.max_mhz.value
cpu.name.reading
cpu.name.value
cpu.package_power_w.reading
cpu.package_power_w.value
cpu.per_core_pct[]
cpu.per_core_pct[].reading
cpu.per_core_pct[].value
cpu.usage_pct.reading
cpu.usage_pct.value
disks.active_pct.reading
disks.active_pct.value
disks.drives[]
disks.drives[].active_pct.reading
disks.drives[].active_pct.value
disks.drives[].firmware.reading
disks.drives[].firmware.value
disks.drives[].model.reading
disks.drives[].model.value
disks.drives[].read_bytes_per_s.reading
disks.drives[].read_bytes_per_s.value
disks.drives[].temperature_c.reading
disks.drives[].temperature_c.value
disks.drives[].title.reading
disks.drives[].title.value
disks.drives[].total_bytes.reading
disks.drives[].total_bytes.value
disks.drives[].used_bytes.reading
disks.drives[].used_bytes.value
disks.drives[].write_bytes_per_s.reading
disks.drives[].write_bytes_per_s.value
disks.read_bytes_per_s.reading
disks.read_bytes_per_s.value
disks.write_bytes_per_s.reading
disks.write_bytes_per_s.value
gpu.adapters[]
gpu.adapters[].clock_mhz.reading
gpu.adapters[].clock_mhz.value
gpu.adapters[].dedicated_total_bytes.reading
gpu.adapters[].dedicated_total_bytes.value
gpu.adapters[].dedicated_used_bytes.reading
gpu.adapters[].dedicated_used_bytes.value
gpu.adapters[].name.reading
gpu.adapters[].name.value
gpu.adapters[].power_w.reading
gpu.adapters[].power_w.value
gpu.adapters[].shared_total_bytes.reading
gpu.adapters[].shared_total_bytes.value
gpu.adapters[].shared_used_bytes.reading
gpu.adapters[].shared_used_bytes.value
gpu.adapters[].state
gpu.adapters[].temperature_c.reading
gpu.adapters[].temperature_c.value
gpu.adapters[].unified_memory
gpu.adapters[].utilization_pct.reading
gpu.adapters[].utilization_pct.value
gpu.utilization_pct.reading
gpu.utilization_pct.value
health.bottleneck
health.busiest_app.reading
health.busiest_app.value
health.busiest_app_cpu_pct.reading
health.busiest_app_cpu_pct.value
health.headline
health.level
memory.available_bytes.reading
memory.available_bytes.value
memory.commit_limit_bytes.reading
memory.commit_limit_bytes.value
memory.commit_used_bytes.reading
memory.commit_used_bytes.value
memory.swap_total_bytes.reading
memory.swap_total_bytes.value
memory.swap_used_bytes.reading
memory.swap_used_bytes.value
memory.total_bytes.reading
memory.total_bytes.value
memory.used_bytes.reading
memory.used_bytes.value
memory.used_pct.reading
memory.used_pct.value
network.link_bits_per_s.reading
network.link_bits_per_s.value
network.rx_bytes_per_s.reading
network.rx_bytes_per_s.value
network.tx_bytes_per_s.reading
network.tx_bytes_per_s.value
network.utilization_pct.reading
network.utilization_pct.value
privacy
processes.top_by_memory[]
processes.top_by_memory[].cpu_pct.reading
processes.top_by_memory[].cpu_pct.value
processes.top_by_memory[].memory_bytes.reading
processes.top_by_memory[].memory_bytes.value
processes.top_by_memory[].name.reading
processes.top_by_memory[].name.value
processes.top_by_memory[].path.reading
processes.top_by_memory[].path.value
processes.top_by_memory[].pid
system.arch
system.handle_count.reading
system.handle_count.value
system.os
system.process_count.reading
system.process_count.value
system.thread_count.reading
system.thread_count.value
system.tmop_version
system.uptime_seconds.reading
system.uptime_seconds.value
version";
        let got: Vec<String> = got.into_iter().collect();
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
        assert_eq!(d["cpu"]["per_core_pct"], json!([{"reading": "measured", "value": 30.0}, {"reading": "not readable", "value": null}]));
        assert_eq!(d["cpu"]["package_power_w"], json!({"reading": "estimated", "value": 20.0}));
        assert_eq!(d["memory"]["used_bytes"], json!({"reading": "measured", "value": 4u64 << 30}));
        assert_eq!(d["memory"]["total_bytes"]["value"], 16u64 << 30);
        assert_eq!(d["disks"]["read_bytes_per_s"], json!({"reading": "measured", "value": 0.0}));
        assert_eq!(d["disks"]["drives"][0]["used_bytes"]["value"], 100);
        assert_eq!(d["health"]["level"], "good");
        assert_eq!(d["gpu"]["adapters"][0]["state"], "live");
        // Largest memory first; the unreadable one last.
        let pids: Vec<u64> = d["processes"]["top_by_memory"].as_array().unwrap().iter().map(|p| p["pid"].as_u64().unwrap()).collect();
        assert_eq!(pids, [1200, 4, 7]);
        assert_eq!(d["processes"]["top_by_memory"][2]["memory_bytes"], json!({"reading": "not readable", "value": null}));
        assert_eq!(d["processes"]["top_by_memory"][2]["cpu_pct"], json!({"reading": "not readable", "value": null}));
    }

    #[test]
    fn a_sample_without_readings_is_not_readable_never_zero() {
        let s = Snapshot::default();
        let d = serde_json::to_value(build(&s, &[], Os::Linux, Privacy::Paths, &id())).unwrap();
        let mut all = Vec::new();
        figures(&d, "", &mut all);
        assert!(all.len() > 20);
        for (path, f) in &all {
            assert_eq!(f["reading"], "not readable", "{path}: {f}");
            assert_eq!(f["value"], Json::Null, "{path}: {f}");
        }
        assert_eq!(d["health"]["busiest_app"]["reading"], "not readable");
        assert_eq!(d["processes"]["top_by_memory"], json!([]));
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
        assert_eq!(d["processes"]["top_by_memory"][0]["name"]["reading"], "withheld");
        // The numbers are all there.
        assert_eq!(d["processes"]["top_by_memory"][0]["memory_bytes"]["value"], 250_000u64 * 1024);
        assert_eq!(d["processes"]["top_by_memory"][0]["pid"], 1200);
    }

    #[test]
    fn names_has_names_with_the_identity_replaced_and_no_path() {
        let d = doc(Privacy::Names);
        assert_eq!(d["cpu"]["name"]["value"], "Fancy CPU 9000 (<computer>)");
        assert_eq!(d["disks"]["drives"][0]["model"]["value"], "Made-up SSD <serial>");
        assert_eq!(d["disks"]["drives"][0]["title"]["value"], "Disk 0 (C:)");
        assert_eq!(d["gpu"]["adapters"][0]["name"]["value"], "Fancy GPU");
        assert_eq!(d["processes"]["top_by_memory"][0]["name"]["value"], "busy (<user>).exe");
        assert_eq!(d["health"]["busiest_app"]["value"], "busy (<user>).exe");
        assert_eq!(d["processes"]["top_by_memory"][0]["path"], json!({"reading": "withheld", "value": null}));
        let text = serde_json::to_string(&d).unwrap();
        for leak in ["ann", "ANN", "WX1234567", "Users"] {
            assert!(!text.contains(leak), "{leak} in {text}");
        }
    }

    #[test]
    fn paths_adds_the_path_as_it_is() {
        let d = doc(Privacy::Paths);
        assert_eq!(d["processes"]["top_by_memory"][0]["path"], json!({"reading": "measured", "value": r"C:\Users\ann\busy.exe"}));
        // A process without a path is not readable at this level.
        assert_eq!(d["processes"]["top_by_memory"][1]["path"], json!({"reading": "not readable", "value": null}));
        // The names are still replaced.
        assert_eq!(d["processes"]["top_by_memory"][0]["name"]["value"], "busy (<user>).exe");
    }

    #[test]
    fn no_level_has_a_command_line_a_title_or_an_account() {
        for p in Privacy::ALL {
            let text = serde_json::to_string(&doc(p)).unwrap().to_lowercase();
            for key in ["\"user\"", "command", "cmdline", "window_title"] {
                assert!(!text.contains(key), "{key} at {p:?}");
            }
        }
        // The account of a process is not in the document at any level, in no key or value.
        let mut procs = sample().1;
        procs[0].user = Some("zed-the-account".into());
        let (s, _) = sample();
        let text = serde_json::to_string(&build(&s, &procs, Os::Windows, Privacy::Paths, &id())).unwrap();
        assert!(!text.contains("zed-the-account"));
    }

    #[test]
    fn at_most_ten_processes_are_listed() {
        let (s, _) = sample();
        let rows: Vec<ProcessRow> = (1..=30).map(|i| ProcessRow { pid: i, name: format!("p{i}"), private_working_set: Some(u64::from(i)), ..Default::default() }).collect();
        let d = build(&s, &rows, Os::Linux, Privacy::Names, &id());
        assert_eq!(d.processes.top_by_memory.len(), TOP_PROCESSES);
        assert_eq!(d.processes.top_by_memory[0].pid, 30);
    }

    #[test]
    fn the_health_verdict_is_the_summary_pages() {
        let (mut s, rows) = sample();
        s.memory.used_pct = Some(95.0);
        let d = build(&s, &rows, Os::Linux, Privacy::Names, &id());
        assert_eq!((d.health.level, d.health.bottleneck), ("critical", Some("memory")));
        assert_eq!(d.health.headline, "Memory is almost full.");
        // One sample is no history: a CPU at 99 % has not lasted long enough for "critical".
        s.memory.used_pct = Some(10.0);
        s.cpu.total_pct = Some(99.0);
        let d = build(&s, &rows, Os::Linux, Privacy::Names, &id());
        assert_eq!((d.health.level, d.health.bottleneck), ("elevated", Some("cpu")));
    }

    #[test]
    fn the_document_is_json_that_parses_back() {
        let (s, rows) = sample();
        let mut out = Vec::new();
        write_json(&mut out, &build(&s, &rows, Os::MacOs, Privacy::Names, &id())).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.ends_with("}\n"));
        let back: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(back["system"]["os"], "macOS");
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
        assert_eq!(parse_args(&args(&["--dump", "--json", "--json-level=numbers"])), Ok(Some(Privacy::Numbers)));
        assert_eq!(parse_args(&args(&["--json-level=paths", "--dump"])), Ok(Some(Privacy::Paths)));
        assert_eq!(parse_args(&args(&["--dump", "--json", "--json-level", "Paths"])), Ok(Some(Privacy::Paths)));
        assert_eq!(parse_args(&args(&["--dump", "--json-level", "names", "--opaque"])), Ok(Some(Privacy::Names)));
    }

    #[test]
    fn an_unknown_or_missing_level_is_an_error_naming_the_choices() {
        for bad in [args(&["--dump", "--json", "--json-level=all"]), args(&["--json-level", "everything"]), args(&["--json-level="]), args(&["--dump", "--json-level"]), args(&["--json-level", "--dump"])] {
            let e = parse_args(&bad).expect_err("an error");
            assert!(e.starts_with("tmop: ") && e.contains("numbers, names or paths") && e.ends_with('\n'), "{e}");
        }
        assert!(parse_args(&args(&["--json-level=all"])).unwrap_err().contains("'all'"));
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
