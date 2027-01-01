//! Summary page: is my PC healthy? A hero with the verdict, one card per resource, the apps
//! using the most and what started or ended lately. When the PC is under pressure it also says
//! what is going on and where the memory went.

use super::hardware::Hardware;
use super::disk_drives::{self, disk_menu};
use super::gpu_activity::{gpu_menu, GpuMenu};
use super::health::{self, app_groups, level_of, total_words, AppGroup, Bottleneck, Health, Level, CPU_LEVELS, DISK_LEVELS, GPU_LEVELS, MEMORY_LEVELS};
use super::theme::{self, lighten, with_alpha, Status};
use super::widgets::{self, Button, Icon};
use super::performance::PerfState;
use super::{kit, App, Device, FrameData, Page};
use super::age_words::AgeWords as _;
use crate::i18n::Lang;
use crate::metrics::reading::{pct0, Total, NONE_TEXT};
use crate::metrics::{GpuRead, History, Series};
use crate::pro::recorder::EventKind;
use crate::process::{format_bytes, format_rate, Action, Column, ProcessRow};
use crate::{tr, tr_pieces};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke};
use super::widgets::ScrollArea029 as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Space between the page's sections and between side-by-side cards.
const GAP_Y: f32 = 22.0;
const GAP_X: f32 = 14.0;
/// How long "This is expected" keeps the hero neutral.
const DISMISS: Duration = Duration::from_secs(30 * 60);
const RESOURCE_CARD_H: f32 = 163.0;
const CONSUMER_ROW_H: f32 = 44.0;
const EVENT_H: f32 = 46.0;
/// Height of the page's own buttons ([`PageButton`]).
const BUTTON_H: f32 = 38.0;

/// State of the Summary page.
#[derive(Default)]
pub struct SummaryState {
    /// The "What is my PC doing?" explanation is open.
    pub explain: bool,
    /// "This is expected": the hero stays neutral until then.
    pub dismissed_until: Option<Instant>,
    /// App groups averaged over a few samples, in a calm order.
    /// Shared with the Performance page's top CPU consumers.
    pub(super) steady: health::Steady,
}

/// Where a click on the page leads, applied after the page is drawn.
#[cfg_attr(test, derive(Debug, PartialEq))]
enum Go {
    Device(Device),
    /// Open Performance on this GPU.
    Gpu(String),
    GpuMenu(GpuMenu),
    /// Open Performance on this disk.
    Disk(String),
    /// Show the disks separately, or grouped.
    DisksSeparated(bool),
    Processes,
    /// Open Processes with this process selected.
    Select(u32, i64),
    /// Open Processes sorted by this column, busiest first.
    Sort(Column),
    /// Open Processes filtered by this image name.
    See(String),
    /// Ask to end the process tree of this row.
    End(usize),
    ToggleExplain,
    Dismiss,
    /// Open the Findings page (#336).
    Findings,
}

/// The parts of [`App`] a click on the page changes directly.
struct Clicked<'a> {
    page: &'a mut Page,
    device: &'a mut Device,
    perf: &'a mut PerfState,
    selected: &'a mut Option<(u32, i64)>,
    sort: &'a mut (Column, bool),
    filter: &'a mut String,
    jump: &'a mut Option<(u32, i64)>,
    summary: &'a mut SummaryState,
}

/// What a click leaves for [`App`] to do.
#[cfg_attr(test, derive(Debug, PartialEq))]
enum Then<'a> {
    GpuMenu(GpuMenu),
    DisksSeparated(bool),
    /// Run a process action, after its question where it has one ([`App::request`]).
    Request(Action, &'a ProcessRow),
}

/// What a click on the page does. Only what is listed here changes; everything else, the search,
/// sort and selection included, stays as it was.
///
/// - `Device(d)`: Performance on device `d`.
/// - `Gpu(id)`, `Disk(id)`: Performance on the GPU or disk device, with `id` as the one selected.
///   An `id` that is gone is kept; the page then shows the first one.
/// - `Processes`: Processes, as it was left. `Findings`: Findings.
/// - `Select(pid, created)`: Processes with that process selected, also when it has exited since
///   or has no known start time (0), the search emptied and the row to be brought into view
///   ([`super::show_process`]).
/// - `Sort(column)`: Processes sorted by `column`, largest first.
/// - `See(name)`: Processes searching for `name`.
/// - `ToggleExplain`: opens or closes "What is my PC doing?".
/// - `Dismiss`: "This is expected". The hero stays neutral for [`DISMISS`] from `now` and the
///   explanation closes.
/// - `GpuMenu`, `DisksSeparated`: nothing here, the menu entry is applied by [`App`].
/// - `End(i)`: asks to end the process tree of row `i` of `rows`; nothing when there is no such
///   row.
fn click<'a>(go: Go, s: Clicked<'_>, rows: &'a [ProcessRow], now: Instant) -> Option<Then<'a>> {
    match go {
        Go::Device(d) => {
            *s.device = d;
            *s.page = Page::Performance;
        }
        Go::Gpu(id) => {
            *s.device = Device::Gpu;
            s.perf.gpu_selected = Some(id);
            *s.page = Page::Performance;
        }
        Go::GpuMenu(m) => return Some(Then::GpuMenu(m)),
        Go::Disk(id) => {
            *s.device = Device::Disk;
            s.perf.disk_selected = Some(id);
            *s.page = Page::Performance;
        }
        Go::DisksSeparated(on) => return Some(Then::DisksSeparated(on)),
        Go::Processes => *s.page = Page::Processes,
        Go::Select(pid, created) => super::show_process((pid, created), s.selected, s.page, s.filter, s.jump),
        Go::Sort(col) => {
            *s.sort = (col, true);
            *s.page = Page::Processes;
        }
        Go::See(name) => {
            *s.filter = name;
            *s.page = Page::Processes;
        }
        Go::End(i) => return rows.get(i).map(|row| Then::Request(Action::EndTree, row)),
        Go::ToggleExplain => s.summary.explain = !s.summary.explain,
        Go::Findings => *s.page = Page::Findings,
        Go::Dismiss => {
            s.summary.dismissed_until = Some(now + DISMISS);
            s.summary.explain = false;
        }
    }
    None
}

/// Everything the sections need to know about the verdict.
pub(super) struct Verdict {
    pub(super) health: Health,
    /// Level of CPU, memory, disk and GPU.
    pub(super) levels: [Level; 4],
    /// Critical and not dismissed: tinted hero, warm backdrop.
    pressure: bool,
    /// The explanation sections are shown.
    explain: bool,
}

