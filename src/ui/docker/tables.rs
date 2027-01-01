//! Engine object tables for the Docker page: containers, stacks, images, volumes and networks.
//!
//! All tables share [`draw_table`], which filters, sorts, draws the rows and keeps the
//! selection in step with the tab's `selected_*` field. Each tab's actions (the buttons of the
//! detail aside and the context menu of its rows) are built from the same [`Act`] lists, see
//! [`current_acts`]. A chosen [`Intent`] is carried out by [`act`] once the frame is drawn.

use crate::i18n::{label, Label, Lang, PROGRAMS};
use crate::tr;
use super::dialogs::{self, PendingAction};
use super::wizards::Wizard;
use super::{now_unix, words, DockerUi, Snap, Tab};
use crate::docker::backend::{ContainerAction, NoticeKind, PruneKind};
use crate::docker::model::{format_bytes, Container, ContainerState, EngineStatus, Image, Network, Stack, Volume};
use crate::docker::stack::{local_compose_file, open_in_editor, StackAction};
use crate::metrics::reading::NONE_TEXT;
use crate::process::format_rate;
use crate::ui::icons::IconCache;
use crate::ui::kit;
use crate::ui::table::{self, cmp_f, cmp_str, Cell, Col, TableState};
use crate::ui::theme::{self, Palette};
use crate::ui::widgets;
use crate::ui::{App, FrameData};
use eframe::egui::{self, Color32, Rect};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Columns in the order they are kept when the table is too narrow for all of them.
const PRIORITY_CONTAINERS: [usize; 9] = [0, 1, 3, 4, 2, 6, 5, 7, 8];
const PRIORITY_STACKS: [usize; 5] = [0, 2, 1, 3, 4];
const PRIORITY_IMAGES: [usize; 5] = [0, 2, 3, 4, 1];
const PRIORITY_VOLUMES: [usize; 6] = [0, 3, 4, 1, 5, 2];
const PRIORITY_NETWORKS: [usize; 6] = [0, 4, 1, 3, 2, 5];

const COLS_CONTAINERS: [Col; 9] = [
    Col::text("Name", 160.0).titled(label::col_name),
    Col::text("State", 90.0).titled(label::conn_state).rigid(),
    Col::text("Image", 170.0).titled(label::docker_col_image),
    Col::num("CPU %", 60.0).titled(label::docker_col_cpu),
    Col::num("Memory", 80.0).titled(label::strip_memory),
    Col::num("Net rx / tx", 150.0).titled(label::docker_col_net),
    Col::text("Ports", 160.0).titled(label::docker_col_ports),
    Col::text("Age", 100.0).titled(label::docker_col_age),
    Col::text("Stack", 100.0).titled(label::docker_col_stack),
];
const COLS_STACKS: [Col; 5] = [Col::text("Name", 200.0).titled(label::col_name), Col::num("Services", 80.0).titled(label::docker_col_services), Col::num("Running", 80.0).titled(label::docker_col_running), Col::text("Compose file", 300.0).titled(label::docker_col_compose), Col::text("Working dir", 300.0).titled(label::docker_col_working_dir)];
const COLS_IMAGES: [Col; 5] = [Col::text("Repository:tag", 260.0).titled(label::docker_col_repository), Col::text("Id", 110.0).titled(label::docker_col_id), Col::num("Size", 90.0).titled(label::size), Col::num("Containers", 90.0).titled(label::containers), Col::text("Age", 120.0).titled(label::docker_col_age)];
const COLS_VOLUMES: [Col; 6] = [
    Col::text("Name", 220.0).titled(label::col_name),
    Col::text("Driver", 90.0).titled(label::docker_col_driver),
    Col::text("Mountpoint", 300.0).titled(label::docker_col_mountpoint),
    Col::num("Size", 90.0).titled(label::size),
    Col::num("Used by", 80.0).titled(label::docker_col_used_by),
    Col::text("Stack", 120.0).titled(label::docker_col_stack),
];
const COLS_NETWORKS: [Col; 6] = [
    Col::text("Name", 180.0).titled(label::col_name),
    Col::text("Driver", 90.0).titled(label::docker_col_driver),
    Col::text("Scope", 80.0).titled(label::docker_col_scope),
    Col::text("Subnets", 200.0).titled(label::docker_col_subnets),
    Col::num("Containers", 90.0).titled(label::containers),
    Col::text("Stack", 120.0).titled(label::docker_col_stack),
];

/// What a toolbar button or menu item asks for. Carried out by [`act`].
#[derive(Clone, Debug)]
pub(super) enum Intent {
    /// Runs the action, after a confirmation when it needs one.
    Run(PendingAction),
    /// Opens a wizard.
    Wizard(Wizard),
    /// Opens a compose file in the editor.
    OpenFile(PathBuf),
}

/// What a button or menu line does. What it says is [`Verb::label`], which nothing else looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verb {
    Start,
    Stop,
    Restart,
    Pause,
    Unpause,
    Remove,
    Down,
    RunImage,
    Run,
    Pull,
    ComposeUp,
    OpenCompose,
    Export,
    Import,
    PruneStopped,
    PruneDangling,
    PruneUnused,
    Prune,
}

