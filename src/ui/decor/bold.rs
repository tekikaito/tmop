//! The drawings of Dragon, Deep Space and Neon City.
use super::*;

// ------------------------------------------------------------------ Dragon

/// Flies to the right and breathes fire: 206 wide, 142 high.
fn dragon() -> Art {
    let (body, dark, belly, wing) = (0xB5382A, 0x7D231D, 0xE98A4B, 0xD2503A);
    let mut art = vec![
        fill("M 78 66 C 72 42 78 18 98 2 C 99 16 108 24 122 26 C 112 32 108 40 110 52 C 102 50 94 54 90 66 Z", dark),
        fill("M 104 90 L 114 104 L 125 104 L 113 111 L 96 97 Z", dark),
        fill("M 120 38 L 103 25 L 127 33 Z", 0xF3D9B1),
        fill("M 112 46 C 116 37 123 33 131 34 C 140 35 150 40 159 47 C 159 51 155 53 149 52 L 138 52 L 146 57 C 139 61 130 60 125 56 C 121 62 120 70 116 78 C 110 92 96 102 80 104 C 62 106 48 100 38 108 C 28 116 30 128 42 130 C 36 138 20 134 16 122 C 10 106 24 92 42 88 C 56 85 64 82 72 74 C 84 64 98 66 104 60 C 108 56 109 51 112 46 Z", body),
        fill("M 38 119 L 58 131 L 38 142 L 43 130 Z", dark),
        fill("M 124 58 C 119 66 118 72 114 80 C 108 92 96 101 82 103 C 94 96 104 88 108 78 C 111 70 115 62 124 58 Z", belly),
        fill("M 82 98 L 91 116 L 103 119 L 89 124 L 72 100 Z", body),
        fill("M 128 35 L 115 17 L 135 35 Z", 0xF3D9B1),
        fill("M 94 76 C 96 52 84 26 58 8 C 40 10 18 18 2 36 C 14 34 22 38 26 48 C 36 42 46 46 50 58 C 60 52 70 58 74 72 C 80 70 88 71 94 76 Z", wing),
    ];
    art.extend(["M 58 8 L 26 48", "M 58 8 L 50 58", "M 58 8 L 74 72"].map(|d| line(d, dark, 1.6)));
    art.extend([
        ellipse(135.0, 42.0, 2.4, 1.9, 0xFFE27A, 1.0),
        fill("M 160 49 C 172 40 184 43 198 35 C 193 44 200 48 207 49 C 197 53 196 62 187 59 C 177 61 168 57 160 51 Z", 0xF4762B),
        fill("M 163 49.5 C 172 45 180 47 188 43 C 186 48 190 50 194 50 C 187 52 186 56 181 55 C 174 56 168 53 163 50.5 Z", 0xFFD35C),
    ]);
    art
}

/// Sparks over a fire.
fn embers(n: u32, w: f32, h: f32, seed: u32) -> Art {
    // The stars' places, as small glowing dots.
    let colors = [0xFFD35C, 0xF4762B, 0xE0492C];
    stars(n, w, h, seed).iter().enumerate().map(|(i, s)| s.middle(i)).map(|((x, y), i)| ellipse(x, y, 1.0 + (i % 3) as f32 * 0.6, 1.0 + (i % 3) as f32 * 0.6, colors[i % 3], 0.85)).collect()
}

/// A volcano, 230 wide and 80 high.
fn volcano() -> Art {
    vec![
        ellipse(118.0, 22.0, 46.0, 30.0, 0xF4762B, 0.07),
        ellipse(118.0, 22.0, 28.0, 20.0, 0xF4762B, 0.12),
        fill("M 0 80 L 34 56 L 58 64 L 80 48 L 110 80 Z", 0x3A1815),
        fill("M 130 80 L 176 50 L 196 60 L 214 52 L 230 66 L 230 80 Z", 0x3A1815),
        fill("M 40 80 C 70 66 88 44 102 22 L 108 26 L 118 23 L 128 26 L 135 22 C 148 44 168 66 200 80 Z", 0x5C261D),
        fill("M 102 22 L 108 26 L 118 23 L 128 26 L 135 22 L 139 29 C 134 34 136 44 141 52 C 134 48 130 42 127 36 C 124 46 126 58 121 68 C 116 58 118 46 114 36 C 110 42 104 44 98 46 C 101 40 102 34 98 29 Z", 0xF4762B),
        fill("M 108 27 L 118 25 L 129 27 C 125 32 124 36 123 44 C 119 40 118 36 115 32 Z", 0xFFD35C),
    ]
}

// ------------------------------------------------------------------ Deep Space

