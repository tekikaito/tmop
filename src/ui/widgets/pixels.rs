//! What a graph looks like in pixels (#419, rules 232, 233 and 235): a frame without a window, tessellated by
//! egui and filled in on the CPU as the graphics card does it (a pixel belongs to a triangle when
//! its centre does, colours blended over each other, cut at the clip rect in whole pixels).

use super::*;
use crate::metrics::{History, Snapshot};
use proptest::prelude::{prop_assert, TestCaseError};
use std::time::Duration;

/// The graph's place in the resource card of the Summary page, at a card width of 287 px.
const CARD: Rect = Rect { min: pos2(41.0, 83.0), max: pos2(288.0, 123.0) };

/// How much of each pixel is covered with paint (0..1), row by row.
struct Pixels {
    w: usize,
    h: usize,
    cover: Vec<f32>,
}

impl Pixels {
    /// What `paint` draws at `ppp` physical pixels per point.
    fn of(size: Vec2, ppp: f32, paint: impl Fn(&egui::Painter)) -> Self {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), max_texture_side: Some(4096), ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
        let mut out = ctx.run_ui(input, |ui| paint(ui.painter()));
        out.textures_delta.clear();
        let mut px = Self { w: (size.x * ppp).round() as usize, h: (size.y * ppp).round() as usize, cover: Vec::new() };
        px.cover = vec![0.0; px.w * px.h];
        for prim in ctx.tessellate(out.shapes, ppp) {
            if let egui::epaint::Primitive::Mesh(m) = &prim.primitive {
                for t in m.indices.as_chunks::<3>().0 {
                    px.fill(t.map(|k| m.vertices[k as usize]), prim.clip_rect, ppp);
                }
            }
        }
        px
    }

    fn fill(&mut self, t: [egui::epaint::Vertex; 3], clip: Rect, ppp: f32) {
        let at = t.map(|v| (v.pos.x as f64 * ppp as f64, v.pos.y as f64 * ppp as f64));
        let edge = |a: (f64, f64), b: (f64, f64), p: (f64, f64)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
        let area = edge(at[0], at[1], at[2]);
        if area == 0.0 {
            return;
        }
        let bound = |v: f32, max: usize| ((v * ppp).round().max(0.0) as usize).min(max);
        let (lo_x, hi_x) = at.iter().fold((f64::MAX, f64::MIN), |r, p| (r.0.min(p.0), r.1.max(p.0)));
        let (lo_y, hi_y) = at.iter().fold((f64::MAX, f64::MIN), |r, p| (r.0.min(p.1), r.1.max(p.1)));
        for y in bound(clip.top(), self.h).max(lo_y.max(0.0) as usize)..bound(clip.bottom(), self.h).min(hi_y.max(0.0) as usize + 1) {
            for x in bound(clip.left(), self.w).max(lo_x.max(0.0) as usize)..bound(clip.right(), self.w).min(hi_x.max(0.0) as usize + 1) {
                let p = (x as f64 + 0.5, y as f64 + 0.5);
                let mut alpha = 0.0;
                let inside = (0..3).all(|i| {
                    let (a, b) = (at[(i + 1) % 3], at[(i + 2) % 3]);
                    let e = edge(a, b, p) * area.signum();
                    alpha += e / area.abs() * t[i].color.a() as f64 / 255.0;
                    // An edge two triangles share belongs to one of them.
                    let d = ((b.0 - a.0) * area.signum(), (b.1 - a.1) * area.signum());
                    e > 0.0 || (e == 0.0 && (d.1 < 0.0 || (d.1 == 0.0 && d.0 > 0.0)))
                });
                if inside {
                    let c = &mut self.cover[y * self.w + x];
                    *c = *c * (1.0 - alpha as f32) + alpha as f32;
                }
            }
        }
    }

    /// The paint in column `x`, in pixels: about the line's width where a level line runs.
    fn column(&self, x: usize) -> f32 {
        (0..self.h).map(|y| self.cover[y * self.w + x]).sum()
    }

    /// The columns of `rect` that hold paint (at least a quarter of a pixel).
    fn lit(&self, rect: Rect, ppp: f32) -> Vec<bool> {
        ((rect.left() * ppp).ceil() as usize..(rect.right() * ppp).floor() as usize).map(|x| self.column(x) >= 0.25).collect()
    }
}

fn picture(lit: &[bool]) -> String {
    lit.iter().map(|l| if *l { '#' } else { ' ' }).collect()
}

/// A history of 160 samples of `value(i)`, taken a little later than every second, as a real
/// sampler does (`late`: how much, in seconds).
fn history(late: impl Fn(usize) -> f64, value: impl Fn(usize) -> f32) -> History {
    let mut h = History::new(960);
    let mut t = 100.0;
    for i in 0..160 {
        let mut snap = Snapshot::default();
        snap.cpu.total_pct = Some(value(i)).filter(|v| !v.is_nan());
        h.push_at(&snap, t, Some(Duration::from_secs(1)));
        t += 1.0 + late(i);
    }
    h
}

