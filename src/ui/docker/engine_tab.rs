//! Engine tab of the Docker page: engine facts, recent engine events and the TMOP engine card
//! (set-up, progress, start/stop, updates, removal and the engine's settings).

use crate::i18n::Lang;
use crate::tr;
use super::{engine_wizard, wizards, words, Snap};
use crate::docker::backend::NoticeKind;
use crate::docker::model::{format_bytes, EngineStatus};
use crate::engine::config::Limits;
use crate::engine::manager::{Phase, Status, WslCheck};
use crate::engine::Overrides;
use crate::ui::kit;
use crate::ui::theme::{self, Palette};
use crate::ui::widgets::{self, text_fit};
use crate::ui::{App, FrameData};
use eframe::egui::{self, pos2, Align, Align2, Layout, Rect, RichText};
use crate::ui::widgets::ScrollArea029 as _;
use std::time::{Duration, Instant};

const EVENT_ROW_H: f32 = 18.0;
const MIB: u64 = 1024 * 1024;
/// Height of the recent events card; the TMOP engine card takes the rest of the right column.
const EVENTS_H: f32 = 200.0;
/// Least heights of the events card (heading and a row) and the TMOP engine card (heading and its
/// set-up text with buttons) when the window is short.
const EVENTS_MIN_H: f32 = 80.0;
const ENGINE_CARD_H: f32 = 190.0;
/// Indent of the help text under a switch, so it lines up after the toggle.
const HELP_INDENT: f32 = 44.0;

/// UI state of the TMOP engine card, kept between frames.
#[derive(Debug, Default)]
pub struct EngineTabState {
    /// The drafts below were filled from the engine status.
    pub initialised: bool,
    /// The inline remove confirmation is showing.
    pub confirm_remove: bool,
    /// Draft CPU limit (0 = unlimited).
    pub cpus: u32,
    /// Draft memory limit in GB (0 = unlimited).
    pub memory_gb: u32,
    /// `.wslconfig` memory in GB (0 = WSL default).
    pub wsl_memory_gb: u32,
    /// `.wslconfig` processors (0 = WSL default).
    pub wsl_processors: u32,
}

