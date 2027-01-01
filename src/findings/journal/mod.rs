//! The journal of systemd as a source of findings on Linux (#343): what the kernel, systemd and
//! `systemd-coredump` recorded, read as a normal user.
//!
//! Split in two (#244): [`system`] (Linux only) runs `journalctl` once, for entries of priority
//! "warning" and worse, newest first, as JSON with only the fields of [`FIELDS`]. [`answer`] decides
//! what its exit code and messages mean, [`decode`] reads one entry, [`judge`] turns it into an
//! observation and [`report`] makes the source's report. All of these are pure and tested with
//! made-up entries.
//!
//! Rule 270 (TESTING.md), what an entry says. Who wrote it is decided by the fields journald sets
//! itself (their names start with `_`), never by the text or a field the writer chooses:
//!
//! - From the kernel (`_TRANSPORT=kernel`, `SYSLOG_IDENTIFIER=kernel`, which journald sets for the
//!   kernel's own messages only), by the beginning of its message:
//!   - "I/O error, dev sda, ..." and the same for "critical medium", "timeout" and "protection"
//!     (`blk_print_req_error`, block/blk-mq.c): an error of that disk. Not for floppy (`fd0`) and
//!     optical drives (`sr0`), where it mostly means that there is no readable disc. "critical
//!     target", "operation not supported" and the others speak of a request the device does not take.
//!   - "EXT4-fs error (device sda1)" (fs/ext4/super.c), "BTRFS: error" and "BTRFS critical"
//!     (fs/btrfs/messages.c), "BTRFS error" when it is about damage ([`BTRFS_DAMAGE`]), and of
//!     "XFS (sda1): " the lines that start with an internal error, a corruption, or an I/O error of its
//!     metadata or log, or say that it shut down (fs/xfs): an error of the file system.
//!   - "[Hardware Error]: CPU 0: Machine Check: 0 Bank 5: ..." (arch/x86/kernel/cpu/mce/core.c):
//!     a hardware error, a corrected one when bit 61 of the bank's status (the last figure) is not
//!     set. On AMD, where the decoder prints words instead (drivers/edac/mce_amd.c): "Corrected
//!     error" is corrected, "Uncorrected", "System Fatal error" and "Deferred error" are not.
//!     "EDAC MC0: 1 CE ..." and "1 UE ..." (drivers/edac/edac_mc.c): memory errors, corrected and not.
//!   - "Out of memory: Killed process 1234 (name) ..." (mm/oom_kill.c): the kernel ended a program
//!     because the computer ran out of memory. A container at a limit of its own ("Memory cgroup
//!     out of memory") is not judged.
//! - From `systemd-journald` through the kernel's buffer (`_TRANSPORT=kernel`, only root writes there):
//!   "File .../system.journal corrupted or uncleanly shut down": the log was damaged or not closed, as
//!   after a power cut. TMOP does not say that there was one.
//!   Before systemd 250 that message does not reach the journal.
//! - From the system's own systemd (`_PID=1`): `MESSAGE_ID` [`UNIT_FAILED`], a unit that failed. A mount is
//!   named by its folder.
//! - `MESSAGE_ID` [`COREDUMP`] from `systemd-coredump`: a program crashed. It writes with the rights of
//!   the user whose program it was, and so can any program of that user. Only an entry from a
//!   `systemd-coredump@` unit of the system is not marked as one any program could have written.
//! - A matching entry without the name it needs is skipped and counted. Every other entry is
//!   counted as not judged.
//! - The kernel leaves out repeated messages when there are many, so a count is the number of entries.
//!   One error can have two: on AMD a memory error is told by the decoder and by EDAC.
//!   A disk's name ("sda") can belong to another disk after a restart.
//! - Kept of an entry are its time, its priority, and for the kernel its message, cut to [`MAX_VALUE`]
//!   characters. A crash keeps the program's file name and the signal: its folder is dropped here, and its
//!   command line is not even asked for.
//!
//! Rule 271, what was not read:
//!
//! - No `journalctl` is "not available on this system". No journal files, all of them closed to this
//!   account, a failure, or no answer within [`LIMIT`] is "not readable" with the reason.
//! - An account outside the group `systemd-journal` (or one the system gives the same right) sees only
//!   its own entries. `journalctl` says so on its standard error, and the source is read in part with
//!   that reason; how far back it covers the time is then unknown, and so it is where the system keeps
//!   the journal in memory only (no [`PERSISTENT`]), and where a journal file was ignored.
//! - The read is capped as for the Windows Event Log: [`DAYS`] days back, [`MAX_ENTRIES`] entries.
//! - Known limits: `journalctl` ends at the first entry before the range, so one with a wrong clock can
//!   hide older ones. What journald deleted for want of room is not noticed.
//! - An entry that is no JSON object, or has no time, is skipped and counted, never a panic.

