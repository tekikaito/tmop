//! The panel in which a page asks the model, drawn in place of the page's list (rules 208 to 213). What it says is in
//! [`panel_words`], what it does in [`super::state`]. Every text of the PC and of the model is a plain label here: no
//! markup, no link, no command.

use super::panel_words as say_what;
use super::state::{AssistantUi, NotNow, Panel, Stage, Stopped};
use super::words::{self, Line, Tone};
use super::{color, say, warning};
use crate::assistant::answer::{Basis, Diagnosis, Explained};
use crate::assistant::ask::{About, Asks, Checked, Kind, Sent, Sheet, Span, Stop};
use crate::assistant::config::{Assistant, Effective};
use crate::assistant::request::SentFinding;
use crate::i18n::Lang;
use crate::mcp::pctext::make_visible;
use crate::pro::candidates::Level;
use crate::tools::{cleanup, findings};
use crate::tr;
use crate::ui::candidate_words;
use crate::ui::finding_words;
use crate::ui::findings_page::{detail_line, severity_label, severity_tone, tone_color};
use crate::ui::theme::{self, Palette};
use crate::ui::widgets::{self, Button, ButtonSize};
use eframe::egui::{self, vec2, Color32, FontId, RichText, Sense};

/// What the page has to do for its panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Nothing,
    /// Give the panel the list the page has now, for this time range.
    Ask(Span),
    /// Open Settings, Assistant.
    Settings,
    /// Show the finding with this rule and subject in the page's list.
    Finding(&'static str, String),
}

/// The words of the page's button now.
fn label(lang: Lang, u: &AssistantUi, kind: Kind) -> &'static str {
    let stage = u.panel(kind).map(|p| &p.stage);
    say_what::button(lang, kind, matches!(stage, Some(Stage::Asking { .. })), matches!(stage, Some(Stage::Answered { .. })))
}

/// Whether the pages have anything of the assistant: only while it is on (rule 208).
pub fn offered(settings: &Assistant) -> bool {
    matches!(settings.effective(), Effective::On(_))
}

/// The width of [`button`]; 0 while there is none.
pub fn button_width(p: &egui::Painter, lang: Lang, settings: &Assistant, u: &AssistantUi, kind: Kind) -> f32 {
    if !offered(settings) {
        return 0.0;
    }
    widgets::text_width(p, label(lang, u, kind), theme::semibold(13.0)) + 28.0
}

/// The button of a page that opens its panel. `ready`: the page has a list. While the assistant is off it draws nothing.
/// Returns whether a new panel is wanted; one that is there is shown again.
pub fn button(ui: &mut egui::Ui, pal: &Palette, lang: Lang, settings: &Assistant, u: &mut AssistantUi, kind: Kind, ready: Result<(), &str>) -> bool {
    if !offered(settings) {
        return false;
    }
    let there = u.panel(kind).is_some();
    let r = ui.add_enabled_ui(there || ready.is_ok(), |ui| Button::new(label(lang, u, kind)).size(ButtonSize::Compact).show(ui, pal)).inner;
    let clicked = r.clicked();
    match ready {
        Err(why) if !there => r.on_disabled_hover_text(why),
        _ => r.on_hover_text(tr!(lang, panel_button_warning)),
    };
    if clicked && there {
        u.show_panel(kind);
    }
    clicked && !there
}

fn text(ui: &mut egui::Ui, text: &str, font: FontId, color: Color32) {
    ui.label(RichText::new(text).font(font).color(color));
}

fn heading(ui: &mut egui::Ui, pal: &Palette, words: &str) {
    ui.add_space(8.0);
    text(ui, words, theme::semibold(13.0), pal.text);
    ui.add_space(4.0);
}

fn small(ui: &mut egui::Ui, pal: &Palette, label: &str) -> bool {
    Button::new(label).size(ButtonSize::Small).show(ui, pal).clicked()
}

/// A block of its own ground, on which the small labels stay easy to read.
fn block(ui: &mut egui::Ui, pal: &Palette, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(pal.control).stroke((1.0, pal.control_stroke)).corner_radius(6).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        add(ui);
    });
    ui.add_space(8.0);
}

/// Text of the model under its label.
fn models_words(ui: &mut egui::Ui, pal: &Palette, lang: Lang, words: &str) {
    text(ui, tr!(lang, panel_models_words_warning), theme::ui(11.0), pal.text_faint);
    text(ui, words, theme::ui(13.0), pal.text);
}

