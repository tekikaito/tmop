//! How old the newest sample is when a frame shows it (#426, rule 258): of now, old and marked as
//! such, or too old to be a current value at all.

use super::{gap_limit, GpuRead, History, Snapshot};
use std::time::{Duration, Instant};

/// Seconds after the newest sample at which its values become "\u{2014}" ([`Age::Gone`]); with a slow
/// update rate later, see [`dash_after`].
const DASH_AFTER: f64 = 10.0;

/// What the newest sample is to a frame drawn now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Age {
    /// Its values are the current ones. Always so while updates are paused, as nothing is late then,
    /// and before the first sample.
    #[default]
    Now,
    /// Taken this many whole seconds ago, longer than the gap limit: the values stay, marked.
    Old(u64),
    /// Too old, taken this many seconds ago: no reading.
    Gone(u64),
}

/// When a value that is old from `limit` seconds on becomes a dash: [`DASH_AFTER`], or twice the
/// limit where that is later, so it is marked for at least as long as it was not.
fn dash_after(limit: f64) -> f64 {
    DASH_AFTER.max(2.0 * limit)
}

/// The most of the time a sample took to read that is allowed for before it counts as old: a very
/// slow reading must not put off the mark and the dash.
const READING_ALLOWED: Duration = Duration::from_secs(2);

/// `secs` as it is written: "45 s", from two minutes on "3 min".
fn span(secs: u64) -> String {
    if secs < 120 { format!("{secs} s") } else { format!("{} min", secs / 60) }
}

/// Seconds until [`span`] of an age of `since` seconds changes.
fn until_next(since: f64) -> f64 {
    if since < 120.0 { 1.0 - since.fract() } else { 60.0 - since % 60.0 }
}

impl Age {
    /// The age of a sample taken `since` seconds ago, late since `late` seconds (shorter than
    /// `since` when updates were resumed only then), and the seconds until it changes. `limit`: the
    /// gap limit in force ([`gap_limit`]), `None` while paused.
    fn at(since: f64, late: f64, limit: Option<f64>) -> (Age, Option<f64>) {
        let Some(limit) = limit else { return (Age::Now, None) };
        let gone = dash_after(limit);
        if late <= limit {
            (Age::Now, Some(limit - late))
        } else if late <= gone {
            (Age::Old(since as u64), Some((gone - late).min(until_next(since))))
        } else {
            (Age::Gone(since as u64), Some(until_next(since)))
        }
    }

    /// "12 s ago" for a value that is marked as old.
    pub fn mark(self) -> Option<String> {
        self.is_old().then(|| self.ago()).flatten()
    }

    /// The same also for one that is gone, for the places that say when the last sample was.
    pub fn ago(self) -> Option<String> {
        self.secs().map(|s| format!("{} ago", span(s)))
    }

    /// "No new readings for 30 s." in place of a statement made from readings that are gone.
    pub fn no_readings(self) -> Option<String> {
        self.secs().filter(|_| self.is_gone()).map(|s| format!("No new readings for {}.", span(s)))
    }

    pub fn is_old(self) -> bool {
        matches!(self, Age::Old(_))
    }

    pub fn is_gone(self) -> bool {
        matches!(self, Age::Gone(_))
    }

    /// The seconds since a sample that is not of now.
    pub fn secs(self) -> Option<u64> {
        match self {
            Age::Now => None,
            Age::Old(s) | Age::Gone(s) => Some(s),
        }
    }

    /// `title` with the mark after it.
    pub fn after(self, title: &str) -> String {
        self.mark().map_or_else(|| title.to_string(), |m| format!("{title} \u{b7} {m}"))
    }

    /// `text` with the mark in front, as "Held \u{b7} " goes in front of a held reading (rule 44).
    pub fn before(self, text: &str) -> String {
        match self.mark() {
            Some(m) if text.is_empty() => m,
            Some(m) => format!("{m} \u{b7} {text}"),
            None => text.to_string(),
        }
    }
}

impl History {
    /// The [`Age`] of the newest sample at `now`, sampled every `interval` (`None`: paused), and how
    /// long until it changes when no sample comes. `resumed`: when updates last went on after a
    /// pause; the time before is no delay.
    pub fn age(&self, interval: Option<Duration>, resumed: Option<Instant>, now: Instant) -> (Age, Option<Duration>) {
        let Some((taken, interval)) = self.taken.zip(interval) else { return (Age::Now, None) };
        let since = |t: Instant| now.saturating_duration_since(t).as_secs_f64();
        let late = since(resumed.map_or(taken, |r| r.max(taken)));
        // A sample counts from the start of its reading, so the work of reading one is part of its
        // age, and of the time to the next where it takes longer than the interval. Both are allowed
        // for, up to a bound: on a slow computer every sample would be marked otherwise.
        let work = self.collecting.min(READING_ALLOWED);
        let limit = gap_limit(self.last_interval, Some(interval.max(work))).map(|l| l + work.as_secs_f64());
        let (age, next) = Age::at(since(taken), late, limit);
        // A little later than the change, so that the frame is past it.
        (age, next.map(|s| Duration::from_secs_f64(s + 0.01)))
    }
}

