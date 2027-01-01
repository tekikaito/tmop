//! Opening TMOP in place of Windows Task Manager: the Settings section, the warning banner for a
//! registration that points at a deleted copy, the confirmation dialog, and Task Manager
//! launches handed over by later copies. The registry work is in [`crate::taskmgr`].

use crate::{tr, tr_pieces};
use crate::i18n::Lang;
use super::kit::{self, DialogButton};
use super::settings_page::{note, toggle_row_hint};
use super::theme::{self, Palette};
use super::widgets::{self, Button, ButtonSize, Icon};
use super::App;
use crate::pro::Loader;
use crate::taskmgr::{self, AdminFlag, ChangeError, OpenError, Risk, State};
use eframe::egui::{self, RichText};
use std::time::{Duration, Instant};

pub struct ReplaceUi {
    /// Last state read from the registry.
    pub state: State,
    /// "Run as administrator" compatibility setting of the registered TMOP.exe, which keeps
    /// Windows from starting it in place of Task Manager.
    admin_flag: Option<AdminFlag>,
    read_at: Instant,
    /// An elevated change in progress; its result is the status message.
    job: Loader<String>,
    /// Text of the "turn on" confirmation while it is open.
    confirm: Option<String>,
    banner_dismissed: bool,
    /// TMOP turned the replacement on in this session (and it was in place then).
    turned_on: bool,
    /// The running job is a change of the replacement (`pending_on`: to on), not another task.
    pending_change: bool,
    pending_on: bool,
    /// Task Manager launches handed over by later copies.
    inbox: Option<taskmgr::Inbox>,
}

impl ReplaceUi {
    /// Whether this TMOP has the hand-off pipe, so later starts reach it: it is the primary
    /// copy (see [`crate::tray::owns_tray`]).
    pub fn listening(&self) -> bool {
        self.inbox.is_some()
    }

    /// Reads the state; with `listen`, also takes over later Task Manager launches and starts
    /// (for `claim_for`, see [`taskmgr::listen`]).
    pub fn new(ctx: &egui::Context, listen: bool, claim_for: Duration) -> Self {
        let inbox = if listen {
            let ctx = ctx.clone();
            taskmgr::listen(move || ctx.request_repaint(), claim_for)
        } else {
            None
        };
        Self { state: taskmgr::state(), admin_flag: taskmgr::admin_flag(), read_at: Instant::now(), job: Loader::default(), confirm: None, banner_dismissed: false, turned_on: false, pending_change: false, pending_on: false, inbox }
    }

    fn refresh(&mut self) {
        self.state = taskmgr::state();
        self.admin_flag = taskmgr::admin_flag();
        self.read_at = Instant::now();
    }

    fn start(&mut self, lang: Lang, on: bool) {
        // Decided when the result comes in (see `replace_poll`).
        self.turned_on = false;
        self.pending_on = on;
        self.pending_change = true;
        self.job.start(move || {
            taskmgr::set(on)
                .map(|()| if on { tr!(lang, taskmgr_replaced).to_string() } else { tr!(lang, taskmgr_restored).to_string() })
                .map_err(|e| tr!(lang, taskmgr_not_changed, error = change_error(lang, &e)))
        });
    }

    /// The latest launch handed over by a later copy: a page id, empty for "just come to the
    /// front", or [`crate::tray::ALREADY_RUNNING`]. Handled in `App::window_logic`, which runs
    /// while the window is hidden too.
    pub fn take_request(&self) -> Option<String> {
        self.inbox.as_ref().and_then(|i| i.take())
    }

    fn start_clear_admin_flag(&mut self, lang: Lang) {
        self.job.start(move || {
            taskmgr::clear_admin_flag()
                .map(|()| tr!(lang, admin_flag_removed).to_string())
                .map_err(|e| tr!(lang, admin_flag_not_removed, error = change_error(lang, &e)))
        });
    }
}

fn change_error(lang: Lang, e: &ChangeError) -> String {
    match e {
        ChangeError::Blocked => tr!(lang, taskmgr_blocked).into(),
        ChangeError::NotOurs => tr!(lang, taskmgr_not_ours).into(),
        ChangeError::NoPermission => tr!(lang, no_permission).into(),
        ChangeError::System(e) => e.clone(),
    }
}

