//! The panel in which a page asks the model, drawn in place of the page's list (rules 208 to 213). What it says is in
//! [`panel_words`], what it does in [`super::state`]. Every text of the PC and of the model is a plain label here: no
//! markup, no link, no command.

use super::panel_words as say_what;
use super::state::{AssistantUi, Panel, Stage, Stopped};
use super::words::{self, Line, Tone};
use super::{color, say, warning};
use crate::assistant::answer::{Basis, Diagnosis, Explained};
use crate::assistant::ask::{About, Asks, Checked, Kind, Sent, Sheet, Span, Stop};
use crate::assistant::config::{Assistant, Effective};
use crate::assistant::request::SentFinding;
use crate::mcp::pctext::make_visible;
use crate::pro::candidates::Level;
use crate::tools::{cleanup, findings};
use crate::ui::findings_page::{detail_line, severity_tone, tone_color};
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
fn label(u: &AssistantUi, kind: Kind) -> &'static str {
    let stage = u.panel(kind).map(|p| &p.stage);
    say_what::button(kind, matches!(stage, Some(Stage::Asking { .. })), matches!(stage, Some(Stage::Answered { .. })))
}

/// Whether the pages have anything of the assistant: only while it is on (rule 208).
pub fn offered(settings: &Assistant) -> bool {
    matches!(settings.effective(), Effective::On(_))
}

/// The width of [`button`]; 0 while there is none.
pub fn button_width(p: &egui::Painter, settings: &Assistant, u: &AssistantUi, kind: Kind) -> f32 {
    if !offered(settings) {
        return 0.0;
    }
    widgets::text_width(p, label(u, kind), theme::semibold(13.0)) + 28.0
}

