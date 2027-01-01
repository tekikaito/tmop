//! The *History* page's *Day history*: the last two weeks as a grid of days and hours, and beside it what
//! the chosen hour was like. The figures are those of [`crate::history::days`] (rule 312), read from the
//! history's files on a worker thread: when the page is opened, and once a minute while it is shown.
//!
//! * **Rule 313, a cell says what was recorded.** It has one of five steps of colour for the highest minute
//!   of its hour; an hour without rows is hatched ("TMOP was not running"), one whose rows have no
//!   reading for what is shown is an empty frame, and one that has not ended or that the clock left out is
//!   blank. None of
//!   them has the colour of a low figure.

use super::inventory_words::weekday;
use super::kit::{self, empty_state, section_card};
use super::pro_pages::{page_layout, toolbar};
use super::theme::{self, Palette};
use super::widgets::{self, ScrollArea029 as _};
use super::{App, FrameData, Page};
use crate::history::days::{self, Days, Hour, Minute, Top};
use crate::history::store::Writing;
use crate::history::{Config, Day};
use crate::i18n::Lang;
use crate::pro::Loader;
use crate::process::format_bytes;
use crate::tr;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, StrokeKind};
use std::time::{Duration, Instant};

/// The views of the *History* page, in the order of its switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistoryView {
    #[default]
    Days,
    /// The reports about games, while their module is on.
    Games,
    Apps,
}

impl HistoryView {
    pub const ALL: [HistoryView; 3] = [HistoryView::Days, HistoryView::Games, HistoryView::Apps];

    fn label(self, lang: Lang) -> &'static str {
        match self {
            HistoryView::Days => tr!(lang, nav_day_history),
            HistoryView::Games => tr!(lang, games_title),
            HistoryView::Apps => tr!(lang, apps),
        }
    }
}

/// What the grid shows of each hour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Metric {
    #[default]
    Cpu,
    Memory,
    Temperature,
}

impl Metric {
    pub const ALL: [Metric; 3] = [Metric::Cpu, Metric::Memory, Metric::Temperature];

    fn label(self, lang: Lang) -> &'static str {
        match self {
            Metric::Cpu => "CPU",
            Metric::Memory => tr!(lang, device_memory),
            Metric::Temperature => tr!(lang, temperature_unit),
        }
    }

    fn title(self, lang: Lang) -> &'static str {
        match self {
            Metric::Cpu => tr!(lang, days_cpu),
            Metric::Memory => tr!(lang, days_memory),
            Metric::Temperature => tr!(lang, days_temperature),
        }
    }

    /// The key of its colour ([`FrameData::metric`]).
    fn key(self) -> &'static str {
        match self {
            Metric::Cpu => "cpu",
            Metric::Memory => "memory",
            Metric::Temperature => "thermal",
        }
    }

    fn of(self, h: &Hour) -> Option<f32> {
        match self {
            Metric::Cpu => h.cpu_busiest_pct,
            Metric::Memory => h.mem_max_pct,
            Metric::Temperature => h.max_c(),
        }
    }

    /// The highest value of each step but the last: % or °C.
    fn steps(self) -> [f32; 4] {
        match self {
            Metric::Cpu | Metric::Memory => [20.0, 40.0, 60.0, 80.0],
            Metric::Temperature => [50.0, 60.0, 70.0, 80.0],
        }
    }

    /// The step of `v`, 0 to 4, by the whole figure that is shown: of a temperature that in °F, where that is set.
    fn step(self, v: f32, fahrenheit: bool) -> usize {
        let shown = |v: f32| if fahrenheit && self == Metric::Temperature { super::to_fahrenheit(v) } else { v }.round();
        self.steps().iter().filter(|s| shown(v) > shown(**s)).count()
    }
}

/// How much of the metric's colour each step has over the card.
const STEPS: [f32; 5] = [0.20, 0.38, 0.57, 0.78, 1.0];
/// How old the days may get while the page is shown: a row comes every minute.
const MAX_AGE: Duration = Duration::from_secs(60);
const GAP: f32 = 14.0;
/// The highest a row of the grid gets.
const ROW_MAX: f32 = 52.0;
const LEGEND_H: f32 = 20.0;
/// The plot of a curve, and the room for the figures at its left.
const PLOT_H: f32 = 84.0;
const AXIS_W: f32 = 38.0;

#[derive(Default)]
pub struct DayHistory {
    pub view: HistoryView,
    pub metric: Metric,
    pub days: Loader<Days>,
    /// The hour the user chose; without one the newest is shown.
    pub selected: Option<(Day, u8)>,
    asked: Option<Asked>,
}

/// When the days were asked for, and what the history was like then.
#[derive(Clone, Copy)]
struct Asked {
    at: Instant,
    days: u32,
    bytes: u64,
}

