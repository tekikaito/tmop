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
//! - On a CPU with two or more kinds of cores only those of the highest efficiency class (the
//!   performance cores) are judged and counted. Whether Windows gives an efficiency core's clock
//!   against its own base clock or the performance cores' is not known, so TMOP says nothing about
//!   those cores. Nobody has tried this on such a CPU yet.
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
//! Rule 94, the cause. A limit *fits* when, in every sample of the run, there was one, it was below
//! [`LOW_PCT`] of the base clock, and the lowest and the highest clock of any busy processor in any
//! sample are within [`CAUSE_SLACK`] points of it. An average alone proves nothing: a clock that
//! swings between 25 % and 75 % did not stay at 50 %.
//!
//! - *The power plan's maximum processor frequency* fits: the text says that the plan allows no more
//!   and the clock stayed there. That is a setting: information.
//! - *The power plan's maximum processor state* fits: the text states both figures and that TMOP
//!   cannot tell whether the setting explains it: information. Microsoft's pages call the state a
//!   percentage of the maximum processor frequency and do not say whether that is the base or the
//!   highest clock, and the maximum clock Windows reports can be just the base clock.
//! - *Windows reports a frequency limit* (`MhzLimit`) below the maximum clock, and it fits. Microsoft
//!   describes it as the thermal throttle limit, but other limits show there too, so TMOP does not
//!   say that heat is behind it: a warning, and information on battery.
//! - Otherwise the text says that TMOP does not know why, and names what can do it: information,
//!   because an efficiency or quiet mode holds clocks low on purpose and shows in no limit TMOP
//!   reads.
//! - A change between mains and battery ends the run, and runs on battery are a finding of their own.
//!
//! Rule 95, what was not watched:
//!
//! - TMOP knows only what it sampled itself. The source says how long it watched and how long the
//!   CPU was busy, over the last [`DAYS`] days. Watched for less than [`MIN_SECS`], or without a
//!   reading of each processor's load and clock, the source is "not readable".
//! - It is also "not readable" with more than one processor group (more than 64 processors; the
//!   sampler reads the clocks of the first group only), and when Windows does not say which
//!   processor is of which kind.
//! - It is read in part when the last reading is older than [`STALE`] seconds, and when there were
//!   gaps of [`MAX_GAP`] seconds or more between readings. A pause or sleep is nothing that went
//!   wrong ([`SourceReport::by_design`]); samples that come without a reading are. Any break ends a
//!   run. All times come from the sampler's own clock, never from the time of day, are kept per hour
//!   and forgotten with their hour after [`DAYS`] days.
//! - Never busy for [`MIN_SECS`] without a break: the source says that the CPU was not busy long
//!   enough to judge, which is not "nothing found".
//! - The last [`MAX_RUNS`] runs are kept.
//! - Linux and macOS: not available yet.

use super::{counted, times, Observation, Rule, Severity, Source, SourceId, SourceReport, SourceState};
use crate::metrics::Snapshot;
use crate::pro::inventory::Layout;
use crate::pro::power::PlanCaps;
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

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
/// How old the last reading may be at the read, in seconds, before the source says so.
pub const STALE: f64 = 30.0;
/// How far any clock may be from a limit named beside it, in points of the base clock.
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

    /// Whether this limit was always below [`LOW_PCT`] and every one of `clocks` within
    /// [`CAUSE_SLACK`] of it (rule 94).
    fn fits(&self, clocks: Span) -> bool {
        self.high < LOW_PCT && clocks.high - self.low <= CAUSE_SLACK && self.high - clocks.low <= CAUSE_SLACK
    }
}

/// Which processors are judged: those of the highest efficiency class (rule 93). The reason when that
/// cannot be told (rule 95).
pub fn judged(layout: Option<&Layout>) -> Result<Vec<bool>, &'static str> {
    let l = layout.ok_or("Windows did not say which kinds of cores the CPU has")?;
    if l.groups > 1 {
        return Err("more than 64 processors");
    }
    let best = l.classes.iter().max();
    Ok(l.classes.iter().map(|c| Some(c) == best).collect())
}

/// What the judged processors did in one sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cores {
    /// The share of the processors that were busy, 0-100.
    pub busy: f64,
    /// The average clock of those, in per cent of the base clock; 0 when none was.
    pub clock: f64,
    /// The lowest and the highest clock of those.
    pub clocks: Span,
}

impl Cores {
    /// From each processor's load (%) and clock (MHz), those of the `judged` only; `None` unless
    /// each of these has a load, every busy one a clock, and the base clock is known.
    pub fn of(loads: &[Option<f32>], mhz: &[u32], base: Option<u32>, judged: &[bool]) -> Option<Self> {
        let base = f64::from(base.filter(|b| *b > 0)?);
        if loads.len() != mhz.len() || loads.len() != judged.len() {
            return None;
        }
        let (mut all, mut n, mut sum, mut clocks) = (0u32, 0u32, 0.0, None::<Span>);
        for ((load, mhz), _) in loads.iter().zip(mhz).zip(judged).filter(|(_, j)| **j) {
            all += 1;
            if f64::from(load.filter(|l| l.is_finite())?) >= CORE_BUSY_PCT {
                if *mhz == 0 {
                    return None;
                }
                let clock = f64::from(*mhz) / base * 100.0;
                n += 1;
                sum += clock;
                clocks = Some(clocks.map_or(Span::at(clock), |c| c.with(Span::at(clock))));
            }
        }
        let clock = if n == 0 { 0.0 } else { sum / f64::from(n) };
        (all > 0).then(|| Cores { busy: f64::from(n) / f64::from(all) * 100.0, clock, clocks: clocks.unwrap_or(Span::at(0.0)) })
    }
}

