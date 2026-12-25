//! The Windows Event Log as a source of findings (#336): the channels System and Application, read
//! as a normal user.
//!
//! The reader is split in two (#244). The system call ([`win`], Windows only) runs one query per
//! channel (`EvtQuery` with an XPath filter on level and time, newest first, `EvtNext`,
//! `EvtRender` as XML) and returns the XML text of each event, or the Windows error code. All the
//! rest is pure and tested with made-up XML: [`decode`] turns one event's XML into an [`Event`],
//! [`observe`] turns an event into an observation by the fixed [`TABLE`], and [`report`] turns the
//! call's result into the source's report.
//!
//! Rule 58 (TESTING.md), the Event Log source:
//!
//! - Only an event whose provider (its `Name` or its `EventSourceName`, case and spaces ignored)
//!   and id are a row of [`TABLE`] becomes an observation; every row cites the Microsoft page that
//!   documents it. Any other event is looked at and left out.
//! - The read is capped: [`DAYS`] days back and at most [`MAX_EVENTS`] events per channel, newest
//!   first. A read that stopped at the cap says so (`capped`), so older events are not passed off
//!   as none.
//! - A channel that cannot be opened (access denied, not there, any other error) is
//!   [`SourceState::NotReadable`] with the reason in plain words, never an empty "no problems"; a
//!   read that fails part way is not readable as a whole. Linux and macOS have no Event Log: there
//!   the source is [`SourceState::NotAvailable`].
//! - An event whose XML is not what Windows writes (cut short, not well formed, too large, too
//!   deep, no provider, id or time, a time that is no date) is skipped and counted; it never
//!   panics and never becomes a finding (rule 53). A value longer than [`MAX_VALUE`] characters is
//!   cut, at most [`MAX_DATA`] values are kept, and the computer name and user id in the event are
//!   never kept.

pub mod xml;
#[cfg(windows)]
mod win;

use super::{times, Observation, Rule, Severity, Source, SourceId, SourceReport, SourceState};
use xml::Token;

/// How many days back the read goes.
pub const DAYS: u32 = 7;
/// The most events read per channel.
pub const MAX_EVENTS: u32 = 5000;
/// The most characters kept of one data value.
pub const MAX_VALUE: usize = 1024;
/// The most data values kept of one event.
pub const MAX_DATA: usize = 64;
/// The numbered rule in TESTING.md.
const RULE: u32 = 58;

/// The channels read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    System,
    Application,
}

impl Channel {
    pub const ALL: [Channel; 2] = [Channel::System, Channel::Application];

    /// The channel path `EvtQuery` takes.
    pub fn path(self) -> &'static str {
        match self {
            Channel::System => "System",
            Channel::Application => "Application",
        }
    }

    pub fn source(self) -> SourceId {
        match self {
            Channel::System => SourceId { id: "windows-event-log/system", name: "Windows Event Log (System)" },
            Channel::Application => SourceId { id: "windows-event-log/application", name: "Windows Event Log (Application)" },
        }
    }
}

/// The XPath filter: errors, warnings and critical events of the last `days` days. The providers
/// and ids are picked by [`observe`], so the query stays simple.
pub fn query(days: u32) -> String {
    let ms = u64::from(days) * 86_400_000;
    format!("*[System[(Level=1 or Level=2 or Level=3) and TimeCreated[timediff(@SystemTime) <= {ms}]]]")
}

/// One event, as far as TMOP keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// `Provider/@Name`.
    pub provider: String,
    /// `Provider/@EventSourceName`, where the event has one.
    pub source_name: Option<String>,
    pub id: u32,
    /// 1 critical, 2 error, 3 warning, 4 information; `None` when not given.
    pub level: Option<u8>,
    /// Seconds since 1970 UTC.
    pub time: i64,
    pub record: Option<u64>,
    pub channel: String,
    /// `EventData/Data` (or `UserData` leaves): the name where it has one, and the value.
    pub data: Vec<(Option<String>, String)>,
}

impl Event {
    /// The value of the data item called `name`, or else the `index`th item.
    pub fn value(&self, name: &str, index: usize) -> Option<&str> {
        self.data.iter().find(|(n, _)| n.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name))).or_else(|| self.data.get(index)).map(|(_, v)| v.as_str())
    }
}

/// Why one event was skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Xml(xml::XmlError),
    NoProvider,
    NoId,
    NoTime,
}

