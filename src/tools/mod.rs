//! TMOP's read-only tools for an assistant (#341): the snapshot, the findings, the history, the
//! busiest processes, the clean-up candidates, the drives and devices and the lists of its pages, as a [`ToolRegistry`] that `TMOP --mcp` serves.
//!
//! The registry ([`Tools`]) takes its data through the small trait [`Data`], so the tests use
//! made-up data; [`live::Live`] is the one that reads this PC. What a tool does with the data is
//! pure. The rules (continuing the numbered list in TESTING.md, which has the table of what each
//! privacy level shows):
//!
//! - **Rule 109, one privacy level.** The level is fixed when [`Tools`] is made. No tool has an
//!   argument for it and nothing a client sends changes it; every result names it (`privacy`), and
//!   so do the server's instructions ([`crate::mcp::start`]).
//! - **Rule 110, everything goes through the gate.** The result types are made with the snapshot's
//!   `output!`, so a field that is a plain `String` does not compile: text of the PC becomes a
//!   [`crate::snapshot::Text`] only through [`crate::snapshot::Gate`] at the level in force, and
//!   reaches the client as a `pc_text` object. A finding goes through rule 59
//!   ([`crate::findings::privacy`]) first. At `numbers` there is no name of any kind; at `names`
//!   paths are left out as well.
//! - **Rule 111, a time range is checked** ([`time`]): not a time, reversed, in the future, before 1970
//!   or longer than 91 days is a tool error with a fixed message. Times in a result are UTC and say so in
//!   their name and with a `Z`.
//! - **Rule 112, bounded, and never cut silently.** A list has a row limit (the tool's own, which an
//!   argument can change up to a fixed most) and takes at most [`LIST_BYTES`]; `total`, `shown`,
//!   `cut` and, when it was cut, a `note` say so. A whole result over [`MAX_RESULT_BYTES`] is a tool
//!   error, never a shortened document. Of the history at most 64 MB of files are read, the newest,
//!   and a combined row has at most [`history::STEP_DISKS`] disks; what is left out is counted.
//! - **Rule 113, not read is not empty.** A finding source that was not read says so with the reason
//!   and the list of findings is "not readable" when no source was read; rows that could not be read
//!   are "not readable" with the reason; a history that is switched off, not there yet or without
//!   rows for the range says which. A finding about how something is now is never filtered by the
//!   range: it is in a list of its own, and the conclusion counts it. What is dated after the end of
//!   the range, or after this PC's clock, is said. A source that ended early covers a range only as
//!   far back as its last record.
//! - **Rules 116 and 117, the clean-up candidates** ([`cleanup`]), from the file of rule 115
//!   ([`crate::pro::candidates::saved`]); whether an item is still there, from [`presence`].
//! - **Rule 118, drives and devices** ([`hardware`]).
//! - **Rules 290 to 292, the lists of the pages** ([`lists`]).

pub mod cleanup;
pub mod findings;
pub mod hardware;
pub mod history;
pub mod lists;
pub mod live;
pub mod presence;
pub mod time;

#[cfg(test)]
mod props;
#[cfg(test)]
pub(crate) mod tests;

use crate::findings::SourceReport;
use crate::mcp::{Cancel, ToolAnnotations, ToolInfo, ToolRegistry};
use crate::metrics::Snapshot;
use crate::pro::candidates::saved::LastScan;
use crate::pro::apps::App;
use crate::pro::candidates::Level;
use crate::pro::connections::Conn;
use crate::pro::drivers::{Kind, Service};
use crate::pro::inventory::StartupApp;
use crate::pro::power::PowerInfo;
use crate::process::ProcessRow;
use crate::snapshot::{output, Document, Gate, Identity, Privacy, Safe, Text};
use serde_json::{json, Map, Value};
use std::path::Path;

pub use crate::mcp::ToolError;

/// The most one list of a result takes, in bytes of JSON.
pub const LIST_BYTES: usize = 200_000;
/// The most a whole result takes, in bytes of JSON. (The protocol sends it twice: as structured
/// content and as text.)
pub const MAX_RESULT_BYTES: usize = 400_000;

