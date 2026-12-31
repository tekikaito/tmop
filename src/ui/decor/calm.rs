//! The drawings of Mountains, Forest and Ocean.
use super::*;

/// Two wings, about 24 wide around the middle.
fn bird(x: f32, y: f32, k: f32, hex: u32) -> Part {
    let wings = line("M -12 -3 C -8 -8 -3 -7 0 0 C 3 -7 8 -8 12 -3", hex, 1.8);
    put(&[wings], (x, y), k, false).remove(0)
}

/// A sun with its shine.
fn disc(x: f32, y: f32, r: f32, hex: u32) -> Art {
    vec![ellipse(x, y, r * 1.6, r * 1.6, hex, 0.10), ellipse(x, y, r * 1.28, r * 1.28, hex, 0.16), ellipse(x, y, r, r, hex, 1.0)]
}

/// A fir standing on (0, 0), 72 high.
fn fir(leaf: u32, shade: u32) -> Art {
    let mut art = vec![filled(vec![(-3.0, -12.0), (3.0, -12.0), (3.0, 0.0), (-3.0, 0.0)], 0x6B4A33, 1.0)];
    for (y, w, h) in [(-8.0, 22.0, 28.0), (-24.0, 17.5, 26.0), (-40.0, 13.0, 32.0)] {
        art.extend([filled(vec![(0.0, y - h), (w, y), (-w, y)], leaf, 1.0), filled(vec![(0.0, y - h), (w, y), (w * 0.15, y)], shade, 1.0)]);
    }
    art
}

// ------------------------------------------------------------------ Mountains

/// Snowy peaks: 230 wide, 80 high.
fn peaks() -> Art {
    vec![
        fill("M 0 80 L 46 34 L 66 52 L 84 40 L 124 80 Z", 0xB4C4D5),
        fill("M 46 34 L 57.7 44.5 L 50 48 L 45 44 L 38 48 L 34 46 Z", 0xFFFFFF),
        fill("M 120 80 L 178 28 L 230 80 Z", 0xA3B6CA),
        fill("M 178 28 L 193 43 L 186 47 L 178 42 L 170 47 L 162 42.3 Z", 0xFFFFFF),
        fill("M 40 80 L 118 4 L 192 80 Z", 0x7F98B1),
        fill("M 118 4 L 192 80 L 132 80 L 122 50 L 128 30 Z", 0x6A849E),
        fill("M 118 4 L 143.3 30 L 134 38 L 126 30 L 118 40 L 107 31 L 98 36 L 91.4 30 Z", 0xFFFFFF),
        fill("M 118 4 L 143.3 30 L 134 38 L 126 30 L 124 20 Z", 0xDDE6EF),
    ]
}

/// A hot-air balloon, 64 wide, 92 high.
fn balloon() -> Art {
    vec![
        line("M 22 60 L 26 78", 0x6B5A4B, 1.2),
        line("M 42 60 L 38 78", 0x6B5A4B, 1.2),
        fill("M 32 0 C 52 0 64 14 64 31 C 64 46 50 56 43 64 L 21 64 C 14 56 0 46 0 31 C 0 14 12 0 32 0 Z", 0xD9773F),
        fill("M 32 0 C 45 0 50 14 50 31 C 50 46 42 56 38 64 L 26 64 C 22 56 14 46 14 31 C 14 14 19 0 32 0 Z", 0xF6E7D2),
        fill("M 32 0 C 37 0 39 14 39 31 C 39 46 36 56 34.5 64 L 29.5 64 C 28 56 25 46 25 31 C 25 14 27 0 32 0 Z", 0xD9773F),
        fill("M 25 78 L 39 78 L 37.5 90 C 35 92 29 92 26.5 90 Z", 0x8B6A4C),
    ]
}

// ------------------------------------------------------------------ Forest

