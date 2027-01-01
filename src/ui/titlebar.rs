//! TMOP's own window frame, on Windows and for Wayland compositors that draw no title bar (GNOME;
//! see [`crate::platform::desktop::own_title_bar`]): the header doubles as the title bar (drag to
//! move, double-click to maximize), window buttons sit at its right end, and the window edges
//! resize it. Elsewhere the window manager's decorations are used and none of this is drawn.

use crate::tr;
use crate::i18n::Lang;
use crate::platform::snap;
use super::cut_icons;
use super::theme::Palette;
use super::widgets::Icon;
use eframe::egui::{self, pos2, vec2, Color32, Id, LayerId, Order, Pos2, Rect, ResizeDirection, Sense, Stroke, ViewportCommand};

/// Width of the band along each window edge that resizes the window.
pub const EDGE: f32 = 5.0;
/// How far a corner's diagonal resize reaches along the edges.
pub const CORNER: f32 = 14.0;
/// A window button (minimize, maximize, close), like the header's icon buttons.
const BUTTON: f32 = 40.0;
const BUTTON_GAP: f32 = 4.0;
/// The box of a window button's icon.
const GLYPH: f32 = 13.0;
/// Fill of the close button under the pointer: the same red in every palette, as window frames have
/// it. What has to be seen is the white cross on it, and that does not depend on the palette.
const CLOSE_HOVER: Color32 = Color32::from_rgb(0xD9, 0x3A, 0x4A);
const CLOSE_CROSS: Color32 = Color32::WHITE;

/// The window button under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowButton {
    Minimize,
    Maximize,
    Close,
}

/// Which resize `pos` starts in a window of `rect`: within `band` of an edge, diagonal within
/// `corner` of a corner. `None` inside or outside the window.
pub fn resize_direction(rect: Rect, pos: Pos2, band: f32, corner: f32) -> Option<ResizeDirection> {
    if !rect.contains(pos) {
        return None;
    }
    let near = |d: f32| (d < band, d < corner);
    let (l, lc) = near(pos.x - rect.left());
    let (r, rc) = near(rect.right() - pos.x);
    let (t, tc) = near(pos.y - rect.top());
    let (b, bc) = near(rect.bottom() - pos.y);
    use ResizeDirection::*;
    Some(match () {
        _ if (t && lc) || (l && tc) => NorthWest,
        _ if (t && rc) || (r && tc) => NorthEast,
        _ if (b && lc) || (l && bc) => SouthWest,
        _ if (b && rc) || (r && bc) => SouthEast,
        _ if t => North,
        _ if b => South,
        _ if l => West,
        _ if r => East,
        _ => return None,
    })
}

fn cursor(dir: ResizeDirection) -> egui::CursorIcon {
    use egui::CursorIcon as C;
    match dir {
        ResizeDirection::North => C::ResizeNorth,
        ResizeDirection::South => C::ResizeSouth,
        ResizeDirection::East => C::ResizeEast,
        ResizeDirection::West => C::ResizeWest,
        ResizeDirection::NorthEast => C::ResizeNorthEast,
        ResizeDirection::SouthEast => C::ResizeSouthEast,
        ResizeDirection::NorthWest => C::ResizeNorthWest,
        ResizeDirection::SouthWest => C::ResizeSouthWest,
    }
}

/// Maximized or fullscreen: no edges to resize or outline.
fn filled(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false))
}

