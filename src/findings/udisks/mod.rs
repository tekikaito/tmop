//! Drive health on Linux (#343): what the service UDisks2 has read from the drives, asked as a normal
//! user. A drive itself answers only root; UDisks2 runs as root, asks each drive about every ten
//! minutes (a sleeping one is left asleep) and tells the figures to everybody.
//!
//! Split in two (#244): [`system`] (Linux only) asks over the system bus with `busctl`, a program of
//! systemd that prints the answer as JSON. [`drives`] and [`figures`] read the answers, [`judge_ata`]
//! and [`super::drives::judge`] judge them and [`report`] makes the source's report: all pure and
//! tested with made-up answers.
//!
//! Rule 272 (TESTING.md), what the figures say
//! (<https://storaged.org/doc/udisks2-api/latest/>, interfaces `NVMe.Controller` and `Drive.Ata`):
//!
//! - An NVMe drive is judged as on Windows (rule 96): the words of `SmartCriticalWarning` are its
//!   warning bits, and `SmartGetAttributes` has the spare, its threshold, the life used and the media
//!   errors. What cannot be a drive's answer is no reading (rule 97): a temperature outside
//!   [`KELVIN`], or spare, threshold and life used all 0. Media errors with every bit set are not read.
//! - A SATA drive, by what UDisks2 makes of its SMART data: error when the drive itself says that it is
//!   about to fail; warning when a value is at or below the limit its maker set for it, now; warning
//!   from the first bad sector on (replaced, or waiting to be).
//! - It is how the drive was when UDisks2 last read it, `MinutesSinceReading` ago. Figures older than
//!   [`OLD`], of a drive that sleeps or no longer answers, are judged, but the source is read in part.
//! - Some drives pack other counters into the number of bad sectors, so none above 65535 is said.
//!
//! Rule 273, what was not read:
//!
//! - No `busctl` is "not available on this system". No UDisks2 that runs (TMOP does not start it, as it
//!   wakes sleeping disks when it starts), a `busctl` without JSON (before systemd 240), no system bus, no right to ask, a
//!   failure or no answer within [`LIMIT`] is "not readable" with the reason.
//! - Each drive without figures is named with the reason, and the others are read all the same: SMART
//!   switched off or not there, nothing read by UDisks2 yet, an NVMe drive with a UDisks2 older than
//!   2.10, which does not read them, or a kind without such figures (USB sticks, SD cards, disks of a
//!   virtual machine). Optical and floppy drives and readers without a card are left out.
//! - A drive is named as the kernel names it ("sda"), with its model. Its serial number stands in the
//!   answer, in the drive's path too, and is dropped here.

#[cfg(target_os = "linux")]
mod system;

use super::drives::{self, Health, NoHealth, KELVIN, SOURCE};
use super::program::Printed;
use super::{clean, quoted, Observation, Rule, Severity, Source, SourceId, SourceReport, SourceState};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::time::Duration;

/// How long one answer may take.
pub const LIMIT: Duration = Duration::from_secs(10);
/// The age, in seconds, from which figures are old. UDisks2 renews them about every ten minutes.
pub const OLD: i64 = 86_400;
/// The most drives that are looked at.
pub const MAX_DRIVES: usize = 64;

const SERVICE: &str = "org.freedesktop.UDisks2";
const NVME: &str = "org.freedesktop.UDisks2.NVMe.Controller";

fn call(path: &str, rest: &[&str]) -> Vec<String> {
    // Nothing that is asked here needs a password; if it ever did, no window may ask for one. A UDisks2
    // that is not running is not started: it would wake every sleeping disk.
    ["--system", "--json=short", "--allow-interactive-authorization=no", "--auto-start=no", "call", SERVICE, path].iter().chain(rest).map(|s| s.to_string()).collect()
}

/// The arguments of `busctl` for everything UDisks2 knows.
pub fn list_arguments() -> Vec<String> {
    call("/org/freedesktop/UDisks2", &["org.freedesktop.DBus.ObjectManager", "GetManagedObjects"])
}

