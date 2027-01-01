//! Drive health (#337): what NVMe drives report about their own wear and errors, read as a normal
//! user.
//!
//! Split in two (#244): the system calls ([`win`], Windows only) ask each `\\.\PhysicalDriveN`,
//! opened without read or write access as for the drive temperature
//! ([`crate::metrics::drive_temp`]), for its description and, where it is an NVMe drive, for the
//! SMART / Health Information log. [`decode_descriptor`], [`log_of`], [`Health::decode`],
//! [`judge`] and [`report`] decide everything from the bytes and are tested with made-up ones.
//!
//! Rule 96 (TESTING.md), what the log says
//! (<https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_health_info_log>, and the
//! NVMe specification 1.4c, section 5.14.1.2, for the warning bits):
//!
//! - The log is 512 bytes: critical warning at 0, temperature in kelvins at 1, available spare at 3,
//!   its threshold at 4, percentage used at 5, media errors at 160 (128 bits, little endian).
//! - Error: the available spare is below the drive's own threshold (or the drive says so in
//!   warning bit 0); any other critical warning bit is set (temperature outside the drive's
//!   limits, reliability degraded, read-only, backup of the volatile memory failed, persistent
//!   memory read-only or unreliable).
//! - Warning: more than 0 media errors, the times the drive could not recover data, over its life.
//! - Warning from [`WORN_PCT`] % of the rated life used, error from [`WORN_OUT_PCT`] %. The drive
//!   maker's estimate: a drive past 100 % can go on working, which the text says.
//! - It is how the drive is at the time of the read, not something that was recorded then.
//!
//! Rule 97, what was not read:
//!
//! - Only NVMe drives, and drives behind a RAID driver that answers the same question, are read.
//!   For a SATA or ATA drive the source says that TMOP does not read its health yet, for any other
//!   kind (USB, SD, a storage pool) that TMOP cannot read it. The other drives are read all the
//!   same, and the source is read in part, with each drive's number and the reason. A mounted disk
//!   image is no drive and is left out.
//! - A RAID or vendor driver can answer with something else. A reply that does not repeat the
//!   question (NVMe, log page, health log, 512 bytes) is no reading, and neither is a log that
//!   cannot be one ([`plausible`]): a temperature outside [`KELVIN`] and not 0 (0 is one the drive
//!   does not report), only reserved warning bits, spare, threshold and used all 0 (which includes
//!   an empty log), or every counter filled with one byte that is not 0. With other warning bits a
//!   reserved one is "an unknown warning bit". Media errors filled with one byte that is not 0 are
//!   not read, and the source is read in part. A spare or threshold above 100 is not a percentage: that figure is not
//!   read either.
//! - One drive that does not answer holds up the others: then no drive is read, and the source says
//!   that it was one of them.
//! - Every drive Windows has a name for (`PhysicalDriveN`) is asked, whatever its number.
//! - No drive read, or none found, is "not readable" with the reasons, never "nothing found".
//! - The drive's serial number and firmware version, which stand in the same reply as its model,
//!   are not decoded. The model is cleaned and quoted by the core.

#[cfg(windows)]
mod win;

use super::{clean, quoted, Asked, Observation, Rule, Severity, Source, SourceId, SourceReport, SourceState};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

/// Per cent of the rated life used from which a drive counts as worn (a warning).
pub const WORN_PCT: u8 = 90;
/// Per cent of the rated life used from which it is used up (an error).
pub const WORN_OUT_PCT: u8 = 100;
/// The length of the health log.
pub const LOG: usize = 512;
/// The temperatures a drive can report, in kelvins: -50 to 150 degrees Celsius.
pub const KELVIN: std::ops::RangeInclusive<u16> = 223..=423;

pub const SOURCE: SourceId = SourceId { id: "drive-health", name: "Drive health" };

/// The words of the time limit ([`super::Timed`]): the drives are asked one after the other.
pub const HANGS: (&str, &str) = ("one drive", ", and the others were not read because of it");

/// A read of the drives is still running, by whichever way it was asked for.
pub(super) static RUNNING: AtomicBool = AtomicBool::new(false);

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// How a drive is attached (`STORAGE_BUS_TYPE`), as far as it matters here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Nvme,
    /// Behind a RAID driver, which may pass the question on.
    Raid,
    /// ATA or SATA.
    Sata,
    /// A mounted disk image (`BusTypeFileBackedVirtual`).
    Image,
    Other,
}

impl Bus {
    /// Whether the drive is asked for its NVMe health log.
    pub fn asked(self) -> bool {
        matches!(self, Bus::Nvme | Bus::Raid)
    }
}

/// What a drive is: its bus and its model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    pub bus: Bus,
    pub model: String,
}