/// Draws the panel of `kind` over the whole of `ui`. `version`: which list the page has now, `None` while it is made again.
/// `offset`: seconds east of UTC. The row with the buttons is always in view; the rest scrolls.
#[allow(clippy::too_many_arguments)]
pub fn draw(ui: &mut egui::Ui, pal: &Palette, lang: Lang, settings: &Assistant, u: &mut AssistantUi, kind: Kind, version: Option<u64>, offset: i64) -> Act {
    if let Some(version) = version {
        u.page_has(kind, version);
    }
    let may = u.may_send(settings, kind, version);
    let Some(p) = u.panel_mut(kind) else { return Act::Nothing };
    let mut did = Did::default();
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.horizontal_wrapped(|ui| {
        text(ui, say_what::title(lang, kind), theme::semibold(15.0), pal.text);
        ui.add_space(12.0);
        buttons(ui, pal, lang, p, may.is_ok(), &mut did);
        did.close = small(ui, pal, tr!(lang, panel_back));
    });
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt(("assistant-panel", kind as u8)).auto_shrink([false, false]).show(ui, |ui| contents(ui, pal, lang, p, may, version, offset, &mut did));
    if did.send {
        u.send(settings, kind, version);
    }
    if did.cancel {
        u.cancel_panel(kind);
    }
    if did.close || matches!(did.act, Act::Finding(..)) {
        u.close_panel(kind);
    }
    did.act
}

/// What can be pressed in this stage.
fn buttons(ui: &mut egui::Ui, pal: &Palette, lang: Lang, p: &mut Panel, may_send: bool, did: &mut Did) {
    let what = match &p.stage {
        Stage::Opening { .. } | Stage::Preparing => return,
        Stage::Ready(sheet) => {
            if sheet.asks.is_err() {
                return;
            }
            did.send = ui.add_enabled_ui(may_send, |ui| Button::primary(tr!(lang, panel_send)).size(ButtonSize::Small).show(ui, pal).clicked()).inner;
            tr!(lang, panel_what_is_sent_question)
        }
        Stage::Asking { .. } => {
            let cancelling = p.cancelling();
            did.cancel = ui.add_enabled_ui(!cancelling, |ui| small(ui, pal, if cancelling { tr!(lang, cancelling) } else { tr!(lang, cancel) })).inner;
            tr!(lang, panel_what_was_sent_question)
        }
        Stage::Answered { .. } => {
            if small(ui, pal, tr!(lang, panel_ask_again)) {
                did.act = Act::Ask(p.span);
            }
            tr!(lang, panel_what_was_sent_question)
        }
        Stage::Stopped { sheet, why } => {
            if matches!(why, Stopped::Why(Stop::NotTested(_))) && small(ui, pal, tr!(lang, panel_open_settings)) {
                did.act = Act::Settings;
            }
            if small(ui, pal, tr!(lang, panel_prepare_again)) {
                did.act = Act::Ask(p.span);
            }
            if sheet.is_none() {
                return;
            }
            say_what::reach(true, why).1.show(lang)
        }
    };
    if small(ui, pal, what) {
        p.open = !p.open;
    }
}

/// What was pressed in one frame.
struct Did {
    send: bool,
    cancel: bool,
    close: bool,
    act: Act,
}

impl Default for Did {
    fn default() -> Self {
        Did { send: false, cancel: false, close: false, act: Act::Nothing }
    }
}

