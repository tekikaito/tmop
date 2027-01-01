//! The *Games* view of the History page: every evening of play at the left, the report of one at the right.

use super::chart::{self, Axes, Mark, Trace};
use super::{clock, day_text, draw_figures, figures, figures_height, gamepad, goes_on, length, link, local, when};
use crate::games::sessions::Session;
use crate::games::{name, same_exe};
use crate::i18n::Lang;
use crate::tr;
use crate::ui::power_page::limit;
use crate::ui::day_history::HistoryView;
use crate::ui::pro_pages::{page_layout, toolbar};
use crate::ui::theme::{self, Palette};
use crate::ui::widgets::{self, Button, ButtonSize, ScrollArea029 as _};
use crate::ui::{kit, App, FrameData};
use eframe::egui::{self, pos2, vec2, Align2, Rect, Sense, Stroke};

const ROW_H: f32 = 62.0;
const GAP: f32 = 14.0;
const PAD: f32 = 22.0;
/// Room for the labels of a chart to its left.
const LABELS: f32 = 42.0;
/// The line of a limited CPU and the times below the curves.
const BELOW: f32 = 34.0;

/// What was clicked.
enum Click {
    /// The hour this began in, in the day history.
    Day(i64),
    Show(String, i64),
    Game(String, bool),
}