/// A sitting fox: 100 wide, 114 high.
fn fox() -> Art {
    let (red, cream, dark) = (0xE07B39, 0xFBEBD6, 0x4A2A1D);
    vec![
        fill("M 62 110 C 100 116 118 88 102 58 C 96 78 82 80 70 92 Z", red),
        fill("M 102 58 C 110 74 109 88 101 98 C 98 92 92 88 88 80 C 94 74 99 68 102 58 Z", cream),
        fill("M 28 110 C 22 84 34 60 50 54 C 66 60 78 84 72 110 Z", red),
        fill("M 38 64 C 46 70 54 70 62 64 C 64 84 57 98 50 103 C 43 98 36 84 38 64 Z", cream),
        ellipse(41.0, 109.0, 9.0, 5.0, dark, 1.0),
        ellipse(59.0, 109.0, 9.0, 5.0, dark, 1.0),
        fill("M 50 66 C 36 61 21 47 19 36 L 17 4 L 36 19 C 44 16.5 56 16.5 64 19 L 83 4 L 81 36 C 79 47 64 61 50 66 Z", red),
        fill("M 21 13 L 32 22 L 23 29 Z", dark),
        fill("M 79 13 L 68 22 L 77 29 Z", dark),
        fill("M 19 36 C 32 35 43 43 48 55 L 50 66 C 36 61 21 47 19 36 Z", cream),
        fill("M 81 36 C 68 35 57 43 52 55 L 50 66 C 64 61 79 47 81 36 Z", cream),
        ellipse(36.0, 37.0, 3.2, 4.0, dark, 1.0),
        ellipse(64.0, 37.0, 3.2, 4.0, dark, 1.0),
        ellipse(37.0, 35.6, 1.1, 1.3, 0xFFFFFF, 1.0),
        ellipse(65.0, 35.6, 1.1, 1.3, 0xFFFFFF, 1.0),
        ellipse(50.0, 63.0, 4.4, 3.4, dark, 1.0),
    ]
}

fn fireflies(n: u32, w: f32, h: f32, seed: u32) -> Art {
    stars(n, w, h, seed).iter().enumerate().map(|(i, s)| s.middle(i).0).flat_map(|(x, y)| [ellipse(x, y, 5.0, 5.0, 0xF7DC7A, 0.15), ellipse(x, y, 1.7, 1.7, 0xF7DC7A, 0.95)]).collect()
}

const FIR: (u32, u32) = (0x2F6B4A, 0x25583C);
const FIR_FAR: (u32, u32) = (0x214B36, 0x1C4130);

fn wood(trees: &[(f32, f32, f32, bool)]) -> Art {
    let (near, far) = (fir(FIR.0, FIR.1), fir(FIR_FAR.0, FIR_FAR.1));
    trees.iter().flat_map(|&(x, y, k, is_far)| put(if is_far { &far } else { &near }, (x, y), k, false)).collect()
}

// ------------------------------------------------------------------ Ocean

/// 168 wide, from the spout at 0 to 100.
fn whale() -> Art {
    let (blue, pale, ink) = (0x3C86B0, 0xD8EDF3, 0x143B54);
    vec![
        line("M 58 20 C 58 8 50 2 40 6", 0x7CC7D1, 3.0),
        line("M 58 20 C 58 8 66 2 76 6", 0x7CC7D1, 3.0),
        ellipse(36.0, 13.0, 2.0, 2.6, 0x7CC7D1, 1.0),
        ellipse(80.0, 13.0, 2.0, 2.6, 0x7CC7D1, 1.0),
        fill("M 4 60 C 6 36 32 22 64 24 C 94 26 110 44 123 45 C 133 45 138 36 134 24 C 142 24 148 28 150 35 C 154 28 162 25 169 27 C 165 42 153 52 142 58 C 128 84 96 94 62 93 C 28 93 4 82 4 60 Z", blue),
        fill("M 5 66 C 30 80 74 82 122 74 C 106 88 84 93.5 62 93 C 30 93 8 83 5 66 Z", pale),
        fill("M 60 72 C 63 87 74 98 90 100 C 89 88 83 78 76 71 Z", 0x2C6C93),
        ellipse(30.0, 58.0, 3.0, 3.6, ink, 1.0),
        ellipse(31.0, 56.8, 1.0, 1.2, 0xFFFFFF, 1.0),
        line("M 12 68 C 17 73 25 74 32 71", ink, 1.8),
    ]
}