pub const TOO_LARGE: &str = "The result is larger than this server sends (400,000 bytes): ask for a shorter time range or a smaller limit";
const CANCELLED: &str = "Cancelled";
const NO_IDENTITY: &str = "The user name or the computer name is not known, so names cannot be replaced: start TMOP with --privacy=numbers";

/// Where the tools' data comes from. Every read is told the time and gives values; no decision is
/// made here.
pub trait Data: Send + Sync {
    /// Seconds since 1970 UTC.
    fn now(&self) -> i64;
    /// One sample and its processes; `None` when `cancel` was raised.
    fn sample(&self, cancel: &Cancel) -> Option<(Snapshot, Vec<ProcessRow>)>;
    /// What every source of findings gives at `now`; `None` when `cancel` was raised.
    fn findings(&self, now: i64, cancel: &Cancel) -> Option<Vec<SourceReport>>;
    /// The history's rows starting in `from..to`, and what is known about the history.
    /// `None` when `cancel` was raised.
    fn history(&self, from: i64, to: i64, cancel: &Cancel) -> Option<history::Read>;
    /// What the app wrote about the candidates of its last scan. No disk is scanned.
    fn last_scan(&self) -> LastScan;
    /// The one that looks whether a path in the folder `root` is still there.
    fn disk(&self, root: &Path, cancel: &Cancel) -> Box<dyn presence::Disk>;
    /// What the readers of drives and devices give; `None` when `cancel` was raised.
    fn hardware(&self, cancel: &Cancel) -> Option<hardware::Read>;
    // The lists of the pages, each `None` when `cancel` was raised and an error when it could not be read.
    fn services(&self, kind: Kind, cancel: &Cancel) -> Option<Result<Vec<Service>, String>>;
    fn startup(&self, cancel: &Cancel) -> Option<Result<Vec<StartupApp>, String>>;
    fn installed(&self, cancel: &Cancel) -> Option<Result<Vec<App>, String>>;
    fn connections(&self, cancel: &Cancel) -> Option<Connected>;
    fn power(&self, cancel: &Cancel) -> Option<Result<PowerInfo, String>>;
}

/// The connections, and the processes for their names.
pub type Connected = (Result<Vec<Conn>, String>, Vec<ProcessRow>);

/// The gate at `privacy`; `None` when names would be let through and what to replace in them is not known (rule 80).
pub fn gate(privacy: Privacy, id: &Identity) -> Option<Gate<'_>> {
    (privacy == Privacy::Numbers || id.check().is_ok()).then_some(Gate { privacy, id })
}

/// The registry: the data, and the privacy level with what it replaces, both fixed (rule 109).
pub struct Tools<D> {
    data: D,
    privacy: Privacy,
    id: Identity,
}

/// The tools' names, in the order they are listed.
pub const NAMES: [&str; 13] = [
    "get_snapshot",
    "list_findings",
    "get_history",
    "get_busiest_processes",
    "get_cleanup_candidates",
    "get_drives_and_devices",
    "list_processes",
    "list_services",
    "list_drivers",
    "list_startup_apps",
    "list_installed_apps",
    "list_connections",
    "get_power_settings",
];

impl<D: Data> Tools<D> {
    /// The tools at `privacy`; `id` says what is replaced in names (not used at `numbers`).
    pub fn new(data: D, privacy: Privacy, id: Identity) -> Self {
        Self { data, privacy, id }
    }

    pub fn privacy(&self) -> Privacy {
        self.privacy
    }