impl Verb {
    #[cfg(test)]
    const ALL: [Verb; 18] = [Verb::Start, Verb::Stop, Verb::Restart, Verb::Pause, Verb::Unpause, Verb::Remove, Verb::Down, Verb::RunImage, Verb::Run, Verb::Pull, Verb::ComposeUp, Verb::OpenCompose, Verb::Export, Verb::Import, Verb::PruneStopped, Verb::PruneDangling, Verb::PruneUnused, Verb::Prune];

    pub(super) fn label(self) -> Label {
        match self {
            Verb::Start => label::svc_start,
            Verb::Stop => label::svc_stop,
            Verb::Restart => label::svc_restart,
            Verb::Pause => label::docker_pause,
            Verb::Unpause => label::docker_unpause,
            Verb::Remove => label::docker_remove_dots,
            Verb::Down => label::docker_down_dots,
            Verb::RunImage => label::docker_run_image_dots,
            Verb::Run => label::docker_run_dots,
            Verb::Pull => label::docker_pull_dots,
            Verb::ComposeUp => label::docker_compose_up_dots,
            Verb::OpenCompose => label::docker_open_compose,
            Verb::Export => label::docker_export_dots,
            Verb::Import => label::docker_import_dots,
            Verb::PruneStopped => label::docker_prune_stopped_dots,
            Verb::PruneDangling => label::docker_prune_dangling_dots,
            Verb::PruneUnused => label::docker_prune_unused_dots,
            Verb::Prune => label::docker_prune_dots,
        }
    }

    /// Whether it destroys something (shown as a red outline button).
    pub(super) fn is_danger(self) -> bool {
        match self {
            Verb::Remove | Verb::Down | Verb::PruneStopped | Verb::PruneDangling | Verb::PruneUnused | Verb::Prune => true,
            Verb::Start | Verb::Stop | Verb::Restart | Verb::Pause | Verb::Unpause | Verb::RunImage | Verb::Run | Verb::Pull | Verb::ComposeUp | Verb::OpenCompose | Verb::Export | Verb::Import => false,
        }
    }
}

/// One toolbar button or menu line. `reason` explains why it cannot run; `None` means enabled.
pub(super) enum Act {
    Sep,
    Item { verb: Verb, reason: Option<Label>, intent: Option<Intent> },
}

fn item(verb: Verb, reason: Option<Label>, intent: Option<Intent>) -> Act {
    Act::Item { verb, reason, intent }
}

/// Draws the table of the current tab (not the engine tab).
pub fn show(app: &mut App, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>) {
    let (pal, lang) = (fd.pal, fd.lang);
    let d = &mut app.docker.ui;
    let icons = &mut app.icons;
    let intent = match d.tab {
        Tab::Containers => containers(d, icons, ui, rect, &pal, lang),
        Tab::Stacks => stacks(d, icons, ui, rect, &pal, lang),
        Tab::Images => images(d, icons, ui, rect, &pal, lang),
        Tab::Volumes => volumes(d, icons, ui, rect, &pal, lang),
        Tab::Networks => networks(d, icons, ui, rect, &pal, lang),
        Tab::Engine => None,
    };
    if let Some(intent) = intent {
        act(app, intent);
    }
}

/// Carries out a chosen toolbar or menu intent.
pub(super) fn act(app: &mut App, intent: Intent) {
    match intent {
        Intent::Run(action) => dialogs::request(app, action),
        Intent::Wizard(wizard) => app.docker.ui.dialogs.wizards.open = Some(wizard),
        Intent::OpenFile(path) => {
            if let Err(e) = open_in_editor(&path) {
                app.docker.ui.toast(NoticeKind::Error, e);
            }
        }
    }
}

/// Text for an empty table: the reason when the engine is not connected, else `none`.
fn empty_text(snap: &Snap, none: Label) -> Label {
    match snap.status {
        EngineStatus::Connected => none,
        EngineStatus::Unreachable => label::docker_empty_unreachable,
        EngineStatus::Connecting | EngineStatus::Unknown => label::docker_connecting_dots,
    }
}

/// Container port mappings that are published on the host, e.g. `8080->80/tcp`.
pub fn ports_text(c: &Container) -> String {
    let mut out: Vec<String> = Vec::new();
    for p in &c.ports {
        if let Some(public) = p.public_port {
            let s = format!("{}->{}/{}", public, p.private_port, p.proto);
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out.join(", ")
}

fn busy_label<'a>(busy: &'a BTreeMap<String, String>, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| busy.get(*k)).map(|s| s.as_str())
}

fn is_busy(snap: &Snap, keys: &[&str]) -> bool {
    busy_label(&snap.busy, keys).is_some()
}

/// A name with what is being done to it, on the page and for the CSV.
fn with_busy(lang: Lang, name: &str, busy: Option<&str>) -> Cell {
    let said = |lang| match busy {
        Some(what) => tr!(lang, docker_busy, name = name, what = words::busy(lang, what)),
        None => name.to_string(),
    };
    Cell::new(said(lang)).csv(said(PROGRAMS))
}