/// 70 wide, 80 high.
fn boat() -> Art {
    vec![
        line("M 36 2 L 36 62", 0x7A5A41, 2.2),
        fill("M 33 4 L 33 55 L 5 55 C 18 42 28 24 33 4 Z", 0xFFFFFF),
        fill("M 39 10 C 46 28 54 42 65 55 L 39 55 Z", 0xF2B263),
        fill("M 0 61 L 70 61 C 66 74 58 79 48 79 L 20 79 C 9 79 4 72 0 61 Z", 0xD8583F),
        filled(vec![(1.6, 65.0), (68.4, 65.0), (67.0, 69.0), (3.6, 69.0)], 0xFFFFFF, 1.0),
    ]
}

/// 60 wide, 112 high, on its rocks.
fn lighthouse() -> Art {
    let half = |y: f32| 8.0 + (y - 26.0) * 0.075;
    let band = |a: f32, b: f32, hex: u32| filled(vec![(30.0 - half(a), a), (30.0 + half(a), a), (30.0 + half(b), b), (30.0 - half(b), b)], hex, 1.0);
    vec![
        fill("M 24 18 L -34 6 L -34 30 Z", 0xF7D06A).faded(0.35),
        fill("M 36 18 L 94 6 L 94 30 Z", 0xF7D06A).faded(0.35),
        band(26.0, 104.0, 0xFFFFFF),
        band(38.0, 54.0, 0xD8583F),
        band(70.0, 86.0, 0xD8583F),
        filled(vec![(19.0, 23.0), (41.0, 23.0), (41.0, 27.0), (19.0, 27.0)], 0x34566B, 1.0),
        filled(vec![(24.0, 12.0), (36.0, 12.0), (36.0, 23.0), (24.0, 23.0)], 0xF7D06A, 1.0),
        fill("M 21 12 L 30 3 L 39 12 Z", 0xD8583F),
        fill("M -2 112 C 2 100 12 98 20 100 C 28 95 40 96 46 101 C 56 99 62 104 64 112 Z", 0x6F8790),
    ]
}

/// Water in a card: `w` wide, 26 high, its top at 0. It runs out at both ends.
fn water(w: f32) -> Art {
    [(0xA9DDE2, 0.0, 0.0), (0x7CC7D1, 8.0, 1.7), (0x4FAEBD, 16.0, 3.4)]
        .map(|(hex, y, phase)| {
            let n = (w / 4.0) as i32;
            let top = (0..=n).map(|i| i as f32 * w / n as f32).map(|x| {
                let shore = (x / w * std::f32::consts::PI).sin().max(0.0).powf(0.45);
                (x, 27.0 - (24.0 - y - 2.6 * (x / 11.0 + phase).sin()) * shore)
            });
            filled(top.collect(), hex, 1.0)
        })
        .to_vec()
}

