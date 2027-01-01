//! Detail aside of the Docker page: the selected object with its actions, and logs, inspect, stats,
//! files and terminal for a container, the merged logs of a stack, or the files of a volume.
//!
//! Engine work runs as [`Task`]s on the worker runtime and log follows as [`LogSession`]s.
//! Both are stopped or cancelled when the selection changes or the engine goes away.

use crate::i18n::{label, Label, Lang};
use crate::tr;
use super::terminal_tab::{body_rect, terminal_tab, TerminalSessions};
use super::tables::{self, Act, Intent};
use super::{now_unix, words, DockerUi, Snap, Tab};
use crate::docker::backend::{err_text, Backend, Engine, NoticeKind, Task, STATS_STEP};
use crate::docker::exec::ExecOptions;
use crate::docker::files::{self, Entry, Target, VolumeBrowser};
use crate::docker::logs::{self, LogBuffer, LogSession, Stream, DEFAULT_TAIL};
use crate::docker::model::{format_bytes, Container, EngineStatus, StatsSample};
use crate::metrics::{Clock, Series, Stamp};
use crate::metrics::reading::NONE_TEXT;
use crate::ui::graph_map;
use crate::process::format_rate;
use crate::ui::icons::IconCache;
use crate::ui::kit;
use crate::ui::table::{self, cmp_str, Cell, Col, TableState};
use crate::ui::terminal::grid_for;
use crate::ui::theme::{self, Palette};
use crate::ui::widgets::{self, Button, ButtonSize, Graph, GraphLine, Icon};
use crate::ui::{App, FrameData};
use eframe::egui::{self, pos2, text::LayoutJob, text::TextFormat, vec2, Align, Align2, Color32, Layout, Rect, RichText, Stroke};
use crate::ui::widgets::ScrollArea029 as _;
use std::cmp::Ordering;
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::Ordering as AtomicOrdering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Height of the toolbars of the logs, inspect and files tabs.
pub(super) const TOOLBAR_H: f32 = 36.0;
/// Height of the line under the files toolbar and the logs footer.
const LINE_H: f32 = 16.0;
/// Width of the key/value column of the stats tab.
const KV_W: f32 = 230.0;
/// Right part of the files toolbar that holds the buttons.
const FILES_BUTTONS_W: f32 = 420.0;
/// Refresh rate while an engine task runs and its result is not yet shown.
const POLL_EVERY: Duration = Duration::from_millis(100);

const FILES_COLS: [Col; 5] = [
    Col::text("Name", 300.0).titled(label::col_name),
    Col::num("Size", 90.0).titled(label::size),
    Col::text("Mode", 110.0).titled(label::docker_file_mode),
    Col::text("Modified", 150.0).titled(label::col_modified),
    Col::text("Link", 200.0).titled(label::docker_file_link),
];

pub(super) type Toasts = Vec<(NoticeKind, String)>;

/// Tab of the detail area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DetailTab {
    #[default]
    Logs,
    Inspect,
    Stats,
    Files,
    Terminal,
}

impl DetailTab {
    fn label(self) -> Label {
        match self {
            DetailTab::Logs => label::docker_tab_logs,
            DetailTab::Inspect => label::docker_tab_inspect,
            DetailTab::Stats => label::docker_tab_stats,
            DetailTab::Files => label::tab_files,
            DetailTab::Terminal => label::docker_tab_terminal,
        }
    }
}

/// The object the detail area describes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    Container(String),
    Stack(String),
    Volume(String),
    Image(String),
    Network(String),
    None,
}

impl Subject {
    /// Tabs that apply to this subject, in strip order.
    fn tabs(&self) -> &'static [DetailTab] {
        match self {
            Subject::Container(_) => &[DetailTab::Logs, DetailTab::Inspect, DetailTab::Stats, DetailTab::Files, DetailTab::Terminal],
            Subject::Stack(_) => &[DetailTab::Logs],
            Subject::Volume(_) => &[DetailTab::Files],
            Subject::Image(_) | Subject::Network(_) | Subject::None => &[],
        }
    }
}

/// One rendered log line, with the source index and label of stack sessions.
struct Row {
    stream: Stream,
    source: Option<(usize, String)>,
    text: String,
}

/// What the cached rows were built from.
#[derive(Clone, Debug, PartialEq)]
struct RowsKey {
    generation: u64,
    len: usize,
    total: u64,
    query: String,
    only: Option<Stream>,
    timestamps: bool,
}

#[derive(Default)]
struct LogsState {
    session: Option<LogSession>,
    session_key: String,
    query: String,
    only: Option<Stream>,
    timestamps: bool,
    paused: bool,
    rows: Arc<Vec<Row>>,
    rows_key: Option<RowsKey>,
}

#[derive(Default)]
struct InspectState {
    task: Option<Task<Result<String, String>>>,
    key: String,
    text: Option<String>,
    error: Option<String>,
}

/// Graph history of one container, copied from the worker, and when each sample was taken.
struct StatsGraphs {
    cpu: Series,
    mem: Series,
    rx: Series,
    tx: Series,
    read: Series,
    write: Series,
    times: VecDeque<Stamp>,
}

impl StatsGraphs {
    /// Where the samples sit in time (#256): by the engine's stamps, a gap where samples are missing.
    fn clock(&self) -> Option<Clock<'_>> {
        Clock::new(&self.times, STATS_STEP)
    }
}

#[derive(Default)]
struct StatsState {
    id: String,
    seq: u64,
    graphs: Option<Arc<StatsGraphs>>,
}

#[derive(Default)]
struct FilesState {
    key: String,
    path: String,
    entries: Vec<Entry>,
    /// Pending directory listing.
    task: Option<Task<Result<Vec<Entry>, String>>>,
    /// Pending download or upload; the message is shown as a toast.
    transfer: Option<Task<Result<String, String>>>,
    /// Helper container of the volume being browsed.
    volume: Option<Arc<VolumeBrowser>>,
    /// Helper container being started for the volume.
    opening: Option<Task<Result<Arc<VolumeBrowser>, String>>>,
    /// Helpers whose subject was left while they were starting; removed once they exist.
    closing: Vec<Task<Result<Arc<VolumeBrowser>, String>>>,
    error: Option<String>,
    table: TableState,
    want_list: bool,
}

/// State of the detail area (tab, logs, inspect, stats and files).
#[derive(Default)]
pub struct DetailState {
    tab: DetailTab,
    logs: LogsState,
    inspect: InspectState,
    stats: StatsState,
    files: FilesState,
    pub terminals: TerminalSessions,
}

impl DetailState {
    /// Ends every terminal session. Call it when the engine changes; sessions belong to the engine.
    pub fn close_terminals(&mut self) {
        self.terminals.close_all();
    }

    /// Stops the log follow, cancels pending reads and closes the volume helper.
    /// Call it when the Docker page is left; the area also calls it when nothing is selected.
    /// Terminal sessions are kept.
    pub fn close(&mut self, engine: Option<&Engine>) {
        self.logs.session = None;
        self.logs.session_key.clear();
        self.logs.rows = Arc::default();
        self.logs.rows_key = None;
        cancel(&mut self.inspect.task);
        self.inspect.key.clear();
        self.inspect.text = None;
        self.inspect.error = None;
        self.files.close(engine);
        self.files.key.clear();
    }
}

