//! What the system itself reports about the CPU being held back (#220): a figure of each sample, next to the finding about
//! a longer time ([`crate::findings::cpulimit`]).
//!
//! Rule 268 (TESTING.md): only what the system reports is shown, as it reports it. Nothing is concluded from a low clock or a high
//! temperature, and no reason is given that the system does not give.
//!
//! * Windows: the counters `% Performance Limit` and `Performance Limit Flags` of `\Processor Information(_Total)`. Below
//!   100 % counts as held. The meaning of the flags is not documented, so they are shown as a number and decide nothing.
//!   On one AMD desktop the limit stayed at 100 % under full load with good cooling, so it is not known whether a limit
//!   that the processor's firmware sets by itself ever shows there.
//! * Linux: `thermal_throttle/{core,package}_throttle_count` of each logical CPU, which the kernel has for Intel CPUs. The
//!   kernel adds one each time the CPU's thermal status begins (`therm_throt_process` in
//!   `drivers/thermal/intel/therm_throt.c`), so a count that rose since the sample before counts as held, by heat. A longer
//!   stretch shows only where it began. `*_throttle_total_time_ms` beside it does not help there: the kernel adds the time of a
//!   stretch only when it has ended.
//! * macOS, and Linux on other CPUs: nothing is read, and nothing is shown.

use std::path::Path;
use std::time::Duration;

/// In a history: held, and the system gives no figure for it. No performance limit that counts as held is this high.
pub const NO_FIGURE: f32 = 100.0;

/// What one sample says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CpuLimit {
    /// Windows' performance limit in per cent and the raw flags.
    Performance { pct: f64, flags: Option<u32> },
    /// Linux' thermal throttle counts since the start of the system: the highest of any logical CPU, for the core and for the package.
    /// `rose`: whether any count is higher than in the sample before, `None` without one to compare with.
    Throttle { core: Option<u64>, package: Option<u64>, rose: Option<bool> },
}

impl CpuLimit {
    /// From Windows' two counters. A limit of 0, or one that is no number, is no reading.
    pub fn performance(pct: Option<f64>, flags: Option<f64>) -> Option<Self> {
        let pct = pct.filter(|p| p.is_finite() && *p > 0.0)?;
        let flags = flags.filter(|f| (0.0..=f64::from(u32::MAX)).contains(f)).map(|f| f as u32);
        Some(CpuLimit::Performance { pct, flags })
    }

    /// Whether the system reports that the CPU is held back; `None` when this sample does not tell.
    pub fn held(&self) -> Option<bool> {
        match *self {
            // As it is shown, in whole per cent: "limited to 100 %" would say nothing.
            CpuLimit::Performance { pct, .. } => Some(pct.round() < 100.0),
            CpuLimit::Throttle { rose, .. } => rose,
        }
    }

    /// The value for a history: the limit in whole per cent while held, or [`NO_FIGURE`] where the system gives none; 0 not held, NaN
    /// when it is not told.
    pub fn graph(limit: Option<&Self>) -> f32 {
        match (limit, limit.and_then(Self::held)) {
            (_, None) => f32::NAN,
            (_, Some(false)) => 0.0,
            (Some(CpuLimit::Performance { pct, .. }), _) => pct.round().max(1.0) as f32,
            _ => NO_FIGURE,
        }
    }
}

/// The two counts of one logical CPU.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Counts {
    pub cpu: u32,
    pub core: Option<u64>,
    pub package: Option<u64>,
}

/// The counts of the logical CPUs `ids` below `dir` (`/sys/devices/system/cpu`); a CPU without any is left out.
pub fn read_counts(dir: &Path, ids: &[u32]) -> Vec<Counts> {
    let read = |cpu: u32, file: &str| std::fs::read_to_string(dir.join(format!("cpu{cpu}/thermal_throttle/{file}"))).ok()?.trim().parse().ok();
    ids.iter().map(|&cpu| Counts { cpu, core: read(cpu, "core_throttle_count"), package: read(cpu, "package_throttle_count") }).filter(|c| c.core.is_some() || c.package.is_some()).collect()
}

/// The longest time between two readings that are compared. After a longer one (a pause, a sleep) a count that rose may have done so
/// long ago, which is not now: what [`super::is_gap`] calls a gap at the slowest update speed, 2 s.
const MAX_SPAN: Duration = Duration::from_millis(4250);

/// Compares the counts with those of the call before.
#[derive(Clone, Debug, Default)]
pub struct Throttle {
    prev: Vec<Counts>,
    at: Duration,
}