impl App {
    pub fn summary_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let pal = fd.pal;
        let now = Instant::now();
        // The findings link reads the loader: a read started on the Findings page finishes here too.
        let findings = super::findings_page::polled_link(fd.lang, &mut self.pro.findings, crate::findings::now_secs(), super::findings_page::local_offset());
        let (v, groups) = self.assess(fd, now);
        let last_played = self.last_played(fd);
        let mut game_click = None;
        let area = ui.max_rect();
        // The warm backdrop comes from the window's background (#291): while see-through the
        // whole background takes the tint instead (from the next frame's clear colour on).
        self.background.summary_pressure = v.pressure;
        if let Some([hi, mid, edge]) = super::summary_backdrop(&pal, self.background_opacity(), v.pressure) {
            // The page paints its own, warmer backdrop over the whole panel (margins included).
            let panel = egui::Rect::from_min_max(area.min - vec2(super::PAGE_PAD, 12.0), area.max + vec2(super::PAGE_PAD, super::PAGE_PAD));
            widgets::fill_radial_backdrop(ui.painter(), panel, hi, mid, edge);
        }
        let n_rows = ((area.height() - 540.0) / CONSUMER_ROW_H).floor().clamp(4.0, 6.0) as usize;
        let mut go = None;
        let mut end = area.bottom();
        let wide = kit::to_status_bar(area).with_max_x(area.right() + super::SCROLL_PAD);
        ui.scope_builder(egui::UiBuilder::new().max_rect(wide), |ui| {
            egui::ScrollArea::vertical().id_salt("summary-scroll").auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
                let top = ui.cursor().min;
                let w = ui.available_width() - super::SCROLL_PAD;
                let mut y = top.y;
                y += self.hero(ui, fd, top.x, y, w, &v, &findings, &mut go) + GAP_Y;
                // When something is wrong the four tiles of the explanation stand in for the cards.
                let tiles = v.health.level != Level::Good;
                if v.explain {
                    y += self.doing_card(ui, fd, top.x, y, w, &v, &groups, &mut go) + GAP_Y;
                    y += self.memory_row(ui, fd, top.x, y, w, &v, &groups, tiles, &mut go) + GAP_Y;
                }
                // What was played stands back while the page explains what is going on.
                if let Some(s) = last_played.as_ref().filter(|_| !v.explain) {
                    y += self.games_card(ui, fd, top.x, y, w, s, &mut game_click) + GAP_Y;
                }
                if !(v.explain && tiles) {
                    y += self.resource_cards(ui, fd, top.x, y, w, &v, &mut go) + GAP_Y;
                }
                y += self.consumers_row(ui, fd, top.x, y, w, &groups, n_rows, &mut go);
                kit::page_content(ui, top, vec2(w, y - top.y));
                end = y;
            });
        });
        // What the cards leave free above the status bar.
        if let Some(decor) = self.background_decor().filter(|_| !v.pressure) {
            let status = ui.ctx().content_rect().bottom() - super::STATUS_H;
            let free = Rect::from_min_max(pos2(area.left() - super::PAGE_PAD, end + 4.0), pos2(area.right() + super::PAGE_PAD, status));
            super::decor::draw(&ui.painter().with_clip_rect(free), decor, super::decor::Spot::Strip, free);
        }
        self.go(go, fd, now);
        if let Some(c) = game_click {
            self.clicked_on_games(c);
        }
    }

    /// The verdict and the app groups, busiest first: the same for this page and the compact mode.
    pub(super) fn assess(&mut self, fd: &FrameData<'_>, now: Instant) -> (Verdict, Vec<AppGroup>) {
        let groups = self.summary.steady.update(fd.snap.seq, app_groups(fd.rows, fd.show_self));
        let busiest = busiest_app(&groups).map(|g| (g.name.clone(), g.cpu));
        (self.verdict(fd, busiest, now), groups)
    }

    /// The verdict. How long each level has lasted is [`FrameData::lasting`], timed by sample
    /// stamps (rule 52), not by the frame clock.
    fn verdict(&mut self, fd: &FrameData<'_>, busiest: Option<(String, Total)>, now: Instant) -> Verdict {
        // When its readings are gone (rule 258) the page keeps the levels and the layout of the last
        // sample; what it says of them is replaced where it is drawn.
        let s = fd.taken;
        let levels = resource_levels(s, &fd.lasting);
        let st = &mut self.summary;
        let health = health::health_in(fd.lang, s, busiest, fd.lasting);
        if st.dismissed_until.is_some_and(|t| now >= t) {
            st.dismissed_until = None;
        }
        let dismissed = st.dismissed_until.is_some();
        let pressure = health.level == Level::Critical && !dismissed;
        Verdict { health, levels, pressure, explain: st.explain || pressure }
    }

    /// Applies the click the page recorded ([`click`], which says what each one does).
    fn go(&mut self, go: Option<Go>, fd: &FrameData<'_>, now: Instant) {
        let Some(go) = go else { return };
        let state = Clicked { page: &mut self.page, device: &mut self.device, perf: &mut self.perf, selected: &mut self.selected, sort: &mut self.sort, filter: &mut self.filter, jump: &mut self.proc.jump, summary: &mut self.summary };
        match click(go, state, fd.rows, now) {
            Some(Then::GpuMenu(m)) => self.apply_gpu_menu(m),
            Some(Then::DisksSeparated(on)) => self.apply_disk_menu(on),
            Some(Then::Request(action, row)) => self.request(action, row.clone()),
            None => {}
        }
    }

    // ------------------------------------------------------------------ hero

    /// The health hero. Returns its height.
    #[allow(clippy::too_many_arguments)]
    fn hero(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, x: f32, y: f32, w: f32, v: &Verdict, findings: &super::findings_page::Link, go: &mut Option<Go>) -> f32 {
        let (pal, lang) = (fd.pal, fd.lang);
        let st = theme::status(&pal);
        let h = &v.health;
        let p = ui.painter().clone();
        let (pad_x, pad_y, ring) = (36.0, 28.0, 150.0);
        let inner_w = w - 2.0 * pad_x;
        let key_color = level_color(&st, h.level);
        // What the button does.
        let (label, primary, action) = hero_action(lang, v.pressure, h.bottleneck);
        // The explanation opens below the card and closes again; the resource's users are on another page.
        let (icon, trail) = match (primary, v.explain) {
            (true, _) => (Icon::List, Icon::ChevronRight),
            (false, true) => (Icon::Chart, Icon::ChevronUp),
            (false, false) => (Icon::Chart, Icon::ChevronDown),
        };
        let button = PageButton { label, icon: Some(icon), trail: Some(trail), primary, open: !primary && v.explain, flat: self.settings.appearance.flat_icons };
        let bw = button.width(&p);
        let wide = inner_w - ring - 36.0 - bw - 36.0 >= 320.0;
        let text_w = if wide { inner_w - ring - 36.0 - bw - 36.0 } else { (inner_w - ring - 36.0).max(200.0) };

        // Headline with the key word highlighted, the detail and the legend.
        let (pre, post) = match h.headline.find(&h.emphasis) {
            Some(i) => (&h.headline[..i], &h.headline[i + h.emphasis.len()..]),
            None => (h.headline.as_str(), ""),
        };
        let h1 = rich(&p, &[(pre, theme::light(44.0), pal.text), (h.emphasis.as_str(), theme::ui(44.0), key_color), (post, theme::light(44.0), pal.text)], text_w, 46.0);
        // A drawing stands between the text and the button, not while something is wrong.
        let decor = self.decor().filter(|_| wide && !v.pressure);
        let para_w = text_w.min(if decor.is_some() { 530.0 } else { 580.0 });
        let para = rich(&p, &[(h.detail.as_str(), theme::ui(15.0), pal.text_dim)], para_w, 22.5);
        // Room for two lines either way, so the card does not change height when the detail wraps.
        let para_h = para.size().y.max(2.0 * 22.5);
        let cpu_c = ring_color(&st, pal.accent, v.levels[0]);
        let mem_c = ring_color(&st, fd.metric("memory"), v.levels[1]);
        let disk_c = ring_color(&st, fd.metric("disk"), v.levels[2]);
        let gpu_c = ring_color(&st, fd.metric("gpu"), v.levels[3]);
        let gpu = fd.gpu_shown();
        let gone = fd.age.no_readings(fd.lang);
        let mut items = vec![
            (format!("CPU {}", fd.smooth.cpu_share().text(pct0)), cpu_c, v.levels[0]),
            (format!("{} {}", tr!(lang, device_memory), fd.smooth.memory_share().text(pct0)), mem_c, v.levels[1]),
            (format!("{} {}", tr!(lang, device_disk), fd.smooth.disk_share().text(pct0)), disk_c, v.levels[2]),
        ];
        // No GPU at all: no GPU item and no ring, rather than a dash (#243, rule 42).
        if gpu {
            items.push((format!("GPU {}", fd.smooth.gpu_share().text(pct0)), gpu_c, v.levels[3]));
        }
        let font = theme::ui(12.0);
        // Dashes keep the room of the last figures, so nothing moves.
        let t = fd.taken;
        let last = [t.cpu.total(), t.memory.used(), t.disk.active(), t.gpu.utilization()].map(|r| r.text(pct0));
        let room = |i: usize, text: &str| widgets::text_width(&p, &if gone.is_some() { text.replace(NONE_TEXT, &last[i]) } else { text.to_string() }, font.clone());
        let widths: Vec<f32> = items.iter().enumerate().map(|(i, (t, _, l))| 16.0 + room(i, t) + if *l == Level::Good { 0.0 } else { 14.0 }).collect();
        let legend_w = widths.iter().sum::<f32>() + 22.0 * (items.len() - 1) as f32;
        let legend_rows = if legend_w <= text_w { 1 } else { 2 };
        let legend_h = legend_rows as f32 * 16.0 + (legend_rows - 1) as f32 * 6.0;

        let text_h = 14.0 + 8.0 + h1.size().y + 12.0 + para_h + 18.0 + legend_h;
        let main_h = ring.max(text_h);
        let content_h = main_h + if wide { 0.0 } else { 16.0 + BUTTON_H };
        let rect = Rect::from_min_size(pos2(x, y), vec2(w, content_h + 2.0 * pad_y));
        if v.pressure {
            widgets::tinted_card(&p, rect, &pal, st.danger);
        } else {
            widgets::card(&p, rect, &pal);
        }

        if let Some(decor) = decor {
            let text_right = rect.left() + pad_x + ring + 36.0 + para_w.max(h1.size().x).max(legend_w.min(text_w));
            let button_left = rect.right() - pad_x - bw;
            // Clear of the link at the top right.
            let hero = Rect::from_min_max(pos2(text_right + 8.0, rect.top() + 34.0), pos2(button_left - 10.0, rect.bottom() - 1.0));
            super::decor::draw(&p, decor, super::decor::Spot::Hero, hero);
            let below = rect.top() + pad_y + main_h / 2.0 + BUTTON_H / 2.0 + 8.0;
            super::decor::draw(&p, decor, super::decor::Spot::Corner, Rect::from_min_max(pos2(button_left, below), rect.max - vec2(1.0, 1.0)));
        }

        // The four rings with the verdict's glyph in the middle.
        let cx = rect.left() + pad_x + ring / 2.0;
        let cy = rect.top() + pad_y + main_h / 2.0;
        let k = ring / 120.0;
        let frac = |f: f32| (f / 100.0).clamp(0.0, 1.0);
        let fracs = [(frac(fd.smooth.cpu_share().bar()), cpu_c), (frac(fd.smooth.memory_share().bar()), mem_c), (frac(fd.smooth.disk_share().bar()), disk_c), (frac(fd.smooth.gpu_share().bar()), gpu_c)];
        let fracs = &fracs[..if gpu { 4 } else { 3 }];
        widgets::rings(&p, pos2(cx, cy), &[52.0 * k, 44.0 * k, 36.0 * k, 28.0 * k], 5.0 * k, fracs, with_alpha(pal.text, 0.07));
        if gone.is_some() {
            p.text(pos2(cx, cy), Align2::CENTER_CENTER, NONE_TEXT, theme::light(28.0), pal.text_faint);
        } else {
            let (glyph, glyph_c) = verdict_icon(h, &pal);
            let glyph_s = if glyph == Icon::Alert { 30.0 } else { 26.0 };
            widgets::draw_icon(&p, Rect::from_center_size(pos2(cx, cy), vec2(glyph_s, glyph_s)), glyph, glyph_c);
        }

        // Text column.
        let tx = rect.left() + pad_x + ring + 36.0;
        let mut ty = rect.top() + pad_y + (main_h - text_h) / 2.0;
        let mut label_text = if v.pressure { tr!(lang, hero_title_pressure) } else { tr!(lang, hero_title) }.to_uppercase();
        // The recorded problems (#336), at the top right: a link to the Findings page.
        let link = findings.text();
        let link_need = widgets::text_width(&p, link, theme::ui(12.0)) + 4.0;
        // How old the values are (rule 258), where the link keeps its width beside it; the cards below
        // say it in any case.
        if fd.age.is_old() {
            let marked = fd.age.after(lang, &label_text);
            if tx + widgets::tracked_width(&p, &marked, theme::ui(11.0), 0.16) + 24.0 + link_need <= rect.right() - pad_x {
                label_text = marked;
            }
        }
        let label_r = widgets::tracked_text(&p, pos2(tx, ty), Align2::LEFT_TOP, &label_text, theme::ui(11.0), pal.text_faint, 0.16);
        let link_w = link_need.min(rect.right() - pad_x - label_r.right() - 24.0);
        if link_w > 60.0 {
            let hit = Rect::from_min_size(pos2(rect.right() - pad_x - link_w, rect.top() + 12.0), vec2(link_w, 20.0));
            let resp = ui.interact(hit, ui.scope_id().with("findings-link"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(findings.tooltip());
            let color = if resp.hovered() { lighten(st.info, 0.25) } else { st.info };
            widgets::text_fit(&p, pos2(hit.right(), hit.center().y), Align2::RIGHT_CENTER, link, theme::ui(12.0), color, link_w);
            if resp.clicked() {
                *go = Some(Go::Findings);
            }
        }
        ty += 14.0 + 8.0;
        let h1_y = ty;
        ty += h1.size().y + 12.0;
        if let Some(text) = &gone {
            p.galley(pos2(tx, h1_y), fitted(&p, text, 44.0, pal.text, text_w, h1.size().y), pal.text);
        } else {
            p.galley(pos2(tx, h1_y), h1.clone(), pal.text);
            p.galley(pos2(tx, ty), para.clone(), pal.text_dim);
        }
        ty += para_h + 18.0;
        let mut lx = tx;
        let mut ly = ty + 8.0;
        for (i, ((text, color, level), iw)) in items.iter().zip(&widths).enumerate() {
            if legend_rows == 2 && i == 2 {
                lx = tx;
                ly += 22.0;
            }
            p.circle_filled(pos2(lx + 4.0, ly), 4.0, *color);
            let r = p.text(pos2(lx + 16.0, ly), Align2::LEFT_CENTER, text, font.clone(), fd.value_pal().text_dim);
            marker(&p, pos2(r.right() + 10.0, ly), *level, *color);
            lx += iw + 22.0;
        }

        // The button: at the right, or under the text when the card is narrow.
        let at = if wide { pos2(rect.right() - pad_x - bw, cy - BUTTON_H / 2.0) } else { pos2(tx, rect.top() + pad_y + main_h + 16.0) };
        let clicked = kit::row_ui(ui, Rect::from_min_size(at, vec2(bw + 4.0, BUTTON_H)), |ui| button.show(ui, &pal).clicked());
        if clicked {
            *go = Some(action);
        }
        rect.height()
    }

    // ------------------------------------------------------------------ resource cards

    /// One card per resource; a click opens its Performance page. Returns the height.
    #[allow(clippy::too_many_arguments)]
    fn resource_cards(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, x: f32, y: f32, w: f32, v: &Verdict, go: &mut Option<Go>) -> f32 {
        let (pal, lang) = (fd.pal, fd.lang);
        let s = fd.snap;
        let p = ui.painter().clone();
        let net = net_total(fd.hist);
        let net_peak = net.max().max(1024.0 * 100.0);
        let frac = |f: f32| (f / 100.0).clamp(0.0, 1.0);
        // Under the CPU: the CPU's and the board's readings, not a GPU's.
        let temp = s.thermal.board_max_c().map(|c| self.temp(c));
        // The current clock, else the base clock marked as such (#243, rule 38).
        // The shorter word for the base clock, where the age of an old value leaves no room for the longer one.
        let base = s.cpu.base_mhz.filter(|b| *b > 0 && s.cpu.clock().value().is_none());
        let shorter = base.map(|b| cpu_footer(Some(tr!(lang, cpu_base_clock, clock = crate::metrics::reading::ghz(b))), temp.clone()));
        let cpu_footer = cpu_footer(super::speed_text(lang, s.cpu.clock(), s.cpu.base_mhz), temp);
        let gpu_footer = gpu_footer(lang, &s.gpu);
        // No reading: a dash and no unit (#243, rule 39).
        let (net_value, net_unit) = split_unit(&s.network.total().text(format_rate));
        let disk_value = fd.smooth.disk_share().text_unit(|v| format!("{v:.0}"), "%");
        let gpu_value = fd.smooth.gpu_share().text_unit(|v| format!("{v:.0}"), "%");
        let st = theme::status(&pal);
        let lc = |base: Color32, l: Level| ring_color(&st, base, l);
        // No GPU at all: no GPU card, rather than a card of dashes (#243, rule 42).
        let gpu_cards: Vec<Res<'_>> = if !fd.gpu_shown() {
            Vec::new()
        } else if fd.gpus_separated {
            s.gpu
                .adapters
                .iter()
                .enumerate()
                .filter_map(|(i, a)| {
                    let series = fd.hist.gpu_adapter(&a.id)?;
                    let color = lc(fd.metric("gpu"), fd.taken.gpu.adapters[i].utilization().value().map_or(Level::Good, |u| level_of(u, GPU_LEVELS)));
                    let memory = gpu_memory_footer(lang, a.dedicated_used, a.dedicated_total, a.shared_used, a.unified).map(|m| format!("{m} \u{b7} ")).unwrap_or_default();
                    Some(Res {
                        label: format!("GPU {i}"),
                        device: Device::Gpu,
                        frac: frac(a.utilization().bar()),
                        color,
                        value: a.utilization().text_unit(|v| format!("{v:.0}"), "%"),
                        hardware: Hardware::Gpu,
                        lines: vec![(series, color, (0.0, 100.0))],
                        // Asleep said first, where the footer is never cut off (rule 44).
                        footer: format!("{}{memory}{}", read_mark(lang, a.read), a.name),
                        one: Some(a.id.clone()),
                    })
                })
                .collect()
        } else {
            vec![Res {
                label: "GPU".into(),
                device: Device::Gpu,
                frac: frac(fd.smooth.gpu_share().bar()),
                color: lc(fd.metric("gpu"), v.levels[3]),
                value: gpu_value,
                hardware: Hardware::Gpu,
                lines: vec![(&fd.hist.gpu, lc(fd.metric("gpu"), v.levels[3]), (0.0, 100.0))],
                footer: gpu_footer,
                one: None,
            }]
        };
        let disk_cards: Vec<Res<'_>> = if fd.disks_separated {
            s.disk
                .drives
                .iter()
                .zip(&fd.taken.disk.drives)
                .filter_map(|(d, taken)| {
                    let series = fd.hist.disk_drive(&d.id)?;
                    let color = lc(fd.metric("disk"), taken.active().value().map_or(Level::Good, |a| level_of(a, DISK_LEVELS)));
                    Some(Res {
                        label: disk_drives::drive_name(lang, d),
                        device: Device::Disk,
                        frac: frac(d.active().bar()),
                        color,
                        value: d.active().text_unit(|v| format!("{v:.0}"), "%"),
                        hardware: Hardware::Disk,
                        lines: vec![(&series.active, color, (0.0, 100.0))],
                        footer: disk_drives::drive_footer(lang, d),
                        one: Some(d.id.clone()),
                    })
                })
                .collect()
        } else {
            vec![Res {
                label: tr!(lang, device_disk).to_string(),
                device: Device::Disk,
                frac: frac(fd.smooth.disk_share().bar()),
                color: lc(fd.metric("disk"), v.levels[2]),
                value: disk_value,
                hardware: Hardware::Disk,
                lines: vec![(&fd.hist.disk, lc(fd.metric("disk"), v.levels[2]), (0.0, 100.0))],
                footer: tr!(lang, disk_rates, read = s.disk.read().text(format_rate), write = s.disk.write().text(format_rate)),
                one: None,
            }]
        };
        let mut cards = vec![
            Res {
                label: "CPU".into(),
                device: Device::Cpu,
                frac: frac(fd.smooth.cpu_share().bar()),
                color: lc(pal.accent, v.levels[0]),
                value: fd.smooth.cpu_share().text_unit(|v| format!("{v:.0}"), "%"),
                hardware: Hardware::Cpu,
                lines: vec![(&fd.hist.cpu, lc(pal.accent, v.levels[0]), (0.0, 100.0))],
                footer: cpu_footer,
                one: None,
            },
            Res {
                label: tr!(lang, device_memory).to_string(),
                device: Device::Memory,
                frac: frac(fd.smooth.memory_share().bar()),
                color: lc(fd.metric("memory"), v.levels[1]),
                value: fd.smooth.memory_share().text_unit(|v| format!("{v:.0}"), "%"),
                hardware: Hardware::Memory,
                lines: vec![(&fd.hist.memory, lc(fd.metric("memory"), v.levels[1]), (0.0, 100.0))],
                footer: format!("{} / {}", s.memory.in_use().text(|b| format_bytes(b as f64)), s.memory.total_bytes().text(|b| format_bytes(b as f64))),
                one: None,
            },
            Res {
                label: tr!(lang, device_network).to_string(),
                device: Device::Network,
                frac: frac(fd.smooth.net_share().bar()),
                color: fd.metric("network"),
                value: (net_value, net_unit),
                hardware: Hardware::Network,
                lines: vec![(&net, fd.metric("network"), (0.0, net_peak))],
                footer: format!("\u{2193} {} \u{b7} \u{2191} {}", s.network.rx().text(format_rate), s.network.tx().text(format_rate)),
                one: None,
            },
        ];
        // Between Memory and Network, where the Disk and GPU cards have always been.
        cards.splice(2..2, disk_cards.into_iter().chain(gpu_cards));
        let cols = (((w + GAP_X) / (200.0 + GAP_X)).floor() as usize).clamp(1, cards.len());
        let cw = (w - GAP_X * (cols - 1) as f32) / cols as f32;
        let rows = cards.len().div_ceil(cols);
        for (i, c) in cards.iter().enumerate() {
            let (col, row) = (i % cols, i / cols);
            let r = Rect::from_min_size(pos2(x + col as f32 * (cw + GAP_X), y + row as f32 * (RESOURCE_CARD_H + GAP_X)), vec2(cw, RESOURCE_CARD_H));
            let resp = ui.interact(r, ui.scope_id().with(("res", c.device.key(), &c.one)), Sense::click());
            if c.device == Device::Gpu {
                kit::context_menu(&resp, |ui| {
                    if let Some(m) = gpu_menu(ui, fd, self.settings.window.gpu_activity_expanded) {
                        *go = Some(Go::GpuMenu(m));
                    }
                });
            }
            if c.device == Device::Disk && disk_drives::offers_menu(fd) {
                kit::context_menu(&resp, |ui| {
                    if let Some(on) = disk_menu(ui, fd) {
                        *go = Some(Go::DisksSeparated(on));
                    }
                });
            }
            widgets::card(&p, r, &pal);
            if resp.hovered() {
                p.rect_stroke(r, 10.0, Stroke::new(1.0_f32, pal.raise(0.14)), egui::StrokeKind::Outside);
            }
            let ring_c = pos2(r.left() + 20.0 + 26.0, r.top() + 20.0 + 26.0);
            widgets::ring(&p, ring_c, 27.0 * 52.0 / 64.0, 4.0 * 52.0 / 64.0, c.frac, c.color, with_alpha(pal.text, 0.08));
            let tx = r.left() + 20.0 + 52.0 + 14.0;
            let label = label_fit(&p, pos2(tx, r.top() + 21.0), &c.label.to_uppercase(), pal.text_faint, r.right() - 12.0 - tx);
            let num = p.text(pos2(tx, r.top() + 34.0), Align2::LEFT_TOP, &c.value.0, theme::light(30.0), fd.value_pal().text);
            let mut end = num.right();
            if !c.value.1.is_empty() {
                end = p.text(pos2(num.right() + 3.0, num.bottom() - 7.0), Align2::LEFT_BOTTOM, &c.value.1, theme::ui(16.0), pal.text_faint).right();
            }
            if let Some(icon) = card_drawing(r, label.right(), end.max(tx + figure_room(&p, c.device))) {
                let flat = super::flat_icons::for_hardware(c.hardware);
                if let Some(glyph) = flat.filter(|_| self.settings.appearance.flat_icons) {
                    super::flat_icons::draw(&p, icon, glyph, pal.text_rail());
                } else {
                    super::hardware::draw(&p, icon, c.hardware, pal.text_rail(), pal.text);
                }
            }
            let spark = Rect::from_min_size(pos2(r.left() + 20.0, r.top() + 20.0 + 52.0 + 10.0), vec2(r.width() - 40.0, 40.0));
            if self.settings.graphs.dashed_summary {
                widgets::sparkline_dashed(&p, spark, &c.lines, fd.hist.sample_clock());
            } else {
                widgets::sparkline_timed(&p, spark, &c.lines, 0.12, false, fd.hist.sample_clock());
            }
            let mut footer = fd.age.before(lang, &c.footer);
            let fits = |t: &str| widgets::text_width(&p, t, theme::mono(12.0)) <= r.width() - 40.0;
            if let Some(short) = shorter.as_ref().filter(|_| c.device == Device::Cpu && !fits(&footer)).map(|t| fd.age.before(lang, t)).filter(|t| fits(t)) {
                footer = short;
            }
            widgets::text_fit(&p, pos2(r.left() + 20.0, spark.bottom() + 10.0), Align2::LEFT_TOP, &footer, theme::mono(12.0), pal.text_faint, r.width() - 40.0);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *go = Some(match &c.one {
                    Some(id) if c.device == Device::Disk => Go::Disk(id.clone()),
                    Some(id) => Go::Gpu(id.clone()),
                    None => Go::Device(c.device),
                });
            }
        }
        rows as f32 * RESOURCE_CARD_H + (rows - 1) as f32 * GAP_X
    }

    // ------------------------------------------------------------------ top consumers and timeline

    /// Top consumers and the timeline, side by side when there is room. Returns the height.
    #[allow(clippy::too_many_arguments)]
    fn consumers_row(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>, x: f32, y: f32, w: f32, groups: &[AppGroup], n_rows: usize, go: &mut Option<Go>) -> f32 {
        // Already busiest first, in the calm order of `Steady`.
        let mut order: Vec<&AppGroup> = groups.iter().collect();
        order.truncate(n_rows);
        let wide = w >= 760.0;
        let (lw, rw) = if wide { ((w - GAP_X) * 0.6, (w - GAP_X) * 0.4) } else { (w, w) };
        let top_h = 40.0 + 32.0 + order.len().max(1) as f32 * CONSUMER_ROW_H + 18.0;
        let events: Vec<_> = self.recorder.events.iter().rev().take(n_rows).cloned().collect();
        let fit = (((if wide { top_h } else { 40.0 + n_rows as f32 * EVENT_H + 18.0 }) - 58.0) / EVENT_H).floor().max(1.0) as usize;
        let shown = events.len().min(fit);
        let tl_h = if wide { top_h } else { 40.0 + shown.max(1) as f32 * EVENT_H + 18.0 };
        let top = Rect::from_min_size(pos2(x, y), vec2(lw, top_h));
        self.top_consumers(ui, fd, top, &order, go);
        let tl = if wide { Rect::from_min_size(pos2(x + lw + GAP_X, y), vec2(rw, tl_h)) } else { Rect::from_min_size(pos2(x, y + top_h + GAP_X), vec2(rw, tl_h)) };
        self.timeline(ui, fd, tl, &events[..shown]);
        if wide {
            top_h
        } else {
            top_h + GAP_X + tl_h
        }
    }

    fn top_consumers(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>, rect: Rect, order: &[&AppGroup], go: &mut Option<Go>) {
        let (pal, lang) = (fd.pal, fd.lang);
        let st = theme::status(&pal);
        let p = ui.painter().clone();
        let c = kit::section_card(&p, rect, &pal, tr!(lang, consumers), "");
        let all = tr!(lang, consumers_all);
        // "All processes" link at the right of the heading.
        let link = p.text(pos2(rect.right() - 22.0, rect.top() + 15.0), Align2::RIGHT_TOP, all, theme::ui(13.0), st.info);
        let lr = ui.interact(link.expand(4.0), ui.scope_id().with("all-processes"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if lr.hovered() {
            p.text(link.right_top(), Align2::RIGHT_TOP, all, theme::ui(13.0), lighten(st.info, 0.25));
        }
        if lr.clicked() {
            *go = Some(Go::Processes);
        }
        let cols = consumer_columns(c.width(), self.caps.proc.gpu, fd.gpu_shown());
        let table_w: f32 = cols.iter().map(|(_, w)| w).sum();
        let mut edges = Vec::new(); // right edge of each column
        let mut re = c.right();
        for (_, cw) in cols.iter().rev() {
            edges.push(re);
            re -= cw;
        }
        edges.reverse();
        let app_w = (c.width() - table_w).max(120.0);
        tracked_header(&p, pos2(c.left(), c.top() + 16.0), &tr!(lang, consumers_app).to_uppercase(), Align2::LEFT_CENTER, &pal);
        for ((col, _), e) in cols.iter().zip(&edges) {
            let title = consumer_title(lang, *col).to_uppercase();
            let lines = title.split('\n').count();
            for (i, line) in title.split('\n').enumerate() {
                let dy = (i as f32 - (lines - 1) as f32 / 2.0) * 13.0;
                tracked_header(&p, pos2(e - 12.0, c.top() + 16.0 + dy), line, Align2::RIGHT_CENTER, &pal);
            }
        }
        if order.is_empty() {
            kit::empty_state(&p, Rect::from_min_max(pos2(c.left(), c.top() + 32.0), c.max), &pal, consumers_empty(lang, fd.snap.seq));
            return;
        }
        // The whole CPU's share, the scale of the bars; no bars in a sample without one (#243).
        let busy_total = fd.snap.cpu.total().value();
        for (i, g) in order.iter().enumerate() {
            let ry = c.top() + 32.0 + i as f32 * CONSUMER_ROW_H;
            let row = Rect::from_min_size(pos2(c.left(), ry), vec2(c.width(), CONSUMER_ROW_H));
            let resp = ui.interact(row, ui.scope_id().with(("consumer", &g.key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                p.rect_filled(row.shrink2(vec2(-8.0, 1.0)), 6.0, pal.raise(0.04));
            }
            p.line_segment([pos2(row.left(), ry + 0.5), pos2(row.right(), ry + 0.5)], Stroke::new(1.0_f32, pal.row_rule()));
            let cy = row.center().y;
            let tex = g.icon.and_then(|i| fd.rows.get(i)).and_then(|r| self.icons.for_process(r.pid, r.path.as_deref()));
            let icon_rect = Rect::from_center_size(pos2(row.left() + 14.0, cy), vec2(28.0, 28.0));
            if g.system && tex.is_none() {
                p.rect_filled(icon_rect, 6.0, pal.raise(0.08));
            }
            widgets::icon_box(&p, icon_rect, &pal, tex, g.name.chars().next().unwrap_or('?'));
            let sub = tr!(lang, processes, n = g.count as u64);
            let sub_w = widgets::text_width(&p, &sub, theme::ui(12.0));
            let name = widgets::text_fit(&p, pos2(row.left() + 40.0, cy), Align2::LEFT_CENTER, &g.name, theme::semibold(13.0), pal.text, (app_w - 40.0 - sub_w - 20.0).max(40.0));
            p.text(pos2(name.right() + 8.0, cy), Align2::LEFT_CENTER, sub, theme::ui(12.0), pal.text_faint);
            for (ci, ((col, _), e)) in cols.iter().zip(&edges).enumerate() {
                let (text, dim) = consumer_cell(*col, g);
                let color = if dim { pal.text_faint } else { pal.text_table() };
                let tr = p.text(pos2(e - 12.0, cy), Align2::RIGHT_CENTER, text, theme::mono(12.0), color);
                if let (0, Some(share)) = (ci, consumer_bar(g.cpu, busy_total)) {
                    widgets::bar(&p, Rect::from_min_size(pos2(tr.left() - 10.0 - 60.0, cy - 1.5), vec2(60.0, 3.0)), share, pal.accent);
                }
            }
            if resp.clicked() {
                if let Some(r) = fd.rows.get(g.top) {
                    *go = Some(Go::Select(r.pid, r.create_time));
                }
            }
        }
    }

    fn timeline(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, rect: Rect, events: &[crate::pro::recorder::Event]) {
        let pal = fd.pal;
        let st = theme::status(&pal);
        let p = ui.painter().clone();
        let c = kit::section_card(&p, rect, &pal, tr!(fd.lang, timeline), "");
        if events.is_empty() {
            kit::empty_state(&p, c, &pal, tr!(fd.lang, timeline_empty));
            return;
        }
        for (i, e) in events.iter().enumerate() {
            let ey = c.top() + 4.0 + i as f32 * EVENT_H;
            let (ink, text) = event_line(fd.lang, &e.kind, &e.text);
            let color = match ink {
                EventInk::Ok => st.ok,
                EventInk::Danger => st.danger,
                EventInk::Info => st.info,
            };
            p.circle_filled(pos2(c.left() + 4.0, ey + 9.0), 4.0, color);
            widgets::text_fit(&p, pos2(c.left() + 22.0, ey), Align2::LEFT_TOP, &text, theme::ui(13.0), pal.text_table(), c.width() - 22.0);
            let time = event_clock(&e.time);
            p.text(pos2(c.left() + 22.0, ey + 20.0), Align2::LEFT_TOP, time, theme::mono(11.0), pal.text_faint);
        }
    }

    // ------------------------------------------------------------------ pressure: what is going on

    /// "What is my PC doing?": the app behind the pressure and what to do about it.
    #[allow(clippy::too_many_arguments)]
    fn doing_card(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, x: f32, y: f32, w: f32, v: &Verdict, groups: &[AppGroup], go: &mut Option<Go>) -> f32 {
        let pal = fd.pal;
        let st = theme::status(&pal);
        let p = ui.painter().clone();
        let (lead, says) = doing_says(fd.lang, groups, v.health.bottleneck, fd.snap.seq);
        let hot = hot_color(doing_hot(v.health.bottleneck, &v.levels), &st, pal.text);
        let (pad_x, pad_y) = (32.0, 26.0);
        let text_w = (w - 2.0 * pad_x).min(860.0);
        let l = theme::light(22.0);
        let m = theme::semibold(22.0);
        let sentence: Vec<(String, FontId, Color32)> = says
            .into_iter()
            .map(|(t, ink)| match ink {
                Ink::Light => (t, l.clone(), pal.text),
                Ink::Bold => (t, m.clone(), pal.text),
                Ink::Hot => (t, m.clone(), hot),
            })
            .collect();
        let parts: Vec<(&str, FontId, Color32)> = sentence.iter().map(|(t, f, c)| (t.as_str(), f.clone(), *c)).collect();
        let big = rich(&p, &parts, text_w, 31.0);
        let second = doing_second(fd.lang, v.health.bottleneck, v.levels[2], if fd.age.is_gone() { fd.taken.disk.active() } else { fd.smooth.disk_share() }, fd.taken);
        let para = second.as_deref().map(|t| rich(&p, &[(t, theme::ui(15.0), pal.text_dim)], text_w.min(820.0), 22.5));
        let h = pad_y + 13.0 + 16.0 + big.size().y + para.as_ref().map_or(0.0, |g| 16.0 + g.size().y) + 20.0 + BUTTON_H + pad_y;
        let rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
        widgets::card(&p, rect, &pal);
        let mut cy = rect.top() + pad_y;
        widgets::tracked_text(&p, pos2(rect.left() + pad_x, cy), Align2::LEFT_TOP, &fd.age.after(fd.lang, &tr!(fd.lang, doing).to_uppercase()), theme::semibold(11.0), pal.text_faint, 0.16);
        cy += 13.0 + 16.0;
        // Nothing is said of a sample that is gone (rule 258); the card keeps its size.
        let gone = fd.age.no_readings(fd.lang);
        let sentence = gone.as_ref().map_or_else(|| big.clone(), |text| fitted(&p, text, 22.0, pal.text, text_w, big.size().y));
        p.galley(pos2(rect.left() + pad_x, cy), sentence, pal.text);
        cy += big.size().y;
        if let Some(g) = &para {
            cy += 16.0;
            if gone.is_none() {
                p.galley(pos2(rect.left() + pad_x, cy), g.clone(), pal.text_dim);
            }
            cy += g.size().y;
        }
        cy += 20.0;
        let row = Rect::from_min_size(pos2(rect.left() + pad_x, cy), vec2(rect.width() - 2.0 * pad_x, BUTTON_H));
        kit::row_ui(ui, row, |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for (label, ghost, action) in doing_buttons(fd.lang, lead, v.health.level) {
                let resp = if ghost {
                    Button::ghost(&label).show(ui, &pal)
                } else {
                    // Only "See" leads to another page.
                    let (icon, trail) = if matches!(action, Go::See(_)) { (Some(Icon::List), Some(Icon::ChevronRight)) } else { (None, None) };
                    PageButton { label: &label, icon, trail, primary: false, open: false, flat: self.settings.appearance.flat_icons }.show(ui, &pal)
                };
                if resp.clicked() {
                    *go = Some(action);
                }
            }
        });
        h
    }

    /// "Where the memory went" and the four resource tiles. Returns the height.
    #[allow(clippy::too_many_arguments)]
    fn memory_row(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, x: f32, y: f32, w: f32, v: &Verdict, groups: &[AppGroup], with_tiles: bool, go: &mut Option<Go>) -> f32 {
        let (pal, lang) = (fd.pal, fd.lang);
        let st = theme::status(&pal);
        let p = ui.painter().clone();
        let s = fd.snap;
        let wide = w >= 760.0 && with_tiles;
        let (lw, rw) = if wide { ((w - GAP_X) * 0.6, (w - GAP_X) * 0.4) } else { (w, w) };

        // Memory by who holds it.
        let top_color = match v.levels[1] {
            Level::Critical => st.danger,
            Level::Elevated => st.warn,
            Level::Good => st.info,
        };
        let colors = [
            (top_color, pal.text),
            (theme::darken_for(&pal, theme::INDIGO), pal.text),
            (theme::darken_for(&pal, theme::PURPLE), pal.text),
            (with_alpha(pal.text, 0.22), pal.text),
            (with_alpha(st.ok, 0.4), st.ok),
        ];
        let parts: Vec<(String, Total, Color32, Color32)> = memory_parts(lang, groups, &s.memory).into_iter().zip(colors).map(|((label, bytes), (color, value_color))| (label, if fd.age.is_gone() { Total::of(None) } else { bytes }, color, value_color)).collect();
        let inner_w = lw - 52.0;
        let gcols = (((inner_w + GAP_X) / (120.0 + GAP_X)).floor() as usize).clamp(1, parts.len());
        let grows = parts.len().div_ceil(gcols);
        let left_h = 22.0 + 13.0 + 16.0 + 14.0 + 16.0 + grows as f32 * 48.0 + (grows - 1) as f32 * GAP_X + 22.0;
        let tile_h = 113.0;
        let right_h = 2.0 * tile_h + GAP_X;
        let h = if wide { left_h.max(right_h) } else { left_h };

        let left = Rect::from_min_size(pos2(x, y), vec2(lw, h));
        widgets::card(&p, left, &pal);
        widgets::tracked_text(&p, pos2(left.left() + 26.0, left.top() + 22.0), Align2::LEFT_TOP, &tr!(lang, memory_card).to_uppercase(), theme::semibold(11.0), pal.text_faint, 0.16);
        p.text(pos2(left.right() - 26.0, left.top() + 22.0), Align2::RIGHT_TOP, fd.age.mark(lang).unwrap_or_else(|| installed_text(lang, s.memory.total_bytes())), theme::mono(12.0), pal.text_faint);
        let bar = Rect::from_min_size(pos2(left.left() + 26.0, left.top() + 22.0 + 13.0 + 16.0), vec2(inner_w, 14.0));
        let fill = memory_bar(&parts.iter().map(|(_, b, _, _)| *b).collect::<Vec<_>>(), &s.memory);
        let weights: Vec<(f32, Color32)> = fill.weights.iter().zip(&parts).map(|(w, (_, _, c, _))| (*w, *c)).collect();
        widgets::share_bar_rest(&p, bar, &weights, fill.rest, 3.0);
        let cw = (inner_w - GAP_X * (gcols - 1) as f32) / gcols as f32;
        for (i, (label, bytes, color, value_color)) in parts.iter().enumerate() {
            let (col, row) = (i % gcols, i / gcols);
            let cx = left.left() + 26.0 + col as f32 * (cw + GAP_X);
            let cy = bar.bottom() + 16.0 + row as f32 * (48.0 + GAP_X);
            p.circle_filled(pos2(cx + 4.0, cy + 8.0), 4.0, if i == 4 { with_alpha(st.ok, 0.6) } else { *color });
            widgets::text_fit(&p, pos2(cx + 16.0, cy + 8.0), Align2::LEFT_CENTER, label, theme::ui(12.0), pal.text_dim, cw - 16.0);
            let text = bytes.text(format_bytes);
            let (num, unit) = split_unit(&text);
            let nr = p.text(pos2(cx, cy + 16.0), Align2::LEFT_TOP, num, theme::light(22.0), if fd.age.is_old() { pal.text_faint } else { *value_color });
            p.text(pos2(nr.right() + 4.0, nr.bottom() - 4.0), Align2::LEFT_BOTTOM, unit, theme::ui(13.0), pal.text_faint);
        }

        if !with_tiles {
            return h;
        }
        // The four tiles.
        let (tiles_x, tiles_y, tiles_w) = if wide { (x + lw + GAP_X, y, rw) } else { (x, y + h + GAP_X, rw) };
        let th = if wide { (h - GAP_X) / 2.0 } else { tile_h };
        let tw = (tiles_w - GAP_X) / 2.0;
        let mut tiles = vec![
            ("CPU", Device::Cpu, fd.smooth.cpu_share().text(|v| format!("{v:.0}")), 0usize, String::new()),
            (tr!(lang, device_memory), Device::Memory, fd.smooth.memory_share().text(|v| format!("{v:.0}")), 1, s.memory.available_bytes().value().map(|a| tr!(lang, memory_free_size, size = format_bytes(a as f64))).unwrap_or_default()),
            (tr!(lang, device_disk), Device::Disk, fd.smooth.disk_share().text(|v| format!("{v:.0}")), 2, String::new()),
        ];
        // No GPU at all: no GPU tile; the disk tile then takes the whole row (#243, rule 42).
        if fd.gpu_shown() {
            tiles.push(("GPU", Device::Gpu, fd.smooth.gpu_share().text(|v| format!("{v:.0}")), 3, String::new()));
        }
        let n = tiles.len();
        for (i, (label, dev, value, li, free_text)) in tiles.iter().enumerate() {
            let (col, row) = (i % 2, i / 2);
            let span = if i + 1 == n && n % 2 == 1 { 2.0 * tw + GAP_X } else { tw };
            let r = Rect::from_min_size(pos2(tiles_x + col as f32 * (tw + GAP_X), tiles_y + row as f32 * (th + GAP_X)), vec2(span, th));
            let level = v.levels[*li];
            let resp = ui.interact(r, ui.scope_id().with(("tile", dev.key())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if *dev == Device::Gpu {
                kit::context_menu(&resp, |ui| {
                    if let Some(m) = gpu_menu(ui, fd, self.settings.window.gpu_activity_expanded) {
                        *go = Some(Go::GpuMenu(m));
                    }
                });
            }
            if *dev == Device::Disk && disk_drives::offers_menu(fd) {
                kit::context_menu(&resp, |ui| {
                    if let Some(on) = disk_menu(ui, fd) {
                        *go = Some(Go::DisksSeparated(on));
                    }
                });
            }
            if level == Level::Critical {
                widgets::tinted_card(&p, r, &pal, st.danger);
            } else {
                widgets::card(&p, r, &pal);
            }
            if resp.hovered() {
                p.rect_stroke(r, 10.0, Stroke::new(1.0_f32, pal.raise(0.14)), egui::StrokeKind::Outside);
            }
            label_fit(&p, pos2(r.left() + 18.0, r.top() + 18.0), &label.to_uppercase(), pal.text_faint, r.width() - 30.0);
            let nr = p.text(pos2(r.left() + 18.0, r.top() + 18.0 + 13.0 + 8.0), Align2::LEFT_TOP, value, theme::light(28.0), fd.value_pal().text);
            if value != crate::metrics::reading::NONE_TEXT {
                p.text(pos2(nr.right() + 3.0, nr.bottom() - 6.0), Align2::LEFT_BOTTOM, "%", theme::ui(15.0), pal.text_faint);
            }
            // The last level keeps its colour, but is not said of a sample that is gone (rule 258).
            let said = if fd.age.is_gone() { Level::Good } else { level };
            let asleep = *li == 3 && !s.gpu.known() && s.gpu.not_read_now() == Some(GpuRead::Asleep);
            let (line, tone, bold) = tile_status(lang, said, asleep, value, free_text, fd.lasting.at_level[*li]);
            let color = match tone {
                Tone::Faint => pal.text_faint,
                Tone::Warn => st.warn,
                Tone::Danger => st.danger_text,
            };
            let ly = r.bottom() - 18.0 - 7.0;
            let mut lx = r.left() + 18.0;
            if said != Level::Good {
                marker(&p, pos2(lx + 4.0, ly), level, color);
                lx += 14.0;
            }
            let font = if bold { theme::semibold(12.0) } else { theme::ui(12.0) };
            widgets::text_fit(&p, pos2(lx, ly), Align2::LEFT_CENTER, &fd.age.before(lang, &line), font, color, r.right() - lx - 12.0);
            if resp.clicked() {
                *go = Some(Go::Device(*dev));
            }
        }
        if wide {
            h
        } else {
            h + GAP_X + 2.0 * tile_h + GAP_X
        }
    }
}

/// The page's own button: tinted with the accent, with an icon of the sidebar's set before the label and a chevron after it that
/// says where a click leads: down or up for what opens and closes below, right for another page.
struct PageButton<'a> {
    label: &'a str,
    icon: Option<Icon>,
    trail: Option<Icon>,
    /// Filled in the text's colour: the thing to do under pressure.
    primary: bool,
    /// What it opens is open.
    open: bool,
    /// The front-facing icons are chosen in Settings.
    flat: bool,
}

/// The colours of a [`PageButton`].
struct PageButtonColors {
    fill: Color32,
    border: Color32,
    text: Color32,
    /// The icon's lit part and the chevron.
    lit: Color32,
}

/// The fill is opaque, so the button looks the same on the plain and on the tinted card. `strength`: 0 at rest, 1 under the pointer
/// or open, 2 pressed.
fn page_button_colors(pal: &theme::Palette, primary: bool, strength: u8) -> PageButtonColors {
    let step = |t: [f32; 3]| t[usize::from(strength.min(2))];
    if primary {
        let fill = theme::mix(pal.text, pal.body, step([0.0, 0.08, 0.2]));
        PageButtonColors { fill, border: fill, text: pal.body, lit: widgets::lit_on(theme::mix(pal.body, pal.accent, 0.45), pal.body, fill) }
    } else {
        let tint = |t: f32| theme::mix(pal.body, pal.accent, t);
        let fill = tint(step([0.13, 0.2, 0.26]));
        PageButtonColors { fill, border: tint(step([0.34, 0.6, 0.6])), text: pal.text, lit: widgets::lit_on(pal.accent, pal.text, fill) }
    }
}

impl PageButton<'_> {
    const PAD: f32 = 14.0;
    const ICON: f32 = 18.0;
    /// The icon and the space after it.
    const ICON_W: f32 = 26.0;
    /// The chevron and the space before it.
    const TRAIL_W: f32 = 22.0;

    fn width(&self, p: &egui::Painter) -> f32 {
        let part = |on: bool, w: f32| if on { w } else { 0.0 };
        2.0 * Self::PAD + part(self.icon.is_some(), Self::ICON_W) + widgets::text_width(p, self.label, theme::semibold(13.0)) + part(self.trail.is_some(), Self::TRAIL_W)
    }

    fn show(&self, ui: &mut egui::Ui, pal: &theme::Palette) -> egui::Response {
        let w = self.width(ui.painter());
        let (r, resp) = ui.allocate_exact_size(vec2(w, BUTTON_H), Sense::click());
        let strength = if resp.is_pointer_button_down_on() { 2 } else { u8::from(resp.hovered() || self.open) };
        let c = page_button_colors(pal, self.primary, strength);
        let p = ui.painter();
        p.rect_filled(r, 8.0, c.fill);
        p.rect_stroke(r, 8.0, Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
        let mid = r.center().y;
        let mut x = r.left() + Self::PAD;
        if let Some(icon) = self.icon {
            let at = Rect::from_center_size(pos2(x + Self::ICON / 2.0, mid), vec2(Self::ICON, Self::ICON));
            if self.flat {
                super::flat_icons::draw(p, at, icon, c.text);
            } else {
                super::cut_icons::draw(p, at, icon, c.text, c.lit);
            }
            x += Self::ICON_W;
        }
        p.text(pos2(x, mid), Align2::LEFT_CENTER, self.label, theme::semibold(13.0), c.text);
        if let Some(trail) = self.trail {
            widgets::draw_icon(p, Rect::from_center_size(pos2(r.right() - Self::PAD - 6.0, mid), vec2(12.0, 12.0)), trail, c.lit);
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}

/// One resource card.
struct Res<'a> {
    label: String,
    device: Device,
    frac: f32,
    color: Color32,
    /// Number and unit.
    value: (String, String),
    hardware: Hardware,
    lines: Vec<(&'a Series, Color32, (f32, f32))>,
    footer: String,
    /// The GPU or the disk this card shows on its own.
    one: Option<String>,
}

/// The start of a separate GPU card's footer: "Asleep" for a GPU asleep (#243, rule 44), whose
/// figures are all "—"; "Held" for one whose figures are all its last reading. A held temperature
/// alone (Windows asks an idle laptop GPU for it only now and then) is not marked here: this card
/// shows no temperature, and its utilisation and memory are live.
fn read_mark(lang: Lang, read: GpuRead) -> String {
    match read {
        GpuRead::Asleep => format!("{} \u{b7} ", tr!(lang, gpu_asleep)),
        GpuRead::Held => format!("{} \u{b7} ", tr!(lang, gpu_held)),
        GpuRead::Now | GpuRead::HeldTemps => String::new(),
    }
}

/// The level of each resource, in the order CPU, memory, disk, GPU: the colour of its ring, its
/// legend entry and its tile. A resource without a reading in this sample is [`Level::Good`]: no
/// reading is never a level (#243), and its tile then says "No reading", not "Normal"
/// ([`tile_status`]). CPU and disk are Critical only once they have stayed there for
/// [`health::CRITICAL_AFTER`], timed by sample stamps ([`health::settled`], rule 52); memory is
/// Critical at once; the GPU has levels of its own but no wait.
fn resource_levels(s: &crate::metrics::Snapshot, lasting: &health::Lasting) -> [Level; 4] {
    [
        // No CPU share in this sample: nothing to say about the CPU (#243).
        s.cpu.total().value().map_or(Level::Good, |c| health::settled(level_of(c, CPU_LEVELS), lasting.cpu)),
        s.memory.used().value().map_or(Level::Good, |m| level_of(m, MEMORY_LEVELS)),
        s.disk.active().value().map_or(Level::Good, |d| health::settled(level_of(d, DISK_LEVELS), lasting.disk)),
        s.gpu.utilization().value().map_or(Level::Good, |g| level_of(g, GPU_LEVELS)),
    ]
}

/// The hero's button: its label, whether it is the primary (coloured) button, and where a click
/// leads. Under pressure with a resource to blame it is "Show memory users" (CPU, disk) and
/// opens Processes sorted by that resource, busiest first; else "What is my PC doing?", which
/// opens or closes the explanation.
fn hero_action(lang: Lang, pressure: bool, bottleneck: Option<Bottleneck>) -> (&'static str, bool, Go) {
    match (pressure, bottleneck) {
        (true, Some(b)) => {
            let (label, col) = match b {
                Bottleneck::Memory => (tr!(lang, hero_show_memory), Column::Memory),
                Bottleneck::Cpu => (tr!(lang, hero_show_cpu), Column::Cpu),
                Bottleneck::Disk => (tr!(lang, hero_show_disk), Column::Disk),
            };
            (label, true, Go::Sort(col))
        }
        _ => (tr!(lang, hero_doing), false, Go::ToggleExplain),
    }
}

/// The quiet button at the end of "What is my PC doing?": with nothing wrong "Hide" closes the
/// explanation; otherwise "This is expected" keeps the hero neutral for [`DISMISS`].
fn explain_close(lang: Lang, level: Level) -> (&'static str, Go) {
    if level == Level::Good {
        (tr!(lang, doing_hide), Go::ToggleExplain)
    } else {
        (tr!(lang, doing_expected), Go::Dismiss)
    }
}

/// The CPU card's footer: the clock and the temperature where there are readings of them, either
/// alone when the other has none, and a dash with neither (#243).
fn cpu_footer(clock: Option<String>, temp: Option<String>) -> String {
    match (clock, temp) {
        (Some(g), Some(t)) => format!("{g} \u{b7} {t}"),
        (Some(g), None) => g,
        (None, Some(t)) => t,
        (None, None) => crate::metrics::reading::NONE_TEXT.to_string(),
    }
}

/// The footer of the one GPU card for all GPUs: the memory where it is reported, never "0 B"
/// ([`gpu_memory_footer`], rules 42 and 43); without memory figures "Asleep" for a sleeping GPU
/// with no utilisation, "No reading" for any other GPU without a utilisation, and with a
/// utilisation the name of the GPU when there is just one (a dash for several). "Held · " goes
/// first when the utilisation shown is a GPU's last reading, not one of now (rule 44).
pub(super) fn gpu_footer(lang: Lang, g: &crate::metrics::GpuSample) -> String {
    let one_name = (g.adapters.len() == 1).then(|| g.adapters[0].name.clone());
    let footer = gpu_memory_footer(lang, g.dedicated_used, g.dedicated_total, g.shared_used, g.unified()).unwrap_or_else(|| match (g.known(), g.not_read_now()) {
        (false, Some(GpuRead::Asleep)) => tr!(lang, gpu_asleep).to_string(),
        (false, _) => tr!(lang, no_reading).to_string(),
        (true, _) => one_name.unwrap_or_else(|| crate::metrics::reading::NONE_TEXT.to_string()),
    });
    if g.utilization_held() {
        format!("{} \u{b7} {footer}", tr!(lang, gpu_held))
    } else {
        footer
    }
}

/// The columns of Top consumers with their widths, left to right: CPU and Memory always; Disk on
/// a card at least 520 points wide; GPU there too, but only where the system has per-process GPU
/// figures and a GPU is shown at all (#243, rule 42), as on the Processes page.
fn consumer_columns(card_w: f32, proc_gpu: bool, gpu_shown: bool) -> Vec<(Column, f32)> {
    let mut cols = vec![(Column::Cpu, 150.0), (Column::Memory, 92.0)];
    if card_w >= 520.0 {
        cols.push((Column::Disk, 92.0));
        if proc_gpu && gpu_shown {
            cols.push((Column::Gpu, 64.0));
        }
    }
    cols
}

/// The heading of a Top consumers column ([`consumer_columns`]); a long word may be on two lines.
fn consumer_title(lang: Lang, col: Column) -> &'static str {
    match col {
        Column::Memory => tr!(lang, consumers_memory),
        Column::Disk => tr!(lang, consumers_disk),
        col => super::processes::column_title(lang, col),
    }
}

/// One figure of a Top consumers row and whether it is dimmed. Each is the app's total, a lower
/// bound ("≥") when some member has no reading, and the dimmed dash only when no member has one
/// (rules 33 and 47). A reading shows its value, also when it is 0 (rules 34, 39, 42 and 46, #307):
/// an app that read and wrote nothing shows "0 B/s", one that used no GPU "0%", in the same format
/// as any other value of the column. Disk and GPU figures that show as 0 are dimmed, so the
/// columns stay quiet where most apps do nothing; the dimming follows the text shown, so a value
/// and the next smaller one never differ in more than their digits.
pub(super) fn consumer_cell(col: Column, g: &AppGroup) -> (String, bool) {
    // The text, dimmed for no reading, or with `idle` also where the figure shows as 0. A
    // reading of -0.0 is 0 (`v + 0.0` turns -0.0 into 0.0 and changes no other value), never
    // "-0 B/s".
    let cell = |t: Total, fmt: &dyn Fn(f64) -> String, idle: bool| {
        let fmt = |v: f64| fmt(v + 0.0);
        let dim = t.value().is_none_or(|v| idle && fmt(v) == fmt(0.0));
        (t.text(fmt), dim)
    };
    match col {
        Column::Cpu => cell(g.cpu, &|c| health::cpu_text(c as f32), false),
        Column::Memory => cell(g.memory, &format_bytes, false),
        Column::Disk => cell(g.io_bps, &format_rate, true),
        Column::Gpu => cell(g.gpu, &|v| format!("{v:.0}%"), true),
        _ => (crate::metrics::reading::NONE_TEXT.to_string(), true),
    }
}

/// The length of an app's CPU bar in Top consumers, 0 to 1: its CPU share against the whole
/// CPU's share in this sample, or against its own share where that is larger (the sum of the
/// processes' shares can come out a little above the whole), and against at least 0.1 %, so an
/// idle sample does not make a trace a full bar. An app without a CPU reading has an empty bar
/// (rule 33), a lower bound its known part. No bar at all (`None`) without a reading of the whole
/// CPU's share (the first sample, #243).
fn consumer_bar(cpu: Total, busy_total: Option<f32>) -> Option<f32> {
    busy_total.map(|busy_total| (cpu.bar() / busy_total.max(cpu.bar()).max(0.1)).clamp(0.0, 1.0))
}

/// What Top consumers says when it has no app to list: before the first sample that the
/// processes are being read (rule 51), afterwards "No
/// processes".
pub(super) fn consumers_empty(lang: Lang, seq: u64) -> &'static str {
    if seq == 0 {
        tr!(lang, reading_processes)
    } else {
        tr!(lang, consumers_none)
    }
}

/// "Where the memory went", in this order: the app holding the most memory (an app with a
/// reading, rule 46; "Largest app" with no reading, a dash, when there is none), the other apps
/// with a window, the processes without one (the OS group), the cache and the free memory. Each
/// app is counted once: the largest is left out of the two sums, which are lower bounds, marked,
/// when some member has no reading (rule 47), and a dash when no member has one. The cache and
/// free come from [`crate::metrics::cache_and_free`]: the cache is at most what is available,
/// free is the available memory that is not cache, so the five never count the same bytes
/// twice, and each is a dash where it was not read (the available memory is no reading without
/// a read of the memory: the placeholder, a failed read, values the decoder rejected) (#306,
/// rules 33, 50, 51). The five are always there, so the card keeps its layout; a part without a
/// reading shows "—", as "Other apps" does when no member has a reading, and its stretch of the
/// bar stays empty ([`memory_bar`]).
fn memory_parts(lang: Lang, groups: &[AppGroup], m: &crate::metrics::MemorySample) -> [(String, Total); 5] {
    let top = largest_memory(groups);
    // Sums of what the processes' readings give: a lower bound, marked, when some process's
    // memory could not be read (rule 47).
    let held = |pred: &dyn Fn(&AppGroup) -> bool| groups.iter().filter(|g| top.is_none_or(|t| t.key != g.key) && pred(g)).map(|g| g.memory).sum::<Total>();
    let apps = held(&|g| g.has_window);
    let windows = held(&|g| !g.has_window);
    let (cache, free) = m.cache_and_free();
    let (cache, free) = (cache.value(), free.value());
    [
        (top.map_or_else(|| tr!(lang, memory_largest).to_string(), |g| clip(&g.name, 22)), top.map_or(Total::of(None), |g| g.memory)),
        (tr!(lang, memory_other_apps).to_string(), apps),
        (crate::process::os_group().to_string(), windows),
        (tr!(lang, memory_cache).to_string(), Total::of(cache.map(|c| c as f64))),
        (tr!(lang, memory_free).to_string(), Total::of(free.map(|f| f as f64))),
    ]
}

/// The weights of the card's bar: the five parts against physical memory ([`widgets::BarFill`]).
/// With every part a reading they fill the bar, as before; with some part without one (no app
/// read yet, the cache or the memory not read) the parts that have one keep their share of the
/// memory and the rest of the bar stays empty, so the apps never look as if they held all of it;
/// without a reading of physical memory the bar is empty (#306 review).
fn memory_bar(parts: &[Total], m: &crate::metrics::MemorySample) -> widgets::BarFill {
    widgets::BarFill::of(&parts.iter().map(|t| t.value()).collect::<Vec<_>>(), m.total_bytes().value().map(|t| t as f64))
}

/// The note at the top right of "Where the memory went": "16.0 GB installed", left out (empty)
/// when physical memory was not read (the placeholder, a failed read), never "0 B installed"
/// (#306, rule 51). Left out rather than "— installed", as the Performance page's "total physical
/// memory" line and the Hardware page's "installed" caption do.
fn installed_text(lang: Lang, total: crate::metrics::reading::Reading<u64>) -> String {
    total.value().map(|t| tr!(lang, memory_installed, size = format_bytes(t as f64))).unwrap_or_default()
}

/// How a status line is coloured: quiet, warning or danger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Faint,
    Warn,
    Danger,
}

/// The status line under a resource tile of the explanation, its tone and whether it is bold.
/// Good: "Asleep" for a sleeping GPU, "No reading" when the tile shows a dash (nothing read is
/// not "Normal", rule 41), else "Normal". Elevated: how long it has lasted, timed by sample
/// stamps (rule 52). Critical, bold: the free memory where the tile has that figure, else how
/// long it has lasted.
fn tile_status(lang: Lang, level: Level, gpu_asleep: bool, value: &str, free_text: &str, held: Duration) -> (String, Tone, bool) {
    match level {
        Level::Good if gpu_asleep => (tr!(lang, gpu_asleep).to_string(), Tone::Faint, false),
        Level::Good if value == crate::metrics::reading::NONE_TEXT => (tr!(lang, no_reading).to_string(), Tone::Faint, false),
        Level::Good => (tr!(lang, tile_normal).to_string(), Tone::Faint, false),
        Level::Elevated => (tr!(lang, tile_elevated, time = age(held)), Tone::Warn, false),
        Level::Critical if !free_text.is_empty() => (tr!(lang, tile_critical, state = free_text), Tone::Danger, true),
        Level::Critical => (tr!(lang, tile_critical, state = age(held)), Tone::Danger, true),
    }
}

/// How a part of the "What is my PC doing?" sentence is set: light text, a semibold name or
/// figure, or a semibold figure in the colour of the pressure ([`doing_hot`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ink {
    Light,
    Bold,
    Hot,
}

/// The big sentence of "What is my PC doing?", in parts. With an app behind the pressure
/// ([`leader`]): "<app> is holding <memory> of memory", "<app> is using <CPU> of the processor"
/// or "<app> is reading and writing <rate>", the figure in the pressure colour, then " across N
/// processes" for an app of more than one process, then ".". With nothing under pressure: "<app>
/// is the busiest app, using <CPU> of the processor and <memory> of memory.", the figures
/// semibold but not coloured. Each figure is the app's total in words: "at least" for a lower
/// bound (rule 47), "—" for no reading (rule 50). Each sentence is one text of its own ([`tr_pieces`](crate::tr_pieces)),
/// so another language can put the app and the figure where they belong.
///
/// Without such an app the sentence speaks of the resource under pressure (#317): memory, the
/// disk, else (CPU pressure, or none) the processor. It says only what the readings support
/// (rules 41 and 46): how many apps have a reading of that figure is `read` ([`doing_read`]).
/// - Every app read in full: "No app is holding a noticeable amount of memory right now.", "No
///   app is reading or writing a noticeable amount right now.", "No app is using noticeable
///   processor time right now."
/// - Some apps not read, or read only in part (another user's apps on Linux or macOS without
///   root): the same with "No app TMOP can read is …", since one of the others may be the cause.
/// - No app read, on the first sample (`first`, no list yet or no rates yet): "No app has a
///   memory reading yet.", "No app has a disk reading yet.", "No app has a processor reading
///   yet."; later, when no reading is still to come: "No app's memory could be read.", "No app's
///   disk use could be read.", "No app's processor use could be read."
fn doing_sentence(lang: Lang, lead: Option<&AppGroup>, b: Option<Bottleneck>, read: Read, first: bool) -> Vec<(String, Ink)> {
    let Some(g) = lead else {
        let text = match (b, read, first) {
            (Some(Bottleneck::Memory), Read::AllApps, _) => tr!(lang, doing_none_memory),
            (Some(Bottleneck::Memory), Read::SomeApps, _) => tr!(lang, doing_none_memory_readable),
            (Some(Bottleneck::Memory), Read::NoApp, true) => tr!(lang, doing_none_memory_yet),
            (Some(Bottleneck::Memory), Read::NoApp, false) => tr!(lang, doing_none_memory_unread),
            (Some(Bottleneck::Disk), Read::AllApps, _) => tr!(lang, doing_none_disk),
            (Some(Bottleneck::Disk), Read::SomeApps, _) => tr!(lang, doing_none_disk_readable),
            (Some(Bottleneck::Disk), Read::NoApp, true) => tr!(lang, doing_none_disk_yet),
            (Some(Bottleneck::Disk), Read::NoApp, false) => tr!(lang, doing_none_disk_unread),
            (Some(Bottleneck::Cpu) | None, Read::AllApps, _) => tr!(lang, doing_none_cpu),
            (Some(Bottleneck::Cpu) | None, Read::SomeApps, _) => tr!(lang, doing_none_cpu_readable),
            (Some(Bottleneck::Cpu) | None, Read::NoApp, true) => tr!(lang, doing_none_cpu_yet),
            (Some(Bottleneck::Cpu) | None, Read::NoApp, false) => tr!(lang, doing_none_cpu_unread),
        };
        return vec![(text.to_string(), Ink::Light)];
    };
    let app = g.name.as_str();
    let (n, across) = (g.count as u64, g.count > 1);
    let memory = || total_words(lang, g.memory, format_bytes);
    let cpu = || total_words(lang, g.cpu, cpu_words);
    let disk = || total_words(lang, g.io_bps, format_rate);
    let pieces = match b {
        Some(Bottleneck::Memory) if across => tr_pieces!(lang, doing_memory_across, app = app, size = memory(), n = n),
        Some(Bottleneck::Memory) => tr_pieces!(lang, doing_memory, app = app, size = memory()),
        Some(Bottleneck::Cpu) if across => tr_pieces!(lang, doing_cpu_across, app = app, share = cpu(), n = n),
        Some(Bottleneck::Cpu) => tr_pieces!(lang, doing_cpu, app = app, share = cpu()),
        Some(Bottleneck::Disk) if across => tr_pieces!(lang, doing_disk_across, app = app, rate = disk(), n = n),
        Some(Bottleneck::Disk) => tr_pieces!(lang, doing_disk, app = app, rate = disk()),
        None => tr_pieces!(lang, doing_calm, app = app, share = cpu(), size = memory()),
    };
    let figure = if b.is_some() { Ink::Hot } else { Ink::Bold };
    let ink = |arg| match arg {
        Some("app") => Ink::Bold,
        Some("size" | "share" | "rate") => figure,
        _ => Ink::Light,
    };
    pieces.into_iter().map(|p| (p.text, ink(p.arg))).collect()
}

/// What "What is my PC doing?" says for these apps and the bottleneck `b`: the app behind it
/// ([`leader`]), the one the buttons name ([`doing_buttons`]), and the sentence about it, or about
/// the resource when there is none ([`doing_sentence`], [`doing_read`]). `seq` is the sample's
/// number: up to 1 is the first sample after start (as [`super::health::good_verdict`] takes
/// it), when readings are still to come.
fn doing_says(lang: Lang, groups: &[AppGroup], b: Option<Bottleneck>, seq: u64) -> (Option<&AppGroup>, Vec<(String, Ink)>) {
    let lead = leader(groups, b);
    (lead, doing_sentence(lang, lead, b, doing_read(groups, b), seq <= 1))
}

/// The figure of an app the "What is my PC doing?" sentence is about for the bottleneck `b`: its
/// memory, its disk rate, else (CPU pressure, or none) its CPU share.
fn doing_figure(b: Option<Bottleneck>) -> fn(&AppGroup) -> Total {
    match b {
        Some(Bottleneck::Memory) => |g| g.memory,
        Some(Bottleneck::Disk) => |g| g.io_bps,
        _ => |g| g.cpu,
    }
}

/// How the "What is my PC doing?" sentence prints the figure [`doing_figure`] gives for `b`:
/// "1.2 GB", "5.0 MB/s", "42%".
fn doing_format(b: Option<Bottleneck>) -> fn(f64) -> String {
    match b {
        Some(Bottleneck::Memory) => format_bytes,
        Some(Bottleneck::Disk) => format_rate,
        _ => cpu_words,
    }
}

/// A CPU share as the "What is my PC doing?" sentence prints it: "42%".
fn cpu_words(c: f64) -> String {
    format!("{c:.0}%")
}

/// How many apps have a reading of the figure the sentence is about ([`doing_read`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Read {
    /// No app has one (or no app is listed yet).
    NoApp,
    /// Some apps have one, but not every app has a full one.
    SomeApps,
    /// Every app has a full reading: every member read, no lower bound.
    AllApps,
}