fn age(lang: Lang, created: i64, now: i64) -> Cell {
    Cell::new(words::age(lang, created, now)).csv(words::age(PROGRAMS, created, now))
}

/// `cols` with column `col` wide enough for every one of `words` in another language than the one its width was chosen for.
fn with_room<const N: usize>(ui: &egui::Ui, lang: Lang, mut cols: [Col; N], col: usize, words: impl Iterator<Item = String>) -> [Col; N] {
    if lang != PROGRAMS {
        // The dot of a state, and the room on both sides.
        let widest = words.map(|w| widgets::text_width(ui.painter(), &w, theme::ui(13.0))).fold(0.0, f32::max) + 33.0;
        cols[col].width = cols[col].width.max(widest);
    }
    cols
}

/// Ages with the longest words and figures.
fn long_ages(lang: Lang) -> impl Iterator<Item = String> {
    [59 * 60, 23 * 3600, 999 * 86_400].into_iter().map(move |s| words::age(lang, 0, s))
}

fn state_color(s: ContainerState, pal: &Palette) -> Color32 {
    match s {
        ContainerState::Running => pal.ok,
        ContainerState::Paused => pal.warn,
        ContainerState::Exited | ContainerState::Dead => pal.text_faint,
        _ => pal.text_dim,
    }
}

/// Why an action cannot run: read-only host, busy object, or no row chosen.
fn blocked(snap: &Snap, selected: bool, busy: bool) -> Option<Label> {
    read_only_reason(snap).or(busy.then_some(label::docker_why_busy)).or((!selected).then_some(label::docker_why_no_row))
}

/// Why an action that changes the host cannot run.
fn read_only_reason(snap: &Snap) -> Option<Label> {
    snap.read_only.then_some(label::docker_why_read_only)
}

/// Draws the entries of a context menu. Returns the intent of the clicked entry.
fn menu_ui(ui: &mut egui::Ui, lang: Lang, acts: Vec<Act>) -> Option<Intent> {
    let mut out = None;
    for a in acts {
        match a {
            Act::Sep => {
                ui.separator();
            }
            Act::Item { verb, reason, intent } => {
                if ui.add_enabled_ui(reason.is_none(), |ui| kit::menu_item(ui, verb.label().show(lang), None, verb.is_danger())).inner {
                    out = intent;
                }
            }
        }
    }
    out
}

/// The columns (indices into `cols`) that fit in `width`, kept in `priority` order and shown in
/// table order. The first two always stay.
fn visible_cols(cols: &[Col], priority: &[usize], width: f32) -> Vec<usize> {
    let mut used = 0.0;
    let mut keep: Vec<usize> = Vec::new();
    for &c in priority {
        let w = cols[c].width;
        if keep.len() < 2 || used + w <= width {
            used += w;
            keep.push(c);
        }
    }
    keep.sort_unstable();
    keep
}

/// Shared table drawing: filter, sort, empty states, selection sync, context menus. Columns that
/// do not fit the width are left out (`priority` says which go last).
#[allow(clippy::too_many_arguments)]
fn draw_table<T>(
    ui: &mut egui::Ui,
    rect: Rect,
    id: &str,
    pal: &Palette,
    lang: Lang,
    cols: &[Col],
    priority: &[usize],
    state: &mut TableState,
    selected: &mut Option<String>,
    items: &[T],
    keep: impl Fn(&T) -> bool,
    cmp: impl Fn(&T, &T, usize) -> Ordering,
    key: impl Fn(&T) -> String,
    cell: impl Fn(&T, usize) -> Cell,
    icons: &mut IconCache,
    empty: Label,
    acts_of: &dyn Fn(&T) -> Vec<Act>,
) -> Option<Intent> {
    if items.is_empty() {
        kit::empty_state(ui.painter(), rect, pal, empty.show(lang));
        *selected = None;
        return None;
    }
    let mut order: Vec<usize> = (0..items.len()).filter(|&i| keep(&items[i])).collect();
    state.sort(items, &mut order, &cmp);
    if order.is_empty() {
        kit::empty_state(ui.painter(), rect, pal, tr!(lang, docker_no_match));
        return None;
    }
    let key_of = |i: usize| key(&items[i]);
    let vis = visible_cols(cols, priority, rect.width());
    let vcols: Vec<Col> = vis.iter().map(|&c| cols[c]).collect();
    let cell_of = |i: usize, col: usize| cell(&items[i], vis[col.min(vis.len() - 1)]);
    let chosen: RefCell<Option<Intent>> = RefCell::new(None);
    let menu = |i: usize, ui: &mut egui::Ui| {
        if let Some(intent) = menu_ui(ui, lang, acts_of(&items[i])) {
            *chosen.borrow_mut() = Some(intent);
        }
    };
    // The table counts the columns that are shown; the state keeps counting all of them.
    let all_sort = state.sort;
    let shown_sort = vis.iter().position(|&c| c == all_sort).unwrap_or(usize::MAX);
    state.sort = shown_sort;
    let activated = table::show_with_menu(ui, rect, id, pal, lang, &vcols, &order, state, &key_of, &cell_of, icons, Some(&menu));
    state.sort = if state.sort == shown_sort { all_sort } else { vis.get(state.sort).copied().unwrap_or(all_sort) };
    if let Some(i) = activated {
        state.selected = Some(key_of(i));
    }
    *selected = state.selected.clone();
    chosen.into_inner()
}