/// Draws the engine tab in `rect`.
pub fn show(app: &mut App, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>) {
    let (pal, lang) = (fd.pal, fd.lang);
    let snap = &app.docker.ui.snap;
    let p = ui.painter().clone();
    let cols = kit::hsplit(rect, &[1.0, 1.0], 14.0);

    // Engine facts, with the engine's warnings underneath.
    let left = kit::section_card(&p, cols[0], &pal, tr!(lang, docker_engine), "");
    match &snap.info {
        Some(info) => {
            let or_dash = |s: &str| if s.is_empty() { "-".to_string() } else { s.to_string() };
            // Versions, paths and counts read as code.
            let mut items = vec![
                (tr!(lang, col_name).to_string(), or_dash(&info.name), false, None),
                (tr!(lang, engine_server_version).to_string(), or_dash(&info.server_version), true, None),
                (tr!(lang, engine_api_version).to_string(), or_dash(&info.api_version), true, None),
                (tr!(lang, engine_os).to_string(), or_dash(&info.os), false, None),
                (tr!(lang, col_architecture).to_string(), or_dash(&info.arch), true, None),
                (tr!(lang, metric_kernel).to_string(), or_dash(&info.kernel), true, None),
                (tr!(lang, engine_cpus).to_string(), info.cpus().text(|v| v.to_string()), true, None),
                (tr!(lang, device_memory).to_string(), info.mem_total().text(format_bytes), true, None),
                (tr!(lang, engine_storage_driver).to_string(), or_dash(&info.driver), true, None),
                (tr!(lang, engine_root).to_string(), or_dash(&info.docker_root), true, None),
                (tr!(lang, engine_cgroup).to_string(), or_dash(&info.cgroup_version), true, None),
                (tr!(lang, docker_images).to_string(), info.images().text(|v| v.to_string()), true, None),
                (tr!(lang, engine_swarm).to_string(), or_dash(&info.swarm), false, None),
            ];
            // The row of the counts by state is left out when the engine gave none of them (rule 68).
            if let Some(text) = words::by_state(lang, info) {
                let at = items.len() - 2;
                items.insert(at, (tr!(lang, containers).to_string(), text, true, None));
            }
            let bottom = kit::kv_grid(&p, left, &pal, &items, 130.0, 22.0);
            let mut y = bottom + 8.0;
            for w in &info.warnings {
                if y + 16.0 > left.bottom() {
                    break;
                }
                text_fit(&p, pos2(left.left(), y), Align2::LEFT_TOP, w, theme::ui(12.0), pal.warn, left.width());
                y += 16.0;
            }
        }
        None => kit::empty_state(&p, left, &pal, engine_status_text(lang, snap)),
    }

    // Recent events on top, the TMOP engine card below; in a short window the events give way
    // (down to a heading and a row) so the engine card keeps room for its controls.
    let (events_h, _) = kit::card_pair_heights(cols[1].height(), 14.0, EVENTS_H, EVENTS_MIN_H, ENGINE_CARD_H);
    let right = kit::vsplit(cols[1], &[events_h, -1.0], 14.0);
    let events = kit::section_card(&p, right[0], &pal, tr!(lang, engine_events), "");
    if snap.events.is_empty() {
        kit::empty_state(&p, events, &pal, tr!(lang, engine_no_events));
    }
    let time_w = 90.0;
    let kind_w = 90.0;
    let action_w = 110.0;
    let mut y = events.top();
    for e in &snap.events {
        if y + EVENT_ROW_H > events.bottom() {
            break;
        }
        let mid = y + EVENT_ROW_H / 2.0;
        let mut x = events.left();
        text_fit(&p, pos2(x, mid), Align2::LEFT_CENTER, &ago(lang, e.at), theme::mono(11.0), pal.text_faint, time_w - 8.0);
        x += time_w;
        text_fit(&p, pos2(x, mid), Align2::LEFT_CENTER, &e.kind, theme::ui(12.0), pal.text_dim, kind_w - 8.0);
        x += kind_w;
        text_fit(&p, pos2(x, mid), Align2::LEFT_CENTER, &e.action, theme::ui(12.0), pal.text, action_w - 8.0);
        x += action_w;
        text_fit(&p, pos2(x, mid), Align2::LEFT_CENTER, &e.actor, theme::ui(12.0), pal.text_dim, events.right() - x);
        y += EVENT_ROW_H;
    }

    let tm = kit::section_card(&p, right[1], &pal, tr!(lang, engine_tmop), "");
    engine_card(app, ui, tm, &pal, lang);
}

/// Empty-state text for the engine card.
fn engine_status_text(lang: Lang, snap: &Snap) -> &'static str {
    match snap.status {
        EngineStatus::Connected => tr!(lang, engine_no_info),
        EngineStatus::Unreachable => tr!(lang, docker_unreachable),
        EngineStatus::Connecting | EngineStatus::Unknown => tr!(lang, docker_connecting_dots),
    }
}

/// "12 s ago" style age of an event.
fn ago(lang: Lang, at: Instant) -> String {
    let s = at.elapsed().as_secs();
    if s < 60 {
        tr!(lang, engine_seconds_ago, seconds = s.to_string())
    } else if s < 3600 {
        tr!(lang, engine_minutes_ago, minutes = (s / 60).to_string())
    } else {
        tr!(lang, engine_hours_ago, hours = (s / 3600).to_string())
    }
}

/// The TMOP engine card: scrollable, drawn by the engine phase.
fn engine_card(app: &mut App, ui: &mut egui::Ui, rect: Rect, pal: &Palette, lang: Lang) {
    let status = app.docker.engine_status();
    {
        // The drafts start from the engine's own limits the first time the tab is drawn.
        let tab = &mut app.docker.ui.engine_tab;
        if !tab.initialised {
            tab.initialised = true;
            tab.cpus = status.limits.cpus;
            tab.memory_gb = status.limits.memory_mb / 1024;
        }
    }
    let mut open_wizard = false;
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::LEFT)), |ui| {
        egui::ScrollArea::vertical().id_salt("engine-card").auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
            card_body(app, ui, pal, lang, &status, &mut open_wizard);
        });
    });
    if open_wizard {
        engine_wizard::open(&mut app.docker);
    }
}