impl Snapshot {
    /// This sample once it is [`Age::Gone`]: every measured value is no reading. What it says about
    /// the machine itself stays (names, sizes, base clocks, link speed), and so do the lists, so
    /// that nothing on a page moves.
    pub fn without_readings(&self) -> Snapshot {
        let mut s = self.clone();
        let c = &mut s.cpu;
        (c.total_pct, c.kernel_pct, c.current_mhz, c.perf_pct, c.power) = (None, None, None, None, None);
        c.per_core_pct.fill(None);
        c.per_core_kernel_pct.fill(None);
        // A clock of 0 is none (rule 38).
        c.per_core_mhz.fill(0);
        let m = &mut s.memory;
        (m.available, m.used_pct, m.commit_used, m.cached, m.swap_used, m.hard_faults, m.pages_read) = (0, None, None, None, None, None, None);
        let d = &mut s.disk;
        (d.active_pct, d.read_bps, d.write_bps) = (None, None, None);
        for d in &mut d.drives {
            (d.active_pct, d.read_bps, d.write_bps) = (None, None, None);
            if let Some(t) = &mut d.temperature {
                t.c = f32::NAN;
            }
        }
        let n = &mut s.network;
        (n.rx_bps, n.tx_bps, n.utilization_pct) = (None, None, None);
        // NaN is no reading as well (rule 33).
        let g = &mut s.gpu;
        (g.utilization_pct, g.dedicated_used, g.shared_used) = (None, None, None);
        g.engines.iter_mut().for_each(|e| e.1 = f32::NAN);
        for a in &mut g.adapters {
            (a.utilization_pct, a.dedicated_used, a.shared_used, a.temperature_c, a.power_w, a.clock_mhz) = (None, None, None, None, None, None);
            a.engines.iter_mut().for_each(|e| e.1 = f32::NAN);
            a.temps.iter_mut().for_each(|t| t.c = f32::NAN);
            // Not held any more; one asleep had no figures anyway.
            if a.read != GpuRead::Asleep {
                a.read = GpuRead::Now;
            }
        }
        let t = &mut s.thermal;
        t.zones.iter_mut().chain(&mut t.cpu).for_each(|z| z.1 = f32::NAN);
        for g in &mut t.gpu {
            (g.c, g.held) = (f32::NAN, false);
        }
        (s.uptime, s.process_count, s.thread_count, s.handle_count) = (None, None, None, None);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    /// A history whose newest sample was taken at `taken` while sampling every `every`.
    fn sampled(taken: Instant, every: Option<Duration>) -> History {
        let mut h = History::new(8);
        h.push_at(&Snapshot::default(), 0.0, every);
        h.taken = Some(taken);
        h
    }

    /// Rule 258 at the default rate (0.5 s, gap limit 1.25 s), on made-up clocks.
    #[test]
    fn an_old_sample_is_marked_and_then_gone() {
        let t0 = Instant::now();
        let every = Some(secs(0.5));
        let h = sampled(t0, every);
        let age = |s: f64| h.age(every, None, t0 + secs(s)).0;
        for s in [0.0, 0.5, 1.0, 1.25] {
            assert_eq!(age(s), Age::Now, "{s} s: on time or just late");
        }
        assert_eq!(age(1.26), Age::Old(1));
        assert_eq!(age(2.0), Age::Old(2));
        assert_eq!(age(9.99), Age::Old(9));
        assert_eq!(age(10.01), Age::Gone(10));
        assert_eq!(age(5000.0), Age::Gone(5000));
        // The mark starts where the graph's edge empties.
        for ms in 0..3000 {
            let s = f64::from(ms) / 1000.0;
            assert_eq!(age(s) == Age::Now, !h.overdue(s, every), "{s}");
        }
        // The next sample is current at once.
        assert_eq!(sampled(t0 + secs(60.0), every).age(every, None, t0 + secs(60.1)).0, Age::Now);
    }

    /// A slow rate: marked for as long as it was current before the dash comes.
    #[test]
    fn a_slow_rate_is_marked_before_it_is_gone() {
        let t0 = Instant::now();
        for (every, old, gone) in [(1.0, 2.25, 10.0), (5.0, 10.25, 20.5), (60.0, 120.25, 240.5)] {
            let every = Some(secs(every));
            let h = sampled(t0, every);
            let age = |s: f64| h.age(every, None, t0 + secs(s)).0;
            assert_eq!(age(old - 0.01), Age::Now, "{every:?}");
            assert!(age(old + 0.01).is_old() && age(gone - 0.01).is_old(), "{every:?}");
            assert!(age(gone + 0.01).is_gone(), "{every:?}");
        }
        // After a change to a faster rate the slower one still counts for the sample taken at it.
        assert_eq!(sampled(t0, Some(secs(5.0))).age(Some(secs(0.5)), None, t0 + secs(6.0)).0, Age::Now);
    }

    /// Paused updates are no delay, nor is the pause before they went on; without a sample there is
    /// nothing to mark.
    #[test]
    fn a_pause_is_no_delay() {
        let t0 = Instant::now();
        let h = sampled(t0, Some(secs(0.5)));
        assert_eq!(h.age(None, None, t0 + secs(3600.0)), (Age::Now, None));
        let (resumed, every) = (Some(t0 + secs(3600.0)), Some(secs(0.5)));
        assert_eq!(h.age(every, resumed, t0 + secs(3601.0)).0, Age::Now);
        assert_eq!(h.age(every, resumed, t0 + secs(3602.0)).0, Age::Old(3602), "the age is the sample's");
        assert_eq!(h.age(every, resumed, t0 + secs(3611.0)).0, Age::Gone(3611));
        assert_eq!(sampled(t0, None).age(every, resumed, t0 + secs(3601.0)).0, Age::Now, "a refresh while paused");
        assert_eq!(History::new(8).age(every, None, t0 + secs(99.0)), (Age::Now, None));
    }

    /// Samples that take `work` to read, up to [`READING_ALLOWED`], come at a steady pace on a slow
    /// computer: none is marked. When they stop, the mark comes.
    #[test]
    fn a_slow_computer_at_a_steady_pace_marks_nothing() {
        let t0 = Instant::now();
        for every in [0.25, 0.5, 1.0] {
            for work in [0.0, 0.1, 0.375, 0.4, 0.7, 1.2, 2.0] {
                let mut h = sampled(t0, Some(secs(every)));
                h.collecting = secs(work);
                // On screen until the next one, taken after `every` or `work`, has been read too.
                let shown = f64::max(every, work) + work;
                for i in 0..=100 {
                    let at = work + (shown - work) * f64::from(i) / 100.0;
                    assert_eq!(h.age(Some(secs(every)), None, t0 + secs(at)).0, Age::Now, "{every} s, {work} s of work: {at} s");
                }
                let limit = 2.0 * f64::max(every, work) + 0.25 + work;
                assert_eq!(h.age(Some(secs(every)), None, t0 + secs(limit - 0.01)).0, Age::Now, "{every} s, {work} s of work");
                assert!(h.age(Some(secs(every)), None, t0 + secs(limit + 0.01)).0.is_old(), "{every} s, {work} s of work");
                // The graph's edge keeps its own limit.
                assert!(h.overdue(2.0 * every + 0.26, Some(secs(every))));
            }
        }
    }

    /// However long one sample took to read, the mark and the dash come no later than after the
    /// allowed time.
    #[test]
    fn a_very_slow_sample_puts_nothing_off() {
        let t0 = Instant::now();
        let every = Some(secs(1.0));
        for work in [2.0, 3.0, 20.0] {
            let mut h = sampled(t0, every);
            h.collecting = secs(work);
            let at = |s: f64| h.age(every, None, t0 + secs(s)).0;
            assert_eq!((at(6.24), at(6.26), at(12.49), at(12.51)), (Age::Now, Age::Old(6), Age::Old(12), Age::Gone(12)), "{work} s of work");
        }
    }

    #[test]
    fn a_long_time_is_said_in_minutes() {
        assert_eq!(Age::Gone(119).ago().as_deref(), Some("119 s ago"));
        assert_eq!(Age::Gone(120).ago().as_deref(), Some("2 min ago"));
        assert_eq!(Age::Gone(30).no_readings().as_deref(), Some("No new readings for 30 s."));
        assert_eq!((Age::Old(5).no_readings(), Age::Gone(30).mark(), Age::Now.ago()), (None, None, None));
        assert!((until_next(130.0) - 50.0).abs() < 1e-9 && (until_next(9.75) - 0.25).abs() < 1e-9);
    }

    /// Going from change to change draws every state, with about one frame a second.
    #[test]
    fn one_frame_at_each_change() {
        let t0 = Instant::now();
        let every = Some(secs(0.5));
        let h = sampled(t0, every);
        let (mut at, mut seen) = (t0, Vec::new());
        loop {
            let (age, next) = h.age(every, None, at);
            seen.push(age);
            let next = next.expect("the age goes on");
            if age == Age::Gone(12) {
                break;
            }
            assert_eq!(h.age(every, None, at + next - secs(0.02)).0, age, "nothing changes before");
            at += next;
        }
        let old = (1..10).map(Age::Old);
        assert_eq!(seen, [Age::Now].into_iter().chain(old).chain([10, 11, 12].map(Age::Gone)).collect::<Vec<_>>());
    }

    #[test]
    fn the_mark_goes_in_front() {
        assert_eq!(Age::Old(12).before("R 1 B/s"), "12 s ago \u{b7} R 1 B/s");
        assert_eq!(Age::Old(12).before(""), "12 s ago");
        assert_eq!((Age::Now.before("a"), Age::Gone(9).before("a")), ("a".to_string(), "a".to_string()));
    }
}
