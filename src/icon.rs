//! The program icon: a T cut twice at 45 degrees, its upper left corner lit, on a dark rounded
//! square. `assets/icon/` holds it as PNGs (64 to 1024 px, for the Linux and
//! macOS packages) and a multi-size `.ico` (the exe's resource, see `build.rs`); regenerate
//! them with
//! `cargo test --locked --lib icon::tests::write_assets -- --ignored`.

/// The window icon (title bar, taskbar, Alt+Tab), 64 px.
const PNG_64: &[u8] = include_bytes!("../assets/icon/tmop-64.png");

/// RGBA pixels of a square PNG, or `None` when it cannot be decoded.
fn decode(bytes: &[u8]) -> Option<(Vec<u8>, u32)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    (info.color_type == png::ColorType::Rgba && info.width == info.height).then(|| (buf[..info.buffer_size()].to_vec(), info.width))
}

/// The window icon for a viewport builder, decoded once.
pub fn window_icon() -> Option<std::sync::Arc<eframe::egui::IconData>> {
    static ICON: std::sync::OnceLock<Option<std::sync::Arc<eframe::egui::IconData>>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        let (rgba, size) = decode(PNG_64)?;
        Some(std::sync::Arc::new(eframe::egui::IconData { rgba, width: size, height: size }))
    })
    .clone()
}

#[cfg(test)]
mod art {
    //! Software rasteriser for the icon: 4 x 4 supersampled coverage of filled polygons and
    //! round-ended strokes, composited in order.

    type P = (f32, f32);
    const BODY: [u8; 3] = [0x0B, 0x0F, 0x1C];
    const RIM: [u8; 3] = [0x26, 0x30, 0x4A];
    const ACCENT: [u8; 3] = [0x56, 0xDC, 0xC4];
    const LIT: [u8; 3] = [0xE8, 0xED, 0xF7];

    /// The lit corner, the bar, the stem and the foot, on a grid of 256 units.
    const PARTS: [&[P]; 4] = [
        &[(48.0, 54.0), (78.0, 54.0), (48.0, 84.0)],
        &[(98.0, 54.0), (208.0, 54.0), (208.0, 102.0), (50.0, 102.0)],
        &[(104.0, 102.0), (152.0, 102.0), (152.0, 134.0), (104.0, 182.0)],
        &[(104.0, 204.0), (152.0, 156.0), (152.0, 204.0)],
    ];
    /// The same for sizes under 32 px: heavier, with wider cuts and edges on whole pixels at 16 px.
    const PARTS_SMALL: [&[P]; 4] = [
        &[(40.0, 48.0), (84.0, 48.0), (40.0, 92.0)],
        &[(112.0, 48.0), (216.0, 48.0), (216.0, 96.0), (64.0, 96.0)],
        &[(96.0, 96.0), (160.0, 96.0), (160.0, 128.0), (96.0, 192.0)],
        &[(104.0, 208.0), (160.0, 152.0), (160.0, 208.0)],
    ];

    enum Mark {
        /// Convex polygon.
        Fill(Vec<P>),
        /// Segments `width` px wide with round ends.
        Stroke(Vec<(P, P)>, f32),
        /// Rounded square inset by `inset`, corner radius `r` (all in px).
        Rounded(f32, f32),
    }

    fn inside(m: &Mark, size: f32, x: f32, y: f32) -> bool {
        match m {
            Mark::Fill(pts) => {
                let mut sign = 0.0_f32;
                for i in 0..pts.len() {
                    let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                    let c = (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
                    if c != 0.0 {
                        if sign != 0.0 && c.signum() != sign {
                            return false;
                        }
                        sign = c.signum();
                    }
                }
                true
            }
            Mark::Stroke(segs, w) => segs.iter().any(|&(a, b)| {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
                let (px, py) = (a.0 + t * dx - x, a.1 + t * dy - y);
                px * px + py * py <= w * w / 4.0
            }),
            Mark::Rounded(inset, r) => {
                let (lo, hi) = (inset + r, size - inset - r);
                let (cx, cy) = (x.clamp(lo, hi), y.clamp(lo, hi));
                (x - cx).powi(2) + (y - cy).powi(2) <= r * r
            }
        }
    }

    /// The icon at `size` px as RGBA.
    pub fn rgba(size: u32) -> Vec<u8> {
        rows(size, 0..size)
    }

    /// Rows `ys` of the icon at `size` px as RGBA, one after the other.
    pub fn rows(size: u32, ys: impl Iterator<Item = u32>) -> Vec<u8> {
        let s = size as f32;
        let small = size < 32;
        let k = s / 256.0;
        let mut marks: Vec<(Mark, [u8; 3])> = vec![
            (Mark::Rounded(0.0, s * 0.22), RIM),
            (Mark::Rounded((s / 64.0).max(1.0), s * 0.22 - (s / 64.0).max(1.0)), BODY),
        ];
        for (i, part) in if small { PARTS_SMALL } else { PARTS }.iter().enumerate() {
            let q: Vec<P> = part.iter().map(|&(x, y)| (x * k, y * k)).collect();
            let rgb = if i == 0 { LIT } else { ACCENT };
            if !small {
                // An outline with round joins softens the corners.
                marks.push((Mark::Stroke((0..q.len()).map(|i| (q[i], q[(i + 1) % q.len()])).collect(), 5.0 * k), rgb));
            }
            marks.push((Mark::Fill(q), rgb));
        }
        let mut out = Vec::new();
        for py in ys {
            for px in 0..size {
                // Premultiplied accumulation over the 16 samples.
                let mut acc = [0.0_f32; 4];
                for sy in 0..4 {
                    for sx in 0..4 {
                        let (x, y) = (px as f32 + (sx as f32 + 0.5) / 4.0, py as f32 + (sy as f32 + 0.5) / 4.0);
                        let mut c = [0.0_f32; 4];
                        for (m, rgb) in &marks {
                            if inside(m, s, x, y) {
                                c = [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, 1.0];
                            }
                        }
                        for k in 0..4 {
                            acc[k] += c[k] / 16.0;
                        }
                    }
                }
                let a = acc[3];
                out.extend(acc[..3].iter().map(|c| if a > 0.0 { (c / a * 255.0).round() as u8 } else { 0 }));
                out.push((a * 255.0).round() as u8);
            }
        }
        out
    }

    pub fn png(size: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut enc = png::Encoder::new(&mut bytes, size, size);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&rgba(size)).unwrap();
        w.finish().unwrap();
        bytes
    }

