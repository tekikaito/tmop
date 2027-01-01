//! The linked history of the Performance page: one selected sample for all its charts (the pointer shows it, a click holds
//! it, Esc lets go), the processes of that sample beside them, and small charts for the parts of a device. After pull
//! request #212 by Galygious.

use super::{gpu_memory, value_at, words, Act, PlotCtx, GAP, THERMAL_MAX_C};
use crate::metrics::process_history::{GpuRankings, Measured, Ranking, VISIBLE_PROCESSES};
use crate::metrics::reading::{pct0, NONE_TEXT};
use crate::i18n::Lang;
use crate::metrics::{DiskDrive, GpuAdapter, GpuTempKind, History, Series, SOURCES};
use crate::process::{format_bytes, format_rate};
use crate::tr;
use crate::ui::health::cpu_text;
use crate::ui::disk_drives::{drive_name, drive_title};
use crate::ui::{graph_map, kit, processes, table, theme, widgets, Device, FrameData};
use eframe::egui::{self, pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Stroke};

const ROW_H: f32 = 16.0;
const GROUP_H: f32 = VISIBLE_PROCESSES as f32 * ROW_H + 24.0;
const PANEL_H: f32 = 66.0 + 2.0 * GROUP_H;

/// The samples a chart of `device` can select.
#[derive(Clone, Copy)]
pub(super) struct Timeline {
    device: Device,
    /// The number of the newest sample, counted from the start.
    newest: u64,
    len: usize,
}

#[derive(Clone, Copy)]
struct Hovered {
    sample: u64,
    device: Device,
    chart: egui::Id,
    area: Rect,
    frame: u64,
}

#[derive(Clone, Copy, Default)]
struct Selection {
    pin: Option<u64>,
    /// A menu was open, or a text field had the keyboard, when the frame began: a click or Esc that closes it does no more.
    menu: bool,
    typing: bool,
    hover: Option<Hovered>,
}

/// The selected sample: how many samples back, and whether a click holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Picked {
    pub age: usize,
    pub pinned: bool,
}

impl Timeline {
    pub fn new(hist: &History, device: Device) -> Self {
        Self { device, newest: hist.cpu.pushed.saturating_sub(1), len: hist.cpu.values.len() }
    }

    fn id() -> egui::Id {
        egui::Id::unique("performance-sample")
    }

    fn age(self, sample: u64) -> Option<usize> {
        self.newest.checked_sub(sample).filter(|a| *a < self.len as u64).map(|a| a as usize)
    }

    fn resolve(self, s: Selection, frame: u64, pointer: Option<Pos2>) -> Option<Picked> {
        if let Some(age) = s.pin.and_then(|n| self.age(n)) {
            return Some(Picked { age, pinned: true });
        }
        let h = s.hover.filter(|h| h.device == self.device && frame.saturating_sub(h.frame) <= 1 && pointer.is_some_and(|p| h.area.contains(p)))?;
        Some(Picked { age: self.age(h.sample)?, pinned: false })
    }

    /// Once in each frame, before anything of the page is drawn: Esc lets go of the held sample on every device.
    pub fn begin(self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        let (menu, typing) = (egui::Popup::is_any_open(ctx), ctx.egui_wants_keyboard_input());
        let esc = processes::key_once(ctx, egui::Key::Escape) && table::keys_free(ctx);
        ui.data_mut(|d| {
            let s: &mut Selection = d.get_temp_mut_or_default(Self::id());
            // egui takes the keyboard from a field on Esc before the frame starts.
            let clear = esc && !s.typing;
            // A held sample that left the history holds nothing.
            s.pin = s.pin.filter(|n| !clear && self.age(*n).is_some());
            (s.menu, s.typing) = (menu, typing);
        });
    }

    /// The sample selected by any chart.
    pub fn current(self, ui: &egui::Ui) -> Option<Picked> {
        let pointer = ui.input(|i| i.pointer.hover_pos());
        self.resolve(ui.data(|d| d.get_temp(Self::id())).unwrap_or_default(), ui.ctx().cumulative_frame_nr(), pointer)
    }