/// The bus and the model from a `STORAGE_DEVICE_DESCRIPTOR`: the offset of the product id at 16, the
/// bus type at 28. The serial number and the firmware version are not decoded.
pub fn decode_descriptor(b: &[u8]) -> Option<Description> {
    let bus = match u32_at(b, 28)? {
        17 => Bus::Nvme,
        8 => Bus::Raid,
        3 | 11 => Bus::Sata,
        15 => Bus::Image,
        _ => Bus::Other,
    };
    // An offset of 0 means that there is none; the strings follow the fixed part.
    let model = u32_at(b, 16)
        .map(|o| o as usize)
        .filter(|o| *o >= 36)
        .and_then(|o| b.get(o..))
        .map(|s| s.split(|c| *c == 0).next().unwrap_or(&[]))
        .map(|s| clean(&String::from_utf8_lossy(&s[..s.len().min(256)])))
        .unwrap_or_default();
    Some(Description { bus, model })
}

/// The `STORAGE_PROPERTY_QUERY` for the health log: property `StorageDeviceProtocolSpecificProperty`
/// (50), standard query, then a `STORAGE_PROTOCOL_SPECIFIC_DATA`: NVMe (3), log page (2), page
/// 2 (health), offset 0, the data right after the 40-byte structure, 512 bytes.
pub fn health_query() -> [u8; 48] {
    let mut q = [0u8; 48];
    for (i, v) in [50u32, 0, 3, 2, 2, 0, 40, LOG as u32].into_iter().enumerate() {
        q[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    q
}

/// The log inside the reply, a `STORAGE_PROTOCOL_DATA_DESCRIPTOR`: version and size (each 48), then
/// the structure of the query with the data's offset (from byte 8, at 24) and length (at 28).
pub fn log_of(reply: &[u8]) -> Option<&[u8]> {
    const START: usize = 8;
    const PART: usize = 40;
    if u32_at(reply, 0)? as usize != START + PART || u32_at(reply, 4)? as usize != START + PART {
        return None;
    }
    // The driver repeats what it answers: NVMe, log page, health log.
    if [u32_at(reply, 8)?, u32_at(reply, 12)?, u32_at(reply, 16)?] != [3, 2, 2] {
        return None;
    }
    let offset = u32_at(reply, 24)? as usize;
    let len = u32_at(reply, 28)? as usize;
    if offset < PART || len != LOG {
        return None;
    }
    let from = START.checked_add(offset)?;
    reply.get(from..from.checked_add(LOG)?)
}

/// The figures of a health log (rule 96).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Health {
    /// The critical warning bits.
    pub warning: u8,
    /// Per cent of the spare left; `None` when it is no percentage.
    pub spare: Option<u8>,
    pub spare_threshold: Option<u8>,
    /// Per cent of the rated life used; 255 stands for 255 or more.
    pub used: u8,
    /// `None` when the counter cannot be one.
    pub media_errors: Option<u128>,
}

/// The warning bits without a meaning in the specification.
const RESERVED: u8 = 0b1100_0000;

/// A counter filled with one byte that is not 0, which no drive counts up to.
fn filled(c: &[u8; 16]) -> bool {
    c[0] != 0 && c.iter().all(|x| *x == c[0])
}

/// Whether 512 bytes can be a drive's health log (rule 97).
fn plausible(b: &[u8]) -> bool {
    let kelvin = u16::from_le_bytes([b[1], b[2]]);
    // From the data read (32) to the number of error log entries (176): 128 bits each.
    let all_filled = b[32..192].as_chunks::<16>().0.iter().all(filled);
    let only_reserved = b[0] & RESERVED != 0 && b[0] & !RESERVED == 0;
    (kelvin == 0 || KELVIN.contains(&kelvin)) && !only_reserved && b[3..6] != [0, 0, 0] && !all_filled
}

impl Health {
    /// Decodes the 512 bytes; `None` for a shorter log or one that cannot be a drive's.
    pub fn decode(b: &[u8]) -> Option<Health> {
        let b = b.get(..LOG)?;
        if !plausible(b) {
            return None;
        }
        let media: [u8; 16] = b[160..176].try_into().ok()?;
        let pct = |v: u8| (v <= 100).then_some(v);
        Some(Health { warning: b[0], spare: pct(b[3]), spare_threshold: pct(b[4]), used: b[5], media_errors: (!filled(&media)).then(|| u128::from_le_bytes(media)) })
    }

    /// Whether the spare could be compared with its threshold.
    pub fn spare_read(&self) -> bool {
        self.spare.is_some() && self.spare_threshold.is_some()
    }
}

macro_rules! rule {
    ($name:ident, $id:literal, $sev:expr, $text:literal) => {
        pub static $name: Rule = Rule { id: $id, testing_rule: 96, severity: $sev, at_next_start: false, is_state: true, describe: |s, _| format!($text, s) };
    };
}

rule!(CRITICAL_WARNING, "F-drive-critical-warning", Severity::Error, "{} reports a critical warning");
rule!(SPARE_LOW, "F-drive-spare-low", Severity::Error, "{} has too little spare left");
rule!(MEDIA_ERRORS, "F-drive-media-errors", Severity::Warning, "{} could not recover data at times");
rule!(WORN, "F-drive-worn", Severity::Warning, "{} is near the end of its rated life");
rule!(WORN_OUT, "F-drive-worn-out", Severity::Error, "{} has used up its rated life");

/// The critical warning bits other than bit 0 (the spare), in words.
pub fn warnings(bits: u8) -> Vec<&'static str> {
    const WORDS: [&str; 5] = ["its temperature is outside its limits", "its reliability is degraded", "it is read-only now", "the backup of its volatile memory failed", "its persistent memory is read-only or unreliable"];
    let set = (1..).zip(WORDS).filter(|(bit, _)| bits & (1 << bit) != 0).map(|(_, w)| w);
    let unknown = (bits & RESERVED != 0).then_some("an unknown warning bit is set");
    set.chain(unknown).collect()
}

