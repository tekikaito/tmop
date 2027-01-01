//! The compact mode (#441): one small page with the state of the PC, its busiest apps and a way
//! to end one, in a window of its own size ([`super::window_mode`]). The rail, the search and the
//! status bar are left out; "Full view" goes back to them.
//!
//! What the page says is what the Summary page says: the verdict, the levels and the app groups
//! come from the same place ([`App::assess`]).

use super::age_words::AgeWords;
use super::health::AppGroup;
use super::summary::{consumer_cell, consumers_empty, gpu_footer, ring_color, verdict_icon, Verdict};
use super::theme::{self, with_alpha, Palette};
use super::widgets::{self, Button, ButtonSize, Icon};
use super::window_mode::{fit_on_screen, Mode, Spot, WindowModes, FULL_MIN, FULL_SIZE};
use super::{chrome, fmt_hms, kit, placement, titlebar, App, Device, FrameData, Page};
use crate::i18n::Lang;
use crate::metrics::reading::{Total, NONE_TEXT};
use crate::process::{self, format_bytes, format_rate, Action, Column, ProcessRow};
use crate::settings::{self, WindowPos};
use crate::tr;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, TextFormat};
use std::time::Instant;

/// Space left and right of the page, and below it.
const PAD: f32 = 12.0;
/// The title bar TMOP draws itself where the system draws none ([`titlebar`]).
const TITLE_H: f32 = 32.0;
const ROW_H: f32 = 33.0;
const LIST_HEAD_H: f32 = 32.0;
/// The bar with the selected app takes what the rows leave, at least this.
const BAR_MIN_H: f32 = 46.0;
/// With room for fewer rows the rings give way to the low tiles.
const RING_ROWS: usize = 3;
/// From this width on all rings are in one row.
const ONE_ROW_W: f32 = 720.0;
/// The columns of the list.
const CPU_W: f32 = 56.0;
const MEMORY_W: f32 = 86.0;
/// "Full view" keeps its words while the verdict has this much room, or all it needs.
const SENTENCE_W: f32 = 170.0;

/// The inner size until the user picks another, and the smallest one: the readings alone, as low
/// as they go. `title`: TMOP draws the title bar.
pub fn default_size(title: bool) -> [f32; 2] {
    [380.0, 528.0 + if title { TITLE_H } else { 0.0 }]
}
pub fn min_size(title: bool) -> [f32; 2] {
    [360.0, 168.0 + if title { TITLE_H } else { 0.0 }]
}

/// Where a mode's window belongs. `here`: where the window is now, for a full view that has no
/// place yet; a compact one then stays where the window is.
pub(super) fn spot(w: &settings::Window, title: bool, mode: Mode, here: Option<WindowPos>) -> Spot {
    let (size, default, min, position) = match mode {
        Mode::Full => (w.size, FULL_SIZE, FULL_MIN, w.position),
        Mode::Compact => (w.compact_size, default_size(title), min_size(title), w.compact_position),
    };
    let size = size.filter(|s| s[0] > 0.0 && s[1] > 0.0).unwrap_or(default);
    let size = [size[0].max(min[0]), size[1].max(min[1])];
    let position = placement::usable(position, size[0]).or_else(|| {
        let at = here.filter(|_| mode == Mode::Full)?;
        // With the frame around it, roughly.
        let pixels = |v: f32| (v * at.scale).round() as i32;
        Some(fit_on_screen(at, [pixels(size[0] + 16.0), pixels(size[1] + 40.0)], &placement::screens()?))
    });
    Spot { position, size: Some(size) }
}

/// Puts what is known of `spot` into the settings of `mode`. True when that changed them.
fn keep_spot(w: &mut settings::Window, mode: Mode, spot: Spot) -> bool {
    let (position, size) = match mode {
        Mode::Full => (&mut w.position, &mut w.size),
        Mode::Compact => (&mut w.compact_position, &mut w.compact_size),
    };
    super::store(position, spot.position) | super::store(size, spot.size)
}

/// The window's last place and size when TMOP closes, also when they had not yet settled (#203).
pub(super) fn keep_last(w: &mut settings::Window, modes: &WindowModes) -> bool {
    keep_spot(w, modes.mode(), modes.latest())
}

/// What the command line says about the first window.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asked {
    /// `--window-size=`.
    pub size: Option<[f32; 2]>,
    /// `--maximized`.
    pub maximized: bool,
    /// `--screenshot=`.
    pub shot: bool,
    /// `--popout`: the popout alone, which has its own place and size.
    pub popout: bool,
    /// Something that is shown on a page of the full view ([`super::Launch::shows_page`]).
    pub page: bool,
}

/// How the first window opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub compact: bool,
    pub maximized: bool,
    /// Inner size, and the smallest one.
    pub size: [f32; 2],
    pub min: [f32; 2],
    pub position: Option<WindowPos>,
}

/// The main window opens as it was closed, in the mode used last, unless the command line asks for
/// something else: a size, the maximized window, a screenshot and a page are for the full view. A
/// saved place that no screen shows any more is left to the system.
pub fn start(w: &settings::Window, title: bool, asked: Asked) -> Start {
    let plain = !asked.popout && asked.size.is_none();
    let compact = w.compact && plain && !asked.maximized && !asked.shot && !asked.page;
    let mode = if compact { Mode::Compact } else { Mode::Full };
    let saved = if plain && !asked.shot { spot(w, title, mode, None) } else { Spot::default() };
    Start {
        compact,
        maximized: asked.maximized || (plain && !compact && w.maximized),
        size: asked.size.or(saved.size).unwrap_or(FULL_SIZE),
        min: if compact { min_size(title) } else { FULL_MIN },
        position: saved.position,
    }
}

// ------------------------------------------------------------------ layout

/// Where everything goes in a window.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub title: Option<Rect>,
    pub header: Rect,
    /// Rings, or the low tiles with a bar each.
    pub rings: bool,
    pub tiles: Vec<Rect>,
    pub network: Rect,
    /// Left out when not even one row fits.
    pub list: Option<List>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct List {
    pub card: Rect,
    pub head: Rect,
    pub rows: Vec<Rect>,
    pub bar: Rect,
}

