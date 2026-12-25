//! Findings page (#336): real problems the PC recorded (the Windows Event Log first), each with
//! its severity, text, count, time and source, and the state of every source. Reached from the
//! health verdict on Summary. The read runs on a worker ([`crate::pro::Loader`]) and only when the
//! page asks for it (first open, Refresh), so it never slows the frames.
//!
//! What the page shows is decided by the small pure functions below (TESTING.md, "What the pages
//! decide"); the drawing code only lays their results out.

use super::kit::empty_state;
use super::pro_pages::{page_layout, toolbar};
use super::theme::{self, with_alpha, Palette};
use super::widgets::{self, Icon};
use super::{App, FrameData};
use crate::findings::{Finding, Report, Severity, SourceState, SourceStatus};
use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, Sense};

/// Width the toolbar needs: the Refresh button.
const TOOLBAR_W: f32 = 120.0;
const ROW_H: f32 = 60.0;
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

/// The subtitle: what is being done, or how many findings over how many days, and how many
/// sources were not read. Never "no problems" while a source was not read (rule 57).
pub fn subtitle(report: Option<&Report>, loading: bool, error: Option<&str>) -> String {
    match (report, loading, error) {
        (_, true, _) => "Reading the sources\u{2026}".into(),
        (_, false, Some(e)) => format!("Could not read: {e}"),
        (Some(r), false, None) => {
            let days = r.sources.iter().map(|s| s.days).max().unwrap_or(0);
            format!("Last {} \u{b7} {}", crate::findings::counted(u64::from(days), "day", "days"), r.summary())
        }
        (None, false, None) => "Not read yet".into(),
    }
}

/// One line per source: its name and state, how many events it looked at, how many it skipped
/// and whether it stopped at its limit; and the tone of that line.
pub fn source_line(s: &SourceStatus) -> (String, Tone) {
    match &s.state {
        SourceState::Readable => {
            let mut t = format!("{}: read {}", s.source.name, crate::findings::counted(u64::from(s.examined), "event", "events"));
            if s.skipped > 0 {
                t.push_str(&format!(", {} could not be decoded", s.skipped));
            }
            if s.capped {
                t.push_str(" (stopped at the limit, older events were not read)");
            }
            (t, if s.skipped > 0 || s.capped { Tone::Warn } else { Tone::Ok })
        }
        SourceState::NotReadable(_) => (format!("{}: {}", s.source.name, s.state.text()), Tone::Warn),
        SourceState::NotAvailable => (format!("{}: {}", s.source.name, s.state.text()), Tone::Muted),
    }
}

/// The text in place of the list when there are no findings: what can and cannot be said.
pub fn empty_text(report: Option<&Report>, loading: bool) -> String {
    match report {
        _ if loading => "Reading\u{2026}".into(),
        None => "Not read yet. Press Refresh to read the sources.".into(),
        Some(r) if r.sources.iter().all(|s| s.state != SourceState::Readable) => "No source could be read, so TMOP cannot say whether there were problems.".into(),
        Some(r) if r.all_read() => "No problems found in the sources read.".into(),
        Some(_) => "Nothing found in the sources that could be read.\nThe others were not read (see above), so this is not a clean bill of health.".into(),
    }
}

