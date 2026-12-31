//! Where the main window and the popout open (#203).
//!
//! Without a position of its own a window is placed by the system; on Windows that is the
//! `CW_USEDEFAULT` cascade, which moves every new window a step down and to the right and starts
//! again at the top left once a window would leave the screen. TMOP now remembers where each of
//! its windows was and opens it there again.
//!
//! The position is read and written in one frame of reference: the top left of the window's
//! frame in physical pixels (winit's outer position, on Windows `GetWindowRect` with the
//! invisible resize border). Reading the frame and writing the client area, or converting with
//! two different scale factors, would move the window by the frame's size on every restart.
//! The window is created at the saved position converted to points with the saved scale; if the
//! system put it on a monitor with another scale, the first frame moves it onto the saved pixel.

use crate::settings::WindowPos;
use eframe::egui::{pos2, Pos2, ViewportInfo};

/// How long a window must keep its place before it is saved (seconds): a drag or a resize writes
/// the settings once, when it ends, not on every frame.
pub const SETTLE: f64 = 0.5;

/// The position to give `ViewportBuilder::with_position`: the saved pixels in points at the
/// saved scale. egui-winit turns the builder's points into pixels with the window's scale times
/// `zoom` (the context's `zoom_factor`; 1 when the main window is created), so it is divided out.
pub fn builder_position(saved: &WindowPos, zoom: f32) -> Pos2 {
    let scale = if saved.scale > 0.0 { saved.scale } else { 1.0 };
    let zoom = if zoom > 0.0 { zoom } else { 1.0 };
    pos2(saved.x as f32 / (scale * zoom), saved.y as f32 / (scale * zoom))
}

/// The monitor's own pixels per point, without egui's zoom (Ctrl+Plus/Minus), which is not
/// remembered: a saved position and size must not depend on it.
pub(super) fn native_scale(info: &ViewportInfo, pixels_per_point: f32) -> f32 {
    info.native_pixels_per_point.filter(|s| *s > 0.0).unwrap_or(pixels_per_point)
}

/// The `ViewportCommand::OuterPosition` that puts the window on `saved`'s pixel, at the window's
/// current `pixels_per_point` (egui multiplies the command's points by it).
pub fn command_position(saved: &WindowPos, pixels_per_point: f32) -> Pos2 {
    pos2(saved.x as f32 / pixels_per_point, saved.y as f32 / pixels_per_point)
}

/// Whether the window is in its normal state: not maximized, minimized or full screen. Only then
/// do its rectangles say where it opens next time.
fn normal(info: &ViewportInfo) -> bool {
    info.minimized != Some(true) && info.maximized != Some(true) && info.fullscreen != Some(true)
}

/// The window's position now, in the frame of reference of [`WindowPos`]. egui's `outer_rect` is
/// the frame in pixels divided by `pixels_per_point`, so multiplying gives the pixels back. The
/// scale saved with it is the monitor's, without egui's zoom.
pub fn current_position(info: &ViewportInfo, pixels_per_point: f32) -> Option<WindowPos> {
    if !normal(info) || pixels_per_point <= 0.0 {
        return None;
    }
    let min = info.outer_rect?.min;
    Some(WindowPos { x: (min.x * pixels_per_point).round() as i32, y: (min.y * pixels_per_point).round() as i32, scale: native_scale(info, pixels_per_point) })
}

/// The window's inner size now, in points at zoom 1 (what `ViewportBuilder::with_inner_size`
/// takes when the main window is created; egui's `inner_rect` is in zoomed points), rounded to
/// hundredths, which keeps the file tidy and still gives the same pixels back at any scale.
pub fn current_size(info: &ViewportInfo, pixels_per_point: f32) -> Option<[f32; 2]> {
    if !normal(info) || pixels_per_point <= 0.0 {
        return None;
    }
    let size = info.inner_rect?.size() * (pixels_per_point / native_scale(info, pixels_per_point));
    let round = |v: f32| (v * 100.0).round() / 100.0;
    Some([round(size.x), round(size.y)])
}

/// Whether a window at `pos`, `width` physical pixels wide, can still be grabbed by its title
/// bar on one of `screens` (work areas in physical pixels, `[left, top, right, bottom]`): the
/// strip along its top edge has to overlap a work area by a usable piece. `None` (screens
/// unknown) trusts the saved place.
pub fn reachable(pos: &WindowPos, width: f32, screens: Option<&[[i32; 4]]>) -> bool {
    let Some(screens) = screens else { return true };
    let scale = if pos.scale > 0.0 { pos.scale } else { 1.0 };
    let width = (width * scale).round().max(1.0) as i32;
    let (left, top, right, bottom) = (pos.x, pos.y, pos.x + width, pos.y + (24.0 * scale).round() as i32);
    let need_w = width.min((120.0 * scale).round() as i32);
    let need_h = (8.0 * scale).round() as i32;
    screens.iter().any(|&[l, t, r, b]| right.min(r) - left.max(l) >= need_w && bottom.min(b) - top.max(t) >= need_h)
}