/// What one sample says about the CPU.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// The sampler's clock, in seconds.
    pub secs: f64,
    /// `None` without a reading of each judged processor.
    pub cores: Option<Cores>,
    /// The frequency limit the system reports, in per cent of the base clock, where it is below the
    /// maximum clock.
    pub limit: Option<f64>,
    /// The power plan's maximum processor frequency, in per cent of the base clock, where it has one.
    pub plan: Option<f64>,
    /// The power plan's maximum processor state, in its own per cent, where it is below 100.
    pub state: Option<f64>,
    /// `None` when the power source was not read.
    pub on_battery: Option<bool>,
}

impl Sample {
    /// The sample's figures from the sampler's, without the power plan.
    pub fn of(snap: &Snapshot, judged: &[bool]) -> Self {
        let cpu = &snap.cpu;
        let share = |mhz: u32| cpu.base_mhz.filter(|b| *b > 0).map(|b| f64::from(mhz) / f64::from(b) * 100.0);
        Sample {
            secs: snap.rate_secs,
            cores: Cores::of(&cpu.per_core_pct, &cpu.per_core_mhz, cpu.base_mhz, judged),
            limit: cpu.mhz_limit.filter(|l| *l > 0 && cpu.max_mhz.is_some_and(|m| *l < m)).and_then(share),
            plan: None,
            state: None,
            on_battery: None,
        }
    }

    /// Adds the power source and the power plan's two limits.
    pub fn with_plan(mut self, caps: PlanCaps, base_mhz: Option<u32>) -> Self {
        self.on_battery = Some(caps.on_battery);
        self.plan = base_mhz.filter(|b| *b > 0).zip(caps.max_mhz).map(|(b, f)| f64::from(f) / f64::from(b) * 100.0);
        self.state = caps.max_state_pct.map(f64::from);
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
    n: f64,
    busy: f64,
    clock: f64,
    /// The lowest and the highest clock of any busy processor in any sample.
    clocks: Span,
    /// The limits seen, while every sample had one.
    limit: Option<Span>,
    plan: Option<Span>,
    state: Option<Span>,
    /// The same in every sample ([`Tracker::push`]).
    pub on_battery: Option<bool>,
}

impl Run {
    fn new(s: &Sample, c: Cores) -> Self {
        Run { begin: s.secs, end: s.secs, n: 1.0, busy: c.busy, clock: c.clock, clocks: c.clocks, limit: s.limit.map(Span::at), plan: s.plan.map(Span::at), state: s.state.map(Span::at), on_battery: s.on_battery }
    }

    fn add(&mut self, s: &Sample, c: Cores) {
        let both = |a: Option<Span>, b: Option<Span>| a.zip(b).map(|(a, b)| a.with(b));
        self.end = s.secs;
        self.n += 1.0;
        self.busy += c.busy;
        self.clock += c.clock;
        self.clocks = self.clocks.with(c.clocks);
        self.limit = both(self.limit, s.limit.map(Span::at));
        self.plan = both(self.plan, s.plan.map(Span::at));
        self.state = both(self.state, s.state.map(Span::at));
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

/// The limit that fits a run, in per cent (rule 94).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cause {
    /// The plan's maximum processor frequency, of the base clock.
    PlanFrequency(f64),
    /// The plan's maximum processor state, of what Microsoft does not say.
    PlanState(f64),
    /// The limit Windows reports, of the base clock.
    SystemLimit(f64),
    Unknown,
}

/// The limit that fits a run (rule 94).
pub fn cause(r: &Run) -> Cause {
    let fits = |s: Option<Span>| s.filter(|s| s.fits(r.clocks)).map(|s| s.high);
    if let Some(p) = fits(r.plan) {
        Cause::PlanFrequency(p)
    } else if let Some(p) = fits(r.state) {
        Cause::PlanState(p)
    } else if let Some(l) = fits(r.limit) {
        Cause::SystemLimit(l)
    } else {
        Cause::Unknown
    }
}

/// The subject of a run on battery; a run on mains has none.
pub const ON_BATTERY: &str = "on battery";

fn below_base(s: &str, n: u32) -> String {
    let on = if s.is_empty() { String::new() } else { format!(" {s}") };
    format!("The CPU ran below its base clock while it was busy{on} {}", times(n))
}

pub static HELD: Rule = Rule { id: "F-cpu-held", testing_rule: 93, severity: Severity::Info, at_next_start: false, is_state: false, describe: below_base };
pub static HELD_BY_PLAN: Rule = Rule { id: "F-cpu-limited-by-power-plan", testing_rule: 94, severity: Severity::Info, at_next_start: false, is_state: false, describe: below_base };
pub static HELD_WITH_STATE: Rule = Rule { id: "F-cpu-held-with-plan-state", testing_rule: 94, severity: Severity::Info, at_next_start: false, is_state: false, describe: below_base };
pub static HELD_BY_SYSTEM: Rule = Rule { id: "F-cpu-frequency-limit", testing_rule: 94, severity: Severity::Warning, at_next_start: false, is_state: false, describe: below_base };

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

/// The observation of one run that ended at `time` (rules 93, 94).
pub fn observe(r: &Run, time: i64) -> Observation {
    let battery = r.on_battery == Some(true);
    let ran = format!("at {:.0} % on average for {}", r.clock(), length(r.secs()));
    let (rule, detail) = match cause(r) {
        Cause::PlanState(p) => (&HELD_WITH_STATE, format!(": the power plan's maximum processor state is {p:.0} %, and the clock was {:.0} % of the base clock on average for {}. TMOP cannot tell whether that setting explains it", r.clock(), length(r.secs()))),
        Cause::PlanFrequency(p) => (&HELD_BY_PLAN, format!(": the power plan allows at most {p:.0} % and the clock stayed there, {ran}")),
        Cause::SystemLimit(l) => (&HELD_BY_SYSTEM, format!(": Windows reports a limit of {l:.0} % and the clock stayed there, {ran}. TMOP does not know whether heat, power or a setting is behind the limit")),
        Cause::Unknown => (&HELD, format!(": {ran}. TMOP does not know why: a power mode, an efficiency mode, heat or a power limit can do this")),
    };
    let mut data = vec![
        ("Seconds".to_string(), format!("{:.0}", r.secs())),
        ("AverageClockPercentOfBase".into(), format!("{:.1}", r.clock())),
        ("LowestAndHighestClockPercentOfBase".into(), format!("{:.1} to {:.1}", r.clocks.low, r.clocks.high)),
        ("BusyProcessorsPercent".into(), format!("{:.1}", r.busy / r.n)),
        ("OnBattery".into(), r.on_battery.map_or("not read".into(), |b| b.to_string())),
    ];
    for (name, span) in [("PowerPlanFrequencyPercentOfBase", r.plan), ("PowerPlanMaximumStatePercent", r.state), ("SystemLimitPercentOfBase", r.limit)] {
        data.push((name.into(), span.map_or("none in every sample".into(), |s| if s.low == s.high { format!("{:.1}", s.high) } else { format!("{:.1} to {:.1}", s.low, s.high) })));
    }
    Observation { rule, subject: if battery { ON_BATTERY.into() } else { String::new() }, time, data, detail: Some(detail), severity: battery.then_some(Severity::Info), forgeable: false }
}

/// The seconds of one hour of the sampler's clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Hour {
    hour: i64,
    watched: f64,
    busy: f64,
    /// Between two readings, where that is [`MAX_GAP`] or more.
    gap: f64,
}

/// Follows the samples (rules 93, 95).
#[derive(Clone, Debug)]
pub struct Tracker {
    last: Option<Sample>,
    /// The sampler's time of the last sample with a reading.
    read: Option<f64>,
    run: Option<Run>,
    done: VecDeque<Run>,
    /// The end of the last run that was dropped to make room.
    dropped: Option<f64>,
    hours: VecDeque<Hour>,
    /// When the busy samples without a break began.
    busy_since: Option<f64>,
    /// When the CPU had last been busy long enough to judge.
    judged: Option<f64>,
    /// Why the CPU cannot be judged at all ([`judged`]).
    blocked: Option<&'static str>,
}

impl Tracker {
    pub const fn new() -> Self {
        Tracker { last: None, read: None, run: None, done: VecDeque::new(), dropped: None, hours: VecDeque::new(), busy_since: None, judged: None, blocked: None }
    }