#[allow(clippy::too_many_arguments)]
fn contents(ui: &mut egui::Ui, pal: &Palette, lang: Lang, p: &Panel, may: Result<(), NotNow>, version: Option<u64>, offset: i64, did: &mut Did) {
    let plain = |text: String| Line { tone: Tone::Plain, text };
    let settings = &p.settings;
    match &p.stage {
        Stage::Opening { .. } | Stage::Preparing => say(ui, pal, &plain(tr!(lang, panel_preparing_warning).into())),
        Stage::Ready(sheet) => {
            if let Ok(asks) = &sheet.asks {
                place(ui, pal, lang, settings);
                say(ui, pal, &match may {
                    Ok(()) => plain(crate::i18n::in_a_row([tr!(lang, panel_nothing_sent_warning), say_what::patience(lang, settings).as_ref()])),
                    Err(why) => Line { tone: Tone::Warn, text: say_what::not_now(lang, why).into() },
                });
                preview(ui, pal, lang, asks, p.open);
            }
            before(ui, pal, lang, settings, sheet, offset, did);
        }
        Stage::Asking { sheet, since } => {
            place(ui, pal, lang, settings);
            text(ui, &tr!(lang, panel_waiting, model = make_visible(&settings.model), time = say_what::elapsed(lang, since.elapsed())), theme::ui(13.0), pal.text);
            say(ui, pal, &plain(crate::i18n::in_a_row([say_what::patience(lang, settings).as_ref(), tr!(lang, panel_may_leave)])));
            sheet.asks.iter().for_each(|a| preview(ui, pal, lang, a, p.open));
        }
        Stage::Answered { sheet, checked, took } => {
            warning(ui, pal, &crate::i18n::in_a_row([tr!(lang, panel_from_a_model_warning), say_what::changed_nothing(lang, p.kind)]));
            say(ui, pal, &plain(say_what::from(lang, settings, &sheet.about, *took)));
            if version.is_some_and(|v| !p.is_of(v)) {
                say(ui, pal, &say_what::older(lang, p.kind));
            }
            let Ok(asks) = &sheet.asks else { return };
            if let Some(line) = say_what::not_shown(lang, checked) {
                say(ui, pal, &line);
            }
            preview(ui, pal, lang, asks, p.open);
            match (&sheet.about, &**checked) {
                (About::Cleanup(l), Checked::Cleanup(e)) => explained(ui, pal, lang, l, &asks.sent, e, &sheet.about),
                (About::Findings(l, _), Checked::Findings(d)) => diagnosis(ui, pal, lang, l, d, &sheet.about, offset, did),
                _ => {}
            }
        }
        Stage::Stopped { sheet, why } => {
            for line in say_what::stopped(lang, settings, sheet.as_deref(), why) {
                say(ui, pal, &line);
            }
            if let Some(sheet) = sheet {
                sheet.asks.iter().for_each(|a| preview(ui, pal, lang, a, p.open));
                // What TMOP could not read is not forgotten because the model gave nothing.
                gaps(ui, pal, lang, &sheet.about);
            }
        }
    }
}

/// Where it goes.
fn place(ui: &mut egui::Ui, pal: &Palette, lang: Lang, settings: &Assistant) {
    if let Some(badge) = words::badge(lang, settings) {
        warning(ui, pal, &format!("{}.", badge.text()));
    }
    if let Some(line) = say_what::here(lang, settings) {
        say(ui, pal, &line);
    }
}

fn gaps(ui: &mut egui::Ui, pal: &Palette, lang: Lang, about: &About) {
    for line in say_what::gaps(lang, about) {
        say(ui, pal, &line);
    }
}

/// All that is said before anything is sent (rule 208).
fn before(ui: &mut egui::Ui, pal: &Palette, lang: Lang, settings: &Assistant, sheet: &Sheet, offset: i64, did: &mut Did) {
    let plain = |text: String| Line { tone: Tone::Plain, text };
    if let About::Findings(l, span) = &sheet.about {
        let labels = say_what::SPANS.map(|(_, label)| label.show(lang));
        let active = say_what::SPANS.iter().position(|(s, _)| s == span).unwrap_or(0);
        if let Some(i) = widgets::segmented(ui, &labels, active, pal, false) {
            did.act = Act::Ask(say_what::SPANS[i].0);
        }
        ui.add_space(6.0);
        say(ui, pal, &plain(say_what::range(lang, *span, l.read_at, offset)));
    }
    let asks = match &sheet.asks {
        Ok(asks) => asks,
        Err(why) => {
            say(ui, pal, &say_what::no_request(lang, &sheet.about, *why));
            return gaps(ui, pal, lang, &sheet.about);
        }
    };
    text(ui, &say_what::model(lang, settings), theme::ui(13.0), pal.text);
    ui.add_space(4.0);
    say(ui, pal, &plain(say_what::privacy(lang, sheet.about.privacy())));
    for line in say_what::counts(lang, &sheet.about, asks) {
        say(ui, pal, &line);
    }
    gaps(ui, pal, lang, &sheet.about);
    match say_what::key(lang, asks) {
        Some((true, words)) => warning(ui, pal, words),
        Some((false, words)) => say(ui, pal, &plain(words.into())),
        None => {}
    }
    if let Some(line) = say_what::thinks(lang, settings) {
        say(ui, pal, &line);
    }
    ui.add_space(4.0);
}

