//! The GPU context menu and "GPU activity": each GPU's figures and what each process uses of it.

use super::kit;
use super::table::{self, Cell, Col, TableState, HEADER_H, ROW_H};
use super::widgets::{Button, ButtonSize};
use super::{App, Device, FrameData, Page};
use crate::metrics::{GpuAdapter, GpuProcessUsage};
use crate::metrics::reading::pct0;
use crate::process::format_bytes;
use eframe::egui::{self, pos2, vec2, Rect};
use std::collections::HashMap;

const DASH: &str = crate::metrics::reading::NONE_TEXT;
const PROCESS_TABLE_H: f32 = 320.0;
const OVERVIEW_COLS: [Col; 6] = [Col::text("GPU", 300.0), Col::num("Utilization", 112.0), Col::num("Dedicated memory", 170.0), Col::num("Temperature", 100.0), Col::num("Power", 80.0), Col::num("Clock", 90.0)];
const PROCESS_COLS: [Col; 7] = [Col::text("Process", 190.0), Col::num("PID", 70.0), Col::text("GPU", 190.0), Col::num("Utilization", 112.0), Col::text("Engines", 170.0), Col::num("Dedicated", 90.0), Col::num("Shared", 90.0)];
/// Below this the wide columns would have to scroll sideways; above it the table fits them.
const NARROW_BELOW: f32 = 700.0;
/// For a detail area too small for the above (down to the minimum window): short titles, and the
/// figures that must stay readable keep their room.
const OVERVIEW_NARROW: [Col; 6] = [Col::text("GPU", 150.0), Col::num("Util.", 52.0), Col::num("Memory", 80.0), Col::num("Temp", 56.0), Col::num("Power", 52.0), Col::num("Clock", 72.0)];
const PROCESS_NARROW: [Col; 7] = [Col::text("Process", 92.0), Col::num("PID", 54.0), Col::text("GPU", 52.0), Col::num("Util.", 56.0), Col::text("Engines", 74.0), Col::num("Ded.", 68.0), Col::num("Shared", 68.0)];
/// Busiest first, as the demanding processes are what the table is opened for.
const UTILIZATION_COL: usize = 3;

/// What the GPU context menu asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuMenu {
    Separated(bool),
    Activity(bool),
}

/// Fills a context menu of the GPU section.
pub fn gpu_menu(ui: &mut egui::Ui, fd: &FrameData<'_>, activity: bool) -> Option<GpuMenu> {
    let mut out = None;
    let label = if fd.gpus_separated { "Show GPUs grouped" } else { "Show GPUs separately" };
    let toggle = ui.add_enabled(fd.snap.gpu.adapters.len() >= 2, egui::Button::new(super::theme::button_text(label))).on_disabled_hover_text("TMOP found only one GPU");
    if toggle.clicked() {
        out = Some(GpuMenu::Separated(!fd.gpus_separated));
    }
    if ui.button(super::theme::button_text(if activity { "Hide GPU activity" } else { "View GPU activity" })).clicked() {
        out = Some(GpuMenu::Activity(!activity));
    }
    if out.is_some() {
        ui.close();
    }
    out
}

/// "GPU 0 · NVIDIA GeForce RTX 4090".
pub fn adapter_title(index: usize, a: &GpuAdapter) -> String {
    format!("GPU {index} \u{b7} {}", a.name)
}

fn opt<T>(v: Option<T>, f: impl FnOnce(T) -> String) -> String {
    v.map_or_else(|| DASH.to_string(), f)
}