    /// The entry of the hour of `secs`, with those older than [`DAYS`] days dropped.
    fn hour(&mut self, secs: f64) -> &mut Hour {
        let hour = hour_of(secs);
        self.hours.retain(|h| (hour.saturating_sub(HOURS)..=hour).contains(&h.hour));
        if self.hours.back().is_none_or(|h| h.hour != hour) {
            self.hours.push_back(Hour { hour, ..Hour::default() });
        }
        let last = self.hours.len() - 1;
        &mut self.hours[last]
    }

    /// Takes in one sample. One whose time is not finite is not taken at all (#387): it starts,
    /// extends and ends nothing and leaves the last time as it was. A clock that went back ends the
    /// run, and a new one may begin there. So every run has a finite length that is not negative.
    pub fn push(&mut self, s: &Sample) {
        if !s.secs.is_finite() {
            return;
        }
        // A clock that went back is no span, and neither is one too large to be a number.
        let step = self.last.map(|l| s.secs - l.secs).filter(|d| d.is_finite() && *d > 0.0);
        let joined = step.filter(|d| *d <= MAX_GAP && s.cores.is_some() && self.last.is_some_and(|l| l.cores.is_some()));
        let was_busy = self.last.is_some_and(|l| l.busy());
        self.last = Some(*s);
        if joined.is_none() {
            self.close();
            self.busy_since = None;
        }
        let Some(cores) = s.cores else { return };
        // The first reading comes after no gap: before it nothing was watched.
        let since = self.read.replace(s.secs).map(|t| s.secs - t);
        if let Some(d) = joined {
            let h = self.hour(s.secs);
            h.watched += d;
            if was_busy && s.busy() {
                h.busy += d;
            }
        } else if let Some(d) = since.filter(|d| d.is_finite() && *d >= MAX_GAP) {
            // Gaps between huge times would add up to infinity.
            let h = self.hour(s.secs);
            h.gap = (h.gap + d).min(f64::MAX);
        }
        if !s.busy() {
            self.busy_since = None;
        } else if s.secs - *self.busy_since.get_or_insert(s.secs) >= MIN_SECS {
            self.judged = Some(s.secs);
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
                self.dropped = self.done.pop_front().map(|r| r.end);
            }
            self.done.push_back(r);
        }
    }

