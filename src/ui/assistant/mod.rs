//! Settings, Assistant (#342): the set-up of the model, its key and the test, and the notice in the header while data
//! can leave this PC. What is said and offered is decided in [`words`], the threads are in [`state`]; here it is
//! only drawn. Rules 196 to 202.

mod panel;
mod panel_words;
mod state;
mod words;

pub use panel::{button, button_width, draw as panel, offered, Act};
pub use state::AssistantUi;
pub use words::{badge, Badge};

use crate::tr;
use crate::i18n::Lang;
use state::MAX_LIST;

use super::elide::elide_start;
use super::settings_page::{hint, row_hint};
use super::theme::{self, Palette};
use super::widgets::{self, draw_icon, Button, ButtonSize, Icon};
use crate::assistant::config::{model_name, Assistant, Effective, Mode, MAX_MODEL};
use crate::assistant::probe::Step;
use crate::snapshot::Privacy;
use eframe::egui::{self, pos2, vec2, Align2, Id, Rect, Response, RichText, Sense, Stroke};
use words::{Line, Tone, Work};

fn color(pal: &Palette, tone: Tone) -> egui::Color32 {
    match tone {
        Tone::Plain => pal.text_faint,
        Tone::Good => theme::status(pal).ok,
        Tone::Warn => theme::status(pal).warn,
    }
}

fn say(ui: &mut egui::Ui, pal: &Palette, line: &Line) {
    ui.label(RichText::new(&line.text).font(theme::ui(12.0)).color(color(pal, line.tone)));
    ui.add_space(4.0);
}

/// A framed warning that must not be missed.
fn warning(ui: &mut egui::Ui, pal: &Palette, text: &str) {
    let warn = theme::status(pal).warn;
    egui::Frame::new().fill(wash(pal)).stroke(Stroke::new(1.0_f32, warn)).corner_radius(6).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).font(theme::semibold(12.0)).color(pal.text));
    });
    ui.add_space(8.0);
}

/// The ground of a [`warning`] and of the [`header_badge`]. It is opaque, so what is under it (a see-through window)
/// does not change how well the text can be read.
fn wash(pal: &Palette) -> egui::Color32 {
    theme::mix(pal.body, theme::status(pal).warn, 0.16)
}

/// The field of a row, which leaves room for the label at its left.
fn field(ui: &mut egui::Ui, pal: &Palette, id: &str, text: &mut String, example: &str, password: bool) -> Response {
    let width = (ui.available_width() - 90.0).clamp(150.0, 380.0);
    let edit = egui::TextEdit::singleline(text).id(Id::unique(id)).password(password).hint_text(RichText::new(example).color(pal.text_faint)).desired_width(width + 8.0).font(theme::mono(12.0));
    ui.add(widgets::text_edit(edit, true))
}

const KEY_FIELD: &str = "assistant-key";

/// The key field. egui keeps earlier texts of a field to undo a change; for a key it must not (rule 200).
/// Returns whether Enter was pressed in it.
fn key_field(ui: &mut egui::Ui, pal: &Palette, u: &mut AssistantUi) -> bool {
    let left = field(ui, pal, KEY_FIELD, u.keys.draft.text(), "", true).lost_focus();
    let id = Id::unique(KEY_FIELD);
    if let Some(mut state) = egui::widgets::text_edit::TextEditState::load(ui.ctx(), id) {
        state.clear_undoer();
        state.store(ui.ctx(), id);
    }
    left && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

fn small(ui: &mut egui::Ui, pal: &Palette, label: &str, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| Button::new(label).size(ButtonSize::Small).show(ui, pal).clicked()).inner
}

/// The rows of the section. `now` in seconds since 1970. `dirty` is set when the settings changed.
pub fn rows(ui: &mut egui::Ui, pal: &Palette, lang: Lang, a: &mut Assistant, u: &mut AssistantUi, now: u64, dirty: &mut bool) {
    if draw_rows(ui, pal, lang, a, u, now) {
        u.edited(dirty);
    }
    u.press_when_ready(a);
}