/// Keeps track of where one window is and decides when to save it.
#[derive(Debug, Default)]
pub struct Placement {
    /// The saved position the window was opened at, until its first frame has checked it.
    restore: Option<WindowPos>,
    pos: Settle<WindowPos>,
    size: Settle<[f32; 2]>,
}

/// What one frame of [`Placement::frame`] asks for.
#[derive(Debug, Default, PartialEq)]
pub struct Frame {
    /// Send `ViewportCommand::OuterPosition` with this: the window is not on the saved pixel.
    pub move_to: Option<Pos2>,
    /// The position to save (it has settled).
    pub position: Option<WindowPos>,
    /// The size to save (it has settled).
    pub size: Option<[f32; 2]>,
}

impl Placement {
    /// `restore`: the position the window was asked to open at, checked on its first frame.
    /// Leave it `None` for a window that opens maximized: moving it would end that.
    pub fn new(restore: Option<WindowPos>) -> Self {
        Self { restore, ..Default::default() }
    }

    /// One frame of the window at `time` (seconds, any origin).
    pub fn frame(&mut self, info: &ViewportInfo, pixels_per_point: f32, time: f64) -> Frame {
        let now = current_position(info, pixels_per_point);
        if let Some(saved) = self.restore {
            if info.maximized == Some(true) || info.fullscreen == Some(true) {
                self.restore = None;
            } else if let Some(now) = now {
                self.restore = None;
                if (now.x - saved.x).abs() > 1 || (now.y - saved.y).abs() > 1 {
                    return Frame { move_to: Some(command_position(&saved, pixels_per_point)), ..Default::default() };
                }
            }
            // Else no position yet (minimized, or a system that does not report one): it is
            // checked on a later frame, and the size still counts meanwhile.
        }
        // Windows reports the maximized size and place a frame before it says "maximized": what has
        // not settled by then may be those, and is not the window's own.
        if info.maximized == Some(true) || info.fullscreen == Some(true) {
            self.pos.drop_unsettled();
            self.size.drop_unsettled();
        }
        Frame { move_to: None, position: self.pos.observe(now, time), size: self.size.observe(current_size(info, pixels_per_point), time) }
    }

    /// The last position and size seen, settled or not (for the last save at exit). While the
    /// window is maximized or full screen: the last settled ones.
    pub fn latest(&self) -> (Option<WindowPos>, Option<[f32; 2]>) {
        (self.pos.seen.map(|(v, _)| v), self.size.seen.map(|(v, _)| v))
    }
}

/// A value that counts once it has stayed the same for [`SETTLE`] seconds.
#[derive(Debug)]
struct Settle<T> {
    seen: Option<(T, f64)>,
    settled: Option<(T, f64)>,
}

impl<T> Default for Settle<T> {
    fn default() -> Self {
        Self { seen: None, settled: None }
    }
}

impl<T: Copy + PartialEq> Settle<T> {
    fn observe(&mut self, value: Option<T>, time: f64) -> Option<T> {
        let value = value?;
        match self.seen {
            Some((v, since)) if v == value => {
                if time - since < SETTLE {
                    return None;
                }
                self.settled = self.seen;
                Some(value)
            }
            _ => {
                self.seen = Some((value, time));
                None
            }
        }
    }

    fn drop_unsettled(&mut self) {
        self.seen = self.settled;
    }
}

/// The work areas of the monitors in physical pixels, `[left, top, right, bottom]`; `None` where
/// TMOP cannot ask (then a saved place is trusted).
#[cfg(windows)]
pub fn screens() -> Option<Vec<[i32; 4]>> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
    use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: `out` is the `Vec` passed by `screens` below, alive for the whole enumeration.
        unsafe {
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let r = info.rcWork;
                (*(out.0 as *mut Vec<[i32; 4]>)).push([r.left, r.top, r.right, r.bottom]);
            }
        }
        true.into()
    }

    let mut out: Vec<[i32; 4]> = Vec::new();
    // SAFETY: plain Win32 calls; the thread's DPI awareness is put back afterwards. Physical
    // pixels need per-monitor awareness, which winit only sets for the process once its event
    // loop starts.
    let ok = unsafe {
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let ok = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut out as *mut Vec<[i32; 4]> as isize)).as_bool();
        if !old.is_invalid() {
            SetThreadDpiAwarenessContext(old);
        }
        ok
    };
    (ok && !out.is_empty()).then_some(out)
}

