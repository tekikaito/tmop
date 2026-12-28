//! "Run new task": a small dialog that starts a program through [`crate::launch`]. Nothing runs
//! until the user presses OK (or Enter).

use crate::i18n::Piece;
use super::pro_pages::mono_input;
use super::process_actions::elevation_name;
use super::processes::key_once;
use crate::i18n::Lang;
use crate::tr;
use super::theme::{self, Palette};
use super::widgets::{self, Button, ButtonKind, ButtonSize, Icon};
use super::{kit, App};
use crate::launch::{self, LaunchError, Outcome};
use crate::platform::{self, Os};
use eframe::egui;
use kit::DialogButton;
use std::sync::mpsc::{self, Receiver, TryRecvError};

/// The dialog, closed or open.
pub struct RunTaskUi {
    open: bool,
    text: String,
    admin: bool,
    /// Why the last try failed, in words.
    error: Option<LaunchError>,
    /// TMOP runs elevated: a task inherits it unless the OS is asked for something else.
    elevated: bool,
    focus: bool,
    /// The program is being started (an administrator prompt may be open).
    job: Option<Receiver<Result<Outcome, LaunchError>>>,
    browse: Option<Receiver<Option<std::path::PathBuf>>>,
    /// HWND of the main window, the owner of the file dialog (see `main_hwnd`).
    owner: isize,
}

impl RunTaskUi {
    pub fn new(owner: isize) -> Self {
        Self { open: false, text: String::new(), admin: false, error: None, elevated: false, focus: false, job: None, browse: None, owner }
    }

    pub fn open(&mut self) {
        if !self.open {
            *self = Self { open: true, focus: true, elevated: platform::is_elevated(), ..Self::new(self.owner) };
        }
    }

    fn close(&mut self) {
        self.open = false;
        self.job = None;
        self.browse = None;
    }
}

/// `path` as one word of a command line: quoted when it holds a space (inside double quotes a
/// backslash and a quote are escaped on Unix; on Windows the path goes in as it is).
fn quote_path(path: &str, os: Os) -> String {
    if !path.chars().any(char::is_whitespace) {
        return path.to_string();
    }
    match os {
        Os::Windows => format!("\"{path}\""),
        _ => format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\"")),
    }
}

/// Why nothing was started, in words.
fn launch_error(lang: Lang, e: &LaunchError) -> String {
    match e {
        LaunchError::Empty => tr!(lang, launch_empty).into(),
        LaunchError::NotFound(name) => tr!(lang, launch_not_found, name = name.as_str()),
        LaunchError::Denied(name) => tr!(lang, launch_denied, name = name.as_str()),
        LaunchError::NotForWindows(name) => tr!(lang, launch_not_for_windows, name = name.as_str()),
        LaunchError::NoProgramFor(name) => tr!(lang, launch_no_program_for, name = name.as_str()),
        LaunchError::NeedsAdmin(name) => tr!(lang, launch_needs_admin, name = name.as_str()),
        LaunchError::Code { name, code } => tr!(lang, launch_code, name = name.as_str(), code = code.to_string()),
        LaunchError::SingleQuote => tr!(lang, launch_single_quote).into(),
        LaunchError::DoubleQuote => tr!(lang, launch_double_quote).into(),
        LaunchError::Backslash => tr!(lang, launch_backslash).into(),
        LaunchError::NotExecutable(name) => tr!(lang, launch_not_executable, name = name.as_str()),
        LaunchError::NotAProgram(name) => tr!(lang, launch_not_a_program, name = name.as_str()),
        LaunchError::Failed(name) => tr!(lang, launch_failed, name = name.as_str()),
        LaunchError::NoProgram => tr!(lang, launch_no_program).into(),
        LaunchError::NotStarted => tr!(lang, launch_not_started).into(),
        LaunchError::NotAvailable => tr!(lang, launch_not_available).into(),
    }
}

/// The line to show under the field, or `None`: a task inherits the elevation of TMOP, so say
/// so when TMOP is elevated and the checkbox is not about to ask for it anyway.
fn elevation_note(lang: Lang, elevated: bool, admin_checked: bool) -> Option<String> {
    (elevated && !admin_checked).then(|| tr!(lang, task_inherits, who = elevation_name(lang)))
}

impl App {
    /// Opens the dialog (the button of the Processes page).
    pub fn open_run_task(&mut self) {
        self.run_task.open();
    }

