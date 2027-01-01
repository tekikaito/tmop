//! Curves over an evening of play: one value per minute at its time, with a gap where there was none.

use super::{clock, local};
use crate::history::ROW_SECS;
use crate::ui::theme::{self, with_alpha, Palette};
use crate::ui::widgets;
use eframe::egui::{self, pos2, Align2, Color32, Pos2, Rect, Shape, Stroke};

pub struct Trace {
    /// One per minute of the session.
    pub values: Vec<Option<f32>>,
    pub color: Color32,
    pub dashed: bool,
    /// Fill the area below it.
    pub fill: bool,
}

/// Where the curves go: `rect` holds them alone, the labels are to the left and below.
#[derive(Clone, Copy)]
pub struct Axes {
    pub rect: Rect,
    /// Seconds since 1970 at the left and the right edge.
    pub time: (i64, i64),
    /// The values at the bottom and the top edge.
    pub range: (f32, f32),
}

impl Axes {
    fn x(&self, t: f32) -> f32 {
        let (a, b) = self.time;
        self.rect.left() + t / (b - a).max(1) as f32 * self.rect.width()
    }

    /// Where `t` is, exact also far from 1970.
    pub fn x_of(&self, t: i64) -> f32 {
        self.x((t - self.time.0) as f32)
    }

    fn y(&self, v: f32) -> f32 {
        let (a, b) = self.range;
        self.rect.bottom() - ((v - a) / (b - a)).clamp(0.0, 1.0) * self.rect.height()
    }

    /// The minute of `starts` at the pointer, if one is near.
    pub fn minute_at(&self, starts: &[i64], x: f32) -> Option<usize> {
        let t = self.time.0 + ((x - self.rect.left()) / self.rect.width() * (self.time.1 - self.time.0) as f32) as i64;
        let i = starts.partition_point(|s| *s <= t).checked_sub(1)?;
        (t - starts[i] < 2 * ROW_SECS).then_some(i)
    }

    /// Lines at `rules` with their labels to the left.
    pub fn draw_rules(&self, p: &egui::Painter, pal: &Palette, rules: &[(f32, String)]) {
        for (v, label) in rules {
            let y = self.y(*v).round() + 0.5;
            p.line_segment([pos2(self.rect.left(), y), pos2(self.rect.right(), y)], Stroke::new(1.0_f32, pal.row_rule()));
            p.text(pos2(self.rect.left() - 8.0, y), Align2::RIGHT_CENTER, label, theme::mono(10.5), pal.text_faint);
        }
    }

    /// The times below, `gap` under the curves.
    pub fn draw_times(&self, p: &egui::Painter, pal: &Palette, gap: f32) {
        for (t, anchor) in times(self.time, self.rect.width(), |t| local(t).1) {
            p.text(pos2(self.x_of(t), self.rect.bottom() + gap), anchor, clock(local(t)), theme::mono(10.5), pal.text_faint);
        }
    }

    pub fn draw(&self, p: &egui::Painter, starts: &[i64], trace: &Trace) {
        let color = trace.color;
        for run in runs(starts, &trace.values) {
            let mut pts: Vec<Pos2> = run.iter().map(|(t, v)| pos2(self.x((*t - self.time.0) as f32 + ROW_SECS as f32 / 2.0), self.y(*v))).collect();
            // A minute on its own is as wide as a minute.
            if let [at] = pts[..] {
                let half = (self.x(ROW_SECS as f32) - self.rect.left()).max(2.0) / 2.0;
                pts = vec![pos2(at.x - half, at.y), pos2(at.x + half, at.y)];
            }
            if trace.fill {
                let mut mesh = egui::Mesh::default();
                for pair in pts.windows(2) {
                    let n = mesh.vertices.len() as u32;
                    // Strong at the curve and gone at the bottom, as the other graphs are filled.
                    let bottom = self.rect.bottom();
                    for (q, a) in [(pair[0], 0.12), (pair[1], 0.12), (pos2(pair[1].x, bottom), 0.0), (pos2(pair[0].x, bottom), 0.0)] {
                        mesh.colored_vertex(q, with_alpha(color, a));
                    }
                    mesh.add_triangle(n, n + 1, n + 2);
                    mesh.add_triangle(n, n + 2, n + 3);
                }
                p.add(Shape::mesh(mesh));
            }
            let stroke = Stroke::new(1.5_f32, color);
            if trace.dashed {
                p.extend(Shape::dashed_line(&pts, stroke, 5.0, 3.0));
            } else {
                p.add(Shape::line(pts, stroke));
            }
        }
    }
}

/// The stretches of minutes that follow each other and have a value.
fn runs(starts: &[i64], values: &[Option<f32>]) -> Vec<Vec<(i64, f32)>> {
    let mut out: Vec<Vec<(i64, f32)>> = Vec::new();
    let mut before = None;
    for (t, v) in starts.iter().zip(values) {
        if let Some(v) = v {
            match out.last_mut().filter(|_| before == Some(*t - ROW_SECS)) {
                Some(run) => run.push((*t, *v)),
                None => out.push(vec![(*t, *v)]),
            }
            before = Some(*t);
        }
    }
    out
}

