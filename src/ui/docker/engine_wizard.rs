//! "Set up TMOP engine" wizard: what gets installed, the WSL check, the data folder and the
//! set-up. Opened from the Engine tab; [`show`] draws it each frame from `dialogs::show`.

use crate::i18n::Piece;
use crate::tr;
use super::{engine_tab, wizards, words, DockerState};
use crate::docker::backend::NoticeKind;
use crate::engine::manager::WslCheck;
use crate::ui::theme;
use crate::ui::kit;
use crate::ui::widgets::{self, ButtonKind, Icon};
use crate::ui::{App, FrameData};
use eframe::egui::{self, RichText};
use std::path::PathBuf;

/// State of the wizard, kept in [`DockerUi`](super::DockerUi).
#[derive(Debug, Default)]
pub struct EngineWizard {
    pub open: bool,
    /// Data folder to set up in; prefilled from the engine status when opened.
    pub data_dir: String,
    /// The WSL check was requested for this opening.
    pub checked: bool,
}

/// Opens the wizard. The WSL check runs on the next frame, once per opening.
pub fn open(docker: &mut DockerState) {
    let status = docker.engine_status();
    let w = &mut docker.ui.engine_wizard;
    w.open = true;
    w.checked = false;
    w.data_dir = status.data_dir.display().to_string();
}

/// Draws the wizard while it is open. Escape and the close button hide it.
pub fn show(app: &mut App, ctx: &egui::Context, fd: &FrameData<'_>) {
    if !app.docker.ui.engine_wizard.open {
        return;
    }
    if !app.docker.ui.engine_wizard.checked {
        app.docker.ui.engine_wizard.checked = true;
        // A status that was handed in has its answer already.
        if app.docker.ui.engine_status.is_none() {
            app.docker.engine.check_wsl();
        }
    }
    let (pal, lang) = (fd.pal, fd.lang);
    let status = app.docker.engine_status();
    let mut close = false;
    let mut setup: Option<PathBuf> = None;
    let mut failure: Option<String> = None;
    kit::dialog(ctx, "docker-engine-wizard", |ui| {
        kit::dialog_header(
            ui,
            &pal,
            Some((Icon::Container, pal.accent)),
            &[Piece::words(tr!(lang, engine_wizard))],
            &tr!(lang, engine_wizard_lead, place = format!("github.com/{}", crate::engine::RELEASE_REPO)),
        );
        ui.add_space(12.0);
        let w = &mut app.docker.ui.engine_wizard;
        ui.label(
            RichText::new(tr!(lang, engine_folder_hint))
                .font(theme::ui(12.5))
                .color(pal.text_dim),
        );
        ui.add_space(6.0);
        engine_tab::wsl_line(ui, &pal, lang, &status.wsl);
        if status.wsl == WslCheck::Missing {
            ui.horizontal(|ui| {
                if widgets::button(ui, tr!(lang, engine_install_wsl), &pal, None).clicked() {
                    failure = app.docker.engine.install_wsl().err();
                }
                ui.label(RichText::new(tr!(lang, engine_wsl_restart)).font(theme::ui(12.0)).color(pal.text_faint));
            });
        }

        ui.add_space(8.0);
        wizards::label(ui, tr!(lang, engine_folder), &pal);
        ui.horizontal(|ui| {
            ui.add(wizards::single(&mut w.data_dir, "", 400.0));
            if widgets::button(ui, tr!(lang, docker_browse), &pal, None).clicked() {
                let mut dialog = rfd::FileDialog::new();
                if !w.data_dir.trim().is_empty() {
                    dialog = dialog.set_directory(w.data_dir.trim());
                }
                if let Some(dir) = kit::ask_for_file(|| dialog.pick_folder()) {
                    w.data_dir = dir.display().to_string();
                }
            }
        });

        let wsl_ready = matches!(status.wsl, WslCheck::Ready { .. });
        let ready = wsl_ready && !status.busy && !w.data_dir.trim().is_empty();
        match wizards::footer(ui, &pal, &[(ButtonKind::Ghost, tr!(lang, cancel), true), (ButtonKind::Primary, tr!(lang, engine_set_up), ready)]) {
            Some(0) => close = true,
            Some(_) => setup = Some(PathBuf::from(w.data_dir.trim())),
            None => {}
        }
    });
    if let Some(e) = failure {
        app.docker.ui.toast(NoticeKind::Error, words::said(lang, &e));
    }
    if let Some(dir) = setup {
        // The engine's context becomes the active one once the engine runs (see `App::engine_poll`).
        app.docker.engine.setup(dir.clone());
        app.settings.docker.engine_data_dir = dir.display().to_string();
        app.settings_dirty = true;
        app.docker.switch_to_engine_when_ready = true;
        close = true;
    }
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if escape || close {
        app.docker.ui.engine_wizard.open = false;
    }
}