/// Reads one event's XML (rule 58). Pure; the computer name and user are not kept.
pub fn decode(text: &str) -> Result<Event, DecodeError> {
    let toks = xml::tokens(text).map_err(DecodeError::Xml)?;
    let mut path: Vec<&str> = Vec::new();
    let (mut provider, mut source_name, mut id, mut level, mut time, mut record, mut channel) = (None, None, None, None, None, None, String::new());
    let mut data: Vec<(Option<String>, String)> = Vec::new();
    // The element being read inside EventData or UserData: its name, its text so far and its depth.
    // It is a data item if it ends before another element starts inside it (a leaf).
    let mut leaf: Option<(Option<String>, String, usize)> = None;
    for t in &toks {
        match t {
            Token::Start { name, attrs, empty } => {
                let attr = |k: &str| attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
                if path.last() == Some(&"System") {
                    match name.as_str() {
                        "Provider" => {
                            provider = attr("Name").filter(|s| !s.trim().is_empty());
                            source_name = attr("EventSourceName").filter(|s| !s.trim().is_empty());
                        }
                        "TimeCreated" => time = attr("SystemTime").as_deref().and_then(parse_time),
                        _ => {}
                    }
                }
                let in_data = path.iter().any(|p| *p == "EventData" || *p == "UserData");
                // `Data` is named by its Name attribute (or not at all); a UserData leaf by its element.
                let item_name = if name == "Data" { attr("Name") } else { Some(name.clone()) };
                leaf = None;
                if in_data && name != "Binary" {
                    if *empty {
                        push_data(&mut data, item_name, String::new());
                    } else {
                        leaf = Some((item_name, String::new(), path.len()));
                    }
                }
                if !*empty {
                    path.push(name);
                }
            }
            Token::Text(s) => {
                let s = s.as_str();
                let parent = path.len().checked_sub(2).and_then(|i| path.get(i)).copied();
                match (parent, path.last().copied()) {
                    (Some("System"), Some("EventID")) => id = s.trim().parse::<u32>().ok(),
                    (Some("System"), Some("Level")) => level = s.trim().parse::<u8>().ok(),
                    (Some("System"), Some("EventRecordID")) => record = s.trim().parse::<u64>().ok(),
                    (Some("System"), Some("Channel")) => channel = cap(s.trim()),
                    _ => {
                        if let Some((_, v, _)) = leaf.as_mut() {
                            // Enough to fill MAX_VALUE characters; the rest is cut anyway.
                            if v.len() < MAX_VALUE * 4 {
                                v.push_str(s);
                            }
                        }
                    }
                }
            }
            Token::End { .. } => {
                path.pop();
                if let Some((n, v, depth)) = leaf.take() {
                    if depth == path.len() {
                        push_data(&mut data, n, v);
                    }
                }
            }
        }
    }
    Ok(Event { provider: provider.ok_or(DecodeError::NoProvider)?, source_name, id: id.ok_or(DecodeError::NoId)?, level, time: time.ok_or(DecodeError::NoTime)?, record, channel, data })
}

fn push_data(data: &mut Vec<(Option<String>, String)>, name: Option<String>, value: String) {
    if data.len() < MAX_DATA {
        data.push((name.map(|n| cap(&n)), cap(value.trim())));
    }
}

/// `s` cut to [`MAX_VALUE`] characters, with "…" where it was cut.
fn cap(s: &str) -> String {
    match s.char_indices().nth(MAX_VALUE) {
        Some((i, _)) => format!("{}\u{2026}", &s[..i]),
        None => s.to_string(),
    }
}

/// `YYYY-MM-DDTHH:MM:SS[.fraction]Z` (the form of `TimeCreated/@SystemTime`) as seconds since 1970
/// UTC; `None` for anything else or a date that does not exist.
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim().strip_suffix('Z')?;
    let (main, frac) = match s.split_once('.') {
        Some((m, f)) => (m, Some(f)),
        None => (s, None),
    };
    if frac.is_some_and(|f| f.is_empty() || f.len() > 9 || !f.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let b = main.as_bytes();
    if b.len() != 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> { main.get(r).filter(|t| t.bytes().all(|c| c.is_ascii_digit())).and_then(|t| t.parse().ok()) };
    let (y, mo, d, h, mi, se) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days_in = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1601..=9999).contains(&y) || !(1..=12).contains(&mo) || d < 1 || d > days_in[(mo - 1) as usize] || h > 23 || mi > 59 || se > 59 {
        return None;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + se)
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's days_from_civil).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

