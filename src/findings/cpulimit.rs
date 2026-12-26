//! The CPU held below its limit (#337, #220): it ran clearly below its base clock for a longer
//! time while it was busy.
//!
//! No reader and no thread of its own: the sampler hands every sample to [`feed`], which keeps
//! the load and the clock the Performance page shows, and reads the power plan's CPU limits
//! ([`crate::pro::power::plan_caps`]) only for a sample in which the CPU is busy and slow. All
//! decisions are in [`Tracker`] and [`cause`], which take their time from the samples.
//!
//! Rule 93 (TESTING.md), when the CPU counts as held:
//!
//! - A sample is *held* when the load of all processors is at least [`BUSY_PCT`] and the clock is
//!   below [`LOW_PCT`] of the base clock. A finding needs held samples without a break for at
//!   least [`MIN_SECS`].
//! - The clock is measured against the base clock (`% Processor Performance`), not the highest
//!   boost clock: a CPU may boost above its base clock but is not promised to, and with all cores
//!   busy it normally runs between the two. Below the base clock under load is what is not normal.
//! - Why 80 % load: the clock is the average over all processors, and idle ones run low. With
//!   at least 80 % load at most a fifth of the time is idle, so idle clocks cannot make a finding.
//!   The price: a load on only a few cores is not judged.
//! - Why 80 % of the base clock: a CPU at its rated sustained power stays near its base clock, and
//!   the counter wavers by a few per cent. A fifth below is more than that.
//! - Why 60 seconds: a start of a heavy program, a change of the power plan or a wake-up from
//!   sleep settle within seconds.
//!
//! Rule 94, the cause:
//!
//! - *The power plan* is named when, in every sample of the run, the active plan has a limit (the
//!   maximum processor state or the maximum processor frequency, for mains or battery as in use)
//!   and the average clock is within [`CAUSE_SLACK`] points of it. That is a setting and not a
//!   fault: information.
//! - *A frequency limit set by Windows or the firmware* is named when, in every sample, the system
//!   reported a limit (`MhzLimit`) below the maximum clock and the average clock is within the same
//!   distance of it. Microsoft describes `MhzLimit` as the thermal throttle limit, but other
//!   limits show there too, so TMOP does not say that heat is the cause: a warning.
//! - Otherwise the text says that the cause is not known: a warning. TMOP reads nothing on Windows
//!   that proves heat or a power limit, so it never names one.
//! - On battery the finding is information whatever the cause: a laptop lowers its own power limit
//!   there. The text says it was on battery.
//!
//! Rule 95, what was not read:
//!
//! - TMOP knows only what it sampled itself: since it was started, and not while it was paused.
//!   Watched for less than [`MIN_SECS`], the source is "not readable" and says for how long it has
//!   watched; without any reading of load and clock it is "not readable" too.
//! - A sample without load or clock, or more than [`MAX_GAP`] seconds after the one before (sleep,
//!   a pause), ends a run: nothing is claimed about time that was not measured. Samples without a
//!   reading after the first full one are counted, so the source is read in part.
//! - The last [`MAX_RUNS`] runs of the last [`DAYS`] days are kept.
//! - Linux and macOS: not available yet.

use super::{counted, times, Observation, Rule, Severity, Source, SourceId, SourceReport, SourceState};
use crate::metrics::Snapshot;
use crate::pro::power::PlanCaps;
use std::collections::VecDeque;
use std::sync::Mutex;

/// The least load of all processors (%) at which the CPU counts as busy.
pub const BUSY_PCT: f64 = 80.0;
/// The clock below which the CPU counts as slow, in per cent of the base clock.
pub const LOW_PCT: f64 = 80.0;
/// How long the CPU must be busy and slow, in seconds.
pub const MIN_SECS: f64 = 60.0;
/// The most seconds between two samples of a run (samples come every 0.25 to 5 seconds).
pub const MAX_GAP: f64 = 10.0;
/// How far the average clock may be from a limit that explains it, in points of the base clock.
pub const CAUSE_SLACK: f64 = 10.0;
/// The most finished runs kept.
pub const MAX_RUNS: usize = 100;
/// How many days back a run is reported.
pub const DAYS: u32 = 7;