/// The arguments of `busctl` for the figures of the NVMe drive at `path`.
pub fn figures_arguments(path: &str) -> Vec<String> {
    call(path, &[NVME, "SmartGetAttributes", "a{sv}", "0"])
}

macro_rules! rule {
    ($name:ident, $id:literal, $sev:expr, $text:literal) => {
        pub static $name: Rule = Rule { id: $id, testing_rule: 272, severity: $sev, at_next_start: false, is_state: true, describe: |s, _| format!($text, s) };
    };
}

rule!(FAILING, "F-drive-failing", Severity::Error, "{} says that it is about to fail");
rule!(AT_LIMIT, "F-drive-value-at-limit", Severity::Warning, "{} has health values at the limit its maker set");
rule!(BAD_SECTORS, "F-drive-bad-sectors", Severity::Warning, "{} has bad sectors");

/// The rules for SATA drives.
pub static RULES: [&Rule; 3] = [&FAILING, &AT_LIMIT, &BAD_SECTORS];

/// What UDisks2 knows of the health of a SATA drive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ata {
    pub supported: bool,
    pub enabled: bool,
    /// When it was read, in seconds since 1970 UTC; 0 for never.
    pub updated: u64,
    pub failing: bool,
    /// Values at or below their limit now; `None` when unknown.
    pub at_limit: Option<u32>,
    pub bad_sectors: Option<u64>,
}

/// What UDisks2 knows of an NVMe drive without asking for its figures.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nvme {
    /// The object to ask for the figures. It holds the serial number.
    pub path: String,
    pub updated: u64,
    /// The critical warning bits.
    pub warning: u8,
    pub kelvin: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Nvme(Nvme),
    /// An NVMe drive of which this UDisks2 knows no health.
    NvmeUnread,
    Ata(Ata),
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// "sda"; "?" when it has no block device.
    pub name: String,
    pub model: String,
    pub kind: Kind,
}

/// The properties of one interface.
struct Properties<'a>(&'a Map<String, Value>);

impl<'a> Properties<'a> {
    fn of(interfaces: &'a Value, name: &str) -> Option<Self> {
        interfaces.get(name)?.as_object().map(Properties)
    }

    /// The value, which `busctl` puts in `{"type": ..., "data": ...}`.
    fn get(&self, name: &str) -> Option<&'a Value> {
        self.0.get(name)?.get("data")
    }

    fn text(&self, name: &str) -> &'a str {
        self.get(name).and_then(Value::as_str).unwrap_or("")
    }

    fn is(&self, name: &str) -> bool {
        self.get(name).and_then(Value::as_bool) == Some(true)
    }

    fn number(&self, name: &str) -> Option<u64> {
        self.get(name)?.as_u64()
    }

    fn words(&self, name: &str) -> impl Iterator<Item = &'a str> {
        self.get(name).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
    }
}

/// The name in a `Device` of a block device: "/dev/sda" as bytes with a NUL at the end.
fn block_name(block: &Properties) -> Option<String> {
    let bytes: Vec<u8> = block.get("Device")?.as_array()?.iter().map_while(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()).filter(|b| *b != 0)).collect();
    let name = std::str::from_utf8(&bytes).ok()?.strip_prefix("/dev/")?;
    is_kernel_name(name).then(|| name.to_string())
}

/// Whether `s` can be the kernel's name of a disk ("sda", "nvme0n1", "mmcblk0").
pub fn is_kernel_name(s: &str) -> bool {
    s.bytes().take_while(u8::is_ascii_lowercase).count() >= 2 && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A reserved bit of the critical warnings: alone it means nothing.
const UNKNOWN_WARNING: u8 = 1 << 6;

/// The bits of `SmartCriticalWarning`, as in the health log; a word that is not known is a reserved one.
fn warning_bits<'a>(words: impl Iterator<Item = &'a str>) -> u8 {
    const WORDS: [&str; 6] = ["spare", "temperature", "degraded", "readonly", "volatile_mem", "pmr_readonly"];
    words.map(|w| WORDS.iter().position(|k| *k == w).map_or(UNKNOWN_WARNING, |i| 1 << i)).fold(0, |a, b| a | b)
}