// ---------------------------------------------------------------------------------------------
// The rules
// ---------------------------------------------------------------------------------------------

fn or_a<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    if s.is_empty() {
        fallback
    } else {
        s
    }
}

macro_rules! rule {
    ($name:ident, $id:literal, $sev:expr, $describe:expr) => {
        pub static $name: Rule = Rule { id: $id, testing_rule: RULE, severity: $sev, describe: $describe };
    };
}

rule!(UNCLEAN_RESTART, "F-unclean-restart", Severity::Critical, |_, n| format!("Windows restarted without shutting down cleanly {}", times(n)));
rule!(UNEXPECTED_SHUTDOWN, "F-unexpected-shutdown", Severity::Error, |_, n| format!("Windows recorded an unexpected shutdown {}", times(n)));
rule!(BUGCHECK, "F-bugcheck", Severity::Critical, |s, n| if s.is_empty() { format!("Windows stopped with a blue screen {}", times(n)) } else { format!("Windows stopped with a blue screen ({s}) {}", times(n)) });
rule!(DISK_BAD_BLOCK, "F-disk-bad-block", Severity::Error, |s, n| format!("{} reported {}", or_a(s, "A disk"), super::counted(u64::from(n), "bad block", "bad blocks")));
rule!(DISK_CONTROLLER, "F-disk-controller-error", Severity::Error, |s, n| format!("The controller of {} reported an error {}", or_a(s, "a disk"), times(n)));
rule!(DISK_PAGING, "F-disk-paging-error", Severity::Warning, |s, n| format!("{} had an error while Windows paged memory {}", or_a(s, "A disk"), times(n)));
rule!(DISK_RETRIED, "F-disk-io-retried", Severity::Warning, |s, n| format!("{} had to retry a read or write {}", or_a(s, "A disk"), times(n)));
rule!(DISK_REMOVED, "F-disk-surprise-removed", Severity::Warning, |s, n| format!("{} disappeared while in use {}", or_a(s, "A disk"), times(n)));
rule!(FILE_SYSTEM, "F-file-system-error", Severity::Error, |s, n| format!("The file system on {} reported a problem {}", or_a(s, "a volume"), times(n)));
rule!(HARDWARE_ERROR, "F-hardware-error", Severity::Error, |_, n| format!("Windows recorded {}", super::counted(u64::from(n), "hardware error", "hardware errors")));
rule!(HARDWARE_CORRECTED, "F-hardware-corrected", Severity::Warning, |_, n| format!("Windows recorded {}", super::counted(u64::from(n), "corrected hardware error", "corrected hardware errors")));
rule!(APP_CRASH, "F-app-crash", Severity::Warning, |s, n| format!("{} crashed {}", or_a(s, "An app"), times(n)));
rule!(SERVICE_CRASH, "F-service-crash", Severity::Warning, |s, n| format!("The service \u{201c}{}\u{201d} stopped unexpectedly {}", or_a(s, "?"), times(n)));
rule!(SERVICE_START, "F-service-start-failed", Severity::Error, |s, n| format!("The service \u{201c}{}\u{201d} failed to start {}", or_a(s, "?"), times(n)));
rule!(SERVICE_FAILED, "F-service-failed", Severity::Error, |s, n| format!("The service \u{201c}{}\u{201d} stopped with an error {}", or_a(s, "?"), times(n)));

/// Which rule a row gives.
#[derive(Debug)]
pub enum Pick {
    One(&'static Rule),
    /// Critical and error events give `error`, the others `corrected`.
    ByLevel { error: &'static Rule, corrected: &'static Rule },
}

/// What a finding of a row is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    None,
    /// "Disk N" from a `\Device\HarddiskN\...` path in the data.
    Disk,
    /// The drive ("C:") or volume device in the data.
    Volume,
    /// The stop code at the start of the first value ("0x0000009f").
    StopCode,
    /// The app's file name (`AppName`, else the first value).
    App,
    /// The service's name (`param1`, else the first value).
    Service,
}