/// Makes the empty part of `rect` (the header, the top of the rail) the title bar. Register it
/// before the controls in it so they stay on top of it.
pub fn drag_area(ui: &mut egui::Ui, rect: Rect) {
    let resp = ui.interact(rect, ui.scope_id().with("tmop-titlebar-drag"), Sense::click_and_drag());
    if resp.double_clicked() {
        let maximized = filled(ui.ctx());
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

/// The part of the maximize button at `rect` where Windows 11 offers its snap layouts, in pixels:
/// without the band along the window's edge, which resizes it.
fn snap_place(ctx: &egui::Context, rect: Rect) -> snap::Place {
    let band = if filled(ctx) { 0.0 } else { EDGE };
    let r = rect.intersect(ctx.content_rect().shrink(band)) * ctx.pixels_per_point();
    [r.left(), r.top(), r.right(), r.bottom()].map(|v| v.round() as i32)
}

/// Minimize, maximize (restore) and close at the right of the header, ending at `right` and
/// centred on `cy`, with a rule left of them. Returns the x left of the rule.
pub fn window_buttons(ui: &mut egui::Ui, right: f32, cy: f32, pal: &Palette, lang: Lang) -> f32 {
    let left = buttons(ui, right, cy, BUTTON, pal, lang);
    let rule = left - 10.0;
    ui.painter().line_segment([pos2(rule + 0.5, cy - 12.0), pos2(rule + 0.5, cy + 12.0)], Stroke::new(1.0_f32, pal.sidebar_rule));
    rule
}

/// The three buttons alone, `size` high and wide. Returns the x of the leftmost one's left edge.
pub fn buttons(ui: &mut egui::Ui, right: f32, cy: f32, size: f32, pal: &Palette, lang: Lang) -> f32 {
    let maximized = filled(ui.ctx());
    let order = [WindowButton::Minimize, WindowButton::Maximize, WindowButton::Close];
    let left = right - 3.0 * size - 2.0 * BUTTON_GAP;
    for (i, kind) in order.into_iter().enumerate() {
        let rect = Rect::from_min_size(pos2(left + i as f32 * (size + BUTTON_GAP), cy - size / 2.0), vec2(size, size));
        let resp = ui.interact(rect, Id::unique(("tmop-window-button", i)), Sense::click());
        let p = ui.painter();
        let hot = resp.hovered();
        let (color, lit) = match (kind, hot) {
            (WindowButton::Close, true) => {
                p.rect_filled(rect, 6.0, CLOSE_HOVER);
                (CLOSE_CROSS, CLOSE_CROSS)
            }
            (_, true) => {
                p.rect_filled(rect, 6.0, pal.raise(0.06));
                (pal.text, pal.text)
            }
            _ => (pal.text_faint, pal.text),
        };
        let icon = match kind {
            WindowButton::Minimize => Icon::Minimize,
            WindowButton::Maximize if maximized => Icon::Restore,
            WindowButton::Maximize => Icon::Maximize,
            WindowButton::Close => Icon::Close,
        };
        cut_icons::draw(p, Rect::from_center_size(rect.center(), vec2(GLYPH, GLYPH)), icon, color, lit);
        let tip = match kind {
            WindowButton::Minimize => tr!(lang, window_minimize),
            WindowButton::Maximize if maximized => tr!(lang, window_restore),
            WindowButton::Maximize => tr!(lang, window_maximize),
            WindowButton::Close => tr!(lang, close),
        };
        // The snap layouts open where the hint would be, and say the same.
        let hint = kind != WindowButton::Maximize || !snap::installed();
        if kind == WindowButton::Maximize {
            snap::show_button(Some(snap_place(ui.ctx(), rect)));
        }
        let resp = if hint { resp.on_hover_text(tip) } else { resp };
        if resp.clicked() {
            ui.ctx().send_viewport_cmd(match kind {
                WindowButton::Minimize => ViewportCommand::Minimized(true),
                WindowButton::Maximize => ViewportCommand::Maximized(!maximized),
                WindowButton::Close => ViewportCommand::Close,
            });
        }
    }
    left
}

/// The window's edges: a 1 px outline (where the window has no frame of its own), and the resize
/// cursor and resize along them. Call it after the panels so its cursor wins.
pub fn frame(ctx: &egui::Context, pal: &Palette) {
    if filled(ctx) {
        return;
    }
    let screen = ctx.content_rect();
    // Windows outlines the window itself, on Windows 11 with round corners.
    if !cfg!(windows) {
        ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("tmop-window-edge"))).rect_stroke(screen.shrink(0.5), 0.0, Stroke::new(1.0_f32, pal.sidebar_rule), egui::StrokeKind::Outside);
    }
    let Some(dir) = ctx.input(|i| i.pointer.hover_pos()).and_then(|pos| resize_direction(screen, pos, EDGE, CORNER)) else { return };
    ctx.set_cursor_icon(cursor(dir));
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme;

    #[test]
    fn the_close_cross_is_seen() {
        assert!(theme::contrast(CLOSE_CROSS, CLOSE_HOVER) >= theme::MUTED_CONTRAST);
    }

    #[test]
    fn edges_and_corners_pick_the_resize() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let at = |x: f32, y: f32| resize_direction(r, pos2(x, y), EDGE, CORNER);
        use ResizeDirection::*;
        assert_eq!(at(400.0, 300.0), None, "inside");
        assert_eq!(at(400.0, 1.0), Some(North));
        assert_eq!(at(400.0, 599.0), Some(South));
        assert_eq!(at(0.0, 300.0), Some(West));
        assert_eq!(at(800.0, 300.0), Some(East));
        assert_eq!(at(1.0, 1.0), Some(NorthWest));
        assert_eq!(at(10.0, 2.0), Some(NorthWest), "along the top, still within the corner");
        assert_eq!(at(20.0, 2.0), Some(North));
        assert_eq!(at(798.0, 590.0), Some(SouthEast));
        assert_eq!(at(790.0, 2.0), Some(NorthEast));
        assert_eq!(at(2.0, 590.0), Some(SouthWest));
        assert_eq!(at(400.0, EDGE), None, "the band ends at EDGE");
        assert_eq!(at(-1.0, 300.0), None, "outside");
    }

    /// The snap layouts belong to the button, not to the window's edge beside it: in the compact
    /// mode the button reaches into the band that resizes the window.
    #[test]
    fn the_snap_layouts_leave_the_edge_alone() {
        let ctx = egui::Context::default();
        let button = Rect::from_min_size(pos2(300.0, 3.0), vec2(26.0, 26.0));
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))), ..Default::default() };
        ctx.set_zoom_factor(1.5);
        for _ in 0..2 {
            ctx.run_ui(input.clone(), |_| {}).drop_without_applying_deltas();
        }
        assert_eq!(ctx.pixels_per_point(), 1.5);
        assert_eq!(snap_place(&ctx, button), [450, 8, 489, 44]);
    }

    /// The header pieces and the frame lay out in a frame, maximized or not.
    #[test]
    fn draws_in_a_frame() {
        let ctx = egui::Context::default();
        let pal = theme::DARK;
        pal.apply(&ctx);
        theme::install_fonts(&ctx, None);
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    let full = ui.max_rect();
                    drag_area(ui, full);
                    let left = window_buttons(ui, full.right() - 12.0, full.top() + 36.0, &pal, Lang::En);
                    assert!((full.right() - 12.0 - left - (3.0 * BUTTON + 2.0 * BUTTON_GAP + 10.0)).abs() < 0.01);
                });
                frame(&ctx, &pal);
            }).drop_without_applying_deltas();
        }
    }
}