/// The data of an answer: `{"type": ..., "data": [<the answer>]}`.
fn data(reply: &str) -> Option<Value> {
    let mut all: Value = serde_json::from_str(reply).ok()?;
    Some(all.get_mut("data")?.as_array_mut()?.first_mut()?.take())
}

/// The drives in the answer to [`list_arguments`], by name; `None` when it is not such an answer.
pub fn drives(reply: &str) -> Option<Vec<Drive>> {
    const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
    let all = data(reply)?;
    let objects = all.as_object()?;
    // The whole disks (not their partitions) of each drive.
    let mut names: BTreeMap<&str, String> = BTreeMap::new();
    for o in objects.values().filter(|o| o.get("org.freedesktop.UDisks2.Partition").is_none()) {
        let Some(block) = Properties::of(o, "org.freedesktop.UDisks2.Block") else { continue };
        if let Some(name) = block_name(&block) {
            let first = names.entry(block.text("Drive")).or_insert_with(|| name.clone());
            if name < *first {
                *first = name;
            }
        }
    }
    let mut out = Vec::new();
    for (path, o) in objects {
        let Some(drive) = Properties::of(o, DRIVE) else { continue };
        let takes_discs = drive.words("MediaCompatibility").any(|m| m.starts_with("optical") || m.starts_with("floppy"));
        if takes_discs || (drive.is("MediaRemovable") && !drive.is("MediaAvailable")) {
            continue;
        }
        let name = names.get(path.as_str()).cloned().unwrap_or_else(|| "?".into());
        let small = |n: Option<u64>| n.and_then(|n| u32::try_from(n).ok());
        let kind = if let Some(p) = Properties::of(o, NVME) {
            Kind::Nvme(Nvme { path: path.clone(), updated: p.number("SmartUpdated").unwrap_or(0), warning: warning_bits(p.words("SmartCriticalWarning")), kelvin: p.number("SmartTemperature").and_then(|k| k.try_into().ok()).unwrap_or(0) })
        } else if name.starts_with("nvme") {
            Kind::NvmeUnread
        } else if let Some(p) = Properties::of(o, "org.freedesktop.UDisks2.Drive.Ata") {
            // -1 is "unknown" and no u64.
            Kind::Ata(Ata { supported: p.is("SmartSupported"), enabled: p.is("SmartEnabled"), updated: p.number("SmartUpdated").unwrap_or(0), failing: p.is("SmartFailing"), at_limit: small(p.number("SmartNumAttributesFailing")), bad_sectors: p.number("SmartNumBadSectors") })
        } else {
            Kind::Other
        };
        out.push(Drive { name, model: clean(drive.text("Model")), kind });
    }
    out.sort_by(|a, b| (&a.name, &a.model).cmp(&(&b.name, &b.model)));
    Some(out)
}

/// The health of an NVMe drive from the answer to [`figures_arguments`]; `None` when it is none (rule 272).
pub fn figures(d: &Nvme, reply: &str) -> Option<Health> {
    let all = data(reply)?;
    let p = Properties(all.as_object()?);
    let byte = |name| p.number(name).and_then(|n| u8::try_from(n).ok());
    let (spare, threshold, used) = (byte("avail_spare")?, byte("spare_thresh")?, byte("percent_used")?);
    let plausible = (d.kelvin == 0 || KELVIN.contains(&d.kelvin)) && [spare, threshold, used] != [0, 0, 0] && d.warning != UNKNOWN_WARNING;
    let pct = |v: u8| (v <= 100).then_some(v);
    plausible.then(|| Health { warning: d.warning, spare: pct(spare), spare_threshold: pct(threshold), used, media_errors: p.number("media_errors").filter(|n| *n != u64::MAX).map(u128::from) })
}

