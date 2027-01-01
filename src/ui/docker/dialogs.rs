//! Dialogs of the Docker page: the confirmation before a removal or prune, and the stack
//! actions that run as tasks on the worker. [`request`] is the entry point for every action
//! chosen from a toolbar or a context menu; [`show`] runs once per frame at the end of the page.

use crate::i18n::{label, Label, Lang, Piece};
use crate::tr;
use super::{engine_wizard, wizards, words, Snap};
use crate::docker::backend::{Command, ContainerAction, NoticeKind, PruneKind, Task};
use crate::docker::stack::{stack_action, StackAction};
use crate::ui::kit;
use crate::ui::theme::{self, Palette};
use crate::ui::widgets::{self, ButtonKind, Icon};
use crate::ui::{App, FrameData};
use eframe::egui::{self, Key, RichText};
use std::time::Duration;

/// An action on a Docker object, run from a toolbar, a menu or a confirmation.
#[derive(Clone, Debug)]
pub enum PendingAction {
    Container { id: String, name: String, action: ContainerAction },
    Image { id: String, name: String },
    Volume { name: String },
    Network { id: String, name: String },
    Prune(PruneKind),
    Stack { name: String, action: StackAction },
}

/// A confirmation waiting for the user. [`question`] has its words, which are made when it is drawn.
#[derive(Debug)]
pub struct Confirm {
    /// Name of the host it would run on.
    pub host: String,
    /// The container to remove is running.
    pub running: bool,
    pub action: PendingAction,
    /// Text typed into the confirmation field.
    pub typed: String,
    /// The text that must be typed before the action can run (a volume name).
    pub require: Option<String>,
    pub danger: bool,
    /// Checkboxes such as "Force"; the value is read when the action runs.
    pub options: Vec<(Label, bool)>,
}

/// A stack action running on the worker. `ids` are the containers marked busy until it ends.
pub struct StackTask {
    pub stack: String,
    pub ids: Vec<String>,
    pub task: Task<Result<String, String>>,
}

/// Dialog state: the open wizard, the pending confirmation and the running stack tasks.
#[derive(Default)]
pub struct DialogState {
    pub wizards: wizards::WizardState,
    pub confirm: Option<Confirm>,
    pub stack_tasks: Vec<StackTask>,
}

/// Runs an action chosen from a toolbar or menu: asks first when the action needs it.
pub fn request(app: &mut App, action: PendingAction) {
    let lang = app.lang();
    if app.docker.ui.snap.read_only {
        app.docker.ui.toast(NoticeKind::Error, tr!(lang, docker_why_read_only));
        return;
    }
    if needs_confirm(&action) {
        let host = app.active_name();
        let confirm = confirm_for(&host, &app.docker.ui.snap, action);
        app.docker.ui.dialogs.confirm = Some(confirm);
    } else {
        execute(app, action, &[]);
    }
}

/// Removals, prunes and stack `Down` ask first; start, stop, restart and pause run at once.
fn needs_confirm(action: &PendingAction) -> bool {
    !matches!(
        action,
        PendingAction::Container { action: ContainerAction::Start | ContainerAction::Stop | ContainerAction::Restart | ContainerAction::Pause | ContainerAction::Unpause | ContainerAction::Kill, .. }
            | PendingAction::Stack { action: StackAction::Start | StackAction::Stop | StackAction::Restart, .. }
    )
}

fn is_running(snap: &Snap, id: &str) -> bool {
    snap.containers.iter().any(|c| c.id == id && c.state.is_running())
}

/// Builds the confirmation for `action` on `host`.
fn confirm_for(host: &str, snap: &Snap, action: PendingAction) -> Confirm {
    let options: &[Label] = match &action {
        PendingAction::Container { action: ContainerAction::Remove { .. }, .. } => &[label::docker_remove_anonymous, label::docker_force],
        PendingAction::Image { .. } => &[label::docker_force],
        PendingAction::Stack { action: StackAction::Down { .. }, .. } => &[label::docker_remove_volumes],
        _ => &[],
    };
    let require = match &action {
        PendingAction::Volume { name } => Some(name.clone()),
        _ => None,
    };
    let running = matches!(&action, PendingAction::Container { id, .. } if is_running(snap, id));
    Confirm { host: host.to_string(), running, typed: String::new(), require, danger: true, options: options.iter().map(|o| (*o, false)).collect(), action }
}