pub const SOURCE: SourceId = SourceId { id: "cpu-limit", name: "CPU clock under load (while TMOP runs)" };

/// What one sample says about the CPU. Percentages of the clock are of the base clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// The sampler's clock, in seconds.
    pub secs: f64,
    /// The time of day, seconds since 1970 UTC.
    pub wall: i64,
    /// Load of all processors, 0-100; `None` without a reading.
    pub load: Option<f64>,
    /// The average clock; `None` without a reading.
    pub clock: Option<f64>,
    /// The frequency limit the system reports, where it is below the maximum clock.
    pub limit: Option<f64>,
    /// The power plan's limit, where it has one.
    pub plan: Option<f64>,
    pub on_battery: bool,
}

impl Sample {
    /// The sample's figures from the sampler's, without the power plan.
    pub fn of(snap: &Snapshot, wall: i64) -> Self {
        let cpu = &snap.cpu;
        let share = |mhz: u32| cpu.base_mhz.filter(|b| *b > 0).map(|b| f64::from(mhz) / f64::from(b) * 100.0);
        Sample {
            secs: snap.rate_secs,
            wall,
            load: cpu.total_pct.map(f64::from).filter(|v| v.is_finite()),
            clock: cpu.perf_pct.filter(|v| v.is_finite() && *v > 0.0),
            limit: cpu.mhz_limit.filter(|l| *l > 0 && cpu.max_mhz.is_some_and(|m| *l < m)).and_then(share),
            plan: None,
            on_battery: false,
        }
    }

    /// Adds the power plan's limit: the lower of its two, a share of the maximum clock and a
    /// frequency.
    pub fn with_plan(mut self, caps: PlanCaps, base_mhz: Option<u32>, max_mhz: Option<u32>) -> Self {
        let base = base_mhz.filter(|b| *b > 0).map(f64::from);
        let max_share = base.zip(max_mhz.filter(|m| *m > 0)).map_or(1.0, |(b, m)| f64::from(m) / b);
        let state = caps.max_state_pct.map(|p| f64::from(p) * max_share);
        let freq = caps.max_mhz.zip(base).map(|(f, b)| f64::from(f) / b * 100.0);
        self.plan = [state, freq].into_iter().flatten().min_by(f64::total_cmp);
        self.on_battery = caps.on_battery;
        self
    }

    /// Busy and clearly below the base clock (rule 93). Never without both readings.
    pub fn held(&self) -> bool {
        self.load.is_some_and(|l| l >= BUSY_PCT) && self.clock.is_some_and(|c| c < LOW_PCT)
    }
}

/// Held samples without a break.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    begin: f64,
    end: f64,
    /// The time of day of the last sample.
    pub wall: i64,
    n: f64,
    load: f64,
    clock: f64,
    /// The sum of the limits, while every sample had one.
    limit: Option<f64>,
    plan: Option<f64>,
    pub on_battery: bool,
}

impl Run {
    fn new(s: &Sample) -> Self {
        Run { begin: s.secs, end: s.secs, wall: s.wall, n: 1.0, load: s.load.unwrap_or(0.0), clock: s.clock.unwrap_or(0.0), limit: s.limit, plan: s.plan, on_battery: s.on_battery }
    }

    fn add(&mut self, s: &Sample) {
        let sum = |a: Option<f64>, b: Option<f64>| a.zip(b).map(|(a, b)| a + b);
        self.end = s.secs;
        self.wall = s.wall;
        self.n += 1.0;
        self.load += s.load.unwrap_or(0.0);
        self.clock += s.clock.unwrap_or(0.0);
        self.limit = sum(self.limit, s.limit);
        self.plan = sum(self.plan, s.plan);
        self.on_battery |= s.on_battery;
    }

    /// How long it lasted, in seconds.
    pub fn secs(&self) -> f64 {
        self.end - self.begin
    }

    /// The average clock, in per cent of the base clock.
    pub fn clock(&self) -> f64 {
        self.clock / self.n
    }