    /// Takes the sample `hit` under the pointer on `chart`; a click holds it, or lets go of it when it is the held one.
    pub fn select(self, ui: &egui::Ui, chart: egui::Id, area: Rect, hit: Option<usize>, clicked: bool) -> Option<Picked> {
        let frame = ui.ctx().cumulative_frame_nr();
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let (before, after) = ui.data_mut(|d| {
            let mut s: Selection = d.get_temp(Self::id()).unwrap_or_default();
            let before = self.resolve(s, frame, pointer);
            let sample = hit.and_then(|age| self.newest.checked_sub(age as u64));
            match sample {
                Some(sample) => s.hover = Some(Hovered { sample, device: self.device, chart, area, frame }),
                None if s.hover.is_some_and(|h| h.chart == chart) => s.hover = None,
                None => {}
            }
            if let Some(n) = sample.filter(|_| clicked && !s.menu) {
                s.pin = (s.pin != Some(n)).then_some(n);
            }
            d.insert_temp(Self::id(), s);
            (before, self.resolve(s, frame, pointer))
        });
        if before != after {
            // The charts drawn earlier in this frame follow in the next one.
            ui.ctx().request_repaint();
        }
        after
    }
}

/// The line of a selected sample at `x` of a chart, with the point of each of `lines`.
pub(super) fn cursor(p: &egui::Painter, pal: &theme::Palette, gr: Rect, x: f32, age: usize, lines: &[(&Series, Color32, (f32, f32))]) {
    if x < gr.left() {
        return;
    }
    p.line_segment([pos2(x, gr.top()), pos2(x, gr.bottom())], Stroke::new(1.0_f32, pal.raise(0.3)));
    for (s, color, range) in lines {
        if let Some(v) = graph_map::value_at(&s.values, age) {
            let at = pos2(x, graph_map::YScale::new(*range).y(v, gr));
            p.circle_filled(at, 3.0, *color);
            p.circle_stroke(at, 3.0, Stroke::new(1.0_f32, pal.card));
        }
    }
}

/// How a live sparkline in `rect` places its samples (as `widgets::sparkline_timed` draws it).
fn spark_placement<'a>(fd: &'a FrameData<'_>, rect: Rect, s: &Series) -> graph_map::Placement<'a> {
    let (phase, glide) = widgets::spark_glide();
    let px = widgets::spark_px(rect.width(), s.capacity.max(s.values.len()));
    graph_map::Placement { clock: fd.hist.sample_clock(), axis: widgets::TimeAxis::new(rect.right(), rect.width(), px, 1), offset: graph_map::glide_offset(phase, glide, s.values.len()) }
}

/// The selected sample on a sparkline that only shows it.
pub(super) fn spark_cursor(p: &egui::Painter, fd: &FrameData<'_>, rect: Rect, lines: &[(&Series, Color32, (f32, f32))], age: usize) {
    let Some((first, ..)) = lines.first() else { return };
    let place = spark_placement(fd, rect, first);
    let u = place.clock.map_or(age as f32, |c| c.age(age));
    cursor(p, &fd.pal, rect, place.axis.x_of(u + place.offset).min(rect.right()), age, lines);
}

/// Where the pointer is on a chart, and whether it clicks there. The chart only hovers, so that a right-click opens the menu
/// of the card behind it; that card takes the click, and egui calls nothing else hovered in the frame of a click.
pub(super) fn pointer_on(ui: &egui::Ui, chart: &egui::Response) -> (Option<Pos2>, bool) {
    let clicked = chart.contains_pointer() && ui.input(|i| i.pointer.primary_clicked());
    (chart.hover_pos().or_else(|| ui.input(|i| i.pointer.interact_pos()).filter(|_| clicked)), clicked)
}

/// A sparkline a sample can be selected on.
pub(super) fn spark_chart(ui: &egui::Ui, fd: &FrameData<'_>, timeline: Option<Timeline>, id: egui::Id, rect: Rect, line: (&Series, Color32, (f32, f32)), fill: f32) {
    let p = ui.painter();
    widgets::sparkline_timed(p, rect, &[line], fill, false, fd.hist.sample_clock());
    let Some(t) = timeline else { return };
    let resp = ui.interact(rect, id, Sense::hover());
    let (pointer, clicked) = pointer_on(ui, &resp);
    let hit = pointer.and_then(|pos| graph_map::hover(&spark_placement(fd, rect, line.0), line.0.values.len(), pos.x)).map(|h| h.age);
    if let Some(picked) = t.select(ui, id, rect, hit, clicked) {
        spark_cursor(p, fd, rect, &[line], picked.age);
    }
}

