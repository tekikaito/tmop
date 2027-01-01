//! Hardware line set: thin front views of the machine's parts (CPU, memory module, drive, graphics card, network, battery,
//! NPU, mainboard), each with one bright corner like the lit part of the other icons (#411), and the large isometric drawings
//! of a device taken apart. The isometric transform also draws some icons of [`super::widgets::draw_icon`].

use super::theme::{with_alpha, Palette};
use super::widgets;
use eframe::egui::{pos2, vec2, Align2, Color32, Painter, Pos2, Rect, Shape, Stroke};

/// A part of the machine to draw with [`draw`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hardware {
    Cpu,
    Memory,
    /// NVMe M.2 solid state drive.
    Disk,
    /// Spinning disk, for volumes that are not solid state.
    Hdd,
    Gpu,
    Network,
    Battery,
    Npu,
    Mainboard,
    /// The CPU package taken apart: heat spreader, die, substrate, socket pins.
    CpuExploded,
}

impl Hardware {
    /// Size of the drawing's view box: (48, 48) for the parts and (200, 240) for the exploded CPU.
    pub fn view_box(self) -> (f32, f32) {
        match self {
            Hardware::CpuExploded => (200.0, 240.0),
            _ => (48.0, 48.0),
        }
    }
}

/// Isometric drawing surface: local coordinates (x, y) land at
/// `origin + ((x - y) * kx, (x + y) * ky) * scale`, the SVG matrix `(kx ky -kx ky)`.
pub(super) struct Iso<'a> {
    pub p: &'a Painter,
    pub origin: Pos2,
    pub kx: f32,
    pub ky: f32,
    pub scale: f32,
    pub width: f32,
    pub color: Color32,
}

impl Iso<'_> {
    pub fn pt(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.origin.x + (x - y) * self.kx * self.scale, self.origin.y + (x + y) * self.ky * self.scale)
    }

    fn stroke(&self, alpha: f32) -> Stroke {
        Stroke::new(self.width, with_alpha(self.color, alpha))
    }

    fn fill(&self, pts: Vec<Pos2>, fill: f32) {
        if fill > 0.0 {
            self.p.add(Shape::convex_polygon(pts, with_alpha(self.color, fill), Stroke::NONE));
        }
    }

    /// Open or closed polyline through local points, stroked at `alpha`, closed shapes also filled at `fill`.
    pub fn poly(&self, pts: &[(f32, f32)], closed: bool, alpha: f32, fill: f32) {
        let pts: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        if closed {
            self.fill(pts.clone(), fill);
            self.p.add(Shape::closed_line(pts, self.stroke(alpha)));
        } else {
            self.p.add(Shape::line(pts, self.stroke(alpha)));
        }
    }

    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32, alpha: f32, fill: f32) {
        self.poly(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], true, alpha, fill);
    }

    pub fn circle(&self, cx: f32, cy: f32, r: f32, alpha: f32, fill: f32) {
        self.ellipse(cx, cy, r, r, alpha, fill);
    }

    /// Ellipse with radii (`rx`, `ry`) in local coordinates.
    pub fn ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32, alpha: f32, fill: f32) {
        let pts: Vec<(f32, f32)> = (0..32).map(|i| {
            let a = std::f32::consts::TAU * i as f32 / 32.0;
            (cx + rx * a.cos(), cy + ry * a.sin())
        }).collect();
        self.poly(&pts, true, alpha, fill);
    }

    /// A filled dot of radius `r` (SVG `fill="currentColor"` circles).
    pub fn dot(&self, cx: f32, cy: f32, r: f32, alpha: f32) {
        let pts: Vec<Pos2> = (0..12).map(|i| {
            let a = std::f32::consts::TAU * i as f32 / 12.0;
            self.pt(cx + r * a.cos(), cy + r * a.sin())
        }).collect();
        self.p.add(Shape::convex_polygon(pts, with_alpha(self.color, alpha), Stroke::NONE));
    }

    pub fn seg(&self, x1: f32, y1: f32, x2: f32, y2: f32, alpha: f32) {
        self.p.line_segment([self.pt(x1, y1), self.pt(x2, y2)], self.stroke(alpha));
    }

    /// Elliptical arc of the circle (cx, cy, r) from `a0` to `a1` degrees.
    pub fn arc(&self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, alpha: f32) {
        let n = 24;
        let pts: Vec<Pos2> = (0..=n).map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            self.pt(cx + r * a.cos(), cy + r * a.sin())
        }).collect();
        self.p.add(Shape::line(pts, self.stroke(alpha)));
    }
}

