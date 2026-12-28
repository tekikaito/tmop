//! Findings page (#336): real problems the PC recorded (the Windows Event Log first), each with
//! its severity, text, count, time and source, and the state of every source. Reached from the
//! health verdict on Summary. The read runs on a worker ([`crate::pro::Loader`]) and only when the
//! page asks for it (first open, Refresh), so it never slows the frames.
//!
//! What the page shows is decided by the small pure functions below (TESTING.md, "What the pages
//! decide"); the drawing code only lays their results out.

use super::assistant::{self, Act, AssistantUi};
use super::kit::empty_state;
use super::pro_pages::{page_layout, toolbar};
use super::theme::{self, with_alpha, Palette};
use super::widgets::{self, Icon};
use super::{App, FrameData};
use crate::assistant::ask::{Kind, Span, Subject};
use crate::assistant::config::Assistant;
use crate::findings::{clean, counted, not_judged, Finding, Read, Report, Severity, SourceState, SourceStatus};
use crate::i18n::Lang;
use crate::pro::Loader;
use crate::tr;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, Sense};

/// Width the toolbar needs: the Refresh button.
const TOOLBAR_W: f32 = 120.0;
/// A finding's row without the lines of its text.
const ROW_PAD: f32 = 43.0;
/// The least height of a finding's row.
const ROW_H: f32 = 60.0;
/// The most lines of a finding's text; the hover has all of it.
const TEXT_ROWS: usize = 3;
const SOURCE_H: f32 = 22.0;

/// The colour class of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Danger,
    Warn,
    Info,
    Ok,
    Muted,
}

/// The colour class of a severity: errors and worse red, warnings orange, information blue.
pub fn severity_tone(s: Severity) -> Tone {
    match s {
        Severity::Critical | Severity::Error => Tone::Danger,
        Severity::Warning => Tone::Warn,
        Severity::Info => Tone::Info,
    }
}

/// What the loader holds, as the page and the Summary link see it.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    pub report: Option<&'a Report>,
    pub loading: bool,
    /// The read failed as a whole (the worker's error).
    pub error: Option<&'a str>,
    /// This system has a source TMOP can read (Windows); elsewhere "not available on this system yet".
    pub available: bool,
    /// The time now, seconds since 1970 UTC: how old the read is.
    pub now: i64,
}

/// Takes a finished read in and says what the loader holds. The page and the Summary link get their
/// view only here, so neither can show a loader it forgot to poll.
pub fn polled(load: &mut Loader<Read>, now: i64) -> View<'_> {
    load.poll();
    View { report: load.ok().map(|r| &r.report), loading: load.is_loading(), error: load.error(), available: AVAILABLE, now }
}

/// The findings link of the Summary hero: its text and its tooltip. Only [`polled_link`] makes one,
/// so the hero cannot be drawn without the loader having been polled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    text: String,
    tooltip: String,
}

impl Link {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn tooltip(&self) -> &str {
        &self.tooltip
    }
}

/// The Summary hero's link from the loader, polled.
pub fn polled_link(lang: Lang, load: &mut Loader<Read>, now: i64, offset: i64) -> Link {
    let v = polled(load, now);
    Link { text: summary_link(lang, v), tooltip: link_tooltip(lang, v, offset) }
}

/// Whether this system has a source TMOP can read.
pub const AVAILABLE: bool = cfg!(windows);

/// The words for a system without a source.
const NOT_AVAILABLE: &str = "not available on this system yet";

/// The subtitle: what is being done, or how many findings over how many days, the sources read in
/// part or not at all, the records not judged, and when it was read (rule 57).
pub fn subtitle(v: View<'_>, offset: i64) -> String {
    match v {
        View { loading: true, .. } => "Reading the sources\u{2026}".into(),
        View { error: Some(e), .. } => format!("Could not read: {e}"),
        View { available: false, .. } => format!("Recorded problems are {NOT_AVAILABLE}"),
        View { report: Some(r), .. } => {
            let days = r.sources.iter().map(|s| s.days).max().unwrap_or(0);
            format!("Last {} \u{b7} {} \u{b7} read at {}", counted(u64::from(days), "day", "days"), r.summary(), clock(r.read_at, offset))
        }
        View { report: None, .. } => "Not read yet".into(),
    }
}

/// What a source counts in its line, where it has no words of its own: devices, drives, else
/// records.
fn noun(s: &SourceStatus) -> (&'static str, &'static str) {
    match s.source {
        crate::findings::devices::SOURCE => ("device", "devices"),
        crate::findings::drives::SOURCE => ("drive", "drives"),
        _ => ("record", "records"),
    }
}

/// One line per source: its name and state, how many records it looked at, how many it could not
/// decode and whether it stopped at its limit; and the tone of that line. What TMOP does not read by
/// design, or could not judge yet, is muted; what failed is a warning.
pub fn source_line(s: &SourceStatus) -> (String, Tone) {
    match &s.state {
        SourceState::Readable => {
            let looked = s.scope.clone().unwrap_or_else(|| format!("read {}", counted(u64::from(s.examined), noun(s).0, noun(s).1)));
            let mut t = format!("{}: {looked}", s.source.name);
            if s.skipped > 0 {
                t.push_str(&format!(", {} could not be {}", s.skipped, if noun(s).1 == "records" { "decoded" } else { "read" }));
            }
            if s.capped {
                t.push_str(" (stopped at the limit, older records were not read)");
            }
            if s.unjudged > 0 {
                t.push_str(&format!(" \u{b7} {}", not_judged(s.unjudged)));
            }
            if s.partial() {
                t.push_str(" \u{b7} read in part");
            }
            if let Some(why) = &s.stopped {
                t.push_str(&format!(": {why}"));
            }
            (t, if !s.partial() { Tone::Ok } else if s.by_design { Tone::Muted } else { Tone::Warn })
        }
        SourceState::NotReadable(_) => (format!("{}: {}", s.source.name, s.state.text()), if s.by_design { Tone::Muted } else { Tone::Warn }),
        SourceState::NotAvailable => (format!("{}: {}", s.source.name, s.state.text()), Tone::Muted),
    }
}

