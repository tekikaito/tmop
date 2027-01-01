//! Power & Freq page: clocks, CPU package power, battery and the active power plan.

pub(super) mod limit;
mod words;

use super::hardware::Iso;
use super::kit::{self, empty_state, hsplit, section_card, vsplit, StatTile};
use super::pro_pages::{fmt_span, list_row, page_layout, swatch_legend, swatch_legend_width, tile_rects, toolbar, RowLook, Swatch};
use super::theme::{self, with_alpha};
use super::widgets::{self, draw_graph, tracked_text, Graph, GraphLine, Icon, ScrollArea029 as _};
use super::{App, FrameData};
use super::age_words::AgeWords as _;
use crate::i18n::Lang;
use crate::metrics::cpu_power::{CpuPower, SOURCE_HWINFO, SOURCE_POWERCAP, SOURCE_WINDOWS};
use crate::metrics::reading::{Kind, Reading};
use crate::metrics::Series;
use crate::platform::{Os, OS};
use crate::pro::power::{Battery, PowerInfo};
use crate::tr;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, Sense};
use std::time::Duration;

/// Tiles are at least this wide.
const TILE_W: f32 = 190.0;

impl App {
    pub fn power_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let (pal, lang) = (fd.pal, fd.lang);
        let st = theme::status(&pal);
        let body = self.page_title(ui, &pal, tr!(lang, nav_power), words::subtitle(lang, OS));
        let (tools, area) = page_layout(body, 100.0);
        let mut refresh = false;
        toolbar(ui, tools, |ui| refresh = widgets::button(ui, tr!(lang, refresh), &pal, Some(Icon::Refresh)).clicked());
        self.pro.power.poll();
        if refresh || self.pro.power.stale(Duration::from_secs(10)) {
            self.pro.power.start(crate::pro::power::read);
        }
        let s = fd.snap;
        let fastest = fastest_core(&s.cpu.per_core_mhz);
        let max = s.cpu.max_mhz.unwrap_or(0) as f32;
        let base = s.cpu.base_mhz.or(s.cpu.max_mhz).unwrap_or(0) as f32;
        // The current clock only; none without a live one (#243, rule 38).
        let cur = fd.smooth.clock();
        let info = self.pro.power.ok().cloned();
        let error = self.pro.power.error().map(str::to_string);
        let battery = info.as_ref().and_then(|i| i.battery.clone());