impl App {
    /// The History page while it shows the games.
    pub(crate) fn games_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let (pal, lang) = (fd.pal, fd.lang);
        let need = self.history_switch_width(ui.painter(), lang);
        let body = self.page_title_beside(ui, &pal, tr!(lang, games_title), tr!(lang, games_subtitle), need);
        let (tools, area) = page_layout(body, need);
        toolbar(ui, tools, |ui| self.history_switch(ui, lang, &pal));
        self.games_view(ui, fd, area);
    }

    /// Draws the view into `area`, the page below its title.
    fn games_view(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>, area: Rect) {
        let (pal, lang) = (fd.pal, fd.lang);
        let p = ui.painter().clone();
        self.poll_games();
        let now = crate::findings::now_secs();
        let today = local(now).0;
        let played = self.played();
        let list_w = (area.width() * 0.25).clamp(256.0, 320.0);
        let left = Rect::from_min_size(area.min, vec2(list_w, area.height()));
        let right = Rect::from_min_max(pos2(left.right() + GAP, area.top()), area.max);
        let shown = self.games.selected.as_ref().and_then(|(exe, start)| played.iter().find(|s| s.start == *start && same_exe(&s.game.exe, exe))).or(played.first()).copied();

        let mut click = None;
        self.games_list(ui, fd, left, &played, shown, today, &mut click);
        match shown {
            Some(s) => self.report(ui, fd, right, s, goes_on(s, fd, now), today, &mut click),
            None => {
                widgets::card(&p, right, &pal);
                let text = match self.games.sessions.get() {
                    None => tr!(lang, games_reading).to_string(),
                    Some(Err(e)) => tr!(lang, read_failed, error = e.as_str()),
                    Some(Ok(_)) if !self.settings.history.enabled => tr!(lang, games_history_off).into(),
                    Some(Ok(_)) => tr!(lang, games_none).into(),
                };
                kit::empty_state(&p, right.shrink(PAD), &pal, &text);
            }
        }
        match click {
            Some(Click::Show(exe, start)) => self.games.selected = Some((exe, start)),
            Some(Click::Game(exe, game)) => self.say_game(&exe, game),
            Some(Click::Day(start)) => {
                let (day, min) = local(start);
                self.pro.day_history.selected = Some((day, (min / 60) as u8));
                self.pro.day_history.view = HistoryView::Days;
            }
            None => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn games_list(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, rect: Rect, played: &[&Session], shown: Option<&Session>, today: i64, click: &mut Option<Click>) {
        let (pal, lang) = (fd.pal, fd.lang);
        let p = ui.painter().clone();
        let inner = kit::section_card(&p, rect, &pal, tr!(lang, games_played), "");
        // How they are found, and the programs that are none, at the bottom.
        let about = p.layout(tr!(lang, games_about).to_string(), theme::ui(11.5), pal.text_faint, inner.width());
        let none = &self.settings.games.not_games;
        let foot_h = about.size().y + if none.is_empty() { 0.0 } else { 24.0 };
        let foot = pos2(inner.left(), inner.bottom() - foot_h);
        if !none.is_empty() {
            let id = ui.scope_id().with("not-games");
            let r = Rect::from_min_size(foot, vec2(inner.width(), 18.0));
            let at = ui.interact(r, id.with("at"), Sense::hover());
            if link(ui, "not-games", foot, Align2::LEFT_TOP, &tr!(lang, games_left_out, n = none.len() as u64), 12.0, &pal).0 {
                egui::Popup::toggle_id(ui.ctx(), id);
            }
            kit::popup_below_widget(ui, id, &at, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                kit::menu_header(ui, tr!(lang, games_take_back));
                for exe in none {
                    if kit::menu_item(ui, exe, None, false) {
                        *click = Some(Click::Game(exe.clone(), true));
                        egui::Popup::close_id(ui.ctx(), id);
                    }
                }
            });
        }
        p.galley(pos2(foot.x, inner.bottom() - about.size().y), about, pal.text_faint);

        let list = Rect::from_min_max(pos2(rect.left() + 8.0, inner.top()), pos2(rect.right() - 8.0, foot.y - 10.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().id_salt("games-list").auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for s in played {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let on = shown.is_some_and(|x| x.start == s.start && same_exe(&x.game.exe, &s.game.exe));
                    let p = ui.painter();
                    let (strong, faint) = if on { (pal.text_on_selection(pal.text), pal.text_on_selection(pal.text_dim)) } else { (pal.text, pal.text_faint) };
                    if on {
                        p.rect_filled(r, 8.0, pal.selected_row());
                        p.rect_stroke(r, 8.0, Stroke::new(1.0_f32, pal.accent), egui::StrokeKind::Inside);
                    } else if resp.hovered() {
                        p.rect_filled(r, 8.0, pal.raise(0.05));
                    }
                    gamepad(p, Rect::from_min_size(r.min + vec2(10.0, 12.0), vec2(26.0, 26.0)), faint, if on { strong } else { pal.accent });
                    let (x, end) = (r.left() + 46.0, r.right() - 12.0);
                    let (upper, lower) = (r.top() + 21.0, r.top() + 42.0);
                    // The name comes first: the temperature stands beside it only where both have room.
                    let heat = s.cpu_temp().map(|t| format!("CPU {}", self.temp(t.max)));
                    let wide = |t: &str| widgets::text_width(p, t, theme::mono(11.5));
                    let heat = heat.filter(|h| widgets::text_width(p, name(&s.game), theme::semibold(13.0)) + 10.0 + wide(h) <= end - x);
                    let name_end = heat.map_or(end, |h| p.text(pos2(end, upper), Align2::RIGHT_CENTER, h, theme::mono(11.5), faint).left() - 10.0);
                    widgets::text_fit(p, pos2(x, upper), Align2::LEFT_CENTER, name(&s.game), theme::semibold(13.0), strong, name_end - x);
                    let long = p.text(pos2(end, lower), Align2::RIGHT_CENTER, length(lang, s.secs()), theme::ui(12.0), faint);
                    let at = local(s.start);
                    widgets::text_fit(p, pos2(x, lower), Align2::LEFT_CENTER, &tr!(lang, game_at, day = day_text(lang, at, today), time = clock(at)), theme::ui(12.0), faint, long.left() - 8.0 - x);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        *click = Some(Click::Show(s.game.exe.clone(), s.start));
                    }
                }
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn report(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, rect: Rect, s: &Session, goes_on: bool, today: i64, click: &mut Option<Click>) {
        let (pal, lang) = (fd.pal, fd.lang);
        widgets::card(ui.painter(), rect, &pal);
        let inner = Rect::from_min_max(rect.min + vec2(PAD, 16.0), rect.max - vec2(8.0, 10.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            egui::ScrollArea::vertical().id_salt("games-report").auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
                let top = ui.cursor().min;
                let w = ui.available_width() - (PAD - 8.0);
                let p = ui.painter().clone();
                let label = tr!(lang, game_is_none);
                let bw = widgets::text_width(&p, label, theme::ui(13.0)) + 40.0;
                let at = Rect::from_min_size(pos2(top.x + w - bw, top.y + 2.0), vec2(bw, 34.0));
                let none = kit::row_ui(ui, at, |ui| Button::new(label).size(ButtonSize::Medium).min_width(bw).show(ui, &pal)).on_hover_text(tr!(lang, game_is_none_hint));
                if none.clicked() {
                    *click = Some(Click::Game(s.game.exe.clone(), false));
                }
                let room = w - bw - 16.0;
                let day = tr!(lang, game_in_days);
                let day_w = widgets::text_width(&p, day, theme::ui(12.5));
                widgets::text_fit(&p, top, Align2::LEFT_TOP, name(&s.game), theme::light(26.0), pal.text, room);
                let sub = format!("{} \u{b7} {}", when(lang, s, goes_on, today), s.game.exe);
                crate::ui::elide::text_fit_parts(&p, top + vec2(0.0, 38.0), Align2::LEFT_TOP, &sub, theme::ui(12.5), pal.text_faint, w - day_w - 20.0);
                if link(ui, "day", pos2(top.x + w, top.y + 52.0), Align2::RIGHT_CENTER, day, 12.5, &pal).0 {
                    *click = Some(Click::Day(s.start));
                }

                let mut y = top.y + 74.0;
                let figures = figures(self, fd, s);
                draw_figures(&p, pos2(top.x, y), w, &pal, &figures);
                y += figures_height(w, figures.len()) + 8.0;
                p.line_segment([pos2(top.x, y), pos2(top.x + w, y)], Stroke::new(1.0_f32, pal.row_rule()));
                y += 16.0;
                // The curves share what is left, and scroll when that is too little.
                let fixed = 2.0 * (22.0 + BELOW + 20.0) + 18.0;
                let free = (inner.bottom() - y - fixed).max(0.0);
                let heights = ((free * 0.58).max(120.0), (free * 0.42).max(90.0));
                let y = self.load_chart(ui, fd, s, Rect::from_min_size(pos2(top.x, y), vec2(w, heights.0)));
                let y = self.heat_chart(ui, fd, s, Rect::from_min_size(pos2(top.x, y + 18.0), vec2(w, heights.1)));
                kit::page_content(ui, top, vec2(w, y - top.y));
            });
        });
    }

    /// CPU and GPU use, and when the CPU was limited. `at` has the height of the curves. Returns where it ends.
    fn load_chart(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, s: &Session, at: Rect) -> f32 {
        let (pal, lang) = (fd.pal, fd.lang);
        let (cpu, gpu) = (fd.metric("cpu"), fd.metric("gpu"));
        let axes = Axes { rect: curves(ui, &pal, at, tr!(lang, game_load)), time: (s.start, s.end), range: (0.0, 100.0) };
        let p = ui.painter().clone();
        axes.draw_rules(&p, &pal, &[(0.0, "0".into()), (25.0, "25".into()), (50.0, "50".into()), (75.0, "75".into()), (100.0, "100%".into())]);
        let starts: Vec<i64> = s.minutes.iter().map(|m| m.start).collect();
        axes.draw(&p, &starts, &Trace { values: s.minutes.iter().map(|m| m.cpu_avg).collect(), color: cpu, dashed: false, fill: true });
        axes.draw(&p, &starts, &Trace { values: s.minutes.iter().map(|m| m.gpu_avg).collect(), color: gpu, dashed: false, fill: false });
        draw_held(&p, &pal, &axes, s);
        axes.draw_times(&p, &pal, 14.0);
        let y = axes.rect.bottom() + BELOW + 10.0;
        let end = at.right();
        let mut x = chart::legend(&p, pos2(axes.rect.left(), y), "CPU", cpu, Mark::Line, &pal, 100.0);
        x = chart::legend(&p, pos2(x, y), "GPU", gpu, Mark::Line, &pal, 100.0);
        held_legend(ui, &pal, lang, s, x, y, end);
        self.minute_hint(ui, fd, s, &axes, &starts, "load");
        y + 10.0
    }

    fn heat_chart(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, s: &Session, at: Rect) -> f32 {
        let (pal, lang) = (fd.pal, fd.lang);
        let (cpu, gpu) = (fd.metric("thermal"), fd.metric("gpu"));
        let range = chart::heat_range(s.minutes.iter().flat_map(|m| [m.cpu_temp, m.gpu_temp]).flatten());
        let axes = Axes { rect: curves(ui, &pal, at, tr!(lang, game_heat)), time: (s.start, s.end), range };
        let p = ui.painter().clone();
        let label = |c: f32| self.temp(c).split(' ').next().unwrap_or_default().to_string() + "\u{b0}";
        axes.draw_rules(&p, &pal, &[range.0, (range.0 + range.1) / 2.0, range.1].map(|c| (c, label(c))));
        let starts: Vec<i64> = s.minutes.iter().map(|m| m.start).collect();
        axes.draw(&p, &starts, &Trace { values: s.minutes.iter().map(|m| m.cpu_temp).collect(), color: cpu, dashed: false, fill: false });
        axes.draw(&p, &starts, &Trace { values: s.minutes.iter().map(|m| m.gpu_temp).collect(), color: gpu, dashed: true, fill: false });
        axes.draw_times(&p, &pal, 8.0);
        let y = axes.rect.bottom() + BELOW + 4.0;
        let x = chart::legend(&p, pos2(axes.rect.left(), y), "CPU", cpu, Mark::Line, &pal, 100.0);
        chart::legend(&p, pos2(x, y), "GPU", gpu, Mark::Dashed, &pal, 100.0);
        self.minute_hint(ui, fd, s, &axes, &starts, "heat");
        y + 10.0
    }

    /// The minute at the pointer: a line in the curves, and its values.
    pub(super) fn minute_hint(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, s: &Session, axes: &Axes, starts: &[i64], id: &str) {
        let (pal, lang) = (fd.pal, fd.lang);
        let resp = ui.interact(axes.rect, ui.scope_id().with(("games-minute", id)), Sense::hover());
        let Some(m) = resp.hover_pos().and_then(|at| axes.minute_at(starts, at.x)).map(|i| &s.minutes[i]) else { return };
        let x = axes.x_of(m.start + crate::history::ROW_SECS / 2);
        ui.painter().line_segment([pos2(x, axes.rect.top()), pos2(x, axes.rect.bottom())], Stroke::new(1.0_f32, pal.graph_marker()));
        let mut lines = vec![clock(local(m.start))];
        let parts = |name: &str, used: Option<f32>, heat: Option<f32>| {
            let parts: Vec<String> = [used.map(|v| format!("{v:.0}%")), heat.map(|c| self.temp(c))].into_iter().flatten().collect();
            (!parts.is_empty()).then(|| format!("{name} {}", parts.join(" \u{b7} ")))
        };
        lines.extend(parts("CPU", m.cpu_avg, m.cpu_temp));
        lines.extend(parts("GPU", m.gpu_avg, m.gpu_temp));
        if m.held == Some(true) {
            lines.push(tr!(lang, game_held_now).into());
        }
        resp.on_hover_text_at_pointer(lines.join("\n"));
    }
}

