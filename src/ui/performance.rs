//! Performance page: a card per device on the left; on the right the selected device's graph and
//! facts, the other resources as a strip and, for the CPU, the logical processors and the apps
//! using the most.

use super::disk_drives::{self, disk_menu, drive_name, drive_subtitle, drive_title};
use super::gpu_activity::{adapter_title, gpu_menu, GpuMenu};
use super::health::{app_groups, cpu_text, AppGroup};
use super::table::TableState;
use super::hardware::{self, Exploded};
use super::graph_map;
use super::kit;
use super::theme::{self, lighten, mix, with_alpha, Palette};
use super::widgets::{self, draw_graph, Button, ButtonSize, Graph, GraphLine, Icon};
use super::{App, Device, FrameData};
use crate::docker::model::{Container, EngineStatus};
use crate::i18n::Lang;
use super::age_words::AgeWords as _;
use crate::metrics::age::Age;
use crate::metrics::drive_temp::Level as DriveLevel;
use crate::metrics::reading::{ghz, pct0, Reading, NONE_TEXT};
use crate::metrics::{Clock, DiskDrive, History, SampleStamps, GpuAdapter, GpuRead, GpuTempKind, Series, Stamp};
use crate::process::{format_bytes, format_rate};
use crate::tr;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, Sense, Shape, Stroke};
use super::widgets::ScrollArea029 as _;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

mod view_switch;
mod hard_faults;
mod linked;
pub(super) mod words;

/// Top of the Thermals chart range in degrees C. A multiple of 4, so the quarter-step axis labels
/// are whole numbers (0, 30, 60, 90, 120), and above any plausible reading.
const THERMAL_MAX_C: f32 = 120.0;
const LIST_W: f32 = 236.0;
const GAP: f32 = 16.0;
const DEVICE_CARD_H: f32 = 76.0;
/// Height of the cards when the list is squeezed so every device stays in view; and the room the
/// "previews" line with the Refresh button below the cards takes.
const DEVICE_CARD_MIN_H: f32 = 50.0;
const DEVICE_FOOTER_H: f32 = 48.0;
/// Seconds the top-consumer sparklines cover.
const TOP_SPAN_SECS: f32 = 60.0;
/// Width kept free at the right of the CPU graph for the exploded CPU and its labels.
const FIGURE_W: f32 = 410.0;
/// Seconds the exploded device takes to open.
const FIGURE_OPEN_SECS: f64 = 0.7;
/// Narrowest tile of the strip of other devices in which a value ("13.7 / 31.1 GB", both network
/// rates) still fits beside its label; in narrower tiles it goes below it.
const STRIP_INLINE_MIN_W: f32 = 240.0;
/// The label [`STRIP_INLINE_MIN_W`] has room for, wider than every English one. A longer label needs a tile wider by as much.
const STRIP_LABEL_W: f32 = 80.0;
/// Narrowest tile of the stacked strip: the longest value ("down 9.6 up 1.7 KB/s") still fits.
const STRIP_STACKED_MIN_W: f32 = 140.0;

/// How the per-core block of the CPU page shows the logical processors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CoreView {
    /// One small graph per core.
    #[default]
    Graphs,
    /// A colour per core, darker for idle.
    Heatmap,
}

/// State of the Performance page.
#[derive(Default)]
pub struct PerfState {
    pub core_view: CoreView,
    /// CPU use over time of the app groups that were busy lately, keyed by image name.
    pub top_spark: HashMap<String, Series>,
    /// When the sparkline samples were taken (#208): one ring for all of them.
    top_times: SampleStamps,
    /// The GPU shown while they are separated; the first one when this one is gone.
    pub gpu_selected: Option<String>,
    /// The disk shown while they are separated; the first one when this one is gone.
    pub disk_selected: Option<String>,
    pub gpu_overview_table: TableState,
    pub gpu_table: Option<TableState>,
    /// The highest temperature seen since TMOP started (°C) and when (`HH:MM`, local time).
    pub thermal_peak: Option<(f32, String)>,
    /// The opening of the exploded device beside the graph.
    pub figure: FigureMotion,
}

/// Opens the exploded device each time the page comes to one: another device, another GPU or disk
/// on its own, or back from another page.
#[derive(Default)]
pub struct FigureMotion {
    /// Whether it moves at all: with high-frequency visuals, so not in low-power mode or under a
    /// software renderer. Without, the device is drawn open at once.
    pub on: bool,
    /// The device drawn last (with the id of a GPU or disk on its own), and in which frame.
    shown: Option<((Device, Option<String>), u64)>,
    /// When it came up (`FrameData::time`).
    since: f64,
}

impl FigureMotion {
    /// How far the figure of `key` is open (0..1) in frame number `frame` at `time`.
    fn step(&mut self, key: (Device, Option<String>), frame: u64, time: f64) -> f32 {
        let stays = self.shown.as_ref().is_some_and(|(k, f)| *k == key && frame.saturating_sub(*f) <= 1);
        if !stays {
            self.since = time;
        }
        self.shown = Some((key, frame));
        if !self.on {
            // Switched on later, it does not start to move for a device that is already there.
            self.since = f64::NEG_INFINITY;
            return 1.0;
        }
        ((time - self.since) / FIGURE_OPEN_SECS).clamp(0.0, 1.0) as f32
    }
}

impl PerfState {
    /// Records `now_c` (the hottest sensor of a sample) when it is a new peak.
    pub fn note_temperature(&mut self, now_c: Option<f32>) {
        let Some(t) = now_c.filter(|t| t.is_finite()) else { return };
        if self.thermal_peak.as_ref().is_none_or(|(peak, _)| t > *peak) {
            let (_, _, _, h, m, _) = crate::platform::local_time();
            self.thermal_peak = Some((t, format!("{h:02}:{m:02}")));
        }
    }
}

/// Docker series copied from the backend for the Performance page.
#[derive(Clone, Debug)]
pub struct DockerPerfCache {
    /// Backend `stats_seq` the copy was taken at.
    pub stats_seq: u64,
    pub totals_cpu: Series,
    /// Bytes.
    pub totals_mem: Series,
    /// When each totals sample was taken (#256).
    pub totals_times: VecDeque<Stamp>,
    /// CPU series of each container with a history, keyed by full id, and when each sample of it
    /// was taken.
    pub per_container: Vec<(String, Series, VecDeque<Stamp>)>,
}

impl Default for DockerPerfCache {
    fn default() -> Self {
        Self { stats_seq: 0, totals_cpu: Series::new(2), totals_mem: Series::new(2), totals_times: VecDeque::new(), per_container: Vec::new() }
    }
}

/// A container's CPU series and when each of its samples was taken.
type SeriesAt<'a> = (&'a Series, &'a VecDeque<Stamp>);

impl DockerPerfCache {
    /// Where the totals samples sit in time.
    fn totals_clock(&self) -> Option<Clock<'_>> {
        Clock::new(&self.totals_times, crate::docker::backend::STATS_STEP)
    }
}

/// What a top-consumer sparkline does with one sample of a group.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SparkStep {
    /// Add this value to the group's line; NaN is a gap.
    Push(f32),
    /// The group has no line yet: start one with this first value.
    Start(f32),
    /// Nothing: the group has no line and has not used anything yet.
    Skip,
}

/// The step of a group's sparkline for its CPU figure `cpu` (`None`: no member has a reading).
/// A group with a line gets a gap (NaN) for no reading, never 0 (rule 46), else its figure. A
/// group without a line starts one only above 0 (as the bar length reads it: no reading is 0, and
/// a figure too small for an `f32` is 0 too), so idle groups do not fill the list.
fn spark_step(has_line: bool, cpu: Option<f64>) -> SparkStep {
    if has_line {
        return SparkStep::Push(cpu.map_or(f32::NAN, |c| c as f32));
    }
    let first = cpu.unwrap_or(0.0) as f32;
    if first > 0.0 { SparkStep::Start(first) } else { SparkStep::Skip }
}

/// How a device appears in the list and the strip.
struct DevView<'a> {
    value: String,
    lines: Vec<(&'a Series, Color32, (f32, f32))>,
    /// The second line is drawn dashed (network: receive solid, send dashed).
    dashed_second: bool,
}

/// One line of a [`plot`](App::plot).
struct PlotLine<'a> {
    series: &'a Series,
    color: Color32,
    range: (f32, f32),
    width: f32,
    fill: f32,
    dashed: bool,
}

impl<'a> PlotLine<'a> {
    fn new(series: &'a Series, color: Color32, range: (f32, f32)) -> Self {
        Self { series, color, range, width: 1.8, fill: 0.12, dashed: false }
    }
    fn dashed(mut self, color: Color32) -> Self {
        self.dashed = true;
        self.color = color;
        self.fill = 0.0;
        self.width = 1.4;
        self
    }
}

/// Title row of a detail card.
struct Head<'a> {
    title: &'a str,
    sub: String,
    /// Big number and its unit.
    value: (String, String),
    /// Small mono text beside the number.
    side: String,
}

/// What a click on the page asks for, applied after drawing.
enum Act {
    Device(Device),
    Gpu(String),
    GpuMenu(GpuMenu),
    Disk(String),
    /// Show the disks separately, or grouped.
    DisksSeparated(bool),
    Refresh,
    Cores(bool),
    View(CoreView),
    Select(u32, i64),
    SortCpu,
}

impl App {
    fn cpus_expanded(&self) -> bool {
        self.settings.window.performance_cpus_expanded
    }

    /// Copies the Docker series when the backend published new stats. The backend lock is
    /// held only for the copy.
    pub fn refresh_docker_perf(&mut self) {
        let Some(b) = self.docker.backend() else { return };
        let s = match b.shared.lock() {
            Ok(s) => s,
            Err(e) => e.into_inner(),
        };
        if s.stats_seq == self.perf_docker.stats_seq {
            return;
        }
        self.perf_docker = DockerPerfCache {
            stats_seq: s.stats_seq,
            totals_cpu: s.totals_hist.cpu.clone(),
            totals_mem: s.totals_hist.mem_used.clone(),
            totals_times: s.totals_hist.times.clone(),
            per_container: s.stats.iter().map(|(id, st)| (id.clone(), st.cpu.clone(), st.times.clone())).collect(),
        };
    }

    /// The Docker device is listed while the engine is reachable and the Docker page is enabled.
    fn docker_listed(&self) -> bool {
        self.docker_visible() && self.docker.last_status == EngineStatus::Connected
    }

    /// Whether `d` is in the device list and the strip: Docker per [`App::docker_listed`],
    /// Thermals where this machine has a temperature source (or a hint for one), the GPU where
    /// there is one ([`FrameData::gpu_shown`], #243 rule 42).
    fn device_listed(&self, d: Device, fd: &FrameData<'_>) -> bool {
        match d {
            Device::Docker => self.docker_listed(),
            Device::Thermal => self.caps.thermal,
            Device::Gpu => fd.gpu_shown(),
            _ => true,
        }
    }

