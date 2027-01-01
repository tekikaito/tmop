//! Layout pieces shared by the pages: section cards, stat tiles, key/value grids, code boxes,
//! dialogs and menus, and simple row/column splitting.

use crate::i18n::{Lang, Piece};
use crate::tr;
use super::hardware::{self, Hardware};
use super::theme::{self, with_alpha, Palette};
use super::widgets::{self, card, tracked_text, Button, ButtonKind, ButtonSize, Icon, ScrollArea029 as _};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, Layout, Rect, Sense, Stroke};

pub const GAP: f32 = 10.0;

/// `area` carried on to the status bar: where a page scrolls, so that nothing is cut off above the
/// bar (rule 261). Its content comes from [`page_content`].
pub fn to_status_bar(area: Rect) -> Rect {
    area.with_max_y(area.bottom() + super::PAGE_PAD)
}

/// Takes `size` from `top` for a page's content in a scroll area from [`to_status_bar`], and the
/// page's space to the status bar below it. As high as the page, it does not scroll.
pub fn page_content(ui: &mut egui::Ui, top: egui::Pos2, size: egui::Vec2) -> Rect {
    ui.allocate_rect(Rect::from_min_size(top, size + vec2(0.0, super::PAGE_PAD)), Sense::hover());
    Rect::from_min_size(top, size)
}

/// Splits `rect` horizontally into parts proportional to `weights`.
pub fn hsplit(rect: Rect, weights: &[f32], gap: f32) -> Vec<Rect> {
    let total: f32 = weights.iter().sum::<f32>().max(1e-6);
    let avail = rect.width() - gap * (weights.len().saturating_sub(1)) as f32;
    let mut x = rect.left();
    weights
        .iter()
        .map(|w| {
            let wd = avail * w / total;
            let r = Rect::from_min_size(pos2(x, rect.top()), vec2(wd, rect.height()));
            x += wd + gap;
            r
        })
        .collect()
}

/// Splits `rect` vertically; `heights` are fixed sizes, a negative entry takes the rest.
pub fn vsplit(rect: Rect, heights: &[f32], gap: f32) -> Vec<Rect> {
    let fixed: f32 = heights.iter().filter(|h| **h >= 0.0).sum();
    let flex = heights.iter().filter(|h| **h < 0.0).count().max(1) as f32;
    let rest = (rect.height() - fixed - gap * (heights.len().saturating_sub(1)) as f32).max(0.0) / flex;
    let mut y = rect.top();
    heights
        .iter()
        .map(|h| {
            let hh = if *h < 0.0 { rest } else { *h };
            let r = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), hh));
            y += hh + gap;
            r
        })
        .collect()
}

/// Least height a list keeps beside a details panel: its header and about four rows.
pub const MIN_LIST_H: f32 = 160.0;

/// Heights `(list, detail)` of a list with a details panel below it in `avail` px (`gap` between
/// them). The list keeps at least `min_list` (it is what the page is for); the panel gets up to
/// `want`, what is left after the list, and is dropped (height 0, no gap) when that is less than
/// `min_detail`.
pub fn stacked_heights(avail: f32, gap: f32, want: f32, min_list: f32, min_detail: f32) -> (f32, f32) {
    let detail = want.min(avail - gap - min_list);
    if detail < min_detail {
        (avail.max(0.0), 0.0)
    } else {
        (avail - gap - detail, detail)
    }
}

/// Heights `(top, bottom)` of two cards stacked in `avail` px (`gap` between them) where both
/// have content that needs room: the top card takes up to `want_top`, but leaves the bottom one
/// `need_bottom` when it can; the top card never gets less than `min_top` (a heading and a row)
/// and the bottom one gets the rest.
pub fn card_pair_heights(avail: f32, gap: f32, want_top: f32, min_top: f32, need_bottom: f32) -> (f32, f32) {
    let top = want_top.min(avail - gap - need_bottom).max(min_top).min((avail - gap).max(0.0));
    (top, (avail - gap - top).max(0.0))
}

/// Interactive child UI in `rect` (left-to-right).
pub fn row_ui<R>(ui: &mut egui::Ui, rect: Rect, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)), add).inner
}

/// Hint text in the middle of `rect` (empty states, loading). Every line is centred on its own,
/// so a second line reads as the explanation of the first, and a text wider than `rect` wraps
/// inside it instead of running over its neighbours.
pub fn empty_state(p: &egui::Painter, rect: Rect, pal: &Palette, text: &str) {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), theme::ui(13.0), pal.text_faint, rect.width().max(120.0));
    job.halign = Align::Center;
    let galley = p.layout_job(job);
    // A centred galley is laid out around x = 0.
    p.galley(pos2(rect.center().x, rect.center().y - galley.size().y / 2.0), galley, pal.text_faint);
}

/// Opens a folder (or selects a file) in the file manager (Explorer, Finder, FileManager1).
pub use crate::platform::reveal;

/// [`reveal`] for the places that have nothing to do with a failure but tell the user: it goes
/// to the status bar ([`report`]) instead of being dropped, so "Open file location" never just
/// does nothing.
pub fn reveal_or_report(ctx: &egui::Context, path: &std::path::Path) {
    if let Err(e) = reveal(path) {
        report(ctx, e.message(path));
    }
}

fn report_id() -> egui::Id {
    egui::Id::unique("tmop-status-report")
}

/// Hands `message` to the status bar from code that draws a part of a page and has no access to
/// the app; the app shows it at the end of the frame ([`take_report`]). The latest one wins.
pub fn report(ctx: &egui::Context, message: String) {
    ctx.data_mut(|d| d.insert_temp(report_id(), message));
}

/// The message last [`report`]ed, once.
pub fn take_report(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp::<String>(report_id()))
}

