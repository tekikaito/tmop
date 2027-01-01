//! The reports about games ([`crate::games`]): the *Games* view of the History page ([`page`]) and the card on the Summary
//! ([`card`]). Both show sessions read from the history's files, on a worker thread.

pub(super) mod card;
mod chart;
pub(super) mod page;

use super::inventory_words::weekday;
use super::theme;
use super::widgets;
use super::{App, FrameData, Page};
use crate::games::sessions::{sessions, Minute, Peak, Session};
use crate::games::same_exe;
use crate::history::{day_from_civil, read_report_in, KEEP_DAYS_RANGE};
use crate::i18n::Lang;
use crate::metrics::reading::NONE_TEXT;
use crate::pro::Loader;
use crate::process::format_bytes;
use crate::tr;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Pos2, Rect, Stroke};

/// What the page and the card keep between frames.
#[derive(Default)]
pub struct GamesState {
    /// Every session in the history, the newest first; those of programs that are no games too.
    pub sessions: Loader<Vec<Session>>,
    /// What [`crate::history::Handle::games_changed`] said when they were last asked for.
    asked: Option<u64>,
    /// The session the page shows, by its program and start; the newest without one.
    selected: Option<(String, i64)>,
    /// The History page shows the games, not the apps.
    pub open: bool,
}

impl App {
    /// Whether there are reports at all here.
    pub(super) fn games_on(&self) -> bool {
        self.caps.games && self.settings.games.enabled
    }

    /// Reads the sessions, at first and when something was played since.
    fn poll_games(&mut self) {
        self.games.sessions.poll();
        let now = self.history.games_changed();
        if self.games.asked != Some(now) && !self.games.sessions.is_loading() {
            self.games.asked = Some(now);
            let dir = self.history.status().dir;
            let today = crate::findings::now_secs();
            let from = today - i64::from(*KEEP_DAYS_RANGE.end() + 1) * 86_400;
            self.games.sessions.start(move || {
                let read = read_report_in(&dir, from, today + 86_400).map_err(|e| e.to_string())?;
                Ok(sessions(&read.rows.into_iter().map(Minute::from).collect::<Vec<_>>()))
            });
        }
    }

    /// The sessions to show, the newest first.
    fn played(&self) -> Vec<&Session> {
        self.games.sessions.ok().into_iter().flatten().filter(|s| !self.settings.games.is_not_a_game(&s.game.exe)).collect()
    }

    /// Shows the *Games* view of the History page.
    fn open_games(&mut self) {
        self.games.open = true;
        self.page = Page::AppHistory;
    }

    /// The user says whether `exe` is a game.
    fn say_game(&mut self, exe: &str, game: bool) {
        self.settings_dirty |= self.settings.games.say(exe, game);
    }
}

/// Whether `s` goes on: it can, and its program still runs.
fn goes_on(s: &Session, fd: &FrameData<'_>, now: i64) -> bool {
    s.running(now) && fd.rows.iter().any(|r| same_exe(&r.name, &s.game.exe))
}

// ----- times -------------------------------------------------------------------------------

/// A local time: the days since 1970, and the minutes since midnight.
type Local = (i64, i64);

/// `unix` on this computer's clock, with the summer time that held then.
fn local(unix: i64) -> Local {
    let stamp = crate::pro::diskspace::local_stamp(std::time::UNIX_EPOCH + std::time::Duration::from_secs(unix.max(0) as u64));
    let n: Vec<i64> = stamp.split(['-', ' ', ':']).filter_map(|p| p.parse().ok()).collect();
    let [y, mo, d, h, mi] = n[..] else { return (0, 0) };
    (day_from_civil(y, mo as u32, d as u32).unwrap_or(0), h * 60 + mi)
}

fn clock((_, min): Local) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

/// "Today", "Yesterday" or "Wed 12-30".
fn day_text(lang: Lang, (day, _): Local, today: i64) -> String {
    match today - day {
        0 => tr!(lang, today).into(),
        1 => tr!(lang, yesterday).into(),
        _ => {
            let (_, m, d) = crate::history::civil(day);
            // 1970-01-01 was a Thursday.
            tr!(lang, game_day, weekday = weekday(lang, (day + 4).rem_euclid(7) as usize), month = format!("{m:02}"), day = format!("{d:02}"))
        }
    }
}