/// The actions of the current tab for its selected row (or without one): the buttons of the aside.
pub(super) fn current_acts(d: &DockerUi) -> Vec<Act> {
    let snap = &d.snap;
    match d.tab {
        Tab::Containers => container_acts(snap, d.selected_container.as_ref().and_then(|id| snap.containers.iter().find(|c| &c.id == id))),
        Tab::Stacks => stack_acts(snap, d.selected_stack.as_ref().and_then(|name| snap.stacks.iter().find(|s| &s.name == name))),
        Tab::Images => image_acts(snap, d.selected_image.as_ref().and_then(|id| snap.images.iter().find(|i| &i.id == id))),
        Tab::Volumes => volume_acts(snap, d.selected_volume.as_ref().and_then(|name| snap.volumes.iter().find(|v| &v.name == name))),
        Tab::Networks => network_acts(snap, d.selected_network.as_ref().and_then(|id| snap.networks.iter().find(|n| &n.id == id))),
        Tab::Engine => Vec::new(),
    }
}

fn container_acts(snap: &Snap, c: Option<&Container>) -> Vec<Act> {
    let busy = c.is_some_and(|c| is_busy(snap, &[c.id.as_str(), c.name.as_str()]));
    let base = blocked(snap, c.is_some(), busy);
    let running = c.is_some_and(|c| c.state.is_running());
    let paused = c.is_some_and(|c| c.state == ContainerState::Paused);
    let on = |action: ContainerAction| c.map(|c| Intent::Run(PendingAction::Container { id: c.id.clone(), name: c.name.clone(), action }));
    let not_running = (!running && !paused).then_some(label::docker_why_not_running);
    vec![
        item(Verb::Start, base.or(running.then_some(label::docker_why_running)), on(ContainerAction::Start)),
        item(Verb::Stop, base.or(not_running), on(ContainerAction::Stop)),
        item(Verb::Restart, base.or(not_running), on(ContainerAction::Restart)),
        if paused {
            item(Verb::Unpause, base, on(ContainerAction::Unpause))
        } else {
            item(Verb::Pause, base.or((!running).then_some(label::docker_why_not_running)), on(ContainerAction::Pause))
        },
        item(Verb::Remove, base, on(ContainerAction::Remove { force: running, volumes: false })),
        Act::Sep,
        item(
            Verb::RunImage,
            read_only_reason(snap),
            Some(Intent::Wizard(Wizard::RunImage { image: c.map(|c| c.image.clone()).unwrap_or_default() })),
        ),
        item(Verb::PruneStopped, read_only_reason(snap), Some(Intent::Run(PendingAction::Prune(PruneKind::Containers)))),
    ]
}

/// The order of two containers by column `col` (`desc` as for `table::cmp_opt`: no reading last
/// in both directions, rule 48). `figure(container, col)` gives the CPU (3), memory (4) or network
/// (5) figure, `None` without a reading. A container without a creation time lists last as well.
fn container_order(a: &Container, b: &Container, col: usize, desc: bool, figure: &dyn Fn(&Container, usize) -> Option<f64>) -> Ordering {
    match col {
        0 => cmp_str(&a.name, &b.name),
        1 => a.state.label().cmp(b.state.label()),
        2 => cmp_str(&a.image, &b.image),
        3..=5 => table::cmp_opt(figure(a, col), figure(b, col), desc, |x, y| cmp_f(*x, *y)),
        6 => cmp_str(&ports_text(a), &ports_text(b)),
        7 => table::cmp_opt(a.created, b.created, desc, i64::cmp),
        _ => cmp_str(a.stack.as_deref().unwrap_or(""), b.stack.as_deref().unwrap_or("")),
    }
}

/// The order of two images by column `col`; an unknown number of containers (3) lists last in both directions.
fn image_order(a: &Image, b: &Image, col: usize, desc: bool) -> Ordering {
    match col {
        0 => cmp_str(&a.display_name(), &b.display_name()),
        1 => cmp_str(&a.short_id, &b.short_id),
        2 => a.size.cmp(&b.size),
        3 => table::cmp_opt(a.container_count().value(), b.container_count().value(), desc, u64::cmp),
        _ => a.created.cmp(&b.created),
    }
}

