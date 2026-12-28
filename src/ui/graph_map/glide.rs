//! How a graph moves from frame to frame (rules 236-238, #419): samples taken at given times and
//! seen by the frames a little later, frames at 60 a second, and where [`trace`] puts the points.

use super::*;
use crate::metrics::Snapshot;

/// The time between two frames, in seconds.
const FRAME: f64 = 1.0 / 60.0;
/// Px per update.
const P: f32 = 16.0;
/// The graph: wide enough for some 20 updates.
const RECT: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 320.0, y: 100.0 } };

/// One picture: the time it was drawn and the line's points, oldest first, per run (newest first).
struct Picture {
    now: f64,
    /// The samples taken in so far.
    seen: usize,
    runs: Vec<(Vec<Pos2>, Run)>,
}

/// The value of sample `i`: no two of the last hundred are the same, so a point tells its sample.
fn value(i: usize) -> f32 {
    (i * 37 % 100) as f32
}

/// The pictures drawn while samples of `every` seconds are taken at `times`, each in the history
/// `read` seconds later.
fn film(times: &[f64], every: f64, read: impl Fn(usize) -> f64) -> Vec<Picture> {
    let start = Instant::now();
    let at = |t: f64| start + Duration::from_secs_f64(t);
    let interval = Duration::from_secs_f64(every);
    let mut h = History::new(200);
    let (mut n, mut seen, mut out) = (0, start, Vec::new());
    let end = times[times.len() - 1] + read(times.len() - 1) + every;
    for f in 0.. {
        let now = f as f64 * FRAME;
        if now > end {
            break;
        }
        while n < times.len() && times[n] + read(n) <= now {
            let mut snap = Snapshot::default();
            snap.cpu.total_pct = Some(value(n));
            h.push_at(&snap, times[n], Some(interval));
            h.taken = Some(at(times[n]));
            (n, seen) = (n + 1, at(now));
        }
        // Two samples are still beyond the edge when the second one comes.
        if n < 3 {
            continue;
        }
        let phase = phase_at(&h, interval, seen, at(now));
        let place = Placement { clock: h.sample_clock(), axis: TimeAxis::new(RECT.right(), RECT.width(), P, 1), offset: glide_offset(phase, true, n) };
        let mut t = Trace::default();
        trace(&mut t, &h.cpu.values, &place, RECT, YScale::new((0.0, 100.0)), false);
        out.push(Picture { now, seen: n, runs: t.iter().map(|(p, r)| (p.to_vec(), r)).collect() });
    }
    out
}

impl Picture {
    /// Where the line that ends at the newest value ends.
    fn end(&self) -> Option<Pos2> {
        self.runs.iter().find(|r| r.1.current).and_then(|r| r.0.last()).copied()
    }

    /// The points of samples (not the line's cut or held end). Their y tells the sample.
    fn points(&self) -> Vec<Pos2> {
        self.runs.iter().flat_map(|(p, _)| p).copied().filter(|p| p.x < RECT.right() - 0.01).collect()
    }
}

/// How far the points move from each picture to the next: of all samples in both, the move least
/// like `steady`.
fn moves(film: &[Picture], steady: f32) -> Vec<f32> {
    film.windows(2)
        .map(|w| {
            let after = w[1].points();
            let moved = w[0].points().into_iter().filter_map(|a| after.iter().find(|q| (q.y - a.y).abs() < 0.01).map(|q| a.x - q.x));
            moved.max_by(|a, b| (a - steady).abs().total_cmp(&(b - steady).abs())).unwrap_or(f32::NAN)
        })
        .collect()
}

/// The times of samples 1.006 s apart at the median and 1.032 s at most, as measured with the real
/// sampler, the twelfth of them `stall` later.
fn times(stall: f64) -> Vec<f64> {
    let gaps = [1.006, 1.004, 1.0, 1.006, 1.015, 1.006, 1.008, 1.002, 1.032, 0.99, 1.006 + stall, 1.015, 1.006, 1.004, 1.007];
    let mut t = 0.5;
    std::iter::once(t).chain(gaps.iter().map(|g| {
        t += g;
        t
    })).collect()
}

/// Seconds until a sample is in the history: 15 ms at the median, 24 at most, as measured.
fn read(i: usize) -> f64 {
    [0.015, 0.0155, 0.021, 0.0149, 0.016, 0.0238, 0.0152][i % 7]
}