/// The surface of the thin front views: a box of 48 units at `tl`, `s` px per unit, lines of 1.2 px.
struct Front<'a> {
    p: &'a Painter,
    tl: Pos2,
    s: f32,
    ppp: f32,
    color: Color32,
    lit: Color32,
}

impl Front<'_> {
    /// A point of the box, moved to the middle of a physical pixel: an upright or level line stays sharp at every size.
    fn at(&self, (x, y): (f32, f32)) -> Pos2 {
        let snap = |v: f32| ((v * self.ppp - 0.5).round() + 0.5) / self.ppp;
        pos2(snap(self.tl.x + x * self.s), snap(self.tl.y + y * self.s))
    }
    fn open(&self, pts: &[(f32, f32)], color: Color32) {
        self.p.add(Shape::line(pts.iter().map(|&q| self.at(q)).collect(), Stroke::new(1.2_f32, color)));
    }
    /// An edge that runs on.
    fn line(&self, pts: &[(f32, f32)]) {
        self.open(pts, self.color);
    }
    /// The bright part.
    fn lit(&self, pts: &[(f32, f32)]) {
        self.open(pts, self.lit);
    }
    /// Pins, contacts and what lies behind.
    fn faint(&self, pts: &[(f32, f32)]) {
        self.open(pts, with_alpha(self.color, 0.6));
    }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32, color: Color32) {
        let pts = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
        self.p.add(Shape::closed_line(pts.iter().map(|&q| self.at(q)).collect(), Stroke::new(1.2_f32, color)));
    }
    fn ring(&self, x: f32, y: f32, r: f32, color: Color32) {
        self.p.circle_stroke(self.tl + vec2(x, y) * self.s, r * self.s, Stroke::new(1.2_f32, color));
    }
    /// The outline of a box from (`x0`, `y0`) to (`x1`, `y1`): its top left corner is bright, with a gap to the rest. The bright corner is
    /// `c` long, the gap ends `e` from the corner.
    fn body(&self, (x0, y0): (f32, f32), (x1, y1): (f32, f32), c: f32, e: (f32, f32)) {
        self.line(&[(x0 + e.0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0 + e.1)]);
        self.lit(&[(x0, y0 + c), (x0, y0), (x0 + c, y0)]);
    }
    /// A chip with a second outline inside and its pins all around.
    fn chip(&self) {
        self.body((9.5, 9.5), (38.5, 38.5), 5.5, (10.5, 10.5));
        for a in [16.5, 24.0, 31.5] {
            for b in [3.5, 41.5] {
                self.faint(&[(a, b), (a, b + 3.0)]);
                self.faint(&[(b, a), (b + 3.0, a)]);
            }
        }
    }
}

fn front<'a>(p: &'a Painter, rect: Rect, color: Color32, lit: Color32) -> Front<'a> {
    let side = rect.width().min(rect.height());
    Front { p, tl: rect.center() - vec2(side, side) / 2.0, s: side / 48.0, ppp: p.ctx().pixels_per_point(), color, lit }
}

/// A battery charged to `frac`, its charge in `fill`.
pub(super) fn battery(p: &Painter, rect: Rect, color: Color32, lit: Color32, fill: Color32, frac: f32) {
    let g = front(p, rect, color, lit);
    g.body((3.5, 13.5), (40.5, 34.5), 4.5, (9.5, 9.5));
    g.faint(&[(44.5, 20.5), (44.5, 27.5)]);
    let w = 29.0 * frac.clamp(0.0, 1.0);
    if w >= 1.0 {
        let (a, b) = (g.at((7.5, 17.5)), g.at((7.5 + w, 30.5)));
        p.rect_filled(Rect::from_min_max(a, b), 0.0, with_alpha(fill, 0.35));
        g.rect(7.5, 17.5, w, 13.0, fill);
    }
}