/// What a [`file_dialog`] asks for.
#[derive(Clone, Debug)]
pub struct FileDialog {
    /// Save (pick a new or existing file name) rather than open an existing file.
    pub save: bool,
    pub title: String,
    /// File-type filter, e.g. `("TMOP palette", "tmoptheme")`; the extension `"*"` shows every file.
    pub filter: (String, String),
    /// Suggested file name (save only).
    pub file_name: String,
    /// HWND of the window that owns the dialog (0 for none). The dialog opens above it and is
    /// modal to it. Windows only; elsewhere the portal or panel picks the app's window.
    pub owner: isize,
}

/// What a file dialog of the system answers that `show` opens and waits for.
pub fn ask_for_file(show: impl FnOnce() -> Option<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    crate::platform::outside::through(crate::platform::outside::Request::FileDialog, None, show)
}

/// Shows a native open/save dialog on its own thread (so the UI keeps running). The receiver
/// gets the chosen path, or `None` if the dialog was cancelled or couldn't be shown.
pub fn file_dialog(d: FileDialog) -> std::sync::mpsc::Receiver<Option<std::path::PathBuf>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(ask_for_file(|| run_file_dialog(&d)));
    });
    rx
}

#[cfg(windows)]
fn run_file_dialog(d: &FileDialog) -> Option<std::path::PathBuf> {
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, FileSaveDialog, IFileDialog, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH};
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let run = || -> windows::core::Result<std::path::PathBuf> {
            let clsid = if d.save { &FileSaveDialog } else { &FileOpenDialog };
            let dialog: IFileDialog = CoCreateInstance::<_, windows::core::IUnknown>(clsid, None, CLSCTX_INPROC_SERVER)?.cast()?;
            dialog.SetTitle(&HSTRING::from(d.title.as_str()))?;
            let (name, spec, ext) = (HSTRING::from(format!("{} (*.{})", d.filter.0, d.filter.1)), HSTRING::from(format!("*.{}", d.filter.1)), HSTRING::from(d.filter.1.as_str()));
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) }])?;
            if d.filter.1 != "*" {
                dialog.SetDefaultExtension(&ext)?;
            }
            let mut opts = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
            if d.save {
                opts |= FOS_OVERWRITEPROMPT;
                dialog.SetFileName(&HSTRING::from(d.file_name.as_str()))?;
            }
            dialog.SetOptions(opts)?;
            dialog.Show(Some(HWND(d.owner as *mut _)))?;
            let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = path.to_string();
            CoTaskMemFree(Some(path.0 as *const _));
            Ok(std::path::PathBuf::from(s.map_err(|_| windows::core::Error::from_thread())?))
        };
        let out = run().ok();
        if init.is_ok() {
            CoUninitialize();
        }
        out
    }
}

/// rfd's dialog: the XDG desktop portal on Linux, NSOpenPanel / NSSavePanel on macOS. The async
/// dialog is used because macOS shows panels only from the main thread: rfd hands it there (to
/// the running event loop) and this worker thread waits for the answer.
#[cfg(not(windows))]
fn run_file_dialog(d: &FileDialog) -> Option<std::path::PathBuf> {
    let dialog = rfd::AsyncFileDialog::new().set_title(&d.title);
    let dialog = if d.filter.1 == "*" { dialog } else { dialog.add_filter(&d.filter.0, &[d.filter.1.as_str()]) };
    let file = if d.save { block_on(dialog.set_file_name(&d.file_name).save_file()) } else { block_on(dialog.pick_file()) }?;
    let mut path = file.path().to_path_buf();
    // Portals and panels may hand back a save name without the type's extension.
    if d.save && path.extension().is_none() {
        path.set_extension(&d.filter.1);
    }
    Some(path)
}

/// Runs `fut` to completion on this thread, parking it between wake-ups.
#[cfg(not(windows))]
fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Wake, Waker};
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(std::sync::Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut fut = std::pin::pin!(fut);
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::park();
    }
}

/// The colours that tell categories apart, in the design's order, as they are on dark palettes.
const CATEGORIES: [Color32; 8] = [
    Color32::from_rgb(0x5E, 0xEA, 0xD4),
    Color32::from_rgb(0x8B, 0x9C, 0xFF),
    Color32::from_rgb(0xC9, 0xA6, 0xFF),
    Color32::from_rgb(0xFF, 0xB4, 0xC8),
    Color32::from_rgb(0xF5, 0xB8, 0x6B),
    Color32::from_rgb(0x6E, 0xE7, 0xA8),
    Color32::from_rgb(0xE8, 0xEC, 0xF5),
    Color32::from_rgb(0xFF, 0x7A, 0x8A),
];

/// The categorical colours of treemap cells, disk lists and log sources on `pal`.
pub fn category_color(pal: &Palette, i: usize) -> Color32 {
    // Asked for every cell and log line of a frame, so the last palette's colours are kept.
    thread_local!(static LAST: std::cell::Cell<Option<(Palette, [Color32; 8])>> = const { std::cell::Cell::new(None) });
    let of = match LAST.get() {
        Some((p, of)) if p == *pal => of,
        _ => {
            let of = CATEGORIES.map(|c| pal.category(c));
            LAST.set(Some((*pal, of)));
            of
        }
    };
    of[i % of.len()]
}

/// The first five categorical colours for a share bar on a card and its legend: broad areas, so
/// on a light palette they are brighter than [`category_color`].
pub fn share_colors(pal: &Palette) -> [Color32; 5] {
    std::array::from_fn(|i| pal.category_area(CATEGORIES[i]))
}

// ---------------------------------------------------------------------------
// Cards, tiles and grids
// ---------------------------------------------------------------------------

/// Gap between stat tiles.
pub const STAT_GAP: f32 = 12.0;
/// Height of a stat tile.
pub const STAT_TILE_H: f32 = 96.0;

/// Font size and letter-spacing (em) of a [`section_card`] heading.
const SECTION_TITLE_SIZE: f32 = 11.0;
const SECTION_TITLE_TRACKING: f32 = 0.16;