/// How many apps have a reading of the figure [`doing_figure`] gives for `b` (rules 46 and 47):
/// none (also with no app listed), all of them in full (no member without a reading, so no lower
/// bound), or some. What [`doing_sentence`] says without an app behind the pressure depends on it.
fn doing_read(groups: &[AppGroup], b: Option<Bottleneck>) -> Read {
    let figure = doing_figure(b);
    if !groups.iter().any(|g| figure(g).value().is_some()) {
        Read::NoApp
    } else if groups.iter().all(|g| figure(g).value().is_some() && !figure(g).partial()) {
        Read::AllApps
    } else {
        Read::SomeApps
    }
}

/// The colour of the figure in the "What is my PC doing?" sentence: the level of the resource the
/// sentence is about, the bottleneck `b` (the same one [`doing_sentence`] gets), out of `levels`
/// (CPU, memory, disk, GPU, as [`resource_levels`] gives them): danger when it is Critical,
/// warning when Elevated (#317). The verdict's bottleneck is the worst of CPU, memory and disk
/// (memory wins a tie, [`health::health_with`]), so the figure has the verdict's colour. With no
/// bottleneck, or one whose level is Good (which the verdict never gives), it is quiet: the
/// figure is not coloured, and the calm sentence has no coloured figure anyway.
fn doing_hot(b: Option<Bottleneck>, levels: &[Level; 4]) -> Tone {
    let level = match b {
        Some(Bottleneck::Cpu) => levels[0],
        Some(Bottleneck::Memory) => levels[1],
        Some(Bottleneck::Disk) => levels[2],
        None => Level::Good,
    };
    match level {
        Level::Critical => Tone::Danger,
        Level::Elevated => Tone::Warn,
        Level::Good => Tone::Faint,
    }
}

