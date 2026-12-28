//! Opening TMOP in place of Windows Task Manager: the Settings section, the warning banner for a
//! registration that points at a deleted copy, the confirmation dialog, and Task Manager
//! launches handed over by later copies. The registry work is in [`crate::taskmgr`].

use crate::tr;
use crate::i18n::Piece;
use super::kit::{self, DialogButton};
use super::settings_page::{note, toggle_row_hint};
use super::theme::{self, Palette};
use super::widgets::{self, Button, ButtonSize, Icon};
use super::App;
use crate::pro::Loader;
use crate::taskmgr::{self, AdminFlag, State};
use eframe::egui::{self, RichText};
use std::time::{Duration, Instant};

/// Why Task Manager launches fail while TMOP.exe is set to run as administrator.
const ADMIN_FLAG_TEXT: &str = "TMOP is set to run as administrator (Properties \u{2192} Compatibility), so Windows refuses to open it from Ctrl+Shift+Esc or the taskbar (\u{201c}The requested operation requires elevation\u{201d}).";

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

    fn start(&mut self, on: bool) {
        // Decided when the result comes in (see `replace_poll`).
        self.turned_on = false;
        self.pending_on = on;
        self.pending_change = true;
        self.job.start(move || {
            taskmgr::set(on)
                .map(|()| if on { "TMOP now opens in place of Windows Task Manager".to_string() } else { "Windows Task Manager is restored".to_string() })
                .map_err(|e| format!("Task Manager setting not changed: {e}"))
        });
    }

    /// The latest launch handed over by a later copy: a page id, empty for "just come to the
    /// front", or [`crate::tray::ALREADY_RUNNING`]. Handled in `App::window_logic`, which runs
    /// while the window is hidden too.
    pub fn take_request(&self) -> Option<String> {
        self.inbox.as_ref().and_then(|i| i.take())
    }

    fn start_clear_admin_flag(&mut self) {
        self.job.start(|| {
            taskmgr::clear_admin_flag()
                .map(|()| "TMOP no longer runs as administrator, so Ctrl+Shift+Esc and the taskbar can open it".to_string())
                .map_err(|e| format!("Run-as-administrator setting not removed: {e}"))
        });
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
        let busy = self.replace.job.is_loading();
        let clicked = ui.add_enabled_ui(!busy, |ui| super::kit::menu_item(ui, tr!(self.lang(), menu_windows_task_manager), None, false)).inner;
        if clicked {
            // Off the UI thread: Task Manager may need an elevated start, which waits for UAC.
            self.replace.job.start(|| taskmgr::open_real().map(|()| String::new()));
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
            let text = format!("Ctrl+Shift+Esc is set to open TMOP at {}, which no longer exists, so no task manager opens.", path.display());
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
        let busy = self.replace.job.is_loading();
        let (mut fix, mut dismiss) = (false, false);
        egui::Panel::top("taskmgr-banner").resizable(false).frame(Self::banner_frame(pal)).show_separator_line(false).show(root, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                ui.label(RichText::new(ADMIN_FLAG_TEXT).font(theme::ui(13.0)).color(pal.text));
                ui.add_enabled_ui(!busy, |ui| fix = Button::new("Fix it").size(ButtonSize::Small).show(ui, pal).clicked());
                dismiss = Button::ghost("Dismiss").size(ButtonSize::Small).show(ui, pal).clicked();
            });
        });
        if fix {
            self.replace.start_clear_admin_flag();
        }
        if dismiss {
            self.replace.banner_dismissed = true;
        }
    }

    fn missing_exe_banner(&mut self, root: &mut egui::Ui, pal: &Palette, text: String) {
        let frame = Self::banner_frame(pal);
        let busy = self.replace.job.is_loading();
        let (mut repoint, mut restore, mut dismiss) = (false, false, false);
        egui::Panel::top("taskmgr-banner").resizable(false).frame(frame).show_separator_line(false).show(root, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                ui.label(RichText::new(text).font(theme::ui(13.0)).color(pal.text));
                ui.add_enabled_ui(!busy, |ui| {
                    repoint = Button::new("Use this copy").size(ButtonSize::Small).show(ui, pal).clicked();
                    restore = Button::new("Restore Windows Task Manager").size(ButtonSize::Small).show(ui, pal).clicked();
                });
                dismiss = Button::ghost("Dismiss").size(ButtonSize::Small).show(ui, pal).clicked();
            });
        });
        if repoint || restore {
            self.replace.start(repoint);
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
        let explain = "Ctrl+Shift+Esc, the taskbar menu and taskmgr.exe open TMOP for every user on this PC. To undo it without TMOP, see the README or run TMOP.exe --restore-taskmgr.";
        let changed = ui.add_enabled_ui(!busy, |ui| toggle_row_hint(ui, pal, &mut on, "Open TMOP instead of Windows Task Manager", explain)).inner;
        if changed {
            if on {
                self.replace.confirm = Some(self.confirm_text());
            } else {
                self.replace.start(false);
            }
        }
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        if busy {
            note(ui, pal, "Waiting for administrator permission\u{2026}");
        }
        match &self.replace.state {
            State::Default if taskmgr::reverted(self.replace.turned_on, &self.replace.state) => note(ui, pal, taskmgr::BLOCKED_TEXT),
            State::Default | State::Ours => {}
            State::OtherTmop { path, exists: true } => note(ui, pal, &format!("Task Manager currently opens another copy of TMOP: {}", path.display())),
            State::OtherTmop { path, exists: false } => note(ui, pal, &format!("Task Manager is set to open {}, which no longer exists.", path.display())),
            State::Foreign(v) => note(ui, pal, &format!("Another program replaces Task Manager: {v}")),
        }
        if self.replace.admin_flag.is_some() {
            note(ui, pal, ADMIN_FLAG_TEXT);
            let mut fix = false;
            ui.add_space(4.0);
            ui.add_enabled_ui(!busy, |ui| fix = Button::new("Stop running TMOP as administrator").size(ButtonSize::Medium).show(ui, pal).clicked());
            if fix {
                self.replace.start_clear_admin_flag();
            }
        }
        if matches!(self.replace.state, State::OtherTmop { .. }) {
            let mut restore = false;
            ui.add_space(4.0);
            ui.add_enabled_ui(!busy, |ui| restore = Button::new("Restore Windows Task Manager").size(ButtonSize::Medium).show(ui, pal).clicked());
            if restore {
                self.replace.start(false);
            }
        }
        ui.add_space(8.0);
    }

    fn confirm_text(&self) -> String {
        let exe = taskmgr::this_exe().display().to_string();
        let mut t = String::from(
            "Ctrl+Shift+Esc, the taskbar menu and taskmgr.exe will open TMOP instead of Windows Task Manager, for every user on this PC. Windows will ask for administrator permission.",
        );
        t.push_str(&format!("\n\nThis copy is registered: {exe}\nBefore moving or deleting it, turn this off again (or run TMOP.exe --restore-taskmgr)."));
        if taskmgr::this_exe_runs_as_admin() {
            t.push_str("\n\nTMOP is set to run as administrator (Properties \u{2192} Compatibility). Windows cannot start such a program from Ctrl+Shift+Esc or the taskbar, so this setting is removed. You can still right-click TMOP and choose Run as administrator.");
        }
        if let Some(w) = taskmgr::location_warning() {
            t.push_str(&format!("\n\n{w}"));
        }
        match &self.replace.state {
            State::Foreign(v) => t.push_str(&format!("\n\nThis replaces the program that currently opens instead of Task Manager: {v}")),
            State::OtherTmop { path, .. } => t.push_str(&format!("\n\nThis replaces the other TMOP copy at {}.", path.display())),
            _ => {}
        }
        t
    }

    pub fn replace_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(text) = self.replace.confirm.clone() else { return };
        // The first paragraph is the question's body; the rest (what is registered, warnings) goes below it.
        let (lead, rest) = text.split_once("\n\n").unwrap_or((text.as_str(), ""));
        let warn = theme::status(pal).warn;
        let answer = kit::dialog(ctx, "replace-taskmgr", |ui| {
            kit::dialog_header(ui, pal, Some((Icon::Alert, warn)), &[Piece::words("Open TMOP instead of "), Piece::strong("Windows Task Manager"), Piece::words("?")], lead);
            for paragraph in rest.split("\n\n").filter(|p| !p.is_empty()) {
                ui.add_space(8.0);
                ui.label(RichText::new(paragraph).font(theme::ui(13.0)).color(pal.text_dim));
            }
            ui.add_space(12.0);
            kit::dialog_buttons(ui, pal, &[DialogButton::Ghost("Cancel"), DialogButton::Primary("Continue")])
        })
        .flatten()
        .map(|i| i == 1)
        // Esc is Cancel.
        .or_else(|| super::processes::key_once(ctx, egui::Key::Escape).then_some(false));
        if let Some(yes) = answer {
            self.replace.confirm = None;
            if yes {
                self.replace.start(true);
            }
        }
    }
}