/// Width of the heading [`section_card`] draws for `title`, for a page that puts something else
/// on the heading row (a legend) and must keep the two apart.
pub fn section_title_width(p: &egui::Painter, title: &str) -> f32 {
    widgets::tracked_width(p, &title.to_uppercase(), theme::semibold(SECTION_TITLE_SIZE), SECTION_TITLE_TRACKING)
}

/// Card with a section heading (11 px Medium, uppercase, 0.16 em, faint) and an optional mono
/// `right` text. Returns the content rect below the 22 px heading row (padding 18 / 22).
pub fn section_card(p: &egui::Painter, rect: Rect, pal: &Palette, title: &str, right: &str) -> Rect {
    card(p, rect, pal);
    tracked_text(p, pos2(rect.left() + 22.0, rect.top() + 18.0), Align2::LEFT_TOP, &title.to_uppercase(), theme::semibold(SECTION_TITLE_SIZE), pal.text_faint, SECTION_TITLE_TRACKING);
    if !right.is_empty() {
        let clip = p.with_clip_rect(rect.shrink(2.0));
        clip.text(pos2(rect.right() - 22.0, rect.top() + 18.0), Align2::RIGHT_TOP, right, theme::mono(12.0), pal.text_faint);
    }
    Rect::from_min_max(pos2(rect.left() + 22.0, rect.top() + 18.0 + 22.0), pos2(rect.right() - 22.0, rect.bottom() - 18.0))
}

/// Where the drawing of a [`stat_tile`] goes: a square at the right, between the row of the label and that of the sub line, as a long
/// label can reach that far.
pub fn tile_drawing(tile: Rect) -> Rect {
    Rect::from_min_size(pos2(tile.right() - 16.0 - 36.0, tile.top() + 24.0), vec2(36.0, 36.0))
}

/// Stat tile (radius 8): uppercase label, a Light 24 px value, a sub line, an optional 2 px bar
/// along the bottom and an optional hardware drawing at the right. [`STAT_TILE_H`] high.
#[allow(clippy::too_many_arguments)]
pub fn stat_tile(p: &egui::Painter, rect: Rect, pal: &Palette, label: &str, value: &str, sub: &str, bar: Option<(f32, Color32)>, icon: Option<Hardware>) {
    p.rect_filled(rect, 8.0, pal.card);
    p.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, pal.card_stroke), egui::StrokeKind::Outside);
    let clip = p.with_clip_rect(rect);
    let inner_w = rect.width() - 32.0 - if icon.is_some() { 64.0 } else { 0.0 };
    tracked_text(&clip, pos2(rect.left() + 16.0, rect.top() + 14.0), Align2::LEFT_TOP, &label.to_uppercase(), theme::semibold(11.0), pal.text_faint, 0.14);
    widgets::text_fit(&clip, pos2(rect.left() + 16.0, rect.top() + 31.0), Align2::LEFT_TOP, value, theme::light(24.0), pal.text, inner_w.max(40.0));
    widgets::text_fit(&clip, pos2(rect.left() + 16.0, rect.top() + 62.0), Align2::LEFT_TOP, sub, theme::ui(12.0), pal.text_faint, rect.width() - 32.0);
    if let Some(kind) = icon {
        hardware::draw(&clip, tile_drawing(rect), kind, pal.text_rail(), pal.text);
    }
    if let Some((frac, color)) = bar {
        widgets::bar(&clip, Rect::from_min_size(pos2(rect.left() + 16.0, rect.bottom() - 14.0), vec2(rect.width() - 32.0, 2.0)), frac, color);
    }
}

/// What [`stat_grid`] draws for one tile.
#[derive(Clone, Debug)]
pub struct StatTile {
    pub label: String,
    pub value: String,
    pub sub: String,
    pub bar: Option<(f32, Color32)>,
    pub icon: Option<Hardware>,
    /// The value is an old one ([`StatTile::aged`]).
    old: bool,
}

impl StatTile {
    pub fn new(label: impl Into<String>, value: impl Into<String>, sub: impl Into<String>) -> Self {
        Self { label: label.into(), value: value.into(), sub: sub.into(), bar: None, icon: None, old: false }
    }
    /// A value of a sample of `age`: an old one is faint, its age first in the sub line (rule 258).
    pub fn aged(mut self, lang: Lang, age: crate::metrics::age::Age) -> Self {
        self.sub = super::age_words::AgeWords::before(age, lang, &self.sub);
        self.old = age.is_old();
        self
    }
    /// The tile in `rect`.
    pub fn show(&self, p: &egui::Painter, rect: Rect, pal: &Palette) {
        let pal = if self.old { Palette { text: pal.text_faint, ..*pal } } else { *pal };
        stat_tile(p, rect, &pal, &self.label, &self.value, &self.sub, self.bar, self.icon);
    }
    pub fn bar(mut self, frac: f32, color: Color32) -> Self {
        self.bar = Some((frac, color));
        self
    }
    pub fn icon(mut self, icon: Hardware) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// Stat tiles in auto-fitting columns (each at least `min_w` wide, like `repeat(auto-fit,
/// minmax(min_w, 1fr))`) from the top of `rect`. Returns the height used.
pub fn stat_grid(p: &egui::Painter, rect: Rect, pal: &Palette, tiles: &[StatTile], min_w: f32) -> f32 {
    if tiles.is_empty() {
        return 0.0;
    }
    let cols = (((rect.width() + STAT_GAP) / (min_w + STAT_GAP)).floor() as usize).clamp(1, tiles.len());
    let w = (rect.width() - STAT_GAP * (cols - 1) as f32) / cols as f32;
    let rows = tiles.len().div_ceil(cols);
    for (i, t) in tiles.iter().enumerate() {
        let (c, r) = (i % cols, i / cols);
        let tile = Rect::from_min_size(pos2(rect.left() + c as f32 * (w + STAT_GAP), rect.top() + r as f32 * (STAT_TILE_H + STAT_GAP)), vec2(w, STAT_TILE_H));
        t.show(p, tile, pal);
    }
    rows as f32 * STAT_TILE_H + (rows - 1) as f32 * STAT_GAP
}

/// Inset tile strip: `n` panel tiles side by side, a 1 px `grid` line between them and around,
/// rounded as one box (radius 8). Returns the tiles' rects to draw into.
pub fn tile_strip(p: &egui::Painter, rect: Rect, pal: &Palette, n: usize) -> Vec<Rect> {
    let n = n.max(1);
    p.rect_filled(rect, 8.0, pal.grid);
    let inner = rect.shrink(1.0);
    let w = (inner.width() - (n - 1) as f32) / n as f32;
    (0..n)
        .map(|i| {
            let r = Rect::from_min_size(pos2(inner.left() + i as f32 * (w + 1.0), inner.top()), vec2(w, inner.height()));
            let rounding = egui::CornerRadius { nw: if i == 0 { 7 } else { 0 }, sw: if i == 0 { 7 } else { 0 }, ne: if i + 1 == n { 7 } else { 0 }, se: if i + 1 == n { 7 } else { 0 } };
            p.rect_filled(r, rounding, pal.panel);
            r
        })
        .collect()
}

/// Width of the label column of a [`kv_grid`] that shows every one of `labels` in full: the
/// widest label and the 8 px gap, at least `min` and at most `max` (longer labels are shortened).
pub fn kv_label_width<'a>(p: &egui::Painter, labels: impl Iterator<Item = &'a str>, min: f32, max: f32) -> f32 {
    let widest = labels.map(|l| widgets::text_width(p, l, theme::ui(13.0))).fold(0.0_f32, f32::max);
    (widest.ceil() + 8.0).max(min).min(max.max(min))
}

