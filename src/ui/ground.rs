//! What is painted behind text while the window background is see-through (#352, rules 106 to 108).
//!
//! Below 100 % *Background opacity* the desktop shows through the window's clear colour
//! ([`Palette::background`]). Text and translucent fills (table rows, buttons, small cards, soft
//! accents) are made for the theme's own background, so they get a *ground*: the theme's
//! background colour, painted under them before anything else.
//!
//! **Which colour** ([`Palette::ground`]): the flat colour the window is cleared with at 100 %,
//! fully opaque, so what stands on it looks as it does in an opaque window. A partly see-through
//! ground is not enough: TMOP's washes are light (a table row adds about 45 of 255 to a dark
//! background), and with one on top each built-in palette has a text colour that needs the whole
//! contrast it has at 100 % (`only_an_opaque_ground_is_enough`).
//!
//! **Where** ([`plates`]): decided from the shapes a frame drew, so a page cannot forget to ask.
//! Every text, icon and translucent fill with no opaque surface behind it gets one. The header,
//! the rail and the status bar are grounded as whole bars. The rest of the window, the space
//! between cards and around them, shows the desktop at the opacity asked for.

use super::theme::Palette;
use eframe::egui::epaint::{ClippedShape, RectShape};
use eframe::egui::layers::ShapeIdx;
use eframe::egui::{self, vec2, Color32, CornerRadius, LayerId, Mesh, Rect, Shape, Vec2};

/// Alpha of the wash of `text` a table is filled with.
pub const TABLE_WASH: f32 = 0.03;
/// How far a ground reaches around bare text and icons, and its rounding.
const TEXT_PAD: Vec2 = vec2(10.0, 6.0);
const TEXT_RADIUS: u8 = 6;
/// Grounds of text this near to each other or to a bar are joined: a title and its subtitle, a
/// row of tabs, rather than a patch per word.
const JOIN: f32 = 14.0;
/// The border of a translucent fill is drawn this far outside it.
const BORDER: f32 = 1.0;
/// A line, circle, path or picture up to this size (points) is an icon, grounded like text.
/// Larger ones (graphs, rules across the page) are not text and stay as they are.
const ICON_MAX: f32 = 40.0;
/// An opaque fill narrower or lower than this is not taken for a surface text stands on.
const SURFACE_MIN: f32 = 12.0;
/// A glyph may reach this far over the edge of its surface.
const SLACK: f32 = 1.5;

impl Palette {
    /// The flat colour of the window's background: what it is cleared with at 100 %.
    pub fn ground_color(&self) -> Color32 {
        let c = self.backdrop.map_or(self.body, |[_, _, edge]| edge);
        Color32::from_rgb(c.r(), c.g(), c.b())
    }

    /// What a table row looks like: the table's wash over the background.
    pub fn table_row(&self) -> Color32 {
        over(self.raise(TABLE_WASH), self.ground_color())
    }

    /// The fill painted under text and translucent fills at a background `opacity` in percent;
    /// `None` at 100 %, where the background itself is that colour (rule 106).
    pub fn ground(&self, opacity: u32) -> Option<Color32> {
        (opacity < 100).then(|| self.ground_color())
    }

    /// Fill of dialogs, menus, tooltips and toasts. Glass that lets a little of the page show
    /// through; while the window is see-through that little could be the desktop, so then it is
    /// the same glass over the theme's background, opaque.
    pub fn window_fill(&self, opacity: u32) -> Color32 {
        let glass = super::theme::with_alpha(super::theme::mix(self.body, self.card, 0.6), 0.95);
        match self.ground(opacity) {
            Some(ground) => over(glass, ground),
            None => glass,
        }
    }
}

/// `top` painted over the opaque `under`, blended as egui does (premultiplied, gamma space).
pub fn over(top: Color32, under: Color32) -> Color32 {
    let rest = 1.0 - top.a() as f32 / 255.0;
    let m = |t: u8, u: u8| (t as f32 + u as f32 * rest).round().min(255.0) as u8;
    Color32::from_rgb(m(top.r(), under.r()), m(top.g(), under.g()), m(top.b(), under.b()))
}