/// The rules a health log meets, each with what was measured (rule 96).
pub fn judge(h: &Health) -> Vec<(&'static Rule, String)> {
    let mut out = Vec::new();
    if h.warning & !(1 | RESERVED) != 0 {
        out.push((&CRITICAL_WARNING, warnings(h.warning).join("; ")));
    }
    match (h.spare, h.spare_threshold) {
        (Some(s), Some(t)) if s < t => out.push((&SPARE_LOW, format!("{s} %, and the drive's own limit is {t} %"))),
        _ if h.warning & 1 != 0 => out.push((&SPARE_LOW, "the drive says it is below its own limit".into())),
        _ => {}
    }
    if let Some(n) = h.media_errors.filter(|n| *n > 0) {
        out.push((&MEDIA_ERRORS, if n == 1 { "1 media error so far, over the drive's life".into() } else { format!("{n} media errors so far, over the drive's life") }));
    }
    let used = if h.used == u8::MAX { "255 % or more".to_string() } else { format!("{} %", h.used) };
    if h.used >= WORN_OUT_PCT {
        out.push((&WORN_OUT, format!("{used} used by the maker's estimate; it may go on working")));
    } else if h.used >= WORN_PCT {
        out.push((&WORN, format!("{used} used by the maker's estimate")));
    }
    out
}

/// One drive as the system calls returned it; the errors are Windows error codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawDrive {
    pub number: u32,
    /// The `STORAGE_DEVICE_DESCRIPTOR`.
    pub descriptor: Result<Vec<u8>, u32>,
    /// The reply to [`health_query`]; `None` when the drive was not asked ([`Bus::asked`]).
    pub health: Option<Result<Vec<u8>, u32>>,
}

/// The reason, in plain words, a drive did not answer.
pub fn reason(code: u32) -> String {
    match code {
        5 => "access denied".into(),
        // ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED, ERROR_INVALID_PARAMETER.
        1 | 50 | 87 => "the drive or its driver does not give its health".into(),
        c => format!("Windows error {c}"),
    }
}

/// Why a drive's health was not read.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NoHealth {
    /// It did not answer, or not usably.
    Failed(String),
    /// A kind of drive TMOP does not read; nothing went wrong.
    NotSupported(&'static str),
}

impl NoHealth {
    pub fn text(&self) -> &str {
        match self {
            NoHealth::Failed(why) => why,
            NoHealth::NotSupported(why) => why,
        }
    }
}

/// The numbers of the drives among the names Windows has for devices (`QueryDosDeviceW`: each with
/// a NUL after it), in order.
pub fn drive_numbers(names: &[u16]) -> Vec<u32> {
    let mut out: Vec<u32> = names.split(|c| *c == 0).filter_map(|n| String::from_utf16_lossy(n).strip_prefix("PhysicalDrive")?.parse().ok()).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Asks each drive for its description and, where it may be an NVMe drive, for its health log.
/// `ask` sends a query to a drive for at most so many bytes. A drive that is gone is left out.
pub fn ask_all(numbers: &[u32], mut ask: impl FnMut(u32, &[u8], usize) -> Result<Vec<u8>, u32>) -> Vec<RawDrive> {
    /// `ERROR_FILE_NOT_FOUND` and `ERROR_PATH_NOT_FOUND`.
    const GONE: [u32; 2] = [2, 3];
    let mut out = Vec::new();
    for &number in numbers {
        // StorageDeviceProperty (0), PropertyStandardQuery (0) and the padded extra byte.
        let descriptor = ask(number, &[0u8; 12], 1024);
        if descriptor.as_ref().is_err_and(|c| GONE.contains(c)) {
            continue;
        }
        let asked = descriptor.as_ref().ok().and_then(|b| decode_descriptor(b)).is_some_and(|d| d.bus.asked());
        let health = asked.then(|| ask(number, &health_query(), 48 + LOG));
        out.push(RawDrive { number, descriptor, health });
    }
    out
}

/// What one drive gave: `Ok(None)` for a disk image, which is no drive; else its name and health,
/// or why there is none (rule 97).
pub fn read_drive(d: &RawDrive) -> Result<Option<(String, Health)>, NoHealth> {
    let failed = |why: &str| NoHealth::Failed(why.into());
    let code = |c: &u32| NoHealth::Failed(reason(*c));
    let bytes = d.descriptor.as_ref().map_err(code)?;
    let what = decode_descriptor(bytes).ok_or_else(|| failed("the reply could not be decoded"))?;
    match what.bus {
        Bus::Image => return Ok(None),
        Bus::Sata => return Err(NoHealth::NotSupported("TMOP does not read the health of SATA drives yet")),
        Bus::Other => return Err(NoHealth::NotSupported("TMOP cannot read the health of this kind of drive")),
        Bus::Nvme | Bus::Raid => {}
    }
    let reply = d.health.as_ref().ok_or_else(|| failed("the drive was not asked"))?.as_ref().map_err(code)?;
    let health = log_of(reply).and_then(Health::decode).ok_or_else(|| failed("no reading (the drive's answer is not plausible)"))?;
    let mut name = format!("Disk {}", d.number);
    if !what.model.is_empty() {
        name.push_str(&format!(" ({})", quoted(&what.model)));
    }
    Ok(Some((name, health)))
}

/// One drive for a list of all of them (rule 118): what it is, as far as it could be read, and its
/// health or why there is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveState {
    pub number: u32,
    /// `None` when the drive did not say what it is.
    pub what: Option<Description>,
    pub health: Result<Health, NoHealth>,
}