/// The text in place of the list when there are no findings: what can and cannot be said.
/// Never "no problems" (rule 57).
pub fn empty_text(v: View<'_>) -> String {
    let Some(r) = v.report.filter(|_| !v.loading && v.error.is_none() && v.available) else {
        return match v {
            View { loading: true, .. } => "Reading\u{2026}".into(),
            View { error: Some(e), .. } => format!("The sources could not be read: {e}\nTMOP cannot say whether there were problems."),
            View { available: false, .. } => format!("Recorded problems are {NOT_AVAILABLE}."),
            _ => "Not read yet. Press Refresh to read the sources.".into(),
        };
    };
    if r.sources.iter().all(|s| s.state != SourceState::Readable) {
        return "No source could be read, so TMOP cannot say whether there were problems.".into();
    }
    let mut t = if r.complete() {
        "None of the problems TMOP looks for were found.".to_string()
    } else {
        "None of the problems TMOP looks for were found in what could be read.\nSome sources were read only in part or not at all (see above), so there may be more.".to_string()
    };
    if r.unjudged() > 0 {
        let (count, verb) = (counted(u64::from(r.unjudged()), "other warning or error", "other warnings and errors"), if r.unjudged() == 1 { "was" } else { "were" });
        t.push_str(&format!("\n{count} in the log {verb} not judged."));
    }
    t
}

/// How old a read is, once it is older than an hour: "read 3 h ago".
pub fn age_text(lang: Lang, read_at: i64, now: i64) -> Option<String> {
    let hours = now.saturating_sub(read_at) / 3600;
    match hours {
        i64::MIN..=0 => None,
        1..=47 => Some(tr!(lang, problems_age_hours, hours = hours.to_string())),
        _ => Some(tr!(lang, problems_age_days, n = (hours / 24) as u64)),
    }
}

/// The link on the Summary hero: how the findings stand, in a few words, with what was not read or
/// not judged, and the age of an old read (rule 57). A list: each entry stands for itself, so nothing depends on
/// what the others say or on their order (rule 223).
pub fn summary_link(lang: Lang, v: View<'_>) -> String {
    let mut entries: Vec<String> = Vec::new();
    match v {
        View { loading: true, .. } => entries.push(tr!(lang, problems_reading).into()),
        View { error: Some(_), .. } => entries.push(tr!(lang, problems_failed).into()),
        View { available: false, .. } => entries.push(tr!(lang, problems_unavailable).into()),
        View { report: None, .. } => entries.push(tr!(lang, problems_not_read).into()),
        View { report: Some(r), .. } => {
            let (partial, unread) = r.gaps();
            if unread == r.sources.len() {
                entries.push(tr!(lang, problems_not_readable).into());
            } else {
                entries.push(if !r.findings.is_empty() {
                    tr!(lang, problems_found, n = r.findings.len() as u64)
                } else if r.complete() {
                    tr!(lang, problems_none).into()
                } else {
                    tr!(lang, problems_none_in_part).into()
                });
                if partial > 0 {
                    entries.push(tr!(lang, problems_sources_part, n = partial as u64));
                }
                if unread > 0 {
                    entries.push(tr!(lang, problems_sources_unread, n = unread as u64));
                }
                if r.findings.is_empty() && r.unjudged() > 0 {
                    entries.push(tr!(lang, problems_not_judged, n = r.unjudged()));
                }
            }
            entries.extend(age_text(lang, r.read_at, v.now));
        }
    }
    format!("{} {} \u{203a}", tr!(lang, problems_heading), entries.join(" \u{b7} "))
}

/// The tooltip of the Summary link: what the findings are, and when they were read.
pub fn link_tooltip(lang: Lang, v: View<'_>, offset: i64) -> String {
    let what = if v.available { tr!(lang, problems_hint) } else { tr!(lang, problems_hint_unavailable) };
    match v.report {
        Some(r) if v.available && !v.loading => format!("{what}\n{}", tr!(lang, problems_read_at, time = clock(r.read_at, offset))),
        _ => what.to_string(),
    }
}

/// Whether the page starts a read: on its first open, and on Refresh; never while one runs.
pub fn wants_read(has_result: bool, loading: bool, refresh: bool) -> bool {
    !loading && (refresh || !has_result)
}

/// A time as "24 Dec 18:02" in local time, `offset` seconds east of UTC.
pub fn clock(t: i64, offset: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let local = t.saturating_add(offset);
    let (_, m, d) = civil(local.div_euclid(86_400));
    let secs = local.rem_euclid(86_400);
    format!("{d} {} {:02}:{:02}", MONTHS[(m - 1) as usize], secs / 3600, secs % 3600 / 60)
}

/// The time of day of [`clock`]: "18:02".
fn time_of_day(t: i64, offset: i64) -> String {
    let c = clock(t, offset);
    c[c.len() - 5..].to_string()
}

/// When a finding was seen: one time, or the first and last.
pub fn when_text(f: &Finding, offset: i64) -> String {
    let (a, b) = (clock(f.first, offset), clock(f.last, offset));
    if f.count <= 1 || a == b {
        b
    } else {
        format!("{a} \u{2013} {b}")
    }
}

/// The line under a finding's text: how often, when, where it was recorded, and whether an ordinary
/// program could have written the record. The time of a record Windows writes at the next start is
/// said to be that (rule 58), and so is the time of a finding about how something is (rule 57).
pub fn detail_line(f: &Finding, offset: i64) -> String {
    if f.is_state {
        // How it is now, not when it began: the time is the read's, and nothing was "seen" before.
        return format!("As of the read at {} \u{b7} {} \u{b7} {}", time_of_day(f.last, offset), f.source.name, f.rule);
    }
    let seen = if f.count == 1 { "Seen once".to_string() } else { format!("Seen {} times", f.count) };
    let when = when_text(f, offset);
    let when = match (f.at_next_start, f.count) {
        (false, _) => when,
        (true, 1) => format!("recorded at the next start, {when}"),
        (true, _) => format!("recorded at the next start each time, {when}"),
    };
    let mut t = format!("{seen} \u{b7} {when} \u{b7} {} \u{b7} {}", f.source.name, f.rule);
    if f.forgeable {
        t.push_str(" \u{b7} any program can write such a record");
    }
    t
}

/// The hover text of a finding: the data behind it, one "name: value" per line.
pub fn data_text(f: &Finding) -> String {
    f.data.iter().map(|(k, v)| format!("{}: {}", clean(k), clean(v))).collect::<Vec<_>>().join("\n")
}