/// A place that gets a ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    pub rect: Rect,
    pub radius: CornerRadius,
}

/// Where the `shapes` of a frame (in drawing order) need a ground outside the `bars`, which have
/// one already (rule 107):
/// - under a translucent fill, its shape with the border around it;
/// - under text and icons, their rectangle and a margin; near ones are joined ([`JOIN`]).
///
/// Neither where an opaque fill drawn before, or the ground of a fill, is behind it already.
pub fn plates<'a>(shapes: impl IntoIterator<Item = &'a ClippedShape>, bars: &[Rect]) -> Vec<Plate> {
    let mut found = Found { solid: bars.to_vec(), ..Default::default() };
    for s in shapes {
        found.look(&s.shape, s.clip_rect);
    }
    let mut out = found.fills;
    let texts = found.texts.into_iter().map(|r| to_bars(r, bars)).collect();
    out.extend(join(texts).into_iter().map(|rect| Plate { rect, radius: CornerRadius::same(TEXT_RADIUS) }));
    out
}

#[derive(Default)]
struct Found {
    /// Opaque so far: the bars, opaque fills, and the grounds of the translucent ones.
    solid: Vec<Rect>,
    fills: Vec<Plate>,
    texts: Vec<Rect>,
}

impl Found {
    /// Whether an opaque surface is behind all of `r`. The last ones drawn are the likeliest.
    fn covered(&self, r: Rect) -> bool {
        let r = r.shrink2(vec2(SLACK.min(r.width() / 2.0), SLACK.min(r.height() / 2.0)));
        self.solid.iter().rev().any(|s| s.contains_rect(r))
    }

    fn look(&mut self, shape: &Shape, clip: Rect) {
        let bounds = |r: Rect| Some(r.intersect(clip)).filter(|r| r.is_positive());
        match shape {
            Shape::Vec(list) => list.iter().for_each(|s| self.look(s, clip)),
            // A shadow, or no fill (a border).
            Shape::Rect(r) if r.brush.is_none() && (r.blur_width > 0.0 || r.fill.a() == 0) => {}
            Shape::Rect(r) if r.brush.is_none() => {
                let Some(b) = bounds(r.rect) else { return };
                if r.fill.a() < 255 {
                    if self.covered(b) {
                        return;
                    }
                    self.fills.push(Plate { rect: b.expand(BORDER), radius: r.corner_radius + CornerRadius::same(BORDER as u8) });
                } else if b.width() < SURFACE_MIN || b.height() < SURFACE_MIN {
                    return;
                }
                self.solid.push(b);
            }
            // Blank text has no glyphs, and epaint then gives an infinite rectangle.
            Shape::Text(_) => self.text(Some(shape.visual_bounding_rect()).filter(|r| r.is_finite()).and_then(bounds)),
            _ => self.text(bounds(shape.visual_bounding_rect()).filter(|b| b.width() <= ICON_MAX && b.height() <= ICON_MAX)),
        }
    }

    fn text(&mut self, r: Option<Rect>) {
        if let Some(r) = r.filter(|r| !self.covered(*r)) {
            self.texts.push(r.expand2(TEXT_PAD));
        }
    }
}

/// `r` carried on under each bar it is near to, far enough to hide its rounded corners there.
fn to_bars(r: Rect, bars: &[Rect]) -> Rect {
    let mut out = r;
    for bar in bars {
        for along in [vec2(1.0, 0.0), vec2(0.0, 1.0)] {
            if r.expand2(along * JOIN).intersects(*bar) {
                out = out.union(r.expand2(along * (JOIN + TEXT_RADIUS as f32)).intersect(*bar));
            }
        }
    }
    out
}