/// Card content by phase: unsupported, set-up, progress, or the installed engine's controls.
fn card_body(app: &mut App, ui: &mut egui::Ui, pal: &Palette, lang: Lang, st: &Status, open_wizard: &mut bool) {
    if st.phase == Phase::Unsupported {
        ui.label(RichText::new(tr!(lang, engine_windows_only)).font(theme::ui(12.5)).color(pal.text_dim));
        return;
    }
    if let Some(e) = &st.error {
        ui.label(RichText::new(words::said(lang, e)).font(theme::ui(12.0)).color(pal.warn));
    }
    match st.phase {
        Phase::Installing | Phase::Updating | Phase::Removing | Phase::Starting | Phase::Stopping => progress_body(app, ui, pal, lang, st),
        Phase::Stopped | Phase::Running => installed_body(app, ui, pal, lang, st),
        _ if st.installed_version.is_some() => installed_body(app, ui, pal, lang, st),
        _ => setup_body(app, ui, pal, lang, st, open_wizard),
    }
}

/// Not installed (or a failed set-up): what it is, the WSL status and the set-up entry points.
fn setup_body(app: &mut App, ui: &mut egui::Ui, pal: &Palette, lang: Lang, st: &Status, open_wizard: &mut bool) {
    ui.label(
        RichText::new(tr!(lang, engine_about))
            .font(theme::ui(12.5))
            .color(pal.text_dim),
    );
    wsl_line(ui, pal, lang, &st.wsl);
    ui.horizontal(|ui| {
        if wizards::enabled_button(ui, tr!(lang, engine_set_up_dots), pal, !st.busy) {
            *open_wizard = true;
        }
        if st.wsl == WslCheck::Missing && widgets::button(ui, tr!(lang, engine_install_wsl), pal, None).clicked() {
            if let Err(e) = app.docker.engine.install_wsl() {
                app.docker.ui.toast(NoticeKind::Error, words::said(lang, &e));
            }
        }
    });
    if st.wsl == WslCheck::Missing {
        ui.label(RichText::new(tr!(lang, engine_wsl_restart)).font(theme::ui(12.0)).color(pal.text_faint));
    }
}

/// Progress of a running operation, with Cancel while the set-up downloads.
fn progress_body(app: &mut App, ui: &mut egui::Ui, pal: &Palette, lang: Lang, st: &Status) {
    let step = st.progress.as_ref().map(|p| words::said(lang, &p.step)).unwrap_or_else(|| phase_text(lang, st.phase).to_string());
    ui.label(RichText::new(step).font(theme::ui(12.5)).color(pal.text));
    let bar = match st.progress.as_ref().filter(|p| p.total > 0) {
        Some(p) => {
            let fraction = (p.done as f32 / p.total as f32).clamp(0.0, 1.0);
            egui::ProgressBar::new(fraction).text(tr!(lang, engine_megabytes, done = (p.done / MIB).to_string(), all = (p.total / MIB).to_string()))
        }
        None => {
            // Unknown total: the bar keeps sweeping until the step reports a size.
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            let t = ui.input(|i| i.time) as f32;
            egui::ProgressBar::new((t * 0.7).fract()).animate(true)
        }
    };
    ui.add(bar.desired_width(ui.available_width().min(420.0)));
    if st.phase == Phase::Installing && widgets::button(ui, tr!(lang, cancel), pal, None).clicked() {
        app.docker.engine.cancel();
    }
}