/// "2 h 27 min", "52 min".
fn length(lang: Lang, secs: i64) -> String {
    let min = secs.max(0) / 60;
    match min / 60 {
        0 => tr!(lang, game_minutes, minutes = min.to_string()),
        h => tr!(lang, game_hours, hours = h.to_string(), minutes = (min % 60).to_string()),
    }
}

/// "Yesterday, 19:42 to 22:09 · 2 h 27 min", or since when it goes on.
fn when(lang: Lang, s: &Session, goes_on: bool, today: i64) -> String {
    let (start, end) = (local(s.start), local(s.end));
    let day = day_text(lang, start, today);
    let span = if goes_on { tr!(lang, game_since, day = day, from = clock(start)) } else { tr!(lang, game_from_to, day = day, from = clock(start), to = clock(end)) };
    format!("{span} \u{b7} {}", length(lang, s.secs()))
}

// ----- figures -----------------------------------------------------------------------------

/// One of the five figures of a report.
struct Figure {
    label: String,
    color: Color32,
    /// Number and unit.
    value: (String, String),
    sub: String,
}

/// Width a figure needs, and its height.
const FIGURE: (f32, f32) = (132.0, 68.0);
/// Between two rows of figures.
const FIGURE_GAP: f32 = 14.0;

fn figures(app: &App, fd: &FrameData<'_>, s: &Session) -> Vec<Figure> {
    let lang = fd.lang;
    let none = || (NONE_TEXT.to_string(), String::new());
    let split = |t: String| t.rsplit_once(' ').map_or((t.clone(), String::new()), |(n, u)| (n.to_string(), u.to_string()));
    let use_of = |label: &str, key: &str, p: Option<Peak>| Figure {
        label: label.into(),
        color: fd.metric(key),
        value: p.map_or_else(none, |p| (format!("{:.0}", p.max), "%".into())),
        sub: p.map_or_else(|| tr!(lang, no_reading).into(), |p| tr!(lang, game_peak, average = format!("{:.0}%", p.avg))),
    };
    let heat = |label: &str, color: Color32, p: Option<Peak>| Figure {
        label: label.into(),
        color,
        value: p.map_or_else(none, |p| split(app.temp(p.max))),
        sub: p.map_or_else(|| tr!(lang, no_reading).into(), |p| tr!(lang, game_highest, time = clock(local(p.at)))),
    };
    let memory = s.memory();
    let mut out = vec![use_of("CPU", "cpu", s.cpu()), use_of("GPU", "gpu", s.gpu())];
    out.push(heat(tr!(lang, game_cpu_temp), fd.metric("thermal"), s.cpu_temp()));
    out.push(heat(tr!(lang, game_gpu_temp), fd.metric("gpu"), s.gpu_temp()));
    out.push(Figure {
        label: tr!(lang, device_memory).into(),
        color: fd.metric("memory"),
        value: memory.map_or_else(none, |(used, _)| split(format_bytes(used as f64))),
        sub: match memory {
            Some((_, Some(total))) => tr!(lang, game_most_of, total = format_bytes(total as f64)),
            Some((_, None)) => tr!(lang, game_most).into(),
            None => tr!(lang, no_reading).into(),
        },
    });
    out
}

/// The height [`draw_figures`] takes in `width`.
fn figures_height(width: f32, n: usize) -> f32 {
    n.div_ceil(per_row(width, n)) as f32 * (FIGURE.1 + FIGURE_GAP) - FIGURE_GAP
}

/// Figures in a row: all, or so many that no row has just one left over where that can be.
fn per_row(width: f32, n: usize) -> usize {
    ((width / FIGURE.0) as usize).clamp(1, n.max(1)).min(if (width / FIGURE.0) as usize >= n { n } else { n.div_ceil(2) })
}