impl FilesState {
    /// Cancels the listing, releases the volume helper and resets the view.
    fn close(&mut self, engine: Option<&Engine>) {
        cancel(&mut self.task);
        if let Some(open) = self.opening.take() {
            self.closing.push(open);
        }
        if let Some(vb) = self.volume.take() {
            remove_browser(engine, vb);
        }
        self.entries.clear();
        self.error = None;
        self.want_list = false;
        self.table.selected = None;
        self.reap(engine);
    }

    /// Removes helpers that finished starting after their subject was left.
    fn reap(&mut self, engine: Option<&Engine>) {
        let mut done = Vec::new();
        self.closing.retain_mut(|t| match t.take() {
            Some(Ok(vb)) => {
                done.push(vb);
                false
            }
            Some(Err(_)) => false,
            None => true,
        });
        for vb in done {
            remove_browser(engine, vb);
        }
    }
}

/// One button of the aside.
struct Btn {
    label: Label,
    /// Why it cannot be used right now; `None` means enabled.
    reason: Option<Label>,
    danger: bool,
    /// Starts a new group of actions (a wider gap before it).
    gap: bool,
    action: Option<BtnAction>,
}

enum BtnAction {
    Intent(Intent),
    Tab(DetailTab),
}

/// Where the parts of the aside go.
struct Lay {
    /// Name and details of the object.
    head: Rect,
    buttons: Vec<Rect>,
    tabs: Option<Rect>,
    content: Rect,
}

const BTN_H: f32 = 32.0;
const BTN_GAP: f32 = 6.0;

fn btn_width(p: &egui::Painter, lang: Lang, b: &Btn) -> f32 {
    widgets::text_width(p, b.label.show(lang), theme::semibold(13.0)) + 28.0
}

/// The aside's buttons for the current tab and subject: the tab's actions (nothing but the ones
/// that need no row when there is no selection) and, for a container, Exec and Files.
fn aside_buttons(d: &DockerUi, subject: &Subject) -> Vec<Btn> {
    let snap = &d.snap;
    let running = match subject {
        Subject::Container(id) => snap.containers.iter().any(|c| &c.id == id && c.state.is_running()),
        _ => false,
    };
    let mut out: Vec<Btn> = Vec::new();
    let mut gap = false;
    for a in tables::current_acts(d) {
        match a {
            Act::Sep => gap = true,
            Act::Item { verb, reason, intent } => {
                if *subject == Subject::None && reason.is_some() {
                    continue;
                }
                out.push(Btn { label: verb.label(), reason, danger: verb.is_danger(), gap: std::mem::take(&mut gap), action: intent.map(BtnAction::Intent) });
                if matches!(subject, Subject::Container(_)) && matches!(verb, tables::Verb::Pause | tables::Verb::Unpause) {
                    let exec = if !running {
                        Some(label::docker_why_container)
                    } else if snap.read_only {
                        Some(label::docker_why_context)
                    } else {
                        None
                    };
                    out.push(Btn { label: label::docker_exec, reason: exec, danger: false, gap: false, action: Some(BtnAction::Tab(DetailTab::Terminal)) });
                    out.push(Btn { label: label::tab_files, reason: None, danger: false, gap: false, action: Some(BtnAction::Tab(DetailTab::Files)) });
                }
            }
        }
    }
    out
}

/// Lays the aside out inside `inner`: the head (when there is an object), the buttons (in the
/// head row when they fit beside the name, else in rows below it), the detail tabs and the pane.
fn layout(p: &egui::Painter, lang: Lang, inner: Rect, btns: &[Btn], titled: bool, tabs: bool) -> Lay {
    let head = Rect::from_min_size(inner.min, vec2(inner.width(), if titled { 46.0 } else { 0.0 }));
    let widths: Vec<f32> = btns.iter().map(|b| btn_width(p, lang, b)).collect();
    let single_row = widths.iter().sum::<f32>() + BTN_GAP * btns.len() as f32 + 10.0 * btns.iter().filter(|b| b.gap).count() as f32;
    let (buttons, below) = if titled && !btns.is_empty() && single_row + 260.0 <= inner.width() {
        // Right-aligned in the head row.
        let mut x = inner.right() - single_row + BTN_GAP;
        let rects = btns
            .iter()
            .zip(&widths)
            .map(|(b, w)| {
                if b.gap {
                    x += 10.0;
                }
                let r = Rect::from_min_size(pos2(x, head.top() + 4.0), vec2(*w, BTN_H));
                x += w + BTN_GAP;
                r
            })
            .collect();
        (rects, head.bottom() + 6.0)
    } else {
        let (mut x, mut y) = (0.0, 0.0);
        let mut rects = Vec::new();
        for (b, w) in btns.iter().zip(&widths) {
            if b.gap && x > 0.0 {
                x += 10.0;
            }
            if x > 0.0 && x + w > inner.width() {
                x = 0.0;
                y += BTN_H + BTN_GAP;
            }
            rects.push(Rect::from_min_size(pos2(inner.left() + x, head.bottom() + 8.0 + y), vec2(*w, BTN_H)));
            x += w + BTN_GAP;
        }
        let used = if btns.is_empty() { 0.0 } else { y + BTN_H + 14.0 };
        (rects, head.bottom() + 8.0 + used)
    };
    let tabs = tabs.then(|| Rect::from_min_size(pos2(inner.left(), below), vec2(inner.width(), 36.0)));
    let top = tabs.map(|t| t.bottom() + 10.0).unwrap_or(below);
    Lay { head, buttons, tabs, content: Rect::from_min_max(pos2(inner.left(), top), inner.max) }
}

/// The part of the pane the tab draws into.
fn pane_of(content: Rect, tab: Option<DetailTab>) -> Rect {
    if tab == Some(DetailTab::Terminal) {
        content.shrink(2.0)
    } else {
        content.shrink(10.0)
    }
}

