//! Crash reports of macOS. Rule 274 (TESTING.md):
//!
//! - macOS writes one file for each crash, in `Library/Logs/DiagnosticReports` of the user for their
//!   programs and of the computer for the others and for the system. From macOS 12 on (`.ips`) the
//!   first line is JSON with the kind of the report (`bug_type`), the program and the time; before,
//!   a crash (`.crash`) is text with "Process:" and "Date/Time:".
//! - `bug_type` 309 is a crash of a program (warning), 210 a kernel panic, which ends the whole
//!   system (critical). The panic's report is written at the next start, and so is its time. Other
//!   kinds (a program that used much CPU, hung, or ended for want of memory) are read and not shown.
//! - Only the beginning of a file is read ([`HEAD`]), and kept of it are the name, the kind and the time.
//! - A report in the user's folder can be written by any of their programs, and the finding says so.
//!   A panic's report lies in the folder of the computer: one in the user's is counted as not judged.
//! - Each folder is read with its `Retired`, where macOS puts reports too.
//! - Not read: a folder that is not there has no reports. One that may not be opened (that of the
//!   computer is open to administrators only) makes the source read in part, both not readable. At
//!   most [`MAX_FILES`] files are read, the newest first, back [`DAYS`] days.

use super::local_time;
use crate::findings::{clean, quoted, times, Observation, Rule, Severity, Source, SourceId, SourceReport, SourceState};
use serde_json::Value;
use std::io::ErrorKind;

pub const SOURCE: SourceId = SourceId { id: "macos-crash-reports", name: "Crash reports (macOS)" };
pub const DAYS: u32 = 7;
pub const MAX_FILES: usize = 1000;
/// The most read of one file, in bytes: its first lines are in there.
pub const HEAD: u64 = 16 * 1024;

pub static CRASH: Rule = Rule { id: "F-mac-crash", testing_rule: 274, severity: Severity::Warning, at_next_start: false, is_state: false, describe: |s, n| format!("macOS wrote a crash report for {} {}", quoted(s), times(n)) };
pub static PANIC: Rule = Rule { id: "F-mac-panic", testing_rule: 274, severity: Severity::Critical, at_next_start: true, is_state: false, describe: |_, n| format!("macOS itself crashed (kernel panic) {}", times(n)) };

/// A folder with reports.
#[derive(Clone, Debug)]
pub struct Folder {
    /// It belongs to the user, whose programs can write there.
    pub own: bool,
    pub files: Result<Files, ErrorKind>,
}

#[derive(Clone, Debug, Default)]
pub struct Files {
    /// Each file's first bytes, or `None` when it could not be read; the newest first.
    pub heads: Vec<Option<Vec<u8>>>,
    /// There were more than [`MAX_FILES`].
    pub more: bool,
}

/// Whether a file of this name is a report.
pub fn is_report(name: &str) -> bool {
    !name.starts_with('.') && [".ips", ".crash", ".panic"].iter().any(|e| name.ends_with(e))
}

/// What the first lines of a report say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Crash { program: String, time: i64 },
    Panic { time: i64 },
    /// Another kind.
    Other,
}

/// Reads the beginning of a report; `None` when it is none.
pub fn decode(head: &[u8]) -> Option<Said> {
    let text = String::from_utf8_lossy(head);
    let first = text.lines().next()?;
    if let Ok(Value::Object(h)) = serde_json::from_str(first) {
        let get = |k: &str| h.get(k).and_then(Value::as_str).unwrap_or("");
        let time = local_time(get("timestamp"))?;
        return match get("bug_type") {
            "309" => {
                let program = [get("app_name"), get("name")].into_iter().map(clean).find(|n| !n.is_empty())?;
                Some(Said::Crash { program, time })
            }
            "210" => Some(Said::Panic { time }),
            "" => None,
            _ => Some(Said::Other),
        };
    }
    let line = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)).map(str::trim);
    let time = local_time(line("Date/Time:")?)?;
    // "Example [1234]"
    let program = clean(line("Process:")?.rsplit_once(" [")?.0);
    (!program.is_empty()).then_some(Said::Crash { program, time })
}

/// The report from the two folders (rule 274). Pure.
pub fn report(folders: &[Folder], now: i64) -> SourceReport {
    let oldest = now.saturating_sub(i64::from(DAYS) * 86_400);
    let denied = |k: &ErrorKind| if *k == ErrorKind::PermissionDenied { "access denied" } else { "the read failed" };
    let unread: Vec<&Folder> = folders.iter().filter(|f| f.files.as_ref().is_err_and(|k| *k != ErrorKind::NotFound)).collect();
    if unread.len() == folders.len() {
        let why = unread.first().and_then(|f| f.files.as_ref().err()).map_or("the read failed", denied);
        return SourceReport::without(SOURCE, SourceState::NotReadable(why.into()), DAYS);
    }
    let mut r = SourceReport::without(SOURCE, SourceState::Readable, DAYS);
    for f in folders {
        let Ok(files) = &f.files else { continue };
        r.capped |= files.more;
        for head in &files.heads {
            r.examined = r.examined.saturating_add(1);
            let (rule, subject, time) = match head.as_deref().and_then(decode) {
                None => {
                    r.skipped += 1;
                    continue;
                }
                Some(Said::Crash { program, time }) => (&CRASH, program, time),
                Some(Said::Other) => continue,
                Some(Said::Panic { time }) if f.own => {
                    r.unjudged += u32::from(time >= oldest);
                    continue;
                }
                Some(Said::Panic { time }) => (&PANIC, String::new(), time),
            };
            if time >= oldest {
                r.observations.push(Observation { rule, subject, time, data: Vec::new(), detail: None, severity: None, forgeable: f.own });
            }
        }
    }
    if let Some(f) = unread.first() {
        r.stopped = Some(if f.own { "not all reports of your own programs could be read" } else { "not all reports of the system and of other accounts could be read; administrators can read them" }.into());
    }
    r
}

pub struct CrashReports;

impl Source for CrashReports {
    fn id(&self) -> SourceId {
        SOURCE
    }

    fn read(&self, now: i64) -> SourceReport {
        #[cfg(target_os = "macos")]
        {
            report(&super::system::folders(now), now)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = now;
            SourceReport::without(SOURCE, SourceState::NotAvailable, DAYS)
        }
    }
}