    pub fn performance_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        self.device = page_device(self.device, self.docker_visible(), self.docker.last_status, self.caps.thermal, fd.gpu_shown());
        if self.device == Device::Cpu {
            if self.pro.cpu_details.is_none() {
                self.pro.cpu_details = Some(crate::pro::inventory::cpu_details());
            }
            self.pro.power.poll();
            if self.pro.power.stale(Duration::from_secs(60)) {
                self.pro.power.start(crate::pro::power::read);
            }
        }
        linked::Timeline::new(fd.hist, self.device).begin(ui);
        // Averaged and in the calm order the Summary's top consumers use, sparklines included.
        let groups = self.summary.steady.update(fd.snap.seq, app_groups(fd.rows, fd.show_self));
        self.update_top_spark(&groups, fd.hist, fd.snap.seq);
        let area = ui.max_rect();
        let list = kit::to_status_bar(Rect::from_min_size(area.min, vec2(LIST_W, area.height())));
        let detail = kit::to_status_bar(Rect::from_min_max(pos2(list.right() + GAP, area.top()), area.max));
        let mut act = None;
        let scrolled = ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().id_salt("perf-list").auto_shrink([false, false]).show_029(ui, [false, true], |ui| self.device_list(ui, list, fd, &mut act))
        });
        // More cards below the edge: a small arrow says the list scrolls. The page's space at the end is none.
        let out = scrolled.inner;
        if out.state.clamped_offset().y + out.inner_rect.height() < out.content_size.y - super::PAGE_PAD - 1.0 {
            let pal = fd.pal;
            let pill = Rect::from_center_size(pos2(list.center().x, list.bottom() - 12.0), vec2(34.0, 18.0));
            let p = ui.painter();
            p.rect_filled(pill, 9.0, pal.panel);
            p.rect_stroke(pill, 9.0, Stroke::new(1.0_f32, pal.accent), egui::StrokeKind::Outside);
            let c = pill.center();
            p.add(Shape::line(vec![pos2(c.x - 5.0, c.y - 2.5), pos2(c.x, c.y + 2.5), pos2(c.x + 5.0, c.y - 2.5)], Stroke::new(1.5_f32, pal.accent)));
        }
        // How far the exploded device is open; `None` where the window is too narrow for it.
        let figure = (area.width() >= 1100.0).then(|| {
            let one = match self.device {
                Device::Gpu => self.selected_adapter(fd).map(|(_, a)| a.id.clone()),
                Device::Disk => self.selected_drive(fd).map(|(_, d)| d.id.clone()),
                _ => None,
            };
            let open = self.perf.figure.step((self.device, one), ui.ctx().cumulative_frame_nr(), fd.time);
            if open < 1.0 {
                widgets::note_motion();
            }
            open
        });
        let wide = detail.with_max_x(detail.right() + super::SCROLL_PAD);
        ui.scope_builder(egui::UiBuilder::new().max_rect(wide), |ui| {
            egui::ScrollArea::vertical().id_salt("perf-detail").auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
                let top = ui.cursor().min;
                let w = ui.available_width() - super::SCROLL_PAD;
                let mut y = top.y;
                y += self.detail(ui, fd, top.x, y, w, figure, &mut act) + GAP;
                if self.device == Device::Gpu {
                    let (h, opened) = self.gpu_activity(ui, fd, top.x, y, w);
                    y += h + GAP;
                    if let Some((pid, created)) = opened {
                        act = Some(Act::Select(pid, created));
                    }
                }
                y += self.other_resources(ui, fd, top.x, y, w, &mut act) + GAP;
                if self.device == Device::Cpu {
                    y += self.cpu_bottom(ui, fd, top.x, y, w, &groups, &mut act) + GAP;
                    y += self.cpu_facts(ui, fd, top.x, y, w);
                }
                kit::page_content(ui, top, vec2(w, y - top.y));
            });
        });
        match act {
            Some(Act::Device(d)) => self.device = d,
            Some(Act::Gpu(id)) => {
                self.device = Device::Gpu;
                self.perf.gpu_selected = Some(id);
            }
            Some(Act::GpuMenu(m)) => self.apply_gpu_menu(m),
            Some(Act::Disk(id)) => {
                self.device = Device::Disk;
                self.perf.disk_selected = Some(id);
            }
            Some(Act::DisksSeparated(on)) => self.apply_disk_menu(on),
            Some(Act::Refresh) => self.sampler.refresh(),
            Some(Act::Cores(on)) => {
                self.settings.window.performance_cpus_expanded = on;
                self.settings_dirty = true;
            }
            Some(Act::View(v)) => self.perf.core_view = v,
            Some(Act::Select(pid, created)) => super::show_process((pid, created), &mut self.selected, &mut self.page, &mut self.filter, &mut self.proc.jump),
            Some(Act::SortCpu) => {
                self.sort = (crate::process::Column::Cpu, true);
                self.page = super::Page::Processes;
            }
            None => {}
        }
    }

    /// Extends the top-consumer sparklines once per sampler generation, by sample `seq` of `hist`.
    fn update_top_spark(&mut self, groups: &[AppGroup], hist: &History, seq: u64) {
        let cap = self.spark_cap();
        if !self.perf.top_times.take(hist, seq, cap) {
            return;
        }
        let live: HashSet<&str> = groups.iter().map(|g| g.key.as_str()).collect();
        self.perf.top_spark.retain(|k, _| live.contains(k.as_str()));
        for g in groups {
            match spark_step(self.perf.top_spark.contains_key(&g.key), g.cpu.value()) {
                SparkStep::Push(v) => {
                    if let Some(s) = self.perf.top_spark.get_mut(&g.key) {
                        s.resize(cap);
                        s.push(v);
                    }
                }
                SparkStep::Start(v) => {
                    let mut s = Series::new(cap);
                    s.push(v);
                    self.perf.top_spark.insert(g.key.clone(), s);
                }
                SparkStep::Skip => {}
            }
        }
    }

    /// Samples in the top-consumer sparklines: [`TOP_SPAN_SECS`] at the update interval.
    fn spark_cap(&self) -> usize {
        let secs = self.interval().map_or(1.0, |d| d.as_secs_f32());
        (TOP_SPAN_SECS / secs).ceil().clamp(8.0, 240.0) as usize
    }

    // ------------------------------------------------------------------ device list

    /// How `d` shows in the list and the strip: its value and the lines of its sparkline.
    fn dev_view<'a>(&'a self, d: Device, fd: &FrameData<'a>) -> DevView<'a> {
        let c = fd.metric(d.key());
        let value = dev_value(fd.lang, d, fd.snap, &|t| self.temp(t), self.docker.ui.snap.totals.running);
        match d {
            Device::Cpu => DevView { value, lines: vec![(&fd.hist.cpu, c, (0.0, 100.0))], dashed_second: false },
            Device::Memory => DevView { value, lines: vec![(&fd.hist.memory, c, (0.0, 100.0))], dashed_second: false },
            Device::Gpu => DevView { value, lines: vec![(&fd.hist.gpu, c, (0.0, 100.0))], dashed_second: false },
            Device::Disk => DevView { value, lines: vec![(&fd.hist.disk, c, (0.0, 100.0))], dashed_second: false },
            Device::Network => {
                let peak = fd.hist.net_rx.max().max(fd.hist.net_tx.max()).max(1024.0);
                DevView { value, lines: vec![(&fd.hist.net_rx, c, (0.0, peak)), (&fd.hist.net_tx, c, (0.0, peak))], dashed_second: true }
            }
            Device::Thermal => DevView { value, lines: vec![(&fd.hist.thermal, c, (0.0, THERMAL_MAX_C))], dashed_second: false },
            Device::Docker => DevView { value, lines: vec![(&self.perf_docker.totals_cpu, c, (0.0, 100.0))], dashed_second: false },
        }
    }

    /// The GPU the page shows on its own, when they are separated: with its position in the list.
    fn selected_adapter<'a>(&self, fd: &FrameData<'a>) -> Option<(usize, &'a GpuAdapter)> {
        let adapters = &fd.snap.gpu.adapters;
        shown_one(fd.gpus_separated, adapters.iter().map(|a| a.id.as_str()), self.perf.gpu_selected.as_deref()).map(|i| (i, &adapters[i]))
    }

    /// The disk the page shows on its own, when they are separated: with its position in the list.
    fn selected_drive<'a>(&self, fd: &FrameData<'a>) -> Option<(usize, &'a DiskDrive)> {
        let drives = &fd.snap.disk.drives;
        shown_one(fd.disks_separated, drives.iter().map(|d| d.id.as_str()), self.perf.disk_selected.as_deref()).map(|i| (i, &drives[i]))
    }

    /// The device cards, the preview span and the Refresh button.
    fn device_list(&self, ui: &mut egui::Ui, list: Rect, fd: &FrameData<'_>, act: &mut Option<Act>) {
        let picked = linked::Timeline::new(fd.hist, self.device).current(ui);
        let pal = fd.pal;
        let lang = fd.lang;
        let p = ui.painter().clone();
        let top = ui.cursor().min;
        let mut y = top.y;
        // One card per entry: a separated GPU or disk is a device of its own here, told apart by
        // its position among its kind.
        let mut entries: Vec<(Device, Option<usize>)> = Vec::new();
        for d in Device::ALL.into_iter().filter(|d| self.device_listed(*d, fd)) {
            if d == Device::Gpu && fd.gpus_separated {
                entries.extend((0..fd.snap.gpu.adapters.len()).map(|i| (d, Some(i))));
            } else if d == Device::Disk && fd.disks_separated {
                entries.extend((0..fd.snap.disk.drives.len()).map(|i| (d, Some(i))));
            } else {
                entries.push((d, None));
            }
        }
        let card_h = device_card_h(list.height(), entries.len());
        let title_y = if card_h < DEVICE_CARD_H { 15.0 } else { 19.0 };
        let selected_gpu = self.selected_adapter(fd).map(|(i, _)| i);
        let selected_disk = self.selected_drive(fd).map(|(i, _)| i);
        for (d, one) in entries {
            let gpu = one.filter(|_| d == Device::Gpu);
            let adapter = gpu.map(|i| &fd.snap.gpu.adapters[i]);
            let drive = one.filter(|_| d == Device::Disk).map(|i| &fd.snap.disk.drives[i]);
            let selected = if d == Device::Disk { selected_disk } else { selected_gpu };
            let r = Rect::from_min_size(pos2(list.left(), y), vec2(list.width(), card_h));
            let resp = ui.interact(r, ui.scope_id().with(("dev", d.key(), one)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if d == Device::Gpu {
                kit::context_menu(&resp, |ui| {
                    if let Some(m) = gpu_menu(ui, fd, self.settings.window.gpu_activity_expanded) {
                        *act = Some(Act::GpuMenu(m));
                    }
                });
            }
            if d == Device::Disk && disk_drives::offers_menu(fd) {
                kit::context_menu(&resp, |ui| {
                    if let Some(on) = disk_menu(ui, fd) {
                        *act = Some(Act::DisksSeparated(on));
                    }
                });
            }
            let active = self.device == d && (one.is_none() || one == selected);
            if active {
                p.rect_filled(r, 8.0, with_alpha(pal.accent, 0.1));
                p.rect_stroke(r, 8.0, Stroke::new(1.0_f32, with_alpha(pal.accent, 0.5)), egui::StrokeKind::Outside);
                let bar = Rect::from_min_max(pos2(r.left() + 1.0, r.top() + 1.0), pos2(r.left() + 4.0, r.bottom() - 1.0));
                p.rect_filled(bar, egui::CornerRadius { nw: 7, sw: 7, ..Default::default() }, pal.accent);
            } else {
                p.rect_filled(r, 8.0, pal.raise(if resp.hovered() { 0.06 } else { 0.04 }));
                p.rect_stroke(r, 8.0, Stroke::new(1.0_f32, pal.raise(0.08)), egui::StrokeKind::Outside);
            }
            let view = match (adapter.and_then(|a| Some((a, fd.hist.gpu_adapter(&a.id)?))), drive.and_then(|v| Some((v, fd.hist.disk_drive(&v.id)?)))) {
                (Some((a, series)), _) => DevView { value: a.utilization().text(pct0), lines: vec![(series, fd.metric("gpu"), (0.0, 100.0))], dashed_second: false },
                (_, Some((v, series))) => DevView { value: v.active().text(pct0), lines: vec![(&series.active, fd.metric("disk"), (0.0, 100.0))], dashed_second: false },
                _ => self.dev_view(d, fd),
            };
            let (gpu_title, disk_title);
            let title: &str = match (gpu.zip(adapter), drive) {
                (Some((i, a)), _) => {
                    gpu_title = adapter_title(i, a);
                    &gpu_title
                }
                (_, Some(v)) => {
                    disk_title = drive_title(lang, v);
                    &disk_title
                }
                _ => d.title(lang),
            };
            // Faint while old; the detail card and the header say how old (rule 258).
            let vpal = if d == Device::Docker { pal } else { fd.value_pal() };
            let value_w = widgets::text_width(&p, &view.value, theme::mono(12.0));
            let name_w = r.width() - 24.0 - value_w - 8.0;
            widgets::text_fit(&p, pos2(r.left() + 12.0, r.top() + title_y), Align2::LEFT_CENTER, title, theme::semibold(13.0), if active { pal.text } else { pal.text_table() }, name_w);
            widgets::text_fit(&p, pos2(r.right() - 12.0, r.top() + title_y), Align2::RIGHT_CENTER, &view.value, theme::mono(12.0), if active { vpal.text } else { vpal.text_dim }, r.width() - 24.0);
            let spark = Rect::from_min_size(pos2(r.left() + 12.0, r.top() + title_y + 15.0), vec2(r.width() - 24.0, (card_h - title_y - 23.0).min(32.0)));
            if d == Device::Docker {
                widgets::sparkline_unsynced(&p, spark, &view.lines, 0.12, self.perf_docker.totals_clock());
            } else {
                widgets::sparkline_timed(&p, spark, &view.lines, 0.12, view.dashed_second, fd.hist.sample_clock());
                if let Some(s) = picked {
                    linked::spark_cursor(&p, fd, spark, &view.lines, s.age);
                }
            }
            if resp.clicked() {
                *act = Some(match (adapter, drive) {
                    (Some(a), _) => Act::Gpu(a.id.clone()),
                    (_, Some(v)) => Act::Disk(v.id.clone()),
                    _ => Act::Device(d),
                });
            }
            y += card_h + 6.0;
        }
        let span = span_text(lang, widgets::spark_secs(list.width() - 24.0, &fd.hist.cpu, fd.hist.sample_clock(), self.interval()));
        p.text(pos2(list.left() + 2.0, y + 2.0), Align2::LEFT_TOP, tr!(lang, previews_span, span = span), theme::mono(11.0), pal.text_faint);
        let button = Rect::from_min_size(pos2(list.left(), y + 18.0), vec2(120.0, 28.0));
        if kit::row_ui(ui, button, |ui| Button::ghost(tr!(lang, refresh)).size(ButtonSize::Compact).icon(Icon::Refresh).show(ui, &pal).clicked()) {
            *act = Some(Act::Refresh);
        }
        kit::page_content(ui, top, vec2(list.width(), y + DEVICE_FOOTER_H - top.y));
        if let Some(decor) = self.background_decor() {
            let status = ui.ctx().content_rect().bottom() - super::STATUS_H;
            let free = Rect::from_min_max(pos2(list.left() - super::PAGE_PAD, y + DEVICE_FOOTER_H + 8.0), pos2(list.right(), status));
            super::decor::draw(&p.with_clip_rect(free), decor, super::decor::Spot::Side, free);
        }
    }

    // ------------------------------------------------------------------ detail card

    /// The selected device's card, with the exploded device `figure` (0..1) open beside the graph.
    /// Returns its height.
    #[allow(clippy::too_many_arguments)]
    fn detail(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, x: f32, y: f32, w: f32, figure: Option<f32>, act: &mut Option<Act>) -> f32 {
        let pal = fd.pal;
        let lang = fd.lang;
        // Facts and labels of the sample are faint while it is old; the head says how old (rule 258).
        let vpal = fd.value_pal();
        let p = ui.painter().clone();
        let slot = p.add(Shape::Noop);
        let (ix, iw) = (x + 24.0, w - 48.0);
        let gw = if figure.is_some() { iw - FIGURE_W } else { iw };
        let mut cy = y + 20.0;
        let iv = self.interval();
        let gs = &self.settings.graphs;
        let pc = PlotCtx { lang, pal: &pal, timeline: (self.device != Device::Docker).then(|| linked::Timeline::new(fd.hist, self.device)), smooth: gs.smooth_curves, bloom: fd.bloom, regions: widgets::regions_for(gs.history_multiplier, gs.compressed_time), px_per_update: gs.pixels_per_update.clamp(2, 64) as f32, interval: iv, phase: fd.phase, glide: fd.glide, clock: fd.hist.sample_clock(), old: fd.age.secs().map(|s| s as f32) };
        let s = fd.snap;
        // The GPU and Disk cards have the "grouped | separate" switch in their head (#217). `head`
        // leaves the room for it; it is drawn below, over the card's right-click area.
        let switch = view_switch::offered(self.device, fd);
        let switch_at = std::cell::Cell::new(None);
        let side_room = std::cell::Cell::new(String::new());
        let head = |p: &egui::Painter, pal: &Palette, x: f32, y: f32, w: f32, h: &Head<'_>| {
            // Docker's totals have a clock of their own (rule 70).
            let age = if self.device == Device::Docker { Age::Now } else { fd.age };
            if switch.is_none() {
                return head(p, pal, x, y, w, h, (lang, age));
            }
            let room = side_room.take();
            let widest = if room.is_empty() { view_switch::widest_side(lang, self.device).to_string() } else { room };
            let (height, at) = head_with(p, pal, x, y, w, h, (lang, age), Some(&widest));
            switch_at.set(at);
            height
        };
        match self.device {
            Device::Cpu => {
                let det = self.pro.cpu_details.clone().unwrap_or_default();
                let name = if s.cpu.name.is_empty() { "CPU".to_string() } else { s.cpu.name.clone() };
                let threads = det.logical.max(s.cpu.logical_count);
                let sub = cpu_sub(lang, det.cores, threads, s.cpu.base_mhz);
                let hd = Head { title: &name, sub, value: fd.smooth.cpu_share().text_unit(|v| format!("{v:.0}"), "%"), side: tr!(lang, kernel_share, share = s.cpu.kernel().text(pct0)) };
                cy += head(&p, &pal, ix, cy, iw, &hd) + 10.0;
                let accent = pal.accent;
                let lines = [PlotLine::new(&fd.hist.cpu, accent, (0.0, 100.0)), PlotLine::new(&fd.hist.kernel, pal.text_faint, (0.0, 100.0)).dashed(pal.text_faint)];
                let readout = |age: usize| format!("{} \u{b7} {} \u{b7} {}", pc.ago(age), share_at(&fd.hist.cpu, age), share_at(&fd.hist.kernel, age));
                let (ph, hover) = plot(ui, &pc, "cpu", ix, cy, gw, 200.0, 36.0, &percent_labels(), &lines, &readout);
                if let Some(open) = figure {
                    let temp = s.thermal.cpu.as_ref().map(|c| c.1).or_else(|| s.thermal.board_max_c()).map(|t| self.temp(t)).unwrap_or_else(|| NONE_TEXT.to_string());
                    let die = cores_figure(det.cores, threads, s.cpu.clock().value(), det.l3);
                    let ghz_of = |m: Option<u32>| m.map(|m| format!("{:.2} GHz", m as f32 / 1000.0)).unwrap_or_else(|| NONE_TEXT.to_string());
                    let substrate = tr!(lang, base_and_boost, base = ghz_of(s.cpu.base_mhz), boost = ghz_of(s.cpu.boost_mhz));
                    let socket = sockets_figure(lang, det.sockets);
                    figure_at(&p, &vpal, Exploded::Cpu, ix + gw, cy, 200.0, &[(tr!(lang, temperature_unit), temp), (tr!(lang, cores_title), die), (tr!(lang, clock_speed), substrate), (tr!(lang, sockets_title), socket)], open);
                }
                cy += ph + 10.0;
                legend_row(&p, &pal, ix + 36.0, cy + 12.0, &[(tr!(lang, cpu_total), accent, false), (tr!(lang, kernel_time), pal.text_faint, true)], hover.as_deref(), ix + gw);
                cy += 24.0;
            }
            Device::Memory => {
                // Without a read of the memory (the placeholder, a failed read) every figure is no
                // reading, never "0 B" (#243, rule 51).
                let used = s.memory.in_use();
                let bytes = |r: Reading<u64>| r.text(|b| format_bytes(b as f64));
                let c = fd.metric("memory");
                let sub = s.memory.total_bytes().value().map(|t| tr!(lang, physical_memory, size = format_bytes(t as f64))).unwrap_or_default();
                let hd = Head { title: tr!(lang, device_memory), sub, value: fd.smooth.memory_share().text_unit(|v| format!("{v:.0}"), "%"), side: used.value().map(|u| bytes_pair(u, s.memory.total)).unwrap_or_default() };
                cy += head(&p, &pal, ix, cy, iw, &hd) + 10.0;
                let lines = [PlotLine::new(&fd.hist.memory, c, (0.0, 100.0))];
                let readout = |age: usize| format!("{} \u{b7} {} \u{b7} {}", pc.ago(age), share_at(&fd.hist.memory, age), value_at(&fd.hist.memory_bytes, age).text(|b| format_bytes(b as f64)));
                let (ph, hover) = plot(ui, &pc, "memory", ix, cy, gw, 200.0, 36.0, &percent_labels(), &lines, &readout);
                if let Some(open) = figure {
                    let m = &s.memory;
                    let pair = |a: u64, b: u64| format!("{} / {}", format_bytes(a as f64), format_bytes(b as f64));
                    let labels = [(tr!(lang, in_use), used.text(|u| pair(u, m.total))), (tr!(lang, usage), m.used().text(pct0)), (tr!(lang, cached), bytes(m.cached_bytes())), (tr!(lang, committed), dash_or(m.commit_used.zip(m.commit_limit).map(|(u, l)| pair(u, l))))];
                    figure_at(&p, &vpal, Exploded::Memory, ix + gw, cy, 200.0, &labels, open);
                }
                cy += ph + 10.0;
                legend_row(&p, &pal, ix + 36.0, cy + 12.0, &[(tr!(lang, in_use), c, false)], hover.as_deref(), ix + gw);
                cy += 24.0;
                let (below, full) = (pos2(ix, cy + 6.0), iw);
                let iw = linked::left_width(full);
                // In use / cached / free, each a reading only where it was read (#306).
                let ([used, cached, free], fill) = memory_split(&s.memory);
                let bar = Rect::from_min_size(pos2(ix, cy + 6.0), vec2(iw, 14.0));
                widgets::share_bar_rest(&p, bar, &[(fill.weights[0], c), (fill.weights[1], with_alpha(c, 0.45)), (fill.weights[2], with_alpha(pal.text, 0.12))], fill.rest, 2.0);
                let parts = [(tr!(lang, bar_in_use, size = bytes(used)), c), (tr!(lang, bar_cached, size = bytes(cached)), with_alpha(c, 0.45)), (tr!(lang, bar_free, size = bytes(free)), with_alpha(pal.text, 0.25))];
                let items: Vec<(&str, Color32)> = parts.iter().map(|(t, c)| (t.as_str(), *c)).collect();
                widgets::legend(&p, pos2(ix, bar.bottom() + 16.0), &items, theme::ui(12.0));
                cy = bar.bottom() + 34.0;
                cy += hard_faults::section(ui, &pc, fd, ix, cy, iw);
                let mut facts = vec![(tr!(lang, in_use).to_string(), bytes(used)), (tr!(lang, available).to_string(), bytes(s.memory.available_bytes()))];
                if let (Some(_), Some(l)) = (fd.taken.memory.commit_used, s.memory.commit_limit) {
                    facts.push((tr!(lang, committed).to_string(), format!("{} / {}", bytes(Reading::measured(s.memory.commit_used)), format_bytes(l as f64))));
                }
                facts.push((tr!(lang, cached).to_string(), bytes(s.memory.cached_bytes())));
                // The cache as read can be larger than the cache stretch of the bar above: say why.
                let cached_at = cache_note_needed(&s.memory).then_some(facts.len() - 1);
                if let Some(mhz) = crate::pro::smbios::memory_speed_mhz() {
                    facts.push((tr!(lang, memory_speed).to_string(), crate::pro::smbios::format_speed(mhz)));
                }
                let (swap, swap_in_use) = words::swap(lang);
                if let Some(total) = s.memory.swap_total {
                    facts.push((swap.to_string(), format_bytes(total as f64)));
                }
                if fd.taken.memory.swap_used.is_some() {
                    facts.push((swap_in_use.to_string(), bytes(Reading::measured(s.memory.swap_used))));
                }
                facts.extend(hard_faults::fact(fd));
                // Right after the hard faults, so a wrapped row keeps the two together.
                let pages = hard_faults::pages_read_fact(fd).map(|(f, about)| {
                    facts.push(f);
                    (facts.len() - 1, about)
                });
                if let Some((i, about)) = pages {
                    let cell = dl_cell(ix, cy, iw, dl_layout(&p, iw, &facts), i);
                    ui.interact(cell, ui.scope_id().with("pages-read-about"), Sense::hover()).on_hover_text(about);
                }
                if let Some(i) = cached_at {
                    let cell = dl_cell(ix, cy, iw, dl_layout(&p, iw, &facts), i);
                    ui.interact(cell, ui.scope_id().with("cached-about"), Sense::hover()).on_hover_text(tr!(lang, cached_note));
                }
                cy += dl(&p, &vpal, ix, cy, iw, &facts);
                cy = linked::processes(ui, fd, self.device, None, below, full, cy, act);
            }
            Device::Gpu => {
                let c = fd.metric("gpu");
                // Under the card's content, so the plot keeps its hover readout: right-click only.
                let section = Rect::from_min_size(pos2(x, y), vec2(w, 300.0));
                kit::context_menu(&ui.interact(section, ui.scope_id().with("gpu-section"), Sense::click()), |ui| {
                    if let Some(m) = gpu_menu(ui, fd, self.settings.window.gpu_activity_expanded) {
                        *act = Some(Act::GpuMenu(m));
                    }
                });
                // The grouped figures, or those of the GPU shown on its own. Each is a reading:
                // none is "—", never 0 % or "0 B" (#243, rule 42).
                let one = self.selected_adapter(fd);
                let title = one.map_or_else(|| "GPU".to_string(), |(i, a)| adapter_title(i, a));
                let series = one.and_then(|(_, a)| fd.hist.gpu_adapter(&a.id)).unwrap_or(&fd.hist.gpu);
                let (util, shown_util, engines, dedicated) = match one {
                    Some((_, a)) => (a.utilization(), a.utilization(), &a.engines, a.dedicated_used),
                    None => (s.gpu.utilization(), fd.smooth.gpu_share(), &s.gpu.engines, s.gpu.dedicated_used),
                };
                // (used, total) of dedicated and of shared memory; whether the memory is unified
                // (Apple Silicon: no dedicated memory, the shared figure is the unified memory,
                // rule 43); and whether a figure is held or the GPU asleep (rule 44).
                let (ded_total, shared, unified, read) = match one {
                    Some((_, a)) => (a.dedicated_total, (a.shared_used, a.shared_total), a.unified, Some(a.read).filter(|r| *r != GpuRead::Now)),
                    None => (s.gpu.dedicated_total, (s.gpu.shared_used, s.gpu.shared_total), s.gpu.unified(), s.gpu.not_read_now()),
                };
                let known = util.value().is_some();
                let value = shown_util.text_unit(|v| format!("{v:.0}"), "%");
                let sub = match one {
                    Some(_) if self.caps.gpu_engines => tr!(lang, busiest_engine_about),
                    Some(_) => tr!(lang, utilization_about),
                    None => words::gpu(lang),
                };
                // The GPUs this card speaks for: the one shown on its own, or all of them.
                let shown: Vec<&GpuAdapter> = match one {
                    Some((_, a)) => vec![a],
                    None => s.gpu.adapters.iter().collect(),
                };
                // Beside the utilisation, when it is one GPU's: the one shown, or the only one reporting.
                // By the sample as taken, so its place stays when it is too old to show (rule 258).
                let taken = &fd.taken.gpu.adapters;
                let mut reporting = (0..taken.len()).filter(|i| one.is_none_or(|(n, _)| n == *i) && taken[*i].temperature().value().is_some());
                let gpu_temp = match (reporting.next(), reporting.next()) {
                    (Some(i), None) => {
                        side_room.set(self.temp(taken[i].temperature_c.unwrap_or(f32::NAN)));
                        Some(self.temp(s.gpu.adapters.get(i).and_then(|a| a.temperature_c).unwrap_or(f32::NAN)))
                    }
                    _ => None,
                };
                let hd = Head { title: &title, sub: sub.into(), value, side: gpu_temp.clone().unwrap_or_default() };
                cy += head(&p, &pal, ix, cy, iw, &hd) + 10.0;
                let lines = [PlotLine::new(series, c, (0.0, 100.0))];
                let readout = |age: usize| format!("{} \u{b7} {}", pc.ago(age), share_at(series, age));
                let (ph, hover) = plot(ui, &pc, "gpu", ix, cy, gw, 200.0, 36.0, &percent_labels(), &lines, &readout);
                // Dedicated memory, or unified memory where that is what the GPU has.
                let memory = gpu_memory_row(lang, unified, (dedicated, ded_total), shared);
                if let Some(open) = figure {
                    let top = engines.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(e, v)| format!("{e} \u{b7} {v:.0}%"));
                    // The temperature where one GPU reports it, else the engine count as before.
                    let last = match gpu_temp.clone() {
                        Some(t) => (tr!(lang, temperature_unit), t),
                        None => (tr!(lang, engines), dash_or((known && !engines.is_empty()).then(|| tr!(lang, engines_count, count = engines.len().to_string())))),
                    };
                    let labels = [(tr!(lang, utilization), util.text(pct0)), (tr!(lang, busiest_engine), dash_or(top.filter(|_| known))), (memory.0, memory.1.clone()), last];
                    figure_at(&p, &vpal, Exploded::Gpu, ix + gw, cy, 200.0, &labels, open);
                }
                cy += ph + 10.0;
                legend_row(&p, &pal, ix + 36.0, cy + 12.0, &[(tr!(lang, utilization), c, false)], hover.as_deref(), ix + gw);
                cy += 30.0;
                let (below, full) = (pos2(ix, cy), iw);
                let iw = if self.caps.proc.gpu { linked::left_width(full) } else { full };
                // By the sample as taken: its line keeps its room when the figures are gone (rule 258).
                let was = one.and_then(|(i, _)| fd.taken.gpu.adapters.get(i));
                let was_known = was.map_or(fd.taken.gpu.known(), |a| a.utilization().value().is_some());
                let was_read = was.map_or(fd.taken.gpu.not_read_now(), |a| Some(a.read));
                if let Some(note) = was_read.and_then(|r| words::gpu_read(lang, r)) {
                    // Asleep or held: what the figures are (#243, rule 44). Not said of figures that are gone.
                    let color = if read.and_then(|r| words::gpu_read(lang, r)) == Some(note) { pal.text_faint } else { Color32::TRANSPARENT };
                    cy += widgets::text_wrapped(&p, pos2(ix, cy), note, theme::ui(12.0), color, iw, 3).height() + 8.0;
                } else if !was_known {
                    p.text(pos2(ix, cy), Align2::LEFT_TOP, words::no_gpu(lang), theme::ui(12.0), theme::status(&pal).warn);
                    cy += 22.0;
                } else if let Some(note) = words::gpu_note(lang, &s.gpu).filter(|_| one.is_none_or(|(_, a)| a.partial)) {
                    // The one place that says what the figures leave out.
                    cy += widgets::text_wrapped(&p, pos2(ix, cy), note, theme::ui(12.0), pal.text_faint, iw, 3).height() + 8.0;
                }
                // One GPU has a small chart for each engine and memory, several together have bars.
                let single = one.map(|(_, a)| a).or((shown.len() == 1).then(|| shown[0]));
                let charts = single.map_or(0.0, |a| linked::gpu_charts(ui, fd, &pc, pos2(ix, cy), iw, a));
                cy += charts;
                for (e, v) in engines.iter().take(if charts > 0.0 { 0 } else { 6 }) {
                    widgets::text_fit(&p, pos2(ix, cy + 8.0), Align2::LEFT_CENTER, e, theme::ui(12.0), pal.text_dim, 130.0);
                    widgets::bar(&p, Rect::from_min_size(pos2(ix + 140.0, cy + 6.5), vec2((iw - 140.0 - 60.0).max(20.0), 3.0)), v / 100.0, c);
                    p.text(pos2(ix + iw, cy + 8.0), Align2::RIGHT_CENTER, Reading::measured(Some(*v)).text(pct0), theme::mono(12.0), if fd.age.is_old() { pal.text_faint } else { pal.text_table() });
                    cy += 24.0;
                }
                let mut facts = vec![(tr!(lang, utilization).to_string(), util.text(|v| format!("{v:.1}%"))), (memory.0.to_string(), memory.1)];
                // Shared memory only where the system reports it (Windows, amdgpu): a dash would
                // read as "none". Unified memory is the row above.
                let was_shared = was.map_or((fd.taken.gpu.shared_used, fd.taken.gpu.shared_total), |a| (a.shared_used, a.shared_total));
                if gpu_memory(lang, was_shared.0, was_shared.1).is_some() && !unified {
                    facts.push((tr!(lang, shared_memory).to_string(), dash_or(gpu_memory(lang, shared.0, shared.1))));
                }
                if self.caps.gpu_engines {
                    let count = (known || !engines.is_empty()).then(|| engines.len().to_string());
                    facts.push((if one.is_some() { tr!(lang, engines) } else { tr!(lang, engines_reported) }.to_string(), dash_or(count)));
                }
                // Each temperature a source reports, named by what it measures and where it came
                // from; with several GPUs grouped, by GPU too. None reported: no row.
                facts.extend(gpu_temp_facts(lang, &shown, one.is_none() && shown.len() > 1, |t| self.temp(t)));
                cy += dl(&p, &vpal, ix, cy + 4.0, iw, &facts) + 4.0;
                if let Some((_, a)) = one {
                    let sensors = vec![(tr!(lang, gpu_power).to_string(), a.power().text(|w| format!("{w:.0} W"))), (tr!(lang, metric_clock).to_string(), a.clock().text(|m| format!("{m} MHz")))];
                    cy += dl(&p, &vpal, ix, cy + 12.0, iw, &sensors) + 12.0;
                }
                if self.caps.proc.gpu {
                    cy = linked::processes(ui, fd, self.device, single, below, full, cy, act);
                }
            }
            Device::Disk => {
                let c = fd.metric("disk");
                let write = theme::status(&pal).warn;
                if disk_drives::offers_menu(fd) {
                    // Under the card's content, so the plots keep their hover readout: right-click only.
                    let section = Rect::from_min_size(pos2(x, y), vec2(w, 300.0));
                    kit::context_menu(&ui.interact(section, ui.scope_id().with("disk-section"), Sense::click()), |ui| {
                        if let Some(on) = disk_menu(ui, fd) {
                            *act = Some(Act::DisksSeparated(on));
                        }
                    });
                }
                // The grouped figures, or those of the disk shown on its own.
                let one = self.selected_drive(fd).and_then(|(_, d)| Some((d, fd.hist.disk_drive(&d.id)?)));
                let (title, sub) = one.map_or((tr!(lang, device_disk).to_string(), words::disk(lang)), |(d, _)| (drive_title(lang, d), drive_subtitle(lang, d)));
                // No reading (the first sample, counters that could not be read) is a dash (#243).
                let (active, shown_active, read_r, write_r) = match one {
                    Some((d, _)) => (d.active(), d.active(), d.read(), d.write()),
                    None => (s.disk.active(), fd.smooth.disk_share(), s.disk.read(), s.disk.write()),
                };
                let (h_active, h_read, h_write) = match one {
                    Some((_, h)) => (&h.active, &h.read, &h.write),
                    None => (&fd.hist.disk, &fd.hist.disk_read, &fd.hist.disk_write),
                };
                let value = shown_active.text_unit(|v| format!("{v:.0}"), "%");
                let hd = Head { title: &title, sub: sub.into(), value, side: tr!(lang, disk_rates, read = read_r.text(format_rate), write = write_r.text(format_rate)) };
                cy += head(&p, &pal, ix, cy, iw, &hd) + 10.0;
                let lines = [PlotLine::new(h_active, c, (0.0, 100.0))];
                let readout = |age: usize| format!("{} \u{b7} {}", pc.ago(age), share_at(h_active, age));
                let (ph, hover) = plot(ui, &pc, "disk", ix, cy, gw, 150.0, 36.0, &percent_labels(), &lines, &readout);
                if let Some(open) = figure {
                    let which = match one {
                        Some((d, _)) => (tr!(lang, device_disk), drive_name(lang, d)),
                        None => (tr!(lang, disks), tr!(lang, all_disks).to_string()),
                    };
                    let labels = [which, (tr!(lang, disk_read), read_r.text(format_rate)), (tr!(lang, disk_write), write_r.text(format_rate)), (tr!(lang, active_time), active.text(|a| format!("{a:.1}%")))];
                    figure_at(&p, &vpal, Exploded::Disk, ix + gw, cy, 194.0, &labels, open);
                }
                cy += ph + 10.0;
                legend_row(&p, &pal, ix + 36.0, cy + 12.0, &[(tr!(lang, active_time), c, false)], hover.as_deref(), ix + gw);
                cy += 34.0;
                let (below, full) = (pos2(ix, cy), iw);
                let iw = linked::left_width(full);
                let m = widgets::eased(ui.ctx(), "perf-disk-rate", h_read.max().max(h_write.max()).max(1024.0 * 1024.0));
                let lines = [PlotLine::new(h_read, c, (0.0, m)), PlotLine::new(h_write, write, (0.0, m))];
                let readout = |age: usize| format!("{} \u{b7} {}", pc.ago(age), tr!(lang, disk_rates, read = rate_at(h_read, age), write = rate_at(h_write, age)));
                let (ph, hover) = plot(ui, &pc, "disk-rate", ix, cy, iw, 130.0, 64.0, &rate_labels(m), &lines, &readout);
                cy += ph + 10.0;
                legend_row(&p, &pal, ix + 64.0, cy + 12.0, &[(tr!(lang, disk_read), c, false), (tr!(lang, disk_write), write, false)], hover.as_deref(), ix + iw);
                cy += 24.0;
                let mut facts = vec![(tr!(lang, active_time).to_string(), active.text(|a| format!("{a:.1}%"))), (tr!(lang, read_speed).to_string(), read_r.text(format_rate)), (tr!(lang, write_speed).to_string(), write_r.text(format_rate))];
                // Only when the disk reports one.
                if let Some((d, _)) = one.filter(|(d, _)| !d.firmware.is_empty()) {
                    facts.push((tr!(lang, firmware).to_string(), d.firmware.clone()));
                }
                // How full the volumes are: those wholly on this disk, or all of them once.
                let space = match one {
                    Some((d, _)) => d.space,
                    None => s.disk.space,
                };
                if let Some(space) = space {
                    facts.push((tr!(lang, storage_used).to_string(), disk_drives::space_text(space)));
                }
                // The drive's own temperature, where it reports one: of the disk shown, else of
                // each disk, named when there are several (as the GPU card lists its GPUs').
                let shown: Vec<&DiskDrive> = match one {
                    Some((d, _)) => vec![d],
                    None => s.disk.drives.iter().collect(),
                };
                let mut tints = vec![None; facts.len()];
                for (label, value, level) in drive_temp_facts(lang, &shown, one.is_none() && shown.len() > 1, |t| self.temp(t)) {
                    facts.push((label, value));
                    tints.push(drive_level_tint(level, &pal));
                }
                cy += dl_tinted(&p, &vpal, ix, cy, iw, &facts, &tints);
                cy = linked::processes(ui, fd, self.device, None, below, full, cy, act);
            }
            Device::Network => {
                let c = fd.metric("network");
                // No reading is a dash; the share of the link only with a known link speed (#243,
                // rules 39 and 40).
                let (num, unit) = split_unit(&s.network.total().text(format_rate));
                let hd = Head { title: tr!(lang, device_network), sub: words::network(lang).into(), value: (num, unit), side: s.network.utilization().value().map(|u| tr!(lang, share_of_link, share = format!("{u:.2}%"))).unwrap_or_default() };
                cy += head(&p, &pal, ix, cy, iw, &hd) + 10.0;
                let m = widgets::eased(ui.ctx(), "perf-net-rate", fd.hist.net_rx.max().max(fd.hist.net_tx.max()).max(100.0 * 1024.0));
                let lines = [PlotLine::new(&fd.hist.net_rx, c, (0.0, m)), PlotLine::new(&fd.hist.net_tx, c, (0.0, m)).dashed(c)];
                let readout = |age: usize| format!("{} \u{b7} \u{2193} {} \u{b7} \u{2191} {}", pc.ago(age), rate_at(&fd.hist.net_rx, age), rate_at(&fd.hist.net_tx, age));
                let (ph, hover) = plot(ui, &pc, "network", ix, cy, gw, 200.0, 64.0, &rate_labels(m), &lines, &readout);
                if let Some(open) = figure {
                    let n = &s.network;
                    let link = link_speed_text(n.link());
                    let labels = [(tr!(lang, receive), format!("\u{2193} {}", n.rx().text(format_rate))), (tr!(lang, send_rate), format!("\u{2191} {}", n.tx().text(format_rate))), (tr!(lang, utilization), link_use_text(n.utilization())), (tr!(lang, link_speed), link)];
                    figure_at(&p, &vpal, Exploded::Network, ix + gw, cy, 200.0, &labels, open);
                }
                cy += ph + 10.0;
                legend_row(&p, &pal, ix + 64.0, cy + 12.0, &[(tr!(lang, receive), c, false), (tr!(lang, send_rate), c, true)], hover.as_deref(), ix + gw);
                cy += 24.0;
                let (below, full) = (pos2(ix, cy + 6.0), iw);
                let iw = if self.caps.proc.network { linked::left_width(full) } else { full };
                let facts = vec![
                    (tr!(lang, receive).to_string(), s.network.rx().text(format_rate)),
                    (tr!(lang, send_rate).to_string(), s.network.tx().text(format_rate)),
                    (tr!(lang, link_speed).to_string(), link_speed_text(s.network.link())),
                    (tr!(lang, utilization).to_string(), link_use_text(s.network.utilization())),
                ];
                cy += dl(&p, &vpal, ix, cy, iw, &facts);
                if self.caps.proc.network {
                    cy = linked::processes(ui, fd, self.device, None, below, full, cy, act);
                }
            }
            Device::Thermal => {
                let c = fd.metric("thermal");
                let src = if s.thermal.sources.is_empty() { words::thermal(lang).to_string() } else { s.thermal.sources.clone() };
                let value = match s.thermal.max_c() {
                    Some(t) => split_unit(&self.temp(t)),
                    None => (NONE_TEXT.to_string(), String::new()),
                };
                // Which reading the headline is: "GPU · WDDM", "CPU · PawnIO", "TZ00 · ACPI zone".
                let hottest = s.thermal.hottest();
                // A held GPU temperature (its last reading) is marked where it is shown (#243, rule 44).
                let side = hottest.as_ref().map(|h| format!("{} \u{b7} {}{}", h.what, words::temperature_source(lang, &h.source), held_mark(lang, h.held))).unwrap_or_default();
                let hd = Head { title: tr!(lang, metric_thermals), sub: src, value, side };
                cy += head(&p, &pal, ix, cy, iw, &hd) + 10.0;
                let lines = [PlotLine::new(&fd.hist.thermal, c, (0.0, THERMAL_MAX_C))];
                let readout = |age: usize| format!("{} \u{b7} {}", pc.ago(age), temp_or_none(at(&fd.hist.thermal, age), |t| self.temp(t)));
                let labels = thermal_axis_labels(self.settings.fahrenheit());
                let (ph, hover) = plot(ui, &pc, "thermal", ix, cy, gw, 200.0, 36.0, &labels, &lines, &readout);
                if let Some(open) = figure {
                    let th = &s.thermal;
                    let zones = th.zones.len();
                    let labels = [
                        (tr!(lang, hottest_now), dash_or(hottest.as_ref().map(|h| format!("{} {}{}", h.what, self.temp(h.c), held_mark(lang, h.held))))),
                        (tr!(lang, peak_since_start), dash_or(self.perf.thermal_peak.as_ref().map(|(t, at)| tr!(lang, peak_at, temperature = self.temp(*t), time = at)))),
                        ("CPU", dash_or(th.cpu.as_ref().map(|(l, c)| format!("{l} {}", self.temp(*c))))),
                        (tr!(lang, zones), dash_or((zones > 0).then(|| tr!(lang, thermal_zones, n = zones as u64)))),
                    ];
                    figure_at(&p, &vpal, Exploded::Thermal, ix + gw, cy, 200.0, &labels, open);
                }
                cy += ph + 10.0;
                legend_row(&p, &pal, ix + 36.0, cy + 12.0, &[(tr!(lang, hottest_sensor), c, false)], hover.as_deref(), ix + gw);
                cy += 30.0;
                let (below, full) = (pos2(ix, cy), iw);
                let iw = linked::left_width(full);
                cy += linked::sensor_charts(ui, fd, &pc, below, iw, &|t| self.temp(t));
                let drives: Vec<&DiskDrive> = s.disk.drives.iter().collect();
                let drive_temps = drive_temp_facts(lang, &drives, true, |t| self.temp(t));
                if fd.taken.thermal.max_c().is_none() && s.thermal.gpu.is_empty() && drive_temps.is_empty() {
                    // Wraps inside the card (the hint is long); more than three lines end in an ellipsis.
                    let hint = tr!(lang, no_temperature, hint = words::thermal_hint(lang));
                    cy += widgets::text_wrapped(&p, pos2(ix, cy), &hint, theme::ui(12.0), theme::status(&pal).warn, iw, 3).height() + 8.0;
                } else {
                    let mut facts = thermal_facts(lang, &s.thermal, |c| self.temp(c));
                    // The drives' own readings are listed too but, like a GPU's hot spot, neither
                    // count toward the hottest figure nor set off the temperature alert: a drive has
                    // limits of its own, which colour its figure.
                    let mut tints = vec![None; facts.len()];
                    for (label, value, level) in drive_temps {
                        facts.push((label, value));
                        tints.push(drive_level_tint(level, &pal));
                    }
                    cy += dl_tinted(&p, &vpal, ix, cy, iw, &facts, &tints);
                }
                cy = linked::processes(ui, fd, self.device, None, below, full, cy, act);
            }
            Device::Docker => {
                let t = self.docker.ui.snap.totals;
                let c = fd.metric("docker");
                let mem_c = fd.metric("memory");
                let snap = &self.docker.ui.snap;
                let host = Some(snap.active.clone()).filter(|h| !h.is_empty());
                let engine = snap.info.as_ref().map(|i| i.server_version.clone()).filter(|v| !v.is_empty());
                let named = |v: &Option<String>| v.clone().unwrap_or_else(|| tr!(lang, not_available).to_string());
                // The printed figures are those of the newest drawn totals (rule 31).
                let (cpu_now, mem_now) = (value_at(&self.perf_docker.totals_cpu, 0), value_at(&self.perf_docker.totals_mem, 0));
                let hd = Head { title: "Docker", sub: tr!(lang, docker_host_engine, host = named(&host), engine = named(&engine)), value: cpu_now.text_unit(|v| format!("{v:.1}"), "% CPU"), side: tr!(lang, containers_running, running = t.running.to_string(), all = t.containers.to_string()) };
                cy += head(&p, &pal, ix, cy, iw, &hd) + 10.0;
                let mem_max = snap.info.as_ref().and_then(|i| i.mem_total().value()).map(|m| m as f32).unwrap_or(graph_map::peak(&self.perf_docker.totals_mem.values, 0.0)).max(1.0);
                let lines = [PlotLine::new(&self.perf_docker.totals_cpu, c, (0.0, 100.0)), PlotLine::new(&self.perf_docker.totals_mem, mem_c, (0.0, mem_max))];
                // Docker totals are placed by when each was taken (#256), on their own clock: the
                // plot does not glide on the sampler's, and its time labels and readout follow it.
                let still = PlotCtx { phase: 0.0, glide: false, clock: self.perf_docker.totals_clock(), old: None, timeline: None, ..pc };
                let readout = |age: usize| {
                    let cpu = value_at(&self.perf_docker.totals_cpu, age).text(|v| format!("{v:.1}%"));
                    let mem = value_at(&self.perf_docker.totals_mem, age).text(|v| format_bytes(v as f64));
                    format!("{} \u{b7} {cpu} \u{b7} {mem}", still.ago(age))
                };
                let (ph, hover) = plot(ui, &still, "docker", ix, cy, gw, 160.0, 36.0, &percent_labels(), &lines, &readout);
                if let Some(open) = figure {
                    let labels = [
                        (tr!(lang, containers), tr!(lang, containers_running, running = t.running.to_string(), all = t.containers.to_string())),
                        (tr!(lang, docker_engine), dash_or(engine)),
                        (tr!(lang, docker_runtime), format!("{} CPU \u{b7} {}", cpu_now.text(|v| format!("{v:.1}%")), mem_now.text(|v| format_bytes(v as f64)))),
                        (tr!(lang, docker_host), dash_or(host)),
                    ];
                    figure_at(&p, &pal, Exploded::Docker, ix + gw, cy, 194.0, &labels, open);
                }
                cy += ph + 10.0;
                let scale = tr!(lang, memory_scale, size = format_bytes(mem_max as f64));
                legend_row(&p, &pal, ix + 36.0, cy + 12.0, &[("CPU", c, false), (scale.as_str(), mem_c, false)], hover.as_deref(), ix + gw);
                cy += 24.0;
                let facts = vec![
                    (tr!(lang, containers).to_string(), format!("{} / {}", t.running, t.containers)),
                    ("CPU".to_string(), cpu_now.text(|v| format!("{v:.1}%"))),
                    (tr!(lang, device_memory).to_string(), mem_now.text(|v| format_bytes(v as f64))),
                    (tr!(lang, net_received).to_string(), t.net_rx().text(format_rate)),
                    (tr!(lang, net_sent).to_string(), t.net_tx().text(format_rate)),
                    (tr!(lang, col_disk_read).to_string(), t.blk_read().text(format_rate)),
                    (tr!(lang, col_disk_write).to_string(), t.blk_write().text(format_rate)),
                ];
                cy += dl(&p, &pal, ix, cy, iw, &facts);
            }
        }
        if let Some((separated, at)) = switch.zip(switch_at.get()) {
            if let Some(a) = view_switch::show(ui, &pal, lang, self.device, separated, at) {
                *act = Some(a);
            }
        }
        cy += 18.0;
        let rect = Rect::from_min_max(pos2(x, y), pos2(x + w, cy));
        p.set(slot, Shape::Vec(vec![Shape::rect_filled(rect, 10.0, pal.card), Shape::rect_stroke(rect, 10.0, Stroke::new(1.0_f32, pal.card_stroke), egui::StrokeKind::Outside)]));
        let mut h = rect.height();
        if self.device == Device::Docker {
            // The container cards sit under the card.
            let cards = self.docker.ui.snap.containers.len();
            let cols = if w >= 720.0 { 3 } else { 2 };
            let content = cards.div_ceil(cols).max(1) as f32 * 120.0;
            let area = Rect::from_min_size(pos2(x, rect.bottom() + GAP), vec2(w, content.min(440.0)));
            self.docker_cards(ui, area, fd);
            h += GAP + area.height();
        }
        h
    }

    // ------------------------------------------------------------------ other resources

    /// The devices other than the selected one as a strip of mini graphs. Returns its height.
    fn other_resources(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, x: f32, y: f32, w: f32, act: &mut Option<Act>) -> f32 {
        let pal = fd.pal;
        let lang = fd.lang;
        let p = ui.painter().clone();
        let others: Vec<Device> = Device::ALL.into_iter().filter(|d| *d != self.device && self.device_listed(*d, fd)).collect();
        if others.is_empty() {
            return 0.0;
        }
        // Label and value share the first line only where the longest pair ("NETWORK" and both
        // rates) fits; in narrower tiles the value gets a line of its own instead of running
        // into the label. The width decides for the whole strip, so the tiles stay alike and the
        // layout does not flip when a value grows by a digit.
        let label_w = others.iter().map(|d| widgets::tracked_width(&p, &d.title(lang).to_uppercase(), theme::ui(11.0), 0.14)).fold(0.0, f32::max);
        let stacked = strip_stacked(w, others.len(), label_w);
        let tile_h = if stacked { 90.0 } else { 80.0 };
        // Tiles that would be too narrow for their values go on further rows (balanced).
        let mut tiles = Vec::new();
        let mut row_y = y;
        for n in strip_rows(w, others.len(), stacked) {
            tiles.extend(kit::tile_strip(&p, Rect::from_min_size(pos2(x, row_y), vec2(w, tile_h)), &pal, n));
            row_y += tile_h + 8.0;
        }
        let strip_h = row_y - 8.0 - y;
        for (d, t) in others.iter().zip(tiles) {
            let resp = ui.interact(t, ui.scope_id().with(("other", d.key())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                p.rect_filled(t, 0.0, pal.raise(0.03));
            }
            let view = self.dev_view(*d, fd);
            let ink = if *d == Device::Docker { pal.text } else { fd.value_pal().text };
            widgets::tracked_text(&p, pos2(t.left() + 14.0, t.top() + 10.0), Align2::LEFT_TOP, &d.title(lang).to_uppercase(), theme::ui(11.0), pal.text_faint, 0.14);
            let spark = if stacked {
                widgets::text_fit(&p, pos2(t.left() + 14.0, t.top() + 27.0), Align2::LEFT_TOP, &view.value, theme::mono(12.0), ink, t.width() - 28.0);
                Rect::from_min_size(pos2(t.left() + 14.0, t.top() + 46.0), vec2(t.width() - 28.0, 34.0))
            } else {
                widgets::text_fit(&p, pos2(t.right() - 14.0, t.top() + 9.0), Align2::RIGHT_TOP, &view.value, theme::mono(12.0), ink, t.width() * 0.6);
                Rect::from_min_size(pos2(t.left() + 14.0, t.top() + 28.0), vec2(t.width() - 28.0, 40.0))
            };
            if *d == Device::Docker {
                widgets::sparkline_unsynced(&p, spark, &view.lines, 0.12, self.perf_docker.totals_clock());
            } else {
                widgets::sparkline_timed(&p, spark, &view.lines, 0.12, view.dashed_second, fd.hist.sample_clock());
            }
            if resp.clicked() {
                *act = Some(Act::Device(*d));
            }
        }
        strip_h
    }

    // ------------------------------------------------------------------ CPU: processors and consumers

    /// "Logical processors" and "Top CPU consumers" side by side. Returns the height.
    #[allow(clippy::too_many_arguments)]
    fn cpu_bottom(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, x: f32, y: f32, w: f32, groups: &[AppGroup], act: &mut Option<Act>) -> f32 {
        let pal = fd.pal;
        let lang = fd.lang;
        let p = ui.painter().clone();
        let s = fd.snap;
        let iv = self.interval();
        let wide = w >= 760.0;
        let (lw, rw) = if wide { ((w - GAP) * 0.6, (w - GAP) * 0.4) } else { (w, w) };

        // Facts under the cores.
        let facts: Vec<(String, String)> = [
            // The current clock only: without a live one a dash, and the base clock under its own
            // name below (#243, rule 38).
            self.caps.clocks.then(|| (tr!(lang, cpu_speed).to_string(), s.cpu.clock().text(ghz))),
            self.caps.thermal.then(|| (tr!(lang, cpu_temp).to_string(), s.thermal.cpu.as_ref().map(|c| c.1).or_else(|| s.thermal.board_max_c()).map(|t| self.temp(t)).unwrap_or_else(|| NONE_TEXT.into()))),
            // No counts in the placeholder before the first sample: "\u{2014}", never 0 (#243, rule 51).
            Some((tr!(lang, nav_processes).to_string(), Reading::measured(s.process_count).text(|n| n.to_string()))),
            Some((tr!(lang, col_threads).to_string(), Reading::measured(s.thread_count).text(|n| n.to_string()))),
            fd.taken.handle_count.is_some().then(|| (words::handles(lang).to_string(), Reading::measured(s.handle_count).text(|h| h.to_string()))),
            Some((tr!(lang, up_time).to_string(), s.uptime.map_or_else(|| NONE_TEXT.to_string(), super::fmt_hms))),
        ]
        .into_iter()
        .flatten()
        .collect();
        let c_w = lw - 44.0;
        let n = fd.hist.per_core.len();
        let show_cores = self.cpus_expanded() && n > 0;
        let cols = (((c_w + 6.0) / (96.0 + 6.0)).floor() as usize).clamp(1, n.max(1));
        let rows = n.div_ceil(cols);
        let cells_h = if show_cores { rows as f32 * 56.0 + (rows.max(1) - 1) as f32 * 6.0 + 14.0 } else { 0.0 };
        let dl_cols = dl_layout(&p, c_w, &facts);
        let dl_h = 14.0 + facts.len().div_ceil(dl_cols) as f32 * 48.0 - 12.0;
        let left_h = 40.0 + cells_h + dl_h + 18.0;

        // The busiest apps, already in the calm order of `Steady`.
        let mut order: Vec<&AppGroup> = groups.iter().collect();
        order.truncate(5);
        let right_natural = 40.0 + order.len().max(1) as f32 * 32.0 + 14.0 + 18.0 + 18.0;
        let h = if wide { left_h.max(right_natural) } else { left_h };

        let left = Rect::from_min_size(pos2(x, y), vec2(lw, h));
        // What a core's sparkline (the cell less its 1 px inset) shows of the history.
        let spark_w = (c_w - 6.0 * (cols - 1) as f32) / cols as f32 - 2.0;
        let span = span_text(lang, fd.hist.per_core.first().map_or(samples_secs(0, iv), |s| widgets::spark_secs(spark_w, s, fd.hist.sample_clock(), iv)));
        let c = kit::section_card(&p, left, &pal, &tr!(lang, processors_span, span = span), "");
        // View toggle and fold button at the right of the heading.
        let mut tx = left.right() - 22.0;
        let fold = Rect::from_center_size(pos2(tx - 10.0, left.top() + 25.0), vec2(24.0, 24.0));
        let fr = ui.interact(fold, ui.scope_id().with("cores-fold"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if self.cpus_expanded() { tr!(lang, cores_hide) } else { tr!(lang, cores_show) });
        if fr.hovered() {
            p.rect_filled(fold, 4.0, pal.raise(0.06));
        }
        widgets::draw_icon(&p, Rect::from_center_size(fold.center(), vec2(12.0, 12.0)), if self.cpus_expanded() { Icon::ChevronDown } else { Icon::ChevronRight }, pal.text_faint);
        if fr.clicked() {
            *act = Some(Act::Cores(!self.cpus_expanded()));
        }
        tx = fold.left() - 8.0;
        if show_cores {
            let labels = [(tr!(lang, cores_graphs), CoreView::Graphs), (tr!(lang, cores_heatmap), CoreView::Heatmap)];
            for (label, view) in labels.iter().rev() {
                let tw = widgets::text_width(&p, label, theme::mono(11.0)) + 16.0;
                let r = Rect::from_min_size(pos2(tx - tw, left.top() + 13.0), vec2(tw, 24.0));
                let resp = ui.interact(r, ui.scope_id().with(("core-view", *view as u8)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let on = self.perf.core_view == *view;
                if on {
                    p.rect_filled(r, 3.0, pal.raise(0.12));
                } else if resp.hovered() {
                    p.rect_filled(r, 3.0, pal.raise(0.05));
                }
                p.text(r.center(), Align2::CENTER_CENTER, label, theme::mono(11.0), if on { pal.text } else { pal.text_faint });
                if resp.clicked() {
                    *act = Some(Act::View(*view));
                }
                tx = r.left() - 2.0;
            }
        }
        let mut cy = c.top();
        let timeline = linked::Timeline::new(fd.hist, Device::Cpu);
        let picked = timeline.current(ui);
        if show_cores {
            let cw = (c.width() - 6.0 * (cols - 1) as f32) / cols as f32;
            for (i, series) in fd.hist.per_core.iter().enumerate() {
                let (col, row) = (i % cols, i / cols);
                let cell = Rect::from_min_size(pos2(c.left() + col as f32 * (cw + 6.0), cy + row as f32 * 62.0), vec2(cw, 56.0));
                let pct = picked.map_or_else(|| fd.smooth.core_share(i), |s| value_at(series, s.age));
                let f = (pct.bar() / 100.0).clamp(0.0, 1.0);
                match self.perf.core_view {
                    CoreView::Graphs => {
                        p.rect_filled(cell, 4.0, pal.well());
                        let trace = Rect::from_min_max(pos2(cell.left() + 1.0, cell.top() + 18.0), cell.max - vec2(1.0, 1.0));
                        linked::spark_chart(ui, fd, Some(timeline), ui.scope_id().with(("core", i)), trace, (series, pal.accent, (0.0, 100.0)), 0.2);
                        p.rect_stroke(cell, 4.0, Stroke::new(1.0_f32, pal.row_rule()), egui::StrokeKind::Outside);
                        p.text(cell.left_top() + vec2(6.0, 5.0), Align2::LEFT_TOP, i.to_string(), theme::mono(10.0), pal.text_faint);
                        p.text(cell.right_top() + vec2(-6.0, 4.0), Align2::RIGHT_TOP, pct.text(pct0), theme::mono(11.0), fd.value_pal().text_dim);
                    }
                    CoreView::Heatmap => {
                        // An old share (rule 258) is a weaker colour under faint text.
                        let f = if fd.age.is_old() { f * 0.3 } else { f };
                        p.rect_filled(cell, 4.0, mix(pal.well(), pal.accent, f));
                        p.rect_stroke(cell, 4.0, Stroke::new(1.0_f32, pal.row_rule()), egui::StrokeKind::Outside);
                        let ink = if f > 0.55 { pal.body } else { fd.value_pal().text };
                        p.text(cell.center(), Align2::CENTER_CENTER, pct.text(pct0), theme::mono(11.0), ink);
                    }
                }
            }
            cy += cells_h;
        }
        dl(&p, &fd.value_pal(), c.left(), cy, c.width(), &facts);

        // Top CPU consumers.
        let right = if wide { Rect::from_min_size(pos2(x + lw + GAP, y), vec2(rw, h)) } else { Rect::from_min_size(pos2(x, y + h + GAP), vec2(rw, right_natural)) };
        if let Some(s) = picked {
            // The processes of the selected sample in place of the apps of the last minute.
            let area = kit::section_card(&p, right, &pal, tr!(lang, linked_cpu), linked::picked_text(fd, picked));
            let rows = fd.hist.linked.rankings_at(s.age).and_then(|r| r.cpu.as_ref());
            let none = if rows.is_some() { tr!(lang, linked_none) } else { tr!(lang, linked_not_recorded) };
            linked::ranked_rows(ui, fd, area, "cpu", rows, none, 20.0, &|v| cpu_text(v as f32), act);
            return if wide { h } else { h + GAP + right_natural };
        }
        let cap = self.spark_cap();
        let clock = self.perf.top_times.clock();
        let samples = self.perf.top_spark.values().map(|s| s.values.len()).max().unwrap_or(0);
        let tc = kit::section_card(&p, right, &pal, &tr!(lang, top_cpu_span, span = span_text(lang, top_secs(samples, cap, clock, iv))), "");
        let hi = order.iter().filter_map(|g| self.perf.top_spark.get(&g.key)).map(|s| s.max()).fold(5.0_f32, f32::max);
        for (i, g) in order.iter().enumerate() {
            let ry = tc.top() + i as f32 * 32.0;
            let row = Rect::from_min_size(pos2(tc.left(), ry), vec2(tc.width(), 32.0));
            let resp = ui.interact(row, ui.scope_id().with(("top-cpu", &g.key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                p.rect_filled(row.shrink2(vec2(-6.0, 1.0)), 4.0, pal.raise(0.04));
            }
            let cy = row.center().y;
            let pct_w = 52.0;
            let spark = Rect::from_min_size(pos2(row.right() - pct_w - 12.0 - 84.0, cy - 10.0), vec2(84.0, 20.0));
            let mut name_w = spark.left() - row.left() - 12.0;
            if g.system {
                let bw = widgets::badge_width(&p, crate::process::os_badge());
                name_w -= bw + 8.0;
                let nr = widgets::text_fit(&p, pos2(row.left(), cy), Align2::LEFT_CENTER, &g.name, theme::ui(13.0), pal.text_table(), name_w);
                widgets::badge(&p, pos2(nr.right() + 8.0, cy), crate::process::os_badge(), &pal);
            } else {
                widgets::text_fit(&p, pos2(row.left(), cy), Align2::LEFT_CENTER, &g.name, theme::ui(13.0), pal.text_table(), name_w);
            }
            if let Some(series) = self.perf.top_spark.get(&g.key) {
                spark_fixed(&p, spark, series, pal.accent, (0.0, hi), cap, 0.0, self.settings.graphs.smooth_curves, clock);
            }
            p.text(pos2(row.right(), cy), Align2::RIGHT_CENTER, g.cpu.text(|c| cpu_text(c as f32)), theme::mono(12.0), pal.text_table());
            if resp.clicked() {
                if let Some(r) = fd.rows.get(g.top) {
                    *act = Some(Act::Select(r.pid, r.create_time));
                }
            }
        }
        if order.is_empty() {
            kit::empty_state(&p, tc, &pal, if fd.snap.seq == 0 { tr!(lang, reading_processes) } else { tr!(lang, consumers_none) });
        }
        let st = theme::status(&pal);
        let link = p.text(pos2(tc.left(), right.bottom() - 18.0 - 18.0), Align2::LEFT_TOP, tr!(lang, sort_by_cpu), theme::ui(13.0), st.info);
        let lr = ui.interact(link.expand(4.0), ui.scope_id().with("sort-cpu"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if lr.hovered() {
            p.text(link.left_top(), Align2::LEFT_TOP, tr!(lang, sort_by_cpu), theme::ui(13.0), lighten(st.info, 0.25));
        }
        if lr.clicked() {
            *act = Some(Act::SortCpu);
        }
        if wide {
            h
        } else {
            h + GAP + right_natural
        }
    }

    /// The CPU facts the graph cards leave out. Returns the height.
    fn cpu_facts(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, x: f32, y: f32, w: f32) -> f32 {
        let pal = fd.pal;
        let lang = fd.lang;
        let p = ui.painter().clone();
        let s = fd.snap;
        // Until the details are read (and for a figure the system does not give), each is the
        // dash: no CPU has 0 cores or 0 logical processors (#243, rule 50). A cache level the
        // system lists none of says so ("None", #313: `cache_text`).
        let loaded = self.pro.cpu_details.is_some();
        let det = self.pro.cpu_details.clone().unwrap_or_default();
        let yes_no = |b: Option<bool>| b.map(|v| if v { tr!(lang, yes) } else { tr!(lang, no) }.to_string()).unwrap_or_else(|| NONE_TEXT.into());
        let count = |n: u64| if n == 0 { NONE_TEXT.to_string() } else { n.to_string() };
        let plan = self.pro.power.ok().map(|i| i.scheme_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| NONE_TEXT.into());
        let speed = |m: Option<u32>| Reading::measured(m).text(ghz);
        // The base and boost clocks are facts of their own: shown where known even without a live
        // clock (an Intel Mac), the fastest core only with one (#243, rule 38).
        let clocks = [
            (self.caps.clocks || s.cpu.base_mhz.is_some()).then(|| (tr!(lang, base_speed), speed(s.cpu.base_mhz), false)),
            (self.caps.clocks || s.cpu.boost_mhz.is_some()).then(|| (tr!(lang, boost_speed), speed(s.cpu.boost_mhz), false)),
            // The last: a figure of the sample.
            self.caps.clocks.then(|| (tr!(lang, fastest_core), s.cpu.fastest_core().text(ghz), true)),
        ];
        // What the system reports about the CPU being held back (#220), only where it reports it: by the sample as taken, so that a
        // line does not go away when that is too old to show. Windows gives the maximum as the frequency limit where there is none.
        let taken = &fd.taken.cpu;
        let limits = taken.limit.iter().flat_map(|l| super::power_page::limit::raw(lang, l)).map(|(name, value)| (name, if s.cpu.limit.is_some() { value } else { NONE_TEXT.into() }, true));
        let limited = taken.mhz_limit.zip(taken.max_mhz).is_some_and(|(l, max)| l > 0 && l < max);
        let held = limits.chain(limited.then(|| (tr!(lang, frequency_limit), speed(s.cpu.mhz_limit), true)));
        let items: Vec<(String, String, bool, Option<Color32>)> = clocks
            .into_iter()
            .flatten()
            .chain(held)
            .chain([(tr!(lang, kernel_time), s.cpu.kernel().text(|v| format!("{v:.1}%")), true)])
            .chain([
            (words::power_plan(lang), plan),
            (tr!(lang, sockets_title), count(det.sockets as u64)),
            (tr!(lang, physical_cores), count(det.cores as u64)),
            (tr!(lang, logical_processors), count(s.cpu.logical_count as u64)),
            (tr!(lang, virtual_machine), yes_no(loaded.then_some(det.virtual_machine))),
            (tr!(lang, virtualization), det.virtualization.map(|v| if v { tr!(lang, enabled) } else { tr!(lang, disabled) }.to_string()).unwrap_or_else(|| NONE_TEXT.into())),
            (tr!(lang, l1_cache), cache_text(lang, det.l1)),
            (tr!(lang, l2_cache), cache_text(lang, det.l2)),
            (tr!(lang, l3_cache), cache_text(lang, det.l3)),
        ].map(|(k, v)| (k, v, false)))
        // Fast Startup is a Windows setting; other OSes report None and get no row.
        .chain((cfg!(windows) || det.fast_startup.is_some()).then(|| (tr!(lang, fast_startup), yes_no(det.fast_startup), false)))
        // The figures of the sample are faint while it is old (rule 258).
        .map(|(k, v, sampled)| (k.to_string(), v, false, (sampled && fd.age.is_old()).then_some(pal.text_faint)))
        .collect();
        let cols = if w >= 900.0 { 3 } else if w >= 560.0 { 2 } else { 1 };
        let per = items.len().div_ceil(cols);
        let h = 40.0 + per as f32 * 24.0 + 18.0;
        let rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
        let c = kit::section_card(&p, rect, &pal, tr!(lang, cpu_details), "");
        let cw = (c.width() - 24.0 * (cols - 1) as f32) / cols as f32;
        // As wide as the English names need, or as the longest name of the language.
        let label_w = items.iter().map(|(k, ..)| widgets::text_width(&p, k, theme::ui(13.0)).ceil() + 9.0).fold(130.0, f32::max);
        for (i, chunk) in items.chunks(per).enumerate() {
            kit::kv_grid(&p, Rect::from_min_size(pos2(c.left() + i as f32 * (cw + 24.0), c.top()), vec2(cw, c.height())), &pal, chunk, label_w, 24.0);
        }
        h
    }

    // ------------------------------------------------------------------ Docker containers

    /// Scrollable grid of container cards: name, state, CPU and memory, and a CPU graph for
    /// containers with a series. Containers without one (not running) come last, dimmed.
    fn docker_cards(&self, ui: &mut egui::Ui, area: Rect, fd: &FrameData<'_>) {
        let pal = fd.pal;
        let lang = fd.lang;
        let blue = fd.metric("docker");
        let snap = &self.docker.ui.snap;
        let mut cards: Vec<(&Container, Option<SeriesAt<'_>>)> = snap
            .containers
            .iter()
            .map(|c| (c, self.perf_docker.per_container.iter().find(|(id, _, _)| *id == c.id).map(|(_, s, t)| (s, t))))
            .collect();
        cards.sort_by_key(|(_, s)| s.is_none());
        if cards.is_empty() {
            ui.painter().text(area.left_top() + vec2(0.0, 8.0), Align2::LEFT_TOP, tr!(lang, no_containers), theme::ui(12.0), pal.text_dim);
            return;
        }
        let cols = if area.width() >= 720.0 { 3 } else { 2 };
        let (gap, ch) = (10.0, 110.0);
        let cw = (area.width() - gap * (cols as f32 - 1.0)) / cols as f32;
        let content_h = cards.len().div_ceil(cols) as f32 * (ch + gap) - gap;
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            egui::ScrollArea::vertical().id_salt("docker-cards").auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
                let (content, _) = ui.allocate_exact_size(vec2(area.width(), content_h), Sense::hover());
                let p = ui.painter().clone();
                for (i, (c, series)) in cards.iter().enumerate() {
                    let (col, row) = (i % cols, i / cols);
                    let r = Rect::from_min_size(pos2(content.left() + col as f32 * (cw + gap), content.top() + row as f32 * (ch + gap)), vec2(cw, ch));
                    let running = c.state.is_running();
                    if running {
                        widgets::tinted_card(&p, r, &pal, blue);
                    } else {
                        widgets::card(&p, r, &pal);
                    }
                    let name_color = if running { pal.text } else { pal.text_dim };
                    widgets::text_fit(&p, pos2(r.left() + 12.0, r.top() + 16.0), Align2::LEFT_CENTER, &c.name, theme::semibold(13.0), name_color, cw - 110.0);
                    p.text(pos2(r.right() - 12.0, r.top() + 16.0), Align2::RIGHT_CENTER, words::container_state(lang, c.state), theme::ui(11.5), if running { blue } else { pal.text_dim });
                    let line = match snap.stats_last.get(&c.id) {
                        Some(s) if running => tr!(lang, container_use, cpu = s.cpu().text(|v| format!("{v:.1}%")), memory = s.mem_used().text(|v| format_bytes(v as f64))),
                        _ => c.status.clone(),
                    };
                    widgets::text_fit(&p, pos2(r.left() + 12.0, r.top() + 38.0), Align2::LEFT_CENTER, &line, theme::mono(11.0), pal.text_faint, cw - 24.0);
                    if let (true, Some((s, times))) = (running, *series) {
                        let gr = Rect::from_min_max(pos2(r.left() + 12.0, r.top() + 54.0), pos2(r.right() - 12.0, r.bottom() - 12.0));
                        widgets::sparkline_unsynced(&p, gr, &[(s, blue, (0.0, 100.0))], 0.12, Clock::new(times, crate::docker::backend::STATS_STEP));
                    }
                }
            });
        });
    }
}

/// Title row: name and facts at the left, the big value at the right. Returns its height.
fn head(p: &egui::Painter, pal: &Palette, x: f32, y: f32, w: f32, h: &Head<'_>, age: (Lang, Age)) -> f32 {
    head_with(p, pal, x, y, w, h, age, None).0
}

/// [`head`], with room for the [`view_switch`] when `switch` is given: the longest text the card
/// shows beside its value. Returns the height, and where the switch goes. The value of an old sample
/// is faint, with its age below it in the space before the graph (rule 258).
#[allow(clippy::too_many_arguments)]
fn head_with(p: &egui::Painter, pal: &Palette, x: f32, y: f32, w: f32, h: &Head<'_>, (lang, age): (Lang, Age), switch: Option<&str>) -> (f32, Option<Rect>) {
    let (num, unit) = &h.value;
    let right = x + w;
    let mut edge = right;
    if !h.side.is_empty() {
        let r = p.text(pos2(right, y + 36.0), Align2::RIGHT_BOTTOM, &h.side, theme::mono(12.0), pal.text_faint);
        edge = r.left() - 10.0;
    }
    if !unit.is_empty() {
        let r = p.text(pos2(edge, y + 35.0), Align2::RIGHT_BOTTOM, unit, theme::ui(20.0), pal.text_faint);
        edge = r.left() - 2.0;
    }
    let n = p.text(pos2(edge, y + 41.0), Align2::RIGHT_BOTTOM, num, theme::light(40.0), if age.is_old() { pal.text_faint } else { pal.text });
    if let Some(mark) = age.mark(lang) {
        p.text(pos2(right, y + 42.0), Align2::RIGHT_TOP, mark, theme::mono(11.0), pal.text_faint);
    }
    let placed = switch.map(|widest| view_switch::place(p, x, y, w, n.left(), h, (lang, widest)));
    let text_w = view_switch::title_width(x, y, n.left(), placed.map(|s| s.0));
    widgets::text_fit(p, pos2(x, y), Align2::LEFT_TOP, h.title, theme::light(20.0), pal.text, text_w);
    widgets::text_fit(p, pos2(x, y + 28.0), Align2::LEFT_TOP, &h.sub, theme::ui(12.0), pal.text_faint, text_w);
    (placed.map_or(48.0, |s| s.1), placed.map(|s| s.0))
}

/// How a [`plot`] is set up.
struct PlotCtx<'a> {
    lang: Lang,
    pal: &'a Palette,
    /// The samples its charts share a selected one of; `None` for a chart on its own.
    timeline: Option<linked::Timeline>,
    /// Smooth the curves (`graphs.smoothCurves`).
    smooth: bool,
    /// Glow of the traces (the appearance bloom, 0 = none).
    bloom: f32,
    /// History compression: the regions and the px per update of the live part
    /// (`graphs.compressedTime`, `historyMultiplier`, `pixelsPerUpdate`); 1 region fits the whole
    /// history across the width.
    regions: u32,
    px_per_update: f32,
    /// The update interval, for the time labels of lines without a `clock`.
    interval: Option<Duration>,
    /// The newest sample scrolls in over the update interval (`FrameData::phase`, `glide`).
    phase: f32,
    glide: bool,
    /// When the samples were taken, for lines of the system history (#201): positions, time
    /// labels and the hover readout follow the real times. `None` for other series.
    clock: Option<Clock<'a>>,
    /// Seconds since the newest sample once it is old (rule 258), for a graph that does not glide.
    old: Option<f32>,
}

impl PlotCtx<'_> {
    /// "-m:ss" for the sample `age` samples back from the newest: by its time where the clock has
    /// it, else by the update interval. Counted from now once the newest one is too old to stand
    /// for it (rules 245 and 258).
    fn ago(&self, age: usize) -> String {
        let late = self.late().or(self.old).unwrap_or(0.0);
        match self.clock {
            Some(c) => ago_secs(c.secs(age) as f32 + late),
            None => ago(self.interval, age),
        }
    }

    /// [`graph_map::edge_empty`] of a plot that glides on the clock of its samples.
    fn late(&self) -> Option<f32> {
        self.clock.filter(|_| self.glide).and_then(|c| graph_map::edge_empty(self.phase, c.step()))
    }
}

/// A history graph with y labels, time labels and a readout on hover. `gutter` is the width
/// of the y labels. Returns the height used and the hover readout.
#[allow(clippy::too_many_arguments)]
fn plot(ui: &mut egui::Ui, cx: &PlotCtx<'_>, id: &str, x: f32, y: f32, w: f32, h: f32, gutter: f32, ylabels: &[String; 5], lines: &[PlotLine<'_>], readout: &dyn Fn(usize) -> String) -> (f32, Option<String>) {
    let pal = cx.pal;
    let p = ui.painter().clone();
    let gr = Rect::from_min_size(pos2(x + gutter, y), vec2((w - gutter).max(40.0), h));
    for (i, label) in ylabels.iter().enumerate() {
        let ly = gr.top() + gr.height() * i as f32 / 4.0;
        p.text(pos2(gr.left() - 8.0, ly), Align2::RIGHT_CENTER, label, theme::mono(10.0), pal.text_faint);
        let ly = (ly.round() + 0.5).clamp(gr.top(), gr.bottom());
        p.line_segment([pos2(gr.left(), ly), pos2(gr.right(), ly)], Stroke::new(1.0_f32, pal.grid));
    }
    let cap = lines.first().map_or(2, |l| l.series.capacity).max(2);
    // Uniform time fits the whole history across the width; compressed time keeps the configured
    // px per update in the live part and squeezes the older history into the rest.
    let (regions, ppu) = if cx.regions > 1 { (cx.regions, cx.px_per_update) } else { (1, gr.width() / (cap - 1) as f32) };
    let ppu = ppu.max(widgets::MIN_PX_PER_UPDATE);
    let axis = widgets::TimeAxis::new(gr.right(), gr.width(), ppu, regions);
    for (i, l) in lines.iter().enumerate() {
        let color = widgets::trace_color(i, l.color);
        let mut g = Graph::new(vec![GraphLine { series: l.series, color, range: l.range }]);
        g.regions = regions;
        g.px_per_update = ppu;
        g.bloom = cx.bloom;
        g.smooth = cx.smooth;
        g.line_width = l.width;
        g.fill = l.fill;
        g.dashed = l.dashed;
        g.phase = cx.phase;
        g.glide = cx.glide;
        g.clock = cx.clock;
        draw_graph(&p, gr, &g);
    }
    // The clock places the lines it covers by time; the first line decides for labels and hover.
    let n = lines.first().map_or(0, |l| l.series.values.len());
    let clock = cx.clock.filter(|c| c.covers(n));
    // Time labels: x is time, in updates of the clock's step (or of the update interval).
    let label_y = gr.bottom() + 6.0;
    if let Some(step) = clock.map(|c| c.step()).or_else(|| cx.interval.map(|iv| iv.as_secs_f32())) {
        for i in 0..6 {
            let secs = (axis.age_at(gr.width() * (5 - i) as f32 / 5.0) * step).round() as u64;
            let text = if i == 5 { tr!(cx.lang, axis_now).to_string() } else { format!("\u{2212}{}:{:02}", secs / 60, secs % 60) };
            let lx = gr.left() + gr.width() * i as f32 / 5.0;
            let anchor = match i {
                0 => Align2::LEFT_TOP,
                5 => Align2::RIGHT_TOP,
                _ => Align2::CENTER_TOP,
            };
            p.text(pos2(lx, label_y), anchor, text, theme::mono(10.0), pal.text_faint);
        }
    }
    // Cursor.
    let chart = ui.scope_id().with(("plot", id));
    // Only hovers, so a right-click still opens the menu of the card behind it.
    let resp = ui.interact(gr, chart, Sense::hover());
    let (pointer, clicked) = linked::pointer_on(ui, &resp);
    let pointer = pointer.filter(|_| !lines.is_empty());
    // The sample whose point is nearest the pointer, where draw_graph put it this frame
    // (shifted by the glide; by time, or one update apart).
    let at = graph_map::Placement { clock, axis, offset: graph_map::glide_offset(cx.phase, cx.glide, n) };
    // Updates from the newest sample to the pointer, where the edge is empty (rule 245).
    let beyond = pointer.map_or(0.0, |pos| at.offset - axis.age_at(gr.right() - pos.x));
    let edge = cx.late().zip(clock).filter(|_| n >= 2 && beyond > 0.5);
    let hit = pointer.filter(|_| edge.is_none()).and_then(|pos| graph_map::hover(&at, n, pos.x)).map(|h| h.age);
    let picked = match cx.timeline {
        Some(t) => t.select(ui, chart, gr, hit, clicked),
        None => hit.map(|age| linked::Picked { age, pinned: false }),
    };
    let mut text = None;
    if let Some(s) = picked {
        let x = axis.x_of(clock.map_or(s.age as f32, |c| c.age(s.age)) + at.offset).min(gr.right());
        let points: Vec<_> = lines.iter().map(|l| (l.series, l.color, l.range)).collect();
        linked::cursor(&p, pal, gr, x, s.age, &points);
        let hint = match (cx.timeline, s.pinned) {
            (None, _) => String::new(),
            (_, true) => format!(" \u{b7} {}", tr!(cx.lang, linked_let_go)),
            (_, false) => format!(" \u{b7} {}", tr!(cx.lang, linked_hold)),
        };
        text = Some(readout(s.age) + &hint);
    } else if let (Some((late, c)), Some(pos)) = (edge, pointer) {
        p.line_segment([pos2(pos.x, gr.top()), pos2(pos.x, gr.bottom())], Stroke::new(1.0_f32, pal.raise(0.3)));
        text = Some(format!("{} \u{b7} {}", ago_secs(late - beyond * c.step()), NONE_TEXT));
    }
    (h + 6.0 + 14.0, text)
}

/// Legend of the plot's lines at the left and the hover readout at the right.
#[allow(clippy::too_many_arguments)]
fn legend_row(p: &egui::Painter, pal: &Palette, x: f32, cy: f32, items: &[(&str, Color32, bool)], readout: Option<&str>, right: f32) {
    // The readout box, if any; legend items it would cover give way while it shows.
    let boxed = readout.map(|t| {
        let w = widgets::text_width(p, t, theme::mono(12.0)) + 16.0;
        (t, Rect::from_min_size(pos2(right - w, cy - 12.0), vec2(w, 24.0)))
    });
    let mut lx = x;
    for (label, color, dashed) in items {
        if boxed.is_some_and(|(_, r)| lx + 22.0 + widgets::text_width(p, label, theme::ui(12.0)) > r.left() - 12.0) {
            break;
        }
        let a = pos2(lx, cy);
        let b = pos2(lx + 14.0, cy);
        if *dashed {
            p.extend(Shape::dashed_line(&[a, b], Stroke::new(2.0_f32, *color), 3.0, 2.0));
        } else {
            p.line_segment([a, b], Stroke::new(2.0_f32, *color));
        }
        let r = p.text(pos2(lx + 22.0, cy), Align2::LEFT_CENTER, label, theme::ui(12.0), pal.text_dim);
        lx = r.right() + 18.0;
    }
    if let Some((t, r)) = boxed {
        p.rect_filled(r, 4.0, pal.raise(0.06));
        p.rect_stroke(r, 4.0, Stroke::new(1.0_f32, pal.raise(0.08)), egui::StrokeKind::Outside);
        p.text(r.center(), Align2::CENTER_CENTER, t, theme::mono(12.0), pal.text);
    }
}

/// Columns of a [`dl`] `w` px wide: as many as keep every column at least 100 px and as wide as
/// the widest fact (`fact_ws`, heading or value), so no heading runs into the next and no value
/// is cut off.
fn dl_columns(w: f32, fact_ws: &[f32]) -> usize {
    let min_col = fact_ws.iter().copied().fold(100.0_f32, f32::max).ceil();
    (((w + 12.0) / (min_col + 12.0)).floor() as usize).clamp(1, fact_ws.len().max(1))
}

/// The number of columns [`dl`] lays `items` out in, `w` wide. The facts stay in their place while
/// a figure changes: every digit is measured as the same one, and in "used / total" the used part
/// gets at least the room of the total, also when it is a dash.
fn dl_layout(p: &egui::Painter, w: f32, items: &[(String, String)]) -> usize {
    let value_w = |v: &str| widgets::text_width(p, &v.replace(|c: char| c.is_ascii_digit(), "0"), theme::light(17.0));
    let fact_w = |(k, v): &(String, String)| {
        let heading = widgets::tracked_width(p, &k.to_uppercase(), theme::ui(11.0), 0.12);
        let full = v.split_once(" / ").map_or(0.0, |(_, total)| value_w(&format!("{total} / {total}")));
        heading.max(value_w(v)).max(full)
    };
    let fact_ws: Vec<f32> = items.iter().map(fact_w).collect();
    dl_columns(w, &fact_ws)
}

/// Where [`dl`] at (`x`, `y`), `w` wide in `cols` columns, puts fact `i`: its heading and value.
fn dl_cell(x: f32, y: f32, w: f32, cols: usize, i: usize) -> Rect {
    let cw = (w - 12.0 * (cols - 1) as f32) / cols as f32;
    let (c, r) = (i % cols, i / cols);
    Rect::from_min_size(pos2(x + c as f32 * (cw + 12.0), y + 14.0 + r as f32 * 48.0), vec2(cw, 36.0))
}

/// Label / value facts in auto-fitting columns under a hairline. Returns the height used.
fn dl(p: &egui::Painter, pal: &Palette, x: f32, y: f32, w: f32, items: &[(String, String)]) -> f32 {
    dl_tinted(p, pal, x, y, w, items, &[])
}

/// [`dl`] with the value of item `i` drawn in `tints[i]` where that is set (a warning).
fn dl_tinted(p: &egui::Painter, pal: &Palette, x: f32, y: f32, w: f32, items: &[(String, String)], tints: &[Option<Color32>]) -> f32 {
    p.line_segment([pos2(x, y + 0.5), pos2(x + w, y + 0.5)], Stroke::new(1.0_f32, pal.row_rule()));
    let cols = dl_layout(p, w, items);
    for (i, (k, v)) in items.iter().enumerate() {
        let cell = dl_cell(x, y, w, cols, i);
        widgets::tracked_text(p, cell.min, Align2::LEFT_TOP, &k.to_uppercase(), theme::ui(11.0), pal.text_faint, 0.12);
        let color = tints.get(i).copied().flatten().unwrap_or(pal.text);
        widgets::text_fit(p, cell.min + vec2(0.0, 15.0), Align2::LEFT_TOP, v, theme::light(17.0), color, cell.width());
    }
    let rows = items.len().div_ceil(cols).max(1);
    14.0 + rows as f32 * 48.0 - 12.0
}

/// A sparkline that keeps the time scale of a history of `cap` samples: a shorter series
/// fills only the right part. With `clock` the samples sit by their time (#208).
#[allow(clippy::too_many_arguments)]
fn spark_fixed(p: &egui::Painter, rect: Rect, s: &Series, color: Color32, range: (f32, f32), cap: usize, fill: f32, smooth: bool, clock: Option<Clock<'_>>) {
    if s.values.len() < 2 {
        return;
    }
    let mut g = Graph::new(vec![GraphLine { series: s, color: widgets::trace_color(0, color), range }]);
    g.regions = 1;
    g.px_per_update = rect.width() / cap.saturating_sub(1).max(1) as f32;
    g.bloom = 0.0;
    g.smooth = smooth;
    g.line_width = 1.4;
    g.fill = fill;
    (g.phase, g.glide) = widgets::spark_glide();
    g.clock = clock;
    draw_graph(p, rect, &g);
}

/// Value `age` samples ago (0 = newest).
fn at(s: &Series, age: usize) -> f32 {
    s.values.len().checked_sub(1 + age).and_then(|i| s.values.get(i)).copied().unwrap_or(0.0)
}

/// A CPU share `age` updates old as the hover readout writes it: "\u{2014}" for a sample without
/// one (NaN in the history, #243) or one the series does not have.
fn share_at(s: &Series, age: usize) -> String {
    value_at(s, age).text(pct0)
}

/// A rate `age` updates old as the hover readout writes it, "\u{2014}" for a sample without one
/// (the first one, counters that could not be read; #243, rule 39).
fn rate_at(s: &Series, age: usize) -> String {
    value_at(s, age).text(|v| format_rate(v as f64))
}

/// The value `age` updates old, no reading for NaN or one the series does not have.
fn value_at(s: &Series, age: usize) -> Reading<f32> {
    Reading::measured(s.values.len().checked_sub(1 + age).and_then(|i| s.values.get(i)).copied())
}

/// "-m:ss" for a sample `age` updates old.
fn ago(iv: Option<Duration>, age: usize) -> String {
    match iv {
        Some(iv) => ago_secs(age as f32 * iv.as_secs_f32()),
        None => format!("\u{2212}{age}"),
    }
}

/// "-m:ss" for a sample `secs` seconds old.
fn ago_secs(secs: f32) -> String {
    let secs = secs.round().max(0.0) as u64;
    format!("\u{2212}{}:{:02}", secs / 60, secs % 60)
}

/// The time `samples` updates of `iv` cover (from the first to the last); `None` while paused.
fn samples_secs(samples: usize, iv: Option<Duration>) -> Option<f32> {
    iv.map(|iv| samples.saturating_sub(1) as f32 * iv.as_secs_f32())
}

/// The time the top-consumer sparklines show, `samples` long at most on a scale of `cap` samples:
/// from the oldest sample inside the scale to the newest, by the sample times where `clock`
/// places them (#208), else counted in updates of `iv`.
fn top_secs(samples: usize, cap: usize, clock: Option<Clock<'_>>, iv: Option<Duration>) -> Option<f32> {
    match clock.filter(|c| c.covers(samples)) {
        Some(c) if samples > 0 => Some(c.span(samples, cap.saturating_sub(1) as f32) as f32),
        _ => samples_secs(samples, iv),
    }
}

/// How long `secs` seconds of history are: "45 s", "16 min", "2.5 h" ("history" if unknown).
fn span_text(lang: Lang, secs: Option<f32>) -> String {
    let Some(secs) = secs else { return tr!(lang, span_all).to_string() };
    if secs < 90.0 {
        format!("{:.0} s", secs.max(1.0))
    } else if secs < 5400.0 {
        format!("{:.0} min", secs / 60.0)
    } else {
        format!("{:.1} h", secs / 3600.0)
    }
}

fn percent_labels() -> [String; 5] {
    ["100%".into(), "75".into(), "50".into(), "25".into(), "0".into()]
}

/// Y labels of a rate axis from `max` bytes/s down to zero.
fn rate_labels(max: f32) -> [String; 5] {
    [1.0, 0.75, 0.5, 0.25, 0.0].map(|f| if f == 0.0 { "0".to_string() } else { format_rate((max * f) as f64) })
}

/// "11.8 GB" -> ("11.8", "GB").
fn split_unit(s: &str) -> (String, String) {
    match s.split_once(' ') {
        Some((n, u)) => (n.to_string(), u.to_string()),
        None => (s.to_string(), String::new()),
    }
}

/// The exploded device right of a graph ending at `gx` (top `y`, `h` tall): a divider, the
/// drawing fitted to `h - 20` and its layer labels, which keep their column whatever `h` is.
/// `open`: 0 in one piece, 1 taken apart.
#[allow(clippy::too_many_arguments)]
fn figure_at(p: &egui::Painter, pal: &Palette, kind: Exploded, gx: f32, y: f32, h: f32, labels: &[(&str, String); 4], open: f32) {
    let fx = gx + 28.0;
    p.line_segment([pos2(fx - 14.0, y), pos2(fx - 14.0, y + h)], Stroke::new(1.0_f32, pal.card_stroke));
    let fh = (h - 20.0).min(180.0);
    let fw = fh * 5.0 / 6.0;
    let labels = labels.each_ref().map(|(t, s)| (*t, s.as_str()));
    hardware::exploded_view(p, Rect::from_min_size(pos2(fx + 150.0 - fw, y + (h - fh) / 2.0), vec2(fw, fh)), kind, pal.text_code(), pal.accent, &labels, FIGURE_W - 28.0 - 150.0 - 18.0 + 16.0, pal, open);
}

/// The GPU card's memory row, (label, text) from (used, size) of dedicated and of shared memory:
/// "Dedicated memory", or "Unified memory" with the shared figure where that is all the GPU has
/// (Apple Silicon, #243 rule 43); none reported is "\u{2014}", never "0 B" (rule 42).
fn gpu_memory_row(lang: Lang, unified: bool, dedicated: (Option<u64>, Option<u64>), shared: (Option<u64>, Option<u64>)) -> (&'static str, String) {
    if unified {
        (tr!(lang, unified_memory), dash_or(gpu_memory(lang, shared.0, shared.1)))
    } else {
        (tr!(lang, dedicated_memory), dash_or(gpu_memory(lang, dedicated.0, dedicated.1)))
    }
}

/// "0.2 / 6.0 GB" with a known size, else what is known of use and size.
pub(super) fn gpu_memory(lang: Lang, used: Option<u64>, total: Option<u64>) -> Option<String> {
    match (used, total) {
        (Some(u), Some(t)) => Some(bytes_pair(u, t)),
        (Some(u), None) => Some(tr!(lang, memory_in_use, size = format_bytes(u as f64))),
        (None, Some(t)) => Some(tr!(lang, memory_total, size = format_bytes(t as f64))),
        (None, None) => None,
    }
}

/// One row per temperature the GPUs report: "Temperature" / "Hot spot" / "Memory junction" ...
/// with "52°C · WDDM"; with `named`, the GPU's name in front. Nothing for a GPU that reports none.
fn gpu_temp_facts(lang: Lang, adapters: &[&GpuAdapter], named: bool, fmt: impl Fn(f32) -> String) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for a in adapters {
        for t in &a.temps {
            let what = match t.kind {
                GpuTempKind::Gpu => tr!(lang, temperature_unit),
                GpuTempKind::HotSpot => tr!(lang, hot_spot),
                GpuTempKind::Memory => tr!(lang, memory_temperature),
                GpuTempKind::MemoryJunction => tr!(lang, memory_junction),
            };
            let label = if named { format!("{} \u{b7} {what}", a.name) } else { what.to_string() };
            rows.push((label, format!("{} \u{b7} {}", fmt(t.c), t.source)));
        }
    }
    rows
}