/// Draws the detail aside in `rect`: the selected object's name and actions, the detail tabs and
/// the selected tab. Without a selection it offers the actions that need no row.
pub fn detail_area(app: &mut App, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>) {
    let (pal, lang) = (fd.pal, fd.lang);
    let p = ui.painter().clone();
    widgets::card(&p, rect, &pal);
    let inner = rect.shrink2(vec2(20.0, 16.0));

    if app.docker.ui.snap.status == EngineStatus::Connected {
        let alive: HashSet<&str> = app.docker.ui.snap.containers.iter().map(|c| c.id.as_str()).collect();
        app.docker.ui.detail.terminals.retain(&alive);
    }
    // A list read since connecting: `list_seq` is bumped on every reset, so it cannot tell "not read yet".
    let loaded = app.docker.ui.snap.status == EngineStatus::Connected && app.docker.ui.snap.last_list_at.is_some();
    // Take first: a request whose container is listed must open, never be reported as missing.
    if let Some((id, options)) = app.docker.ui.detail.terminals.take_pending(&app.docker.ui.snap.containers) {
        // The containers table keeps its own selection and writes it back every frame, so it must agree.
        app.docker.ui.selected_container = Some(id.clone());
        app.docker.ui.containers.selected = Some(id.clone());
        app.docker.ui.detail.tab = DetailTab::Terminal;
        app.docker.ui.tab = Tab::Containers;
        // The session opens at the size its terminal body will have, so the first frame does not resize it.
        let subject = Subject::Container(id.clone());
        let lay = layout(&p, lang, inner, &aside_buttons(&app.docker.ui, &subject), true, true);
        let grid = grid_for(ui, body_rect(pane_of(lay.content, Some(DetailTab::Terminal))));
        open_terminal(app, ui, &id, options, grid);
    }
    if let Some(name) = app.docker.ui.detail.terminals.drop_unmatched(&app.docker.ui.snap.containers, loaded) {
        app.docker.ui.toast(NoticeKind::Error, tr!(lang, docker_no_terminal_container, name = name));
    }
    app.docker.ui.detail.terminals.pump();

    let page_tab = app.docker.ui.tab;
    let subject = subject_of(&app.docker.ui);
    let engine = app.docker.backend().and_then(|b| b.engine());
    let btns = aside_buttons(&app.docker.ui, &subject);
    let allowed = subject.tabs();
    let lay = layout(&p, lang, inner, &btns, subject != Subject::None, !allowed.is_empty());

    // Buttons first, so a click is handled even when the pane below has nothing to show.
    let mut clicked_btn: Option<usize> = None;
    for (i, (b, r)) in btns.iter().zip(&lay.buttons).enumerate() {
        ui.scope_builder(egui::UiBuilder::new().max_rect(*r), |ui| {
            let button = if b.danger { Button::danger(b.label.show(lang)) } else { Button::new(b.label.show(lang)) }.size(ButtonSize::Small);
            let resp = ui.add_enabled_ui(b.reason.is_none(), |ui| button.show(ui, &pal)).inner;
            match b.reason {
                Some(why) => {
                    resp.on_disabled_hover_text(why.show(lang));
                }
                None => {
                    if resp.clicked() {
                        clicked_btn = Some(i);
                    }
                }
            }
        });
    }
    let mut btns = btns;
    let chosen = clicked_btn.and_then(|i| btns.swap_remove(i).action);
    if let Some(action) = chosen {
        match action {
            BtnAction::Intent(intent) => tables::act(app, intent),
            BtnAction::Tab(tab) => app.docker.ui.detail.tab = tab,
        }
    }

    if subject == Subject::None {
        app.docker.ui.detail.terminals.set_visible(None);
        app.docker.ui.detail.close(engine.as_ref());
        kit::empty_state(&p, lay.content, &pal, hint(lang, page_tab));
        return;
    }

    let members = match &subject {
        Subject::Stack(name) => stack_members(&app.docker.ui.snap.containers, name),
        _ => Vec::new(),
    };
    let (title, sub) = describe(lang, &subject, &app.docker.ui.snap);
    let running = match &subject {
        Subject::Container(id) => app.docker.ui.snap.containers.iter().any(|c| &c.id == id && c.state.is_running()),
        _ => false,
    };
    let sample: Option<StatsSample> = match &subject {
        Subject::Container(id) => app.docker.ui.snap.stats_last.get(id).copied(),
        _ => None,
    };
    let read_only = app.docker.ui.snap.read_only;
    let marked: &[DetailTab] = match &subject {
        Subject::Container(id) if app.docker.ui.detail.terminals.has_sessions(id) => &[DetailTab::Terminal],
        _ => &[],
    };

    let mut toasts: Toasts = Vec::new();
    let ctx = ui.ctx().clone();
    let state = &mut app.docker.ui.detail;

    // Head: the name in mono, the identity under it.
    let head_w = (lay.head.width() - if lay.buttons.is_empty() || lay.buttons[0].top() > lay.head.bottom() { 0.0 } else { lay.head.right() - lay.buttons[0].left() + 16.0 }).max(120.0);
    widgets::text_fit(&p, lay.head.left_top(), Align2::LEFT_TOP, &title, theme::mono(20.0), pal.text, head_w);
    widgets::text_fit(&p, lay.head.left_top() + vec2(0.0, 30.0), Align2::LEFT_TOP, &sub, theme::mono(12.0), pal.text_faint, head_w);

    let tab = if allowed.contains(&state.tab) { Some(state.tab) } else { allowed.first().copied() };
    let tab = match (tab, lay.tabs) {
        (Some(current), Some(band)) => {
            let labels: Vec<(&str, Option<usize>)> = allowed.iter().map(|t| (t.label().show(lang), None)).collect();
            let selected = allowed.iter().position(|t| *t == current).unwrap_or(0);
            let clicked = widgets::tab_bar(ui, band, &pal, &labels, selected, None);
            mark_tabs(&p, band, &pal, lang, allowed, marked);
            let tab = clicked.map(|i| allowed[i]).unwrap_or(current);
            state.tab = tab;
            Some(tab)
        }
        _ => None,
    };

    // The pane: a well under the tab content.
    let content = lay.content;
    p.rect_filled(content, 6.0, pal.well());
    p.rect_stroke(content, 6.0, Stroke::new(1.0_f32, pal.row_rule()), egui::StrokeKind::Outside);
    let pane = pane_of(content, tab);
    let Some(tab) = tab else {
        // Objects without detail tabs show their facts.
        state.terminals.set_visible(None);
        state.close(engine.as_ref());
        let items = facts(lang, &subject, &app.docker.ui.snap);
        kit::kv_grid(&p, pane, &pal, &items, 110.0, 24.0);
        return;
    };
    let Some(engine) = engine else {
        state.terminals.set_visible(None);
        state.close(None);
        kit::empty_state(&p, content, &pal, tr!(lang, docker_unreachable));
        return;
    };

    // Only the shown terminal session may request repaints.
    let shown_terminal = match (&subject, tab) {
        (Subject::Container(id), DetailTab::Terminal) => Some(id.as_str()),
        _ => None,
    };
    state.terminals.set_visible(shown_terminal);

    match tab {
        DetailTab::Logs => logs_tab(&mut state.logs, &engine, &subject, &members, &title, &ctx, ui, pane, &pal, lang, &mut toasts),
        DetailTab::Inspect => {
            if let Subject::Container(id) = &subject {
                inspect_tab(&mut state.inspect, &engine, id, ui, pane, &pal, lang, &mut toasts);
            }
        }
        DetailTab::Stats => {
            let graphs = match &subject {
                Subject::Container(id) => stats_graphs(&mut state.stats, app.docker.backend.as_ref(), id),
                _ => None,
            };
            stats_tab(app, ui, pane, fd, running, sample, graphs);
        }
        DetailTab::Files => files_tab(&mut state.files, &engine, &subject, running, read_only, &mut app.icons, ui, pane, &pal, lang, &mut toasts),
        DetailTab::Terminal => {
            if let Subject::Container(id) = &subject {
                terminal_tab(&mut state.terminals, &engine, id, &title, running, read_only, &ctx, ui, pane, &pal, lang, &mut toasts);
            }
        }
    }

    for (kind, text) in toasts {
        app.docker.ui.toast(kind, text);
    }
}

/// A green dot on the tabs that have a live session.
fn mark_tabs(p: &egui::Painter, band: Rect, pal: &Palette, lang: Lang, tabs: &[DetailTab], marked: &[DetailTab]) {
    let mut x = band.left();
    for t in tabs {
        // Same widths as `widgets::tab_bar`, which sizes every tab for the Medium weight.
        let w = widgets::text_width(p, t.label().show(lang), theme::semibold(13.0)) + 28.0;
        if marked.contains(t) {
            p.circle_filled(pos2(x + w - 8.0, band.top() + 10.0), 3.0, pal.ok);
        }
        x += w;
    }
}

/// Opens a terminal session of `grid` cells for a container chosen by the start-up request; errors become toasts.
fn open_terminal(app: &mut App, ui: &egui::Ui, id: &str, options: ExecOptions, grid: (usize, usize)) {
    let lang = app.lang();
    let Some(engine) = app.docker.backend().and_then(|b| b.engine()) else {
        app.docker.ui.toast(NoticeKind::Error, tr!(lang, docker_unreachable));
        return;
    };
    if let Err(e) = app.docker.ui.detail.terminals.open(&engine, ui.ctx(), id, options, grid) {
        app.docker.ui.toast(NoticeKind::Error, words::said(lang, &e));
    }
}