    /// A Windows .ico with one PNG-compressed image per size.
    pub fn ico(sizes: &[u32]) -> Vec<u8> {
        let images: Vec<Vec<u8>> = sizes.iter().map(|&s| png(s)).collect();
        let mut out = vec![0, 0, 1, 0];
        out.extend((sizes.len() as u16).to_le_bytes());
        let mut offset = 6 + 16 * sizes.len() as u32;
        for (&s, img) in sizes.iter().zip(&images) {
            let b = if s >= 256 { 0 } else { s as u8 };
            out.extend([b, b, 0, 0]);
            out.extend(1u16.to_le_bytes());
            out.extend(32u16.to_le_bytes());
            out.extend((img.len() as u32).to_le_bytes());
            out.extend(offset.to_le_bytes());
            offset += img.len() as u32;
        }
        for img in images {
            out.extend(img);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICO_SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

    /// The committed window icon decodes and matches the drawing.
    #[test]
    fn window_icon_matches_art() {
        let icon = window_icon().expect("icon decodes");
        assert_eq!((icon.width, icon.height), (64, 64));
        assert_eq!(icon.rgba, art::rgba(64), "assets/icon is stale: run the write_assets test");
    }

    /// The committed .ico is the drawing at every size.
    #[test]
    fn ico_matches_art() {
        // Compared by size and decoded pixels, so a different PNG encoder output still passes.
        let ico = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon/tmop.ico")).unwrap();
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]) as usize, ICO_SIZES.len(), "assets/icon is stale: run the write_assets test");
        for (i, &s) in ICO_SIZES.iter().enumerate() {
            let e = &ico[6 + 16 * i..6 + 16 * (i + 1)];
            let (len, at) = (u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize, u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize);
            let (rgba, size) = decode(&ico[at..at + len]).expect("ico image decodes");
            assert_eq!((size, rgba), (s, art::rgba(s)), "assets/icon is stale at {s} px: run the write_assets test");
        }
    }

    /// The committed standalone PNGs (Linux hicolor icons, the macOS .icns source) are the
    /// drawing at their size.
    #[test]
    fn pngs_match_art() {
        for s in PNG_SIZES {
            let path = format!("{}/assets/icon/tmop-{s}.png", env!("CARGO_MANIFEST_DIR"));
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}; run the write_assets test"));
            let (rgba, size) = decode(&bytes).expect("png decodes");
            assert_eq!(size, s, "{path} has the wrong size: run the write_assets test");
            // Every 8th row of the large ones keeps the debug-build test fast.
            let ys = (0..s).step_by(if s > 256 { 8 } else { 1 });
            let row = |y: u32| &rgba[(y * s * 4) as usize..((y + 1) * s * 4) as usize];
            let committed: Vec<u8> = ys.clone().flat_map(row).copied().collect();
            assert!(committed == art::rows(s, ys), "{path} is stale: run the write_assets test");
        }
    }

    /// Sizes written as `tmop-<size>.png`.
    const PNG_SIZES: [u32; 4] = [64, 256, 512, 1024];

    /// Writes `assets/icon/` from the drawing.
    #[test]
    #[ignore]
    fn write_assets() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon");
        std::fs::create_dir_all(&dir).unwrap();
        for s in PNG_SIZES {
            std::fs::write(dir.join(format!("tmop-{s}.png")), art::png(s)).unwrap();
        }
        std::fs::write(dir.join("tmop.ico"), art::ico(&ICO_SIZES)).unwrap();
    }
}