impl Asked {
    /// Whether the days read then are no longer those of now: a minute is over, more or fewer are to be shown, or a part
    /// was deleted.
    fn is_over(&self, days: u32, bytes: u64) -> bool {
        self.at.elapsed() > MAX_AGE || self.days != days || bytes < self.bytes
    }
}

/// What a cell of the grid stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Is {
    Step(usize, f32),
    /// Rows, but none with a reading.
    NoReading,
    NotRunning,
    /// An hour of which nothing can be said.
    Blank,
}

fn cell_is(days: &Days, metric: Metric, day: Day, hour: u8, fahrenheit: bool) -> Is {
    match days.hour(day, hour) {
        Some(h) => metric.of(h).map_or(Is::NoReading, |v| Is::Step(metric.step(v, fahrenheit), v)),
        None if days.is_blank(day, hour) => Is::Blank,
        None => Is::NotRunning,
    }
}

/// "Today", "Yesterday", "Sat 19".
fn day_name(lang: Lang, day: Day, today: Day) -> String {
    match today - day {
        0 => tr!(lang, today).into(),
        1 => tr!(lang, yesterday).into(),
        _ => tr!(lang, days_row, weekday = weekday(lang, days::weekday(day)), day = days::month_and_day(day).1.to_string()),
    }
}

/// "Thu, 31 Dec".
fn date(lang: Lang, day: Day) -> String {
    let (m, d) = days::month_and_day(day);
    tr!(lang, days_date, weekday = weekday(lang, days::weekday(day)), day = d.to_string(), month = super::findings_page::month(lang, m))
}

fn hour_name(lang: Lang, hour: u8) -> String {
    tr!(lang, days_hour, from = format!("{hour:02}"), to = format!("{:02}", hour + 1))
}

fn pct(v: f32) -> String {
    format!("{v:.0}%")
}

/// Where the cells of the grid are.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grid {
    /// The cells, without the names of the days and the hours.
    at: Rect,
    rows: usize,
}

impl Grid {
    fn cell(&self, row: usize, hour: usize) -> Rect {
        let (w, h) = (self.at.width() / 24.0, self.at.height() / self.rows as f32);
        Rect::from_min_size(pos2(self.at.left() + w * hour as f32, self.at.top() + h * row as f32), vec2(w, h)).shrink(if w < 20.0 { 1.0 } else { 1.5 })
    }

    fn hit(&self, pos: Pos2) -> Option<(usize, usize)> {
        if !self.at.contains(pos) {
            return None;
        }
        let of = |v: f32, n: usize| ((v * n as f32) as usize).min(n - 1);
        Some((of((pos.y - self.at.top()) / self.at.height(), self.rows), of((pos.x - self.at.left()) / self.at.width(), 24)))
    }
}

/// Slanted lines in `r`: nothing was recorded there.
fn hatch(p: &egui::Painter, r: Rect, color: Color32) {
    let (w, h) = (r.width(), r.height());
    let mut c = 5.0;
    while c < w + h {
        // From the left or bottom edge up to the top or right one.
        let (a, b) = ((c - h).max(0.0), c.min(w));
        p.line_segment([pos2(r.left() + a, r.top() + c - a), pos2(r.left() + b, r.top() + c - b)], Stroke::new(1.0_f32, color));
        c += 7.0;
    }
}

fn paint(p: &egui::Painter, r: Rect, is: Is, color: Color32, pal: &Palette) {
    let radius = if r.width() < 14.0 { 2.0 } else { 3.0 };
    match is {
        Is::Step(i, _) => {
            p.rect_filled(r, radius, theme::mix(pal.card, color, STEPS[i]));
        }
        Is::NoReading => {
            p.rect_stroke(r, radius, Stroke::new(1.0_f32, theme::mix(pal.card, pal.text, 0.25)), StrokeKind::Inside);
        }
        Is::NotRunning => hatch(p, r, theme::mix(pal.card, pal.text, 0.13)),
        Is::Blank => {}
    }
}

/// The curve of an hour: the points of each run of minutes without a gap.
fn runs(minutes: &[Minute], of: impl Fn(&Minute) -> Option<f32>) -> Vec<Vec<(u16, f32)>> {
    let mut out: Vec<Vec<(u16, f32)>> = Vec::new();
    for (at, v) in minutes.iter().filter_map(|m| Some((m.at, of(m)?))) {
        match out.last_mut() {
            Some(run) if run.last().is_some_and(|(last, _)| at.saturating_sub(*last) <= 1) => run.push((at, v)),
            _ => out.push(vec![(at, v)]),
        }
    }
    out
}

/// The lower and upper end of the temperature axis: 30 to 90 °C, or further in tens where a reading is.
fn temperature_range(minutes: &[Minute]) -> (f32, f32) {
    let all = || minutes.iter().flat_map(|m| [m.cpu_c, m.gpu_c]).flatten();
    (all().fold(30.0, |a: f32, v| a.min((v / 10.0).floor() * 10.0)), all().fold(90.0, |a: f32, v| a.max((v / 10.0).ceil() * 10.0)))
}