/// Replaces rectangles nearer than [`JOIN`] by the one around them, until none are.
fn join(rects: Vec<Rect>) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::new();
    for mut r in rects {
        while let Some(i) = out.iter().position(|o| o.expand(JOIN).intersects(r)) {
            r = r.union(out.swap_remove(i));
        }
        out.push(r);
    }
    out
}

/// The parts of `window` around the `page`: header, status bar and rail.
pub fn bars(window: Rect, page: Rect) -> [Rect; 3] {
    [
        Rect::from_min_max(window.min, egui::pos2(window.right(), page.top())),
        Rect::from_min_max(egui::pos2(window.left(), page.bottom()), window.max),
        Rect::from_min_max(egui::pos2(window.left(), page.top()), egui::pos2(page.left(), page.bottom())),
    ]
}

/// The ground of one frame: [`Ground::begin`] before anything is drawn keeps the place at the
/// bottom, [`Ground::finish`] paints it there once the page is known.
pub struct Ground {
    color: Color32,
    slot: ShapeIdx,
}

impl Ground {
    /// `None` at 100 %: nothing is added to the frame then.
    pub fn begin(ctx: &egui::Context, pal: &Palette, opacity: u32) -> Option<Self> {
        let color = pal.ground(opacity)?;
        Some(Self { color, slot: ctx.layer_painter(LayerId::background()).add(Shape::Noop) })
    }