/// Points up: 60 wide, 124 high, around (0, 62).
fn rocket() -> Art {
    let fin = fill("M -18 52 C -30 60 -34 74 -32 90 L -16 78 Z", 0xE8613C);
    let mut art = vec![
        fill("M -12 82 C -17 98 -7 106 0 124 C 7 106 17 98 12 82 Z", 0xFF9A3D),
        fill("M -6 82 C -8 92 -3 98 0 108 C 3 98 8 92 6 82 Z", 0xFFE08A),
        fin.clone(),
    ];
    art.extend(put(&[fin], (0.0, 0.0), 1.0, true));
    art.extend([
        fill("M 0 0 C 16 16 22 40 18 78 L -18 78 C -22 40 -16 16 0 0 Z", 0xEEF2FA),
        fill("M 0 0 C 16 16 22 40 18 78 L 6 78 C 9 40 7 16 0 0 Z", 0xC9D3E6),
        fill("M 0 0 C 8 8 13.6 18 16.8 29 L -16.8 29 C -13.6 18 -8 8 0 0 Z", 0xE8613C),
        filled(vec![(-13.0, 78.0), (13.0, 78.0), (10.0, 85.0), (-10.0, 85.0)], 0x5A6786, 1.0),
        ellipse(0.0, 46.0, 9.5, 9.5, 0x5A6786, 1.0),
        ellipse(0.0, 46.0, 6.6, 6.6, 0x6FD3F2, 1.0),
        ellipse(-2.0, 43.6, 2.0, 2.0, 0xFFFFFF, 0.9),
    ]);
    art
}

/// A planet with a ring, about 150 x 90 around the middle.
fn planet() -> Art {
    let ring = |from: i32, to: i32, r: f32, w: f32, hex: u32| {
        let at = |k: i32, r: f32| {
            let (s, c) = (k as f32 * 6.0).to_radians().sin_cos();
            (r * c, r * 0.24 * s)
        };
        filled((from..=to).map(|k| at(k, r + w)).chain((from..=to).rev().map(|k| at(k, r - w))).collect(), hex, 1.0)
    };
    let art = vec![
        ring(30, 60, 66.0, 6.0, 0xC79A6B),
        ellipse(0.0, 0.0, 40.0, 40.0, 0xF0A35E, 1.0),
        fill("M -38.6 -10 C -14 -4 14 -4 38.6 -10 C 41 -2 40.4 4 39 9 C 14 15 -14 15 -39 9 C -40.4 4 -41 -2 -38.6 -10 Z", 0xDE8147),
        fill("M -29 -27.4 C -12 -23 12 -23 29 -27.4 C 32 -24 34 -21 35.6 -18 C 12 -13 -12 -13 -35.6 -18 C -34 -21 -32 -24 -29 -27.4 Z", 0xF7BE80),
        ring(0, 30, 66.0, 6.0, 0xE7C08F),
        ring(0, 30, 57.0, 1.5, 0xC79A6B),
    ];
    turn(&art, -16.0)
}

/// A satellite, about 84 x 40 around the middle.
fn satellite() -> Art {
    let panel = |x: f32| filled(vec![(x, -9.0), (x + 26.0, -9.0), (x + 26.0, 9.0), (x, 9.0)], 0x4C7FD0, 1.0);
    let mut art = vec![line("M -16 0 L 16 0", 0xAAB6CE, 2.0), panel(-42.0), panel(16.0), filled(vec![(-9.0, -11.0), (9.0, -11.0), (9.0, 11.0), (-9.0, 11.0)], 0xDCE4F2, 1.0)];
    art.extend([-33.3, -24.7, 24.7, 33.3].map(|x| Part { points: vec![(x, -9.0), (x, 9.0)], line: Some(1.0), color: rgb(0x9CC0F5) }));
    art.extend([line("M 0 11 L 0 17", 0xAAB6CE, 1.6), ellipse(0.0, 19.0, 3.0, 3.0, 0xE8613C, 1.0)]);
    turn(&art, -22.0)
}

// ------------------------------------------------------------------ Neon City

const CYAN: u32 = 0x37E0E8;
const YELLOW: u32 = 0xF5E03A;
const MAGENTA: u32 = 0xFF4F9F;