    /// The source's report at the time of day `now`, `since` seconds after the last sample (rule 95).
    pub fn report(&self, now: i64, since: f64) -> SourceReport {
        let not = |why: String| SourceReport::without(SOURCE, SourceState::NotReadable(why), DAYS);
        if let Some(why) = self.blocked {
            return not(why.into());
        }
        let (Some(last), Some(read)) = (self.last, self.read) else {
            return not("TMOP has no reading of each processor's load and clock".into());
        };
        // The time now on the sampler's clock, and from it how long ago a time of that clock was.
        let at = last.secs + since.max(0.0);
        let recent = |t: f64| at - t <= f64::from(DAYS) * 86_400.0;
        let hour = hour_of(at);
        let sum = |of: fn(&Hour) -> f64| self.hours.iter().filter(|h| h.hour >= hour.saturating_sub(HOURS)).map(of).sum::<f64>();
        let (watched, busy, gap) = (sum(|h| h.watched), sum(|h| h.busy), sum(|h| h.gap));
        let silent = at - read;
        // Samples that come without a reading: something is wrong. No samples: a pause or sleep.
        let failed = silent > STALE && last.cores.is_none();
        let quiet = if failed { format!("no reading of each processor for the last {}", short(silent)) } else { format!("nothing watched for the last {} (TMOP was paused or the PC asleep)", short(silent)) };
        if watched < MIN_SECS {
            let old = if silent > STALE { format!("; {quiet}") } else { String::new() };
            return not(format!("TMOP has watched the CPU for {} so far and needs {MIN_SECS:.0} s{old}; press Refresh later", short(watched)));
        }
        let mut why = Vec::new();
        if silent > STALE {
            why.push(quiet);
        }
        if gap > 0.0 {
            why.push(format!("not watched for {} in between (pauses, sleep or samples without a reading)", short(gap)));
        }
        if !self.judged.is_some_and(recent) {
            why.push(format!("the CPU was never busy for {MIN_SECS:.0} s without a break, which is not long enough to judge"));
        }
        let runs = self.done.iter().chain(self.run.as_ref().filter(|r| r.long_enough())).filter(|r| recent(r.end));
        SourceReport {
            observations: runs.map(|r| observe(r, now.saturating_sub((at - r.end).round() as i64))).collect(),
            capped: self.dropped.is_some_and(recent),
            stopped: (!why.is_empty()).then(|| why.join("; ")),
            by_design: !failed,
            scope: Some(format!("watched {}, busy {}", short(watched), short(busy))),
            ..SourceReport::without(SOURCE, SourceState::Readable, DAYS)
        }
    }
}

/// The hours of [`DAYS`] days.
const HOURS: i64 = DAYS as i64 * 24;

fn hour_of(secs: f64) -> i64 {
    (secs / 3600.0).floor() as i64
}

impl Default for Tracker {
    fn default() -> Self {
        Self::new()
    }
}

/// What the sampler has seen since TMOP started, and when it gave the last sample.
static FED: Mutex<(Tracker, Option<Instant>)> = Mutex::new((Tracker::new(), None));

/// Takes in one sample; called on the sampler's thread after each.
pub fn feed(snap: &Snapshot) {
    if !cfg!(windows) {
        return;
    }
    static JUDGED: OnceLock<Result<Vec<bool>, &'static str>> = OnceLock::new();
    let which = JUDGED.get_or_init(|| judged(crate::pro::inventory::processor_layout().as_ref()));
    let mut fed = FED.lock().unwrap_or_else(|e| e.into_inner());
    feed_into(&mut fed.0, snap, which, crate::pro::power::plan_caps);
    fed.1 = Some(Instant::now());
}

/// [`feed`] with the tracker, the judged processors and the reading of the power plan given; the
/// plan is read only for a sample that is held.
fn feed_into(tracker: &mut Tracker, snap: &Snapshot, which: &Result<Vec<bool>, &'static str>, caps: impl FnOnce() -> Option<PlanCaps>) {
    let which = match which {
        Ok(w) => w,
        Err(why) => {
            tracker.blocked = Some(why);
            return;
        }
    };
    let mut s = Sample::of(snap, which);
    if s.held() {
        if let Some(caps) = caps() {
            s = s.with_plan(caps, snap.cpu.base_mhz);
        }
    }
    tracker.push(&s);
}

/// The last sample the shared tracker took in, for the test of the sampler's hook.
#[cfg(all(test, windows))]
pub fn last_fed() -> Option<Sample> {
    FED.lock().unwrap_or_else(|e| e.into_inner()).0.last
}

/// The CPU's limit as a [`Source`].
pub struct CpuLimit;

impl Source for CpuLimit {
    fn id(&self) -> SourceId {
        SOURCE
    }

    fn read(&self, now: i64) -> SourceReport {
        if cfg!(windows) {
            let fed = FED.lock().unwrap_or_else(|e| e.into_inner());
            fed.0.report(now, fed.1.map_or(0.0, |t| t.elapsed().as_secs_f64()))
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
        Sample { secs, cores: Some(Cores { busy, clock, clocks: Span::at(clock) }), on_battery: Some(false), ..Sample::default() }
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

    /// Read right after the last sample, with second 0 of the samples at `T0`.
    fn findings(t: &Tracker) -> Vec<Finding> {
        Report::build(vec![t.report(T0 + t.last.unwrap().secs as i64, 0.0)], T0).findings
    }

    fn after(secs: u32, f: impl Fn(f64) -> Sample) -> Vec<Finding> {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, secs, f);
        findings(&t)
    }

    /// The report `later` seconds after the last sample.
    fn status(t: &Tracker, later: f64) -> crate::findings::SourceStatus {
        Report::build(vec![t.report(T0, later)], T0).sources.remove(0)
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
        assert_eq!((CORE_BUSY_PCT, BUSY_SHARE, LOW_PCT, MIN_SECS, MAX_GAP, STALE), (50.0, 50.0, 80.0, 60.0, 10.0, 30.0));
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
            Cores::of(&loads, &mhz, Some(1000), &[true; 20]).unwrap()
        };
        assert_eq!(twenty(970), Cores { busy: 80.0, clock: 97.0, clocks: Span::at(97.0) });
        assert!(after(600, |s| Sample { cores: Some(twenty(970)), ..slow(s) }).is_empty());
        assert_eq!(after(600, |s| Sample { cores: Some(twenty(700)), ..slow(s) }).len(), 1);
        // A processor counts from half load on.
        assert_eq!(Cores::of(&[Some(50.0), Some(49.9)], &[600, 100], Some(1000), &[true; 2]), Some(Cores { busy: 50.0, clock: 60.0, clocks: Span::at(60.0) }));
        assert_eq!(Cores::of(&[Some(3.0)], &[0], Some(1000), &[true]), Some(Cores { busy: 0.0, clock: 0.0, clocks: Span::at(0.0) }), "an idle one needs no clock");
        for (loads, mhz, base) in [(vec![], vec![], Some(1000)), (vec![Some(90.0)], vec![], Some(1000)), (vec![Some(90.0), None], vec![500, 500], Some(1000)), (vec![Some(90.0)], vec![0], Some(1000)), (vec![Some(f32::NAN)], vec![500], Some(1000)), (vec![Some(90.0)], vec![500], None), (vec![Some(90.0)], vec![500], Some(0))] {
            assert_eq!(Cores::of(&loads, &mhz, base, &vec![true; loads.len()]), None, "{loads:?} {mhz:?} {base:?}");
        }
    }