/// Draws `kind` into `rect`, centred: lines of 1.2 px in `color` with a bright part in `lit`.
pub fn draw(p: &Painter, rect: Rect, kind: Hardware, color: Color32, lit: Color32) {
    let g = front(p, rect, color, lit);
    match kind {
        Hardware::Cpu => {
            g.chip();
            g.body((17.5, 17.5), (30.5, 30.5), 4.5, (8.5, 8.5));
        }
        Hardware::Memory => {
            g.body((3.5, 13.5), (44.5, 32.5), 4.5, (9.5, 9.5));
            for x in [9.5, 20.5, 31.5] {
                g.rect(x, 18.5, 7.0, 9.0, color);
            }
            for i in 0..8 {
                let x = 6.5 + 5.0 * i as f32;
                g.faint(&[(x, 35.5), (x, 38.5)]);
            }
        }
        Hardware::Disk => {
            g.faint(&[(7.5, 24.5), (12.0, 8.5), (36.0, 8.5), (40.5, 24.5)]);
            g.body((4.5, 27.5), (43.5, 39.5), 4.5, (8.5, 8.5));
            g.lit(&[(33.0, 33.5), (37.5, 33.5)]);
        }
        Hardware::Hdd => {
            g.body((8.5, 3.5), (39.5, 44.5), 5.5, (10.5, 10.5));
            g.ring(24.0, 19.5, 11.5, color);
            g.ring(24.0, 19.5, 2.5, color);
            g.faint(&[(34.5, 39.5), (27.5, 26.5)]);
        }
        Hardware::Gpu => {
            g.faint(&[(3.5, 7.0), (3.5, 40.0)]);
            g.body((7.5, 11.5), (44.5, 33.5), 5.0, (9.5, 9.5));
            g.ring(18.5, 22.5, 6.5, color);
            g.ring(35.0, 22.5, 6.5, color);
            g.ring(18.5, 22.5, 1.8, lit);
            g.ring(35.0, 22.5, 1.8, color);
            g.faint(&[(13.0, 36.5), (13.0, 39.5), (30.0, 39.5), (30.0, 36.5)]);
        }
        Hardware::Network => {
            g.rect(18.5, 5.5, 11.0, 9.0, lit);
            g.line(&[(24.0, 17.5), (24.0, 22.5)]);
            g.line(&[(9.5, 30.5), (9.5, 22.5), (38.5, 22.5), (38.5, 30.5)]);
            g.rect(4.5, 33.5, 10.0, 9.0, color);
            g.rect(33.5, 33.5, 10.0, 9.0, with_alpha(color, 0.6));
        }
        Hardware::Battery => battery(p, rect, color, lit, color, 0.6),
        Hardware::Npu => {
            g.chip();
            g.rect(16.5, 16.5, 15.0, 15.0, with_alpha(color, 0.6));
            g.rect(21.5, 21.5, 5.0, 5.0, color);
        }
        Hardware::Mainboard => {
            g.body((3.5, 3.5), (44.5, 44.5), 5.5, (10.5, 10.5));
            g.rect(10.5, 11.5, 14.0, 14.0, color);
            for x in [31.5, 37.5] {
                g.faint(&[(x, 9.5), (x, 27.5)]);
            }
            for y in [33.5, 38.5] {
                g.faint(&[(10.5, y), (37.5, y)]);
            }
        }
        Hardware::CpuExploded => {
            let (vw, vh) = kind.view_box();
            let s = (rect.width() / vw).min(rect.height() / vh);
            exploded(p, rect.center() - vec2(vw, vh) * s / 2.0, s, Exploded::Cpu, color, color, 1.0);
        }
    }
}

/// A device taken apart into four stacked layers (200 x 240 view box, see [`exploded`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exploded {
    /// Heat spreader, die, substrate, socket.
    Cpu,
    /// Heat spreader, DRAM chips, PCB, slot.
    Memory,
    /// Label, NAND, controller, M.2 interface.
    Disk,
    /// Shroud, die, VRAM, PCB and bus.
    Gpu,
    /// Shield, controller, PHY, link.
    Network,
    /// Fins, heat pipes, sensor plate, base.
    Thermal,
    /// Containers, engine, runtime, host.
    Docker,
}

/// Top of each layer in the open exploded view box; a layer's diamond is centred 30 units lower.
const LAYERS: [f32; 4] = [0.0, 52.0, 104.0, 156.0];
/// Distance between two layers while the device is still in one piece.
const CLOSED_GAP: f32 = 9.0;
/// Share of the opening by which each lower gap starts to open after the one above it.
const GAP_DELAY: f32 = 0.15;

/// How far the three gaps between the layers are open, top to bottom, at `open` (0 in one piece,
/// 1 apart): one after the other, each slowing down towards its end.
fn gaps(open: f32) -> [f32; 3] {
    std::array::from_fn(|i| {
        let t = ((open - GAP_DELAY * i as f32) / (1.0 - 2.0 * GAP_DELAY)).clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    })
}

/// Top of each layer at `open`. The stack opens up and down from the middle of the view box;
/// at 1 the layers are at [`LAYERS`].
fn layers(open: f32) -> [f32; 4] {
    let mut y = [0.0; 4];
    for (i, g) in gaps(open).into_iter().enumerate() {
        y[i + 1] = y[i] + CLOSED_GAP + (LAYERS[i + 1] - LAYERS[i] - CLOSED_GAP) * g;
    }
    let top = (LAYERS[3] - y[3]) / 2.0;
    y.map(|v| v + top)
}