/// The colour the sentence's figure is drawn in for its tone ([`doing_hot`]): danger text (red)
/// for danger, warning (amber) for warning, and `text`, the plain text colour, when quiet (not
/// under pressure: the figure as a bold one).
fn hot_color(tone: Tone, st: &Status, text: Color32) -> Color32 {
    match tone {
        Tone::Danger => st.danger_text,
        Tone::Warn => st.warn,
        Tone::Faint => text,
    }
}

/// The smaller line under the sentence. Under memory pressure with the disk not Good: "Disk
/// activity is also high (<disk share>); with memory this full, <the OS> may be <paging>." With
/// nothing under pressure: the verdict's closing sentence ([`doing_note`]), which speaks only of
/// the readings it has (rule 41). Under CPU or disk pressure, or memory pressure with a quiet
/// disk: no line. The disk share is the eased one the card shows ("—" without a reading).
fn doing_second(lang: Lang, b: Option<Bottleneck>, disk: Level, disk_share: crate::metrics::reading::Reading<f32>, s: &crate::metrics::Snapshot) -> Option<String> {
    match b {
        Some(Bottleneck::Memory) if disk != Level::Good => Some(if crate::platform::OS == crate::platform::Os::Windows {
            tr!(lang, doing_disk_too_windows, share = disk_share.text(pct0))
        } else {
            tr!(lang, doing_disk_too, share = disk_share.text(pct0))
        }),
        // Only of the inputs it has (#243, rule 41): "The disk has no reading." when one is
        // missing, the first readings before the second sample.
        None => Some(doing_note(lang, s)),
        _ => None,
    }
}

/// The buttons of "What is my PC doing?", left to right, as (label, ghost, where a click leads):
/// with an app behind it "See <app>'s processes" (Processes filtered by the app) and, when the
/// verdict is not Good, "End <app>…" (ask to end its process tree), the name cut to 26
/// characters; then always the quiet button of [`explain_close`] ("Hide" or "This is expected").
fn doing_buttons(lang: Lang, lead: Option<&AppGroup>, level: Level) -> Vec<(String, bool, Go)> {
    let mut buttons = Vec::new();
    if let Some(g) = lead {
        let short = clip(&g.name, 26);
        buttons.push((tr!(lang, doing_see, app = short.as_str()), false, Go::See(g.key.clone())));
        if level != Level::Good {
            buttons.push((tr!(lang, doing_end, app = short.as_str()), false, Go::End(g.root)));
        }
    }
    let (label, action) = explain_close(lang, level);
    buttons.push((label.to_string(), true, action));
    buttons
}

/// The "What is my PC doing?" card's closing sentence when nothing is under pressure: the same
/// as the verdict's, so it speaks only of the readings it has (#243, rule 41): "No resource is
/// under pressure." with CPU and disk read, "The disk has no reading." without the disk.
fn doing_note(lang: Lang, s: &crate::metrics::Snapshot) -> String {
    super::health::good_verdict(lang, s.memory.used().value().is_some(), s.cpu.total().value().is_some(), s.disk.active().value().is_some(), s.seq <= 1).2
}

/// A GPU card's memory footer: "VRAM 2.0 / 12.0 GB", "VRAM 12.0 GB total", "Unified 3.2 GB" (Apple
/// Silicon, never "VRAM"); `None` when none is reported, never "0 B" (#243, rules 42 and 43).
fn gpu_memory_footer(lang: Lang, used: Option<u64>, total: Option<u64>, shared_used: Option<u64>, unified: bool) -> Option<String> {
    if unified {
        return shared_used.map(|u| tr!(lang, gpu_unified, size = format_bytes(u as f64)));
    }
    super::performance::gpu_memory(lang, used, total).map(|m| format!("VRAM {m}"))
}

/// The app group "What is my PC doing?" names as the one behind `b`: the largest figure
/// [`doing_figure`] gives (memory by bytes, disk by transfer rate, else the CPU share), among the
/// apps whose figure is a reading (rule 46) above what the sentence prints as 0 (#317, [`shows`]),
/// so the card never says "<app> is reading and writing 0 B/s." or "<app> is using 0% of the
/// processor." On a tie, the first of the equal figures in the order the page lists the apps,
/// the one Top consumers lists first. A lower bound counts by its known part: "at least 0 B/s"
/// names no one either. A reading that
/// prints as 0 is the same idea as the dimmed figure of Top consumers ([`consumer_cell`]), in
/// the sentence's own format ([`doing_format`]); -0.0 is 0. `None` when no app has such a figure;
/// the sentence then speaks of the resource ([`doing_sentence`]) and no button names an app.
fn leader(groups: &[AppGroup], b: Option<Bottleneck>) -> Option<&AppGroup> {
    let (figure, fmt) = (doing_figure(b), doing_format(b));
    groups.iter().filter(|g| figure(g).value().is_some_and(|v| shows(v, fmt))).reduce(|best, g| if figure(g).key() > figure(best).key() { g } else { best })
}

/// A reading `v` is above what `fmt` prints as 0: positive, and not printed as 0 is ("0 B/s",
/// "0%"). -0.0 is 0. The decision is made on the text, so the rounding edge falls where the
/// printed figure changes from 0 to 1. Used for every app the Summary names as busy or as the
/// cause ([`leader`], [`busiest_app`]), the same idea as [`consumer_cell`]'s dimming.
fn shows(v: f64, fmt: fn(f64) -> String) -> bool {
    v > 0.0 && fmt(v + 0.0) != fmt(0.0)
}

/// The app the verdict names as "the busiest app right now (<CPU>)": the first app in the calm
/// order (the order Top consumers lists them) with a CPU reading (rule 46) above what prints as
/// 0% ([`shows`], the way [`leader`] takes it), so the verdict never says "(0% CPU)" while the card
/// says no app uses noticeable processor time (#320 review).
fn busiest_app(groups: &[AppGroup]) -> Option<&AppGroup> {
    groups.iter().find(|g| g.cpu.value().is_some_and(|c| shows(c, cpu_words)))
}

/// The app holding the most memory among those with a reading (rule 46), whatever it holds:
/// the first part of "Where the memory went" ([`memory_parts`]).
fn largest_memory(groups: &[AppGroup]) -> Option<&AppGroup> {
    groups.iter().filter(|g| g.memory.value().is_some()).max_by(|a, b| a.memory.key().total_cmp(&b.memory.key()))
}

/// The verdict's icon and its colour: neutral while there is no verdict ([`Health::judged`]), as a
/// check mark would say that all is well.
pub(super) fn verdict_icon(h: &Health, pal: &theme::Palette) -> (Icon, Color32) {
    let icon = match h.level {
        _ if !h.judged() => return (Icon::Dots, pal.text_faint),
        Level::Good => Icon::Check,
        Level::Elevated | Level::Critical => Icon::Alert,
    };
    (icon, level_color(&theme::status(pal), h.level))
}

/// The colour that says how the verdict is: good, elevated or critical.
pub(super) fn level_color(st: &Status, level: Level) -> Color32 {
    match level {
        Level::Good => st.ok,
        Level::Elevated => st.warn,
        Level::Critical => st.danger_text,
    }
}

/// Ring and legend colour of a resource: its own colour, or the warning colours when it is
/// under pressure.
pub(super) fn ring_color(st: &Status, base: Color32, level: Level) -> Color32 {
    match level {
        Level::Good => base,
        Level::Elevated => st.warn,
        Level::Critical => st.danger,
    }
}

/// Triangle for elevated, square for critical: a shape, so the state does not depend on colour.
fn marker(p: &egui::Painter, c: Pos2, level: Level, color: Color32) {
    match level {
        Level::Good => {}
        Level::Elevated => {
            p.add(Shape::convex_polygon(vec![pos2(c.x, c.y - 4.0), pos2(c.x + 4.0, c.y + 3.5), pos2(c.x - 4.0, c.y + 3.5)], color, Stroke::NONE));
        }
        Level::Critical => {
            p.rect_filled(Rect::from_center_size(c, vec2(7.0, 7.0)), 1.0, color);
        }
    }
}

/// Where the drawing of the resource card `card` goes (rule 311), by the right edges of its label and
/// of its figure with the unit: beside them in full size, else small in the corner above the figure,
/// else, where the label reaches that, nowhere.
fn card_drawing(card: Rect, label: f32, figure: f32) -> Option<Rect> {
    let at = |size: f32, top: f32| Rect::from_min_size(pos2(card.right() - 20.0 - size, card.top() + top), vec2(size, size));
    let (full, small) = (at(48.0, 22.0), at(24.0, 16.0));
    if label.max(figure) + 8.0 < full.left() {
        Some(full)
    } else {
        (label + 6.0 < small.left()).then_some(small)
    }
}

/// The room kept for the figure of a resource card and its unit, whatever it shows at the moment, so the
/// drawing does not change with every sample: the widest rate, and a share of two digits.
fn figure_room(p: &egui::Painter, device: Device) -> f32 {
    let (figure, unit) = if device == Device::Network { ("4444.4", "MB/s") } else { ("44", "%") };
    widgets::text_width(p, figure, theme::light(30.0)) + 3.0 + widgets::text_width(p, unit, theme::ui(16.0))
}