    fn long_enough(&self) -> bool {
        self.secs() >= MIN_SECS
    }
}

/// Why the CPU was held, as far as a reading proves it, with the limit in per cent of the base
/// clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cause {
    PowerPlan(f64),
    SystemLimit(f64),
    Unknown,
}

/// The cause of a run (rule 94).
pub fn cause(r: &Run) -> Cause {
    let explains = |sum: Option<f64>| sum.map(|s| s / r.n).filter(|l| (r.clock() - l).abs() <= CAUSE_SLACK);
    if let Some(p) = explains(r.plan) {
        Cause::PowerPlan(p)
    } else if let Some(l) = explains(r.limit) {
        Cause::SystemLimit(l)
    } else {
        Cause::Unknown
    }
}

static HELD: Rule = Rule { id: "F-cpu-held", testing_rule: 93, severity: Severity::Warning, at_next_start: false, describe: |_, n| format!("The CPU ran clearly below its base clock while it was busy {}", times(n)) };
static HELD_BY_PLAN: Rule = Rule { id: "F-cpu-limited-by-power-plan", testing_rule: 94, severity: Severity::Info, at_next_start: false, describe: |_, n| format!("The CPU was limited by the power plan while it was busy {}", times(n)) };
static HELD_BY_SYSTEM: Rule = Rule { id: "F-cpu-frequency-limit", testing_rule: 94, severity: Severity::Warning, at_next_start: false, describe: |_, n| format!("The CPU was held at a frequency limit set by Windows or the firmware while it was busy {}", times(n)) };

/// "75 seconds", "12 minutes".
fn length(secs: f64) -> String {
    if secs < 120.0 {
        counted(secs as u64, "second", "seconds")
    } else {
        counted((secs / 60.0) as u64, "minute", "minutes")
    }
}

/// The observation of one run (rules 93, 94).
pub fn observe(r: &Run) -> Observation {
    let cause = cause(r);
    let ran = format!("at {:.0} % of its base clock on average, for {}", r.clock(), length(r.secs()));
    let battery = if r.on_battery { ", on battery" } else { "" };
    let (rule, why) = match cause {
        Cause::PowerPlan(p) => (&HELD_BY_PLAN, format!("the plan allows {p:.0} %")),
        Cause::SystemLimit(l) => (&HELD_BY_SYSTEM, format!("the system reports a limit of {l:.0} %, but not whether heat, power or a setting is behind it")),
        Cause::Unknown => (&HELD, "the cause is not known".to_string()),
    };
    let mut data = vec![
        ("Seconds".to_string(), format!("{:.0}", r.secs())),
        ("AverageClockPercentOfBase".into(), format!("{:.1}", r.clock())),
        ("AverageLoadPercent".into(), format!("{:.1}", r.load / r.n)),
        ("OnBattery".into(), r.on_battery.to_string()),
    ];
    for (name, sum) in [("PowerPlanLimitPercent", r.plan), ("SystemLimitPercent", r.limit)] {
        data.push((name.into(), sum.map_or("none in every sample".into(), |s| format!("{:.1}", s / r.n))));
    }
    Observation { rule, subject: String::new(), time: r.wall, data, detail: Some(format!("{ran}{battery}; {why}")), severity: r.on_battery.then_some(Severity::Info), forgeable: false }
}

/// Follows the samples (rules 93, 95).
#[derive(Clone, Debug)]
pub struct Tracker {
    /// The time of the last sample, and whether it had load and clock.
    last: Option<(f64, bool)>,
    run: Option<Run>,
    done: VecDeque<Run>,
    /// More runs ended than are kept.
    dropped: bool,
    /// Seconds between samples with both readings.
    watched: f64,
    samples: u32,
    /// Samples without a reading since the first with both.
    missing: u32,
}

impl Tracker {
    pub const fn new() -> Self {
        Tracker { last: None, run: None, done: VecDeque::new(), dropped: false, watched: 0.0, samples: 0, missing: 0 }
    }

