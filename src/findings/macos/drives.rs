//! What a drive says about itself on macOS. Rule 276 (TESTING.md):
//!
//! - `diskutil list` names the physical disks and `diskutil info` has the `SMARTStatus` of each:
//!   "Failing" ("About to Fail" before) is an error, "Verified" is nothing to report. TMOP reads
//!   no more than this word: neither the life used nor the spare.
//! - "Not Supported", as for most USB drives and for the disk of a virtual machine, is a kind whose
//!   health TMOP cannot read. No status or another word is no reading. Each such disk is named with the
//!   reason, and the others are read.
//! - All answers together may take [`LIMIT`]; the disks left then are named as not read.

use crate::findings::drives::{with_missing, NoHealth, SOURCE};
use crate::findings::program::Printed;
use crate::findings::udisks::FAILING;
use crate::findings::{clean, quoted, Observation, Source, SourceId, SourceReport, SourceState};
use crate::pro::plist::{parse, Value};
use std::collections::BTreeMap;
use std::time::Duration;

/// How long all answers together may take.
pub const LIMIT: Duration = Duration::from_secs(20);
/// The most disks that are looked at.
pub const MAX_DRIVES: usize = 64;

/// The disks in the answer of `diskutil list -plist physical`.
pub fn disks(plist: &str) -> Option<Vec<String>> {
    let all = parse(plist.as_bytes())?;
    let plain = |d: &&str| d.strip_prefix("disk").is_some_and(|n| !n.is_empty() && n.len() <= 6 && n.bytes().all(|b| b.is_ascii_digit()));
    Some(all.get("WholeDisks")?.as_array()?.iter().filter_map(Value::as_str).filter(plain).map(String::from).collect())
}

/// The model of a disk and whether it is failing, from `diskutil info -plist`.
pub fn status(plist: &str) -> Result<(String, bool), NoHealth> {
    let failed = |why: &str| NoHealth::Failed(why.into());
    let all = parse(plist.as_bytes()).ok_or_else(|| failed("the reply could not be decoded"))?;
    let text = |k: &str| all.get(k).and_then(Value::as_str).unwrap_or("").trim();
    let model = clean(text("MediaName"));
    match text("SMARTStatus") {
        "Verified" => Ok((model, false)),
        "Failing" | "About to Fail" => Ok((model, true)),
        "Not Supported" => Err(NoHealth::NotSupported("TMOP cannot read the health of this kind of drive")),
        _ => Err(failed("no reading (the drive's answer is not plausible)")),
    }
}

/// The text a run of `diskutil` printed, or why there is none.
pub fn answer(run: std::io::Result<Printed>) -> Result<String, String> {
    match run {
        Err(e) => Err(format!("could not start diskutil: {e}")),
        Ok(p) if p.timed_out => Err(format!("diskutil did not answer in {} s", LIMIT.as_secs())),
        Ok(p) if p.code == Some(0) && !p.more => Ok(p.lines.join("\n")),
        Ok(p) => Err(p.code.map_or("the read failed".into(), |c| format!("diskutil ended with error {c}"))),
    }
}

/// Asks for the disks and then for each of them; `ask` runs `diskutil` with these arguments.
pub fn read_all(now: i64, mut ask: impl FnMut(&[&str]) -> Result<String, String>) -> SourceReport {
    let listed = ask(&["list", "-plist", "physical"]).and_then(|p| disks(&p).ok_or_else(|| "the reply could not be decoded".into()));
    let mut listed = match listed {
        Ok(l) => l,
        Err(why) => return SourceReport::without(SOURCE, SourceState::NotReadable(why), 0),
    };
    let mut r = SourceReport::without(SOURCE, SourceState::Readable, 0);
    r.capped = listed.len() > MAX_DRIVES;
    listed.truncate(MAX_DRIVES);
    let mut missing: BTreeMap<NoHealth, Vec<&str>> = BTreeMap::new();
    for disk in &listed {
        match ask(&["info", "-plist", disk]).map_err(NoHealth::Failed).and_then(|p| status(&p)) {
            Err(why) => missing.entry(why).or_default().push(disk),
            Ok((model, failing)) => {
                r.examined = r.examined.saturating_add(1);
                if failing {
                    let subject = if model.is_empty() { format!("Disk {disk}") } else { format!("Disk {disk} ({})", quoted(&model)) };
                    r.observations.push(Observation { rule: &FAILING, subject, time: now, data: Vec::new(), detail: None, severity: None, forgeable: false });
                }
            }
        }
    }
    with_missing(r, &missing, "macOS listed no drive")
}

pub struct DriveStatus;

impl Source for DriveStatus {
    fn id(&self) -> SourceId {
        SOURCE
    }

    fn read(&self, now: i64) -> SourceReport {
        #[cfg(target_os = "macos")]
        {
            let end = std::time::Instant::now() + LIMIT;
            read_all(now, |a| super::system::diskutil(a, end))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = now;
            SourceReport::without(SOURCE, SourceState::NotAvailable, 0)
        }
    }
}