/// The order of two volumes by column `col`; an unknown size (3) or user count (4) lists last in both directions.
fn volume_order(a: &Volume, b: &Volume, col: usize, desc: bool) -> Ordering {
    match col {
        0 => cmp_str(&a.name, &b.name),
        1 => cmp_str(&a.driver, &b.driver),
        2 => cmp_str(&a.mountpoint, &b.mountpoint),
        3 => table::cmp_opt(a.size, b.size, desc, u64::cmp),
        4 => table::cmp_opt(a.ref_count, b.ref_count, desc, i64::cmp),
        _ => cmp_str(a.stack.as_deref().unwrap_or(""), b.stack.as_deref().unwrap_or("")),
    }
}

fn containers(d: &mut DockerUi, icons: &mut IconCache, ui: &mut egui::Ui, rect: Rect, pal: &Palette, lang: Lang) -> Option<Intent> {
    let with_terminal = d.detail.terminals.container_ids();
    let DockerUi { snap, filter, containers: state, selected_container, .. } = d;
    let snap: &Snap = snap;
    let now = now_unix();
    let f: &str = filter.as_str();
    let stat = |c: &Container| snap.stats_last.get(&c.id).copied();
    // Sort keys: `None` for no reading (not running, or no figure yet), which lists last in both directions.
    let desc = state.desc;
    let cpu = |c: &Container| stat(c).filter(|_| c.state.is_running()).and_then(|s| s.cpu().value()).map(f64::from);
    let mem = |c: &Container| stat(c).filter(|_| c.state.is_running()).and_then(|s| s.mem_used().value()).map(|v| v as f64);
    let net = |c: &Container| stat(c).filter(|_| c.state.is_running()).and_then(|s| Some(s.net_rx().value()? + s.net_tx().value()?));
    let states = words::STATES.iter().map(|&s| words::state(lang, s).to_string());
    let cols = with_room(ui, lang, with_room(ui, lang, COLS_CONTAINERS, 1, states), 7, long_ages(lang));
    let from_menu = draw_table(
        ui,
        rect,
        "docker-containers",
        pal,
        lang,
        &cols,
        &PRIORITY_CONTAINERS,
        state,
        selected_container,
        &snap.containers,
        |c| {
            let ports = ports_text(c);
            table::matches(f, &[c.name.as_str(), c.image.as_str(), c.state.label(), words::state(lang, c.state), c.stack.as_deref().unwrap_or(""), ports.as_str()])
        },
        |a, b, col| {
            container_order(a, b, col, desc, &|c, col| match col {
                3 => cpu(c),
                4 => mem(c),
                _ => net(c),
            })
        },
        |c| c.id.clone(),
        |c, col| {
            let busy = busy_label(&snap.busy, &[c.id.as_str(), c.name.as_str()]);
            let dash = || Cell::new("-").dim(pal);
            match col {
                0 => {
                    let mut cell = with_busy(lang, &c.name, busy).mono().color(pal.text);
                    if with_terminal.contains(&c.id) {
                        cell = cell.dot(pal.accent);
                    }
                    if busy.is_some() {
                        cell.dim(pal)
                    } else {
                        cell
                    }
                }
                1 => Cell::new(words::state(lang, c.state)).csv(c.state.label()).dot(state_color(c.state, pal)).color(state_color(c.state, pal)),
                2 => Cell::new(c.image.clone()).mono(),
                // A running container's figure without a reading (the first stats message has
                // no CPU share or rates; a figure the engine does not send) is "—", never 0.
                3 => match stat(c).filter(|_| c.state.is_running()) {
                    Some(s) => match s.cpu().value() {
                        Some(v) => Cell::new(format!("{v:.1}")).heat(v / 100.0),
                        None => Cell::new(NONE_TEXT).dim(pal),
                    },
                    None => dash(),
                },
                4 => match stat(c).filter(|_| c.state.is_running()) {
                    Some(s) => Cell::new(s.mem_used().text(format_bytes)),
                    None => dash(),
                },
                5 => match stat(c).filter(|_| c.state.is_running()) {
                    Some(s) => Cell::new(format!("{} / {}", s.net_rx().text(format_rate), s.net_tx().text(format_rate))),
                    None => dash(),
                },
                6 => Cell::new(ports_text(c)).mono(),
                7 => c.created.map_or_else(|| Cell::new(NONE_TEXT), |t| age(lang, t, now)).dim(pal),
                _ => Cell::new(c.stack.clone().unwrap_or_else(|| "-".into())).dim(pal),
            }
        },
        icons,
        empty_text(snap, label::docker_none_containers),
        &|c: &Container| container_acts(snap, Some(c)),
    );
    from_menu
}