/// One row of the table: a provider and its ids.
#[derive(Debug)]
pub struct Row {
    /// Provider name or event source name, as Microsoft's page writes it.
    pub provider: &'static str,
    /// The ids; empty for every id of the provider.
    pub ids: &'static [u32],
    pub pick: Pick,
    pub subject: Subject,
}

/// Provider and event id to rule. Each row was checked against the Microsoft page cited above it;
/// an id no Microsoft page documents is not here.
pub static TABLE: &[Row] = &[
    // https://learn.microsoft.com/en-us/troubleshoot/windows-client/performance/event-id-41-restart
    // ("Source: Microsoft-Windows-Kernel-Power", ID 41, Level Critical, log System)
    Row { provider: "Microsoft-Windows-Kernel-Power", ids: &[41], pick: Pick::One(&UNCLEAN_RESTART), subject: Subject::None },
    // https://learn.microsoft.com/en-us/archive/blogs/yongrhee/how-to-troubleshoot-an-event-id-6008-the-previous-system-shutdown-at-time-on-date-was-unexpected
    // ("Event ID: 6008 Source: Event Log Type: Error"; the provider is written "EventLog" in the XML,
    // spaces are ignored when matching)
    Row { provider: "Event Log", ids: &[6008], pick: Pick::One(&UNEXPECTED_SHUTDOWN), subject: Subject::None },
    // https://learn.microsoft.com/en-us/troubleshoot/windows-server/performance/troubleshoot-stop-errors-best-practices-dump-configuration-recommendations
    // ("event ID 1001, Level: Error, and Source: BugCheck", System log)
    Row { provider: "BugCheck", ids: &[1001], pick: Pick::One(&BUGCHECK), subject: Subject::StopCode },
    // https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/troubleshoot-data-corruption-storage-replication-failures-ws2025
    // (Event ID 7 device error, 11 controller error, 153 disk timeout; the page's own query picks
    // them by a source like "disk"); event 7 "has a bad block":
    // https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-2000-server/cc962636(v=technet.10)
    Row { provider: "disk", ids: &[7], pick: Pick::One(&DISK_BAD_BLOCK), subject: Subject::Disk },
    Row { provider: "disk", ids: &[11], pick: Pick::One(&DISK_CONTROLLER), subject: Subject::Disk },
    // https://learn.microsoft.com/en-us/previous-versions/office/exchange-server-operations-management-pack-2010/ff360721(v=exchg.140)
    // (Event ID 51, Event Source disk, "error was detected on a hard drive during a paging operation")
    Row { provider: "disk", ids: &[51], pick: Pick::One(&DISK_PAGING), subject: Subject::Disk },
    // https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/troubleshoot-data-corruption-and-disk-errors
    // (Event ID 153 "The IO operation at logical block address ... for Disk 2 was retried")
    Row { provider: "disk", ids: &[153], pick: Pick::One(&DISK_RETRIED), subject: Subject::Disk },
    // https://learn.microsoft.com/en-us/archive/blogs/ntdebugging/event-id-157-disk-has-been-surprise-removed
    // ("Event ID 157 "Disk <n> has been surprise removed" with Source: disk")
    Row { provider: "disk", ids: &[157], pick: Pick::One(&DISK_REMOVED), subject: Subject::Disk },
    // https://learn.microsoft.com/en-us/previous-versions/office/exchange-server-operations-management-pack-2010/ff359680(v=exchg.140)
    // (Event ID 55, Event Source ntfs); 50, 98 and 140 are "NTFS events" that "indicate file system
    // corruption and similar issues":
    // https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/troubleshoot-data-corruption-and-disk-errors
    Row { provider: "Ntfs", ids: &[50, 55, 98, 140], pick: Pick::One(&FILE_SYSTEM), subject: Subject::Volume },
    Row { provider: "Microsoft-Windows-Ntfs", ids: &[50, 55, 98, 140], pick: Pick::One(&FILE_SYSTEM), subject: Subject::Volume },
    // https://learn.microsoft.com/en-us/windows-hardware/drivers/whea/querying-the-system-event-log-for-hardware-error-events
    // ("The name of the provider that logs the hardware error events is Microsoft-Windows-WHEA-Logger";
    // Microsoft's sample takes every event of the provider, so no single id is listed here)
    Row { provider: "Microsoft-Windows-WHEA-Logger", ids: &[], pick: Pick::ByLevel { error: &HARDWARE_ERROR, corrected: &HARDWARE_CORRECTED }, subject: Subject::None },
    // https://learn.microsoft.com/en-us/troubleshoot/windows-server/performance/troubleshoot-application-service-crashing-behavior
    // ("Log Name: Application, Source: Application Error, Event ID: 1000 ... Level: Error")
    Row { provider: "Application Error", ids: &[1000], pick: Pick::One(&APP_CRASH), subject: Subject::App },
    // https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-server-2008-r2-and-2008/dd349396(v=ws.10)
    // (Source Service Control Manager: 7031 and 7034 "terminated unexpectedly", 7023 "terminated
    // with the following error", 7024 "terminated with service-specific error")
    Row { provider: "Service Control Manager", ids: &[7031, 7034], pick: Pick::One(&SERVICE_CRASH), subject: Subject::Service },
    Row { provider: "Service Control Manager", ids: &[7023, 7024], pick: Pick::One(&SERVICE_FAILED), subject: Subject::Service },
    // https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-server-2008-r2-and-2008/dd349416(v=ws.10)
    // (Source Service Control Manager: 7000 "failed to start", 7022 "hung on starting")
    Row { provider: "Service Control Manager", ids: &[7000, 7022], pick: Pick::One(&SERVICE_START), subject: Subject::Service },
];