        // The battery tile draws its own icon and (coloured) sub line.
        let mut tiles = battery_tiles(lang, power_read(info.as_ref(), error.as_deref()));
        // No clock tiles or cards where the OS reports no clocks (Apple Silicon).
        let clocks = self.caps.clocks;
        if clocks {
            let (value, bar) = clock_tile(cur, max);
            let mut clock = StatTile::new(tr!(lang, metric_clock), value, tr!(lang, clock_average_about));
            if let Some(frac) = bar {
                clock = clock.bar(frac, pal.accent);
            }
            tiles.push(clock.aged(lang, fd.age));
            let (value, bar) = fastest_tile(fastest, max);
            let mut core = StatTile::new(tr!(lang, fastest_core), value, fastest_sub(lang, fastest.map(|f| f.0), base as u32));
            if let Some(frac) = bar {
                core = core.bar(frac, st.warn);
            }
            tiles.push(core.aged(lang, fd.age));
        }
        let (value, sub) = scheme_tile(lang, OS, info.as_ref(), error.as_deref());
        tiles.push(StatTile::new(words::scheme(lang, OS), value, sub));
        let (_, tiles_h) = tile_rects(area, tiles.len(), TILE_W);
        // A window too low for the cards scrolls instead of squeezing them to nothing.
        let content_h = area.height().max(min_content_height(tiles_h, clocks, fd.hist.has_cpu_power()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(kit::to_status_bar(area)).id_salt("power-scroll"), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
                let area = kit::page_content(ui, ui.cursor().min, vec2(area.width(), content_h));
                self.power_body(ui, fd, area, &tiles, battery.as_ref(), &info, base, max);
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn power_body(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>, area: Rect, tiles: &[StatTile], battery: Option<&Battery>, info: &Option<PowerInfo>, base: f32, max: f32) {
        let (pal, lang) = (fd.pal, fd.lang);
        let st = theme::status(&pal);
        let p = ui.painter().clone();
        let clocks = self.caps.clocks;
        let (rects, tiles_h) = tile_rects(area, tiles.len(), TILE_W);
        for (i, (r, t)) in rects.iter().zip(tiles).enumerate() {
            t.show(&p, *r, &pal);
            if let (0, Some(b)) = (i, battery) {
                // No charge reading: the outline alone, never an empty battery drawn as 0%.
                battery_icon(&p, Rect::from_min_size(pos2(r.right() - 16.0 - 54.0, r.top() + 14.0), vec2(54.0, 36.0)), pal.text_rail(), st.ok, b.charge().value().map_or(0.0, |c| c as f32 / 100.0));
                let sub = battery_sub(lang, b, info.as_ref().and_then(|i| i.ac_online));
                widgets::text_fit(&p, pos2(r.left() + 16.0, r.top() + 62.0), Align2::LEFT_TOP, &sub, theme::ui(12.0), st.ok, r.width() - 32.0);
            }
        }

        // Clock history and per-core clocks, then policy and plans.
        let rest = Rect::from_min_max(pos2(area.left(), area.top() + tiles_h + 14.0), area.max);
        let low_h = (rest.height() * 0.45).clamp(LOW_MIN_H, 300.0);
        // The CPU package power (#216) where the system reports it: under the clock history, on
        // the same time axis, so a clock that drops with the power is easy to see.
        let power = fd.hist.has_cpu_power();
        let low_row = if clocks {
            let rows = vsplit(rest, &[-1.0, low_h], 14.0);
            let mid = hsplit(rows[0], &[3.0, 2.0], 14.0);
            if power {
                let left = vsplit(mid[0], &[-1.0, -1.0], 14.0);
                self.clock_history(ui, left[0], fd, base);
                cpu_power_card(ui, left[1], fd, self.settings.graphs.smooth_curves);
            } else {
                self.clock_history(ui, mid[0], fd, base);
            }
            let n = fd.smooth.per_core_mhz.len();
            // Without a reported maximum the bars scale to the fastest core seen.
            // By the sample as taken, so the card stays when that is too old to show (rule 258).
            let scale = bar_scale(max, &fd.smooth.per_core_mhz).or_else(|| bar_scale(max, &fd.taken.cpu.per_core_mhz.iter().map(|m| *m as f32).collect::<Vec<_>>()));
            // The title and the right-hand text share the card's width: the long form only where it fits.
            let per_core = tr!(lang, per_core_clock);
            let fits = |s: &str| header_fits(&p, mid[1].width(), per_core, s);
            let right = per_core_header(lang, n, scale, max, fits);
            let content = section_card(&p, mid[1], &pal, per_core, &right);
            match scale {
                Some(scale) if n > 0 => self.core_bars(ui, content, fd, scale),
                _ => empty_state(&p, content, &pal, tr!(lang, no_per_core_clocks)),
            }
            rows[1]
        } else if power {
            let rows = vsplit(rest, &[-1.0, low_h], 14.0);
            cpu_power_card(ui, rows[0], fd, self.settings.graphs.smooth_curves);
            rows[1]
        } else {
            Rect::from_min_size(rest.min, vec2(rest.width(), low_h))
        };

        let low = hsplit(low_row, &[3.0, 2.0], 14.0);
        let content = section_card(&p, low[0], &pal, words::policy_title(lang, OS), info.as_ref().map_or("", |i| active_scheme(lang, OS, i)));
        match policy_card(lang, OS, info.as_ref(), self.pro.power.error()) {
            PolicyCard::Table { rows, split } => {
                let x_dc = content.right();
                // Every column is as wide as its widest text where that fits. Where it does
                // not (a narrow window), names and values wrap to a second line, and what is
                // still cut shows whole on hover (#424).
                let width_of = |text: &str, font: egui::FontId| widgets::text_width(&p, text, font);
                let texts: Vec<[String; 2]> = rows.iter().map(|r| [&r.ac, &r.dc].map(|v| words::value(lang, v))).collect();
                let col_w = |col: usize, head: &str| texts.iter().map(|t| width_of(&t[col], theme::mono(12.0))).fold(head.chars().count() as f32 * 8.0, f32::max);
                let (ac_head, dc_head) = policy_heads(lang, split);
                let name_need = rows.iter().map(|r| width_of(words::setting(lang, r.setting), theme::ui(13.0))).fold(0.0, f32::max);
                let ac_need = col_w(0, ac_head);
                let dc_need = dc_head.map(|h| col_w(1, h));
                let (name_w, dc_w) = policy_widths(content.width(), name_need, ac_need, dc_need);
                let x_ac = dc_w.map_or(x_dc, |w| x_dc - w - 24.0);
                let ac_w = x_ac - content.left() - name_w - 16.0;
                let head = |x: f32, anchor: Align2, text: &str| {
                    tracked_text(&p, pos2(x, content.top() + 10.0), anchor, &text.to_uppercase(), theme::semibold(11.0), pal.text_faint, 0.08);
                };
                head(content.left(), Align2::LEFT_CENTER, tr!(lang, setting));
                head(x_ac, Align2::RIGHT_CENTER, ac_head);
                if let Some(h) = dc_head {
                    head(x_dc, Align2::RIGHT_CENTER, h);
                }
                for (k, (row, [ac, dc])) in rows.iter().zip(&texts).enumerate() {
                    let top = content.top() + 24.0 + k as f32 * 30.0;
                    if top + 30.0 > content.bottom() + 1.0 {
                        break;
                    }
                    p.hline(content.x_range(), top, egui::Stroke::new(1.0_f32, pal.row_rule()));
                    let y = top + 15.0;
                    let cell = |x: f32, align: egui::Align, text: &str, font: egui::FontId, width: f32, column: usize| {
                        policy_value(ui, &p, pos2(x, y), align, text, font, pal.text_table(), width, ("policy-cell", k, column));
                    };
                    cell(content.left(), egui::Align::LEFT, words::setting(lang, row.setting), theme::ui(13.0), name_w, 0);
                    cell(x_ac, egui::Align::RIGHT, ac, theme::mono(12.0), ac_w, 1);
                    if let Some(w) = dc_w {
                        cell(x_dc, egui::Align::RIGHT, dc, theme::mono(12.0), w, 2);
                    }
                }
            }
            PolicyCard::Text(text) => empty_state(&p, content, &pal, &text),
        }

        let content = section_card(&p, low[1], &pal, words::schemes(lang, OS), "");
        let list = Rect::from_min_max(content.min, pos2(content.right(), content.bottom() - 20.0));
        if info.as_ref().is_some_and(|i| i.schemes.is_empty()) {
            empty_state(&p, list, &pal, words::none_offered(lang, OS));
        }
        if let Some(i) = &info {
            for (k, (guid, name, active)) in i.schemes.iter().enumerate() {
                let r = Rect::from_min_size(pos2(list.left(), list.top() + k as f32 * 46.0), vec2(list.width(), 40.0));
                if r.bottom() > list.bottom() + 1.0 {
                    break;
                }
                list_row(&p, r, &pal, if *active { RowLook::Marked(pal.accent) } else { RowLook::Plain }, false);
                widgets::text_fit(&p, pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, if name.is_empty() { guid } else { words::scheme_name(lang, OS, guid, name) }, theme::ui(13.0), pal.text, r.width() - 100.0);
                if *active {
                    tracked_text(&p, pos2(r.right() - 12.0, r.center().y), Align2::RIGHT_CENTER, tr!(lang, scheme_active), theme::ui(11.0), pal.accent, 0.1);
                }
            }
        }
        let note = words::note(lang, info.as_ref().map(|i| i.note).filter(|n| *n != Default::default()).unwrap_or(crate::pro::power::DEFAULT_NOTE));
        widgets::text_fit(&p, pos2(content.left(), content.bottom()), Align2::LEFT_BOTTOM, note, theme::ui(11.0), pal.text_faint, content.width());
    }

    /// The "Clock history" card: average clock and fastest core over the history, the base clock
    /// as a dashed line.
    fn clock_history(&self, ui: &egui::Ui, rect: Rect, fd: &FrameData<'_>, base: f32) {
        let (pal, lang) = (fd.pal, fd.lang);
        let st = theme::status(&pal);
        let p = ui.painter().clone();
        let n = fd.hist.clock.values.len();
        // From the sample times (#201): the oldest sample in view to the newest, plus one update,
        // as `n` evenly spaced samples cover `n` updates.
        let window = (fd.hist.clock.capacity.max(n).max(2) - 1) as f32;
        let secs = match fd.hist.sample_clock().filter(|c| c.covers(n)) {
            Some(c) => Some(c.span(n, window) as f32 + c.step()),
            None => self.interval().map(|d| d.as_secs_f32() * n as f32),
        };
        let span = secs.map(|s| fmt_span(s.round() as u64)).filter(|_| n > 1);
        let title = match span {
            Some(s) => tr!(lang, clock_history_over, span = s),
            None => tr!(lang, clock_history).to_string(),
        };
        let clock = fd.smooth.clock().text(crate::metrics::reading::ghz);
        // The limit beside the clock only where the title leaves room for both.
        let right = limit::now(lang, fd.snap.cpu.limit.as_ref()).map(|l| format!("{l} \u{b7} {clock}")).map(|t| fd.age.before(lang, &t));
        let right = right.filter(|t| header_fits(&p, rect.width(), &title, t)).unwrap_or_else(|| fd.age.before(lang, &clock));
        let content = section_card(&p, rect, &pal, &title, &right);
        let graph = Rect::from_min_max(pos2(content.left() + 38.0, content.top() + 4.0), pos2(content.right(), content.bottom() - 28.0));
        if n < 2 || graph.height() < 20.0 {
            empty_state(&p, content, &pal, tr!(lang, collecting_samples));
            return;
        }
        // No current clock in the whole history (a system without a live one, #243): say so, not
        // an empty graph that reads as 0 GHz.
        if !fd.hist.clock.values.iter().any(|v| v.is_finite()) {
            empty_state(&p, content, &pal, tr!(lang, no_current_clock));
            return;
        }
        let fastest = Some(&fd.hist.clock_max).filter(|s| s.max() > 0.0);
        let hi = fd.hist.clock.max().max(fastest.map_or(0.0, |s| s.max())).max(base).max(1000.0);
        let step = if hi > 7000.0 { 2000.0 } else { 1000.0 };
        let top = widgets::eased(ui.ctx(), "power-top", (hi / step).ceil() * step);
        let lines = (top / step).round().max(1.0) as usize;
        for k in 0..=lines {
            let y = graph.bottom() - graph.height() * (k as f32 * step / top).min(1.0);
            if k > 0 {
                p.hline(graph.x_range(), y, egui::Stroke::new(1.0_f32, pal.grid));
            }
            p.text(pos2(graph.left() - 8.0, y), Align2::RIGHT_CENTER, if k == 0 { "0".to_string() } else { format!("{:.1}", k as f32 * step / 1000.0) }, theme::mono(10.0), pal.text_faint);
        }
        // The scale of the full history, so the trace grows in from the right while it fills.
        let px = graph.width() / (fd.hist.clock.capacity.max(n).max(2) - 1) as f32;
        let smooth = self.settings.graphs.smooth_curves;
        let trace = |series: &Series, color: Color32, width: f32, fill: f32| {
            let mut g = Graph::new(vec![GraphLine { series, color, range: (0.0, top) }]);
            g.regions = 1;
            g.px_per_update = px;
            g.bloom = 0.0;
            g.smooth = smooth;
            g.line_width = width;
            g.fill = fill;
            (g.phase, g.glide) = (fd.phase, fd.glide);
            g.clock = fd.hist.sample_clock();
            draw_graph(&p, graph, &g);
        };
        // The times the system reported the CPU as held back (#220), as a thin line below the graph, which leaves the traces free.
        let marks = limit::marks(&fd.hist.cpu_limit.values, fd.hist.sample_clock(), graph, px, (fd.phase, fd.glide));
        let red = limit::colour(&pal);
        for m in &marks {
            p.rect_filled(limit::line(m), 2.0, red);
        }
        if base > 0.0 {
            widgets::baseline(&p, graph, base / top, pal.text_faint);
        }
        trace(&fd.hist.clock, pal.accent, 1.8, 0.12);
        if let Some(f) = fastest {
            trace(f, st.warn, 1.2, 0.0);
        }
        let mut legend = vec![(tr!(lang, clock_average), Swatch::Line(pal.accent)), (tr!(lang, fastest_core), Swatch::Line(st.warn))];
        let base_label = tr!(lang, base_clock, clock = format!("{:.1} GHz", base / 1000.0));
        if base > 0.0 {
            legend.push((base_label.as_str(), Swatch::Dashed(pal.text_faint)));
        }
        if !marks.is_empty() {
            // First, as it is what to look at.
            legend.insert(0, (tr!(lang, clock_limited), Swatch::Line(red)));
        }
        // Where not all entries fit, the last go: the base clock is on a tile of the page too.
        while legend.len() > 1 && swatch_legend_width(&p, &legend) > graph.width() {
            legend.pop();
        }
        swatch_legend(&p, &pal, pos2(graph.left(), content.bottom() - 8.0), &legend);
        // At a mark what it stands for, elsewhere what the marks are based on. By the sample as taken: that does not change when it
        // is too old to show.
        if let Some(l) = &fd.taken.cpu.limit {
            let card = ui.interact(rect, ui.scope_id().with("clock-history-card"), Sense::hover());
            let step = fd.hist.sample_clock().map(|c| c.step()).or_else(|| self.interval().map(|d| d.as_secs_f32())).unwrap_or(1.0);
            let since = fd.hist.taken.map_or(0.0, |t| t.elapsed().as_secs_f32());
            let here = card.hover_pos().and_then(|pos| limit::at(&marks, pos)).map(|m| limit::hint(lang, m, step, since));
            card.on_hover_ui_at_pointer(|ui| match here {
                Some((what, when)) => {
                    ui.strong(what);
                    ui.label(when);
                }
                None => {
                    ui.label(limit::about(lang, l));
                }
            });
        }
    }

    /// One bar per logical processor (the fastest in orange) with a sparse axis below.
    fn core_bars(&self, ui: &mut egui::Ui, content: Rect, fd: &FrameData<'_>, max: f32) {
        let pal = fd.pal;
        let st = theme::status(&pal);
        let p = ui.painter().clone();
        let clocks = &fd.smooth.per_core_mhz;
        let n = clocks.len();
        let region = Rect::from_min_max(pos2(content.left(), content.top() + 4.0), pos2(content.right(), (content.bottom() - 24.0).min(content.top() + 4.0 + 150.0)));
        let gap = if (region.width() / n as f32) < 8.0 { 1.0 } else { 4.0 };
        let w = ((region.width() - gap * (n - 1) as f32) / n as f32).max(1.0);
        let hot = clocks.iter().enumerate().fold(0, |best, (i, m)| if *m > clocks[best] { i } else { best });
        for (i, mhz) in clocks.iter().enumerate() {
            let x = region.left() + i as f32 * (w + gap);
            let col = Rect::from_min_size(pos2(x, region.top()), vec2(w, region.height()));
            let h = (mhz / (max * 1.25)).clamp(0.0, 1.0) * region.height();
            let bar = Rect::from_min_max(pos2(x, region.bottom() - h), pos2(x + w, region.bottom()));
            p.rect_filled(bar, 1.0, if i == hot { with_alpha(st.warn, 0.9) } else { pal.accent });
            ui.interact(col, ui.scope_id().with(("core-bar", i)), Sense::hover()).on_hover_text(fd.age.before(fd.lang, &tr!(fd.lang, core_at, core = i.to_string(), clock = core_clock(*mhz).text(crate::metrics::reading::ghz))));
        }
        let label = |i: usize| {
            let x = region.left() + i as f32 * (w + gap) + w / 2.0;
            (x, if i == 0 || i == n - 1 { format!("{i} \u{b7} {}", core_clock(clocks[i]).text(|m| format!("{:.2}", m as f32 / 1000.0))) } else { i.to_string() })
        };
        let y = region.bottom() + 12.0;
        for i in (4..n.saturating_sub(1)).step_by(4) {
            let (x, text) = label(i);
            if x - region.left() > 60.0 && region.right() - x > 60.0 {
                p.text(pos2(x, y), Align2::CENTER_CENTER, text, theme::mono(10.0), pal.text_faint);
            }
        }
        p.text(pos2(region.left(), y), Align2::LEFT_CENTER, label(0).1, theme::mono(10.0), pal.text_faint);
        if n > 1 {
            p.text(pos2(region.right(), y), Align2::RIGHT_CENTER, label(n - 1).1, theme::mono(10.0), pal.text_faint);
        }
    }
}

/// Whether a card `width` wide has room for `right` beside its `title`.
fn header_fits(p: &egui::Painter, width: f32, title: &str, right: &str) -> bool {
    widgets::text_width(p, &title.to_uppercase(), theme::semibold(11.0)) * 1.3 + widgets::text_width(p, right, theme::mono(12.0)) + 44.0 + 24.0 <= width
}

/// The widths of the policy table's name column and, when split, of its "On battery" column;
/// the "Plugged in" (or "Current") column has what is left of `total`, with 16 points before it
/// and 24 before the third. Each column gets what it needs where all fit, and the names get the
/// rest. Where they do not, the names keep at most 28 % and the value columns share the others,
/// one that needs less than its share leaving it to the other.
fn policy_widths(total: f32, name: f32, ac: f32, dc: Option<f32>) -> (f32, Option<f32>) {
    let free = total - 16.0 - if dc.is_some() { 24.0 } else { 0.0 };
    if name + ac + dc.unwrap_or(0.0) <= free {
        return (free - ac - dc.unwrap_or(0.0), dc);
    }
    let room = free - name.min(total * 0.28);
    let (ac_w, dc_w) = match dc {
        Some(dc) => {
            let ac_w = ac.min((room / 2.0).max(room - dc));
            (ac_w, Some(dc.min(room - ac_w)))
        }
        None => (ac.min(room), None),
    };
    (free - ac_w - dc_w.unwrap_or(0.0), dc_w)
}

/// One cell of the policy table, centred on `at.y`, from `at.x` to the right or, right-aligned,
/// to the left: at most two lines of `width`, the rest cut with an ellipsis and then shown whole
/// on hover.
#[allow(clippy::too_many_arguments)]
fn policy_value(ui: &egui::Ui, p: &egui::Painter, at: egui::Pos2, align: egui::Align, text: &str, font: egui::FontId, color: Color32, width: f32, id: (&str, usize, usize)) {
    let mut format = egui::TextFormat::simple(font, color);
    format.line_height = Some(14.0);
    let mut job = egui::text::LayoutJob::single_section(text.to_string(), format);
    job.wrap = egui::text::TextWrapping { max_width: width.max(8.0), max_rows: 2, break_anywhere: false, overflow_character: Some('\u{2026}') };
    job.halign = align;
    let galley = p.layout_job(job);
    let pos = pos2(at.x, at.y - galley.size().y / 2.0);
    if galley.elided {
        let rect = galley.rect.translate(pos.to_vec2());
        ui.interact(rect, ui.scope_id().with(id), Sense::hover()).on_hover_text(text);
    }
    p.galley(pos, galley, color);
}

/// Least height of the clock history / per-core row and of the policy / plans row (the policy
/// table's header and six rows); below that the page scrolls.
const MID_MIN_H: f32 = 170.0;
const LOW_MIN_H: f32 = 262.0;

/// Least height of the CPU package power card.
const POWER_MIN_H: f32 = 150.0;

/// The page height that fits all cards: the tiles, then the clock row (where the OS has clocks)
/// with the CPU package power card under the clock history (where the system reports the power),
/// and the policy row, with the 14 px gaps.
fn min_content_height(tiles_h: f32, clocks: bool, power: bool) -> f32 {
    let mid = match (clocks, power) {
        // The clock history and the power card share the left column half and half.
        (true, true) => 2.0 * POWER_MIN_H + 14.0 + 14.0,
        (true, false) => MID_MIN_H + 14.0,
        (false, true) => POWER_MIN_H + 14.0,
        (false, false) => 0.0,
    };
    tiles_h + 14.0 + mid + LOW_MIN_H
}

/// The "CPU package power" card: watts over the history, on the clock history's time axis, with
/// where the figure comes from. Drawn only where the history has a reading.
fn cpu_power_card(ui: &egui::Ui, rect: Rect, fd: &FrameData<'_>, smooth: bool) {
    let (pal, lang) = (fd.pal, fd.lang);
    let p = ui.painter().clone();
    let series = &fd.hist.cpu_power;
    let n = series.values.len();
    let now = fd.snap.cpu.power.as_ref();
    // An estimate (rule 45): the title says so, the figure beside it is the number alone.
    let watts = fd.snap.cpu.package_power();
    let right = match watts.text_unit(|w| format!("{w:.1}"), "W") {
        (v, u) if u.is_empty() => v,
        (v, u) => format!("{v} {u}"),
    };
    let content = section_card(&p, rect, &pal, &if watts.kind() == Kind::Estimated { tr!(lang, estimated_power, power = tr!(lang, package_power)) } else { tr!(lang, package_power).to_string() }, &fd.age.before(lang, &right));
    ui.interact(rect, ui.scope_id().with("cpu-power-card"), Sense::hover()).on_hover_text(power_tooltip(lang, now));
    let graph = Rect::from_min_max(pos2(content.left() + 38.0, content.top() + 4.0), pos2(content.right(), content.bottom() - 28.0));
    if n < 2 || graph.height() < 20.0 {
        empty_state(&p, content, &pal, tr!(lang, collecting_samples));
        return;
    }
    let hi = series.max().max(10.0);
    let step = power_step(hi);
    let top = widgets::eased(ui.ctx(), "cpu-power-top", (hi / step).ceil() * step);
    let lines = (top / step).round().max(1.0) as usize;
    for k in 0..=lines {
        let y = graph.bottom() - graph.height() * (k as f32 * step / top).min(1.0);
        if k > 0 {
            p.hline(graph.x_range(), y, egui::Stroke::new(1.0_f32, pal.grid));
        }
        p.text(pos2(graph.left() - 8.0, y), Align2::RIGHT_CENTER, format!("{:.0}", k as f32 * step), theme::mono(10.0), pal.text_faint);
    }
    let color = fd.metric("cpu");
    let mut g = Graph::new(vec![GraphLine { series, color, range: (0.0, top) }]);
    g.regions = 1;
    // The clock history's scale, so both cards line up in time.
    g.px_per_update = graph.width() / (series.capacity.max(n).max(2) - 1) as f32;
    g.bloom = 0.0;
    g.smooth = smooth;
    g.line_width = 1.8;
    g.fill = 0.12;
    (g.phase, g.glide) = (fd.phase, fd.glide);
    g.clock = fd.hist.sample_clock();
    draw_graph(&p, graph, &g);
    let packages = now.filter(|w| w.packages.len() > 1).map(|w| w.packages.iter().map(|(k, v)| format!("CPU {k} {v:.1} W")).collect::<Vec<_>>().join(" \u{b7} "));
    let label = packages.unwrap_or_else(|| tr!(lang, package_watts).to_string());
    swatch_legend(&p, &pal, pos2(graph.left(), content.bottom() - 8.0), &[(label.as_str(), Swatch::Line(color))]);
    if let Some(w) = now {
        let source = tr!(lang, reading_source, source = w.source);
        let room = graph.width() - widgets::text_width(&p, &label, theme::ui(12.0)) - 60.0;
        if room > 80.0 {
            widgets::text_fit(&p, pos2(graph.right(), content.bottom() - 8.0), Align2::RIGHT_CENTER, &source, theme::ui(11.0), pal.text_faint, room);
        }
    }
}

/// The gridline step of the power axis: 2 to 5 lines up to `hi` watts.
fn power_step(hi: f32) -> f32 {
    [5.0, 10.0, 20.0, 25.0, 50.0, 100.0, 200.0, 250.0, 500.0].into_iter().find(|s| hi / s <= 5.0).unwrap_or(1000.0)
}

/// What the power card says on hover: what the figure is and who reports it.
fn power_tooltip(lang: Lang, now: Option<&CpuPower>) -> &'static str {
    match now.map(|w| w.source) {
        Some(SOURCE_WINDOWS) => tr!(lang, package_power_about_windows),
        Some(SOURCE_POWERCAP) => tr!(lang, package_power_about_linux),
        Some(SOURCE_HWINFO) => tr!(lang, package_power_about_hwinfo),
        _ => tr!(lang, package_power_about_system),
    }
}

/// The "Fastest core" tile's sub line. A base clock of 0 is no reading, never "0.00 GHz": with
/// nothing else to say the caption is "No reading" (rule 50).
fn fastest_sub(lang: Lang, core: Option<usize>, base_mhz: u32) -> String {
    let mut parts = Vec::new();
    if base_mhz > 0 {
        parts.push(tr!(lang, base_clock, clock = format!("{:.2} GHz", base_mhz as f32 / 1000.0)));
    }
    if let Some(c) = core {
        parts.push(tr!(lang, core_number, core = c.to_string()));
    }
    if parts.is_empty() {
        tr!(lang, no_reading).into()
    } else {
        parts.join(" \u{b7} ")
    }
}

/// An eased per-core clock as a reading: 0 is none.
fn core_clock(mhz: f32) -> Reading<u32> {
    Reading::measured((mhz > 0.0).then_some(mhz.round() as u32))
}

/// The MHz the per-core bars are scaled to: the reported maximum, else the fastest core seen;
/// `None` when no core has a clock.
fn bar_scale(max_mhz: f32, clocks: &[f32]) -> Option<f32> {
    if max_mhz > 0.0 {
        return Some(max_mhz);
    }
    let seen = clocks.iter().copied().fold(0.0, f32::max);
    (seen > 0.0).then_some(seen)
}

/// The "Clock" tile's value and bar: the current clock (an eased live reading; "—" without one,
/// never the base clock, rule 38) and, only where both the clock and the reported maximum are
/// known, a bar of the clock against the maximum, at most full.
fn clock_tile(cur: Reading<u32>, max: f32) -> (String, Option<f32>) {
    let value = cur.text(crate::metrics::reading::ghz);
    let bar = cur.value().filter(|_| max > 0.0).map(|cur| (cur as f32 / max).min(1.0));
    (value, bar)
}

/// The "Fastest core" tile's value and bar: the fastest core's clock ([`fastest_core`]; "—"
/// when no core has one, rule 50) and, only where a maximum is reported, a bar of it against the
/// maximum, at most full.
fn fastest_tile(fastest: Option<(usize, u32)>, max: f32) -> (String, Option<f32>) {
    let mhz = fastest.map(|f| f.1 as f32).unwrap_or(0.0);
    let value = if fastest.is_some() { format!("{:.2} GHz", mhz / 1000.0) } else { crate::metrics::reading::NONE_TEXT.into() };
    let bar = (max > 0.0 && mhz > 0.0).then_some((mhz / max).min(1.0));
    (value, bar)
}

/// The active scheme's name, empty while the system names none.
fn active_scheme(lang: Lang, os: Os, info: &PowerInfo) -> &str {
    words::scheme_name(lang, os, &info.scheme_guid, &info.scheme_name)
}

/// What the page says where nothing was read: why the read failed, or that the first one still runs.
fn not_read(lang: Lang, error: Option<&str>) -> String {
    error.map_or(tr!(lang, reading_power_policy).to_string(), |e| tr!(lang, read_failed, error = e))
}

/// The power scheme tile's value and sub line (`error` is the
/// failed read's error, if any): the active scheme's name, "—" while there is none (nothing read
/// yet, a failed read, or the system names none); under it "N plans installed" ("1 plan
/// installed" for exactly one), "No plans offered" for an empty list; where nothing was read,
/// the error of a failed read, in the policy card's wording ([`policy_card`]), or "Reading power
/// policy…" while the first read runs (#318).
fn scheme_tile(lang: Lang, os: Os, info: Option<&PowerInfo>, error: Option<&str>) -> (String, String) {
    let value = info.map(|i| active_scheme(lang, os, i)).filter(|n| !n.is_empty()).unwrap_or(crate::metrics::reading::NONE_TEXT).to_string();
    let sub = match info {
        Some(i) if i.schemes.is_empty() => words::none_offered(lang, os).into(),
        Some(i) => words::installed(lang, os, i.schemes.len()),
        None => not_read(lang, error),
    };
    (value, sub)
}

/// The text at the right of the "Per-core clock" heading: nothing without cores; "N cores · max
/// X GHz" ("1 core" for exactly one) where a maximum is reported, the bars have a scale and it `fits` beside the title; else
/// "N cores" where that fits; else nothing.
fn per_core_header(lang: Lang, n: usize, scale: Option<f32>, max: f32, fits: impl Fn(&str) -> bool) -> String {
    let short = tr!(lang, cores_count, n = n as u64);
    let long = tr!(lang, cores_count_max, n = n as u64, clock = format!("{:.1} GHz", max / 1000.0));
    match (n, scale) {
        (0, _) => String::new(),
        (_, Some(_)) if max > 0.0 && fits(&long) => long,
        _ if fits(&short) => short,
        _ => String::new(),
    }
}

/// What the policy card shows.
#[derive(Debug, PartialEq)]
enum PolicyCard<'a> {
    /// The policy rows, with a second value column ("On battery") when `split`.
    Table { rows: &'a [crate::pro::power::PolicyRow], split: bool },
    /// A line in place of the table.
    Text(String),
}

/// The policy card: the table where the read gave policy rows, two value columns only when some
/// row has an "On battery" value (the OS splits by power source; Linux does not); when the read
/// finished without rows, that the system does not report them ([`words::no_policy`]), never a
/// loading text for ever; before a read finished, the error of a failed read or "Reading power
/// policy…".
fn policy_card<'a>(lang: Lang, os: Os, info: Option<&'a PowerInfo>, error: Option<&str>) -> PolicyCard<'a> {
    match info {
        Some(i) if !i.policy.is_empty() => PolicyCard::Table { rows: &i.policy, split: i.policy.iter().any(|r| !r.dc.is_empty()) },
        // The read finished with no policy rows: say so instead of loading for ever.
        Some(_) => PolicyCard::Text(words::no_policy(lang, os).into()),
        None => PolicyCard::Text(not_read(lang, error)),
    }
}