/// A house with lit windows, standing on `floor`.
fn tower(x: f32, floor: f32, w: f32, h: f32, wall: u32, seed: u32) -> Art {
    let block = |x: f32, y: f32, w: f32, h: f32, hex: u32, alpha: f32| filled(vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)], hex, alpha);
    let mut art = vec![block(x, floor - h, w, h, wall, 1.0)];
    let (columns, rows) = (((w - 5.0) / 7.0) as u32, ((h - 8.0) / 9.0) as u32);
    let left = x + (w - (columns as f32 * 7.0 - 3.5)) / 2.0;
    for (c, r) in (0..columns).flat_map(|c| (0..rows).map(move |r| (c, r))) {
        let pick = (seed.wrapping_mul(31) ^ (c * 7 + r * 13)).wrapping_mul(2_654_435_761) >> 24;
        let (hex, alpha) = match pick {
            0..=70 => (YELLOW, 0.8),
            71..=100 => (CYAN, 0.8),
            101..=112 => (MAGENTA, 0.9),
            _ => (0x5B7C92, 0.25),
        };
        art.push(block(left + c as f32 * 7.0, floor - h + 6.0 + r as f32 * 9.0, 3.5, 5.0, hex, alpha));
    }
    art
}

const WALL: u32 = 0x16303E;
const WALL_BACK: u32 = 0x10242F;

/// Rows of houses: 460 wide, 60 high.
fn skyline() -> Art {
    let back = [(0.0, 38.0, 40.0), (52.0, 30.0, 52.0), (96.0, 46.0, 34.0), (160.0, 34.0, 56.0), (214.0, 40.0, 42.0), (268.0, 28.0, 50.0), (318.0, 44.0, 38.0), (376.0, 32.0, 56.0), (420.0, 40.0, 36.0)];
    let front = [(14.0, 32.0, 28.0), (74.0, 28.0, 38.0), (120.0, 34.0, 24.0), (186.0, 32.0, 36.0), (240.0, 36.0, 26.0), (296.0, 28.0, 40.0), (346.0, 34.0, 26.0), (400.0, 28.0, 34.0)];
    let mut art = Art::new();
    for (list, wall, seed) in [(&back[..], WALL_BACK, 3), (&front[..], WALL, 17)] {
        art.extend(list.iter().enumerate().flat_map(|(i, &(x, w, h))| tower(x, 60.0, w, h, wall, seed + i as u32)));
    }
    art
}

/// Tall houses with signs: 140 wide, 170 high.
fn downtown() -> Art {
    let mut art = tower(4.0, 170.0, 36.0, 92.0, WALL_BACK, 5);
    art.extend(tower(96.0, 170.0, 38.0, 112.0, WALL_BACK, 8));
    art.extend([line("M 66 14 L 66 34", 0x5B7C92, 1.6), ellipse(66.0, 13.0, 5.0, 5.0, MAGENTA, 0.25), ellipse(66.0, 13.0, 2.2, 2.2, MAGENTA, 1.0)]);
    art.extend(tower(44.0, 170.0, 44.0, 136.0, WALL, 11));
    art.extend(tower(22.0, 170.0, 28.0, 56.0, 0x1D3E50, 21));
    art.extend(tower(84.0, 170.0, 34.0, 66.0, 0x1D3E50, 29));
    // Signs: a frame with a bolt, and bars down a wall.
    art.extend([
        fill("M 88 60 L 108 60 L 108 92 L 88 92 Z", 0x0C1A22),
        Part { points: points("M 89 61 L 107 61 L 107 91 L 89 91 L 89 61"), line: Some(1.6), color: rgb(MAGENTA) },
        fill("M 100 65 L 92 78 L 97.5 78 L 95 88 L 104 74 L 98.5 74 Z", YELLOW),
    ]);
    art.extend([0.0, 7.0, 14.0, 21.0].map(|y| Part { points: vec![(38.0, 92.0 + y), (45.0, 92.0 + y)], line: Some(2.4), color: rgb(CYAN) }));
    art
}

/// A flying car, 76 wide, about 30 high.
fn hover_car() -> Art {
    vec![
        ellipse(18.0, 26.0, 13.0, 4.0, CYAN, 0.25),
        ellipse(56.0, 26.0, 13.0, 4.0, CYAN, 0.25),
        fill("M 2 16 C 4 10 14 9 20 8 C 26 1 36 0 46 1 C 54 2 58 7 62 10 C 70 11 75 13 75 18 C 74 22 68 23 62 23 L 12 23 C 5 23 2 20 2 16 Z", MAGENTA),
        fill("M 25 8.5 C 29 4 35 3.4 39 3.5 L 39 10 L 24 10 Z", 0xBDF3F6),
        fill("M 42 3.6 C 50 4 54 7 56 10 L 42 10 Z", 0xBDF3F6),
        line("M 9 24.5 L 27 24.5", CYAN, 2.6),
        line("M 47 24.5 L 65 24.5", CYAN, 2.6),
        ellipse(72.5, 16.5, 2.4, 2.0, YELLOW, 1.0),
        line("M -14 14 L -3 14", MAGENTA, 1.4),
        line("M -22 19 L -4 19", MAGENTA, 1.4),
    ]
}