    pub fn finish(self, ctx: &egui::Context, page: Rect) {
        let window = ctx.content_rect();
        let bars = bars(window, page);
        ctx.graphics_mut(|g| {
            let list = g.entry(LayerId::background());
            // The bars as a mesh: rectangles would show a seam where they meet.
            let mut mesh = Mesh::default();
            for bar in bars {
                mesh.add_colored_rect(bar, self.color);
            }
            let mut out = vec![Shape::mesh(mesh)];
            out.extend(plates(list.all_entries(), &bars).into_iter().map(|p| RectShape::filled(p.rect, p.radius, self.color).into()));
            list.set(self.slot, window, Shape::Vec(out));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{self, contrast};
    use eframe::egui::{pos2, Align2, Stroke, StrokeKind};

    /// Least contrast of normal text, accents and status colours (WCAG AA), and of muted text.
    const NORMAL: f32 = 4.5;
    const MUTED: f32 = 3.0;
    const OPACITIES: [u32; 6] = [30, 45, 60, 80, 95, 99];
    const WALLPAPERS: [Color32; 2] = [Color32::WHITE, Color32::BLACK];

    /// Every colour text is drawn in on the page or on a translucent fill, with the least
    /// contrast it needs.
    fn text_colors(pal: &Palette) -> Vec<(&'static str, Color32, f32)> {
        let st = theme::status(pal);
        vec![
            ("text", pal.text, NORMAL),
            ("table text", pal.text_table(), NORMAL),
            ("code", pal.text_code(), NORMAL),
            ("dim", pal.text_dim, MUTED),
            ("rail", pal.text_rail(), MUTED),
            ("faint", pal.text_faint, MUTED),
            ("accent", pal.accent, NORMAL),
            ("ok", pal.ok, NORMAL),
            ("warn", pal.warn, NORMAL),
            ("status ok", st.ok, NORMAL),
            ("status warn", st.warn, NORMAL),
            ("danger", st.danger, NORMAL),
            ("danger text", st.danger_text, NORMAL),
            ("info", st.info, NORMAL),
            ("yellow", st.yellow, NORMAL),
        ]
    }

    /// The surfaces without an opaque fill of their own that text stands on: what is painted
    /// there over the background.
    fn surfaces(pal: &Palette) -> Vec<(&'static str, Vec<Color32>)> {
        let table = pal.raise(TABLE_WASH);
        vec![
            ("page", vec![]),
            ("table row", vec![table]),
            ("selected row", vec![table, pal.selected_row()]),
            ("hottest cell", vec![table, pal.heat_wash(1.0)]),
            ("side card", vec![pal.raise(0.04)]),
            ("button", vec![pal.raise(0.06)]),
            ("hovered button", vec![pal.raise(0.10)]),
            ("danger button", vec![theme::with_alpha(theme::status(pal).danger, 0.16)]),
        ]
    }

    /// What is behind text on `washes` in a window at `opacity` percent over `wallpaper`, with
    /// `ground` painted first (or none).
    fn behind(pal: &Palette, opacity: u32, ground: Option<Color32>, washes: &[Color32], wallpaper: Color32) -> Color32 {
        let c = pal.background(opacity, false).clear.map(|v| (v * 255.0).round() as u8);
        let clear = Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3]);
        [Some(clear), ground].into_iter().flatten().chain(washes.iter().copied()).fold(wallpaper, |under, top| over(top, under))
    }

    /// Rule 106: at every opacity, over a white and a black desktop, every text colour of every
    /// built-in palette has 4.5:1 (muted text 3:1) against what is behind it. Where the palette
    /// has less at 100 %, it has no less than that.
    #[test]
    fn text_is_readable_at_every_opacity() {
        for p in crate::palette::built_in() {
            let pal = p.palette;
            for (surface, washes) in surfaces(&pal) {
                let opaque = behind(&pal, 100, pal.ground(100), &washes, Color32::WHITE);
                for (name, color, least) in text_colors(&pal) {
                    let need = least.min(contrast(color, opaque));
                    for opacity in OPACITIES {
                        for wallpaper in WALLPAPERS {
                            let c = contrast(color, behind(&pal, opacity, pal.ground(opacity), &washes, wallpaper));
                            assert!(c >= need, "{}: {name} on {surface} at {opacity} % over {wallpaper:?} is {c:.2}:1, needs {need:.2}", p.id);
                        }
                    }
                }
            }
            // On an accent fill, which is opaque itself.
            for (color, fill) in [(pal.on_selection(), pal.selection), (theme::ON_DANGER, theme::DANGER_FILL)] {
                for wallpaper in WALLPAPERS {
                    assert_eq!(contrast(color, behind(&pal, 30, pal.ground(30), &[fill], wallpaper)), contrast(color, fill), "{}", p.id);
                }
            }
        }
    }

    /// Why the ground is opaque: already at 95 % each built-in palette has a text colour that
    /// falls short of the rule on some surface.
    #[test]
    fn only_an_opaque_ground_is_enough() {
        for p in crate::palette::built_in() {
            let pal = p.palette;
            let g = pal.ground_color();
            let thin = Color32::from_rgba_unmultiplied(g.r(), g.g(), g.b(), 242);
            let short = surfaces(&pal).iter().any(|(_, washes)| {
                let opaque = behind(&pal, 100, None, washes, Color32::WHITE);
                text_colors(&pal).iter().any(|(_, color, least)| {
                    let need = least.min(contrast(*color, opaque));
                    WALLPAPERS.iter().any(|w| contrast(*color, behind(&pal, 30, Some(thin), washes, *w)) < need)
                })
            });
            assert!(short, "{}: a 95 % ground would do", p.id);
        }
    }

    /// Rule 108: at 100 % there is no ground, no shape is added to the frame, and dialogs and
    /// menus keep their fill; below, that fill is opaque and what it was over the theme's
    /// background.
    #[test]
    fn nothing_changes_at_100() {
        for p in crate::palette::built_in() {
            let pal = p.palette;
            assert_eq!(pal.ground(100), None);
            let glass = theme::with_alpha(theme::mix(pal.body, pal.card, 0.6), 0.95);
            assert_eq!(pal.window_fill(100), glass, "{}", p.id);
            assert_eq!(pal.window_fill(99), over(glass, pal.ground_color()), "{}", p.id);
            assert_eq!(pal.window_fill(30).a(), 255, "{}", p.id);
            assert_eq!(behind(&pal, 100, None, &[], Color32::WHITE), pal.ground_color(), "{}: the ground is the background at 100 %", p.id);
        }
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            assert!(Ground::begin(ui.ctx(), &theme::DARK, 100).is_none());
            assert!(ui.ctx().graphics(|g| g.get(LayerId::background()).is_none_or(|l| l.is_empty())));
        });
        out.textures_delta.clear();
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(x, y), vec2(w, h))
    }

    fn fill(r: Rect, c: Color32) -> Shape {
        Shape::rect_filled(r, 6.0, c)
    }

    /// The plates of `shapes`, drawn unclipped with no bars.
    fn plates_of(shapes: Vec<Shape>) -> Vec<Plate> {
        let all: Vec<ClippedShape> = shapes.into_iter().map(|shape| ClippedShape::new(Rect::EVERYTHING, shape)).collect();
        plates(&all, &[])
    }

    /// Runs `f` with a painter and returns the shapes it drew.
    fn drawn(f: impl Fn(&egui::Painter)) -> Vec<ClippedShape> {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect(0.0, 0.0, 800.0, 600.0)), ..Default::default() }, |ui| f(ui.painter()));
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        shapes
    }

    fn write(p: &egui::Painter, x: f32, y: f32, s: &str) {
        p.text(pos2(x, y), Align2::LEFT_TOP, s, theme::ui(13.0), theme::DARK.text_faint);
    }

    #[test]
    fn bare_text_gets_a_ground_and_text_on_a_card_none() {
        let pal = theme::DARK;
        let bare = plates(&drawn(|p| write(p, 100.0, 100.0, "live, 312 processes")), &[]);
        assert_eq!(bare.len(), 1);
        assert!(bare[0].rect.contains_rect(rect(100.0, 102.0, 100.0, 10.0)), "{bare:?}");
        let card = |p: &egui::Painter| crate::ui::widgets::card(p, rect(80.0, 80.0, 300.0, 60.0), &pal);
        assert_eq!(plates(&drawn(|p| (card(p), write(p, 100.0, 100.0, "on a card")).1), &[]), []);
        // A card drawn over the text later is not behind it.
        assert_eq!(plates(&drawn(|p| (write(p, 100.0, 100.0, "under a card"), card(p)).1), &[]).len(), 1);
        // Text that runs out of its card is not covered by it.
        assert_eq!(plates(&drawn(|p| (card(p), write(p, 340.0, 100.0, "longer than what is left of the card")).1), &[]).len(), 1);
    }

    /// Blank text (the Flight Recorder's title block has one) is nothing to read.
    #[test]
    fn blank_text_gets_no_ground() {
        for blank in ["", " "] {
            assert_eq!(plates(&drawn(|p| write(p, 100.0, 100.0, blank)), &[]), [], "{blank:?}");
        }
    }

    #[test]
    fn a_translucent_fill_gets_its_own_shape_as_ground() {
        let (r, wash) = (rect(100.0, 100.0, 200.0, 40.0), theme::DARK.raise(0.06));
        let one = plates_of(vec![fill(r, wash), fill(r.shrink(8.0), wash)]);
        assert_eq!(one, [Plate { rect: r.expand(1.0), radius: CornerRadius::same(7) }], "the wash inside it stands on the same ground");
        // The text of a button stands on the button's ground.
        let text = drawn(|p| (p.rect_filled(r, 6.0, wash), write(p, 120.0, 110.0, "Refresh")).1);
        assert_eq!(plates(&text, &[]).len(), 1);
        assert_eq!(plates_of(vec![fill(r, Color32::BLACK), fill(r, wash)]), [], "on a card");
        // Neither a shadow nor a border is a fill.
        let shadow = RectShape::filled(r, 6.0, Color32::from_black_alpha(90)).with_blur_width(20.0).into();
        let border = Shape::rect_stroke(r, 6.0, Stroke::new(1.0_f32, Color32::WHITE), StrokeKind::Outside);
        assert_eq!(plates_of(vec![shadow, border]), []);
    }

    #[test]
    fn only_what_the_clip_shows_gets_a_ground() {
        let shape = |clip| ClippedShape::new(clip, fill(rect(0.0, 0.0, 100.0, 100.0), theme::DARK.raise(0.03)));
        assert_eq!(plates(&[shape(rect(0.0, 0.0, 100.0, 40.0))], &[])[0].rect, rect(0.0, 0.0, 100.0, 40.0).expand(1.0));
        assert_eq!(plates(&[shape(rect(300.0, 0.0, 100.0, 40.0))], &[]), []);
    }

    #[test]
    fn icons_get_a_ground_and_graphs_none() {
        let line = |w: f32| Shape::line(vec![pos2(100.0, 100.0), pos2(100.0 + w, 110.0)], Stroke::new(1.0_f32, Color32::WHITE));
        assert_eq!(plates_of(vec![line(16.0)]).len(), 1);
        assert_eq!(plates_of(vec![line(200.0)]), []);
    }

    /// A title and its subtitle, or the tabs of a row, get one ground; what is far apart does not.
    #[test]
    fn near_text_is_joined() {
        let three = |gap: f32| join(vec![rect(0.0, 0.0, 50.0, 20.0), rect(100.0 + 2.0 * gap, 0.0, 50.0, 20.0), rect(50.0 + gap, 0.0, 50.0, 20.0)]);
        assert_eq!(three(JOIN - 1.0), [rect(0.0, 0.0, 150.0 + 2.0 * (JOIN - 1.0), 20.0)]);
        assert_eq!(three(JOIN + 1.0).len(), 3);
        // Near the rail (left) it goes on under it, and does not grow the other way.
        let rail = rect(0.0, 0.0, 84.0, 500.0);
        assert_eq!(to_bars(rect(90.0, 200.0, 50.0, 20.0), &[rail]), Rect::from_min_max(pos2(90.0 - JOIN - TEXT_RADIUS as f32, 200.0), pos2(140.0, 220.0)));
        assert_eq!(to_bars(rect(100.0, 200.0, 50.0, 20.0), &[rail]), rect(100.0, 200.0, 50.0, 20.0));
    }

    /// The whole way: in a frame drawn at 30 % the ground is the first thing painted, covers the
    /// bars whole and is behind the text, and the space between stays free.
    #[test]
    fn the_ground_is_painted_first() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        let window = rect(0.0, 0.0, 800.0, 600.0);
        let page = Rect::from_min_max(pos2(84.0, 64.0), pos2(800.0, 570.0));
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(window), ..Default::default() }, |ui| {
                let ground = Ground::begin(ui.ctx(), &theme::NORD, 30).expect("see-through");
                write(ui.painter(), 10.0, 20.0, "in the header");
                write(ui.painter(), 300.0, 200.0, "on the page");
                ground.finish(ui.ctx(), page);
            });
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        let Shape::Vec(ground) = &shapes[0].shape else { panic!("{:?}", shapes[0].shape) };
        let Shape::Mesh(bars) = &ground[0] else { panic!() };
        assert!(bars.vertices.iter().all(|v| v.color == theme::NORD.body));
        let area = |r: Rect| r.width() * r.height();
        let covered: f32 = bars.vertices.chunks(4).map(|v| area(Rect::from_points(&[v[0].pos, v[1].pos, v[2].pos, v[3].pos]))).sum();
        assert_eq!(covered, area(window) - area(page), "header, rail and status bar, without overlap");
        assert_eq!(ground.len(), 2, "the header's text needs none of its own");
        let Shape::Rect(plate) = &ground[1] else { panic!() };
        assert_eq!(plate.fill, theme::NORD.body);
        assert!(plate.rect.contains(pos2(310.0, 207.0)) && area(plate.rect) < 5000.0, "{:?}", plate.rect);
    }
}