/// The parts of the page in `window` for `tiles` resources.
pub fn layout(window: Rect, title: bool, tiles: usize) -> Layout {
    let (left, width) = (window.left() + PAD, (window.width() - 2.0 * PAD).max(0.0));
    let title = title.then(|| Rect::from_min_size(window.min, vec2(window.width(), TITLE_H)));
    let top = title.map_or(window.top(), |t| t.bottom());
    let cols = if width + 2.0 * PAD >= ONE_ROW_W { tiles } else { 2 }.max(1);
    let build = |rings: bool| {
        // Heights of the header, a tile, the network line; the gap and the space at the bottom.
        let (header_h, tile_h, network_h, gap, pad, cols) = if rings { (44.0, 82.0, 34.0, 8.0, PAD, cols) } else { (40.0, 80.0, 32.0, 6.0, 10.0, tiles.max(1)) };
        let header = Rect::from_min_size(pos2(left, top), vec2(width, header_h));
        let w = ((width - (cols - 1) as f32 * gap) / cols as f32).max(0.0);
        let place = |i: usize| {
            // The last one alone in its row gets all of it (three rings in two columns).
            let alone = i + 1 == tiles && i.is_multiple_of(cols) && cols > 1;
            Rect::from_min_size(pos2(left + (i % cols) as f32 * (w + gap), header.bottom() + (i / cols) as f32 * (tile_h + gap)), vec2(if alone { width } else { w }, tile_h))
        };
        let tiles: Vec<Rect> = (0..tiles).map(place).collect();
        let below = tiles.last().map_or(header.bottom(), |t| t.bottom() + gap);
        let network = Rect::from_min_size(pos2(left, below), vec2(width, network_h));
        let card = Rect::from_min_max(pos2(left, network.bottom() + gap), pos2(left + width, window.bottom() - pad));
        let n = ((card.height() - LIST_HEAD_H - BAR_MIN_H) / ROW_H).floor().max(0.0) as usize;
        let list = (n > 0).then(|| {
            let head = Rect::from_min_size(card.min, vec2(width, LIST_HEAD_H));
            let rows: Vec<Rect> = (0..n).map(|i| Rect::from_min_size(pos2(left, head.bottom() + i as f32 * ROW_H), vec2(width, ROW_H))).collect();
            List { card, head, bar: Rect::from_min_max(pos2(left, head.bottom() + n as f32 * ROW_H), card.max), rows }
        });
        Layout { title, header, rings, tiles, network, list }
    };
    let rings = build(true);
    if rings.list.as_ref().is_some_and(|l| l.rows.len() >= RING_ROWS) {
        rings
    } else {
        build(false)
    }
}

// ------------------------------------------------------------------ apps

/// What the list is sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Cpu,
    Memory,
}

/// The app picked in the list. It is this app only as long as one of its processes goes on: when
/// all of them have ended nothing is picked, also if the same program was started again since.
#[derive(Clone, Debug, PartialEq)]
pub struct Selected {
    key: String,
    /// PID and start time of its processes in the last sample.
    members: Vec<(u32, i64)>,
}

fn members(rows: &[ProcessRow], key: &str) -> Vec<(u32, i64)> {
    rows.iter().filter(|r| r.pid != 0 && r.name.to_lowercase() == key).map(|r| (r.pid, r.create_time)).collect()
}

impl Selected {
    pub fn new(rows: &[ProcessRow], key: &str) -> Option<Self> {
        let members = members(rows, key);
        (!members.is_empty()).then(|| Self { key: key.to_string(), members })
    }

    /// The same app in a later sample.
    pub fn follow(self, rows: &[ProcessRow]) -> Option<Self> {
        let now = Self::new(rows, &self.key)?;
        now.members.iter().any(|m| self.members.contains(m)).then_some(now)
    }
}

/// State of the compact page.
#[derive(Default)]
pub struct State {
    pub sort: SortBy,
    pub selected: Option<Selected>,
    /// The sample `selected` was last followed in.
    seq: u64,
}

/// What "End task" asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// `action` on the process in this row.
    Ask { action: Action, row: usize, tip: String },
    /// Not from here, and why.
    Off(String),
}

/// What "End task" does for the app `g`. It asks about the process the app started with
/// ([`AppGroup::root`]), never about the busiest one, which may be any of its children. With
/// several processes below that one the dialog offers it alone or its whole tree. A process of
/// the app outside that tree (a second, separate start) is not part of either.
///
/// Nothing of the system is ended from here: not an app with any process of it, and not a tree
/// with one, where only the root can be ended (`windows`: how the system names its own).
pub fn end_of(lang: Lang, g: &AppGroup, rows: &[ProcessRow], me: u32, windows: bool) -> End {
    let Some(root) = rows.get(g.root) else { return End::Off(tr!(lang, compact_exited).into()) };
    let of_system = |r: &ProcessRow| process::is_os_process(r) || process::is_system_account(r.user.as_deref()) || r.pid == if windows { 4 } else { 1 };
    let app: Vec<&ProcessRow> = rows.iter().filter(|r| r.pid != 0 && r.name.to_lowercase() == g.key).collect();
    if g.system || app.iter().any(|r| of_system(r)) {
        return End::Off(tr!(lang, compact_of_system, app = g.name.as_str()));
    }
    // Registry, protected programs and the like: Windows names no program file for them.
    if windows && root.path.is_none() {
        return End::Off(tr!(lang, compact_no_file, app = g.name.as_str()));
    }
    if root.pid == me {
        return End::Off(tr!(lang, compact_is_tmop).into());
    }
    let tree: Vec<&ProcessRow> = process::tree_of(rows, root.pid).into_iter().filter_map(|pid| rows.iter().find(|r| r.pid == pid)).collect();
    let system = tree.iter().filter(|r| of_system(r)).count();
    let all = g.count > 1 && tree.len() > 1 && system == 0;
    let (name, pid) = (root.name.as_str(), root.pid.to_string());
    let mut tip = vec![if all { tr!(lang, compact_end_tree_warning, name = name, pid = pid, n = tree.len() as u64) } else { tr!(lang, compact_end_warning, name = name, pid = pid) }];
    if system > 0 {
        tip.push(tr!(lang, compact_stays_warning, n = system as u64));
    }
    let outside = app.iter().filter(|r| !tree.iter().any(|t| t.pid == r.pid)).count();
    if outside > 0 {
        tip.push(tr!(lang, compact_others_warning, n = outside as u64));
    }
    End::Ask { action: if all { Action::EndTree } else { Action::EndTask }, row: g.root, tip: tip.join(". ") }
}

/// `groups` (busiest first, in the Summary page's calm order) in the order of `sort`.
pub fn sorted(groups: &[AppGroup], sort: SortBy) -> Vec<&AppGroup> {
    let mut order: Vec<&AppGroup> = groups.iter().collect();
    if sort == SortBy::Memory {
        order.sort_by(|a, b| b.memory.key().total_cmp(&a.memory.key()));
    }
    order
}

// ------------------------------------------------------------------ drawing

/// One resource.
struct Tile {
    /// Its view on Performance, which a click opens.
    device: Device,
    label: &'static str,
    /// Number and unit.
    value: (String, String),
    frac: f32,
    color: Color32,
    /// The line under the number, the longest form first.
    footer: Vec<String>,
    /// The value is a last reading, not one of now.
    held: bool,
}

/// A small heading in capitals; one too long for `w` is shortened.
fn caption(p: &egui::Painter, left_center: Pos2, text: &str, color: Color32, w: f32) {
    let text = text.to_uppercase();
    if widgets::tracked_width(p, &text, theme::ui(11.0), 0.12) <= w {
        widgets::tracked_text(p, left_center, Align2::LEFT_CENTER, &text, theme::ui(11.0), color, 0.12);
    } else {
        widgets::text_fit(p, left_center, Align2::LEFT_CENTER, &text, theme::ui(11.0), color, w);
    }
}

/// The number and its unit from `x` on, their bottom at `bottom`, smaller where they would not fit
/// in `w`.
fn value(p: &egui::Painter, x: f32, bottom: f32, t: &Tile, unit: f32, w: f32, pal: &Palette) {
    let width = |size: f32| widgets::text_width(p, &t.value.0, theme::light(size)) + if t.value.1.is_empty() { 0.0 } else { 3.0 + widgets::text_width(p, &t.value.1, theme::ui(unit)) };
    let size = [30.0, 27.0, 24.0, 21.0].into_iter().find(|s| width(*s) <= w).unwrap_or(18.0);
    let num = p.text(pos2(x, bottom + size * 0.23), Align2::LEFT_BOTTOM, &t.value.0, theme::light(size), if t.held { pal.text_faint } else { pal.text });
    if !t.value.1.is_empty() {
        p.text(pos2(num.right() + 3.0, bottom + unit * 0.23), Align2::LEFT_BOTTOM, &t.value.1, theme::ui(unit), pal.text_faint);
    }
}