/// The subject for the page tab and its selection. Unknown or removed objects give `None`.
fn subject_of(ui: &DockerUi) -> Subject {
    let snap: &Snap = &ui.snap;
    match ui.tab {
        Tab::Containers => match &ui.selected_container {
            Some(id) if snap.containers.iter().any(|c| &c.id == id) => Subject::Container(id.clone()),
            _ => Subject::None,
        },
        Tab::Stacks => match &ui.selected_stack {
            Some(name) if snap.stacks.iter().any(|s| &s.name == name) => Subject::Stack(name.clone()),
            _ => Subject::None,
        },
        Tab::Volumes => match &ui.selected_volume {
            Some(name) if snap.volumes.iter().any(|v| &v.name == name) => Subject::Volume(name.clone()),
            _ => Subject::None,
        },
        Tab::Images => match &ui.selected_image {
            Some(id) if snap.images.iter().any(|i| &i.id == id) => Subject::Image(id.clone()),
            _ => Subject::None,
        },
        Tab::Networks => match &ui.selected_network {
            Some(id) if snap.networks.iter().any(|n| &n.id == id) => Subject::Network(id.clone()),
            _ => Subject::None,
        },
        Tab::Engine => Subject::None,
    }
}

/// Text shown when no object is selected.
fn hint(lang: Lang, tab: Tab) -> &'static str {
    match tab {
        Tab::Containers => tr!(lang, docker_hint_containers),
        Tab::Stacks => tr!(lang, docker_hint_stacks),
        Tab::Volumes => tr!(lang, docker_hint_volumes),
        Tab::Images => tr!(lang, docker_hint_images),
        Tab::Networks => tr!(lang, docker_hint_networks),
        Tab::Engine => "",
    }
}

/// Containers of a stack as (id, source label) pairs, sorted by label.
fn stack_members(containers: &[Container], name: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = containers
        .iter()
        .filter(|c| c.stack.as_deref() == Some(name))
        .map(|c| (c.id.clone(), c.service.clone().unwrap_or_else(|| c.name.clone())))
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// Head text: the name, then a dim line with the identity and state of the object.
fn describe(lang: Lang, subject: &Subject, snap: &Snap) -> (String, String) {
    match subject {
        Subject::Container(id) => match snap.containers.iter().find(|c| &c.id == id) {
            Some(c) => {
                // "Up 3 days (healthy)" reads as "up 3 days (healthy)" after the image.
                let status = if c.status.is_empty() {
                    words::state(lang, c.state).to_string()
                } else {
                    let mut chars = c.status.chars();
                    chars.next().map(|f| f.to_lowercase().collect::<String>() + chars.as_str()).unwrap_or_default()
                };
                (c.name.clone(), format!("{} \u{b7} {} \u{b7} {status}", c.short_id, c.image))
            }
            None => (String::new(), String::new()),
        },
        Subject::Stack(name) => match snap.stacks.iter().find(|s| &s.name == name) {
            Some(s) => (name.clone(), tr!(lang, docker_a_stack, services = services_text(lang, s.services.len()), running = s.running.to_string(), all = s.total.to_string())),
            None => (name.clone(), tr!(lang, docker_stack_only).into()),
        },
        Subject::Volume(name) => {
            let driver = snap.volumes.iter().find(|v| &v.name == name).map(|v| v.driver.clone()).unwrap_or_default();
            (name.clone(), tr!(lang, docker_a_volume, driver = driver))
        }
        Subject::Image(id) => match snap.images.iter().find(|i| &i.id == id) {
            Some(i) => (i.display_name(), format!("{} \u{b7} {}", i.short_id, format_bytes(i.size))),
            None => (String::new(), String::new()),
        },
        Subject::Network(id) => match snap.networks.iter().find(|n| &n.id == id) {
            Some(n) => (n.name.clone(), format!("{} \u{b7} {} \u{b7} {}", n.short_id, n.driver, n.scope)),
            None => (String::new(), String::new()),
        },
        Subject::None => (String::new(), String::new()),
    }
}

/// The facts of an image or network, for the pane of an object without detail tabs.
fn facts(lang: Lang, subject: &Subject, snap: &Snap) -> Vec<(String, String, bool, Option<Color32>)> {
    let yes_no = |b: bool| if b { tr!(lang, docker_fact_yes) } else { tr!(lang, docker_fact_no) }.to_string();
    let or_dash = |s: String| if s.is_empty() { "-".to_string() } else { s };
    let row = |k: &str, v: String| (k.to_string(), v, true, None);
    match subject {
        Subject::Image(id) => snap
            .images
            .iter()
            .find(|i| &i.id == id)
            .map(|i| {
                let tags: Vec<&str> = i.repo_tags.iter().map(String::as_str).filter(|t| *t != "<none>:<none>").collect();
                vec![
                    row(tr!(lang, docker_col_id), i.short_id.clone()),
                    row(tr!(lang, docker_fact_tags), or_dash(tags.join(", "))),
                    row(tr!(lang, size), format_bytes(i.size)),
                    row(tr!(lang, containers), i.container_count().text(|n| n.to_string())),
                    row(tr!(lang, docker_fact_created), words::age(lang, i.created, now_unix())),
                    row(tr!(lang, docker_fact_dangling), yes_no(i.dangling)),
                ]
            })
            .unwrap_or_default(),
        Subject::Network(id) => snap
            .networks
            .iter()
            .find(|n| &n.id == id)
            .map(|n| {
                vec![
                    row(tr!(lang, docker_col_driver), n.driver.clone()),
                    row(tr!(lang, docker_col_scope), n.scope.clone()),
                    row(tr!(lang, docker_col_subnets), or_dash(n.subnets.join(", "))),
                    row(tr!(lang, docker_fact_gateways), or_dash(n.gateways.join(", "))),
                    row(tr!(lang, docker_fact_internal), yes_no(n.internal)),
                    row(tr!(lang, docker_fact_attachable), yes_no(n.attachable)),
                    row("IPv6", yes_no(n.ipv6)),
                    row(tr!(lang, containers), or_dash(n.containers.join(", "))),
                    row(tr!(lang, docker_col_stack), or_dash(n.stack.clone().unwrap_or_default())),
                ]
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Cancels a task that is no longer wanted. Its result is dropped with the handle.
fn cancel<T: Send + 'static>(task: &mut Option<Task<T>>) {
    if let Some(t) = task.take() {
        t.abort();
    }
}

/// Force-removes a volume helper on the runtime. Without an engine the helper is only released.
fn remove_browser(engine: Option<&Engine>, vb: Arc<VolumeBrowser>) {
    if let Some(e) = engine {
        let docker = e.docker.clone();
        drop(e.runtime.spawn(async move { vb.close(&docker).await }));
    }
}

/// Logs tab: filter, stream and timestamp settings, pause, clear and save; then the lines.
#[allow(clippy::too_many_arguments)]
fn logs_tab(
    state: &mut LogsState,
    engine: &Engine,
    subject: &Subject,
    members: &[(String, String)],
    name: &str,
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    rect: Rect,
    pal: &Palette,
    lang: Lang,
    toasts: &mut Toasts,
) {
    let key = match subject {
        Subject::Container(id) => format!("container:{id}"),
        Subject::Stack(stack) => format!("stack:{stack}:{}", members.iter().map(|m| m.0.as_str()).collect::<Vec<_>>().join(",")),
        _ => String::new(),
    };
    if state.session_key != key || state.session.is_none() {
        state.session = None;
        state.session_key = key;
        state.rows = Arc::default();
        state.rows_key = None;
        let repaint = ctx.clone();
        let on_change = move || repaint.request_repaint();
        state.session = match subject {
            Subject::Stack(_) => Some(LogSession::stack(engine, members, DEFAULT_TAIL, on_change)),
            Subject::Container(id) => Some(LogSession::container(engine, id, DEFAULT_TAIL, on_change)),
            _ => None,
        };
    }

    // Narrow panes (the aside) put the stream filter on its own row above the buttons.
    let narrow = rect.width() < 600.0;
    let bar_h = if narrow { 2.0 * TOOLBAR_H + 4.0 } else { TOOLBAR_H };
    let split = kit::vsplit(rect, &[bar_h, -1.0, LINE_H], 4.0);
    let bars = if narrow { kit::vsplit(split[0], &[TOOLBAR_H, TOOLBAR_H], 4.0) } else { vec![split[0], split[0]] };
    let mut clear = false;
    let mut save = false;
    let stream = match state.only {
        None => 0,
        Some(Stream::Stdout) => 1,
        Some(Stream::Stderr) => 2,
    };
    let filter_w = if narrow { (rect.width() - 190.0).max(110.0) } else { 200.0 };
    let (query, only, timestamps, paused) = (&mut state.query, &mut state.only, &mut state.timestamps, &mut state.paused);
    let mut buttons = |ui: &mut egui::Ui| {
        ui.add_space(8.0);
        widgets::toggle(ui, timestamps, pal);
        ui.label(RichText::new(tr!(lang, docker_log_times)).font(theme::ui(13.0)).color(pal.text_dim));
        if Button::new(if *paused { tr!(lang, docker_log_resume) } else { tr!(lang, docker_pause) }).size(ButtonSize::Small).show(ui, pal).clicked() {
            *paused = !*paused;
        }
        if Button::new(tr!(lang, docker_log_clear)).size(ButtonSize::Small).show(ui, pal).clicked() {
            clear = true;
        }
        if Button::new(tr!(lang, docker_save_as)).size(ButtonSize::Small).show(ui, pal).clicked() {
            save = true;
        }
    };
    kit::row_ui(ui, bars[0], |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        widgets::search_box(ui, query, tr!(lang, docker_filter), filter_w, pal);
        if let Some(i) = widgets::segmented(ui, &[tr!(lang, view_all), "stdout", "stderr"], stream, pal, false) {
            *only = [None, Some(Stream::Stdout), Some(Stream::Stderr)][i];
        }
        if !narrow {
            buttons(ui);
        }
    });
    if narrow {
        kit::row_ui(ui, bars[1], |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            buttons(ui);
        });
    }

    if clear {
        if let Some(s) = &state.session {
            lock(&s.buffer).clear();
        }
    }
    if save {
        if let Some(s) = &state.session {
            if let Some(path) = kit::ask_for_file(|| rfd::FileDialog::new().set_file_name(format!("{name}.log")).add_filter(tr!(lang, docker_log_file), &["log", "txt"]).save_file()) {
                let buf = lock(&s.buffer);
                match logs::save(&buf, &path, &state.query, state.only, state.timestamps, !s.sources.is_empty()) {
                    Ok(n) => toasts.push((NoticeKind::Success, tr!(lang, docker_log_saved, n = n as u64, path = path.display().to_string()))),
                    Err(e) => toasts.push((NoticeKind::Error, tr!(lang, docker_save_failed, error = e.to_string()))),
                }
            }
        }
    }

    let rows = rows_of(state);
    let row_h = ui.fonts_mut(|f| f.row_height(&theme::mono(11.5))) + 2.0;
    let paused = state.paused;
    let body = split[1];
    ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("docker-detail-logs")
            .stick_to_bottom(!paused)
            .auto_shrink([false, false])
            .show_rows_029(ui, [false, true], row_h, rows.len(), |ui, range| {
                for row in &rows[range] {
                    let mut job = LayoutJob::default();
                    if let Some((idx, label)) = &row.source {
                        job.append(&format!("[{label}] "), 0.0, TextFormat::simple(theme::mono(11.5), kit::category_color(pal, *idx)));
                    }
                    let color = log_color(&row.text, row.stream, pal);
                    job.append(&row.text, 0.0, TextFormat::simple(theme::mono(11.5), color));
                    job.wrap.max_width = f32::INFINITY;
                    ui.label(job);
                }
            });
    });

    let (total_len, dropped, error) = match &state.session {
        Some(s) => {
            let b = lock(&s.buffer);
            (b.len(), b.dropped, lock(&s.error).clone())
        }
        None => (0, 0, None),
    };
    let p = ui.painter();
    p.text(
        pos2(split[2].left(), split[2].center().y),
        Align2::LEFT_CENTER,
        tr!(lang, docker_log_lines, all = total_len.to_string(), dropped = dropped.to_string(), shown = rows.len().to_string()),
        theme::ui(12.0),
        pal.text_faint,
    );
    if let Some(e) = error {
        p.text(pos2(split[2].right(), split[2].center().y), Align2::RIGHT_CENTER, words::said(lang, &e), theme::ui(12.0), pal.warn);
    }
}