/// The rules a SATA drive meets, each with what was measured (rule 272).
pub fn judge_ata(a: &Ata) -> Vec<(&'static Rule, String)> {
    let mut out = Vec::new();
    if a.failing {
        out.push((&FAILING, String::new()));
    }
    if let Some(n) = a.at_limit.filter(|n| *n > 0) {
        out.push((&AT_LIMIT, if n == 1 { "1 value now".into() } else { format!("{n} values now") }));
    }
    if let Some(n) = a.bad_sectors.filter(|n| *n > 0) {
        out.push((&BAD_SECTORS, match n {
            1 => "1 sector replaced or waiting to be replaced".into(),
            2..=0xffff => format!("{n} sectors replaced or waiting to be replaced"),
            _ => String::new(),
        }));
    }
    out
}

/// Why no drive was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// There is no `busctl`.
    Missing,
    /// No UDisks2 runs: nothing went wrong.
    NoService,
    NotReadable(String),
}

/// The answer of a run of `busctl`, one line of JSON, or why there is none (rule 273).
pub fn answer(run: std::io::Result<Printed>) -> Result<String, Failure> {
    let not_readable = |why: String| Err(Failure::NotReadable(why));
    let p = match run {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Failure::Missing),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return not_readable("access denied".into()),
        Err(e) => return not_readable(format!("could not start busctl: {e}")),
    };
    let said = |s: &str| p.messages.contains(s);
    if p.timed_out || said("timed out") {
        return not_readable(format!("UDisks2 did not answer in {} s", LIMIT.as_secs()));
    }
    if p.code == Some(0) && !p.more {
        return p.lines.into_iter().next().ok_or_else(|| Failure::NotReadable("the reply could not be decoded".into()));
    }
    if said("unrecognized option") {
        return not_readable("the busctl of this system is too old (systemd 240 or newer is needed)".into());
    }
    if said("Failed to connect to") || said("Failed to set address") {
        return not_readable("the system bus (D-Bus) could not be reached".into());
    }
    // The words of dbus-daemon ("Name ... does not exist") and dbus-broker for a name nobody has.
    if ["does not exist", "was not provided by any .service files", "not activatable", "does not have an owner"].iter().any(|s| said(s)) {
        return Err(Failure::NoService);
    }
    if said("Access denied") || said("Permission denied") {
        return not_readable("access denied".into());
    }
    not_readable(p.code.filter(|_| !p.more).map_or("the read failed".into(), |c| format!("busctl ended with error {c}")))
}

/// Asks for the drives and then each NVMe drive for its figures; `ask` runs `busctl`.
pub fn read_all(now: i64, mut ask: impl FnMut(Vec<String>) -> Result<String, Failure>) -> SourceReport {
    let listed = ask(list_arguments()).and_then(|reply| drives(&reply).ok_or_else(|| Failure::NotReadable("the reply could not be decoded".into())));
    let listed = match listed {
        Ok(l) => l,
        Err(Failure::Missing) => return SourceReport::without(SOURCE, SourceState::NotAvailable, 0),
        Err(Failure::NoService) => return SourceReport { by_design: true, ..SourceReport::without(SOURCE, SourceState::NotReadable("it needs the service UDisks2, which is not running".into()), 0) },
        Err(Failure::NotReadable(why)) => return SourceReport::without(SOURCE, SourceState::NotReadable(why), 0),
    };
    let more = listed.len() > MAX_DRIVES;
    let mut read: Vec<(Drive, Option<Result<Health, NoHealth>>)> = Vec::new();
    // Once UDisks2 did not answer in time, the other drives are not waited for as well.
    let mut silent = None;
    for d in listed.into_iter().take(MAX_DRIVES) {
        let health = match &d.kind {
            Kind::Nvme(n) if n.updated > 0 => Some(match &silent {
                Some(why) => Err(NoHealth::Failed(String::clone(why))),
                None => match ask(figures_arguments(&n.path)) {
                    Ok(reply) => figures(n, &reply).ok_or_else(|| NoHealth::Failed("no reading (the drive's answer is not plausible)".into())),
                    Err(Failure::NotReadable(why)) => {
                        if why.starts_with("UDisks2 did not answer") {
                            silent = Some(why.clone());
                        }
                        Err(NoHealth::Failed(why))
                    }
                    Err(_) => Err(NoHealth::Failed("the read failed".into())),
                },
            }),
            _ => None,
        };
        read.push((d, health));
    }
    SourceReport { capped: more, ..report(&read, now) }
}