/// Rules 106 and 107 on generated input.
#[cfg(test)]
mod props {
    use super::*;
    use crate::ui::theme::{contrast, ROLES};
    use proptest::prelude::*;

    fn color() -> impl Strategy<Value = Color32> {
        any::<[u8; 4]>().prop_map(|[r, g, b, a]| crate::ui::theme::rgba_unmultiplied(r, g, b, if a < 128 { 255 } else { a }))
    }

    /// A user's palette: any colour in any role, some of them translucent.
    fn palette() -> impl Strategy<Value = Palette> {
        (any::<bool>(), proptest::collection::vec(color(), ROLES.len()), proptest::option::of(proptest::array::uniform3(color()))).prop_map(|(dark, colors, backdrop)| {
            let mut pal = Palette { dark, backdrop, ..crate::ui::theme::DARK };
            for (role, c) in ROLES.iter().zip(colors) {
                *pal.role_mut(role.key()).expect("role") = c;
            }
            pal
        })
    }

    fn place() -> impl Strategy<Value = Rect> {
        (0.0f32..700.0, 0.0f32..500.0, 1.0f32..300.0, 1.0f32..200.0).prop_map(|(x, y, w, h)| Rect::from_min_size(egui::pos2(x, y), vec2(w, h)))
    }

    proptest! {
        #![proptest_config(crate::metrics::props::config(256))]

        /// Rule 106 for any palette: with the ground, what is behind text at any opacity and over
        /// any wallpaper is exactly what is behind it at 100 %, so no text is less readable (the
        /// margin is 0), whatever translucent fills are in between.
        #[test]
        fn any_palette_looks_as_at_100(pal in palette(), opacity in 0u32..100, wallpaper in any::<[u8; 3]>(), washes in proptest::collection::vec(color(), 0..4)) {
            let clear = |o: u32| { let c = pal.background(o, false).clear.map(|v| (v * 255.0).round() as u8); Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3]) };
            let paint = |under: Color32| washes.iter().fold(under, |u, w| over(*w, u));
            let wallpaper = Color32::from_rgb(wallpaper[0], wallpaper[1], wallpaper[2]);
            let see_through = paint(over(pal.ground(opacity).expect("below 100 %"), over(clear(opacity), wallpaper)));
            let opaque = paint(over(clear(100), wallpaper));
            prop_assert_eq!(see_through, opaque);
            prop_assert_eq!(contrast(pal.text_faint, see_through), contrast(pal.text_faint, opaque));
            prop_assert_eq!(pal.window_fill(opacity).a(), 255);
            prop_assert_eq!(pal.ground(100), None);
        }

        /// Rule 107: whatever is drawn in whatever order, an opaque surface is behind every icon
        /// and every translucent fill: one drawn before it, or a ground.
        #[test]
        fn nothing_translucent_is_left_without_a_ground(drawn in proptest::collection::vec((place(), 0u8..3), 0..30)) {
            let shapes: Vec<ClippedShape> = drawn.iter().map(|(r, kind)| {
                let shape = match kind {
                    0 => Shape::rect_filled(*r, 0.0, Color32::from_rgb(9, 9, 9)),
                    1 => Shape::rect_filled(*r, 0.0, Color32::from_black_alpha(20)),
                    _ => Shape::circle_filled(r.min, 6.0, Color32::WHITE),
                };
                ClippedShape::new(Rect::EVERYTHING, shape)
            }).collect();
            let plates = plates(&shapes, &[]);
            for (i, (r, kind)) in drawn.iter().enumerate() {
                let need = match kind {
                    0 => continue,
                    1 => *r,
                    _ => Rect::from_center_size(r.min, vec2(12.0, 12.0)),
                };
                let need = need.shrink2(vec2(SLACK.min(need.width() / 2.0), SLACK.min(need.height() / 2.0)));
                let before = drawn[..i].iter().any(|(r, kind)| *kind == 0 && r.contains_rect(need));
                prop_assert!(before || plates.iter().any(|p| p.rect.contains_rect(need)), "{r:?} of kind {kind}");
            }
        }
    }
}