/// Status line and the controls of an installed engine.
fn installed_body(app: &mut App, ui: &mut egui::Ui, pal: &Palette, lang: Lang, st: &Status) {
    let running = st.phase == Phase::Running;
    // The stored version is the release tag, which already starts with `v`.
    let (version, context) = (st.installed_version.as_deref().unwrap_or_default(), st.context_name.as_str());
    let line = match (running, st.relay_running) {
        (true, true) => tr!(lang, engine_line_running, version = version, context = context),
        (true, false) => tr!(lang, engine_line_running_alone, version = version, context = context),
        (false, true) => tr!(lang, engine_line_stopped, version = version, context = context),
        (false, false) => tr!(lang, engine_line_stopped_alone, version = version, context = context),
    };
    ui.label(RichText::new(line).font(theme::ui(12.5)).color(pal.text));
    let busy = st.busy;
    ui.horizontal_wrapped(|ui| {
        if !running && wizards::enabled_button(ui, tr!(lang, svc_start), pal, !busy) {
            app.docker.engine.start();
        }
        if running {
            if wizards::enabled_button(ui, tr!(lang, svc_stop), pal, !busy) {
                app.docker.engine.stop();
            }
            if wizards::enabled_button(ui, tr!(lang, svc_restart), pal, !busy) {
                app.docker.engine.restart();
            }
        }
        if let Some(v) = &st.update_available {
            if wizards::enabled_button(ui, &tr!(lang, engine_update_to, version = v), pal, !busy) {
                app.docker.engine.update();
            }
        }
        if wizards::enabled_button(ui, tr!(lang, engine_open_folder), pal, !busy) {
            if let Err(e) = kit::reveal(&st.data_dir) {
                app.docker.ui.toast(NoticeKind::Error, e.to_string());
            }
        }
        if wizards::enabled_button(ui, tr!(lang, engine_remove_dots), pal, !busy) {
            app.docker.ui.engine_tab.confirm_remove = true;
        }
    });

    if app.docker.ui.engine_tab.confirm_remove {
        ui.label(
            RichText::new(tr!(lang, engine_remove_warning, context = &st.context_name))
            .font(theme::ui(12.0))
            .color(pal.warn),
        );
        ui.horizontal(|ui| {
            if wizards::enabled_button(ui, tr!(lang, remove), pal, !busy) {
                app.docker.ui.engine_tab.confirm_remove = false;
                app.docker.engine.remove();
            }
            if widgets::button(ui, tr!(lang, engine_keep), pal, None).clicked() {
                app.docker.ui.engine_tab.confirm_remove = false;
            }
        });
    }

    ui.add_space(6.0);
    if let Some(on) = switch_row(ui, pal, !busy, tr!(lang, engine_at_login), st.autostart) {
        if let Err(e) = app.docker.engine.set_autostart(on) {
            app.docker.ui.toast(NoticeKind::Error, words::said(lang, &e));
        }
    }
    if let Some(on) = switch_row(ui, pal, !busy, tr!(lang, engine_local_ports), st.ports_local_only) {
        app.docker.engine.set_ports_local_only(on);
    }
    if !st.ports_local_only {
        help_line(ui, pal, tr!(lang, engine_ports_warning));
        ui.horizontal(|ui| {
            ui.add_space(HELP_INDENT);
            if wizards::enabled_button(ui, tr!(lang, engine_firewall), pal, !busy) {
                if let Err(e) = app.docker.engine.add_firewall_rule() {
                    app.docker.ui.toast(NoticeKind::Error, words::said(lang, &e));
                }
            }
        });
    }
    if let Some(on) = switch_row(ui, pal, !busy, tr!(lang, engine_default), st.default_docker) {
        if let Err(e) = app.docker.engine.set_default_docker(on) {
            app.docker.ui.toast(NoticeKind::Error, words::said(lang, &e));
        }
    }
    let bin_dir = Overrides::from_env().bin_dir();
    help_line(
        ui,
        pal,
        &tr!(lang, engine_default_hint, folder = bin_dir.display().to_string(), context = &st.context_name),
    );
    if let Some(on) = switch_row(ui, pal, true, tr!(lang, engine_check_updates), app.settings.docker.engine_update_check) {
        app.settings.docker.engine_update_check = on;
        app.settings_dirty = true;
    }

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tr!(lang, engine_cpus)).font(theme::ui(13.0)).color(pal.text_dim));
        ui.add_enabled(!busy, egui::DragValue::new(&mut app.docker.ui.engine_tab.cpus).range(0..=256)).on_hover_text(tr!(lang, engine_unlimited));
        ui.add_space(8.0);
        ui.label(RichText::new(tr!(lang, engine_memory_gb)).font(theme::ui(13.0)).color(pal.text_dim));
        ui.add_enabled(!busy, egui::DragValue::new(&mut app.docker.ui.engine_tab.memory_gb).range(0..=1024)).on_hover_text(tr!(lang, engine_unlimited));
        ui.add_space(8.0);
        if wizards::enabled_button(ui, tr!(lang, engine_apply), pal, !busy) {
            let tab = &app.docker.ui.engine_tab;
            let limits = Limits { cpus: tab.cpus, memory_mb: tab.memory_gb * 1024 };
            app.docker.engine.set_limits(limits);
        }
    });

    egui::CollapsingHeader::new(RichText::new(tr!(lang, engine_advanced)).font(theme::ui(13.0)).color(pal.text_dim))
        .id_salt("engine-advanced")
        .default_open(false)
        .show(ui, |ui| {
            help_line(
                ui,
                pal,
                tr!(lang, engine_wslconfig_warning),
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!(lang, engine_wslconfig_memory)).font(theme::ui(13.0)).color(pal.text_dim));
                ui.add_enabled(!busy, egui::DragValue::new(&mut app.docker.ui.engine_tab.wsl_memory_gb).range(0..=1024)).on_hover_text(tr!(lang, engine_wsl_default));
                ui.add_space(8.0);
                ui.label(RichText::new(tr!(lang, engine_processors)).font(theme::ui(13.0)).color(pal.text_dim));
                ui.add_enabled(!busy, egui::DragValue::new(&mut app.docker.ui.engine_tab.wsl_processors).range(0..=256)).on_hover_text(tr!(lang, engine_wsl_default));
            });
            if wizards::enabled_button(ui, tr!(lang, engine_wslconfig_apply), pal, !busy) {
                let tab = &app.docker.ui.engine_tab;
                let memory = (tab.wsl_memory_gb > 0).then_some(tab.wsl_memory_gb);
                let processors = (tab.wsl_processors > 0).then_some(tab.wsl_processors);
                match app.docker.engine.apply_wslconfig(memory, processors) {
                    Ok(Some(backup)) => app.docker.ui.toast(NoticeKind::Success, tr!(lang, engine_wslconfig_backup, path = backup.display().to_string())),
                    Ok(None) => app.docker.ui.toast(NoticeKind::Success, tr!(lang, engine_wslconfig_saved)),
                    Err(e) => app.docker.ui.toast(NoticeKind::Error, words::said(lang, &e)),
                }
            }
        });
}