/// The times written below the curves: both ends, and between them full steps of the clock with room around each.
/// `minute` gives the local minutes since midnight.
fn times((from, to): (i64, i64), width: f32, minute: impl Fn(i64) -> i64) -> Vec<(i64, Align2)> {
    const ROOM: f32 = 64.0;
    let px = width / (to - from).max(1) as f32;
    let mut out = vec![(from, Align2::LEFT_TOP)];
    let step = [5, 10, 15, 30, 60, 120, 240, 480].into_iter().find(|s| (s * 60) as f32 * px >= 1.5 * ROOM);
    if let Some(step) = step {
        let first = from + (step - minute(from).rem_euclid(step)) * 60;
        out.extend((0..).map(|i| first + i * step * 60).take_while(|t| *t < to).filter(|t| (*t - from) as f32 * px >= 1.5 * ROOM && (to - *t) as f32 * px >= 1.5 * ROOM).map(|t| (t, Align2::CENTER_TOP)));
    }
    if width >= 2.0 * ROOM {
        out.push((to, Align2::RIGHT_TOP));
    }
    out
}

/// The lowest and the highest temperature of a chart (°C) for `values`: full tens, at least 30 apart.
pub fn heat_range(values: impl Iterator<Item = f32>) -> (f32, f32) {
    let (lo, hi) = values.fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    if lo > hi {
        return (30.0, 90.0);
    }
    let lo = (lo / 10.0).floor() * 10.0;
    (lo, ((hi / 10.0).ceil() * 10.0).max(lo + 30.0))
}

/// What stands before the words of a legend entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Line,
    Dashed,
    Block,
}

/// A legend entry: a piece of its line (or a block) and its words. Returns where the next one begins.
pub fn legend(p: &egui::Painter, at: Pos2, text: &str, color: Color32, mark: Mark, pal: &Palette, room: f32) -> f32 {
    let (a, b) = (at, at + egui::vec2(16.0, 0.0));
    if mark == Mark::Block {
        p.rect_filled(Rect::from_min_max(a - egui::vec2(0.0, 2.0), b + egui::vec2(0.0, 2.0)), 2.0, color);
    } else if mark == Mark::Dashed {
        p.extend(Shape::dashed_line(&[a, b], Stroke::new(1.5_f32, color), 4.0, 2.0));
    } else {
        p.line_segment([a, b], Stroke::new(1.5_f32, color));
    }
    widgets::text_fit(p, b + egui::vec2(8.0, 0.0), Align2::LEFT_CENTER, text, theme::ui(12.0), pal.text_dim, room - 24.0).right() + 22.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_has_a_gap_where_nothing_was_read() {
        let starts = [0, 60, 120, 240, 300];
        let lens = |v: [Option<f32>; 5]| runs(&starts, &v).iter().map(Vec::len).collect::<Vec<_>>();
        assert_eq!(lens([Some(1.0); 5]), [3, 2], "a missing minute");
        assert_eq!(lens([Some(1.0), None, Some(1.0), None, None]), [1, 1]);
        assert!(lens([None; 5]).is_empty());
    }

    #[test]
    fn times_have_room() {
        let at = |mins: i64, width: f32| times((0, mins * 60), width, |t| 42 + t / 60).into_iter().map(|(t, _)| 42 + t / 60).collect::<Vec<_>>();
        assert_eq!(at(147, 600.0), [42, 90, 120, 150, 189], "no 60: too near to the start");
        assert_eq!(at(10, 600.0), [42, 45, 50, 52]);
        assert_eq!(at(147, 100.0), [42], "no room for a second one");
    }

    #[test]
    fn temperatures_get_full_tens() {
        let of = |v: &[f32]| heat_range(v.iter().copied());
        assert_eq!((of(&[]), of(&[45.0, 84.0]), of(&[61.0, 62.0]), of(&[60.0, 90.0])), ((30.0, 90.0), (40.0, 90.0), (60.0, 90.0), (60.0, 90.0)));
    }

    #[test]
    fn the_pointer_finds_its_minute() {
        let a = Axes { rect: Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 10.0)), time: (600, 1200), range: (0.0, 100.0) };
        let starts = [600, 660, 1140];
        assert_eq!([0.0, 9.0, 11.0, 50.0, 95.0].map(|x| a.minute_at(&starts, x)), [Some(0), Some(0), Some(1), None, Some(2)]);
        assert_eq!((a.x_of(600), a.x_of(1200), a.y(0.0), a.y(100.0), a.y(200.0)), (0.0, 100.0, 10.0, 0.0, 0.0));
    }
}