/// Colour of a log line: errors and warnings are tinted, other lines are code text (stderr in the
/// warning colour).
fn log_color(text: &str, stream: Stream, pal: &Palette) -> Color32 {
    let st = theme::status(pal);
    if text.contains("ERROR") {
        st.danger_text
    } else if text.contains("WARN") {
        st.yellow
    } else if stream == Stream::Stderr {
        st.warn
    } else {
        pal.text_code()
    }
}

/// The filtered lines of the session, rebuilt only when the buffer or the filter changed.
fn rows_of(state: &mut LogsState) -> Arc<Vec<Row>> {
    let Some(s) = &state.session else {
        return Arc::default();
    };
    let buf: MutexGuard<'_, LogBuffer> = lock(&s.buffer);
    let key = RowsKey {
        generation: s.generation.load(AtomicOrdering::Relaxed),
        len: buf.len(),
        total: buf.total,
        query: state.query.clone(),
        only: state.only,
        timestamps: state.timestamps,
    };
    if state.rows_key.as_ref() == Some(&key) {
        return state.rows.clone();
    }
    let sources = &s.sources;
    let rows: Vec<Row> = buf
        .iter()
        .filter(|line| logs::matches(line, &key.query, key.only))
        .map(|line| Row {
            stream: line.stream,
            source: line.source.as_ref().map(|name| (sources.iter().position(|x| x == name).unwrap_or(0), name.clone())),
            text: logs::render(line, key.timestamps, false),
        })
        .collect();
    drop(buf);
    state.rows = Arc::new(rows);
    state.rows_key = Some(key);
    state.rows.clone()
}

fn spawn_inspect(engine: &Engine, id: &str) -> Task<Result<String, String>> {
    let docker = engine.docker.clone();
    let id = id.to_string();
    Task::spawn(&engine.runtime, async move {
        let info = docker.inspect_container(id.as_str(), None).await.map_err(|e| err_text(&e))?;
        serde_json::to_string_pretty(&info).map_err(|e| e.to_string())
    })
}