    pub fn push(&mut self, s: &Sample) {
        let read = s.load.is_some_and(f64::is_finite) && s.clock.is_some_and(f64::is_finite);
        let step = self.last.map(|(t, was_read)| (s.secs - t, was_read));
        // NaN and a clock that went back are no span either.
        let joined = matches!(step, Some((d, true)) if d > 0.0 && d <= MAX_GAP) && read;
        if !joined {
            self.close();
        }
        self.last = Some((s.secs, read));
        if !read {
            if self.samples > 0 {
                self.missing = self.missing.saturating_add(1);
            }
            return;
        }
        self.samples = self.samples.saturating_add(1);
        if let (true, Some((d, _))) = (joined, step) {
            self.watched += d;
        }
        if !s.held() {
            self.close();
        } else if let Some(r) = self.run.as_mut() {
            r.add(s);
        } else {
            self.run = Some(Run::new(s));
        }
    }

    /// Ends the run and keeps it if it was long enough.
    fn close(&mut self) {
        if let Some(r) = self.run.take().filter(Run::long_enough) {
            if self.done.len() == MAX_RUNS {
                self.done.pop_front();
                self.dropped = true;
            }
            self.done.push_back(r);
        }
    }

    /// The source's report at `now` (rule 95).
    pub fn report(&self, now: i64) -> SourceReport {
        let not = |why: String| SourceReport::without(SOURCE, SourceState::NotReadable(why), DAYS);
        if self.samples == 0 {
            return not("TMOP has no reading of the CPU's load and clock".into());
        }
        if self.watched < MIN_SECS {
            return not(format!("TMOP has watched the CPU for {} so far and needs {MIN_SECS:.0}; press Refresh later", counted(self.watched as u64, "second", "seconds")));
        }
        let oldest = now.saturating_sub(i64::from(DAYS) * 86_400);
        let observations = self.done.iter().chain(self.run.as_ref().filter(|r| r.long_enough())).filter(|r| r.wall >= oldest).map(observe).collect();
        SourceReport { observations, examined: self.samples, skipped: self.missing, capped: self.dropped, ..SourceReport::without(SOURCE, SourceState::Readable, DAYS) }
    }
}

impl Default for Tracker {
    fn default() -> Self {
        Self::new()
    }
}

/// What the sampler has seen since TMOP started.
static TRACKER: Mutex<Tracker> = Mutex::new(Tracker::new());

/// Takes in one sample; called on the sampler's thread after each. `wall` is the time of day.
pub fn feed(snap: &Snapshot, wall: i64) {
    if !cfg!(windows) {
        return;
    }
    let mut s = Sample::of(snap, wall);
    if s.held() {
        if let Some(caps) = crate::pro::power::plan_caps() {
            s = s.with_plan(caps, snap.cpu.base_mhz, snap.cpu.max_mhz);
        }
    }
    TRACKER.lock().unwrap_or_else(|e| e.into_inner()).push(&s);
}

/// The CPU's limit as a [`Source`].
pub struct CpuLimit;

impl Source for CpuLimit {
    fn id(&self) -> SourceId {
        SOURCE
    }

