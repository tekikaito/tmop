//! The CPU held below its limit (#337, #220): its busy processors ran clearly below their base
//! clock for a longer time.
//!
//! No reader and no thread of its own: the sampler hands every sample to [`feed`], which keeps
//! the load and the clock of each logical processor, as the Performance page shows them, and reads
//! the power plan's CPU limits ([`crate::pro::power::plan_caps`]) only for a sample in which the
//! CPU is busy and slow. All decisions are in [`Tracker`] and [`cause`], which take their time from
//! the samples.
//!
//! Rule 93 (TESTING.md), when the CPU counts as held:
//!
//! - A processor is *busy* when its own load is at least [`CORE_BUSY_PCT`]. A sample is busy when
//!   at least [`BUSY_SHARE`] of the processors are, and *held* when it is busy and the average
//!   clock of the busy processors is below [`LOW_PCT`] of the base clock. A finding needs held
//!   samples without a break for at least [`MIN_SECS`].
//! - Only busy processors are judged, because idle ones run low on purpose: with them in the
//!   average, 16 processors at full clock and 4 idle ones would look like a slow CPU.
//! - The clock is measured against the base clock (`% Processor Performance`), not the highest
//!   boost clock: a CPU may boost above its base clock but is not promised to, and with all cores
//!   busy it normally runs between the two.
//! - Why half of the processors: the price is that a load on only a few cores is not judged.
//! - Why 80 % of the base clock: a CPU at its rated sustained power stays near its base clock, and
//!   the counter wavers by a few per cent. A fifth below is more than that.
//! - Why 60 seconds: a start of a heavy program, a change of the power plan or a wake-up from
//!   sleep settle within seconds.
//!
//! Rule 94, the cause. TMOP names a limit only as a fact beside the clock, and only when, in every
//! sample of the run, there was one, it was below [`LOW_PCT`] of the base clock, and the run's
//! average clock is within [`CAUSE_SLACK`] points of it, above or below:
//!
//! - *The power plan* allows less (the maximum processor state or the maximum processor
//!   frequency, for mains or battery as in use, on every kind of core the CPU has). That is a
//!   setting: information. Microsoft's pages call the state a percentage of the maximum processor
//!   frequency and do not say whether that is the base or the highest clock, so the plan is named
//!   only when the limit fits read either way.
//! - *Windows reports a frequency limit* (`MhzLimit`) below the maximum clock. Microsoft describes
//!   it as the thermal throttle limit, but other limits show there too, so TMOP does not say that
//!   heat is behind it: a warning, and information on battery.
//! - Otherwise the text says that TMOP does not know why, and names what can do it: information,
//!   because an efficiency or quiet mode holds clocks low on purpose and shows in no limit TMOP
//!   reads.
//! - A change between mains and battery ends the run, so a run is on one of them.
//!
//! Rule 95, what was not watched:
//!
//! - TMOP knows only what it sampled itself. The source says how long it watched and how long the
//!   CPU was busy, over the last [`DAYS`] days. Watched for less than [`MIN_SECS`], or without a
//!   reading of each processor's load and clock, the source is "not readable".
//! - It is read in part when the last sample is older than [`STALE`] seconds (paused, asleep), and
//!   when there were gaps between samples: more than [`MAX_GAP`] seconds (a pause, sleep), or a
//!   sample without a reading. A gap ends a run. Gaps, like all times, are kept per hour and
//!   forgotten with their hour after [`DAYS`] days.
//! - Never busy for [`MIN_SECS`] without a break: the source says that the CPU was not busy long
//!   enough to judge, which is not "nothing found".
//! - The last [`MAX_RUNS`] runs are kept.
//! - Linux and macOS: not available yet.

use super::{counted, times, Observation, Rule, Severity, Source, SourceId, SourceReport, SourceState};
use crate::metrics::Snapshot;
use crate::pro::power::PlanCaps;
use std::collections::VecDeque;
use std::sync::Mutex;

/// The least load of a processor (%) at which it counts as busy.
pub const CORE_BUSY_PCT: f64 = 50.0;
/// The least share of the processors (%) that must be busy.
pub const BUSY_SHARE: f64 = 50.0;
/// The clock below which the busy processors count as slow, in per cent of the base clock.
pub const LOW_PCT: f64 = 80.0;
/// How long the CPU must be busy and slow, in seconds.
pub const MIN_SECS: f64 = 60.0;
/// The most seconds between two samples of a run (samples come every 0.25 to 5 seconds).
pub const MAX_GAP: f64 = 10.0;
/// How old the last sample may be at the read, in seconds, before the source says so.
pub const STALE: i64 = 30;
/// How far the average clock may be from a limit named beside it, in points of the base clock.
pub const CAUSE_SLACK: f64 = 3.0;
/// The most finished runs kept.
pub const MAX_RUNS: usize = 100;
/// How many days back a run is reported.
pub const DAYS: u32 = 7;

pub const SOURCE: SourceId = SourceId { id: "cpu-limit", name: "CPU clock under load (while TMOP runs)" };

/// The least and the highest value of a limit, in per cent of the base clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub low: f64,
    pub high: f64,
}

impl Span {
    fn at(v: f64) -> Self {
        Span { low: v, high: v }
    }

    fn with(self, o: Span) -> Self {
        Span { low: self.low.min(o.low), high: self.high.max(o.high) }
    }