/// The temperature rows of the disks shown: "Temperature" for one disk, "<disk> · Temperature"
/// for each of several grouped. A disk that reports none has no row. Each with how it stands
/// against the drive's own limits.
fn drive_temp_facts(lang: Lang, drives: &[&DiskDrive], named: bool, fmt: impl Fn(f32) -> String) -> Vec<(String, String, DriveLevel)> {
    drives
        .iter()
        .filter_map(|d| {
            let t = d.temperature.as_ref()?;
            let label = if named { format!("{} \u{b7} {}", drive_title(lang, d), tr!(lang, temperature_unit)) } else { tr!(lang, temperature_unit).to_string() };
            Some((label, fmt(t.c), t.level()))
        })
        .collect()
}

/// The colour a drive temperature is written in: the warning colour at the drive's warning
/// limit, the danger colour at its critical one.
fn drive_level_tint(level: DriveLevel, pal: &Palette) -> Option<Color32> {
    match level {
        DriveLevel::Normal => None,
        DriveLevel::Warning => Some(theme::status(pal).warn),
        DriveLevel::Critical => Some(theme::status(pal).danger),
    }
}

/// The Thermals page's readings, one row each: the CPU, every GPU reading (only the GPU's own,
/// not hot spot or memory, counts toward the hottest figure), the zones. A held GPU temperature
/// says so (rule 44).
fn thermal_facts(lang: Lang, t: &crate::metrics::ThermalSample, temp: impl Fn(f32) -> String) -> Vec<(String, String)> {
    let mut facts: Vec<(String, String)> = t.cpu.iter().map(|(l, c)| (l.clone(), temp(*c))).collect();
    facts.extend(t.gpu.iter().map(|g| (words::gpu_thermal(lang, g), format!("{}{}", temp(g.c), held_mark(lang, g.held)))));
    facts.extend(t.zones.iter().map(|(z, c)| (z.clone(), temp(*c))));
    facts
}