/// The hover of a finding: its whole text, whatever of it the row shows, and the data behind it.
pub fn hover_text(f: &Finding) -> String {
    format!("{}\n{}", f.text, data_text(f)).trim_end().to_string()
}

/// A finding's text as its row draws it, in `w` points: wrapped at words to at most [`TEXT_ROWS`]
/// lines, with an ellipsis when it needs more.
fn text_layout(p: &egui::Painter, text: &str, color: Color32, w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat::simple(theme::ui(14.0), color));
    job.wrap = egui::text::TextWrapping { max_width: w.max(8.0), max_rows: TEXT_ROWS, break_anywhere: false, overflow_character: Some('\u{2026}') };
    p.layout_job(job)
}

/// The width of a severity's badge.
fn badge_width(p: &egui::Painter, s: Severity) -> f32 {
    widgets::text_width(p, s.label(), theme::semibold(11.0)) + 14.0
}

/// The width a finding's text has in a row of `row` points.
fn text_room(p: &egui::Painter, s: Severity, row: f32) -> f32 {
    row - badge_width(p, s) - 42.0
}

/// The civil date (year, month 1-12, day) of `days` since 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Seconds east of UTC now, from the local clock and the UTC clock, to the nearest minute.
pub(super) fn local_offset() -> i64 {
    let (y, mo, d, h, mi, s) = crate::platform::local_time();
    let local = crate::findings::eventlog::parse_time(&format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z"));
    local.map(|l| ((l - crate::findings::now_secs()) as f64 / 60.0).round() as i64 * 60).unwrap_or(0)
}

pub(super) fn tone_color(pal: &Palette, t: Tone) -> Color32 {
    let st = theme::status(pal);
    match t {
        Tone::Danger => st.danger,
        Tone::Warn => st.warn,
        Tone::Info => st.info,
        Tone::Ok => st.ok,
        Tone::Muted => pal.text_faint,
    }
}

/// Draws the source lines in `card`, each cut to its width with the whole line in the hover.
fn draw_sources(ui: &egui::Ui, pal: &Palette, card: Rect, sources: &[(String, Tone)]) {
    let p = ui.painter();
    for (i, (text, tone)) in sources.iter().enumerate() {
        let cy = card.top() + 8.0 + SOURCE_H * (i as f32 + 0.5);
        p.circle_filled(pos2(card.left() + 18.0, cy), 4.0, tone_color(pal, *tone));
        widgets::text_fit(p, pos2(card.left() + 32.0, cy), Align2::LEFT_CENTER, text, theme::ui(13.0), pal.text_dim, card.width() - 48.0);
        let line = Rect::from_center_size(pos2(card.center().x, cy), vec2(card.width(), SOURCE_H));
        ui.interact(line, ui.scope_id().with(("finding-source", i)), Sense::hover()).on_hover_text(text);
    }
}

impl App {
    pub fn findings_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let pal = fd.pal;
        let offset = local_offset();
        let now = crate::findings::now_secs();
        let sub = subtitle(polled(&mut self.pro.findings, now), offset);
        let body = self.page_title(ui, &pal, "Findings", &sub);
        // While the assistant is off its button has no width and draws nothing (rule 208).
        let button_w = assistant::button_width(ui.painter(), &self.settings.assistant, &self.assistant_ui, Kind::Findings);
        let (tools, area) = page_layout(body, TOOLBAR_W + if button_w > 0.0 { 8.0 + button_w } else { 0.0 });
        let mut refresh = false;
        let mut ask = false;
        let can = can_diagnose(self.pro.findings.ok().is_some(), self.pro.findings.is_loading());
        toolbar(ui, tools, |ui| {
            refresh = widgets::button(ui, "Refresh", &pal, Some(Icon::Refresh)).clicked();
            ask = assistant::button(ui, &pal, &self.settings.assistant, &mut self.assistant_ui, Kind::Findings, can);
        });
        if ask {
            self.act_on_panel(Act::Ask(Span::default()));
        }
        let load = &mut self.pro.findings;
        if wants_read(load.get().is_some(), load.is_loading(), refresh) {
            load.start(|| Ok(crate::findings::read_now()));
        }
        let panel = self.assistant_ui.panel_shown(&self.settings.assistant, Kind::Findings);
        self.pro.finding_mark.keep(assistant::offered(&self.settings.assistant), refresh, panel);
        if panel {
            let version = read_version(self.pro.findings.ok(), self.pro.findings.is_loading());
            widgets::card(ui.painter(), area, &pal);
            let mut act = Act::Nothing;
            ui.scope_builder(egui::UiBuilder::new().max_rect(area.shrink2(vec2(22.0, 16.0))), |ui| act = assistant::panel(ui, &pal, &self.settings.assistant, &mut self.assistant_ui, Kind::Findings, version, offset));
            self.act_on_panel(act);
            return;
        }
        let scroll = std::mem::take(&mut self.pro.finding_mark.scroll);
        let mark = &self.pro.finding_mark;
        let view = polled(&mut self.pro.findings, now);
        let report = view.report;
        let p = ui.painter().clone();

        // The sources and their state.
        let mut y = area.top();
        let sources: Vec<(String, Tone)> = report.map(|r| r.sources.iter().map(source_line).collect()).unwrap_or_default();
        if !sources.is_empty() {
            let card = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), 16.0 + SOURCE_H * sources.len() as f32));
            widgets::card(&p, card, &pal);
            draw_sources(ui, &pal, card, &sources);
            y = card.bottom() + 14.0;
        }

        let list = Rect::from_min_max(pos2(area.left(), y), area.max);
        let findings: &[Finding] = report.map(|r| r.findings.as_slice()).unwrap_or(&[]);
        if findings.is_empty() {
            empty_state(&p, list, &pal, &empty_text(view));
            return;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt("findings-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
            let top = ui.cursor().min;
            let w = ui.available_width();
            let p = ui.painter().clone();
            let mut y = top.y;
            for (i, f) in findings.iter().enumerate() {
                let text = text_layout(&p, &f.text, pal.text, text_room(&p, f.severity, w));
                let r = Rect::from_min_size(pos2(top.x, y), vec2(w, (ROW_PAD + text.size().y).max(ROW_H)));
                y = r.bottom() + 8.0;
                let color = tone_color(&pal, severity_tone(f.severity));
                widgets::card(&p, r, &pal);
                if mark.is_on(f) {
                    p.rect_stroke(r, 10.0, egui::Stroke::new(1.5_f32, pal.accent), egui::StrokeKind::Inside);
                    if scroll {
                        ui.scroll_to_rect(r, Some(egui::Align::Center));
                    }
                }
                p.rect_filled(Rect::from_min_size(r.min, vec2(4.0, r.height())), 2.0, color);
                let label = f.severity.label();
                let badge = Rect::from_min_size(pos2(r.left() + 16.0, r.top() + 12.0), vec2(badge_width(&p, f.severity), 18.0));
                p.rect_filled(badge, 9.0, with_alpha(color, 0.16));
                p.text(badge.center(), Align2::CENTER_CENTER, label, theme::semibold(11.0), color);
                // The first line level with the badge.
                let line = text.rows.first().map_or(text.size().y, |l| l.rect().height());
                p.galley(pos2(badge.right() + 10.0, badge.center().y - line / 2.0), text, pal.text);
                widgets::text_fit(&p, pos2(r.left() + 16.0, r.bottom() - 15.0), Align2::LEFT_CENTER, &detail_line(f, offset), theme::mono(11.0), pal.text_faint, r.width() - 32.0);
                ui.interact(r, ui.scope_id().with(("finding", i)), Sense::hover()).on_hover_text(hover_text(f));
            }
            ui.allocate_rect(Rect::from_min_size(top, vec2(w, y - top.y)), Sense::hover());
        });
    }

    fn act_on_panel(&mut self, act: Act) {
        if act_on(act, self.pro.findings.ok(), &self.settings.assistant, &mut self.assistant_ui, &mut self.pro.finding_mark) {
            self.open_assistant_settings();
        }
    }
}