/// Label / value grid inside `rect` for the design's `dl` lists: dim labels `label_w` wide, values
/// in 13 px or mono, optionally coloured. Returns the bottom y.
pub fn kv_grid(p: &egui::Painter, rect: Rect, pal: &Palette, items: &[(String, String, bool, Option<Color32>)], label_w: f32, row_h: f32) -> f32 {
    let mut y = rect.top();
    for (k, v, mono, color) in items {
        if y + row_h > rect.bottom() + 1.0 {
            break;
        }
        widgets::text_fit(p, pos2(rect.left(), y + row_h / 2.0), Align2::LEFT_CENTER, k, theme::ui(13.0), pal.text_dim, label_w - 8.0);
        let font = if *mono { theme::mono(12.0) } else { theme::ui(13.0) };
        let color = color.unwrap_or(if *mono { pal.text_table() } else { pal.text });
        widgets::text_fit(p, pos2(rect.left() + label_w, y + row_h / 2.0), Align2::LEFT_CENTER, v, font, color, (rect.width() - label_w).max(20.0));
        y += row_h;
    }
    y
}

/// A path or command line in an inset box with a copy button: `label` above (uppercase, faint),
/// the text wrapped in mono 12 below. Returns true on the frame the copy button was clicked (the
/// text is on the clipboard then).
pub fn code_box(ui: &mut egui::Ui, lang: Lang, rect: Rect, pal: &Palette, label: &str, text: &str) -> bool {
    let p = ui.painter().clone();
    tracked_text(&p, pos2(rect.left(), rect.top()), Align2::LEFT_TOP, &label.to_uppercase(), theme::semibold(11.0), pal.text_faint, 0.12);
    let body = Rect::from_min_max(pos2(rect.left(), rect.top() + 20.0), rect.max);
    p.rect_filled(body, 6.0, pal.well());
    p.rect_stroke(body, 6.0, Stroke::new(1.0_f32, pal.row_rule()), egui::StrokeKind::Outside);
    let galley = p.layout(text.to_string(), theme::mono(12.0), pal.text_code(), (body.width() - 52.0).max(20.0));
    p.with_clip_rect(body.shrink(1.0)).galley(body.min + vec2(12.0, 10.0), galley, pal.text_code());
    let btn = Rect::from_min_size(pos2(body.right() - 34.0, body.top() + 6.0), vec2(28.0, 28.0));
    let resp = ui.interact(btn, ui.scope_id().with(("code-copy", label)), Sense::click());
    if resp.hovered() {
        p.rect_filled(btn, 4.0, pal.raise(0.08));
    }
    super::cut_icons::draw(&p, Rect::from_center_size(btn.center(), vec2(16.0, 16.0)), Icon::Copy, if resp.hovered() { pal.text } else { pal.text_faint }, pal.text);
    let clicked = resp.clicked();
    if clicked {
        ui.ctx().copy_text(text.to_string());
    }
    resp.on_hover_text(tr!(lang, copy)).on_hover_cursor(egui::CursorIcon::PointingHand);
    clicked
}

// ---------------------------------------------------------------------------
// Floating bars, dialogs and menus
// ---------------------------------------------------------------------------

/// A glass bar floating above the bottom edge of `anchor` (centred), holding `add` (selection
/// actions). It uses the dialog look.
pub fn floating_bar<R>(ui: &egui::Ui, anchor: Rect, id: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let ctx = ui.ctx();
    let frame = widgets::stroke_outside(egui::Frame::window(&ctx.global_style()).inner_margin(egui::Margin::symmetric(14, 8)).corner_radius(10));
    egui::Area::new(egui::Id::unique(("floating-bar", id)))
        .order(egui::Order::Foreground)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(pos2(anchor.center().x, anchor.bottom() - 16.0))
        .show(ctx, |ui| frame.show(ui, |ui| ui.horizontal(add).inner).inner)
        .inner
}

