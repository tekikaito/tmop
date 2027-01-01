//! Where the clock history and the CPU details show what the system reports about the CPU being held back (#220, rule 268).

use crate::i18n::Lang;
use crate::metrics::cpu_limit::{CpuLimit, NO_FIGURE};
use crate::metrics::Clock;
use crate::tr;
use crate::ui::graph_map::{glide_offset, TimeAxis};
use crate::ui::pro_pages::fmt_span;
use crate::ui::theme::{self, Palette};
use eframe::egui::{pos2, Color32, Pos2, Rect};
use std::collections::VecDeque;

/// The narrowest mark, so that a single sample is seen.
const MIN_W: f32 = 4.0;
/// How far beside a mark the pointer still finds it, and how far below the graph.
const REACH: (f32, f32) = (5.0, 14.0);

/// A time the CPU was held, as it is drawn: the width of `rect` is the line below the graph, its height the graph.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub rect: Rect,
    held: Held,
    /// More than one such time, too near to each other to be drawn apart.
    several: bool,
}

/// A stretch of a history in which the CPU was held.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    /// The ages of its ends in updates.
    newer: f32,
    older: f32,
    /// The lowest and the highest limit in it, in the values of [`CpuLimit::graph`].
    limit: (f32, f32),
}

impl Held {
    /// Takes in the limits of `other` and the time up to its older end.
    fn extend(&mut self, other: &Held) {
        self.older = self.older.max(other.older);
        self.limit = (self.limit.0.min(other.limit.0), self.limit.1.max(other.limit.1));
    }
}

/// The stretches of a history of [`CpuLimit::graph`] values in which the CPU was held, newest first. A held sample stands for the time since the sample before, but not for a gap.
fn stretches(values: &VecDeque<f32>, clock: Option<Clock<'_>>) -> Vec<Held> {
    let n = values.len();
    let timed: Vec<(f32, bool)> = match clock.filter(|c| c.covers(n)) {
        Some(c) => c.ages().take(n).collect(),
        None => (0..n).map(|k| (k as f32, false)).collect(),
    };
    let mut out: Vec<Held> = Vec::new();
    for (k, v) in values.iter().rev().enumerate().filter(|(_, v)| **v > 0.5) {
        let (newer, gap) = timed[k];
        let older = timed.get(k + 1).filter(|_| !gap).map_or(newer, |t| t.0);
        let held = Held { newer, older, limit: (*v, *v) };
        match out.last_mut() {
            Some(last) if last.older >= newer => last.extend(&held),
            _ => out.push(held),
        }
    }
    out
}

/// The marks in `graph`, `px` wide for each update, which moves with the traces by `phase` and `glide`; newest first, and none over
/// another: where many updates share a pixel, marks at their least width would pile up.
pub fn marks(values: &VecDeque<f32>, clock: Option<Clock<'_>>, graph: Rect, px: f32, (phase, glide): (f32, bool)) -> Vec<Mark> {
    let axis = TimeAxis::new(graph.right(), graph.width(), px, 1);
    let offset = glide_offset(phase, glide, values.len());
    let mark = |held: Held| {
        let right = axis.x_of(held.newer + offset);
        let left = axis.x_of(held.older + offset).min(right - MIN_W);
        // At the edge a mark keeps its least width too.
        let (left, right) = if left < graph.right() && right > graph.right() { (left.min(graph.right() - MIN_W), graph.right()) } else { (left, right) };
        (right > graph.left() && left < graph.right()).then(|| Mark { rect: Rect::from_min_max(pos2(left.max(graph.left()), graph.top()), pos2(right, graph.bottom())), held, several: false })
    };
    let mut out: Vec<Mark> = Vec::new();
    for m in stretches(values, clock).into_iter().filter_map(mark) {
        match out.last_mut() {
            Some(last) if m.rect.right() >= last.rect.left() => {
                last.rect.min.x = last.rect.left().min(m.rect.left());
                last.held.extend(&m.held);
                last.several = true;
            }
            _ => out.push(m),
        }
    }
    out
}

/// The line below the graph that shows `mark`, 4 points high.
pub fn line(mark: &Mark) -> Rect {
    let y = mark.rect.bottom() + 3.0;
    Rect::from_min_max(pos2(mark.rect.left(), y), pos2(mark.rect.right(), y + 4.0))
}

/// Its colour: the red of a warning, softened as far as it is still seen on the card.
pub fn colour(pal: &Palette) -> Color32 {
    let red = theme::status(pal).danger;
    (0..=50u8).rev().map(|t| theme::mix(red, pal.card, f32::from(t) / 100.0)).find(|c| theme::contrast(*c, pal.card) >= theme::MUTED_CONTRAST).unwrap_or(red)
}

/// The mark at the pointer: over the line, which is thin, also a little beside and below it and in the graph above it.
pub fn at(marks: &[Mark], pos: Pos2) -> Option<&Mark> {
    let away = |m: &Mark| (m.rect.left() - pos.x).max(pos.x - m.rect.right()).max(0.0);
    marks.iter().filter(|m| (m.rect.top()..=m.rect.bottom() + REACH.1).contains(&pos.y) && away(m) <= REACH.0).min_by(|a, b| away(a).total_cmp(&away(b)))
}