/// Does what the panel or its button asks for. `read`: what the page has. Returns whether to open the settings.
fn act_on(act: Act, read: Option<&Read>, settings: &Assistant, u: &mut AssistantUi, mark: &mut Mark) -> bool {
    match act {
        Act::Ask(span) => match (read, read_version(read, false)) {
            (Some(read), Some(version)) => {
                let subject = Subject::Findings { sources: read.sources.clone(), read_at: read.report.read_at, span };
                u.open_panel(settings, subject, version);
            }
            _ => u.close_panel(Kind::Findings),
        },
        Act::Finding(rule, subject) => *mark = Mark { finding: Some((rule, subject)), scroll: true },
        Act::Settings => return true,
        Act::Nothing => {}
    }
    false
}

/// Which read the page shows, for what the assistant was asked about. `None`: there is none, or a new one is on its way.
fn read_version(read: Option<&Read>, loading: bool) -> Option<u64> {
    read.filter(|_| !loading).map(|r| r.report.read_at as u64)
}

/// The finding that an answer of the assistant led to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    /// Its rule and what it is about, whatever the count.
    finding: Option<(&'static str, String)>,
    /// It is still to be scrolled to.
    scroll: bool,
}

impl Mark {
    /// Once a frame: the mark ends with the assistant (`on`), with a new read and when a panel is shown.
    fn keep(&mut self, on: bool, refresh: bool, panel: bool) {
        if !on || refresh || panel {
            *self = Mark::default();
        }
    }

    fn is_on(&self, f: &Finding) -> bool {
        self.finding.as_ref().is_some_and(|(rule, subject)| f.rule == *rule && f.subject == *subject)
    }
}