/// The value columns' headings of the policy table: "Plugged in" and "On battery" when split,
/// else one column, "Current".
fn policy_heads(lang: Lang, split: bool) -> (&'static str, Option<&'static str>) {
    if split {
        (tr!(lang, plugged_in), Some(tr!(lang, on_battery)))
    } else {
        (tr!(lang, current_value), None)
    }
}

/// The logical processor with the highest clock (the first of equals) and its MHz.
fn fastest_core(clocks: &[u32]) -> Option<(usize, u32)> {
    // A core without a reading (0) is never the fastest.
    clocks.iter().enumerate().filter(|(_, m)| **m > 0).fold(None, |best, (i, &m)| match best {
        Some((_, b)) if b >= m => best,
        _ => Some((i, m)),
    })
}

/// The battery tile's drawing, like [`super::hardware::Hardware::Battery`] but with the cell filled
/// to `frac` in `fill`.
fn battery_icon(p: &egui::Painter, rect: Rect, color: Color32, fill: Color32, frac: f32) {
    let (vw, vh) = (144.0, 96.0);
    let s = (rect.width() / vw).min(rect.height() / vh);
    let origin = rect.center() - vec2(vw, vh) * s / 2.0 + vec2(72.0, 14.0) * s;
    let g = Iso { p, origin, kx: 1.04, ky: 0.6, scale: s, width: 1.2, color };
    g.rrect(8.0, 22.0, 46.0, 22.0, 2.0, 1.0, 0.0);
    g.rect(54.0, 29.0, 4.0, 8.0, 0.7, 0.0);
    let w = 30.0 * frac.clamp(0.0, 1.0);
    if w >= 1.0 {
        Iso { color: fill, ..g }.rect(12.0, 26.0, w, 14.0, 1.0, 0.35);
    }
}

