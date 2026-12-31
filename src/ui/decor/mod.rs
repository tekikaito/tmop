//! The small drawings of the decorated themes (#460): a unicorn, a night sky, cherry blossom. They stand only in space a page
//! leaves free ([`Spot`]) and do not move. Every page gives [`draw`] the free rectangle; where a drawing would have to be shrunk
//! too much to fit into it, there is none.
//!
//! The drawings are outlines in the path notation of SVG (absolute `M`, `L`, `C`, `Z` only), put together to one [`Scene`] per
//! theme and spot on first use. One unit is one point at full size.
use super::cut_icons::{fill as fill_piece, outline, Piece, Pt};
use super::theme::{MetricColors, Palette};
use eframe::egui::{self, epaint::Mesh, pos2, vec2, Color32, Pos2, Rect, Shape, Stroke, Vec2};
use std::sync::LazyLock;

mod bold;
mod calm;
mod sweet;

/// Which drawings a theme has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decor {
    Unicorn,
    Night,
    Blossom,
    Dragon,
    Space,
    City,
    Mountains,
    Forest,
    Ocean,
}

/// A place a page leaves free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// Between the text and the button of the Summary's health card.
    Hero,
    /// Below that button, in the card's lower right corner.
    Corner,
    /// Below the Summary's last cards, as wide as the page.
    Strip,
    /// Below the device list of Performance.
    Side,
}

const DECORS: [Decor; 9] = [Decor::Unicorn, Decor::Night, Decor::Blossom, Decor::Dragon, Decor::Space, Decor::City, Decor::Mountains, Decor::Forest, Decor::Ocean];
const SPOTS: [Spot; 4] = [Spot::Hero, Spot::Corner, Spot::Strip, Spot::Side];

impl Decor {
    /// The theme's metric colours: like its other colours they apply with the drawings off too. A colour from the settings goes first.
    pub fn metric_colors(self, pal: &Palette, chosen: MetricColors) -> MetricColors {
        let [memory, disk, gpu, network] = match self {
            Decor::Unicorn => [0x8B62D9, 0x3C8FD0, 0xE0569B, 0xD98A2B],
            Decor::Night => [0xB79BFF, 0x7FC8FF, 0xFFC078, 0xFBEFFA],
            Decor::Blossom => [0xA06BB0, 0x5C93A8, 0xD9698C, 0xC58A3A],
            Decor::Dragon => [0xF2C14E, 0xC98BFF, 0x7FC4B8, 0xF3E9E2],
            Decor::Space => [0xFFB454, 0xB49BFF, 0xFF8A6B, 0xE8F0FF],
            Decor::City => [0xFF5FA8, 0x37E0E8, 0xA58BFF, 0xE9F6F7],
            Decor::Mountains => [0x6C78B8, 0x3E8E9E, 0xB0683F, 0x5E6B78],
            Decor::Forest => [0xF0B65A, 0x7FC6D9, 0xE88A5C, 0xEAF2E4],
            Decor::Ocean => [0x5470C6, 0x1E9AA8, 0xE0734F, 0xB5852B],
        };
        chosen.or(&[("cpu", pal.accent), ("memory", rgb(memory)), ("disk", rgb(disk)), ("gpu", rgb(gpu)), ("network", rgb(network))])
    }
}

fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// One outline: filled, or drawn as a line of this width.
#[derive(Clone)]
struct Part {
    points: Vec<Pt>,
    line: Option<f32>,
    color: Color32,
}

impl Part {
    fn faded(self, alpha: f32) -> Self {
        Self { color: self.color.gamma_multiply(alpha), ..self }
    }

    /// The middle of the part's outline, for one that takes the place of another; `i` is handed through.
    fn middle(&self, i: usize) -> (Pt, usize) {
        let n = self.points.len() as f32;
        let sum = self.points.iter().fold((0.0, 0.0), |a, q| (a.0 + q.0, a.1 + q.1));
        ((sum.0 / n, sum.1 / n), i)
    }
}

type Art = Vec<Part>;

// ------------------------------------------------------------------ outlines

/// The points of the path `d`; a curve becomes ten straight pieces.
fn points(d: &str) -> Vec<Pt> {
    let (mut out, mut command, mut args): (Vec<Pt>, &str, Vec<f32>) = (Vec::new(), "", Vec::new());
    for word in d.split_whitespace() {
        let Ok(v) = word.parse() else {
            command = word;
            continue;
        };
        args.push(v);
        match (command, args[..].as_ref()) {
            ("M" | "L", &[x, y]) => out.push((x, y)),
            ("C", &[bx, by, cx, cy, x, y]) => {
                let (ax, ay) = out[out.len() - 1];
                out.extend((1..=10).map(|i| {
                    let t = i as f32 / 10.0;
                    let u = 1.0 - t;
                    let at = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
                    (at(ax, bx, cx, x), at(ay, by, cy, y))
                }));
            }
            _ => continue,
        }
        args.clear();
    }
    out
}