/// Opacity of each layer at `open`. The top one hides the others until they come out from under it.
fn fades(open: f32) -> [f32; 4] {
    let [a, b, c] = gaps(open);
    [1.0, a, b, c]
}

/// Drawing surface of the exploded view: view-box units at `tl`, `s` px per unit, 1.2 px strokes.
/// `fade` (0..1) scales every opacity.
#[derive(Clone, Copy)]
struct Fig<'a> {
    p: &'a Painter,
    tl: Pos2,
    s: f32,
    color: Color32,
    accent: Color32,
    fade: f32,
}

type Uv = (f32, f32, f32, f32);

impl Fig<'_> {
    fn at(&self, (x, y): (f32, f32)) -> Pos2 {
        self.tl + vec2(x, y) * self.s
    }
    fn stroke(&self, a: f32) -> Stroke {
        Stroke::new(1.2_f32, with_alpha(self.color, a * self.fade))
    }
    fn line(&self, pts: &[(f32, f32)], a: f32) {
        self.p.add(Shape::line(pts.iter().map(|&q| self.at(q)).collect(), self.stroke(a)));
    }
    fn closed(&self, pts: &[(f32, f32)], a: f32) {
        self.p.add(Shape::closed_line(pts.iter().map(|&q| self.at(q)).collect(), self.stroke(a)));
    }
    fn dot(&self, q: (f32, f32), r: f32, a: f32) {
        self.p.circle_filled(self.at(q), r * self.s, with_alpha(self.color, a * self.fade));
    }
    fn guide(&self, x: f32, y0: f32, y1: f32) {
        self.p.extend(Shape::dashed_line(&[self.at((x, y0)), self.at((x, y1))], self.stroke(0.35), 2.0, 3.0));
    }
    /// Guides dropping from the top layer to the bottom one through the (u, v) points.
    fn guides(&self, [top, .., bottom]: [f32; 4], uv: &[(f32, f32)]) {
        for &(u, v) in uv {
            let ((x, a), (_, b)) = (Self::q(top, u, v), Self::q(bottom, u, v));
            self.guide(x, a, b);
        }
    }
    /// Point on the plane of the layer at `y`: (0, 0) is the top corner of its 120 x 60 diamond,
    /// `u` runs to the right corner, `v` to the left one.
    fn q(y: f32, u: f32, v: f32) -> (f32, f32) {
        (100.0 + 60.0 * (u - v), 6.0 + y + 30.0 * (u + v))
    }
    /// The (u0, v0)..(u1, v1) patch of layer `y`: top, right, bottom, left corner.
    fn quad(y: f32, (u0, v0, u1, v1): Uv) -> [(f32, f32); 4] {
        [Self::q(y, u0, v0), Self::q(y, u1, v0), Self::q(y, u1, v1), Self::q(y, u0, v1)]
    }
    fn patch(&self, y: f32, uv: Uv, a: f32) {
        self.closed(&Self::quad(y, uv), a);
    }
    fn patch_fill(&self, y: f32, uv: Uv, a: f32, fill: f32) {
        let pts: Vec<Pos2> = Self::quad(y, uv).iter().map(|&q| self.at(q)).collect();
        self.p.add(Shape::convex_polygon(pts, with_alpha(self.color, fill * self.fade), self.stroke(a)));
    }
    /// The highlighted part: filled and stroked in the accent colour.
    fn accent(&self, y: f32, uv: Uv) {
        let pts: Vec<Pos2> = Self::quad(y, uv).iter().map(|&q| self.at(q)).collect();
        self.p.add(Shape::convex_polygon(pts, with_alpha(self.accent, 0.35 * self.fade), Stroke::new(1.2_f32, with_alpha(self.accent, self.fade))));
    }
    /// A slab: the patch outlined at `a` with its two front faces `h` units deep.
    fn block(&self, y: f32, uv: Uv, h: f32, a: f32) {
        let [_, r, b, l] = Self::quad(y, uv);
        self.closed(&Self::quad(y, uv), a);
        self.line(&[l, (l.0, l.1 + h), (b.0, b.1 + h), (r.0, r.1 + h), r], 0.6);
        self.line(&[b, (b.0, b.1 + h)], 0.6);
    }
    /// Circle of radius `r` (uv units) on layer `y`, an ellipse on screen.
    fn ring(&self, y: f32, cu: f32, cv: f32, r: f32, a: f32) {
        let pts: Vec<(f32, f32)> = (0..32).map(|i| {
            let t = std::f32::consts::TAU * i as f32 / 32.0;
            Self::q(y, cu + r * t.cos(), cv + r * t.sin())
        }).collect();
        self.closed(&pts, a);
    }
}