/// The Engines cell of a process and whether it is dimmed, or `None` when the process has no
/// engine reading at all (only its memory was read): the cell then shows "—" (rule 42) and sorts
/// after every process with one in both directions (rule 48).
///
/// With engine readings, the engines whose figure shows as 1 % or more are listed in the order
/// given (busiest first), each as "3D 85%", joined by " · ", not dimmed. When every engine shows
/// as 0 % (all below 0.5 %), the process was read and is idle: the cell shows its busiest engine
/// with "0%" ("3D 0%"), dimmed, in the same format as a busy one, never "—" (rules 34 and 42; as
/// an idle app in the Summary's Top consumers, #307). Whether an engine counts as at work follows
/// the text shown, so a figure that prints "0%" is never listed as busy. A reading of -0.0 shows
/// as "0%". Of idle engines with the same figure (all at 0, say) the first in the list is named,
/// the one the busy case would list first, never the alphabetically last one.
///
/// An engine value that is not finite (NaN, infinite) or below 0 is no reading for that engine:
/// it is left out, never shown as "3D -3%" or "3D NaN%" (rule 33). If no engine is left, the
/// process has no engine reading ("—"). The readers filter such values already
/// (`windecode::engine_uses`); this does not rely on it.
pub fn engines_text(p: &GpuProcessUsage) -> Option<(String, bool)> {
    let pct = |v: f32| format!("{:.0}%", v + 0.0);
    let zero = pct(0.0);
    let read = || p.engines.iter().filter(|e| e.1.is_finite() && e.1 >= 0.0);
    let busy: Vec<String> = read().filter(|e| pct(e.1) != zero).map(|(e, v)| format!("{e} {}", pct(*v))).collect();
    if !busy.is_empty() {
        return Some((busy.join(" \u{b7} "), false));
    }
    // The busiest; on a tie the first (`reduce` keeps the earlier of equal ones).
    read().reduce(|best, e| if e.1 > best.1 { e } else { best }).map(|(e, v)| (format!("{e} {}", pct(*v)), true))
}

/// The order of two GPUs in the overview by column `col` (1 utilisation, 2 the memory in use the
/// cell shows ([`overview_memory_used`]), 3 temperature, 4 power, 5 clock, else the name, case
/// ignored). `TableState::sort` uses it
/// as it is for an ascending sort (`desc` false) and reverses it for a descending one (`desc`
/// true), so a GPU without a reading compares above every reading, a reading of 0 included, in an
/// ascending sort and below every reading in a descending one: after the reversal it is last
/// either way (rule 48). Two GPUs without a reading tie.
fn overview_order(a: &GpuAdapter, b: &GpuAdapter, col: usize, desc: bool) -> std::cmp::Ordering {
    match col {
        1 => table::cmp_opt(a.utilization_pct, b.utilization_pct, desc, f32::total_cmp),
        2 => table::cmp_opt(overview_memory_used(a), overview_memory_used(b), desc, u64::cmp),
        3 => table::cmp_opt(a.temperature_c, b.temperature_c, desc, f32::total_cmp),
        4 => table::cmp_opt(a.power_w, b.power_w, desc, f32::total_cmp),
        5 => table::cmp_opt(a.clock_mhz, b.clock_mhz, desc, u32::cmp),
        _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
    }
}

/// The indices of `adapters` in the order the overview lists them: the final order for the
/// column and direction of `state`.
fn overview_sorted(adapters: &[GpuAdapter], state: &TableState) -> Vec<usize> {
    let mut order: Vec<usize> = (0..adapters.len()).collect();
    state.sort(adapters, &mut order, |a, b, col| overview_order(a, b, col, state.desc));
    order
}

/// The memory in use the overview's memory column shows for a GPU, and sorts it by: for unified
/// memory (Apple Silicon) the unified memory in use (the shared figure, never a dedicated one,
/// rule 43), otherwise the dedicated memory in use; `None` without a reading (rule 42). The cell
/// ([`overview_memory`]) and the sort ([`overview_order`]) both take it from here, so the column
/// sorts by the figure it shows.
fn overview_memory_used(a: &GpuAdapter) -> Option<u64> {
    if a.unified {
        a.shared_used
    } else {
        a.dedicated_used
    }
}

/// The overview's memory cell: the memory in use of [`overview_memory_used`], "used / total"
/// where the GPU is not unified, both are known and the table is wide, and a dash without a
/// reading, never "0 B" (rule 42).
fn overview_memory(a: &GpuAdapter, narrow: bool) -> String {
    let used = overview_memory_used(a);
    match (used, a.dedicated_total) {
        (Some(u), Some(t)) if !a.unified && !narrow => format!("{} / {}", format_bytes(u as f64), format_bytes(t as f64)),
        (u, _) => opt(u, |u| format_bytes(u as f64)),
    }
}

/// One line of the process table.
struct Line<'a> {
    usage: &'a GpuProcessUsage,
    name: String,
    gpu: String,
    created: Option<i64>,
}