/// A filled outline. The end that meets the start is left out, as are points on one spot.
fn filled(mut points: Vec<Pt>, hex: u32, alpha: f32) -> Part {
    let same = |a: Pt, b: Pt| (a.0 - b.0).abs() + (a.1 - b.1).abs() < 0.02;
    points.dedup_by(|a, b| same(*a, *b));
    while points.len() > 3 && same(points[0], points[points.len() - 1]) {
        points.pop();
    }
    Part { points, line: None, color: rgb(hex).gamma_multiply(alpha) }
}

fn fill(d: &str, hex: u32) -> Part {
    filled(points(d), hex, 1.0)
}

fn line(d: &str, hex: u32, width: f32) -> Part {
    Part { points: points(d), line: Some(width), color: rgb(hex) }
}

fn ellipse(x: f32, y: f32, rx: f32, ry: f32, hex: u32, alpha: f32) -> Part {
    let n = if rx > 12.0 { 48 } else { 20 };
    let points = (0..n).map(|i| (i as f32 / n as f32 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (x + rx * c, y + ry * s)).collect();
    filled(points, hex, alpha)
}

fn star(x: f32, y: f32, r: f32, waist: f32, hex: u32, alpha: f32) -> Part {
    let points = (0..8).map(|i| {
        let (s, c) = (i as f32 * 45.0 - 90.0).to_radians().sin_cos();
        let r = if i % 2 == 0 { r } else { r * waist };
        (x + r * c, y + r * s)
    });
    filled(points.collect(), hex, alpha)
}

/// `art` at `at`, `k` times as large; `mirror`: the other way round.
fn put(art: &[Part], at: Pt, k: f32, mirror: bool) -> Art {
    let sx = if mirror { -k } else { k };
    art.iter().map(|p| Part { points: p.points.iter().map(|q| (at.0 + q.0 * sx, at.1 + q.1 * k)).collect(), line: p.line.map(|w| w * k), color: p.color }).collect()
}

fn turn(art: &[Part], degrees: f32) -> Art {
    let (s, c) = degrees.to_radians().sin_cos();
    art.iter().map(|p| Part { points: p.points.iter().map(|q| (q.0 * c - q.1 * s, q.0 * s + q.1 * c)).collect(), ..p.clone() }).collect()
}

/// `n` stars spread over `w` x `h`, the same ones every time.
fn stars(n: u32, w: f32, h: f32, seed: u32) -> Art {
    let mut state = seed;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / (1u32 << 24) as f32
    };
    let one = |x: f32, y: f32, s: f32| if s > 0.72 { star(x, y, 3.0 + 4.0 * s, 0.3, 0xFFE9F8, 0.3 + 0.45 * s) } else { ellipse(x, y, 0.7 + s, 0.7 + s, 0xFFE9F8, 0.2 + 0.55 * s) };
    // Kept inside, tips included.
    (0..n).map(|_| (next(), next(), next())).map(|(x, y, s)| one(7.0 + x * (w - 14.0), 7.0 + y * (h - 14.0), s)).collect()
}

fn join(list: Vec<Art>) -> Art {
    list.concat()
}

/// What the ground of a scene looks like along its upper edge.
#[derive(Clone, Copy)]
enum Land {
    Hills,
    Peaks,
    Waves,
}

/// The ground of `decor` at `spot`: its shape, its height and its colours from the back to the front.
fn land(decor: Decor, spot: Spot) -> Option<(Land, f32, &'static [u32])> {
    let wide = spot == Spot::Strip;
    if !wide && spot != Spot::Side {
        return None;
    }
    Some(match decor {
        Decor::Night => (Land::Hills, 44.0, &[0x2D1649, 0x3D1B58]),
        Decor::Dragon => (Land::Peaks, 46.0, &[0x3A1815, 0x4F1F18]),
        Decor::Space => (Land::Hills, 30.0, &[0x24304C, 0x33415F]),
        Decor::Mountains => (Land::Peaks, if wide { 54.0 } else { 40.0 }, &[0xC3D0DE, 0xA3B6CA, 0x8099B2]),
        Decor::Forest => (Land::Hills, 26.0, &[0x1D3A2A, 0x265038]),
        Decor::Ocean => (Land::Waves, 26.0, &[0xA9DDE2, 0x7CC7D1, 0x4FAEBD]),
        Decor::Unicorn | Decor::Blossom | Decor::City => return None,
    })
}