impl Throttle {
    /// The counts read at the time `at` ([`super::sample_time`]); `None` without any. A CPU that was not there before, or whose count
    /// went back, says nothing, and neither does any after more than [`MAX_SPAN`].
    pub fn update(&mut self, now: Vec<Counts>, at: Duration) -> Option<CpuLimit> {
        if at.saturating_sub(std::mem::replace(&mut self.at, at)) > MAX_SPAN {
            self.prev.clear();
        }
        if now.is_empty() {
            self.prev = now;
            return None;
        }
        let mut rose = None;
        for (p, n) in now.iter().filter_map(|n| self.prev.iter().find(|p| p.cpu == n.cpu).map(|p| (p, n))) {
            for (p, n) in [(p.core, n.core), (p.package, n.package)].into_iter().filter_map(|(p, n)| p.zip(n)).filter(|(p, n)| n >= p) {
                rose = Some(rose == Some(true) || n > p);
            }
        }
        let limit = CpuLimit::Throttle { core: now.iter().filter_map(|c| c.core).max(), package: now.iter().filter_map(|c| c.package).max(), rose };
        self.prev = now;
        Some(limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_limit_below_100_counts_as_held() {
        let held = |pct: f64| CpuLimit::performance(Some(pct), Some(0.0)).and_then(|l| l.held());
        assert_eq!((held(100.0), held(99.6), held(99.4), held(40.0), held(120.0)), (Some(false), Some(false), Some(true), Some(true), Some(false)));
        // No reading is not "not held".
        assert_eq!((held(0.0), held(-1.0), held(f64::NAN)), (None, None, None));
        assert_eq!(CpuLimit::performance(None, Some(1.0)), None);
        // The flags decide nothing, and are not made up.
        assert_eq!(CpuLimit::performance(Some(100.0), Some(5.0)).and_then(|l| l.held()), Some(false));
        for none in [None, Some(-1.0), Some(f64::NAN), Some(1e12)] {
            assert_eq!(CpuLimit::performance(Some(80.0), none), Some(CpuLimit::Performance { pct: 80.0, flags: None }));
        }
    }

    fn counts(all: &[(u32, u64, u64)]) -> Vec<Counts> {
        all.iter().map(|&(cpu, core, package)| Counts { cpu, core: Some(core), package: Some(package) }).collect()
    }

    #[test]
    fn linux_counts_that_rose_count_as_held() {
        let mut throttle = Throttle::default();
        let mut secs = 0;
        let mut t = |now| {
            secs += 1;
            throttle.update(now, Duration::from_secs(secs))
        };
        let rose = |l: Option<CpuLimit>| l.and_then(|l| l.held());
        let first = t(counts(&[(0, 5, 9), (1, 7, 9)]));
        assert_eq!(first, Some(CpuLimit::Throttle { core: Some(7), package: Some(9), rose: None }), "events from before TMOP started are not of now");
        assert_eq!(rose(t(counts(&[(0, 5, 9), (1, 7, 9)]))), Some(false));
        assert_eq!(rose(t(counts(&[(0, 6, 9), (1, 7, 9)]))), Some(true), "one core, and not the highest");
        assert_eq!(rose(t(counts(&[(0, 6, 9), (1, 7, 10)]))), Some(true), "the package");
        assert_eq!(rose(t(counts(&[(0, 6, 9), (1, 7, 10)]))), Some(false));
        // A CPU that comes back or starts again, and one that is new.
        assert_eq!(rose(t(counts(&[(0, 0, 0)]))), None);
        assert_eq!(rose(t(counts(&[(0, 0, 0), (2, 50, 50)]))), Some(false));
        assert_eq!(t(Vec::new()), None);
        assert_eq!(rose(t(counts(&[(0, 3, 3)]))), None, "nothing to compare with");
    }

    #[test]
    fn a_count_that_rose_in_a_pause_is_not_of_now() {
        let mut t = Throttle::default();
        let mut held = |ms, n| t.update(counts(&[(0, n, n)]), Duration::from_millis(ms)).unwrap().held();
        assert_eq!((held(1000, 5), held(5250, 6)), (None, Some(true)), "the slowest update speed, and late");
        assert_eq!((held(3_600_000, 9), held(3_601_000, 9), held(3_602_000, 10)), (None, Some(false), Some(true)));
        let slowest = [crate::settings::UpdateSpeed::Fast, crate::settings::UpdateSpeed::High, crate::settings::UpdateSpeed::Normal, crate::settings::UpdateSpeed::Slow].into_iter().filter_map(|s| s.interval()).max();
        assert!(!crate::metrics::is_gap(MAX_SPAN.as_secs_f64(), slowest, slowest) && crate::metrics::is_gap(MAX_SPAN.as_secs_f64() + 0.01, slowest, slowest));
    }

    #[test]
    fn linux_counts_are_read_for_each_cpu() {
        let dir = crate::testenv::TempDir::new("cpu-limit");
        let put = |cpu: u32, file: &str, text: &str| {
            let d = dir.path().join(format!("cpu{cpu}/thermal_throttle"));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(file), text).unwrap();
        };
        put(0, "core_throttle_count", "12\n");
        put(0, "package_throttle_count", "30\n");
        put(1, "core_throttle_count", "3\n");
        put(2, "core_throttle_count", "not a number\n");
        put(7, "core_throttle_count", "99\n");
        assert_eq!(read_counts(dir.path(), &[0, 1, 2, 3]), [Counts { cpu: 0, core: Some(12), package: Some(30) }, Counts { cpu: 1, core: Some(3), package: None }]);
        assert_eq!(read_counts(&dir.path().join("none"), &[0]), []);
    }

    #[test]
    fn a_history_has_a_gap_where_it_is_not_told() {
        let held = CpuLimit::performance(Some(50.0), None);
        let free = CpuLimit::performance(Some(100.0), None);
        let first = Throttle::default().update(counts(&[(0, 1, 1)]), Duration::ZERO);
        assert_eq!((CpuLimit::graph(held.as_ref()), CpuLimit::graph(free.as_ref())), (50.0, 0.0));
        let heat = CpuLimit::Throttle { core: Some(2), package: None, rose: Some(true) };
        assert_eq!(CpuLimit::graph(Some(&heat)), NO_FIGURE);
        assert_eq!(CpuLimit::graph(CpuLimit::performance(Some(99.4), None).as_ref()), 99.0);
        assert!(CpuLimit::graph(None).is_nan() && CpuLimit::graph(first.as_ref()).is_nan());
    }
}