/// The link on the Summary hero: how the findings stand, in a few words.
pub fn summary_link(report: Option<&Report>, loading: bool) -> String {
    let state = match report {
        _ if loading => "reading\u{2026}".to_string(),
        None => "not read yet".into(),
        Some(r) if r.sources.iter().all(|s| s.state != SourceState::Readable) => "not readable".into(),
        Some(r) => {
            let unread = r.sources.iter().filter(|s| s.state != SourceState::Readable).count();
            let found = if r.findings.is_empty() { "none found".to_string() } else { crate::findings::counted(r.findings.len() as u64, "finding", "findings") };
            if unread > 0 {
                format!("{found}, {} not read", crate::findings::counted(unread as u64, "source", "sources"))
            } else {
                found
            }
        }
    };
    format!("Recorded problems: {state} \u{203a}")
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

/// When a finding was seen: one time, or the first and last.
pub fn when_text(f: &Finding, offset: i64) -> String {
    let (a, b) = (clock(f.first, offset), clock(f.last, offset));
    if f.count <= 1 || a == b {
        b
    } else {
        format!("{a} \u{2013} {b}")
    }
}

/// The line under a finding's text: how often, when, and where it was recorded.
pub fn detail_line(f: &Finding, offset: i64) -> String {
    let seen = if f.count == 1 { "Seen once".to_string() } else { format!("Seen {} times", f.count) };
    format!("{seen} \u{b7} {} \u{b7} {} \u{b7} {}", when_text(f, offset), f.source.name, f.rule)
}

/// The hover text of a finding: the data behind it, one "name: value" per line.
pub fn data_text(f: &Finding) -> String {
    f.data.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n")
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
fn local_offset() -> i64 {
    let (y, mo, d, h, mi, s) = crate::platform::local_time();
    let local = crate::findings::eventlog::parse_time(&format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z"));
    local.map(|l| ((l - crate::findings::now_secs()) as f64 / 60.0).round() as i64 * 60).unwrap_or(0)
}

fn tone_color(pal: &Palette, t: Tone) -> Color32 {
    let st = theme::status(pal);
    match t {
        Tone::Danger => st.danger,
        Tone::Warn => st.warn,
        Tone::Info => st.info,
        Tone::Ok => st.ok,
        Tone::Muted => pal.text_faint,
    }
}

impl App {
    pub fn findings_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let pal = fd.pal;
        self.pro.findings.poll();
        let body = self.page_title(ui, &pal, "Findings", &subtitle(self.pro.findings.ok(), self.pro.findings.is_loading(), self.pro.findings.error()));
        let (tools, area) = page_layout(body, TOOLBAR_W);
        let mut refresh = false;
        toolbar(ui, tools, |ui| {
            refresh = widgets::button(ui, "Refresh", &pal, Some(Icon::Refresh)).clicked();
        });
        let load = &mut self.pro.findings;
        if wants_read(load.get().is_some(), load.is_loading(), refresh) {
            load.start(|| Ok(crate::findings::read_now()));
        }
        let report = self.pro.findings.ok();
        let loading = self.pro.findings.is_loading();
        let p = ui.painter().clone();
        let offset = local_offset();

        // The sources and their state.
        let mut y = area.top();
        let sources: Vec<(String, Tone)> = report.map(|r| r.sources.iter().map(source_line).collect()).unwrap_or_default();
        if !sources.is_empty() {
            let card = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), 16.0 + SOURCE_H * sources.len() as f32));
            widgets::card(&p, card, &pal);
            for (i, (text, tone)) in sources.iter().enumerate() {
                let cy = card.top() + 8.0 + SOURCE_H * (i as f32 + 0.5);
                p.circle_filled(pos2(card.left() + 18.0, cy), 4.0, tone_color(&pal, *tone));
                widgets::text_fit(&p, pos2(card.left() + 32.0, cy), Align2::LEFT_CENTER, text, theme::ui(13.0), pal.text_dim, card.width() - 48.0);
            }
            y = card.bottom() + 14.0;
        }

        let list = Rect::from_min_max(pos2(area.left(), y), area.max);
        let findings: &[Finding] = report.map(|r| r.findings.as_slice()).unwrap_or(&[]);
        if findings.is_empty() {
            empty_state(&p, list, &pal, &empty_text(report, loading));
            return;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt("findings-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
            let top = ui.cursor().min;
            let w = ui.available_width();
            let p = ui.painter().clone();
            for (i, f) in findings.iter().enumerate() {
                let r = Rect::from_min_size(pos2(top.x, top.y + i as f32 * (ROW_H + 8.0)), vec2(w, ROW_H));
                let color = tone_color(&pal, severity_tone(f.severity));
                widgets::card(&p, r, &pal);
                p.rect_filled(Rect::from_min_size(r.min, vec2(4.0, r.height())), 2.0, color);
                let label = f.severity.label();
                let badge = Rect::from_min_size(pos2(r.left() + 16.0, r.top() + 12.0), vec2(widgets::text_width(&p, label, theme::semibold(11.0)) + 14.0, 18.0));
                p.rect_filled(badge, 9.0, with_alpha(color, 0.16));
                p.text(badge.center(), Align2::CENTER_CENTER, label, theme::semibold(11.0), color);
                widgets::text_fit(&p, pos2(badge.right() + 10.0, badge.center().y), Align2::LEFT_CENTER, &f.text, theme::ui(14.0), pal.text, r.right() - badge.right() - 26.0);
                widgets::text_fit(&p, pos2(r.left() + 16.0, r.bottom() - 15.0), Align2::LEFT_CENTER, &detail_line(f, offset), theme::mono(11.0), pal.text_faint, r.width() - 32.0);
                ui.interact(r, ui.scope_id().with(("finding", i)), Sense::hover()).on_hover_text(data_text(f));
            }
            ui.allocate_rect(Rect::from_min_size(top, vec2(w, findings.len() as f32 * (ROW_H + 8.0))), Sense::hover());
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::{Observation, Rule, SourceId, SourceReport};

    static RULE: Rule = Rule { id: "F-test", testing_rule: 57, severity: Severity::Error, describe: |s, n| format!("{s} failed {}", crate::findings::times(n)) };
    const SRC: SourceId = SourceId { id: "t", name: "Test log" };
    const SRC2: SourceId = SourceId { id: "u", name: "Other log" };
    /// 2026-12-24 18:02:00 UTC.
    const T: i64 = 1_798_135_320;

    fn status(state: SourceState, examined: u32, skipped: u32, capped: bool) -> SourceStatus {
        SourceStatus { source: SRC, state, examined, skipped, capped, days: 7 }
    }

    fn report(states: &[SourceState], n: usize) -> Report {
        let reports = states
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let src = if i == 0 { SRC } else { SRC2 };
                let mut r = SourceReport::without(src, s.clone(), 7);
                if i == 0 {
                    r.observations = (0..n).map(|k| Observation { rule: &RULE, subject: format!("d{k}"), time: T, data: vec![], severity: None }).collect();
                }
                r
            })
            .collect();
        Report::build(reports, T)
    }

    fn finding(first: i64, last: i64, count: u32) -> Finding {
        Finding { rule: "F-test", testing_rule: 57, severity: Severity::Error, source: SRC, subject: "x".into(), first, last, count, text: "x".into(), data: vec![("Provider".into(), "disk".into()), ("EventID".into(), "7".into())], user_folders: vec![] }
    }

    #[test]
    fn each_severity_has_its_tone() {
        assert_eq!(severity_tone(Severity::Critical), Tone::Danger);
        assert_eq!(severity_tone(Severity::Error), Tone::Danger);
        assert_eq!(severity_tone(Severity::Warning), Tone::Warn);
        assert_eq!(severity_tone(Severity::Info), Tone::Info);
    }

    #[test]
    fn the_subtitle_for_each_state() {
        let ok = report(&[SourceState::Readable], 2);
        assert_eq!(subtitle(None, false, None), "Not read yet");
        assert_eq!(subtitle(Some(&ok), true, None), "Reading the sources\u{2026}");
        assert_eq!(subtitle(None, false, Some("boom")), "Could not read: boom");
        assert_eq!(subtitle(Some(&ok), false, None), "Last 7 days \u{b7} 2 findings");
        let half = report(&[SourceState::Readable, SourceState::NotReadable("access denied".into())], 0);
        assert_eq!(subtitle(Some(&half), false, None), "Last 7 days \u{b7} 0 findings \u{b7} 1 source not read");
    }

    #[test]
    fn source_lines_say_the_state() {
        assert_eq!(source_line(&status(SourceState::Readable, 1, 0, false)), ("Test log: read 1 event".into(), Tone::Ok));
        assert_eq!(source_line(&status(SourceState::Readable, 120, 3, false)), ("Test log: read 120 events, 3 could not be decoded".into(), Tone::Warn));
        assert_eq!(source_line(&status(SourceState::Readable, 5000, 0, true)), ("Test log: read 5000 events (stopped at the limit, older events were not read)".into(), Tone::Warn));
        assert_eq!(source_line(&status(SourceState::NotReadable("access denied".into()), 0, 0, false)), ("Test log: not readable: access denied".into(), Tone::Warn));
        assert_eq!(source_line(&status(SourceState::NotAvailable, 0, 0, false)), ("Test log: not available on this system yet".into(), Tone::Muted));
    }

    #[test]
    fn the_empty_text_never_claims_health_it_cannot_know() {
        assert_eq!(empty_text(None, true), "Reading\u{2026}");
        assert_eq!(empty_text(None, false), "Not read yet. Press Refresh to read the sources.");
        let none = report(&[SourceState::NotAvailable, SourceState::NotReadable("x".into())], 0);
        assert_eq!(empty_text(Some(&none), false), "No source could be read, so TMOP cannot say whether there were problems.");
        let ok = report(&[SourceState::Readable], 0);
        assert_eq!(empty_text(Some(&ok), false), "No problems found in the sources read.");
        let half = report(&[SourceState::Readable, SourceState::NotReadable("x".into())], 0);
        assert!(empty_text(Some(&half), false).contains("not a clean bill of health"));
        let empty = report(&[], 0);
        assert!(empty_text(Some(&empty), false).starts_with("No source could be read"));
    }

    #[test]
    fn the_summary_link_for_each_state() {
        assert_eq!(summary_link(None, false), "Recorded problems: not read yet \u{203a}");
        assert_eq!(summary_link(None, true), "Recorded problems: reading\u{2026} \u{203a}");
        assert_eq!(summary_link(Some(&report(&[SourceState::Readable], 0)), false), "Recorded problems: none found \u{203a}");
        assert_eq!(summary_link(Some(&report(&[SourceState::Readable], 1)), false), "Recorded problems: 1 finding \u{203a}");
        assert_eq!(summary_link(Some(&report(&[SourceState::Readable, SourceState::NotAvailable], 3)), false), "Recorded problems: 3 findings, 1 source not read \u{203a}");
        assert_eq!(summary_link(Some(&report(&[SourceState::NotAvailable, SourceState::NotAvailable], 0)), false), "Recorded problems: not readable \u{203a}");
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
        assert_eq!(data_text(&finding(T, T, 1)), "Provider: disk\nEventID: 7");
    }
}
