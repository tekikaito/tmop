//! The Windows Event Log as a source of findings (#336): the channels System and Application, read
//! as a normal user.
//!
//! The reader is split in two (#244). The system call ([`win`], Windows only) runs one query per
//! channel (`EvtQuery` with an XPath filter on level and time, newest first, `EvtNext` with a
//! timeout, `EvtRender` as XML) behind the small [`Fetch`] trait; the loop around it
//! ([`read_loop`]: the cap, the timeout, an error part way) and everything after it is pure and
//! tested without Windows: [`decode`] turns one event's XML into an [`Event`], [`observe`] and
//! [`restart_incidents`] turn events into observations by the fixed [`TABLE`], and [`report`]
//! turns the call's result into the source's report.
//!
//! Rule 58 (TESTING.md), the Event Log source:
//!
//! - Only an event in the channel of a row of [`TABLE`], whose provider `Name` or
//!   `EventSourceName` is the row's name exactly as Windows registers it (case ignored, nothing
//!   else), and whose id is the row's, becomes an observation. Every row cites the Microsoft page
//!   that documents it. Any other event is left out, and an error or warning among them is
//!   counted (`unjudged`), so the page can say how many it does not judge.
//! - An event whose own `Channel` is not the one that was asked for is skipped and counted. This
//!   matters because of who may write where: by Windows' default access lists any program of a
//!   signed-in user can write to the Application log, under any source name, while such users can
//!   only read the System log; services, administrators and backup operators can write there
//!   (<https://learn.microsoft.com/en-us/windows/win32/wes/eventmanifestschema-channeltype-complextype>).
//!   So a finding of an Application row is marked as one an ordinary program could have written
//!   ([`Row::forgeable`]) and says "the Application log records"; one of a System row is not, which
//!   does not mean that nothing could have forged it.
//! - One unexpected restart is one finding, however many of its events Windows wrote
//!   ([`restart_incidents`]): Kernel-Power 41, EventLog 6008 and BugCheck 1001.
//!   1. Every 41 is an incident of its own.
//!   2. A 6008 joins the 41 nearest in time, at most [`PAIR_WINDOW`] away, that has no 6008 yet;
//!      otherwise it is an incident of its own.
//!   3. A 1001 joins the nearest earlier 41 with the same stop code that has no 1001 yet, however
//!      long ago; else such a 41 at most [`PAIR_WINDOW`] later.
//!   4. Only a 1001 that no code can decide joins by time: one without a readable code joins the
//!      nearest 41 that has a code; else, like one with a code, the nearest incident without a 41,
//!      at most [`PAIR_WINDOW`] from the incident's first event. Otherwise it is an incident of its
//!      own. A 1001 never joins a 41 with another code or with code 0: Windows recorded no blue
//!      screen for that restart, so TMOP does not claim one.
//!
//!   The incident is a blue screen when its 41 has a `BugcheckCode` or it has a 1001 (Critical), the
//!   power button held when the 41 has a non-zero `PowerButtonTimestamp` and no code (Warning), else
//!   a restart without a known cause (Error), as Microsoft's page on event 41 describes its three
//!   scenarios. Windows writes these events at the next start of the computer, so the time (the
//!   41's, else the first event's) is that of the next start and is shown as such.
//! - A finding's text says what the event proves: a count of events is "N times", never a count
//!   of bad blocks or errors inside them. Disk numbers come from the event and can change between
//!   restarts (a disk added or removed); a volume can appear under its drive letter and its device
//!   name. Neither is resolved here. App names are grouped without regard to case.
//! - Where a row says so, the event's level decides the severity (NTFS: a warning stays a
//!   warning). An instance of a per-user service Microsoft lists ([`PER_USER_SERVICES`], then `_`
//!   and at least four hexadecimal digits) is grouped under its base name and shown as information
//!   when it stops unexpectedly. Any other name is an ordinary service, also one that ends the
//!   same way, and also the translated name of a per-user service on a Windows in another language.
//! - The read is capped: [`DAYS`] days back and at most [`MAX_EVENTS`] events per channel, newest
//!   first. A read that stopped at the cap says so (`capped`), so the page says "read in part".
//! - A channel that cannot be read at all (access denied, not there, no answer within
//!   [`NEXT_TIMEOUT_MS`], any other error) is [`SourceState::NotReadable`] with the reason in plain
//!   words, never an empty "nothing found". A read that fails after some events, or that takes
//!   longer than [`READ_LIMIT_MS`] in all, keeps what it read and is read in part, with the reason.
//!   Linux and macOS have no Event Log: there the source is [`SourceState::NotAvailable`].
//! - An event whose XML is not what Windows writes is skipped and counted, never a finding and
//!   never a panic (rule 53): cut short, not well formed, too large, too deep, the root not
//!   `Event`, no provider, id or time, a System field twice or not a number or date. System fields
//!   count only at `Event/System`, so a copy inside `EventData` or `UserData` changes nothing. A
//!   value longer than [`MAX_VALUE`] characters is cut, at most [`MAX_DATA`] values are kept, and
//!   the computer name and user id in the event are never kept. An event of a row whose data
//!   Windows could not write out (`ProcessingErrorData`), and a 41 without a readable
//!   `BugcheckCode`, are skipped and counted too: they do not say what happened.

pub mod xml;
#[cfg(windows)]
mod win;

use super::{clean, quoted, shorten, times, Observation, Rule, Severity, Source, SourceId, SourceReport, SourceState};
use xml::Token;