/// Why the real Task Manager was not opened.
fn open_error(lang: Lang, e: &OpenError) -> String {
    match e {
        OpenError::NotElevated(e) => change_error(lang, e),
        OpenError::NotStarted(e) => tr!(lang, taskmgr_not_started, error = e.as_str()),
    }
}

/// Why this copy is a poor one to register.
fn risk_text(lang: Lang, risk: Risk) -> &'static str {
    match risk {
        Risk::Downloads => tr!(lang, taskmgr_risk_downloads),
        Risk::Temporary => tr!(lang, taskmgr_risk_temporary),
        Risk::Removable => tr!(lang, taskmgr_risk_removable),
    }
}

/// The text of a banner with the buttons called `names` behind it, or below it where the line has no room for them.
fn banner_row(ui: &mut egui::Ui, pal: &Palette, text: &str, names: &[&str], buttons: impl FnOnce(&mut egui::Ui)) {
    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
    let buttons_w: f32 = names.iter().map(|n| widgets::text_width(ui.painter(), n, theme::semibold(13.0)) + 32.0).sum();
    let beside = widgets::text_width(ui.painter(), text, theme::ui(13.0)) + buttons_w <= ui.available_width();
    let label = RichText::new(text).font(theme::ui(13.0)).color(pal.text);
    if beside {
        ui.horizontal(|ui| {
            ui.label(label);
            buttons(ui);
        });
    } else {
        ui.label(label);
        ui.horizontal(buttons);
    }
}