    /// The gate at the level in force. Names are let through only when what to replace in them is
    /// known (rule 80).
    fn gate(&self) -> Result<Gate<'_>, ToolError> {
        gate(self.privacy, &self.id).ok_or_else(|| ToolError::new(NO_IDENTITY))
    }

    fn snapshot(&self, cancel: &Cancel) -> Result<Map<String, Value>, ToolError> {
        let gate = self.gate()?;
        let (s, procs) = self.data.sample(cancel).ok_or_else(|| ToolError::new(CANCELLED))?;
        let snapshot = crate::snapshot::build(&s, &procs, crate::platform::OS, gate.privacy, gate.id).map_err(|_| ToolError::new(NO_IDENTITY))?;
        finish(&SnapshotResult { privacy: self.privacy, read_at_utc: Text::utc(self.data.now()), snapshot })
    }

    fn findings(&self, args: &Map<String, Value>, cancel: &Cancel) -> Result<Map<String, Value>, ToolError> {
        let gate = self.gate()?;
        let now = self.data.now();
        let ask = findings::Ask::from_args(args, now)?;
        let reports = self.data.findings(now, cancel).ok_or_else(|| ToolError::new(CANCELLED))?;
        finish(&findings::build(reports, &ask, now, &gate))
    }

    fn history(&self, args: &Map<String, Value>, cancel: &Cancel) -> Result<Map<String, Value>, ToolError> {
        let gate = self.gate()?;
        let now = self.data.now();
        let ask = history::Ask::from_args(args, now)?;
        let read = self.data.history(ask.range.from, ask.range.to, cancel).ok_or_else(|| ToolError::new(CANCELLED))?;
        finish(&history::build(read, &ask, now, &gate))
    }

    fn busiest(&self, args: &Map<String, Value>, cancel: &Cancel) -> Result<Map<String, Value>, ToolError> {
        let gate = self.gate()?;
        let now = self.data.now();
        let ask = history::Around::from_args(args, now)?;
        let read = self.data.history(ask.range.from, ask.range.to, cancel).ok_or_else(|| ToolError::new(CANCELLED))?;
        finish(&history::busiest(read, &ask, now, &gate))
    }

    fn cleanup(&self, args: &Map<String, Value>, cancel: &Cancel) -> Result<Map<String, Value>, ToolError> {
        let gate = self.gate()?;
        let ask = cleanup::Ask::from_args(args)?;
        let made = cleanup::build(&self.data.last_scan(), &ask, self.data.now(), &gate, |root| self.data.disk(root, cancel), cancel);
        finish(&made.ok_or_else(|| ToolError::new(CANCELLED))?)
    }

    fn hardware(&self, cancel: &Cancel) -> Result<Map<String, Value>, ToolError> {
        let gate = self.gate()?;
        let now = self.data.now();
        let read = self.data.hardware(cancel).ok_or_else(|| ToolError::new(CANCELLED))?;
        finish(&hardware::build(read, now, &gate))
    }

    /// One of the lists of the pages ([`lists`]). The arguments are checked before anything is read.
    fn list(&self, name: &str, args: &Map<String, Value>, cancel: &Cancel) -> Result<Map<String, Value>, ToolError> {
        fn read<T>(from: Option<T>) -> Result<T, ToolError> {
            from.ok_or_else(|| ToolError::new(CANCELLED))
        }
        let gate = self.gate()?;
        let ask = lists::Ask::from_args(args, &gate)?;
        let (d, now) = (&self.data, self.data.now());
        match name {
            "list_processes" => finish(&lists::processes(&read(d.sample(cancel))?.1, &ask, now, &gate)),
            "list_services" => finish(&lists::services(read(d.services(Kind::Services, cancel))?, &ask, now, &gate)),
            "list_drivers" => finish(&lists::drivers(read(d.services(Kind::Drivers, cancel))?, &ask, now, &gate)),
            "list_startup_apps" => finish(&lists::startup(read(d.startup(cancel))?, &ask, now, &gate)),
            "list_installed_apps" => finish(&lists::installed(read(d.installed(cancel))?, &ask, now, &gate)),
            "list_connections" => {
                let (all, processes) = read(d.connections(cancel))?;
                finish(&lists::connections(all, &processes, &ask, now, &gate))
            }
            "get_power_settings" => finish(&lists::power(read(d.power(cancel))?, now, &gate)),
            _ => Err(ToolError::new("There is no such tool")),
        }
    }
}

impl<D: Data> ToolRegistry for Tools<D> {
    fn tools(&self) -> Vec<ToolInfo> {
        infos()
    }

    fn call(&self, name: &str, arguments: &Map<String, Value>, cancel: &Cancel) -> Result<Map<String, Value>, ToolError> {
        match name {
            "get_snapshot" => self.snapshot(cancel),
            "list_findings" => self.findings(arguments, cancel),
            "get_history" => self.history(arguments, cancel),
            "get_busiest_processes" => self.busiest(arguments, cancel),
            "get_cleanup_candidates" => self.cleanup(arguments, cancel),
            "get_drives_and_devices" => self.hardware(cancel),
            _ => self.list(name, arguments, cancel),
        }
    }
}