/// The track of a ring or bar. The same wash is much stronger on a dark card than on a light one.
fn track(pal: &Palette) -> Color32 {
    with_alpha(pal.text, if pal.dark { 0.1 } else { 0.3 })
}

/// A card that opens a view of Performance: the wash under the pointer, and the click.
fn link_card(ui: &egui::Ui, r: Rect, device: Device, pal: &Palette) -> egui::Response {
    let resp = ui.interact(r, ui.scope_id().with(("compact-tile", device.key())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    widgets::card(ui.painter(), r, pal);
    if resp.hovered() {
        ui.painter().rect_filled(r.shrink(1.0), 9.0, pal.raise(0.04));
    }
    resp
}

/// What the tooltip of such a card ends with.
fn link_tip(lang: Lang, device: Device) -> String {
    tr!(lang, compact_tile_hint, view = device.title(lang))
}

/// Draws the tile; whether it was clicked.
fn draw_tile(ui: &egui::Ui, r: Rect, t: &Tile, rings: bool, fd: &FrameData<'_>) -> bool {
    let pal = &fd.value_pal();
    let resp = link_card(ui, r, t.device, &fd.pal);
    let p = ui.painter();
    let shown = if rings {
        widgets::ring(p, pos2(r.left() + 37.0, r.center().y), 21.0, 5.0, t.frac, t.color, track(&fd.pal));
        let (x, w) = (r.left() + 74.0, r.width() - 74.0 - 6.0);
        caption(p, pos2(x, r.top() + 17.0), t.label, pal.text_faint, w);
        value(p, x, r.top() + 51.0, t, 16.0, w, pal);
        // The longest form that fits, else the shortest a little smaller.
        let fits = |f: &&String| widgets::text_width(p, f, theme::mono(11.0)) <= w;
        let last = t.footer.last().map_or(NONE_TEXT, String::as_str);
        let (text, size) = t.footer.iter().find(fits).map_or((last, 10.0), |f| (f.as_str(), 11.0));
        widgets::text_fit(p, pos2(x, r.top() + 65.0), Align2::LEFT_CENTER, text, theme::mono(size), pal.text_dim, w);
        text
    } else {
        let (x, w) = (r.left() + 10.0, r.width() - 20.0);
        caption(p, pos2(x, r.top() + 16.0), t.label, pal.text_faint, w);
        value(p, x, r.top() + 53.0, t, 14.0, w, pal);
        let bar = Rect::from_min_size(pos2(x, r.top() + 65.0), vec2(w, 5.0));
        p.rect_filled(bar, 2.0, track(&fd.pal));
        if t.frac > 0.0 {
            p.rect_filled(Rect::from_min_size(bar.min, vec2((w * t.frac).max(3.0), bar.height())), 2.0, t.color);
        }
        ""
    };
    // What there was no room for.
    let unshown = t.footer.first().filter(|f| *f != shown).cloned();
    let tip: Vec<String> = unshown.into_iter().chain(fd.age.mark(fd.lang).map(|m| tr!(fd.lang, last_reading_warning, age = m))).chain(t.held.then(|| tr!(fd.lang, header_gpu_held).into())).chain([link_tip(fd.lang, t.device)]).collect();
    resp.on_hover_text(tip.join("\n")).clicked()
}

/// The verdict's headline in one line, its key word in `key`.
fn sentence(p: &egui::Painter, v: &Verdict, key: Color32, pal: &Palette, w: f32) -> std::sync::Arc<egui::Galley> {
    let h = &v.health;
    let (pre, post) = h.headline.split_once(h.emphasis.as_str()).unwrap_or((h.headline.as_str(), ""));
    let emphasis = &h.headline[pre.len()..h.headline.len() - post.len()];
    one_line(p, &[(pre, pal.text), (emphasis, key), (post, pal.text)], w)
}

/// The header's text, shortened to `w`.
fn one_line(p: &egui::Painter, parts: &[(&str, Color32)], w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    for &(text, color) in parts {
        job.append(text, 0.0, TextFormat::simple(theme::semibold(13.0), color));
    }
    job.wrap = egui::text::TextWrapping { max_width: w.max(8.0), max_rows: 1, break_anywhere: true, overflow_character: Some('\u{2026}') };
    p.layout_job(job)
}

impl App {
    /// The window's mode, its place and its size, once per frame. `keep`: remember them.
    pub(super) fn track_window_mode(&mut self, ctx: &egui::Context, keep: bool) {
        let (info, ppp, time) = ctx.input(|i| (i.viewport().clone(), i.pixels_per_point(), i.time));
        let (window, title) = (&self.settings.window, self.own_title_bar);
        let frame = self.modes.frame(&info, ppp, time, |mode| spot(window, title, mode, placement::current_position(&info, ppp)));
        for command in frame.commands {
            ctx.send_viewport_cmd(command);
        }
        if let Some(maximized) = frame.maximized.filter(|m| *m != self.settings.window.maximized) {
            self.settings.window.maximized = maximized;
            self.settings_dirty = true;
        }
        if keep {
            self.settings_dirty |= keep_spot(&mut self.settings.window, self.modes.mode(), frame.seen);
        }
        self.note_mode();
        if self.modes.moving() {
            ctx.request_repaint();
        }
    }

    /// TMOP opens in the mode used last.
    fn note_mode(&mut self) {
        let compact = self.modes.mode() == Mode::Compact;
        if self.settings.window.compact != compact {
            self.settings.window.compact = compact;
            self.settings_dirty = true;
        }
    }

    /// Changes between the full view and the compact mode.
    pub fn set_window_mode(&mut self, to: Mode) {
        let from = self.modes.mode();
        if from == to || self.popout_only {
            return;
        }
        let want = spot(&self.settings.window, self.own_title_bar, to, self.modes.latest().position);
        let last = self.modes.switch(to, want, to == Mode::Full && self.settings.window.maximized);
        if self.shot.is_none() {
            self.settings_dirty |= keep_spot(&mut self.settings.window, from, last);
        }
        self.note_mode();
    }

    /// Shows `page`, in the full view: the compact mode has no pages.
    pub fn open_page(&mut self, page: Page) {
        self.page = page;
        self.set_window_mode(Mode::Full);
    }

    /// The one page of the compact mode.
    pub fn compact_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let (v, groups) = self.assess(fd, Instant::now());
        if self.compact.seq != fd.snap.seq {
            self.compact.seq = fd.snap.seq;
            self.compact.selected = self.compact.selected.take().and_then(|s| s.follow(fd.rows));
        }
        let tiles = compact_tiles(fd, &v);
        let l = layout(ui.max_rect(), self.own_title_bar, tiles.len());
        if let Some(bar) = l.title {
            // The header too, where nothing is on it.
            titlebar::drag_area(ui, bar.union(l.header));
            let p = ui.painter();
            widgets::logo(p, pos2(bar.left() + 20.0, bar.center().y), 16.0, fd.pal.accent, fd.pal.text);
            p.text(pos2(bar.left() + 34.0, bar.center().y), Align2::LEFT_CENTER, crate::APP_NAME, theme::ui(12.0), fd.pal.text);
            titlebar::buttons(ui, bar.right() - 6.0, bar.center().y, 26.0, &fd.pal, fd.lang);
        }
        self.compact_header(ui, fd, l.header, &v);
        let mut open = None;
        for (t, r) in tiles.iter().zip(&l.tiles) {
            if draw_tile(ui, *r, t, l.rings, fd) {
                open = Some(t.device);
            }
        }
        if network_line(ui, l.network, fd) {
            open = Some(Device::Network);
        }
        // A dialog comes first: nothing here changes the window under it.
        if let Some(device) = open.filter(|_| !kit::dialog_open(ui.ctx())) {
            self.device = device;
            self.open_page(Page::Performance);
        }
        if let Some(list) = &l.list {
            self.compact_list(ui, fd, list, &groups);
        }
    }

    /// The verdict, the mark of a running recording, the pin and the way back to the full view.
    /// While the readings are old or gone it says that in place of the verdict (rule 258).
    fn compact_header(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>, r: Rect, v: &Verdict) {
        let (pal, lang) = (&fd.pal, fd.lang);
        let late = fd.age.mark(lang).map(|m| tr!(lang, last_readings_warning, age = m)).or_else(|| fd.age.no_readings(lang));
        let st = theme::status(pal);
        let p = ui.painter().clone();
        let cy = r.center().y;
        // The dialogs come first: nothing here changes the window under them.
        let idle = !kit::dialog_open(ui.ctx());
        let (glyph, color) = if late.is_some() { (Icon::Dots, pal.text_faint) } else { verdict_icon(&v.health, pal) };
        let left = r.left() + 26.0;
        let recording = self.recorder.is_recording().then(|| fmt_hms(self.recorder.elapsed().unwrap_or_default()));
        let recording_w = recording.as_ref().map_or(0.0, |t| 14.0 + widgets::text_width(&p, t, theme::mono(11.0)) + 8.0);
        let label_w = widgets::text_width(&p, tr!(lang, full_view), theme::semibold(13.0)) + 28.0 + 22.0;
        let pin_w = if self.caps.window_levels { 28.0 + 6.0 } else { 0.0 };
        let room = |button: f32| r.right() - button - 6.0 - pin_w - recording_w - left;
        // The button stays as it is while the sentence is another one.
        let whole = sentence(&p, v, color, pal, f32::INFINITY).size().x;
        let words = room(label_w) >= whole.min(SENTENCE_W);
        let button_w = if words { label_w } else { 28.0 };

        // The way back.
        let button = Rect::from_min_size(pos2(r.right() - button_w, cy - 14.0), vec2(button_w, 28.0));
        let full = if words {
            ui.scope_builder(egui::UiBuilder::new().max_rect(button), |ui| ui.add_enabled_ui(idle, |ui| Button::new(tr!(lang, full_view)).icon(Icon::Expand).size(ButtonSize::Compact).show(ui, pal)).inner).inner
        } else {
            chrome::icon_button(ui, button, "compact-full", Icon::Expand, pal, false, tr!(lang, full_view))
        };
        if full.clicked() && idle {
            self.set_window_mode(Mode::Full);
        }
        let mut right = button.left() - 6.0;
        // The pin, where the system knows window levels.
        if self.caps.window_levels {
            let on = self.settings.window.always_on_top;
            let pin = Rect::from_min_size(pos2(right - 28.0, cy - 14.0), vec2(28.0, 28.0));
            if chrome::icon_button(ui, pin, "compact-pin", Icon::Pin, pal, on, if on { tr!(lang, header_on_top_on) } else { tr!(lang, header_on_top) }).clicked() {
                self.settings.window.always_on_top = !on;
                self.settings_dirty = true;
            }
            right = pin.left() - 6.0;
        }
        if let Some(time) = recording {
            let mark = Rect::from_min_max(pos2(right - recording_w + 6.0, cy - 12.0), pos2(right, cy + 12.0));
            p.circle_filled(pos2(mark.left() + 5.0, cy), 4.0, st.danger);
            p.text(pos2(mark.left() + 13.0, cy), Align2::LEFT_CENTER, time, theme::mono(11.0), st.danger_text);
            let resp = ui.interact(mark, ui.scope_id().with("compact-recording"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!(lang, compact_recording_hint));
            if resp.clicked() && idle {
                self.open_page(Page::FlightRecorder);
            }
        }

        let icon = Rect::from_center_size(pos2(r.left() + 9.0, cy), vec2(18.0, 18.0));
        if glyph == Icon::Alert {
            widgets::draw_icon(&p, icon, glyph, color);
        } else {
            p.circle_stroke(icon.center(), 8.0, Stroke::new(1.6_f32, color));
            widgets::draw_icon(&p, Rect::from_center_size(icon.center(), vec2(11.0, 11.0)), glyph, color);
        }
        let galley = match &late {
            Some(text) => {
                // Without its time where a longer language has no room for the sentence; the tooltip has all of it.
                let short = if fd.age.is_gone() { tr!(lang, gone_status_warning) } else { text };
                let whole = one_line(&p, &[(text, pal.text_dim)], f32::INFINITY);
                if whole.size().x <= room(button_w) { whole } else { one_line(&p, &[(short, pal.text_dim)], room(button_w)) }
            }
            None => sentence(&p, v, color, pal, room(button_w)),
        };
        let text = Rect::from_min_size(pos2(left, cy - galley.size().y / 2.0), galley.size());
        p.galley(text.min, galley, pal.text);
        ui.interact(icon.union(text), ui.scope_id().with("compact-verdict"), Sense::hover()).on_hover_text(late.unwrap_or_else(|| format!("{}\n{}", v.health.headline, v.health.detail).trim().to_string()));
    }

    /// The busiest apps and the bar that ends the one picked.
    fn compact_list(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>, l: &List, groups: &[AppGroup]) {
        let (pal, lang) = (&fd.pal, fd.lang);
        let p = ui.painter().clone();
        widgets::card(&p, l.card, pal);
        let hand = egui::CursorIcon::PointingHand;
        let (left, right) = (l.card.left() + PAD, l.card.right() - PAD);
        let cpu_right = right - MEMORY_W;
        // The columns' heads sort.
        let cy = l.head.center().y;
        for (by, text, x, w) in [(SortBy::Cpu, "CPU", cpu_right, CPU_W), (SortBy::Memory, tr!(lang, compact_memory), right, MEMORY_W - 6.0)] {
            let resp = ui.interact(Rect::from_min_max(pos2(x - w, l.head.top()), pos2(x + 3.0, l.head.bottom())), ui.scope_id().with(("compact-sort", by == SortBy::Cpu)), Sense::click());
            let on = self.compact.sort == by;
            let color = if on { pal.accent } else if resp.hovered() { pal.text } else { pal.text_faint };
            let text = if on { format!("{} \u{2193}", text.to_uppercase()) } else { text.to_uppercase() };
            p.text(pos2(x, cy), Align2::RIGHT_CENTER, text, if on { theme::semibold(11.0) } else { theme::ui(11.0) }, color);
            if resp.on_hover_cursor(hand).on_hover_text(if by == SortBy::Cpu { tr!(lang, compact_sort_cpu) } else { tr!(lang, compact_sort_memory) }).clicked() {
                self.compact.sort = by;
            }
        }
        caption(&p, pos2(left, cy), tr!(lang, consumers), pal.text_faint, cpu_right - CPU_W - left - 6.0);
        p.hline(l.card.x_range(), l.head.bottom(), Stroke::new(1.0_f32, pal.card_stroke));

        let order = sorted(groups, self.compact.sort);
        if order.is_empty() {
            kit::empty_state(&p, Rect::from_min_max(l.head.left_bottom(), l.bar.right_top()), pal, consumers_empty(lang, fd.snap.seq));
        }
        for (i, (g, r)) in order.iter().zip(&l.rows).enumerate() {
            let resp = ui.interact(*r, ui.scope_id().with(("compact-app", &g.key)), Sense::click()).on_hover_cursor(hand);
            let picked = self.compact.selected.as_ref().is_some_and(|s| s.key == g.key);
            if picked {
                p.rect_filled(*r, 0.0, pal.selection);
                p.rect_filled(Rect::from_min_max(pos2(r.left(), r.top() + 6.0), pos2(r.left() + 2.0, r.bottom() - 6.0)), 1.0, pal.accent);
            } else if resp.hovered() {
                p.rect_filled(*r, 0.0, pal.raise(0.04));
            }
            if i > 0 {
                p.hline(r.x_range(), r.top(), Stroke::new(1.0_f32, pal.row_rule()));
            }
            let ink = |c: Color32| if picked { pal.text_on_selection(c) } else { c };
            let cy = r.center().y;
            let tex = g.icon.and_then(|i| fd.rows.get(i)).and_then(|r| self.icons.for_process(r.pid, r.path.as_deref()));
            widgets::icon_box(&p, Rect::from_center_size(pos2(left + 11.0, cy), vec2(22.0, 22.0)), pal, tex, g.name.chars().next().unwrap_or('?'));
            let (name_x, name_w) = (left + 32.0, cpu_right - CPU_W - left - 32.0 - 8.0);
            widgets::text_fit(&p, pos2(name_x, cy), Align2::LEFT_CENTER, &g.name, theme::semibold(13.0), ink(pal.text), name_w);
            for (col, x) in [(Column::Cpu, cpu_right), (Column::Memory, right)] {
                let (text, dim) = consumer_cell(col, g);
                let sorted = (col == Column::Cpu) == (self.compact.sort == SortBy::Cpu);
                p.text(pos2(x, cy), Align2::RIGHT_CENTER, text, if sorted { theme::mono_medium(12.0) } else { theme::mono(12.0) }, ink(if dim { pal.text_faint } else { pal.text_table() }));
            }
            let long = widgets::text_width(&p, &g.name, theme::semibold(13.0)) > name_w;
            let resp = if long { resp.on_hover_text(&g.name) } else { resp };
            if resp.clicked() {
                self.compact.selected = if picked { None } else { Selected::new(fd.rows, &g.key) };
            }
        }
        self.compact_bar(ui, fd, l.bar, groups);
    }

    /// The app picked, how many processes it has, and "End task". A message of the last action
    /// takes the place of the count for a while: there is no status bar.
    fn compact_bar(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>, r: Rect, groups: &[AppGroup]) {
        let (pal, lang) = (&fd.pal, fd.lang);
        let p = ui.painter().clone();
        p.rect_filled(r, egui::CornerRadius { sw: 10, se: 10, ..Default::default() }, pal.well());
        p.hline(r.x_range(), r.top(), Stroke::new(1.0_f32, pal.card_stroke));
        let app = self.compact.selected.as_ref().and_then(|s| groups.iter().find(|g| g.key == s.key));
        let end = app.map_or(End::Off(tr!(lang, compact_pick_first).into()), |g| end_of(lang, g, fd.rows, std::process::id(), cfg!(windows)));
        let button_w = widgets::text_width(&p, tr!(lang, end_task), theme::semibold(13.0)) + 28.0;
        let button = Rect::from_center_size(pos2(r.right() - 10.0 - button_w / 2.0, r.center().y), vec2(button_w, 32.0));
        let (on, tip) = match &end {
            End::Ask { tip, .. } => (!kit::dialog_open(ui.ctx()), tip.as_str()),
            End::Off(why) => (false, why.as_str()),
        };
        let resp = ui.scope_builder(egui::UiBuilder::new().max_rect(button), |ui| ui.add_enabled_ui(on, |ui| Button::primary(tr!(lang, end_task)).size(ButtonSize::Small).show(ui, pal)).inner).inner;
        let clicked = resp.on_hover_text(tip).on_disabled_hover_text(tip).clicked();

        let (x, w) = (r.left() + PAD, button.left() - 10.0 - r.left() - PAD);
        let message = self.fresh_status();
        let first = app.map(|g| g.name.clone());
        let second = message.clone().or_else(|| app.map(|g| tr!(lang, processes, n = g.count as u64)));
        let line = |y: f32, text: &str, font: FontId, color: Color32| widgets::text_fit(&p, pos2(x, y), Align2::LEFT_CENTER, text, font, color, w);
        let cy = r.center().y;
        match (&first, &second) {
            (Some(name), Some(below)) => {
                line(cy - 8.5, name, theme::semibold(13.0), pal.text);
                line(cy + 9.0, below, theme::mono(11.0), pal.text_dim);
            }
            (None, Some(message)) => {
                line(cy, message, theme::mono(11.0), pal.text_dim);
            }
            _ => {
                line(cy, tr!(lang, compact_pick), theme::ui(12.0), pal.text_faint);
            }
        }
        if let Some(message) = message {
            ui.interact(Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height())), ui.scope_id().with("compact-status"), Sense::hover()).on_hover_text(message);
        }
        if let (true, End::Ask { action, row, .. }) = (clicked, end) {
            if let Some(row) = fd.rows.get(row) {
                self.request(action, row.clone());
            }
        }
    }
}