/// How many days back the read goes.
pub const DAYS: u32 = 7;
/// The most events read per channel.
pub const MAX_EVENTS: u32 = 5000;
/// The most characters kept of one data value.
pub const MAX_VALUE: usize = 1024;
/// The most data values kept of one event.
pub const MAX_DATA: usize = 64;
/// How long one `EvtNext` call may wait for the Event Log service, in milliseconds.
pub const NEXT_TIMEOUT_MS: u32 = 10_000;
/// How long the read of one channel may take in all, in milliseconds.
pub const READ_LIMIT_MS: u64 = 60_000;
/// Events fetched per call.
pub const BATCH: usize = 64;
/// How far from an unexpected restart's first event its other events may be, in seconds, when no
/// stop code pairs them.
pub const PAIR_WINDOW: i64 = 30 * 60;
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

    /// The channel path `EvtQuery` takes, and the `Channel` an event of it names.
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
    /// Windows could not write out the event's data (`ProcessingErrorData`).
    pub data_failed: bool,
}

impl Event {
    /// The value of the data item called `name`, or else the `index`th item.
    pub fn value(&self, name: &str, index: usize) -> Option<&str> {
        self.named(name).or_else(|| self.data.get(index).map(|(_, v)| v.as_str()))
    }

    /// The value of the data item called `name`.
    pub fn named(&self, name: &str) -> Option<&str> {
        self.data.iter().find(|(n, _)| n.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name))).map(|(_, v)| v.as_str())
    }
}

/// Why one event was skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Xml(xml::XmlError),
    /// The root element is not `Event`.
    NotEvent,
    NoProvider,
    NoId,
    NoTime,
    /// A System field appears twice.
    Duplicate,
    /// A System field is not a number or date.
    BadField,
}

/// The System fields read from their text.
const FIELDS: [&str; 4] = ["EventID", "Level", "EventRecordID", "Channel"];

/// The data item being read.
enum Item {
    /// An `EventData/Data`: all text inside it, whatever it nests.
    Data { name: Option<String>, text: String, depth: usize },
    /// A `UserData` element that may turn out to be a leaf.
    Leaf { name: String, text: String, depth: usize },
}

/// Reads one event's XML (rule 58). Pure; the computer name and user are not kept.
pub fn decode(text: &str) -> Result<Event, DecodeError> {
    let toks = xml::tokens(text).map_err(DecodeError::Xml)?;
    match toks.iter().find(|t| matches!(t, Token::Start { .. })) {
        Some(Token::Start { name, .. }) if name == "Event" => {}
        _ => return Err(DecodeError::NotEvent),
    }
    let mut path: Vec<&str> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    let (mut provider, mut source_name, mut time) = (None, None, None);
    let (mut id, mut level, mut record, mut channel) = (None, None, None, String::new());
    // A System field being read: its name and its text so far (a comment may split it).
    let mut field: Option<(&str, String)> = None;
    let mut data: Vec<(Option<String>, String)> = Vec::new();
    let mut data_failed = false;
    let mut item: Option<Item> = None;
    let mark = |seen: &mut Vec<&'static str>, f: &'static str| -> Result<(), DecodeError> {
        if seen.contains(&f) {
            return Err(DecodeError::Duplicate);
        }
        seen.push(f);
        Ok(())
    };
    for t in &toks {
        match t {
            Token::Start { name, attrs, empty } => {
                let attr = |k: &str| attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
                let at_system = path == ["Event", "System"];
                if at_system {
                    match name.as_str() {
                        "Provider" => {
                            mark(&mut seen, "Provider")?;
                            provider = attr("Name").filter(|s| !s.trim().is_empty());
                            source_name = attr("EventSourceName").filter(|s| !s.trim().is_empty());
                        }
                        "TimeCreated" => {
                            mark(&mut seen, "TimeCreated")?;
                            time = match attr("SystemTime") {
                                Some(s) => Some(parse_time(&s).ok_or(DecodeError::BadField)?),
                                None => None,
                            };
                        }
                        f => {
                            if let Some(f) = FIELDS.iter().find(|x| **x == f) {
                                mark(&mut seen, f)?;
                                if *empty {
                                    return Err(DecodeError::BadField);
                                }
                                field = Some((f, String::new()));
                            }
                        }
                    }
                }
                data_failed |= path == ["Event"] && name == "ProcessingErrorData";
                let in_user_data = path.len() >= 2 && path[..2] == ["Event", "UserData"];
                if path == ["Event", "EventData"] {
                    if name == "Data" {
                        if *empty {
                            push_data(&mut data, attr("Name"), String::new());
                        } else {
                            item = Some(Item::Data { name: attr("Name"), text: String::new(), depth: path.len() });
                        }
                    }
                } else if matches!(item, Some(Item::Data { .. })) {
                    // Nested inside a Data: its text belongs to that Data.
                } else if in_user_data {
                    item = None;
                    if *empty {
                        push_data(&mut data, Some(name.clone()), String::new());
                    } else {
                        item = Some(Item::Leaf { name: name.clone(), text: String::new(), depth: path.len() });
                    }
                }
                if !*empty {
                    path.push(name);
                }
            }
            Token::Text(s) => {
                if let Some((_, v)) = field.as_mut() {
                    if v.len() < 64 {
                        v.push_str(s);
                    }
                } else if let Some(Item::Data { text, .. } | Item::Leaf { text, .. }) = item.as_mut() {
                    // Enough to fill MAX_VALUE characters; the rest is cut anyway.
                    if text.len() < MAX_VALUE * 4 {
                        text.push_str(s);
                    }
                }
            }
            Token::End { .. } => {
                path.pop();
                if let Some((f, v)) = field.take() {
                    let v = v.trim();
                    match f {
                        "EventID" => id = Some(v.parse::<u32>().map_err(|_| DecodeError::BadField)?),
                        "Level" => level = Some(v.parse::<u8>().map_err(|_| DecodeError::BadField)?),
                        "EventRecordID" => record = Some(v.parse::<u64>().map_err(|_| DecodeError::BadField)?),
                        _ => channel = cap(v),
                    }
                }
                let done = match &item {
                    Some(Item::Data { depth, .. } | Item::Leaf { depth, .. }) => *depth == path.len(),
                    None => false,
                };
                if done {
                    match item.take() {
                        Some(Item::Data { name, text, .. }) => push_data(&mut data, name, text),
                        Some(Item::Leaf { name, text, .. }) => push_data(&mut data, Some(name), text),
                        None => {}
                    }
                } else if matches!(item, Some(Item::Leaf { .. })) {
                    // A leaf's parent ended: it was not a leaf.
                    item = None;
                }
            }
        }
    }
    Ok(Event { provider: provider.ok_or(DecodeError::NoProvider)?, source_name, id: id.ok_or(DecodeError::NoId)?, level, time: time.ok_or(DecodeError::NoTime)?, record, channel, data, data_failed })
}