output! {
    /// The result of `get_snapshot`.
    pub struct SnapshotResult {
        pub privacy: Privacy,
        /// When the sample was taken.
        pub read_at_utc: Text,
        /// The document `TMOP --dump --json` prints ([`crate::snapshot`]).
        pub snapshot: Document,
    }
}

/// The JSON object of a result, or the error when it is too large (rule 112).
fn finish(out: &impl Safe) -> Result<Map<String, Value>, ToolError> {
    match out.marked() {
        v if size(&v) > MAX_RESULT_BYTES => Err(ToolError::new(TOO_LARGE)),
        Value::Object(o) => Ok(o),
        _ => Err(ToolError::new(TOO_LARGE)),
    }
}

fn size(v: &Value) -> usize {
    serde_json::to_vec(v).map_or(usize::MAX, |b| b.len())
}

/// The first `rows` of `items`, fewer when they would take more than `bytes` (rule 112).
fn fit<T: Safe>(mut items: Vec<T>, rows: usize, bytes: usize) -> Vec<T> {
    items.truncate(rows);
    let mut left = bytes;
    let mut keep = 0;
    for i in &items {
        // And the comma between two items.
        let n = size(&i.marked()).saturating_add(1);
        if n > left {
            break;
        }
        left -= n;
        keep += 1;
    }
    items.truncate(keep);
    items
}

/// What a cut list says (rule 112): `cut` with what is shown and the total, or `none` with the total
/// when not even the first item fits; `None` when nothing is missing.
fn cut_note(shown: u64, total: u64, cut: &'static str, none: &'static str) -> Option<Text> {
    match shown {
        _ if shown >= total => None,
        0 => Some(Text::counts(none, &[total])),
        _ => Some(Text::counts(cut, &[shown, total])),
    }
}

fn count(n: usize) -> u64 {
    n as u64
}

/// The argument `name` as a row limit, `default` without it, never above `most`.
fn limit(args: &Map<String, Value>, default: usize, most: usize) -> usize {
    args.get("limit").and_then(Value::as_u64).map_or(default, |n| usize::try_from(n).unwrap_or(most)).clamp(1, most)
}