/// Inspect tab: the container's inspect output as pretty JSON.
#[allow(clippy::too_many_arguments)]
fn inspect_tab(state: &mut InspectState, engine: &Engine, id: &str, ui: &mut egui::Ui, rect: Rect, pal: &Palette, lang: Lang, toasts: &mut Toasts) {
    let mut start = false;
    if state.key != id {
        cancel(&mut state.task);
        state.key = id.to_string();
        state.text = None;
        state.error = None;
        start = true;
    }
    if let Some(res) = state.task.as_mut().and_then(|t| t.take()) {
        state.task = None;
        match res {
            Ok(text) => {
                state.text = Some(text);
                state.error = None;
            }
            Err(e) => {
                state.text = None;
                state.error = Some(e);
            }
        }
    }

    let split = kit::vsplit(rect, &[TOOLBAR_H, -1.0], 4.0);
    let mut refresh = false;
    let mut copy = false;
    kit::row_ui(ui, split[0], |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if widgets::button(ui, tr!(lang, refresh), pal, Some(Icon::Refresh)).clicked() {
            refresh = true;
        }
        if widgets::button(ui, tr!(lang, copy), pal, None).clicked() {
            copy = true;
        }
    });
    if copy {
        if let Some(text) = &state.text {
            ui.ctx().copy_text(text.clone());
            toasts.push((NoticeKind::Success, tr!(lang, docker_inspect_copied).to_string()));
        }
    }
    if (start || refresh) && state.task.is_none() {
        state.task = Some(spawn_inspect(engine, id));
    }
    if state.task.is_some() {
        ui.ctx().request_repaint_after(POLL_EVERY);
    }

    let body = split[1];
    ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
        if let Some(text) = &state.text {
            egui::ScrollArea::both().id_salt("docker-detail-inspect").auto_shrink([false, false]).show_029(ui, [true, true], |ui| {
                ui.add(egui::Label::new(RichText::new(text.as_str()).font(theme::mono(11.5)).color(pal.text_code())));
            });
        } else if let Some(e) = &state.error {
            ui.painter().text(pos2(body.left() + 4.0, body.top() + 8.0), Align2::LEFT_TOP, words::said(lang, e), theme::ui(12.5), pal.warn);
        } else {
            kit::empty_state(ui.painter(), body, pal, tr!(lang, docker_loading));
        }
    });
}

/// Copies the stats history of the container from the worker when it changed.
fn stats_graphs(state: &mut StatsState, backend: Option<&Backend>, id: &str) -> Option<Arc<StatsGraphs>> {
    let b = backend?;
    let shared = lock(&b.shared);
    if state.id != id || state.seq != shared.stats_seq {
        state.graphs = shared.stats.get(id).map(|s| {
            Arc::new(StatsGraphs {
                cpu: s.cpu.clone(),
                mem: s.mem_pct.clone(),
                rx: s.net_rx.clone(),
                tx: s.net_tx.clone(),
                read: s.blk_read.clone(),
                write: s.blk_write.clone(),
                times: s.times.clone(),
            })
        });
        state.id = id.to_string();
        state.seq = shared.stats_seq;
    }
    state.graphs.clone()
}

/// Stats tab: key/value figures on the left, four history graphs on the right.
fn stats_tab(app: &App, ui: &egui::Ui, rect: Rect, fd: &FrameData<'_>, running: bool, sample: Option<StatsSample>, graphs: Option<Arc<StatsGraphs>>) {
    let (pal, lang) = (fd.pal, fd.lang);
    let p = ui.painter().clone();
    let (Some(s), true) = (sample, running) else {
        let text = if running { tr!(lang, docker_stats_waiting) } else { tr!(lang, docker_stats_stopped) };
        kit::empty_state(&p, rect, &pal, text);
        return;
    };
    // A figure the engine did not send, and the rates and CPU share of the first message, are no
    // reading: a dash, never 0 (#256).
    let pct = |v: f32| format!("{v:.1} %");
    let items: Vec<(String, String, bool, Option<egui::Color32>)> = vec![
        ("CPU".to_string(), s.cpu().text(pct)),
        (tr!(lang, strip_memory).to_string(), format!("{} / {}", s.mem_used().text(format_bytes), s.mem_limit().text(format_bytes))),
        (tr!(lang, docker_memory_percent).to_string(), s.mem_pct().text(pct)),
        (tr!(lang, docker_net_rx).to_string(), s.net_rx().text(format_rate)),
        (tr!(lang, docker_net_tx).to_string(), s.net_tx().text(format_rate)),
        (tr!(lang, docker_block_read).to_string(), s.blk_read().text(format_rate)),
        (tr!(lang, docker_block_write).to_string(), s.blk_write().text(format_rate)),
        ("PIDs".to_string(), s.pids().text(|v| v.to_string())),
    ]
    .into_iter()
    .map(|(k, v)| (k, v, true, None))
    .collect();
    // The aside is narrow: the figures go above the graphs instead of beside them.
    let narrow = rect.width() < 560.0;
    let (left, right) = if narrow {
        let h = items.len() as f32 * 22.0;
        (Rect::from_min_size(rect.min, vec2(rect.width(), h)), Rect::from_min_max(pos2(rect.left(), rect.top() + h + 12.0), rect.max))
    } else {
        let left = Rect::from_min_size(rect.min, vec2(KV_W, rect.height()));
        (left, Rect::from_min_max(pos2(left.right() + 16.0, rect.top()), rect.max))
    };
    kit::kv_grid(&p, left, &pal, &items, 96.0, 22.0);

    let Some(g) = graphs else {
        kit::empty_state(&p, right, &pal, tr!(lang, docker_stats_waiting));
        return;
    };
    let rows = kit::vsplit(right, &[-1.0, -1.0], 14.0);
    let top = kit::hsplit(rows[0], &[1.0, 1.0], 16.0);
    let bottom = kit::hsplit(rows[1], &[1.0, 1.0], 16.0);

    // The value above each graph is its newest drawn sample (rule 31), a dash without a reading,
    // and a dash too where the figure beside it has none: a stalled stream (rule 70) is not drawn
    // as a current value in one place and as no reading in another; the lines keep what they drew.
    let now = |s: &Series| graph_map::current(&s.values);
    let pct_now = |s: &Series, live: bool| now(s).filter(|_| live).map_or_else(|| NONE_TEXT.to_string(), pct);
    let rate_now = |s: &Series, live: bool| now(s).filter(|_| live).map_or_else(|| NONE_TEXT.to_string(), |v| format_rate(v as f64));
    let clock = g.clock();
    let cpu = [GraphLine { series: &g.cpu, color: fd.metric("cpu"), range: (0.0, 100.0) }];
    graph_cell(app, ui, top[0], fd, tr!(lang, docker_col_cpu), &pct_now(&g.cpu, s.cpu().value().is_some()), cpu.into(), clock);
    let mem = [GraphLine { series: &g.mem, color: fd.metric("memory"), range: (0.0, 100.0) }];
    graph_cell(app, ui, top[1], fd, tr!(lang, docker_memory_percent), &pct_now(&g.mem, s.mem_pct().value().is_some()), mem.into(), clock);

    let net_max = graph_map::peak(&g.rx.values, 0.0).max(graph_map::peak(&g.tx.values, 0.0)).max(1024.0);
    let net_color = fd.metric("network");
    let net = [
        GraphLine { series: &g.rx, color: net_color, range: (0.0, net_max) },
        GraphLine { series: &g.tx, color: theme::lighten(net_color, 0.35), range: (0.0, net_max) },
    ];
    graph_cell(app, ui, bottom[0], fd, tr!(lang, docker_graph_net), &format!("{} / {}", rate_now(&g.rx, s.net_rx().value().is_some()), rate_now(&g.tx, s.net_tx().value().is_some())), net.into(), clock);

    let disk_max = graph_map::peak(&g.read.values, 0.0).max(graph_map::peak(&g.write.values, 0.0)).max(1024.0);
    let disk_color = fd.metric("disk");
    let disk = [
        GraphLine { series: &g.read, color: disk_color, range: (0.0, disk_max) },
        GraphLine { series: &g.write, color: theme::lighten(disk_color, 0.35), range: (0.0, disk_max) },
    ];
    graph_cell(app, ui, bottom[1], fd, tr!(lang, docker_graph_block), &format!("{} / {}", rate_now(&g.read, s.blk_read().value().is_some()), rate_now(&g.write, s.blk_write().value().is_some())), disk.into(), clock);
}