fn push_data(data: &mut Vec<(Option<String>, String)>, name: Option<String>, value: String) {
    if data.len() < MAX_DATA {
        data.push((name.map(|n| cap(&n)), cap(value.trim())));
    }
}

/// `s` cut to [`MAX_VALUE`] characters, with "\u{2026}" where it was cut.
fn cap(s: &str) -> String {
    shorten(s, MAX_VALUE)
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

/// A name from the event's data in quotes ([`quoted`]), or `fallback` without one.
fn name_or(s: &str, fallback: &str) -> String {
    if s.is_empty() {
        fallback.to_string()
    } else {
        quoted(s)
    }
}

macro_rules! rule {
    ($name:ident, $id:literal, $sev:expr, $describe:expr) => {
        rule!($name, $id, $sev, $describe, false);
    };
    ($name:ident, $id:literal, $sev:expr, $describe:expr, $next_start:expr) => {
        pub static $name: Rule = Rule { id: $id, testing_rule: RULE, severity: $sev, at_next_start: $next_start, is_state: false, describe: $describe };
    };
}

/// The subject of a restart that was a blue screen, with or without its stop code.
pub const BLUE_SCREEN: &str = "blue screen";
/// The subject of a restart forced with the power button.
pub const POWER_BUTTON: &str = "power button held";
/// The suffix of a per-user service's subject.
pub const PER_USER: &str = " (per-user)";

fn restart_text(s: &str, n: u32) -> String {
    if s == POWER_BUTTON {
        format!("Windows was turned off by holding the power button {}", times(n))
    } else if let Some(rest) = s.strip_prefix(BLUE_SCREEN) {
        format!("Windows stopped with a blue screen{rest} and restarted {}", times(n))
    } else {
        format!("Windows restarted without shutting down cleanly {}", times(n))
    }
}

fn service_crash_text(s: &str, n: u32) -> String {
    match s.strip_suffix(PER_USER) {
        Some(base) => format!("An instance of the per-user service {} stopped unexpectedly {}", quoted(base), times(n)),
        None => format!("The service {} stopped unexpectedly {}", name_or(s, "without a name"), times(n)),
    }
}

rule!(UNEXPECTED_RESTART, "F-unexpected-restart", Severity::Error, restart_text, true);
rule!(DISK_BAD_BLOCK, "F-disk-bad-block", Severity::Error, |s, n| format!("{} reported a bad block {}", or_a(s, "A disk"), times(n)));
rule!(DISK_CONTROLLER, "F-disk-controller-error", Severity::Error, |s, n| format!("The driver of {} detected a controller error {}", or_a(s, "a disk"), times(n)));
rule!(DISK_PAGING, "F-disk-paging-error", Severity::Warning, |s, n| format!("An error was detected on {} during a paging operation {}", or_a(s, "a disk"), times(n)));
rule!(DISK_RETRIED, "F-disk-io-retried", Severity::Warning, |s, n| format!("A request to {} failed and was retried {}", or_a(s, "a disk"), times(n)));
rule!(DISK_REMOVED, "F-disk-surprise-removed", Severity::Warning, |s, n| format!("{} was removed unexpectedly {}", or_a(s, "A disk"), times(n)));
rule!(FILE_SYSTEM, "F-file-system-error", Severity::Error, |s, n| format!("NTFS reported a problem with {} {}", name_or(s, "a volume"), times(n)));
rule!(HARDWARE_ERROR, "F-hardware-error", Severity::Error, |_, n| format!("Windows logged a hardware error {}", times(n)));
rule!(HARDWARE_CORRECTED, "F-hardware-corrected", Severity::Warning, |_, n| format!("Windows logged a corrected hardware error {}", times(n)));
rule!(APP_CRASH, "F-app-crash", Severity::Warning, |s, n| format!("The Application log records a crash of {} {}", name_or(s, "an unnamed app"), times(n)));
rule!(SERVICE_CRASH, "F-service-crash", Severity::Warning, service_crash_text);
rule!(SERVICE_START, "F-service-start-failed", Severity::Error, |s, n| format!("The service {} failed to start or hung while starting {}", name_or(s, "without a name"), times(n)));
rule!(SERVICE_FAILED, "F-service-failed", Severity::Error, |s, n| format!("The service {} stopped with an error {}", name_or(s, "without a name"), times(n)));

/// A part of an unexpected restart ([`restart_incidents`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartPart {
    /// Kernel-Power 41: rebooted without cleanly shutting down.
    Unclean,
    /// EventLog 6008: the previous shutdown was unexpected.
    Shutdown,
    /// BugCheck 1001: the computer rebooted from a bug check.
    BugCheck,
}