    /// Whether every value is below [`LOW_PCT`] and within [`CAUSE_SLACK`] of `clock`.
    fn fits(&self, clock: f64) -> bool {
        self.high < LOW_PCT && clock - self.low <= CAUSE_SLACK && self.high - clock <= CAUSE_SLACK
    }
}

/// What the processors did in one sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cores {
    /// The share of the processors that were busy, 0-100.
    pub busy: f64,
    /// The average clock of those, in per cent of the base clock; 0 when none was.
    pub clock: f64,
}

impl Cores {
    /// From each processor's load (%) and clock (MHz); `None` unless every processor has a load,
    /// every busy one a clock, and the base clock is known.
    pub fn of(loads: &[Option<f32>], mhz: &[u32], base: Option<u32>) -> Option<Self> {
        let base = f64::from(base.filter(|b| *b > 0)?);
        if loads.is_empty() || loads.len() != mhz.len() {
            return None;
        }
        let (mut n, mut sum) = (0u32, 0.0);
        for (load, mhz) in loads.iter().zip(mhz) {
            if f64::from(load.filter(|l| l.is_finite())?) >= CORE_BUSY_PCT {
                if *mhz == 0 {
                    return None;
                }
                n += 1;
                sum += f64::from(*mhz) / base * 100.0;
            }
        }
        Some(Cores { busy: f64::from(n) / loads.len() as f64 * 100.0, clock: if n == 0 { 0.0 } else { sum / f64::from(n) } })
    }
}

/// What one sample says about the CPU.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// The sampler's clock, in seconds.
    pub secs: f64,
    /// The time of day, seconds since 1970 UTC.
    pub wall: i64,
    /// `None` without a reading of each processor.
    pub cores: Option<Cores>,
    /// The frequency limit the system reports, in per cent of the base clock, where it is below the
    /// maximum clock.
    pub limit: Option<f64>,
    /// The power plan's limit, where it has one: both readings of its percentage (rule 94).
    pub plan: Option<Span>,
    /// `None` when the power source was not read.
    pub on_battery: Option<bool>,
}

impl Sample {
    /// The sample's figures from the sampler's, without the power plan.
    pub fn of(snap: &Snapshot, wall: i64) -> Self {
        let cpu = &snap.cpu;
        let share = |mhz: u32| cpu.base_mhz.filter(|b| *b > 0).map(|b| f64::from(mhz) / f64::from(b) * 100.0);
        Sample {
            secs: snap.rate_secs,
            wall,
            cores: Cores::of(&cpu.per_core_pct, &cpu.per_core_mhz, cpu.base_mhz),
            limit: cpu.mhz_limit.filter(|l| *l > 0 && cpu.max_mhz.is_some_and(|m| *l < m)).and_then(share),
            plan: None,
            on_battery: None,
        }
    }

    /// Adds the power source and the power plan's limit: the lower of its state and its frequency,
    /// with the state read as a share of the base clock and as a share of the maximum clock.
    /// Without both clocks the readings cannot be compared, so there is no limit to name.
    pub fn with_plan(mut self, caps: PlanCaps, base_mhz: Option<u32>, max_mhz: Option<u32>) -> Self {
        self.on_battery = Some(caps.on_battery);
        let clocks = base_mhz.filter(|b| *b > 0).zip(max_mhz.filter(|m| *m > 0));
        self.plan = clocks.and_then(|(base, max)| {
            let (base, max) = (f64::from(base), f64::from(max));
            let freq = caps.max_mhz.map(|f| f64::from(f) / base * 100.0);
            let least = |of: f64| [caps.max_state_pct.map(|p| f64::from(p) * of / base), freq].into_iter().flatten().min_by(f64::total_cmp);
            least(base).zip(least(max)).map(|(a, b)| Span::at(a).with(Span::at(b)))
        });
        self
    }

    /// At least [`BUSY_SHARE`] of the processors busy. Never without a reading.
    pub fn busy(&self) -> bool {
        self.cores.is_some_and(|c| c.busy >= BUSY_SHARE)
    }

    /// Busy and clearly below the base clock (rule 93).
    pub fn held(&self) -> bool {
        self.busy() && self.cores.is_some_and(|c| c.clock < LOW_PCT)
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
    busy: f64,
    clock: f64,
    /// The limits seen, while every sample had one.
    limit: Option<Span>,
    plan: Option<Span>,
    /// The same in every sample ([`Tracker::push`]).
    pub on_battery: Option<bool>,
}

impl Run {
    fn new(s: &Sample, c: Cores) -> Self {
        Run { begin: s.secs, end: s.secs, wall: s.wall, n: 1.0, busy: c.busy, clock: c.clock, limit: s.limit.map(Span::at), plan: s.plan, on_battery: s.on_battery }
    }

    fn add(&mut self, s: &Sample, c: Cores) {
        let both = |a: Option<Span>, b: Option<Span>| a.zip(b).map(|(a, b)| a.with(b));
        self.end = s.secs;
        self.wall = s.wall;
        self.n += 1.0;
        self.busy += c.busy;
        self.clock += c.clock;
        self.limit = both(self.limit, s.limit.map(Span::at));
        self.plan = both(self.plan, s.plan);
    }

    /// How long it lasted, in seconds.
    pub fn secs(&self) -> f64 {
        self.end - self.begin
    }

