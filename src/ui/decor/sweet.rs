//! The drawings of Unicorn, Starry Night and Cherry Blossom.
use super::*;

// ------------------------------------------------------------------ Unicorn

const INK: u32 = 0x5B3A63;
const PINK: u32 = 0xFF9CC8;
const LILAC: u32 = 0xC6A4F5;
const SKY: u32 = 0x8FD3F4;
pub(super) const HONEY: u32 = 0xFFD98A;

fn heart(x: f32, y: f32, s: f32, hex: u32) -> Part {
    let shape = points("M 0 .9 C -.5 .5 -1 .1 -1 -.35 C -1 -.95 -.25 -1 0 -.45 C .25 -1 1 -.95 1 -.35 C 1 .1 .5 .5 0 .9 Z");
    filled(shape.into_iter().map(|q| (x + q.0 * s, y + q.1 * s)).collect(), hex, 1.0)
}

/// About 200 wide, from -14 at the tip of the horn to 184 at the hooves.
fn unicorn() -> Art {
    const WHITE: u32 = 0xFFFFFF;
    let leg = |x: f32, hex: u32, hoof: u32| {
        [filled(vec![(x, 124.0), (x + 22.0, 124.0), (x + 20.0, 176.0), (x + 2.0, 176.0)], hex, 1.0), filled(vec![(x + 1.6, 170.0), (x + 20.4, 170.0), (x + 21.0, 184.0), (x + 1.0, 184.0)], hoof, 1.0)]
    };
    let mut art = vec![
        fill("M 44 100 C 18 84 -4 104 8 130 C 14 144 4 152 -4 156 C 18 166 38 152 36 132 C 35 120 40 114 50 112 Z", LILAC),
        fill("M 44 96 C 28 80 6 88 6 108 C 18 100 30 106 34 120 C 36 128 34 134 30 140 C 46 136 54 118 50 104 Z", PINK),
    ];
    art.extend([66.0, 110.0].into_iter().flat_map(|x| leg(x, 0xF1E0F4, 0xA98BDD)));
    art.push(fill("M 40 112 C 40 88 62 80 88 82 C 104 83 112 76 118 64 L 158 88 C 155 100 153 116 149 128 C 136 148 58 148 48 138 C 42 132 40 122 40 112 Z", WHITE));
    art.extend([46.0, 128.0].into_iter().flat_map(|x| leg(x, WHITE, LILAC)));
    art.extend([
        fill("M 112 30 C 96 34 88 48 92 62 C 95 74 88 82 80 86 C 98 96 116 86 120 70 Z", PINK),
        fill("M 108 60 C 94 68 92 82 98 94 C 102 104 98 110 92 114 C 112 116 126 100 124 84 Z", SKY),
        fill("M 112 66 C 106 40 124 22 148 26 C 166 29 172 44 178 56 C 184 64 194 66 193 78 C 192 90 178 93 164 91 C 146 96 118 92 112 66 Z", WHITE),
        fill("M 116 40 C 110 26 113 16 119 10 C 128 16 133 26 131 36 Z", WHITE),
        fill("M 119 34 C 117 26 118 22 121 18 C 126 23 128 28 128 34 Z", 0xFFC2DC),
        fill("M 137 27 L 166 -14 L 154 31 C 148 27 143 26 137 27 Z", 0xFFD776),
        fill("M 144 17 L 160 11 L 158 18 L 140 24 Z", 0xF4B546),
        fill("M 153 4.5 L 164 -5 L 162 2 L 149 10 Z", 0xF4B546),
        fill("M 122 22 C 138 14 154 24 154 38 C 154 47 149 53 142 56 C 144 46 138 41 130 40 C 122 37 118 30 122 22 Z", HONEY),
        fill("M 122 22 C 130 18 140 24 141 33 C 142 37 141 40 140 43 C 137 41 134 40 130 40 C 122 37 118 30 122 22 Z", PINK),
        ellipse(148.0, 74.0, 7.0, 5.0, 0xFF8FBB, 0.55),
        ellipse(156.0, 58.0, 4.6, 6.2, INK, 1.0),
        ellipse(157.6, 55.4, 1.7, 2.1, WHITE, 1.0),
        ellipse(185.0, 73.0, 1.8, 2.4, INK, 0.7),
        line("M 172 82 C 176 85.5 181 85.5 185 83", INK, 2.2),
        heart(70.0, 112.0, 7.0, PINK),
    ]);
    art
}

/// 134 wide, its flat base at 60.
fn cloud() -> Art {
    vec![
        fill("M 14 60 C -4 60 -6 36 12 34 C 12 16 36 10 46 22 C 56 2 90 4 94 26 C 112 18 130 32 122 46 C 134 50 130 60 118 60 Z", 0xFFFFFF),
        fill("M 14 60 C 5 60 1 54 2 47 C 14 54 30 48 40 52 C 56 58 74 48 90 52 C 104 55 116 51 124 47 C 131 51 128 60 118 60 Z", 0xF3DDF0),
    ]
}