/// The heading of a chart, and where its curves go.
fn curves(ui: &egui::Ui, pal: &Palette, at: Rect, title: &str) -> Rect {
    widgets::tracked_text(ui.painter(), at.min, Align2::LEFT_TOP, &title.to_uppercase(), theme::semibold(11.0), pal.text_faint, 0.14);
    Rect::from_min_size(at.min + vec2(LABELS, 24.0), vec2(at.width() - LABELS, at.height()))
}

/// The line below the curves where the CPU was limited.
pub(super) fn draw_held(p: &egui::Painter, pal: &Palette, axes: &Axes, s: &Session) {
    let y = axes.rect.bottom() + 5.0;
    for (from, to) in s.held_spans() {
        let (a, b) = (axes.x_of(from), axes.x_of(to));
        let a = a.min(b - 4.0).max(axes.rect.left());
        p.rect_filled(Rect::from_min_max(pos2(a, y), pos2(b.max(a + 4.0), y + 4.0)), 2.0, limit::colour(pal));
    }
}

/// How often the CPU was limited; nothing when the system never told. The pointer gets what that means.
pub(super) fn held_legend(ui: &egui::Ui, pal: &Palette, lang: Lang, s: &Session, x: f32, y: f32, end: f32) {
    let Some(held) = s.held().filter(|_| end - x > 60.0) else { return };
    let p = ui.painter();
    let right = if held.times == 0 {
        widgets::text_fit(p, pos2(x, y), Align2::LEFT_CENTER, tr!(lang, game_not_held), theme::ui(12.0), pal.text_faint, end - x).right()
    } else {
        let text = tr!(lang, game_held, minutes = held.minutes.to_string(), n = u64::from(held.times));
        chart::legend(p, pos2(x, y), &text, limit::colour(pal), Mark::Block, pal, end - x)
    };
    let r = Rect::from_min_max(pos2(x, y - 9.0), pos2(right, y + 9.0));
    ui.interact(r, ui.scope_id().with("games-held"), Sense::hover()).on_hover_text(tr!(lang, clock_limit_about_windows));
}