    /// The average clock of the busy processors, in per cent of the base clock.
    pub fn clock(&self) -> f64 {
        self.clock / self.n
    }

    fn long_enough(&self) -> bool {
        self.secs() >= MIN_SECS
    }
}

/// The limit the clock stayed at, as far as a reading shows one, in per cent of the base clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cause {
    PowerPlan(f64),
    SystemLimit(f64),
    Unknown,
}

/// The cause of a run (rule 94).
pub fn cause(r: &Run) -> Cause {
    let fits = |s: Option<Span>| s.filter(|s| s.fits(r.clock())).map(|s| s.high);
    if let Some(p) = fits(r.plan) {
        Cause::PowerPlan(p)
    } else if let Some(l) = fits(r.limit) {
        Cause::SystemLimit(l)
    } else {
        Cause::Unknown
    }
}

fn below_base(_: &str, n: u32) -> String {
    format!("The CPU ran below its base clock while it was busy {}", times(n))
}

static HELD: Rule = Rule { id: "F-cpu-held", testing_rule: 93, severity: Severity::Info, at_next_start: false, is_state: false, describe: below_base };
static HELD_BY_PLAN: Rule = Rule { id: "F-cpu-limited-by-power-plan", testing_rule: 94, severity: Severity::Info, at_next_start: false, is_state: false, describe: below_base };
static HELD_BY_SYSTEM: Rule = Rule { id: "F-cpu-frequency-limit", testing_rule: 94, severity: Severity::Warning, at_next_start: false, is_state: false, describe: below_base };

/// "75 seconds", "12 minutes".
fn length(secs: f64) -> String {
    if secs < 120.0 {
        counted(secs as u64, "second", "seconds")
    } else {
        counted((secs / 60.0) as u64, "minute", "minutes")
    }
}

/// "45 s", "12 min", "3 h 10 min".
fn short(secs: f64) -> String {
    let min = (secs / 60.0) as u64;
    match min {
        0 => format!("{} s", secs as u64),
        1..=59 => format!("{min} min"),
        _ if min % 60 == 0 => format!("{} h", min / 60),
        _ => format!("{} h {} min", min / 60, min % 60),
    }
}

/// The observation of one run (rules 93, 94).
pub fn observe(r: &Run) -> Observation {
    let on = if r.on_battery == Some(true) { ", on battery" } else { "" };
    let ran = format!("at {:.0} % on average for {}{on}", r.clock(), length(r.secs()));
    let (rule, detail) = match cause(r) {
        Cause::PowerPlan(p) => (&HELD_BY_PLAN, format!(": the power plan allows at most {p:.0} % and the clock stayed there, {ran}")),
        Cause::SystemLimit(l) => (&HELD_BY_SYSTEM, format!(": Windows reports a limit of {l:.0} % and the clock stayed there, {ran}. TMOP does not know whether heat, power or a setting is behind the limit")),
        Cause::Unknown => (&HELD, format!(": {ran}. TMOP does not know why: a power mode, an efficiency mode, heat or a power limit can do this")),
    };
    let mut data = vec![
        ("Seconds".to_string(), format!("{:.0}", r.secs())),
        ("AverageClockPercentOfBase".into(), format!("{:.1}", r.clock())),
        ("BusyProcessorsPercent".into(), format!("{:.1}", r.busy / r.n)),
        ("OnBattery".into(), r.on_battery.map_or("not read".into(), |b| b.to_string())),
    ];
    for (name, span) in [("PowerPlanLimitPercentOfBase", r.plan), ("SystemLimitPercentOfBase", r.limit)] {
        data.push((name.into(), span.map_or("none in every sample".into(), |s| if s.low == s.high { format!("{:.1}", s.high) } else { format!("{:.1} to {:.1}", s.low, s.high) })));
    }
    Observation { rule, subject: String::new(), time: r.wall, data, detail: Some(detail), severity: (r.on_battery == Some(true)).then_some(Severity::Info), forgeable: false }
}

/// The seconds of one hour of the day's clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Hour {
    /// Hours since 1970.
    hour: i64,
    watched: f64,
    busy: f64,
    /// Not watched between two samples, or up to a sample without a reading.
    gap: f64,
}

/// Follows the samples (rules 93, 95).
#[derive(Clone, Debug)]
pub struct Tracker {
    last: Option<Sample>,
    run: Option<Run>,
    done: VecDeque<Run>,
    /// The time of day of the last run that was dropped to make room.
    dropped: Option<i64>,
    hours: VecDeque<Hour>,
    /// When the busy samples without a break began.
    busy_since: Option<f64>,
    /// The time of day at which the CPU had last been busy long enough to judge.
    judged: Option<i64>,
    /// A sample with a reading was seen.
    started: bool,
}

impl Tracker {
    pub const fn new() -> Self {
        Tracker { last: None, run: None, done: VecDeque::new(), dropped: None, hours: VecDeque::new(), busy_since: None, judged: None, started: false }
    }

    /// The entry of the hour of `wall`, with those older than [`DAYS`] days dropped.
    fn hour(&mut self, wall: i64) -> &mut Hour {
        let hour = wall.div_euclid(3600);
        self.hours.retain(|h| h.hour >= hour.saturating_sub(i64::from(DAYS) * 24));
        let i = match self.hours.iter().position(|h| h.hour == hour) {
            Some(i) => i,
            None => {
                // More than the hours of the range only when the clock was set back.
                if self.hours.len() > DAYS as usize * 24 {
                    self.hours.pop_front();
                }
                self.hours.push_back(Hour { hour, ..Hour::default() });
                self.hours.len() - 1
            }
        };
        &mut self.hours[i]
    }