    /// Efficiency cores at their own normal clock (1300 of 1800 MHz is 72 %) say nothing.
    #[test]
    fn only_the_performance_cores_are_judged() {
        let layout = |groups, classes: &[u8]| Layout { groups, classes: classes.to_vec() };
        assert_eq!(judged(Some(&layout(1, &[0, 0]))), Ok(vec![true, true]));
        assert_eq!(judged(Some(&layout(1, &[1, 0, 2, 2]))), Ok(vec![false, false, true, true]));
        assert_eq!(judged(Some(&layout(2, &[0, 0]))), Err("more than 64 processors"));
        assert!(judged(None).is_err());
        let which = judged(Some(&layout(1, &[1, 1, 0, 0, 0, 0]))).unwrap();
        let of = |fast: (f32, u32), slow: (f32, u32)| {
            let of = |f: fn((f32, u32)) -> f32| [f(fast), f(fast), f(slow), f(slow), f(slow), f(slow)];
            Cores::of(&of(|x| x.0).map(Some), &of(|x| x.1 as f32).map(|m| m as u32), Some(1800), &which)
        };
        assert_eq!(of((100.0, 1800), (100.0, 1300)), Some(Cores { busy: 100.0, clock: 100.0, clocks: Span::at(100.0) }));
        assert_eq!(of((0.0, 900), (100.0, 1300)).unwrap().busy, 0.0, "a load on the efficiency cores only is not judged");
        assert_eq!(of((100.0, 900), (0.0, 1300)).unwrap().clock, 50.0);
        assert_eq!(Cores::of(&[Some(90.0)], &[900], Some(1800), &which), None, "other processors than were listed");
        assert_eq!(Cores::of(&[Some(90.0)], &[900], Some(1800), &[false]), None);
    }