#[cfg(target_os = "linux")]
mod system;

use super::program::Printed;
use super::{clean, quoted, shorten, times, Observation, Rule, Severity, Source, SourceId, SourceReport, SourceState};
use serde_json::{Map, Value};
use std::time::Duration;

/// How many days back the read goes.
pub const DAYS: u32 = 7;
/// The most entries read.
pub const MAX_ENTRIES: usize = 5000;
/// The most characters kept of a message.
pub const MAX_VALUE: usize = 1024;
/// How long the read may take.
pub const LIMIT: Duration = Duration::from_secs(60);
/// Where journald keeps the journal over a restart.
pub const PERSISTENT: &str = "/var/log/journal";

pub const SOURCE: SourceId = SourceId { id: "systemd-journal", name: "System journal (systemd)" };

/// `SD_MESSAGE_UNIT_FAILURE_RESULT` (systemd, sd-messages.h).
pub const UNIT_FAILED: &str = "d9b373ed55a64feb8242e02dbe79a49c";
/// `SD_MESSAGE_COREDUMP`.
pub const COREDUMP: &str = "fc2e22bc6ee647b6b90729ab34a250b1";

/// The fields asked for, beside the time, which `journalctl` always gives.
pub const FIELDS: [&str; 13] = ["PRIORITY", "MESSAGE", "MESSAGE_ID", "SYSLOG_IDENTIFIER", "_TRANSPORT", "_PID", "_SYSTEMD_UNIT", "UNIT", "UNIT_RESULT", "COREDUMP_EXE", "COREDUMP_COMM", "COREDUMP_SIGNAL", "COREDUMP_SIGNAL_NAME"];

/// The arguments of `journalctl` for a read at `now`.
pub fn arguments(now: i64) -> Vec<String> {
    let since = now.saturating_sub(i64::from(DAYS) * 86_400).max(0);
    let mut args: Vec<String> = ["--no-pager", "--output=json", "--reverse", "--priority=warning"].map(String::from).to_vec();
    args.push(format!("--since=@{since}"));
    args.push(format!("--output-fields={}", FIELDS.join(",")));
    // One more than is read, so that the read knows whether there were more.
    args.push(format!("--lines={}", MAX_ENTRIES + 1));
    args
}

/// One entry, as far as TMOP keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// Seconds since 1970 UTC.
    pub time: i64,
    fields: Vec<(&'static str, String)>,
}

impl Entry {
    /// The value of a field of [`FIELDS`], or an empty text.
    fn get(&self, name: &str) -> &str {
        self.fields.iter().find(|(n, _)| *n == name).map_or("", |(_, v)| v)
    }
}

/// A field's text: a string, bytes that are no UTF-8 as an array of numbers, or an array of several
/// values, of which the first is taken. `None` for a value `journalctl` left out (too large).
fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) if a.iter().all(Value::is_u64) => {
            let bytes: Option<Vec<u8>> = a.iter().map(|n| n.as_u64().and_then(|n| u8::try_from(n).ok())).collect();
            bytes.map(|b| String::from_utf8_lossy(&b).into_owned())
        }
        // Only one level down: the values of a field are not lists of lists of lists.
        Value::Array(a) => a.first().filter(|f| f.is_string() || f.as_array().is_some_and(|b| b.iter().all(Value::is_u64))).and_then(text),
        _ => None,
    }
}