/// Why the assistant cannot be asked about the findings now.
fn can_diagnose(read: bool, loading: bool) -> Result<(), &'static str> {
    match (read, loading) {
        (_, true) => Err("The sources are still being read"),
        (false, _) => Err("The sources were not read"),
        (true, _) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::{Observation, Rule, SourceId, SourceReport};

    static RULE: Rule = Rule { id: "F-test", testing_rule: 57, severity: Severity::Error, at_next_start: false, is_state: false, describe: |s, n| format!("{s} failed {}", crate::findings::times(n)) };
    const SRC: SourceId = SourceId { id: "t", name: "Test log" };
    const SRC2: SourceId = SourceId { id: "u", name: "Other log" };
    /// 2026-12-24 18:02:00 UTC.
    const T: i64 = 1_798_135_320;

    /// Rule 213: evidence leads to its own finding, whatever its count is by now.
    #[test]
    fn the_marked_finding_is_the_one_of_the_answer() {
        let f = |subject: &str| {
            let o = Observation { rule: &RULE, subject: subject.into(), time: T, data: vec![], detail: None, severity: None, forgeable: false };
            Report::build(vec![SourceReport { observations: vec![o], ..SourceReport::without(SRC, SourceState::Readable, 7) }], T).findings.remove(0)
        };
        let mark = |rule| Mark { finding: Some((rule, "Disk 1".to_string())), scroll: true };
        assert!(mark("F-test").is_on(&f("Disk 1")));
        assert!(!mark("F-test").is_on(&f("Disk 2")) && !Mark::default().is_on(&f("Disk 1")) && !mark("F-other").is_on(&f("Disk 1")));
        assert_eq!([can_diagnose(true, false).is_ok(), can_diagnose(true, true).is_ok(), can_diagnose(false, false).is_ok()], [true, false, false]);
    }

    /// Rule 208: nothing of an answer is left on the page when the assistant is off, after a new read or with a new panel.
    #[test]
    fn the_mark_ends_with_the_assistant() {
        let set = Mark { finding: Some(("F-test", "Disk 1".to_string())), scroll: true };
        for (on, refresh, panel, stays) in [(true, false, false, true), (false, false, false, false), (true, true, false, false), (true, false, true, false)] {
            let mut mark = set.clone();
            mark.keep(on, refresh, panel);
            assert_eq!(mark, if stays { set.clone() } else { Mark::default() }, "{on} {refresh} {panel}");
        }
    }

    /// What is pressed in the panel does what it says: the range that was chosen, the settings, the finding in the list.
    #[test]
    fn what_is_pressed_is_done() {
        let read = |at| Read::of(vec![SourceReport::without(SRC, SourceState::Readable, 7)], at);
        let a = crate::assistant::ask::tests::settings("http://localhost:11434/v1");
        // It has no test, so its panel starts no thread and opens no key store.
        let a = Assistant { probe: Default::default(), ..a };
        let (mut u, mut mark, first) = (AssistantUi::new(true, false), Mark::default(), read(T));
        for span in [Span::Day, Span::Week] {
            assert!(!act_on(Act::Ask(span), Some(&first), &a, &mut u, &mut mark));
            let p = u.panel(Kind::Findings).unwrap();
            assert_eq!(p.span, span);
            assert!(p.is_of(read_version(Some(&first), false).unwrap()) && !p.is_of(read_version(Some(&read(T + 1)), false).unwrap()));
        }
        assert_eq!((read_version(Some(&first), true), read_version(None, false)), (None, None), "a new read is on its way, or there is none");
        assert_eq!(mark, Mark::default());
        act_on(Act::Finding("F-test", "Disk 1".into()), Some(&first), &a, &mut u, &mut mark);
        assert_eq!(mark, Mark { finding: Some(("F-test", "Disk 1".into())), scroll: true });
        assert!(act_on(Act::Settings, Some(&first), &a, &mut u, &mut mark) && !act_on(Act::Nothing, Some(&first), &a, &mut u, &mut mark));
        act_on(Act::Ask(Span::Day), None, &a, &mut u, &mut mark);
        assert!(u.panel(Kind::Findings).is_none(), "back to the page, which says why");
    }

    fn status(state: SourceState, examined: u32, skipped: u32, capped: bool) -> SourceStatus {
        SourceStatus { source: SRC, state, examined, skipped, capped, unjudged: 0, stopped: None, by_design: false, scope: None, days: 7, back_to: None }
    }

    fn report(states: &[SourceState], n: usize) -> Report {
        let reports = states
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let src = if i == 0 { SRC } else { SRC2 };
                let mut r = SourceReport::without(src, s.clone(), 7);
                if i == 0 {
                    r.observations = (0..n).map(|k| Observation { rule: &RULE, subject: format!("d{k}"), time: T, data: vec![], detail: None, severity: None, forgeable: false }).collect();
                }
                r
            })
            .collect();
        Report::build(reports, T)
    }

    fn finding(first: i64, last: i64, count: u32) -> Finding {
        Finding { rule: "F-test", testing_rule: 57, severity: Severity::Error, source: SRC, subject: "x".into(), first, last, count, text: "x".into(), data: vec![("Provider".into(), "disk".into()), ("EventID".into(), "7".into())], user_folders: vec![], forgeable: false, at_next_start: false, is_state: false }
    }

    #[test]
    fn each_severity_has_its_tone() {
        assert_eq!(severity_tone(Severity::Critical), Tone::Danger);
        assert_eq!(severity_tone(Severity::Error), Tone::Danger);
        assert_eq!(severity_tone(Severity::Warning), Tone::Warn);
        assert_eq!(severity_tone(Severity::Info), Tone::Info);
    }

    fn v(report: Option<&Report>) -> View<'_> {
        View { report, loading: false, error: None, available: true, now: T }
    }

    fn partly(capped: bool, skipped: u32, stopped: Option<&str>) -> Report {
        let mut r = SourceReport::without(SRC, SourceState::Readable, 7);
        r.capped = capped;
        r.skipped = skipped;
        r.examined = 10;
        r.stopped = stopped.map(str::to_string);
        Report::build(vec![r], T)
    }

    #[test]
    fn the_subtitle_for_each_state() {
        let ok = report(&[SourceState::Readable], 2);
        assert_eq!(subtitle(v(None), 0), "Not read yet");
        assert_eq!(subtitle(View { loading: true, ..v(Some(&ok)) }, 0), "Reading the sources\u{2026}");
        assert_eq!(subtitle(View { error: Some("boom"), ..v(None) }, 0), "Could not read: boom");
        assert_eq!(subtitle(v(Some(&ok)), 0), "Last 7 days \u{b7} 2 findings \u{b7} read at 24 Dec 18:02");
        assert_eq!(subtitle(v(Some(&ok)), 3600), "Last 7 days \u{b7} 2 findings \u{b7} read at 24 Dec 19:02", "in local time");
        let half = report(&[SourceState::Readable, SourceState::NotReadable("access denied".into())], 0);
        assert_eq!(subtitle(v(Some(&half)), 0), "Last 7 days \u{b7} 0 findings \u{b7} 1 source not read \u{b7} read at 24 Dec 18:02");
        assert_eq!(subtitle(v(Some(&partly(true, 0, None))), 0), "Last 7 days \u{b7} 0 findings \u{b7} 1 source read in part \u{b7} read at 24 Dec 18:02");
        assert_eq!(subtitle(View { available: false, ..v(None) }, 0), "Recorded problems are not available on this system yet");
    }

    #[test]
    fn source_lines_say_the_state_in_records() {
        assert_eq!(source_line(&status(SourceState::Readable, 1, 0, false)), ("Test log: read 1 record".into(), Tone::Ok));
        assert_eq!(source_line(&status(SourceState::Readable, 120, 3, false)), ("Test log: read 120 records, 3 could not be decoded \u{b7} read in part".into(), Tone::Warn));
        assert_eq!(source_line(&status(SourceState::Readable, 5000, 0, true)), ("Test log: read 5000 records (stopped at the limit, older records were not read) \u{b7} read in part".into(), Tone::Warn));
        assert_eq!(source_line(&status(SourceState::NotReadable("access denied".into()), 0, 0, false)), ("Test log: not readable: access denied".into(), Tone::Warn));
        assert_eq!(source_line(&status(SourceState::NotAvailable, 0, 0, false)), ("Test log: not available on this system yet".into(), Tone::Muted));
    }

    #[test]
    fn each_source_counts_what_it_looks_at() {
        use crate::findings::{cpulimit, devices, drives};
        let line = |source, stopped: Option<&str>, skipped| source_line(&SourceStatus { source, stopped: stopped.map(str::to_string), ..status(SourceState::Readable, 2, skipped, false) }).0;
        assert_eq!(line(devices::SOURCE, None, 1), "Devices (Device Manager): read 2 devices, 1 could not be read \u{b7} read in part");
        let s = SourceStatus { source: cpulimit::SOURCE, scope: Some("watched 3 h 10 min, busy 12 min".into()), ..status(SourceState::Readable, 0, 0, false) };
        assert_eq!(source_line(&s).0, "CPU clock under load (while TMOP runs): watched 3 h 10 min, busy 12 min");
        assert_eq!(line(drives::SOURCE, Some("Disk 1: access denied"), 0), "Drive health: read 2 drives \u{b7} read in part: Disk 1: access denied");
    }

    #[test]
    fn what_tmop_does_not_read_by_design_is_muted() {
        let tone = |state, by_design, stopped: Option<&str>| source_line(&SourceStatus { by_design, stopped: stopped.map(str::to_string), ..status(state, 2, 0, false) }).1;
        assert_eq!(tone(SourceState::Readable, true, Some("Disk 1: TMOP does not read it")), Tone::Muted);
        assert_eq!(tone(SourceState::Readable, false, Some("Disk 1: access denied")), Tone::Warn);
        assert_eq!(tone(SourceState::Readable, true, None), Tone::Ok);
        assert_eq!(tone(SourceState::NotReadable("x".into()), true, None), Tone::Muted);
        assert_eq!(tone(SourceState::NotReadable("x".into()), false, None), Tone::Warn);
    }

    /// Runs `check` with a painter that has the app's fonts.
    fn with_painter(check: impl Fn(&egui::Painter)) {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |root| check(root.painter())).drop_without_applying_deltas();
        }
    }

    /// The pointer over a source's line shows the whole line, which the row itself cuts.
    #[test]
    fn a_source_line_has_its_text_in_the_hover() {
        let long = "many words ".repeat(60);
        let sources = [("short".to_string(), Tone::Ok), (long.clone(), Tone::Muted)];
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        ctx.all_styles_mut(|s| {
            s.interaction.tooltip_delay = 0.0;
            s.interaction.show_tooltips_only_when_still = false;
        });
        fn texts(s: &egui::Shape, out: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) if !t.galley.elided => out.push(t.galley.job.text.clone()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let card = Rect::from_min_size(pos2(10.0, 10.0), vec2(500.0, 16.0 + SOURCE_H * 2.0));
        let shown = |at: egui::Pos2, from: u8| {
            let mut found = Vec::new();
            for i in from..from + 4 {
                let input = egui::RawInput { time: Some(f64::from(i)), screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))), events: vec![egui::Event::PointerMoved(at)], ..Default::default() };
                let out = ctx.run_ui(input, |root| draw_sources(root, &theme::DARK, card, &sources));
                found.clear();
                out.shapes.iter().for_each(|s| texts(&s.shape, &mut found));
                out.drop_without_applying_deltas();
            }
            found.iter().any(|t| t.trim() == long.trim())
        };
        assert!(!shown(pos2(300.0, 300.0), 0), "the row cuts it");
        assert!(shown(pos2(200.0, 10.0 + 8.0 + SOURCE_H * 1.5), 4));
    }

    /// The text of every rule of every source, with the longest names a text shows.
    fn every_text() -> Vec<(Severity, String)> {
        use crate::findings::{cpulimit, devices, drives, eventlog, quoted, MAX_NAME};
        let name = "Example name ".repeat(20);
        let name = name[..MAX_NAME].trim();
        let mut out = Vec::new();
        let mut finding = |rule: &'static Rule, subject: &str, detail: &str| out.push((rule.severity, format!("{}{detail}", rule.text(subject, 1234))));
        for row in eventlog::TABLE {
            let rules = match row.pick {
                eventlog::Pick::One(r) => vec![r],
                eventlog::Pick::ByLevel { error, corrected } => vec![error, corrected],
                eventlog::Pick::Restart(_) => vec![&eventlog::UNEXPECTED_RESTART],
            };
            for r in rules {
                for s in [name, "", eventlog::BLUE_SCREEN, eventlog::POWER_BUTTON, &format!("{}{}", &name[..MAX_NAME - 20], eventlog::PER_USER)] {
                    finding(r, s, "");
                }
            }
        }
        let wide: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        for c in &devices::TABLE {
            let d = devices::RawDevice { status: devices::DevStatus::Read { status: devices::DN_HAS_PROBLEM, problem: c.code }, friendly: wide.clone(), description: vec![], class: "Software components of an example kind".into() };
            let o = devices::observe(&d, T).unwrap();
            finding(o.rule, &o.subject, &o.detail.unwrap());
        }
        let all = drives::Health { warning: 0x3f, spare: Some(3), spare_threshold: Some(10), used: 255, media_errors: Some(u128::from(u64::MAX)) };
        for h in [all, drives::Health { used: 95, spare: None, ..all }] {
            for (rule, detail) in drives::judge(&h) {
                // The model number of an NVMe drive has 40 characters.
                finding(rule, &format!("Disk 12 ({})", quoted(&name[..40])), &format!(": {detail}"));
            }
        }
        for (limit, state, mhz) in [(None, None, None), (Some(50.0), None, None), (None, Some(50), None), (None, None, Some(1500))] {
            let mut t = cpulimit::Tracker::new();
            for i in 0..8000 {
                let caps = crate::pro::power::PlanCaps { max_state_pct: state, max_mhz: mhz, on_battery: true };
                let s = cpulimit::Sample { secs: f64::from(i), cores: Some(cpulimit::Cores { busy: 100.0, clock: 50.0, clocks: cpulimit::Span { low: 50.0, high: 50.0 } }), limit, ..Default::default() };
                t.push(&s.with_plan(caps, Some(3000)));
            }
            let o = t.report(T, 0.0).observations.remove(0);
            finding(o.rule, &o.subject, &o.detail.unwrap());
        }
        out
    }

    /// At the smallest window (900 points, less the rail and the page's margins) every rule's text is
    /// shown to its last word, with the longest names.
    #[test]
    fn no_text_loses_its_end_at_the_smallest_window() {
        let row = 900.0 - crate::ui::RAIL_W - 40.0 - 12.0;
        let texts = every_text();
        for id in ["TMOP does not know why", "power plan allows", "maximum processor state", "Windows reports a limit", "problem code 55", "rated life", "blue screen", "power button"] {
            assert!(texts.iter().any(|(_, t)| t.contains(id)), "{id} is missing");
        }
        with_painter(|p| {
            for (s, t) in &texts {
                let g = text_layout(p, t, Color32::WHITE, text_room(p, *s, row));
                assert!(!g.elided && g.rows.len() <= TEXT_ROWS, "cut: {t}");
                assert!(g.size().x <= text_room(p, *s, row) + 0.5);
            }
            let long = text_layout(p, &"many words ".repeat(200), Color32::WHITE, 600.0);
            assert!(long.elided && long.rows.len() == TEXT_ROWS);
        });
    }

    #[test]
    fn the_hover_has_the_whole_text_and_the_data() {
        let mut f = finding(T, T, 1);
        f.text = "many words ".repeat(200).trim().into();
        assert_eq!(hover_text(&f), format!("{}\nProvider: disk\nEventID: 7", f.text));
        f.data.clear();
        assert_eq!(hover_text(&f), f.text);
    }

    /// A state has the time of the read and is never "seen" (rule 57).
    #[test]
    fn a_state_is_as_of_the_read() {
        for count in [1, 2] {
            let f = Finding { is_state: true, ..finding(T, T, count) };
            assert_eq!(detail_line(&f, 3600), "As of the read at 19:02 \u{b7} Test log \u{b7} F-test");
        }
    }

    #[test]
    fn the_empty_text_never_claims_health_it_cannot_know() {
        assert_eq!(empty_text(View { loading: true, ..v(None) }), "Reading\u{2026}");
        assert_eq!(empty_text(v(None)), "Not read yet. Press Refresh to read the sources.");
        let none = report(&[SourceState::NotAvailable, SourceState::NotReadable("x".into())], 0);
        assert_eq!(empty_text(v(Some(&none))), "No source could be read, so TMOP cannot say whether there were problems.");
        let ok = report(&[SourceState::Readable], 0);
        assert_eq!(empty_text(v(Some(&ok))), "None of the problems TMOP looks for were found.");
        let half = report(&[SourceState::Readable, SourceState::NotReadable("x".into())], 0);
        assert!(empty_text(v(Some(&half))).contains("there may be more"));
        let empty = report(&[], 0);
        assert!(empty_text(v(Some(&empty))).starts_with("No source could be read"));
    }

    /// Rule 57: a capped read, or one with records it could not decode, is never "no problems".
    #[test]
    fn a_partly_read_source_is_never_no_problems_on_the_page() {
        for r in [partly(true, 0, None), partly(false, 2, None), partly(true, 2, None), partly(false, 0, Some("no answer"))] {
            let t = empty_text(v(Some(&r)));
            assert!(t.contains("in what could be read") && t.contains("there may be more"), "{t}");
            let link = summary_link(Lang::En, v(Some(&r)));
            assert_eq!(link, "Recorded problems: none found in what was read \u{b7} 1 source read in part \u{203a}");
        }
    }

    /// Rule 57: errors no rule judges are said wherever nothing was found.
    #[test]
    fn records_not_judged_are_said_everywhere() {
        let make = |n| {
            let mut r = SourceReport::without(SRC, SourceState::Readable, 7);
            r.examined = 500;
            r.unjudged = n;
            Report::build(vec![r], T)
        };
        let r = make(412);
        assert_eq!(empty_text(v(Some(&r))), "None of the problems TMOP looks for were found.\n412 other warnings and errors in the log were not judged.");
        assert_eq!(empty_text(v(Some(&make(1)))), "None of the problems TMOP looks for were found.\n1 other warning or error in the log was not judged.");
        assert_eq!(summary_link(Lang::En, v(Some(&r))), "Recorded problems: none of those TMOP looks for \u{b7} 412 other warnings and errors not judged \u{203a}");
        assert_eq!(subtitle(v(Some(&r)), 0), "Last 7 days \u{b7} None of the problems TMOP looks for \u{b7} 412 other warnings and errors not judged \u{b7} read at 24 Dec 18:02");
        assert_eq!(source_line(&r.sources[0]), ("Test log: read 500 records \u{b7} 412 other warnings and errors not judged".into(), Tone::Ok));
        let p = partly(false, 0, Some("no answer, after 10 records had been read"));
        assert_eq!(source_line(&p.sources[0]), ("Test log: read 10 records \u{b7} read in part: no answer, after 10 records had been read".into(), Tone::Warn));
    }

    #[test]
    fn an_old_read_says_its_age() {
        let r = report(&[SourceState::Readable], 2);
        let link = |now| summary_link(Lang::En, View { now, ..v(Some(&r)) });
        assert_eq!(link(T + 3599), "Recorded problems: 2 findings \u{203a}");
        assert_eq!(link(T + 3 * 3600 + 5), "Recorded problems: 2 findings \u{b7} read 3 h ago \u{203a}");
        assert_eq!(age_text(Lang::En, T, T + 3600).as_deref(), Some("read 1 h ago"));
        assert_eq!(age_text(Lang::En, T, T + 48 * 3600).as_deref(), Some("read 2 days ago"));
        assert_eq!(age_text(Lang::En, T, T - 90_000), None, "a clock that was set back");
        let _ = age_text(Lang::En, i64::MIN, i64::MAX);
    }

    /// The Summary link and the page take a finished read in themselves: neither waits for the other.
    #[test]
    fn the_view_and_the_link_poll_the_loader() {
        for link in [false, true] {
            let mut l: Loader<Read> = Loader::default();
            l.start(|| Err("boom".into()));
            let mut done = false;
            for _ in 0..500 {
                if link {
                    polled_link(Lang::En, &mut l, T, 0);
                } else {
                    polled(&mut l, T);
                }
                done = l.error() == Some("boom") && !l.is_loading();
                if done {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(done, "the finished read was never taken in (link: {link})");
        }
    }

    #[test]
    fn a_failed_read_is_an_error_not_an_empty_list() {
        let e = View { error: Some("worker stopped"), ..v(None) };
        assert!(empty_text(e).starts_with("The sources could not be read: worker stopped"));
        assert_eq!(summary_link(Lang::En, e), "Recorded problems: could not be read \u{203a}");
    }

    #[test]
    fn off_windows_everything_says_not_available() {
        let na = report(&[SourceState::NotAvailable, SourceState::NotAvailable], 0);
        for r in [None, Some(&na)] {
            let off = View { available: false, ..v(r) };
            assert_eq!(summary_link(Lang::En, off), "Recorded problems: not available on this system yet \u{203a}");
            assert_eq!(empty_text(off), "Recorded problems are not available on this system yet.");
            assert!(!link_tooltip(Lang::En, off, 0).contains("Windows"));
        }
    }

    #[test]
    fn the_link_tooltip_says_when_it_was_read() {
        let ok = report(&[SourceState::Readable], 0);
        assert_eq!(link_tooltip(Lang::En, v(Some(&ok)), 0), "Problems Windows recorded (disk and file system errors, crashes, unexpected shutdowns), devices with a problem, a CPU held below its limit and drive health\nRead at 24 Dec 18:02");
        assert!(!link_tooltip(Lang::En, v(None), 0).contains("Read at"));
    }

    /// Rule 223: the link in German, each count with its own form.
    #[test]
    fn the_summary_link_in_german() {
        let link = |r: Option<&Report>| summary_link(Lang::De, v(r));
        assert_eq!(link(None), "Aufgezeichnete Probleme: noch nicht gelesen \u{203a}");
        assert_eq!(link(Some(&report(&[SourceState::Readable], 1))), "Aufgezeichnete Probleme: 1 Befund \u{203a}");
        let part = report(&[SourceState::Readable, SourceState::NotAvailable], 3);
        assert_eq!(link(Some(&part)), "Aufgezeichnete Probleme: 3 Befunde \u{b7} 1 Quelle nicht gelesen \u{203a}");
        assert_eq!(summary_link(Lang::De, View { now: T + 72 * 3600, ..v(Some(&part)) }), "Aufgezeichnete Probleme: 3 Befunde \u{b7} 1 Quelle nicht gelesen \u{b7} vor 3 Tagen gelesen \u{203a}");
        assert!(link_tooltip(Lang::De, v(Some(&part)), 0).contains("\nGelesen: "));
    }

    #[test]
    fn the_summary_link_for_each_state() {
        assert_eq!(summary_link(Lang::En, v(None)), "Recorded problems: not read yet \u{203a}");
        assert_eq!(summary_link(Lang::En, View { loading: true, ..v(None) }), "Recorded problems: reading\u{2026} \u{203a}");
        assert_eq!(summary_link(Lang::En, v(Some(&report(&[SourceState::Readable], 0)))), "Recorded problems: none of those TMOP looks for \u{203a}");
        assert_eq!(summary_link(Lang::En, v(Some(&report(&[SourceState::Readable], 1)))), "Recorded problems: 1 finding \u{203a}");
        assert_eq!(summary_link(Lang::En, v(Some(&report(&[SourceState::Readable, SourceState::NotAvailable], 3)))), "Recorded problems: 3 findings \u{b7} 1 source not read \u{203a}");
        assert_eq!(summary_link(Lang::En, v(Some(&report(&[SourceState::Readable, SourceState::NotAvailable], 0)))), "Recorded problems: none found in what was read \u{b7} 1 source not read \u{203a}");
        assert_eq!(summary_link(Lang::En, v(Some(&report(&[SourceState::NotAvailable, SourceState::NotAvailable], 0)))), "Recorded problems: not readable \u{203a}");
    }

    #[test]
    fn a_read_starts_on_first_open_and_on_refresh_only() {
        assert!(wants_read(false, false, false));
        assert!(!wants_read(true, false, false));
        assert!(wants_read(true, false, true));
        assert!(!wants_read(false, true, false));
        assert!(!wants_read(true, true, true));
    }

    #[test]
    fn times_are_local_with_the_offset() {
        assert_eq!(clock(T, 0), "24 Dec 18:02");
        assert_eq!(clock(T, 3600), "24 Dec 19:02");
        assert_eq!(clock(T, 6 * 3600), "25 Dec 00:02");
        assert_eq!(clock(T, -19 * 3600), "23 Dec 23:02");
        assert_eq!(clock(0, 0), "1 Jan 00:00");
        assert_eq!(clock(1_709_164_800, 0), "29 Feb 00:00");
        let _ = clock(i64::MAX, i64::MAX);
        let _ = clock(i64::MIN, i64::MIN);
    }

    #[test]
    fn when_and_detail_lines() {
        assert_eq!(when_text(&finding(T, T, 1), 0), "24 Dec 18:02");
        assert_eq!(when_text(&finding(T - 3600, T, 3), 0), "24 Dec 17:02 \u{2013} 24 Dec 18:02");
        assert_eq!(when_text(&finding(T - 10, T, 2), 0), "24 Dec 18:01 \u{2013} 24 Dec 18:02");
        assert_eq!(when_text(&finding(T - 1, T, 2), 0), "24 Dec 18:01 \u{2013} 24 Dec 18:02");
        assert_eq!(when_text(&finding(T + 1, T + 2, 2), 0), "24 Dec 18:02", "the same minute once");
        assert_eq!(detail_line(&finding(T, T, 1), 0), "Seen once \u{b7} 24 Dec 18:02 \u{b7} Test log \u{b7} F-test");
        assert_eq!(detail_line(&finding(T - 3600, T, 4), 0), "Seen 4 times \u{b7} 24 Dec 17:02 \u{2013} 24 Dec 18:02 \u{b7} Test log \u{b7} F-test");
        let mut f = finding(T, T, 1);
        f.at_next_start = true;
        assert_eq!(detail_line(&f, 0), "Seen once \u{b7} recorded at the next start, 24 Dec 18:02 \u{b7} Test log \u{b7} F-test");
        f.count = 2;
        assert!(detail_line(&f, 0).contains("recorded at the next start each time, 24 Dec 18:02"));
        let mut f = finding(T, T, 1);
        f.forgeable = true;
        assert_eq!(detail_line(&f, 0), "Seen once \u{b7} 24 Dec 18:02 \u{b7} Test log \u{b7} F-test \u{b7} any program can write such a record");
        f.data = vec![("a\u{202e}".into(), "x\ny".into())];
        assert_eq!(data_text(&f), "a: x y", "a value cannot pass for a second line");
        assert_eq!(data_text(&finding(T, T, 1)), "Provider: disk\nEventID: 7");
    }
}