/// Paints the ground along the lower edge of `r`. `island`: it runs out at both ends instead of being cut off.
fn ground(mesh: &mut Mesh, r: Rect, land: Land, colors: &[u32], island: bool, feather: f32) {
    for (layer, hex) in colors.iter().enumerate() {
        let (color, l) = (rgb(*hex), layer as f32);
        let high = 1.0 - l * 0.7 / colors.len() as f32;
        let n = (r.width() / 4.0).ceil().max(1.0) as u32;
        let base = mesh.vertices.len() as u32;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let x = t * r.width();
            let edge = match land {
                Land::Hills => 0.62 + 0.26 * (x / (150.0 - 40.0 * l) + 0.4 + 2.2 * l).sin() + 0.12 * (x / (64.0 - 17.0 * l) + 0.4 + 2.2 * l).sin(),
                Land::Waves => 0.82 + 0.13 * (x / (15.0 + 4.0 * l) + 1.7 * l).sin(),
                Land::Peaks => {
                    // Two saws of unlike length: no peak is like the next one.
                    let saw = |period: f32| ((x / period + 0.37 * (l + 1.0)).fract() * 2.0 - 1.0).abs();
                    0.25 + 0.5 * saw(118.0 - 22.0 * l) + 0.25 * saw(47.0 - 6.0 * l)
                }
            };
            let shore = if island { (t * std::f32::consts::PI).sin().max(0.0).powf(0.7) } else { 1.0 };
            let top = r.bottom() - r.height() * high * edge * shore;
            mesh.colored_vertex(pos2(r.left() + x, top - feather), Color32::TRANSPARENT);
            mesh.colored_vertex(pos2(r.left() + x, top), color);
            mesh.colored_vertex(pos2(r.left() + x, r.bottom()), color);
        }
        for a in (0..n).map(|i| base + 3 * i) {
            for [i, j, k] in [[0, 1, 3], [1, 4, 3], [1, 2, 4], [2, 5, 4]] {
                mesh.add_triangle(a + i, a + j, a + k);
            }
        }
    }
}

// ------------------------------------------------------------------ scenes

/// Where a scene stands in a rectangle that is larger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Middle,
    Right,
    /// Repeated from the left edge over the whole width.
    Tiled,
}

/// A finished drawing of `size`, standing on the lower edge of its place.
struct Scene {
    size: Vec2,
    side: Side,
    parts: Vec<Drawn>,
}

enum Drawn {
    Fill(Piece, Color32),
    Line(Vec<Pt>, f32, Color32),
}

fn scene(size: (f32, f32), side: Side, art: Art) -> Scene {
    let parts = art.into_iter().map(|p| match p.line {
        Some(w) => Drawn::Line(p.points, w, p.color),
        None => Drawn::Fill(outline(&p.points), p.color),
    });
    Scene { size: size.into(), side, parts: parts.collect() }
}

impl Scene {
    /// The scene with this much more room to its right.
    fn shifted(mut self, room: f32) -> Self {
        self.size.x += room;
        self
    }
}

/// The drawings of `decor` for `spot`; more than one stand side by side at different ends.
fn build(decor: Decor, spot: Spot) -> Vec<Scene> {
    match decor {
        Decor::Unicorn | Decor::Night | Decor::Blossom => sweet::scenes(decor, spot),
        Decor::Dragon | Decor::Space | Decor::City => bold::scenes(decor, spot),
        Decor::Mountains | Decor::Forest | Decor::Ocean => calm::scenes(decor, spot),
    }
}

static SCENES: LazyLock<Vec<(Decor, Spot, Vec<Scene>)>> = LazyLock::new(|| DECORS.into_iter().flat_map(|d| SPOTS.map(|s| (d, s, build(d, s)))).collect());

/// The smallest and the largest size a drawing is shown at.
const SCALE: (f32, f32) = (0.7, 1.15);

/// How large `size` is drawn in `free`; `None` where it does not fit.
fn scale(size: Vec2, free: Rect) -> Option<f32> {
    let k = (free.width() / size.x).min(free.height() / size.y).min(SCALE.1);
    (k >= SCALE.0).then_some(k)
}