/// Width of a device's own facts beside its processes: all of `w` where they go below.
pub(super) fn left_width(w: f32) -> f32 {
    if w >= 760.0 { ((w - GAP) * 0.62).round() } else { w }
}

struct Group<'a> {
    title: &'a str,
    rows: Option<&'a Ranking>,
    /// Shown without rows, and without a ranking.
    none: &'a str,
    text: &'a dyn Fn(f64) -> String,
}

/// The processes of the selected sample (else the newest) beside or below the facts of a card that end at `bottom`.
/// Returns where the two end.
#[allow(clippy::too_many_arguments)]
pub(super) fn processes(ui: &egui::Ui, fd: &FrameData<'_>, device: Device, gpu: Option<&GpuAdapter>, top: Pos2, w: f32, bottom: f32, act: &mut Option<Act>) -> f32 {
    let lang = fd.lang;
    let left_w = left_width(w);
    let rect = if left_w < w { Rect::from_min_size(pos2(top.x + left_w + GAP, top.y), vec2(w - left_w - GAP, PANEL_H)) } else { Rect::from_min_size(pos2(top.x, bottom + GAP), vec2(w, PANEL_H)) };
    let picked = Timeline::new(fd.hist, device).current(ui);
    // The newest sample is no sample of now once it is too old (rule 258); a selected one is of its own time.
    let sample = if picked.is_none() && fd.age.is_gone() { None } else { fd.hist.linked.rankings_at(picked.map_or(0, |s| s.age)) };
    let (bytes, rate) = (|v: f64| format_bytes(v), |v: f64| format_rate(v));
    let more = |v: f64| format!("+{}", format_bytes(v));
    let share = |v: f64| cpu_text(v as f32);
    let none = tr!(lang, linked_none);
    let unread = tr!(lang, linked_not_recorded);
    let of_all = |t: &str| format!("{t} \u{b7} {}", tr!(lang, linked_all_drives));
    let (read, write) = (of_all(tr!(lang, disk_read)), of_all(tr!(lang, disk_write)));
    let (title, groups) = match device {
        Device::Memory => (
            tr!(lang, linked_memory),
            [
                Group { title: tr!(lang, linked_memory_most), rows: sample.and_then(|s| s.memory.as_ref()), none: unread, text: &bytes },
                Group { title: tr!(lang, linked_memory_growth), rows: sample.and_then(|s| s.memory_growth.as_ref()), none: tr!(lang, linked_no_comparison), text: &more },
            ],
        ),
        Device::Gpu => {
            let card: Option<&GpuRankings> = gpu.zip(sample).and_then(|(a, s)| s.gpu_adapters.iter().find(|g| g.0 == a.id)).map(|g| &g.1);
            let used = if gpu.is_some() { card.and_then(|c| c.utilization.as_ref()) } else { sample.and_then(|s| s.gpu.as_ref()) };
            // Read only while the page shows it (`gpu_detail_shown`).
            let memory = if gpu.is_none() { tr!(lang, linked_one_gpu) } else if crate::metrics::gpu_detail() { unread } else { tr!(lang, linked_open_activity) };
            (
                tr!(lang, linked_gpu),
                [
                    Group { title: tr!(lang, utilization), rows: used, none: unread, text: &share },
                    Group { title: tr!(lang, dedicated_memory), rows: card.and_then(|c| c.dedicated.as_ref()), none: memory, text: &bytes },
                ],
            )
        }
        Device::Network => {
            (tr!(lang, linked_network), [Group { title: tr!(lang, receive), rows: sample.and_then(|s| s.receive.as_ref()), none: unread, text: &rate }, Group { title: tr!(lang, send_rate), rows: sample.and_then(|s| s.send.as_ref()), none: unread, text: &rate }])
        }
        Device::Thermal => (
            tr!(lang, linked_thermal),
            [Group { title: "CPU", rows: sample.and_then(|s| s.cpu.as_ref()), none: unread, text: &share }, Group { title: "GPU", rows: sample.and_then(|s| s.gpu.as_ref()), none: unread, text: &share }],
        ),
        _ => (
            tr!(lang, linked_disk),
            [Group { title: &read, rows: sample.and_then(|s| s.read.as_ref()), none: unread, text: &rate }, Group { title: &write, rows: sample.and_then(|s| s.write.as_ref()), none: unread, text: &rate }],
        ),
    };
    let p = ui.painter();
    // Why there are no network figures now, in the words of the Processes page: a card of its own height.
    let why = (device == Device::Network && groups[0].rows.is_none()).then(|| processes::net_reason_text(lang, &crate::process::netio::state())).flatten();
    let rect = if why.is_some() { rect.with_max_y(rect.top() + 120.0) } else { rect };
    let mut area = kit::section_card(p, rect, &fd.pal, title, "");
    if let Some(why) = why {
        widgets::text_wrapped(p, area.min, &why, theme::ui(12.0), fd.pal.text_dim, area.width(), 4);
        return bottom.max(rect.bottom());
    }
    for (i, g) in groups.into_iter().enumerate() {
        // Which sample: below the title, which needs the whole width in some languages.
        let right = if i == 0 { p.text(area.right_top(), Align2::RIGHT_TOP, picked_text(fd, picked), theme::mono(11.0), fd.pal.text_faint).left() - 10.0 } else { area.right() };
        widgets::text_fit(p, area.min, Align2::LEFT_TOP, g.title, theme::semibold(11.0), fd.pal.text_faint, right - area.left());
        let rows = Rect::from_min_size(area.min + vec2(0.0, 18.0), vec2(area.width(), ROW_H * VISIBLE_PROCESSES as f32));
        ranked_rows(ui, fd, rows, g.title, g.rows, if g.rows.is_some() { none } else { g.none }, ROW_H, g.text, act);
        area.min.y += GROUP_H;
    }
    bottom.max(rect.bottom())
}