fn draw_figures(p: &egui::Painter, at: Pos2, width: f32, pal: &theme::Palette, figures: &[Figure]) {
    let cols = per_row(width, figures.len());
    let w = width / cols as f32;
    for (i, f) in figures.iter().enumerate() {
        let (x, y) = (at.x + (i % cols) as f32 * w, at.y + (i / cols) as f32 * (FIGURE.1 + FIGURE_GAP));
        let room = w - 12.0;
        p.circle_filled(pos2(x + 4.0, y + 7.0), 4.0, f.color);
        widgets::text_fit(p, pos2(x + 15.0, y + 7.0), Align2::LEFT_CENTER, &f.label.to_uppercase(), theme::ui(11.0), pal.text_faint, room - 15.0);
        let r = p.text(pos2(x, y + 48.0), Align2::LEFT_BOTTOM, &f.value.0, theme::light(28.0), pal.text);
        p.text(pos2(r.right() + 4.0, y + 44.0), Align2::LEFT_BOTTOM, &f.value.1, theme::ui(13.0), pal.text_faint);
        widgets::text_fit(p, pos2(x, y + 50.0), Align2::LEFT_TOP, &f.sub, theme::ui(11.5), pal.text_faint, room);
    }
}

// ----- the drawing of a gamepad ------------------------------------------------------------

/// A gamepad into `r`, as the thin drawings of the machine's parts are.
fn gamepad(p: &egui::Painter, r: Rect, color: Color32, lit: Color32) {
    const SIDE: [(f32, f32); 15] = [(12.0, 5.5), (16.6, 5.5), (18.7, 6.1), (20.0, 7.9), (21.0, 11.2), (22.2, 16.0), (22.0, 17.8), (20.7, 18.8), (19.2, 18.5), (17.9, 17.2), (16.3, 15.1), (15.3, 14.6), (14.0, 14.5), (13.0, 14.5), (12.0, 14.5)];
    let k = r.width() / 24.0;
    let pt = |x: f32, y: f32| r.min + vec2(x * k, y * k);
    let stroke = Stroke::new((1.5 * k).clamp(1.2, 2.0), color);
    let outline = SIDE.iter().map(|(x, y)| pt(*x, *y)).chain(SIDE.iter().rev().skip(1).take(SIDE.len() - 2).map(|(x, y)| pt(24.0 - x, *y))).collect();
    p.add(egui::Shape::closed_line(outline, stroke));
    p.line_segment([pt(6.4, 10.0), pt(10.0, 10.0)], stroke);
    p.line_segment([pt(8.2, 8.2), pt(8.2, 11.8)], stroke);
    p.line_segment([pt(14.4, 10.0), pt(17.6, 10.0)], Stroke::new(stroke.width, lit));
}

/// A text that can be clicked; its rectangle ends where the text does. Returns whether it was.
fn link(ui: &egui::Ui, id: &str, pos: Pos2, anchor: Align2, text: &str, size: f32, pal: &theme::Palette) -> (bool, Rect) {
    let p = ui.painter();
    let w = widgets::text_width(p, text, theme::ui(size));
    let r = anchor.anchor_size(pos, vec2(w, size + 4.0));
    let resp = ui.interact(r.expand2(vec2(4.0, 3.0)), ui.scope_id().with(("games-link", id)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = if resp.hovered() { pal.text } else { pal.accent };
    p.text(r.left_center(), Align2::LEFT_CENTER, text, theme::ui(size), color);
    (resp.clicked(), r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_said_as_people_do() {
        let day = day_from_civil(2026, 12, 30).unwrap();
        let say = |lang, today| day_text(lang, (day, 0), today);
        assert_eq!((say(Lang::En, day), say(Lang::En, day + 1), say(Lang::En, day + 2)), ("Today".into(), "Yesterday".into(), "Wed 12-30".into()));
        assert_eq!(say(Lang::De, day + 2), "Mi 30.12.");
        assert_eq!(clock((day, 19 * 60 + 2)), "19:02");
        assert_eq!((length(Lang::En, 52 * 60), length(Lang::En, 147 * 60 + 59), length(Lang::De, 3600)), ("52 min".into(), "2 h 27 min".into(), "1 Std. 0 Min.".into()));
        // Whatever the zone: an hour later is an hour later.
        let (a, b) = (local(1_767_000_000), local(1_767_003_600));
        assert_eq!((b.0 - a.0) * 1440 + b.1 - a.1, 60);
    }

    #[test]
    fn five_figures_in_one_row_or_three_and_two() {
        assert_eq!([900.0, 660.0, 659.0, 400.0, 300.0, 100.0].map(|w| per_row(w, 5)), [5, 5, 3, 3, 2, 1]);
        assert_eq!((figures_height(900.0, 5), figures_height(500.0, 5)), (FIGURE.1, 2.0 * FIGURE.1 + FIGURE_GAP));
    }
}
