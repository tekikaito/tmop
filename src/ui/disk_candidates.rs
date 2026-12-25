//! Disk Space "Candidates" view (#339): the clean-up candidate groups with their reason, count,
//! size and level, each expandable to its items. The rules live in [`crate::pro::candidates`];
//! removing goes through the manual delete's confirm dialog, safety check and worker
//! ([`super::disk_delete`]), to the Recycle Bin / Trash only. Nothing is ticked for the user.

use super::diskspace_page::disk_list;
use super::kit::{empty_state, section_card, stat_grid, StatTile};
use super::pro_pages::{list_row, RowLook};
use super::theme;
use super::widgets::{self, Button, ButtonSize, Icon};
use super::{App, FrameData};
use crate::platform::trash_word;
use crate::pro::candidates::dupes::{self, DupSet, Progress};
use crate::pro::candidates::{self, Group, GroupKind, GroupState, Inputs, Level};
use crate::pro::diskdelete::{self, ItemMeta, Report, Rules, Target, Verdict};
use crate::pro::diskspace::Tree;
use crate::pro::Loader;
use crate::process::format_bytes;
use eframe::egui::{self, pos2, vec2, Align2, Rect, Sense, Stroke};
use super::widgets::ScrollArea029 as _;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

const ROW_H: f32 = 56.0;
const ITEM_H: f32 = 40.0;
const MAX_ROWS: usize = 8;

// ---------------------------------------------------------------- duplicate run (worker)

/// How a duplicate run ended.
#[derive(Clone, Debug)]
pub enum DupOutcome {
    /// The sets and their candidate group (classifier applied).
    Done { sets: Vec<DupSet>, group: Group },
    Cancelled,
    Failed(String),
}

#[derive(Default)]
struct DupShared {
    running: bool,
    progress: Progress,
    outcome: Option<DupOutcome>,
}

/// The duplicate search: started by the user, on its own thread, with progress and cancel.
#[derive(Default)]
pub struct DupRun {
    shared: Arc<Mutex<DupShared>>,
    cancel: Arc<AtomicBool>,
    /// Scan generation the run (or its result) is for.
    pub gen: Option<u64>,
}

/// What the duplicates row shows.
#[derive(Clone, Debug, PartialEq)]
pub enum DupView {
    NotStarted,
    Running(Progress),
    Cancelled,
    Failed(String),
    Done(Group),
}

impl DupRun {
    pub fn view(&self) -> DupView {
        let Ok(g) = self.shared.lock() else { return DupView::Failed("the duplicate search stopped".into()) };
        if g.running {
            return DupView::Running(g.progress.clone());
        }
        match &g.outcome {
            None => DupView::NotStarted,
            Some(DupOutcome::Cancelled) => DupView::Cancelled,
            Some(DupOutcome::Failed(e)) => DupView::Failed(e.clone()),
            Some(DupOutcome::Done { group, .. }) => DupView::Done(group.clone()),
        }
    }

    pub fn running(&self) -> bool {
        self.shared.lock().map(|g| g.running).unwrap_or(false)
    }

    /// The sets of a finished run (empty otherwise).
    pub fn sets(&self) -> Vec<DupSet> {
        match self.shared.lock().ok().and_then(|g| g.outcome.clone()) {
            Some(DupOutcome::Done { sets, .. }) => sets,
            _ => Vec::new(),
        }
    }