/// The graph of a Summary card, `phase` of the way from the newest sample to the next.
fn card(h: &History, dashed: bool, phase: f32, ppp: f32) -> Pixels {
    let line = [(&h.cpu, Color32::WHITE, (0.0, 100.0))];
    Pixels::of(vec2(330.0, 160.0), ppp, |p| spark_lines_at(p, CARD, &line, 0.0, Look { live: true, smooth: true, phase, glide: true }, h.sample_clock(), |_| dashed))
}

/// The lengths of the lit and of the dark stretches of `lit`, without the two cut by its ends.
fn stretches(lit: &[bool]) -> (Vec<usize>, Vec<usize>) {
    let all: Vec<(bool, usize)> = lit.chunk_by(|a, b| a == b).map(|c| (c[0], c.len())).collect();
    let inner = &all[1.min(all.len())..all.len().saturating_sub(1).max(1.min(all.len()))];
    let of = |on: bool| inner.iter().filter(|s| s.0 == on).map(|s| s.1).collect();
    (of(true), of(false))
}

/// The dashes of a level line: 6 points and gaps of 4 (with the round ends of a dash, about 7.4
/// and 2.6), all the way across.
fn check_dashes(lit: &[bool], ppp: f32, what: &str) -> Result<(), TestCaseError> {
    let (on, off) = stretches(lit);
    let fits = |n: usize, pt: f32| (n as f32 - pt * ppp).abs() <= 1.0 + ppp;
    prop_assert!(on.len() >= 22 && on.iter().all(|n| fits(*n, 7.0)) && off.iter().all(|n| fits(*n, 3.0)), "{what}: |{}|", picture(lit));
    Ok(())
}

/// Rule 232, the case of #419: an idle GPU's card with dashed lines. The dashes are whole and
/// evenly spaced at every moment of the glide, with samples 1 to 12 ms late.
#[test]
fn an_idle_dashed_sparkline_is_whole() {
    for late in [0.0, 0.001, 0.004, 0.006, 0.012] {
        let h = history(|_| late, |_| 0.0);
        for step in 0..=16 {
            let phase = step as f32 / 16.0;
            check_dashes(&card(&h, true, phase, 1.0).lit(CARD, 1.0), 1.0, &format!("{late} s late, phase {phase}")).unwrap();
        }
    }
}

/// Rule 232: the pattern of a level line stands still while the samples move under it, over
/// several updates; it does not jump when the oldest sample leaves the graph.
#[test]
fn the_dashes_of_a_level_line_stand_still() {
    let shown = |samples: usize, phase: f32| {
        let mut h = History::new(960);
        for i in 0..samples {
            let mut snap = Snapshot::default();
            snap.cpu.total_pct = Some(0.0);
            h.push_at(&snap, 100.0 + i as f64 * 1.004, Some(Duration::from_secs(1)));
        }
        card(&h, true, phase, 1.0)
    };
    let first = shown(150, 0.0);
    for samples in 150..156 {
        for phase in [0.0, 0.3, 0.6, 0.9] {
            let now = shown(samples, phase);
            let most = first.cover.iter().zip(&now.cover).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(most < 0.02, "{samples} samples, phase {phase}: a pixel changed by {most}");
        }
    }
}

/// Rule 233: a level line at 0 % and at 100 % is as strong as in the middle, in every column, at
/// the usual display scales, solid and dashed: nothing of it is cut off at the edge.
#[test]
fn a_line_on_the_edge_is_not_cut() {
    for ppp in [1.0, 1.25, 1.5, 2.0] {
        for dashed in [false, true] {
            let paint = |v: f32| {
                let px = card(&history(|_| 0.004, |_| v), dashed, 0.4, ppp);
                let cols = (CARD.left() * ppp).ceil() as usize..(CARD.right() * ppp).floor() as usize;
                cols.map(|x| px.column(x)).collect::<Vec<_>>()
            };
            // 40 points high: 50 % lies 20 points above 0 %, a whole number of pixels at each scale.
            let middle = paint(50.0);
            assert!(middle.iter().any(|c| *c > 0.9));
            for v in [0.0, 100.0] {
                for (i, (e, m)) in paint(v).iter().zip(&middle).enumerate() {
                    assert!((e - m).abs() < 0.03, "{v} % at scale {ppp}, dashed {dashed}, column {i}: {e} instead of {m}");
                }
            }
        }
    }
}