    /// With more than 64 processors the clocks are of some only: not readable, whatever is fed.
    #[test]
    fn a_cpu_that_cannot_be_judged_is_not_readable() {
        let mut t = Tracker::new();
        for i in 0..100 {
            feed_into(&mut t, &snapshot(f64::from(i), 90.0, 1800), &Err("more than 64 processors"), || None);
        }
        let r = t.report(T0, 0.0);
        assert_eq!((r.state, r.observations.len()), (SourceState::NotReadable("more than 64 processors".into()), 0));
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
        let f = after(90, |s| Sample { plan: Some(48.0), limit: Some(48.0), ..slow(s) });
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
            let s = Sample { plan, limit, ..at(0.0, 100.0, clock) };
            cause(&Run::new(&s, s.cores.unwrap()))
        };
        // The review's three cases: a limit above the threshold, and a clock above its limit.
        assert_eq!(with(79.0, Some(88.0), None), Cause::Unknown);
        assert_eq!(with(49.0, Some(40.0), None), Cause::Unknown);
        assert_eq!(with(79.0, None, Some(88.0)), Cause::Unknown);
        // The slack on both sides.
        assert_eq!(with(50.0, Some(53.0), None), Cause::PlanFrequency(53.0));
        assert_eq!(with(50.0, Some(53.1), None), Cause::Unknown);
        assert_eq!(with(50.0, Some(47.0), None), Cause::PlanFrequency(47.0));
        assert_eq!(with(50.0, Some(46.9), None), Cause::Unknown);
        assert_eq!(with(50.0, None, Some(53.0)), Cause::SystemLimit(53.0));
        assert_eq!(with(50.0, None, Some(46.9)), Cause::Unknown);
        // A limit of 80 % does not explain a clock below 80 %.
        assert_eq!(with(79.5, Some(80.0), Some(80.0)), Cause::Unknown);
        assert_eq!(with(79.5, Some(79.9), None), Cause::PlanFrequency(79.9));
        assert_eq!(with(50.0, Some(90.0), Some(50.0)), Cause::SystemLimit(50.0));
    }

    /// The review's three cases: each averages 50 %, and no clock stayed there.
    #[test]
    fn a_clock_that_swings_around_a_limit_did_not_stay_at_it() {
        let limited = |s: Sample| Sample { limit: Some(50.0), plan: Some(50.0), state: Some(50.0), ..s };
        let split = |s: f64| Sample { cores: Cores::of(&[Some(90.0); 4], &[300, 300, 700, 700], Some(1000), &[true; 4]), ..slow(s) };
        for f in [
            after(119, |s| limited(at(s, 100.0, if s % 2.0 == 0.0 { 25.0 } else { 75.0 }))),
            after(119, |s| limited(at(s, 100.0, if s < 60.0 { 21.0 } else { 79.0 }))),
            after(120, |s| limited(split(s))),
            // The first sample, and the last processor, at the limit: every one counts.
            after(121, |s| limited(at(s, 100.0, if s < 2.0 { 50.0 } else if s % 2.0 == 0.0 { 25.0 } else { 75.0 }))),
            after(120, |s| limited(Sample { cores: Cores::of(&[Some(90.0); 4], &[300, 700, 500, 500], Some(1000), &[true; 4]), ..slow(s) })),
        ] {
            assert_eq!((f.len(), f[0].rule), (1, "F-cpu-held"));
            assert!(f[0].text.contains("at 50 % on average") && f[0].text.contains("TMOP does not know why"));
        }
        // A waver within the slack is staying there.
        let f = after(120, |s| limited(at(s, 100.0, if s % 2.0 == 0.0 { 47.0 } else { 53.0 })));
        assert_eq!(f[0].rule, "F-cpu-limited-by-power-plan");
    }

    #[test]
    fn a_limit_must_hold_in_every_sample() {
        let f = after(90, |s| Sample { plan: (s != 30.0).then_some(50.0), limit: (s != 60.0).then_some(50.0), ..slow(s) });
        assert_eq!(f[0].rule, "F-cpu-held");
        // A limit that moved: its average would fit, but the clock did not stay at it.
        let f = after(90, |s| Sample { limit: Some(if s < 45.0 { 30.0 } else { 70.0 }), ..slow(s) });
        assert_eq!(f[0].rule, "F-cpu-held");
    }

    /// Microsoft's pages do not say what the state is a percentage of: two facts and no cause.
    #[test]
    fn the_plans_state_is_a_fact_and_no_cause() {
        let caps = |max_state_pct, max_mhz| PlanCaps { max_state_pct, max_mhz, on_battery: false };
        let plan = |c, base| {
            let s = slow(0.0).with_plan(c, base);
            (s.plan, s.state)
        };
        assert_eq!(plan(caps(None, None), Some(3000)), (None, None));
        assert_eq!(plan(caps(Some(70), Some(1500)), Some(3000)), (Some(50.0), Some(70.0)));
        assert_eq!(plan(caps(Some(70), Some(1500)), None), (None, Some(70.0)), "no share without a base clock");
        let f = after(90, |s| Sample { limit: Some(50.0), ..slow(s).with_plan(caps(Some(50), None), Some(3000)) });
        assert_eq!((f[0].rule, f[0].severity), ("F-cpu-held-with-plan-state", Severity::Info));
        assert_eq!(f[0].text, "The CPU ran below its base clock while it was busy once: the power plan's maximum processor state is 50 %, and the clock was 50 % of the base clock on average for 90 seconds. TMOP cannot tell whether that setting explains it");
        let f = after(90, |s| slow(s).with_plan(caps(None, Some(1500)), Some(3000)));
        assert_eq!(f[0].rule, "F-cpu-limited-by-power-plan");
    }

    #[test]
    fn a_run_on_battery_is_information() {
        let f = after(90, |s| Sample { on_battery: Some(true), limit: Some(50.0), ..slow(s) });
        assert_eq!((f[0].rule, f[0].severity), ("F-cpu-frequency-limit", Severity::Info));
        assert!(f[0].text.starts_with("The CPU ran below its base clock while it was busy on battery once: Windows reports"));
    }

    /// A run on mains and one on battery stay two findings, each with its own severity.
    #[test]
    fn mains_and_battery_are_two_findings() {
        for battery_first in [false, true] {
            let f = after(200, |s| Sample { on_battery: Some((s > 100.0) != battery_first), limit: Some(50.0), ..slow(s) });
            let got: Vec<_> = f.iter().map(|f| (f.severity, f.count, f.text.contains("on battery"))).collect();
            assert_eq!(got, [(Severity::Warning, 1, false), (Severity::Info, 1, true)]);
        }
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
        let all = [true; 4];
        assert_eq!(Sample::of(&empty, &all), Sample { secs: 7.0, ..Sample::default() }, "nothing read stays nothing");
        assert!(!Sample::of(&empty, &all).held());
        let mut snap = snapshot(7.0, 90.0, 1800);
        snap.cpu.mhz_limit = Some(3000);
        let s = Sample::of(&snap, &all);
        assert_eq!((s.cores, s.limit), (Some(Cores { busy: 100.0, clock: 60.0, clocks: Span::at(60.0) }), None), "a limit at the maximum is none");
        assert!(s.held());
        snap.cpu.mhz_limit = Some(1800);
        assert_eq!(Sample::of(&snap, &all).limit, Some(60.0));
    }

    /// The plan is read for a held sample, and only then; its limit and power source go in.
    #[test]
    fn feeding_reads_the_plan_only_while_held() {
        let mut t = Tracker::new();
        let all = Ok(vec![true; 4]);
        feed_into(&mut t, &snapshot(1.0, 5.0, 1800), &all, || panic!("idle: the plan is not read"));
        feed_into(&mut t, &snapshot(2.0, 90.0, 3000), &all, || panic!("not slow: the plan is not read"));
        for battery in [false, true] {
            feed_into(&mut t, &snapshot(3.0, 90.0, 1800), &all, || Some(PlanCaps { max_state_pct: Some(60), max_mhz: Some(1800), on_battery: battery }));
            let run = t.run.unwrap();
            assert_eq!((run.on_battery, run.plan, run.state), (Some(battery), Some(Span::at(60.0)), Some(Span::at(60.0))));
        }
    }

    // ---- Rule 95 --------------------------------------------------------------------------------

    #[test]
    fn what_was_not_watched_is_not_readable() {
        let none = SourceState::NotReadable("TMOP has no reading of each processor's load and clock".into());
        assert_eq!(Tracker::new().report(T0, 0.0).state, none);
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 600, |s| Sample { cores: None, ..slow(s) });
        assert_eq!(t.report(T0, 0.0).state, none, "without a reading, however long");
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 59, idle);
        assert_eq!(status(&t, 1.0).state, SourceState::NotReadable("TMOP has watched the CPU for 59 s so far and needs 60 s; press Refresh later".into()));
        assert_eq!(status(&t, 600.0).state, SourceState::NotReadable("TMOP has watched the CPU for 59 s so far and needs 60 s; nothing watched for the last 10 min (TMOP was paused or the PC asleep); press Refresh later".into()));
        t.push(&slow(60.0));
        assert_eq!(status(&t, 1.0).state, SourceState::Readable);
    }

    #[test]
    fn the_source_says_how_long_it_watched_and_how_long_the_cpu_was_busy() {
        let mut t = Tracker::new();
        // The first sample has no load yet: that is how every start looks, and nothing was missed.
        t.push(&Sample { cores: None, ..slow(0.0) });
        feed_all(&mut t, 1, 10_681, idle);
        feed_all(&mut t, 10_682, 11_402, |s| at(s, 100.0, 100.0));
        let s = status(&t, 2.0);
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
        let s = status(&t, 1.0);
        assert_eq!(s.stopped.as_deref(), Some("the CPU was never busy for 60 s without a break, which is not long enough to judge"));
        assert!(s.partial() && s.by_design, "nothing failed");
        let s = status(&t, 36_000.0);
        assert_eq!(s.stopped.as_deref(), Some("nothing watched for the last 10 h (TMOP was paused or the PC asleep); the CPU was never busy for 60 s without a break, which is not long enough to judge"));
        assert!(s.partial() && s.by_design, "a pause or sleep is no fault");
        // Busy for a minute, at any clock: judged, and forgotten after seven days.
        feed_all(&mut t, 62, 121, |s| at(s, 100.0, 100.0));
        assert!(!status(&t, 1.0).complete(), "59 seconds");
        t.push(&at(122.0, 100.0, 100.0));
        assert!(status(&t, 1.0).complete());
        feed_all(&mut t, 123, 200, idle);
        assert!(status(&t, 1.0).complete());
    }

    #[test]
    fn an_old_last_sample_makes_it_read_in_part() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 100, |s| at(s, 100.0, 100.0));
        assert!(status(&t, STALE).complete());
        assert!(status(&t, STALE + 1.0).partial() && status(&t, STALE + 1.0).by_design);
        // Samples that go on without a reading are a fault, once they are more than a few.
        feed_all(&mut t, 101, 130, |s| Sample { cores: None, ..slow(s) });
        assert!(status(&t, 0.0).complete());
        t.push(&Sample { cores: None, ..slow(131.0) });
        let s = status(&t, 0.0);
        assert_eq!((s.stopped.as_deref(), s.by_design), (Some("no reading of each processor for the last 31 s"), false));
    }

    /// A night of sleep is said and is no fault: it neither warns nor counts in the summary.
    #[test]
    fn gaps_are_said_muted_until_they_age_out() {
        let fast = |s: f64| at(s, 100.0, 100.0);
        let none = |s: f64| Sample { cores: None, ..fast(s) };
        let gaps = |t: &Tracker| {
            let r = Report::build(vec![t.report(T0, 1.0)], T0);
            assert_eq!(r.gaps(), (0, 0));
            assert!(r.sources[0].by_design);
            r.sources[0].stopped.clone()
        };
        // Seconds without a sample, seconds of samples without a reading.
        for (asleep, unread, text) in [(28_800, 0, Some("8 h")), (0, 9, Some("10 s")), (0, 8, None), (0, 1, None), (10, 0, Some("11 s")), (9, 0, None)] {
            let mut t = Tracker::new();
            feed_all(&mut t, 0, 100, fast);
            feed_all(&mut t, 101, 100 + unread, none);
            let next = 101 + unread + asleep;
            feed_all(&mut t, next, next + 100, fast);
            assert_eq!(gaps(&t), text.map(|x| format!("not watched for {x} in between (pauses, sleep or samples without a reading)")));
            if asleep < 100 {
                continue;
            }
            // A week of samples later (every 9 seconds, to keep the test short) it is forgotten.
            let week = DAYS * 86_400 + 2 * 3600;
            for s in (next + 101..next + week).step_by(9) {
                t.push(&fast(f64::from(s)));
            }
            assert_eq!(gaps(&t), None);
            assert!(t.hours.len() <= HOURS as usize + 1);
        }
    }

    /// The time of day only dates the findings; however wrong it is, nothing watched is lost.
    #[test]
    fn a_wrong_time_of_day_loses_nothing() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 100, slow);
        for now in [T0, T0 + 400 * 86_400, 0, i64::MIN, i64::MAX] {
            let r = t.report(now, 5.0);
            assert_eq!((r.scope.as_deref(), r.observations.len()), (Some("watched 1 min, busy 1 min"), 1));
            assert_eq!(r.observations[0].time, now.saturating_sub(5));
        }
    }

    #[test]
    fn a_time_that_adds_up_to_infinity_gives_no_endless_run() {
        // The nightly property's case (#387): two finite steps whose sum is infinite.
        let mut t = Tracker::new();
        let mut secs = 0.0;
        for step in [1.3123343545743576e308, 1.3809195536381868e308] {
            secs += step;
            t.push(&slow(secs));
            for run in t.done.iter().chain(&t.run) {
                assert!(run.secs().is_finite() && run.secs() >= 0.0, "{}", run.secs());
            }
        }
    }

    /// A time that is not finite is ignored, whatever else the sample says (#387): nothing that
    /// is kept or printed changes.
    #[test]
    fn a_time_that_is_not_finite_is_ignored() {
        let mut clean = Tracker::new();
        feed_all(&mut clean, 0, 120, slow);
        for odd in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut t = Tracker::new();
            t.push(&slow(odd));
            assert_eq!((t.last, t.read, t.run, t.hours.len()), (None, None, None, 0), "{odd}");
            for i in 0..=120 {
                t.push(&slow(f64::from(i)));
                for s in [slow(odd), idle(odd), Sample { cores: None, ..slow(odd) }, Sample { on_battery: Some(true), ..slow(odd) }] {
                    t.push(&s);
                }
            }
            assert_eq!(findings(&t), findings(&clean), "{odd}");
            assert_eq!(status(&t, 0.0), status(&clean, 0.0), "{odd}");
            assert_eq!(findings(&t)[0].data[0], ("Seconds".to_string(), "120".to_string()));
        }
    }

    #[test]
    fn a_clock_that_went_back_ends_the_run() {
        let mut t = Tracker::new();
        feed_all(&mut t, 100, 170, slow);
        feed_all(&mut t, 0, 80, slow);
        assert_eq!(t.done.iter().chain(&t.run).map(Run::secs).collect::<Vec<_>>(), [70.0, 80.0]);
    }

    #[test]
    fn gaps_between_huge_times_add_up_to_a_finite_time() {
        let mut t = Tracker::new();
        for secs in [1e30, 1e308, 1e30, 1e308] {
            t.push(&idle(secs));
        }
        assert_eq!(t.hours.iter().map(|h| h.gap).collect::<Vec<_>>(), [f64::MAX]);
    }

    #[test]
    fn a_sleep_is_not_time_under_load() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 40, slow);
        feed_all(&mut t, 4000, 4040, slow);
        assert!(findings(&t).is_empty());
        assert_eq!(status(&t, 0.0).scope.as_deref(), Some("watched 1 min, busy 1 min"));
        assert!(status(&t, 0.0).stopped.unwrap().contains("never busy for 60 s"), "80 seconds in two parts");
    }

    #[test]
    fn old_and_too_many_runs_are_not_kept_silently() {
        let mut t = Tracker::new();
        feed_all(&mut t, 0, 70, slow);
        feed_all(&mut t, 71, 1000, idle);
        assert_eq!(t.report(T0, f64::from(DAYS) * 86_400.0 - 930.0).observations.len(), 1);
        assert_eq!(t.report(T0, f64::from(DAYS) * 86_400.0 - 929.0).observations.len(), 0);
        let mut t = Tracker::new();
        for i in 0..=MAX_RUNS as u32 {
            assert!(t.dropped.is_none());
            feed_all(&mut t, i * 100, i * 100 + 60, slow);
        }
        t.close();
        let r = t.report(T0, 0.0);
        assert_eq!((r.observations.len(), r.capped), (MAX_RUNS, true));
    }

    #[test]
    fn the_source_answers_on_this_system() {
        // The shared tracker is fed at most one sample by the tests (the sampler's hook).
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
        fn samples_of_any_content(list in proptest::collection::vec((prop_oneof![9 => 0.0..12.0f64, 1 => any::<f64>()], figure(), figure(), figure(), figure(), figure(), figure()), 0..60), slow in any::<bool>()) {
            let mut t = Tracker::new();
            let mut secs = 0.0;
            for (step, high, state, busy, clock, limit, plan) in list {
                secs += step;
                let cores = if slow { Some(Cores { busy: 99.0, clock: 40.0, clocks: Span::at(40.0) }) } else { busy.zip(clock).map(|(busy, clock)| Cores { busy, clock, clocks: Span { low: clock, high: high.unwrap_or(clock) } }) };
                t.push(&Sample { secs, cores, limit, plan, state, on_battery: None });
                let r = t.report(0, step);
                prop_assert!(r.state == SourceState::Readable || r.observations.is_empty());
                prop_assert!(t.hours.len() <= HOURS as usize + 1);
                prop_assert!(t.hours.iter().all(|h| [h.watched, h.busy, h.gap].iter().all(|v| v.is_finite() && *v >= 0.0)));
                prop_assert!(t.last.is_none_or(|l| l.secs.is_finite()));
                for run in t.done.iter().chain(&t.run) {
                    prop_assert!(run.secs().is_finite() && run.secs() >= 0.0);
                    prop_assert!(run.busy / run.n >= BUSY_SHARE - 1e-6 && run.clock() < LOW_PCT + 1e-6);
                }
            }
        }

        /// Idle processors, at any clock, never make a finding, and never change what the busy ones say.
        #[test]
        fn idle_processors_say_nothing(busy in proptest::collection::vec(1u32..5000, 1..20), idle in proptest::collection::vec((0.0..49.9f32, 0u32..5000), 0..20)) {
            let loads: Vec<Option<f32>> = busy.iter().map(|_| Some(90.0)).chain(idle.iter().map(|i| Some(i.0))).collect();
            let mhz: Vec<u32> = busy.iter().copied().chain(idle.iter().map(|i| i.1)).collect();
            let all = Cores::of(&loads, &mhz, Some(3000), &vec![true; loads.len()]).unwrap();
            let alone = Cores::of(&loads[..busy.len()], &busy, Some(3000), &vec![true; busy.len()]).unwrap();
            prop_assert_eq!(all.clock, alone.clock);
            prop_assert!((all.busy - 100.0 * busy.len() as f64 / loads.len() as f64).abs() < 1e-9);
            let only = Cores::of(&loads[busy.len()..], &mhz[busy.len()..], Some(3000), &vec![true; idle.len()]);
            prop_assert!(only.is_none_or(|c| c.busy == 0.0));
        }
    }
}