/// The short name of a resource: a tile has less room than a page.
fn label(lang: Lang, device: Device) -> &'static str {
    match device {
        Device::Memory => tr!(lang, compact_memory),
        Device::Disk => tr!(lang, compact_disk),
        _ => device.title(lang),
    }
}

fn compact_tiles(fd: &FrameData<'_>, v: &Verdict) -> Vec<Tile> {
    let (s, st) = (fd.snap, theme::status(&fd.pal));
    let frac = |f: f32| (f / 100.0).clamp(0.0, 1.0);
    let number = |r: crate::metrics::reading::Reading<f32>| r.text_unit(|v| format!("{v:.0}"), "%");
    let tile = |device: Device, share: crate::metrics::reading::Reading<f32>, color, level, footer| Tile { device, label: label(fd.lang, device), value: number(share), frac: frac(share.bar()), color: ring_color(&st, color, level), footer, held: false };
    let in_use = s.memory.in_use();
    let memory = in_use.value().zip(s.memory.total_bytes().value()).map(|(u, t)| super::performance::bytes_pair(u, t));
    // The clock, or the base clock as such, in two lengths.
    let clock = s.cpu.clock();
    let shorter = s.cpu.base_mhz.filter(|b| *b > 0 && clock.value().is_none()).map(|b| tr!(fd.lang, cpu_base_clock, clock = crate::metrics::reading::ghz(b)));
    let cpu_footer: Vec<String> = [super::speed_text(fd.lang, clock, s.cpu.base_mhz).unwrap_or_else(|| NONE_TEXT.into())].into_iter().chain(shorter).collect();
    let mut tiles = vec![
        tile(Device::Cpu, fd.smooth.cpu_share(), fd.pal.accent, v.levels[0], cpu_footer),
        tile(Device::Memory, fd.smooth.memory_share(), fd.metric("memory"), v.levels[1], memory.into_iter().chain([in_use.text(|b| format_bytes(b as f64))]).collect()),
        tile(Device::Disk, fd.smooth.disk_share(), fd.metric("disk"), v.levels[2], vec![Total::of_reading(s.disk.read()).sum(Total::of_reading(s.disk.write())).text(format_rate)]),
    ];
    // No GPU at all: no tile, rather than a dash (#243, rule 42).
    if fd.gpu_shown() {
        let used = s.gpu.dedicated_used.filter(|_| !s.gpu.unified()).map(|b| format!("VRAM {}", format_bytes(b as f64)));
        let gpu = tile(Device::Gpu, fd.smooth.gpu_share(), fd.metric("gpu"), v.levels[3], [gpu_footer(fd.lang, &s.gpu)].into_iter().chain(used).collect());
        tiles.push(Tile { held: s.gpu.utilization_held(), ..gpu });
    }
    tiles
}