/// What a list of processes stands for: the newest sample, the one under the pointer or the held one.
pub(super) fn picked_text(fd: &FrameData<'_>, picked: Option<Picked>) -> &'static str {
    match picked {
        None => tr!(fd.lang, linked_latest),
        Some(Picked { pinned: false, .. }) => tr!(fd.lang, linked_at_pointer),
        Some(_) => tr!(fd.lang, linked_held),
    }
}

/// The processes of a ranking. A click shows one that still runs on the Processes page.
#[allow(clippy::too_many_arguments)]
pub(super) fn ranked_rows(ui: &egui::Ui, fd: &FrameData<'_>, area: Rect, group: &str, rows: Option<&Ranking>, none: &str, row_h: f32, text: &dyn Fn(f64) -> String, act: &mut Option<Act>) {
    let (p, pal) = (ui.painter(), &fd.pal);
    let me = std::process::id();
    let fits = ((area.height() / row_h).floor() as usize).min(VISIBLE_PROCESSES);
    let shown: Vec<_> = rows.into_iter().flatten().filter(|r| fd.show_self || r.pid != me).take(fits).collect();
    if shown.is_empty() {
        widgets::text_wrapped(p, area.min, none, theme::ui(11.0), pal.text_faint, area.width(), 3);
    }
    for (i, r) in shown.into_iter().enumerate() {
        let key = (r.pid, r.create_time);
        let rect = Rect::from_min_size(pos2(area.left(), area.top() + i as f32 * row_h), vec2(area.width(), row_h));
        let y = rect.center().y;
        let live = r.create_time != 0 && fd.rows.iter().any(|l| (l.pid, l.create_time) == key);
        let resp = ui.interact(rect, ui.scope_id().with(("ranked", group, key)), Sense::click());
        if resp.hovered() && live {
            p.rect_filled(rect, 4.0, pal.raise(0.05));
        }
        if resp.clicked() && live {
            *act = Some(Act::Select(key.0, key.1));
        }
        if live {
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!(fd.lang, linked_show));
        } else if r.create_time != 0 {
            resp.on_hover_text(tr!(fd.lang, compact_exited));
        }
        let value = p.text(pos2(area.right(), y), Align2::RIGHT_CENTER, text(r.value), theme::mono(11.0), fd.value_pal().text);
        widgets::text_fit(p, pos2(area.left(), y), Align2::LEFT_CENTER, &r.name, theme::ui(12.0), if live { pal.text } else { pal.text_faint }, value.left() - area.left() - 10.0);
    }
}

