//! The tools' data from this PC: thin calls, no decision (the tools and the readers they call are
//! tested on made-up data).
//!
//! It only reads: no settings are written or migrated, the history's writer lock is never taken, a
//! running TMOP is not asked, and nothing goes over a network. One exception: when the last scan was of
//! a network folder, the look whether its candidates are still there asks that folder.

use super::hardware;
use super::history::{recording, Read};
use super::presence::{Disk, Looks};
use super::{Connected, Data};
use crate::findings::devices::Raw;
use crate::findings::drives::RawDrive;
use crate::findings::{self, cpulimit, devices, drives, Asked, SourceReport, SourceState};
use crate::history::{store, Config};
use crate::mcp::Cancel;
use crate::metrics::{Collector, Snapshot};
use crate::pro::apps::App;
use crate::pro::candidates::saved::{self, LastScan};
use crate::pro::drivers::{Kind, Service};
use crate::pro::inventory::{self, StartupApp};
use crate::pro::power::PowerInfo;
use crate::process::ProcessRow;
use std::path::Path;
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
        let settings = crate::settings::peek(&crate::settings::default_path()).map(|s| s.map(|s| Config::from_settings(&s.history)));
        let (recording, keep_days) = recording(store::off_marked(&dir), settings);
        let rows = store::read_report_with(&dir, from, to, crate::history::MAX_TOTAL, &|| cancel.is_cancelled());
        let rows = rows.map_err(|e| e.kind()).transpose()?;
        Some(Read { recording, keep_days, rows })
    }

    fn last_scan(&self) -> LastScan {
        saved::last_scan(&saved::default_path(), &crate::settings::default_path())
    }

    fn disk(&self, root: &Path, cancel: &Cancel) -> Box<dyn Disk> {
        Box::new(Looks::new(root, cancel))
    }

    fn hardware(&self, cancel: &Cancel) -> Option<hardware::Read> {
        both(cancel, drives::ask, devices::ask)
    }

    fn services(&self, kind: Kind, cancel: &Cancel) -> Option<Result<Vec<Service>, String>> {
        unless(cancel, || crate::pro::drivers::read(kind))
    }

    fn startup(&self, cancel: &Cancel) -> Option<Result<Vec<StartupApp>, String>> {
        unless(cancel, || inventory::startup_readable().and_then(|()| inventory::startup_apps()))
    }

    fn installed(&self, cancel: &Cancel) -> Option<Result<Vec<App>, String>> {
        unless(cancel, crate::pro::apps::read)
    }

    fn connections(&self, cancel: &Cancel) -> Option<Connected> {
        let all = unless(cancel, crate::pro::connections::read)?;
        unless(cancel, || Collector::new().collect().1).map(|processes| (all, processes))
    }

    fn power(&self, cancel: &Cancel) -> Option<Result<PowerInfo, String>> {
        unless(cancel, crate::pro::power::read)
    }
}

/// What `read` gives; `None` when `cancel` was raised before or meanwhile.
fn unless<T>(cancel: &Cancel, read: impl FnOnce() -> T) -> Option<T> {
    let going = || (!cancel.is_cancelled()).then_some(());
    going()?;
    let got = read();
    going().map(|()| got)
}

/// Asks for the drives and then the devices, `cancel` before each and at the end.
fn both(cancel: &Cancel, drives: impl FnOnce() -> Asked<Vec<RawDrive>>, devices: impl FnOnce() -> Asked<Raw>) -> Option<hardware::Read> {
    let going = || (!cancel.is_cancelled()).then_some(());
    going()?;
    let drives = drives();
    going()?;
    let devices = devices();
    going().map(|()| hardware::Read { drives, devices })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::presence::Look;

    #[test]
    fn a_wait_ends_when_cancelled() {
        let c = Cancel::new();
        assert!(wait(Duration::from_millis(1), &c));
        c.cancel();
        assert!(!wait(Duration::from_secs(3600), &c));
    }

    /// The look at the disk is told of the cancel: it does not go on.
    #[test]
    fn a_cancel_reaches_the_looks() {
        let dir = crate::testenv::TempDir::new("live");
        let cancel = Cancel::new();
        let mut disk = Live.disk(dir.path(), &cancel);
        assert_eq!(disk.look(dir.path()), Look::There);
        cancel.cancel();
        assert_eq!(disk.look(dir.path()), Look::CannotTell);
    }

    #[test]
    fn a_cancelled_read_of_the_hardware_asks_no_further() {
        for cancel_at in 0..4 {
            let c = Cancel::new();
            let asked = std::cell::RefCell::new(Vec::new());
            if cancel_at == 0 {
                c.cancel();
            }
            let ask = |n: usize| {
                asked.borrow_mut().push(n);
                if cancel_at == n {
                    c.cancel();
                }
            };
            let read = both(&c, || { ask(1); Asked::NotAvailable }, || { ask(2); Asked::NotAvailable });
            assert_eq!((read.is_some(), asked.borrow().len()), (cancel_at == 3, cancel_at.min(2)), "cancelled at {cancel_at}");
        }
    }
}