/// The report from the drives, each NVMe drive with its health or why there is none. Pure.
pub fn report(read: &[(Drive, Option<Result<Health, NoHealth>>)], now: i64) -> SourceReport {
    let mut r = SourceReport::without(SOURCE, SourceState::Readable, 0);
    let mut missing: BTreeMap<NoHealth, Vec<&str>> = BTreeMap::new();
    for (d, health) in read {
        let mut lacks = |why: NoHealth| missing.entry(why).or_default().push(&d.name);
        let never = || NoHealth::Failed("UDisks2 has not read the health yet".into());
        let (found, mut data, updated) = match (&d.kind, health) {
            (Kind::Nvme(n), _) if n.updated == 0 => {
                lacks(never());
                continue;
            }
            (Kind::Nvme(n), Some(Ok(h))) => {
                drives::not_read(h).for_each(&mut lacks);
                (drives::judge(h), drives::evidence(h), n.updated)
            }
            (Kind::Nvme(_), Some(Err(why))) => {
                lacks(why.clone());
                continue;
            }
            (Kind::Nvme(_), None) => {
                lacks(NoHealth::Failed("the drive was not asked".into()));
                continue;
            }
            (Kind::NvmeUnread, _) => {
                lacks(NoHealth::NotSupported("reading an NVMe drive needs UDisks2 2.10 or newer"));
                continue;
            }
            (Kind::Other, _) => {
                lacks(NoHealth::NotSupported("TMOP cannot read the health of this kind of drive"));
                continue;
            }
            (Kind::Ata(a), _) if !a.supported => {
                lacks(NoHealth::NotSupported("the drive or its driver does not give its health"));
                continue;
            }
            (Kind::Ata(a), _) if !a.enabled => {
                lacks(NoHealth::NotSupported("the health check of the drive (SMART) is switched off"));
                continue;
            }
            (Kind::Ata(a), _) if a.updated == 0 => {
                lacks(never());
                continue;
            }
            (Kind::Ata(a), _) => {
                if a.at_limit.is_none() || a.bad_sectors.is_none() {
                    lacks(NoHealth::Failed("some health values could not be read".into()));
                }
                let figure = |n: Option<u64>| n.map_or("not readable".to_string(), |n| n.to_string());
                (judge_ata(a), vec![("ValuesAtLimit".to_string(), figure(a.at_limit.map(u64::from))), ("BadSectors".into(), figure(a.bad_sectors))], a.updated)
            }
        };
        r.examined = r.examined.saturating_add(1);
        if let Some(age) = i64::try_from(updated).ok().and_then(|t| now.checked_sub(t)).filter(|a| *a >= 0) {
            if age >= OLD {
                missing.entry(NoHealth::Failed("the figures are more than a day old (the drive sleeps or does not answer)".into())).or_default().push(&d.name);
            }
            data.push(("MinutesSinceReading".into(), (age / 60).to_string()));
        }
        let model = if d.model.is_empty() { String::new() } else { format!(" ({})", quoted(&d.model)) };
        let subject = format!("Disk {}{model}", d.name);
        r.observations.extend(found.into_iter().map(|(rule, detail)| Observation { rule, subject: subject.clone(), time: now, data: data.clone(), detail: (!detail.is_empty()).then(|| format!(": {detail}")), severity: None, forgeable: false }));
    }
    drives::with_missing(r, &missing, "UDisks2 listed no drive")
}

/// Drive health as a [`Source`] on Linux.
pub struct DriveHealth;

impl Source for DriveHealth {
    fn id(&self) -> SourceId {
        SOURCE
    }

    fn read(&self, now: i64) -> SourceReport {
        #[cfg(target_os = "linux")]
        {
            read_all(now, system::ask)
        }
        #[cfg(not(target_os = "linux"))]
        {
            read_all(now, |_| Err(Failure::Missing))
        }
    }
}

#[cfg(test)]
mod tests;
