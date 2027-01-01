//! Disk errors in the system log of macOS. Rule 275 (TESTING.md):
//!
//! - Read with `log show`, only the kernel's messages that begin with "disk" and have one of
//!   [`KINDS`], of the last day ([`DAYS`]): the log of a week takes minutes to search.
//! - The kernel writes "disk2s1: I/O error." for each read or write that failed
//!   (`dkreadwritecompletion` in Apple's IOStorageFamily, the words from `IOService::stringFromReturn`
//!   in xnu). A disk image has such a name too, and a disk pulled out while in use gives the same line.
//! - Only administrators may read the log: otherwise it is not readable. An account without the right may
//!   get an empty answer instead of an error, so an empty one counts only when the log shows this account
//!   any other entry. No answer within [`LIMIT`] is
//!   read in part; the log comes oldest first, so the newest entries are then missing.

use super::local_time;
use crate::findings::journal::IO_ERROR;
use crate::findings::program::Printed;
use crate::findings::{Observation, Source, SourceId, SourceReport, SourceState};
use serde_json::Value;
use std::time::Duration;

pub const SOURCE: SourceId = SourceId { id: "macos-log", name: "System log (macOS)" };
pub const DAYS: u32 = 1;
pub const MAX_ENTRIES: usize = 5000;
pub const LIMIT: Duration = Duration::from_secs(60);

/// What the kernel says of a failed read or write.
pub const KINDS: [&str; 4] = ["I/O error", "media error", "I/O timeout", "device error"];

/// The arguments of `log`.
pub fn arguments() -> Vec<String> {
    let kinds: Vec<String> = KINDS.iter().map(|k| format!("eventMessage CONTAINS \": {k}.\"")).collect();
    let predicate = format!("processID == 0 AND eventMessage BEGINSWITH \"disk\" AND ({})", kinds.join(" OR "));
    ["show", "--style", "ndjson", "--last", &format!("{DAYS}d"), "--predicate", &predicate].map(String::from).to_vec()
}

/// Whether a line is an entry: the last one is `{"count":1,"finished":1}`.
pub fn is_entry(line: &str) -> bool {
    line.starts_with('{') && !line.contains("\"finished\":")
}

/// The disk of an entry and its time; `Ok(None)` for another message of the kernel, an error when it is no entry.
pub(super) fn decode(line: &str) -> Result<Option<(String, i64)>, ()> {
    let v: Value = serde_json::from_str(line).map_err(|_| ())?;
    let text = |k: &str| v.get(k).and_then(Value::as_str);
    let time = text("timestamp").and_then(local_time).ok_or(())?;
    let message = text("eventMessage").ok_or(())?.trim();
    let disk = message.strip_suffix('.').and_then(|m| m.split_once(": ")).filter(|(_, k)| KINDS.contains(k)).map(|(d, _)| d);
    let plain = |d: &&str| d.strip_prefix("disk").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()) && n.len() <= 16 && n.bytes().all(|b| b.is_ascii_digit() || b == b's'));
    let kernel = v.get("processID").and_then(Value::as_u64) == Some(0);
    Ok(disk.filter(plain).filter(|_| kernel).map(|d| (d.to_string(), time)))
}

/// The report from a run of `log` (rule 275); `shows_entries` is asked when it gave nothing. Pure.
pub fn report(run: std::io::Result<Printed>, shows_entries: impl FnOnce() -> bool, now: i64) -> SourceReport {
    let not_readable = |why: String| SourceReport::without(SOURCE, SourceState::NotReadable(why), DAYS);
    let p = match run {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return SourceReport::without(SOURCE, SourceState::NotAvailable, DAYS),
        Err(e) => return not_readable(format!("could not start log: {e}")),
    };
    let failed = !p.timed_out && !p.more && p.code != Some(0);
    let late = format!("log did not answer in {} s", LIMIT.as_secs());
    let code = || p.code.map_or("the read failed".to_string(), |c| format!("log ended with error {c}"));
    if p.lines.is_empty() && (failed || p.timed_out) {
        let denied = ["dmin", "not permitted", "ermission"].iter().any(|s| p.messages.contains(s));
        return not_readable(if p.timed_out { late } else if denied { "access denied (this account may not read this log)".into() } else { code() });
    }
    if p.lines.is_empty() && !p.more && !shows_entries() {
        return not_readable("log showed this account no entry at all; administrators can read it".into());
    }
    let mut r = SourceReport::without(SOURCE, SourceState::Readable, DAYS);
    let oldest = now.saturating_sub(i64::from(DAYS) * 86_400);
    for line in &p.lines {
        r.examined = r.examined.saturating_add(1);
        match decode(line) {
            Err(()) => r.skipped += 1,
            Ok(Some((disk, time))) if time >= oldest => r.observations.push(Observation { rule: &IO_ERROR, subject: disk, time, data: Vec::new(), detail: None, severity: None, forgeable: false }),
            Ok(_) => r.unjudged += 1,
        }
    }
    r.stopped = if p.more {
        Some("there were more entries than TMOP reads, and the newest are missing".into())
    } else if p.timed_out {
        Some(late)
    } else {
        failed.then(code)
    };
    r
}

pub struct SystemLog;

impl Source for SystemLog {
    fn id(&self) -> SourceId {
        SOURCE
    }

    fn read(&self, now: i64) -> SourceReport {
        #[cfg(target_os = "macos")]
        {
            report(super::system::log(), super::system::log_shows_entries, now)
        }
        #[cfg(not(target_os = "macos"))]
        {
            report(Err(std::io::ErrorKind::NotFound.into()), || false, now)
        }
    }
}