/// The request, byte for byte, and a button to copy it.
fn preview(ui: &mut egui::Ui, pal: &Palette, lang: Lang, asks: &Asks, open: bool) {
    if !open {
        return;
    }
    block(ui, pal, |ui| {
        let all = format!("{}\n{}", asks.head, asks.body);
        if small(ui, pal, tr!(lang, copy)) {
            ui.ctx().copy_text(all.clone());
        }
        egui::ScrollArea::vertical().id_salt("assistant-preview").max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
            text(ui, &all, theme::mono(11.0), pal.text_dim);
        });
    });
}

fn level_color(pal: &Palette, level: Level) -> Color32 {
    let st = theme::status(pal);
    match level {
        Level::SafeToRemove => st.ok,
        Level::CheckFirst => st.yellow,
        Level::YourDecision => st.info,
    }
}

fn explained(ui: &mut egui::Ui, pal: &Palette, lang: Lang, l: &cleanup::Listed, sent: &Sent, e: &Explained, about: &About) {
    text(ui, &say_what::own_summary(lang, l, sent), theme::ui(13.0), pal.text);
    ui.add_space(4.0);
    gaps(ui, pal, lang, about);
    if let Some(line) = say_what::not_explained(lang, e) {
        say(ui, pal, &line);
    }
    for i in &e.items {
        let Some(row) = l.rows.get(i.index) else { continue };
        block(ui, pal, |ui| {
            text(ui, &make_visible(&row.path), theme::mono(12.0), pal.text);
            text(ui, &format!("TMOP: {}", candidate_words::level(lang, row.level)), theme::semibold(12.0), level_color(pal, row.level));
            text(ui, &say_what::own_facts(lang, row), theme::ui(12.0), pal.text_dim);
            let line = say_what::suggestion(lang, i);
            text(ui, &line.text, theme::ui(12.0), color(pal, line.tone));
            match &i.explanation {
                Some(words) => models_words(ui, pal, lang, words.text()),
                None => text(ui, say_what::no_explanation(lang, i), theme::ui(12.0), pal.text_faint),
            }
        });
    }
}

/// TMOP's own findings behind a statement. A click shows one in the page's list.
fn evidence(ui: &mut egui::Ui, pal: &Palette, lang: Lang, l: &findings::Listed, all: &[SentFinding], offset: i64, did: &mut Did) {
    text(ui, tr!(lang, panel_recorded), theme::ui(11.0), pal.text_faint);
    for f in all.iter().filter_map(|s| say_what::own_finding(l, s)) {
        let words = format!("{}: {}", severity_label(lang, f.severity), make_visible(&finding_words::text(lang, f)));
        let r = ui.add(egui::Label::new(RichText::new(words).font(theme::ui(12.0)).color(tone_color(pal, severity_tone(f.severity)))).sense(Sense::click()));
        if r.on_hover_text(tr!(lang, panel_show_finding)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            did.act = Act::Finding(f.rule, f.subject.clone());
        }
        text(ui, &make_visible(&detail_line(lang, f, offset)), theme::mono(11.0), pal.text_faint);
    }
}

#[allow(clippy::too_many_arguments)]
fn diagnosis(ui: &mut egui::Ui, pal: &Palette, lang: Lang, l: &findings::Listed, d: &Diagnosis, about: &About, offset: i64, did: &mut Did) {
    gaps(ui, pal, lang, about);
    heading(ui, pal, tr!(lang, panel_can_mean));
    if let Some(line) = say_what::no_statement(lang, d) {
        say(ui, pal, &line);
    }
    for s in &d.statements {
        block(ui, pal, |ui| {
            models_words(ui, pal, lang, &s.text);
            text(ui, say_what::confidence(lang, s.confidence), theme::ui(12.0), pal.text_dim);
            evidence(ui, pal, lang, l, &s.evidence, offset, did);
        });
    }
    if !d.next_steps.is_empty() {
        heading(ui, pal, tr!(lang, panel_can_do));
    }
    for s in &d.next_steps {
        block(ui, pal, |ui| {
            models_words(ui, pal, lang, &s.text);
            match &s.basis {
                Basis::Findings(all) => evidence(ui, pal, lang, l, all, offset, did),
                Basis::GeneralAdvice => text(ui, tr!(lang, panel_general_warning), theme::ui(12.0), theme::status(pal).warn),
            }
        });
    }
    if !d.model_says_not_measured.is_empty() {
        heading(ui, pal, tr!(lang, panel_not_measured));
        block(ui, pal, |ui| {
            for w in &d.model_says_not_measured {
                models_words(ui, pal, lang, w.text());
            }
        });
    }
    ui.allocate_space(vec2(0.0, 4.0));
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