fn draw_rows(ui: &mut egui::Ui, pal: &Palette, lang: Lang, a: &mut Assistant, u: &mut AssistantUi, now: u64) -> bool {
    u.sync(a);
    let mut changed = false;
    hint(ui, pal, tr!(lang, assistant_intro));
    row_hint(ui, pal, tr!(lang, assistant_use), "", |ui| {
        let labels = words::MODES.map(|m| words::mode_name(lang, m));
        let active = words::MODES.iter().position(|m| *m == a.mode).unwrap_or(0);
        if let Some(i) = widgets::segmented(ui, &labels, active, pal, false) {
            // What is still in a field comes first, so the new mode is for the address that can be seen.
            u.commit(a);
            a.mode = words::MODES[i];
            // Off: a key that is still in its field goes at once.
            u.sync(a);
            changed = true;
        }
    });
    if a.mode == Mode::Off {
        ui.add_space(8.0);
        return changed;
    }
    changed |= address_rows(ui, pal, lang, a, u);
    changed |= model_row(ui, pal, lang, a, u);
    if matches!(a.effective(), Effective::On(_)) {
        key_rows(ui, pal, lang, a, u);
    }
    changed |= privacy_rows(ui, pal, lang, a);
    test_rows(ui, pal, lang, a, u, now);
    ui.add_space(8.0);
    changed
}

fn address_rows(ui: &mut egui::Ui, pal: &Palette, lang: Lang, a: &mut Assistant, u: &mut AssistantUi) -> bool {
    let mut changed = false;
    if a.mode == Mode::Local {
        row_hint(ui, pal, tr!(lang, assistant_program), "", |ui| {
            // Right to left: the last one first.
            for (i, (word, name, _)) in words::PRESETS.iter().enumerate().rev() {
                let kind = if *word == a.preset { widgets::ButtonKind::Primary } else { widgets::ButtonKind::Secondary };
                if Button::new(name).kind(kind).size(ButtonSize::Small).show(ui, pal).clicked() {
                    changed |= u.use_preset(a, i);
                }
            }
        });
        // Below the buttons: beside them it has no room in a small window.
        hint(ui, pal, tr!(lang, assistant_presets_hint));
    }
    row_hint(ui, pal, tr!(lang, assistant_address), "", |ui| {
        if field(ui, pal, "assistant-address", &mut u.address, words::PRESETS[0].2, false).lost_focus() {
            changed |= u.commit(a);
        }
    });
    for line in words::address_lines(lang, &u.address, a.mode) {
        say(ui, pal, &line);
    }
    if let Some(badge) = badge(lang, a) {
        warning(ui, pal, &format!("{}.", badge.text()));
    }
    changed
}

fn model_row(ui: &mut egui::Ui, pal: &Palette, lang: Lang, a: &mut Assistant, u: &mut AssistantUi) -> bool {
    let mut changed = false;
    let mut picked = None;
    row_hint(ui, pal, tr!(lang, assistant_model), "", |ui| {
        if let Some(list) = u.models(a).filter(|l| !l.is_empty()) {
            egui::ComboBox::from_id_salt("assistant-models").width(130.0).selected_text(theme::button_text(tr!(lang, assistant_pick))).show_ui(ui, |ui| {
                for name in list {
                    if ui.selectable_label(*name == a.model, theme::button_text(name)).clicked() {
                        picked = Some(name.clone());
                    }
                }
            });
        }
        if field(ui, pal, "assistant-model", &mut u.model, "qwen3:8b", false).lost_focus() {
            changed |= u.commit(a);
        }
    });
    if let Some(name) = picked {
        changed |= u.use_model(a, &name);
    }
    let left_out = u.models_left_out(a);
    if left_out > 0 {
        say(ui, pal, &Line { tone: Tone::Plain, text: tr!(lang, assistant_list_short, shown = MAX_LIST.to_string(), left_out = left_out.to_string()) });
    }
    let line = match model_name(&u.model) {
        None => Line { tone: Tone::Warn, text: tr!(lang, assistant_no_name, longest = MAX_MODEL.to_string()) },
        Some("") => Line { tone: Tone::Plain, text: tr!(lang, assistant_name_hint).into() },
        Some(_) => return changed,
    };
    say(ui, pal, &line);
    changed
}