    fn read(&self, now: i64) -> SourceReport {
        if cfg!(windows) {
            TRACKER.lock().unwrap_or_else(|e| e.into_inner()).report(now)
        } else {
            SourceReport::without(SOURCE, SourceState::NotAvailable, DAYS)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::{Finding, Report};

    const T0: i64 = 1_798_135_320;

    /// Busy at half the base clock.
    fn slow(secs: f64) -> Sample {
        Sample { secs, wall: T0 + secs as i64, load: Some(95.0), clock: Some(50.0), ..Sample::default() }
    }

    /// One sample a second from `from` to `to`, both included.
    fn feed_all(t: &mut Tracker, from: u32, to: u32, f: impl Fn(f64) -> Sample) {
        for i in from..=to {
            t.push(&f(f64::from(i)));
        }
    }

    fn findings(t: &Tracker) -> Vec<Finding> {
        Report::build(vec![t.report(T0 + 10_000)], T0).findings
    }

    fn after(secs: u32, f: impl Fn(f64) -> Sample) -> Vec<Finding> {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, secs, f);
        findings(&t)
    }

    #[test]
    fn busy_and_slow_for_a_minute_is_a_finding() {
        let f = after(60, slow);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].text, "The CPU ran clearly below its base clock while it was busy once: at 50 % of its base clock on average, for 60 seconds; the cause is not known");
        assert_eq!((f[0].severity, f[0].testing_rule, f[0].last), (Severity::Warning, 93, T0 + 60));
        assert!(after(3 * 60, slow)[0].text.contains("for 3 minutes;"));
    }

    /// Each threshold on both sides (rule 93).
    #[test]
    fn the_thresholds_on_both_sides() {
        assert_eq!((BUSY_PCT, LOW_PCT, MIN_SECS, MAX_GAP), (80.0, 80.0, 60.0, 10.0));
        let load = |l| after(100, move |s| Sample { load: Some(l), ..slow(s) }).len();
        assert_eq!((load(79.9), load(80.0)), (0, 1));
        let clock = |c| after(100, move |s| Sample { clock: Some(c), ..slow(s) }).len();
        assert_eq!((clock(80.0), clock(79.9)), (0, 1));
        assert_eq!((after(59, slow).len(), after(60, slow).len()), (0, 1));
        let gap = |g: f64| after(20, move |s| Sample { secs: s * g, ..slow(s) }).len();
        assert_eq!((gap(10.0), gap(10.1)), (1, 0));
    }

    /// An idle CPU runs low on purpose: no finding, however long and however low.
    #[test]
    fn idle_clocks_never_make_a_finding() {
        for load in [0.0, 5.0, 40.0, 79.0] {
            assert!(after(3600, |s| Sample { load: Some(load), clock: Some(15.0), limit: Some(30.0), plan: Some(20.0), ..slow(s) }).is_empty(), "{load} % load");
        }
    }

    #[test]
    fn a_boosting_or_nominal_clock_is_no_finding() {
        for clock in [85.0, 100.0, 140.0] {
            assert!(after(600, |s| Sample { clock: Some(clock), ..slow(s) }).is_empty());
        }
    }

    #[test]
    fn one_other_sample_or_a_missing_reading_ends_the_run() {
        for odd in [Sample { load: Some(10.0), ..Sample::default() }, Sample { clock: Some(110.0), ..Sample::default() }, Sample { load: None, ..Sample::default() }] {
            let odd = |s: f64| Sample { load: odd.load.or(odd.clock.map(|_| 95.0)), clock: odd.clock.or(Some(50.0)), ..slow(s) };
            let f = after(100, |s| if s == 50.0 { odd(s) } else { slow(s) });
            assert!(f.is_empty(), "two runs of less than a minute");
        }
    }

    #[test]
    fn a_sleep_is_not_time_under_load() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 40, slow);
        feed_all(&mut t, 4000, 4040, slow);
        assert!(findings(&t).is_empty());
        assert_eq!(t.watched, 80.0);
    }

    #[test]
    fn two_runs_are_one_finding_seen_twice() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 70, slow);
        feed_all(&mut t, 71, 80, |s| Sample { load: Some(5.0), ..slow(s) });
        feed_all(&mut t, 81, 200, slow);
        let f = findings(&t);
        assert_eq!((f.len(), f[0].count, f[0].first, f[0].last), (1, 2, T0 + 70, T0 + 200));
    }

    // ---- Rule 94 --------------------------------------------------------------------------------

    #[test]
    fn a_limit_of_the_power_plan_is_information_and_named() {
        let f = after(90, |s| Sample { plan: Some(45.0), limit: Some(45.0), ..slow(s) });
        assert_eq!(f[0].rule, "F-cpu-limited-by-power-plan");
        assert_eq!(f[0].severity, Severity::Info);
        assert_eq!(f[0].text, "The CPU was limited by the power plan while it was busy once: at 50 % of its base clock on average, for 90 seconds; the plan allows 45 %");
    }

    #[test]
    fn a_limit_the_system_reports_is_named_but_not_as_heat() {
        let f = after(90, |s| Sample { limit: Some(55.0), ..slow(s) });
        assert_eq!((f[0].rule, f[0].severity, f[0].testing_rule), ("F-cpu-frequency-limit", Severity::Warning, 94));
        assert!(f[0].text.ends_with("the system reports a limit of 55 %, but not whether heat, power or a setting is behind it"));
    }

    #[test]
    fn a_limit_explains_only_a_clock_near_it() {
        assert_eq!(CAUSE_SLACK, 10.0);
        let with = |plan, limit| cause(&Run { plan, limit, ..Run::new(&slow(0.0)) });
        assert_eq!(with(Some(60.0), None), Cause::PowerPlan(60.0));
        assert_eq!(with(Some(40.0), None), Cause::PowerPlan(40.0));
        assert_eq!(with(Some(60.1), None), Cause::Unknown, "the CPU ran well below what the plan allows");
        assert_eq!(with(Some(39.9), None), Cause::Unknown, "the plan's limit was not in force");
        assert_eq!(with(None, Some(60.0)), Cause::SystemLimit(60.0));
        assert_eq!(with(None, Some(60.1)), Cause::Unknown);
        assert_eq!(with(Some(90.0), Some(50.0)), Cause::SystemLimit(50.0));
    }

    #[test]
    fn a_limit_missing_in_one_sample_proves_nothing() {
        let f = after(90, |s| Sample { plan: (s != 30.0).then_some(50.0), limit: (s != 60.0).then_some(50.0), ..slow(s) });
        assert_eq!(f[0].rule, "F-cpu-held");
        assert!(f[0].text.ends_with("the cause is not known"));
    }

    #[test]
    fn on_battery_it_is_information() {
        let f = after(90, |s| Sample { on_battery: true, ..slow(s) });
        assert_eq!((f[0].rule, f[0].severity), ("F-cpu-held", Severity::Info));
        assert!(f[0].text.contains("for 90 seconds, on battery; the cause is not known"));
    }

    #[test]
    fn the_sample_takes_the_samplers_figures() {
        let mut snap = Snapshot { rate_secs: 7.0, ..Snapshot::default() };
        assert_eq!(Sample::of(&snap, 5), Sample { secs: 7.0, wall: 5, ..Sample::default() }, "nothing read stays nothing");
        assert!(!Sample::of(&snap, 5).held());
        snap.cpu.total_pct = Some(90.0);
        snap.cpu.perf_pct = Some(0.0);
        assert_eq!(Sample::of(&snap, 5).clock, None, "a clock of 0 is no reading");
        snap.cpu.perf_pct = Some(60.0);
        snap.cpu.base_mhz = Some(3000);
        snap.cpu.max_mhz = Some(3000);
        snap.cpu.mhz_limit = Some(3000);
        let s = Sample::of(&snap, 5);
        assert_eq!((s.load, s.clock, s.limit), (Some(90.0), Some(60.0), None), "a limit at the maximum is none");
        assert!(s.held());
        snap.cpu.mhz_limit = Some(1800);
        assert_eq!(Sample::of(&snap, 5).limit, Some(60.0));
        let caps = |max_state_pct, max_mhz| PlanCaps { max_state_pct, max_mhz, on_battery: false };
        let plan = |c, max| s.with_plan(c, Some(3000), Some(max)).plan;
        assert_eq!(plan(caps(None, None), 3000), None);
        assert_eq!(plan(caps(Some(70), None), 3000), Some(70.0));
        assert_eq!(plan(caps(Some(70), Some(1500)), 3000), Some(50.0), "the lower one");
        assert_eq!(plan(caps(Some(50), None), 4500), Some(75.0), "a share of the maximum clock");
    }

    // ---- Rule 95 --------------------------------------------------------------------------------

    #[test]
    fn what_was_not_watched_is_not_readable() {
        let state = |t: &Tracker| t.report(T0).state;
        assert_eq!(state(&Tracker::new()), SourceState::NotReadable("TMOP has no reading of the CPU's load and clock".into()));
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 600, |s| Sample { clock: None, ..slow(s) });
        assert_eq!(state(&t), SourceState::NotReadable("TMOP has no reading of the CPU's load and clock".into()), "without a clock, however long");
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 59, |s| Sample { load: Some(3.0), ..slow(s) });
        assert_eq!(state(&t), SourceState::NotReadable("TMOP has watched the CPU for 59 seconds so far and needs 60; press Refresh later".into()));
        t.push(&slow(60.0));
        assert_eq!(state(&t), SourceState::Readable);
    }

    #[test]
    fn samples_without_a_reading_make_it_read_in_part() {
        let mut t = Tracker::new();
        // The first sample has no load yet: that is how every start looks, and nothing was missed.
        t.push(&Sample { load: None, ..slow(0.0) });
        feed_all(&mut t, 1, 70, slow);
        let r = Report::build(vec![t.report(T0)], T0);
        assert!(r.complete());
        t.push(&Sample { clock: None, ..slow(71.0) });
        let r = Report::build(vec![t.report(T0)], T0);
        assert_eq!((r.sources[0].skipped, r.sources[0].partial(), r.findings.len()), (1, true, 1));
    }

    #[test]
    fn old_and_too_many_runs_are_not_kept_silently() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 70, slow);
        assert_eq!(t.report(T0 + 70 + 7 * 86_400).observations.len(), 1);
        assert_eq!(t.report(T0 + 71 + 7 * 86_400).observations.len(), 0);
        let mut t = Tracker::new();
        for i in 0..=MAX_RUNS as u32 {
            assert!(!t.dropped);
            feed_all(&mut t, i * 100, i * 100 + 60, slow);
        }
        t.close();
        let r = t.report(T0);
        assert_eq!((r.observations.len(), r.capped), (MAX_RUNS, true));
    }

    #[test]
    fn the_source_answers_on_this_system() {
        // The shared tracker is not fed by the tests.
        let s = CpuLimit.read(T0).state;
        if cfg!(windows) {
            assert!(matches!(s, SourceState::NotReadable(_)));
        } else {
            assert_eq!(s, SourceState::NotAvailable);
        }
    }
}