struct Mini<'a> {
    id: &'a str,
    label: String,
    series: &'a Series,
    top: f32,
}

/// A small chart for each engine in use and each memory of GPU `a`. Returns the height.
pub(super) fn gpu_charts(ui: &egui::Ui, fd: &FrameData<'_>, pc: &PlotCtx<'_>, at: Pos2, w: f32, a: &GpuAdapter) -> f32 {
    let Some(parts) = fd.hist.linked.gpu(&a.id) else { return 0.0 };
    // Cards report a dozen engine types; those that did nothing in the whole history are left out.
    const ALWAYS: [&str; 3] = ["3D", "VideoDecode", "VideoEncode"];
    let mut engines: Vec<Mini<'_>> = parts.engines.iter().filter(|(n, s)| ALWAYS.contains(&n.as_str()) || s.max() > 0.0).map(|(n, series)| Mini { id: n, label: n.clone(), series, top: 100.0 }).collect();
    engines.sort_by_key(|m| ALWAYS.iter().position(|n| *n == m.id).unwrap_or(ALWAYS.len()));
    let top = |s: &Series, total: Option<u64>| (total.unwrap_or(0) as f32).max(s.max()).max(1.0);
    let shared = if a.unified { tr!(fd.lang, unified_memory) } else { tr!(fd.lang, shared_memory) };
    let memory: Vec<Mini<'_>> = [(tr!(fd.lang, dedicated_memory), "dedicated", &parts.dedicated, a.dedicated_used, a.dedicated_total), (shared, "shared", &parts.shared, a.shared_used, a.shared_total)]
        .into_iter()
        .filter(|m| gpu_memory(fd.lang, m.3, m.4).is_some())
        .map(|(label, id, series, _, total)| Mini { id, label: label.to_string(), series, top: top(series, total) })
        .collect();
    let color = fd.metric("gpu");
    let mut h = mini_charts(ui, fd, pc, at, w, 3, &engines, color, &|s, age| value_at(s, age).text(pct0));
    h += mini_charts(ui, fd, pc, at + vec2(0.0, h), w, 2, &memory, color, &|s, age| value_at(s, age).text(|b| format_bytes(b as f64)));
    h
}

fn sensor_label(lang: Lang, what: &Measured) -> String {
    match what {
        Measured::Cpu => "CPU".to_string(),
        Measured::Gpu(card, kind) => {
            let gpu = card.map_or_else(|| "GPU".to_string(), |i| format!("GPU {i}"));
            if *kind == GpuTempKind::Gpu { gpu } else { format!("{gpu} \u{b7} {}", words::gpu_kind(lang, *kind)) }
        }
        Measured::Drive(name, title) => {
            let d = DiskDrive { name: name.clone(), title: title.clone(), ..Default::default() };
            if title.is_empty() { drive_name(lang, &d) } else { drive_title(lang, &d) }
        }
        Measured::Zone(name) => format!("{name} \u{b7} {}", words::temperature_source(lang, SOURCES.sensor)),
    }
}

/// A small chart for each temperature sensor. Returns the height.
pub(super) fn sensor_charts(ui: &egui::Ui, fd: &FrameData<'_>, pc: &PlotCtx<'_>, pos: Pos2, w: f32, temp: &dyn Fn(f32) -> String) -> f32 {
    let charts: Vec<Mini<'_>> = fd.hist.linked.sensors.iter().filter(|(_, s)| s.values.values.iter().any(|v| v.is_finite())).map(|(id, s)| Mini { id, label: sensor_label(fd.lang, &s.what), series: &s.values, top: THERMAL_MAX_C }).collect();
    mini_charts(ui, fd, pc, pos, w, 3, &charts, fd.metric("thermal"), &|s, age| value_at(s, age).text(temp))
}