fn key_rows(ui: &mut egui::Ui, pal: &Palette, lang: Lang, a: &Assistant, u: &mut AssistantUi) {
    let Effective::On(address) = a.effective() else { return };
    let rule = address.key_rule();
    let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 52.0));
    if ui.is_rect_visible(row) {
        u.look(a);
    }
    let offered = words::key_controls(u.keys.kind(), u.keys.has(), rule, u.occupied());
    row_hint(ui, pal, tr!(lang, assistant_key), "", |ui| {
        if offered.store {
            // The row is laid out from the right, so its buttons come first. Tab goes in this order.
            let layer = ui.layer_id();
            ui.memory_mut(|m| m.interested_in_focus(Id::unique(KEY_FIELD), layer));
        }
        if offered.read_again && small(ui, pal, tr!(lang, read_again), true) {
            u.look_again(a);
        }
        if offered.remove && small(ui, pal, tr!(lang, remove), true) {
            u.remove_key(a);
        }
        if offered.store {
            if small(ui, pal, tr!(lang, store), !u.keys.draft.is_empty()) {
                u.store_key(a);
            }
            if key_field(ui, pal, u) {
                u.store_key(a);
            }
        }
    });
    say(ui, pal, &words::key_line(lang, u.keys.kind(), u.keys.has(), u.keys.work(), u.keys.memory()));
    if let Some((work, e)) = u.keys.trouble() {
        say(ui, pal, &Line { tone: Tone::Warn, text: words::key_trouble(lang, work, e) });
        if work == Work::Set && words::offer_memory(u.keys.kind(), e) && !u.keys.draft.is_empty() {
            if small(ui, pal, tr!(lang, key_keep), !u.occupied()) {
                u.keep_in_memory(a);
            }
            ui.add_space(6.0);
        }
    }
    if let Some(id) = u.keys.elsewhere().filter(|_| u.keys.has() != Some(Ok(true))) {
        say(ui, pal, &words::key_elsewhere(lang, id));
    }
    match words::key_on_the_way(lang, rule, u.keys.has()) {
        Some((true, text)) => warning(ui, pal, &text),
        Some((false, text)) => say(ui, pal, &Line { tone: Tone::Plain, text }),
        None => {}
    }
}

fn privacy_rows(ui: &mut egui::Ui, pal: &Palette, lang: Lang, a: &mut Assistant) -> bool {
    let mut changed = false;
    row_hint(ui, pal, tr!(lang, assistant_may_be_sent), "", |ui| {
        let labels = Privacy::ALL.map(|p| words::privacy_words(lang, p).0);
        let active = Privacy::ALL.iter().position(|p| *p == a.privacy).unwrap_or(0);
        if let Some(i) = widgets::segmented(ui, &labels, active, pal, false) {
            a.privacy = Privacy::ALL[i];
            changed = true;
        }
    });
    for level in Privacy::ALL {
        let (name, what) = words::privacy_words(lang, level);
        let color = if level == a.privacy { pal.text } else { pal.text_faint };
        ui.label(RichText::new(format!("{name}: {what}.")).font(theme::ui(12.0)).color(color));
        ui.add_space(3.0);
    }
    hint(ui, pal, tr!(lang, assistant_never_sent));
    changed
}

