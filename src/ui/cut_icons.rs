//! The icons of the sidebar, the buttons and the window buttons (#411): solid blocks with slanted cuts, like the T of the
//! program icon. Every icon of the sidebar has one lit part, a main part and, in most, a dimmed part; so do most of the
//! small ones, except the marks of a state (a warning), which are one colour. The machine's parts keep their thin drawings
//! ([`super::hardware`]). The T itself is here too, as the mark next
//! to the program's name.
//!
//! The grid is 22 units, one unit per pixel at the sidebar's size, with a margin of about one unit. Cuts run along `x + y = const`.
use super::hardware::{self, Hardware};
use super::widgets::Icon;
use eframe::egui::{self, epaint::Mesh, Color32, Pos2, Vec2};
use std::sync::LazyLock;

const GRID: f32 = 22.0;
/// How much of the icon's colour a dimmed part keeps.
const DIM: f32 = 0.5;

pub(super) type Pt = (f32, f32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Main,
    Dim,
    Lit,
}
use Tone::{Dim, Lit, Main};

/// One filled shape: its outline, an optional hole, and the triangles that fill it (indices into the points of both).
pub(super) struct Piece {
    tone: Tone,
    contours: Vec<Vec<Pt>>,
    triangles: Vec<[usize; 3]>,
}

fn cross(a: Pt, b: Pt, c: Pt) -> f32 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

/// Twice the signed area: positive for a clockwise outline on the screen (y down).
fn area(q: &[Pt]) -> f32 {
    (0..q.len()).map(|i| (q[i], q[(i + 1) % q.len()])).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum()
}

/// Triangles that fill the outline `pts` (ear clipping). egui itself fills only convex outlines cleanly.
fn triangulate(pts: &[Pt]) -> Vec<[usize; 3]> {
    triangulate_ring(pts, (0..pts.len()).collect())
}

