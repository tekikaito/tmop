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

    /// The columns of `rect` a line of a sparkline's width shows in (at least half as strong as a dash).
    fn lit(&self, rect: Rect, ppp: f32) -> Vec<bool> {
        ((rect.left() * ppp).ceil() as usize..(rect.right() * ppp).floor() as usize).map(|x| self.column(x) >= 0.7 * ppp).collect()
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

/// A graph of `h` in `rect` without grid and glow, set up further by `with`.
fn plain_graph(h: &History, rect: Rect, ppp: f32, with: impl Fn(&mut Graph<'_>)) -> Pixels {
    Pixels::of(rect.max.to_vec2() + vec2(12.0, 12.0), ppp, |p| {
        let mut g = Graph::new(vec![GraphLine { series: &h.cpu, color: Color32::WHITE, range: (0.0, 100.0) }]);
        (g.bloom, g.clock) = (0.0, h.sample_clock());
        with(&mut g);
        draw_graph(p, rect, &g);
    })
}

/// The lengths of the lit and of the dark stretches of `lit`, without the two cut by its ends.
fn stretches(lit: &[bool]) -> (Vec<usize>, Vec<usize>) {
    let all: Vec<(bool, usize)> = lit.chunk_by(|a, b| a == b).map(|c| (c[0], c.len())).collect();
    let inner = &all[1.min(all.len())..all.len().saturating_sub(1).max(1.min(all.len()))];
    let of = |on: bool| inner.iter().filter(|s| s.0 == on).map(|s| s.1).collect();
    (of(true), of(false))
}

/// The dashes of a level line: 6 points and gaps of 4, all the way across.
fn check_dashes(lit: &[bool], ppp: f32, what: &str) -> Result<(), TestCaseError> {
    let (on, off) = stretches(lit);
    let fits = |n: usize, pt: f32| (n as f32 - pt * ppp).abs() <= 1.5;
    prop_assert!(on.len() >= 22 && on.iter().all(|n| fits(*n, DASH)) && off.iter().all(|n| fits(*n, DASH_GAP)), "{what}: |{}|", picture(lit));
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

/// Rule 232, the look, in absolute figures: dashes of 6 points with flat ends, gaps of 4 with
/// nothing in them, as strong as the stroke is wide.
#[test]
fn a_dash_is_six_points_on_and_four_off() {
    let rect = CARD.translate(vec2(-1.0, 0.0));
    for ppp in [1.0, 1.5, 2.0] {
        for width in [1.4, 1.8, 2.0] {
            let px = plain_graph(&history(|_| 0.004, |_| 50.0), rect, ppp, |g| (g.dashed, g.line_width) = (true, width));
            // From the start of the third dash over ten patterns.
            let from = ((rect.left() + 20.0) * ppp) as usize;
            let columns: Vec<f32> = (0..(100.0 * ppp) as usize).map(|x| px.column(from + x) / ppp).collect();
            for (x, c) in columns.iter().enumerate() {
                let at = (x as f32 + 0.5) / ppp % 10.0;
                // An end is soft over one point; at a scale of 1 that is no pixel at all.
                let want = if at > 0.45 && at < 5.55 { width } else if at > 6.45 && at < 9.55 { 0.0 } else { continue };
                assert!((c - want).abs() < 0.08, "width {width}, scale {ppp}, column {x}: {c} instead of {want}");
            }
            let ink = columns.iter().sum::<f32>() / ppp / 10.0;
            assert!((ink - 6.0 * width).abs() < 0.05 * 6.0 * width, "width {width}, scale {ppp}: {ink} a dash instead of {}", 6.0 * width);
        }
    }
}

/// How much of the ink changes from each picture to the next, 1/30 s apart, over 3 updates of 1 s
/// (each sample 4 ms late): the solid line and the dashed one, picture by picture.
fn ink_changes(value: impl Fn(usize) -> f32, plot: bool) -> Vec<(f32, f32)> {
    let every = 1.004;
    let mut h = History::new(960);
    let mut taken = 0;
    let mut before: Option<[Pixels; 2]> = None;
    let mut out = Vec::new();
    for frame in 0..100 {
        let now = 159.0 * every + frame as f64 / 30.0;
        // In the history 15 ms after it was taken.
        while taken as f64 * every + 0.015 <= now {
            let mut snap = Snapshot::default();
            snap.cpu.total_pct = Some(value(taken));
            h.push_at(&snap, taken as f64 * every, Some(Duration::from_secs(1)));
            taken += 1;
        }
        let phase = graph_map::glide_phase(now - (taken - 1) as f64 * every, 1.0, false);
        let pictures = [false, true].map(|dashed| {
            if plot {
                // As the graphs of the Performance page: 16 points per update, compressed time.
                let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(300.0, 90.0));
                plain_graph(&h, rect, 1.0, |g| (g.dashed, g.phase, g.glide, g.regions, g.line_width) = (dashed, phase, true, 4, 1.4))
            } else {
                card(&h, dashed, phase, 1.0)
            }
        });
        if let Some(b) = &before {
            let change = |k: usize| {
                let moved: f32 = b[k].cover.iter().zip(&pictures[k].cover).map(|(a, b)| (a - b).abs()).sum();
                moved / b[k].cover.iter().sum::<f32>()
            };
            out.push((change(0), change(1)));
        }
        before = Some(pictures);
    }
    out
}

/// Rule 232: a dashed line is as steady as a solid one, whatever its shape: level, noisy (5 to
/// 20 %) and in bursts (2 % with spikes to 100 %), while it glides, when a sample arrives and when
/// one leaves on the left. In every picture at most 1.4 times the solid line's change (up to
/// 1.3 times was measured); a level line practically stands still.
#[test]
fn a_dashed_line_is_as_steady_as_a_solid_one() {
    let mix = |i: usize| (i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(31).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 40;
    let noisy = move |i: usize| 5.0 + (mix(i) % 1000) as f32 * 0.015;
    let bursts = move |i: usize| if mix(i) % 6 == 0 { 100.0 } else { 2.0 };
    let kinds: [(&str, &dyn Fn(usize) -> f32); 3] = [("level", &|_| 0.0), ("noisy", &noisy), ("bursts", &bursts)];
    for plot in [false, true] {
        for (name, value) in kinds {
            let changes = ink_changes(value, plot);
            let most = changes.iter().map(|c| c.1).fold(0.0, f32::max);
            let middle = |mut v: Vec<f32>| {
                v.sort_by(f32::total_cmp);
                (v[v.len() / 2], v.iter().sum::<f32>() / v.len() as f32)
            };
            let (solid, dashed) = (middle(changes.iter().map(|c| c.0).collect()), middle(changes.iter().map(|c| c.1).collect()));
            println!("{} {name}: median and mean, solid {solid:.3?}, dashed {dashed:.3?}, most {most:.3}", if plot { "plot" } else { "card" });
            for (i, (solid, dashed)) in changes.iter().enumerate() {
                assert!(*dashed <= solid * 1.4 + 0.005, "{name}, plot {plot}, picture {i}: {dashed} of the ink changes, {solid} of the solid line's");
            }
        }
    }
}

/// Rule 232: a spike of one sample never vanishes in a gap: something of it shows within 6 points
/// of its peak wherever the pattern lies, and the line rises to it.
#[test]
fn a_spike_is_never_lost_in_a_gap() {
    for spike in 90..102 {
        let h = history(|_| 0.004, |i| if i == spike { 100.0 } else { 0.0 });
        for step in 0..8 {
            let phase = step as f32 / 8.0;
            let (solid, dashed) = (card(&h, false, phase, 1.0), card(&h, true, phase, 1.0));
            let ink = |p: &Pixels, rows: std::ops::Range<usize>| p.cover[rows.start * p.w..rows.end * p.w].iter().sum::<f32>();
            let top = CARD.top() as usize;
            assert!(ink(&dashed, top - 2..top + 6) >= 2.0, "sample {spike}, phase {phase}: {} of {} near the peak", ink(&dashed, top - 2..top + 6), ink(&solid, top - 2..top + 6));
            assert!(ink(&dashed, top + 6..top + 34) >= 0.6 * ink(&solid, top + 6..top + 34), "sample {spike}, phase {phase}: its sides");
        }
    }
}

/// Rule 27 for a dashed line: two samples between missed readings leave a mark wherever they are.
#[test]
fn a_short_dashed_run_is_never_lost_in_a_gap() {
    for at in 90..100 {
        let h = history(|_| 0.004, |i| if i / 2 == at / 2 { 30.0 } else { f32::NAN });
        for phase in [0.0, 0.25, 0.5, 0.75] {
            let ink: f32 = card(&h, true, phase, 1.0).cover.iter().sum();
            assert!(ink > 2.0, "samples from {at}, phase {phase}: {ink}");
        }
    }
}

/// Rule 233: a level line at 0 % and at 100 % is as strong as in the middle, in every column, at
/// the usual display scales and at every width a graph is drawn with, solid and dashed: nothing
/// of it is cut off at the edge.
#[test]
fn a_line_on_the_edge_is_not_cut() {
    for ppp in [1.0, 1.25, 1.5, 2.0] {
        for (dashed, width) in [(false, 1.2), (false, 1.4), (true, 1.4), (false, 1.5), (false, 1.6), (false, 1.8), (true, 1.8), (false, 2.0), (true, 2.0)] {
            // Where the edges fall between two pixels, too.
            for shift in [0.0, 0.3, 0.5, 0.7] {
                let rect = CARD.translate(vec2(0.0, shift));
                let paint = |v: f32| {
                    let px = plain_graph(&history(|_| 0.004, |_| v), rect, ppp, |g| (g.dashed, g.line_width) = (dashed, width));
                    ((rect.left() * ppp).ceil() as usize..(rect.right() * ppp).floor() as usize).map(|x| px.column(x)).collect::<Vec<_>>()
                };
                // 40 points high: 50 % lies 20 points above 0 %, a whole number of pixels at each scale.
                let middle = paint(50.0);
                assert!(middle.iter().any(|c| *c > 0.5));
                for v in [0.0, 100.0] {
                    for (i, (e, m)) in paint(v).iter().zip(&middle).enumerate() {
                        assert!((e - m).abs() < 0.03, "{v} % at scale {ppp}, {shift} lower, width {width}, dashed {dashed}, column {i}: {e} instead of {m}");
                    }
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

/// Rule 235: where nothing glides, every upright grid line falls on whole pixels, wherever it is.
#[test]
fn a_standing_grid_is_sharp() {
    let h = history(|_| 0.0, |_| 50.0);
    for ppp in [1.0, 1.25, 1.5] {
        for shift in [0.0, 0.3, 0.62] {
            let rect = CARD.translate(vec2(shift, 0.0));
            let px = plain_graph(&h, rect, ppp, |g| {
                g.lines[0].color = Color32::TRANSPARENT;
                (g.grid, g.px_per_update) = (Some(Color32::WHITE), 17.3);
            });
            let row = (85.0 * ppp) as usize;
            let paint = &px.cover[row * px.w..(row + 1) * px.w];
            let lines: Vec<&[f32]> = paint.split(|c| *c < 0.02).filter(|l| !l.is_empty()).collect();
            assert!(lines.len() >= 10);
            // At a scale of 1 and 1.25 one full pixel, at 1.5 two equal ones (1.5 pixels wide).
            // The outermost ones may be cut by the edge of the graph.
            for l in &lines[1..lines.len() - 1] {
                let mut l = l.to_vec();
                l.sort_by(|a, b| b.total_cmp(a));
                let sharp = if ppp < 1.5 { l[0] > 0.98 && l[1..].iter().all(|c| *c < 0.15) } else { l.len() == 2 && l[1] > 0.7 };
                assert!(sharp, "scale {ppp}, {shift} further right: {l:?}");
            }
        }
    }
}

/// Rule 238: the upright grid lines of a graph that glides move with time alone, also when a late
/// sample comes, and stand one update apart.
#[test]
fn a_gliding_grid_moves_with_time() {
    const P: f32 = 20.0;
    let taken = [0.0, 1.006, 2.012, 3.3, 4.31, 5.9, 6.906, 7.0, 8.02];
    let mut before: Option<f32> = None;
    for frame in 0..160 {
        let now = 1.05 + frame as f64 / 20.0;
        let mut h = History::new(960);
        for t in taken.iter().filter(|t| **t + 0.015 <= now) {
            h.push_at(&Snapshot::default(), 700.0 + t, Some(Duration::from_secs(1)));
        }
        let newest = h.times.back().unwrap().t - 700.0;
        let phase = graph_map::glide_phase(now - newest, 1.0, false);
        let px = plain_graph(&h, CARD, 1.0, |g| {
            (g.grid, g.px_per_update, g.phase, g.glide) = (Some(Color32::WHITE), P, phase, true);
        });
        // The middle of each line, from the paint of one row between two level ones.
        let row = &px.cover[85 * px.w..86 * px.w];
        let lines: Vec<f32> = (0..px.w).collect::<Vec<_>>().chunk_by(|a, b| (row[*a] > 0.01) == (row[*b] > 0.01)).filter(|c| row[c[0]] > 0.01).map(|c| {
            let ink: f32 = c.iter().map(|x| row[*x]).sum();
            c.iter().map(|x| (*x as f32 + 0.5) * row[*x]).sum::<f32>() / ink
        }).collect();
        // Without the outermost ones, which the edges cut.
        let inner = &lines[1..lines.len() - 1];
        assert!(inner.len() >= 9 && inner.windows(2).all(|w| (w[1] - w[0] - P).abs() < 0.1), "at {now}: {lines:?}");
        let place = inner[0].rem_euclid(P);
        if let Some(b) = before {
            let moved = (b - place).rem_euclid(P);
            assert!((moved - P / 20.0).abs() < 0.1, "at {now}: {moved} px instead of {}", P / 20.0);
        }
        before = Some(place);
    }
}

mod props {
    use super::*;
    use proptest::prelude::*;

    /// The checks of `dashes_follow_the_line`, for the line of these steps from (0, 0).
    fn follow_the_line(steps: &[(f32, f32)], left: f32) -> Result<(), TestCaseError> {
        let mut pts = vec![pos2(0.0, 0.0)];
        for (dx, dy) in steps {
            let last = pts[pts.len() - 1];
            pts.push(pos2(last.x + dx, last.y + dy));
        }
        let (out, strengths) = dashed(&pts, left);
        prop_assert_eq!(out.len(), strengths.len());
        prop_assert!(strengths.iter().all(|s| (0.0..=1.0).contains(s)));
        prop_assert!(pts.iter().all(|p| out.contains(p)), "every point of the line is kept");
        prop_assert_eq!((strengths[0], strengths[strengths.len() - 1]), (1.0, 1.0), "both ends show");
        // The line's length up to each point, and up to the middle of a gap.
        let mut along = vec![0.0f32];
        for w in out.windows(2) {
            along.push(along[along.len() - 1] + w[0].distance(w[1]));
        }
        let middle = |gap: f32| {
            let x = left + gap * (DASH + DASH_GAP) + DASH + DASH_GAP * 0.5;
            let i = out.partition_point(|p| p.x < x).clamp(1, out.len() - 1);
            along[i - 1] + (along[i] - along[i - 1]) * (x - out[i - 1].x) / (out[i].x - out[i - 1].x).max(1e-6)
        };
        // How much each gap hides, soft ends included. What is hidden counts for the gap whose
        // middle is nearest in x. The sum once ran on until a stretch had a strength of exactly 1
        // at both ends, so a dash with an end rounded to 0.999998 joined the gaps beside it.
        let mut hidden = std::collections::BTreeMap::new();
        for i in 1..out.len() {
            prop_assert!(out[i].x >= out[i - 1].x, "in order");
            let (a, b) = (strengths[i - 1], strengths[i]);
            if a.min(b) > 0.999 {
                continue;
            }
            let x = (out[i - 1].x + out[i].x) * 0.5;
            let gap = ((x - left - DASH - DASH_GAP * 0.5) / (DASH + DASH_GAP)).round();
            if a == 0.0 && b == 0.0 {
                // Inside a gap of the pattern, counted from `left`.
                let x = out[i].x - left - gap * (DASH + DASH_GAP);
                prop_assert!(gap >= 0.0 && (DASH - 0.01..=DASH + DASH_GAP + 0.01).contains(&x), "{x}");
            }
            let sum = hidden.entry(gap as i32).or_insert(0.0);
            *sum += out[i - 1].distance(out[i]) * (1.0 - (a + b) * 0.5);
            prop_assert!(*sum <= 2.0 * GAP_REACH + 0.05, "{sum} hidden in gap {gap}");
            // To each side of the middle: the reach and half a soft end. The rest is rounding, of
            // a middle on a steep part.
            let m = middle(gap);
            let reach = (m - along[i - 1]).max(along[i] - m);
            prop_assert!(reach <= GAP_REACH + 0.5 + 0.2, "gap {gap} reaches {reach} from its middle");
        }
        for q in &out {
            let off = pts.windows(2).map(|w| {
                let d = w[1] - w[0];
                q.distance(w[0] + d * ((*q - w[0]).dot(d) / d.length_sq()).clamp(0.0, 1.0))
            }).fold(f32::MAX, f32::min);
            prop_assert!(off < 0.01, "{q:?} is {off} off the line");
        }
        Ok(())
    }

    /// Lines the property failed on.
    #[test]
    fn dashes_follow_a_line_that_failed() {
        let steps = [(6.551301, 15.214893), (6.7301393, 6.8931203), (3.2654064, 0.0), (7.1723943, 15.269281), (5.16196, 0.0)];
        follow_the_line(&steps, -2.4791152).unwrap();
    }

    proptest! {
        /// Rule 232 for any small lateness of the samples, tiny values among the zeros, any moment of
        /// the glide and any display scale.
        #[test]
        fn dashes_are_whole(late in proptest::collection::vec(0.0f64..0.03, 160), tiny in proptest::collection::vec(prop_oneof![3 => Just(0.0f32), 1 => 0.0f32..1.0], 160), phase in 0.0f32..=1.0, ppp in prop_oneof![Just(1.0f32), Just(1.25), Just(1.5), Just(2.0)]) {
            let h = history(|i| late[i], |i| tiny[i]);
            check_dashes(&card(&h, true, phase, ppp).lit(CARD, ppp), ppp, &format!("phase {phase}, scale {ppp}"))?;
        }

        /// Rule 232 on any line: every point is on the line, no gap hides more than
        /// [`GAP_REACH`] to each side of its middle, and no more than the pattern's share is hidden.
        /// The smallest step is 1/64 and not 0.01: from a lower bound that is no multiple of the
        /// upper one's float step, proptest 1.12 itself panics about once in tens of millions of
        /// numbers (`assertion failed: self.low - result < initial.step`).
        #[test]
        fn dashes_follow_the_line(steps in proptest::collection::vec((0.015625f32..8.0, -40.0f32..40.0), 1..60), left in -5.0f32..20.0) {
            follow_the_line(&steps, left)?;
        }

        /// Any numbers at all, the ones that are none included: an answer, and soon.
        #[test]
        fn dashes_of_anything_end(pts in proptest::collection::vec((any::<f32>(), any::<f32>()), 0..20), left in any::<f32>()) {
            let pts: Vec<Pos2> = pts.into_iter().map(|(x, y)| pos2(x, y)).collect();
            let (out, strengths) = dashed(&pts, left);
            prop_assert!(out.len() == strengths.len() && out.len() >= pts.len());
        }
    }
}