    /// Starts comparing the files of `tree` (scan generation `gen`) unless a run is going.
    pub fn start(&mut self, tree: Arc<Tree>, rules: Arc<Rules>, gen: u64) {
        if self.running() {
            return;
        }
        self.cancel = Arc::new(AtomicBool::new(false));
        self.gen = Some(gen);
        if let Ok(mut g) = self.shared.lock() {
            *g = DupShared { running: true, ..Default::default() };
        }
        let (shared, cancel) = (self.shared.clone(), self.cancel.clone());
        let spawned = std::thread::Builder::new().name("tmop-duplicates".into()).spawn(move || {
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let groups = dupes::same_size(&tree, &rules.sys, cfg!(windows));
                let blocked = |p: &Path, size: u64| matches!(diskdelete::classify(p, ItemMeta { is_dir: false, size, is_reparse: false }, &rules), Verdict::Blocked(_));
                let mut report = |p: &Progress| {
                    if let Ok(mut g) = shared.lock() {
                        g.progress = p.clone();
                    }
                };
                match dupes::find(groups, &rules.sys, &|p, s| !blocked(p, s), &cancel, &mut report) {
                    Some(sets) => {
                        let group = dupes::group(&sets, &rules.sys, &|p, m| diskdelete::classify_resolved(p, m, &rules));
                        DupOutcome::Done { sets, group }
                    }
                    None => DupOutcome::Cancelled,
                }
            }));
            if let Ok(mut g) = shared.lock() {
                g.running = false;
                g.outcome = Some(run.unwrap_or_else(|_| DupOutcome::Failed("the duplicate search stopped unexpectedly".into())));
            }
        });
        if let Err(e) = spawned {
            if let Ok(mut g) = self.shared.lock() {
                *g = DupShared { outcome: Some(DupOutcome::Failed(format!("could not start: {e}"))), ..Default::default() };
            }
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Forgets the result (a new scan); a running search is cancelled and its result ignored.
    pub fn reset(&mut self) {
        self.cancel();
        self.cancel = Arc::new(AtomicBool::new(false));
        self.shared = Arc::default();
        self.gen = None;
    }

    /// Drops what a delete removed from the result (see [`forget_in_sets`]).
    pub fn forget(&self, gone: &HashSet<&Path>) {
        if let Ok(mut g) = self.shared.lock() {
            if let Some(DupOutcome::Done { sets, group }) = g.outcome.as_mut() {
                forget_in_sets(sets, group, gone);
            }
        }
    }
}

// ---------------------------------------------------------------- state

#[derive(Default)]
pub struct CandidatesUi {
    /// The scan-based groups and the scan version (`disk_epoch`) they are for.
    pub groups: Loader<(u64, Vec<Group>)>,
    pub groups_for: Option<u64>,
    pub dupes: DupRun,
    /// Ticked items by path. Empty at first: nothing is ticked for the user.
    pub ticked: HashSet<PathBuf>,
    pub expanded: HashSet<GroupKind>,
}

impl CandidatesUi {
    /// After a delete job: forget what it removed from the duplicates and the ticks; the
    /// scan-based groups are worked out again for the new scan version.
    pub fn after_delete(&mut self, rep: &Report) {
        let gone: HashSet<&Path> = rep.deleted.iter().map(|t| t.path.as_path()).collect();
        self.dupes.forget(&gone);
        self.ticked.retain(|p| !gone.contains(p.as_path()));
    }
}

// ---------------------------------------------------------------- pure helpers

/// Drops the deleted paths from duplicate sets and their group. A set whose kept copy is gone
/// is dropped with all its items (TMOP no longer knows a copy stays); a set with one file left
/// is dropped too.
pub fn forget_in_sets(sets: &mut Vec<DupSet>, group: &mut Group, gone: &HashSet<&Path>) {
    let mut drop_items: HashSet<PathBuf> = HashSet::new();
    sets.retain_mut(|s| {
        let Some(keep) = s.files.get(s.keep).map(|f| f.path.clone()) else { return false };
        s.files.retain(|f| !gone.contains(f.path.as_path()));
        match s.files.iter().position(|f| f.path == keep) {
            Some(k) if s.files.len() >= 2 => {
                s.keep = k;
                true
            }
            _ => {
                drop_items.extend(s.files.iter().map(|f| f.path.clone()));
                false
            }
        }
    });
    group.items.retain(|c| !gone.contains(c.path.as_path()) && !drop_items.contains(&c.path));
    group.bytes = group.items.iter().map(|c| c.size).sum();
}