pub(super) fn scenes(decor: Decor, spot: Spot) -> Vec<Scene> {
    use Side::{Left, Middle, Right, Tiled};
    const BIRD: u32 = 0x4C6277;
    const GULL: u32 = 0x3F6E80;
    match (decor, spot) {
        (Decor::Mountains, Spot::Hero) => vec![scene((130.0, 172.0), Right, join(vec![put(&balloon(), (40.0, 26.0), 1.15, false), vec![bird(18.0, 60.0, 0.8, BIRD), bird(34.0, 78.0, 0.6, BIRD), bird(10.0, 88.0, 0.55, BIRD)]]))],
        (Decor::Mountains, Spot::Corner) => vec![scene((230.0, 80.0), Middle, join(vec![disc(196.0, 20.0, 12.0, 0xF3B65E), peaks()]))],
        (Decor::Mountains, Spot::Strip) => vec![scene((130.0, 64.0), Left, vec![bird(60.0, 12.0, 0.7, BIRD), bird(80.0, 20.0, 0.5, BIRD)]), scene((120.0, 64.0), Right, disc(40.0, 20.0, 11.0, 0xF3B65E))],
        (Decor::Mountains, Spot::Side) => vec![scene(
            (236.0, 186.0),
            Middle,
            join(vec![disc(190.0, 44.0, 17.0, 0xF3B65E), put(&peaks(), (4.0, 92.0), 1.0, false), put(&balloon(), (34.0, 14.0), 0.8, false), vec![bird(122.0, 46.0, 0.8, BIRD), bird(142.0, 62.0, 0.6, BIRD)]]),
        )],
        (Decor::Forest, Spot::Hero) => vec![scene((130.0, 172.0), Right, join(vec![fireflies(8, 130.0, 80.0, 8), put(&fox(), (14.0, 60.0), 0.96, false)]))],
        (Decor::Forest, Spot::Corner) => vec![scene(
            (230.0, 80.0),
            Middle,
            join(vec![wood(&[(20.0, 80.0, 0.7, true), (62.0, 80.0, 0.9, true), (104.0, 80.0, 0.75, true), (150.0, 80.0, 0.95, true), (200.0, 80.0, 0.8, true), (40.0, 81.0, 0.62, false), (84.0, 81.0, 0.72, false), (128.0, 81.0, 0.6, false), (174.0, 81.0, 0.74, false), (214.0, 81.0, 0.56, false)]), fireflies(6, 230.0, 60.0, 5)]),
        )],
        (Decor::Forest, Spot::Strip) => vec![scene(
            (380.0, 64.0),
            Tiled,
            join(vec![wood(&[(24.0, 60.0, 0.62, true), (66.0, 60.0, 0.76, true), (96.0, 60.0, 0.56, true), (152.0, 60.0, 0.7, true), (208.0, 60.0, 0.8, true), (244.0, 60.0, 0.6, true), (300.0, 60.0, 0.74, true), (346.0, 60.0, 0.6, true), (44.0, 63.0, 0.58, false), (122.0, 63.0, 0.66, false), (180.0, 63.0, 0.52, false), (270.0, 63.0, 0.64, false), (324.0, 63.0, 0.54, false)]), fireflies(7, 380.0, 46.0, 4)]),
        )],
        (Decor::Forest, Spot::Side) => vec![scene(
            (236.0, 186.0),
            Middle,
            join(vec![
                put(&sweet::moon(), (178.0, 0.0), 0.42, false),
                wood(&[(28.0, 176.0, 1.35, true), (66.0, 174.0, 1.65, true), (112.0, 176.0, 1.3, true), (206.0, 176.0, 1.5, true), (16.0, 182.0, 1.05, false), (90.0, 182.0, 1.15, false), (222.0, 182.0, 1.0, false)]),
                put(&fox(), (118.0, 94.0), 0.8, false),
                fireflies(9, 236.0, 130.0, 12),
            ]),
        )],
        (Decor::Ocean, Spot::Hero) => vec![scene((140.0, 172.0), Right, join(vec![vec![bird(30.0, 26.0, 0.9, GULL), bird(58.0, 42.0, 0.65, GULL), bird(104.0, 22.0, 0.7, GULL)], put(&whale(), (4.0, 70.0), 0.79, false), put(&water(140.0), (0.0, 146.0), 1.0, false)]))],
        (Decor::Ocean, Spot::Corner) => vec![scene((230.0, 82.0), Right, join(vec![put(&boat(), (36.0, 14.0), 0.72, false), put(&lighthouse(), (150.0, 2.0), 0.64, false), put(&water(230.0), (0.0, 60.0), 0.999, false)]))],
        (Decor::Ocean, Spot::Strip) => vec![scene((160.0, 64.0), Left, vec![bird(70.0, 14.0, 0.8, GULL), bird(96.0, 24.0, 0.55, GULL)]), scene((250.0, 64.0), Right, join(vec![put(&boat(), (60.0, 4.0), 0.6, false), bird_list(&[(150.0, 18.0, 0.6)], GULL)]))],
        (Decor::Ocean, Spot::Side) => vec![scene(
            (236.0, 186.0),
            Middle,
            join(vec![disc(52.0, 40.0, 17.0, 0xF7C25E), bird_list(&[(104.0, 40.0, 0.9), (128.0, 56.0, 0.65)], GULL), put(&lighthouse(), (168.0, 48.0), 1.08, false), put(&whale(), (8.0, 84.0), 0.92, false)]),
        )],
        _ => Vec::new(),
    }
}

fn bird_list(birds: &[(f32, f32, f32)], hex: u32) -> Art {
    birds.iter().map(|&(x, y, k)| bird(x, y, k, hex)).collect()
}