/// The labels below a curve: where (0..1) and the time.
fn times(hour: u8, length: u16, all: bool) -> Vec<(f32, String)> {
    let quarters = [0u16, 1, 2, 3, 4];
    quarters
        .into_iter()
        .filter(|q| all || q % 2 == 0)
        .map(|q| {
            let minute = length / 4 * q;
            let (h, m) = if q == 4 { (hour + 1, 0) } else { (hour, minute % 60) };
            (f32::from(q) / 4.0, format!("{h:02}:{m:02}"))
        })
        .collect()
}

struct Curve<'a> {
    minutes: &'a [Minute],
    of: fn(&Minute) -> Option<f32>,
    color: Color32,
    fill: bool,
    dashed: bool,
}

/// A plot with three figures at its left (from the top) and the `curves`.
fn plot(p: &egui::Painter, rect: Rect, pal: &Palette, length: u16, (lo, hi): (f32, f32), figures: [String; 3], curves: &[Curve<'_>]) {
    let at = Rect::from_min_max(pos2(rect.left() + AXIS_W, rect.top() + 6.0), pos2(rect.right(), rect.bottom() - 6.0));
    let x = |minute: u16| at.left() + at.width() * (f32::from(minute) / f32::from(length)).clamp(0.0, 1.0);
    let y = |v: f32| at.bottom() - at.height() * ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    let lines = curves.iter().enumerate().map(|(i, c)| (widgets::trace_color(i, c.color), c)).flat_map(|(color, c)| {
        runs(c.minutes, c.of).into_iter().map(move |run| {
            // A row stands for its whole minute: the line goes on to where the next one begins.
            let (last, v) = run[run.len() - 1];
            let line: Vec<Pos2> = run.iter().copied().chain([(last + 1, v)]).map(|(m, v)| pos2(x(m), y(v))).collect();
            (color, c, line)
        })
    });
    let lines: Vec<(Color32, &Curve<'_>, Vec<Pos2>)> = lines.collect();
    // The grid goes over the filled areas.
    for (color, _, line) in lines.iter().filter(|(_, c, _)| c.fill) {
        let fill = theme::mix(pal.card, *color, 0.22);
        let mut mesh = egui::Mesh::default();
        for (i, q) in line.iter().enumerate() {
            mesh.colored_vertex(*q, fill);
            mesh.colored_vertex(pos2(q.x, at.bottom()), fill);
            if i > 0 {
                let n = i as u32 * 2;
                mesh.add_triangle(n - 2, n - 1, n);
                mesh.add_triangle(n - 1, n, n + 1);
            }
        }
        p.add(mesh);
    }
    for (i, text) in figures.iter().enumerate() {
        let y = at.top() + at.height() * i as f32 / 2.0;
        p.line_segment([pos2(at.left(), y), pos2(at.right(), y)], Stroke::new(1.0_f32, pal.grid));
        p.text(pos2(at.left() - 6.0, y), Align2::RIGHT_CENTER, text, theme::mono(10.0), pal.text_faint);
    }
    for (color, c, line) in lines {
        let stroke = Stroke::new(1.5_f32, color);
        if c.dashed {
            p.extend(Shape::dashed_line(&line, stroke, 4.0, 3.0));
        } else {
            p.add(Shape::line(line, stroke));
        }
    }
}

/// Rows of the panel of an hour, from the top.
struct Panel<'a> {
    ui: &'a mut egui::Ui,
    pal: Palette,
    w: f32,
}

impl Panel<'_> {
    fn row(&mut self, h: f32) -> (egui::Painter, Rect) {
        let (r, _) = self.ui.allocate_exact_size(vec2(self.w, h), Sense::hover());
        (self.ui.painter().clone(), r)
    }

    /// `label` at the left and `value` at the right, or below it where both have no room in one line.
    fn pair(&mut self, label: &str, label_font: egui::FontId, label_color: Color32, value: &str) -> Rect {
        let font = theme::mono(12.0);
        let p = self.ui.painter().clone();
        let one = widgets::text_width(&p, label, label_font.clone()) + widgets::text_width(&p, value, font.clone()) + 12.0 <= self.w;
        let (p, r) = self.row(if one { 22.0 } else { 40.0 });
        widgets::text_fit(&p, pos2(r.left(), r.top() + 11.0), Align2::LEFT_CENTER, label, label_font, label_color, self.w);
        widgets::text_fit(&p, pos2(r.right(), r.bottom() - 11.0), Align2::RIGHT_CENTER, value, font, self.pal.text, self.w);
        r
    }

    fn heading(&mut self, text: &str) {
        let pal = self.pal;
        let galley = self.ui.painter().layout(text.to_uppercase(), theme::semibold(10.5), pal.text_faint, self.w);
        let (p, r) = self.row(galley.size().y + 13.0);
        p.galley(pos2(r.left(), r.top() + 9.0), galley, pal.text_faint);
    }

    /// The program that was first most often, and a bar for how often.
    fn program(&mut self, lang: Lang, title: &str, top: &Top, of: u32, color: Color32) {
        self.heading(title);
        let pal = self.pal;
        let minutes = tr!(lang, days_minutes, n = top.minutes.to_string(), of = of.to_string());
        let (p, r) = self.row(30.0);
        let used = p.text(pos2(r.right(), r.top() + 11.0), Align2::RIGHT_CENTER, minutes, theme::mono(12.0), pal.text_dim);
        let name = widgets::text_fit(&p, pos2(r.left(), r.top() + 11.0), Align2::LEFT_CENTER, &top.name, theme::ui(13.0), pal.text, used.left() - r.left() - 10.0);
        widgets::bar(&p, Rect::from_min_size(pos2(r.left(), r.top() + 23.0), vec2(self.w, 3.0)), top.minutes as f32 / of.max(1) as f32, color);
        self.ui.interact(name, self.ui.scope_id().with(("day-program", title)), Sense::hover()).on_hover_text(&top.name);
    }
}