/// Which rule a row gives.
#[derive(Debug)]
pub enum Pick {
    One(&'static Rule),
    /// Critical and error events give `error`, the others `corrected`.
    ByLevel { error: &'static Rule, corrected: &'static Rule },
    /// A part of an unexpected restart, grouped into incidents.
    Restart(RestartPart),
}

/// What a finding of a row is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    None,
    /// "Disk N" from a `\Device\HarddiskN\...` path in the data.
    Disk,
    /// The drive ("C:") or volume device in the data.
    Volume,
    /// The app's file name (`AppName`, else the first value), lower case.
    App,
    /// The service's name (`param1`, else the first value); a per-user instance by its base name.
    Service,
}

/// One row of the table: a provider in a channel and its ids.
#[derive(Debug)]
pub struct Row {
    pub channel: Channel,
    /// The provider `Name` or `EventSourceName` exactly as Windows registers it (case ignored).
    pub provider: &'static str,
    /// The ids; empty for every id of the provider.
    pub ids: &'static [u32],
    pub pick: Pick,
    pub subject: Subject,
    /// The event's level decides the severity.
    pub by_level: bool,
}

impl Row {
    /// Whether an ordinary desktop program could have written an event of this row: by default a
    /// signed-in user may write to the Application log and only read the System log (rule 58).
    pub fn forgeable(&self) -> bool {
        self.channel == Channel::Application
    }
}

const fn row(channel: Channel, provider: &'static str, ids: &'static [u32], pick: Pick, subject: Subject) -> Row {
    Row { channel, provider, ids, pick, subject, by_level: false }
}

/// Provider and event id to rule. Each row was checked against the Microsoft page cited above it;
/// an id no Microsoft page documents is not here.
pub static TABLE: &[Row] = &[
    // https://learn.microsoft.com/en-us/troubleshoot/windows-client/performance/event-id-41-restart
    // ("Source: Microsoft-Windows-Kernel-Power", ID 41, Level Critical, log System; its event data
    // BugcheckCode and PowerButtonTimestamp and the three scenarios)
    row(Channel::System, "Microsoft-Windows-Kernel-Power", &[41], Pick::Restart(RestartPart::Unclean), Subject::None),
    // https://learn.microsoft.com/en-us/archive/blogs/yongrhee/how-to-troubleshoot-an-event-id-6008-the-previous-system-shutdown-at-time-on-date-was-unexpected
    // ("Event ID: 6008 Source: Event Log Type: Error"; Event Viewer shows the source with a space,
    // the provider is registered and written in the XML as "EventLog")
    row(Channel::System, "EventLog", &[6008], Pick::Restart(RestartPart::Shutdown), Subject::None),
    // https://learn.microsoft.com/en-us/troubleshoot/windows-server/performance/troubleshoot-stop-errors-best-practices-dump-configuration-recommendations
    // ("event ID 1001, Level: Error, and Source: BugCheck", System log; in the XML the
    // EventSourceName)
    row(Channel::System, "BugCheck", &[1001], Pick::Restart(RestartPart::BugCheck), Subject::None),
    // https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/troubleshoot-data-corruption-storage-replication-failures-ws2025
    // (Event ID 7 device error, 11 controller error, 153 disk timeout; the page's own query picks
    // them by a source like "disk"); event 7 "has a bad block":
    // https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-2000-server/cc962636(v=technet.10)
    row(Channel::System, "disk", &[7], Pick::One(&DISK_BAD_BLOCK), Subject::Disk),
    row(Channel::System, "disk", &[11], Pick::One(&DISK_CONTROLLER), Subject::Disk),
    // https://learn.microsoft.com/en-us/previous-versions/office/exchange-server-operations-management-pack-2010/ff360721(v=exchg.140)
    // (Event ID 51, Event Source disk, "error was detected on a hard drive during a paging operation")
    row(Channel::System, "disk", &[51], Pick::One(&DISK_PAGING), Subject::Disk),
    // https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/troubleshoot-data-corruption-and-disk-errors
    // (Event ID 153 "The IO operation at logical block address ... for Disk 2 was retried"), and
    // https://learn.microsoft.com/en-us/archive/blogs/ntdebugging/interpreting-event-153-errors
    // ("a request failed and was retried by the class driver")
    row(Channel::System, "disk", &[153], Pick::One(&DISK_RETRIED), Subject::Disk),
    // https://learn.microsoft.com/en-us/archive/blogs/ntdebugging/event-id-157-disk-has-been-surprise-removed
    // ("Event ID 157 "Disk <n> has been surprise removed" with Source: disk")
    row(Channel::System, "disk", &[157], Pick::One(&DISK_REMOVED), Subject::Disk),
    // https://learn.microsoft.com/en-us/previous-versions/office/exchange-server-operations-management-pack-2010/ff359680(v=exchg.140)
    // (Event ID 55, Event Source ntfs); 50, 98 and 140 are "NTFS events" that "indicate file system
    // corruption and similar issues":
    // https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/troubleshoot-data-corruption-and-disk-errors
    Row { by_level: true, ..row(Channel::System, "Ntfs", &[50, 55, 98, 140], Pick::One(&FILE_SYSTEM), Subject::Volume) },
    Row { by_level: true, ..row(Channel::System, "Microsoft-Windows-Ntfs", &[50, 55, 98, 140], Pick::One(&FILE_SYSTEM), Subject::Volume) },
    // https://learn.microsoft.com/en-us/windows-hardware/drivers/whea/querying-the-system-event-log-for-hardware-error-events
    // ("The name of the provider that logs the hardware error events is Microsoft-Windows-WHEA-Logger";
    // Microsoft's sample queries the System log for every event of the provider, so no single id is
    // listed here)
    row(Channel::System, "Microsoft-Windows-WHEA-Logger", &[], Pick::ByLevel { error: &HARDWARE_ERROR, corrected: &HARDWARE_CORRECTED }, Subject::None),
    // https://learn.microsoft.com/en-us/troubleshoot/windows-server/performance/troubleshoot-application-service-crashing-behavior
    // ("Log Name: Application, Source: Application Error, Event ID: 1000 ... Level: Error")
    row(Channel::Application, "Application Error", &[1000], Pick::One(&APP_CRASH), Subject::App),
    // https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-server-2008-r2-and-2008/dd349396(v=ws.10)
    // (Source Service Control Manager: 7031 and 7034 "terminated unexpectedly", 7023 "terminated
    // with the following error", 7024 "terminated with service-specific error")
    row(Channel::System, "Service Control Manager", &[7031, 7034], Pick::One(&SERVICE_CRASH), Subject::Service),
    row(Channel::System, "Service Control Manager", &[7023, 7024], Pick::One(&SERVICE_FAILED), Subject::Service),
    // https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-server-2008-r2-and-2008/dd349416(v=ws.10)
    // (Source Service Control Manager: 7000 "failed to start", 7022 "hung on starting")
    row(Channel::System, "Service Control Manager", &[7000, 7022], Pick::One(&SERVICE_START), Subject::Service),
];

