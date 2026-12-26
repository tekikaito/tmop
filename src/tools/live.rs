//! The tools' data from this PC: thin calls, no decision (the tools and the readers they call are
//! tested on made-up data).
//!
//! It only reads: no settings are written or migrated, the history's writer lock is never taken, a
//! running TMOP is not asked, and nothing goes over a network.

use super::hardware;
use super::history::{recording, Read};
use super::Data;
use crate::findings::{self, cpulimit, devices, drives, SourceReport, SourceState};
use crate::history::{store, Config};
use crate::mcp::Cancel;
use crate::metrics::{Collector, Snapshot};
use crate::pro::candidates::saved::{self, LastScan};
use crate::process::ProcessRow;
use crate::settings::LoadOutcome;
use std::time::{Duration, Instant};

/// The time between the two samples of a snapshot, as `--dump` has it.
const BETWEEN_SAMPLES: Duration = Duration::from_secs(1);

/// Why the CPU limit source has nothing to say here: the watch lives in an open TMOP window.
pub const NOT_WATCHED: &str = "only an open TMOP window watches the CPU's clock over time, and this server cannot see what it noted";

/// This PC.
pub struct Live;

/// Waits `for_` or until `cancel` is raised; whether it was not.
fn wait(for_: Duration, cancel: &Cancel) -> bool {
    let began = Instant::now();
    while began.elapsed() < for_ {
        if cancel.is_cancelled() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20).min(for_));
    }
    !cancel.is_cancelled()
}

impl Data for Live {
    fn now(&self) -> i64 {
        findings::now_secs()
    }

    fn sample(&self, cancel: &Cancel) -> Option<(Snapshot, Vec<ProcessRow>)> {
        crate::metrics::set_gpu_detail(true);
        crate::metrics::drive_temp::set_wanted(true);
        let mut c = Collector::new();
        let _ = c.collect();
        wait(BETWEEN_SAMPLES, cancel).then(|| c.collect())
    }

    fn findings(&self, now: i64, cancel: &Cancel) -> Option<Vec<SourceReport>> {
        let mut out = Vec::new();
        for s in findings::default_sources() {
            if cancel.is_cancelled() {
                return None;
            }
            out.push(if s.id() == cpulimit::SOURCE { SourceReport { by_design: true, ..SourceReport::without(s.id(), SourceState::NotReadable(NOT_WATCHED.into()), 0) } } else { s.read(now) });
        }
        Some(out)
    }

    fn history(&self, from: i64, to: i64, cancel: &Cancel) -> Option<Read> {
        let dir = crate::history::default_dir();
        // Read as it is: never migrated, imported or written.
        let settings = std::fs::read_to_string(crate::settings::default_path()).map_err(|e| e.kind());
        let settings = settings.map(|t| {
            let load = crate::settings::Settings::from_json(&t).ok()?;
            // Anything else stands for the defaults, not for what the file says.
            matches!(load.outcome, LoadOutcome::Loaded | LoadOutcome::Upgraded(_) | LoadOutcome::MigratedV12).then(|| Config::from_settings(&load.settings.history))
        });
        let (recording, keep_days) = recording(store::off_marked(&dir), settings);
        let rows = store::read_report_with(&dir, from, to, crate::history::MAX_TOTAL, &|| cancel.is_cancelled());
        let rows = rows.map_err(|e| e.kind()).transpose()?;
        Some(Read { recording, keep_days, rows })
    }

    fn last_scan(&self) -> LastScan {
        saved::read(&saved::default_path())
    }

    fn hardware(&self, cancel: &Cancel) -> Option<hardware::Read> {
        let drives = drives::ask();
        (!cancel.is_cancelled()).then(|| hardware::Read { drives, devices: devices::ask() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_ends_when_cancelled() {
        let c = Cancel::new();
        assert!(wait(Duration::from_millis(1), &c));
        c.cancel();
        assert!(!wait(Duration::from_secs(3600), &c));
    }
}