/// A switch with its label on the right. Returns the new value when the user flipped it.
fn switch_row(ui: &mut egui::Ui, pal: &Palette, enabled: bool, label: &str, on: bool) -> Option<bool> {
    let mut value = on;
    let changed = ui
        .horizontal(|ui| {
            let resp = ui.add_enabled_ui(enabled, |ui| widgets::toggle(ui, &mut value, pal)).inner;
            ui.label(RichText::new(label).font(theme::ui(13.0)).color(pal.text));
            resp.changed()
        })
        .inner;
    (changed && enabled).then_some(value)
}

/// Small dim help text under a switch, indented to line up after the toggle.
fn help_line(ui: &mut egui::Ui, pal: &Palette, text: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.add_space(HELP_INDENT);
        ui.label(RichText::new(text).font(theme::ui(12.0)).color(pal.text_faint));
    });
}

/// WSL status line; a missing or outdated WSL is shown in the warning colour.
pub(super) fn wsl_line(ui: &mut egui::Ui, pal: &Palette, lang: Lang, wsl: &WslCheck) {
    let (text, color) = match wsl {
        WslCheck::Unknown => (tr!(lang, engine_wsl_checking).to_string(), pal.text_faint),
        WslCheck::Ready { version } => (tr!(lang, engine_wsl_found, version = version), pal.text_dim),
        WslCheck::Missing => (tr!(lang, engine_wsl_missing).to_string(), pal.warn),
        WslCheck::Outdated(note) => (words::said(lang, note), pal.warn),
    };
    ui.label(RichText::new(text).font(theme::ui(12.5)).color(color));
}

fn phase_text(lang: Lang, phase: Phase) -> &'static str {
    match phase {
        Phase::Installing => tr!(lang, engine_installing),
        Phase::Updating => tr!(lang, engine_updating),
        Phase::Removing => tr!(lang, engine_removing),
        Phase::Starting => tr!(lang, engine_starting),
        Phase::Stopping => tr!(lang, engine_stopping),
        _ => tr!(lang, docker_working),
    }
}