/// Which device the Performance page shows: the selected one while it is there, else the CPU.
/// Docker leaves when the Docker page is turned off or the engine is unreachable, but not while
/// TMOP is still connecting to it (its status unknown or connecting), so a slow start does not
/// throw the user off the page. Thermals leave where this machine has no temperature source,
/// the GPU where none is shown ([`FrameData::gpu_shown`], rule 42). CPU, memory, disk and network
/// are always there.
fn page_device(d: Device, docker_visible: bool, docker: EngineStatus, thermal: bool, gpu_shown: bool) -> Device {
    // Still connecting is not a reason to leave the page; a disabled or unreachable engine is.
    let gone = match d {
        Device::Docker => !docker_visible || docker == EngineStatus::Unreachable,
        Device::Thermal => !thermal,
        Device::Gpu => !gpu_shown,
        _ => false,
    };
    if gone {
        Device::Cpu
    } else {
        d
    }
}

/// Which of the GPUs or disks (their ids in list order) the page shows on its own, by position:
/// none unless they are shown separately (the grouped figures then); the selected one while it
/// is in the list; the first when none was selected or the selected one is gone (unplugged, a
/// GPU that left the list), so a gone device's name never stays above another one's figures;
/// none when the list is empty.
fn shown_one<'a>(separated: bool, mut ids: impl Iterator<Item = &'a str> + Clone, selected: Option<&str>) -> Option<usize> {
    if !separated {
        return None;
    }
    let chosen = selected.and_then(|id| ids.clone().position(|i| i == id));
    let i = chosen.unwrap_or(0);
    ids.nth(i).map(|_| i)
}