/// Triangles that fill the outline that goes through the points `ring` of `pts`; a point may come twice (see [`holed`]).
fn triangulate_ring(pts: &[Pt], mut ring: Vec<usize>) -> Vec<[usize; 3]> {
    let mut out = Vec::new();
    while ring.len() > 3 {
        let len = ring.len();
        // The roundest ear first: a sliver could turn inside out when the edges are softened (see `softening`).
        let roundness = |i: usize| {
            let [a, b, c] = [(i + len - 1) % len, i, (i + 1) % len].map(|k| pts[ring[k]]);
            // A point on an edge is in the way too, whatever rounding makes of it.
            let out = |a: Pt, b: Pt, p: Pt| cross(a, b, p) < -1e-4;
            let free = ring.iter().map(|&k| pts[k]).all(|p| p == a || p == b || p == c || out(a, b, p) || out(b, c, p) || out(c, a, p));
            let longest = [(a, b), (b, c), (c, a)].map(|(p, q)| (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).into_iter().fold(0.0, f32::max);
            (free && cross(a, b, c) > 1e-4).then(|| cross(a, b, c) / longest)
        };
        let ear = (0..len).filter_map(|i| Some((i, roundness(i)?))).max_by(|a, b| a.1.total_cmp(&b.1)).map(|e| e.0);
        // Only points on one line are left when there is no ear: nothing to fill.
        let i = ear.unwrap_or(0);
        if ear.is_some() {
            out.push([ring[(i + len - 1) % len], ring[i], ring[(i + 1) % len]]);
        }
        ring.remove(i);
    }
    out.push([ring[0], ring[1], ring[2]]);
    out
}

fn poly(tone: Tone, q: &[Pt]) -> Piece {
    let mut q = q.to_vec();
    if area(&q) < 0.0 {
        q.reverse();
    }
    let triangles = triangulate(&q);
    Piece { tone, contours: vec![q], triangles }
}

/// A filled shape of one colour, for drawings that bring their own ([`super::decor`]).
pub(super) fn outline(q: &[Pt]) -> Piece {
    poly(Main, q)
}

/// A shape with a hole. Both outlines are clockwise with the same number of points, and point `i` of one faces point `i` of the other.
fn frame(tone: Tone, outer: Vec<Pt>, mut hole: Vec<Pt>) -> Piece {
    let n = outer.len();
    assert_eq!(n, hole.len());
    hole.reverse();
    let inner = |i: usize| 2 * n - 1 - i;
    let triangles = (0..n).map(|i| (i, (i + 1) % n)).flat_map(|(i, j)| [[i, j, inner(j)], [i, inner(j), inner(i)]]).collect();
    Piece { tone, contours: vec![outer, hole], triangles }
}

/// A shape with any holes in it, all outlines clockwise. For the triangles each hole is joined to the outline where the two are
/// nearest, by a way there and back.
fn holed(tone: Tone, outer: Vec<Pt>, holes: Vec<Vec<Pt>>) -> Piece {
    let mut pts = outer.clone();
    let mut ring: Vec<usize> = (0..outer.len()).collect();
    let mut contours = vec![outer];
    for mut hole in holes {
        hole.reverse();
        let (base, n) = (pts.len(), hole.len());
        pts.extend(&hole);
        let far = |a: Pt, b: Pt| (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2);
        let pairs = (0..ring.len()).flat_map(|i| (0..n).map(move |j| (i, j)));
        let (i, j) = pairs.min_by(|a, b| far(pts[ring[a.0]], hole[a.1]).total_cmp(&far(pts[ring[b.0]], hole[b.1]))).expect("both have points");
        let back = ring[i];
        ring.splice(i + 1..i + 1, (0..=n).map(|k| base + (j + k) % n).chain([back]));
        contours.push(hole);
    }
    Piece { tone, triangles: triangulate_ring(&pts, ring), contours }
}

/// The part of the outline `q` on one side of the line `x + y = at`: towards the top left (`before`) or the bottom right.
fn cut(q: &[Pt], at: f32, before: bool) -> Vec<Pt> {
    let side = |p: Pt| if before { p.0 + p.1 - at } else { at - p.0 - p.1 };
    let mut out = Vec::new();
    for (i, &a) in q.iter().enumerate() {
        let b = q[(i + 1) % q.len()];
        let (u, v) = (side(a), side(b));
        if u <= 0.0 {
            out.push(a);
        }
        if u * v < 0.0 {
            let t = u / (u - v);
            out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
    }
    out
}

/// The point with `x + y = s` and `x - y = d`: slanted bars are straight lines in these.
fn slant(s: f32, d: f32) -> Pt {
    ((s + d) / 2.0, (s - d) / 2.0)
}

fn square(x: f32, y: f32, w: f32, h: f32) -> Vec<Pt> {
    vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
}

fn rect(tone: Tone, x: f32, y: f32, w: f32, h: f32) -> Piece {
    poly(tone, &square(x, y, w, h))
}

/// The point at angle `a` (degrees, clockwise from the right) on a circle.
fn on_circle(cx: f32, cy: f32, r: f32, a: f32) -> Pt {
    let (s, c) = a.to_radians().sin_cos();
    (cx + r * c, cy + r * s)
}

fn circle(cx: f32, cy: f32, r: f32) -> Vec<Pt> {
    (0..36).map(|i| on_circle(cx, cy, r, i as f32 * 10.0)).collect()
}

/// A band `w` wide along the circle of radius `r`, from `a` to `b` degrees.
fn band(tone: Tone, (cx, cy): Pt, r: f32, w: f32, a: f32, b: f32) -> Piece {
    let steps = ((b - a) / 8.0).ceil() as usize;
    let at = |r: f32, i: usize| on_circle(cx, cy, r, a + (b - a) * i as f32 / steps as f32);
    let q = (0..=steps).map(|i| at(r + w / 2.0, i)).chain((0..=steps).rev().map(|i| at(r - w / 2.0, i))).collect();
    // A strip of quads: outer point `i` lies across from inner point `inner(i)`.
    let inner = |i: usize| 2 * steps + 1 - i;
    let triangles = (0..steps).flat_map(|i| [[i, i + 1, inner(i + 1)], [i, inner(i + 1), inner(i)]]).collect();
    Piece { tone, contours: vec![q], triangles }
}

/// The gear's outline: eight teeth of four points each, as radius and angle.
fn gear_points() -> impl Iterator<Item = Pt> {
    const TOOTH: [Pt; 4] = [(7.6, -14.0), (10.3, -9.0), (10.3, 9.0), (7.6, 14.0)];
    (0..8).flat_map(|i| TOOTH.map(|(r, a)| (r, a + 45.0 * i as f32)))
}

fn gear() -> Vec<Pt> {
    gear_points().map(|(r, a)| on_circle(11.0, 11.0, r, a)).collect()
}

/// The hole in the gear, with one point across from every point of the outline.
fn gear_hole() -> Vec<Pt> {
    gear_points().map(|(_, a)| on_circle(11.0, 11.0, 4.2, a)).collect()
}

/// A crescent: a circle less a circle to its upper right, its two tips cut off where they get too thin to draw.
fn crescent() -> Vec<Pt> {
    let ((cx, cy, r), (dx, dy, s)) = ((10.5, 11.5, 9.0), (14.5, 7.5, 7.0));
    let part = |x: f32, y: f32, r: f32, keep: &dyn Fn(Pt) -> bool| (0..45).map(|i| on_circle(x, y, r, i as f32 * 8.0 - 45.0)).filter(|&p| keep(p)).collect::<Vec<Pt>>();
    let away = |p: Pt, x: f32, y: f32| (p.0 - x).hypot(p.1 - y);
    const TIP: f32 = 1.8;
    let mut q = part(cx, cy, r, &|p| away(p, dx, dy) > s + TIP);
    let inner = part(dx, dy, s, &|p| away(p, cx, cy) < r - TIP);
    q.extend(inner.into_iter().rev());
    q
}

/// A chevron that points down.
fn chevron() -> [Vec<Pt>; 2] {
    let arm = |q: [Pt; 4]| q.map(|(s, d)| slant(s, d)).map(|(x, y)| (x, y + 0.75)).to_vec();
    [arm([(9.0, -5.0), (9.0, 0.0), (27.0, 0.0), (27.0, -5.0)]), arm([(22.0, 2.0), (22.0, 13.0), (27.0, 13.0), (27.0, 2.0)])]
}

/// Two arrows along the diagonal, the lit one at the top right: apart, or `inward` towards each other.
fn arrows(inward: bool) -> Vec<Piece> {
    let arrow = [(13.5, 9.5), (22.0, 18.0), (30.5, 9.5), (24.2, 9.5), (24.2, 2.0), (19.8, 2.0), (19.8, 9.5)].map(|(s, d): Pt| slant(s, if inward { (20.6 - d).min(17.2) } else { d }));
    vec![poly(Lit, &arrow), poly(Main, &arrow.map(|(x, y)| (GRID - x, GRID - y)))]
}

/// The bar and the dot of an exclamation mark, cut out of a warning.
fn exclamation(y: f32, h: f32) -> Vec<Vec<Pt>> {
    vec![square(9.5, y, 3.0, h), square(9.5, y + h + 1.6, 3.0, 2.8)]
}

/// The drawing of an icon on a button, a window button or a mark, or `None` for one that has none in this set.
fn control(icon: Icon) -> Option<Vec<Piece>> {
    Some(match icon {
        Icon::Close => vec![
            poly(Main, &[(2.0, 5.0), (5.0, 2.0), (20.0, 17.0), (17.0, 20.0)]),
            poly(Lit, &[(12.0, 7.0), (17.0, 2.0), (20.0, 5.0), (15.0, 10.0)]),
            poly(Main, &[(7.0, 12.0), (10.0, 15.0), (5.0, 20.0), (2.0, 17.0)]),
        ],
        Icon::Minimize => vec![rect(Main, 2.0, 9.2, 18.0, 3.6)],
        Icon::Maximize => vec![
            poly(Lit, &[(2.0, 2.0), (9.5, 2.0), (6.3, 5.2), (5.2, 5.2), (5.2, 6.3), (2.0, 9.5)]),
            poly(Main, &[(11.5, 2.0), (20.0, 2.0), (20.0, 20.0), (2.0, 20.0), (2.0, 11.5), (5.2, 8.3), (5.2, 16.8), (16.8, 16.8), (16.8, 5.2), (8.3, 5.2)]),
        ],
        // A front square and the edge of one behind it.
        Icon::Restore => vec![
            poly(Lit, &[(8.0, 2.0), (20.0, 2.0), (20.0, 14.0), (17.0, 17.0), (17.0, 5.0), (5.0, 5.0)]),
            frame(Main, square(2.0, 7.0, 13.0, 13.0), square(5.0, 10.0, 7.0, 7.0)),
        ],
        Icon::Refresh => vec![band(Main, (11.0, 11.5), 7.3, 3.2, -5.0, 272.0), poly(Lit, &[(11.6, 0.6), (18.2, 5.4), (11.6, 10.2)])],
        Icon::PutBack => vec![band(Main, (11.0, 11.5), 7.3, 3.2, -92.0, 185.0), poly(Lit, &[(10.4, 10.2), (3.8, 5.4), (10.4, 0.6)])],
        Icon::Play => vec![poly(Lit, &[(4.0, 2.0), (9.12, 4.88), (4.0, 10.0)]), poly(Main, &[(10.4, 5.6), (20.0, 11.0), (4.0, 20.0), (4.0, 12.0)])],
        Icon::Stop => vec![poly(Lit, &[(3.0, 3.0), (11.0, 3.0), (3.0, 11.0)]), poly(Main, &[(13.0, 3.0), (19.0, 3.0), (19.0, 19.0), (3.0, 19.0), (3.0, 13.0)])],
        Icon::Pause => vec![
            poly(Lit, &[(4.0, 3.0), (9.0, 3.0), (9.0, 6.0), (4.0, 11.0)]),
            poly(Main, &[(9.0, 8.0), (9.0, 19.0), (4.0, 19.0), (4.0, 13.0)]),
            rect(Main, 13.0, 3.0, 5.0, 16.0),
        ],
        Icon::Folder => vec![poly(Lit, &[(2.0, 3.0), (8.5, 3.0), (10.5, 5.2), (20.0, 5.2), (20.0, 7.8), (2.0, 7.8)]), rect(Main, 2.0, 9.6, 18.0, 9.4)],
        Icon::Search => vec![
            frame(Main, circle(9.3, 9.3, 7.8), circle(9.3, 9.3, 4.7)),
            poly(Lit, &[slant(31.5, -2.4), slant(31.5, 2.4), slant(40.0, 2.4), slant(40.0, -2.4)]),
        ],
        Icon::Pin => vec![
            poly(Lit, &[(6.0, 1.5), (16.0, 1.5), (14.5, 4.2), (14.5, 8.6), (7.5, 8.6), (7.5, 4.2)]),
            poly(Main, &[(7.5, 10.2), (14.5, 10.2), (18.5, 14.6), (3.5, 14.6)]),
            rect(Main, 9.8, 16.2, 2.4, 5.0),
        ],
        Icon::Compact => arrows(true),
        Icon::Expand => arrows(false),
        Icon::Moon => vec![poly(Lit, &cut(&crescent(), 21.0, true)), poly(Main, &cut(&crescent(), 23.0, false))],
        Icon::Sun => {
            let ray = |i: u8| {
                let (s, c) = (f32::from(i) * 45.0_f32).to_radians().sin_cos();
                let at = |r: f32, w: f32| (11.0 + c * r - s * w, 11.0 + s * r + c * w);
                poly(if i % 2 == 0 { Main } else { Dim }, &[at(6.3, -1.3), at(9.8, -1.3), at(9.8, 1.3), at(6.3, 1.3)])
            };
            [poly(Lit, &circle(11.0, 11.0, 4.2))].into_iter().chain((0..8).map(ray)).collect()
        }
        Icon::Dots => [(1.5, Lit), (8.8, Main), (16.1, Main)].map(|(x, tone)| rect(tone, x, 8.8, 4.4, 4.4)).into(),
        Icon::Copy => vec![poly(Lit, &[(2.0, 2.0), (14.0, 2.0), (14.0, 6.0), (6.0, 6.0), (6.0, 14.0), (2.0, 14.0)]), rect(Main, 8.0, 8.0, 12.0, 12.0)],
        Icon::Check => vec![
            poly(Lit, &[slant(13.0, -11.0), slant(13.0, -6.0), slant(27.5, -6.0), slant(27.5, -11.0)]),
            poly(Main, &[slant(22.5, -4.0), slant(22.5, 15.0), slant(27.5, 15.0), slant(27.5, -4.0)]),
        ],
        Icon::Warning | Icon::Alert => vec![holed(Main, vec![(11.0, 1.5), (21.5, 20.5), (0.5, 20.5)], exclamation(7.8, 6.0))],
        // A stop sign.
        Icon::Octagon => {
            let (a, b, c, d) = (1.8, 7.3, 14.7, 20.2);
            vec![holed(Main, vec![(b, a), (c, a), (d, b), (d, c), (c, d), (b, d), (a, c), (a, b)], exclamation(5.0, 7.0))]
        }
        Icon::Shield => {
            let q = [(11.0, 1.2), (20.0, 4.6), (20.0, 11.5), (11.0, 21.0), (2.0, 11.5), (2.0, 4.6)];
            vec![poly(Lit, &cut(&q, 20.0, true)), poly(Main, &cut(&q, 22.0, false))]
        }
        Icon::Chevron | Icon::ChevronDown | Icon::ChevronUp | Icon::ChevronRight => {
            let turn = |(x, y): Pt| match icon {
                Icon::ChevronUp => (x, GRID - y),
                Icon::ChevronRight => (y, x),
                _ => (x, y),
            };
            let [lit, main] = chevron().map(|q| q.into_iter().map(turn).collect::<Vec<Pt>>());
            vec![poly(Lit, &lit), poly(Main, &main)]
        }
        // A heartbeat.
        Icon::Pulse => {
            let up = [(1.0, 9.9), (6.0, 9.9), (8.4, 2.5), (10.8, 2.5), (13.5, 13.6), (14.8, 9.9), (21.0, 9.9)];
            let down = [(21.0, 12.3), (16.6, 12.3), (14.6, 19.5), (12.2, 19.5), (9.5, 8.3), (8.0, 12.3), (1.0, 12.3)];
            let q = [up, down].concat();
            vec![poly(Lit, &cut(&q, 20.8, true)), poly(Main, &cut(&q, 22.6, false))]
        }
        _ => return None,
    })
}

/// The icons of [`control`].
const CONTROLS: [Icon; 28] = [
    Icon::Close,
    Icon::Minimize,
    Icon::Maximize,
    Icon::Restore,
    Icon::Refresh,
    Icon::PutBack,
    Icon::Play,
    Icon::Stop,
    Icon::Pause,
    Icon::Folder,
    Icon::Search,
    Icon::Pin,
    Icon::Compact,
    Icon::Expand,
    Icon::Moon,
    Icon::Sun,
    Icon::Dots,
    Icon::Copy,
    Icon::Check,
    Icon::Warning,
    Icon::Alert,
    Icon::Octagon,
    Icon::Shield,
    Icon::Chevron,
    Icon::ChevronDown,
    Icon::ChevronUp,
    Icon::ChevronRight,
    Icon::Pulse,
];

/// The drawing of a sidebar icon, or `None` for an icon the sidebar does not show.
fn art(icon: Icon) -> Option<Vec<Piece>> {
    let lamp = |tone, y| frame(tone, square(1.0, y, 20.0, 8.0), square(3.5, y + 2.5, 3.0, 3.0));
    Some(match icon {
        Icon::Home => vec![
            poly(Lit, &[(11.0, 1.5), (13.46, 3.59), (1.0, 16.05), (1.0, 10.0)]),
            poly(Main, &[(14.49, 4.46), (21.0, 10.0), (21.0, 20.0), (14.2, 20.0), (14.2, 13.5), (9.2, 13.5), (9.2, 20.0), (1.0, 20.0), (1.0, 17.95)]),
        ],
        Icon::Chart => vec![
            poly(Dim, &[(1.0, 16.0), (6.0, 11.0), (6.0, 20.0), (1.0, 20.0)]),
            poly(Main, &[(8.5, 11.5), (13.5, 6.5), (13.5, 20.0), (8.5, 20.0)]),
            poly(Lit, &[(16.0, 7.0), (21.0, 2.0), (21.0, 6.5), (16.0, 11.5)]),
            poly(Main, &[(16.0, 14.0), (21.0, 9.0), (21.0, 20.0), (16.0, 20.0)]),
        ],
        Icon::List => [(2.0, Lit, Main, 21.0), (9.0, Main, Dim, 18.0), (16.0, Main, Dim, 21.0)]
            .into_iter()
            .flat_map(|(y, mark, bar, end)| [rect(mark, 1.0, y, 4.0, 4.0), poly(bar, &[(7.0, y), (end, y), (end - 4.0, y + 4.0), (7.0, y + 4.0)])])
            .collect(),
        Icon::Container => vec![
            // Stacked containers.
            poly(Lit, &[(7.5, 1.5), (17.5, 1.5), (17.5, 7.0), (4.5, 7.0), (4.5, 4.5)]),
            poly(Main, &[(1.0, 8.5), (13.5, 8.5), (8.0, 14.0), (1.0, 14.0)]),
            poly(Dim, &[(15.4, 8.5), (21.0, 8.5), (21.0, 14.0), (9.9, 14.0)]),
            poly(Dim, &[(1.0, 15.5), (10.5, 15.5), (5.0, 21.0), (1.0, 21.0)]),
            poly(Main, &[(12.4, 15.5), (21.0, 15.5), (21.0, 21.0), (6.9, 21.0)]),
        ],
        Icon::Info => vec![
            poly(Lit, &[(1.0, 2.0), (8.05, 2.0), (1.0, 9.05)]),
            poly(Main, &[(9.95, 2.0), (21.0, 2.0), (21.0, 15.0), (1.0, 15.0), (1.0, 10.95)]),
            rect(Dim, 6.0, 17.0, 10.0, 3.0),
        ],
        Icon::History => vec![
            band(Main, (11.0, 11.0), 8.3, 3.0, -108.0, 165.0),
            poly(Lit, &[(1.0, 1.5), (9.0, 1.5), (1.0, 9.5)]),
            poly(Main, &[(9.6, 6.0), (12.4, 6.0), (12.4, 10.4), (15.8, 13.8), (13.8, 15.8), (9.6, 11.6)]),
        ],
        Icon::Power => vec![band(Main, (11.0, 12.0), 7.6, 3.0, -45.0, 225.0), poly(Lit, &[(9.4, 4.0), (12.6, 0.8), (12.6, 9.4), (9.4, 12.6)])],
        Icon::User => vec![
            poly(Lit, &circle(11.0, 6.0, 4.8)),
            poly(Main, &[(6.0, 12.5), (12.55, 12.5), (4.05, 21.0), (1.5, 21.0), (1.5, 17.0)]),
            poly(Dim, &[(14.45, 12.5), (16.0, 12.5), (20.5, 17.0), (20.5, 21.0), (5.95, 21.0)]),
        ],
        Icon::Wrench => vec![lamp(Main, 2.0), rect(Lit, 3.5, 4.5, 3.0, 3.0), lamp(Dim, 12.0)],
        Icon::Bolt => vec![
            poly(Lit, &[(14.2, 0.6), (11.8, 9.6), (9.9, 11.5), (2.8, 11.5)]),
            poly(Main, &[(7.8, 21.4), (10.2, 12.4), (12.1, 10.5), (19.2, 10.5)]),
        ],
        Icon::Record => vec![
            band(Main, (11.0, 11.0), 8.4, 3.2, -37.0, 127.0),
            band(Dim, (11.0, 11.0), 8.4, 3.2, 143.0, 307.0),
            poly(Lit, &circle(11.0, 11.0, 4.0)),
        ],
        Icon::Globe => vec![
            poly(Lit, &[(1.0, 6.5), (6.5, 1.0), (6.5, 4.5), (20.0, 4.5), (16.0, 8.5), (6.5, 8.5), (6.5, 12.0)]),
            poly(Main, &[(21.0, 15.5), (15.5, 21.0), (15.5, 17.5), (2.0, 17.5), (6.0, 13.5), (15.5, 13.5), (15.5, 10.0)]),
        ],
        Icon::Apps => vec![
            poly(Lit, &[(6.0, 1.0), (10.0, 1.0), (10.0, 10.0), (1.0, 10.0), (1.0, 6.0)]),
            rect(Main, 12.0, 1.0, 9.0, 9.0),
            rect(Main, 1.0, 12.0, 9.0, 9.0),
            poly(Dim, &[(12.0, 12.0), (21.0, 12.0), (21.0, 16.0), (16.0, 21.0), (12.0, 21.0)]),
        ],
        Icon::Driver => {
            let mut v: Vec<Piece> = [6.3, 13.3].into_iter().flat_map(|a| [1.0, 18.0].map(|b| (a, b))).flat_map(|(a, b)| [rect(Dim, a, b, 2.4, 3.0), rect(Dim, b, a, 3.0, 2.4)]).collect();
            v.push(frame(Main, square(4.5, 4.5, 13.0, 13.0), square(8.0, 8.0, 6.0, 6.0)));
            v.push(poly(Lit, &[(11.0, 8.0), (14.0, 8.0), (14.0, 14.0), (8.0, 14.0), (8.0, 11.0)]));
            v
        }
        Icon::Disk => vec![
            poly(Dim, &[(5.0, 2.0), (17.0, 2.0), (20.6, 11.0), (1.4, 11.0)]),
            frame(Main, square(1.0, 13.0, 20.0, 7.0), square(3.5, 15.0, 3.0, 3.0)),
            rect(Lit, 3.5, 15.0, 3.0, 3.0),
        ],
        Icon::Gauge => vec![
            band(Main, (11.0, 12.5), 8.5, 3.0, 150.0, 308.0),
            band(Dim, (11.0, 12.5), 8.5, 3.0, 332.0, 390.0),
            poly(Lit, &[(18.7, 4.8), (13.4, 14.6), (11.0, 15.6), (8.9, 13.5), (9.9, 11.1)]),
        ],
        Icon::Gear => vec![frame(Main, gear(), gear_hole()), poly(Lit, &circle(11.0, 11.0, 2.4))],
        Icon::Popout => vec![rect(Main, 1.0, 2.0, 20.0, 5.0), rect(Dim, 1.0, 9.0, 8.0, 11.0), rect(Lit, 11.0, 11.0, 10.0, 9.0)],
        _ => return None,
    })
}

/// The icons the sidebar shows.
const ICONS: [Icon; 18] = [
    Icon::Home,
    Icon::Chart,
    Icon::List,
    Icon::Container,
    Icon::Info,
    Icon::History,
    Icon::Power,
    Icon::User,
    Icon::Wrench,
    Icon::Bolt,
    Icon::Record,
    Icon::Globe,
    Icon::Apps,
    Icon::Driver,
    Icon::Disk,
    Icon::Gauge,
    Icon::Gear,
    Icon::Popout,
];

/// Every drawing, built once.
static ART: LazyLock<Vec<(Icon, Vec<Piece>)>> = LazyLock::new(|| ICONS.into_iter().chain(CONTROLS).filter_map(|i| Some((i, art(i).or_else(|| control(i))?))).collect());

/// For every point of a closed outline the way it moves outwards when both its edges move out by one.
fn softening(c: &[Pt]) -> Vec<Vec2> {
    let n = c.len();
    let normal = |a: Pt, b: Pt| Vec2::new(b.1 - a.1, a.0 - b.0).normalized();
    (0..n)
        .map(|i| {
            let (n1, n2) = (normal(c[(i + n - 1) % n], c[i]), normal(c[i], c[(i + 1) % n]));
            (n1 + n2) / (1.0 + n1.dot(n2)).max(0.3)
        })
        .collect()
}

/// Fills `piece` with `color`, with edges softened over one physical pixel (`feather` points).
pub(super) fn fill(mesh: &mut Mesh, piece: &Piece, origin: Pos2, k: f32, color: Color32, feather: f32) {
    let base = mesh.vertices.len() as u32;
    // Per point two vertices: the inner one in the full colour, the outer one transparent.
    for c in &piece.contours {
        for (&q, out) in c.iter().zip(softening(c)) {
            let (at, out) = (origin + Vec2::from(q) * k, out * (feather / 2.0));
            mesh.colored_vertex(at - out, color);
            mesh.colored_vertex(at + out, Color32::TRANSPARENT);
        }
    }
    for t in &piece.triangles {
        let [a, b, c] = t.map(|i| base + 2 * i as u32);
        mesh.add_triangle(a, b, c);
    }
    let mut start = base;
    for c in &piece.contours {
        let n = c.len() as u32;
        for i in 0..n {
            let (a, b) = (start + 2 * i, start + 2 * ((i + 1) % n));
            mesh.add_triangle(a, a + 1, b);
            mesh.add_triangle(b, a + 1, b + 1);
        }
        start += 2 * n;
    }
}

/// The part of the machine an icon stands for, or `None` for one of the cut drawings. No wildcard: a new icon has to be placed here,
/// and a test wants a drawing for it.
pub(super) fn part(icon: Icon) -> Option<Hardware> {
    match icon {
        Icon::Cpu => Some(Hardware::Cpu),
        Icon::Memory => Some(Hardware::Memory),
        Icon::Gpu => Some(Hardware::Gpu),
        Icon::Network => Some(Hardware::Network),
        Icon::Home
        | Icon::Chart
        | Icon::List
        | Icon::Container
        | Icon::Info
        | Icon::History
        | Icon::Power
        | Icon::User
        | Icon::Wrench
        | Icon::Bolt
        | Icon::Record
        | Icon::Globe
        | Icon::Apps
        | Icon::Driver
        | Icon::Disk
        | Icon::Gauge
        | Icon::Gear
        | Icon::Popout
        | Icon::Refresh
        | Icon::PutBack
        | Icon::Pulse
        | Icon::Close
        | Icon::Chevron
        | Icon::ChevronDown
        | Icon::ChevronUp
        | Icon::ChevronRight
        | Icon::Play
        | Icon::Pause
        | Icon::Stop
        | Icon::Folder
        | Icon::Warning
        | Icon::Alert
        | Icon::Octagon
        | Icon::Shield
        | Icon::Search
        | Icon::Pin
        | Icon::Moon
        | Icon::Sun
        | Icon::Dots
        | Icon::Copy
        | Icon::Check
        | Icon::Compact
        | Icon::Expand
        | Icon::Minimize
        | Icon::Maximize
        | Icon::Restore => None,
    }
}

/// Draws `icon` into the square `r`: `color` for its body, `lit` for its lit part. The box is moved to whole
/// pixels (by at most half a pixel) so straight edges stay sharp. A part of the machine gets its thin drawing.
pub(super) fn draw(p: &egui::Painter, r: egui::Rect, icon: Icon, color: Color32, lit: Color32) {
    if let Some(part) = part(icon) {
        hardware::draw(p, r, part, color, lit);
        return;
    }
    let Some((_, pieces)) = ART.iter().find(|(i, _)| *i == icon) else { return };
    let ppp = p.ctx().pixels_per_point();
    let origin = Pos2::new((r.min.x * ppp).round() / ppp, (r.min.y * ppp).round() / ppp);
    let mut mesh = Mesh::default();
    for piece in pieces {
        let c = match piece.tone {
            Main => color,
            Dim => color.gamma_multiply(DIM),
            Lit => lit,
        };
        fill(&mut mesh, piece, origin, r.width() / GRID, c, 1.0 / ppp);
    }
    p.add(mesh);
}

/// The T of the program icon: its lit corner, the bar with the stem, and the foot. The points are those of `icon::art` (`PARTS`,
/// `PARTS_SMALL`), on its grid of 256 units.
fn mark(small: bool) -> Vec<Piece> {
    if small {
        vec![
            poly(Lit, &[(40.0, 48.0), (84.0, 48.0), (40.0, 92.0)]),
            poly(Main, &[(112.0, 48.0), (216.0, 48.0), (216.0, 96.0), (160.0, 96.0), (160.0, 128.0), (96.0, 192.0), (96.0, 96.0), (64.0, 96.0)]),
            poly(Main, &[(104.0, 208.0), (160.0, 152.0), (160.0, 208.0)]),
        ]
    } else {
        vec![
            poly(Lit, &[(48.0, 54.0), (78.0, 54.0), (48.0, 84.0)]),
            poly(Main, &[(98.0, 54.0), (208.0, 54.0), (208.0, 102.0), (152.0, 102.0), (152.0, 134.0), (104.0, 182.0), (104.0, 102.0), (50.0, 102.0)]),
            poly(Main, &[(104.0, 204.0), (152.0, 156.0), (152.0, 204.0)]),
        ]
    }
}

/// The mark for normal and for small sizes.
static MARK: LazyLock<[Vec<Piece>; 2]> = LazyLock::new(|| [mark(false), mark(true)]);

/// The smallest and the largest coordinates of a drawing.
fn extent(pieces: &[Piece]) -> (Pt, Pt) {
    pieces.iter().flat_map(|p| p.contours.iter().flatten()).fold(((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)), |(lo, hi), q| {
        ((lo.0.min(q.0), lo.1.min(q.1)), (hi.0.max(q.0), hi.1.max(q.1)))
    })
}

/// Draws the T, `width` points wide, around `center`: `color` for its body, `lit` for its lit corner. Under 20 physical pixels it
/// takes the heavier drawing with the wider cuts. Its top left corner is moved to whole pixels.
pub(super) fn draw_mark(p: &egui::Painter, center: Pos2, width: f32, color: Color32, lit: Color32) {
    let ppp = p.ctx().pixels_per_point();
    let pieces = &MARK[usize::from(width * ppp < 20.0)];
    let (lo, hi) = extent(pieces);
    let k = width / (hi.0 - lo.0);
    let corner = center - Vec2::new(hi.0 - lo.0, hi.1 - lo.1) * (k / 2.0);
    let corner = Pos2::new((corner.x * ppp).round() / ppp, (corner.y * ppp).round() / ppp);
    let mut mesh = Mesh::default();
    for piece in pieces {
        fill(&mut mesh, piece, corner - Vec2::from(lo) * k, k, if piece.tone == Lit { lit } else { color }, 1.0 / ppp);
    }
    p.add(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{flat_icons::painted_bounds, Page};
    use egui::{pos2, vec2, Rect};

    /// Every sidebar entry has a drawing of this set; a missing one would come out in the old style.
    #[test]
    fn every_sidebar_entry_has_a_drawing() {
        for icon in Page::NAV.iter().map(|p| p.icon()).chain([Page::Settings.icon(), Icon::Gear, Icon::Popout]) {
            assert!(ART.iter().any(|(i, _)| *i == icon), "{icon:?} is missing");
        }
        assert_eq!(ART.len(), ICONS.len() + CONTROLS.len(), "every listed icon has a drawing");
    }

    /// One look for all: exactly one lit part (none in the marks of a state and the minimize bar), at least one main part, and
    /// nothing outside the 22-unit box.
    #[test]
    fn every_icon_has_one_lit_part_and_keeps_to_the_grid() {
        for (icon, pieces) in ART.iter() {
            let plain = matches!(icon, Icon::Minimize | Icon::Warning | Icon::Alert | Icon::Octagon);
            assert_eq!(pieces.iter().filter(|p| p.tone == Lit).count(), usize::from(!plain), "{icon:?}");
            assert!(pieces.iter().any(|p| p.tone == Main), "{icon:?}");
            for &(x, y) in pieces.iter().flat_map(|p| p.contours.iter().flatten()) {
                assert!((0.5..=21.5).contains(&x) && (0.5..=21.5).contains(&y), "{icon:?}: ({x}, {y})");
            }
        }
    }

    /// The triangles of a shape cover exactly its area (outline less hole): no gap and no overlap, which a dimmed part would show.
    #[test]
    fn triangles_cover_each_shape_once() {
        for (icon, pieces) in ART.iter() {
            for piece in pieces {
                let pts: Vec<Pt> = piece.contours.concat();
                let want: f32 = piece.contours.iter().map(|c| area(c)).sum();
                let parts: Vec<f32> = piece.triangles.iter().map(|t| cross(pts[t[0]], pts[t[1]], pts[t[2]])).collect();
                assert!(parts.iter().all(|&a| a >= -1e-3), "{icon:?}: a flipped triangle");
                let got: f32 = parts.iter().sum();
                assert!(want > 0.0 && (got - want).abs() < want * 1e-3, "{icon:?}: {got} instead of {want}");
            }
        }
    }

    /// Two triangles that touch share a whole edge, so no hairline can open between them: every edge is on the outline or belongs to
    /// a second triangle too.
    #[test]
    fn neighbouring_triangles_share_whole_edges() {
        for (icon, pieces) in ART.iter() {
            for piece in pieces {
                let edges: Vec<(usize, usize)> = piece.triangles.iter().flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)]).collect();
                let mut start = 0;
                let mut outline = Vec::new();
                for c in &piece.contours {
                    outline.extend((0..c.len()).map(|i| (start + i, start + (i + 1) % c.len())));
                    start += c.len();
                }
                for e in &edges {
                    assert!(outline.contains(e) || edges.contains(&(e.1, e.0)), "{icon:?}: edge {e:?} has no neighbour");
                }
            }
        }
    }

    /// Softening moves the points in by half a pixel. No triangle turns inside out by that, down to 16 px: it would cover its neighbours
    /// a second time, which shows as specks in a dimmed part.
    #[test]
    fn softened_edges_flip_no_triangle() {
        let mut flipped = Vec::new();
        for (side, icon, pieces) in [16., 17., 20., 22., 44.].into_iter().flat_map(|side| ART.iter().map(move |(i, p)| (side, i, p))) {
            let half = 0.5 * GRID / side;
            for piece in pieces {
                let pts: Vec<Pt> = piece.contours.iter().flat_map(|c| c.iter().zip(softening(c)).map(|(q, o)| (q.0 - o.x * half, q.1 - o.y * half))).collect();
                for t in &piece.triangles {
                    let a = cross(pts[t[0]], pts[t[1]], pts[t[2]]);
                    if a < -1e-3 {
                        flipped.push(format!("{icon:?} at {side} px: triangle {t:?} has area {a}"));
                    }
                }
            }
        }
        assert!(flipped.is_empty(), "{}", flipped.join("\n"));
    }

    /// The mark keeps its width around its centre at every size it is shown in, its triangles cover it once, and softening flips none.
    #[test]
    fn the_mark_fills_its_place() {
        for width in [12.6, 22.0, 31.4] {
            let c = pos2(100.25, 60.5);
            let (b, _) = painted_bounds(|p| draw_mark(p, c, width, Color32::GRAY, Color32::WHITE));
            let b = b.expect("the mark draws something");
            assert!((b.width() - width).abs() <= 2.0 && (b.center() - c).length() <= 1.0, "{width}: {b:?}");
            let small = width < 20.0;
            let pieces = &MARK[usize::from(small)];
            let (lo, hi) = extent(pieces);
            let half = 0.5 * (hi.0 - lo.0) / width;
            for piece in pieces {
                let q = &piece.contours[0];
                let soft: Vec<Pt> = q.iter().zip(softening(q)).map(|(q, o)| (q.0 - o.x * half, q.1 - o.y * half)).collect();
                let size = |pts: &[Pt]| piece.triangles.iter().map(|t| cross(pts[t[0]], pts[t[1]], pts[t[2]])).collect::<Vec<f32>>();
                assert!(size(&soft).iter().all(|&a| a >= -1e-3), "{width}: a flipped triangle");
                assert!((size(q).iter().sum::<f32>() - area(q)).abs() < 1.0, "{width}: a gap or an overlap");
            }
        }
    }

    /// What is painted stays inside its box, up to the shift to whole pixels and the softened edge.
    #[test]
    fn icons_stay_inside_their_box() {
        for side in [12., 16., 17., 20., 22., 48.] {
            let r = Rect::from_min_size(pos2(40.5, 40.5), vec2(side, side));
            // The soft edge of a sharp corner reaches a little further at small sizes. The sidebar's own are never under 16 px.
            let edge = if side < 16.0 { 1.2 } else { 1.0 };
            for icon in ICONS.into_iter().filter(|_| side >= 16.0).chain(CONTROLS) {
                let (b, _) = painted_bounds(|p| draw(p, r, icon, Color32::GRAY, Color32::WHITE));
                let b = b.unwrap_or_else(|| panic!("{icon:?} drew nothing"));
                assert!(r.expand(edge).contains_rect(b), "{icon:?} at {side} px leaves its box: {b:?} not in {r:?}");
            }
        }
    }
}