/// Rule 236: no point ever stops, jumps or runs, whenever the samples come.
#[test]
fn the_graph_moves_at_one_speed() {
    let mut early = times(0.0);
    early[8] -= 0.5;
    let mut together = times(0.0);
    together[8] = together[7] + 0.02;
    let mut both_late = times(0.0);
    both_late[7] = both_late[8] - 0.01;
    let quarter: Vec<f64> = times(0.0).iter().map(|t| t * 0.25).collect();
    let cases = [("on time", times(0.0), 1.0), ("100 ms late", times(0.1), 1.0), ("300 ms late", times(0.3), 1.0), ("1 s late", times(1.0), 1.0), ("3 s late", times(3.0), 1.0), ("early", early, 1.0), ("two together", together, 1.0), ("one late, the next on time", both_late, 1.0), ("four a second", quarter, 0.25)];
    for (name, times, every) in cases {
        let film = film(&times, every, read);
        let steady = P * (FRAME / every) as f32;
        let moved = moves(&film, steady);
        assert!(moved.len() > 200, "{name}");
        for (k, m) in moved.iter().enumerate() {
            assert!((m - steady).abs() < 0.01, "{name}, picture {k}: {m} px instead of {steady}");
        }
    }
}

/// Rule 237: samples that come as late as they ordinarily do are never waited for: the newest is
/// always still beyond the edge, and the line reaches the edge between two samples.
#[test]
fn an_ordinary_sample_is_there_before_it_is_needed() {
    for picture in film(&times(0.0), 1.0, read) {
        let newest = 100.0 - value(picture.seen - 1);
        assert!(picture.points().iter().all(|p| (p.y - newest).abs() > 0.01), "at {}", picture.now);
        assert_eq!(picture.end().map(|p| p.x), Some(RECT.right()), "at {}", picture.now);
    }
}

/// Rule 237: a late sample's place is held by the value before it until the gap limit (2.25 s at
/// one a second), and by nothing after that.
#[test]
fn a_value_is_held_until_the_gap_limit() {
    let times = times(3.0);
    let (last, next) = (times[10], times[11]);
    let y = 100.0 - value(10);
    let (mut held, mut empty) = (0, 0);
    for picture in film(&times, 1.0, read).iter().filter(|p| p.seen == 11 && p.now > last + 1.2) {
        let since = picture.now - last;
        if since < 2.249 {
            assert_eq!(picture.end(), Some(pos2(RECT.right(), y)), "{since} s after it");
            let own = picture.points();
            assert!(own.iter().any(|p| (p.y - y).abs() < 0.01), "the sample itself stays where it was taken");
            held += 1;
        } else if since > 2.251 {
            assert!(picture.end().is_none(), "nothing is current {since} s after it");
            let x = RECT.right() - (since - 1.1) as f32 * P;
            assert!(picture.points().iter().all(|p| p.x < x + 0.01), "{since} s after it something is drawn right of {x}");
            empty += 1;
        }
    }
    assert!(held > 50 && empty > 90 && next - last > 4.0, "{held} {empty}");
    // A sample just inside the limit joins the line; one just beyond does not.
    for (stall, runs) in [(1.23, 1), (1.27, 2)] {
        assert_eq!(film(&self::times(stall), 1.0, |_| 0.0).last().unwrap().runs.len(), runs, "{stall}");
    }
}

/// Rule 237: the curve keeps its shape as the hold begins and while it lasts; only the level piece
/// after the newest sample is added.
#[test]
fn a_hold_does_not_bend_the_curve() {
    let values: VecDeque<f32> = [20.0, 60.0, 10.0, 80.0, 40.0].into();
    let curve = |offset: f32| {
        let at = Placement { clock: None, axis: TimeAxis::new(320.0, 320.0, P, 1), offset };
        let mut t = Trace::default();
        trace(&mut t, &values, &at, RECT, YScale::new((0.0, 100.0)), true);
        t.pts.iter().map(|p| pos2(p.x + offset * P, p.y)).collect::<Vec<_>>()
    };
    let whole = curve(0.0);
    for offset in [0.015625, 0.0625, 0.5, 1.0] {
        let held = curve(offset);
        assert!(whole.iter().zip(&held).all(|(a, b)| a.distance(*b) < 0.001), "{offset}: {held:?}");
        assert_eq!(held.len() - whole.len(), usize::from(offset > 0.04), "{offset}");
    }
}