/// The striped evening sun, half set: 92 wide, 46 high.
fn sun() -> Art {
    let half = |y: f32| (46.0f32 * 46.0 - y * y).max(0.0).sqrt();
    // From the top down, with wider gaps towards the horizon.
    [(46.0, 24.0), (21.5, 15.5), (12.5, 8.0), (4.5, 1.0)]
        .into_iter()
        .zip([0xF5E03A, 0xFBAE4A, 0xFF7D74, MAGENTA])
        .map(|((top, bottom), hex)| {
            let edge = |i: i32| top + (bottom - top) * i as f32 / 12.0;
            filled((0..=12).map(|i| (46.0 + half(edge(i)), 46.0 - edge(i))).chain((0..=12).rev().map(|i| (46.0 - half(edge(i)), 46.0 - edge(i)))).collect(), hex, 1.0)
        })
        .collect()
}

pub(super) fn scenes(decor: Decor, spot: Spot) -> Vec<Scene> {
    use Side::{Left, Middle, Right, Tiled};
    match (decor, spot) {
        (Decor::Dragon, Spot::Hero) => vec![scene((140.0, 170.0), Right, join(vec![embers(14, 140.0, 168.0, 9), put(&dragon(), (2.0, 38.0), 0.66, false)]))],
        (Decor::Dragon, Spot::Corner) => vec![scene((230.0, 80.0), Middle, volcano())],
        (Decor::Dragon, Spot::Strip) => vec![scene((420.0, 64.0), Tiled, embers(12, 420.0, 50.0, 4)), scene((110.0, 64.0), Right, put(&dragon(), (0.0, 2.0), 0.3, true))
            .shifted(76.0)],
        (Decor::Dragon, Spot::Side) => vec![scene((236.0, 186.0), Middle, join(vec![embers(18, 236.0, 150.0, 12), put(&dragon(), (12.0, 22.0), 0.96, false)]))],
        (Decor::Space, Spot::Hero) => vec![scene((140.0, 170.0), Right, join(vec![stars(18, 140.0, 170.0, 8), put(&turn(&rocket(), 28.0), (92.0, 18.0), 1.0, false)]))],
        (Decor::Space, Spot::Corner) => vec![scene((230.0, 82.0), Right, join(vec![stars(12, 230.0, 78.0, 5), put(&planet(), (164.0, 40.0), 0.82, false), ellipse_moon(64.0, 50.0, 11.0)]))],
        (Decor::Space, Spot::Strip) => vec![scene((560.0, 64.0), Tiled, stars(24, 560.0, 44.0, 4)), scene((150.0, 64.0), Right, put(&satellite(), (60.0, 24.0), 0.75, false))],
        (Decor::Space, Spot::Side) => vec![scene((236.0, 186.0), Middle, join(vec![stars(26, 236.0, 150.0, 12), put(&planet(), (74.0, 112.0), 0.8, false), put(&turn(&rocket(), 28.0), (196.0, 14.0), 0.95, false)]))],
        (Decor::City, Spot::Hero) => vec![scene((140.0, 170.0), Right, downtown())],
        (Decor::City, Spot::Corner) => vec![scene((230.0, 80.0), Middle, join(vec![put(&sun(), (120.0, 14.0), 1.0, false), put(&hover_car(), (34.0, 14.0), 0.8, false), put(&skyline(), (0.0, 44.0), 0.6, false).into_iter().filter(|p| p.points.iter().all(|q| q.0 < 230.0)).collect()]))],
        (Decor::City, Spot::Strip) => vec![scene((460.0, 60.0), Tiled, skyline())],
        (Decor::City, Spot::Side) => vec![scene(
            (236.0, 186.0),
            Left,
            join(vec![put(&sun(), (120.0, 86.0), 1.15, false), put(&hover_car(), (142.0, 34.0), 0.95, false), put(&downtown(), (22.0, 20.0), 0.98, false), tower(156.0, 186.0, 32.0, 52.0, WALL, 41), tower(192.0, 186.0, 38.0, 34.0, WALL, 47)]),
        )],
        _ => Vec::new(),
    }
}

/// A small grey moon with craters.
fn ellipse_moon(x: f32, y: f32, r: f32) -> Art {
    vec![ellipse(x, y, r, r, 0xAAB6CE, 1.0), ellipse(x - r * 0.3, y - r * 0.2, r * 0.26, r * 0.26, 0x8593B0, 1.0), ellipse(x + r * 0.35, y + r * 0.3, r * 0.18, r * 0.18, 0x8593B0, 1.0)]
}