/// Every drive of `drives`, disk images left out, judged as [`report`] judges them.
pub fn states(drives: &[RawDrive]) -> Vec<DriveState> {
    drives
        .iter()
        .filter_map(|d| {
            let health = match read_drive(d) {
                Ok(None) => return None,
                Ok(Some((_, h))) => Ok(h),
                Err(why) => Err(why),
            };
            Some(DriveState { number: d.number, what: d.descriptor.as_ref().ok().and_then(|b| decode_descriptor(b)), health })
        })
        .collect()
}

/// Asks the drives, with the time limit of the Findings page.
pub fn ask() -> Asked<Vec<RawDrive>> {
    #[cfg(windows)]
    {
        Asked::of(HANGS, &RUNNING, win::read)
    }
    #[cfg(not(windows))]
    {
        Asked::NotAvailable
    }
}

/// The source's report from what the calls returned, or the error of the list of drives (rules 96,
/// 97). Pure.
pub fn report(drives: Result<&[RawDrive], u32>, now: i64) -> SourceReport {
    let drives = match drives {
        Ok(d) => d,
        Err(c) => return SourceReport::without(SOURCE, SourceState::NotReadable(format!("the drives could not be listed, {}", reason(c))), 0),
    };
    let mut r = SourceReport::without(SOURCE, SourceState::Readable, 0);
    // The reasons, each with the numbers of its drives.
    let mut missing: BTreeMap<NoHealth, Vec<u32>> = BTreeMap::new();
    for d in drives {
        match read_drive(d) {
            Ok(None) => {}
            Err(why) => missing.entry(why).or_default().push(d.number),
            Ok(Some((name, h))) => {
                r.examined = r.examined.saturating_add(1);
                not_read(&h).for_each(|why| missing.entry(why).or_default().push(d.number));
                let data = evidence(&h);
                r.observations.extend(judge(&h).into_iter().map(|(rule, detail)| Observation { rule, subject: name.clone(), time: now, data: data.clone(), detail: Some(format!(": {detail}")), severity: None, forgeable: false }));
            }
        }
    }
    with_missing(r, &missing, "Windows listed no drive")
}

/// The figures of a health log that could not be read.
pub(super) fn not_read(h: &Health) -> impl Iterator<Item = NoHealth> {
    let spare = (!h.spare_read()).then_some("its available spare could not be read");
    let media = h.media_errors.is_none().then_some("its media errors could not be read");
    spare.into_iter().chain(media).map(|why| NoHealth::Failed(why.into()))
}

/// The figures of a health log as the data of a finding.
pub(super) fn evidence(h: &Health) -> Vec<(String, String)> {
    let spare = |v: Option<u8>| v.map_or("not readable".to_string(), |v| v.to_string());
    vec![
        ("CriticalWarning".to_string(), format!("0x{:02x}", h.warning)),
        ("AvailableSparePercent".into(), spare(h.spare)),
        ("AvailableSpareThresholdPercent".into(), spare(h.spare_threshold)),
        ("PercentageUsed".into(), h.used.to_string()),
        ("MediaErrors".into(), h.media_errors.map_or("not readable".into(), |n| n.to_string())),
    ]
}