/// The spaced capitals of a card's title, no wider than `width`: with less space between the letters where they need it (a
/// long word in another language on a narrow card), then cut.
fn label_fit(p: &egui::Painter, pos: Pos2, text: &str, color: Color32, width: f32) -> Rect {
    let font = theme::ui(11.0);
    let full = widgets::tracked_width(p, text, font.clone(), LABEL_TRACKING);
    if full <= width {
        return widgets::tracked_text(p, pos, Align2::LEFT_TOP, text, font, color, LABEL_TRACKING);
    }
    let plain = widgets::text_width(p, text, font.clone());
    if plain <= width {
        let em = LABEL_TRACKING * (width - plain) / (full - plain);
        return widgets::tracked_text(p, pos, Align2::LEFT_TOP, text, font, color, em);
    }
    widgets::text_fit(p, pos, Align2::LEFT_TOP, text, font, color, width)
}

/// Space between the letters of those titles, in parts of the font size.
const LABEL_TRACKING: f32 = 0.14;

fn tracked_header(p: &egui::Painter, pos: Pos2, text: &str, anchor: Align2, pal: &super::theme::Palette) {
    widgets::tracked_text(p, pos, anchor, text, theme::ui(11.0), pal.text_faint, 0.08);
}

/// `text` in the light font, at most `size` high, as large as its lines fit `wrap` by `room`.
fn fitted(p: &egui::Painter, text: &str, size: f32, color: Color32, wrap: f32, room: f32) -> Arc<egui::Galley> {
    let at = |size: f32| rich(p, &[(text, theme::light(size), color)], wrap, size * 1.045);
    [size, 30.0, 22.0].into_iter().filter(|s| *s <= size).map(at).find(|g| g.size().y <= room + 0.5).unwrap_or_else(|| at(15.0))
}

/// Wrapped text in several fonts and colours; every row `line_h` high.
fn rich(p: &egui::Painter, parts: &[(&str, FontId, Color32)], wrap: f32, line_h: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap.max(40.0);
    for (text, font, color) in parts {
        if text.is_empty() {
            continue;
        }
        job.append(text, 0.0, egui::TextFormat { font_id: font.clone(), color: *color, line_height: Some(line_h), ..Default::default() });
    }
    p.layout_job(job)
}

/// "11.8 GB" -> ("11.8", "GB"); "≥ 1.2 GB" -> ("≥ 1.2", "GB").
fn split_unit(s: &str) -> (String, String) {
    // At the last space, so a lower bound keeps its mark with the number ("≥ 1.2 GB").
    match s.rsplit_once(' ') {
        Some((n, u)) => (n.to_string(), u.to_string()),
        None => (s.to_string(), String::new()),
    }
}

/// "24 s" or "6 min" for a level that has held for `held` (rule 52).
fn age(held: Duration) -> String {
    let s = held.as_secs();
    if s < 60 {
        format!("{s} s")
    } else {
        format!("{} min", s / 60)
    }
}

/// The colour role of a timeline event: the status colour it is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EventInk {
    Ok,
    Danger,
    Info,
}

/// The text and colour role of a timeline event of `kind` with the recorder's `text`: a start
/// "<name> started" (ok), an exit "<name> exited" (danger), the name without its "(PID)"; a note
/// in the words of the page Flight Recorder (info).
fn event_line(lang: Lang, kind: &EventKind, text: &str) -> (EventInk, String) {
    match kind {
        EventKind::Started => (EventInk::Ok, tr!(lang, timeline_started, name = strip_pid(text))),
        EventKind::Exited => (EventInk::Danger, tr!(lang, timeline_exited, name = strip_pid(text))),
        EventKind::Note(note) => (EventInk::Info, super::recorder_page::note_text(lang, note)),
    }
}

/// The time shown under an event: the part of the recorder's stamp after its last space.
fn event_clock(time: &str) -> &str {
    time.rsplit(' ').next().unwrap_or(time)
}

/// "chrome.exe (1234)" -> "chrome.exe".
fn strip_pid(text: &str) -> &str {
    match text.rsplit_once(" (") {
        Some((name, rest)) if rest.ends_with(')') => name,
        _ => text,
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}\u{2026}", s.chars().take(max.saturating_sub(1)).collect::<String>())
    }
}

/// Network receive plus send as one series (the Summary card and the Performance preview).
pub fn net_total(hist: &History) -> Series {
    let mut net = Series::new(hist.net_rx.capacity);
    for (a, b) in hist.net_rx.values.iter().zip(&hist.net_tx.values) {
        net.push(a + b);
    }
    net
}