    pub fn push(&mut self, s: &Sample) {
        let step = self.last.map(|l| s.secs - l.secs);
        // NaN and a clock that went back are no span.
        let step = step.filter(|d| d.is_finite() && *d > 0.0);
        let joined = step.filter(|d| *d <= MAX_GAP && s.cores.is_some() && self.last.is_some_and(|l| l.cores.is_some()));
        let was_busy = self.last.is_some_and(|l| l.busy());
        self.last = Some(*s);
        if joined.is_none() {
            self.close();
            self.busy_since = None;
        }
        // A start without a reading (the first sample has no load yet) is no gap.
        if self.started {
            let h = self.hour(s.wall);
            match (joined, step) {
                (Some(d), _) => {
                    h.watched += d;
                    if was_busy && s.busy() {
                        h.busy += d;
                    }
                }
                (None, Some(d)) => h.gap += d,
                (None, None) => {}
            }
        }
        let Some(cores) = s.cores else { return };
        self.started = true;
        if !s.busy() {
            self.busy_since = None;
        } else if s.secs - *self.busy_since.get_or_insert(s.secs) >= MIN_SECS {
            self.judged = Some(s.wall);
        }
        if !s.held() || self.run.is_some_and(|r| r.on_battery != s.on_battery) {
            self.close();
        }
        if s.held() {
            match self.run.as_mut() {
                Some(r) => r.add(s, cores),
                None => self.run = Some(Run::new(s, cores)),
            }
        }
    }

    /// Ends the run and keeps it if it was long enough.
    fn close(&mut self) {
        if let Some(r) = self.run.take().filter(Run::long_enough) {
            if self.done.len() == MAX_RUNS {
                self.dropped = self.done.pop_front().map(|r| r.wall);
            }
            self.done.push_back(r);
        }
    }

    /// The source's report at `now` (rule 95).
    pub fn report(&self, now: i64) -> SourceReport {
        let not = |why: String| SourceReport::without(SOURCE, SourceState::NotReadable(why), DAYS);
        let Some(last) = self.last.filter(|_| self.started) else {
            return not("TMOP has no reading of each processor's load and clock".into());
        };
        let oldest = now.saturating_sub(i64::from(DAYS) * 86_400);
        let sum = |of: fn(&Hour) -> f64| self.hours.iter().filter(|h| h.hour >= oldest.div_euclid(3600)).map(of).sum::<f64>();
        let (watched, busy, gap) = (sum(|h| h.watched), sum(|h| h.busy), sum(|h| h.gap));
        let since = now.saturating_sub(last.wall);
        if watched < MIN_SECS {
            let old = if since > STALE { format!(", and the last sample is {} old (TMOP was paused or the PC asleep)", short(since as f64)) } else { String::new() };
            return not(format!("TMOP has watched the CPU for {} so far and needs {MIN_SECS:.0} s{old}; press Refresh later", short(watched)));
        }
        let mut why = Vec::new();
        if since > STALE {
            why.push(format!("nothing watched for the last {} (TMOP was paused or the PC asleep)", short(since as f64)));
        }
        if last.cores.is_none() {
            why.push("the last sample had no reading of each processor".into());
        }
        if gap > 0.0 {
            why.push(format!("not watched for {} in between (pauses, sleep or samples without a reading)", short(gap)));
        }
        let failed = !why.is_empty();
        if self.judged.is_none_or(|t| t < oldest) {
            why.push(format!("the CPU was never busy for {MIN_SECS:.0} s without a break, which is not long enough to judge"));
        }
        let observations = self.done.iter().chain(self.run.as_ref().filter(|r| r.long_enough())).filter(|r| r.wall >= oldest).map(observe).collect();
        SourceReport {
            observations,
            capped: self.dropped.is_some_and(|t| t >= oldest),
            stopped: (!why.is_empty()).then(|| why.join("; ")),
            by_design: !failed,
            scope: Some(format!("watched {}, busy {}", short(watched), short(busy))),
            ..SourceReport::without(SOURCE, SourceState::Readable, DAYS)
        }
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
    if cfg!(windows) {
        feed_into(&TRACKER, snap, wall, crate::pro::power::plan_caps);
    }
}

/// [`feed`] with the tracker and the reading of the power plan given; the plan is read only for a
/// sample that is held.
fn feed_into(tracker: &Mutex<Tracker>, snap: &Snapshot, wall: i64, caps: impl FnOnce() -> Option<PlanCaps>) {
    let mut s = Sample::of(snap, wall);
    if s.held() {
        if let Some(caps) = caps() {
            s = s.with_plan(caps, snap.cpu.base_mhz, snap.cpu.max_mhz);
        }
    }
    tracker.lock().unwrap_or_else(|e| e.into_inner()).push(&s);
}

/// The last sample the shared tracker took in, for the test of the sampler's hook.
#[cfg(all(test, windows))]
pub fn last_fed() -> Option<Sample> {
    TRACKER.lock().unwrap_or_else(|e| e.into_inner()).last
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

    /// Every processor busy at half the base clock.
    fn slow(secs: f64) -> Sample {
        at(secs, 100.0, 50.0)
    }

    fn at(secs: f64, busy: f64, clock: f64) -> Sample {
        Sample { secs, wall: T0 + secs as i64, cores: Some(Cores { busy, clock }), on_battery: Some(false), ..Sample::default() }
    }

    fn idle(secs: f64) -> Sample {
        at(secs, 0.0, 0.0)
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

    /// The report `later` seconds after the last sample.
    fn status(t: &Tracker, later: i64) -> crate::findings::SourceStatus {
        Report::build(vec![t.report(t.last.unwrap().wall + later)], T0).sources.remove(0)
    }

    #[test]
    fn busy_and_slow_for_a_minute_is_a_finding() {
        let f = after(60, slow);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].text, "The CPU ran below its base clock while it was busy once: at 50 % on average for 60 seconds. TMOP does not know why: a power mode, an efficiency mode, heat or a power limit can do this");
        assert_eq!((f[0].severity, f[0].testing_rule, f[0].last), (Severity::Info, 93, T0 + 60), "a cause that is not known is no warning");
        assert!(after(3 * 60, slow)[0].text.contains("for 3 minutes."));
    }