fn stack_acts(snap: &Snap, s: Option<&Stack>) -> Vec<Act> {
    let busy = s.is_some_and(|s| s.containers.iter().any(|id| snap.busy.contains_key(id)));
    let base = blocked(snap, s.is_some(), busy);
    let run = |action: StackAction| s.map(|s| Intent::Run(PendingAction::Stack { name: s.name.clone(), action }));
    let running = s.map_or(0, |s| s.running);
    let local = s.and_then(local_compose_file);
    vec![
        item(Verb::Start, base, run(StackAction::Start)),
        item(Verb::Stop, base.or((running == 0).then_some(label::docker_why_none_running)), run(StackAction::Stop)),
        item(Verb::Restart, base, run(StackAction::Restart)),
        item(Verb::Down, base, run(StackAction::Down { volumes: false })),
        Act::Sep,
        item(
            Verb::ComposeUp,
            read_only_reason(snap),
            Some(Intent::Wizard(Wizard::ComposeUp { stack: s.map(|s| s.name.clone()) })),
        ),
        item(
            Verb::OpenCompose,
            if s.is_none() { Some(label::docker_why_no_row) } else { local.is_none().then_some(label::docker_why_no_compose) },
            local.map(Intent::OpenFile),
        ),
    ]
}

fn stacks(d: &mut DockerUi, icons: &mut IconCache, ui: &mut egui::Ui, rect: Rect, pal: &Palette, lang: Lang) -> Option<Intent> {
    let DockerUi { snap, filter, stacks: state, selected_stack, .. } = d;
    let snap: &Snap = snap;
    let f: &str = filter.as_str();
    let from_menu = draw_table(
        ui,
        rect,
        "docker-stacks",
        pal,
        lang,
        &COLS_STACKS,
        &PRIORITY_STACKS,
        state,
        selected_stack,
        &snap.stacks,
        |s| table::matches(f, &[s.name.as_str(), s.compose_file.as_deref().unwrap_or(""), s.working_dir.as_deref().unwrap_or("")]),
        |a, b, col| match col {
            0 => cmp_str(&a.name, &b.name),
            1 => a.services.len().cmp(&b.services.len()),
            2 => a.running.cmp(&b.running),
            3 => cmp_str(a.compose_file.as_deref().unwrap_or(""), b.compose_file.as_deref().unwrap_or("")),
            _ => cmp_str(a.working_dir.as_deref().unwrap_or(""), b.working_dir.as_deref().unwrap_or("")),
        },
        |s| s.name.clone(),
        |s, col| match col {
            0 => Cell::new(s.name.clone()),
            1 => Cell::new(s.services.len().to_string()),
            2 => Cell::new(format!("{}/{}", s.running, s.total)),
            3 => Cell::new(s.compose_file.clone().unwrap_or_else(|| "-".into())).dim(pal),
            _ => Cell::new(s.working_dir.clone().unwrap_or_else(|| "-".into())).dim(pal),
        },
        icons,
        empty_text(snap, label::docker_none_stacks),
        &|s: &Stack| stack_acts(snap, Some(s)),
    );
    from_menu
}

fn image_acts(snap: &Snap, i: Option<&Image>) -> Vec<Act> {
    let busy = i.is_some_and(|i| is_busy(snap, &[i.id.as_str()]));
    let base = blocked(snap, i.is_some(), busy);
    let name = i.map(|i| i.display_name());
    let on = |intent: fn(String, String) -> PendingAction| {
        i.map(|i| Intent::Run(intent(i.id.clone(), i.display_name())))
    };
    vec![
        item(Verb::Pull, read_only_reason(snap), Some(Intent::Wizard(Wizard::PullImage))),
        item(
            Verb::Run,
            base,
            name.as_ref().map(|n| Intent::Wizard(Wizard::RunImage { image: n.clone() })),
        ),
        item(Verb::Remove, base, on(|id, name| PendingAction::Image { id, name })),
        Act::Sep,
        item(Verb::PruneDangling, read_only_reason(snap), Some(Intent::Run(PendingAction::Prune(PruneKind::Images)))),
        item(Verb::PruneUnused, read_only_reason(snap), Some(Intent::Run(PendingAction::Prune(PruneKind::ImagesAll)))),
    ]
}

fn images(d: &mut DockerUi, icons: &mut IconCache, ui: &mut egui::Ui, rect: Rect, pal: &Palette, lang: Lang) -> Option<Intent> {
    let DockerUi { snap, filter, images: state, selected_image, .. } = d;
    let snap: &Snap = snap;
    let desc = state.desc;
    let now = now_unix();
    let f: &str = filter.as_str();
    let from_menu = draw_table(
        ui,
        rect,
        "docker-images",
        pal,
        lang,
        &with_room(ui, lang, COLS_IMAGES, 4, long_ages(lang)),
        &PRIORITY_IMAGES,
        state,
        selected_image,
        &snap.images,
        |i| table::matches(f, &[i.display_name().as_str(), i.short_id.as_str()]),
        |a, b, col| image_order(a, b, col, desc),
        |i| i.id.clone(),
        |i, col| {
            let busy = busy_label(&snap.busy, &[i.id.as_str()]);
            match col {
                0 => {
                    let name = i.display_name();
                    if name == "<none>" || i.dangling {
                        with_busy(lang, "<none>", busy).dim(pal)
                    } else {
                        let cell = with_busy(lang, &name, busy);
                        if busy.is_some() {
                            cell.dim(pal)
                        } else {
                            cell
                        }
                    }
                }
                1 => Cell::new(i.short_id.clone()).dim(pal),
                2 => Cell::new(format_bytes(i.size)),
                3 => Cell::new(i.container_count().text(|n| n.to_string())),
                _ => age(lang, i.created, now),
            }
        },
        icons,
        empty_text(snap, label::docker_none_images),
        &|i: &Image| image_acts(snap, Some(i)),
    );
    from_menu
}