/// The figure on a device's card in the list, and in its tile in the strip of other devices
/// (a separated GPU or disk shows its own utilisation or active time instead):
/// * CPU: the busy share, then " · " and the current clock only where a live clock is read; the
///   base clock is never shown as the speed (rule 38). "— · 4.20 GHz" when only the clock is read.
/// * Memory: in use and physical memory as a pair in the unit of the total ("19.0 / 31.1 GB",
///   [`bytes_pair`]); "—" without a reading of the share in use (the placeholder, a failed read;
///   rule 51).
/// * GPU and disk: the utilisation or active time as a whole percent.
/// * Network: receive and send as a pair in the unit of the larger ([`rate_pair`]); "—" unless
///   both rates are read (the first sample, rule 39), never a pair with a 0 standing in.
/// * Thermals: the hottest reading in the chosen unit (`temp`), with " · held" after it when
///   that reading is a GPU's held temperature (rule 44); "—" without any temperature.
/// * Docker: the number of running containers.
///
/// Every "—" is [`NONE_TEXT`] with no unit (rules 33 and 50).
fn dev_value(lang: Lang, d: Device, s: &crate::metrics::Snapshot, temp: &dyn Fn(f32) -> String, docker_running: usize) -> String {
    match d {
        Device::Cpu => {
            // Only a live clock; the base clock is no reading of the speed (#243, rule 38).
            let ghz = s.cpu.clock().value().map(|m| format!(" \u{b7} {}", ghz(m))).unwrap_or_default();
            format!("{}{ghz}", s.cpu.total().text(pct0))
        }
        Device::Memory => s.memory.in_use().text(|u| bytes_pair(u, s.memory.total)),
        Device::Gpu => s.gpu.utilization().text(pct0),
        Device::Disk => s.disk.active().text(pct0),
        Device::Network => match (s.network.rx().value(), s.network.tx().value()) {
            (Some(rx), Some(tx)) => rate_pair(rx, tx),
            _ => NONE_TEXT.to_string(),
        },
        Device::Thermal => s.thermal.max_c().map(|t| format!("{}{}", temp(t), held_mark(lang, s.thermal.hottest().is_some_and(|h| h.held && h.c == t)))).unwrap_or_else(|| NONE_TEXT.to_string()),
        Device::Docker => tr!(lang, running_count, count = docker_running.to_string()),
    }
}