    pub(super) fn run_task_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.run_task.open {
            return;
        }
        let (caps, lang) = (self.caps, self.lang());
        let ui_state = &mut self.run_task;
        if let Some(rx) = &ui_state.job {
            match rx.try_recv() {
                Ok(Ok(Outcome::Started(_))) => {
                    let what = ui_state.text.trim().to_string();
                    ui_state.close();
                    self.status = tr!(lang, task_started, name = what);
                    return;
                }
                // The permission prompt was declined: not an error, the dialog stays as it was.
                Ok(Ok(Outcome::Cancelled)) => ui_state.job = None,
                Ok(Err(e)) => {
                    ui_state.error = Some(e);
                    ui_state.job = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    ui_state.error = Some(LaunchError::NotStarted);
                    ui_state.job = None;
                }
            }
        }
        if let Some(rx) = &ui_state.browse {
            match rx.try_recv() {
                Ok(path) => {
                    if let Some(p) = path {
                        ui_state.text = quote_path(&p.to_string_lossy(), platform::OS);
                        ui_state.error = None;
                    }
                    ui_state.browse = None;
                    ui_state.focus = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => ui_state.browse = None,
            }
        }
        let st = theme::status(pal);
        let busy = ui_state.job.is_some();
        let lead = match platform::OS {
            Os::Windows => tr!(lang, run_task_lead_windows),
            _ => tr!(lang, run_task_lead),
        };
        let mut answer = None;
        let mut browse = false;
        kit::dialog(ctx, "run-task", |ui| {
            kit::dialog_header(ui, pal, Some((Icon::Play, pal.accent)), &[Piece::words(tr!(lang, run_new_task))], lead);
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let browse_w = (widgets::text_width(ui.painter(), tr!(lang, browse), theme::semibold(13.0)) + 28.0).max(96.0);
                let field = ui.add_enabled_ui(!busy, |ui| mono_input(ui, &mut ui_state.text, tr!(lang, program_or_file), (ui.available_width() - browse_w - 8.0).max(120.0), pal)).inner;
                if ui_state.focus {
                    field.request_focus();
                    ui_state.focus = false;
                }
                if field.changed() {
                    ui_state.error = None;
                }
                // Reused from the palette import and export: the file picker of the platform.
                ui.add_enabled_ui(!busy && ui_state.browse.is_none(), |ui| {
                    browse = Button::new(tr!(lang, browse)).kind(ButtonKind::Secondary).size(ButtonSize::Medium).show(ui, pal).clicked();
                });
            });
            if caps.run_task_admin {
                ui.add_space(10.0);
                ui.add_enabled(!busy, egui::Checkbox::new(&mut ui_state.admin, theme::button_text(tr!(lang, run_as_administrator))));
            }
            if let Some(note) = elevation_note(lang, ui_state.elevated, caps.run_task_admin && ui_state.admin) {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(note).font(theme::ui(12.0)).color(st.warn));
            }
            if let Some(e) = &ui_state.error {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(launch_error(lang, e)).font(theme::ui(13.0)).color(st.danger));
            }
            ui.add_space(10.0);
            if busy {
                ui.label(egui::RichText::new(tr!(lang, task_starting)).font(theme::ui(13.0)).color(pal.text_faint));
            } else {
                answer = kit::dialog_buttons(ui, pal, &[DialogButton::Secondary(tr!(lang, cancel)), DialogButton::Primary(tr!(lang, ok))]).map(|i| i == 1);
            }
        });
        if !busy {
            if key_once(ctx, egui::Key::Escape) {
                answer = Some(false);
            } else if answer.is_none() && key_once(ctx, egui::Key::Enter) {
                answer = Some(true);
            }
        }
        if browse {
            let d = kit::FileDialog { save: false, title: tr!(lang, browse_title).into(), filter: (tr!(lang, all_files).into(), "*".into()), file_name: String::new(), owner: ui_state.owner };
            ui_state.browse = Some(kit::file_dialog(d));
        }
        match answer {
            Some(false) => ui_state.close(),
            Some(true) => {
                let line = ui_state.text.trim().to_string();
                if line.is_empty() {
                    ui_state.error = Some(LaunchError::Empty);
                    ui_state.focus = true;
                } else {
                    let admin = caps.run_task_admin && ui_state.admin;
                    let (tx, rx) = mpsc::channel();
                    let repaint = ctx.clone();
                    let spawned = std::thread::Builder::new().name("tmop-run-task".into()).spawn(move || {
                        let _ = tx.send(launch::run(&line, admin));
                        repaint.request_repaint();
                    });
                    match spawned {
                        Ok(_) => {
                            ui_state.error = None;
                            ui_state.job = Some(rx);
                        }
                        Err(_) => ui_state.error = Some(LaunchError::NotStarted),
                    }
                }
            }
            None => {}
        }
        if ui_state.job.is_some() || ui_state.browse.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_with_spaces_are_quoted_for_the_platform() {
        assert_eq!(quote_path(r"C:\Windows\notepad.exe", Os::Windows), r"C:\Windows\notepad.exe");
        assert_eq!(quote_path(r"C:\Program Files\a.exe", Os::Windows), r#""C:\Program Files\a.exe""#);
        assert_eq!(quote_path("/opt/my app/run", Os::Linux), "\"/opt/my app/run\"");
        assert_eq!(quote_path("/opt/a \"b\"/run", Os::MacOs), "\"/opt/a \\\"b\\\"/run\"");
    }

    #[test]
    fn the_elevation_note_shows_only_when_elevation_would_be_inherited() {
        assert_eq!(elevation_note(Lang::En, false, false), None);
        assert_eq!(elevation_note(Lang::En, true, true), None);
        assert!(elevation_note(Lang::En, true, false).unwrap().contains("will too"));
    }

    #[test]
    fn opening_resets_the_dialog_but_keeps_the_owner() {
        let mut d = RunTaskUi::new(7);
        d.open();
        d.text = "x".into();
        d.error = Some(LaunchError::Empty);
        d.close();
        d.open();
        assert!(d.open && d.text.is_empty() && d.error.is_none() && d.owner == 7);
    }
}