/// 208 wide, its feet at 100.
fn rainbow() -> Art {
    let bows = [PINK, 0xFFC59A, 0xFFE39A, 0xA8E6C1, 0x9CCBF7, LILAC].into_iter().enumerate();
    bows.map(|(i, hex)| {
        let at = |r: f32, k: i32| {
            let (s, c) = (k as f32 * 5.0).to_radians().sin_cos();
            (100.0 - r * c, 100.0 - r * s)
        };
        let r = 100.0 - i as f32 * 8.4;
        filled((0..=36).map(|k| at(r + 4.3, k)).chain((0..=36).rev().map(|k| at(r - 4.3, k))).collect(), hex, 1.0)
    })
    .collect()
}

/// Hearts and stars, about 95 x 50 around the middle.
fn sprinkles() -> Art {
    vec![star(0.0, 14.0, 7.0, 0.36, 0xFFC94D, 1.0), star(26.0, -16.0, 4.5, 0.36, LILAC, 1.0), heart(-24.0, -18.0, 5.5, PINK), star(-40.0, 16.0, 4.0, 0.36, SKY, 1.0), heart(44.0, 8.0, 4.0, 0xFFB37A)]
}

// ------------------------------------------------------------------ Starry Night

/// The unicorn as a constellation: about 200 wide and high.
fn constellation() -> Art {
    // Horn, forehead, nose, jaw, throat, chest, both forelegs, belly, hind legs, rump, tail, back, withers, poll, mane.
    const STARS: [Pt; 22] = [
        (168.0, 0.0), (142.0, 34.0), (172.0, 62.0), (150.0, 70.0), (132.0, 66.0), (122.0, 102.0), (158.0, 100.0), (164.0, 130.0), (144.0, 124.0), (128.0, 150.0), (92.0, 130.0),
        (98.0, 160.0), (84.0, 192.0), (52.0, 116.0), (44.0, 154.0), (24.0, 184.0), (34.0, 102.0), (10.0, 122.0), (-10.0, 112.0), (82.0, 92.0), (106.0, 68.0), (128.0, 30.0),
    ];
    const MANE: [Pt; 2] = [(110.0, 40.0), (92.0, 60.0)];
    const LINES: [(usize, usize); 24] = [
        (0, 1), (0, 21), (1, 2), (2, 3), (3, 4), (4, 5), (5, 6), (6, 7), (5, 8), (8, 9), (5, 10), (10, 11), (11, 12), (10, 13), (13, 14), (14, 15), (13, 19), (19, 20), (20, 21), (21, 1), (19, 16), (16, 17), (17, 18), (13, 16),
    ];
    const BRIGHT: [usize; 7] = [2, 5, 7, 13, 15, 18, 21];
    let (pink, white, gold) = (0xFF9BD5, 0xFFF3FB, HONEY);
    let mut art = vec![filled(points("M 142 34 L 172 62 L 150 70 L 132 66 L 122 102 L 158 100 L 164 130 L 158 128 L 150 108 L 144 124 L 128 150 L 122 148 L 130 120 L 92 130 L 98 160 L 84 192 L 78 188 L 84 160 L 72 130 L 52 154 L 30 186 L 24 184 L 44 154 L 52 116 L 82 92 L 106 68 L 128 30 Z"), pink, 0.1)];
    let edge = |a: Pt, b: Pt, hex: u32, width: f32, alpha: f32| Part { points: vec![a, b], line: Some(width), color: rgb(hex).gamma_multiply(alpha) };
    art.extend(LINES.map(|(a, b)| if a == 0 { edge(STARS[a], STARS[b], gold, 2.0, 0.95) } else { edge(STARS[a], STARS[b], pink, 1.5, 0.6) }));
    art.extend([(STARS[21], MANE[0]), (MANE[0], MANE[1]), (STARS[20], MANE[0])].map(|(a, b)| edge(a, b, pink, 1.5, 0.6)));
    for (i, (x, y)) in STARS.into_iter().chain(MANE).enumerate() {
        if i == 0 {
            art.extend([ellipse(x, y, 7.0, 7.0, gold, 0.12), star(x, y, 13.0, 0.3, gold, 1.0)]);
        } else if BRIGHT.contains(&i) {
            art.extend([ellipse(x, y, 7.0, 7.0, white, 0.12), star(x, y, 8.5, 0.3, white, 1.0)]);
        } else {
            art.push(ellipse(x, y, 2.2, 2.2, white, 0.95));
        }
    }
    art
}