fn volume_acts(snap: &Snap, v: Option<&Volume>) -> Vec<Act> {
    let busy = v.is_some_and(|v| is_busy(snap, &[v.name.as_str()]));
    let base = blocked(snap, v.is_some(), busy);
    let name = v.map(|v| v.name.clone());
    vec![
        item(Verb::Remove, base, name.clone().map(|name| Intent::Run(PendingAction::Volume { name }))),
        item(
            Verb::Export,
            v.is_none().then_some(label::docker_why_no_row),
            name.map(|volume| Intent::Wizard(Wizard::ExportVolume { volume })),
        ),
        item(Verb::Import, read_only_reason(snap), Some(Intent::Wizard(Wizard::ImportVolume { volume: v.map(|v| v.name.clone()) }))),
        item(Verb::Prune, read_only_reason(snap), Some(Intent::Run(PendingAction::Prune(PruneKind::Volumes)))),
    ]
}

fn volumes(d: &mut DockerUi, icons: &mut IconCache, ui: &mut egui::Ui, rect: Rect, pal: &Palette, lang: Lang) -> Option<Intent> {
    let DockerUi { snap, filter, volumes: state, selected_volume, .. } = d;
    let snap: &Snap = snap;
    let desc = state.desc;
    let f: &str = filter.as_str();
    let from_menu = draw_table(
        ui,
        rect,
        "docker-volumes",
        pal,
        lang,
        &COLS_VOLUMES,
        &PRIORITY_VOLUMES,
        state,
        selected_volume,
        &snap.volumes,
        |v| table::matches(f, &[v.name.as_str(), v.driver.as_str(), v.mountpoint.as_str(), v.stack.as_deref().unwrap_or("")]),
        |a, b, col| volume_order(a, b, col, desc),
        |v| v.name.clone(),
        |v, col| {
            let busy = busy_label(&snap.busy, &[v.name.as_str()]);
            match col {
                0 => {
                    let cell = with_busy(lang, &v.name, busy);
                    if busy.is_some() {
                        cell.dim(pal)
                    } else {
                        cell
                    }
                }
                1 => Cell::new(v.driver.clone()),
                2 => Cell::new(v.mountpoint.clone()).dim(pal),
                3 => Cell::new(v.size.map(format_bytes).unwrap_or_else(|| "-".into())),
                4 => Cell::new(v.ref_count.map(|n| n.to_string()).unwrap_or_else(|| "-".into())),
                _ => Cell::new(v.stack.clone().unwrap_or_else(|| "-".into())),
            }
        },
        icons,
        empty_text(snap, label::docker_none_volumes),
        &|v: &Volume| volume_acts(snap, Some(v)),
    );
    from_menu
}

fn network_acts(snap: &Snap, n: Option<&Network>) -> Vec<Act> {
    let busy = n.is_some_and(|n| is_busy(snap, &[n.id.as_str(), n.name.as_str()]));
    let base = blocked(snap, n.is_some(), busy);
    let builtin = n.is_some_and(|n| n.is_builtin()).then_some(label::docker_why_builtin);
    vec![
        item(Verb::Remove, base.or(builtin), n.map(|n| Intent::Run(PendingAction::Network { id: n.id.clone(), name: n.name.clone() }))),
        item(Verb::Prune, read_only_reason(snap), Some(Intent::Run(PendingAction::Prune(PruneKind::Networks)))),
    ]
}