/// The button of a page that opens its panel. `ready`: the page has a list. While the assistant is off it draws nothing.
/// Returns whether a new panel is wanted; one that is there is shown again.
pub fn button(ui: &mut egui::Ui, pal: &Palette, settings: &Assistant, u: &mut AssistantUi, kind: Kind, ready: Result<(), &str>) -> bool {
    if !offered(settings) {
        return false;
    }
    let there = u.panel(kind).is_some();
    let r = ui.add_enabled_ui(there || ready.is_ok(), |ui| Button::new(label(u, kind)).size(ButtonSize::Compact).show(ui, pal)).inner;
    let clicked = r.clicked();
    match ready {
        Err(why) if !there => r.on_disabled_hover_text(why),
        _ => r.on_hover_text(say_what::BUTTON_TIP),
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
fn models_words(ui: &mut egui::Ui, pal: &Palette, words: &str) {
    text(ui, &format!("{}:", say_what::LABEL), theme::ui(11.0), pal.text_faint);
    text(ui, words, theme::ui(13.0), pal.text);
}

/// Draws the panel of `kind` over the whole of `ui`. `version`: which list the page has now, `None` while it is made again.
/// `offset`: seconds east of UTC. The row with the buttons is always in view; the rest scrolls.
pub fn draw(ui: &mut egui::Ui, pal: &Palette, settings: &Assistant, u: &mut AssistantUi, kind: Kind, version: Option<u64>, offset: i64) -> Act {
    if let Some(version) = version {
        u.page_has(kind, version);
    }
    let may = u.may_send(settings, kind, version);
    let Some(p) = u.panel_mut(kind) else { return Act::Nothing };
    let mut did = Did::default();
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.horizontal_wrapped(|ui| {
        text(ui, say_what::title(kind), theme::semibold(15.0), pal.text);
        ui.add_space(12.0);
        buttons(ui, pal, p, may.is_ok(), &mut did);
        did.close = small(ui, pal, "Back to the list");
    });
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt(("assistant-panel", kind as u8)).auto_shrink([false, false]).show(ui, |ui| contents(ui, pal, p, may, version, offset, &mut did));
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
fn buttons(ui: &mut egui::Ui, pal: &Palette, p: &mut Panel, may_send: bool, did: &mut Did) {
    let what = match &p.stage {
        Stage::Opening { .. } | Stage::Preparing => return,
        Stage::Ready(sheet) => {
            if sheet.asks.is_err() {
                return;
            }
            did.send = ui.add_enabled_ui(may_send, |ui| Button::primary("Send").size(ButtonSize::Small).show(ui, pal).clicked()).inner;
            say_what::WHAT_IS_SENT
        }
        Stage::Asking { .. } => {
            let cancelling = p.cancelling();
            did.cancel = ui.add_enabled_ui(!cancelling, |ui| small(ui, pal, if cancelling { "Cancelling\u{2026}" } else { "Cancel" })).inner;
            say_what::WHAT_WAS_SENT
        }
        Stage::Answered { .. } => {
            if small(ui, pal, "Ask again") {
                did.act = Act::Ask(p.span);
            }
            say_what::WHAT_WAS_SENT
        }
        Stage::Stopped { sheet, why } => {
            if matches!(why, Stopped::Why(Stop::NotTested(_))) && small(ui, pal, "Open the settings") {
                did.act = Act::Settings;
            }
            if small(ui, pal, "Prepare again") {
                did.act = Act::Ask(p.span);
            }
            if sheet.is_none() {
                return;
            }
            say_what::reach(true, why).1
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

fn contents(ui: &mut egui::Ui, pal: &Palette, p: &Panel, may: Result<(), String>, version: Option<u64>, offset: i64, did: &mut Did) {
    let plain = |text: String| Line { tone: Tone::Plain, text };
    let settings = &p.settings;
    match &p.stage {
        Stage::Opening { .. } | Stage::Preparing => say(ui, pal, &plain(say_what::PREPARING.into())),
        Stage::Ready(sheet) => {
            if let Ok(asks) = &sheet.asks {
                place(ui, pal, settings);
                let ready = may.is_ok();
                say(ui, pal, &Line { tone: if ready { Tone::Plain } else { Tone::Warn }, text: may.err().unwrap_or_else(|| format!("{} {}", say_what::NOTHING_SENT, say_what::patience(settings))) });
                preview(ui, pal, asks, p.open);
            }
            before(ui, pal, settings, sheet, offset, did);
        }
        Stage::Asking { sheet, since } => {
            place(ui, pal, settings);
            text(ui, &format!("Waiting for the answer of {}: {}", make_visible(&settings.model), say_what::elapsed(since.elapsed())), theme::ui(13.0), pal.text);
            say(ui, pal, &plain(format!("{} You can leave this page meanwhile.", say_what::patience(settings))));
            sheet.asks.iter().for_each(|a| preview(ui, pal, a, p.open));
        }
        Stage::Answered { sheet, checked, took } => {
            warning(ui, pal, &format!("{} {}", say_what::FROM_A_MODEL, say_what::changed_nothing(p.kind)));
            say(ui, pal, &plain(say_what::from(settings, &sheet.about, *took)));
            if version.is_some_and(|v| !p.is_of(v)) {
                say(ui, pal, &say_what::older(p.kind));
            }
            let Ok(asks) = &sheet.asks else { return };
            if let Some(line) = say_what::not_shown(checked) {
                say(ui, pal, &line);
            }
            preview(ui, pal, asks, p.open);
            match (&sheet.about, &**checked) {
                (About::Cleanup(l), Checked::Cleanup(e)) => explained(ui, pal, l, &asks.sent, e, &sheet.about),
                (About::Findings(l, _), Checked::Findings(d)) => diagnosis(ui, pal, l, d, &sheet.about, offset, did),
                _ => {}
            }
        }
        Stage::Stopped { sheet, why } => {
            for line in say_what::stopped(settings, sheet.as_deref(), why) {
                say(ui, pal, &line);
            }
            if let Some(sheet) = sheet {
                sheet.asks.iter().for_each(|a| preview(ui, pal, a, p.open));
                // What TMOP could not read is not forgotten because the model gave nothing.
                gaps(ui, pal, &sheet.about);
            }
        }
    }
}

/// Where it goes.
fn place(ui: &mut egui::Ui, pal: &Palette, settings: &Assistant) {
    if let Some(badge) = words::badge(crate::i18n::NOT_YET, settings) {
        warning(ui, pal, &format!("{}.", badge.text()));
    }
    if let Some(line) = say_what::here(settings) {
        say(ui, pal, &line);
    }
}

fn gaps(ui: &mut egui::Ui, pal: &Palette, about: &About) {
    for line in say_what::gaps(about) {
        say(ui, pal, &line);
    }
}

/// All that is said before anything is sent (rule 208).
fn before(ui: &mut egui::Ui, pal: &Palette, settings: &Assistant, sheet: &Sheet, offset: i64, did: &mut Did) {
    let plain = |text: String| Line { tone: Tone::Plain, text };
    if let About::Findings(l, span) = &sheet.about {
        let labels = say_what::SPANS.map(|(_, label)| label);
        let active = say_what::SPANS.iter().position(|(s, _)| s == span).unwrap_or(0);
        if let Some(i) = widgets::segmented(ui, &labels, active, pal, false) {
            did.act = Act::Ask(say_what::SPANS[i].0);
        }
        ui.add_space(6.0);
        say(ui, pal, &plain(say_what::range(*span, l.read_at, offset)));
    }
    let asks = match &sheet.asks {
        Ok(asks) => asks,
        Err(why) => {
            say(ui, pal, &say_what::no_request(&sheet.about, *why));
            return gaps(ui, pal, &sheet.about);
        }
    };
    text(ui, &say_what::model(settings), theme::ui(13.0), pal.text);
    ui.add_space(4.0);
    say(ui, pal, &plain(say_what::privacy(sheet.about.privacy())));
    for line in say_what::counts(&sheet.about, asks) {
        say(ui, pal, &line);
    }
    gaps(ui, pal, &sheet.about);
    match say_what::key(asks) {
        Some((true, words)) => warning(ui, pal, &words),
        Some((false, words)) => say(ui, pal, &plain(words)),
        None => {}
    }
    if let Some(line) = say_what::thinks(settings) {
        say(ui, pal, &line);
    }
    ui.add_space(4.0);
}

/// The request, byte for byte, and a button to copy it.
fn preview(ui: &mut egui::Ui, pal: &Palette, asks: &Asks, open: bool) {
    if !open {
        return;
    }
    block(ui, pal, |ui| {
        let all = format!("{}\n{}", asks.head, asks.body);
        if small(ui, pal, "Copy") {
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

fn explained(ui: &mut egui::Ui, pal: &Palette, l: &cleanup::Listed, sent: &Sent, e: &Explained, about: &About) {
    text(ui, &say_what::own_summary(l, sent), theme::ui(13.0), pal.text);
    ui.add_space(4.0);
    gaps(ui, pal, about);
    if let Some(line) = say_what::not_explained(e) {
        say(ui, pal, &line);
    }
    for i in &e.items {
        let Some(row) = l.rows.get(i.index) else { continue };
        block(ui, pal, |ui| {
            text(ui, &make_visible(&row.path), theme::mono(12.0), pal.text);
            text(ui, &format!("TMOP: {}", row.level.label()), theme::semibold(12.0), level_color(pal, row.level));
            text(ui, &say_what::own_facts(row), theme::ui(12.0), pal.text_dim);
            let line = say_what::suggestion(i);
            text(ui, &line.text, theme::ui(12.0), color(pal, line.tone));
            match &i.explanation {
                Some(words) => models_words(ui, pal, words.text()),
                None => text(ui, say_what::no_explanation(i), theme::ui(12.0), pal.text_faint),
            }
        });
    }
}

/// TMOP's own findings behind a statement. A click shows one in the page's list.
fn evidence(ui: &mut egui::Ui, pal: &Palette, l: &findings::Listed, all: &[SentFinding], offset: i64, did: &mut Did) {
    text(ui, "TMOP recorded:", theme::ui(11.0), pal.text_faint);
    for f in all.iter().filter_map(|s| say_what::own_finding(l, s)) {
        let words = format!("{}: {}", f.severity.label(), make_visible(&f.text));
        let r = ui.add(egui::Label::new(RichText::new(words).font(theme::ui(12.0)).color(tone_color(pal, severity_tone(f.severity)))).sense(Sense::click()));
        if r.on_hover_text("Show it in the list").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            did.act = Act::Finding(f.rule, f.subject.clone());
        }
        text(ui, &make_visible(&detail_line(crate::i18n::NOT_YET, f, offset)), theme::mono(11.0), pal.text_faint);
    }
}

fn diagnosis(ui: &mut egui::Ui, pal: &Palette, l: &findings::Listed, d: &Diagnosis, about: &About, offset: i64, did: &mut Did) {
    gaps(ui, pal, about);
    heading(ui, pal, "What the findings can mean");
    if let Some(line) = say_what::no_statement(d) {
        say(ui, pal, &line);
    }
    for s in &d.statements {
        block(ui, pal, |ui| {
            models_words(ui, pal, &s.text);
            text(ui, say_what::confidence(s.confidence), theme::ui(12.0), pal.text_dim);
            evidence(ui, pal, l, &s.evidence, offset, did);
        });
    }
    if !d.next_steps.is_empty() {
        heading(ui, pal, "What you can do next");
    }
    for s in &d.next_steps {
        block(ui, pal, |ui| {
            models_words(ui, pal, &s.text);
            match &s.basis {
                Basis::Findings(all) => evidence(ui, pal, l, all, offset, did),
                Basis::GeneralAdvice => text(ui, &format!("{}.", Basis::GENERAL), theme::ui(12.0), theme::status(pal).warn),
            }
        });
    }
    if !d.model_says_not_measured.is_empty() {
        heading(ui, pal, say_what::NOT_MEASURED);
        block(ui, pal, |ui| {
            for w in &d.model_says_not_measured {
                models_words(ui, pal, w.text());
            }
        });
    }
    ui.allocate_space(vec2(0.0, 4.0));
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