fn test_rows(ui: &mut egui::Ui, pal: &Palette, lang: Lang, a: &Assistant, u: &mut AssistantUi, now: u64) {
    let running = u.testing();
    let may = u.may_test(a);
    row_hint(ui, pal, tr!(lang, assistant_test), tr!(lang, assistant_test_hint), |ui| {
        if running {
            let cancelling = u.test.as_ref().is_some_and(state::Test::cancelling);
            if small(ui, pal, if cancelling { tr!(lang, cancelling) } else { tr!(lang, cancel) }, !cancelling) {
                u.cancel_test();
            }
        } else if ui.add_enabled_ui(may.is_ok(), |ui| Button::primary(tr!(lang, test)).size(ButtonSize::Medium).show(ui, pal).clicked()).inner {
            u.start_test(a);
        }
    });
    if let (Err(why), false) = (&may, running) {
        say(ui, pal, &Line { tone: Tone::Plain, text: tr!(lang, test_not_now, reason = words::cannot_test(lang, why)) });
    }
    match &u.test {
        Some(state::Test { stopped: Some(ended), .. }) => say(ui, pal, &Line { tone: Tone::Warn, text: words::ended_text(lang, ended) }),
        Some(t) => {
            for (step, state) in Step::ALL.into_iter().zip(&t.steps) {
                say(ui, pal, &words::step_line(lang, step, state, &t.address, t.has_key));
                if let Some(line) = words::step_foreign_words(lang, state) {
                    say(ui, pal, &line);
                }
            }
        }
        None => {}
    }
    if !running {
        say(ui, pal, &words::last_test(lang, a, now));
    }
}

/// The smallest and the largest width of the [`header_badge`].
pub const BADGE_WIDTH: std::ops::RangeInclusive<f32> = 190.0..=380.0;

/// The notice in the header: two lines, ending at `right`, at most `room` wide. Of a long host the beginning is
/// left out, never the end. Returns its box.
pub fn header_badge(p: &egui::Painter, right: f32, cy: f32, room: f32, badge: &Badge, pal: &Palette) -> Rect {
    let warn = theme::status(pal).warn;
    let font = theme::semibold(12.0);
    let wide = |s: &str| widgets::text_width(p, s, font.clone());
    let (around, room) = (AROUND, room.clamp(*BADGE_WIDTH.start(), *BADGE_WIDTH.end()));
    let head = format!("{} {}", badge.lead, elide_start(&badge.host, room - around - wide(badge.lead) - wide(" "), &wide));
    let rect = Rect::from_min_max(pos2((right - wide(&head) - around).max(right - room), cy - 20.0), pos2(right, cy + 20.0));
    p.rect_filled(rect, 6.0, wash(pal));
    p.rect_stroke(rect, 6.0, Stroke::new(1.0_f32, warn), egui::StrokeKind::Inside);
    draw_icon(p, Rect::from_center_size(pos2(rect.left() + 16.0, cy), vec2(16.0, 16.0)), Icon::Warning, warn);
    let x = rect.left() + 30.0;
    p.text(pos2(x, cy - 8.0), Align2::LEFT_CENTER, head, font.clone(), pal.text);
    p.text(pos2(x, cy + 8.0), Align2::LEFT_CENTER, badge.place, theme::ui(11.0), pal.text);
    rect
}

/// How wide the whole text of the badge is, at most the largest width.
fn badge_want(p: &egui::Painter, badge: &Badge) -> f32 {
    let text = widgets::text_width(p, &format!("{} {}", badge.lead, badge.host), theme::semibold(12.0));
    (text + AROUND).min(*BADGE_WIDTH.end())
}

/// Whether the readouts, `readouts` wide, can stay in the header: not when the host would be shortened for them.
pub fn readouts_can_stay(p: &egui::Painter, badge: Option<&Badge>, left: f32, right: f32, readouts: f32, gap: f32, search: f32) -> bool {
    badge.is_none_or(|b| right - readouts - left - search - gap >= badge_want(p, b))
}

/// What of the badge is not its text: the icon and the margins.
const AROUND: f32 = 8.0 + 16.0 + 6.0 + 10.0;

/// The room for the badge between `left`, where the search may begin, and `right`, so that the search keeps
/// `search` with `gap` around it.
pub fn badge_room(left: f32, right: f32, gap: f32, search: f32) -> f32 {
    (right - left - search - gap).clamp(*BADGE_WIDTH.start(), *BADGE_WIDTH.end())
}

/// The badge with its hover and its click.
pub fn badge_response(ui: &egui::Ui, lang: Lang, rect: Rect, badge: &Badge) -> Response {
    let tip = crate::i18n::sentences(lang, badge.text(), tr!(lang, badge_hint));
    ui.interact(rect, ui.scope_id().with("hdr-assistant"), Sense::click()).on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
}