/// The row of `TABLE` for `e`, if any: the same channel, the provider name exactly (case
/// ignored), the id.
pub fn row_for(e: &Event) -> Option<&'static Row> {
    TABLE.iter().find(|r| {
        let named = e.provider.eq_ignore_ascii_case(r.provider) || e.source_name.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(r.provider));
        named && e.channel.eq_ignore_ascii_case(r.channel.path()) && (r.ids.is_empty() || r.ids.contains(&e.id))
    })
}

/// The severity a level stands for.
fn level_severity(level: Option<u8>) -> Option<Severity> {
    match level? {
        1 => Some(Severity::Critical),
        2 => Some(Severity::Error),
        3 => Some(Severity::Warning),
        _ => Some(Severity::Info),
    }
}

/// The event's own data, named, after the provider, id, channel, level and record.
fn event_data(e: &Event, prefix: &str) -> Vec<(String, String)> {
    let mut data = vec![(format!("{prefix}Provider"), e.provider.clone()), (format!("{prefix}EventID"), e.id.to_string()), (format!("{prefix}Channel"), e.channel.clone())];
    if let Some(s) = &e.source_name {
        data.push((format!("{prefix}EventSourceName"), s.clone()));
    }
    if let Some(l) = e.level {
        data.push((format!("{prefix}Level"), l.to_string()));
    }
    if let Some(r) = e.record {
        data.push((format!("{prefix}EventRecordID"), r.to_string()));
    }
    for (i, (n, v)) in e.data.iter().enumerate() {
        data.push((format!("{prefix}{}", n.clone().unwrap_or_else(|| format!("Data{i}"))), v.clone()));
    }
    data
}

/// The observation `e` makes, if it is a row of [`TABLE`] other than an unexpected restart's
/// (those go to [`restart_incidents`]) (rule 58).
pub fn observe(e: &Event) -> Option<Observation> {
    let row = row_for(e)?;
    let rule = match row.pick {
        Pick::One(r) => r,
        Pick::ByLevel { error, corrected } => match e.level {
            Some(1 | 2) => error,
            _ => corrected,
        },
        Pick::Restart(_) => return None,
    };
    let subject = subject(row.subject, e);
    let severity = if row.by_level {
        level_severity(e.level)
    } else if row.subject == Subject::Service && subject.ends_with(PER_USER) && rule.id == SERVICE_CRASH.id {
        Some(Severity::Info)
    } else {
        // A critical event of a rule that is less than critical is raised to it.
        (e.level == Some(1) && rule.severity < Severity::Critical).then_some(Severity::Critical)
    };
    Some(Observation { rule, subject, time: e.time, data: event_data(e, ""), detail: None, severity, forgeable: row.forgeable() })
}