/// The tools as the client sees them.
pub fn infos() -> Vec<ToolInfo> {
    let at = |what: &str| json!({"type": "string", "description": format!("{what}, as a date and time with its zone, such as 2026-01-31T18:00:00Z or 2026-01-31T20:00:00+02:00.")});
    let minutes = |what: &str, min: i64| json!({"type": "integer", "minimum": min, "maximum": time::MAX_RANGE_MINUTES, "description": what});
    let rows = |what: &str, default: usize, most: usize| json!({"type": "integer", "minimum": 1, "maximum": most, "description": format!("The most {what} to return (default {default}).")});
    let search = |what: &str| json!({"type": "string", "description": format!("Only {what} whose name contains this, as the names are shown here; capital letters do not matter. Not available at the privacy level numbers.")});
    let which = |what: &str, words: &[&str]| json!({"type": "string", "enum": words, "description": format!("Which {what} to list (default all).")});
    let last = "The last so many minutes up to now, in place of from and to.";
    let tool = |name: &str, title: &str, description: String, properties: Value| ToolInfo {
        name: name.into(),
        title: Some(title.into()),
        description,
        input_schema: json!({"type": "object", "properties": properties, "additionalProperties": false}),
        output_schema: None,
        annotations: ToolAnnotations::read_only(),
    };
    vec![
        tool(
            NAMES[0],
            "Snapshot of this computer now",
            "Reads this computer once, which takes about a second: CPU, memory, disks, graphics, network, a health verdict and the 10 largest processes by memory. \
             Does not read the past (see get_history and list_findings), command lines, window titles, account names of processes or file contents. \
             Each value says whether it was measured: \"not readable\" means there is no reading, not 0, and \"withheld\" means the privacy level leaves it out."
                .into(),
            json!({}),
        ),
        tool(
            NAMES[1],
            "Recorded problems",
            "Lists problems this computer recorded, each with its evidence, a count and its first and last time: on Windows disk errors, crashes, unexpected restarts and failed services from the Event Log of the last 7 days, \
             and devices with a problem and NVMe drive health; on Linux disk, file system, memory and hardware errors, crashes and failed units from the systemd journal of the last 7 days, and the health of NVMe and SATA drives as UDisks2 reads it; on macOS crash reports of the last 7 days, disk errors in the system log of the last day, the SMART status of the drives and whether macOS says that the Mac is hot. The result has two lists and both matter: as_it_is_now, with devices, drives and heat: how they are at the time of the read, not in the time range asked for; and findings, with what was recorded in that range. Tell the person about both. Not read: the CPU's clock over time (only an open TMOP window watches it), SATA drive health on Windows, and devices on Linux and macOS. \
             Always look at sources and conclusion: a source that was not read, or only in part, says so with the reason, and an empty list is never proof that there are no problems. It can take a minute or more."
                .into(),
            json!({
                "from": at("Start of the time range"),
                "to": at("End of the time range"),
                "last_minutes": minutes(last, 1),
                "min_severity": {"type": "string", "enum": ["info", "warning", "error", "critical"], "description": "Leave out findings below this severity; the result says how many."},
                "limit": rows("findings", findings::DEFAULT_LIMIT, findings::MAX_LIMIT),
            }),
        ),
        tool(
            NAMES[2],
            "Readings of the past",
            format!(
                "Reads the history TMOP keeps on this computer, one row per minute while TMOP ran: CPU load, memory, temperatures, each disk, and the busiest process by CPU and by memory (names only, never command lines). \
                 Without a time range: the last {} minutes. For a longer range use step_minutes to combine minutes into one row. \
                 It does not measure anything now. A minute without a row was not recorded or was deleted since, and null in a row means that there was no reading, not 0.",
                history::DEFAULT_MINUTES
            ),
            json!({
                "from": at("Start of the time range"),
                "to": at("End of the time range"),
                "last_minutes": minutes(last, 1),
                "step_minutes": {"type": "integer", "minimum": 1, "maximum": 1440, "description": "Combine this many minutes into one row (default 1): averages are averaged, peaks are the highest."},
                "limit": rows("rows", history::DEFAULT_ROWS, history::MAX_ROWS),
            }),
        ),
        tool(
            NAMES[3],
            "Busiest processes around a time",
            "Says which processes were the busiest around a point in time, from the history TMOP keeps: for each minute it has only the one process with the highest CPU share and the one with the most memory (names only, never command lines, paths or process ids). \
             Other processes that were busy at the time are not recorded, so they are not here. For the processes now use get_snapshot."
                .into(),
            json!({
                "time": at("The point in time (default now)"),
                "minutes_ago": minutes("The point in time as minutes before now, in place of time.", 0),
                "window_minutes": {"type": "integer", "minimum": 1, "maximum": history::MAX_WINDOW, "description": format!("How many minutes before and after that point to look at (default {}).", history::DEFAULT_WINDOW)},
                "limit": rows("processes per list", history::DEFAULT_PROCESSES, history::MAX_PROCESSES),
            }),
        ),
        tool(
            NAMES[4],
            "Clean-up candidates of the last scan",
            "Lists what TMOP suggested in its Disk Space page (Candidates) for the last scan it worked them out for: possible leftovers of removed apps, old installers and archives, large files not changed for a year and duplicates, with totals per category and safety level. \
             It does not scan a disk and opens none of the files: it only looks whether the listed ones are still there, leaves out and counts what is gone, and marks what it could not check. Sizes are those of the scan, reasons and totals those of when TMOP last worked the candidates out for it. The result says when that finished, or that there is no list, or that the person has not switched on that TMOP keeps one. These are candidates, not files to delete. Only the person can delete them, in TMOP itself; no tool can. \
             Never call an item safer than its safety says, and say how old the scan is."
                .into(),
            json!({
                "safety": {"type": "array", "minItems": 1, "maxItems": 3, "items": {"type": "string", "enum": Level::ALL.map(Level::id)}, "description": "List only candidates of these safety levels (default all). The totals per category are always of all."},
                "limit": rows("candidates, the largest first,", cleanup::DEFAULT_LIMIT, cleanup::MAX_LIMIT),
            }),
        ),
        tool(
            NAMES[5],
            "Drives and devices now",
            "Reads how this computer's drives and devices are now (Windows only): every drive with what it reports about its own health (NVMe drives; the health of SATA and USB drives is not read, and each such drive says so), and the devices with a problem code in Device Manager. \
             \"not readable\" comes with the reason and never means that a drive or device is fine. Serial numbers are never given. For what was recorded in the past, such as disk errors, use list_findings. It can take up to 20 seconds."
                .into(),
            json!({}),
        ),
        tool(
            NAMES[6],
            "Processes now",
            "Lists the processes as they are now, measured over about a second and sorted by what you choose: CPU, memory, reads and writes, graphics, threads or handles; also how many of a program's processes are suspended or (on Windows only) not responding. \
             Processes of one name are one row with their sums unless each is true. A program that is not in the list may be below the cut: see total and note. \
             Does not give command lines, window titles or accounts, and nothing of the past (see get_busiest_processes)."
                .into(),
            json!({
                "sort_by": {"type": "string", "enum": lists::SORTS, "description": "What to sort by, the highest first (default cpu)."},
                "each": {"type": "boolean", "description": "true: each process in a row of its own, with its id (default false)."},
                "name_contains": search("programs"),
                "limit": rows("rows", lists::DEFAULT_ROWS, lists::MAX_ROWS),
            }),
        ),
        tool(
            NAMES[7],
            "Services",
            "Lists the services of this computer with their state and how they are started. A service that starts automatically and is not running is often fine: many stop by themselves when they have nothing to do. \
             Does not give the program behind a service or its command line, and does not say why one stopped: for services that failed use list_findings."
                .into(),
            json!({"which": which("services", &lists::WHICH[..3]), "name_contains": search("services"), "limit": rows("services", lists::DEFAULT_ROWS, lists::MAX_ROWS)}),
        ),
        tool(
            NAMES[8],
            "Drivers",
            "Lists the drivers (on Linux the kernel modules, on macOS the kernel extensions) with their state, how they are started, who made them and their version. \
             One whose maker could not be read is not among not_from_the_system_maker. It does not know whether a newer version exists, and an old version is not a problem by itself. For devices that do not work use get_drives_and_devices."
                .into(),
            json!({"which": which("drivers", &lists::WHICH), "name_contains": search("drivers, or makers,"), "limit": rows("drivers", lists::DEFAULT_ROWS, lists::MAX_ROWS)}),
        ),
        tool(
            NAMES[9],
            "Startup apps",
            "Lists the programs that start when the person signs in (on macOS also those that start with the system): name, maker, whether the entry is switched on and where it is registered. \
             Does not give the command an entry runs, and does not measure how much an entry slows the start down. Services and scheduled tasks are not in this list (see list_services)."
                .into(),
            json!({"name_contains": search("entries, or makers,"), "limit": rows("entries", lists::DEFAULT_ROWS, lists::MAX_ROWS)}),
        ),
        tool(
            NAMES[10],
            "Installed apps",
            "Lists the installed apps, the newest first: name, version, maker, the day they were installed and their size, as their installers registered them. Many apps do not register a day or a size, and on macOS there is no size; those without a day come last. \
             Useful for what changed before a problem began. Does not say whether an app is used, and does not give folders."
                .into(),
            json!({"name_contains": search("apps, or makers,"), "limit": rows("apps", lists::DEFAULT_ROWS, lists::MAX_ROWS)}),
        ),
        tool(
            NAMES[11],
            "Network connections now",
            "Lists which process has how many network connections now, by state and port, and whether the other end is on this computer, in the local network or in the internet. \
             Never gives an address or the name of the other computer, and does not measure how much data goes over a connection. For the speed of the network use get_snapshot."
                .into(),
            json!({"name_contains": search("processes"), "limit": rows("rows", lists::DEFAULT_ROWS, lists::MAX_ROWS)}),
        ),
        tool(
            NAMES[12],
            "Power settings",
            "Reads the active power plan and its settings that matter for speed and sleep, such as the lowest and highest processor state, whether the computer is on mains or battery, and the battery with its charge and health. \
             A highest processor state below 100 % makes the processor slower on purpose. It does not change anything, and does not say how fast the processor runs now (see get_snapshot)."
                .into(),
            json!({}),
        ),
    ]
}