/// 132 wide with its shine, around (50, 50).
pub(super) fn moon() -> Art {
    let hex = 0xFFE3B0;
    vec![ellipse(50.0, 50.0, 66.0, 66.0, hex, 0.05), ellipse(50.0, 50.0, 54.0, 54.0, hex, 0.06), fill("M 62 8 C 36 6 10 24 8 52 C 6 80 30 98 56 94 C 72 92 84 82 90 70 C 70 78 48 70 44 48 C 41 30 48 16 62 8 Z", hex)]
}

// ------------------------------------------------------------------ Cherry Blossom

const PETAL: u32 = 0xFFC4D8;
const PETAL_DEEP: u32 = 0xF58FB2;
const PETAL_PALE: u32 = 0xFFD5E3;
const BARK: u32 = 0x8A5A5E;

fn petal(x: f32, y: f32, r: f32, degrees: f32, hex: u32, alpha: f32) -> Part {
    let (s, c) = degrees.to_radians().sin_cos();
    let shape = points("M 0 0 C .25 -.55 .75 -.5 1 -.2 L .9 0 L 1 .2 C .75 .5 .25 .55 0 0 Z");
    filled(shape.into_iter().map(|q| (x + (q.0 * c - q.1 * s) * r, y + (q.0 * s + q.1 * c) * r)).collect(), hex, alpha)
}

fn blossom(x: f32, y: f32, r: f32, degrees: f32, hex: u32) -> Art {
    let core = 0xC8457B;
    let around = |offset: f32| (0..5).map(move |i| degrees + offset + 72.0 * i as f32);
    let mut art: Art = around(0.0).map(|a| petal(x, y, r, a, hex, 1.0)).collect();
    art.extend(around(0.0).map(|a| petal(x, y, r * 0.5, a, PETAL_DEEP, 0.55)));
    for a in around(36.0) {
        let (s, c) = a.to_radians().sin_cos();
        let end = (x + r * 0.34 * c, y + r * 0.34 * s);
        art.push(Part { points: vec![(x, y), end], line: Some((r * 0.05).max(0.6)), color: rgb(core) });
        art.push(ellipse(end.0, end.1, (r * 0.06).max(0.8), (r * 0.06).max(0.8), 0xF6C453, 1.0));
    }
    art.push(ellipse(x, y, r * 0.1, r * 0.1, core, 1.0));
    art
}

/// Grows from the right edge (0, 0) to the left: 250 wide, 110 high.
fn branch() -> Art {
    let mut art = vec![
        fill("M 0 0 C -44 9 -70 30 -118 32 C -160 34 -190 44 -232 72 C -192 50 -160 42 -118 40 C -66 40 -34 20 0 15 Z", BARK),
        line("M -76 34 C -92 54 -96 72 -120 92", BARK, 3.0),
        line("M -150 36 C -166 26 -184 22 -206 24", BARK, 2.6),
        line("M -30 16 C -34 40 -28 60 -38 82", BARK, 3.0),
    ];
    for (x, y, r, a) in [(-234.0, 72.0, 15.0, 150.0), (-208.0, 24.0, 14.0, 185.0), (-122.0, 94.0, 14.0, 125.0), (-38.0, 84.0, 14.0, 100.0)] {
        art.extend([petal(x, y, r, a - 14.0, PETAL_DEEP, 1.0), petal(x, y, r, a + 14.0, PETAL, 1.0)]);
    }
    for (x, y, r, a, hex) in [
        (-20.0, 18.0, 19.0, 10.0, PETAL_PALE), (-52.0, 36.0, 22.0, 40.0, PETAL), (-34.0, 62.0, 17.0, 0.0, PETAL_PALE), (-92.0, 40.0, 19.0, 20.0, PETAL),
        (-104.0, 70.0, 16.0, 55.0, PETAL), (-128.0, 30.0, 21.0, 5.0, PETAL), (-172.0, 34.0, 18.0, 30.0, PETAL), (-196.0, 54.0, 14.0, 60.0, PETAL_PALE),
    ] {
        art.extend(blossom(x, y, r, a, hex));
    }
    art
}

/// Loose petals, about 135 x 90 around the middle.
fn petals() -> Art {
    [(0.0, 0.0, 9.0, 20.0, PETAL), (34.0, -26.0, 7.0, 80.0, PETAL_DEEP), (-30.0, -36.0, 8.0, 140.0, PETAL), (56.0, 18.0, 8.0, 200.0, PETAL), (-56.0, 14.0, 6.0, 40.0, PETAL_DEEP), (12.0, 36.0, 7.0, 300.0, PETAL)]
        .map(|(x, y, r, a, hex)| petal(x, y, r, a, hex, 0.9))
        .to_vec()
}