/// The subject of an event for a row's [`Subject`], on one line and without invisible characters.
pub fn subject(kind: Subject, e: &Event) -> String {
    match kind {
        Subject::None => String::new(),
        Subject::Disk => e.data.iter().find_map(|(_, v)| disk_number(v)).map(|n| format!("Disk {n}")).unwrap_or_default(),
        Subject::Volume => e.named("DriveName").map(clean).filter(|v| !v.is_empty()).or_else(|| e.data.iter().map(|(_, v)| v.trim()).find(|v| is_drive(v) || v.to_ascii_lowercase().starts_with("\\device\\harddiskvolume")).map(clean)).unwrap_or_default(),
        // File names on Windows do not differ by case: "Tool.exe" and "tool.exe" are one app.
        Subject::App => e.value("AppName", 0).map(|v| clean(file_name(v)).to_lowercase()).unwrap_or_default(),
        Subject::Service => {
            let name = e.value("param1", 0).map(clean).unwrap_or_default();
            match per_user_base(&name) {
                Some(b) => format!("{b}{PER_USER}"),
                // The words that mark a per-user service are TMOP's, not a name's.
                None => name.strip_suffix(PER_USER).map(str::to_string).unwrap_or(name),
            }
        }
    }
}

/// The per-user services Microsoft lists, by display name and service name:
/// https://learn.microsoft.com/en-us/windows/application-management/per-user-services-in-windows
/// ("The display name and the service name for all per-user services include the same LUID suffix",
/// as in "Contact Data_443f50"; "When the user signs out, these services are stopped and deleted").
pub const PER_USER_SERVICES: [(&str, &str); 24] = [
    ("Agent Activation Runtime", "AarSvc"),
    ("Bluetooth User Support Service", "BluetoothUserService"),
    ("OneCore Capture Service", "CaptureService"),
    ("Clipboard User Service", "cbdhsvc"),
    ("Cloud Backup and Restore Service", "CloudBackupRestoreSvc"),
    ("Connected Devices Platform User Service", "CDPUserSvc"),
    ("Consent UX User Service", "ConsentUxUserSvc"),
    ("Contact Data", "PimIndexMaintenanceSvc"),
    ("Credential Enrollment Manager", "CredentialEnrollmentManagerUserSvc"),
    ("Device Association Broker", "DeviceAssociationBrokerSvc"),
    ("Device Picker", "DevicePickerUserSvc"),
    ("Devices Flow", "DevicesFlowUserSvc"),
    ("Game DVR and Broadcast User Service", "BcastDVRUserService"),
    ("Messaging Service", "MessagingService"),
    ("Now Playing Session Manager", "NPSMSvc"),
    ("Plan 9 Redirector Service", "P9RdrService"),
    ("Pen Service", "PenService"),
    ("Print Workflow", "PrintWorkflowUserSvc"),
    ("Sync Host", "OneSyncSvc"),
    ("UDK User Service", "UdkUserSvc"),
    ("User Data Access", "UserDataSvc"),
    ("User Data Storage", "UnistoreSvc"),
    ("Web Threat Defense User Service", "webthreatdefusersvc"),
    ("Windows Push Notifications User Service", "WpnUserService"),
];

/// The base name of an instance of a listed per-user service ("Sync Host_1a2b3c" -> "Sync Host"):
/// a name of [`PER_USER_SERVICES`] (case ignored), `_` and four to sixteen hexadecimal digits.
pub fn per_user_base(name: &str) -> Option<&str> {
    let (base, suffix) = name.rsplit_once('_')?;
    let listed = PER_USER_SERVICES.iter().any(|(d, s)| base.eq_ignore_ascii_case(d) || base.eq_ignore_ascii_case(s));
    (listed && (4..=16).contains(&suffix.len()) && suffix.bytes().all(|b| b.is_ascii_hexdigit())).then_some(base)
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

/// The stop code of a hexadecimal text ("0x0000009f (0x..., ...)" -> 0x9f); `None` without one.
fn stop_code_hex(v: &str) -> Option<u64> {
    let first = v.trim().split(|c: char| c.is_whitespace() || c == '(' || c == ',').next()?;
    let hex = first.strip_prefix("0x").or_else(|| first.strip_prefix("0X"))?;
    u64::from_str_radix(hex, 16).ok().filter(|_| hex.len() <= 16)
}

/// The last part of a path.
fn file_name(v: &str) -> &str {
    v.rsplit(['\\', '/']).next().unwrap_or(v)
}

/// A decimal number of a 41's data (`Err` when it is there but is no number).
fn number(v: Option<&str>) -> Result<Option<u64>, DecodeError> {
    v.map(|v| v.trim().parse().map_err(|_| DecodeError::BadField)).transpose()
}

/// Whether a matched event says what its row needs (rule 58): Windows wrote out its data, and a 41
/// has a readable stop code and power button time.
fn judgeable(e: &Event, row: &Row) -> bool {
    !e.data_failed
        && match row.pick {
            Pick::Restart(RestartPart::Unclean) => matches!(number(e.named("BugcheckCode")), Ok(Some(_))) && number(e.named("PowerButtonTimestamp")).is_ok(),
            _ => true,
        }
}

/// The events of one restart, in the order they were put together.
struct Incident<'a> {
    parts: Vec<(&'a Event, RestartPart)>,
}

impl<'a> Incident<'a> {
    fn part(&self, p: RestartPart) -> Option<&'a Event> {
        self.parts.iter().find(|(_, q)| *q == p).map(|(e, _)| *e)
    }

    /// The incident's first event: the one the window is measured from.
    fn start(&self) -> i64 {
        self.parts[0].0.time
    }

    /// The stop code of its 41: `None` without a 41, 0 when Windows recorded none.
    fn code41(&self) -> Option<u64> {
        self.part(RestartPart::Unclean).map(|e| number(e.named("BugcheckCode")).ok().flatten().unwrap_or(0))
    }
}

/// The stop code of a 1001.
fn code1001(e: &Event) -> Option<u64> {
    e.value("param1", 0).and_then(stop_code_hex)
}