/// The order of two process lines by column `col`. Memory in use and engines without a reading
/// come after every figure in both directions (rule 48; `desc` as for [`overview_order`]);
/// engines with a reading sort by their text. Lines equal in that column fall back to the name
/// (case ignored), then the PID, then the GPU's id (one process can use two GPUs), as the
/// Processes page falls back to the name and PID: a total order, so equal lines (several idle
/// processes with the same Engines text, say) keep a fixed order whatever order the system
/// listed them in, and the table does not shuffle between samples (rule 48). The fallback is
/// reversed with the rest in a descending sort, as on the Processes page.
fn compare(a: &Line<'_>, b: &Line<'_>, col: usize, desc: bool) -> std::cmp::Ordering {
    let (ua, ub) = (a.usage, b.usage);
    compare_column(a, b, col, desc)
        .then_with(|| table::cmp_str(&a.name, &b.name))
        .then_with(|| ua.pid.cmp(&ub.pid))
        .then_with(|| ua.gpu_id.cmp(&ub.gpu_id))
}

/// The order of two process lines by column `col` alone (see [`compare`]).
fn compare_column(a: &Line<'_>, b: &Line<'_>, col: usize, desc: bool) -> std::cmp::Ordering {
    let (ua, ub) = (a.usage, b.usage);
    match col {
        0 => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        1 => ua.pid.cmp(&ub.pid),
        2 => a.gpu.cmp(&b.gpu),
        UTILIZATION_COL => ua.utilization_pct.total_cmp(&ub.utilization_pct),
        4 => table::cmp_opt(engines_text(ua).map(|e| e.0), engines_text(ub).map(|e| e.0), desc, String::cmp),
        5 => table::cmp_opt(ua.dedicated, ub.dedicated, desc, u64::cmp),
        _ => table::cmp_opt(ua.shared, ub.shared, desc, u64::cmp),
    }
}