impl App {
    /// Per-frame work: finished changes. Handed-over launches are read in `App::window_logic`.
    pub fn replace_poll(&mut self, ctx: &egui::Context) {
        if !self.caps.taskmgr_replace {
            return;
        }
        if self.replace.job.poll() {
            if self.replace.pending_change {
                self.replace.turned_on = self.replace.pending_on && matches!(self.replace.job.get(), Some(Ok(_)));
                self.replace.pending_change = false;
            }
            self.status = match self.replace.job.get() {
                Some(Ok(m)) | Some(Err(m)) => m.clone(),
                None => String::new(),
            };
            self.replace.refresh();
        }
        if self.replace.job.is_loading() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// "Open Windows Task Manager" for the overflow menu, while a TMOP copy replaces it. True
    /// when it was clicked.
    pub fn replace_menu_item(&mut self, ui: &mut egui::Ui) -> bool {
        if !self.caps.taskmgr_replace || !self.replace.state.is_tmop() {
            return false;
        }
        let lang = self.lang();
        let busy = self.replace.job.is_loading();
        let clicked = ui.add_enabled_ui(!busy, |ui| super::kit::menu_item(ui, tr!(self.lang(), menu_windows_task_manager), None, false)).inner;
        if clicked {
            // Off the UI thread: Task Manager may need an elevated start, which waits for UAC.
            self.replace.job.start(move || taskmgr::open_real().map(|()| String::new()).map_err(|e| open_error(lang, &e)));
        }
        ui.separator();
        clicked
    }

    /// Banner shown when Task Manager launches cannot open TMOP: the registered TMOP.exe no
    /// longer exists, or Windows is told to run it as administrator.
    pub fn replace_banner(&mut self, root: &mut egui::Ui, pal: &Palette) {
        if self.replace.banner_dismissed || !self.caps.taskmgr_replace {
            return;
        }
        if let State::OtherTmop { path, exists: false } = &self.replace.state {
            let text = tr!(self.lang(), taskmgr_gone, path = path.display().to_string());
            self.missing_exe_banner(root, pal, text);
        } else if self.replace.admin_flag.is_some() {
            self.admin_flag_banner(root, pal);
        }
    }

    fn banner_frame(pal: &Palette) -> egui::Frame {
        let warn = theme::status(pal).warn;
        widgets::stroke_outside(egui::Frame::new().fill(theme::mix(pal.body, warn, 0.12)).stroke(egui::Stroke::new(1.0_f32, theme::with_alpha(warn, 0.3))).inner_margin(egui::Margin::symmetric(16, 8)))
    }

    fn admin_flag_banner(&mut self, root: &mut egui::Ui, pal: &Palette) {
        let lang = self.lang();
        let busy = self.replace.job.is_loading();
        let (mut fix, mut dismiss) = (false, false);
        egui::Panel::top("taskmgr-banner").resizable(false).frame(Self::banner_frame(pal)).show_separator_line(false).show(root, |ui| {
            banner_row(ui, pal, tr!(lang, admin_flag_set), &[tr!(lang, fix_it), tr!(lang, dismiss)], |ui| {
                ui.add_enabled_ui(!busy, |ui| fix = Button::new(tr!(lang, fix_it)).size(ButtonSize::Small).show(ui, pal).clicked());
                dismiss = Button::ghost(tr!(lang, dismiss)).size(ButtonSize::Small).show(ui, pal).clicked();
            });
        });
        if fix {
            self.replace.start_clear_admin_flag(lang);
        }
        if dismiss {
            self.replace.banner_dismissed = true;
        }
    }

    fn missing_exe_banner(&mut self, root: &mut egui::Ui, pal: &Palette, text: String) {
        let lang = self.lang();
        let frame = Self::banner_frame(pal);
        let busy = self.replace.job.is_loading();
        let (mut repoint, mut restore, mut dismiss) = (false, false, false);
        egui::Panel::top("taskmgr-banner").resizable(false).frame(frame).show_separator_line(false).show(root, |ui| {
            banner_row(ui, pal, &text, &[tr!(lang, taskmgr_use_this_copy), tr!(lang, taskmgr_restore), tr!(lang, dismiss)], |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    repoint = Button::new(tr!(lang, taskmgr_use_this_copy)).size(ButtonSize::Small).show(ui, pal).clicked();
                    restore = Button::new(tr!(lang, taskmgr_restore)).size(ButtonSize::Small).show(ui, pal).clicked();
                });
                dismiss = Button::ghost(tr!(lang, dismiss)).size(ButtonSize::Small).show(ui, pal).clicked();
            });
        });
        if repoint || restore {
            self.replace.start(lang, repoint);
        }
        if dismiss {
            self.replace.banner_dismissed = true;
        }
    }

    /// The Settings section.
    pub fn replace_section(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        if self.replace.read_at.elapsed() > Duration::from_secs(2) && !self.replace.job.is_loading() {
            self.replace.refresh();
        }
        let busy = self.replace.job.is_loading();
        let mut on = self.replace.state == State::Ours;
        let lang = self.lang();
        let explain = tr!(lang, taskmgr_replace_hint);
        let changed = ui.add_enabled_ui(!busy, |ui| toggle_row_hint(ui, pal, &mut on, tr!(lang, taskmgr_replace), explain)).inner;
        if changed {
            if on {
                self.replace.confirm = Some(self.confirm_text());
            } else {
                self.replace.start(lang, false);
            }
        }
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        if busy {
            note(ui, pal, tr!(lang, waiting_for_permission));
        }
        match &self.replace.state {
            State::Default if taskmgr::reverted(self.replace.turned_on, &self.replace.state) => note(ui, pal, tr!(lang, taskmgr_blocked)),
            State::Default | State::Ours => {}
            State::OtherTmop { path, exists: true } => note(ui, pal, &tr!(lang, taskmgr_other_copy, path = path.display().to_string())),
            State::OtherTmop { path, exists: false } => note(ui, pal, &tr!(lang, taskmgr_other_gone, path = path.display().to_string())),
            State::Foreign(v) => note(ui, pal, &tr!(lang, taskmgr_foreign, command = v.to_string())),
        }
        if self.replace.admin_flag.is_some() {
            note(ui, pal, tr!(lang, admin_flag_set));
            let mut fix = false;
            ui.add_space(4.0);
            ui.add_enabled_ui(!busy, |ui| fix = Button::new(tr!(lang, admin_flag_remove)).size(ButtonSize::Medium).show(ui, pal).clicked());
            if fix {
                self.replace.start_clear_admin_flag(lang);
            }
        }
        if matches!(self.replace.state, State::OtherTmop { .. }) {
            let mut restore = false;
            ui.add_space(4.0);
            ui.add_enabled_ui(!busy, |ui| restore = Button::new(tr!(lang, taskmgr_restore)).size(ButtonSize::Medium).show(ui, pal).clicked());
            if restore {
                self.replace.start(lang, false);
            }
        }
        ui.add_space(8.0);
    }

    fn confirm_text(&self) -> String {
        let lang = self.lang();
        let exe = taskmgr::this_exe().display().to_string();
        let mut t = String::from(
            tr!(lang, taskmgr_confirm),
        );
        t.push_str(&format!("\n\n{}", tr!(lang, taskmgr_confirm_copy, path = exe)));
        if taskmgr::this_exe_runs_as_admin() {
            t.push_str("\n\n");
            t.push_str(tr!(lang, taskmgr_confirm_admin));
        }
        if let Some(w) = taskmgr::risk() {
            t.push_str(&format!("\n\n{}", risk_text(lang, w)));
        }
        match &self.replace.state {
            State::Foreign(v) => t.push_str(&format!("\n\n{}", tr!(lang, taskmgr_confirm_foreign, command = v.as_str()))),
            State::OtherTmop { path, .. } => t.push_str(&format!("\n\n{}", tr!(lang, taskmgr_confirm_other, path = path.display().to_string()))),
            _ => {}
        }
        t
    }

    /// Shows the replacement as `state` and `admin_flag` have it, with the question before turning it on if `ask`; the tests
    /// draw it. Nothing of the system changes.
    #[doc(hidden)]
    pub fn show_replacement(&mut self, state: State, admin_flag: Option<AdminFlag>, ask: bool) {
        (self.replace.state, self.replace.admin_flag, self.replace.read_at, self.replace.banner_dismissed) = (state, admin_flag, Instant::now(), false);
        self.replace.confirm = ask.then(|| self.confirm_text());
    }

    pub fn replace_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(text) = self.replace.confirm.clone() else { return };
        let lang = self.lang();
        // The first paragraph is the question's body; the rest (what is registered, warnings) goes below it.
        let (lead, rest) = text.split_once("\n\n").unwrap_or((text.as_str(), ""));
        let warn = theme::status(pal).warn;
        let answer = kit::dialog(ctx, "replace-taskmgr", |ui| {
            kit::dialog_header(ui, pal, Some((Icon::Alert, warn)), &tr_pieces!(lang, taskmgr_replace_question), lead);
            for paragraph in rest.split("\n\n").filter(|p| !p.is_empty()) {
                ui.add_space(8.0);
                ui.label(RichText::new(paragraph).font(theme::ui(13.0)).color(pal.text_dim));
            }
            ui.add_space(12.0);
            kit::dialog_buttons(ui, pal, &[DialogButton::Ghost(tr!(lang, cancel)), DialogButton::Primary(tr!(lang, continue_))])
        })
        .flatten()
        .map(|i| i == 1)
        // Esc is Cancel.
        .or_else(|| super::processes::key_once(ctx, egui::Key::Escape).then_some(false));
        if let Some(yes) = answer {
            self.replace.confirm = None;
            if yes {
                self.replace.start(lang, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the page says is what `--restore-taskmgr` says, in every language with what the system said in it.
    #[test]
    fn each_reason_has_its_words() {
        use ChangeError::*;
        let errors = [Blocked, NotOurs, NoPermission, System("made-up reason".into())];
        for e in &errors {
            assert_eq!(change_error(Lang::En, e), e.to_string());
            assert_eq!(open_error(Lang::En, &OpenError::NotElevated(e.clone())), e.to_string());
        }
        let not_started = OpenError::NotStarted("made-up reason".into());
        assert_eq!(open_error(Lang::En, &not_started), not_started.to_string());
        for lang in Lang::ALL {
            assert!(open_error(lang, &not_started).replace('\u{ff1a}', ": ").ends_with(": made-up reason"));
            let mut all: Vec<String> = errors.iter().map(|e| change_error(lang, e)).chain([Risk::Downloads, Risk::Temporary, Risk::Removable].map(|r| risk_text(lang, r).to_string())).collect();
            all.sort();
            all.dedup();
            assert_eq!(all.len(), 7, "{lang:?}: {all:?}");
        }
        assert!(risk_text(Lang::En, Risk::Downloads).contains("your Downloads folder") && risk_text(Lang::En, Risk::Temporary).contains("a temporary folder") && risk_text(Lang::En, Risk::Removable).contains("a removable drive"));
    }
}