/// Back from sleep, where the frames' clock stood still and the sample clock did not: the graph
/// keeps its place until the first sample shows how long it was, and then glides on. And a sample
/// the frame's clock has not reached yet (or one that steps back) is new, not in the future.
#[test]
fn a_clock_that_jumps() {
    let second = Duration::from_secs(1);
    let start = Instant::now();
    let mut h = History::new(200);
    for i in 0..20 {
        h.push_at(&Snapshot::default(), i as f64, Some(second));
        h.taken = Some(start + second * i);
    }
    let asleep = start + second * 19 + Duration::from_millis(600);
    let phase = |h: &History, now: Instant| phase_at(h, second, start, now);
    assert!((phase(&h, asleep) - 0.5).abs() < 1e-6);
    h.push_at(&Snapshot::default(), 3600.0, Some(second));
    h.taken = Some(asleep + second);
    assert!(h.times.back().unwrap().gap);
    let first = phase(&h, asleep + second);
    assert!((first + 0.1).abs() < 1e-6, "{first}");
    assert!((phase(&h, asleep + second * 2) - 0.9).abs() < 1e-6);
    assert_eq!(phase(&h, asleep), first, "a frame before the sample");
    // Stamps that go back are drawn somewhere finite.
    h.cpu.values.iter_mut().for_each(|v| *v = 5.0);
    h.push_at(&Snapshot::default(), 10.0, Some(second));
    let at = Placement { clock: h.sample_clock(), axis: TimeAxis::new(320.0, 320.0, P, 1), offset: glide_offset(first, true, 21) };
    let mut t = Trace::default();
    trace(&mut t, &h.cpu.values, &at, RECT, YScale::new((0.0, 100.0)), true);
    assert!(t.pts.iter().all(|p| p.is_finite() && p.x <= RECT.right() + 0.5));
}

/// Rule 237 on the drawn line: after a change to a slower rate the value is held for as long as the
/// first sample at that rate may take, whatever the rate before was.
#[test]
fn the_line_is_held_until_a_slower_sample_is_due() {
    let start = Instant::now();
    for ms in [250u64, 500, 700, 1000, 1500, 2000, 3000, 5000] {
        let mut h = History::new(200);
        for i in 0..5u32 {
            let mut snap = Snapshot::default();
            snap.cpu.total_pct = Some(value(i as usize));
            h.push_at(&snap, (i as u64 * ms) as f64 / 1000.0, Some(Duration::from_millis(ms)));
        }
        h.taken = Some(start);
        let slower = Duration::from_millis(ms * 10);
        for part in 1..=100u32 {
            // From one update to the new gap limit.
            let since = Duration::from_millis(ms) + (slower * 2 + Duration::from_millis(249) - Duration::from_millis(ms)) * part / 100;
            let phase = phase_at(&h, slower, start, start + since);
            let at = Placement { clock: h.sample_clock(), axis: TimeAxis::new(320.0, 320.0, P, 1), offset: glide_offset(phase, true, 5) };
            let mut t = Trace::default();
            trace(&mut t, &h.cpu.values, &at, RECT, YScale::new((0.0, 100.0)), true);
            let (pts, run) = t.iter().next().unwrap();
            assert!(run.current && !run.dot, "{ms} ms, {since:?}: no current value");
            assert_eq!(pts[pts.len() - 1].x, RECT.right(), "{ms} ms, {since:?}");
            if phase > 1.1 {
                assert!((pts[pts.len() - 1].y - (100.0 - value(4))).abs() < 0.01, "{ms} ms, {since:?}: held at the newest value");
            }
        }
    }
}

/// Another update rate: the graph is drawn in updates of the newest sample until one comes at the
/// new rate, and a sample that is only due later than before is waited for.
#[test]
fn a_new_rate_is_waited_for() {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let mut h = History::new(200);
    let phase = |h: &History, every: u64, ms: u64| phase_at(h, Duration::from_secs(every), start, at(ms));
    // Before the first sample at a rate, and without its time: from when a frame saw it.
    assert!((phase(&h, 2, 1100) - 0.5).abs() < 1e-6);
    h.push_at(&Snapshot::default(), 0.0, Some(Duration::from_secs(1)));
    assert!((phase(&h, 1, 1100) - 1.0).abs() < 1e-6);
    h.taken = Some(at(500));
    assert!((phase(&h, 1, 1100) - 0.5).abs() < 1e-6);
    // Now every 5 s: still held at 4.5 s, as such a sample is no gap; missing at 11 s.
    assert_eq!(phase(&h, 5, 5000), 1.0 + hold_until(1.0));
    assert!((phase(&h, 5, 11_500) - 10.9).abs() < 1e-5);
    // From 5 s to 1 s: in updates of 5 s until the first sample at 1 s.
    h.push_at(&Snapshot::default(), 5.0, Some(Duration::from_secs(5)));
    h.taken = Some(at(5500));
    assert!((phase(&h, 1, 8100) - 0.5).abs() < 1e-6);
}