/// One observation per unexpected restart, its events paired as rule 58 says.
pub fn restart_incidents(events: &[&Event]) -> Vec<Observation> {
    let mut parts: Vec<(&Event, RestartPart)> = events
        .iter()
        .filter_map(|e| match row_for(e)?.pick {
            Pick::Restart(p) => Some((*e, p)),
            _ => None,
        })
        .collect();
    // A total order, so the incidents do not depend on the order the events came in.
    parts.sort_by(|(a, _), (b, _)| a.time.cmp(&b.time).then(a.id.cmp(&b.id)).then(a.record.cmp(&b.record)).then_with(|| a.data.cmp(&b.data)));
    let of = |p: RestartPart| parts.iter().filter(move |(_, q)| *q == p).map(|(e, _)| *e);
    let mut incidents: Vec<Incident> = of(RestartPart::Unclean).map(|e| Incident { parts: vec![(e, RestartPart::Unclean)] }).collect();

    // The nearest incident in time (the earlier of two as near) that `fits`.
    fn nearest(incidents: &[Incident], t: i64, fits: impl Fn(&Incident) -> bool) -> Option<usize> {
        (0..incidents.len()).filter(|i| fits(&incidents[*i])).min_by_key(|i| (t.abs_diff(incidents[*i].start()), incidents[*i].start()))
    }
    let in_window = |i: &Incident, t: i64| t.abs_diff(i.start()) <= PAIR_WINDOW as u64;

    for e in of(RestartPart::Shutdown) {
        match nearest(&incidents, e.time, |i| i.code41().is_some() && i.part(RestartPart::Shutdown).is_none() && in_window(i, e.time)) {
            Some(i) => incidents[i].parts.push((e, RestartPart::Shutdown)),
            None => incidents.push(Incident { parts: vec![(e, RestartPart::Shutdown)] }),
        }
    }
    // Those with a code first, so one without cannot take the place of one that belongs there.
    let code_of = |e: &Event| code1001(e).filter(|c| *c != 0);
    for e in of(RestartPart::BugCheck).filter(|e| code_of(e).is_some()).chain(of(RestartPart::BugCheck).filter(|e| code_of(e).is_none())) {
        let code = code_of(e);
        let free = |i: &Incident| i.part(RestartPart::BugCheck).is_none();
        let same_code = |i: &Incident| free(i) && code.is_some() && i.code41() == code;
        let to = nearest(&incidents, e.time, |i| same_code(i) && i.start() <= e.time)
            .or_else(|| nearest(&incidents, e.time, |i| same_code(i) && in_window(i, e.time)))
            .or_else(|| nearest(&incidents, e.time, |i| free(i) && code.is_none() && i.code41().is_some_and(|c| c != 0) && in_window(i, e.time)))
            .or_else(|| nearest(&incidents, e.time, |i| free(i) && i.code41().is_none() && in_window(i, e.time)));
        match to {
            Some(i) => incidents[i].parts.push((e, RestartPart::BugCheck)),
            None => incidents.push(Incident { parts: vec![(e, RestartPart::BugCheck)] }),
        }
    }
    incidents.iter().map(incident).collect()
}

/// The observation of one incident.
fn incident(inc: &Incident) -> Observation {
    let bugcheck = inc.part(RestartPart::BugCheck);
    let code41 = inc.code41().filter(|c| *c != 0);
    let power = inc.part(RestartPart::Unclean).and_then(|e| number(e.named("PowerButtonTimestamp")).ok().flatten()).unwrap_or(0);
    let (subject, severity) = if bugcheck.is_some() || code41.is_some() {
        // Where both have a code it is the same one: that is what paired them.
        let s = match bugcheck.and_then(code1001).or(code41) {
            Some(c) => format!("{BLUE_SCREEN} (stop code 0x{c:08x})"),
            None => BLUE_SCREEN.to_string(),
        };
        (s, Severity::Critical)
    } else if power != 0 {
        (POWER_BUTTON.to_string(), Severity::Warning)
    } else {
        (String::new(), Severity::Error)
    };
    let data = inc.parts.iter().flat_map(|(e, _)| event_data(e, &format!("{}.", e.id))).collect();
    let forgeable = inc.parts.iter().any(|(e, _)| row_for(e).is_some_and(Row::forgeable));
    Observation { rule: &UNEXPECTED_RESTART, subject, time: inc.start(), data, detail: None, severity: Some(severity), forgeable }
}

// ---------------------------------------------------------------------------------------------
// The read
// ---------------------------------------------------------------------------------------------

/// What the system call returned for one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raw {
    /// The XML of each event, newest first.
    pub events: Vec<String>,
    /// Events the call could not render (too large, an error for that one event).
    pub unrendered: u32,
    /// The read stopped at [`MAX_EVENTS`] with more events left.
    pub capped: bool,
    /// The read ended early after some events, which are kept.
    pub stopped: Option<Stop>,
}

/// Why a read ended early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The call failed.
    Error(ReadError),
    /// The read took longer than [`READ_LIMIT_MS`]; how many events had been read.
    TimeLimit { after: u32 },
}

/// The failure of a channel's read: the Windows error code, and how many events had been read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadError {
    pub code: u32,
    pub after: u32,
}

/// One answer of the system call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Batch {
    /// Events: the XML of each, or `None` for one that could not be rendered.
    Events(Vec<Option<String>>),
    /// No more events.
    End,
}

