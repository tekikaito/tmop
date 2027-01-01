//! Where the clock history and the CPU details show what the system reports about the CPU being held back (#220, rule 268).

use crate::i18n::Lang;
use crate::metrics::cpu_limit::CpuLimit;
use crate::metrics::Clock;
use crate::tr;
use crate::ui::graph_map::{glide_offset, TimeAxis};
use eframe::egui::{pos2, Rect};
use std::collections::VecDeque;

/// The narrowest mark, so that a single sample is seen.
const MIN_W: f32 = 3.0;

/// The stretches of a history of [`CpuLimit::graph`] values in which the CPU was held, newest first, each as its age at the newer and at the
/// older end in updates. A held sample stands for the time since the sample before, but not for a gap.
fn stretches(values: &VecDeque<f32>, clock: Option<Clock<'_>>) -> Vec<(f32, f32)> {
    let n = values.len();
    let timed: Vec<(f32, bool)> = match clock.filter(|c| c.covers(n)) {
        Some(c) => c.ages().take(n).collect(),
        None => (0..n).map(|k| (k as f32, false)).collect(),
    };
    let mut out: Vec<(f32, f32)> = Vec::new();
    for (k, _) in values.iter().rev().enumerate().filter(|(_, v)| **v > 0.5) {
        let (newer, gap) = timed[k];
        let older = timed.get(k + 1).filter(|_| !gap).map_or(newer, |t| t.0);
        match out.last_mut() {
            Some(last) if last.1 >= newer => last.1 = older,
            _ => out.push((newer, older)),
        }
    }
    out
}

/// The marks in `graph`, `px` wide for each update, which moves with the traces by `phase` and `glide`; newest first, and none over
/// another: where many updates share a pixel, marks at their least width would pile up.
pub fn marks(values: &VecDeque<f32>, clock: Option<Clock<'_>>, graph: Rect, px: f32, (phase, glide): (f32, bool)) -> Vec<Rect> {
    let axis = TimeAxis::new(graph.right(), graph.width(), px, 1);
    let offset = glide_offset(phase, glide, values.len());
    let mark = |(newer, older): (f32, f32)| {
        let right = axis.x_of(newer + offset);
        let left = axis.x_of(older + offset).min(right - MIN_W);
        // At the edge a mark keeps its least width too.
        let (left, right) = if left < graph.right() && right > graph.right() { (left.min(graph.right() - MIN_W), graph.right()) } else { (left, right) };
        (right > graph.left() && left < graph.right()).then(|| Rect::from_min_max(pos2(left.max(graph.left()), graph.top()), pos2(right, graph.bottom())))
    };
    let mut out: Vec<Rect> = Vec::new();
    for m in stretches(values, clock).into_iter().filter_map(mark) {
        match out.last_mut() {
            Some(last) if m.right() >= last.left() => last.min.x = last.left().min(m.left()),
            _ => out.push(m),
        }
    }
    out
}

/// What is said beside the current clock while the CPU is held, e.g. "limited to 62%"; nothing while it is not or nothing tells.
pub fn now(lang: Lang, limit: Option<&CpuLimit>) -> Option<String> {
    let limit = limit.filter(|l| l.held() == Some(true))?;
    Some(match limit {
        CpuLimit::Performance { pct, .. } => tr!(lang, clock_limited_to, limit = format!("{pct:.0}%")),
        CpuLimit::Throttle { .. } => tr!(lang, clock_throttled).to_string(),
    })
}

/// What the marks are based on, and what they do not show.
pub fn about(lang: Lang, limit: &CpuLimit) -> &'static str {
    match limit {
        CpuLimit::Performance { .. } => tr!(lang, clock_limit_about_windows),
        CpuLimit::Throttle { .. } => tr!(lang, clock_limit_about_linux),
    }
}