    /// Each threshold on both sides (rule 93).
    #[test]
    fn the_thresholds_on_both_sides() {
        assert_eq!((CORE_BUSY_PCT, BUSY_SHARE, LOW_PCT, MIN_SECS, MAX_GAP, STALE), (50.0, 50.0, 80.0, 60.0, 10.0, 30));
        let found = |busy, clock| after(100, move |s| at(s, busy, clock)).len();
        assert_eq!((found(49.9, 50.0), found(50.0, 50.0)), (0, 1));
        assert_eq!((found(100.0, 80.0), found(100.0, 79.9)), (0, 1));
        assert_eq!((after(59, slow).len(), after(60, slow).len()), (0, 1));
        let gap = |g: f64| after(20, move |s| Sample { secs: s * g, ..slow(s) }).len();
        assert_eq!((gap(10.0), gap(10.1)), (1, 0));
    }

    /// The made-up case of the review: 16 of 20 processors busy at 97 % of the base clock and 4 idle
    /// at 5 % average 78.6 %, which says nothing about the busy ones.
    #[test]
    fn only_busy_processors_are_judged() {
        let twenty = |busy_mhz: u32| {
            let loads: Vec<Option<f32>> = (0..20).map(|i| Some(if i < 16 { 100.0 } else { 0.0 })).collect();
            let mhz: Vec<u32> = (0..20).map(|i| if i < 16 { busy_mhz } else { 50 }).collect();
            Cores::of(&loads, &mhz, Some(1000)).unwrap()
        };
        assert_eq!(twenty(970), Cores { busy: 80.0, clock: 97.0 });
        assert!(after(600, |s| Sample { cores: Some(twenty(970)), ..slow(s) }).is_empty());
        assert_eq!(after(600, |s| Sample { cores: Some(twenty(700)), ..slow(s) }).len(), 1);
        // A processor counts from half load on.
        assert_eq!(Cores::of(&[Some(50.0), Some(49.9)], &[600, 100], Some(1000)), Some(Cores { busy: 50.0, clock: 60.0 }));
        assert_eq!(Cores::of(&[Some(3.0)], &[0], Some(1000)), Some(Cores { busy: 0.0, clock: 0.0 }), "an idle one needs no clock");
        for (loads, mhz, base) in [(vec![], vec![], Some(1000)), (vec![Some(90.0)], vec![], Some(1000)), (vec![Some(90.0), None], vec![500, 500], Some(1000)), (vec![Some(90.0)], vec![0], Some(1000)), (vec![Some(f32::NAN)], vec![500], Some(1000)), (vec![Some(90.0)], vec![500], None), (vec![Some(90.0)], vec![500], Some(0))] {
            assert_eq!(Cores::of(&loads, &mhz, base), None, "{loads:?} {mhz:?} {base:?}");
        }
    }

    #[test]
    fn a_boosting_or_nominal_clock_is_no_finding() {
        for clock in [85.0, 100.0, 140.0] {
            assert!(after(600, |s| at(s, 100.0, clock)).is_empty());
        }
    }

    #[test]
    fn one_other_sample_or_a_missing_reading_ends_the_run() {
        for odd in [idle(50.0), at(50.0, 100.0, 110.0), Sample { cores: None, ..slow(50.0) }] {
            assert!(after(100, |s| if s == 50.0 { odd } else { slow(s) }).is_empty(), "two runs of less than a minute");
        }
    }