/// The levels present in `items`, as one line: "Check first", "Safe to remove / Check first".
pub fn levels_text(items: &[candidates::Candidate]) -> String {
    [Level::SafeToRemove, Level::CheckFirst, Level::YourDecision].into_iter().filter(|l| items.iter().any(|c| c.level == *l)).map(Level::label).collect::<Vec<_>>().join(" / ")
}

/// "1 item", "N items".
pub fn items_text(n: usize) -> String {
    widgets::counted(n as u64, "item", "items")
}

/// The right block of a group row: (top line, line below). A group that could not be worked out
/// says why, never "nothing found"; an empty ready group says "Nothing found".
pub fn group_lines(g: &Group) -> (String, String) {
    match &g.state {
        GroupState::NotAvailable(why) | GroupState::NotRead(why) => (why.clone(), String::new()),
        GroupState::Ready if g.items.is_empty() => ("Nothing found".into(), String::new()),
        GroupState::Ready => (format_bytes(g.bytes as f64), format!("{} \u{2022} {}", items_text(g.items.len()), levels_text(&g.items))),
    }
}

/// "Comparing 120 of 5000 files • 1.2 GB read • 3 sets so far".
pub fn progress_text(p: &Progress) -> String {
    format!("Comparing {} of {} files \u{2022} {} read \u{2022} {} so far", p.files_done, p.files_total, format_bytes(p.bytes_read as f64), widgets::counted(p.sets as u64, "set", "sets"))
}

/// The duplicates row: (top line, line below, button label). The button starts, cancels or
/// starts again; `None` when there is nothing to press.
pub fn dup_lines(v: &DupView, have_tree: bool) -> (String, String, Option<&'static str>) {
    match v {
        _ if !have_tree => ("Run a scan first".into(), String::new(), None),
        DupView::NotStarted => ("Not compared yet".into(), "Reads the files on this PC; nothing is stored or sent".into(), Some("Compare")),
        DupView::Running(p) => ("Comparing\u{2026}".into(), progress_text(p), Some("Cancel")),
        DupView::Cancelled => ("Cancelled".into(), "Nothing was kept from the partial run".into(), Some("Compare")),
        DupView::Failed(e) => (e.clone(), String::new(), Some("Compare")),
        DupView::Done(g) => {
            let (a, b) = group_lines(g);
            (a, b, Some("Compare again"))
        }
    }
}

/// Tick box of a group: none, some or all of its items ticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    None,
    Some,
    All,
}

pub fn group_tick(g: &Group, ticked: &HashSet<PathBuf>) -> Tick {
    let n = g.items.iter().filter(|c| ticked.contains(&c.path)).count();
    match n {
        0 if !g.items.is_empty() => Tick::None,
        _ if n == g.items.len() => Tick::All,
        _ => Tick::Some,
    }
}

/// What "Move selected" hands to the delete dialog: every ticked item of the shown groups, once,
/// in group order; then the kept copy of any duplicate set whose every copy is in it is taken
/// out ([`dupes::protect_kept`]). Returns the targets and how many kept copies were taken out.
pub fn selected_targets(groups: &[&Group], ticked: &HashSet<PathBuf>, sets: &[DupSet]) -> (Vec<Target>, usize) {
    let mut seen = HashSet::new();
    let mut out: Vec<Target> = groups.iter().flat_map(|g| g.items.iter()).filter(|c| ticked.contains(&c.path) && seen.insert(c.path.clone())).map(|c| c.target()).collect();
    let kept = dupes::protect_kept(&mut out, sets);
    (out, kept)
}

/// Ticks no longer listed in any group are dropped (the item went, or a new scan).
pub fn prune_ticked(ticked: &mut HashSet<PathBuf>, groups: &[&Group]) {
    let listed: HashSet<&Path> = groups.iter().flat_map(|g| g.items.iter()).map(|c| c.path.as_path()).collect();
    ticked.retain(|p| listed.contains(p.as_path()));
}

/// The footer text: what is ticked, or that nothing is.
pub fn footer_text(n: usize, bytes: u64) -> String {
    if n == 0 {
        "Nothing is ticked for you. Tick what you want to remove".into()
    } else {
        format!("{} selected \u{2022} {}", items_text(n), format_bytes(bytes as f64))
    }
}