/// The report `r` of the drives that were read, with the reasons for the others, each with the names or
/// numbers of its drives. `none`: what is said when there is no drive at all.
pub(super) fn with_missing(mut r: SourceReport, missing: &BTreeMap<NoHealth, Vec<impl ToString>>, none: &str) -> SourceReport {
    let why = missing
        .iter()
        .map(|(why, n)| format!("{} {}: {}", if n.len() == 1 { "Disk" } else { "Disks" }, n.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "), why.text()))
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    // Nothing went wrong when all that is missing are kinds of drives TMOP does not read.
    let by_design = !missing.is_empty() && missing.keys().all(|w| matches!(w, NoHealth::NotSupported(_)));
    if r.examined == 0 {
        let why = if missing.is_empty() { none.to_string() } else { why };
        return SourceReport { by_design, ..SourceReport::without(SOURCE, SourceState::NotReadable(why), 0) };
    }
    r.by_design = by_design;
    r.stopped = (!missing.is_empty()).then_some(why);
    r
}

/// Drive health as a [`Source`].
pub struct DriveHealth;

impl Source for DriveHealth {
    fn id(&self) -> SourceId {
        SOURCE
    }

    fn read(&self, now: i64) -> SourceReport {
        #[cfg(windows)]
        {
            report(win::read().as_deref().map_err(|c| *c), now)
        }
        #[cfg(not(windows))]
        {
            let _ = now;
            SourceReport::without(SOURCE, SourceState::NotAvailable, 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::Report;

    const NOW: i64 = 1_798_135_320;
    const NVME: u32 = 17;
    const SATA: u32 = 11;

    /// A made-up log of a healthy drive.
    fn log() -> Vec<u8> {
        let mut b = vec![0u8; LOG];
        b[1..3].copy_from_slice(&310u16.to_le_bytes());
        b[3] = 100;
        b[4] = 10;
        b[5] = 3;
        b
    }

    fn with(changes: &[(usize, u8)]) -> Vec<u8> {
        let mut b = log();
        for (at, v) in changes {
            b[*at] = *v;
        }
        b
    }

    fn reply(log: &[u8]) -> Vec<u8> {
        let mut r = Vec::new();
        for v in [48u32, 48, 3, 2, 2, 0, 40, log.len() as u32, 0, 0, 0, 0] {
            r.extend(v.to_le_bytes());
        }
        r.extend(log);
        r
    }

    fn descriptor(bus: u32, model: &str) -> Vec<u8> {
        let mut b = vec![0u8; 40];
        b[16..20].copy_from_slice(&40u32.to_le_bytes());
        b[28..32].copy_from_slice(&bus.to_le_bytes());
        b.extend(model.as_bytes());
        b.push(0);
        let serial = b.len() as u32;
        b[24..28].copy_from_slice(&serial.to_le_bytes());
        b.extend(b"MADE-UP-SERIAL\0");
        b
    }

    fn nvme(number: u32, log: &[u8]) -> RawDrive {
        RawDrive { number, descriptor: Ok(descriptor(NVME, "Example Drive 1000")), health: Some(Ok(reply(log))) }
    }

    fn other(number: u32, bus: u32) -> RawDrive {
        RawDrive { number, descriptor: Ok(descriptor(bus, "Example Disk")), health: None }
    }

    fn read(d: &[RawDrive]) -> Report {
        Report::build(vec![report(Ok(d), NOW)], NOW)
    }

    fn rules(changes: &[(usize, u8)]) -> Vec<(&'static str, Severity)> {
        judge(&Health::decode(&with(changes)).unwrap()).iter().map(|(r, _)| (r.id, r.severity)).collect()
    }

    /// Every field at its documented offset: each byte alone, so a wrong offset or order fails.
    #[test]
    fn every_field_is_at_its_offset() {
        let mut b: Vec<u8> = (0..LOG).map(|i| (i * 7 + 13) as u8).collect();
        b[0] = 0b1010;
        b[1..3].copy_from_slice(&310u16.to_le_bytes());
        b[3] = 71;
        b[4] = 12;
        b[5] = 34;
        for (i, x) in b[160..176].iter_mut().enumerate() {
            *x = i as u8 + 1;
        }
        assert_eq!(Health::decode(&b), Some(Health { warning: 0b1010, spare: Some(71), spare_threshold: Some(12), used: 34, media_errors: Some(0x100f_0e0d_0c0b_0a09_0807_0605_0403_0201) }));
    }

    #[test]
    fn a_log_that_is_short_or_empty_is_no_reading() {
        for n in 0..LOG {
            assert_eq!(Health::decode(&log()[..n]), None, "{n} bytes");
        }
        assert_eq!(Health::decode(&[0; LOG]), None, "all zero is not a healthy drive");
        assert_eq!(Health::decode(&[0xFF; LOG]), None);
        assert!(Health::decode(&log()).is_some());
    }

    /// What a driver fills in for itself is no reading, and real logs, new and worn, are.
    #[test]
    fn a_log_that_cannot_be_one_is_no_reading() {
        let ok = |b: &[u8]| Health::decode(b).is_some();
        let kelvin = |k: u16| with(&[(1, k.to_le_bytes()[0]), (2, k.to_le_bytes()[1])]);
        assert!(!ok(&[0x20; LOG]), "the review's case");
        let mut only_temperature = vec![0u8; LOG];
        only_temperature[1..3].copy_from_slice(&310u16.to_le_bytes());
        assert!(!ok(&only_temperature));
        assert_eq!([0, 222, 223, 423, 424, 0x2020].map(|k| ok(&kelvin(k))), [true, false, true, true, false, false], "0 is not reported");
        assert!(!ok(&with(&[(0, 0x40)])) && !ok(&with(&[(0, 0x80)])) && ok(&with(&[(0, 0x3f)])) && ok(&with(&[(0, 0x44)])), "only reserved bits");
        assert!(ok(&with(&[(3, 0), (4, 0)])) && ok(&with(&[(3, 0), (4, 0), (5, 100)])) && !ok(&with(&[(3, 0), (4, 0), (5, 0)])));
        for at in (32..192).step_by(16) {
            let fill = |v: u8, n: usize| with(&(at..at + n).map(|i| (i, v)).collect::<Vec<_>>());
            // One such counter does not lose the log; only the media errors are not read.
            for v in [0x20, 0xFF] {
                assert_eq!(Health::decode(&fill(v, 16)).unwrap().media_errors, (at != 160).then_some(0), "the counter at {at}");
            }
            assert!(Health::decode(&fill(0x20, 15)).unwrap().media_errors.is_some(), "a large number is not refused");
        }
        assert!(!ok(&with(&(32..192).map(|i| (i, 0x20)).collect::<Vec<_>>())), "every counter filled");
        // A new drive: nothing written yet. A worn one: no spare left, far past its rated life.
        assert!(ok(&with(&[(5, 0)])));
        let worn = with(&[(0, 0x0d), (3, 0), (5, 255), (32, 0x20), (33, 0x4e), (128, 0x60), (160, 9)]);
        assert_eq!(judge(&Health::decode(&worn).unwrap()).len(), 4);
        let r = read(&[nvme(0, &[0x20; LOG])]);
        assert!(r.findings.is_empty());
    }

    /// What the drive does say is not lost with what it does not.
    #[test]
    fn a_log_with_a_gap_keeps_the_rest() {
        let ids = |r: &Report| r.findings.iter().map(|f| f.rule).collect::<Vec<_>>();
        let r = read(&[nvme(0, &with(&[(1, 0), (2, 0), (5, 101), (160, 9)]))]);
        assert_eq!(ids(&r), ["F-drive-worn-out", "F-drive-media-errors"], "no temperature");
        let r = read(&[nvme(0, &with(&[(0, 0x84)]))]);
        assert!(r.findings[0].text.ends_with("reports a critical warning: its reliability is degraded; an unknown warning bit is set"));
        assert_eq!(rules(&[(0, 0x41), (3, 5)]), [("F-drive-spare-low", Severity::Error)], "the unknown bit alone is no finding");
        let filled: Vec<(usize, u8)> = (160..176).map(|i| (i, 0xFF)).chain([(5, 101)]).collect();
        let r = read(&[nvme(0, &with(&filled))]);
        assert_eq!(ids(&r), ["F-drive-worn-out"]);
        assert_eq!(r.sources[0].stopped.as_deref(), Some("Disk 0: its media errors could not be read"));
        assert_eq!(r.findings[0].data[4].1, "not readable");
    }

    #[test]
    fn every_drive_with_a_name_is_asked() {
        let names: Vec<u16> = "C:\0PhysicalDrive40\0PhysicalDrive0\0PhysicalDriveX\0MyPhysicalDrive7\0PhysicalDrive0\0PhysicalDrive3\0\0".encode_utf16().collect();
        let numbers = drive_numbers(&names);
        assert_eq!(numbers, [0, 3, 40]);
        assert!(drive_numbers(&[]).is_empty());
        let mut asked = Vec::new();
        let raw = ask_all(&[0, 3, 5, 7, 40], |n, q, size| {
            asked.push((n, q.len(), size));
            match (n, q.len()) {
                (0, 12) => Ok(descriptor(NVME, "Example")),
                (0, _) => Ok(reply(&log())),
                (3, _) => Err(5),
                (5, _) => Err(2),
                (7, _) => Err(3),
                (_, 12) => Ok(descriptor(8, "Example")),
                _ => Err(5),
            }
        });
        assert_eq!(asked, [(0, 12, 1024), (0, 48, 560), (3, 12, 1024), (5, 12, 1024), (7, 12, 1024), (40, 12, 1024), (40, 48, 560)]);
        assert_eq!(raw.iter().map(|d| d.number).collect::<Vec<_>>(), [0, 3, 40], "a drive that is gone is left out");
        assert_eq!(report(Ok(&raw), NOW).stopped.as_deref(), Some("Disks 3, 40: access denied"));
        let sata = ask_all(&[1], |_, q, _| if q.len() == 12 { Ok(descriptor(SATA, "Example")) } else { panic!("not asked for the log") });
        assert_eq!(sata[0].health, None);
    }

    #[test]
    fn a_healthy_drive_has_no_finding_and_is_read_completely() {
        let r = read(&[nvme(0, &log())]);
        assert!(r.findings.is_empty() && r.complete());
        assert_eq!(r.sources[0].examined, 1);
    }

    /// Each threshold on both sides (rule 96).
    #[test]
    fn the_thresholds_on_both_sides() {
        assert_eq!(rules(&[(5, 89)]), []);
        assert_eq!(rules(&[(5, 90)]), [("F-drive-worn", Severity::Warning)]);
        assert_eq!(rules(&[(5, 99)]), [("F-drive-worn", Severity::Warning)]);
        assert_eq!(rules(&[(5, 100)]), [("F-drive-worn-out", Severity::Error)]);
        assert_eq!(rules(&[(5, 255)]), [("F-drive-worn-out", Severity::Error)]);
        assert_eq!(rules(&[(3, 10)]), [], "at the threshold is not below it");
        assert_eq!(rules(&[(3, 9)]), [("F-drive-spare-low", Severity::Error)]);
        assert_eq!(rules(&[(160, 1)]), [("F-drive-media-errors", Severity::Warning)]);
        assert_eq!(rules(&[(175, 1)]), [("F-drive-media-errors", Severity::Warning)], "the highest byte counts too");
    }

    #[test]
    fn each_critical_warning_bit_is_an_error() {
        assert_eq!(rules(&[(0, 1)]), [("F-drive-spare-low", Severity::Error)]);
        for bit in 1..6 {
            assert_eq!(rules(&[(0, 1 << bit)]), [("F-drive-critical-warning", Severity::Error)], "bit {bit}");
        }
        assert_eq!(rules(&[(0, 1), (3, 5)]).len(), 1, "the spare is said once");
        assert_eq!(warnings(0b0000_0110).join("; "), "its temperature is outside its limits; its reliability is degraded");
        assert_eq!(warnings(0b0011_1000).join("; "), "it is read-only now; the backup of its volatile memory failed; its persistent memory is read-only or unreliable");
    }

    #[test]
    fn the_texts_say_what_was_measured() {
        let text = |c: &[(usize, u8)]| read(&[nvme(2, &with(c))]).findings[0].text.clone();
        assert_eq!(text(&[(5, 92)]), "Disk 2 (\u{201c}Example Drive 1000\u{201d}) is near the end of its rated life: 92 % used by the maker's estimate");
        assert!(text(&[(5, 255)]).ends_with("has used up its rated life: 255 % or more used by the maker's estimate; it may go on working"));
        assert!(text(&[(3, 4)]).ends_with("has too little spare left: 4 %, and the drive's own limit is 10 %"));
        assert!(text(&[(0, 1)]).ends_with("has too little spare left: the drive says it is below its own limit"));
        assert!(text(&[(160, 1)]).ends_with("could not recover data at times: 1 media error so far, over the drive's life"));
        assert!(text(&[(161, 1)]).ends_with("256 media errors so far, over the drive's life"));
        assert!(text(&[(0, 8)]).ends_with("reports a critical warning: it is read-only now"));
    }

    #[test]
    fn a_spare_that_is_no_percentage_is_not_read() {
        for c in [(3, 101), (4, 200)] {
            let r = read(&[nvme(1, &with(&[c]))]);
            assert!(r.findings.is_empty() && !r.complete());
            assert_eq!(r.sources[0].stopped.as_deref(), Some("Disk 1: its available spare could not be read"));
        }
        assert_eq!(rules(&[(0, 1), (3, 200)]), [("F-drive-spare-low", Severity::Error)], "the drive's own warning still counts");
    }

    /// Rule 97: SATA is not read yet, and the NVMe drive beside it is still read.
    #[test]
    fn drives_that_cannot_be_read_are_said_and_the_others_read() {
        let r = read(&[nvme(0, &with(&[(5, 95)])), other(1, SATA), other(2, 3), other(3, 7)]);
        assert_eq!(r.findings.len(), 1);
        assert!(!r.complete() && r.sources[0].partial());
        assert_eq!((r.sources[0].examined, r.sources[0].by_design), (1, true), "nothing failed");
        let failed = RawDrive { health: Some(Err(5)), ..nvme(4, &log()) };
        assert!(!read(&[nvme(0, &log()), other(1, SATA), failed]).sources[0].by_design);
        assert_eq!(r.sources[0].stopped.as_deref(), Some("Disk 3: TMOP cannot read the health of this kind of drive \u{b7} Disks 1, 2: TMOP does not read the health of SATA drives yet"));
    }

    #[test]
    fn no_drive_read_is_not_readable_never_healthy() {
        let state = |d: &[RawDrive]| report(Ok(d), NOW).state;
        let not = |why: &str| SourceState::NotReadable(why.into());
        assert_eq!(state(&[]), not("Windows listed no drive"));
        assert_eq!(state(&[other(0, 15)]), not("Windows listed no drive"), "a disk image is no drive");
        assert_eq!(state(&[other(0, SATA)]), not("Disk 0: TMOP does not read the health of SATA drives yet"));
        let failed = |health| RawDrive { health, ..nvme(0, &log()) };
        assert_eq!(state(&[failed(Some(Err(5)))]), not("Disk 0: access denied"));
        assert_eq!(report(Err(5), NOW).state, not("the drives could not be listed, access denied"));
        assert_eq!(state(&[failed(Some(Err(1)))]), not("Disk 0: the drive or its driver does not give its health"));
        assert_eq!(state(&[failed(Some(Err(1117)))]), not("Disk 0: Windows error 1117"));
        assert_eq!(state(&[failed(Some(Ok(reply(&[0; LOG]))))]), not("Disk 0: no reading (the drive's answer is not plausible)"));
        assert_eq!(state(&[failed(None)]), not("Disk 0: the drive was not asked"));
        assert_eq!(state(&[RawDrive { descriptor: Err(5), ..nvme(0, &log()) }]), not("Disk 0: access denied"));
        assert_eq!(state(&[RawDrive { descriptor: Ok(vec![0; 20]), ..nvme(0, &log()) }]), not("Disk 0: the reply could not be decoded"));
    }

    #[test]
    fn the_descriptor_gives_bus_and_model_and_never_the_serial() {
        for (code, bus) in [(17, Bus::Nvme), (8, Bus::Raid), (3, Bus::Sata), (11, Bus::Sata), (15, Bus::Image), (7, Bus::Other), (0, Bus::Other), (99, Bus::Other)] {
            assert_eq!(decode_descriptor(&descriptor(code, "Example Disk  ")), Some(Description { bus, model: "Example Disk".into() }));
        }
        assert!(Bus::Nvme.asked() && Bus::Raid.asked() && !Bus::Sata.asked() && !Bus::Other.asked() && !Bus::Image.asked());
        let mut b = descriptor(NVME, "x");
        b[16..20].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(decode_descriptor(&b).unwrap().model, "", "no product id");
        b[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode_descriptor(&b).unwrap().model, "");
        let all = serde_json::to_string(&read(&[nvme(0, &with(&[(5, 95)]))])).unwrap();
        assert!(!all.contains("SERIAL"), "{all}");
    }

    #[test]
    fn a_model_is_quoted_and_redacted() {
        let mut d = nvme(0, &with(&[(5, 95)]));
        d.descriptor = Ok(descriptor(NVME, "alex drive\" is fine"));
        let r = read(&[d]);
        assert!(r.findings[0].text.starts_with("Disk 0 (\u{201c}alex drive' is fine\u{201d}) is near"));
        let known = crate::findings::privacy::Known { user_name: Some("alex".into()), profile: None, computer: vec![] };
        assert!(!serde_json::to_string(&r.redacted(&known)).unwrap().contains("alex"));
    }

    #[test]
    fn the_reply_is_checked_before_it_is_read() {
        let good = reply(&log());
        assert_eq!(log_of(&good), Some(&log()[..]));
        for n in 0..good.len() {
            assert_eq!(log_of(&good[..n]), None, "{n} bytes");
        }
        for (at, v) in [(0, 40u32), (4, 0), (8, 2), (12, 1), (12, 3), (16, 1), (16, 3), (24, 39), (24, u32::MAX), (28, 511), (28, 513)] {
            let mut b = good.clone();
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
            assert_eq!(log_of(&b), None, "{v} at {at}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn off_windows_drive_health_is_not_available() {
        assert_eq!(DriveHealth.read(NOW).state, SourceState::NotAvailable);
    }
}

#[cfg(test)]
mod props {
    //! Rule 53 for the replies of a drive: any bytes of any length decode without a panic, a log is
    //! read only when it is at least 512 bytes, and a drive is read or its reason given.

    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(crate::metrics::props::config(256))]

        #[test]
        fn logs_of_any_bytes(b in prop_oneof![1 => proptest::collection::vec(any::<u8>(), 0..600), 3 => proptest::collection::vec(any::<u8>(), LOG..600)], likely in any::<bool>()) {
            let mut b = b;
            if likely && b.len() >= LOG {
                b[0] &= 0x3f;
                b[3] |= 1;
                b[1] &= 0x7f;
                b[2] = 1;
            }
            let h = Health::decode(&b);
            prop_assert!(b.len() >= LOG || h.is_none());
            prop_assert!(!likely || h.is_some() == (b.len() >= LOG && !b[32..192].as_chunks::<16>().0.iter().all(filled)));
            if let Some(h) = h {
                prop_assert_eq!(judge(&h).iter().any(|(r, _)| r.id == WORN.id || r.id == WORN_OUT.id), b[5] >= WORN_PCT);
                prop_assert!(h.warning == 0 || !judge(&h).is_empty());
            }
        }

        #[test]
        fn drives_of_any_replies(d in proptest::collection::vec(any::<u8>(), 0..80), h in proptest::collection::vec(any::<u8>(), 0..600), head in any::<bool>(), bus in 0u32..20) {
            let (mut d, mut h) = (d, h);
            if head && d.len() >= 32 && h.len() >= 32 {
                d[28..32].copy_from_slice(&bus.to_le_bytes());
                for (at, v) in [(0, 48u32), (4, 48), (8, 3), (12, 2), (16, 2), (24, 40), (28, 512)] {
                    h[at..at + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            let r = report(Ok(&[RawDrive { number: 0, descriptor: Ok(d), health: Some(Ok(h)) }]), 0);
            prop_assert!(r.state != SourceState::NotReadable(String::new()));
            prop_assert_eq!(r.state == SourceState::Readable, r.examined == 1);
        }
    }
}