/// What follows a held reading (a GPU's last one, rule 44): " \u{b7} held"; nothing for one read now.
fn held_mark(lang: Lang, held: bool) -> String {
    if held {
        format!(" \u{b7} {}", tr!(lang, held))
    } else {
        String::new()
    }
}

/// A temperature of the history for the hover readout; a sample without a reading (NaN) is the
/// dash, as in every value slot (rule 50).
fn temp_or_none(c: f32, fmt: impl Fn(f32) -> String) -> String {
    if c.is_nan() {
        NONE_TEXT.to_string()
    } else {
        fmt(c)
    }
}

/// "1.0 Gb/s" for a link speed in bit/s; 0 is how a system that does not report it shows up.
fn link_speed_text(link: Reading<f64>) -> String {
    link.text(|bps| format!("{:.1} Gb/s", bps / 1e9))
}

/// Utilization of the link; no reading (as the link speed) when the speed is unknown (#243,
/// rule 40).
fn link_use_text(pct: Reading<f32>) -> String {
    pct.text(|p| format!("{p:.2}%"))
}

fn dash_or(s: Option<String>) -> String {
    s.unwrap_or_else(|| NONE_TEXT.to_string())
}

/// "19.0 / 31.1 GB": both in the unit of the total.
pub(super) fn bytes_pair(used: u64, total: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut i, mut t) = (0, total as f64);
    while t >= 1024.0 && i < U.len() - 1 {
        t /= 1024.0;
        i += 1;
    }
    format!("{:.1} / {t:.1} {}", used as f64 / 1024f64.powi(i as i32), U[i])
}

/// Height of the device cards in a list `avail` px high with `n` cards: the usual height, less when
/// that would push the last card (and the Refresh button) out of view, but never below the least
/// that still shows a title and a trace (the list then scrolls).
fn device_card_h(avail: f32, n: usize) -> f32 {
    let n = n.max(1) as f32;
    ((avail - DEVICE_FOOTER_H) / n - 6.0).floor().clamp(DEVICE_CARD_MIN_H, DEVICE_CARD_H)
}

/// Whether a strip `w` wide with `tiles` tiles puts each value below its label, the longest of which is `label_w` wide.
fn strip_stacked(w: f32, tiles: usize, label_w: f32) -> bool {
    w / (tiles.max(1) as f32) < STRIP_INLINE_MIN_W + (label_w - STRIP_LABEL_W).max(0.0)
}

/// Tiles per row of the strip of other devices: one row while the tiles stay at least
/// `STRIP_STACKED_MIN_W` wide (or sit inline), else as few rows as the width allows, filled evenly.
fn strip_rows(w: f32, tiles: usize, stacked: bool) -> Vec<usize> {
    if tiles == 0 {
        return Vec::new();
    }
    let cols = if stacked { (((w + 1.0) / (STRIP_STACKED_MIN_W + 1.0)).floor() as usize).clamp(1, tiles) } else { tiles };
    let rows = tiles.div_ceil(cols);
    let per = tiles.div_ceil(rows);
    (0..rows).map(|i| per.min(tiles - i * per)).collect()
}

/// "\u{2193}1.2 \u{2191}0.2 MB/s": both rates in the unit of the larger.
fn rate_pair(rx: f64, tx: f64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut i, mut big) = (0, rx.max(tx));
    while big >= 1024.0 && i < U.len() - 1 {
        big /= 1024.0;
        i += 1;
    }
    let scale = 1024f64.powi(i as i32);
    format!("\u{2193}{:.1} \u{2191}{:.1} {}/s", rx / scale, tx / scale, U[i])
}

/// The Thermals chart's vertical axis, top to bottom: the gridlines (quarters of the °C range) in
/// the temperature unit, "120°" ... "0°" or "248°" ... "32°".
fn thermal_axis_labels(fahrenheit: bool) -> [String; 5] {
    std::array::from_fn(|i| {
        let c = THERMAL_MAX_C * (4 - i) as f32 / 4.0;
        format!("{:.0}\u{b0}", if fahrenheit { super::to_fahrenheit(c) } else { c })
    })
}

/// A CPU details fact for one cache level (#313), per [`crate::pro::inventory::CacheSize`]:
/// * a size as itself ("32.0 MB");
/// * known to have none (Apple silicon's L3) as "None": the processor has no
///   such cache, the system's own answer and not a missing reading (rule 50);
/// * none in the system's list (Windows, Linux) as "None listed": the
///   list has no such cache, which does not prove the processor has none (a hypervisor or an ARM
///   kernel can leave a level out), so the text says only what the list holds;
/// * no reading as the dash, never "0 B" (rules 33, 50). Before the details are read every level
///   is no reading.
fn cache_text(lang: Lang, c: crate::pro::inventory::CacheSize) -> String {
    use crate::pro::inventory::CacheSize;
    match c {
        CacheSize::Bytes(n) => format_bytes(n as f64),
        CacheSize::KnownNone => tr!(lang, cache_none).to_string(),
        CacheSize::NoneListed => tr!(lang, cache_none_listed).to_string(),
        CacheSize::NoReading => NONE_TEXT.to_string(),
    }
}

/// The "Cores" figure beside the CPU graph: "8C / 16T", then the live clock and the L3 size where
/// they are readings ("8C / 16T · 4.20 GHz · L3 32.0 MB"). Each part stands for itself (rule 34):
/// cores or threads without a reading (0: the details are not read yet or their read failed; no
/// CPU has 0 cores or threads) show the dash in their place ("— / 16T · 4.20 GHz"), never "0C",
/// and do not hide the parts that were read (rules 33, 51). An L3 that is "none" of either kind
/// or no reading adds nothing (the CPU details say which). With every part read the text is
/// exactly the one before #313.
fn cores_figure(cores: usize, threads: usize, clock_mhz: Option<u32>, l3: crate::pro::inventory::CacheSize) -> String {
    let part = |n: usize, unit: &str| if n == 0 { NONE_TEXT.to_string() } else { format!("{n}{unit}") };
    let clock = clock_mhz.map(|m| format!(" \u{b7} {}", ghz(m))).unwrap_or_default();
    let l3 = l3.bytes().map(|b| format!(" \u{b7} L3 {}", format_bytes(b as f64))).unwrap_or_default();
    format!("{} / {}{clock}{l3}", part(cores, "C"), part(threads, "T"))
}

/// The CPU head's sub line: "8 cores · 16 threads · base 3.50 GHz"; without the core count
/// "16 logical processors"; exactly one is singular everywhere ("1 core", "1 thread", "1 logical
/// processor", #322).
fn cpu_sub(lang: Lang, cores: usize, threads: usize, base_mhz: Option<u32>) -> String {
    if cores == 0 {
        return tr!(lang, logical_processors_count, n = threads as u64);
    }
    let text = format!("{} \u{b7} {}", tr!(lang, cores_count, n = cores as u64), tr!(lang, threads_count, n = threads as u64));
    match base_mhz {
        Some(b) => format!("{text} \u{b7} {}", tr!(lang, cpu_base_clock, clock = format!("{:.2} GHz", b as f32 / 1000.0))),
        None => text,
    }
}

/// The "Sockets" figure beside the CPU graph: "1 socket", "2 sockets"; the dash without a reading
/// (0: the details are not read yet or their read failed; no machine has 0 sockets), never a
/// guessed "1 socket" (rules 33, 34).
fn sockets_figure(lang: Lang, sockets: usize) -> String {
    match sockets {
        0 => NONE_TEXT.to_string(),
        n => tr!(lang, sockets_count, n = n as u64),
    }
}

/// Whether the Memory card's "Cached" fact needs a note on hover (#313). The fact (and the figure
/// beside the graph) shows the cache as read (`cached_bytes`); the bar and its legend show it
/// capped at the available memory (`cache_and_free`, [`memory_split`]). On Windows and Linux the
/// cache as read can include memory in use, so it can be larger. Rule: the note is there exactly
/// when both are readings and they differ; never when they are equal, never without a reading of
/// the cache, and never when the available memory has no reading (the bar then shows the cache as
/// read, so the two agree).
fn cache_note_needed(m: &crate::metrics::MemorySample) -> bool {
    match (m.cached_bytes().value(), m.cache_and_free().0.value()) {
        (Some(read), Some(shown)) => read != shown,
        _ => false,
    }
}