/// A modal-looking dialog window (560 px wide, centred, no title bar, glass fill). `add` draws
/// the content: [`dialog_header`], [`fact_box`], then [`dialog_buttons`]. In the compact mode's
/// small window it takes what room there is ([`small_dialog`]).
pub fn dialog<R>(ctx: &egui::Context, id: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    let frame_nr = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(dialog_frame_id(), frame_nr));
    let window = ctx.content_rect();
    if ctx.data(|d| d.get_temp::<bool>(fit_id())).unwrap_or(false) && (window.width() < DIALOG_ROOM.x || window.height() < DIALOG_ROOM.y) {
        return Some(small_dialog(ctx, egui::Id::unique(("small-dialog", id)), window, add));
    }
    let frame = widgets::stroke_outside(egui::Frame::window(&ctx.global_style()).inner_margin(egui::Margin { left: 28, right: 28, top: 28, bottom: 24 }).corner_radius(10));
    egui::Window::new("")
        .id(egui::Id::unique(("dialog", id)))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(560.0);
            add(ui)
        })
        .and_then(|r| r.inner)
}

/// The room a window must have for the dialogs at their usual size.
const DIALOG_ROOM: egui::Vec2 = vec2(640.0, 600.0);

fn fit_id() -> egui::Id {
    egui::Id::unique("tmop-dialogs-fit")
}

/// Whether the dialogs of this frame fit themselves into a small window (the compact mode, #441).
/// The full view has room for them at their usual size.
pub fn fit_dialogs(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(fit_id(), on));
}

/// What [`dialog_header`], [`fact_box`] and [`dialog_buttons`] need to know in a [`small_dialog`].
#[derive(Clone, Copy)]
struct Small {
    /// Where the buttons go.
    footer: Rect,
    /// How high they came out.
    used: f32,
    /// A very low window: the smallest buttons.
    low: bool,
}

/// The measures of a small dialog in its last frame.
#[derive(Clone, Copy)]
struct SmallSeen {
    frame: u64,
    body: f32,
    footer: f32,
}

fn small_now_id() -> egui::Id {
    egui::Id::unique("tmop-small-dialog-now")
}

fn small(ctx: &egui::Context) -> Option<Small> {
    ctx.data(|d| d.get_temp::<Small>(small_now_id()))
}

/// A dialog in a window too small for the usual one (down to 360 x 168): as wide and high as it
/// needs, at most the window less a margin. The buttons stay at the bottom, always in view, in as
/// many rows as they need; what is above them scrolls.
fn small_dialog<R>(ctx: &egui::Context, id: egui::Id, window: Rect, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    const MARGIN: f32 = 8.0;
    const PAD: f32 = 12.0;
    let frame = ctx.cumulative_frame_nr();
    let seen = ctx.data(|d| d.get_temp::<SmallSeen>(id));
    // Its first frame only measures; one that opens again starts at its top.
    let open = seen.filter(|s| frame <= s.frame + 1);
    let room = window.shrink(MARGIN);
    let low = window.height() < 260.0;
    let inner_w = room.width().min(560.0) - 2.0 * PAD;
    let (body_h, footer_h) = open.map_or((room.height(), 0.0), |s| (s.body, s.footer));
    let body_h = body_h.min(room.height() - 2.0 * PAD - footer_h).max(0.0);
    let rect = Rect::from_center_size(window.center(), vec2(inner_w, body_h + footer_h) + vec2(2.0 * PAD, 2.0 * PAD));
    let inner = rect.shrink(PAD);
    let footer = Rect::from_min_max(pos2(inner.left(), inner.bottom() - footer_h), inner.max);
    egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            if open.is_none() {
                ui.set_invisible();
            }
            ui.allocate_rect(rect, Sense::click());
            let style = ctx.global_style();
            ui.painter().rect_filled(rect, 10.0, style.visuals.window_fill());
            ui.painter().rect_stroke(rect, 10.0, style.visuals.window_stroke(), egui::StrokeKind::Outside);
            ctx.data_mut(|d| d.insert_temp(small_now_id(), Small { footer, used: 0.0, low }));
            let body = Rect::from_min_size(inner.min, vec2(inner_w, body_h));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
            // No line of text shows between the body and the buttons.
            child.set_clip_rect(body.expand2(vec2(3.0, 0.0)));
            // The bar takes its place beside the text, and is there whenever something is hidden.
            let scroll = &mut child.spacing_mut().scroll;
            *scroll = egui::style::ScrollStyle { bar_width: 5.0, fade: scroll.fade, kinetic: scroll.kinetic, ..egui::style::ScrollStyle::solid() };
            let mut area = egui::ScrollArea::vertical().id_salt("small-dialog").auto_shrink([false, false]).max_height(body_h);
            if open.is_none() {
                area = area.vertical_scroll_offset(0.0);
            }
            let out = area.show_029(&mut child, [false, false], add);
            let used = small(ctx).map_or(0.0, |s| s.used);
            ctx.data_mut(|d| {
                d.remove::<Small>(small_now_id());
                d.insert_temp(id, SmallSeen { frame, body: out.content_size.y, footer: used });
            });
            if open.is_none_or(|s| (s.body - out.content_size.y).abs() > 0.5 || (s.footer - used).abs() > 0.5) {
                ctx.request_repaint();
            }
            out.inner
        })
        .inner
}

/// Which row each of `widths` goes in, counted from the bottom: the last button at the bottom
/// right, each one before it in the lowest row that still has room.
fn button_rows(widths: &[f32], avail: f32, gap: f32) -> Vec<usize> {
    let mut left: Vec<f32> = Vec::new();
    let mut rows = vec![0; widths.len()];
    for (i, w) in widths.iter().enumerate().rev() {
        let row = left.iter().position(|room| *room >= w + gap).unwrap_or_else(|| {
            left.push(avail + gap);
            left.len() - 1
        });
        left[row] -= w + gap;
        rows[i] = row;
    }
    rows
}