/// The exploded `kind` (200 x 240 view box) at `top_left`, `s` px per unit. `accent` tints the
/// layer that does the work (the CPU die, the DRAM chips, the NAND, ...). `open`: 0 in one piece,
/// 1 taken apart, see [`layers`].
fn exploded(p: &Painter, top_left: Pos2, s: f32, kind: Exploded, color: Color32, accent: Color32, open: f32) {
    let ys = layers(open);
    let [y0, y1, y2, y3] = ys;
    // One surface per layer; the guides come out with the bottom one.
    let [f0, f1, f2, f3] = fades(open).map(|fade| Fig { p, tl: top_left, s, color, accent, fade });
    let q = Fig::q;
    match kind {
        Exploded::Cpu => {
            for (x, a, b) in [(40.0, y0 + 36.0, y3 + 36.0), (160.0, y0 + 36.0, y3 + 36.0), (100.0, y0 + 6.0, y3 + 6.0), (100.0, y0 + 72.0, y3 + 70.0)] {
                f3.guide(x, a, b);
            }
            // Heat spreader.
            f0.block(y0, (0.0, 0.0, 1.0, 1.0), 6.0, 1.0);
            f0.patch(y0, (0.1, 0.1, 0.9, 0.9), 0.6);
            f0.line(&[(92.0, y0 + 20.0), (108.0, y0 + 20.0)], 0.4);
            // Die on its package.
            f1.patch(y1, (0.2, 0.2, 0.8, 0.8), 0.6);
            let (d0, d1) = (11.0 / 30.0, 19.0 / 30.0);
            f1.accent(y1, (d0, d0, d1, d1));
            f1.line(&[q(y1, d0, d1), q(y1, d1, d1), q(y1, d1, d0)], 0.5);
            for (u, v) in [(0.2, 0.5), (0.8, 0.5), (0.5, 0.2), (0.5, 0.8)] {
                let (x, yy) = q(y1, u, v);
                f1.dot((x, yy), 1.2, 1.0);
            }
            // Substrate with solder balls, socket with pins.
            let grid: Vec<(f32, f32)> = (0..5).flat_map(|i| (0..5).map(move |j| (100.0 + 8.0 * (i as f32 - j as f32), 20.0 + 4.0 * (i + j) as f32))).collect();
            f2.block(y2, (0.0, 0.0, 1.0, 1.0), 4.0, 1.0);
            for &(x, yy) in &grid {
                f2.dot((x, yy + y2), 1.6, 0.7);
            }
            f3.block(y3, (0.0, 0.0, 1.0, 1.0), 8.0, 1.0);
            for &(x, yy) in &grid {
                f3.line(&[(x, yy + y3), (x, yy + y3 + 6.0)], 0.7);
            }
        }
        Exploded::Memory => {
            // A module runs corner to corner, as wide as the CPU's diamond.
            let stick = (-0.5, 0.4, 1.5, 0.6);
            f3.guides(ys, &[(-0.5, 0.6), (1.5, 0.4)]);
            // Heat spreader with its groove.
            f0.block(y0, stick, 7.0, 1.0);
            f0.patch(y0, (-0.44, 0.46, 1.44, 0.54), 0.6);
            // DRAM chips.
            f1.patch(y1, stick, 0.35);
            for i in 0..8 {
                let u = -0.44 + 0.24 * i as f32;
                f1.accent(y1, (u, 0.43, u + 0.17, 0.57));
            }
            // PCB with its contacts and key notch.
            f2.block(y2, (-0.5, 0.38, 1.5, 0.62), 3.0, 1.0);
            for i in 0..40 {
                let u = -0.46 + 0.05 * i as f32;
                if (u - 0.4).abs() > 0.04 {
                    f2.line(&[q(y2, u, 0.57), q(y2, u, 0.62)], 0.7);
                }
            }
            // Slot with latches.
            f3.block(y3, (-0.5, 0.34, 1.5, 0.66), 9.0, 1.0);
            f3.patch(y3, (-0.46, 0.47, 1.46, 0.53), 0.6);
            f3.patch(y3, (-0.62, 0.4, -0.54, 0.6), 0.7);
            f3.patch(y3, (1.54, 0.4, 1.62, 0.6), 0.7);
        }
        Exploded::Disk => {
            let stick = (-0.5, 0.28, 1.5, 0.72);
            f3.guides(ys, &[(-0.5, 0.72), (1.5, 0.28)]);
            // Label.
            f0.block(y0, stick, 2.0, 1.0);
            f0.line(&[q(y0, -0.25, 0.4), q(y0, 0.6, 0.4)], 0.4);
            f0.line(&[q(y0, -0.25, 0.5), q(y0, 0.3, 0.5)], 0.4);
            f0.line(&[q(y0, -0.25, 0.6), q(y0, 0.1, 0.6)], 0.4);
            // NAND packages.
            f1.patch(y1, stick, 0.35);
            f1.accent(y1, (-0.1, 0.34, 0.45, 0.66));
            f1.accent(y1, (0.55, 0.34, 1.1, 0.66));
            // Board with controller, DRAM cache and the screw notch.
            f2.block(y2, stick, 3.0, 1.0);
            f2.patch_fill(y2, (-0.38, 0.36, -0.08, 0.64), 1.0, 0.12);
            f2.patch(y2, (0.02, 0.4, 0.2, 0.6), 0.6);
            for v in [0.36, 0.44, 0.56, 0.64] {
                f2.line(&[q(y2, -0.08, v), q(y2, 0.3, v)], 0.3);
            }
            f2.ring(y2, 1.5, 0.5, 0.07, 0.7);
            // M.2 socket, keyed, with the stick's outline where it plugs in.
            f3.patch(y3, (-0.3, 0.28, 1.5, 0.72), 0.25);
            f3.block(y3, (-0.6, 0.22, -0.3, 0.78), 9.0, 1.0);
            for k in 0..12 {
                let v = 0.27 + 0.042 * k as f32;
                if (v - 0.6).abs() > 0.02 {
                    f3.line(&[q(y3, -0.54, v), q(y3, -0.36, v)], 0.7);
                }
            }
        }
        Exploded::Gpu => {
            let card = (-0.1, 0.08, 1.1, 0.92);
            f3.guides(ys, &[(-0.1, 0.92), (1.1, 0.08)]);
            // Shroud with two fans.
            f0.block(y0, card, 7.0, 1.0);
            for cu in [0.24, 0.76] {
                f0.ring(y0, cu, 0.5, 0.26, 1.0);
                f0.ring(y0, cu, 0.5, 0.07, 0.7);
                for k in 0..6 {
                    let t = std::f32::consts::TAU * k as f32 / 6.0;
                    f0.line(&[q(y0, cu + 0.07 * t.cos(), 0.5 + 0.07 * t.sin()), q(y0, cu + 0.24 * (t + 0.5).cos(), 0.5 + 0.24 * (t + 0.5).sin())], 0.45);
                }
            }
            // Die on its package.
            f1.patch(y1, card, 0.35);
            f1.patch(y1, (0.28, 0.28, 0.72, 0.72), 0.6);
            f1.accent(y1, (0.38, 0.38, 0.62, 0.62));
            // VRAM around the die.
            f2.patch(y2, card, 0.35);
            for (cu, cv) in [(0.1, 0.3), (0.1, 0.7), (0.5, 0.17), (0.5, 0.83), (0.9, 0.3), (0.9, 0.7)] {
                f2.patch_fill(y2, (cu - 0.08, cv - 0.07, cu + 0.08, cv + 0.07), 1.0, 0.12);
            }
            // PCB with the PCIe fingers and the bracket.
            f3.block(y3, card, 3.0, 1.0);
            for i in 0..20 {
                let u = 0.1 + 0.03 * i as f32;
                f3.line(&[q(y3, u, 0.85), q(y3, u, 0.92)], 0.7);
            }
            f3.patch(y3, (-0.18, 0.02, -0.12, 0.98), 0.7);
        }
        Exploded::Network => {
            let board = (0.0, 0.05, 1.0, 0.95);
            f3.guides(ys, &[(0.0, 0.95), (1.0, 0.05)]);
            // Shield can with vents.
            f0.block(y0, (0.15, 0.15, 0.85, 0.85), 5.0, 1.0);
            for i in 0..4 {
                for j in 0..4 {
                    f0.dot(q(y0, 0.29 + 0.14 * i as f32, 0.29 + 0.14 * j as f32), 1.1, 0.5);
                }
            }
            // Controller.
            f1.patch(y1, board, 0.35);
            f1.accent(y1, (0.36, 0.36, 0.64, 0.64));
            for (a, b) in [((0.08, 0.5), (0.36, 0.5)), ((0.64, 0.5), (0.92, 0.5)), ((0.5, 0.12), (0.5, 0.36)), ((0.5, 0.64), (0.5, 0.88))] {
                f1.line(&[q(y1, a.0, a.1), q(y1, b.0, b.1)], 0.5);
            }
            // PHY and magnetics on the board.
            f2.block(y2, board, 3.0, 1.0);
            f2.patch_fill(y2, (0.12, 0.18, 0.38, 0.44), 1.0, 0.12);
            f2.patch(y2, (0.55, 0.6, 0.72, 0.82), 0.7);
            f2.patch(y2, (0.76, 0.6, 0.93, 0.82), 0.7);
            f2.line(&[q(y2, 0.38, 0.31), q(y2, 0.64, 0.31), q(y2, 0.64, 0.6)], 0.4);
            // RJ45 jack with its contacts.
            f3.block(y3, (0.22, 0.15, 0.78, 0.85), 12.0, 1.0);
            f3.patch(y3, (0.3, 0.26, 0.7, 0.74), 0.6);
            for k in 0..8 {
                let v = 0.32 + 0.05 * k as f32;
                f3.line(&[q(y3, 0.36, v), q(y3, 0.5, v)], 0.7);
            }
        }
        Exploded::Thermal => {
            f3.guides(ys, &[(0.0, 1.0), (1.0, 0.0)]);
            // Fins.
            for i in 0..8 {
                let u = 0.06 + 0.125 * i as f32;
                let (a, b) = (q(y0, u, 0.0), q(y0, u, 1.0));
                f0.closed(&[a, b, (b.0, b.1 + 9.0), (a.0, a.1 + 9.0)], if i == 7 { 1.0 } else { 0.55 });
            }
            // Heat pipes.
            for v in [0.3, 0.5, 0.7] {
                f1.line(&[q(y1, 0.0, v - 0.025), q(y1, 1.0, v - 0.025)], 1.0);
                f1.line(&[q(y1, 0.0, v + 0.025), q(y1, 1.0, v + 0.025)], 1.0);
                f1.ring(y1, 1.0, v, 0.025, 0.7);
            }
            // Cold plate with the sensor.
            f2.block(y2, (0.2, 0.2, 0.8, 0.8), 5.0, 1.0);
            f2.accent(y2, (0.38, 0.38, 0.62, 0.62));
            // Base with mounting holes.
            f3.block(y3, (0.0, 0.0, 1.0, 1.0), 3.0, 1.0);
            f3.patch(y3, (0.25, 0.25, 0.75, 0.75), 0.5);
            for (cu, cv) in [(0.1, 0.1), (0.9, 0.1), (0.1, 0.9), (0.9, 0.9)] {
                f3.ring(y3, cu, cv, 0.04, 0.8);
            }
        }
        Exploded::Docker => {
            f3.guides(ys, &[(0.0, 1.0), (1.0, 0.0)]);
            // Containers.
            for u in [0.0, 0.35, 0.7] {
                f0.block(y0, (u, 0.25, u + 0.3, 0.75), 9.0, 1.0);
                f0.line(&[q(y0, u + 0.05, 0.5), q(y0, u + 0.25, 0.5)], 0.4);
            }
            // Engine.
            f1.patch(y1, (0.05, 0.1, 0.95, 0.9), 0.35);
            f1.accent(y1, (0.34, 0.34, 0.66, 0.66));
            // Runtime.
            f2.block(y2, (0.05, 0.1, 0.95, 0.9), 3.0, 1.0);
            for v in [0.3, 0.5, 0.7] {
                f2.line(&[q(y2, 0.15, v), q(y2, 0.85, v)], 0.4);
            }
            // Host.
            f3.block(y3, (0.0, 0.0, 1.0, 1.0), 4.0, 1.0);
            for i in 0..5 {
                f3.dot(q(y3, 0.1 + 0.2 * i as f32, 0.5), 1.4, 0.7);
            }
        }
    }
}

