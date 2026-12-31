//! The compact mode (#441): one small page with the state of the PC, its busiest apps and a way
//! to end one, in a window of its own size ([`super::window_mode`]). The rail, the search and the
//! status bar are left out; "Full view" goes back to them.
//!
//! What the page says is what the Summary page says: the verdict, the levels and the app groups
//! come from the same place ([`App::assess`]).

use super::health::{AppGroup, Level};
use super::summary::{consumer_cell, consumers_empty, gpu_footer, level_color, ring_color, Verdict};
use super::theme::{self, with_alpha, Palette};
use super::widgets::{self, Button, ButtonSize, Icon};
use super::window_mode::{fit_on_screen, Mode, Spot, FULL_MIN, FULL_SIZE};
use super::{chrome, fmt_hms, kit, placement, titlebar, App, FrameData, Page};
use crate::metrics::reading::{Total, NONE_TEXT};
use crate::process::{self, format_bytes, format_rate, Action, ProcessRow};
use crate::settings::{self, WindowPos};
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
pub fn end_of(g: &AppGroup, rows: &[ProcessRow], me: u32, windows: bool) -> End {
    let Some(root) = rows.get(g.root) else { return End::Off("It has exited.".into()) };
    if g.system {
        return End::Off(format!("{} is part of the operating system. The Processes page in the full view lists its processes.", g.name));
    }
    // System, Registry and the like: Windows names no program file for its own core processes.
    if windows && (root.pid <= 4 || root.path.is_none()) {
        return End::Off(format!("Windows names no program file for {}: it is part of the system or protected by it.", g.name));
    }
    if root.pid == me {
        return End::Off("This is TMOP itself.".into());
    }
    let tree = process::tree_of(rows, root.pid);
    if g.count == 1 || tree.len() < 2 {
        let others = if g.count > 1 { format!(". {} of this app were started on their own and go on", widgets::counted(g.count as u64 - 1, "other process", "other processes")) } else { String::new() };
        return End::Ask { action: Action::EndTask, row: g.root, tip: format!("End {} ({}). Asks first{others}", root.name, root.pid) };
    }
    let outside = rows.iter().filter(|r| r.pid != 0 && r.name.to_lowercase() == g.key && !tree.contains(&r.pid)).count();
    let outside = if outside > 0 { format!(". {} of this app were started on their own and go on", widgets::counted(outside as u64, "other process", "other processes")) } else { String::new() };
    End::Ask { action: Action::EndTree, row: g.root, tip: format!("End {} ({}) alone or with all it started, {}. Asks first{outside}", root.name, root.pid, widgets::counted(tree.len() as u64, "process", "processes")) }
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

fn draw_tile(ui: &egui::Ui, r: Rect, t: &Tile, rings: bool, pal: &Palette) {
    let p = ui.painter();
    widgets::card(p, r, pal);
    let shown = if rings {
        widgets::ring(p, pos2(r.left() + 37.0, r.center().y), 21.0, 5.0, t.frac, t.color, track(pal));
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
        p.rect_filled(bar, 2.0, track(pal));
        if t.frac > 0.0 {
            p.rect_filled(Rect::from_min_size(bar.min, vec2((w * t.frac).max(3.0), bar.height())), 2.0, t.color);
        }
        ""
    };
    // What there was no room for.
    let mut tip = t.footer.first().filter(|f| *f != shown).cloned().unwrap_or_default();
    if t.held {
        tip = [tip, chrome::HELD_READOUT.into()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
    }
    if !tip.is_empty() {
        ui.interact(r, ui.scope_id().with(("compact-tile", t.label)), Sense::hover()).on_hover_text(tip);
    }
}

/// The verdict's headline in one line, its key word in `key`.
fn sentence(p: &egui::Painter, v: &Verdict, key: Color32, pal: &Palette, w: f32) -> std::sync::Arc<egui::Galley> {
    let h = &v.health;
    let (pre, post) = h.headline.split_once(h.emphasis).unwrap_or((h.headline.as_str(), ""));
    let emphasis = &h.headline[pre.len()..h.headline.len() - post.len()];
    let mut job = egui::text::LayoutJob::default();
    for (text, color) in [(pre, pal.text), (emphasis, key), (post, pal.text)] {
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
            self.remember_spot(self.modes.mode(), frame.seen);
        }
        self.note_mode();
        if self.modes.moving() {
            ctx.request_repaint();
        }
    }

    /// Puts what is known of `spot` into the settings of `mode`.
    pub(super) fn remember_spot(&mut self, mode: Mode, spot: Spot) {
        let w = &mut self.settings.window;
        let (position, size) = match mode {
            Mode::Full => (&mut w.position, &mut w.size),
            Mode::Compact => (&mut w.compact_position, &mut w.compact_size),
        };
        self.settings_dirty |= super::store(position, spot.position) | super::store(size, spot.size);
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
            self.remember_spot(from, last);
        }
        self.note_mode();
    }

    /// Shows `page`, in the full view: the compact mode has no pages.
    pub fn open_page(&mut self, page: Page) {
        self.page = page;
        self.set_window_mode(Mode::Full);
    }

    /// The one page of the compact mode.
    pub(super) fn compact_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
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
            widgets::logo(p, pos2(bar.left() + 20.0, bar.center().y), 16.0, fd.pal.accent);
            p.text(pos2(bar.left() + 34.0, bar.center().y), Align2::LEFT_CENTER, crate::APP_NAME, theme::ui(12.0), fd.pal.text);
            titlebar::buttons(ui, bar.right() - 6.0, bar.center().y, 26.0, &fd.pal);
        }
        self.compact_header(ui, &fd.pal, l.header, &v);
        for (t, r) in tiles.iter().zip(&l.tiles) {
            draw_tile(ui, *r, t, l.rings, &fd.pal);
        }
        network_line(ui.painter(), l.network, fd);
        if let Some(list) = &l.list {
            self.compact_list(ui, fd, list, &groups);
        }
    }

    /// The verdict, the mark of a running recording, the pin and the way back to the full view.
    fn compact_header(&mut self, ui: &mut egui::Ui, pal: &Palette, r: Rect, v: &Verdict) {
        let st = theme::status(pal);
        let p = ui.painter().clone();
        let cy = r.center().y;
        // The dialogs come first: nothing here changes the window under them.
        let idle = !kit::dialog_open(ui.ctx());
        let color = level_color(&st, v.health.level);
        let left = r.left() + 26.0;
        let recording = self.recorder.is_recording().then(|| fmt_hms(self.recorder.elapsed().unwrap_or_default()));
        let recording_w = recording.as_ref().map_or(0.0, |t| 14.0 + widgets::text_width(&p, t, theme::mono(11.0)) + 8.0);
        let label_w = widgets::text_width(&p, "Full view", theme::semibold(13.0)) + 28.0 + 22.0;
        let pin_w = if self.caps.window_levels { 28.0 + 6.0 } else { 0.0 };
        let room = |button: f32| r.right() - button - 6.0 - pin_w - recording_w - left;
        let whole = sentence(&p, v, color, pal, f32::INFINITY).size().x;
        let words = room(label_w) >= whole.min(SENTENCE_W);
        let button_w = if words { label_w } else { 28.0 };

        // The way back.
        let button = Rect::from_min_size(pos2(r.right() - button_w, cy - 14.0), vec2(button_w, 28.0));
        let full = if words {
            ui.scope_builder(egui::UiBuilder::new().max_rect(button), |ui| ui.add_enabled_ui(idle, |ui| Button::new("Full view").icon(Icon::Expand).size(ButtonSize::Compact).show(ui, pal)).inner).inner
        } else {
            chrome::icon_button(ui, button, "compact-full", Icon::Expand, pal, false, "Full view")
        };
        if full.clicked() && idle {
            self.set_window_mode(Mode::Full);
        }
        let mut right = button.left() - 6.0;
        // The pin, where the system knows window levels.
        if self.caps.window_levels {
            let on = self.settings.window.always_on_top;
            let pin = Rect::from_min_size(pos2(right - 28.0, cy - 14.0), vec2(28.0, 28.0));
            if chrome::icon_button(ui, pin, "compact-pin", Icon::Pin, pal, on, if on { "Always on top: on" } else { "Always on top" }).clicked() {
                self.settings.window.always_on_top = !on;
                self.settings_dirty = true;
            }
            right = pin.left() - 6.0;
        }
        if let Some(time) = recording {
            let mark = Rect::from_min_max(pos2(right - recording_w + 6.0, cy - 12.0), pos2(right, cy + 12.0));
            p.circle_filled(pos2(mark.left() + 5.0, cy), 4.0, st.danger);
            p.text(pos2(mark.left() + 13.0, cy), Align2::LEFT_CENTER, time, theme::mono(11.0), st.danger_text);
            let resp = ui.interact(mark, ui.scope_id().with("compact-recording"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("The Flight Recorder is recording. Click to open it in the full view.");
            if resp.clicked() && idle {
                self.open_page(Page::FlightRecorder);
            }
        }

        let icon = Rect::from_center_size(pos2(r.left() + 9.0, cy), vec2(18.0, 18.0));
        if v.health.level == Level::Good {
            p.circle_stroke(icon.center(), 8.0, Stroke::new(1.6_f32, color));
            widgets::draw_icon(&p, Rect::from_center_size(icon.center(), vec2(11.0, 11.0)), Icon::Check, color);
        } else {
            widgets::draw_icon(&p, icon, Icon::Alert, color);
        }
        let galley = sentence(&p, v, color, pal, room(button_w));
        let text = Rect::from_min_size(pos2(left, cy - galley.size().y / 2.0), galley.size());
        p.galley(text.min, galley, pal.text);
        ui.interact(icon.union(text), ui.scope_id().with("compact-verdict"), Sense::hover()).on_hover_text(format!("{}\n{}", v.health.headline, v.health.detail).trim());
    }

    /// The busiest apps and the bar that ends the one picked.
    fn compact_list(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>, l: &List, groups: &[AppGroup]) {
        let pal = &fd.pal;
        let p = ui.painter().clone();
        widgets::card(&p, l.card, pal);
        let hand = egui::CursorIcon::PointingHand;
        let (left, right) = (l.card.left() + PAD, l.card.right() - PAD);
        let cpu_right = right - MEMORY_W;
        // The columns' heads sort.
        let cy = l.head.center().y;
        for (by, text, x, w) in [(SortBy::Cpu, "CPU", cpu_right, CPU_W), (SortBy::Memory, "Memory", right, MEMORY_W - 6.0)] {
            let resp = ui.interact(Rect::from_min_max(pos2(x - w, l.head.top()), pos2(x + 3.0, l.head.bottom())), ui.scope_id().with(("compact-sort", text)), Sense::click());
            let on = self.compact.sort == by;
            let color = if on { pal.accent } else if resp.hovered() { pal.text } else { pal.text_faint };
            let text = if on { format!("{} \u{2193}", text.to_uppercase()) } else { text.to_uppercase() };
            p.text(pos2(x, cy), Align2::RIGHT_CENTER, text, if on { theme::semibold(11.0) } else { theme::ui(11.0) }, color);
            if resp.on_hover_cursor(hand).on_hover_text(if by == SortBy::Cpu { "Sort by CPU" } else { "Sort by memory" }).clicked() {
                self.compact.sort = by;
            }
        }
        caption(&p, pos2(left, cy), "Top consumers", pal.text_faint, cpu_right - CPU_W - left - 6.0);
        p.hline(l.card.x_range(), l.head.bottom(), Stroke::new(1.0_f32, pal.card_stroke));

        let order = sorted(groups, self.compact.sort);
        if order.is_empty() {
            kit::empty_state(&p, Rect::from_min_max(l.head.left_bottom(), l.bar.right_top()), pal, consumers_empty(fd.snap.seq));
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
            for (col, x) in [("CPU", cpu_right), ("Memory", right)] {
                let (text, dim) = consumer_cell(col, g);
                let sorted = (col == "CPU") == (self.compact.sort == SortBy::Cpu);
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
        let pal = &fd.pal;
        let p = ui.painter().clone();
        p.rect_filled(r, egui::CornerRadius { sw: 10, se: 10, ..Default::default() }, pal.well());
        p.hline(r.x_range(), r.top(), Stroke::new(1.0_f32, pal.card_stroke));
        let app = self.compact.selected.as_ref().and_then(|s| groups.iter().find(|g| g.key == s.key));
        let end = app.map_or(End::Off("Select an app first.".into()), |g| end_of(g, fd.rows, std::process::id(), cfg!(windows)));
        let button_w = widgets::text_width(&p, "End task", theme::semibold(13.0)) + 28.0;
        let button = Rect::from_center_size(pos2(r.right() - 10.0 - button_w / 2.0, r.center().y), vec2(button_w, 32.0));
        let (on, tip) = match &end {
            End::Ask { tip, .. } => (!kit::dialog_open(ui.ctx()), tip.as_str()),
            End::Off(why) => (false, why.as_str()),
        };
        let resp = ui.scope_builder(egui::UiBuilder::new().max_rect(button), |ui| ui.add_enabled_ui(on, |ui| Button::primary("End task").size(ButtonSize::Small).show(ui, pal)).inner).inner;
        let clicked = resp.on_hover_text(tip).on_disabled_hover_text(tip).clicked();

        let (x, w) = (r.left() + PAD, button.left() - 10.0 - r.left() - PAD);
        let message = self.fresh_status();
        let first = app.map(|g| g.name.clone());
        let second = message.clone().or_else(|| app.map(|g| widgets::counted(g.count as u64, "process", "processes")));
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
                line(cy, "Select an app to end it", theme::ui(12.0), pal.text_faint);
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

fn compact_tiles(fd: &FrameData<'_>, v: &Verdict) -> Vec<Tile> {
    let (s, st) = (fd.snap, theme::status(&fd.pal));
    let frac = |f: f32| (f / 100.0).clamp(0.0, 1.0);
    let number = |r: crate::metrics::reading::Reading<f32>| r.text_unit(|v| format!("{v:.0}"), "%");
    let tile = |label, share: crate::metrics::reading::Reading<f32>, color, level, footer| Tile { label, value: number(share), frac: frac(share.bar()), color: ring_color(&st, color, level), footer, held: false };
    let in_use = s.memory.in_use();
    let memory = in_use.value().zip(s.memory.total_bytes().value()).map(|(u, t)| super::performance::bytes_pair(u, t));
    let mut tiles = vec![
        tile("CPU", fd.smooth.cpu_share(), fd.pal.accent, v.levels[0], vec![super::speed_text(s.cpu.clock(), s.cpu.base_mhz).unwrap_or_else(|| NONE_TEXT.into())]),
        tile("Memory", fd.smooth.memory_share(), fd.metric("memory"), v.levels[1], memory.into_iter().chain([in_use.text(|b| format_bytes(b as f64))]).collect()),
        tile("Disk", fd.smooth.disk_share(), fd.metric("disk"), v.levels[2], vec![Total::of_reading(s.disk.read()).sum(Total::of_reading(s.disk.write())).text(format_rate)]),
    ];
    // No GPU at all: no tile, rather than a dash (#243, rule 42).
    if fd.gpu_shown() {
        let used = s.gpu.dedicated_used.filter(|_| !s.gpu.unified()).map(|b| format!("VRAM {}", format_bytes(b as f64)));
        let gpu = tile("GPU", fd.smooth.gpu_share(), fd.metric("gpu"), v.levels[3], [gpu_footer(&s.gpu)].into_iter().chain(used).collect());
        tiles.push(Tile { held: s.gpu.utilization_held(), ..gpu });
    }
    tiles
}

fn network_line(p: &egui::Painter, r: Rect, fd: &FrameData<'_>) {
    let pal = &fd.pal;
    widgets::card(p, r, pal);
    let (cy, font) = (r.center().y, theme::mono_medium(13.0));
    let mut x = r.right() - PAD;
    for (arrow, rate) in [("\u{2191}", fd.snap.network.tx()), ("\u{2193}", fd.snap.network.rx())] {
        x = p.text(pos2(x, cy), Align2::RIGHT_CENTER, rate.text(format_rate), font.clone(), pal.text).left() - 6.0;
        x = p.text(pos2(x, cy), Align2::RIGHT_CENTER, arrow, font.clone(), pal.text_dim).left() - 14.0;
    }
    caption(p, pos2(r.left() + PAD, cy), "Network", pal.text_faint, x - r.left() - PAD);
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
        match end_of(groups.iter().find(|g| g.key == key).unwrap(), rows, 900_099, true) {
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
        let End::Ask { tip, .. } = end_of(&app_groups(&rows, true)[0], &rows, 1, true) else { panic!() };
        assert!(tip.contains("1 other process of this app"), "{tip}");
        // A tree and a separate start: the tree, without the other.
        rows.push(row(900_003, 900_001, "note.made", 1.0, 10));
        assert_eq!(asked(&rows, "note.made"), Some((Action::EndTree, 900_001)));
        let End::Ask { tip, .. } = end_of(&app_groups(&rows, true)[0], &rows, 1, true) else { panic!() };
        assert!(tip.contains("2 processes") && tip.contains("1 other process of this app"), "{tip}");
    }

    #[test]
    fn the_system_and_tmop_are_not_ended_from_here() {
        let rows = vec![row(4, 0, "System", 1.0, 1), ProcessRow { path: None, ..row(900_005, 0, "Registry", 1.0, 1) }, row(900_099, 0, "tmop.made", 1.0, 1), row(900_006, 0, "app.made", 1.0, 1)];
        assert_eq!(["system", "registry", "tmop.made", "app.made"].map(|k| asked(&rows, k).is_some()), [false, false, false, true]);
        let groups = app_groups(&rows, true);
        let app = AppGroup { system: true, ..groups.iter().find(|g| g.key == "app.made").unwrap().clone() };
        assert!(matches!(end_of(&app, &rows, 1, false), End::Off(why) if why.contains("operating system")));
        // Off Windows a missing path says nothing.
        assert!(matches!(end_of(&AppGroup { system: false, ..groups.iter().find(|g| g.key == "registry").unwrap().clone() }, &rows, 1, false), End::Ask { .. }));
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
}