/// What a mark says at the pointer: how far the CPU was held, and when. `step`: the seconds of an update, `since`: those since the
/// newest sample.
pub fn hint(lang: Lang, mark: &Mark, step: f32, since: f32) -> (String, String) {
    let Held { newer, older, limit: (low, high) } = mark.held;
    let secs = |s: f32| fmt_span(s.max(0.0).round() as u64);
    let (from, to) = (secs(older * step + since), secs(newer * step + since));
    let counted = high >= NO_FIGURE;
    let what = if counted {
        tr!(lang, limit_mark_heat).to_string()
    } else {
        tr!(lang, limit_mark, limit = if low < high { format!("{low:.0}\u{2013}{high:.0}%") } else { format!("{low:.0}%") })
    };
    let when = if older <= newer {
        tr!(lang, limit_mark_at, at = to)
    } else if mark.several {
        tr!(lang, limit_mark_several, from = from, to = to)
    } else if counted {
        // When it began is known, not how long it lasted.
        tr!(lang, limit_mark_counted, from = from, to = to)
    } else if newer < 0.5 && since <= 2.5 * step {
        tr!(lang, limit_mark_since, from = secs(older * step))
    } else {
        tr!(lang, limit_mark_for, length = secs((older - newer) * step), from = from, to = to)
    };
    (what, when)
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
        stretches(&h.cpu_limit.values, h.sample_clock()).iter().map(|s| (s.newer, s.older)).collect()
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
        let at = |phase, glide| marks(&h.cpu_limit.values, h.sample_clock(), GRAPH, 10.0, (phase, glide)).iter().map(|m| m.rect).collect::<Vec<_>>();
        // Held at age 2, free at age 3.
        assert_eq!(at(0.0, false), [Rect::from_min_max(pos2(170.0, 0.0), pos2(180.0, 50.0))]);
        assert_eq!(at(0.5, true), [Rect::from_min_max(pos2(175.0, 0.0), pos2(185.0, 50.0))], "moves with the traces");
        for (samples, phase) in [(vec![(0.0, 50.0), (1.0, 50.0)], 0.1), (vec![(0.0, 50.0)], 0.0), (vec![(0.0, 100.0), (1.0, 50.0)], 0.9)] {
            let h = history(&samples);
            for m in marks(&h.cpu_limit.values, h.sample_clock(), GRAPH, 10.0, (phase, samples.len() > 1)) {
                let m = m.rect;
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
        assert!(all.len() == 1 && all[0].several, "{all:?}");
        // Two apart stay two, whatever the scale.
        let h = history(&(0..2000).map(|k| (f64::from(k), if k == 500 || k == 1500 { 80.0 } else { 100.0 })).collect::<Vec<_>>());
        let all = marks(&h.cpu_limit.values, h.sample_clock(), GRAPH, 0.04, (0.0, false));
        assert!(all.len() == 2 && all[1].rect.right() < all[0].rect.left(), "{all:?}");
    }

    #[test]
    fn a_mark_is_found_and_says_what_and_when() {
        let h = history(&[(0.0, 100.0), (1.0, 72.0), (2.0, 85.0), (3.0, 100.0), (4.0, 100.0), (5.0, 100.0), (6.0, 100.0), (7.0, 62.0), (8.0, 62.0)]);
        let all = marks(&h.cpu_limit.values, h.sample_clock(), GRAPH, 10.0, (0.0, false));
        let said = |x: f32, y: f32, since: f32| at(&all, pos2(x, y)).map(|m| hint(Lang::En, m, 1.0, since));
        let text = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        // Ages 0 to 2 and 6 to 8: on the line, beside it, and in the graph.
        for (x, y) in [(190.0, 55.0), (176.0, 60.0), (190.0, 10.0)] {
            assert_eq!(said(x, y, 0.4), text("CPU limited to 62%", "for the last 2 s"), "{x} {y}");
        }
        assert_eq!(said(130.0, 55.0, 0.0), text("CPU limited to 72\u{2013}85%", "for 2 s, from 8 s to 6 s ago"));
        assert_eq!((said(160.0, 55.0, 0.0), said(190.0, 80.0, 0.0)), (None, None), "between them, and far below");
        // Paused since: it is not known whether it went on.
        assert_eq!(said(190.0, 55.0, 30.0), text("CPU limited to 62%", "for 2 s, from 32 s to 30 s ago"));
        let mark = |newer, older, limit, several| Mark { rect: GRAPH, held: Held { newer, older, limit: (limit, limit) }, several };
        assert_eq!(hint(Lang::En, &mark(4.0, 5.0, NO_FIGURE, false), 2.0, 0.0), ("CPU throttled by heat".into(), "counted between 10 s and 8 s ago".into()), "not how long");
        assert_eq!(hint(Lang::En, &mark(4.0, 9.0, 50.0, true), 1.0, 0.0).1, "several times, between 9 s and 4 s ago");
        assert_eq!(hint(Lang::En, &mark(4.0, 4.0, 50.0, false), 1.0, 0.0).1, "reported 4 s ago");
    }

    #[test]
    fn the_line_is_seen_on_every_built_in_palette() {
        for p in crate::palette::built_in() {
            let has = theme::contrast(colour(&p.palette), p.palette.card);
            assert!(has >= theme::MUTED_CONTRAST, "{}: {has:.2}", p.id);
        }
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