/// One graph with a title and the current value above it.
#[allow(clippy::too_many_arguments)]
fn graph_cell(app: &App, ui: &egui::Ui, rect: Rect, fd: &FrameData<'_>, title: &str, value: &str, lines: Vec<GraphLine<'_>>, clock: Option<Clock<'_>>) {
    // In the smallest window the figures take all the height; a graph with none cannot be drawn.
    if rect.height() < 40.0 {
        return;
    }
    let p = ui.painter().clone();
    let named = p.text(pos2(rect.left(), rect.top()), Align2::LEFT_TOP, title, theme::ui(12.0), fd.pal.text_dim);
    // The figures of the container say the value too, so it gives way.
    if named.right() + 8.0 + widgets::text_width(&p, value, theme::mono(12.0)) <= rect.right() {
        p.text(pos2(rect.right(), rect.top()), Align2::RIGHT_TOP, value, theme::mono(12.0), fd.pal.text);
    }
    let area = Rect::from_min_max(pos2(rect.left(), rect.top() + 18.0), rect.max);
    // The stats arrive from the engine on their own clock: not moved by the sampler's phase, and
    // placed by when the engine took each sample (#256), with a gap where samples are missing.
    let mut g: Graph<'_> = app.graph(lines, fd).unsynced();
    g.clock = clock;
    widgets::draw_graph(&p, area, &g);
}

fn cmp_entry(a: &Entry, b: &Entry, col: usize, desc: bool) -> Ordering {
    match col {
        0 => cmp_str(&a.name, &b.name),
        // No size, mode or time (the listing gave none, rule 69) lists last in both directions (rule 48).
        1 => table::cmp_opt(a.size, b.size, desc, u64::cmp),
        2 => table::cmp_opt(a.mode.as_deref(), b.mode.as_deref(), desc, |x, y| cmp_str(x, y)),
        3 => table::cmp_opt(a.modified.as_deref(), b.modified.as_deref(), desc, |x, y| cmp_str(x, y)),
        _ => cmp_str(a.link_target.as_deref().unwrap_or(""), b.link_target.as_deref().unwrap_or("")),
    }
}

/// Target of file operations for the subject.
fn target_of(subject: &Subject, running: bool) -> Option<Target> {
    match subject {
        Subject::Container(id) => Some(Target::Container { id: id.clone(), running }),
        Subject::Volume(name) => Some(Target::Volume { name: name.clone() }),
        _ => None,
    }
}

/// Files tab: breadcrumb and actions, then the directory listing.
#[allow(clippy::too_many_arguments)]
fn files_tab(
    state: &mut FilesState,
    engine: &Engine,
    subject: &Subject,
    running: bool,
    read_only: bool,
    icons: &mut IconCache,
    ui: &mut egui::Ui,
    rect: Rect,
    pal: &Palette,
    lang: Lang,
    toasts: &mut Toasts,
) {
    let key = match subject {
        Subject::Container(id) => format!("container:{id}"),
        Subject::Volume(name) => format!("volume:{name}"),
        _ => String::new(),
    };
    if state.key != key {
        state.close(Some(engine));
        state.key = key;
        state.path = "/".to_string();
        state.want_list = true;
    }
    state.reap(Some(engine));

    if let Some(res) = state.opening.as_mut().and_then(|t| t.take()) {
        state.opening = None;
        match res {
            Ok(vb) => state.volume = Some(vb),
            Err(e) => {
                state.error = Some(e);
                state.want_list = false;
            }
        }
    }
    if let Some(res) = state.task.as_mut().and_then(|t| t.take()) {
        state.task = None;
        match res {
            Ok(list) => {
                state.entries = list;
                state.error = None;
            }
            Err(e) => {
                state.entries.clear();
                state.error = Some(e);
            }
        }
    }
    if let Some(res) = state.transfer.as_mut().and_then(|t| t.take()) {
        state.transfer = None;
        state.want_list = true;
        match res {
            Ok(msg) => toasts.push((NoticeKind::Success, msg)),
            Err(e) => toasts.push((NoticeKind::Error, words::said(lang, &e))),
        }
    }

    if state.want_list && state.task.is_none() {
        let docker = engine.docker.clone();
        let path = state.path.clone();
        match subject {
            Subject::Volume(name) => {
                if let Some(vb) = state.volume.clone() {
                    state.task = Some(Task::spawn(&engine.runtime, async move { vb.list(&docker, &path).await }));
                    state.want_list = false;
                } else if state.opening.is_none() {
                    let name = name.clone();
                    state.opening = Some(Task::spawn(&engine.runtime, async move { VolumeBrowser::open(&docker, &name).await.map(Arc::new) }));
                }
            }
            Subject::Container(id) => {
                let target = Target::Container { id: id.clone(), running };
                state.task = Some(Task::spawn(&engine.runtime, async move { files::list_dir(&docker, &target, &path).await }));
                state.want_list = false;
            }
            _ => {}
        }
    }
    let transfer_busy = state.transfer.is_some();
    if state.task.is_some() || state.opening.is_some() || transfer_busy {
        ui.ctx().request_repaint_after(POLL_EVERY);
    }

    // Narrow panes (the aside) put the buttons on a row of their own under the path.
    let narrow = rect.width() < 640.0;
    let bar_h = if narrow { 2.0 * TOOLBAR_H + 4.0 } else { TOOLBAR_H };
    let split = kit::vsplit(rect, &[bar_h, LINE_H, -1.0], 4.0);
    let (left, right) = if narrow {
        let rows = kit::vsplit(split[0], &[TOOLBAR_H, TOOLBAR_H], 4.0);
        (rows[0], rows[1])
    } else {
        let right = Rect::from_min_max(pos2(split[0].right() - FILES_BUTTONS_W, split[0].top()), split[0].max);
        (Rect::from_min_max(split[0].min, pos2(right.left(), split[0].bottom())), right)
    };
    let path = state.path.clone();
    let mut nav: Option<String> = None;
    let mut refresh = false;
    let mut download = false;
    let mut upload = false;
    let mut up = false;
    let has_selection = state.table.selected.is_some();
    let idle = !transfer_busy;

    kit::row_ui(ui, left, |ui| {
        ui.set_clip_rect(left);
        ui.spacing_mut().item_spacing.x = 2.0;
        if ui.link("/").clicked() {
            nav = Some("/".to_string());
        }
        let mut acc = "/".to_string();
        for seg in path.split('/').filter(|s| !s.is_empty()) {
            if acc != "/" {
                ui.label(RichText::new("/").font(theme::ui(13.0)).color(pal.text_faint));
            }
            acc = files::join(&acc, seg);
            if ui.link(seg).clicked() {
                nav = Some(acc.clone());
            }
        }
    });
    kit::row_ui(ui, right, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_enabled_ui(idle && !read_only, |ui| {
                if widgets::button(ui, tr!(lang, docker_upload), pal, None).clicked() {
                    upload = true;
                }
            });
            ui.add_enabled_ui(idle && has_selection, |ui| {
                if widgets::button(ui, tr!(lang, docker_download), pal, None).clicked() {
                    download = true;
                }
            });
            if widgets::button(ui, tr!(lang, refresh), pal, Some(Icon::Refresh)).clicked() {
                refresh = true;
            }
            ui.add_enabled_ui(path != "/", |ui| {
                if widgets::button(ui, tr!(lang, docker_folder_up), pal, None).clicked() {
                    up = true;
                }
            });
        });
    });
    if up {
        nav = Some(files::parent(&path));
    }
    if refresh {
        state.want_list = true;
    }

    let status = if let Some(e) = &state.error {
        Some(words::said(lang, e))
    } else if transfer_busy {
        Some(tr!(lang, docker_working).to_string())
    } else if state.task.is_some() || state.opening.is_some() {
        Some(tr!(lang, docker_loading).to_string())
    } else {
        None
    };
    if let Some(text) = status {
        let color = if state.error.is_some() { pal.warn } else { pal.text_dim };
        ui.painter().text(pos2(split[1].left() + 2.0, split[1].center().y), Align2::LEFT_CENTER, text, theme::ui(12.0), color);
    }

    let target = target_of(subject, running);
    if download {
        if let (Some(sel), Some(target)) = (state.table.selected.clone(), target.clone()) {
            if let Some(dir) = kit::ask_for_file(|| rfd::FileDialog::new().pick_folder()) {
                let docker = engine.docker.clone();
                state.transfer = Some(Task::spawn(&engine.runtime, async move {
                    files::download(&docker, &target, &sel, &dir).await.map(|p: PathBuf| tr!(lang, docker_downloaded, path = p.display().to_string()))
                }));
            }
        }
    }
    if upload {
        if let Some(target) = target.clone() {
            if let Some(local) = kit::ask_for_file(|| rfd::FileDialog::new().pick_file()) {
                let docker = engine.docker.clone();
                let dest = path.clone();
                let name = local.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                state.transfer = Some(Task::spawn(&engine.runtime, async move {
                    files::upload(&docker, &target, &local, &dest).await.map(|_| tr!(lang, docker_uploaded, name = name, path = dest))
                }));
            }
        }
    }

    let entries = &state.entries;
    let mut order: Vec<usize> = (0..entries.len()).collect();
    let desc = state.table.desc;
    state.table.sort(entries, &mut order, |a, b, col| cmp_entry(a, b, col, desc));
    let key_of = |i: usize| entries[i].path.clone();
    let cell_of = |i: usize, col: usize| {
        let e = &entries[i];
        match col {
            0 => {
                let text = if e.is_dir { format!("{}/", e.name) } else { e.name.clone() };
                let c = Cell::new(text);
                if e.is_dir {
                    c.color(pal.accent)
                } else {
                    c
                }
            }
            // A header field the archive did not give is "—", never "0 B" or 1970 (rule 69).
            1 => Cell::new(if e.is_dir { "-".to_string() } else { e.size.map_or_else(|| NONE_TEXT.to_string(), format_bytes) }).dim(pal),
            2 => Cell::new(e.mode.clone().unwrap_or_else(|| NONE_TEXT.to_string())).dim(pal),
            3 => Cell::new(e.modified.clone().unwrap_or_else(|| NONE_TEXT.to_string())).dim(pal),
            _ => Cell::new(e.link_target.as_deref().map(|t| format!("-> {t}")).unwrap_or_default()).dim(pal),
        }
    };
    if entries.is_empty() {
        let text = if state.task.is_some() || state.opening.is_some() { tr!(lang, docker_loading) } else { tr!(lang, docker_folder_empty) };
        kit::empty_state(ui.painter(), split[2], pal, text);
    } else {
        let activated = table::show(ui, split[2], "docker-detail-files", pal, lang, &FILES_COLS, &order, &mut state.table, &key_of, &cell_of, icons);
        if let Some(i) = activated {
            let e = &entries[i];
            if e.is_dir {
                nav = Some(e.path.clone());
            }
        }
    }

    if let Some(next) = nav {
        if next != state.path {
            state.path = next;
            state.want_list = true;
            state.table.selected = None;
            state.error = None;
        }
    }
}