#[allow(clippy::too_many_arguments)]
fn mini_charts(ui: &egui::Ui, fd: &FrameData<'_>, pc: &PlotCtx<'_>, at: Pos2, w: f32, max_cols: usize, charts: &[Mini<'_>], color: Color32, text: &dyn Fn(&Series, usize) -> String) -> f32 {
    const CELL_H: f32 = 74.0;
    const CELL_GAP: f32 = 8.0;
    if charts.is_empty() {
        return 0.0;
    }
    let (p, pal) = (ui.painter(), &fd.pal);
    let cols = (((w + CELL_GAP) / 204.0).floor() as usize).clamp(1, max_cols.min(charts.len()));
    let cell_w = (w - CELL_GAP * (cols - 1) as f32) / cols as f32;
    let picked = pc.timeline.and_then(|t| t.current(ui));
    let gone = picked.is_none() && fd.age.is_gone();
    let age = picked.map_or(0, |s| s.age);
    for (i, m) in charts.iter().enumerate() {
        let cell = Rect::from_min_size(at + vec2((i % cols) as f32 * (cell_w + CELL_GAP), (i / cols) as f32 * (CELL_H + CELL_GAP)), vec2(cell_w, CELL_H));
        p.rect_filled(cell, 6.0, pal.well());
        p.rect_stroke(cell, 6.0, Stroke::new(1.0_f32, pal.row_rule()), egui::StrokeKind::Outside);
        let value = p.text(cell.right_top() + vec2(-8.0, 7.0), Align2::RIGHT_TOP, if gone { NONE_TEXT.to_string() } else { text(m.series, age) }, theme::mono(11.0), fd.value_pal().text);
        widgets::text_fit(p, cell.left_top() + vec2(8.0, 7.0), Align2::LEFT_TOP, &m.label, theme::ui(11.0), pal.text_dim, value.left() - cell.left() - 18.0);
        let trace = Rect::from_min_max(cell.min + vec2(8.0, 25.0), cell.max - vec2(8.0, 7.0));
        spark_chart(ui, fd, pc.timeline, ui.scope_id().with(("mini", m.id)), trace, (m.series, color, (0.0, m.top)), 0.18);
    }
    charts.len().div_ceil(cols) as f32 * (CELL_H + CELL_GAP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::Snapshot;

    /// A click holds one sample for every device, it ages with the history, and Esc lets go.
    #[test]
    fn a_held_sample_follows_across_devices() {
        let mut h = History::new(8);
        (0..5).for_each(|_| h.push(&Snapshot::default()));
        let ctx = egui::Context::default();
        let area = Rect::from_min_size(pos2(20.0, 20.0), vec2(80.0, 60.0));
        let id = egui::Id::unique("a chart");
        let held = |age| Some(Picked { age, pinned: true });
        ctx.run_ui(egui::RawInput::default(), |ui| {
            assert_eq!(Timeline::new(&h, Device::Cpu).select(ui, id, area, Some(2), true), held(2));
            assert_eq!(Timeline::new(&h, Device::Gpu).current(ui), held(2));
        })
        .drop_without_applying_deltas();
        h.push(&Snapshot::default());
        ctx.run_ui(egui::RawInput::default(), |ui| assert_eq!(Timeline::new(&h, Device::Disk).current(ui), held(3))).drop_without_applying_deltas();
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        ctx.run_ui(egui::RawInput { events: vec![esc], ..Default::default() }, |ui| {
            Timeline::new(&h, Device::Docker).begin(ui);
            assert_eq!(Timeline::new(&h, Device::Thermal).current(ui), None);
        })
        .drop_without_applying_deltas();
        // One that left the history is not replaced by another.
        ctx.run_ui(egui::RawInput::default(), |ui| assert_eq!(Timeline::new(&h, Device::Cpu).select(ui, id, area, Some(0), true), held(0))).drop_without_applying_deltas();
        (0..8).for_each(|_| h.push(&Snapshot::default()));
        ctx.run_ui(egui::RawInput::default(), |ui| assert_eq!(Timeline::new(&h, Device::Cpu).current(ui), None)).drop_without_applying_deltas();
    }
}