/// The names and the values of the lines in the CPU details: the figures as the system gives them, a line for each count.
pub fn raw(lang: Lang, limit: &CpuLimit) -> Vec<(&'static str, String)> {
    match *limit {
        CpuLimit::Performance { pct, flags } => {
            let pct = format!("{pct:.0}%");
            vec![(tr!(lang, performance_limit), flags.map_or(pct.clone(), |f| tr!(lang, performance_limit_flags, limit = pct, flags = format!("{f:#x}"))))]
        }
        CpuLimit::Throttle { core, package, .. } => {
            let count = |n: Option<u64>| n.map_or(crate::metrics::reading::NONE_TEXT.to_string(), |n| n.to_string());
            vec![(tr!(lang, throttle_events_core), count(core)), (tr!(lang, throttle_events_package), count(package))]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::{History, Snapshot};
    use std::time::Duration;

    const GRAPH: Rect = Rect { min: pos2(100.0, 0.0), max: pos2(200.0, 50.0) };

    /// A history with one sample for each time and limit.
    fn history(samples: &[(f64, f64)]) -> History {
        let mut h = History::new(samples.len().max(11));
        for (t, pct) in samples {
            let mut s = Snapshot::default();
            s.cpu.limit = CpuLimit::performance(Some(*pct), Some(0.0));
            h.push_at(&s, *t, Some(Duration::from_secs(1)));
        }
        h
    }

    fn spans(h: &History) -> Vec<(f32, f32)> {
        stretches(&h.cpu_limit.values, h.sample_clock())
    }

    #[test]
    fn a_mark_covers_the_time_since_the_sample_before() {
        assert_eq!(spans(&history(&[(0.0, 100.0), (1.0, 100.0)])), []);
        assert_eq!(spans(&history(&[(0.0, 100.0), (1.0, 80.0), (2.0, 100.0)])), [(1.0, 2.0)]);
        assert_eq!(spans(&history(&[(0.0, 100.0), (1.0, 80.0), (2.0, 70.0), (3.0, 100.0), (4.0, 60.0)])), [(0.0, 1.0), (2.0, 4.0)]);
        // The first sample has none before it.
        assert_eq!(spans(&history(&[(0.0, 80.0), (1.0, 100.0)])), [(1.0, 1.0)]);
    }

    #[test]
    fn a_mark_does_not_cover_a_gap_or_a_sample_that_does_not_tell() {
        assert_eq!(spans(&history(&[(0.0, 80.0), (60.0, 80.0), (61.0, 80.0)])), [(0.0, 1.0), (61.0, 61.0)]);
        assert_eq!(spans(&history(&[(0.0, 100.0), (1.0, 0.0), (2.0, 100.0)])), []);
    }

    #[test]
    fn marks_sit_under_the_trace_and_stay_in_the_graph() {
        let h = history(&[(0.0, 100.0), (1.0, 80.0), (2.0, 100.0), (3.0, 100.0)]);
        let at = |phase, glide| marks(&h.cpu_limit.values, h.sample_clock(), GRAPH, 10.0, (phase, glide));
        // Held at age 2, free at age 3.
        assert_eq!(at(0.0, false), [Rect::from_min_max(pos2(170.0, 0.0), pos2(180.0, 50.0))]);
        assert_eq!(at(0.5, true), [Rect::from_min_max(pos2(175.0, 0.0), pos2(185.0, 50.0))], "moves with the traces");
        for (samples, phase) in [(vec![(0.0, 50.0), (1.0, 50.0)], 0.1), (vec![(0.0, 50.0)], 0.0), (vec![(0.0, 100.0), (1.0, 50.0)], 0.9)] {
            let h = history(&samples);
            for m in marks(&h.cpu_limit.values, h.sample_clock(), GRAPH, 10.0, (phase, samples.len() > 1)) {
                assert!(GRAPH.contains_rect(m) && m.width() >= MIN_W - 0.01, "{samples:?} at {phase}: {m:?}");
            }
        }
        let far = history(&[(0.0, 50.0), (1.0, 100.0)]);
        assert_eq!(marks(&far.cpu_limit.values, far.sample_clock(), GRAPH, 200.0, (0.0, false)), [], "left of the graph");
    }

    #[test]
    fn marks_do_not_pile_up_in_a_long_history() {
        // Every other sample held, and only 0.04 points for an update.
        let h = history(&(0..2000).map(|k| (f64::from(k), if k % 2 == 0 { 100.0 } else { 80.0 })).collect::<Vec<_>>());
        let all = marks(&h.cpu_limit.values, h.sample_clock(), GRAPH, 0.04, (0.0, false));
        assert_eq!(all.len(), 1, "{all:?}");
        // Two apart stay two, whatever the scale.
        let h = history(&(0..2000).map(|k| (f64::from(k), if k == 500 || k == 1500 { 80.0 } else { 100.0 })).collect::<Vec<_>>());
        let all = marks(&h.cpu_limit.values, h.sample_clock(), GRAPH, 0.04, (0.0, false));
        assert!(all.len() == 2 && all[1].right() < all[0].left(), "{all:?}");
    }

    #[test]
    fn the_words() {
        let windows = |pct, flags| CpuLimit::performance(Some(pct), flags).unwrap();
        assert_eq!(now(Lang::En, Some(&windows(62.0, None))).as_deref(), Some("limited to 62%"));
        assert_eq!((now(Lang::En, Some(&windows(100.0, Some(4.0)))), now(Lang::En, None)), (None, None));
        let linux = |rose| CpuLimit::Throttle { core: Some(12), package: None, rose };
        assert_eq!(now(Lang::En, Some(&linux(Some(true)))).as_deref(), Some("throttled by heat"));
        assert_eq!((now(Lang::En, Some(&linux(Some(false)))), now(Lang::En, Some(&linux(None)))), (None, None));
        assert_eq!(raw(Lang::En, &windows(100.0, Some(17.0))), [("Performance limit", "100% \u{b7} flags 0x11".to_string())]);
        assert_eq!(raw(Lang::En, &windows(80.0, None))[0].1, "80%");
        assert_eq!(raw(Lang::En, &linux(None)), [("Core throttle events", "12".to_string()), ("Package throttle events", "\u{2014}".to_string())]);
    }
}