/// How far the power reading is: nothing yet, failed (with its error), or read.
#[derive(Debug, PartialEq)]
enum PowerRead<'a> {
    /// The first reading is still running.
    NotYet,
    /// The reading failed (macOS `pmset`, or an OS without a reader).
    Failed(&'a str),
    /// A reading: the battery (none on a desktop) and whether mains power is on (`None`: unknown).
    Read { battery: Option<&'a Battery>, ac: Option<bool> },
}

/// The page's [`PowerRead`] from the loader's two answers: a result wins over an old error.
fn power_read<'a>(info: Option<&'a PowerInfo>, error: Option<&'a str>) -> PowerRead<'a> {
    match (info, error) {
        (Some(i), _) => PowerRead::Read { battery: i.battery.as_ref(), ac: i.ac_online },
        (None, Some(e)) => PowerRead::Failed(e),
        (None, None) => PowerRead::NotYet,
    }
}

/// The battery tiles in front of the clock tiles: "Battery" (first, the page draws its icon),
/// "Power source" and, where the health is known, "Battery health". A charge the system does not
/// report is a dash (#243, rule 49). Where nothing was read (not yet, or the read failed) the one
/// "Power source" tile is "—" with the loading text or the error under it (rule 50), never
/// "AC" (#318). With a reading but no battery the tile says "Battery" for off mains and "AC"
/// otherwise, also where the source is not reported: a PC without a battery runs on external
/// power, and "No battery reported" under it shows what that rests on. "—" is for nothing read.
/// With a battery and an unknown source the source is "—".
fn battery_tiles(lang: Lang, read: PowerRead<'_>) -> Vec<StatTile> {
    let (battery, ac) = match read {
        PowerRead::NotYet => return vec![StatTile::new(tr!(lang, power_source), crate::metrics::reading::NONE_TEXT, not_read(lang, None))],
        PowerRead::Failed(e) => return vec![StatTile::new(tr!(lang, power_source), crate::metrics::reading::NONE_TEXT, not_read(lang, Some(e)))],
        PowerRead::Read { battery, ac } => (battery, ac),
    };
    let Some(b) = battery else {
        let value = match ac {
            Some(true) | None => tr!(lang, mains_power),
            Some(false) => tr!(lang, battery),
        };
        return vec![StatTile::new(tr!(lang, power_source), value, tr!(lang, no_battery))];
    };
    let source = match ac {
        Some(true) => tr!(lang, plugged_in),
        Some(false) => tr!(lang, on_battery),
        None => crate::metrics::reading::NONE_TEXT,
    };
    let mut tiles = vec![StatTile::new(tr!(lang, battery), b.charge().text(|p| format!("{p}%")), ""), StatTile::new(tr!(lang, power_source), source, battery_time(lang, b))];
    if let Some((value, sub)) = health_tile(lang, b) {
        // The fuel gauge's learned full-charge capacity: an estimate (rule 45).
        tiles.push(StatTile::new(tr!(lang, battery_health), value, sub));
    }
    tiles
}

/// The "Battery" tile's sub line: the direction and the rate where the system gives one; only
/// the direction without a rate, never a made-up 0 W. "Idle" only for a rate of 0 the system
/// reported.
fn battery_sub(lang: Lang, b: &Battery, ac: Option<bool>) -> String {
    match b.rate_w().value() {
        Some(w) if w > 0.0 => tr!(lang, charging_at, power = format!("{w:.1} W")),
        Some(w) if w < 0.0 => tr!(lang, discharging_at, power = format!("{:.1} W", -w)),
        _ if b.charging => tr!(lang, charging).into(),
        Some(_) => tr!(lang, battery_idle).into(),
        None if ac == Some(false) => tr!(lang, discharging).into(),
        None => String::new(),
    }
}

/// The "Battery health" tile's value and sub line, `None` (no tile) when the design capacity
/// (or the driver's relative health) is unknown. Over 100% is shown as it is.
fn health_tile(lang: Lang, b: &Battery) -> Option<(String, String)> {
    let percent = b.health()?;
    let capacities = b.design_mwh.zip(b.full_mwh).map(|(d, f)| tr!(lang, of_design, full = format!("{:.1}", f as f64 / 1000.0), design = format!("{:.1}", d as f64 / 1000.0)));
    let cycles = b.cycles.map(|c| tr!(lang, battery_cycles, n = u64::from(c)));
    let sub: Vec<String> = capacities.into_iter().chain(cycles).collect();
    Some((format!("{percent}%"), sub.join(" \u{b7} ")))
}

/// What the "Power source" tile says under "Plugged in" / "On battery".
fn battery_time(lang: Lang, b: &Battery) -> String {
    if b.charging {
        // From the rate only when the system gives it and the capacities (#243, rule 49).
        let by_rate = match (b.rate_mw, b.remaining_mwh, b.full_mwh) {
            (Some(rate), Some(now), Some(full)) if rate > 0 && full > now => Some(((full - now) as u64 * 60 / rate as u64) as u32),
            _ => None,
        };
        match b.seconds_left.map(|s| s / 60).or(by_rate) {
            // The OS's or this division's guess at the rate staying as it is: an estimate (rule 45).
            Some(m) => tr!(lang, battery_full_in, minutes = m.to_string()),
            None => tr!(lang, charging).into(),
        }
    } else if let Some(s) = b.seconds_left {
        tr!(lang, battery_left, hours = (s / 3600).to_string(), minutes = (s / 60 % 60).to_string())
    } else if b.charge().value() == Some(100) {
        tr!(lang, fully_charged).into()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_icon_draws_empty_half_and_full() {
        let ctx = egui::Context::default();
        let pal = theme::DARK;
        pal.apply(&ctx);
        theme::install_fonts(&ctx, None);
        ctx.run_ui(egui::RawInput::default(), |root| {
            egui::CentralPanel::default().show(root, |ui| {
                for frac in [0.0, 0.5, 1.0] {
                    battery_icon(ui.painter(), Rect::from_min_size(pos2(10.0, 10.0), vec2(54.0, 36.0)), pal.text_rail(), pal.ok, frac);
                }
            });
        }).drop_without_applying_deltas();
    }

    #[test]
    fn unreported_values_are_not_zero() {
        assert_eq!(fastest_sub(Lang::En, Some(3), 0), "core 3");
        assert_eq!(fastest_sub(Lang::En, Some(2), 2600), "Base 2.60 GHz \u{b7} core 2");
        assert_eq!(fastest_sub(Lang::En, None, 0), "No reading");
        assert_eq!(bar_scale(0.0, &[0.0, 0.0]), None);
        assert_eq!(bar_scale(0.0, &[2100.0, 2400.0]), Some(2400.0));
        assert_eq!(bar_scale(3000.0, &[2100.0]), Some(3000.0));
        assert!(min_content_height(205.0, true, false) > min_content_height(205.0, false, false));
        assert!(min_content_height(205.0, true, true) > min_content_height(205.0, true, false), "room for the power card");
        assert!(min_content_height(205.0, false, true) > min_content_height(205.0, false, false));
    }

    #[test]
    fn power_axis_and_tooltip() {
        assert_eq!([4.0, 10.0, 24.9, 34.6, 88.0, 120.0, 230.0, 480.0, 900.0, 4000.0].map(power_step), [5.0, 5.0, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0, 200.0, 1000.0]);
        let w = |source| CpuPower { watts: 30.0, packages: vec![(0, 30.0)], source };
        assert!(power_tooltip(Lang::En, Some(&w(SOURCE_WINDOWS))).contains("Windows' processor driver"));
        assert!(power_tooltip(Lang::En, Some(&w(SOURCE_POWERCAP))).contains("Linux kernel"));
        assert!(power_tooltip(Lang::En, Some(&w(SOURCE_HWINFO))).contains("HWiNFO"));
        assert!(power_tooltip(Lang::En, None).contains("RAPL"));
    }

    /// The card draws headless with no samples, with gaps, one package and two.
    #[test]
    fn cpu_power_card_draws() {
        use crate::metrics::{History, Snapshot};
        let ctx = egui::Context::default();
        let pal = theme::DARK;
        pal.apply(&ctx);
        theme::install_fonts(&ctx, None);
        let smooth = super::super::Smooth::default();
        let mut hist = History::new(32);
        let mut snap = Snapshot::default();
        for i in 0..12 {
            snap.cpu.power = (i % 5 != 2).then(|| CpuPower { watts: 20.0 + i as f32, packages: if i > 8 { vec![(0, 10.0), (1, 10.0 + i as f32)] } else { vec![(0, 20.0 + i as f32)] }, source: SOURCE_WINDOWS });
            hist.push(&snap);
            for (w, h) in [(560.0, 150.0), (300.0, 60.0)] {
                let fd = FrameData { snap: &snap, taken: &snap, age: Default::default(), hist: &hist, rows: &[], smooth: &smooth, pal, lang: crate::i18n::Lang::En, metric_colors: Default::default(), bloom: 0.0, phase: 0.0, glide: false, time: 0.0, show_self: false, lasting: Default::default(), gpus_separated: false, disks_separated: false };
                ctx.run_ui(egui::RawInput::default(), |root| {
                    egui::CentralPanel::default().show(root, |ui| cpu_power_card(ui, Rect::from_min_size(pos2(10.0, 10.0), vec2(w, h)), &fd, i % 2 == 0));
                })
                .drop_without_applying_deltas();
            }
        }
        assert!(hist.has_cpu_power());
    }

    /// The Clock and Fastest core tiles (#301): a dash for no reading, a bar only where the
    /// maximum is known, never more than full.
    #[test]
    fn clock_tiles() {
        let none = crate::metrics::reading::NONE_TEXT.to_string();
        let cur = |m: Option<u32>| Reading::measured(m);
        assert_eq!(clock_tile(cur(Some(2500)), 5000.0), ("2.50 GHz".to_string(), Some(0.5)));
        assert_eq!(clock_tile(cur(Some(2500)), 0.0), ("2.50 GHz".to_string(), None), "no maximum reported: no bar");
        assert_eq!(clock_tile(cur(Some(5200)), 5000.0), ("5.20 GHz".to_string(), Some(1.0)), "above the maximum: a full bar, not more");
        assert_eq!(clock_tile(cur(None), 5000.0), (none.clone(), None), "no live clock: a dash and no bar (rule 38)");
        assert_eq!(clock_tile(cur(Some(2500)), f32::NAN), ("2.50 GHz".to_string(), None), "a NaN maximum is none");
        assert_eq!(clock_tile(cur(Some(2500)), -1.0), ("2.50 GHz".to_string(), None));
        assert_eq!(clock_tile(cur(Some(u32::MAX)), 1.0), ("4294967.50 GHz".to_string(), Some(1.0)));
        assert_eq!(fastest_tile(Some((3, 4200)), 5000.0), ("4.20 GHz".to_string(), Some(0.84)));
        assert_eq!(fastest_tile(Some((3, 4200)), 0.0), ("4.20 GHz".to_string(), None), "no maximum reported: no bar");
        assert_eq!(fastest_tile(Some((0, 6000)), 5000.0), ("6.00 GHz".to_string(), Some(1.0)));
        assert_eq!(fastest_tile(None, 5000.0), (none.clone(), None), "no core has a clock (rule 50)");
        assert_eq!(fastest_tile(None, 0.0), (none, None));
        assert_eq!(fastest_tile(Some((1, 4200)), f32::NAN), ("4.20 GHz".to_string(), None));
    }

    /// The power scheme tile (#301): the active scheme's name or a dash, and how many are
    /// installed, none offered, or that the read is still running.
    #[test]
    fn the_scheme_tile() {
        let none = crate::metrics::reading::NONE_TEXT.to_string();
        let plans = |names: &[&str]| names.iter().enumerate().map(|(k, n)| (format!("guid-{k}"), n.to_string(), k == 0)).collect::<Vec<_>>();
        let info = PowerInfo { scheme_name: "Balanced".into(), schemes: plans(&["Balanced", "Quiet"]), ..Default::default() };
        assert_eq!(scheme_tile(Lang::En, Os::Windows, Some(&info), None), ("Balanced".to_string(), "2 plans installed".to_string()));
        // One scheme is counted, not "none offered" (its wording is a recorded fault, not locked in).
        let one = |os: Os| scheme_tile(Lang::En, os, Some(&PowerInfo { schemes: plans(&["Balanced"]), ..info.clone() }), None).1;
        assert_eq!(one(Os::Windows), "1 plan installed", "one scheme: the singular (#318)");
        assert_eq!(one(Os::MacOs), "1 mode installed");
        assert_eq!(one(Os::Linux), "1 profile installed");
        assert_eq!(scheme_tile(Lang::En, Os::MacOs, Some(&PowerInfo { schemes: Vec::new(), ..info.clone() }), None), ("Balanced".to_string(), "No modes offered".to_string()));
        assert_eq!(scheme_tile(Lang::En, Os::Windows, Some(&PowerInfo { scheme_name: String::new(), ..info.clone() }), None), (none.clone(), "2 plans installed".to_string()), "no name: a dash");
        assert_eq!(scheme_tile(Lang::En, Os::Windows, None, None), (none.clone(), "Reading power policy\u{2026}".to_string()), "not read yet: loading");
        // A failed read (#318): a dash and the error the policy card shows, not the loading text.
        assert_eq!(scheme_tile(Lang::En, Os::MacOs, None, Some("pmset failed with exit code 1")), (none.clone(), "pmset failed with exit code 1".to_string()));
        assert_eq!(scheme_tile(Lang::En, Os::MacOs, None, Some("pmset failed with exit code 1")).1, match policy_card(Lang::En, OS, None, Some("pmset failed with exit code 1")) {
            PolicyCard::Text(t) => t,
            PolicyCard::Table { .. } => unreachable!(),
        }, "the same words as the policy card");
        // A result wins over an error left from an earlier read.
        assert_eq!(scheme_tile(Lang::En, Os::Windows, Some(&info), Some("old")).1, "2 plans installed");
    }

    /// The text beside "Per-core clock" (#301): the long form only with a maximum, a scale and
    /// room; the short one where it fits; nothing without cores or room.
    #[test]
    fn the_per_core_header() {
        let all = |_: &str| true;
        let no_room = |_: &str| false;
        let short_only = |s: &str| s.len() <= 10;
        assert_eq!(per_core_header(Lang::En, 8, Some(5000.0), 5000.0, all), "8 cores \u{b7} max 5.0 GHz");
        assert_eq!(per_core_header(Lang::En, 8, Some(4200.0), 0.0, all), "8 cores", "no maximum reported: the short form");
        assert_eq!(per_core_header(Lang::En, 8, None, 5000.0, all), "8 cores", "no bars: the short form");
        assert_eq!(per_core_header(Lang::En, 8, Some(5000.0), 5000.0, short_only), "8 cores", "no room for the long form");
        assert_eq!(per_core_header(Lang::En, 8, Some(5000.0), 5000.0, no_room), "");
        assert_eq!(per_core_header(Lang::En, 0, Some(5000.0), 5000.0, all), "", "no cores, nothing");
        assert_eq!(per_core_header(Lang::En, 1, Some(5000.0), f32::NAN, all), "1 core", "a NaN maximum is none; one core is singular (#318)");
        assert_eq!(per_core_header(Lang::En, 1, Some(5000.0), 5000.0, all), "1 core \u{b7} max 5.0 GHz");
        assert_eq!(per_core_header(Lang::En, 256, Some(5000.0), 5049.0, all), "256 cores \u{b7} max 5.0 GHz");
    }

    /// The policy card (#301): the table with one or two value columns, the "not reported" line
    /// after a read without rows, the error, or the loading line.
    #[test]
    fn the_policy_card() {
        use crate::pro::power::{PolicyRow, PolicyValue, Setting};
        let row = |dc: &str| PolicyRow { setting: Setting::MaxState, ac: PolicyValue::Figure("100%".into()), dc: if dc.is_empty() { PolicyValue::Empty } else { PolicyValue::Figure(dc.into()) } };
        let both = PowerInfo { policy: vec![row(""), row("80%")], ..Default::default() };
        assert_eq!(policy_card(Lang::En, OS, Some(&both), None), PolicyCard::Table { rows: &both.policy, split: true }, "one row with a battery value splits the table");
        let one = PowerInfo { policy: vec![row(""), row("")], ..Default::default() };
        assert_eq!(policy_card(Lang::En, OS, Some(&one), Some("ignored")), PolicyCard::Table { rows: &one.policy, split: false }, "one value per setting (Linux): one column");
        let empty = PowerInfo::default();
        assert_eq!(policy_card(Lang::En, OS, Some(&empty), None), PolicyCard::Text(words::no_policy(Lang::En, OS).into()), "read, no rows: not loading for ever");
        assert!(words::no_policy(Lang::En, OS).starts_with("Not reported by this system"));
        assert_eq!(policy_card(Lang::En, OS, None, Some("Access is denied.")), PolicyCard::Text("Access is denied.".into()), "a failed read says why");
        assert_eq!(policy_card(Lang::En, OS, None, None), PolicyCard::Text("Reading power policy\u{2026}".into()));
        assert_eq!(policy_heads(Lang::En, true), ("Plugged in", Some("On battery")));
        assert_eq!(policy_heads(Lang::En, false), ("Current", None));
    }

    /// Rule 241: the columns of the policy table never take more than the card, and take what
    /// they need where that fits.
    #[test]
    fn policy_column_widths() {
        // All fit: the values as wide as they are, the names get the rest.
        assert_eq!(policy_widths(600.0, 190.0, 100.0, Some(80.0)), (380.0, Some(80.0)));
        assert_eq!(policy_widths(600.0, 190.0, 100.0, None), (484.0, None));
        // Two long values: the names keep 28 %, the values share the rest.
        assert_eq!(policy_widths(500.0, 190.0, 250.0, Some(250.0)), (140.0, Some(160.0)));
        // A short one leaves its share to the long one.
        assert_eq!(policy_widths(500.0, 190.0, 40.0, Some(400.0)), (140.0, Some(280.0)));
        assert_eq!(policy_widths(500.0, 190.0, 400.0, Some(40.0)), (140.0, Some(40.0)));
        assert_eq!(policy_widths(500.0, 190.0, 600.0, None), (140.0, None));
    }

    #[test]
    fn fastest_core_is_the_first_of_equals() {
        assert_eq!(fastest_core(&[3000, 4200, 4200, 3900]), Some((1, 4200)));
        assert_eq!(fastest_core(&[]), None);
        assert_eq!(fastest_core(&[0, 0]), None, "no reading is no clock");
    }

    #[test]
    fn battery_text() {
        let b = Battery { percent: Some(82), charging: true, rate_mw: Some(41_200), remaining_mwh: Some(40_000), full_mwh: Some(50_000), seconds_left: None, ..Default::default() };
        assert_eq!(battery_time(Lang::En, &b), "full in 14 min (est.)");
        assert_eq!(battery_time(Lang::En, &Battery { seconds_left: Some(1500), ..b.clone() }), "full in 25 min (est.)");
        assert_eq!(battery_time(Lang::En, &Battery { charging: false, seconds_left: Some(5400), ..b.clone() }), "1 h 30 min left (est.)");
        assert_eq!(battery_time(Lang::En, &Battery { charging: false, percent: Some(100), ..b.clone() }), "Fully charged");
        // Without a rate (or a capacity) no time is made up, and an unknown charge is not full.
        assert_eq!(battery_time(Lang::En, &Battery { rate_mw: None, ..b.clone() }), "Charging");
        assert_eq!(battery_time(Lang::En, &Battery { full_mwh: None, ..b.clone() }), "Charging");
        assert_eq!(battery_time(Lang::En, &Battery { charging: false, percent: None, ..b }), "");
    }

    fn read<'a>(battery: Option<&'a Battery>, ac: Option<bool>) -> PowerRead<'a> {
        PowerRead::Read { battery, ac }
    }

    fn labels(tiles: &[StatTile]) -> Vec<&str> {
        tiles.iter().map(|t| t.label.as_str()).collect()
    }

    /// The "Power source" tile per state (#318): before the first reading and after a failed one
    /// a dash with the loading text or the error, never "AC" (rule 50); with a reading the texts
    /// of #243; with a battery, an unknown source is a dash (rule 49); with none, "AC".
    #[test]
    fn the_power_source_tile_per_state() {
        let one = |r: PowerRead<'_>| {
            let tiles = battery_tiles(Lang::En, r);
            assert_eq!(tiles.len(), 1, "one tile");
            assert_eq!(tiles[0].label, "Power source");
            (tiles[0].value.clone(), tiles[0].sub.clone())
        };
        let (none, loading) = (crate::metrics::reading::NONE_TEXT.to_string(), "Reading power policy\u{2026}".to_string());
        assert_eq!(one(PowerRead::NotYet), (none.clone(), loading), "not read yet: a dash, not AC");
        assert_eq!(one(PowerRead::Failed("pmset timed out after 5.0 s")), (none.clone(), "pmset timed out after 5.0 s".to_string()), "read failed: a dash and why");
        assert_eq!(one(read(None, Some(true))), ("AC".to_string(), "No battery reported".to_string()), "mains, no battery");
        assert_eq!(one(read(None, Some(false))), ("Battery".to_string(), "No battery reported".to_string()));
        assert_eq!(one(read(None, None)), ("AC".to_string(), "No battery reported".to_string()), "no battery, source not reported: AC (external power)");
        let b = Battery { percent: Some(82), charging: true, rate_mw: Some(41_200), remaining_mwh: Some(40_000), full_mwh: Some(50_000), ..Default::default() };
        let on_mains = battery_tiles(Lang::En, read(Some(&b), Some(true)));
        assert_eq!(labels(&on_mains), ["Battery", "Power source"]);
        assert_eq!((on_mains[0].value.as_str(), on_mains[1].value.as_str(), on_mains[1].sub.as_str()), ("82%", "Plugged in", "full in 14 min (est.)"));
        let off = battery_tiles(Lang::En, read(Some(&Battery { charging: false, seconds_left: Some(5400), ..b.clone() }), Some(false)));
        assert_eq!((off[1].value.as_str(), off[1].sub.as_str()), ("On battery", "1 h 30 min left (est.)"));
        let unknown = battery_tiles(Lang::En, read(Some(&b), None));
        assert_eq!(unknown[1].value, crate::metrics::reading::NONE_TEXT, "a battery with an unknown source: a dash");
    }

    /// The page's state from the loader's answers: a result wins, then an error, else not yet.
    #[test]
    fn the_power_read_state() {
        let info = PowerInfo { ac_online: Some(true), battery: Some(Battery::default()), ..Default::default() };
        assert_eq!(power_read(None, None), PowerRead::NotYet);
        assert_eq!(power_read(None, Some("boom")), PowerRead::Failed("boom"));
        assert_eq!(power_read(Some(&info), None), PowerRead::Read { battery: info.battery.as_ref(), ac: Some(true) });
        assert_eq!(power_read(Some(&info), Some("old")), PowerRead::Read { battery: info.battery.as_ref(), ac: Some(true) }, "a result wins over an old error");
        assert_eq!(power_read(Some(&PowerInfo::default()), None), PowerRead::Read { battery: None, ac: None });
    }

    /// A charge or rate the system does not report is a dash or left out, never 0 % or 0 W
    /// (#243, rule 49); "Idle" only for a rate of 0 the system reported.
    #[test]
    fn unknown_battery_figures_show_no_number() {
        let unknown = Battery { charging: false, ..Default::default() };
        let tiles = battery_tiles(Lang::En, read(Some(&unknown), Some(false)));
        assert_eq!((tiles[0].label.as_str(), tiles[0].value.as_str()), ("Battery", "\u{2014}"));
        assert_eq!(tiles[1].sub, "", "no time, no \"Fully charged\"");
        assert_eq!(battery_sub(Lang::En, &unknown, Some(false)), "Discharging");
        assert_eq!(battery_sub(Lang::En, &unknown, Some(true)), "");
        assert_eq!(battery_sub(Lang::En, &Battery { charging: true, ..unknown.clone() }, Some(true)), "Charging");
        assert_eq!(battery_sub(Lang::En, &Battery { rate_mw: Some(0), ..unknown.clone() }, Some(true)), "Idle");
        assert_eq!(battery_sub(Lang::En, &Battery { rate_mw: Some(-9_200), ..unknown.clone() }, Some(false)), "Discharging 9.2 W");
        assert_eq!(battery_sub(Lang::En, &Battery { charging: true, rate_mw: Some(41_200), ..unknown }, Some(true)), "Charging 41.2 W");
    }

    #[test]
    fn health_tile_only_with_a_design_capacity() {
        let worn = Battery { percent: Some(64), full_mwh: Some(41_200), design_mwh: Some(47_500), cycles: Some(312), ..Default::default() };
        let tiles = battery_tiles(Lang::En, read(Some(&worn), Some(false)));
        assert_eq!(labels(&tiles), ["Battery", "Power source", "Battery health (est.)"]);
        assert_eq!((tiles[2].value.as_str(), tiles[2].sub.as_str()), ("87%", "41.2 of 47.5 Wh design \u{b7} 312 cycles"));
        // No cycle count: the cycle part is left out, no "0 cycles".
        assert_eq!(health_tile(Lang::En, &Battery { cycles: None, ..worn.clone() }), Some(("87%".into(), "41.2 of 47.5 Wh design".into())));
        assert_eq!(health_tile(Lang::En, &Battery { cycles: Some(1), ..worn.clone() }).unwrap().1, "41.2 of 47.5 Wh design \u{b7} 1 cycle");
        // A new cell above its design is shown as it is.
        assert_eq!(health_tile(Lang::En, &Battery { full_mwh: Some(52_000), design_mwh: Some(50_000), ..worn.clone() }).unwrap().0, "104%");
        // Unknown design (or no full charge to compare): no tile at all.
        let unknown = Battery { design_mwh: None, ..worn.clone() };
        assert_eq!(health_tile(Lang::En, &unknown), None);
        assert_eq!(labels(&battery_tiles(Lang::En, read(Some(&unknown), Some(true)))), ["Battery", "Power source"]);
        assert_eq!(health_tile(Lang::En, &Battery { full_mwh: None, ..worn.clone() }), None);
        assert_eq!(health_tile(Lang::En, &Battery { design_mwh: Some(0), ..worn.clone() }), None);
        // Relative capacities (Windows): the percent only, plus the cycles where known.
        let relative = Battery { full_mwh: None, design_mwh: None, relative_health: Some(93), cycles: None, ..worn };
        assert_eq!(health_tile(Lang::En, &relative), Some(("93%".into(), String::new())));
        // No battery: only the power source.
        assert_eq!(labels(&battery_tiles(Lang::En, read(None, Some(true)))), ["Power source"]);
    }
}