#[cfg(not(windows))]
pub fn screens() -> Option<Vec<[i32; 4]>> {
    None
}

/// The saved position to open a window at, if it is still on a screen (`width`: its inner width
/// in points).
pub fn usable(saved: Option<WindowPos>, width: f32) -> Option<WindowPos> {
    let saved = saved?;
    reachable(&saved, width, screens().as_deref()).then_some(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{vec2, Rect};

    fn info(outer: Pos2, inner: [f32; 2]) -> ViewportInfo {
        ViewportInfo {
            outer_rect: Some(Rect::from_min_size(outer, vec2(inner[0] + 16.0, inner[1] + 39.0))),
            inner_rect: Some(Rect::from_min_size(outer + vec2(8.0, 31.0), vec2(inner[0], inner[1]))),
            minimized: Some(false),
            maximized: Some(false),
            fullscreen: Some(false),
            ..Default::default()
        }
    }

    /// The cycle of #203 as a fixed point: what a window reports, saved and handed back to the
    /// builder at the same scale, is the same pixel again, at any scale. Restoring the inner
    /// position (or the frame with another scale) would drift by the frame on every restart.
    #[test]
    fn save_then_restore_is_a_fixed_point() {
        for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            for px in [(52, 52), (-7, 0), (1913, 1033), (-1927, 211), (3, 4)] {
                // What egui reports for a frame whose top left is at `px` physical pixels.
                let shown = info(pos2(px.0 as f32 / scale, px.1 as f32 / scale), [1320.0, 860.0]);
                let saved = current_position(&shown, scale).unwrap();
                assert_eq!((saved.x, saved.y), px, "scale {scale}");
                // winit turns the builder's points back into pixels with the window's scale.
                let p = builder_position(&saved, 1.0);
                assert_eq!(((p.x * scale).round() as i32, (p.y * scale).round() as i32), px, "scale {scale}");
                let back = current_position(&info(p, [1320.0, 860.0]), scale).unwrap();
                assert_eq!(back, saved, "a second cycle changes nothing");
            }
        }
    }

    #[test]
    fn size_is_the_inner_size_in_points() {
        assert_eq!(current_size(&info(pos2(10.0, 10.0), [1320.0, 860.0]), 1.0), Some([1320.0, 860.0]));
        assert_eq!(current_size(&info(pos2(10.0, 10.0), [667.3333, 500.0]), 1.0), Some([667.33, 500.0]));
        // 1001 px at 150 %: the rounded points still give 1001 px back.
        assert_eq!((667.33_f32 * 1.5).round(), 1001.0);
    }

    #[test]
    fn only_the_normal_state_counts() {
        let mut i = info(pos2(10.0, 10.0), [800.0, 600.0]);
        i.maximized = Some(true);
        assert_eq!((current_position(&i, 1.0), current_size(&i, 1.0)), (None, None));
        let mut i = info(pos2(10.0, 10.0), [800.0, 600.0]);
        i.minimized = Some(true);
        assert_eq!(current_position(&i, 1.0), None);
        let mut i = info(pos2(10.0, 10.0), [800.0, 600.0]);
        i.fullscreen = Some(true);
        assert_eq!(current_position(&i, 1.0), None);
        let mut i = info(pos2(10.0, 10.0), [800.0, 600.0]);
        i.outer_rect = None;
        assert_eq!(current_position(&i, 1.0), None);
    }

    #[test]
    fn saves_once_the_window_holds_still() {
        let mut p = Placement::new(None);
        let a = info(pos2(100.0, 100.0), [800.0, 600.0]);
        assert_eq!(p.frame(&a, 1.0, 0.0), Frame::default());
        assert_eq!(p.frame(&a, 1.0, 0.2), Frame::default());
        let f = p.frame(&a, 1.0, 0.6);
        assert_eq!(f.position, Some(WindowPos { x: 100, y: 100, scale: 1.0 }));
        assert_eq!(f.size, Some([800.0, 600.0]));
        // Dragged: nothing until it stops again.
        let b = info(pos2(140.0, 120.0), [800.0, 600.0]);
        assert_eq!(p.frame(&b, 1.0, 0.7).position, None);
        assert_eq!(p.latest().0, Some(WindowPos { x: 140, y: 120, scale: 1.0 }));
        assert_eq!(p.frame(&b, 1.0, 1.3).position, Some(WindowPos { x: 140, y: 120, scale: 1.0 }));
    }

    #[test]
    fn moves_a_window_the_system_put_elsewhere_onto_the_saved_pixel() {
        let saved = WindowPos { x: 300, y: 200, scale: 1.0 };
        // Created on a 150 % monitor: the builder's points became other pixels.
        let mut p = Placement::new(Some(saved));
        let f = p.frame(&info(pos2(300.0, 200.0), [800.0, 600.0]), 1.5, 0.0);
        assert_eq!(f.move_to, Some(pos2(200.0, 200.0 / 1.5)));
        // Checked once only.
        assert_eq!(p.frame(&info(pos2(200.0, 200.0 / 1.5), [800.0, 600.0]), 1.5, 0.1).move_to, None);
        // Already there: no move.
        let mut p = Placement::new(Some(saved));
        assert_eq!(p.frame(&info(pos2(300.0, 200.0), [800.0, 600.0]), 1.0, 0.0).move_to, None);
        // Maximized: left alone.
        let mut p = Placement::new(Some(saved));
        let mut m = info(pos2(0.0, 0.0), [800.0, 600.0]);
        m.maximized = Some(true);
        assert_eq!(p.frame(&m, 1.0, 0.0).move_to, None);
        assert_eq!(p.frame(&info(pos2(0.0, 0.0), [800.0, 600.0]), 1.0, 0.1).move_to, None);
    }

    #[test]
    fn a_place_off_every_screen_is_not_used() {
        let screens = [[0, 0, 1920, 1040], [1920, 0, 3840, 1040]];
        let at = |x, y| WindowPos { x, y, scale: 1.0 };
        assert!(reachable(&at(52, 52), 1320.0, Some(&screens)));
        // The invisible border left of and above the visible frame.
        assert!(reachable(&at(-7, -2), 1320.0, Some(&screens)));
        assert!(reachable(&at(2500, 300), 1320.0, Some(&screens)), "second monitor");
        assert!(reachable(&at(1800, 300), 1320.0, Some(&screens)), "a title bar piece is enough");
        assert!(!reachable(&at(1880, 300), 1320.0, Some(&screens[..1])), "monitor gone: 40 px left");
        assert!(!reachable(&at(100, 1036), 1320.0, Some(&screens)), "below the bottom edge");
        assert!(!reachable(&at(100, -500), 1320.0, Some(&screens)), "title bar above the top");
        assert!(!reachable(&at(5000, 300), 1320.0, Some(&screens)));
        assert!(reachable(&at(5000, 300), 1320.0, None), "screens unknown: trusted");
    }

    #[test]
    fn builder_position_survives_a_missing_scale() {
        assert_eq!(builder_position(&WindowPos { x: 50, y: 60, scale: 0.0 }, 1.0), pos2(50.0, 60.0));
    }

    /// egui's zoom (Ctrl+Plus) is not remembered, so the next start runs at zoom 1. A size or a
    /// scale saved with the zoom in it would open the window smaller (or larger) by the zoom on
    /// every start.
    #[test]
    fn the_zoom_does_not_change_what_is_saved() {
        // A 125 % monitor zoomed to 120 %: 1.5 pixels per point. Frame at (300, 200) px, inner
        // size 1200x900 px, which egui reports as 800x600 points.
        let (native, zoom) = (1.25_f32, 1.2_f32);
        let ppp = native * zoom;
        let mut shown = info(pos2(300.0 / ppp, 200.0 / ppp), [1200.0 / ppp, 900.0 / ppp]);
        shown.native_pixels_per_point = Some(native);
        let pos = current_position(&shown, ppp).unwrap();
        assert_eq!(pos, WindowPos { x: 300, y: 200, scale: native });
        let size = current_size(&shown, ppp).unwrap();
        assert_eq!(size, [960.0, 720.0]);
        // The next start, at zoom 1: egui-winit makes pixels of the builder's points at the
        // monitor's scale.
        let p = builder_position(&pos, 1.0);
        assert_eq!(((p.x * native).round(), (p.y * native).round()), (300.0, 200.0));
        assert_eq!([(size[0] * native).round(), (size[1] * native).round()], [1200.0, 900.0]);
        // A popout opened while the zoom is on: egui-winit also multiplies by the zoom.
        let p = builder_position(&pos, zoom);
        assert_eq!(((p.x * ppp).round(), (p.y * ppp).round()), (300.0, 200.0));
    }

    /// Where the system does not report a position (Wayland), a saved one waiting to be checked
    /// must not keep the size from being saved.
    #[test]
    fn size_is_saved_without_a_position() {
        let mut p = Placement::new(Some(WindowPos { x: 300, y: 200, scale: 1.0 }));
        let mut i = info(pos2(0.0, 0.0), [1000.0, 700.0]);
        i.outer_rect = None;
        assert_eq!(p.frame(&i, 1.0, 0.0), Frame::default());
        assert_eq!(p.frame(&i, 1.0, 0.6), Frame { move_to: None, position: None, size: Some([1000.0, 700.0]) });
    }
}