// ---------------------------------------------------------------- page

impl App {
    /// The Candidates view in `rect`. True when the user asked for a scan.
    pub fn candidates_page(&mut self, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>, tree: Option<&Arc<Tree>>, scanning: bool) -> bool {
        let pal = fd.pal;
        let p = ui.painter().clone();
        let epoch = self.pro.disk_epoch();
        let gen = self.pro.disk_tree.as_ref().map(|(_, g)| *g);
        let delete_safe = self.pro.del.delete_safe;
        // A new scan: the duplicates belong to the old one.
        if self.pro.cand.dupes.gen.is_some() && self.pro.cand.dupes.gen != gen {
            self.pro.cand.dupes.reset();
        }
        {
            let need = tree.is_some() && !scanning && self.pro.cand.groups_for != Some(epoch);
            if need {
                self.pro.del.ensure_rules(fd.rows);
            }
            self.pro.del.rules.poll();
            let c = &mut self.pro.cand;
            c.groups.poll();
            if tree.is_none() {
                c.groups_for = None;
            }
            if let (true, Some(t), Some(rules)) = (need && !c.groups.is_loading(), tree, self.pro.del.rules.ok().cloned()) {
                c.groups_for = Some(epoch);
                let t = t.clone();
                c.groups.start(move || {
                    let inp = Inputs::new(&rules, candidates::read_apps(), candidates::read_access_clock(), cfg!(windows), SystemTime::now());
                    Ok((epoch, candidates::from_tree(&t, &inp, &|p, m| diskdelete::classify_resolved(p, m, &rules))))
                });
            }
            if c.groups.is_loading() || c.dupes.running() || self.pro.del.rules.is_loading() {
                ui.ctx().request_repaint_after(Duration::from_millis(150));
            }
        }

        let st = theme::status(&pal);
        let c = &self.pro.cand;
        let content = section_card(&p, rect, &pal, "Clean-up candidates", "");
        let mut want_scan = false;
        if tree.is_none() {
            let r = Rect::from_min_max(pos2(content.left(), content.top() + 10.0), content.max);
            empty_state(&p, r, &pal, if scanning { "Scanning\u{2026} The candidates come from the scan" } else { "The candidates come from a scan. Pick a drive above or Scan" });
            if !scanning {
                let br = Rect::from_center_size(r.center() + vec2(0.0, 40.0), vec2(92.0, 28.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(br), |ui| want_scan = Button::new("Scan").icon(Icon::Play).size(ButtonSize::Compact).show(ui, &pal).clicked());
            }
            return want_scan;
        }
        let scan_groups: Vec<&Group> = c.groups.ok().filter(|(e, _)| *e == epoch).map(|(_, v)| v.iter().collect()).unwrap_or_default();
        let dup_view = c.dupes.view();
        let dup_group = match &dup_view {
            DupView::Done(g) => Some(g.clone()),
            _ => None,
        };
        let mut shown: Vec<&Group> = scan_groups.clone();
        if let Some(g) = &dup_group {
            shown.push(g);
        }
        let sets = c.dupes.sets();
        let (targets, _) = selected_targets(&shown, &c.ticked, &sets);
        let sel_bytes: u64 = targets.iter().map(|t| t.size).sum();
        let found: u64 = shown.iter().map(|g| g.bytes).sum();
        let found_n: usize = shown.iter().map(|g| g.items.len()).sum();
        if c.groups.is_loading() || (!scanning && c.groups_for != Some(epoch)) {
            p.text(pos2(rect.left() + 22.0 + 190.0, rect.top() + 24.0), Align2::LEFT_CENTER, "Working out\u{2026}", theme::ui(12.0), pal.text_dim);
        }

        let mut sel = StatTile::new("Selected", format_bytes(sel_bytes as f64), if targets.is_empty() { "Nothing selected".into() } else { items_text(targets.len()) });
        if found > 0 {
            sel = sel.bar((sel_bytes as f32 / found as f32).min(1.0), pal.accent);
        }
        let tiles = [sel, StatTile::new("Found", format_bytes(found as f64), items_text(found_n))];
        let tiles_h = stat_grid(&p, content, &pal, &tiles, 190.0);
        let foot = Rect::from_min_max(pos2(content.left(), content.bottom() - 40.0), content.max);
        let list = Rect::from_min_max(pos2(content.left(), content.top() + tiles_h + 14.0), pos2(content.right(), foot.top() - 10.0));
        let rules_ready = self.pro.del.rules.ok().is_some();

        let mut toggles: Vec<(PathBuf, bool)> = Vec::new();
        let mut expands: Vec<GroupKind> = Vec::new();
        let mut dup_button = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                for kind in GroupKind::ALL {
                    let g: Option<&Group> = if kind == GroupKind::Duplicates { dup_group.as_ref() } else { scan_groups.iter().copied().find(|g| g.kind == kind) };
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                    let can_expand = g.is_some_and(|g| !g.items.is_empty());
                    if resp.clicked() && can_expand {
                        expands.push(kind);
                    }
                    list_row(ui.painter(), r, &pal, RowLook::Plain, resp.hovered());
                    if let Some(g) = g.filter(|g| !g.items.is_empty()) {
                        let tick = group_tick(g, &c.ticked);
                        let mut v = tick == Tick::All;
                        let cb = Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(20.0, 20.0));
                        if ui.put(cb, egui::Checkbox::without_text(&mut v).indeterminate(tick == Tick::Some)).changed() {
                            toggles.extend(g.items.iter().map(|it| (it.path.clone(), v)));
                        }
                    }
                    let left = r.left() + 46.0;
                    let right_w = 300.0;
                    let text_w = (r.width() - 46.0 - right_w - 34.0).max(60.0);
                    {
                        let p = ui.painter();
                        widgets::text_fit(p, pos2(left, r.top() + 18.0), Align2::LEFT_CENTER, kind.title(), theme::semibold(13.0), pal.text, text_w);
                        widgets::text_fit(p, pos2(left, r.top() + 38.0), Align2::LEFT_CENTER, kind.detail(), theme::ui(12.0), pal.text_dim, text_w);
                    }
                    let rx = r.right() - 34.0;
                    let (top, sub, button) = if kind == GroupKind::Duplicates {
                        dup_lines(&dup_view, true)
                    } else {
                        match g {
                            Some(g) => {
                                let (a, b) = group_lines(g);
                                (a, b, None)
                            }
                            None if scanning => ("Scanning\u{2026}".into(), String::new(), None),
                            None => ("Working out\u{2026}".into(), String::new(), None),
                        }
                    };
                    let mut text_right = rx;
                    if let Some(label) = button {
                        let bw = 120.0;
                        let br = Rect::from_min_size(pos2(rx - bw, r.center().y - 14.0), vec2(bw, 28.0));
                        let enabled = label == "Cancel" || (!scanning && rules_ready);
                        ui.scope_builder(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
                            ui.add_enabled_ui(enabled, |ui| {
                                if Button::new(label).size(ButtonSize::Compact).show(ui, &pal).clicked() {
                                    dup_button = true;
                                }
                            });
                        });
                        text_right = br.left() - 10.0;
                    }
                    let p = ui.painter();
                    let w = (text_right - left - text_w).max(80.0);
                    let font = if sub.is_empty() { theme::ui(12.0) } else { theme::mono_medium(13.0) };
                    widgets::text_fit(p, pos2(text_right, r.top() + if sub.is_empty() { 28.0 } else { 18.0 }), Align2::RIGHT_CENTER, &top, font, pal.text, w);
                    if !sub.is_empty() {
                        widgets::text_fit(p, pos2(text_right, r.top() + 38.0), Align2::RIGHT_CENTER, &sub, theme::ui(12.0), pal.text_dim, w);
                    }
                    if can_expand {
                        let open = c.expanded.contains(&kind);
                        widgets::draw_icon(ui.painter(), Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(12.0, 12.0)), if open { Icon::ChevronDown } else { Icon::ChevronRight }, pal.text_faint);
                    }
                    if let (Some(g), true) = (g, c.expanded.contains(&kind)) {
                        let n = g.items.len();
                        let (lr, _) = ui.allocate_exact_size(vec2((ui.available_width() - 24.0).max(40.0), n.min(MAX_ROWS) as f32 * ITEM_H), Sense::hover());
                        let lr = lr.translate(vec2(24.0, 0.0));
                        disk_list(ui, lr, ("candidate-list", kind), &pal, ITEM_H, n, |ui, i, r, resp| {
                            let it = &g.items[i];
                            let mut v = c.ticked.contains(&it.path);
                            let cb = Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(18.0, 18.0));
                            if ui.put(cb, egui::Checkbox::without_text(&mut v)).changed() {
                                toggles.push((it.path.clone(), v));
                            } else if resp.clicked() {
                                toggles.push((it.path.clone(), !v));
                            }
                            resp.on_hover_text(it.reason.as_str());
                            let p = ui.painter();
                            let (lx, rx) = (r.left() + 32.0, r.right() - 8.0);
                            let (chip_w, size_w) = (104.0, 78.0);
                            let name_w = (rx - lx - chip_w - size_w - 16.0).max(40.0);
                            widgets::text_fit(p, pos2(lx, r.top() + 12.0), Align2::LEFT_CENTER, &it.path.display().to_string(), theme::mono(12.0), pal.text, name_w);
                            widgets::text_fit(p, pos2(lx, r.top() + 29.0), Align2::LEFT_CENTER, &it.reason, theme::ui(11.0), pal.text_dim, name_w);
                            let col = match it.level {
                                Level::SafeToRemove => st.ok,
                                Level::CheckFirst => st.yellow,
                                Level::YourDecision => st.info,
                            };
                            widgets::text_fit(p, pos2(rx - size_w - 8.0, r.center().y), Align2::RIGHT_CENTER, it.level.label(), theme::semibold(12.0), col, chip_w);
                            widgets::text_fit(p, pos2(rx, r.center().y), Align2::RIGHT_CENTER, &format_bytes(it.size as f64), theme::mono_medium(12.0), pal.text, size_w);
                        });
                    }
                }
            });
        });

        // Footer: what is ticked and the one action, to the Recycle Bin / Trash only.
        p.hline(foot.x_range(), foot.top(), Stroke::new(1.0_f32, pal.row_rule()));
        let foot_text = if delete_safe { footer_text(targets.len(), sel_bytes) } else { super::disk_delete::delete_off_reason() };
        widgets::text_fit(&p, pos2(foot.left(), foot.center().y + 2.0), Align2::LEFT_CENTER, &foot_text, theme::ui(12.0), pal.text_faint, (foot.width() - 280.0).max(40.0));
        let can_go = delete_safe && !targets.is_empty() && self.pro.del.pending.is_none() && self.pro.clean.pending.is_none() && !self.pro.del.job.is_loading() && !c.dupes.running();
        let mut want_move = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(foot.left(), foot.top() + 6.0), foot.max)).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            ui.add_enabled_ui(can_go, |ui| want_move = Button::primary(&format!("Move selected to {}\u{2026}", trash_word())).show(ui, &pal).clicked());
        });

        let listed_ready = c.groups_for == Some(epoch) && !c.groups.is_loading();
        let c = &mut self.pro.cand;
        for (path, v) in toggles {
            if v {
                c.ticked.insert(path);
            } else {
                c.ticked.remove(&path);
            }
        }
        for k in expands {
            if !c.expanded.remove(&k) {
                c.expanded.insert(k);
            }
        }
        if listed_ready {
            let mut listed: Vec<&Group> = c.groups.ok().filter(|(e, _)| *e == epoch).map(|(_, v)| v.iter().collect()).unwrap_or_default();
            if let Some(g) = &dup_group {
                listed.push(g);
            }
            prune_ticked(&mut c.ticked, &listed);
        }
        if dup_button {
            if c.dupes.running() {
                c.dupes.cancel();
            } else if let (Some(t), Some(rules), Some(g)) = (tree, self.pro.del.rules.ok().cloned(), gen) {
                c.dupes.start(t.clone(), rules, g);
            }
        }
        if want_move {
            self.pro.del.request_recycle_only(targets, epoch, fd.rows);
            self.pro.del.ensure_rules(fd.rows);
        }
        want_scan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pro::candidates::dupes::DupFile;
    use crate::pro::candidates::Candidate;

    fn cand(p: &str, size: u64, level: Level) -> Candidate {
        Candidate { path: PathBuf::from(p), size, is_dir: false, level, reason: "why".into(), node: None, file: None }
    }

    fn group(kind: GroupKind, items: Vec<Candidate>) -> Group {
        Group { kind, state: GroupState::Ready, bytes: items.iter().map(|c| c.size).sum(), items, blocked: 0 }
    }

    fn set(paths: &[&str], keep: usize) -> DupSet {
        DupSet { size: 1, files: paths.iter().map(|p| DupFile { path: PathBuf::from(p), size: 1, modified: None }).collect(), keep, keep_why: String::new() }
    }

    #[test]
    fn group_lines_say_why_or_what() {
        let g = group(GroupKind::LargeUntouched, vec![cand("a", 1024, Level::CheckFirst), cand("b", 1024, Level::YourDecision)]);
        assert_eq!(group_lines(&g), (format_bytes(2048.0), "2 items \u{2022} Check first / Your decision".to_string()));
        assert_eq!(group_lines(&group(GroupKind::OldInstallers, vec![])), ("Nothing found".into(), String::new()));
        let na = Group::new(GroupKind::Leftovers, GroupState::NotAvailable(candidates::NOT_AVAILABLE.into()));
        assert_eq!(group_lines(&na), ("Not available on this system yet".into(), String::new()), "never 'nothing found'");
        let nr = Group::new(GroupKind::Leftovers, GroupState::NotRead("apps unreadable".into()));
        assert_eq!(group_lines(&nr).0, "apps unreadable");
        assert_eq!(levels_text(&[]), "");
        assert_eq!(levels_text(&[cand("a", 1, Level::SafeToRemove)]), "Safe to remove");
        assert_eq!([0, 1, 2].map(items_text), ["0 items", "1 item", "2 items"]);
    }

    #[test]
    fn duplicates_row_per_state() {
        assert_eq!(dup_lines(&DupView::NotStarted, false), ("Run a scan first".into(), String::new(), None));
        let (top, sub, b) = dup_lines(&DupView::NotStarted, true);
        assert!(top == "Not compared yet" && sub.contains("nothing is stored or sent") && b == Some("Compare"));
        let p = Progress { files_done: 1, files_total: 2, bytes_read: 0, sets: 1, skipped: 0 };
        let (_, sub, b) = dup_lines(&DupView::Running(p.clone()), true);
        assert_eq!((sub.as_str(), b), (progress_text(&p).as_str(), Some("Cancel")));
        assert!(progress_text(&p).starts_with("Comparing 1 of 2 files") && progress_text(&p).ends_with("1 set so far"));
        assert_eq!(dup_lines(&DupView::Cancelled, true).2, Some("Compare"));
        assert_eq!(dup_lines(&DupView::Failed("x".into()), true).0, "x");
        let (top, _, b) = dup_lines(&DupView::Done(group(GroupKind::Duplicates, vec![])), true);
        assert_eq!((top.as_str(), b), ("Nothing found", Some("Compare again")));
    }

    #[test]
    fn group_ticks() {
        let g = group(GroupKind::OldInstallers, vec![cand("a", 1, Level::CheckFirst), cand("b", 1, Level::CheckFirst)]);
        let mut t = HashSet::new();
        assert_eq!(group_tick(&g, &t), Tick::None, "nothing is ticked at first");
        t.insert(PathBuf::from("a"));
        assert_eq!(group_tick(&g, &t), Tick::Some);
        t.insert(PathBuf::from("b"));
        assert_eq!(group_tick(&g, &t), Tick::All);
    }

    /// One copy always stays, also when the kept copy is ticked in another group; an item listed
    /// in two groups goes once.
    #[test]
    fn selection_keeps_one_copy_and_lists_each_path_once() {
        let large = group(GroupKind::LargeUntouched, vec![cand("k", 5, Level::CheckFirst), cand("x", 7, Level::CheckFirst)]);
        let dup = group(GroupKind::Duplicates, vec![cand("c", 5, Level::CheckFirst), cand("x", 7, Level::CheckFirst)]);
        let sets = [set(&["k", "c"], 0)];
        let ticked: HashSet<PathBuf> = ["k", "c", "x"].into_iter().map(PathBuf::from).collect();
        let (t, kept) = selected_targets(&[&large, &dup], &ticked, &sets);
        assert_eq!(t.iter().map(|t| t.path.to_str().unwrap()).collect::<Vec<_>>(), vec!["x", "c"]);
        assert_eq!(kept, 1);
        let (t, _) = selected_targets(&[&large, &dup], &HashSet::new(), &sets);
        assert!(t.is_empty(), "nothing ticked, nothing to remove");
    }

    #[test]
    fn ticks_of_items_that_went_are_dropped() {
        let g = group(GroupKind::OldInstallers, vec![cand("a", 1, Level::CheckFirst)]);
        let mut t: HashSet<PathBuf> = ["a", "gone"].into_iter().map(PathBuf::from).collect();
        prune_ticked(&mut t, &[&g]);
        assert_eq!(t.len(), 1);
        prune_ticked(&mut t, &[]);
        assert!(t.is_empty());
    }

    #[test]
    fn deleted_copies_leave_the_sets() {
        let mut sets = vec![set(&["k1", "a", "b"], 0), set(&["k2", "c"], 0), set(&["d", "k3"], 1)];
        let mut g = group(GroupKind::Duplicates, vec![cand("a", 1, Level::CheckFirst), cand("b", 1, Level::CheckFirst), cand("c", 1, Level::CheckFirst), cand("d", 1, Level::CheckFirst)]);
        // a was deleted; k2 went another way (its set loses its kept copy); d's set keeps k3.
        let gone: HashSet<&Path> = [Path::new("a"), Path::new("k2")].into_iter().collect();
        forget_in_sets(&mut sets, &mut g, &gone);
        assert_eq!(sets.len(), 2);
        assert_eq!(sets[0].files.len(), 2);
        assert_eq!(sets[1].files[sets[1].keep].path, PathBuf::from("k3"), "the kept index follows its file");
        assert_eq!(g.items.iter().map(|c| c.path.to_str().unwrap()).collect::<Vec<_>>(), vec!["b", "d"], "c's set has no kept copy any more");
        assert_eq!(g.bytes, 2);
        let gone: HashSet<&Path> = [Path::new("b")].into_iter().collect();
        forget_in_sets(&mut sets, &mut g, &gone);
        assert_eq!(sets.len(), 1, "the last other copy went: the set is done");
    }

    #[test]
    fn footer_words() {
        assert!(footer_text(0, 0).starts_with("Nothing is ticked"));
        assert!(footer_text(2, 2048).starts_with("2 items selected"));
        assert!(footer_text(1, 1).starts_with("1 item selected"));
    }

    /// The duplicate worker: started on an empty tree, finishes, resets.
    #[test]
    fn duplicate_run_finishes_and_resets() {
        let mut run = DupRun::default();
        assert_eq!(run.view(), DupView::NotStarted);
        run.start(Arc::new(Tree::default()), Arc::new(Rules::default()), 1);
        let t0 = std::time::Instant::now();
        while run.running() {
            assert!(t0.elapsed() < Duration::from_secs(30), "the run never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(run.view(), DupView::Done(ref g) if g.items.is_empty()), "{:?}", run.view());
        assert_eq!(run.gen, Some(1));
        run.reset();
        assert_eq!((run.view(), run.gen), (DupView::NotStarted, None));
    }
}