/// Draws what `decor` has for `spot` into the free rectangle `free`, and nothing outside it.
pub(super) fn draw(p: &egui::Painter, decor: Decor, spot: Spot, free: Rect) {
    let Some((_, _, scenes)) = SCENES.iter().find(|(d, s, _)| (*d, *s) == (decor, spot)) else { return };
    // Every scene of the spot, or none: with their widths added up they do not meet.
    let wide = scenes.iter().filter(|s| s.side != Side::Tiled).map(|s| s.size.x).sum::<f32>().max(200.0);
    let high = scenes.iter().map(|s| s.size.y).fold(0.0, f32::max);
    if !p.is_visible() || !free.is_finite() {
        return;
    }
    let Some(k) = scale(vec2(wide, high), free) else { return };
    let feather = 1.0 / p.ctx().pixels_per_point();
    let p = p.with_clip_rect(p.clip_rect().intersect(free));
    let mut mesh = Mesh::default();
    if let Some((shape, height, colors)) = land(decor, spot) {
        ground(&mut mesh, free.with_min_y(free.bottom() - height * k), shape, colors, spot == Spot::Side, feather);
    }
    for s in scenes {
        let size = s.size * k;
        let (x, times) = match s.side {
            Side::Left => (free.left(), 1),
            Side::Middle => (free.center().x - size.x / 2.0, 1),
            Side::Right => (free.right() - size.x, 1),
            Side::Tiled => (free.left(), (free.width() / size.x).ceil() as usize),
        };
        for origin in (0..times).map(|i| pos2(x + i as f32 * size.x, free.bottom() - size.y)) {
            for part in &s.parts {
                match part {
                    Drawn::Fill(piece, color) => fill_piece(&mut mesh, piece, origin, k, *color, feather),
                    Drawn::Line(points, width, color) => {
                        // Lines keep their place in the order.
                        p.add(std::mem::take(&mut mesh));
                        let points: Vec<Pos2> = points.iter().map(|q| origin + Vec2::from(*q) * k).collect();
                        for end in [points[0], points[points.len() - 1]] {
                            p.circle_filled(end, width * k / 2.0, *color);
                        }
                        p.add(Shape::line(points, Stroke::new(width * k, *color)));
                    }
                }
            }
        }
    }
    p.add(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Rect = Rect { min: pos2(40.0, 30.0), max: pos2(1240.0, 260.0) };

    fn drawn(decor: Decor, spot: Spot, free: Rect) -> Vec<egui::epaint::ClippedShape> {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 860.0))), ..Default::default() }, |ui| draw(ui.painter(), decor, spot, free));
        out.textures_delta.clear();
        out.shapes
    }

    /// Every theme with drawings has its own, and something for every place.
    #[test]
    fn every_theme_draws_in_every_place() {
        let themes = crate::palette::built_in();
        for decor in DECORS {
            assert_eq!(themes.iter().filter(|p| p.palette.decor == Some(decor)).count(), 1, "{decor:?}");
            for spot in SPOTS {
                assert!(!build(decor, spot).is_empty(), "{decor:?} {spot:?}");
                assert!(!drawn(decor, spot, ROOM).is_empty(), "{decor:?} {spot:?}");
            }
        }
    }

    /// Drawings stay in the free rectangle, and keep away where they would have to be too small.
    #[test]
    fn drawings_stay_in_their_place_or_away() {
        for (decor, spot) in DECORS.into_iter().flat_map(|d| SPOTS.map(|s| (d, s))) {
            for (w, h) in [(1200.0, 230.0), (300.0, 120.0), (240.0, 60.0), (160.0, 180.0), (90.0, 90.0), (1200.0, 20.0), (30.0, 230.0), (0.0, 0.0), (-50.0, -8.0)] {
                let free = Rect::from_min_size(ROOM.min, vec2(w, h));
                let shapes = drawn(decor, spot, free);
                assert!(shapes.iter().all(|s| free.contains_rect(s.clip_rect)), "{decor:?} {spot:?} {free:?}");
                if w.min(h) < 40.0 {
                    assert!(shapes.is_empty(), "{decor:?} {spot:?} {free:?}");
                }
            }
        }
    }

    /// A colour from the settings goes before the theme's.
    #[test]
    fn chosen_metric_colors_win() {
        for theme in crate::palette::built_in() {
            let Some(decor) = theme.palette.decor else { continue };
            let chosen = MetricColors::default().or(&[("gpu", rgb(0x123456))]);
            let both = decor.metric_colors(&theme.palette, chosen);
            assert_eq!(both.get("gpu"), rgb(0x123456), "{}", theme.id);
            assert_eq!(both.get("cpu"), theme.palette.accent, "{}", theme.id);
        }
    }
}