impl App {
    /// The *History* page: its switch and the view chosen with it.
    pub fn history_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        match self.pro.day_history.view {
            HistoryView::Games if self.games_on() => self.games_page(ui, fd),
            HistoryView::Days | HistoryView::Games => self.day_history_page(ui, fd),
            HistoryView::Apps => self.app_history_page(ui, fd),
        }
    }

    /// The views there are now.
    fn history_views(&self) -> Vec<HistoryView> {
        HistoryView::ALL.into_iter().filter(|v| *v != HistoryView::Games || self.games_on()).collect()
    }

    /// The switch between the views of the page, for the right end of the toolbar.
    pub(super) fn history_switch(&mut self, ui: &mut egui::Ui, lang: Lang, pal: &Palette) {
        let (view, views) = (self.pro.day_history.view, self.history_views());
        let at = views.iter().position(|v| *v == view).unwrap_or(0);
        if let Some(i) = widgets::segmented(ui, &views.iter().map(|v| v.label(lang)).collect::<Vec<_>>(), at, pal, false) {
            self.pro.day_history.view = views[i];
        }
    }

    /// How wide [`App::history_switch`] is.
    pub(super) fn history_switch_width(&self, p: &egui::Painter, lang: Lang) -> f32 {
        self.history_views().iter().map(|v| widgets::text_width(p, v.label(lang), theme::semibold(13.0)) + 24.0).sum::<f32>() + 6.0
    }

    fn day_history_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let (pal, lang) = (fd.pal, fd.lang);
        let status = self.history.status();
        let config = Config::from_settings(&self.settings.history);
        let state = &mut self.pro.day_history;
        state.days.poll();
        let over = state.asked.is_some_and(|a| a.is_over(days::shown(&config), status.bytes));
        if !state.days.is_loading() && (over || state.days.stale(MAX_AGE)) {
            state.asked = Some(Asked { at: Instant::now(), days: days::shown(&config), bytes: status.bytes });
            let dir = status.dir.clone();
            state.days.start(move || days::read(&dir, &config));
        }
        if state.days.is_loading() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let off = status.writing == Writing::Off;
        let days = state.days.ok();
        let mut parts = Vec::new();
        if off {
            parts.push(tr!(lang, days_off).to_string());
        }
        if days.is_some_and(|d| d.in_part) {
            parts.push(tr!(lang, days_in_part).to_string());
        }
        parts.extend([tr!(lang, days_about).to_string(), tr!(lang, days, n = u64::from(days::shown(&config))), tr!(lang, days_stay).to_string(), Page::AppHistory.shortcut().into()]);
        let subtitle = parts.join(" \u{b7} ");
        let need = self.history_switch_width(ui.painter(), lang);
        let body = self.page_title_beside(ui, &pal, tr!(lang, nav_day_history), &subtitle, need);
        let (tools, area) = page_layout(body, need);
        toolbar(ui, tools, |ui| self.history_switch(ui, lang, &pal));
        let p = ui.painter().clone();
        // Without days the page is one card, as high as the page (rule 261).
        let instead = |text: &str| {
            widgets::card(&p, area, &pal);
            empty_state(&p, area.shrink(22.0), &pal, text);
        };
        let state = &self.pro.day_history;
        let days = match state.days.get() {
            Some(Ok(d)) => d,
            Some(Err(e)) => return instead(&tr!(lang, read_failed, error = e.as_str())),
            None => return instead(tr!(lang, days_reading)),
        };
        let Some(newest) = days.newest() else {
            return instead(if off { tr!(lang, days_none_off) } else { tr!(lang, days_none) });
        };
        // A day that is no longer shown takes the choice with it.
        let selected = state.selected.filter(|(d, _)| days.days.iter().any(|(day, _)| day == d)).unwrap_or(newest);
        let cards = kit::hsplit(area, &[2.0, 1.0], GAP);
        let (metric, chosen) = self.day_grid(ui, cards[0], fd, days, state.metric, selected);
        self.hour_panel(ui, cards[1], fd, days, selected);
        let state = &mut self.pro.day_history;
        state.metric = metric.unwrap_or(state.metric);
        state.selected = chosen.or(state.selected);
    }

    /// The days and hours. Returns the metric and the hour clicked.
    fn day_grid(&self, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>, days: &Days, metric: Metric, selected: (Day, u8)) -> (Option<Metric>, Option<(Day, u8)>) {
        let (pal, lang) = (fd.pal, fd.lang);
        let p = ui.painter().clone();
        let labels = Metric::ALL.map(|m| m.label(lang));
        let switch_w = labels.iter().map(|l| widgets::text_width(&p, l, theme::semibold(13.0)) + 24.0).sum::<f32>() + 4.0;
        // The title and the switch in one row, or below each other.
        let content = section_card(&p, rect, &pal, metric.title(lang), "");
        let beside = Metric::ALL.iter().all(|m| kit::section_title_width(&p, m.title(lang)) + 16.0 + switch_w <= content.width());
        let top = if beside { rect.top() + 9.0 } else { content.top() };
        let at = Rect::from_min_size(pos2(if beside { content.right() - switch_w } else { content.left() }, top), vec2(switch_w, 34.0));
        let clicked = kit::row_ui(ui, at, |ui| widgets::segmented(ui, &labels, Metric::ALL.iter().position(|m| *m == metric).unwrap_or(0), &pal, false));

        let name_font = theme::ui(12.5);
        let today = days.now.day;
        let names: Vec<String> = days.days.iter().map(|(d, _)| day_name(lang, *d, today)).collect();
        let name_w = names.iter().map(|n| widgets::text_width(&p, n, theme::semibold(12.5))).fold(0.0, f32::max) + 12.0;
        let hours_top = at.bottom() + 10.0;
        let color = fd.metric(metric.key());
        let fahrenheit = self.settings.fahrenheit();
        let is = |day: Day, hour: u8| cell_is(days, metric, day, hour, fahrenheit);
        let missing = days.days.iter().any(|(d, _)| (0..24).any(|h| is(*d, h) == Is::NoReading));
        let legend = self.grid_legend(lang, metric, missing);
        let legend_w = (content.width() - name_w).max(120.0);
        let legend_rows = legend_lines(&p, &legend, legend_w);
        let legend_h = legend_rows.len() as f32 * LEGEND_H;
        let grid_top = hours_top + 18.0;
        let room = content.bottom() - legend_h - 10.0 - grid_top;
        let h = room.min(ROW_MAX * names.len() as f32).max(names.len() as f32 * 8.0);
        let grid = Grid { at: Rect::from_min_size(pos2(content.left() + name_w, grid_top), vec2(content.width() - name_w, h)), rows: names.len() };
        for hour in (0..24).step_by(3) {
            p.text(pos2(grid.cell(0, hour).center().x, hours_top + 7.0), Align2::CENTER_CENTER, format!("{hour:02}"), theme::mono(11.0), pal.text_faint);
        }
        for (row, ((day, _), name)) in days.days.iter().zip(&names).enumerate() {
            let on = *day == selected.0;
            p.text(pos2(content.left(), grid.cell(row, 0).center().y), Align2::LEFT_CENTER, name, if on { theme::semibold(12.5) } else { name_font.clone() }, if on { pal.text } else { pal.text_dim });
            for hour in 0..24u8 {
                let r = grid.cell(row, usize::from(hour));
                paint(&p, r, is(*day, hour), color, &pal);
                if (*day, hour) == selected {
                    p.rect_stroke(r.expand(1.0), 4.0, Stroke::new(2.0_f32, pal.text), StrokeKind::Outside);
                }
            }
        }
        for (i, line) in legend_rows.iter().enumerate() {
            let y = grid.at.bottom() + 10.0 + LEGEND_H * (i as f32 + 0.5);
            let mut x = grid.at.left();
            for &n in line {
                let (is, text) = &legend[n];
                paint(&p, Rect::from_center_size(pos2(x + 7.0, y), vec2(14.0, 10.0)), *is, color, &pal);
                x = p.text(pos2(x + 20.0, y), Align2::LEFT_CENTER, text, theme::ui(11.5), pal.text_dim).right() + 14.0;
            }
        }

        let response = ui.interact(grid.at, ui.scope_id().with("day-grid"), Sense::click());
        let here = response.hover_pos().and_then(|pos| grid.hit(pos)).map(|(row, hour)| (days.days[row].0, hour as u8)).filter(|(d, h)| is(*d, *h) != Is::Blank);
        let mut chosen = None;
        if let Some((day, hour)) = here {
            chosen = response.clicked().then_some((day, hour));
            let what = match is(day, hour) {
                Is::Step(_, v) => format!("{} {}", metric.label(lang), self.metric_text(metric, v)),
                Is::NoReading => tr!(lang, no_reading).into(),
                _ if days.in_part => tr!(lang, days_no_lines).into(),
                _ => tr!(lang, days_not_running).into(),
            };
            response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui_at_pointer(|ui| {
                ui.strong(format!("{} \u{b7} {}", date(lang, day), hour_name(lang, hour)));
                ui.label(what);
            });
        }
        (clicked.map(|i| Metric::ALL[i]), chosen)
    }

    fn metric_text(&self, metric: Metric, v: f32) -> String {
        if metric == Metric::Temperature { self.temp(v) } else { pct(v) }
    }

    fn grid_legend(&self, lang: Lang, metric: Metric, missing: bool) -> Vec<(Is, String)> {
        let steps = metric.steps();
        let text = |v: f32| self.metric_text(metric, v);
        let mut out = vec![(Is::Step(0, 0.0), tr!(lang, days_up_to, value = text(steps[0])))];
        out.extend((1..4).map(|i| (Is::Step(i, 0.0), text(steps[i]))));
        out.push((Is::Step(4, 0.0), tr!(lang, days_over, value = text(steps[3]))));
        out.push((Is::NotRunning, tr!(lang, days_not_running).into()));
        if missing {
            out.push((Is::NoReading, tr!(lang, no_reading).into()));
        }
        out
    }

    /// What the hour was like.
    fn hour_panel(&self, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>, days: &Days, (day, hour): (Day, u8)) {
        let (pal, lang) = (fd.pal, fd.lang);
        let p = ui.painter().clone();
        let content = section_card(&p, rect, &pal, &date(lang, day), "");
        widgets::text_fit(&p, pos2(content.left(), content.top() + 16.0), Align2::LEFT_CENTER, &hour_name(lang, hour), theme::light(24.0), pal.text, content.width());
        let below = Rect::from_min_max(pos2(content.left(), content.top() + 42.0), pos2(content.right(), rect.bottom() - 2.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(below).id_salt(("day-hour", day, hour)), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_029(ui, [false, false], |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                let mut panel = Panel { w: ui.available_width(), ui, pal };
                match days.hour(day, hour) {
                    Some(h) => self.hour_rows(&mut panel, fd, h, hour),
                    None => {
                        let galley = p.layout(if days.in_part { tr!(lang, days_unread_hour) } else { tr!(lang, days_empty_hour) }.to_string(), theme::ui(13.0), pal.text_dim, panel.w);
                        let (p, r) = panel.row(galley.size().y);
                        p.galley(r.min, galley, pal.text_dim);
                    }
                }
                panel.row(16.0);
            });
        });
    }

    fn hour_rows(&self, panel: &mut Panel<'_>, fd: &FrameData<'_>, h: &Hour, hour: u8) {
        let (pal, lang) = (fd.pal, fd.lang);
        let (cpu, memory, thermal, gpu) = (fd.metric("cpu"), fd.metric("memory"), fd.metric("thermal"), fd.metric("gpu"));
        let title = theme::semibold(13.0);
        let value = match (h.cpu_avg_pct, h.cpu_max_pct) {
            (Some(avg), Some(max)) => tr!(lang, days_avg_peak, avg = pct(avg), peak = pct(max)),
            _ => tr!(lang, no_reading).into(),
        };
        panel.pair("CPU", title.clone(), pal.text, &value);
        let length = h.length();
        let has = |of: fn(&Minute) -> Option<f32>| h.minutes.iter().any(|m| of(m).is_some());
        if has(|m| m.cpu_pct) {
            let (p, r) = panel.row(PLOT_H);
            plot(&p, r, &pal, length, (0.0, 100.0), ["100%".into(), "50".into(), "0".into()], &[Curve { minutes: &h.minutes, of: |m| m.cpu_pct, color: cpu, fill: true, dashed: false }]);
        }
        if h.max_c().is_some() {
            panel.row(8.0);
            let figures: Vec<String> = [("CPU", h.cpu_max_c), ("GPU", h.gpu_max_c)].into_iter().filter_map(|(name, c)| Some(format!("{name} {}", self.temp(c?)))).collect();
            panel.pair(tr!(lang, metric_thermals), title, pal.text, &figures.join(" \u{b7} "));
            let (lo, hi) = temperature_range(&h.minutes);
            let (p, r) = panel.row(PLOT_H);
            let figure = |c: f32| self.temp(c).trim_end_matches(['C', 'F']).replace(' ', "");
            // Both are temperatures: told apart by the line, not by the colour alone.
            let curves = [Curve { minutes: &h.minutes, of: |m| m.cpu_c, color: thermal, fill: false, dashed: false }, Curve { minutes: &h.minutes, of: |m| m.gpu_c, color: gpu, fill: false, dashed: true }];
            plot(&p, r, &pal, length, (lo, hi), [hi, (lo + hi) / 2.0, lo].map(figure), &curves);
        }
        let (p, r) = panel.row(18.0);
        let plot_w = r.width() - AXIS_W;
        for (x, text) in times(hour, length, plot_w >= 230.0) {
            let align = if x == 0.0 { Align2::LEFT_CENTER } else if x == 1.0 { Align2::RIGHT_CENTER } else { Align2::CENTER_CENTER };
            p.text(pos2(r.left() + AXIS_W + plot_w * x, r.center().y), align, text, theme::mono(10.0), pal.text_faint);
        }
        if h.cpu_max_c.is_some() && h.gpu_max_c.is_some() {
            let (p, r) = panel.row(18.0);
            let mut x = r.left() + AXIS_W;
            for (i, (name, color)) in [("CPU", thermal), ("GPU", gpu)].into_iter().enumerate() {
                let line = [pos2(x, r.center().y), pos2(x + 16.0, r.center().y)];
                let stroke = Stroke::new(1.5_f32, widgets::trace_color(i, color));
                if i == 1 {
                    p.extend(Shape::dashed_line(&line, stroke, 4.0, 3.0));
                } else {
                    p.line_segment(line, stroke);
                }
                x = p.text(pos2(x + 22.0, r.center().y), Align2::LEFT_CENTER, format!("{name} \u{b0}"), theme::ui(11.0), pal.text_dim).right() + 14.0;
            }
        }
        let (p, r) = panel.row(18.0);
        p.line_segment([pos2(r.left(), r.bottom() - 4.0), pos2(r.right(), r.bottom() - 4.0)], Stroke::new(1.0_f32, pal.sidebar_rule));
        let of = h.minutes.len() as u32;
        if let Some(top) = &h.top_cpu {
            panel.program(lang, tr!(lang, days_top_cpu), top, of, cpu);
        }
        if let Some(top) = &h.top_mem {
            panel.program(lang, tr!(lang, days_top_memory), top, of, memory);
        }
        panel.row(8.0);
        let font = theme::ui(13.0);
        if let (Some(used), Some(total)) = (h.mem_max, h.mem_total) {
            panel.pair(tr!(lang, device_memory), font.clone(), pal.text_dim, &tr!(lang, days_memory_most, used = format_bytes(used as f64), total = format_bytes(total as f64)));
        }
        if let Some(avg) = h.gpu_avg_pct {
            panel.pair(tr!(lang, days_gpu), font.clone(), pal.text_dim, &tr!(lang, days_average, value = pct(avg)));
        }
        // Only what the system reported: "never" would say more than TMOP knows (rule 268).
        if let Some((held, told)) = h.held.filter(|(held, _)| *held > 0) {
            let r = panel.pair(tr!(lang, days_held), font, pal.text_dim, &tr!(lang, days_minutes, n = held.to_string(), of = told.to_string()));
            panel.ui.interact(r, panel.ui.scope_id().with("day-held"), Sense::hover()).on_hover_text(tr!(lang, days_held_about));
        }
    }
}

