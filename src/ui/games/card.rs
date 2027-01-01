//! The card on the Summary: the last evening of play, until it is hidden.

use super::chart::{self, Axes, Mark, Trace};
use super::page::{draw_held, held_legend};
use super::{draw_figures, figures, figures_height, gamepad, goes_on, link, local, when};
use crate::games::name;
use crate::games::sessions::Session;
use crate::tr;
use crate::ui::theme;
use crate::ui::widgets;
use crate::ui::{App, FrameData};
use eframe::egui::{self, pos2, vec2, Align2, Rect, Sense, Stroke};

/// What was clicked on the card.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CardClick {
    /// Open the report.
    Open(String, i64),
    /// Hide the card for what was played up to this time.
    Hide(i64),
    /// This program is no game.
    NoGame(String, i64),
}

const PAD: f32 = 24.0;

impl App {
    /// The session the card is about: the last one, once it is over and while it is not hidden.
    pub(crate) fn last_played(&mut self, fd: &FrameData<'_>) -> Option<Session> {
        if !self.games_on() {
            return None;
        }
        self.poll_games();
        let last = *self.played().first()?;
        (last.end > self.settings.games.hidden_until && !goes_on(last, fd, crate::findings::now_secs())).then(|| last.clone())
    }

    pub(crate) fn clicked_on_games(&mut self, click: CardClick) {
        match click {
            CardClick::Open(exe, start) => {
                self.games.selected = Some((exe, start));
                self.open_games();
            }
            CardClick::Hide(until) => self.hide_games(until),
            CardClick::NoGame(exe, until) => {
                self.say_game(&exe, false);
                // Not the evening before instead.
                self.hide_games(until);
            }
        }
    }

    fn hide_games(&mut self, until: i64) {
        self.settings.games.hidden_until = until;
        self.settings_dirty = true;
    }

    /// Draws the card `w` wide at (x, y). Returns its height.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn games_card(&self, ui: &mut egui::Ui, fd: &FrameData<'_>, x: f32, y: f32, w: f32, s: &Session, click: &mut Option<CardClick>) -> f32 {
        let (pal, lang) = (fd.pal, fd.lang);
        let inner_w = w - 2.0 * PAD;
        // The curve beside the figures, or below them.
        let wide = inner_w >= 1060.0;
        let left_w = if wide { inner_w * 0.62 } else { inner_w };
        let figures = figures(self, fd, s);
        let figures_h = figures_height(left_w, figures.len());
        let (top, chart_h) = (60.0, if wide { figures_h + 28.0 } else { 118.0 });
        let h = top + figures_h + 32.0 + if wide { 0.0 } else { chart_h + 8.0 } + 12.0;
        let rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
        let p = ui.painter().clone();
        widgets::card(&p, rect, &pal);

        // Title, and "Hide" at the right.
        let mid = y + 32.0;
        let end = rect.right() - PAD;
        let cross = Rect::from_center_size(pos2(end - 6.0, mid), vec2(12.0, 12.0));
        let hide = tr!(lang, game_hide);
        let hide_w = widgets::text_width(&p, hide, theme::ui(13.0));
        let at = Rect::from_min_max(pos2(cross.left() - 10.0 - hide_w, mid - 11.0), pos2(end + 4.0, mid + 11.0));
        let resp = ui.interact(at, ui.scope_id().with("games-hide"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let ink = if resp.hovered() { pal.text } else { pal.text_dim };
        p.text(pos2(at.left(), mid), Align2::LEFT_CENTER, hide, theme::ui(13.0), ink);
        widgets::draw_icon(&p, cross, widgets::Icon::Close, ink);
        if resp.clicked() {
            *click = Some(CardClick::Hide(s.end));
        }
        gamepad(&p, Rect::from_center_size(pos2(rect.left() + PAD + 13.0, mid), vec2(26.0, 26.0)), pal.text, pal.accent);
        let (tx, room) = (rect.left() + PAD + 38.0, at.left() - 20.0 - (rect.left() + PAD + 38.0));
        let title = widgets::text_fit(&p, pos2(tx, mid), Align2::LEFT_CENTER, &tr!(lang, game_last, name = name(&s.game)), theme::ui(17.0), pal.text, room);
        let today = local(crate::findings::now_secs()).0;
        let left = room - title.width() - 14.0;
        if left > 80.0 {
            crate::ui::elide::text_fit_parts(&p, pos2(title.right() + 14.0, mid + 1.0), Align2::LEFT_CENTER, &when(lang, s, false, today), theme::ui(12.5), pal.text_faint, left);
        }

        draw_figures(&p, pos2(rect.left() + PAD, y + top), left_w, &pal, &figures);
        let foot = y + top + figures_h + 10.0;
        let (open, r) = link(ui, "open", pos2(rect.left() + PAD, foot), Align2::LEFT_CENTER, tr!(lang, game_open), 12.5, &pal);
        if open {
            *click = Some(CardClick::Open(s.game.exe.clone(), s.start));
        }
        let (none, r) = link(ui, "none", pos2(r.right() + 22.0, foot), Align2::LEFT_CENTER, tr!(lang, game_is_none_ask), 12.5, &pal);
        if none {
            *click = Some(CardClick::NoGame(s.game.exe.clone(), s.end));
        }
        let room = rect.left() + PAD + left_w - r.right() - 40.0;
        let about = tr!(lang, games_found_by);
        if widgets::text_width(&p, about, theme::ui(12.0)) <= room {
            p.text(pos2(r.right() + 22.0, foot), Align2::LEFT_CENTER, about, theme::ui(12.0), pal.text_faint);
        }

        let (cx, cy) = if wide { (rect.left() + PAD + left_w + 20.0, y + top) } else { (rect.left() + PAD, foot + 24.0) };
        if wide {
            p.line_segment([pos2(cx - 16.0, cy), pos2(cx - 16.0, rect.bottom() - 20.0)], Stroke::new(1.0_f32, pal.row_rule()));
        }
        let curves = Rect::from_min_max(pos2(cx + 36.0, cy + 2.0), pos2(end, cy + chart_h - 48.0));
        let axes = Axes { rect: curves, time: (s.start, s.end), range: (0.0, 100.0) };
        axes.draw_rules(&p, &pal, &[(0.0, "0".into()), (100.0, "100%".into())]);
        let starts: Vec<i64> = s.minutes.iter().map(|m| m.start).collect();
        let cpu = fd.metric("cpu");
        axes.draw(&p, &starts, &Trace { values: s.minutes.iter().map(|m| m.cpu_avg).collect(), color: cpu, dashed: false, fill: true });
        draw_held(&p, &pal, &axes, s);
        axes.draw_times(&p, &pal, 13.0);
        let ly = curves.bottom() + 38.0;
        let next = chart::legend(&p, pos2(curves.left(), ly), "CPU", cpu, Mark::Line, &pal, 100.0);
        held_legend(ui, &pal, lang, s, next, ly, end);
        self.minute_hint(ui, fd, s, &axes, &starts, "card");
        h
    }
}