/// About 98 x 80 around the middle.
fn butterfly() -> Art {
    let (dark, pale, ink) = (0xE879A9, 0xF9B4CF, 0x6B3049);
    let wings = [
        fill("M 2 0 C 10 -30 44 -42 48 -22 C 50 -6 26 6 2 4 Z", dark),
        fill("M 6 -3 C 14 -22 36 -31 40 -20 C 41 -9 24 0 6 -3 Z", pale),
        fill("M 2 4 C 22 4 36 16 30 28 C 24 38 8 26 2 8 Z", dark),
        fill("M 6 8 C 18 9 28 17 24 25 C 19 29 10 20 6 8 Z", pale),
        line("M 0 -6 C 4 -16 9 -20 13 -21", ink, 1.4),
    ];
    let mut art = put(&wings, (0.0, 0.0), 1.0, false);
    art.extend(put(&wings, (0.0, 0.0), 1.0, true));
    art.push(ellipse(0.0, 4.0, 2.6, 13.0, ink, 1.0));
    art
}

/// The drawings of `decor` for `spot`; more than one stand side by side at different ends.
pub(super) fn scenes(decor: Decor, spot: Spot) -> Vec<Scene> {
    use Side::{Left, Middle, Right, Tiled};
    match (decor, spot) {
        (Decor::Unicorn, Spot::Hero) => vec![scene((130.0, 176.0), Right, join(vec![put(&sprinkles(), (58.0, 28.0), 1.0, false), put(&unicorn(), (4.0, 54.0), 0.62, false)]))],
        (Decor::Unicorn, Spot::Corner) => vec![scene((230.0, 80.0), Middle, join(vec![put(&rainbow(), (41.0, 5.0), 0.74, false), put(&cloud(), (12.0, 42.0), 0.62, false), put(&cloud(), (142.0, 40.0), 0.66, false)]))],
        (Decor::Unicorn, Spot::Strip) => vec![
            scene((130.0, 64.0), Left, put(&cloud(), (30.0, 22.0), 0.7, false)),
            scene((440.0, 64.0), Right, join(vec![put(&sprinkles(), (32.0, 42.0), 0.6, false), put(&unicorn(), (70.0, 6.5), 0.31, false), put(&cloud(), (210.0, 31.0), 0.55, false), put(&cloud(), (320.0, 16.0), 0.8, false)])),
        ],
        (Decor::Unicorn, Spot::Side) => vec![scene(
            (236.0, 186.0),
            Middle,
            join(vec![put(&rainbow(), (36.0, 34.0), 0.92, false), put(&sprinkles(), (46.0, 24.0), 0.9, false), put(&cloud(), (4.0, 100.0), 0.72, false), put(&cloud(), (138.0, 108.0), 0.7, false), put(&unicorn(), (62.0, 49.0), 0.72, false)]),
        )],
        (Decor::Night, Spot::Hero) => vec![scene((140.0, 170.0), Right, join(vec![stars(18, 140.0, 170.0, 8), put(&constellation(), (15.0, 18.0), 0.68, false)]))],
        (Decor::Night, Spot::Corner) => vec![scene((230.0, 82.0), Right, join(vec![stars(9, 140.0, 78.0, 5), put(&moon(), (146.0, 10.0), 0.6, false)]))],
        (Decor::Night, Spot::Strip) => vec![scene((560.0, 64.0), Tiled, stars(24, 560.0, 50.0, 4))],
        (Decor::Night, Spot::Side) => vec![scene((236.0, 186.0), Middle, join(vec![stars(26, 236.0, 140.0, 12), put(&moon(), (186.0, 16.0), 0.38, false), put(&constellation(), (22.0, 20.0), 0.76, false)]))],
        (Decor::Blossom, Spot::Hero) => vec![scene((130.0, 176.0), Right, join(vec![put(&turn(&butterfly(), 18.0), (58.0, 32.0), 0.62, false), put(&petals(), (66.0, 116.0), 0.95, false)]))],
        (Decor::Blossom, Spot::Corner) => vec![scene((240.0, 82.0), Right, put(&branch(), (240.0, 0.0), 0.78, false))],
        (Decor::Blossom, Spot::Strip) => vec![scene((250.0, 64.0), Left, join(vec![put(&branch(), (0.0, 2.0), 0.56, true), put(&petals(), (200.0, 34.0), 0.6, false)])), scene((250.0, 64.0), Right, put(&petals(), (130.0, 34.0), 0.65, false))],
        (Decor::Blossom, Spot::Side) => vec![scene((256.0, 176.0), Left, join(vec![put(&branch(), (0.0, 0.0), 0.98, true), put(&petals(), (120.0, 138.0), 0.9, false), put(&turn(&butterfly(), -16.0), (206.0, 118.0), 0.62, false)]))],
        _ => Vec::new(),
    }
}