#[cfg(test)]
mod props {
    //! Rules 93 and 95 for any samples, odd ones included (NaN, a clock that goes back): no panic,
    //! no finding without busy samples over the whole time, and never more time than has passed.

    use super::*;
    use proptest::prelude::*;

    fn figure() -> impl Strategy<Value = Option<f64>> {
        prop_oneof![4 => (0.0..150.0f64).prop_map(Some), 1 => Just(None), 1 => any::<f64>().prop_map(Some)]
    }

    proptest! {
        #![proptest_config(crate::metrics::props::config(256))]

        #[test]
        fn samples_of_any_content(list in proptest::collection::vec((prop_oneof![9 => 0.0..12.0f64, 1 => any::<f64>()], figure(), figure(), figure(), figure()), 0..60), slow in any::<bool>()) {
            let mut t = Tracker::new();
            let mut secs = 0.0;
            for (step, load, clock, limit, plan) in list {
                secs += step;
                let (load, clock) = if slow { (Some(99.0), Some(40.0)) } else { (load, clock) };
                t.push(&Sample { secs, wall: 0, load, clock, limit, plan, on_battery: false });
                let r = t.report(0);
                prop_assert!(r.state == SourceState::Readable || r.observations.is_empty());
                for run in t.done.iter().chain(&t.run) {
                    prop_assert!(run.secs() >= 0.0 && run.secs() <= t.watched + 1e-6);
                    prop_assert!(run.load / run.n >= BUSY_PCT - 1e-6 && run.clock() < LOW_PCT + 1e-6);
                }
            }
        }

        #[test]
        fn a_load_below_the_limit_never_makes_a_finding(clocks in proptest::collection::vec(0.1..200.0f64, 1..200), load in 0.0..79.99f64) {
            let mut t = Tracker::new();
            for (i, c) in clocks.iter().enumerate() {
                t.push(&Sample { secs: i as f64, wall: 0, load: Some(load), clock: Some(*c), ..Sample::default() });
            }
            prop_assert!(t.report(0).observations.is_empty() && t.run.is_none());
        }
    }
}