/// The Performance page's memory bar: in use, cache and free as readings (none where they were
/// not read, never "0 B": [`crate::metrics::MemorySample::cache_and_free`], #306) and the bar's
/// weights against physical memory ([`widgets::BarFill`]): empty without a reading of it, the
/// stretch of a part without a reading left empty, so in use or the cache never looks larger
/// than it is.
fn memory_split(m: &crate::metrics::MemorySample) -> ([Reading<u64>; 3], widgets::BarFill) {
    let (cached, free) = m.cache_and_free();
    let parts = [m.in_use(), cached, free];
    let fill = widgets::BarFill::of(&parts.map(|r| r.value().map(|v| v as f64)), m.total_bytes().value().map(|t| t as f64));
    (parts, fill)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A group with a line gets its figure, or a gap (never 0) for no reading (rule 46).
    #[test]
    fn spark_line_of_a_group_with_a_line() {
        assert_eq!(spark_step(true, Some(12.5)), SparkStep::Push(12.5));
        assert_eq!(spark_step(true, Some(0.0)), SparkStep::Push(0.0));
        let SparkStep::Push(neg) = spark_step(true, Some(-0.0)) else { panic!("a push") };
        assert!(neg == 0.0 && neg.is_sign_negative());
        let SparkStep::Push(gap) = spark_step(true, None) else { panic!("a push") };
        assert!(gap.is_nan(), "no reading is a gap, not 0");
        let SparkStep::Push(nan) = spark_step(true, Some(f64::NAN)) else { panic!("a push") };
        assert!(nan.is_nan());
    }

    /// A group without a line starts one only above 0; no reading, 0, -0.0, NaN and a figure
    /// below what an f32 holds start none.
    #[test]
    fn spark_line_starts_only_above_zero() {
        assert_eq!(spark_step(false, Some(0.5)), SparkStep::Start(0.5));
        assert_eq!(spark_step(false, Some(100.0)), SparkStep::Start(100.0));
        assert_eq!(spark_step(false, Some(f64::MIN_POSITIVE)), SparkStep::Skip);
        assert_eq!(spark_step(false, Some(1e-30)), SparkStep::Start(1e-30_f64 as f32));
        for none in [None, Some(0.0), Some(-0.0), Some(-1.0), Some(f64::NAN)] {
            assert_eq!(spark_step(false, none), SparkStep::Skip, "{none:?}");
        }
    }

    /// The CPU head's sub line (#322): one is singular, 0 and 2 plural, in all three forms.
    #[test]
    fn cpu_sub_words() {
        assert_eq!([0, 1, 2].map(|n| cpu_sub(Lang::En, 0, n, None)), ["0 logical processors", "1 logical processor", "2 logical processors"]);
        assert_eq!(cpu_sub(Lang::En, 1, 1, None), "1 core \u{b7} 1 thread");
        assert_eq!(cpu_sub(Lang::En, 2, 2, None), "2 cores \u{b7} 2 threads");
        assert_eq!(cpu_sub(Lang::En, 1, 2, Some(3500)), "1 core \u{b7} 2 threads \u{b7} base 3.50 GHz");
        assert_eq!(cpu_sub(Lang::En, 8, 1, Some(3500)), "8 cores \u{b7} 1 thread \u{b7} base 3.50 GHz");
        assert_eq!(cpu_sub(Lang::En, 8, 16, Some(3500)), "8 cores \u{b7} 16 threads \u{b7} base 3.50 GHz");
    }

    fn celsius(c: f32) -> String {
        format!("{c:.0} \u{b0}C")
    }

    /// The exploded device opens when it comes up, once; again for another device, another disk
    /// on its own, and after another page; and not at all without motion.
    #[test]
    fn figure_opens_when_a_device_comes_up() {
        let disk = |id: &str| (Device::Disk, Some(id.to_string()));
        let cpu = || (Device::Cpu, None);
        let mut m = FigureMotion { on: true, ..Default::default() };
        assert_eq!(m.step(cpu(), 1, 10.0), 0.0);
        let half = m.step(cpu(), 2, 10.0 + FIGURE_OPEN_SECS / 2.0);
        assert!((half - 0.5).abs() < 1e-3, "{half}");
        assert_eq!(m.step(cpu(), 3, 20.0), 1.0);
        assert_eq!(m.step(cpu(), 3, 20.0), 1.0, "a second pass of the same frame");
        assert_eq!(m.step(disk("a"), 4, 21.0), 0.0, "another device");
        assert_eq!(m.step(disk("a"), 5, 22.0), 1.0);
        assert_eq!(m.step(disk("b"), 6, 23.0), 0.0, "another disk");
        assert_eq!(m.step(disk("b"), 7, 24.0), 1.0);
        assert_eq!(m.step(disk("b"), 30, 25.0), 0.0, "back from another page");
        m.on = false;
        assert_eq!(m.step(cpu(), 31, 25.1), 1.0, "no motion: open at once");
        m.on = true;
        assert_eq!(m.step(cpu(), 32, 25.2), 1.0, "motion switched on does not close it");
    }

    /// The figure on each device card (#301): a dash and no unit for no reading (rules 33, 50,
    /// 51), a live clock only (rule 38), both network rates or none (rule 39), the held mark on a
    /// held hottest temperature only (rule 44).
    #[test]
    fn device_card_values() {
        use crate::metrics::{GpuTempKind, GpuThermal, Snapshot};
        let none = NONE_TEXT.to_string();
        let value = |d: Device, s: &Snapshot| dev_value(Lang::En, d, s, &celsius, 0);
        // The placeholder before the first sample: nothing read, nothing shown as a number.
        let s = Snapshot::default();
        assert_eq!(Device::ALL.map(|d| value(d, &s)), [none.clone(), none.clone(), none.clone(), none.clone(), none.clone(), none.clone(), "0 running".to_string()]);

        // CPU: the share, then a live clock where there is one.
        let mut s = Snapshot::default();
        s.cpu.total_pct = Some(12.4);
        assert_eq!(value(Device::Cpu, &s), "12%");
        s.cpu.current_mhz = Some(4200);
        assert_eq!(value(Device::Cpu, &s), "12% \u{b7} 4.20 GHz");
        s.cpu.current_mhz = Some(0);
        s.cpu.base_mhz = Some(3400);
        s.cpu.max_mhz = Some(5000);
        assert_eq!(value(Device::Cpu, &s), "12%", "a clock of 0 is none; the base and maximum are never the speed");
        s.cpu.current_mhz = Some(4200);
        s.cpu.total_pct = None;
        assert_eq!(value(Device::Cpu, &s), format!("{none} \u{b7} 4.20 GHz"), "the first sample: no share yet, the clock is live");
        s.cpu.total_pct = Some(f32::NAN);
        s.cpu.current_mhz = None;
        assert_eq!(value(Device::Cpu, &s), none, "NaN is no reading");
        s.cpu.total_pct = Some(99.6);
        s.cpu.current_mhz = Some(u32::MAX);
        assert_eq!(value(Device::Cpu, &s), "100% \u{b7} 4294967.50 GHz");

        // Memory: in use and the total in the total's unit; no share read, no pair.
        let gb = 1u64 << 30;
        let mut s = Snapshot::default();
        s.memory.total = 16 * gb;
        s.memory.available = 4 * gb;
        assert_eq!(value(Device::Memory, &s), none, "physical memory known, the use not read: no 0 B, no pair");
        s.memory.used_pct = Some(75.0);
        assert_eq!(value(Device::Memory, &s), "12.0 / 16.0 GB");
        s.memory.available = 16 * gb;
        assert_eq!(value(Device::Memory, &s), "0.0 / 16.0 GB", "nothing in use is a reading");
        s.memory.available = 20 * gb;
        assert_eq!(value(Device::Memory, &s), "0.0 / 16.0 GB", "more available than installed never goes below 0");
        s.memory.total = u64::MAX;
        s.memory.available = 0;
        assert_eq!(value(Device::Memory, &s), "16777216.0 / 16777216.0 TB");

        // GPU and disk: a whole percent, 0 included; none is a dash.
        let mut s = Snapshot::default();
        s.gpu.utilization_pct = Some(0.0);
        s.disk.active_pct = Some(0.4);
        assert_eq!((value(Device::Gpu, &s), value(Device::Disk, &s)), ("0%".to_string(), "0%".to_string()));
        s.gpu.utilization_pct = Some(37.5);
        s.disk.active_pct = Some(100.0);
        assert_eq!((value(Device::Gpu, &s), value(Device::Disk, &s)), ("38%".to_string(), "100%".to_string()));
        s.gpu.utilization_pct = Some(f32::INFINITY);
        s.disk.active_pct = None;
        assert_eq!((value(Device::Gpu, &s), value(Device::Disk, &s)), (none.clone(), none.clone()));

        // Network: both rates in the unit of the larger, or a dash.
        let mut s = Snapshot::default();
        s.network.rx_bps = Some(1.2 * 1024.0 * 1024.0);
        assert_eq!(value(Device::Network, &s), none, "receive alone is no pair");
        s.network.tx_bps = Some(200.0 * 1024.0);
        assert_eq!(value(Device::Network, &s), "\u{2193}1.2 \u{2191}0.2 MB/s");
        s.network.rx_bps = None;
        assert_eq!(value(Device::Network, &s), none, "send alone is no pair");
        s.network.rx_bps = Some(0.0);
        s.network.tx_bps = Some(0.0);
        assert_eq!(value(Device::Network, &s), "\u{2193}0.0 \u{2191}0.0 B/s", "an idle link is a reading");
        s.network.rx_bps = Some(f64::NAN);
        assert_eq!(value(Device::Network, &s), none);

        // Thermals: the hottest, marked only when it is a held GPU temperature.
        let gpu = |c: f32, held: bool, kind: GpuTempKind| GpuThermal { label: "Graphics X".into(), kind, c, source: "test", held };
        let mut s = Snapshot::default();
        s.thermal.cpu = Some(("Package".into(), 61.0));
        assert_eq!(value(Device::Thermal, &s), "61 \u{b0}C");
        s.thermal.gpu = vec![gpu(70.0, true, GpuTempKind::Gpu)];
        assert_eq!(value(Device::Thermal, &s), "70 \u{b0}C \u{b7} held");
        s.thermal.gpu = vec![gpu(70.0, false, GpuTempKind::Gpu)];
        assert_eq!(value(Device::Thermal, &s), "70 \u{b0}C", "read now: no mark");
        s.thermal.gpu = vec![gpu(50.0, true, GpuTempKind::Gpu)];
        assert_eq!(value(Device::Thermal, &s), "61 \u{b0}C", "a held GPU that is not the hottest marks nothing");
        s.thermal.gpu = vec![gpu(61.0, true, GpuTempKind::Gpu)];
        assert_eq!(value(Device::Thermal, &s), "61 \u{b0}C", "a tie goes to the CPU, read now");
        s.thermal.gpu = vec![gpu(95.0, true, GpuTempKind::HotSpot)];
        assert_eq!(value(Device::Thermal, &s), "61 \u{b0}C", "a hot spot is not the headline");
        s.thermal.cpu = None;
        s.thermal.gpu = vec![gpu(40.0, true, GpuTempKind::Gpu)];
        s.thermal.zones = vec![("Zone".into(), 45.0)];
        assert_eq!(value(Device::Thermal, &s), "45 \u{b0}C");
        s.thermal.zones.clear();
        assert_eq!(dev_value(Lang::En, Device::Thermal, &s, &|c| format!("{:.0} \u{b0}F", super::super::to_fahrenheit(c)), 0), "104 \u{b0}F \u{b7} held", "the unit is the caller's");
        s.thermal.gpu.clear();
        assert_eq!(value(Device::Thermal, &s), none);

        // Docker: the running containers.
        assert_eq!(dev_value(Lang::En, Device::Docker, &s, &celsius, 3), "3 running");
    }

    /// Which GPU or disk is shown on its own (#301): the selected one while it is listed, the
    /// first when it is gone or none was selected, none when they are grouped or there is none.
    #[test]
    fn the_shown_gpu_or_disk() {
        let ids = ["gpu-a", "gpu-b", "gpu-c"];
        let one = |separated: bool, ids: &[&str], selected: Option<&str>| shown_one(separated, ids.iter().copied(), selected);
        assert_eq!(one(true, &ids, Some("gpu-b")), Some(1));
        assert_eq!(one(true, &ids, Some("gpu-c")), Some(2), "the last one");
        assert_eq!(one(true, &ids, Some("gpu-a")), Some(0));
        assert_eq!(one(true, &ids, None), Some(0), "nothing selected: the first");
        assert_eq!(one(true, &ids, Some("gpu-gone")), Some(0), "the selected one is gone: the first, never a stale position");
        assert_eq!(one(true, &ids, Some("")), Some(0));
        assert_eq!(one(true, &ids, Some("GPU-B")), Some(0), "ids are compared exactly");
        assert_eq!(one(false, &ids, Some("gpu-b")), None, "grouped: no single device");
        assert_eq!(one(true, &[], Some("gpu-b")), None, "an empty list shows none");
        assert_eq!(one(true, &[], None), None);
        assert_eq!(one(true, &["disk-1", "disk-1"], Some("disk-1")), Some(0), "two equal ids: the first");
        // After the selected one went away, a list that has it again shows it again.
        assert_eq!(one(true, &["gpu-c", "gpu-a"], Some("gpu-a")), Some(1), "by id, not by the old position");
    }

    /// The device the page shows (#301): the selected one while it is there, else the CPU; a
    /// Docker engine that is still connecting keeps its page.
    #[test]
    fn the_page_falls_back_to_the_cpu() {
        use EngineStatus::{Connected, Connecting, Unknown, Unreachable};
        let all = [Unknown, Connecting, Connected, Unreachable];
        // CPU, memory, disk and network stay whatever else is true.
        for d in [Device::Cpu, Device::Memory, Device::Disk, Device::Network] {
            for st in all {
                assert_eq!(page_device(d, false, st, false, false), d);
            }
        }
        for st in [Unknown, Connecting, Connected] {
            assert_eq!(page_device(Device::Docker, true, st, true, true), Device::Docker, "{st:?}: the page stays");
            assert_eq!(page_device(Device::Docker, false, st, true, true), Device::Cpu, "{st:?}: the Docker page is turned off");
        }
        assert_eq!(page_device(Device::Docker, true, Unreachable, true, true), Device::Cpu, "an unreachable engine");
        assert_eq!(page_device(Device::Thermal, true, Connected, true, true), Device::Thermal);
        assert_eq!(page_device(Device::Thermal, true, Connected, false, true), Device::Cpu, "no temperature source");
        assert_eq!(page_device(Device::Thermal, true, Unreachable, true, false), Device::Thermal, "other devices change nothing");
        assert_eq!(page_device(Device::Gpu, true, Connected, true, true), Device::Gpu);
        assert_eq!(page_device(Device::Gpu, true, Connected, true, false), Device::Cpu, "no GPU shown (rule 42)");
        assert_eq!(page_device(Device::Gpu, false, Unreachable, false, true), Device::Gpu);
    }

    /// The memory bar (#306 and its review): the figures are readings only where they were read,
    /// and the bar never shows a part larger than its share of physical memory.
    #[test]
    fn the_memory_bar() {
        use crate::metrics::MemorySample;
        let split = |m: &MemorySample| {
            let (r, fill) = memory_split(m);
            (r.map(|r| r.value()), fill.weights, fill.rest)
        };
        // Everything read: the three fill the bar, as before.
        let read = MemorySample { total: 1000, available: 400, cached: Some(100), used_pct: Some(60.0), ..Default::default() };
        assert_eq!(split(&read), ([Some(600), Some(100), Some(300)], vec![600.0, 100.0, 300.0], 0.0));
        // The cache more than available: capped, free 0.
        let over = MemorySample { cached: Some(900), ..read.clone() };
        assert_eq!(split(&over), ([Some(600), Some(400), Some(0)], vec![600.0, 400.0, 0.0], 0.0));
        // (a) The cache read failed (Windows GetPerformanceInfo alone): in use keeps its 60 %, the
        // rest stays empty, never a bar of 100 % in use.
        let no_cache = MemorySample { cached: None, ..read.clone() };
        assert_eq!(split(&no_cache), ([Some(600), None, None], vec![600.0, 0.0, 0.0], 400.0));
        // (b) Values the decoder rejected (Windows): the cache as read, at its share of the total,
        // never a bar of 100 % cached.
        let rejected = MemorySample { total: 1000, available: 4000, cached: Some(300), used_pct: None, ..Default::default() };
        assert_eq!(split(&rejected), ([None, Some(300), None], vec![0.0, 300.0, 0.0], 700.0));
        // Linux `MemTotal: 0`: no total, so an empty bar.
        let no_total = MemorySample { total: 0, available: 0, cached: Some(300), used_pct: None, ..Default::default() };
        assert_eq!(split(&no_total), ([None, Some(300), None], vec![0.0, 0.0, 0.0], 0.0));
        // The first sample: nothing read, an empty bar.
        assert_eq!(split(&MemorySample::default()), ([None, None, None], vec![0.0, 0.0, 0.0], 0.0));
    }

    /// The GPU card's memory row (#243): none reported is a dash, never "0 B" (rule 42); unified
    /// memory is labelled so and shows the shared figure, never "Dedicated memory" (rule 43).
    #[test]
    fn the_gpu_memory_row() {
        let gb = 1u64 << 30;
        assert_eq!(gpu_memory_row(Lang::En, false, (None, None), (None, None)), ("Dedicated memory", NONE_TEXT.to_string()));
        assert_eq!(gpu_memory_row(Lang::En, false, (Some(gb), Some(8 * gb)), (Some(gb), None)), ("Dedicated memory", bytes_pair(gb, 8 * gb)));
        assert_eq!(gpu_memory_row(Lang::En, true, (Some(gb), Some(8 * gb)), (Some(3 * gb), None)), ("Unified memory", format!("{} in use", format_bytes((3 * gb) as f64))));
        assert_eq!(gpu_memory_row(Lang::En, true, (None, None), (None, None)).1, NONE_TEXT);
    }

    #[test]
    fn thermal_axis_labels_follow_the_unit() {
        assert_eq!(thermal_axis_labels(false), ["120\u{b0}", "90\u{b0}", "60\u{b0}", "30\u{b0}", "0\u{b0}"]);
        assert_eq!(thermal_axis_labels(true), ["248\u{b0}", "194\u{b0}", "140\u{b0}", "86\u{b0}", "32\u{b0}"]);
    }

    #[test]
    fn thermal_peak_keeps_the_highest_reading() {
        let mut p = PerfState::default();
        p.note_temperature(None);
        assert!(p.thermal_peak.is_none());
        for t in [47.0, 58.5, 51.0, f32::NAN] {
            p.note_temperature(Some(t));
        }
        assert_eq!(p.thermal_peak.as_ref().map(|(t, _)| *t), Some(58.5));
        assert_eq!(p.thermal_peak.as_ref().map(|(_, at)| at.len()), Some(5), "HH:MM");
    }

    /// Runs `add` in a few frames of a headless context; the pointer rests at (320, 120) from the
    /// second frame on.
    fn frames(mut add: impl FnMut(&mut egui::Ui)) {
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        for i in 0..3 {
            let mut input = egui::RawInput::default();
            if i > 0 {
                input.events.push(egui::Event::PointerMoved(pos2(320.0, 120.0)));
            }
            ctx.run_ui(input, |root| {
                egui::CentralPanel::default().show(root, |ui| add(ui));
            }).drop_without_applying_deltas();
        }
    }

    /// After a switch from 1 s to 2 s sampling the readout names the real age of the sample under
    /// the pointer, and that sample is the one drawn there (#201).
    #[test]
    fn the_hover_readout_follows_the_sample_times() {
        let pal = theme::DARK;
        let mut h = crate::metrics::History::new(60);
        let (one, two) = (Some(Duration::from_secs(1)), Some(Duration::from_secs(2)));
        for i in 0..50 {
            let mut snap = crate::metrics::Snapshot::default();
            snap.cpu.total_pct = Some(i as f32);
            let (t, iv) = if i < 30 { (i as f64, one) } else { (31.0 + 2.0 * (i - 30) as f64, two) };
            h.push_at(&snap, t, iv);
        }
        let mut texts = Vec::new();
        frames(|ui| {
            for clock in [h.sample_clock(), None] {
                let cx = PlotCtx { lang: Lang::En, pal: &pal, timeline: None, smooth: true, bloom: 0.0, regions: 1, px_per_update: 16.0, interval: two, phase: 0.0, glide: false, clock, old: None };
                let lines = [PlotLine::new(&h.cpu, pal.accent, (0.0, 100.0))];
                // 300 px left of the right edge is 31.4 updates of 2 s: 62.8 s back, the sample at 6 s.
                let (_, text) = plot(ui, &cx, "timed", 20.0, 20.0, 600.0, 200.0, 36.0, &percent_labels(), &lines, &|age| format!("{} \u{b7} {:.0}", cx.ago(age), at(&h.cpu, age)));
                texts.extend(text);
            }
        });
        assert_eq!(texts.first().map(String::as_str), Some("\u{2212}1:03 \u{b7} 6"), "{texts:?}");
        assert_eq!(texts.get(1).map(String::as_str), Some("\u{2212}1:02 \u{b7} 18"), "without times: 31 samples back, counted at 2 s");
    }

    /// Rule 236: the plot moves by the frame's phase as it is, also below 0 and beyond 1, and the
    /// readout names the sample drawn under the pointer then.
    #[test]
    fn the_plot_and_its_readout_move_with_the_frame() {
        let pal = theme::DARK;
        let one = Some(Duration::from_secs(1));
        let mut h = crate::metrics::History::new(60);
        for _ in 0..50 {
            h.push(&crate::metrics::Snapshot::default());
        }
        // The pointer is 300 px left of the right edge, 31.4 updates of 564 / 59 px; the newest
        // sample is 1.2 updates beyond the edge, half an update beyond it, and 1.1 left of it.
        for (phase, age) in [(-0.2, "33"), (0.5, "32"), (2.1, "30")] {
            let mut text = None;
            let _ = widgets::take_drawn();
            frames(|ui| {
                let cx = PlotCtx { pal: &pal, lang: crate::i18n::Lang::En, timeline: None, smooth: true, bloom: 0.0, regions: 1, px_per_update: 16.0, interval: one, phase, glide: true, clock: h.sample_clock(), old: None };
                let lines = [PlotLine::new(&h.cpu, pal.accent, (0.0, 100.0))];
                text = plot(ui, &cx, "glide", 20.0, 20.0, 600.0, 200.0, 36.0, &percent_labels(), &lines, &|age| age.to_string()).1;
            });
            assert_eq!(text.as_deref(), Some(age), "phase {phase}");
            let drawn = widgets::take_drawn();
            assert!(!drawn.is_empty() && drawn.iter().all(|d| *d == (phase, true)), "{phase}: {drawn:?}");
        }
    }

    /// Rule 245: over the empty edge there is no reading, and the times count from now.
    #[test]
    fn the_readout_over_the_empty_edge_is_no_reading() {
        let pal = theme::DARK;
        let mut h = crate::metrics::History::new(60);
        for _ in 0..50 {
            let mut snap = crate::metrics::Snapshot::default();
            snap.cpu.total_pct = Some(12.0);
            h.push(&snap);
        }
        // The right edge is 1.1 s before now and the pointer 31.4 s before that (564 / 59 px per
        // update). `since`: how old the newest sample is.
        for (since, expected) in [
            // On time: counted from the newest sample, as ever.
            (1.1, "\u{2212}0:31 \u{b7} 12%"),
            // The edge is empty, but not yet at the pointer: the sample 7 s before the newest.
            (25.1, "\u{2212}0:32 \u{b7} 12%"),
            // At the newest sample, and beyond it.
            (32.2, "\u{2212}0:32 \u{b7} 12%"),
            (33.4, "\u{2212}0:32 \u{b7} \u{2014}"),
            (600.0, "\u{2212}0:32 \u{b7} \u{2014}"),
        ] {
            let mut text = None;
            frames(|ui| {
                let phase = graph_map::glide_phase(since, 1.0, h.overdue(since, Some(Duration::from_secs(1))));
                let cx = PlotCtx { lang: Lang::En, pal: &pal, timeline: None, smooth: true, bloom: 0.0, regions: 1, px_per_update: 16.0, interval: Some(Duration::from_secs(1)), phase, glide: true, clock: h.sample_clock(), old: None };
                let lines = [PlotLine::new(&h.cpu, pal.accent, (0.0, 100.0))];
                text = plot(ui, &cx, "late", 20.0, 20.0, 600.0, 200.0, 36.0, &percent_labels(), &lines, &|age| format!("{} \u{b7} {}", cx.ago(age), share_at(&h.cpu, age))).1;
            });
            assert_eq!(text.as_deref(), Some(expected), "{since} s after the newest sample");
        }
    }

    /// Rule 258: a graph that does not glide says how old its samples are now, once the newest is old.
    #[test]
    fn a_still_graph_counts_the_age_of_an_old_sample() {
        let pal = theme::DARK;
        let mut h = crate::metrics::History::new(60);
        for _ in 0..50 {
            h.push(&crate::metrics::Snapshot::default());
        }
        for (age, newest, before) in [(Age::Now, "\u{2212}0:00", "\u{2212}0:03"), (Age::Old(5), "\u{2212}0:05", "\u{2212}0:08"), (Age::Gone(70), "\u{2212}1:10", "\u{2212}1:13")] {
            let cx = PlotCtx { lang: Lang::En, pal: &pal, timeline: None, smooth: true, bloom: 0.0, regions: 1, px_per_update: 16.0, interval: Some(Duration::from_secs(1)), phase: 0.0, glide: false, clock: h.sample_clock(), old: age.secs().map(|s| s as f32) };
            assert_eq!((cx.ago(0).as_str(), cx.ago(3).as_str()), (newest, before), "{age:?}");
        }
    }

    #[test]
    fn the_shared_parts_draw_and_read_out_on_hover() {
        let pal = theme::DARK;
        let mut a = Series::new(60);
        let mut b = Series::new(60);
        for i in 0..40 {
            a.push((i * 3 % 100) as f32);
            b.push((i * 7 % 100) as f32);
        }
        let mut hovered = false;
        frames(|ui| {
            let p = ui.painter().clone();
            let head = Head { title: "Intel(R) Core(TM) Ultra 9 285K Processor", sub: "8 cores".into(), value: ("23".into(), "%".into()), side: "8% kernel".into() };
            assert_eq!(super::head(&p, &pal, 20.0, 20.0, 600.0, &head, (Lang::En, Age::Now)), 48.0);
            let cx = PlotCtx { lang: Lang::En, pal: &pal, timeline: None, smooth: true, bloom: 0.0, regions: 1, px_per_update: 16.0, interval: Some(Duration::from_secs(1)), phase: 0.0, glide: false, clock: None, old: None };
            let lines = [PlotLine::new(&a, pal.accent, (0.0, 100.0)), PlotLine::new(&b, pal.text_faint, (0.0, 100.0)).dashed(pal.text_faint)];
            let (h, text) = plot(ui, &cx, "t", 20.0, 20.0, 600.0, 200.0, 36.0, &percent_labels(), &lines, &|age| ago(cx.interval, age));
            assert_eq!(h, 220.0);
            hovered |= text.is_some();
            legend_row(&p, &pal, 56.0, 240.0, &[("Total", pal.accent, false), ("Kernel", pal.text_faint, true)], text.as_deref(), 620.0);
            let facts = vec![("A".to_string(), "1".to_string()), ("B".to_string(), "2".to_string())];
            assert!(dl(&p, &pal, 20.0, 260.0, 600.0, &facts) > 0.0);
            spark_fixed(&p, Rect::from_min_size(pos2(20.0, 340.0), vec2(84.0, 20.0)), &a, pal.accent, (0.0, 100.0), 60, 0.0, true, None);
        });
        assert!(hovered, "the plot reads out the sample under the pointer");
    }

    #[test]
    fn samples_without_a_reading_are_gaps_that_draw_and_read_out_as_such() {
        let pal = theme::DARK;
        // Never a sensor, a sensor that appears late, and one that drops out and returns.
        let mut never = Series::new(60);
        let mut late = Series::new(60);
        let mut gappy = Series::new(60);
        for i in 0..40 {
            never.push(f32::NAN);
            late.push(if i < 30 { f32::NAN } else { 40.0 + i as f32 });
            gappy.push(if (10..20).contains(&i) { f32::NAN } else { 50.0 });
        }
        assert_eq!(never.max(), 0.0, "an absent reading does not count as a value");
        let mut texts = Vec::new();
        frames(|ui| {
            let cx = PlotCtx { lang: Lang::En, pal: &pal, timeline: None, smooth: true, bloom: 0.5, regions: 1, px_per_update: 16.0, interval: Some(Duration::from_secs(1)), phase: 0.0, glide: false, clock: None, old: None };
            for s in [&never, &late, &gappy] {
                let lines = [PlotLine::new(s, pal.accent, (0.0, 110.0))];
                let (_, text) = plot(ui, &cx, "gap", 20.0, 20.0, 600.0, 200.0, 36.0, &percent_labels(), &lines, &|age| temp_or_none(at(s, age), |t| format!("{t:.0}")));
                texts.extend(text);
            }
        });
        assert!(texts.iter().any(|t| t == NONE_TEXT), "{texts:?}");
    }

    #[test]
    fn an_empty_history_draws_too() {
        let pal = theme::LIGHT;
        let empty = Series::new(4);
        frames(|ui| {
            let cx = PlotCtx { lang: Lang::En, pal: &pal, timeline: None, smooth: false, bloom: 0.0, regions: 1, px_per_update: 16.0, interval: None, phase: 0.0, glide: false, clock: None, old: None };
            let lines = [PlotLine::new(&empty, pal.accent, (0.0, 100.0))];
            let (_, text) = plot(ui, &cx, "empty", 20.0, 20.0, 300.0, 100.0, 36.0, &percent_labels(), &lines, &|_| String::new());
            assert!(text.is_none());
        });
    }

    #[test]
    fn pairs_share_one_unit() {
        assert_eq!(bytes_pair(19 << 30, 32 << 30), "19.0 / 32.0 GB");
        assert_eq!(rate_pair(1.2 * 1024.0 * 1024.0, 0.2 * 1024.0 * 1024.0), "\u{2193}1.2 \u{2191}0.2 MB/s");
        assert_eq!(rate_pair(0.0, 0.0), "\u{2193}0.0 \u{2191}0.0 B/s");
    }

    /// The strip stacks label and value when its tiles are too narrow for both on one line.
    #[test]
    fn narrow_strip_tiles_stack_the_value() {
        assert!(strip_stacked(945.0, 5, 70.0), "the default window: 189 px tiles");
        assert!(!strip_stacked(1500.0, 5, 70.0));
        assert!(!strip_stacked(945.0, 3, 70.0));
        assert!(!strip_stacked(1250.0, 5, 80.0) && strip_stacked(1250.0, 5, 95.0), "a longer label needs more room");
        assert!(!strip_stacked(300.0, 0, 70.0), "no tiles, nothing to stack");
    }

    #[test]
    fn a_narrow_strip_wraps_onto_rows_of_usable_tiles() {
        // 6 other devices in 520 px: 3 per row, not 6 tiles of 86 px.
        assert_eq!(strip_rows(520.0, 6, true), vec![3, 3]);
        assert_eq!(strip_rows(520.0, 5, true), vec![3, 2]);
        assert_eq!(strip_rows(945.0, 5, true), vec![5], "the default window keeps one row");
        assert_eq!(strip_rows(1500.0, 5, false), vec![5]);
        assert_eq!(strip_rows(100.0, 3, true), vec![1, 1, 1]);
        assert!(strip_rows(500.0, 0, true).is_empty());
    }

    #[test]
    fn device_cards_shrink_to_keep_every_device_in_view() {
        assert_eq!(device_card_h(900.0, 7), DEVICE_CARD_H);
        // 462 px, 7 devices at the 900x600 window: smaller cards, all in view.
        let h = device_card_h(462.0, 7);
        assert!((DEVICE_CARD_MIN_H..DEVICE_CARD_H).contains(&h));
        assert!(7.0 * (h + 6.0) + DEVICE_FOOTER_H <= 462.0);
        // Far too little room: the minimum, and the list scrolls.
        assert_eq!(device_card_h(200.0, 7), DEVICE_CARD_MIN_H);
    }

    #[test]
    fn facts_columns_leave_room_for_the_widest_heading() {
        // 480 px with a 135 px heading: 3 columns, not the 4 a 100 px minimum allows.
        assert_eq!(dl_columns(480.0, &[135.0, 90.0, 120.0, 130.0]), 3);
        assert_eq!(dl_columns(480.0, &[80.0, 90.0, 60.0, 70.0]), 4);
        assert_eq!(dl_columns(100.0, &[135.0, 90.0]), 1);
        assert_eq!(dl_columns(500.0, &[]), 1);
    }

    /// The Memory card's facts on Windows with "Pages read" (#218), measured with the real fonts.
    /// At the default window (1320 px wide: the card's facts get 896 px) they took two rows
    /// already before it (7 columns for 8 facts); "Pages read" joins "Hard faults" on the second
    /// row instead of starting a third. At the screenshot width (1584 px: 1160 px) all nine fit
    /// on one row, and the tooltip's cell is where the fact is drawn.
    #[test]
    fn memory_facts_wrap_with_the_hard_faults() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        let labels = ["In use", "Available", "Committed", "Cached", "Speed", "Page file", "Page file in use", "Hard faults", "Pages read"];
        let facts: Vec<(String, String)> = labels.iter().map(|l| (l.to_string(), "12.3 GB".to_string())).collect();
        // Content width at window width `win`: the rail, the page margins, the device list and
        // its gap, and the card's padding.
        let card = |win: f32| win - crate::ui::RAIL_W - 2.0 * crate::ui::PAGE_PAD - LIST_W - GAP - 48.0;
        let (mut default, mut wide, mut cell) = (0, 0, Rect::NOTHING);
        ctx.run_ui(egui::RawInput::default(), |root| {
            let p = root.ctx().layer_painter(egui::LayerId::background());
            default = dl_layout(&p, card(1320.0), &facts);
            wide = dl_layout(&p, card(1584.0), &facts);
            cell = dl_cell(0.0, 0.0, card(1320.0), default, 8);
            assert_eq!(dl_layout(&p, card(1320.0), &facts[..8]), default, "the same columns as without it");
        })
        .drop_without_applying_deltas();
        assert_eq!(card(1320.0), 896.0);
        assert_eq!(default, 7, "two rows: 7 + 2, the hard faults and pages read together");
        assert_eq!(8 / default, 1, "the hard faults start the second row");
        assert_eq!(wide, 9, "one row");
        assert_eq!((cell.left(), cell.top()), (dl_cell(0.0, 0.0, card(1320.0), default, 7).right() + 12.0, 62.0));
    }

    /// A value wider than every heading widens the columns (#491): "15.2 GB / 35.6 GB" under
    /// "Committed" was cut off in English and Chinese. Another figure, or none, does not move the facts.
    #[test]
    fn facts_columns_leave_room_for_the_widest_value() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        let facts = |committed: &str| -> Vec<(String, String)> {
            [("In use", "12.3 GB"), ("Available", "19.4 GB"), ("Committed", committed), ("Cached", "8.1 GB"), ("Speed", "6000 MT/s"), ("Page file", "4.0 GB")]
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .to_vec()
        };
        ctx.run_ui(egui::RawInput::default(), |root| {
            let p = root.ctx().layer_painter(egui::LayerId::background());
            for w in (300..1300).step_by(10) {
                let w = w as f32;
                let items = facts("15.2 GB / 35.6 GB");
                let cols = dl_layout(&p, w, &items);
                for (i, (_, v)) in items.iter().enumerate() {
                    assert!(widgets::text_width(&p, v, theme::light(17.0)) <= dl_cell(0.0, 0.0, w, cols, i).width(), "{v} is cut off at {w} px in {cols} columns");
                }
                for other in ["11.1 GB / 35.6 GB", "9.8 GB / 35.6 GB", "\u{2014} / 35.6 GB"] {
                    assert_eq!(dl_layout(&p, w, &facts(other)), cols, "{other} at {w} px");
                }
            }
        })
        .drop_without_applying_deltas();
    }

    /// The "Cached" fact's hover text (#313): only when the cache as read is larger than the
    /// cache part of the bar.
    #[test]
    fn cache_note_only_when_the_bar_shows_less() {
        use crate::metrics::MemorySample;
        const GB: u64 = 1 << 30;
        let m = |cached: Option<u64>, available: u64, used_pct: Option<f32>| MemorySample { total: 16 * GB, available, used_pct, cached, ..Default::default() };
        // Larger than available: the bar shows 4 GB, the fact 7 GB.
        let larger = m(Some(7 * GB), 4 * GB, Some(75.0));
        assert!(cache_note_needed(&larger));
        let ([_, bar, _], _) = memory_split(&larger);
        assert_eq!((larger.cached_bytes().value(), bar.value()), (Some(7 * GB), Some(4 * GB)));
        assert!(cache_note_needed(&m(Some(4 * GB + 1), 4 * GB, Some(75.0))), "one byte larger");
        // Equal or smaller: the bar shows the cache as read.
        assert!(!cache_note_needed(&m(Some(4 * GB), 4 * GB, Some(75.0))), "equal");
        assert!(!cache_note_needed(&m(Some(3 * GB), 4 * GB, Some(75.0))), "smaller");
        assert!(!cache_note_needed(&m(Some(0), 4 * GB, Some(75.0))), "a read 0");
        // No reading of the cache, of the available memory, or of either.
        assert!(!cache_note_needed(&m(None, 4 * GB, Some(75.0))), "no cache reading");
        assert!(!cache_note_needed(&m(Some(7 * GB), 4 * GB, None)), "no reading of available memory");
        assert!(!cache_note_needed(&m(None, 4 * GB, None)), "neither");
        assert!(!cache_note_needed(&MemorySample::default()), "the placeholder");
    }

    /// A cache level in the CPU details (#313): a size as itself, "None" for a level the system
    /// lists none of, the dash for no reading, never "0 B".
    #[test]
    fn cache_facts_tell_none_from_no_reading() {
        use crate::pro::inventory::CacheSize;
        assert_eq!(cache_text(Lang::En, CacheSize::Bytes(32 << 20)), "32.0 MB");
        assert_eq!(cache_text(Lang::En, CacheSize::Bytes(48 << 10)), format_bytes((48u64 << 10) as f64));
        assert_eq!(cache_text(Lang::En, CacheSize::KnownNone), "None");
        assert_eq!(cache_text(Lang::En, CacheSize::NoneListed), "None listed");
        assert_eq!(cache_text(Lang::En, CacheSize::NoReading), NONE_TEXT);
        assert_eq!(cache_text(Lang::En, crate::pro::inventory::CpuDetails::default().l3), NONE_TEXT, "before the details are read");
    }

    /// The "Cores" figure beside the CPU graph (#313): the dash in place of cores or threads
    /// without a reading, the parts that were read kept (rule 34); the clock and the L3 size only
    /// where they are readings.
    #[test]
    fn cores_figure_waits_for_the_details() {
        use crate::pro::inventory::CacheSize;
        assert_eq!(cores_figure(0, 16, Some(4200), CacheSize::NoReading), "\u{2014} / 16T \u{b7} 4.20 GHz", "details not read yet");
        assert_eq!(cores_figure(0, 16, None, CacheSize::NoReading), "\u{2014} / 16T");
        assert_eq!(cores_figure(8, 0, Some(4200), CacheSize::Bytes(32 << 20)), "8C / \u{2014} \u{b7} 4.20 GHz \u{b7} L3 32.0 MB");
        assert_eq!(cores_figure(0, 0, None, CacheSize::NoReading), "\u{2014} / \u{2014}");
        assert_eq!(cores_figure(0, 0, Some(2400), CacheSize::NoReading), "\u{2014} / \u{2014} \u{b7} 2.40 GHz");
        assert_eq!(cores_figure(8, 16, None, CacheSize::NoReading), "8C / 16T");
        assert_eq!(cores_figure(8, 16, Some(4200), CacheSize::Bytes(32 << 20)), "8C / 16T \u{b7} 4.20 GHz \u{b7} L3 32.0 MB");
        assert_eq!(cores_figure(8, 16, None, CacheSize::Bytes(32 << 20)), "8C / 16T \u{b7} L3 32.0 MB");
        assert_eq!(cores_figure(4, 4, Some(2400), CacheSize::KnownNone), "4C / 4T \u{b7} 2.40 GHz");
        assert_eq!(cores_figure(4, 4, Some(2400), CacheSize::NoneListed), "4C / 4T \u{b7} 2.40 GHz");
        assert_eq!(cores_figure(4, 4, Some(2400), CacheSize::NoReading), "4C / 4T \u{b7} 2.40 GHz");
    }

    /// The "Sockets" figure (#313 review): only a reading, never a guessed "1 socket".
    #[test]
    fn sockets_figure_only_when_read() {
        assert_eq!(sockets_figure(Lang::En, 0), NONE_TEXT);
        assert_eq!(sockets_figure(Lang::En, 1), "1 socket");
        assert_eq!(sockets_figure(Lang::En, 2), "2 sockets");
        assert_eq!(sockets_figure(Lang::En, 4), "4 sockets");
    }

    #[test]
    fn unknown_values_read_as_not_reported() {
        assert_eq!(link_speed_text(Reading::measured(None)), "\u{2014}");
        assert_eq!(link_speed_text(Reading::measured(Some(1e9))), "1.0 Gb/s");
        assert_eq!(link_use_text(Reading::measured(None)), "\u{2014}");
        assert_eq!(link_use_text(Reading::measured(Some(2.5))), "2.50%");
        assert_eq!(temp_or_none(f32::NAN, |t| format!("{t}")), NONE_TEXT);
        assert_eq!(temp_or_none(41.0, |t| format!("{t:.0} C")), "41 C");
    }

    /// Thermals lists every reading; a held GPU temperature (its last reading) says so, a live
    /// one does not (rule 44).
    #[test]
    fn thermals_mark_a_held_gpu_temperature_only() {
        use crate::metrics::{GpuTempKind, GpuThermal, ThermalSample};
        let g = |label: &str, c, held| GpuThermal { label: label.into(), kind: GpuTempKind::Gpu, c, source: "WDDM", held };
        let t = ThermalSample { cpu: Some(("CPU".into(), 50.0)), gpu: vec![g("dGPU", 60.0, true), g("iGPU", 40.0, false)], zones: vec![("TZ00".into(), 30.0)], ..Default::default() };
        let rows = thermal_facts(Lang::En, &t, |c| format!("{c:.0} C"));
        let want = [("CPU", "50 C"), ("dGPU", "60 C \u{b7} held"), ("iGPU", "40 C"), ("TZ00", "30 C")];
        assert_eq!(rows, want.map(|(a, b)| (a.to_string(), b.to_string())));
    }

    #[test]
    fn gpu_memory_reads_use_and_size() {
        assert_eq!(gpu_memory(Lang::En, Some(237 << 20), Some(6 << 30)).as_deref(), Some("0.2 / 6.0 GB"));
        assert_eq!(gpu_memory(Lang::En, Some(237 << 20), None).as_deref(), Some("237.0 MB in use"));
        assert_eq!(gpu_memory(Lang::En, None, Some(16 << 30)).as_deref(), Some("16.0 GB total"));
        assert_eq!(gpu_memory(Lang::En, None, None), None);
    }

    #[test]
    fn gpu_temperatures_read_with_meaning_and_source() {
        let mut nv = GpuAdapter { name: "RTX 5070".into(), ..Default::default() };
        nv.offer_temp(GpuTempKind::Gpu, 52.0, "WDDM");
        nv.offer_temp(GpuTempKind::HotSpot, 64.0, "HWiNFO");
        let igpu = GpuAdapter { name: "Radeon".into(), ..Default::default() };
        let fmt = |t: f32| format!("{t:.0}\u{b0}C");
        let s = |rows: Vec<(String, String)>| rows.into_iter().map(|(l, v)| format!("{l}={v}")).collect::<Vec<_>>();
        assert_eq!(s(gpu_temp_facts(Lang::En, &[&nv], false, fmt)), ["Temperature=52\u{b0}C \u{b7} WDDM", "Hot spot=64\u{b0}C \u{b7} HWiNFO"]);
        assert_eq!(s(gpu_temp_facts(Lang::En, &[&igpu, &nv], true, fmt))[0], "RTX 5070 \u{b7} Temperature=52\u{b0}C \u{b7} WDDM");
        assert!(gpu_temp_facts(Lang::En, &[&igpu], false, fmt).is_empty(), "no reading, no row");
    }

    #[test]
    fn drive_temperatures_are_listed_where_reported() {
        use crate::metrics::drive_temp::DriveTemp;
        let t = |c: f32| Some(DriveTemp { c, sensors: vec![], warning_c: Some(70.0), critical_c: Some(80.0), source: "IOCTL" });
        let nvme = DiskDrive { title: "Disk 0 (C:)".into(), temperature: t(46.0), ..Default::default() };
        let hot = DiskDrive { title: "Disk 1 (D:)".into(), temperature: t(72.0), ..Default::default() };
        let usb = DiskDrive { title: "Disk 2 (E:)".into(), ..Default::default() };
        let c = |c: f32| format!("{c:.0} \u{b0}C");
        assert_eq!(drive_temp_facts(Lang::En, &[&nvme], false, c), [("Temperature".to_string(), "46 \u{b0}C".to_string(), DriveLevel::Normal)]);
        // Grouped: each disk that reports one, named; the one without has no row.
        let rows = drive_temp_facts(Lang::En, &[&nvme, &usb, &hot], true, c);
        assert_eq!(rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Disk 0 (C:) \u{b7} Temperature", "Disk 1 (D:) \u{b7} Temperature"]);
        assert_eq!(rows[1].2, DriveLevel::Warning);
        assert!(drive_temp_facts(Lang::En, &[&usb], false, c).is_empty());
        // The °F setting converts it as every other temperature.
        let f = |c: f32| format!("{:.0} \u{b0}F", super::super::to_fahrenheit(c));
        assert_eq!(drive_temp_facts(Lang::En, &[&nvme], false, f)[0].1, "115 \u{b0}F");
        let pal = theme::DARK;
        assert_eq!(drive_level_tint(DriveLevel::Normal, &pal), None);
        assert_eq!(drive_level_tint(DriveLevel::Critical, &pal), Some(theme::status(&pal).danger));
    }

    #[test]
    fn spans_read_naturally() {
        let s = Duration::from_secs(1);
        assert_eq!(span_text(Lang::En, samples_secs(61, Some(s))), "60 s");
        assert_eq!(span_text(Lang::En, samples_secs(961, Some(s))), "16 min");
        assert_eq!(span_text(Lang::En, samples_secs(10_000, Some(s))), "2.8 h");
        assert_eq!(span_text(Lang::En, samples_secs(10, None)), "history");
        assert_eq!(ago(Some(s), 185), "\u{2212}3:05");
    }

    /// "Top CPU consumers · N": by the sample times (#208). Evenly spaced, the same as counting
    /// samples; after a change of interval, the real time; a gap counts as the time it lasted;
    /// only what fits the scale of `cap` samples counts.
    #[test]
    fn top_consumer_spans_follow_the_sample_times() {
        use crate::metrics::{History, SampleStamps, Snapshot};
        let stamps = |times: &[(f64, f32)], cap: usize| {
            let mut h = History::new(64);
            let mut s = SampleStamps::default();
            for (k, (t, iv)) in times.iter().enumerate() {
                h.push_at(&Snapshot::default(), *t, Some(Duration::from_secs_f32(*iv)));
                assert!(s.take(&h, k as u64 + 1, cap));
            }
            s
        };
        let (one, two) = (Some(Duration::from_secs(1)), Some(Duration::from_secs(2)));
        let even = stamps(&(0..61).map(|i| (i as f64, 1.0)).collect::<Vec<_>>(), 60);
        for n in [0, 1, 2, 30, 60] {
            assert_eq!(top_secs(n, 60, even.clock(), one), samples_secs(n, one), "{n} samples");
        }
        assert_eq!(span_text(Lang::En, top_secs(60, 60, even.clock(), one)), "59 s");
        // 40 samples at 1 s, then 5 at 2 s (low-power mode): 49 s back, not 44 updates of 2 s.
        let mixed: Vec<_> = (0..40).map(|i| (i as f64, 1.0)).chain((1..=5).map(|i| (39.0 + 2.0 * i as f64, 2.0))).collect();
        let s = stamps(&mixed, 60);
        assert_eq!(top_secs(45, 60, s.clock(), two), Some(49.0));
        assert_eq!(samples_secs(45, two), Some(88.0), "what the label said before");
        // At 2 s the scale holds 30 samples (58 s): the older 1 s samples beyond it do not count.
        let s = stamps(&mixed, 30);
        assert_eq!(top_secs(30, 30, s.clock(), two), Some(34.0));
        // A pause of 100 s: the label says how far back the oldest sample shown is.
        let s = stamps(&[(0.0, 1.0), (1.0, 1.0), (101.0, 1.0), (102.0, 1.0)], 200);
        assert_eq!(top_secs(4, 200, s.clock(), one), Some(102.0));
        // Without stamps, the old count.
        assert_eq!(top_secs(10, 60, None, None), None);
        assert_eq!(top_secs(10, 60, None, one), Some(9.0));
    }

    #[test]
    fn the_newest_sample_is_age_zero() {
        let mut s = Series::new(8);
        for v in [1.0, 2.0, 3.0] {
            s.push(v);
        }
        assert_eq!((at(&s, 0), at(&s, 2), at(&s, 3)), (3.0, 1.0, 0.0));
    }

    #[test]
    fn rate_axes_end_at_zero() {
        let l = rate_labels(1024.0 * 1024.0);
        assert_eq!((l[0].as_str(), l[4].as_str()), ("1.0 MB/s", "0"));
    }
}