/// The entries of the legend by line, each line at most `w` wide.
fn legend_lines(p: &egui::Painter, legend: &[(Is, String)], w: f32) -> Vec<Vec<usize>> {
    let (mut lines, mut x) = (vec![Vec::new()], 0.0);
    for (i, (_, text)) in legend.iter().enumerate() {
        let need = 20.0 + widgets::text_width(p, text, theme::ui(11.5));
        if x + need > w && x > 0.0 {
            lines.push(Vec::new());
            x = 0.0;
        }
        lines.last_mut().unwrap().push(i);
        x += need + 14.0;
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::days::Local;

    const TODAY: Day = 20_453; // 2025-12-31, a Wednesday

    fn days(hours: &[(Day, u8, Hour)], now: u8) -> Days {
        let of = |d: Day, h: u8| hours.iter().find(|(day, hour, _)| (*day, *hour) == (d, h)).map(|(_, _, h)| h.clone());
        Days { now: Local { day: TODAY, hour: now, minute: 0 }, days: (TODAY - 13..=TODAY).map(|d| (d, (0..24).map(|h| of(d, h)).collect())).collect(), skipped: vec![(TODAY - 2, 2)], in_part: false }
    }

    /// Rule 313: what is not known never looks like a low figure.
    #[test]
    fn a_cell_says_what_was_recorded() {
        let d = days(&[(TODAY, 3, Hour { cpu_busiest_pct: Some(0.0), ..Default::default() })], 5);
        let is = |metric, day, hour| cell_is(&d, metric, day, hour, false);
        assert_eq!(is(Metric::Cpu, TODAY, 3), Is::Step(0, 0.0));
        assert_eq!(is(Metric::Temperature, TODAY, 3), Is::NoReading);
        assert_eq!(is(Metric::Cpu, TODAY, 5), Is::Blank, "the first row of the hour that runs is not written yet");
        assert_eq!(is(Metric::Cpu, TODAY, 6), Is::Blank);
        assert_eq!(is(Metric::Cpu, TODAY, 4), Is::NotRunning);
        assert_eq!(is(Metric::Cpu, TODAY - 2, 2), Is::Blank, "the clock left it out");
        assert_eq!(is(Metric::Cpu, TODAY - 1, 23), Is::NotRunning);
        // By the figure as it is shown: 20.4 is "20%", so "up to 20%".
        assert_eq!([0.0, 20.0, 20.4, 20.6, 40.0, 80.0, 81.0, 100.0].map(|v| Metric::Cpu.step(v, true)), [0, 0, 0, 1, 1, 3, 4, 4]);
        assert_eq!([49.0, 51.0, 80.0, 95.0].map(|v| Metric::Temperature.step(v, false)), [0, 1, 3, 4]);
        // 50.4 °C is "50 °C" and "123 °F", and the first step goes to "50 °C" and "122 °F".
        assert_eq!([false, true].map(|f| Metric::Temperature.step(50.4, f)), [0, 1]);
    }

    /// A deleted history is read again at once, and so is one with other days to keep.
    #[test]
    fn when_the_days_are_read_again() {
        let asked = Asked { at: Instant::now(), days: 14, bytes: 500 };
        assert_eq!([(14, 500), (14, 900), (14, 0), (7, 500)].map(|(d, b)| asked.is_over(d, b)), [false, false, true, true]);
    }

    #[test]
    fn names_of_days_and_hours() {
        assert_eq!([0, 1, 2].map(|n| day_name(Lang::En, TODAY - n, TODAY)), ["Today", "Yesterday", "Mon 29"]);
        assert_eq!([0, 1, 2].map(|n| day_name(Lang::De, TODAY - n, TODAY)), ["Heute", "Gestern", "Mo 29."]);
        assert_eq!([Lang::En, Lang::De].map(|l| date(l, TODAY)), ["Wed, 31 Dec", "Mi, 31. Dez"]);
        assert_eq!([Lang::En, Lang::De].map(|l| hour_name(l, 23)), ["23:00 to 24:00", "23 bis 24 Uhr"]);
    }

    #[test]
    fn the_times_below_a_curve() {
        let t = |length, all| times(2, length, all).into_iter().map(|(_, t)| t).collect::<Vec<_>>();
        assert_eq!(t(60, true), ["02:00", "02:15", "02:30", "02:45", "03:00"]);
        assert_eq!(t(60, false), ["02:00", "02:30", "03:00"]);
        assert_eq!(t(120, true), ["02:00", "02:30", "02:00", "02:30", "03:00"], "the clock went back");
    }

    /// A minute without a row or without a reading breaks the line.
    #[test]
    fn a_gap_breaks_the_curve() {
        let m = |at, cpu_pct| Minute { at, cpu_pct, ..Default::default() };
        let minutes = [m(0, Some(1.0)), m(1, Some(2.0)), m(2, None), m(3, Some(3.0)), m(10, Some(4.0))];
        assert_eq!(runs(&minutes, |m| m.cpu_pct), [vec![(0, 1.0), (1, 2.0)], vec![(3, 3.0)], vec![(10, 4.0)]]);
        assert!(runs(&minutes, |m| m.gpu_c).is_empty());
    }

    #[test]
    fn the_temperature_axis_holds_every_reading() {
        let m = |c| [Minute { cpu_c: c, ..Default::default() }];
        assert_eq!([None, Some(60.0), Some(104.0), Some(12.0), Some(-3.0)].map(|c| temperature_range(&m(c))), [(30.0, 90.0), (30.0, 90.0), (30.0, 110.0), (10.0, 90.0), (-10.0, 90.0)]);
    }

    #[test]
    fn the_pointer_finds_its_cell() {
        let g = Grid { at: Rect::from_min_size(pos2(100.0, 50.0), vec2(480.0, 280.0)), rows: 14 };
        for (row, hour) in [(0, 0), (13, 23), (5, 17)] {
            assert_eq!(g.hit(g.cell(row, hour).center()), Some((row, hour)));
        }
        assert_eq!(g.hit(g.at.max), Some((13, 23)));
        assert_eq!(g.hit(pos2(99.0, 60.0)), None);
    }
}