/// The network's rates; whether the line was clicked.
fn network_line(ui: &egui::Ui, r: Rect, fd: &FrameData<'_>) -> bool {
    let pal = &fd.value_pal();
    let resp = link_card(ui, r, Device::Network, &fd.pal);
    let p = ui.painter();
    let (cy, font) = (r.center().y, theme::mono_medium(13.0));
    let mut x = r.right() - PAD;
    for (arrow, rate) in [("\u{2191}", fd.snap.network.tx()), ("\u{2193}", fd.snap.network.rx())] {
        x = p.text(pos2(x, cy), Align2::RIGHT_CENTER, rate.text(format_rate), font.clone(), pal.text).left() - 6.0;
        x = p.text(pos2(x, cy), Align2::RIGHT_CENTER, arrow, font.clone(), pal.text_dim).left() - 14.0;
    }
    caption(p, pos2(r.left() + PAD, cy), label(fd.lang, Device::Network), pal.text_faint, x - r.left() - PAD);
    resp.on_hover_text(link_tip(fd.lang, Device::Network)).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::health::app_groups;

    fn window(w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(w, h))
    }

    /// Every part inside the window and none over another, at any size from the smallest on.
    #[test]
    fn the_parts_never_meet() {
        for title in [false, true] {
            let [min_w, min_h] = min_size(title);
            for w in (0..60).map(|i| min_w + 23.0 * i as f32) {
                for h in (0..80).map(|i| min_h + 13.0 * i as f32) {
                    for tiles in [3, 4] {
                        let l = layout(window(w, h), title, tiles);
                        let mut parts: Vec<Rect> = l.title.into_iter().chain([l.header, l.network]).chain(l.tiles.clone()).collect();
                        if let Some(list) = &l.list {
                            assert!(list.rows.iter().chain([&list.head, &list.bar]).all(|r| list.card.expand(0.01).contains_rect(*r)), "{w}x{h}");
                            assert!(list.bar.height() >= BAR_MIN_H - 0.01);
                            parts.extend(list.rows.iter().chain([&list.head, &list.bar]));
                        }
                        for (i, a) in parts.iter().enumerate() {
                            assert!(window(w, h).expand(0.01).contains_rect(*a) && a.width() > 50.0 && a.height() > 20.0, "{w}x{h}, {tiles} tiles: {a:?}");
                            assert!(parts[i + 1..].iter().all(|b| !a.shrink(0.01).intersects(*b)), "{w}x{h}, {tiles} tiles: part {i}");
                        }
                    }
                }
            }
        }
        // Smaller than allowed (a tiling window manager): no panic.
        for size in [(0.0, 0.0), (10.0, 400.0), (400.0, 10.0)] {
            layout(window(size.0, size.1), true, 4);
        }
    }

    #[test]
    fn the_height_picks_rings_rows_and_the_list() {
        let at = |w: f32, h: f32, tiles| {
            let l = layout(window(w, h), false, tiles);
            (l.rings, l.list.map_or(0, |l| l.rows.len()))
        };
        assert_eq!(at(380.0, 528.0, 4), (true, 5), "the usual size");
        assert_eq!(at(380.0, 168.0, 4), (false, 0), "the readings alone");
        assert_eq!(at(380.0, 861.0, 4), (true, 15));
        // The rings go before the list gets shorter than three rows, and the list when no row fits.
        assert_eq!(at(380.0, 455.0, 4), (true, 3));
        assert_eq!(at(380.0, 454.0, 4), (false, 6));
        assert_eq!(at(380.0, 285.0, 4), (false, 1));
        assert_eq!(at(380.0, 284.0, 4), (false, 0));
        // A wide window has all rings in one row.
        assert_eq!(at(720.0, 365.0, 4), (true, 3));
        // The same with TMOP's own title bar above.
        let [w, h] = min_size(true);
        assert_eq!(layout(window(w, h), true, 4).network.bottom(), h - 10.0);
        // Without a GPU the third ring has its row alone.
        let l = layout(window(380.0, 528.0), false, 3);
        assert_eq!((l.tiles[2].width(), l.tiles[1].width()), (356.0, 174.0));
    }

    fn row(pid: u32, parent_pid: u32, name: &str, cpu: f32, memory: u64) -> ProcessRow {
        ProcessRow { pid, parent_pid, create_time: pid as i64, name: name.into(), path: Some(format!("/opt/made/{name}")), user: Some("made".into()), cpu_pct: Some(cpu), private_working_set: Some(memory), ..Default::default() }
    }

    fn asked(rows: &[ProcessRow], key: &str) -> Option<(Action, u32)> {
        let groups = app_groups(rows, true);
        match end_of(Lang::En, groups.iter().find(|g| g.key == key).unwrap(), rows, 900_099, true) {
            End::Ask { action, row, .. } => Some((action, rows[row].pid)),
            End::Off(_) => None,
        }
    }

    #[test]
    fn end_task_asks_about_the_root_of_the_app() {
        // The busiest process is a child; the root is another one.
        let mut rows = vec![row(900_002, 900_001, "web.made", 80.0, 10), row(900_001, 7, "web.made", 1.0, 50), row(900_003, 900_002, "helper.made", 5.0, 5)];
        let g = &app_groups(&rows, true)[0];
        assert_eq!((rows[g.top].pid, rows[g.root].pid), (900_002, 900_001));
        assert_eq!(asked(&rows, "web.made"), Some((Action::EndTree, 900_001)));
        // One process: the plain dialog.
        assert_eq!(asked(&rows, "helper.made"), Some((Action::EndTask, 900_003)));
        // Two starts of the same program have no common tree: one of them, and it says so.
        rows = vec![row(900_001, 7, "note.made", 1.0, 50), row(900_002, 7, "note.made", 1.0, 10)];
        assert_eq!(asked(&rows, "note.made"), Some((Action::EndTask, 900_001)));
        let End::Ask { tip, .. } = end_of(Lang::En, &app_groups(&rows, true)[0], &rows, 1, true) else { panic!() };
        assert!(tip.contains("1 other process of this app"), "{tip}");
        // A tree and a separate start: the tree, without the other.
        rows.push(row(900_003, 900_001, "note.made", 1.0, 10));
        assert_eq!(asked(&rows, "note.made"), Some((Action::EndTree, 900_001)));
        let End::Ask { tip, .. } = end_of(Lang::En, &app_groups(&rows, true)[0], &rows, 1, true) else { panic!() };
        assert!(tip.contains("2 processes") && tip.contains("1 other process of this app"), "{tip}");
    }

    /// The tooltip of "End task" names the same process and the same numbers in every language.
    #[test]
    fn the_tooltip_says_the_same_in_german() {
        let host = |pid, parent, user: &str| ProcessRow { user: Some(user.into()), ..row(pid, parent, "host.made", 1.0, 1) };
        let system = if cfg!(windows) { r"NT AUTHORITY\SYSTEM" } else { "root" };
        let rows = vec![row(900_001, 7, "note.made", 1.0, 50), row(900_002, 900_001, "note.made", 1.0, 10), row(900_003, 7, "note.made", 1.0, 1)];
        let mixed = vec![rows[0].clone(), rows[1].clone(), host(900_004, 900_001, system)];
        let tip = |lang, rows: &[ProcessRow]| {
            let groups = app_groups(rows, true);
            match end_of(lang, groups.iter().find(|g| g.key == "note.made").unwrap(), rows, 1, true) {
                End::Ask { action, row, tip } => (action, rows[row].pid, tip),
                End::Off(why) => panic!("{why}"),
            }
        };
        let (en, de) = (tip(Lang::En, &rows), tip(Lang::De, &rows));
        assert_eq!((en.0, en.1), (de.0, de.1));
        assert_eq!(en.2, "End note.made (900001) alone or with all it started, 2 processes. Asks first. 1 other process of this app was started on its own and goes on");
        assert_eq!(de.2, "note.made (900001) allein beenden oder mit allem, was davon gestartet wurde (insgesamt 2 Prozesse). Fragt vorher nach. {n} weiterer Prozess dieser App wurde eigenst\u{e4}ndig gestartet und l\u{e4}uft weiter".replace("{n}", "1"));
        let (en, de) = (tip(Lang::En, &mixed), tip(Lang::De, &mixed));
        assert_eq!((en.0, en.1, de.0, de.1), (Action::EndTask, 900_001, Action::EndTask, 900_001));
        assert_eq!(en.2, "End note.made (900001). Asks first. What it started stays: 1 process of that belongs to the operating system");
        assert_eq!(de.2, "note.made (900001) beenden. Fragt vorher nach. Was davon gestartet wurde, l\u{e4}uft weiter: 1 Prozess davon geh\u{f6}rt zum Betriebssystem");
    }

    #[test]
    fn the_system_and_tmop_are_not_ended_from_here() {
        let rows = vec![row(4, 0, "System", 1.0, 1), ProcessRow { path: None, ..row(900_005, 0, "Registry", 1.0, 1) }, row(900_099, 0, "tmop.made", 1.0, 1), row(900_006, 0, "app.made", 1.0, 1)];
        assert_eq!(["system", "registry", "tmop.made", "app.made"].map(|k| asked(&rows, k).is_some()), [false, false, false, true]);
        // Off Windows a missing path says nothing, and PID 1 started everything.
        let groups = app_groups(&rows, true);
        assert!(matches!(end_of(Lang::En, groups.iter().find(|g| g.key == "registry").unwrap(), &rows, 900_099, false), End::Ask { .. }));
        let init = [row(1, 0, "init.made", 1.0, 1), row(900_002, 1, "x.made", 1.0, 1)];
        assert!(matches!(end_of(Lang::En, &app_groups(&init, true)[0], &init, 900_099, false), End::Off(_)));
    }

    /// One process of the system in an app is enough, whichever comes first and whatever TMOP could
    /// read of the others.
    #[test]
    fn an_app_with_a_process_of_the_system_is_not_ended() {
        let os_path = if cfg!(windows) { format!("{}\\System32\\host.exe", crate::platform::system_root().trim_end_matches('\\')) } else if cfg!(target_os = "macos") { "/System/host".into() } else { "/usr/sbin/host".into() };
        let (os, unread) = (Some(os_path), None);
        let own = Some("/opt/made/host.exe".to_string());
        let host = |pid, path: &Option<String>, memory| ProcessRow { path: path.clone(), user: None, ..row(pid, 7, "host.exe", 1.0, memory) };
        for paths in [[&unread, &os], [&os, &unread], [&own, &os], [&os, &own], [&os, &os]] {
            for memory in [[1, 50], [50, 1]] {
                let rows = [host(900_001, paths[0], memory[0]), host(900_002, paths[1], memory[1])];
                assert_eq!(asked(&rows, "host.exe"), None, "{paths:?} {memory:?}");
            }
        }
        assert!(asked(&[host(900_001, &own, 1), host(900_002, &own, 2)], "host.exe").is_some());
        // A system account, whatever the path.
        let account = if cfg!(windows) { r"NT AUTHORITY\SYSTEM" } else { "root" };
        assert_eq!(asked(&[host(900_001, &own, 9), ProcessRow { user: Some(account.into()), ..host(900_002, &own, 1) }], "host.exe"), None);
        // One in the tree of another app: that app's own root alone, and it says so.
        let rows = [row(900_001, 7, "shell.made", 1.0, 50), row(900_002, 900_001, "shell.made", 1.0, 10), ProcessRow { parent_pid: 900_002, ..host(900_003, &os, 1) }];
        assert_eq!(asked(&rows, "shell.made"), Some((Action::EndTask, 900_001)));
        let End::Ask { tip, .. } = end_of(Lang::En, &app_groups(&rows, true)[0], &rows, 1, true) else { panic!() };
        assert!(tip.contains("What it started stays: 1 process of that belongs to the operating system"), "{tip}");
        assert_eq!(asked(&rows[..2], "shell.made"), Some((Action::EndTree, 900_001)));
    }

    #[test]
    fn the_selection_ends_with_its_app() {
        let rows = vec![row(900_001, 0, "a.made", 1.0, 1), row(900_002, 0, "A.made", 1.0, 1), row(900_003, 0, "b.made", 1.0, 1)];
        let picked = Selected::new(&rows, "a.made").unwrap();
        // One process of it goes on, others come: still this app.
        let later = [rows[1].clone(), row(900_004, 0, "a.made", 1.0, 1), rows[2].clone()];
        let picked = picked.follow(&later).unwrap();
        assert_eq!(picked.members, [(900_002, 900_002), (900_004, 900_004)]);
        assert!(picked.clone().follow(&later[1..]).is_some());
        // All have ended: nothing is picked, also not when it was started again or a PID came back.
        assert_eq!(picked.clone().follow(&later[2..]), None);
        assert_eq!(picked.clone().follow(&[row(900_009, 0, "a.made", 1.0, 1)]), None);
        assert_eq!(picked.follow(&[ProcessRow { create_time: 5, ..row(900_002, 0, "a.made", 1.0, 1) }]), None);
        assert_eq!(Selected::new(&rows, "gone.made"), None);
    }

    #[test]
    fn the_list_sorts_by_cpu_or_memory() {
        let rows = vec![row(900_001, 0, "a", 9.0, 1), ProcessRow { private_working_set: None, ..row(900_002, 0, "b", 5.0, 0) }, row(900_003, 0, "c", 1.0, 30)];
        let groups = app_groups(&rows, true);
        let keys = |s| sorted(&groups, s).iter().map(|g| g.key.as_str()).collect::<Vec<_>>();
        assert_eq!(keys(SortBy::Cpu), ["a", "b", "c"]);
        assert_eq!(keys(SortBy::Memory), ["c", "a", "b"], "no reading comes last");
    }

    #[test]
    fn each_mode_has_a_size_from_the_start() {
        let mut w = settings::Window { size: None, position: None, compact_size: None, compact_position: None, ..Default::default() };
        assert_eq!(spot(&w, false, Mode::Full, None), Spot { position: None, size: Some(FULL_SIZE) });
        assert_eq!(spot(&w, true, Mode::Compact, None), Spot { position: None, size: Some([380.0, 560.0]) });
        (w.size, w.compact_size) = (Some([1000.0, 700.0]), Some([100.0, 300.0]));
        assert_eq!(spot(&w, false, Mode::Full, None).size, Some([1000.0, 700.0]));
        assert_eq!(spot(&w, false, Mode::Compact, None).size, Some([360.0, 300.0]), "never below the smallest");
    }

    fn at(x: i32) -> Option<WindowPos> {
        Some(WindowPos { x, y: 40, scale: 1.0 })
    }

    fn remembered(compact: bool, maximized: bool) -> settings::Window {
        settings::Window { compact, maximized, position: at(100), size: Some([1000.0, 700.0]), compact_position: at(200), compact_size: Some([400.0, 500.0]), ..Default::default() }
    }

    /// What is saved while the window is used, and when TMOP closes, goes to the mode shown.
    #[test]
    fn a_place_is_kept_for_its_own_mode() {
        let spot = Spot { position: at(300), size: Some([950.0, 650.0]) };
        for mode in [Mode::Full, Mode::Compact] {
            let mut want = remembered(false, true);
            if mode == Mode::Full {
                (want.position, want.size) = (spot.position, spot.size);
            } else {
                (want.compact_position, want.compact_size) = (spot.position, spot.size);
            }
            let mut w = remembered(false, true);
            assert!(keep_spot(&mut w, mode, spot) && !keep_spot(&mut w, mode, spot) && !keep_spot(&mut w, mode, Spot::default()));
            assert_eq!(w, want, "{mode:?}");
            // At the exit, from what the window last reported.
            let mut modes = WindowModes::new(mode, None, false, min_size(false));
            let rect = Rect::from_min_size(pos2(300.0, 40.0), vec2(950.0, 650.0));
            let info = egui::ViewportInfo { native_pixels_per_point: Some(1.0), outer_rect: Some(rect), inner_rect: Some(rect), ..Default::default() };
            assert_eq!(modes.frame(&info, 1.0, 0.0, |_| Spot::default()).seen, Spot::default(), "not settled yet");
            let mut w = remembered(false, true);
            assert!(keep_last(&mut w, &modes));
            assert_eq!(w, want, "{mode:?} at the exit");
        }
    }

    #[test]
    fn the_first_window_opens_in_the_mode_used_last() {
        // Any monitor: whether a place is on one is `placement`'s to say.
        let on_screen = |p: Option<WindowPos>, s: [f32; 2]| placement::usable(p, s[0]);
        let full = |maximized| Start { compact: false, maximized, size: [1000.0, 700.0], min: FULL_MIN, position: on_screen(at(100), [1000.0, 700.0]) };
        let none = Asked::default();
        assert_eq!(start(&remembered(false, false), false, none), full(false));
        assert_eq!(start(&remembered(false, true), false, none), full(true));
        // The full view's maximized state is not the compact window's.
        let compact = Start { compact: true, maximized: false, size: [400.0, 500.0], min: min_size(false), position: on_screen(at(200), [400.0, 500.0]) };
        assert_eq!(start(&remembered(true, true), false, none), compact);
        assert_eq!(start(&remembered(true, false), true, none).min, min_size(true));
        let fresh = settings::Window { compact: true, ..Default::default() };
        assert_eq!(start(&fresh, false, none).size, default_size(false));
        assert_eq!(start(&settings::Window::default(), false, none).size, FULL_SIZE);
        // What the command line asks for is in the full view.
        for compact in [false, true] {
            let w = remembered(compact, false);
            assert_eq!(start(&w, false, Asked { maximized: true, ..none }), full(true));
            assert_eq!(start(&w, false, Asked { page: true, ..none }), full(false));
            let sized = Asked { size: Some([500.0, 400.0]), ..none };
            let plain = Start { compact: false, maximized: false, size: FULL_SIZE, min: FULL_MIN, position: None };
            assert_eq!(start(&w, false, sized), Start { size: [500.0, 400.0], ..plain });
            assert_eq!(start(&w, false, Asked { shot: true, ..none }), plain);
            assert_eq!(start(&w, false, Asked { popout: true, ..none }), plain);
        }
        assert!(!start(&remembered(false, true), false, Asked { popout: true, ..none }).maximized);
        assert!(!start(&remembered(false, true), false, Asked { size: Some([500.0, 400.0]), ..none }).maximized);
    }

    #[test]
    fn what_is_shown_on_a_page_opens_the_full_view() {
        use crate::ui::Launch;
        let none = Launch::default;
        assert!(!none().shows_page() && !Launch { tray: true, record: Some((None, None)), ..none() }.shows_page());
        let text = || Some("x".to_string());
        for l in [
            Launch { start_page: Some(Page::Settings), ..none() },
            Launch { start_device: text(), ..none() },
            Launch { bench: Some(Vec::new()), ..none() },
            Launch { disk_scan: Some("x".into()), ..none() },
            Launch { docker_terminal: Some(("x".into(), None)), ..none() },
            Launch { docker_tab: text(), ..none() },
            Launch { engine_test: text(), ..none() },
            Launch { settings_section: text(), ..none() },
        ] {
            assert!(l.shows_page(), "{l:?}");
        }
    }

    /// No check mark while there is no verdict.
    #[test]
    fn the_verdicts_icon_is_neutral_without_one() {
        let health = |snap: &crate::metrics::Snapshot| crate::ui::health::health(snap, &[], Default::default());
        for pal in [theme::DARK, theme::LIGHT] {
            let mut s = crate::metrics::Snapshot::default();
            for seq in [0, 1, 9] {
                s.seq = seq;
                assert_eq!(verdict_icon(&health(&s), &pal), (Icon::Dots, pal.text_faint), "sample {seq}");
            }
            (s.cpu.total_pct, s.memory.total, s.memory.used_pct) = (Some(20.0), 1 << 30, Some(40.0));
            assert_eq!(verdict_icon(&health(&s), &pal), (Icon::Check, theme::status(&pal).ok));
            s.memory.used_pct = Some(95.0);
            assert_eq!(verdict_icon(&health(&s), &pal).0, Icon::Alert);
        }
    }
}