/// The indices of `lines` in the order the process table lists them (the final order).
fn lines_sorted(lines: &[Line<'_>], state: &TableState) -> Vec<usize> {
    let mut order: Vec<usize> = (0..lines.len()).collect();
    state.sort(lines, &mut order, |a, b, col| compare(a, b, col, state.desc));
    order
}

impl App {
    pub fn apply_gpu_menu(&mut self, m: GpuMenu) {
        match m {
            GpuMenu::Separated(on) => {
                self.settings.window.gpus_separated = on;
                self.settings_dirty = true;
            }
            GpuMenu::Activity(on) => {
                self.perf.gpu_activity = on;
                if on {
                    self.device = Device::Gpu;
                    self.page = Page::Performance;
                }
            }
        }
    }

    /// The activity section. Returns its height and the process double-clicked, if any.
    pub fn gpu_activity(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>, x: f32, y: f32, w: f32) -> (f32, Option<(u32, i64)>) {
        let pal = fd.pal;
        let p = ui.painter().clone();
        let s = &fd.snap.gpu;
        let supported = self.caps.proc.gpu;
        let overview_h = HEADER_H + s.adapters.len().max(1) as f32 * ROW_H + 2.0;
        let body_h = overview_h + 14.0 + if supported { PROCESS_TABLE_H } else { 56.0 };
        let rect = Rect::from_min_size(pos2(x, y), vec2(w, 40.0 + body_h + 18.0));
        let c = kit::section_card(&p, rect, &pal, "GPU activity", "");
        let close = Rect::from_min_size(pos2(rect.right() - 22.0 - 68.0, rect.top() + 10.0), vec2(68.0, 26.0));
        if kit::row_ui(ui, close, |ui| Button::ghost("Hide").size(ButtonSize::Compact).show(ui, &pal).clicked()) {
            self.perf.gpu_activity = false;
        }

        let narrow = c.width() < NARROW_BELOW;
        let index: HashMap<&str, usize> = s.adapters.iter().enumerate().map(|(i, a)| (a.id.as_str(), i)).collect();
        let order = overview_sorted(&s.adapters, &self.perf.gpu_overview_table);
        let overview =Rect::from_min_size(c.min, vec2(c.width(), overview_h));
        let temps: Vec<String> = s.adapters.iter().map(|a| a.temperature().text(|t| self.temp(t))).collect();
        let cell = |i: usize, col: usize| {
            let a = &s.adapters[i];
            Cell::new(match col {
                0 => adapter_title(i, a),
                1 => a.utilization().text(pct0),
                2 => overview_memory(a, narrow),
                3 => temps[i].clone(),
                4 => a.power().text(|w| format!("{w:.0} W")),
                _ => a.clock().text(|m| format!("{m} MHz")),
            })
        };
        let (mut cols, id) = if narrow { (OVERVIEW_NARROW, "gpu-overview-narrow") } else { (OVERVIEW_COLS, "gpu-overview") };
        if s.unified() {
            cols[2] = Col::num(if narrow { "Memory" } else { "Unified memory" }, cols[2].width);
        }
        table::show(ui, overview, id, &pal, &cols, &order,&mut self.perf.gpu_overview_table, &|i| i.to_string(), &cell, &mut self.icons);

        let below = Rect::from_min_size(pos2(c.left(), overview.bottom() + 14.0), vec2(c.width(), body_h - overview_h - 14.0));
        if !supported {
            kit::empty_state(&p, below, &pal, "This system reports no per-process GPU usage");
            return (rect.height(), None);
        }
        let by_pid: HashMap<u32, (&str, i64)> = fd.rows.iter().map(|r| (r.pid, (r.name.as_str(), r.create_time))).collect();
        let lines: Vec<Line<'_>> = s
            .processes
            .iter()
            .map(|u| {
                let row = by_pid.get(&u.pid);
                let gpu = index.get(u.gpu_id.as_str()).map_or_else(|| "GPU".to_string(), |i| if narrow { i.to_string() } else { adapter_title(*i, &s.adapters[*i]) });
                Line { usage: u, name: row.map_or_else(|| format!("Process {}", u.pid), |r| r.0.to_string()), gpu, created: row.map(|r| r.1) }
            })
            .collect();
        let state = self.perf.gpu_table.get_or_insert_with(|| TableState::sorted_by(UTILIZATION_COL, true));
        let order = lines_sorted(&lines, state);
        let bytes = |v: Option<u64>| opt(v, |b| format_bytes(b as f64));
        let cell = |i: usize, col: usize| {
            let l = &lines[i];
            let text = match col {
                0 => l.name.clone(),
                1 => l.usage.pid.to_string(),
                2 => l.gpu.clone(),
                UTILIZATION_COL => format!("{:.1}%", l.usage.utilization_pct),
                4 => match engines_text(l.usage) {
                    Some((t, true)) => return Cell::new(t).color(pal.text_faint),
                    Some((t, false)) => t,
                    None => DASH.to_string(),
                },
                5 => bytes(l.usage.dedicated),
                _ => bytes(l.usage.shared),
            };
            Cell::new(text)
        };
        let key = |i: usize| format!("{}:{}", lines[i].usage.pid, lines[i].usage.gpu_id);
        let (cols, id) = if narrow { (&PROCESS_NARROW, "gpu-processes-narrow") } else { (&PROCESS_COLS, "gpu-processes") };
        let opened = table::show(ui, below, id, &pal, cols, &order, state,&key, &cell, &mut self.icons);
        if lines.is_empty() {
            kit::empty_state(&p, below, &pal, "Waiting for GPU activity");
        }
        (rect.height(), opened.and_then(|i| lines[i].created.map(|c| (lines[i].usage.pid, c))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Engines cell: the engines at work; a read but idle process as its busiest engine at
    /// "0%", dimmed; "—" (`None`) only without any engine reading (rules 34, 42).
    #[test]
    fn engine_text_lists_those_at_work() {
        let with = |e: &[(&str, f32)]| GpuProcessUsage { engines: e.iter().map(|(n, v)| (n.to_string(), *v)).collect(), ..Default::default() };
        let busy = |t: &str| Some((t.to_string(), false));
        let idle = |t: &str| Some((t.to_string(), true));
        assert_eq!(engines_text(&with(&[("3D", 85.0), ("Copy", 2.4), ("VideoDecode", 0.1)])), busy("3D 85% \u{b7} Copy 2%"));
        assert_eq!(engines_text(&with(&[])), None, "no engine reading: the dash");
        // Read and idle: the busiest engine at 0 %, dimmed, never the dash.
        assert_eq!(engines_text(&with(&[("Copy", 0.1), ("3D", 0.4), ("VideoDecode", 0.0)])), idle("3D 0%"));
        assert_eq!(engines_text(&with(&[("3D", 0.0)])), idle("3D 0%"), "a reading of 0");
        assert_eq!(engines_text(&with(&[("3D", -0.0)])), idle("3D 0%"), "-0.0 is 0");
        // The edge follows the text: 0.5 prints "0%" (idle), just above prints "1%" (at work).
        assert_eq!(engines_text(&with(&[("3D", 0.5)])), idle("3D 0%"));
        assert_eq!(engines_text(&with(&[("3D", 0.51)])), busy("3D 1%"));
        assert_eq!(engines_text(&with(&[("3D", 12.0), ("Copy", 0.4)])), busy("3D 12%"), "an idle engine beside a busy one is left out");
    }

    /// A fully idle process names the busiest engine, and of equal ones the first in the list
    /// (the one the busy case lists first), not the last.
    #[test]
    fn idle_engine_ties_name_the_first() {
        let with = |e: &[(&str, f32)]| GpuProcessUsage { engines: e.iter().map(|(n, v)| (n.to_string(), *v)).collect(), ..Default::default() };
        let idle = |t: &str| Some((t.to_string(), true));
        assert_eq!(engines_text(&with(&[("3D", 0.0), ("Copy", 0.0), ("VideoProcessing", 0.0)])), idle("3D 0%"));
        assert_eq!(engines_text(&with(&[("3D", 0.1), ("Copy", 0.3), ("VideoProcessing", 0.3)])), idle("Copy 0%"), "the busiest, then the first of equal ones");
    }

    /// An engine value that is negative or not finite is no reading for that engine: left out,
    /// never printed; with none left the process has no engine reading (rule 33).
    #[test]
    fn bad_engine_values_are_no_reading() {
        let with = |e: &[(&str, f32)]| GpuProcessUsage { engines: e.iter().map(|(n, v)| (n.to_string(), *v)).collect(), ..Default::default() };
        assert_eq!(engines_text(&with(&[("3D", -3.0)])), None);
        assert_eq!(engines_text(&with(&[("3D", f32::NAN), ("Copy", f32::INFINITY), ("Video", f32::NEG_INFINITY)])), None);
        assert_eq!(engines_text(&with(&[("3D", f32::NAN), ("Copy", 4.0)])), Some(("Copy 4%".to_string(), false)), "the good engine stays");
        assert_eq!(engines_text(&with(&[("3D", -3.0), ("Copy", 0.2)])), Some(("Copy 0%".to_string(), true)), "idle, the bad one left out");
        assert_eq!(engines_text(&with(&[("3D", f32::INFINITY), ("Copy", 0.0)])), Some(("Copy 0%".to_string(), true)), "infinite is never the busiest");
    }

    /// Lines equal in the sorted column keep a fixed order whatever order they came in: name,
    /// then PID, then GPU, in both directions and every column (rule 48).
    #[test]
    fn equal_lines_have_a_fixed_order() {
        // Several idle processes with the same Engines text and equal figures; names, PIDs and GPUs differ.
        let rows = [("beta", 30, "g1"), ("Alpha", 20, "g0"), ("alpha", 10, "g0"), ("beta", 30, "g0"), ("gamma", 5, "g1")];
        let usages: Vec<GpuProcessUsage> = rows
            .iter()
            .map(|(_, pid, g)| GpuProcessUsage { pid: *pid, gpu_id: g.to_string(), utilization_pct: 0.0, engines: vec![("3D".into(), 0.0)], dedicated: Some(0), shared: None })
            .collect();
        let line = |i: usize| Line { usage: &usages[i], name: rows[i].0.to_string(), gpu: "GPU".to_string(), created: None };
        let keys = |lines: &[Line<'_>], order: Vec<usize>| order.into_iter().map(|i| (lines[i].usage.pid, lines[i].usage.gpu_id.clone())).collect::<Vec<_>>();
        let forward: Vec<Line<'_>> = (0..rows.len()).map(line).collect();
        let backward: Vec<Line<'_>> = (0..rows.len()).rev().map(line).collect();
        for col in [2, UTILIZATION_COL, 4, 5, 6] {
            for desc in [false, true] {
                let state = TableState::sorted_by(col, desc);
                let (f, b) = (keys(&forward, lines_sorted(&forward, &state)), keys(&backward, lines_sorted(&backward, &state)));
                assert_eq!(f, b, "column {col} desc {desc}: the input order must not matter");
                let mut want = vec![(10, "g0".to_string()), (20, "g0".to_string()), (30, "g0".to_string()), (30, "g1".to_string()), (5, "g1".to_string())];
                if desc {
                    want.reverse();
                }
                assert_eq!(f, want, "column {col} desc {desc}");
            }
        }
    }

    /// The Engines column lists a process without an engine reading after every process with one
    /// (an idle one included) in both directions; the others sort by their text (rule 48).
    #[test]
    fn no_engine_reading_sorts_last_both_ways() {
        // Index: 0 none, 1 "3D 12%", 2 idle "3D 0%", 3 none, 4 "Copy 5%".
        let usages: Vec<GpuProcessUsage> = [vec![], vec![("3D", 12.0)], vec![("3D", 0.1)], vec![], vec![("Copy", 5.0)]]
            .into_iter()
            .map(|e| GpuProcessUsage { engines: e.into_iter().map(|(n, v)| (n.to_string(), v)).collect(), ..Default::default() })
            .collect();
        let lines: Vec<Line<'_>> = usages.iter().map(|u| Line { usage: u, name: String::new(), gpu: String::new(), created: None }).collect();
        assert_eq!(lines_sorted(&lines, &TableState::sorted_by(4, false)), [2, 1, 4, 0, 3]);
        assert_eq!(lines_sorted(&lines, &TableState::sorted_by(4, true)), [4, 1, 2, 0, 3]);
    }

    /// The overview lists a GPU without a reading after every GPU with one (0 included), in every
    /// figure column and in both directions; readings sort by value, ties keep their order (rule 48,
    /// #308).
    #[test]
    fn overview_lists_no_reading_last_both_ways() {
        // Index: 0 none, 1 reading 5, 2 reading 0, 3 none, 4 reading 9, 5 reading 5 (ties with 1).
        let values = [None, Some(5), Some(0), None, Some(9), Some(5)];
        let gpus: Vec<GpuAdapter> = values
            .iter()
            .map(|v: &Option<u32>| GpuAdapter { utilization_pct: v.map(|v| v as f32), dedicated_used: v.map(u64::from), temperature_c: v.map(|v| v as f32), power_w: v.map(|v| v as f32), clock_mhz: *v, ..Default::default() })
            .collect();
        for col in 1..=5 {
            let asc = overview_sorted(&gpus, &TableState::sorted_by(col, false));
            assert_eq!(asc, [2, 1, 5, 4, 0, 3], "column {col} ascending");
            let desc = overview_sorted(&gpus, &TableState::sorted_by(col, true));
            assert_eq!(desc, [4, 1, 5, 2, 0, 3], "column {col} descending");
        }
        // All without a reading: unchanged. All with a reading: plain by value.
        let none = vec![GpuAdapter::default(); 3];
        for desc in [false, true] {
            assert_eq!(overview_sorted(&none, &TableState::sorted_by(1, desc)), [0, 1, 2]);
        }
        // A single GPU, or none.
        assert_eq!(overview_sorted(&gpus[..1], &TableState::sorted_by(3, false)), [0]);
        assert!(overview_sorted(&[], &TableState::sorted_by(3, true)).is_empty());
    }

    /// Very large readings sort above smaller ones, and names sort ignoring case in both
    /// directions (a name is always a value).
    #[test]
    fn overview_sorts_by_value_and_name() {
        use std::cmp::Ordering::{Greater, Less};
        let five = GpuAdapter { temperature_c: Some(5.0), power_w: Some(5.0), ..Default::default() };
        let hot = GpuAdapter { temperature_c: Some(f32::MAX), power_w: Some(1e9), ..Default::default() };
        assert_eq!(overview_order(&hot, &five, 3, false), Greater);
        assert_eq!(overview_order(&hot, &five, 4, false), Greater);
        let name = |n: &str| GpuAdapter { name: n.into(), ..Default::default() };
        for desc in [false, true] {
            assert_eq!(overview_order(&name("b"), &name("A"), 0, desc), Greater, "names ignore case");
            assert_eq!(overview_order(&name("a"), &name("B"), 0, desc), Less);
        }
        let names = [name("b"), name(""), name("A")];
        assert_eq!(overview_sorted(&names, &TableState::sorted_by(0, false)), [1, 2, 0]);
        assert_eq!(overview_sorted(&names, &TableState::sorted_by(0, true)), [0, 2, 1]);
    }

    /// The overview's memory cell: unified memory as such, used / total where both are known,
    /// a dash without a reading, never "0 B" (rules 42 and 43).
    #[test]
    fn overview_memory_cells() {
        let gb = 1u64 << 30;
        let mut a = GpuAdapter { dedicated_used: Some(gb), dedicated_total: Some(8 * gb), ..Default::default() };
        assert_eq!(overview_memory(&a, false), "1.0 GB / 8.0 GB");
        assert_eq!(overview_memory(&a, true), "1.0 GB", "narrow: in use only");
        a.dedicated_total = None;
        assert_eq!(overview_memory(&a, false), "1.0 GB");
        a.dedicated_used = None;
        a.dedicated_total = Some(8 * gb);
        assert_eq!(overview_memory(&a, false), DASH, "a size alone is no figure of use");
        assert_eq!(overview_memory(&a, true), DASH);
        a.dedicated_used = Some(0);
        assert_eq!(overview_memory(&a, false), "0 B / 8.0 GB", "a measured 0 is shown");
        let mut u = GpuAdapter { unified: true, dedicated_used: Some(gb), dedicated_total: Some(8 * gb), shared_used: Some(3 * gb), ..Default::default() };
        assert_eq!(overview_memory(&u, false), "3.0 GB", "unified memory in use, not a dedicated figure");
        assert_eq!(overview_memory(&u, true), "3.0 GB");
        u.shared_used = None;
        assert_eq!(overview_memory(&u, false), DASH);
    }

    /// On a GPU with unified memory the memory column shows the unified memory in use and sorts
    /// by it, not by a dedicated figure the cell does not show; no reading last both ways.
    #[test]
    fn unified_memory_sorts_by_what_the_cell_shows() {
        let gpu = |dedicated: Option<u64>, shared: Option<u64>| GpuAdapter { unified: true, dedicated_used: dedicated, shared_used: shared, ..Default::default() };
        // Index: 0 shows 3, 1 shows 1, 2 no reading (a dedicated figure alone), 3 shows 2.
        let gpus = [gpu(Some(1), Some(3)), gpu(Some(9), Some(1)), gpu(Some(5), None), gpu(None, Some(2))];
        assert_eq!(gpus.iter().map(overview_memory_used).collect::<Vec<_>>(), [Some(3), Some(1), None, Some(2)]);
        assert_eq!(gpus.iter().map(|g| overview_memory(g, false)).collect::<Vec<_>>(), ["3 B", "1 B", DASH, "2 B"]);
        assert_eq!(overview_sorted(&gpus, &TableState::sorted_by(2, false)), [1, 3, 0, 2]);
        assert_eq!(overview_sorted(&gpus, &TableState::sorted_by(2, true)), [0, 3, 1, 2]);
        // Not unified: the dedicated figure, as the cell shows it.
        let plain: Vec<GpuAdapter> = gpus.iter().map(|g| GpuAdapter { unified: false, ..g.clone() }).collect();
        assert_eq!(overview_sorted(&plain, &TableState::sorted_by(2, false)), [0, 2, 1, 3]);
        assert_eq!(overview_sorted(&plain, &TableState::sorted_by(2, true)), [1, 2, 0, 3]);
    }

    /// In the process table memory in use without a reading comes after every figure (0
    /// included) in both directions, in both memory columns (rule 48).
    #[test]
    fn unknown_memory_sorts_last_both_ways() {
        // Index: 0 none, 1 = 7, 2 = 0, 3 none, 4 = 9, 5 = 7 (ties with 1).
        let usages: Vec<GpuProcessUsage> = [None, Some(7), Some(0), None, Some(9), Some(7)]
            .iter()
            .map(|v: &Option<u64>| GpuProcessUsage { dedicated: *v, shared: *v, ..Default::default() })
            .collect();
        let lines: Vec<Line<'_>> = usages.iter().map(|u| Line { usage: u, name: String::new(), gpu: String::new(), created: None }).collect();
        for col in [5, 6] {
            assert_eq!(lines_sorted(&lines, &TableState::sorted_by(col, false)), [2, 1, 5, 4, 0, 3], "column {col} ascending");
            assert_eq!(lines_sorted(&lines, &TableState::sorted_by(col, true)), [4, 1, 5, 2, 0, 3], "column {col} descending");
        }
    }
}