/// Reads one line of `journalctl --output=json`; `None` when it is no entry with a time.
pub fn decode(line: &str) -> Option<Entry> {
    let all: Map<String, Value> = serde_json::from_str(line).ok()?;
    let micros: u64 = all.get("__REALTIME_TIMESTAMP")?.as_str()?.parse().ok()?;
    let time = i64::try_from(micros / 1_000_000).ok()?;
    let fields = FIELDS.iter().filter_map(|f| Some((*f, text(all.get(*f)?)?))).collect();
    Some(Entry { time, fields })
}

// ---------------------------------------------------------------------------------------------
// The rules
// ---------------------------------------------------------------------------------------------

macro_rules! rule {
    ($name:ident, $id:literal, $sev:expr, $describe:expr) => {
        pub static $name: Rule = Rule { id: $id, testing_rule: 270, severity: $sev, at_next_start: false, is_state: false, describe: $describe };
    };
}

rule!(IO_ERROR, "F-kernel-io-error", Severity::Error, |s, n| format!("The kernel logged an error while reading or writing the disk {} {}", quoted(s), times(n)));
rule!(FILE_SYSTEM, "F-kernel-file-system-error", Severity::Error, |s, n| format!("The file system on {} reported an error {}", quoted(s), times(n)));
rule!(HARDWARE_ERROR, "F-kernel-hardware-error", Severity::Error, |_, n| format!("The kernel logged a hardware error {}", times(n)));
rule!(HARDWARE_CORRECTED, "F-kernel-hardware-corrected", Severity::Warning, |_, n| format!("The kernel logged a corrected hardware error {}", times(n)));
rule!(OUT_OF_MEMORY, "F-kernel-out-of-memory", Severity::Warning, |s, n| format!("The computer ran out of memory and the kernel ended {} {}", quoted(s), times(n)));
rule!(JOURNAL_UNCLEAN, "F-journal-unclean", Severity::Warning, |_, n| format!("The system journal was found damaged or not closed {}, as after a power cut or a crash", times(n)));
rule!(UNIT, "F-unit-failed", Severity::Warning, |s, n| format!("The system unit {} failed {}", quoted(s), times(n)));
rule!(CRASH, "F-program-crash", Severity::Warning, |s, n| format!("The journal records a crash of {} {}", quoted(s), times(n)));

/// Every rule of the source.
pub static RULES: [&Rule; 8] = [&IO_ERROR, &FILE_SYSTEM, &HARDWARE_ERROR, &HARDWARE_CORRECTED, &OUT_OF_MEMORY, &JOURNAL_UNCLEAN, &UNIT, &CRASH];

/// What an entry is to TMOP.
#[derive(Debug)]
pub enum Judged {
    Found(Box<Observation>),
    /// No rule is about it.
    Other,
    /// A rule is about it, but the name it needs is missing.
    Unusable,
}

/// The device at the start of `s`, up to one of `ends`; `None` when it cannot be a device's name.
fn device<'a>(s: &'a str, ends: &[char]) -> Option<&'a str> {
    let name = &s[..s.find(ends)?];
    let plain = !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_!.:/".contains(c));
    plain.then_some(name)
}