/// Rule 232 and rule 26: a missed reading is a gap of its own length (two samples, 4 points) in
/// the solid line, and the rest of the line stays whole.
#[test]
fn a_missed_reading_leaves_only_its_own_gap() {
    let h = history(|_| 0.004, |i| if i % 23 == 3 { f32::NAN } else { 0.0 });
    for phase in [0.0, 0.3, 0.7, 1.0] {
        let (on, off) = stretches(&card(&h, false, phase, 1.0).lit(CARD, 1.0));
        assert!(off.len() >= 4 && off.iter().all(|n| (2..=4).contains(n)) && on.iter().all(|n| *n >= 40), "phase {phase}: {on:?} {off:?}");
    }
}

/// Rule 235: the upright grid lines glide with the trace by parts of a pixel.
#[test]
fn grid_lines_glide() {
    let h = history(|_| 0.0, |_| 50.0);
    let at: Vec<f32> = (8..=24)
        .map(|f| {
            let px = Pixels::of(vec2(330.0, 160.0), 1.0, |p| {
                let mut g = Graph::new(vec![GraphLine { series: &h.cpu, color: Color32::TRANSPARENT, range: (0.0, 100.0) }]);
                (g.grid, g.phase, g.glide, g.bloom) = (Some(Color32::WHITE), f as f32 / 64.0, true, 0.0);
                draw_graph(p, CARD, &g);
            });
            // One line, on a row between two level ones: the centre of its paint.
            let paint: Vec<(f32, f32)> = (198..212).map(|x| (x as f32 + 0.5, px.cover[85 * px.w + x])).collect();
            let sum: f32 = paint.iter().map(|p| p.1).sum();
            assert!(sum > 0.5, "a grid line");
            paint.iter().map(|p| p.0 * p.1).sum::<f32>() / sum
        })
        .collect();
    // 16 points per update, 1/64 of an update a step: a quarter of a pixel to the left.
    for w in at.windows(2) {
        assert!((w[0] - w[1] - 0.25).abs() < 0.12, "{at:?}");
    }
}

mod props {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// Rule 232 for any small lateness of the samples, tiny values among the zeros, any moment of
        /// the glide and any display scale.
        #[test]
        fn dashes_are_whole(late in proptest::collection::vec(0.0f64..0.03, 160), tiny in proptest::collection::vec(prop_oneof![3 => Just(0.0f32), 1 => 0.0f32..1.0], 160), phase in 0.0f32..=1.0, ppp in prop_oneof![Just(1.0f32), Just(1.25), Just(1.5), Just(2.0)]) {
            let h = history(|i| late[i], |i| tiny[i]);
            check_dashes(&card(&h, true, phase, ppp).lit(CARD, ppp), ppp, &format!("phase {phase}, scale {ppp}"))?;
        }

        /// Rule 232 on any line: the dashes cover the pattern's share of its length, every dash but
        /// the first and the last is one dash long, and every point of a dash lies on the line.
        #[test]
        fn dashes_follow_the_line(steps in proptest::collection::vec((0.01f32..8.0, -40.0f32..40.0), 1..60), left in -5.0f32..20.0) {
            let mut pts = vec![pos2(0.0, 0.0)];
            for (dx, dy) in &steps {
                let last = pts[pts.len() - 1];
                pts.push(pos2(last.x + dx, last.y + dy));
            }
            let length = |p: &[Pos2]| p.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
            // The line from `left` on, worked out another way: cut where it crosses.
            let mut seen: Vec<Pos2> = pts.iter().copied().filter(|p| p.x >= left).collect();
            if let Some(i) = pts.iter().position(|p| p.x >= left).filter(|i| *i > 0) {
                let (a, b) = (pts[i - 1], pts[i]);
                seen.insert(0, a + (b - a) * ((left - a.x) / (b.x - a.x)));
            }
            let total = length(&seen);
            let out = dashes(&pts, left, DASH, DASH_GAP);
            let whole = (total / (DASH + DASH_GAP)).floor();
            let want = whole * DASH + (total - whole * (DASH + DASH_GAP)).min(DASH);
            prop_assert!((out.iter().map(|d| length(d)).sum::<f32>() - want).abs() < 0.05 + total * 1e-3);
            for d in out.iter().take(out.len().saturating_sub(1)) {
                prop_assert!((length(d) - DASH).abs() < 0.05, "{}", length(d));
            }
            for q in out.iter().flatten() {
                let off = pts.windows(2).map(|w| {
                    let d = w[1] - w[0];
                    q.distance(w[0] + d * ((*q - w[0]).dot(d) / d.length_sq()).clamp(0.0, 1.0))
                }).fold(f32::MAX, f32::min);
                prop_assert!(off < 0.01 && q.x >= left - 0.01, "{q:?} is {off} off the line");
            }
        }
    }
}