/// Small generic process glyph: a window for apps, a cog-like square for background work, in
/// the colour `c` of the text around it.
pub fn proc_icon(p: &egui::Painter, r: Rect, c: Color32, app: bool) {
    p.rect_filled(r, 2.0, with_alpha(c, 0.25));
    p.rect_stroke(r, 2.0, Stroke::new(1.0_f32, c), egui::StrokeKind::Outside);
    if app {
        p.line_segment([pos2(r.left() + 2.0, r.top() + 4.0), pos2(r.right() - 2.0, r.top() + 4.0)], Stroke::new(1.0_f32, c));
    } else {
        p.circle_stroke(r.center(), 2.5, Stroke::new(1.0_f32, c));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The timeline's text and colour per kind: starts and exits name the process without its
    /// PID, a note is shown as it is.
    #[test]
    fn timeline_event_text_and_colour() {
        assert_eq!(event_line(Lang::En, &EventKind::Started, "chrome.exe (1234)"), (EventInk::Ok, "chrome.exe started".to_string()));
        assert_eq!(event_line(Lang::En, &EventKind::Exited, "chrome.exe (1234)"), (EventInk::Danger, "chrome.exe exited".to_string()));
        let saved = EventKind::Note(crate::pro::recorder::Note::RecordingSaved("made-up.csv".into(), 2));
        assert_eq!(event_line(Lang::En, &saved, ""), (EventInk::Info, "Recording saved: made-up.csv (2 samples)".to_string()));
        // No PID part: the text stays whole.
        assert_eq!(event_line(Lang::En, &EventKind::Started, "svc"), (EventInk::Ok, "svc started".to_string()));
        assert_eq!(event_line(Lang::En, &EventKind::Exited, "a (b) c"), (EventInk::Danger, "a (b) c exited".to_string()));
        assert_eq!(event_line(Lang::En, &EventKind::Exited, "a (b)"), (EventInk::Danger, "a exited".to_string()));
        // Empty text.
        assert_eq!(event_line(Lang::En, &EventKind::Started, ""), (EventInk::Ok, " started".to_string()));
        assert_eq!(event_line(Lang::En, &EventKind::Exited, ""), (EventInk::Danger, " exited".to_string()));
    }

    /// The time under an event is what follows the last space of the stamp.
    #[test]
    fn timeline_event_clock() {
        assert_eq!(event_clock("2026-12-25 14:03:09"), "14:03:09");
        assert_eq!(event_clock("14:03:09"), "14:03:09");
        assert_eq!(event_clock(""), "");
        assert_eq!(event_clock("a b "), "");
    }

    /// "What is my PC doing?" says nothing is under pressure only with every input it judges,
    /// and names the one missing otherwise (#243, rule 41).
    #[test]
    fn the_doing_card_speaks_only_of_its_inputs() {
        let mut s = crate::metrics::Snapshot { seq: 5, ..Default::default() };
        s.cpu.total_pct = Some(10.0);
        s.memory.used_pct = Some(30.0);
        s.disk.active_pct = Some(2.0);
        assert_eq!(doing_note(Lang::En, &s), "No resource is under pressure.");
        s.disk.active_pct = None;
        assert_eq!(doing_note(Lang::En, &s), "The disk has no reading.");
        s.cpu.total_pct = None;
        assert_eq!(doing_note(Lang::En, &s), "The CPU and the disk have no reading.");
        s.seq = 1;
        assert_eq!(doing_note(Lang::En, &s), "The CPU and the disk are measured from the next sample on.");
    }

    /// A GPU card's footer (#243): the memory where reported, never "0 B"; unified memory as such,
    /// never "VRAM" (rule 43); a GPU asleep says so first (rule 44).
    #[test]
    fn gpu_card_footers() {
        assert_eq!(gpu_memory_footer(Lang::En, None, None, None, false), None);
        assert_eq!(gpu_memory_footer(Lang::En, None, Some(8 << 30), None, false).as_deref(), Some("VRAM 8.0 GB total"));
        assert_eq!(gpu_memory_footer(Lang::En, Some(1 << 30), Some(8 << 30), None, false).as_deref(), Some(format!("VRAM {}", super::super::performance::bytes_pair(1 << 30, 8 << 30)).as_str()));
        assert_eq!(gpu_memory_footer(Lang::En, None, None, Some(3 << 30), true).as_deref(), Some("Unified 3.0 GB"));
        assert_eq!(gpu_memory_footer(Lang::En, Some(1), Some(2), None, true), None, "unified: no dedicated figure");
        assert_eq!([GpuRead::Now, GpuRead::HeldTemps, GpuRead::Held, GpuRead::Asleep].map(|r| read_mark(Lang::En, r)), ["", "", "Held \u{b7} ", "Asleep \u{b7} "]);
    }

    /// Whether the pages show a GPU (#243, rule 42): before the first sample, and from a sample
    /// that lists one on; not on a machine whose samples list none.
    #[test]
    fn the_pages_show_a_gpu_from_the_start_or_not_at_all() {
        let smooth = super::super::Smooth::default();
        let shown = |snap: &crate::metrics::Snapshot, hist: &History| FrameData { snap, taken: snap, age: Default::default(), hist, rows: &[], smooth: &smooth, pal: theme::DARK, lang: Lang::En, metric_colors: Default::default(), bloom: 0.0, phase: 0.0, glide: false, time: 0.0, show_self: false, lasting: Default::default(), gpus_separated: false, disks_separated: false }.gpu_shown();
        let none = crate::metrics::Snapshot { seq: 1, ..Default::default() };
        let mut hist = History::new(4);
        assert!(shown(&crate::metrics::Snapshot::default(), &hist), "before the first sample");
        hist.push(&none);
        assert!(!shown(&none, &hist), "no GPU");
        let mut listed = none.clone();
        listed.gpu.adapters = vec![crate::metrics::GpuAdapter { id: "a".into(), ..Default::default() }];
        assert!(shown(&listed, &hist));
        hist.push(&listed);
        hist.push(&none);
        assert!(shown(&none, &hist), "a GPU gone for a while hides nothing");
    }

    /// Wrapped multi-colour text and the level markers lay out and draw.
    #[test]
    fn rich_text_and_markers_draw() {
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    let p = ui.painter().clone();
                    let parts = [("Memory is ", theme::light(44.0), Color32::WHITE), ("almost full", theme::ui(44.0), Color32::RED), (".", theme::light(44.0), Color32::WHITE)];
                    let one = rich(&p, &parts, 2000.0, 46.0);
                    let wrapped = rich(&p, &parts, 200.0, 46.0);
                    assert!(wrapped.size().y > one.size().y, "narrow text wraps onto more rows");
                    p.galley(pos2(20.0, 20.0), wrapped, Color32::WHITE);
                    for (i, level) in [Level::Good, Level::Elevated, Level::Critical].into_iter().enumerate() {
                        marker(&p, pos2(20.0 + i as f32 * 20.0, 300.0), level, Color32::RED);
                    }
                });
            }).drop_without_applying_deltas();
        }
    }

    #[test]
    fn units_split_off_numbers() {
        assert_eq!(split_unit("11.8 GB"), ("11.8".to_string(), "GB".to_string()));
        assert_eq!(split_unit("0 B/s"), ("0".to_string(), "B/s".to_string()));
        assert_eq!(split_unit("\u{2265} 1.2 GB"), ("\u{2265} 1.2".to_string(), "GB".to_string()));
        assert_eq!(split_unit("\u{2014}"), ("\u{2014}".to_string(), String::new()));
    }

    #[test]
    fn event_texts_lose_their_pid() {
        assert_eq!(strip_pid("chrome.exe (1234)"), "chrome.exe");
        assert_eq!(strip_pid("Recording started"), "Recording started");
    }

    #[test]
    fn long_names_are_clipped() {
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("Microsoft Edge WebView2", 10).chars().count(), 10);
    }

    #[test]
    fn the_leader_follows_the_bottleneck() {
        let g = |key: &str, cpu: f32, memory: u64| AppGroup { key: key.into(), name: key.into(), count: 1, cpu: Total::of(Some(cpu as f64)), memory: Total::of(Some(memory as f64)), io_bps: Total::of(Some(0.0)), gpu: Total::of(Some(0.0)), has_window: true, system: false, top: 0, root: 0, icon: None };
        let groups = [g("a", 50.0, 10), g("b", 5.0, 900)];
        assert_eq!(leader(&groups, Some(Bottleneck::Memory)).map(|g| g.key.as_str()), Some("b"));
        assert_eq!(leader(&groups, Some(Bottleneck::Cpu)).map(|g| g.key.as_str()), Some("a"));
        assert_eq!(leader(&groups, None).map(|g| g.key.as_str()), Some("a"));
        assert!(leader(&[], None).is_none());
    }

    /// An app leads only with a figure above what the sentence prints as 0 (#317): never "0 B/s",
    /// "0%" or "0 B" as the cause, also not as a lower bound; the largest such figure leads.
    #[test]
    fn the_leader_has_a_figure_that_shows() {
        let none = Total::of(None);
        let with = |key: &str, b: Bottleneck, v: Total| {
            let mut g = AppGroup { key: key.into(), name: key.into(), count: 1, cpu: none, memory: none, io_bps: none, gpu: none, has_window: true, system: false, top: 0, root: 0, icon: None };
            match b {
                Bottleneck::Cpu => g.cpu = v,
                Bottleneck::Memory => g.memory = v,
                Bottleneck::Disk => g.io_bps = v,
            }
            g
        };
        let lead = |groups: &[AppGroup], b: Option<Bottleneck>| leader(groups, b).map(|g| g.key.clone());
        for b in [Bottleneck::Cpu, Bottleneck::Memory, Bottleneck::Disk] {
            let bs = if b == Bottleneck::Cpu { vec![Some(b), None] } else { vec![Some(b)] };
            for bb in bs {
                // What prints as 0 never leads: 0, -0.0, a trace, the rounding edge, a negative
                // value, a lower bound of 0, no reading.
                for v in [bytes(0.0), bytes(-0.0), bytes(0.3), bytes(0.5), bytes(-5.0), partial(0.0), partial(0.4), none] {
                    assert_eq!(lead(&[with("a", b, v)], bb), None, "{bb:?} {v:?}");
                }
                // What prints as 1 leads, as does a lower bound that does.
                for v in [bytes(0.6), bytes(1.0), partial(1.0), bytes(1e30)] {
                    assert_eq!(lead(&[with("a", b, v)], bb).as_deref(), Some("a"), "{bb:?} {v:?}");
                }
                // The largest of those that show leads; one printing 0 never does, whatever comes
                // after it.
                let groups = [with("zero", b, bytes(0.0)), with("small", b, bytes(2.0)), with("big", b, bytes(900.0)), with("trace", b, bytes(0.4))];
                assert_eq!(lead(&groups, bb).as_deref(), Some("big"), "{bb:?}");
                assert_eq!(lead(&[groups[0].clone(), groups[3].clone()], bb), None, "{bb:?}");
            }
        }
        // The rounding edge is decided on the printed text: just above 0.5 prints 1 and leads,
        // just below prints 0 and does not.
        for (b, zero, one) in [(Bottleneck::Cpu, "0%", "1%"), (Bottleneck::Memory, "0 B", "1 B"), (Bottleneck::Disk, "0 B/s", "1 B/s")] {
            let fmt = doing_format(Some(b));
            let (above, below) = (0.5 + 1e-9, 0.5 - 1e-9);
            assert_eq!((fmt(above).as_str(), fmt(below).as_str()), (one, zero), "{b:?}");
            assert_eq!(lead(&[with("a", b, bytes(above))], Some(b)).as_deref(), Some("a"), "{b:?}: prints {one}");
            assert_eq!(lead(&[with("a", b, bytes(below))], Some(b)), None, "{b:?}: prints {zero}");
        }
        // On a tie the first in the page's order leads, as Top consumers lists it first.
        for b in [Bottleneck::Cpu, Bottleneck::Memory, Bottleneck::Disk] {
            let groups = [with("small", b, bytes(1.0)), with("first", b, bytes(40.0)), with("second", b, bytes(40.0)), with("third", b, bytes(40.0))];
            assert_eq!(lead(&groups, Some(b)).as_deref(), Some("first"), "{b:?}");
            assert_eq!(lead(&groups[2..], Some(b)).as_deref(), Some("second"), "{b:?}");
            let bound = [with("bound", b, partial(40.0)), with("exact", b, bytes(40.0))];
            assert_eq!(lead(&bound, Some(b)).as_deref(), Some("bound"), "{b:?}: a lower bound ties by its known part");
        }
        let calm = [with("first", Bottleneck::Cpu, bytes(40.0)), with("second", Bottleneck::Cpu, bytes(40.0))];
        assert_eq!(lead(&calm, None).as_deref(), Some("first"));
        assert_eq!(busiest_app(&calm).map(|g| g.key.as_str()), Some("first"), "the verdict and the card name the same app on a tie");
        // The disk case of the issue: an app read that reads and writes nothing is not the cause.
        let mut own = app("Own App", 2, 0.0, 1.0e9, 0.0);
        own.io_bps = partial(0.0);
        let mut other = app("Other User's App", 1, 0.0, 1.0e8, 0.0);
        other.io_bps = none;
        assert_eq!(card(&[own.clone(), other.clone()], Some(Bottleneck::Disk)), ("No app TMOP can read is reading or writing a noticeable amount right now.".to_string(), vec!["This is expected".to_string()]));
        own.io_bps = bytes(3.0 * 1024.0);
        assert_eq!(card(&[own, other], Some(Bottleneck::Disk)), ("Own App is reading and writing 3.0 KB/s across 2 processes.".to_string(), vec!["See Own App's processes".to_string(), "End Own App\u{2026}".to_string(), "This is expected".to_string()]));
        // "Where the memory went" still shows the largest app, whatever it holds.
        assert_eq!(largest_memory(&[with("a", Bottleneck::Memory, bytes(0.0))]).map(|g| g.key.as_str()), Some("a"));
        assert_eq!(largest_memory(&[with("a", Bottleneck::Memory, none)]), None);
        assert_eq!(memory_parts(Lang::En, &[with("a", Bottleneck::Memory, bytes(0.0))], &mem(1000, 0, Some(0)))[0], ("a".to_string(), bytes(0.0)));
    }

    /// Every bottleneck, with and without an app that leads, read or not (#317): the sentence names
    /// an app only with its figure for that resource above 0 as printed, the buttons name exactly
    /// the app the sentence names (See, End) or none, and without one the sentence speaks of the
    /// resource. Over many generated sets of apps.
    #[test]
    fn the_doing_card_names_only_a_cause_it_shows() {
        let values = [Total::of(None), bytes(0.0), bytes(-0.0), bytes(0.3), bytes(0.5), bytes(0.6), bytes(2.0), bytes(5e6), partial(0.0), partial(0.4), partial(3e9)];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut seen = std::collections::HashSet::new();
        for _ in 0..3000 {
            let groups: Vec<AppGroup> = (0..next(4))
                .map(|i| {
                    let mut g = app(&format!("App {i}"), 1 + next(3), 0.0, 0.0, 0.0);
                    g.cpu = values[next(values.len())];
                    g.memory = values[next(values.len())];
                    g.io_bps = values[next(values.len())];
                    g
                })
                .collect();
            let first = next(2) == 0;
            assert_eq!(busiest_app(&groups).is_some(), leader(&groups, Some(Bottleneck::Cpu)).is_some(), "the verdict names a busiest app exactly when the card names one for the CPU");
            for b in [None, Some(Bottleneck::Cpu), Some(Bottleneck::Memory), Some(Bottleneck::Disk)] {
                let (sentence, buttons) = card_at(&groups, b, first);
                let figure = doing_figure(b);
                let shown = groups.iter().filter(|g| figure(g).value().is_some_and(|v| v > 0.0 && doing_format(b)(v + 0.0) != doing_format(b)(0.0))).count();
                match leader(&groups, b) {
                    Some(g) => {
                        assert!(sentence.starts_with(&format!("{} is ", g.name)), "{sentence}");
                        let figure_text = figure(g).words(doing_format(b));
                        let zero = doing_format(b)(0.0);
                        assert!(figure_text != zero && figure_text != format!("at least {zero}"), "the cause's figure shows as 0: {sentence}");
                        assert!(sentence.contains(&figure_text), "{sentence}");
                        let mut want = vec![format!("See {}'s processes", g.name)];
                        if b.is_some() {
                            want.push(format!("End {}\u{2026}", g.name));
                        }
                        assert_eq!(buttons[..buttons.len() - 1], want[..], "{sentence}");
                        seen.insert(format!("{b:?} lead"));
                    }
                    None => {
                        assert_eq!(shown, 0, "an app that shows was left out: {sentence}");
                        assert_eq!(buttons.len(), 1, "no app named, no button for one: {buttons:?}");
                        // What was read, worked out here from the figures themselves.
                        let any = groups.iter().any(|g| figure(g).value().is_some());
                        let full = groups.iter().all(|g| figure(g).complete() && figure(g).value().is_some() && !figure(g).partial());
                        let state = match (any, full) {
                            (false, _) if first => "yet",
                            (false, _) => "could not",
                            (true, true) => "all",
                            (true, false) => "some",
                        };
                        let word = match b {
                            Some(Bottleneck::Memory) => "memory",
                            Some(Bottleneck::Disk) => if any { "reading or writing" } else { "disk" },
                            _ => "processor",
                        };
                        assert!(sentence.contains(word), "{sentence}");
                        match state {
                            "yet" => assert!(sentence.starts_with("No app has a ") && sentence.ends_with(" reading yet."), "{sentence}"),
                            "could not" => assert!(sentence.starts_with("No app's ") && sentence.ends_with(" could be read."), "{sentence}"),
                            "some" => assert!(sentence.starts_with("No app TMOP can read is "), "{sentence}"),
                            _ => assert!(sentence.starts_with("No app is ") && sentence.ends_with(" right now."), "{sentence}"),
                        }
                        seen.insert(format!("{b:?} none {state}"));
                    }
                }
            }
        }
        assert_eq!(seen.len(), 20, "every bottleneck with a leader, and without one in each state of reading: {seen:?}");
    }

    /// The verdict's busiest app (#320 review): the first in the page's order whose CPU share
    /// prints above 0%, never one shown as "0% CPU".
    #[test]
    fn the_busiest_app_shows_its_cpu() {
        let with = |name: &str, cpu: Total| {
            let mut g = app(name, 1, 0.0, 1.0, 1.0);
            g.cpu = cpu;
            g
        };
        let busiest = |groups: &[AppGroup]| busiest_app(groups).map(|g| g.name.clone());
        for cpu in [Total::of(None), bytes(0.0), bytes(-0.0), bytes(0.3), bytes(0.5), bytes(-3.0), partial(0.0), partial(0.4)] {
            assert_eq!(busiest(&[with("A", cpu)]), None, "{cpu:?}");
        }
        for cpu in [bytes(0.6), bytes(1.0), partial(1.0), bytes(1e9)] {
            assert_eq!(busiest(&[with("A", cpu)]).as_deref(), Some("A"), "{cpu:?}");
        }
        let groups = [with("Trace", bytes(0.4)), with("Small", bytes(0.7)), with("Big", bytes(50.0))];
        assert_eq!(busiest(&groups).as_deref(), Some("Small"), "the first that shows in the page's order, not the largest");
        // The verdict: no "(0% CPU)" with only a trace; the app with its figure otherwise.
        let mut s = crate::metrics::Snapshot { seq: 5, ..Default::default() };
        s.cpu.total_pct = Some(85.0);
        s.memory.used_pct = Some(30.0);
        s.disk.active_pct = Some(2.0);
        let verdict = |groups: &[AppGroup]| health::health_with(&s, busiest_app(groups).map(|g| (g.name.clone(), g.cpu)), health::Lasting::default()).detail;
        assert_eq!(verdict(&groups[..1]), "The processor is at 85%.");
        assert_eq!(verdict(&groups), "The processor is at 85%. Small is the busiest app right now (1% CPU).");
    }

    fn group(key: &str, memory: Total, has_window: bool) -> AppGroup {
        let none = Total::of(None);
        AppGroup { key: key.into(), name: key.into(), count: 1, cpu: none, memory, io_bps: none, gpu: none, has_window, system: false, top: 0, root: 0, icon: None }
    }

    fn bytes(v: f64) -> Total {
        Total::of(Some(v))
    }

    /// A memory sample as a reader writes it: a share in use only when the figures make sense.
    fn mem(total: u64, available: u64, cached: Option<u64>) -> crate::metrics::MemorySample {
        let used_pct = (total > 0 && available <= total).then(|| ((total - available) as f64 / total as f64 * 100.0) as f32);
        crate::metrics::MemorySample { total, available, cached, used_pct, ..Default::default() }
    }

    /// A Total of two members, one of them without a reading: a lower bound (rule 47).
    fn partial(v: f64) -> Total {
        bytes(v).sum(Total::of(None))
    }

    /// The level of each resource comes from its own reading only; no reading is Good, never a
    /// level; CPU and disk wait 30 s before Critical, memory and the GPU do not.
    #[test]
    fn resource_levels_follow_the_readings() {
        use Level::{Critical, Elevated, Good};
        let none = health::Lasting::default();
        let mut s = crate::metrics::Snapshot::default();
        assert_eq!(resource_levels(&s, &none), [Good; 4], "the placeholder has no readings");
        s.cpu.total_pct = Some(79.9);
        s.memory.used_pct = Some(74.9);
        s.disk.active_pct = Some(59.9);
        s.gpu.utilization_pct = Some(79.9);
        assert_eq!(resource_levels(&s, &none), [Good; 4], "just below each first threshold");
        s.cpu.total_pct = Some(80.0);
        s.memory.used_pct = Some(75.0);
        s.disk.active_pct = Some(60.0);
        s.gpu.utilization_pct = Some(80.0);
        assert_eq!(resource_levels(&s, &none), [Elevated; 4], "at each first threshold");
        s.cpu.total_pct = Some(95.0);
        s.memory.used_pct = Some(90.0);
        s.disk.active_pct = Some(90.0);
        s.gpu.utilization_pct = Some(95.0);
        assert_eq!(resource_levels(&s, &none), [Elevated, Critical, Elevated, Critical], "CPU and disk not critical for long enough");
        let just_short = health::Lasting { cpu: health::CRITICAL_AFTER - Duration::from_millis(1), disk: health::CRITICAL_AFTER - Duration::from_millis(1), ..none };
        assert_eq!(resource_levels(&s, &just_short), [Elevated, Critical, Elevated, Critical]);
        let cpu_long = health::Lasting { cpu: health::CRITICAL_AFTER, ..none };
        assert_eq!(resource_levels(&s, &cpu_long), [Critical, Critical, Elevated, Critical], "the CPU's time counts for the CPU only");
        let disk_long = health::Lasting { disk: health::CRITICAL_AFTER, ..none };
        assert_eq!(resource_levels(&s, &disk_long), [Elevated, Critical, Critical, Critical], "the disk's time counts for the disk only");
        s.cpu.total_pct = Some(f32::MAX);
        s.memory.used_pct = Some(100.0);
        assert_eq!(resource_levels(&s, &cpu_long)[..2], [Critical, Critical]);
        // Each reading missing on its own leaves only its own resource Good.
        let full = s.clone();
        for i in 0..4 {
            let mut t = full.clone();
            match i {
                0 => t.cpu.total_pct = None,
                1 => t.memory.used_pct = None,
                2 => t.disk.active_pct = None,
                _ => t.gpu.utilization_pct = None,
            }
            let mut want = resource_levels(&full, &cpu_long);
            want[i] = Good;
            assert_eq!(resource_levels(&t, &cpu_long), want, "resource {i} without a reading");
        }
    }

    /// The hero's button says where it leads, and leads there.
    #[test]
    fn the_hero_button_leads_where_it_says() {
        for (b, label, col) in [(Bottleneck::Memory, "Show memory users", Column::Memory), (Bottleneck::Cpu, "Show CPU users", Column::Cpu), (Bottleneck::Disk, "Show disk users", Column::Disk)] {
            assert_eq!(hero_action(Lang::En, true, Some(b)), (label, true, Go::Sort(col)));
            // Dismissed ("This is expected") or not critical: no call to act.
            assert_eq!(hero_action(Lang::En, false, Some(b)), ("What is my PC doing?", false, Go::ToggleExplain));
        }
        assert_eq!(hero_action(Lang::En, true, None), ("What is my PC doing?", false, Go::ToggleExplain));
        assert_eq!(hero_action(Lang::En, false, None).2, Go::ToggleExplain);
        assert_eq!(explain_close(Lang::En, Level::Good), ("Hide", Go::ToggleExplain));
        assert_eq!(explain_close(Lang::En, Level::Elevated), ("This is expected", Go::Dismiss));
        assert_eq!(explain_close(Lang::En, Level::Critical), ("This is expected", Go::Dismiss));
    }

    #[test]
    fn the_cpu_card_footer_shows_what_it_has() {
        let s = |v: &str| Some(v.to_string());
        assert_eq!(cpu_footer(s("4.20 GHz"), s("61 \u{b0}C")), "4.20 GHz \u{b7} 61 \u{b0}C");
        assert_eq!(cpu_footer(s("4.20 GHz"), None), "4.20 GHz");
        assert_eq!(cpu_footer(None, s("61 \u{b0}C")), "61 \u{b0}C");
        assert_eq!(cpu_footer(None, None), crate::metrics::reading::NONE_TEXT);
    }

    /// The one GPU card's footer (#243): memory where reported, else what the card has no
    /// reading of, the name only beside a reading, and "Held" before a held utilisation.
    #[test]
    fn the_gpu_card_footer() {
        use crate::metrics::{GpuAdapter, GpuSample};
        let adapter = |name: &str, util: Option<f32>, read: GpuRead| GpuAdapter { id: name.into(), name: name.into(), utilization_pct: util, read, ..Default::default() };
        let mut g = GpuSample::default();
        assert_eq!(gpu_footer(Lang::En, &g), "No reading", "nothing listed, nothing read");
        g.adapters = vec![adapter("iGPU", None, GpuRead::Asleep)];
        assert_eq!(gpu_footer(Lang::En, &g), "Asleep");
        g.adapters = vec![adapter("iGPU", None, GpuRead::Now)];
        assert_eq!(gpu_footer(Lang::En, &g), "No reading", "listed, not asleep, no utilisation");
        g.adapters = vec![adapter("iGPU", Some(0.0), GpuRead::Now)];
        g.utilization_pct = Some(0.0);
        assert_eq!(gpu_footer(Lang::En, &g), "iGPU", "a measured 0 is a reading");
        g.adapters.push(adapter("dGPU", None, GpuRead::Asleep));
        assert_eq!(gpu_footer(Lang::En, &g), crate::metrics::reading::NONE_TEXT, "two GPUs: no single name; one awake is no sleep");
        g.dedicated_used = Some(1 << 30);
        g.dedicated_total = Some(8 << 30);
        assert_eq!(Some(gpu_footer(Lang::En, &g)), gpu_memory_footer(Lang::En, Some(1 << 30), Some(8 << 30), None, false), "memory first");
        // Held: the utilisation shown is a GPU's last reading.
        let mut h = GpuSample { utilization_pct: Some(40.0), adapters: vec![adapter("dGPU", Some(40.0), GpuRead::Held)], ..Default::default() };
        assert_eq!(gpu_footer(Lang::En, &h), "Held \u{b7} dGPU");
        h.adapters.push(adapter("iGPU", Some(40.0), GpuRead::Now));
        assert_eq!(gpu_footer(Lang::En, &h), crate::metrics::reading::NONE_TEXT, "another GPU read now shows the same figure: not held");
        // Apple Silicon: unified memory, never VRAM.
        let mut u = GpuSample { utilization_pct: Some(5.0), shared_used: Some(3 << 30), adapters: vec![GpuAdapter { unified: true, ..adapter("M2", Some(5.0), GpuRead::Now) }], ..Default::default() };
        assert_eq!(gpu_footer(Lang::En, &u), "Unified 3.0 GB");
        u.shared_used = None;
        assert_eq!(gpu_footer(Lang::En, &u), "M2");
    }

    #[test]
    fn top_consumer_columns() {
        let names = |w: f32, proc_gpu: bool, shown: bool| consumer_columns(w, proc_gpu, shown).into_iter().map(|c| consumer_title(Lang::En, c.0)).collect::<Vec<_>>();
        assert_eq!(names(519.9, true, true), ["CPU", "Memory"], "narrow: no Disk, no GPU");
        assert_eq!(names(520.0, false, true), ["CPU", "Memory", "Disk"]);
        assert_eq!(names(520.0, true, false), ["CPU", "Memory", "Disk"], "no GPU shown: no GPU column");
        assert_eq!(names(520.0, true, true), ["CPU", "Memory", "Disk", "GPU"]);
        assert_eq!(names(0.0, false, false), ["CPU", "Memory"]);
        assert_eq!(consumer_columns(4000.0, true, true).iter().map(|c| c.1).sum::<f32>(), 150.0 + 92.0 + 92.0 + 64.0);
    }

    /// The figures of a Top consumers row (rules 34 and 47, #307): a dash only for no reading, "≥"
    /// for a figure some members lack, and an idle app's 0 printed as "0 B/s" and "0%", dimmed.
    #[test]
    fn top_consumer_cells() {
        let dash = (crate::metrics::reading::NONE_TEXT.to_string(), true);
        let mut g = group("a", bytes(2048.0), true);
        g.cpu = bytes(9.5);
        assert_eq!(consumer_cell(Column::Cpu, &g), ("9.5%".to_string(), false));
        g.cpu = partial(9.5);
        assert_eq!(consumer_cell(Column::Cpu, &g), ("\u{2265} 9.5%".to_string(), false));
        g.cpu = Total::of(None);
        assert_eq!(consumer_cell(Column::Cpu, &g), dash);
        assert_eq!(consumer_cell(Column::Memory, &g), ("2.0 KB".to_string(), false));
        g.memory = partial(2048.0);
        assert_eq!(consumer_cell(Column::Memory, &g), ("\u{2265} 2.0 KB".to_string(), false));
        g.memory = Total::of(None);
        assert_eq!(consumer_cell(Column::Memory, &g), dash);
        assert_eq!(consumer_cell(Column::Disk, &g), dash, "no member with a disk reading");
        assert_eq!(consumer_cell(Column::Gpu, &g), dash, "no member with a GPU reading");
        g.io_bps = bytes(0.0);
        assert_eq!(consumer_cell(Column::Disk, &g), ("0 B/s".to_string(), true), "an app that moved nothing: 0, dimmed, not the no-reading dash");
        g.io_bps = bytes(0.4);
        assert_eq!(consumer_cell(Column::Disk, &g), ("0 B/s".to_string(), true));
        g.io_bps = bytes(0.99);
        assert_eq!(consumer_cell(Column::Disk, &g), ("1 B/s".to_string(), false), "shows as 1 B/s: not dimmed");
        g.io_bps = bytes(1.0);
        assert_eq!(consumer_cell(Column::Disk, &g), ("1 B/s".to_string(), false));
        g.io_bps = partial(0.0);
        assert_eq!(consumer_cell(Column::Disk, &g), ("\u{2265} 0 B/s".to_string(), true), "a lower bound of 0 keeps its mark");
        g.io_bps = partial(5.0 * 1024.0 * 1024.0);
        assert_eq!(consumer_cell(Column::Disk, &g), ("\u{2265} 5.0 MB/s".to_string(), false));
        g.gpu = bytes(0.0);
        assert_eq!(consumer_cell(Column::Gpu, &g), ("0%".to_string(), true), "an app that used no GPU: 0%, dimmed");
        g.gpu = bytes(0.04);
        assert_eq!(consumer_cell(Column::Gpu, &g), ("0%".to_string(), true));
        g.gpu = bytes(0.05);
        assert_eq!(consumer_cell(Column::Gpu, &g), ("0%".to_string(), true), "0.04 % and 0.05 % look the same");
        g.gpu = bytes(0.6);
        assert_eq!(consumer_cell(Column::Gpu, &g), ("1%".to_string(), false));
        g.gpu = bytes(37.0);
        assert_eq!(consumer_cell(Column::Gpu, &g), ("37%".to_string(), false));
        // The edge of rounding: what prints as 0 is dim, what prints as 1 is not.
        g.io_bps = bytes(0.5);
        assert_eq!(consumer_cell(Column::Disk, &g), ("0 B/s".to_string(), true));
        g.io_bps = bytes(0.51);
        assert_eq!(consumer_cell(Column::Disk, &g), ("1 B/s".to_string(), false));
        g.gpu = bytes(0.49);
        assert_eq!(consumer_cell(Column::Gpu, &g), ("0%".to_string(), true));
        // A reading of -0.0 is 0, dimmed, never "-0".
        g.io_bps = bytes(-0.0);
        assert_eq!(consumer_cell(Column::Disk, &g), ("0 B/s".to_string(), true));
        g.gpu = bytes(-0.0);
        assert_eq!(consumer_cell(Column::Gpu, &g), ("0%".to_string(), true));
        g.cpu = bytes(-0.0);
        assert_eq!(consumer_cell(Column::Cpu, &g), ("0.0%".to_string(), false));
        g.memory = bytes(-0.0);
        assert_eq!(consumer_cell(Column::Memory, &g), ("0 B".to_string(), false));
        g.cpu = bytes(0.0);
        assert!(!consumer_cell(Column::Cpu, &g).1, "CPU and memory are dimmed only without a reading");
        assert_ne!(consumer_cell(Column::Cpu, &g).0, crate::metrics::reading::NONE_TEXT);
        assert_eq!(consumer_cell(Column::Network, &g), dash, "a column the row has no figure for");
    }

    /// "Where the memory went" counts each app once, keeps the lower-bound mark of a sum, and
    /// never counts the cache as free.
    #[test]
    fn where_the_memory_went() {
        let groups = [group("small", bytes(100.0), true), group("big", bytes(900.0), true), group("service", bytes(50.0), false), group("unread", partial(20.0), false), group("gone", Total::of(None), true)];
        let parts = memory_parts(Lang::En, &groups, &mem(2000, 1000, Some(300)));
        let text: Vec<(String, String)> = parts.iter().map(|(l, t)| (l.clone(), t.text(format_bytes))).collect();
        assert_eq!(
            text,
            [
                ("big".to_string(), "900 B".to_string()),
                ("Other apps".to_string(), "\u{2265} 100 B".to_string()),
                (crate::process::os_group().to_string(), "\u{2265} 70 B".to_string()),
                ("Cache".to_string(), "300 B".to_string()),
                ("Free".to_string(), "700 B".to_string()),
            ],
            "the largest app is not counted again in Other apps; a member without a reading marks the sum"
        );
        let cache_over = memory_parts(Lang::En, &groups, &mem(2000, 1000, Some(5000)));
        assert_eq!((cache_over[3].1.value(), cache_over[4].1.value()), (Some(1000.0), Some(0.0)), "cache never above what is available");
        let huge = memory_parts(Lang::En, &[], &mem(u64::MAX, u64::MAX, Some(0)));
        assert_eq!(huge[4].1.value(), Some(u64::MAX as f64));
        let windowless = memory_parts(Lang::En, &[group("svc", bytes(10.0), false), group("svc2", bytes(4.0), false)], &mem(1000, 0, Some(0)));
        assert_eq!(windowless[0].0, "svc", "the largest app may be one without a window");
        assert_eq!(windowless[1].1.value(), None, "no other app with a window: no reading, not 0");
        assert_eq!(windowless[2].1.text(format_bytes), "4 B");
        let long = memory_parts(Lang::En, &[group("Microsoft Edge WebView2 Runtime", bytes(1.0), true)], &mem(1000, 0, Some(0)));
        assert_eq!(long[0].0.chars().count(), 22);
        let empty = memory_parts(Lang::En, &[], &mem(1000, 0, Some(0)));
        assert_eq!(empty[0].0, "Largest app");
        assert_eq!((empty[1].1.value(), empty[2].1.value()), (None, None));
        assert_eq!((empty[3].1.text(format_bytes), empty[4].1.text(format_bytes)), ("0 B".to_string(), "0 B".to_string()), "a cache and free memory read as 0 are readings");
    }

    /// #306: each of the five cases of the issue shows "—" (or leaves the note out), never "0 B".
    #[test]
    fn where_the_memory_went_without_readings() {
        let none = crate::metrics::reading::NONE_TEXT.to_string();
        let texts = |parts: &[(String, Total); 5]| parts.iter().map(|(_, t)| t.text(format_bytes)).collect::<Vec<_>>();
        let groups = [group("app", bytes(900.0), true), group("svc", bytes(50.0), false)];
        // 1. No app has a memory reading (the process list not read yet, or no member read).
        for g in [&[][..], &[group("unread", Total::of(None), true), group("unread2", Total::of(None), false)][..]] {
            let parts = memory_parts(Lang::En, g, &mem(2000, 1000, Some(300)));
            assert_eq!(parts[0].0, "Largest app");
            assert_eq!(texts(&parts), [none.clone(), none.clone(), none.clone(), "300 B".to_string(), "700 B".to_string()], "no app with a reading: a dash, not 0 B");
        }
        // 2. Memory not read (the placeholder, a failed read; Windows starts every sample from the
        //    default): the raw figures are 0, the accessor gives no reading.
        let failed = crate::metrics::MemorySample::default();
        let parts = memory_parts(Lang::En, &groups, &failed);
        assert_eq!(texts(&parts)[3..], [none.clone(), none.clone()], "no Cache 0 B, no Free 0 B");
        assert_eq!(texts(&parts)[..3], ["900 B".to_string(), none.clone(), "50 B".to_string()], "the apps stay");
        // 3. The decoder rejected the values (more available than installed): no share in use, so
        //    the available memory is no reading; the cache, read on its own, stays one.
        let rejected = crate::metrics::MemorySample { total: 1000, available: 4000, cached: Some(300), used_pct: None, ..Default::default() };
        let parts = memory_parts(Lang::En, &groups, &rejected);
        assert_eq!(texts(&parts)[3..], ["300 B".to_string(), none.clone()], "never Free 3.6 KB from a rejected value");
        // 4. Only the cache read failed: no cache reading, so free (available minus cache) has none
        //    either; the memory tile's "free" (the available memory) is not this figure.
        let no_cache = crate::metrics::MemorySample { total: 1000, available: 400, cached: None, used_pct: Some(60.0), ..Default::default() };
        let parts = memory_parts(Lang::En, &groups, &no_cache);
        assert_eq!(texts(&parts)[3..], [none.clone(), none.clone()], "no Cache 0 B, and no Free that counts the cache as free");
        // 5. Physical memory not read: the "installed" note is left out, never "0 B installed".
        assert_eq!(installed_text(Lang::En, failed.total_bytes()), "");
        let read = crate::metrics::MemorySample { total: 16 << 30, ..Default::default() };
        assert_eq!(installed_text(Lang::En, read.total_bytes()), "16.0 GB installed");
        // A partial sum keeps its mark beside parts without a reading.
        let parts = memory_parts(Lang::En, &[group("big", bytes(900.0), true), group("half", partial(20.0), true)], &crate::metrics::MemorySample::default());
        assert_eq!(texts(&parts), ["900 B".to_string(), "\u{2265} 20 B".to_string(), none.clone(), none.clone(), none]);
    }

    /// The card's bar (#306 review): the parts fill it when all are read, as before; a part
    /// without a reading leaves its stretch empty; no reading of physical memory, no bar.
    #[test]
    fn the_memory_card_bar() {
        let fill = |groups: &[AppGroup], m: &crate::metrics::MemorySample| {
            let f = memory_bar(&memory_parts(Lang::En, groups, m).map(|p| p.1), m);
            (f.weights, f.rest)
        };
        let groups = [group("big", bytes(900.0), true), group("small", bytes(100.0), true), group("svc", bytes(50.0), false)];
        // Everything read: the parts fill the bar exactly as before (no empty stretch).
        assert_eq!(fill(&groups, &mem(2000, 1000, Some(300))), (vec![900.0, 100.0, 50.0, 300.0, 700.0], 0.0));
        // The cache read failed (Windows GetPerformanceInfo alone): the apps keep their share of
        // 2000, the rest is empty, never apps across the whole bar.
        assert_eq!(fill(&groups, &mem(2000, 1000, None)), (vec![900.0, 100.0, 50.0, 0.0, 0.0], 950.0));
        // No app read yet.
        assert_eq!(fill(&[], &mem(2000, 1000, Some(300))), (vec![0.0, 0.0, 0.0, 300.0, 700.0], 1000.0));
        // Values the decoder rejected: the apps and the cache at their share of the total.
        let rejected = crate::metrics::MemorySample { total: 2000, available: 4000, cached: Some(300), used_pct: None, ..Default::default() };
        assert_eq!(fill(&groups, &rejected), (vec![900.0, 100.0, 50.0, 300.0, 0.0], 650.0));
        // The first sample, a failed read, Linux `MemTotal: 0`: no total, an empty bar.
        assert_eq!(fill(&groups, &crate::metrics::MemorySample::default()), (vec![0.0; 5], 0.0));
    }

    /// An app group for "What is my PC doing?" with all figures read.
    fn app(name: &str, count: usize, cpu: f64, memory: f64, io: f64) -> AppGroup {
        AppGroup { key: name.to_lowercase(), name: name.into(), count, cpu: bytes(cpu), memory: bytes(memory), io_bps: bytes(io), gpu: bytes(0.0), has_window: true, system: false, top: 4, root: 7, icon: None }
    }

    fn sentence_text(parts: &[(String, Ink)]) -> String {
        parts.iter().map(|(t, _)| t.as_str()).collect()
    }

    /// The sentence of "What is my PC doing?" (#301): the app, its figure for the bottleneck in
    /// the pressure colour, "across N processes" only for more than one, the busiest app's two
    /// figures when nothing is under pressure, and the sentence without an app.
    #[test]
    fn the_doing_sentence() {
        use Ink::{Bold, Hot, Light};
        let gb = (1u64 << 30) as f64;
        let one = app("Graphics Studio", 1, 42.4, gb, 5.0 * 1024.0 * 1024.0);
        let many = app("Graphics Studio", 3, 42.6, 2.5 * gb, 512.0);
        let inks = |parts: &[(String, Ink)]| parts.iter().map(|p| p.1).collect::<Vec<_>>();
        let memory = doing_sentence(Lang::En, Some(&one), Some(Bottleneck::Memory), Read::AllApps, false);
        assert_eq!(sentence_text(&memory), "Graphics Studio is holding 1.0 GB of memory.");
        assert_eq!(inks(&memory), [Bold, Light, Hot, Light]);
        assert_eq!(memory[2].0, "1.0 GB", "the figure alone carries the colour");
        assert_eq!(sentence_text(&doing_sentence(Lang::En, Some(&many), Some(Bottleneck::Memory), Read::AllApps, false)), "Graphics Studio is holding 2.5 GB of memory across 3 processes.");
        let cpu = doing_sentence(Lang::En, Some(&one), Some(Bottleneck::Cpu), Read::AllApps, false);
        assert_eq!(sentence_text(&cpu), "Graphics Studio is using 42% of the processor.");
        assert_eq!(inks(&cpu), [Bold, Light, Hot, Light]);
        assert_eq!(cpu[2].0, "42%");
        assert_eq!(sentence_text(&doing_sentence(Lang::En, Some(&many), Some(Bottleneck::Cpu), Read::AllApps, false)), "Graphics Studio is using 43% of the processor across 3 processes.");
        let disk = doing_sentence(Lang::En, Some(&one), Some(Bottleneck::Disk), Read::AllApps, false);
        assert_eq!(sentence_text(&disk), "Graphics Studio is reading and writing 5.0 MB/s.");
        assert_eq!(inks(&disk), [Bold, Light, Hot, Light]);
        assert_eq!(disk[2].0, "5.0 MB/s");
        assert_eq!(sentence_text(&doing_sentence(Lang::En, Some(&many), Some(Bottleneck::Disk), Read::AllApps, false)), "Graphics Studio is reading and writing 512 B/s across 3 processes.");
        let calm = doing_sentence(Lang::En, Some(&many), None, Read::AllApps, false);
        assert_eq!(sentence_text(&calm), "Graphics Studio is the busiest app, using 43% of the processor and 2.5 GB of memory.", "no \"across\" when nothing is under pressure");
        assert_eq!(inks(&calm), [Bold, Light, Bold, Light, Bold, Light], "nothing in the pressure colour");
        // Lower bounds and no reading in words (rules 47 and 50).
        let mut partly = app("Mail", 2, 0.0, gb, 0.0);
        partly.memory = partial(gb);
        partly.cpu = partial(7.0);
        assert_eq!(sentence_text(&doing_sentence(Lang::En, Some(&partly), Some(Bottleneck::Memory), Read::AllApps, false)), "Mail is holding at least 1.0 GB of memory across 2 processes.");
        assert_eq!(sentence_text(&doing_sentence(Lang::En, Some(&partly), Some(Bottleneck::Cpu), Read::AllApps, false)), "Mail is using at least 7% of the processor across 2 processes.");
        partly.memory = Total::of(None);
        partly.io_bps = Total::of(None);
        assert_eq!(sentence_text(&doing_sentence(Lang::En, Some(&partly), None, Read::AllApps, false)), "Mail is the busiest app, using at least 7% of the processor and \u{2014} of memory.");
        assert_eq!(sentence_text(&doing_sentence(Lang::En, Some(&partly), Some(Bottleneck::Disk), Read::AllApps, false)), "Mail is reading and writing \u{2014} across 2 processes.");
        // A group of 0 (cannot be built from rows) says nothing about processes; 2 is plural.
        assert_eq!(sentence_text(&doing_sentence(Lang::En, Some(&app("Mail", 0, 1.0, 1.0, 1.0)), Some(Bottleneck::Cpu), Read::AllApps, false)), "Mail is using 1% of the processor.");
        assert_eq!(sentence_text(&doing_sentence(Lang::En, Some(&app("Mail", 2, 1.0, 1.0, 1.0)), Some(Bottleneck::Cpu), Read::AllApps, false)), "Mail is using 1% of the processor across 2 processes.");
        // No app behind it: a sentence about the resource under pressure, for what was read
        // (#317); the processor's for CPU pressure and for none.
        let none_lead = |b: Option<Bottleneck>, read: Read, first: bool| sentence_text(&doing_sentence(Lang::En, None, b, read, first));
        for first in [true, false] {
            for b in [None, Some(Bottleneck::Cpu)] {
                assert_eq!(none_lead(b, Read::AllApps, first), "No app is using noticeable processor time right now.");
                assert_eq!(none_lead(b, Read::SomeApps, first), "No app TMOP can read is using noticeable processor time right now.");
            }
            assert_eq!(none_lead(Some(Bottleneck::Memory), Read::AllApps, first), "No app is holding a noticeable amount of memory right now.");
            assert_eq!(none_lead(Some(Bottleneck::Memory), Read::SomeApps, first), "No app TMOP can read is holding a noticeable amount of memory right now.");
            assert_eq!(none_lead(Some(Bottleneck::Disk), Read::AllApps, first), "No app is reading or writing a noticeable amount right now.");
            assert_eq!(none_lead(Some(Bottleneck::Disk), Read::SomeApps, first), "No app TMOP can read is reading or writing a noticeable amount right now.");
        }
        // No app read: "yet" only on the first sample, when readings are still to come.
        for b in [None, Some(Bottleneck::Cpu)] {
            assert_eq!(none_lead(b, Read::NoApp, true), "No app has a processor reading yet.");
            assert_eq!(none_lead(b, Read::NoApp, false), "No app's processor use could be read.");
        }
        assert_eq!(none_lead(Some(Bottleneck::Memory), Read::NoApp, true), "No app has a memory reading yet.");
        assert_eq!(none_lead(Some(Bottleneck::Memory), Read::NoApp, false), "No app's memory could be read.");
        assert_eq!(none_lead(Some(Bottleneck::Disk), Read::NoApp, true), "No app has a disk reading yet.");
        assert_eq!(none_lead(Some(Bottleneck::Disk), Read::NoApp, false), "No app's disk use could be read.");
        assert_eq!(doing_sentence(Lang::En, None, Some(Bottleneck::Disk), Read::NoApp, true), [("No app has a disk reading yet.".to_string(), Light)], "one light part");
        // With an app behind it, what else was read and the first sample change nothing.
        for b in [None, Some(Bottleneck::Cpu), Some(Bottleneck::Memory), Some(Bottleneck::Disk)] {
            for read in [Read::NoApp, Read::SomeApps] {
                for first in [true, false] {
                    assert_eq!(doing_sentence(Lang::En, Some(&many), b, read, first), doing_sentence(Lang::En, Some(&many), b, Read::AllApps, false), "{b:?}");
                }
            }
        }
        // Very large figures stay text.
        let huge = app("Mail", 1, 1e9, 1e30, 1e30);
        assert_eq!(sentence_text(&doing_sentence(Lang::En, Some(&huge), Some(Bottleneck::Cpu), Read::AllApps, false)), "Mail is using 1000000000% of the processor.");
        assert!(sentence_text(&doing_sentence(Lang::En, Some(&huge), Some(Bottleneck::Memory), Read::AllApps, false)).ends_with(" TB of memory."));
    }

    /// The card as `doing_card` puts it together from the apps and the bottleneck
    /// ([`doing_says`]), after the first sample: the sentence and the buttons' labels (under
    /// Critical pressure, or Good with no bottleneck).
    fn card(groups: &[AppGroup], b: Option<Bottleneck>) -> (String, Vec<String>) {
        card_at(groups, b, false)
    }

    /// [`card`], on the first sample (sample number 1) or later (5).
    fn card_at(groups: &[AppGroup], b: Option<Bottleneck>, first: bool) -> (String, Vec<String>) {
        card_seq(groups, b, if first { 1 } else { 5 })
    }

    /// [`card`] for the sample numbered `seq`.
    fn card_seq(groups: &[AppGroup], b: Option<Bottleneck>, seq: u64) -> (String, Vec<String>) {
        let (lead, says) = doing_says(Lang::En, groups, b, seq);
        let level = if b.is_some() { Level::Critical } else { Level::Good };
        (sentence_text(&says), doing_buttons(Lang::En, lead, level).into_iter().map(|x| x.0).collect())
    }

    /// How many apps have a reading of the sentence's figure (#317, rules 46 and 47): memory,
    /// disk, else the CPU, each on its own; all only when every app has a full reading.
    #[test]
    fn the_doing_card_knows_what_was_read() {
        let none = Total::of(None);
        let all = [None, Some(Bottleneck::Cpu), Some(Bottleneck::Memory), Some(Bottleneck::Disk)];
        let mut g = app("Mail", 1, 1.0, 1.0, 1.0);
        for b in all {
            assert_eq!(doing_read(&[], b), Read::NoApp, "no list yet: nothing read ({b:?})");
            assert_eq!(doing_read(std::slice::from_ref(&g), b), Read::AllApps, "{b:?}");
        }
        g.io_bps = none;
        assert_eq!(doing_read(std::slice::from_ref(&g), Some(Bottleneck::Disk)), Read::NoApp, "the first sample: no disk rates");
        assert_eq!(doing_read(std::slice::from_ref(&g), Some(Bottleneck::Memory)), Read::AllApps);
        g.memory = none;
        assert_eq!(doing_read(std::slice::from_ref(&g), Some(Bottleneck::Memory)), Read::NoApp);
        assert_eq!(doing_read(std::slice::from_ref(&g), Some(Bottleneck::Cpu)), Read::AllApps);
        assert_eq!(doing_read(std::slice::from_ref(&g), None), Read::AllApps);
        g.cpu = none;
        assert_eq!(doing_read(std::slice::from_ref(&g), Some(Bottleneck::Cpu)), Read::NoApp);
        assert_eq!(doing_read(std::slice::from_ref(&g), None), Read::NoApp);
        // Some read: an app without a reading beside one with a reading, or a lower bound.
        let read = app("Editor", 1, 0.0, 0.0, 0.0);
        for b in all {
            assert_eq!(doing_read(&[read.clone(), g.clone()], b), Read::SomeApps, "{b:?}: another app not read");
            assert_eq!(doing_read(&[g.clone(), read.clone()], b), Read::SomeApps, "{b:?}: in either order");
        }
        let mut bound = read.clone();
        bound.cpu = partial(0.0);
        bound.memory = partial(0.0);
        bound.io_bps = partial(0.0);
        for b in all {
            assert_eq!(doing_read(std::slice::from_ref(&bound), b), Read::SomeApps, "{b:?}: a lower bound is no full reading");
            assert_eq!(doing_read(&[read.clone(), read.clone()], b), Read::AllApps, "{b:?}");
        }
    }

    /// Without an app behind the pressure the card speaks of that resource and offers only the
    /// quiet button (#317): on the first sample (no app read yet, rule 46), with no app listed,
    /// with no app read later, and with some apps not read, for every bottleneck.
    #[test]
    fn the_doing_card_without_an_app() {
        let none = Total::of(None);
        // The first sample: memory read, no rates yet (CPU share and disk rate).
        let mut first = app("Graphics Studio", 2, 0.0, 1.0e9, 0.0);
        first.cpu = none;
        first.io_bps = none;
        let first = [first];
        let quiet = |b: Option<Bottleneck>| vec![if b.is_some() { "This is expected" } else { "Hide" }.to_string()];
        let b = Some(Bottleneck::Disk);
        assert_eq!(card_at(&first, b, true), ("No app has a disk reading yet.".to_string(), quiet(b)));
        let b = Some(Bottleneck::Cpu);
        assert_eq!(card_at(&first, b, true), ("No app has a processor reading yet.".to_string(), quiet(b)));
        assert_eq!(card_at(&first, None, true), ("No app has a processor reading yet.".to_string(), quiet(None)));
        let b = Some(Bottleneck::Memory);
        assert_eq!(card_at(&first, b, true).0, "Graphics Studio is holding 953.7 MB of memory across 2 processes.", "memory is read on the first sample");
        // No app listed yet, or none whose memory could be read: "yet" on the first sample only.
        let mut unread = first.clone();
        unread[0].memory = none;
        for groups in [&[][..], &unread[..]] {
            assert_eq!(card_at(groups, b, true), ("No app has a memory reading yet.".to_string(), quiet(b)));
            assert_eq!(card_at(groups, Some(Bottleneck::Disk), true).0, "No app has a disk reading yet.");
            assert_eq!(card_at(groups, Some(Bottleneck::Cpu), true).0, "No app has a processor reading yet.");
            assert_eq!(card(groups, b), ("No app's memory could be read.".to_string(), quiet(b)));
            assert_eq!(card(groups, Some(Bottleneck::Disk)).0, "No app's disk use could be read.");
            assert_eq!(card(groups, Some(Bottleneck::Cpu)).0, "No app's processor use could be read.");
            assert_eq!(card(groups, None).0, "No app's processor use could be read.");
            // The first sample is number 1, or 0 before any (as the verdict takes it); 2 is not.
            assert_eq!(card_seq(groups, b, 0).0, "No app has a memory reading yet.");
            assert_eq!(card_seq(groups, b, 1).0, "No app has a memory reading yet.");
            assert_eq!(card_seq(groups, b, 2).0, "No app's memory could be read.");
        }
        // Linux or macOS without root: the own app read and idle, another user's not read.
        let own = app("Own App", 1, 0.0, 0.0, 0.0);
        let mut other = app("Other User's App", 1, 0.0, 0.0, 0.0);
        (other.cpu, other.memory, other.io_bps) = (none, none, none);
        let groups = [own.clone(), other];
        assert_eq!(card(&groups, Some(Bottleneck::Disk)), ("No app TMOP can read is reading or writing a noticeable amount right now.".to_string(), quiet(Some(Bottleneck::Disk))));
        assert_eq!(card(&groups, Some(Bottleneck::Memory)).0, "No app TMOP can read is holding a noticeable amount of memory right now.");
        assert_eq!(card(&groups, Some(Bottleneck::Cpu)).0, "No app TMOP can read is using noticeable processor time right now.");
        assert_eq!(card(&groups, None), ("No app TMOP can read is using noticeable processor time right now.".to_string(), quiet(None)), "calm: never an overstatement either");
        // Everything read and idle: the plain sentences.
        let groups = [own.clone(), own];
        assert_eq!(card(&groups, Some(Bottleneck::Disk)).0, "No app is reading or writing a noticeable amount right now.");
        assert_eq!(card(&groups, Some(Bottleneck::Memory)).0, "No app is holding a noticeable amount of memory right now.");
        assert_eq!(card(&groups, None).0, "No app is using noticeable processor time right now.");
    }

    /// The colour of the sentence's figure follows the level of the bottleneck, the resource the
    /// sentence is about (#301, #317): danger for Critical, warning for Elevated, quiet otherwise.
    #[test]
    fn the_doing_figure_colour() {
        use Level::{Critical, Elevated, Good};
        let (cpu, memory, disk) = (Some(Bottleneck::Cpu), Some(Bottleneck::Memory), Some(Bottleneck::Disk));
        assert_eq!(doing_hot(memory, &[Good, Critical, Good, Good]), Tone::Danger);
        assert_eq!(doing_hot(memory, &[Critical, Critical, Critical, Critical]), Tone::Danger);
        assert_eq!(doing_hot(memory, &[Good, Elevated, Good, Good]), Tone::Warn);
        assert_eq!(doing_hot(disk, &[Good, Elevated, Critical, Critical]), Tone::Danger, "the disk is the Critical bottleneck: its figure is red, whatever the memory");
        assert_eq!(doing_hot(cpu, &[Critical, Good, Good, Good]), Tone::Danger, "the CPU is the Critical bottleneck");
        assert_eq!(doing_hot(cpu, &[Elevated, Critical, Good, Good]), Tone::Warn, "a Critical memory does not colour an Elevated CPU's figure");
        assert_eq!(doing_hot(disk, &[Good, Critical, Elevated, Good]), Tone::Warn);
        assert_eq!(doing_hot(cpu, &[Good, Good, Good, Critical]), Tone::Faint, "the GPU is never the sentence's resource");
        assert_eq!(doing_hot(None, &[Good; 4]), Tone::Faint);
        assert_eq!(doing_hot(None, &[Critical; 4]), Tone::Faint, "no bottleneck: no coloured figure");
        // Every bottleneck and every combination of levels: only the bottleneck's own level counts.
        let all = [Good, Elevated, Critical];
        for b in [None, cpu, memory, disk] {
            for l in 0..81 {
                let levels = [all[l % 3], all[l / 3 % 3], all[l / 9 % 3], all[l / 27 % 3]];
                let own = match b {
                    Some(Bottleneck::Cpu) => levels[0],
                    Some(Bottleneck::Memory) => levels[1],
                    Some(Bottleneck::Disk) => levels[2],
                    None => Good,
                };
                let want = match own {
                    Good => Tone::Faint,
                    Elevated => Tone::Warn,
                    Critical => Tone::Danger,
                };
                assert_eq!(doing_hot(b, &levels), want, "{b:?} {levels:?}");
            }
        }
    }

    /// The tone of the figure is drawn in its colour (#320 review): red for danger, amber for
    /// warning, the plain text colour when quiet; never one for another.
    #[test]
    fn the_doing_figure_colour_is_drawn() {
        let c = |v: u8| Color32::from_rgb(v, v, v);
        let st = Status { ok: c(1), warn: c(2), danger: c(3), danger_text: c(4), info: c(5), yellow: c(6) };
        let text = c(7);
        assert_eq!(hot_color(Tone::Danger, &st, text), st.danger_text, "danger: the red text colour");
        assert_eq!(hot_color(Tone::Warn, &st, text), st.warn, "warning: amber");
        assert_eq!(hot_color(Tone::Faint, &st, text), text, "quiet: plain text");
        // On the real palettes the three stay apart.
        let pal = theme::DARK;
        let st = theme::status(&pal);
        let drawn = [Tone::Danger, Tone::Warn, Tone::Faint].map(|t| hot_color(t, &st, pal.text));
        assert!(drawn[0] != drawn[1] && drawn[1] != drawn[2] && drawn[0] != drawn[2], "{drawn:?}");
    }

    /// The figure's colour and the verdict cannot disagree (#317): over readings on both sides of
    /// every threshold, with CPU and disk pressure short and long, the figure has the colour of the
    /// verdict's level, the bottleneck chosen as the verdict chooses it (memory wins a tie, then
    /// the CPU).
    #[test]
    fn the_doing_figure_has_the_verdicts_colour() {
        let short = health::Lasting::default();
        let long = health::Lasting { cpu: health::CRITICAL_AFTER, disk: health::CRITICAL_AFTER, ..short };
        let mut seen = std::collections::HashSet::new();
        for cpu in [None, Some(10.0), Some(80.0), Some(95.0)] {
            for memory in [None, Some(30.0), Some(75.0), Some(90.0)] {
                for disk in [None, Some(2.0), Some(60.0), Some(90.0)] {
                    for lasting in [short, long] {
                        let mut s = crate::metrics::Snapshot { seq: 5, ..Default::default() };
                        s.cpu.total_pct = cpu;
                        s.memory.used_pct = memory;
                        s.disk.active_pct = disk;
                        s.gpu.utilization_pct = Some(99.0);
                        let h = health::health_with(&s, None, lasting);
                        let want = match h.level {
                            Level::Critical => Tone::Danger,
                            Level::Elevated => Tone::Warn,
                            Level::Good => Tone::Faint,
                        };
                        assert_eq!(doing_hot(h.bottleneck, &resource_levels(&s, &lasting)), want, "{cpu:?} {memory:?} {disk:?} {lasting:?}");
                        seen.insert(format!("{:?} {want:?}", h.bottleneck));
                    }
                }
            }
        }
        assert_eq!(seen.len(), 7, "every bottleneck at both levels, and none: {seen:?}");
    }

    /// Rule 311: full size beside the texts, small above the figure, and never on the label.
    #[test]
    fn a_card_keeps_its_drawing_beside_a_wide_figure() {
        let card = Rect::from_min_size(pos2(100.0, 50.0), vec2(230.0, RESOURCE_CARD_H));
        let size = |label: f32, figure: f32| card_drawing(card, 100.0 + label, 100.0 + figure).map(|r| r.width());
        assert_eq!(size(120.0, 140.0), Some(48.0));
        assert_eq!(size(120.0, 220.0), Some(24.0), "a wide figure");
        assert_eq!(size(170.0, 140.0), Some(24.0), "a long label");
        assert_eq!(size(190.0, 140.0), None);
    }

    /// Rule 311: no network rate, and no share of up to two digits, changes the drawing, whatever
    /// the width of the card; and the small one ends above the figure.
    #[test]
    fn a_card_drawing_does_not_follow_the_figure() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let p = ui.painter();
            let rates = [0.0, 1.0, 999.0, 1023.0, 1024.0, 45465.6].into_iter().chain((0..=40).map(|i| 1024.0 * (1000.0 + i as f64 * 0.6)));
            let rates = rates.map(|r| (Device::Network, split_unit(&format_rate(r))));
            let shares = (0..100).map(|v| (Device::Cpu, (v.to_string(), "%".to_string())));
            for (device, (figure, unit)) in rates.chain(shares) {
                let wide = widgets::text_width(p, &figure, theme::light(30.0)) + 3.0 + widgets::text_width(p, &unit, theme::ui(16.0));
                let room = figure_room(p, device);
                assert!(wide <= room, "{figure} {unit} is {wide} wide, the room {room}");
            }
            let figure = p.layout_no_wrap("4".into(), theme::light(30.0), Color32::WHITE);
            let small = card_drawing(Rect::from_min_size(Pos2::ZERO, vec2(200.0, RESOURCE_CARD_H)), 90.0, 300.0).unwrap();
            assert!(small.bottom() <= 34.0 + figure.mesh_bounds.top(), "{small:?} {:?}", figure.mesh_bounds);
        })
        .drop_without_applying_deltas();
    }

    /// Rule 228: a label of a card is set closer before anything of it is cut, and never leaves its room.
    #[test]
    fn a_long_label_stays_in_its_room() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts(&ctx, None);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let (p, text) = (ui.painter(), "ARBEITSSPEICHER");
            let full = widgets::tracked_width(p, text, theme::ui(11.0), LABEL_TRACKING);
            let plain = widgets::text_width(p, text, theme::ui(11.0));
            assert!(plain + 10.0 < full, "{plain} {full}");
            for width in [full + 20.0, (full + plain) / 2.0, plain + 1.0, plain / 2.0] {
                let drawn = label_fit(p, Pos2::ZERO, text, Color32::WHITE, width).width();
                assert!(drawn <= width + 1.0, "{drawn} in {width}");
                assert!(width < plain || drawn >= plain - 2.0, "not cut: {drawn} in {width}");
            }
        })
        .drop_without_applying_deltas();
    }

    /// Rule 223: in German the figure is not where it is in English, and it still carries the colour; the lower bound, the
    /// buttons and the tiles are German too.
    #[test]
    fn the_doing_card_in_german() {
        use Ink::{Bold, Hot, Light};
        let gb = (1u64 << 30) as f64;
        let many = app("Studio", 3, 42.6, 2.5 * gb, 512.0);
        let says = doing_sentence(Lang::De, Some(&many), Some(Bottleneck::Memory), Read::AllApps, false);
        assert_eq!(sentence_text(&says), "Studio belegt mit 3 Prozessen 2.5 GB Arbeitsspeicher.");
        assert_eq!(says.iter().map(|p| p.1).collect::<Vec<_>>(), [Bold, Light, Light, Light, Hot, Light]);
        assert_eq!(says[4].0, "2.5 GB");
        let mut one = app("Mail", 1, 0.0, gb, 0.0);
        one.cpu = partial(7.0);
        assert_eq!(sentence_text(&doing_sentence(Lang::De, Some(&one), Some(Bottleneck::Cpu), Read::AllApps, false)), "Mail nutzt mindestens 7% des Prozessors.");
        let labels: Vec<String> = doing_buttons(Lang::De, Some(&one), Level::Critical).into_iter().map(|b| b.0).collect();
        assert_eq!(labels, ["Prozesse von Mail anzeigen", "Mail beenden\u{2026}", "Das ist normal"]);
        assert_eq!(tile_status(Lang::De, Level::Good, true, "\u{2014}", "", Duration::ZERO).0, "Im Ruhezustand");
        assert_eq!(tile_status(Lang::De, Level::Good, false, "\u{2014}", "", Duration::ZERO).0, "Kein Messwert");
        assert_eq!(event_line(Lang::De, &EventKind::Exited, "chrome.exe (1234)").1, "chrome.exe beendet");
        let paused = EventKind::Note(crate::pro::recorder::Note::Paused);
        assert!(event_line(Lang::De, &paused, "").1.starts_with("TMOP war ausgeblendet"));
    }

    /// The line under the sentence (#301): the disk under memory pressure, the verdict's note
    /// when nothing is under pressure (rule 41), nothing otherwise.
    #[test]
    fn the_doing_second_line() {
        use crate::metrics::reading::Reading;
        let mut s = crate::metrics::Snapshot { seq: 5, ..Default::default() };
        s.cpu.total_pct = Some(10.0);
        s.memory.used_pct = Some(30.0);
        s.disk.active_pct = Some(2.0);
        let share = Reading::measured(Some(84.6));
        let disk_high = format!("Disk activity is also high (85%); with memory this full, {} may be {}.", crate::platform::os_subject(), crate::platform::paging_word());
        assert_eq!(doing_second(Lang::En, Some(Bottleneck::Memory), Level::Elevated, share, &s), Some(disk_high.clone()));
        assert_eq!(doing_second(Lang::En, Some(Bottleneck::Memory), Level::Critical, share, &s), Some(disk_high));
        assert_eq!(doing_second(Lang::En, Some(Bottleneck::Memory), Level::Good, share, &s), None, "a quiet disk is not mentioned");
        assert_eq!(doing_second(Lang::En, Some(Bottleneck::Memory), Level::Elevated, Reading::measured(None), &s).as_deref(), Some(format!("Disk activity is also high (\u{2014}); with memory this full, {} may be {}.", crate::platform::os_subject(), crate::platform::paging_word()).as_str()), "the eased share without a reading is a dash");
        for disk in [Level::Good, Level::Elevated, Level::Critical] {
            assert_eq!(doing_second(Lang::En, Some(Bottleneck::Cpu), disk, share, &s), None);
            assert_eq!(doing_second(Lang::En, Some(Bottleneck::Disk), disk, share, &s), None);
            assert_eq!(doing_second(Lang::En, None, disk, share, &s).as_deref(), Some("No resource is under pressure."));
        }
        s.disk.active_pct = None;
        assert_eq!(doing_second(Lang::En, None, Level::Good, share, &s).as_deref(), Some("The disk has no reading."), "the note speaks of the readings it has");
        s.seq = 1;
        s.cpu.total_pct = None;
        assert_eq!(doing_second(Lang::En, None, Level::Good, share, &s).as_deref(), Some("The CPU and the disk are measured from the next sample on."));
    }

    /// The page's own buttons read in every theme, at rest, under the pointer and pressed: the label like any text, the lit part and
    /// the chevron like any symbol. The quiet ones never take the fill of the one to press under pressure.
    #[test]
    fn page_buttons_read_in_every_theme() {
        for (name, pal) in crate::palette::built_in().into_iter().map(|p| (p.name, p.palette)) {
            for strength in 0..3 {
                for primary in [false, true] {
                    let c = page_button_colors(&pal, primary, strength);
                    let (text, lit) = (theme::contrast(c.text, c.fill), theme::contrast(c.lit, c.fill));
                    assert_eq!(c.fill.a(), 255, "{name}: the card shows through");
                    assert!(text >= 4.5, "{name}, primary {primary}, {strength}: label {text:.2}");
                    assert!(lit >= 3.0, "{name}, primary {primary}, {strength}: chevron {lit:.2}");
                }
                assert_ne!(page_button_colors(&pal, false, strength).fill, page_button_colors(&pal, true, strength).fill, "{name}");
            }
        }
    }

    /// The buttons of "What is my PC doing?" (#301): See and, unless all is good, End for the
    /// app behind it; the quiet button always, last.
    #[test]
    fn the_doing_buttons() {
        let g = app("Graphics Studio", 3, 50.0, 1.0, 1.0);
        let labels = |b: &[(String, bool, Go)]| b.iter().map(|(l, ghost, _)| (l.clone(), *ghost)).collect::<Vec<_>>();
        let critical = doing_buttons(Lang::En, Some(&g), Level::Critical);
        assert_eq!(labels(&critical), [("See Graphics Studio's processes".to_string(), false), ("End Graphics Studio\u{2026}".to_string(), false), ("This is expected".to_string(), true)]);
        assert_eq!(critical.iter().map(|b| &b.2).collect::<Vec<_>>(), [&Go::See("graphics studio".into()), &Go::End(7), &Go::Dismiss], "See filters by the key, End takes the root row");
        assert_eq!(labels(&doing_buttons(Lang::En, Some(&g), Level::Elevated)).len(), 3);
        let good = doing_buttons(Lang::En, Some(&g), Level::Good);
        assert_eq!(labels(&good), [("See Graphics Studio's processes".to_string(), false), ("Hide".to_string(), true)], "nothing to end when all is good");
        assert_eq!(good[1].2, Go::ToggleExplain);
        assert_eq!(doing_buttons(Lang::En, None, Level::Critical), [("This is expected".to_string(), true, Go::Dismiss)], "no app: only the quiet button");
        assert_eq!(doing_buttons(Lang::En, None, Level::Good), [("Hide".to_string(), true, Go::ToggleExplain)]);
        // A long name is cut to 26 characters, the ellipsis included.
        let long = app("Ozymandias Render Farm Client Helper", 1, 1.0, 1.0, 1.0);
        let b = doing_buttons(Lang::En, Some(&long), Level::Critical);
        assert_eq!(b[0].0, "See Ozymandias Render Farm Cl\u{2026}'s processes");
        assert_eq!(b[1].0, "End Ozymandias Render Farm Cl\u{2026}\u{2026}");
        let exact = app(&"x".repeat(26), 1, 1.0, 1.0, 1.0);
        assert_eq!(doing_buttons(Lang::En, Some(&exact), Level::Good)[0].0, format!("See {}'s processes", "x".repeat(26)), "26 characters are not cut");
    }

    /// The CPU bar of a Top consumers row (#301): the app's share of the whole CPU's, full when
    /// the app's sum is above the whole, against at least 0.1 %, empty for no reading, and no bar
    /// without a reading of the whole CPU.
    #[test]
    fn top_consumer_cpu_bars() {
        assert_eq!(consumer_bar(bytes(25.0), Some(50.0)), Some(0.5));
        assert_eq!(consumer_bar(bytes(50.0), Some(50.0)), Some(1.0));
        assert_eq!(consumer_bar(bytes(60.0), Some(50.0)), Some(1.0), "a sum above the whole is a full bar, not more");
        assert_eq!(consumer_bar(bytes(0.0), Some(50.0)), Some(0.0));
        assert_eq!(consumer_bar(bytes(0.05), Some(0.0)), Some(0.5), "an idle sample: against 0.1 %, so a trace is no full bar");
        assert_eq!(consumer_bar(bytes(0.05), Some(0.08)), Some(0.5), "the floor also above a whole of 0");
        assert_eq!(consumer_bar(bytes(0.2), Some(0.0)), Some(1.0), "above the floor: against itself");
        assert_eq!(consumer_bar(bytes(0.0), Some(0.0)), Some(0.0));
        assert_eq!(consumer_bar(Total::of(None), Some(50.0)), Some(0.0), "no reading: an empty bar (rule 33)");
        assert_eq!(consumer_bar(Total::of(Some(f64::NAN)), Some(50.0)), Some(0.0), "NaN is no reading");
        assert_eq!(consumer_bar(partial(10.0), Some(40.0)), Some(0.25), "a lower bound by its known part");
        assert_eq!(consumer_bar(bytes(-5.0), Some(50.0)), Some(0.0), "never below empty");
        assert_eq!(consumer_bar(bytes(1e30), Some(100.0)), Some(1.0), "very large");
        for cpu in [bytes(25.0), Total::of(None), bytes(0.0)] {
            assert_eq!(consumer_bar(cpu, None), None, "the first sample: no whole, no bars (#243)");
        }
    }

    /// What Top consumers says without an app: the processes are being read before the first
    /// sample (rule 51), "No processes" after it.
    #[test]
    fn top_consumers_empty_text() {
        assert_eq!(consumers_empty(Lang::En, 0), "Reading the processes\u{2026}");
        assert_eq!(consumers_empty(Lang::En, 1), "No processes");
        assert_eq!(consumers_empty(Lang::En, u64::MAX), "No processes");
    }

    /// The status line under a tile says the level, then the time or the free memory.
    #[test]
    fn tile_status_lines() {
        let none = crate::metrics::reading::NONE_TEXT;
        let t = |level, asleep, value, free, secs| tile_status(Lang::En, level, asleep, value, free, Duration::from_secs(secs));
        assert_eq!(t(Level::Good, false, "12", "", 0), ("Normal".to_string(), Tone::Faint, false));
        assert_eq!(t(Level::Good, false, none, "", 0), ("No reading".to_string(), Tone::Faint, false));
        assert_eq!(t(Level::Good, true, none, "", 0), ("Asleep".to_string(), Tone::Faint, false));
        assert_eq!(t(Level::Elevated, false, "85", "", 59), ("Elevated \u{b7} 59 s".to_string(), Tone::Warn, false));
        assert_eq!(t(Level::Elevated, true, "85", "2.0 GB free", 60), ("Elevated \u{b7} 1 min".to_string(), Tone::Warn, false), "asleep and free memory only change other levels");
        assert_eq!(t(Level::Critical, false, "97", "", 0), ("Critical \u{b7} 0 s".to_string(), Tone::Danger, true));
        assert_eq!(t(Level::Critical, false, "97", "", 3 * 3600 + 59), ("Critical \u{b7} 180 min".to_string(), Tone::Danger, true));
        assert_eq!(t(Level::Critical, false, "93", "1.1 GB free", 120), ("Critical \u{b7} 1.1 GB free".to_string(), Tone::Danger, true));
    }

    /// Everything a click could change, to compare as a whole.
    #[derive(Clone, Debug, PartialEq)]
    struct State {
        page: Page,
        device: Device,
        gpu: Option<String>,
        disk: Option<String>,
        core_view: super::super::performance::CoreView,
        thermal_peak: Option<(f32, String)>,
        tables: String,
        selected: Option<(u32, i64)>,
        sort: (Column, bool),
        filter: String,
        jump: Option<(u32, i64)>,
        explain: bool,
        dismissed_until: Option<Instant>,
    }

    /// Something in every field, none of it what a click would set.
    fn busy(now: Instant) -> State {
        State {
            page: Page::Summary,
            device: Device::Network,
            gpu: Some("old-gpu".into()),
            disk: Some("old-disk".into()),
            core_view: super::super::performance::CoreView::Graphs,
            thermal_peak: Some((71.0, "12:34".into())),
            tables: tables(&perf_with_table()),
            selected: Some((900, 77)),
            sort: (Column::Name, false),
            filter: "old search".into(),
            jump: Some((901, 78)),
            explain: true,
            dismissed_until: Some(now + Duration::from_secs(5)),
        }
    }

    /// Nothing selected, searched for or dismissed.
    fn untouched() -> State {
        State {
            page: Page::Summary,
            device: Device::Cpu,
            gpu: None,
            disk: None,
            core_view: Default::default(),
            thermal_peak: None,
            tables: tables(&PerfState::default()),
            selected: None,
            sort: (Column::Cpu, true),
            filter: String::new(),
            jump: None,
            explain: false,
            dismissed_until: None,
        }
    }

    fn tables(p: &PerfState) -> String {
        format!("{:?} {:?}", p.gpu_overview_table, p.gpu_table)
    }

    /// A Performance state with the GPU process table sorted.
    fn perf_with_table() -> PerfState {
        let mut perf = PerfState::default();
        perf.gpu_table = Some(super::super::table::TableState::sorted_by(2, false));
        perf
    }

    fn clicked<'a>(go: Go, before: &State, rows: &'a [ProcessRow], now: Instant) -> (State, Option<Then<'a>>) {
        let mut a = before.clone();
        let mut perf = if a.tables == tables(&PerfState::default()) { PerfState::default() } else { perf_with_table() };
        (perf.core_view, perf.gpu_selected, perf.disk_selected) = (a.core_view, a.gpu.clone(), a.disk.clone());
        perf.thermal_peak = a.thermal_peak.clone();
        let mut summary = SummaryState { explain: a.explain, dismissed_until: a.dismissed_until, ..Default::default() };
        let state = Clicked { page: &mut a.page, device: &mut a.device, perf: &mut perf, selected: &mut a.selected, sort: &mut a.sort, filter: &mut a.filter, jump: &mut a.jump, summary: &mut summary };
        let then = click(go, state, rows, now);
        a.core_view = perf.core_view;
        a.gpu = perf.gpu_selected.clone();
        a.disk = perf.disk_selected.clone();
        a.thermal_peak = perf.thermal_peak.clone();
        a.tables = tables(&perf);
        a.explain = summary.explain;
        a.dismissed_until = summary.dismissed_until;
        (a, then)
    }

    /// The click changes the state to `expect(before)` and nothing else, and asks nothing more
    /// of the app, from a busy state and from an untouched one.
    #[track_caller]
    fn changes(go: impl Fn() -> Go, expect: impl Fn(State) -> State) {
        let now = Instant::now();
        for before in [busy(now), untouched()] {
            assert_eq!(clicked(go(), &before, &[], now), (expect(before.clone()), None), "from {before:?}");
        }
    }

    /// A card, tile or link that opens a device or a page (#301).
    #[test]
    fn a_click_that_opens_a_device_or_page() {
        for d in Device::ALL {
            changes(|| Go::Device(d), |s| State { page: Page::Performance, device: d, ..s });
        }
        changes(|| Go::Processes, |s| State { page: Page::Processes, ..s });
        changes(|| Go::Findings, |s| State { page: Page::Findings, ..s });
    }

    /// A card of one GPU or disk selects it, also one that is gone by now (#301).
    #[test]
    fn a_click_on_one_gpu_or_disk() {
        changes(|| Go::Gpu("gone".into()), |s| State { page: Page::Performance, device: Device::Gpu, gpu: Some("gone".into()), ..s });
        changes(|| Go::Disk("gone".into()), |s| State { page: Page::Performance, device: Device::Disk, disk: Some("gone".into()), ..s });
    }

    /// The clicks that open Processes with a selection, a sort order or a search (#301). A selection
    /// empties the old search, which could hide the selected row (#368); a sort keeps it.
    #[test]
    fn a_click_that_opens_processes() {
        // No row list is needed: an exited process, and one without a start time, are selected too.
        changes(|| Go::Select(42, 1234), |s| State { page: Page::Processes, selected: Some((42, 1234)), filter: String::new(), jump: Some((42, 1234)), ..s });
        changes(|| Go::Select(4, 0), |s| State { page: Page::Processes, selected: Some((4, 0)), filter: String::new(), jump: Some((4, 0)), ..s });
        for col in [Column::Cpu, Column::Memory, Column::Disk, Column::Gpu] {
            changes(|| Go::Sort(col), |s| State { page: Page::Processes, sort: (col, true), ..s });
        }
        changes(|| Go::See("chrome.exe".into()), |s| State { page: Page::Processes, filter: "chrome.exe".into(), ..s });
        changes(|| Go::See(String::new()), |s| State { page: Page::Processes, filter: String::new(), ..s });
    }

    /// "What is my PC doing?", "Hide" and "This is expected" (#301).
    #[test]
    fn a_click_on_the_explanation() {
        changes(|| Go::ToggleExplain, |s| State { explain: !s.explain, ..s });
        let now = Instant::now();
        // Also a second time: the thirty minutes start over.
        for before in [busy(now), untouched()] {
            let expect = State { explain: false, dismissed_until: Some(now + Duration::from_secs(30 * 60)), ..before.clone() };
            assert_eq!(clicked(Go::Dismiss, &before, &[], now), (expect, None));
        }
    }

    /// The entries of the two context menus and "End" change nothing here; the app does the rest.
    /// "End" takes its row, and does nothing without one (#301).
    #[test]
    fn a_click_the_app_finishes() {
        let now = Instant::now();
        let row = |pid: u32, create_time: i64| ProcessRow { pid, create_time, name: format!("p{pid}"), ..Default::default() };
        let rows = [row(10, 100), row(11, 0)];
        for before in [busy(now), untouched()] {
            let same = |go: Go, rows: &[ProcessRow], then: Option<Then<'_>>| assert_eq!(clicked(go, &before, rows, now), (before.clone(), then));
            for m in [GpuMenu::Separated(true), GpuMenu::Separated(false), GpuMenu::Activity(true), GpuMenu::Activity(false)] {
                same(Go::GpuMenu(m), &rows, Some(Then::GpuMenu(m)));
            }
            for on in [true, false] {
                same(Go::DisksSeparated(on), &rows, Some(Then::DisksSeparated(on)));
            }
            same(Go::End(0), &rows, Some(Then::Request(Action::EndTree, &rows[0])));
            same(Go::End(1), &rows, Some(Then::Request(Action::EndTree, &rows[1])));
            same(Go::End(2), &rows, None);
            same(Go::End(usize::MAX), &rows, None);
            same(Go::End(0), &[], None);
        }
    }
}