/// `fd0` or `sr0`: a drive that is often asked without a disc.
fn takes_discs(device: &str) -> bool {
    ["fd", "sr"].iter().any(|p| device.strip_prefix(p).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
}

/// The disk of a failed request; `Some(None)` when its name is missing.
fn io_error(message: &str) -> Option<Option<&str>> {
    const KINDS: [&str; 4] = ["I/O", "critical medium", "timeout", "protection"];
    // Older kernels put the function's name in front.
    let m = ["blk_update_request: ", "print_req_error: "].iter().find_map(|p| message.strip_prefix(p)).unwrap_or(message);
    let rest = KINDS.iter().find_map(|k| m.strip_prefix(k)?.strip_prefix(" error, dev "))?;
    let name = device(rest, &[',']);
    (!name.is_some_and(takes_discs)).then_some(name)
}

/// What of Btrfs' errors is about damaged data or a failed read or write. It calls a wrong mount option
/// or a refused request an error too, which is no fault of the file system.
const BTRFS_DAMAGE: [&str; 15] = [
    "bad tree block", "parent transid verify failed", "level verify failed", "tree first key mismatch", "tree block corruption", "bad fsid on logical", " errs: wr ", "unable to fixup", "unrepaired", "superblock checksum mismatch", "superblock contains fatal errors",
    "superblock corruption", "super block corruption", "errors while writing supers", "error writing primary super block",
];

/// The device of a file system that reported an error; `Some(None)` when its name is missing.
fn file_system(message: &str) -> Option<Option<&str>> {
    if let Some(rest) = message.strip_prefix("XFS (") {
        let (_, said) = rest.split_once("): ")?;
        let bad = ["Internal error", "Corruption", "Metadata corruption", "Metadata CRC error", "metadata I/O error", "log I/O error"];
        // "Log I/O Error (0x2) detected at ... Shutting down filesystem.", but not when a user asked for it.
        let shut = (said.contains("hutting down filesystem") || said.contains("shut down due to log error")) && !said.starts_with("User initiated");
        return (shut || bad.iter().any(|b| said.starts_with(b))).then(|| device(rest, &[')']));
    }
    // Btrfs can add its state: "(device sda1 state E)".
    const ENDS: [char; 2] = [')', ' '];
    if let Some(rest) = message.strip_prefix("BTRFS error (device ") {
        return BTRFS_DAMAGE.iter().any(|b| rest.contains(b)).then(|| device(rest, &ENDS));
    }
    let starts = ["EXT4-fs error (device ", "BTRFS: error (device ", "BTRFS critical (device "];
    starts.iter().find_map(|s| message.strip_prefix(s)).map(|rest| device(rest, &ENDS))
}

/// Whether a hardware error was corrected; `None` for any other message.
fn hardware(message: &str) -> Option<bool> {
    if let Some((_, said)) = message.split_once("[Hardware Error]: ") {
        if said.starts_with("Corrected error") {
            return Some(true);
        }
        if ["Uncorrected, ", "Uncorrected error", "System Fatal error", "Deferred error"].iter().any(|s| said.starts_with(s)) {
            return Some(false);
        }
        // "CPU 0: Machine Check: 0 Bank 5: be00000000800400"
        let (cpu, rest) = said.split_once(": Machine Check")?;
        if !cpu.starts_with("CPU ") || !rest.contains(" Bank ") {
            return None;
        }
        let status = rest.rsplit(' ').next().and_then(|s| u64::from_str_radix(s, 16).ok());
        return Some(status.is_some_and(|s| s & (1 << 61) == 0));
    }
    // "EDAC MC0: 1 CE memory read error on ..."
    let (controller, said) = message.strip_prefix("EDAC MC")?.split_once(": ")?;
    let (count, said) = said.split_once(' ')?;
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match (number(controller) && number(count), said.split(' ').next()) {
        (true, Some("CE")) => Some(true),
        (true, Some("UE")) => Some(false),
        _ => None,
    }
}

/// The program the kernel ended; `Some("")` when its name is missing.
fn out_of_memory(message: &str) -> Option<&str> {
    let rest = message.strip_prefix("Out of memory: Killed process ")?;
    let name = || {
        let from = rest.find(" (")? + 2;
        let after = &rest[from..];
        // The name is the program's own choice and can hold a bracket.
        Some(&after[..after.find(") total-vm:").or_else(|| after.find("), UID"))?])
    };
    Some(name().unwrap_or(""))
}

/// The file name of a program's path, which the kernel marks when the file is gone.
fn file_name(path: &str) -> &str {
    let path = path.strip_suffix(" (deleted)").unwrap_or(path);
    path.rsplit('/').next().unwrap_or(path)
}

/// The name of a unit. That of a mount is its folder, written by systemd with "-" for "/" and `\x2d`
/// for a byte: it is said as the folder, which is a path for the privacy levels too.
fn unit_name(unit: &str) -> String {
    let Some(mut rest) = [".mount", ".automount", ".swap"].iter().find_map(|s| unit.strip_suffix(s)) else {
        return unit.into();
    };
    if rest == "-" || rest.is_empty() {
        return if rest.is_empty() { unit.into() } else { "/".into() };
    }
    let mut path = vec![b'/'];
    while let Some(c) = rest.chars().next() {
        let byte = rest.strip_prefix("\\x").and_then(|r| r.get(..2)).and_then(|h| u8::from_str_radix(h, 16).ok());
        match byte {
            Some(b) => path.push(b),
            None if c == '-' => path.push(b'/'),
            None => path.extend(c.to_string().bytes()),
        }
        rest = &rest[if byte.is_some() { 4 } else { c.len_utf8() }..];
    }
    String::from_utf8_lossy(&path).into_owned()
}

/// What an entry means (rule 270).
pub fn judge(e: &Entry) -> Judged {
    let message = e.get("MESSAGE");
    let (from_kernel, by) = (e.get("_TRANSPORT") == "kernel", e.get("SYSLOG_IDENTIFIER"));
    let mut data = vec![("Priority".to_string(), e.get("PRIORITY").to_string())];
    let mut forgeable = false;
    let unit;
    let (rule, subject): (&'static Rule, Option<&str>) = if from_kernel && by == "kernel" {
        data.push(("Message".into(), shorten(message.trim(), MAX_VALUE)));
        if let Some(disk) = io_error(message) {
            (&IO_ERROR, disk)
        } else if let Some(device) = file_system(message) {
            (&FILE_SYSTEM, device)
        } else if let Some(corrected) = hardware(message) {
            return found(if corrected { &HARDWARE_CORRECTED } else { &HARDWARE_ERROR }, String::new(), e.time, data, false);
        } else if let Some(name) = out_of_memory(message) {
            (&OUT_OF_MEMORY, Some(name))
        } else {
            return Judged::Other;
        }
    } else if from_kernel && by == "systemd-journald" && message.starts_with("File ") && message.contains("/system.journal corrupted or uncleanly shut down") {
        return found(&JOURNAL_UNCLEAN, String::new(), e.time, data, false);
    } else if e.get("MESSAGE_ID") == UNIT_FAILED && e.get("_PID") == "1" {
        data.push(("UnitResult".into(), shorten(e.get("UNIT_RESULT"), MAX_VALUE)));
        unit = unit_name(e.get("UNIT"));
        (&UNIT, Some(unit.as_str()))
    } else if e.get("MESSAGE_ID") == COREDUMP {
        let signal = [e.get("COREDUMP_SIGNAL_NAME"), e.get("COREDUMP_SIGNAL")].into_iter().find(|s| !s.is_empty()).unwrap_or("");
        data.push(("Signal".into(), shorten(signal, MAX_VALUE)));
        forgeable = !e.get("_SYSTEMD_UNIT").starts_with("systemd-coredump@");
        let program = Some(file_name(e.get("COREDUMP_EXE"))).filter(|n| !n.is_empty());
        (&CRASH, program.or(Some(e.get("COREDUMP_COMM"))))
    } else {
        return Judged::Other;
    };
    match subject.map(clean).filter(|s| !s.is_empty()) {
        Some(s) => found(rule, s, e.time, data, forgeable),
        None => Judged::Unusable,
    }
}

fn found(rule: &'static Rule, subject: String, time: i64, mut data: Vec<(String, String)>, forgeable: bool) -> Judged {
    data.retain(|(_, v)| !v.is_empty());
    Judged::Found(Box::new(Observation { rule, subject: shorten(&subject, MAX_VALUE), time, data, detail: None, severity: None, forgeable }))
}

// ---------------------------------------------------------------------------------------------
// The read
// ---------------------------------------------------------------------------------------------

/// What the read gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Raw {
    /// The entries, newest first, each as a line of JSON.
    pub lines: Vec<String>,
    /// The read stopped at [`MAX_ENTRIES`] with more entries left.
    pub capped: bool,
    /// Why it is not all of it, in plain words.
    pub gaps: Vec<String>,
    /// It is unknown how far back the entries that were read cover the time.
    pub unknown_reach: bool,
    /// The only gap is that the system does not keep more.
    pub by_design: bool,
}