/// "1 service", "N services" (#322): a stack's subtitle.
fn services_text(lang: Lang, n: usize) -> String {
    tr!(lang, docker_stack_services, n = n as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_services_words() {
        assert_eq!([0, 1, 2].map(|n| services_text(Lang::En, n)), ["0 services", "1 service", "2 services"]);
    }

    /// A file without a size, mode or time lists after every entry with one in both directions
    /// (rule 48); ties keep their order. Index: 0 none, 1 = 5, 2 = 0, 3 none, 4 = 9, 5 = 5.
    #[test]
    fn entries_list_no_reading_last_both_ways() {
        let entries: Vec<Entry> = [None, Some(5u64), Some(0), None, Some(9), Some(5)]
            .iter()
            .map(|v| Entry {
                name: String::new(),
                path: String::new(),
                is_dir: false,
                is_symlink: false,
                size: *v,
                mode: v.map(|v| format!("m{v}")),
                modified: v.map(|v| format!("2026-01-0{v}")),
                link_target: None,
            })
            .collect();
        for col in [1, 2, 3] {
            for (desc, want) in [(false, [2, 1, 5, 4, 0, 3]), (true, [4, 1, 5, 2, 0, 3])] {
                let mut order: Vec<usize> = (0..entries.len()).collect();
                TableState::sorted_by(col, desc).sort(&entries, &mut order, |a, b, c| cmp_entry(a, b, c, desc));
                assert_eq!(order, want, "column {col}, desc {desc}");
            }
        }
    }

    use crate::ui::theme::DARK;

    #[test]
    fn log_lines_are_tinted_by_severity() {
        let st = theme::status(&DARK);
        assert_eq!(log_color("12:00 ERROR payment webhook timeout", Stream::Stdout, &DARK), st.danger_text);
        assert_eq!(log_color("12:00 WARN upstream latency", Stream::Stdout, &DARK), st.yellow);
        assert_eq!(log_color("GET /healthz 200", Stream::Stderr, &DARK), st.warn);
        assert_eq!(log_color("GET /healthz 200", Stream::Stdout, &DARK), DARK.text_code());
    }

    /// The aside offers the row-less actions without a selection, and places its parts inside its
    /// rect for a narrow and a wide pane.
    #[test]
    fn aside_layout_stays_inside() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        let d = DockerUi::default();
        let btns = aside_buttons(&d, &Subject::None);
        assert_eq!(btns.iter().map(|b| b.label.show(Lang::En)).collect::<Vec<_>>(), vec!["Run image...", "Prune stopped..."]);
        assert!(btns.iter().all(|b| b.reason.is_none()));
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    let p = ui.painter().clone();
                    for width in [260.0, 700.0, 1200.0] {
                        let inner = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 500.0));
                        for titled in [false, true] {
                            let lay = layout(&p, Lang::En, inner, &btns, titled, titled);
                            assert!(lay.content.top() <= lay.content.bottom() && lay.content.bottom() <= inner.bottom());
                            for r in &lay.buttons {
                                assert!(r.left() >= inner.left() - 0.5 && r.right() <= inner.right() + 0.5, "{width}: {r:?}");
                            }
                            assert_eq!(lay.tabs.is_some(), titled);
                        }
                    }
                });
            }).drop_without_applying_deltas();
        }
    }
}