/// [`dialog_buttons`] of a [`small_dialog`].
fn small_buttons(ui: &mut egui::Ui, pal: &Palette, buttons: &[DialogButton<'_>], s: Small) -> Option<usize> {
    const GAP: f32 = 6.0;
    const PAD: f32 = 14.0;
    let size = if s.low { ButtonSize::Compact } else { ButtonSize::Small };
    let avail = s.footer.width();
    let measure = |t: &str| widgets::text_width(ui.painter(), t, theme::semibold(13.0));
    let labels: Vec<String> = buttons.iter().map(|b| super::elide::elide_middle(b.parts().0, avail - 2.0 * PAD, &measure)).collect();
    let widths: Vec<f32> = labels.iter().map(|l| measure(l) + 2.0 * PAD).collect();
    let rows = button_rows(&widths, avail, GAP);
    let n = rows.iter().max().map_or(0, |r| r + 1);
    let used = if n == 0 { 0.0 } else { 10.0 + n as f32 * size.height() + (n - 1) as f32 * GAP };
    ui.ctx().data_mut(|d| d.insert_temp(small_now_id(), Small { used, ..s }));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(s.footer));
    child.set_clip_rect(s.footer.expand(2.0));
    child.painter().hline(s.footer.x_range(), s.footer.top() + 1.0, Stroke::new(1.0_f32, pal.row_rule()));
    let mut clicked = None;
    let mut right = vec![s.footer.right(); n];
    for (i, b) in buttons.iter().enumerate().rev() {
        let row = rows[i];
        let bottom = s.footer.bottom() - row as f32 * (size.height() + GAP);
        let rect = Rect::from_min_max(pos2(right[row] - widths[i], bottom - size.height()), pos2(right[row], bottom));
        right[row] = rect.left() - GAP;
        let resp = child.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| Button::new(&labels[i]).kind(b.parts().1).size(size).show(ui, pal)).inner;
        let resp = if labels[i] == b.parts().0 { resp } else { resp.on_hover_text(b.parts().0) };
        if resp.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

fn dialog_frame_id() -> egui::Id {
    egui::Id::unique("tmop-dialog-frame")
}

/// Whether a [`dialog`] is showing: one was drawn this frame or the one before (dialogs are drawn
/// after the pages, so a page asks about the previous frame). While one is, the page behind it
/// leaves the keyboard alone.
pub fn dialog_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<u64>(dialog_frame_id())).is_some_and(|shown| ctx.cumulative_frame_nr() <= shown + 1)
}

/// Dialog heading: an optional 48 px tinted icon box, the title in Light 22 (its highlighted pieces
/// Medium) and a 14 px paragraph below it. Pieces, so that no name in the title can change what is highlighted.
pub fn dialog_header(ui: &mut egui::Ui, pal: &Palette, icon: Option<(Icon, Color32)>, title: &[Piece], body: &str) {
    let fit = small(ui.ctx()).is_some();
    // The icon's box and glyph, the title and the text; less of each in a small window.
    let (side, glyph, big, text, gap) = if fit { (32.0, 16.0, 16.0, 13.0, 10.0) } else { (48.0, 22.0, 22.0, 14.0, 16.0) };
    if fit {
        ui.spacing_mut().item_spacing.y = 10.0;
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        if let Some((icon, color)) = icon {
            let (r, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
            ui.painter().rect_filled(r, 8.0, with_alpha(color, 0.14));
            // The thin lines of a part of the machine need more room than a cut drawing.
            let glyph = if super::cut_icons::part(icon).is_some() { (side * 2.0 / 3.0).round() } else { glyph };
            super::cut_icons::draw(ui.painter(), Rect::from_center_size(r.center(), vec2(glyph, glyph)), icon, color, pal.text);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let mut job = egui::text::LayoutJob::default();
            for part in title {
                let font = if part.mark { theme::semibold(big) } else { theme::light(big) };
                job.append(&part.text, 0.0, egui::TextFormat { font_id: font, color: pal.text, ..Default::default() });
            }
            job.wrap.max_width = ui.available_width();
            ui.label(job);
            if !body.is_empty() {
                ui.label(egui::RichText::new(body).font(theme::ui(text)).color(pal.text_dim));
            }
        });
    });
}

/// Facts in an inset box, two columns: `(label, value, value colour)`. Labels are 11 px uppercase,
/// values Light 17.
pub fn fact_box(ui: &mut egui::Ui, pal: &Palette, facts: &[(&str, &str, Option<Color32>)]) {
    if small(ui.ctx()).is_some() {
        // One line each, the value at the right.
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0 + facts.len() as f32 * 22.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 6.0, pal.well());
        for (i, (label, value, color)) in facts.iter().enumerate() {
            let y = rect.top() + 17.0 + i as f32 * 22.0;
            let l = widgets::text_fit(p, pos2(rect.left() + 10.0, y), Align2::LEFT_CENTER, label, theme::ui(12.0), pal.text_faint, rect.width() / 2.0 - 10.0);
            widgets::text_fit(p, pos2(rect.right() - 10.0, y), Align2::RIGHT_CENTER, value, theme::ui(13.0), color.unwrap_or(pal.text), rect.right() - l.right() - 20.0);
        }
        return;
    }
    let rows = facts.len().div_ceil(2);
    let h = 28.0 + rows as f32 * 40.0 + rows.saturating_sub(1) as f32 * 12.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 6.0, pal.well());
    p.rect_stroke(rect, 6.0, Stroke::new(1.0_f32, pal.row_rule()), egui::StrokeKind::Outside);
    let col_w = (rect.width() - 32.0 - 20.0) / 2.0;
    for (i, (label, value, color)) in facts.iter().enumerate() {
        let (c, r) = (i % 2, i / 2);
        let x = rect.left() + 16.0 + c as f32 * (col_w + 20.0);
        let y = rect.top() + 14.0 + r as f32 * 52.0;
        tracked_text(p, pos2(x, y), Align2::LEFT_TOP, &label.to_uppercase(), theme::ui(11.0), pal.text_faint, 0.12);
        widgets::text_fit(p, pos2(x, y + 16.0), Align2::LEFT_TOP, value, theme::light(17.0), color.unwrap_or(pal.text), col_w);
    }
}