/// Why nothing was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// There is no `journalctl`.
    Missing,
    NotReadable(String),
}

const OWN_ONLY: &str = "only the entries of this account could be read; members of the group systemd-journal can read all";
const IN_MEMORY: &str = "this system keeps its journal only until the next restart";
const IGNORED: &str = "some journal files could not be read";

/// Whether a line is an entry. "-- Boot ... --" and "-- No entries --" are printed also as JSON.
pub fn is_entry(line: &str) -> bool {
    !line.is_empty() && !line.starts_with("-- ")
}

/// What a run of `journalctl` means (rule 271). Pure; `persistent`: there is a [`PERSISTENT`].
pub fn answer(run: std::io::Result<Printed>, persistent: bool) -> Result<Raw, Failure> {
    let not_readable = |why: String| Err(Failure::NotReadable(why));
    let p = match run {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Failure::Missing),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return not_readable("access denied".into()),
        Err(e) => return not_readable(format!("could not start journalctl: {e}")),
    };
    let said = |s: &str| p.messages.contains(s);
    if said("due to insufficient permissions") {
        return not_readable("access denied (this account may not read this log)".into());
    }
    if said("No journal files were found") {
        return not_readable("this system keeps no journal".into());
    }
    let mut raw = Raw { capped: p.more || p.lines.len() > MAX_ENTRIES, ..Raw::default() };
    raw.lines = p.lines;
    raw.lines.truncate(MAX_ENTRIES);
    raw.lines.retain(|l| is_entry(l));
    let failed = (!p.more && !p.timed_out && p.code != Some(0)).then(|| p.code.map_or("the read failed".to_string(), |c| format!("journalctl ended with error {c}")));
    if raw.lines.is_empty() {
        if p.timed_out {
            return not_readable(format!("journalctl did not answer in {} s", LIMIT.as_secs()));
        }
        if let Some(why) = failed {
            return not_readable(why);
        }
    }
    if said("not seeing messages from") {
        raw.gaps.push(OWN_ONLY.into());
    }
    if said("ignoring file") {
        raw.gaps.push(IGNORED.into());
    }
    if !persistent {
        raw.by_design = raw.gaps.is_empty() && !p.timed_out && failed.is_none();
        raw.gaps.push(IN_MEMORY.into());
    }
    raw.unknown_reach = !raw.gaps.is_empty();
    if p.timed_out {
        raw.gaps.push(format!("stopped after {} seconds, when {} had been read", LIMIT.as_secs(), super::counted(raw.lines.len() as u64, "record", "records")));
    }
    raw.gaps.extend(failed);
    Ok(raw)
}