/// Lower case without spaces, for comparing provider names.
fn norm(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// The row of `TABLE` for `e`, if any.
pub fn row_for(e: &Event) -> Option<&'static Row> {
    let names = [Some(norm(&e.provider)), e.source_name.as_deref().map(norm)];
    TABLE.iter().find(|r| {
        let p = norm(r.provider);
        names.iter().flatten().any(|n| *n == p) && (r.ids.is_empty() || r.ids.contains(&e.id))
    })
}

/// The observation `e` makes, if its provider and id are in [`TABLE`] (rule 58).
pub fn observe(e: &Event) -> Option<Observation> {
    let row = row_for(e)?;
    let rule = match row.pick {
        Pick::One(r) => r,
        Pick::ByLevel { error, corrected } => match e.level {
            Some(1 | 2) => error,
            _ => corrected,
        },
    };
    // A critical event of a rule that is less than critical is raised to it.
    let severity = (e.level == Some(1) && rule.severity < Severity::Critical).then_some(Severity::Critical);
    let mut data = vec![("Provider".to_string(), e.provider.clone()), ("EventID".to_string(), e.id.to_string()), ("Channel".to_string(), e.channel.clone())];
    if let Some(s) = &e.source_name {
        data.push(("EventSourceName".into(), s.clone()));
    }
    if let Some(l) = e.level {
        data.push(("Level".into(), l.to_string()));
    }
    if let Some(r) = e.record {
        data.push(("EventRecordID".into(), r.to_string()));
    }
    for (i, (n, v)) in e.data.iter().enumerate() {
        data.push((n.clone().unwrap_or_else(|| format!("Data{i}")), v.clone()));
    }
    Some(Observation { rule, subject: subject(row.subject, e), time: e.time, data, severity })
}

/// The subject of an event for a row's [`Subject`].
pub fn subject(kind: Subject, e: &Event) -> String {
    match kind {
        Subject::None => String::new(),
        Subject::Disk => e.data.iter().find_map(|(_, v)| disk_number(v)).map(|n| format!("Disk {n}")).unwrap_or_default(),
        Subject::Volume => e.value("DriveName", usize::MAX).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string).or_else(|| e.data.iter().map(|(_, v)| v.trim()).find(|v| is_drive(v) || v.to_ascii_lowercase().starts_with("\\device\\harddiskvolume")).map(str::to_string)).unwrap_or_default(),
        Subject::StopCode => e.value("param1", 0).and_then(stop_code).unwrap_or_default(),
        Subject::App => e.value("AppName", 0).map(|v| file_name(v.trim()).to_string()).unwrap_or_default(),
        Subject::Service => e.value("param1", 0).map(|v| v.trim().to_string()).unwrap_or_default(),
    }
}

/// N of the first `HarddiskN` in `v` (not `HarddiskVolumeN`).
fn disk_number(v: &str) -> Option<u32> {
    let lower = v.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("harddisk") {
        let start = from + i + "harddisk".len();
        let digits: String = lower[start..].chars().take_while(|c| c.is_ascii_digit()).take(6).collect();
        if let Ok(n) = digits.parse() {
            return Some(n);
        }
        from = start;
    }
    None
}