/// A button of [`dialog_buttons`].
#[derive(Clone, Copy, Debug)]
pub enum DialogButton<'a> {
    Ghost(&'a str),
    Secondary(&'a str),
    Primary(&'a str),
    Danger(&'a str),
}

impl DialogButton<'_> {
    fn parts(&self) -> (&str, ButtonKind) {
        match self {
            DialogButton::Ghost(l) => (l, ButtonKind::Ghost),
            DialogButton::Secondary(l) => (l, ButtonKind::Secondary),
            DialogButton::Primary(l) => (l, ButtonKind::Primary),
            DialogButton::Danger(l) => (l, ButtonKind::DangerFill),
        }
    }
}

/// Right-aligned 44 px dialog buttons, in the order given (the last is at the right edge).
/// Returns the index clicked.
pub fn dialog_buttons(ui: &mut egui::Ui, pal: &Palette, buttons: &[DialogButton<'_>]) -> Option<usize> {
    if let Some(s) = small(ui.ctx()) {
        return small_buttons(ui, pal, buttons, s);
    }
    let mut clicked = None;
    ui.add_space(4.0);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), ButtonSize::Hero.height()), Layout::right_to_left(Align::Center), |ui| {
        for (i, b) in buttons.iter().enumerate().rev() {
            let (label, kind) = b.parts();
            if Button::new(label).kind(kind).size(ButtonSize::Hero).show(ui, pal).clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// A context-menu row (34 px, radius 4) with the label at the left and a mono shortcut `hint`
/// at the right; `danger` rows use the danger text colour. Closes the menu when clicked.
pub fn menu_item(ui: &mut egui::Ui, label: &str, hint: Option<&str>, danger: bool) -> bool {
    let w = ui.available_width().max(220.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
    let p = ui.painter();
    let v = ui.visuals();
    let (text, faint) = (v.text_color(), v.weak_text_color());
    if resp.hovered() {
        p.rect_filled(rect, 4.0, with_alpha(text, 0.07));
    }
    let color = if !danger {
        text
    } else if v.dark_mode {
        theme::RED_TEXT
    } else {
        theme::dim(theme::RED_TEXT, 0.62)
    };
    p.text(pos2(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, label, theme::ui(13.0), color);
    if let Some(h) = hint {
        p.text(pos2(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, h, theme::mono(11.0), faint);
    }
    let clicked = resp.clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// A popup below `widget_response` while `popup_id` is open (open and close it with
/// [`egui::Popup::toggle_id`] and [`egui::Popup::close_id`]), placed and sized like egui 0.29's
/// `popup_below_widget`: at least as wide as the widget, top-down justified, and always below it
/// (egui's `Popup` would otherwise flip it near the window edge).
pub fn popup_below_widget<R>(
    ui: &egui::Ui,
    popup_id: egui::Id,
    widget_response: &egui::Response,
    close_behavior: egui::PopupCloseBehavior,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let inner_width = widget_response.rect.width() - egui::Frame::popup(ui.style()).total_margin().sum().x;
    egui::Popup::from_response(widget_response)
        .id(popup_id)
        .open_memory(None)
        .close_behavior(close_behavior)
        .align(egui::RectAlign::BOTTOM_START)
        .align_alternatives(&[])
        .layout(Layout::top_down_justified(Align::LEFT))
        .width(inner_width)
        .show(|ui| {
            ui.set_min_width(inner_width);
            add_contents(ui)
        })
        .map(|r| r.inner)
}

/// `response.context_menu(add_contents)` as in egui 0.29: a click inside the menu leaves it open
/// (items close it with [`egui::Ui::close`]; since 0.32 any click closes it), and it opens below
/// and right of the pointer, pushed back inside the window where it would not fit (0.32+ would
/// pick another side of the pointer).
pub fn context_menu(response: &egui::Response, add_contents: impl FnOnce(&mut egui::Ui)) -> Option<egui::InnerResponse<()>> {
    egui::Popup::context_menu(response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::BOTTOM_START)
        .align_alternatives(&[])
        .show(add_contents)
}

/// Small mono heading of a context menu ("chrome.exe · PID 4821").
pub fn menu_header(ui: &mut egui::Ui, text: &str) {
    ui.add_space(2.0);
    let faint = ui.visuals().weak_text_color();
    ui.label(egui::RichText::new(text).font(theme::mono(11.0)).color(faint));
    ui.add_space(2.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(310.0, 100.0));
        let h = hsplit(r, &[1.0, 2.0], 10.0);
        assert_eq!(h[0].width(), 100.0);
        assert_eq!(h[1].left(), 110.0);
        let v = vsplit(r, &[20.0, -1.0, 30.0], 5.0);
        assert_eq!(v[1].height(), 40.0);
        assert_eq!(v[2].top(), 70.0);
    }

    #[test]
    fn two_stacked_cards_share_a_short_column() {
        // Room for both: the top card gets what it wants.
        assert_eq!(card_pair_heights(500.0, 14.0, 200.0, 80.0, 170.0), (200.0, 286.0));
        // Short column: the top card gives way down to its minimum, the bottom one gets the rest.
        assert_eq!(card_pair_heights(265.0, 14.0, 200.0, 80.0, 170.0), (81.0, 170.0));
        assert_eq!(card_pair_heights(251.0, 14.0, 200.0, 80.0, 170.0), (80.0, 157.0));
        // Nothing to share.
        assert_eq!(card_pair_heights(50.0, 14.0, 200.0, 80.0, 170.0), (36.0, 0.0));
    }

    #[test]
    fn a_list_keeps_its_rows_beside_a_panel() {
        // Plenty of room: the panel gets what it wants.
        assert_eq!(stacked_heights(600.0, 14.0, 240.0, MIN_LIST_H, 80.0), (346.0, 240.0));
        // Short window: the panel shrinks, the list keeps its minimum.
        assert_eq!(stacked_heights(273.0, 14.0, 240.0, MIN_LIST_H, 80.0), (160.0, 99.0));
        // No room for a useful panel: the list takes everything.
        assert_eq!(stacked_heights(200.0, 14.0, 240.0, MIN_LIST_H, 80.0), (200.0, 0.0));
        assert_eq!(stacked_heights(-5.0, 14.0, 240.0, MIN_LIST_H, 80.0), (0.0, 0.0));
    }

    fn frame(add: impl Fn(&egui::Context, &egui::Painter)) {
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |root| {
                egui::CentralPanel::default().show(root, |ui| add(&ctx, &ui.painter().clone()));
            }).drop_without_applying_deltas();
        }
    }

    /// Tiles flow into as many columns as fit; the strip hands out one inner rect per tile.
    #[test]
    fn tile_layouts() {
        frame(|_, p| {
            let pal = theme::DARK;
            let tiles: Vec<StatTile> = (0..5).map(|i| StatTile::new(format!("T{i}"), "1", "sub").bar(0.5, pal.accent)).collect();
            let wide = Rect::from_min_size(pos2(10.0, 10.0), vec2(1000.0, 400.0));
            assert_eq!(stat_grid(p, wide, &pal, &tiles, 190.0), STAT_TILE_H, "five 190 px tiles fit in one row of 1000 px");
            let narrow = Rect::from_min_size(pos2(10.0, 10.0), vec2(400.0, 400.0));
            assert_eq!(stat_grid(p, narrow, &pal, &tiles, 190.0), 3.0 * STAT_TILE_H + 2.0 * STAT_GAP, "two columns, three rows");
            assert_eq!(stat_grid(p, narrow, &pal, &[], 190.0), 0.0);
            let strip = tile_strip(p, Rect::from_min_size(pos2(0.0, 0.0), vec2(303.0, 80.0)), &pal, 3);
            assert_eq!(strip.len(), 3);
            assert!(strip[0].right() < strip[1].left() && strip[1].right() < strip[2].left(), "a hairline between tiles");
            let inner = section_card(p, Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 200.0)), &pal, "Events", "6");
            assert_eq!((inner.left(), inner.top(), inner.right(), inner.bottom()), (22.0, 40.0, 378.0, 182.0));
            let items = [("A".to_string(), "1".to_string(), false, None), ("B".to_string(), "2".to_string(), true, Some(pal.ok))];
            assert_eq!(kv_grid(p, Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 100.0)), &pal, &items, 100.0, 24.0), 48.0);
        });
    }

    /// Code boxes, filter boxes, menu rows and the floating bar lay out inside a page.
    #[test]
    fn controls_lay_out() {
        let ctx = egui::Context::default();
        let pal = theme::DARK;
        pal.apply(&ctx);
        theme::install_fonts(&ctx, None);
        let mut filter = String::new();
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    assert!(!code_box(ui, Lang::En, Rect::from_min_size(pos2(10.0, 10.0), vec2(300.0, 70.0)), &pal, "Path", "svchost.exe -k netsvcs"));
                    let r = widgets::search_box(ui, &mut filter, "Filter", 220.0, &pal);
                    assert!((r.rect.height() - 20.0).abs() < 40.0);
                    assert!(!menu_item(ui, "End task", Some("Del"), true));
                    menu_header(ui, "chrome.exe \u{b7} PID 4821");
                    floating_bar(ui, Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0)), "sel", |ui| ui.label("selected"));
                });
            }).drop_without_applying_deltas();
        }
    }

    /// The file dialog's executor finishes a future woken from another thread.
    #[cfg(not(windows))]
    #[test]
    fn block_on_waits_for_a_wake() {
        let (tx, rx) = std::sync::mpsc::channel::<std::task::Waker>();
        let mut polls = 0;
        let fut = std::future::poll_fn(|cx| {
            polls += 1;
            if polls == 1 {
                let _ = tx.send(cx.waker().clone());
                std::task::Poll::Pending
            } else {
                std::task::Poll::Ready(polls)
            }
        });
        let waker = std::thread::spawn(move || rx.recv().map(|w| w.wake()));
        assert_eq!(block_on(fut), 2);
        assert!(waker.join().unwrap().is_ok());
    }

    /// A report reaches the app once; the latest one wins.
    #[test]
    fn a_report_is_taken_once() {
        let ctx = egui::Context::default();
        assert_eq!(take_report(&ctx), None);
        report(&ctx, "first".into());
        report(&ctx, "Could not open C:\\x: denied".into());
        assert_eq!(take_report(&ctx).as_deref(), Some("Could not open C:\\x: denied"));
        assert_eq!(take_report(&ctx), None);
    }

    #[test]
    fn buttons_go_in_as_few_rows_as_fit() {
        assert_eq!(button_rows(&[70.0, 90.0, 100.0], 300.0, 6.0), [0, 0, 0]);
        // "Cancel" beside "End all", the long "End only ..." above them.
        assert_eq!(button_rows(&[70.0, 200.0, 160.0], 320.0, 6.0), [0, 1, 0]);
        assert_eq!(button_rows(&[320.0, 200.0, 320.0], 320.0, 6.0), [2, 1, 0]);
        assert!(button_rows(&[], 320.0, 6.0).is_empty());
    }

    #[test]
    fn dialog_pieces_draw() {
        frame(|ctx, _| {
            let pal = theme::DARK;
            let shown = dialog(ctx, "t", |ui| {
                dialog_header(ui, &pal, Some((Icon::Octagon, theme::RED)), &[Piece::words("End "), Piece::strong("chrome"), Piece::words(" and all "), Piece::strong("24 processes"), Piece::words("?")], "Unsaved data is lost.");
                fact_box(ui, &pal, &[("Frees about", "3.4 GB", Some(pal.ok)), ("Open windows", "3", None), ("System", "None affected", None)]);
                dialog_buttons(ui, &pal, &[DialogButton::Ghost("Cancel"), DialogButton::Secondary("End one"), DialogButton::Primary("Keep"), DialogButton::Danger("End all")])
            });
            assert_eq!(shown, Some(None));
            assert!(dialog_open(ctx), "the pages see that a dialog is showing");
        });
    }
}