/// The title of a confirmation, the question and what else there is to know before it is answered.
fn question(lang: Lang, c: &Confirm) -> (&'static str, String, Vec<String>) {
    let host = c.host.as_str();
    let mut more = vec![tr!(lang, docker_on_host, host = host)];
    let (title, question) = match &c.action {
        PendingAction::Container { name, action: ContainerAction::Remove { .. }, .. } => {
            if c.running {
                more.push(tr!(lang, docker_running_killed_warning).into());
            }
            (tr!(lang, docker_remove_container), tr!(lang, docker_remove_container_question, name = name))
        }
        PendingAction::Image { name, .. } => (tr!(lang, docker_remove_image), tr!(lang, docker_remove_image_question, name = name)),
        PendingAction::Volume { name } => {
            more.push(tr!(lang, docker_data_lost_warning).into());
            (tr!(lang, docker_remove_volume), tr!(lang, docker_remove_volume_question, name = name))
        }
        PendingAction::Network { name, .. } => (tr!(lang, docker_remove_network), tr!(lang, docker_remove_network_question, name = name)),
        PendingAction::Prune(kind) => {
            // The sentence names the host itself.
            more.clear();
            match kind {
                PruneKind::Containers => (tr!(lang, docker_prune_containers), tr!(lang, docker_prune_containers_warning, host = host)),
                PruneKind::Images => (tr!(lang, docker_prune_dangling), tr!(lang, docker_prune_dangling_warning, host = host)),
                PruneKind::ImagesAll => (tr!(lang, docker_prune_images), tr!(lang, docker_prune_images_warning, host = host)),
                PruneKind::Volumes => (tr!(lang, docker_prune_volumes), tr!(lang, docker_prune_volumes_warning, host = host)),
                PruneKind::Networks => (tr!(lang, docker_prune_networks), tr!(lang, docker_prune_networks_warning, host = host)),
                PruneKind::BuildCache => (tr!(lang, docker_prune_cache), tr!(lang, docker_prune_cache_warning, host = host)),
            }
        }
        PendingAction::Stack { name, action: StackAction::Down { .. } } => (tr!(lang, docker_down_stack), tr!(lang, docker_down_question, name = name)),
        _ => (tr!(lang, docker_confirm), more.remove(0)),
    };
    (title, question, more)
}

/// Button text of the confirmation.
fn verb(action: &PendingAction) -> Label {
    match action {
        PendingAction::Container { .. } | PendingAction::Image { .. } | PendingAction::Volume { .. } | PendingAction::Network { .. } => label::remove,
        PendingAction::Prune(_) => label::docker_prune,
        PendingAction::Stack { .. } => label::docker_down,
    }
}

/// Carries out an action. `options` are the confirmation checkboxes, in the order they were built.
fn execute(app: &mut App, action: PendingAction, options: &[(Label, bool)]) {
    let lang = app.lang();
    if app.docker.ui.snap.read_only {
        app.docker.ui.toast(NoticeKind::Error, tr!(lang, docker_why_read_only));
        return;
    }
    let opt = |i: usize| options.get(i).is_some_and(|o| o.1);
    let command = match action {
        PendingAction::Container { id, name, action } => {
            let action = match action {
                // Containers that are running cannot be removed without force.
                ContainerAction::Remove { .. } => ContainerAction::Remove { force: opt(1) || is_running(&app.docker.ui.snap, &id), volumes: opt(0) },
                other => other,
            };
            Command::Container { id, name, action }
        }
        PendingAction::Image { id, name } => Command::RemoveImage { id, name, force: opt(0) },
        PendingAction::Volume { name } => Command::RemoveVolume { name, force: false },
        PendingAction::Network { id, name } => Command::RemoveNetwork { id, name },
        PendingAction::Prune(kind) => Command::Prune(kind),
        PendingAction::Stack { name, action } => {
            let action = match action {
                StackAction::Down { .. } => StackAction::Down { volumes: opt(0) },
                other => other,
            };
            run_stack(app, name, action);
            return;
        }
    };
    if let Some(b) = &app.docker.backend {
        b.send(command);
    }
}

fn stack_progress(action: StackAction) -> &'static str {
    match action {
        StackAction::Start => "Starting",
        StackAction::Stop => "Stopping",
        StackAction::Restart => "Restarting",
        StackAction::Down { .. } => "Removing",
    }
}