fn networks(d: &mut DockerUi, icons: &mut IconCache, ui: &mut egui::Ui, rect: Rect, pal: &Palette, lang: Lang) -> Option<Intent> {
    let DockerUi { snap, filter, networks: state, selected_network, .. } = d;
    let snap: &Snap = snap;
    let f: &str = filter.as_str();
    let from_menu = draw_table(
        ui,
        rect,
        "docker-networks",
        pal,
        lang,
        &COLS_NETWORKS,
        &PRIORITY_NETWORKS,
        state,
        selected_network,
        &snap.networks,
        |n| table::matches(f, &[n.name.as_str(), n.driver.as_str(), n.scope.as_str(), n.stack.as_deref().unwrap_or("")]),
        |a, b, col| match col {
            0 => cmp_str(&a.name, &b.name),
            1 => cmp_str(&a.driver, &b.driver),
            2 => cmp_str(&a.scope, &b.scope),
            3 => cmp_str(&a.subnets.join(", "), &b.subnets.join(", ")),
            4 => a.containers.len().cmp(&b.containers.len()),
            _ => cmp_str(a.stack.as_deref().unwrap_or(""), b.stack.as_deref().unwrap_or("")),
        },
        |n| n.id.clone(),
        |n, col| {
            let busy = busy_label(&snap.busy, &[n.id.as_str(), n.name.as_str()]);
            match col {
                0 => {
                    let cell = with_busy(lang, &n.name, busy);
                    if busy.is_some() {
                        cell.dim(pal)
                    } else {
                        cell
                    }
                }
                1 => Cell::new(n.driver.clone()),
                2 => Cell::new(n.scope.clone()).dim(pal),
                3 => Cell::new(if n.subnets.is_empty() { "-".to_string() } else { n.subnets.join(", ") }),
                4 => Cell::new(n.containers.len().to_string()),
                _ => Cell::new(n.stack.clone().unwrap_or_else(|| "-".into())),
            }
        },
        icons,
        empty_text(snap, label::docker_none_networks),
        &|n: &Network| network_acts(snap, Some(n)),
    );
    from_menu
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A narrow table keeps the columns that matter most, in table order; a wide one keeps all.
    #[test]
    fn narrow_tables_drop_the_least_important_columns() {
        assert_eq!(visible_cols(&COLS_CONTAINERS, &PRIORITY_CONTAINERS, 5000.0), (0..9).collect::<Vec<_>>());
        // Name, State, CPU and Memory come first (160 + 90 + 60 + 80), then Image (170) when it fits.
        assert_eq!(visible_cols(&COLS_CONTAINERS, &PRIORITY_CONTAINERS, 420.0), vec![0, 1, 3, 4]);
        assert_eq!(visible_cols(&COLS_CONTAINERS, &PRIORITY_CONTAINERS, 600.0), vec![0, 1, 2, 3, 4]);
        assert_eq!(visible_cols(&COLS_CONTAINERS, &PRIORITY_CONTAINERS, 10.0), vec![0, 1], "the first two always stay");
    }

    /// Destructive actions are the ones drawn as red outlines.
    #[test]
    fn danger_actions() {
        for verb in Verb::ALL {
            // The names say it too, in English.
            assert_eq!(verb.is_danger(), ["Remove", "Down", "Prune"].iter().any(|v| verb.label().show(Lang::En).starts_with(v)), "{verb:?}");
        }
    }

    /// Without a selection the tab offers only what needs no row.
    #[test]
    fn no_selection_leaves_the_actions_that_need_no_row() {
        let d = DockerUi::default();
        let enabled: Vec<Verb> = current_acts(&d)
            .iter()
            .filter_map(|a| match a {
                Act::Item { verb, reason: None, .. } => Some(*verb),
                _ => None,
            })
            .collect();
        assert_eq!(enabled, [Verb::RunImage, Verb::PruneStopped]);
    }

    /// Lists the indices of `items` as the table shows them for column `col` and direction `desc`.
    fn listed<T>(items: &[T], col: usize, desc: bool, cmp: impl Fn(&T, &T, usize, bool) -> Ordering) -> Vec<usize> {
        let mut order: Vec<usize> = (0..items.len()).collect();
        TableState::sorted_by(col, desc).sort(items, &mut order, |a, b, col| cmp(a, b, col, desc));
        order
    }

    /// No reading lists after every figure (0 included) in both directions (rule 48); ties keep
    /// their order. Index: 0 none, 1 = 5, 2 = 0, 3 none, 4 = 9, 5 = 5.
    const FIGS: [Option<u64>; 6] = [None, Some(5), Some(0), None, Some(9), Some(5)];

    #[test]
    fn volumes_list_no_reading_last_both_ways() {
        let vols: Vec<Volume> = FIGS.iter().map(|v| Volume { size: *v, ref_count: v.map(|v| v as i64), ..Default::default() }).collect();
        for col in [3, 4] {
            assert_eq!(listed(&vols, col, false, volume_order), [2, 1, 5, 4, 0, 3], "column {col} ascending");
            assert_eq!(listed(&vols, col, true, volume_order), [4, 1, 5, 2, 0, 3], "column {col} descending");
        }
    }

    #[test]
    fn images_list_unknown_container_count_last_both_ways() {
        let images: Vec<Image> = FIGS.iter().map(|v| Image { containers: v.map_or(-1, |v| v as i64), ..Default::default() }).collect();
        assert_eq!(listed(&images, 3, false, image_order), [2, 1, 5, 4, 0, 3]);
        assert_eq!(listed(&images, 3, true, image_order), [4, 1, 5, 2, 0, 3]);
    }

    #[test]
    fn containers_list_no_reading_last_both_ways() {
        // The figure is the container's created time in the CPU/memory/network columns too.
        let cs: Vec<Container> = FIGS.iter().map(|v| Container { created: v.map(|v| v as i64), ..Default::default() }).collect();
        let figure = |c: &Container, _col: usize| c.created.map(|v| v as f64);
        let order = |a: &Container, b: &Container, col: usize, desc: bool| container_order(a, b, col, desc, &figure);
        for col in [3, 4, 5, 7] {
            assert_eq!(listed(&cs, col, false, order), [2, 1, 5, 4, 0, 3], "column {col} ascending");
            assert_eq!(listed(&cs, col, true, order), [4, 1, 5, 2, 0, 3], "column {col} descending");
        }
    }
}