/// "C:" or "C:\".
fn is_drive(v: &str) -> bool {
    let b = v.as_bytes();
    (b.len() == 2 || (b.len() == 3 && b[2] == b'\\')) && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// "0x0000009f" from "0x0000009f (0x..., ...)"; `None` without a hexadecimal code first.
fn stop_code(v: &str) -> Option<String> {
    let first = v.trim().split(|c: char| c.is_whitespace() || c == '(' || c == ',').next()?;
    let hex = first.strip_prefix("0x").or_else(|| first.strip_prefix("0X"))?;
    let n = u64::from_str_radix(hex, 16).ok().filter(|_| hex.len() <= 16)?;
    Some(format!("stop code 0x{n:08x}"))
}

/// The last part of a path.
fn file_name(v: &str) -> &str {
    v.rsplit(['\\', '/']).next().unwrap_or(v)
}

/// What the system call returned for one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raw {
    /// The XML of each event, newest first.
    pub events: Vec<String>,
    /// Events the call could not render (too large, an error for that one event).
    pub unrendered: u32,
    /// The read stopped at [`MAX_EVENTS`].
    pub capped: bool,
}

/// The failure of a channel's read: the Windows error code, and how many events had been read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadError {
    pub code: u32,
    pub after: u32,
}

/// `ERROR_ACCESS_DENIED`.
pub const ERROR_ACCESS_DENIED: u32 = 5;
/// `ERROR_EVT_CHANNEL_NOT_FOUND`.
pub const ERROR_EVT_CHANNEL_NOT_FOUND: u32 = 15007;
/// `ERROR_EVT_INVALID_QUERY`.
pub const ERROR_EVT_INVALID_QUERY: u32 = 15001;

/// The reason, in plain words, a read failed with `e` (rule 58).
pub fn reason(e: ReadError) -> String {
    let what = match e.code {
        ERROR_ACCESS_DENIED => "access denied (this account may not read this log)".to_string(),
        ERROR_EVT_CHANNEL_NOT_FOUND => "this log does not exist on this PC".to_string(),
        ERROR_EVT_INVALID_QUERY => "Windows did not accept the query".to_string(),
        c => format!("Windows error {c}"),
    };
    if e.after > 0 {
        format!("{what}, after {} had been read", super::counted(u64::from(e.after), "event", "events"))
    } else {
        what
    }
}

/// The source's report from what the call returned for `channel` (rule 58). Pure.
pub fn report(channel: Channel, raw: Result<Raw, ReadError>, now: i64, days: u32) -> SourceReport {
    let source = channel.source();
    let raw = match raw {
        Ok(r) => r,
        Err(e) => return SourceReport::without(source, SourceState::NotReadable(reason(e)), days),
    };
    let oldest = now - i64::from(days) * 86_400;
    let mut observations = Vec::new();
    let mut skipped = raw.unrendered;
    for x in &raw.events {
        match decode(x) {
            // The query filtered by time already; an event older than the range is left out here too.
            Ok(e) if e.time >= oldest => observations.extend(observe(&e)),
            Ok(_) => {}
            Err(_) => skipped = skipped.saturating_add(1),
        }
    }
    let examined = u32::try_from(raw.events.len()).unwrap_or(u32::MAX).saturating_add(raw.unrendered);
    SourceReport { source, state: SourceState::Readable, observations, examined, skipped, capped: raw.capped, days }
}

/// One channel of the Event Log as a [`Source`].
pub struct EventLog {
    pub channel: Channel,
}

impl Source for EventLog {
    fn id(&self) -> SourceId {
        self.channel.source()
    }

    fn read(&self, now: i64) -> SourceReport {
        #[cfg(windows)]
        {
            report(self.channel, win::read(self.channel, &query(DAYS), MAX_EVENTS), now, DAYS)
        }
        #[cfg(not(windows))]
        {
            let _ = now;
            SourceReport::without(self.id(), SourceState::NotAvailable, DAYS)
        }
    }
}

/// The Event Log's sources: one per channel.
pub fn sources() -> Vec<Box<dyn Source>> {
    Channel::ALL.into_iter().map(|channel| Box::new(EventLog { channel }) as Box<dyn Source>).collect()
}

#[cfg(test)]
mod tests;