    #[test]
    fn two_runs_are_one_finding_seen_twice() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 70, slow);
        feed_all(&mut t, 71, 80, idle);
        feed_all(&mut t, 81, 200, slow);
        let f = findings(&t);
        assert_eq!((f.len(), f[0].count, f[0].first, f[0].last), (1, 2, T0 + 70, T0 + 200));
    }

    // ---- Rule 94 --------------------------------------------------------------------------------

    #[test]
    fn a_limit_of_the_power_plan_is_information_and_a_fact() {
        let f = after(90, |s| Sample { plan: Some(Span::at(48.0)), limit: Some(48.0), ..slow(s) });
        assert_eq!((f[0].rule, f[0].severity, f[0].testing_rule), ("F-cpu-limited-by-power-plan", Severity::Info, 94));
        assert_eq!(f[0].text, "The CPU ran below its base clock while it was busy once: the power plan allows at most 48 % and the clock stayed there, at 50 % on average for 90 seconds");
    }

    #[test]
    fn a_limit_the_system_reports_is_a_warning_but_not_heat() {
        let f = after(90, |s| Sample { limit: Some(52.0), ..slow(s) });
        assert_eq!((f[0].rule, f[0].severity, f[0].testing_rule), ("F-cpu-frequency-limit", Severity::Warning, 94));
        assert_eq!(f[0].text, "The CPU ran below its base clock while it was busy once: Windows reports a limit of 52 % and the clock stayed there, at 50 % on average for 90 seconds. TMOP does not know whether heat, power or a setting is behind the limit");
    }

    #[test]
    fn a_limit_is_named_only_when_the_clock_stayed_at_it() {
        assert_eq!(CAUSE_SLACK, 3.0);
        let with = |clock, plan: Option<f64>, limit: Option<f64>| {
            let s = Sample { plan: plan.map(Span::at), limit, ..at(0.0, 100.0, clock) };
            cause(&Run::new(&s, s.cores.unwrap()))
        };
        // The review's three cases: a limit above the threshold, and a clock above its limit.
        assert_eq!(with(79.0, Some(88.0), None), Cause::Unknown);
        assert_eq!(with(49.0, Some(40.0), None), Cause::Unknown);
        assert_eq!(with(79.0, None, Some(88.0)), Cause::Unknown);
        // The slack on both sides.
        assert_eq!(with(50.0, Some(53.0), None), Cause::PowerPlan(53.0));
        assert_eq!(with(50.0, Some(53.1), None), Cause::Unknown);
        assert_eq!(with(50.0, Some(47.0), None), Cause::PowerPlan(47.0));
        assert_eq!(with(50.0, Some(46.9), None), Cause::Unknown);
        assert_eq!(with(50.0, None, Some(53.0)), Cause::SystemLimit(53.0));
        assert_eq!(with(50.0, None, Some(46.9)), Cause::Unknown);
        // A limit of 80 % does not explain a clock below 80 %.
        assert_eq!(with(79.5, Some(80.0), Some(80.0)), Cause::Unknown);
        assert_eq!(with(79.5, Some(79.9), None), Cause::PowerPlan(79.9));
        assert_eq!(with(50.0, Some(90.0), Some(50.0)), Cause::SystemLimit(50.0));
    }

    #[test]
    fn a_limit_must_hold_in_every_sample() {
        let f = after(90, |s| Sample { plan: (s != 30.0).then_some(Span::at(50.0)), limit: (s != 60.0).then_some(50.0), ..slow(s) });
        assert_eq!(f[0].rule, "F-cpu-held");
        // A limit that moved: its average would fit, but the clock did not stay at it.
        let f = after(90, |s| Sample { limit: Some(if s < 45.0 { 30.0 } else { 70.0 }), ..slow(s) });
        assert_eq!(f[0].rule, "F-cpu-held");
    }

    /// Microsoft's pages do not say what the plan's percentage is of, so it must fit both ways.
    #[test]
    fn the_plans_percentage_is_read_both_ways() {
        let caps = |max_state_pct, max_mhz| PlanCaps { max_state_pct, max_mhz, on_battery: false };
        let plan = |c, base, max| slow(0.0).with_plan(c, base, max).plan;
        assert_eq!(plan(caps(None, None), Some(3000), Some(3000)), None);
        assert_eq!(plan(caps(Some(70), None), Some(3000), Some(3000)), Some(Span::at(70.0)));
        assert_eq!(plan(caps(Some(70), Some(1500)), Some(3000), Some(3000)), Some(Span::at(50.0)), "the lower one");
        assert_eq!(plan(caps(Some(50), None), Some(3000), Some(4500)), Some(Span { low: 50.0, high: 75.0 }));
        assert_eq!(plan(caps(Some(50), None), Some(3000), None), None, "nothing to compare with");
        assert_eq!(plan(caps(Some(50), None), None, Some(4500)), None);
        for clock in [50.0, 75.0] {
            let f = after(90, |s| at(s, 100.0, clock).with_plan(caps(Some(50), None), Some(3000), Some(4500)));
            assert_eq!(f[0].rule, "F-cpu-held", "it fits only one way");
        }
        let f = after(90, |s| slow(s).with_plan(caps(Some(50), None), Some(3000), Some(3000)));
        assert_eq!(f[0].rule, "F-cpu-limited-by-power-plan");
    }

    #[test]
    fn a_run_on_battery_is_information() {
        let f = after(90, |s| Sample { on_battery: Some(true), limit: Some(50.0), ..slow(s) });
        assert_eq!((f[0].rule, f[0].severity), ("F-cpu-frequency-limit", Severity::Info));
        assert!(f[0].text.contains("for 90 seconds, on battery."));
    }

    /// One sample on battery does not turn a mains run into information: the change ends the run.
    #[test]
    fn a_change_of_the_power_source_ends_the_run() {
        let limited = |s: f64, on_battery| Sample { on_battery, limit: Some(50.0), ..slow(s) };
        let f = after(161, |s| limited(s, Some(s > 160.0)));
        assert_eq!((f.len(), f[0].severity, f[0].last), (1, Severity::Warning, T0 + 160));
        assert!(!f[0].text.contains("battery"));
        assert!(after(100, |s| limited(s, Some(s >= 50.0))).is_empty(), "each part is too short");
        assert!(after(100, |s| limited(s, (s != 50.0).then_some(true))).is_empty(), "not read is not on battery");
    }

    fn snapshot(secs: f64, load: f32, mhz: u32) -> Snapshot {
        let mut snap = Snapshot { rate_secs: secs, ..Snapshot::default() };
        snap.cpu.per_core_pct = vec![Some(load); 4];
        snap.cpu.per_core_mhz = vec![mhz; 4];
        snap.cpu.base_mhz = Some(3000);
        snap.cpu.max_mhz = Some(3000);
        snap
    }

    #[test]
    fn the_sample_takes_the_samplers_figures() {
        let empty = Snapshot { rate_secs: 7.0, ..Snapshot::default() };
        assert_eq!(Sample::of(&empty, 5), Sample { secs: 7.0, wall: 5, ..Sample::default() }, "nothing read stays nothing");
        assert!(!Sample::of(&empty, 5).held());
        let mut snap = snapshot(7.0, 90.0, 1800);
        snap.cpu.mhz_limit = Some(3000);
        let s = Sample::of(&snap, 5);
        assert_eq!((s.cores, s.limit), (Some(Cores { busy: 100.0, clock: 60.0 }), None), "a limit at the maximum is none");
        assert!(s.held());
        snap.cpu.mhz_limit = Some(1800);
        assert_eq!(Sample::of(&snap, 5).limit, Some(60.0));
    }

    /// The plan is read for a held sample, and only then; its limit and power source go in.
    #[test]
    fn feeding_reads_the_plan_only_while_held() {
        let t = Mutex::new(Tracker::new());
        feed_into(&t, &snapshot(1.0, 5.0, 1800), 1, || panic!("idle: the plan is not read"));
        feed_into(&t, &snapshot(2.0, 90.0, 3000), 2, || panic!("not slow: the plan is not read"));
        for battery in [false, true] {
            feed_into(&t, &snapshot(3.0, 90.0, 1800), 3, || Some(PlanCaps { max_state_pct: Some(60), max_mhz: None, on_battery: battery }));
            let run = t.lock().unwrap().run.unwrap();
            assert_eq!((run.on_battery, run.plan), (Some(battery), Some(Span::at(60.0))));
        }
    }

    // ---- Rule 95 --------------------------------------------------------------------------------

    #[test]
    fn what_was_not_watched_is_not_readable() {
        let none = SourceState::NotReadable("TMOP has no reading of each processor's load and clock".into());
        assert_eq!(Tracker::new().report(T0).state, none);
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 600, |s| Sample { cores: None, ..slow(s) });
        assert_eq!(t.report(T0).state, none, "without a reading, however long");
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 59, idle);
        assert_eq!(status(&t, 1).state, SourceState::NotReadable("TMOP has watched the CPU for 59 s so far and needs 60 s; press Refresh later".into()));
        assert_eq!(status(&t, 600).state, SourceState::NotReadable("TMOP has watched the CPU for 59 s so far and needs 60 s, and the last sample is 10 min old (TMOP was paused or the PC asleep); press Refresh later".into()));
        t.push(&slow(60.0));
        assert_eq!(status(&t, 1).state, SourceState::Readable);
    }

    #[test]
    fn the_source_says_how_long_it_watched_and_how_long_the_cpu_was_busy() {
        let mut t = Tracker::new();
        // The first sample has no load yet: that is how every start looks, and nothing was missed.
        t.push(&Sample { cores: None, ..slow(0.0) });
        feed_all(&mut t, 1, 10_681, idle);
        feed_all(&mut t, 10_682, 11_402, |s| at(s, 100.0, 100.0));
        let s = status(&t, 2);
        assert_eq!(s.scope.as_deref(), Some("watched 3 h 10 min, busy 12 min"));
        assert!(s.complete());
        assert_eq!([short(0.0), short(59.9), short(60.0), short(3599.0), short(7200.0)], ["0 s", "59 s", "1 min", "59 min", "2 h"]);
    }

    /// The review's case: an idle CPU for 61 seconds is no "nothing found", neither then nor ten
    /// hours later without a sample.
    #[test]
    fn an_idle_cpu_was_not_judged() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 61, idle);
        let s = status(&t, 1);
        assert_eq!(s.stopped.as_deref(), Some("the CPU was never busy for 60 s without a break, which is not long enough to judge"));
        assert!(s.partial() && s.by_design, "nothing failed");
        let s = status(&t, 36_000);
        assert_eq!(s.stopped.as_deref(), Some("nothing watched for the last 10 h (TMOP was paused or the PC asleep); the CPU was never busy for 60 s without a break, which is not long enough to judge"));
        assert!(s.partial() && !s.by_design);
        // Busy for a minute, at any clock: judged, and forgotten after seven days.
        feed_all(&mut t, 62, 121, |s| at(s, 100.0, 100.0));
        assert!(!status(&t, 1).complete(), "59 seconds");
        t.push(&at(122.0, 100.0, 100.0));
        assert!(status(&t, 1).complete());
        feed_all(&mut t, 123, 200, idle);
        assert!(status(&t, 1).complete());
    }

    #[test]
    fn an_old_last_sample_makes_it_read_in_part() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 100, |s| at(s, 100.0, 100.0));
        assert!(status(&t, STALE).complete());
        assert!(status(&t, STALE + 1).partial());
    }

    #[test]
    fn gaps_make_it_read_in_part_until_they_age_out() {
        let fast = |s: f64| at(s, 100.0, 100.0);
        let gaps = |t: &Tracker| status(t, 1).stopped;
        for (odd, text) in [(Sample { cores: None, ..fast(101.0) }, "2 s"), (fast(3700.0), "1 h")] {
            let mut t = Tracker::new();
            feed_all(&mut t, 0, 100, fast);
            t.push(&odd);
            let next = odd.secs as u32 + 1;
            feed_all(&mut t, next, next + 100, fast);
            assert_eq!(gaps(&t), Some(format!("not watched for {text} in between (pauses, sleep or samples without a reading)")));
            // A week of samples later (every 9 seconds, to keep the test short) it is forgotten.
            let week = u32::from(DAYS as u16) * 86_400 + 2 * 3600;
            for s in (next + 101..next + week).step_by(9) {
                t.push(&fast(f64::from(s)));
            }
            assert_eq!(gaps(&t), None);
            assert!(t.hours.len() <= DAYS as usize * 24 + 1);
        }
    }

    #[test]
    fn a_sleep_is_not_time_under_load() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 40, slow);
        feed_all(&mut t, 4000, 4040, slow);
        assert!(findings(&t).is_empty());
        assert_eq!(status(&t, 0).scope.as_deref(), Some("watched 1 min, busy 1 min"));
        assert!(status(&t, 0).stopped.unwrap().contains("never busy for 60 s"), "80 seconds in two parts");
    }

    #[test]
    fn old_and_too_many_runs_are_not_kept_silently() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 70, slow);
        feed_all(&mut t, 71, 71 + 8000, idle);
        assert_eq!(t.report(T0 + 70 + 7 * 86_400).observations.len(), 1);
        assert_eq!(t.report(T0 + 71 + 7 * 86_400).observations.len(), 0);
        let mut t = Tracker::new();
        for i in 0..=MAX_RUNS as u32 {
            assert!(t.dropped.is_none());
            feed_all(&mut t, i * 100, i * 100 + 60, slow);
        }
        t.close();
        let r = t.report(T0);
        assert_eq!((r.observations.len(), r.capped), (MAX_RUNS, true));
    }

    #[test]
    fn the_source_answers_on_this_system() {
        // The shared tracker is fed at most a few seconds by the tests (the sampler's hook).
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
    //! Rules 93 and 95 for any samples, odd ones included (NaN, clocks that go back): no panic, no
    //! finding without busy samples over the whole time, and never more time than has passed.

    use super::*;
    use proptest::prelude::*;

    fn figure() -> impl Strategy<Value = Option<f64>> {
        prop_oneof![4 => (0.0..150.0f64).prop_map(Some), 1 => Just(None), 1 => any::<f64>().prop_map(Some)]
    }

    proptest! {
        #![proptest_config(crate::metrics::props::config(256))]

        #[test]
        fn samples_of_any_content(list in proptest::collection::vec((prop_oneof![9 => 0.0..12.0f64, 1 => any::<f64>()], prop_oneof![9 => 0..100_000i64, 1 => any::<i64>()], figure(), figure(), figure(), figure()), 0..60), slow in any::<bool>()) {
            let mut t = Tracker::new();
            let mut secs = 0.0;
            for (step, wall, busy, clock, limit, plan) in list {
                secs += step;
                let cores = if slow { Some(Cores { busy: 99.0, clock: 40.0 }) } else { busy.zip(clock).map(|(busy, clock)| Cores { busy, clock }) };
                t.push(&Sample { secs, wall, cores, limit, plan: plan.map(Span::at), on_battery: None });
                let r = t.report(wall);
                prop_assert!(r.state == SourceState::Readable || r.observations.is_empty());
                prop_assert!(t.hours.len() <= DAYS as usize * 24 + 1);
                for run in t.done.iter().chain(&t.run) {
                    prop_assert!(run.secs() >= 0.0);
                    prop_assert!(run.busy / run.n >= BUSY_SHARE - 1e-6 && run.clock() < LOW_PCT + 1e-6);
                }
            }
        }

        /// Idle processors, at any clock, never make a finding, and never change what the busy ones say.
        #[test]
        fn idle_processors_say_nothing(busy in proptest::collection::vec(1u32..5000, 1..20), idle in proptest::collection::vec((0.0..49.9f32, 0u32..5000), 0..20)) {
            let loads: Vec<Option<f32>> = busy.iter().map(|_| Some(90.0)).chain(idle.iter().map(|i| Some(i.0))).collect();
            let mhz: Vec<u32> = busy.iter().copied().chain(idle.iter().map(|i| i.1)).collect();
            let all = Cores::of(&loads, &mhz, Some(3000)).unwrap();
            let alone = Cores::of(&loads[..busy.len()], &busy, Some(3000)).unwrap();
            prop_assert_eq!(all.clock, alone.clock);
            prop_assert!((all.busy - 100.0 * busy.len() as f64 / loads.len() as f64).abs() < 1e-9);
            let only = Cores::of(&loads[busy.len()..], &mhz[busy.len()..], Some(3000));
            prop_assert!(only.is_none_or(|c| c.busy == 0.0));
        }
    }
}