/// The source's report (rules 270 and 271). Pure.
pub fn report(raw: Result<Raw, Failure>, now: i64) -> SourceReport {
    let raw = match raw {
        Ok(r) => r,
        Err(Failure::Missing) => return SourceReport::without(SOURCE, SourceState::NotAvailable, DAYS),
        Err(Failure::NotReadable(why)) => return SourceReport::without(SOURCE, SourceState::NotReadable(why), DAYS),
    };
    let mut r = SourceReport::without(SOURCE, SourceState::Readable, DAYS);
    let oldest = now - i64::from(DAYS) * 86_400;
    let mut back_to = None;
    for line in &raw.lines {
        r.examined = r.examined.saturating_add(1);
        let Some(e) = decode(line) else {
            r.skipped = r.skipped.saturating_add(1);
            continue;
        };
        back_to = Some(e.time);
        // `journalctl` filtered by time already.
        if e.time < oldest {
            continue;
        }
        match judge(&e) {
            Judged::Found(o) => r.observations.push(*o),
            Judged::Other => r.unjudged = r.unjudged.saturating_add(1),
            Judged::Unusable => r.skipped = r.skipped.saturating_add(1),
        }
    }
    r.capped = raw.capped;
    r.by_design = raw.by_design && !raw.capped && r.skipped == 0;
    r.stopped = (!raw.gaps.is_empty()).then(|| raw.gaps.join(" \u{b7} "));
    r.back_to = back_to.filter(|_| (raw.capped || r.stopped.is_some()) && !raw.unknown_reach);
    r
}

/// The journal as a [`Source`].
pub struct Journal;

impl Source for Journal {
    fn id(&self) -> SourceId {
        SOURCE
    }

    fn read(&self, now: i64) -> SourceReport {
        #[cfg(target_os = "linux")]
        {
            report(system::read(now), now)
        }
        #[cfg(not(target_os = "linux"))]
        {
            report(Err(Failure::Missing), now)
        }
    }
}

#[cfg(test)]
mod tests;