/// Starts a stack action on the worker runtime and marks the stack's containers busy.
fn run_stack(app: &mut App, name: String, action: StackAction) {
    let lang = app.lang();
    let snap = &app.docker.ui.snap;
    let Some(stack) = snap.stacks.iter().find(|s| s.name == name).cloned() else {
        app.docker.ui.toast(NoticeKind::Error, tr!(lang, docker_stack_gone, name = name));
        return;
    };
    let (containers, networks, volumes) = (snap.containers.clone(), snap.networks.clone(), snap.volumes.clone());
    let Some(backend) = app.docker.backend.as_ref() else { return };
    let Some(engine) = backend.engine() else {
        app.docker.ui.toast(NoticeKind::Error, tr!(lang, docker_not_connected));
        return;
    };
    let ids = stack.containers.clone();
    for id in &ids {
        backend.set_busy(id, Some(stack_progress(action)));
    }
    let docker = engine.docker.clone();
    let task = Task::spawn(&engine.runtime, async move { stack_action(&docker, &stack, &containers, &networks, &volumes, action).await });
    app.docker.ui.dialogs.stack_tasks.push(StackTask { stack: name, ids, task });
}

/// Collects finished stack tasks: clears their busy marks, toasts the result and refreshes.
fn poll_stack_tasks(app: &mut App, lang: Lang) {
    let tasks = std::mem::take(&mut app.docker.ui.dialogs.stack_tasks);
    let mut running = Vec::new();
    let mut done = Vec::new();
    for mut t in tasks {
        match t.task.take() {
            Some(result) => done.push((t, result)),
            None => running.push(t),
        }
    }
    app.docker.ui.dialogs.stack_tasks = running;
    for (t, result) in done {
        if let Some(b) = &app.docker.backend {
            for id in &t.ids {
                b.set_busy(id, None);
            }
            b.send(Command::Refresh);
        }
        match result {
            Ok(text) => app.docker.ui.toast(NoticeKind::Success, words::said(lang, &text)),
            Err(text) => app.docker.ui.toast(NoticeKind::Error, format!("{}: {}", t.stack, words::said(lang, &text))),
        }
    }
}

/// Draws the confirmation window, if one is pending.
fn confirm_window(app: &mut App, ctx: &egui::Context, pal: &Palette, lang: Lang) {
    let enter = ctx.input(|i| i.key_pressed(Key::Enter));
    let escape = ctx.input(|i| i.key_pressed(Key::Escape));
    let Some(c) = app.docker.ui.dialogs.confirm.as_mut() else { return };
    let ready = c.require.as_ref().is_none_or(|r| c.typed == *r);
    let verb = verb(&c.action).show(lang);
    let danger = c.danger;
    let mut answer: Option<bool> = None;
    let (title, question, context) = question(lang, c);
    kit::dialog(ctx, "docker-confirm", |ui| {
        let tone = if danger { theme::status(pal).danger } else { pal.accent };
        kit::dialog_header(ui, pal, Some((if danger { Icon::Octagon } else { Icon::Alert }, tone)), &[Piece::words(title)], &question);
        for line in &context {
            ui.add_space(4.0);
            ui.label(RichText::new(line.as_str()).font(theme::ui(13.0)).color(pal.text_dim));
        }
        if !c.options.is_empty() {
            ui.add_space(10.0);
            for (label, value) in c.options.iter_mut() {
                ui.checkbox(value, theme::button_text(label.show(lang)));
            }
        }
        if c.require.is_some() {
            ui.add_space(10.0);
            ui.add(widgets::text_edit(egui::TextEdit::singleline(&mut c.typed).hint_text(tr!(lang, docker_type_volume_warning)).desired_width(f32::INFINITY), true));
        }
        ui.add_space(12.0);
        // The verb stays disabled until the volume name is typed.
        let go = if danger { ButtonKind::DangerFill } else { ButtonKind::Primary };
        match wizards::footer(ui, pal, &[(ButtonKind::Ghost, tr!(lang, cancel), true), (go, verb, ready)]) {
            Some(0) => answer = Some(false),
            Some(_) => answer = Some(true),
            None => {}
        }
        if escape {
            answer = Some(false);
        }
        if enter && ready {
            answer = Some(true);
        }
    });
    match answer {
        Some(true) => {
            if let Some(c) = app.docker.ui.dialogs.confirm.take() {
                execute(app, c.action, &c.options);
            }
        }
        Some(false) => app.docker.ui.dialogs.confirm = None,
        None => {}
    }
}

/// Draws any open dialog. Called from the Docker page each frame.
pub fn show(app: &mut App, ctx: &egui::Context, fd: &FrameData<'_>) {
    poll_stack_tasks(app, fd.lang);
    if !app.docker.ui.dialogs.stack_tasks.is_empty() {
        // Task completion does not wake the UI, so poll again shortly.
        ctx.request_repaint_after(Duration::from_millis(200));
    }
    confirm_window(app, ctx, &fd.pal, fd.lang);
    wizards::show(app, ctx, fd);
    if app.caps.engine {
        engine_wizard::show(app, ctx, fd);
    }
}