/// The system call, one batch at a time, and its clock.
pub trait Fetch {
    /// Up to `want` events, waiting at most `timeout_ms`; `Err` is a Windows error code.
    fn next(&mut self, want: usize, timeout_ms: u32) -> Result<Batch, u32>;
    /// Milliseconds since the read began.
    fn elapsed_ms(&self) -> u64;
}

/// Reads at most `max` events (rule 58): stops at the end, at the cap (then `capped` unless the
/// end is certain), at an error or at [`READ_LIMIT_MS`]. What was read before an error or the time
/// limit is kept; an error before the first event fails the read.
pub fn read_loop(f: &mut dyn Fetch, max: u32) -> Result<Raw, ReadError> {
    let mut raw = Raw { events: Vec::new(), unrendered: 0, capped: false, stopped: None };
    let mut seen: u32 = 0;
    loop {
        let left = READ_LIMIT_MS.saturating_sub(f.elapsed_ms());
        if left == 0 {
            if seen == 0 {
                return Err(ReadError { code: ERROR_TIMEOUT, after: 0 });
            }
            raw.stopped = Some(Stop::TimeLimit { after: seen });
            return Ok(raw);
        }
        let timeout = NEXT_TIMEOUT_MS.min(u32::try_from(left).unwrap_or(u32::MAX));
        if seen >= max {
            // One more look: only a certain end makes the read complete.
            raw.capped = match f.next(1, timeout) {
                Ok(Batch::Events(v)) => !v.is_empty(),
                Ok(Batch::End) => false,
                Err(_) => true,
            };
            return Ok(raw);
        }
        let want = BATCH.min((max - seen) as usize);
        match f.next(want, timeout) {
            Err(code) if seen == 0 => return Err(ReadError { code, after: 0 }),
            Err(code) => {
                raw.stopped = Some(Stop::Error(ReadError { code, after: seen }));
                return Ok(raw);
            }
            Ok(Batch::End) => return Ok(raw),
            Ok(Batch::Events(v)) if v.is_empty() => return Ok(raw),
            Ok(Batch::Events(v)) => {
                for x in v.into_iter().take(want) {
                    seen += 1;
                    match x {
                        Some(x) => raw.events.push(x),
                        None => raw.unrendered += 1,
                    }
                }
            }
        }
    }
}

/// `ERROR_ACCESS_DENIED`.
pub const ERROR_ACCESS_DENIED: u32 = 5;
/// `ERROR_TIMEOUT`: `EvtNext` waited [`NEXT_TIMEOUT_MS`] without an answer.
pub const ERROR_TIMEOUT: u32 = 1460;
/// `ERROR_EVT_CHANNEL_NOT_FOUND`.
pub const ERROR_EVT_CHANNEL_NOT_FOUND: u32 = 15007;
/// `ERROR_EVT_INVALID_QUERY`.
pub const ERROR_EVT_INVALID_QUERY: u32 = 15001;

/// The reason, in plain words, a read failed with `e` (rule 58).
pub fn reason(e: ReadError) -> String {
    let what = match e.code {
        ERROR_ACCESS_DENIED => "access denied (this account may not read this log)".to_string(),
        ERROR_TIMEOUT => "no answer from the Event Log service".to_string(),
        ERROR_EVT_CHANNEL_NOT_FOUND => "this log does not exist on this PC".to_string(),
        ERROR_EVT_INVALID_QUERY => "Windows did not accept the query".to_string(),
        c => format!("Windows error {c}"),
    };
    if e.after > 0 {
        format!("{what}, after {} had been read", super::counted(u64::from(e.after), "record", "records"))
    } else {
        what
    }
}

/// Why a read ended early, in plain words.
pub fn stop_reason(s: Stop) -> String {
    match s {
        Stop::Error(e) => reason(e),
        Stop::TimeLimit { after } => format!("stopped after {} seconds, when {} had been read", READ_LIMIT_MS / 1000, super::counted(u64::from(after), "record", "records")),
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
    let mut events = Vec::new();
    let mut skipped = raw.unrendered;
    let mut unjudged: u32 = 0;
    let mut back_to = None;
    for x in &raw.events {
        let event = decode(x);
        if let Ok(e) = &event {
            back_to = Some(e.time);
        }
        match event {
            Ok(e) if !e.channel.eq_ignore_ascii_case(channel.path()) => skipped = skipped.saturating_add(1),
            // The query filtered by time already; an event older than the range is left out here too.
            Ok(e) if e.time < oldest => {}
            Ok(e) => match row_for(&e) {
                Some(row) if judgeable(&e, row) => events.push(e),
                Some(_) => skipped = skipped.saturating_add(1),
                None if matches!(e.level, Some(1..=3)) => unjudged = unjudged.saturating_add(1),
                None => {}
            },
            Err(_) => skipped = skipped.saturating_add(1),
        }
    }
    let mut observations: Vec<Observation> = events.iter().filter_map(observe).collect();
    observations.extend(restart_incidents(&events.iter().collect::<Vec<_>>()));
    let examined = u32::try_from(raw.events.len()).unwrap_or(u32::MAX).saturating_add(raw.unrendered);
    SourceReport { source, state: SourceState::Readable, observations, examined, skipped, capped: raw.capped, unjudged, stopped: raw.stopped.map(stop_reason), by_design: false, scope: None, days, back_to: back_to.filter(|_| raw.capped || raw.stopped.is_some()) }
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
            report(self.channel, win::read(self.channel.path(), &query(DAYS), MAX_EVENTS), now, DAYS)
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