/// The exploded `kind` in `rect` (aspect 5:6, e.g. 150 x 180) with its four layer labels to the
/// right, top to bottom, each a title and a mono subline clipped to `label_w`. `open`: 0 in one
/// piece, 1 taken apart; each label stays in its place and appears as its layer comes to it.
#[allow(clippy::too_many_arguments)]
pub fn exploded_view(p: &Painter, rect: Rect, kind: Exploded, color: Color32, accent: Color32, labels: &[(&str, &str); 4], label_w: f32, pal: &Palette, open: f32) {
    let (vw, vh) = Hardware::CpuExploded.view_box();
    let s = (rect.width() / vw).min(rect.height() / vh);
    let top_left = rect.center() - vec2(vw, vh) * s / 2.0;
    exploded(p, top_left, s, kind, color, accent, open);
    // Labels sit at the layers' centres: 36, 88, 140, 192 (view units).
    let x = rect.right() + 18.0;
    let [a, b, c] = gaps(open);
    for (((title, sub), ly), fade) in labels.iter().zip(LAYERS).zip([a, a, b, c]) {
        let y = top_left.y + (36.0 + ly) * s;
        let r = widgets::text_fit(p, pos2(x, y - 2.0), Align2::LEFT_BOTTOM, title, super::theme::semibold(12.0), with_alpha(pal.text, fade), label_w);
        widgets::text_fit(p, pos2(x, r.bottom() + 1.0), Align2::LEFT_TOP, sub, super::theme::mono(11.0), with_alpha(pal.text_faint, fade), label_w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme;
    use eframe::egui;

    /// Every drawing and the exploded CPU with its labels draw without trouble.
    #[test]
    fn every_drawing_draws() {
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        let kinds = [Hardware::Cpu, Hardware::Memory, Hardware::Disk, Hardware::Hdd, Hardware::Gpu, Hardware::Network, Hardware::Battery, Hardware::Npu, Hardware::Mainboard, Hardware::CpuExploded];
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    let p = ui.painter().clone();
                    for kind in kinds {
                        let (vw, vh) = kind.view_box();
                        let rect = Rect::from_min_size(pos2(40.0, 40.0), vec2(vw, vh));
                        draw(&p, rect, kind, theme::DARK.text_rail(), theme::DARK.text);
                    }
                    for frac in [0.0, 0.5, 1.0] {
                        battery(&p, Rect::from_min_size(pos2(40.0, 40.0), vec2(36.0, 36.0)), theme::DARK.text_rail(), theme::DARK.text, theme::DARK.ok, frac);
                    }
                    for kind in [Exploded::Cpu, Exploded::Memory, Exploded::Disk, Exploded::Gpu, Exploded::Network, Exploded::Thermal, Exploded::Docker] {
                        for open in [0.0, 0.5, 1.0] {
                            exploded_view(&p, Rect::from_min_size(pos2(40.0, 40.0), vec2(150.0, 180.0)), kind, theme::DARK.text, theme::DARK.accent, &[("a", "b"), ("c", "d"), ("e", "f"), ("g", "h")], 200.0, &theme::DARK, open);
                        }
                    }
                });
            }).drop_without_applying_deltas();
        }
    }

    /// The layers start as a tight stack, move apart without ever passing each other or leaving
    /// the view box, and end exactly where the still drawing has them.
    #[test]
    fn layers_open_from_a_stack() {
        assert_eq!(layers(1.0), LAYERS);
        assert_eq!(fades(1.0), [1.0; 4]);
        assert_eq!(fades(0.0), [1.0, 0.0, 0.0, 0.0], "only the top layer shows");
        let closed = layers(0.0);
        assert!(closed.windows(2).all(|w| (w[1] - w[0] - CLOSED_GAP).abs() < 1e-3), "{closed:?}");
        let mut before = closed;
        for i in 1..=50 {
            let now = layers(i as f32 / 50.0);
            assert!(now.windows(2).all(|w| w[1] - w[0] >= CLOSED_GAP - 1e-3), "{now:?}");
            assert!(now[0] <= before[0] + 1e-3 && now[3] >= before[3] - 1e-3, "the stack only grows: {before:?} {now:?}");
            assert!(now[0] >= -1e-3 && now[3] <= LAYERS[3] + 1e-3, "{now:?}");
            before = now;
        }
    }

    /// The iso transform: local (0, 0) lands at the origin, x moves right and down, y left and down.
    #[test]
    fn iso_axes() {
        let ctx = egui::Context::default();
        let p = Painter::new(ctx, egui::LayerId::background(), Rect::EVERYTHING);
        let g = Iso { p: &p, origin: pos2(72.0, 10.0), kx: 1.04, ky: 0.6, scale: 1.0, width: 1.2, color: Color32::WHITE };
        assert_eq!(g.pt(0.0, 0.0), pos2(72.0, 10.0));
        let (x, y) = (g.pt(10.0, 0.0), g.pt(0.0, 10.0));
        assert!(x.x > 72.0 && x.y > 10.0 && y.x < 72.0 && y.y > 10.0);
        assert!((x.x - 72.0 + (y.x - 72.0)).abs() < 1e-4, "x and y mirror each other");
    }
}
