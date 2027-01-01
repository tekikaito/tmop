//! Disk Space "Candidates" view (#339): the clean-up candidate groups with their reason, count,
//! size and level, each expandable to its items. The rules live in [`crate::pro::candidates`];
//! removing goes through the manual delete's confirm dialog, safety check and worker
//! ([`super::disk_delete`]), to the Recycle Bin / Trash only. Nothing is ticked for the user.

use super::assistant::{self, Act};
use super::diskspace_page::disk_list;
use super::kit::{empty_state, section_card, stat_grid, StatTile};
use super::pro_pages::{list_row, RowLook};
use super::theme;
use super::widgets::{self, Button, ButtonSize, Icon};
use super::{App, FrameData};
use crate::assistant::ask::{Kind, Subject};
use super::{candidate_words as words, disk_words};
use crate::i18n::Lang;
use crate::tr;
use crate::pro::candidates::dupes::{self, DupFile, DupSet, Progress, Skips};
use crate::pro::candidates::live::{checks_for, LastLook};
use crate::pro::candidates::saved::{Compared, Recorder, Scan};
use crate::pro::candidates::{self, gone_covers, is_ticked, Candidate, Group, GroupKind, GroupState, Inputs, Level};
use crate::pro::diskdelete::{self, ItemMeta, Report, Rules, Target, Verdict};
use crate::pro::diskspace::{ScanProgress, Tree};
use crate::pro::Loader;
use crate::process::format_bytes;
use eframe::egui::{self, pos2, vec2, Align2, Rect, Sense, Stroke};
use super::widgets::ScrollArea029 as _;
use std::collections::{HashMap, HashSet};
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

impl DupOutcome {
    fn for_the_file(&self) -> Compared {
        match self {
            DupOutcome::Done { group, .. } => Compared::Done(group.clone()),
            DupOutcome::Cancelled => Compared::Cancelled,
            DupOutcome::Failed(why) => Compared::Failed(why.clone()),
        }
    }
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
    /// How many runs were started: with [`DupRun::running`] it tells one result from another.
    runs: u64,
}

/// Compares the files of `groups` and builds the candidate group with the delete classifier's
/// verdicts; `left_out` and what the comparison had to skip make its note.
fn dup_outcome(groups: Vec<Vec<DupFile>>, left_out: Skips, rules: &Rules, cancel: &AtomicBool, report: &mut dyn FnMut(&Progress)) -> DupOutcome {
    let allowed = |p: &Path, size: u64| !matches!(diskdelete::classify(p, ItemMeta { is_dir: false, size }, rules), Verdict::Blocked(_));
    let mut skips = Skips::default();
    let sets = dupes::find(groups, &rules.sys, &allowed, cancel, &mut |p| {
        skips = p.skips;
        report(p);
    });
    let Some(sets) = sets else { return DupOutcome::Cancelled };
    skips.add(&left_out);
    let mut group = dupes::group(&sets, &rules.sys, &|p, m| diskdelete::classify_resolved(p, m, rules));
    let text = skips.text();
    if !text.is_empty() {
        group.note = format!("Not compared: {text}");
    }
    DupOutcome::Done { sets, group }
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

    /// How the last run ended, for the assistant; `None` when none has.
    fn compared(&self) -> Option<Compared> {
        self.shared.lock().ok().filter(|g| !g.running).and_then(|g| g.outcome.as_ref().map(DupOutcome::for_the_file))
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

    /// Starts comparing the files of `tree` (scan generation `gen`) unless a run is going; the
    /// result goes to `recorder` too.
    pub fn start(&mut self, tree: Arc<Tree>, rules: Arc<Rules>, gen: u64, recorder: Recorder) {
        if self.running() {
            return;
        }
        self.cancel = Arc::new(AtomicBool::new(false));
        self.gen = Some(gen);
        self.runs += 1;
        if let Ok(mut g) = self.shared.lock() {
            *g = DupShared { running: true, ..Default::default() };
        }
        let (shared, cancel, failed) = (self.shared.clone(), self.cancel.clone(), recorder.clone());
        let spawned = std::thread::Builder::new().name("tmop-duplicates".into()).spawn(move || {
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // Every path an installed app uses, as for the other groups.
                let inp = Inputs::new(&rules, candidates::read_installed(), candidates::AccessClock::Unknown, cfg!(windows), SystemTime::now());
                let (groups, left_out) = dupes::same_size(&tree, &rules.sys, &inp.used, cfg!(windows));
                dup_outcome(groups, left_out, &rules, &cancel, &mut |p| {
                    if let Ok(mut g) = shared.lock() {
                        g.progress = p.clone();
                    }
                })
            }));
            let outcome = run.unwrap_or_else(|_| DupOutcome::Failed("the duplicate search stopped unexpectedly".into()));
            let compared = outcome.for_the_file();
            if let Ok(mut g) = shared.lock() {
                g.running = false;
                g.outcome = Some(outcome);
            }
            recorder.compared(gen, compared);
        });
        if let Err(e) = spawned {
            let why = format!("could not start: {e}");
            failed.compared(gen, Compared::Failed(why.clone()));
            if let Ok(mut g) = self.shared.lock() {
                *g = DupShared { outcome: Some(DupOutcome::Failed(why)), ..Default::default() };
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
            if let Some(DupOutcome::Done { sets, group, .. }) = g.outcome.as_mut() {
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
    /// The user's own ticks and unticks by path; an item without one is as [`is_ticked`] says.
    pub choices: HashMap<PathBuf, bool>,
    pub expanded: HashSet<GroupKind>,
    /// Writes what was worked out for `TMOP --mcp` (rule 115).
    pub recorder: Recorder,
}

impl CandidatesUi {
    /// Works the groups out on a worker, for the file of [`Recorder`] too when `scan` is known; the
    /// recorder writes on a thread of its own, so the view does not wait for it.
    fn work_out(&mut self, epoch: u64, scan: Option<Scan>, build: impl FnOnce() -> Vec<Group> + Send + 'static) {
        self.groups_for = Some(epoch);
        let recorder = self.recorder.clone();
        self.groups.start(move || {
            let groups = build();
            if let Some(scan) = scan {
                recorder.groups(scan, &groups);
            }
            Ok((epoch, groups))
        });
    }

    /// After a delete job: forget what it removed from the duplicates and the ticks; the
    /// scan-based groups are worked out again for the new scan version.
    pub fn after_delete(&mut self, rep: &Report) {
        let gone: HashSet<&Path> = rep.deleted.iter().map(|t| t.path.as_path()).collect();
        self.dupes.forget(&gone);
        self.choices.retain(|p, _| !gone_covers(&gone, p));
    }
}

// ---------------------------------------------------------------- pure helpers

/// What the last scan allows the view to do. Candidates come only from a complete scan: the
/// scanner publishes the tree it has so far, also when it was stopped, and in a partial tree an
/// app's data can look old, small or unused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanGate {
    NoScan,
    Running,
    /// Stopped before it finished.
    Stopped,
    Complete,
}

pub fn scan_gate(have_tree: bool, p: &ScanProgress) -> ScanGate {
    if p.running {
        ScanGate::Running
    } else if p.cancelled || (have_tree && !p.finished) {
        ScanGate::Stopped
    } else if have_tree {
        ScanGate::Complete
    } else {
        ScanGate::NoScan
    }
}

/// The line shown instead of the groups (`None`: a complete scan, the groups are shown).
pub fn gate_text(lang: Lang, g: ScanGate) -> Option<&'static str> {
    match g {
        ScanGate::NoScan => Some(tr!(lang, cand_no_scan)),
        ScanGate::Running => Some(tr!(lang, cand_scan_running)),
        ScanGate::Stopped => Some(tr!(lang, cand_scan_stopped)),
        ScanGate::Complete => None,
    }
}

/// Drops the deleted paths (and what was inside a deleted folder) from duplicate sets and their group. A set whose kept copy is gone
/// is dropped with all its items (TMOP no longer knows a copy stays); a set with one file left
/// is dropped too.
pub fn forget_in_sets(sets: &mut Vec<DupSet>, group: &mut Group, gone: &HashSet<&Path>) {
    let mut drop_items: HashSet<PathBuf> = HashSet::new();
    sets.retain_mut(|s| {
        let Some(keep) = s.files.get(s.keep).map(|f| f.path.clone()) else { return false };
        s.files.retain(|f| !gone_covers(gone, &f.path));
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
    group.items.retain(|c| !gone_covers(gone, &c.path) && !drop_items.contains(&c.path));
    group.bytes = group.items.iter().map(|c| c.size).sum();
}

/// The levels present in `items`, as one line: "Check first", "Safe to remove / Check first".
pub fn levels_text(lang: Lang, items: &[candidates::Candidate]) -> String {
    [Level::SafeToRemove, Level::CheckFirst, Level::YourDecision].into_iter().filter(|l| items.iter().any(|c| c.level == *l)).map(|l| words::level(lang, l)).collect::<Vec<_>>().join(" / ")
}

/// "1 item", "N items".
pub fn items_text(lang: Lang, n: usize) -> String {
    tr!(lang, items_count, n = n as u64)
}

/// The right block of a group row: (top line, line below). A group that could not be worked out
/// says why. "Nothing found" only when everything was looked at: otherwise what was left out, or
/// that what was found is protected.
pub fn group_lines(lang: Lang, g: &Group) -> (String, String) {
    let note = words::note(lang, &g.note);
    let with_note = |s: String| if note.is_empty() { s } else { format!("{s} \u{2022} {note}") };
    match &g.state {
        GroupState::NotAvailable(why) | GroupState::NotRead(why) => (words::note(lang, why), String::new()),
        GroupState::Ready if g.items.is_empty() && g.blocked > 0 => (tr!(lang, cand_nothing_to_offer).into(), with_note(tr!(lang, cand_protected, n = g.blocked as u64))),
        GroupState::Ready if g.items.is_empty() && g.note.is_empty() => (tr!(lang, cand_nothing_found).into(), String::new()),
        GroupState::Ready if g.items.is_empty() => match g.kind {
            GroupKind::Leftovers | GroupKind::OldInstallers => (note, String::new()),
            GroupKind::LargeUntouched | GroupKind::Duplicates => (tr!(lang, cand_none_looked_at).into(), note),
        },
        GroupState::Ready => (format_bytes(g.bytes as f64), with_note(format!("{} \u{2022} {}", items_text(lang, g.items.len()), levels_text(lang, &g.items)))),
    }
}

/// "Comparing 120 of 5000 files • 1.2 GB read • 3 sets so far".
pub fn progress_text(lang: Lang, p: &Progress) -> String {
    tr!(lang, cand_progress, done = p.files_done.to_string(), total = p.files_total.to_string(), read = format_bytes(p.bytes_read as f64), n = p.sets as u64)
}

/// The button of the duplicates row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DupButton {
    Compare,
    CompareAgain,
    Cancel,
}

impl DupButton {
    fn label(self, lang: Lang) -> &'static str {
        match self {
            DupButton::Compare => tr!(lang, cand_compare),
            DupButton::CompareAgain => tr!(lang, cand_compare_again),
            DupButton::Cancel => tr!(lang, cancel),
        }
    }
}

/// The duplicates row: (top line, line below, button). The button starts, cancels or
/// starts again; `None` when there is nothing to press.
pub fn dup_lines(lang: Lang, v: &DupView, have_tree: bool) -> (String, String, Option<DupButton>) {
    match v {
        _ if !have_tree => (tr!(lang, clean_scan_first).into(), String::new(), None),
        DupView::NotStarted => (tr!(lang, cand_not_compared_yet).into(), tr!(lang, cand_compare_about).into(), Some(DupButton::Compare)),
        DupView::Running(p) => (tr!(lang, cand_comparing).into(), progress_text(lang, p), Some(DupButton::Cancel)),
        DupView::Cancelled => (tr!(lang, cand_cancelled).into(), tr!(lang, cand_cancelled_about).into(), Some(DupButton::Compare)),
        DupView::Failed(e) => (words::note(lang, e), String::new(), Some(DupButton::Compare)),
        DupView::Done(g) => {
            let (a, b) = group_lines(lang, g);
            (a, b, Some(DupButton::CompareAgain))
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

/// [`is_ticked`] for an item with the user's choices.
pub fn ticked(c: &Candidate, choices: &HashMap<PathBuf, bool>) -> bool {
    is_ticked(c.level, choices.get(&c.path).copied())
}

pub fn group_tick(g: &Group, choices: &HashMap<PathBuf, bool>) -> Tick {
    let n = g.items.iter().filter(|c| ticked(c, choices)).count();
    match n {
        0 if !g.items.is_empty() => Tick::None,
        _ if n == g.items.len() => Tick::All,
        _ => Tick::Some,
    }
}

/// What "Move selected" hands to the delete dialog: every ticked item of the shown groups, once,
/// in group order; then the kept copy of any duplicate set whose every copy is in it is taken
/// out ([`dupes::protect_kept`]). Returns the targets and how many kept copies were taken out.
pub fn selected_targets(groups: &[&Group], choices: &HashMap<PathBuf, bool>, sets: &[DupSet]) -> (Vec<Target>, usize) {
    let mut seen = HashSet::new();
    let mut out: Vec<Target> = groups.iter().flat_map(|g| g.items.iter()).filter(|c| ticked(c, choices) && seen.insert(c.path.clone())).map(|c| c.target()).collect();
    let kept = dupes::protect_kept(&mut out, sets);
    (out, kept)
}

/// The whole request for "Move selected": the targets, what must still hold for each right before
/// it goes ([`LastLook`]), and how many items the kept copies took out.
pub fn move_request(groups: &[&Group], choices: &HashMap<PathBuf, bool>, sets: &[DupSet]) -> (Vec<Target>, LastLook, usize) {
    let (targets, kept) = selected_targets(groups, choices, sets);
    let look = LastLook { checks: targets.iter().flat_map(|t| groups.iter().flat_map(|g| checks_for(g, &t.path))).collect(), guards: dupes::guards_for(&targets, sets) };
    (targets, look, kept)
}

/// Ticks no longer listed in any group are dropped (the item went, or a new scan).
pub fn prune_choices(choices: &mut HashMap<PathBuf, bool>, groups: &[&Group]) {
    let listed: HashSet<&Path> = groups.iter().flat_map(|g| g.items.iter()).map(|c| c.path.as_path()).collect();
    choices.retain(|p, _| listed.contains(p.as_path()));
}

/// The footer text: what is ticked, or that nothing is; and what a kept copy took out (`kept`).
pub fn footer_text(lang: Lang, n: usize, bytes: u64, kept: usize) -> String {
    let mut s = if n == 0 && kept == 0 { tr!(lang, cand_nothing_ticked).to_string() } else { tr!(lang, cand_selected, size = format_bytes(bytes as f64), n = n as u64) };
    if kept > 0 {
        s = format!("{s} \u{2022} {}", tr!(lang, cand_kept_out, n = kept as u64));
    }
    s
}

/// Which list the view shows, for what the assistant was asked about: another scan or deletion (`epoch`) and
/// another comparison (`runs`, `running`) make another list.
fn list_version(epoch: u64, dupes: &DupRun) -> u64 {
    version_of(epoch, dupes.runs, dupes.running())
}

/// What the assistant is asked about: a copy of the list, with the comparison of the duplicates when one has ended. So
/// nothing it does can reach the list, the ticks or the levels (rule 211).
fn question(scan: Scan, groups: &[Group], dupes: &DupRun) -> Subject {
    Subject::Cleanup { scan, groups: groups.to_vec(), compared: dupes.compared() }
}

fn version_of(epoch: u64, runs: u64, running: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (epoch, runs, running).hash(&mut h);
    h.finish()
}

/// Why the assistant cannot be asked about the list now.
pub fn can_explain(lang: Lang, worked_out: bool, items: usize) -> Result<(), &'static str> {
    match (worked_out, items) {
        (false, _) => Err(tr!(lang, cand_still_working)),
        (true, 0) => Err(tr!(lang, cand_none_to_ask)),
        (true, _) => Ok(()),
    }
}

// ---------------------------------------------------------------- page

impl App {
    /// The Candidates view in `rect`. True when the user asked for a scan.
    pub fn candidates_page(&mut self, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>, tree: Option<&Arc<Tree>>, progress: &ScanProgress) -> bool {
        let gate = scan_gate(tree.is_some(), progress);
        let scanning = gate == ScanGate::Running;
        let pal = fd.pal;
        let lang = fd.lang;
        let p = ui.painter().clone();
        let epoch = self.pro.disk_epoch();
        let gen = self.pro.disk_tree.as_ref().map(|(_, g)| *g);
        let delete_safe = self.pro.del.delete_safe;
        // A new scan: the duplicates belong to the old one.
        if self.pro.cand.dupes.gen.is_some() && self.pro.cand.dupes.gen != gen {
            self.pro.cand.dupes.reset();
        }
        {
            let need = gate == ScanGate::Complete && self.pro.cand.groups_for != Some(epoch);
            if need {
                self.pro.del.ensure_rules(fd.rows);
            }
            self.pro.del.rules.poll();
            let c = &mut self.pro.cand;
            c.groups.poll();
            if gate != ScanGate::Complete {
                c.groups_for = None;
            }
            if let (true, Some(t), Some(rules)) = (need && !c.groups.is_loading(), tree, self.pro.del.rules.ok().cloned()) {
                let t = t.clone();
                let scan = gen.and_then(|gen| Scan::of(progress, gen, &t.root));
                c.work_out(epoch, scan, move || candidates::build_groups(&t, &rules, candidates::read_installed(), candidates::read_access_clock(), cfg!(windows), SystemTime::now()));
            }
            if c.groups.is_loading() || c.dupes.running() || self.pro.del.rules.is_loading() {
                ui.ctx().request_repaint_after(Duration::from_millis(150));
            }
        }

        let st = theme::status(&pal);
        let c = &self.pro.cand;
        let content = section_card(&p, rect, &pal, tr!(lang, cand_card), "");
        let mut want_scan = false;
        let version = list_version(epoch, &c.dupes);
        if self.assistant_ui.panel_shown(&self.settings.assistant, Kind::Cleanup) {
            let mut act = Act::Nothing;
            ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| act = assistant::panel(ui, &pal, lang, &self.settings.assistant, &mut self.assistant_ui, Kind::Cleanup, Some(version), 0));
            match act {
                Act::Ask(_) => self.ask_about_candidates(progress, tree, epoch, version),
                Act::Settings => self.open_assistant_settings(),
                Act::Nothing | Act::Finding(..) => {}
            }
            return false;
        }
        if let Some(why) = gate_text(lang, gate) {
            let r = Rect::from_min_max(pos2(content.left(), content.top() + 10.0), content.max);
            empty_state(&p, r, &pal, why);
            if !scanning {
                let br = Rect::from_center_size(r.center() + vec2(0.0, 40.0), vec2(92.0, 28.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(br), |ui| want_scan = Button::new(tr!(lang, scan)).icon(Icon::Play).size(ButtonSize::Compact).show(ui, &pal).clicked());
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
        let (targets, look, kept) = move_request(&shown, &c.choices, &sets);
        let sel_bytes: u64 = targets.iter().map(|t| t.size).sum();
        let found: u64 = shown.iter().map(|g| g.bytes).sum();
        let found_n: usize = shown.iter().map(|g| g.items.len()).sum();
        if c.groups.is_loading() || c.groups_for != Some(epoch) {
            p.text(pos2(rect.left() + 22.0 + 190.0_f32.max(widgets::text_width(&p, &tr!(lang, cand_card).to_uppercase(), theme::semibold(12.0)) * 1.2 + 14.0), rect.top() + 24.0), Align2::LEFT_CENTER, tr!(lang, cand_working), theme::ui(12.0), pal.text_dim);
        }

        let mut ask = false;
        // While the assistant is off its button draws nothing (rule 208).
        let can = can_explain(lang, c.groups_for == Some(epoch) && !c.groups.is_loading(), found_n);
        let w = assistant::button_width(&p, lang, &self.settings.assistant, &self.assistant_ui, Kind::Cleanup);
        let at = Rect::from_min_size(pos2(content.right() - w, rect.top() + 7.0), vec2(w, 28.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| ask = assistant::button(ui, &pal, lang, &self.settings.assistant, &mut self.assistant_ui, Kind::Cleanup, can));

        let mut sel = StatTile::new(tr!(lang, clean_selected), format_bytes(sel_bytes as f64), if targets.is_empty() { tr!(lang, clean_none_selected).into() } else { items_text(lang, targets.len()) });
        if found > 0 {
            sel = sel.bar((sel_bytes as f32 / found as f32).min(1.0), pal.accent);
        }
        let tiles = [sel, StatTile::new(tr!(lang, cand_found), format_bytes(found as f64), items_text(lang, found_n))];
        let tiles_h = stat_grid(&p, content, &pal, &tiles, 190.0);
        let foot = Rect::from_min_max(pos2(content.left(), content.bottom() - 40.0), content.max);
        let list = Rect::from_min_max(pos2(content.left(), content.top() + tiles_h + 14.0), pos2(content.right(), foot.top() - 10.0));
        let rules_ready = self.pro.del.rules.ok().is_some();
        let level_w = [Level::SafeToRemove, Level::CheckFirst, Level::YourDecision].iter().map(|l| widgets::text_width(&p, words::level(lang, *l), theme::semibold(12.0)) + 2.0).fold(104.0, f32::max);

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
                        let tick = group_tick(g, &c.choices);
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
                        widgets::text_fit(p, pos2(left, r.top() + 18.0), Align2::LEFT_CENTER, words::title(lang, kind), theme::semibold(13.0), pal.text, text_w);
                        widgets::text_fit(p, pos2(left, r.top() + 38.0), Align2::LEFT_CENTER, words::detail(lang, kind), theme::ui(12.0), pal.text_dim, text_w);
                    }
                    let rx = r.right() - 34.0;
                    let (top, sub, button) = if kind == GroupKind::Duplicates {
                        dup_lines(lang, &dup_view, true)
                    } else {
                        match g {
                            Some(g) => {
                                let (a, b) = group_lines(lang, g);
                                (a, b, None)
                            }
                            None => (tr!(lang, cand_working).into(), String::new(), None),
                        }
                    };
                    let mut text_right = rx;
                    if let Some(button) = button {
                        let bw = (widgets::text_width(ui.painter(), button.label(lang), theme::ui(12.0)) + 28.0).max(120.0);
                        let br = Rect::from_min_size(pos2(rx - bw, r.center().y - 14.0), vec2(bw, 28.0));
                        let enabled = button == DupButton::Cancel || rules_ready;
                        ui.scope_builder(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
                            ui.add_enabled_ui(enabled, |ui| {
                                if Button::new(button.label(lang)).size(ButtonSize::Compact).show(ui, &pal).clicked() {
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
                    // What was left out may not fit, nor what the group says of itself.
                    let more = if !sub.is_empty() { sub.as_str() } else if g.is_some_and(|g| g.items.is_empty()) { top.as_str() } else { "" };
                    if let Some(all) = disk_words::hover(p, words::detail(lang, kind), text_w, more) {
                        resp.on_hover_text(all);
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
                            let reason = words::reason(lang, &it.reason);
                            let mut v = ticked(it, &c.choices);
                            let cb = Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(18.0, 18.0));
                            if ui.put(cb, egui::Checkbox::without_text(&mut v)).changed() {
                                toggles.push((it.path.clone(), v));
                            } else if resp.clicked() {
                                toggles.push((it.path.clone(), !v));
                            }
                            resp.on_hover_text(reason.as_str());
                            let p = ui.painter();
                            let (lx, rx) = (r.left() + 32.0, r.right() - 8.0);
                            let (chip_w, size_w) = (level_w, 78.0);
                            let name_w = (rx - lx - chip_w - size_w - 16.0).max(40.0);
                            widgets::text_fit(p, pos2(lx, r.top() + 12.0), Align2::LEFT_CENTER, &it.path.display().to_string(), theme::mono(12.0), pal.text, name_w);
                            widgets::text_fit(p, pos2(lx, r.top() + 29.0), Align2::LEFT_CENTER, &reason, theme::ui(11.0), pal.text_dim, name_w);
                            let col = match it.level {
                                Level::SafeToRemove => st.ok,
                                Level::CheckFirst => st.yellow,
                                Level::YourDecision => st.info,
                            };
                            widgets::text_fit(p, pos2(rx - size_w - 8.0, r.center().y), Align2::RIGHT_CENTER, words::level(lang, it.level), theme::semibold(12.0), col, chip_w);
                            widgets::text_fit(p, pos2(rx, r.center().y), Align2::RIGHT_CENTER, &format_bytes(it.size as f64), theme::mono_medium(12.0), pal.text, size_w);
                        });
                    }
                }
            });
        });

        // Footer: what is ticked and the one action, to the Recycle Bin / Trash only.
        p.hline(foot.x_range(), foot.top(), Stroke::new(1.0_f32, pal.row_rule()));
        let move_label = tr!(lang, cand_move, bin = disk_words::bin(lang));
        let foot_text = if delete_safe { footer_text(lang, targets.len(), sel_bytes, kept) } else { super::disk_delete::delete_off_reason(lang) };
        widgets::text_fit(&p, pos2(foot.left(), foot.center().y + 2.0), Align2::LEFT_CENTER, &foot_text, theme::ui(12.0), pal.text_faint, (foot.width() - (widgets::text_width(&p, &move_label, theme::ui(13.0)) + 60.0).max(280.0)).max(40.0));
        let can_go = delete_safe && !targets.is_empty() && self.pro.del.pending.is_none() && self.pro.clean.pending.is_none() && !self.pro.del.job.is_loading() && !c.dupes.running();
        let mut want_move = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(foot.left(), foot.top() + 6.0), foot.max)).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            ui.add_enabled_ui(can_go, |ui| want_move = Button::primary(&move_label).show(ui, &pal).clicked());
        });

        let listed_ready = c.groups_for == Some(epoch) && !c.groups.is_loading();
        let c = &mut self.pro.cand;
        for (path, v) in toggles {
            c.choices.insert(path, v);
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
            prune_choices(&mut c.choices, &listed);
        }
        if dup_button {
            if c.dupes.running() {
                c.dupes.cancel();
            } else if let (Some(t), Some(rules), Some(g)) = (tree, self.pro.del.rules.ok().cloned(), gen) {
                c.dupes.start(t.clone(), rules, g, c.recorder.clone());
            }
        }
        if want_move {
            self.pro.del.request_recycle_only(targets, look, epoch, fd.rows);
            self.pro.del.ensure_rules(fd.rows);
        }
        if ask {
            self.ask_about_candidates(progress, tree, epoch, version);
        }
        want_scan
    }

    /// Opens the assistant's panel for the list that is shown.
    fn ask_about_candidates(&mut self, progress: &ScanProgress, tree: Option<&Arc<Tree>>, epoch: u64, version: u64) {
        let c = &self.pro.cand;
        let gen = self.pro.disk_tree.as_ref().map(|(_, g)| *g);
        let groups = c.groups.ok().filter(|(e, _)| *e == epoch && scan_gate(tree.is_some(), progress) == ScanGate::Complete);
        let scan = gen.zip(tree).and_then(|(gen, t)| Scan::of(progress, gen, &t.root));
        // Not worked out yet: back to the list, which says so.
        let (Some((_, groups)), Some(scan)) = (groups, scan) else { return self.assistant_ui.close_panel(Kind::Cleanup) };
        self.assistant_ui.open_panel(&self.settings.assistant, question(scan, groups, &c.dupes), version);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    fn cand(p: &str, size: u64, level: Level) -> Candidate {
        Candidate { path: PathBuf::from(p), size, is_dir: false, level, reason: "why".into(), files: 1, newest: None, node: None, file: None, warned: false, kept: None }
    }

    fn group(kind: GroupKind, items: Vec<Candidate>) -> Group {
        Group { kind, state: GroupState::Ready, bytes: items.iter().map(|c| c.size).sum(), items, blocked: 0, note: String::new() }
    }

    fn set(paths: &[&str], keep: usize) -> DupSet {
        DupSet { size: 1, files: paths.iter().map(|p| DupFile { path: PathBuf::from(p), size: 1, len: 1, modified: None, web_mark: false }).collect(), keep, keep_why: String::new() }
    }

    /// Rule 212: a scan, a deletion and a comparison (its start and its end) make another list; a look at the same one not.
    #[test]
    fn another_list_has_another_version() {
        let all = [(1, 0, false), (2, 0, false), (1, 1, true), (1, 1, false), (0, 1, false), (1, 2, false)];
        for (i, (a, b, c)) in all.into_iter().enumerate() {
            for (j, (x, y, z)) in all.into_iter().enumerate() {
                assert_eq!(version_of(a, b, c) == version_of(x, y, z), i == j);
            }
        }
        assert_eq!([can_explain(Lang::En, false, 3).is_ok(), can_explain(Lang::En, true, 0).is_ok(), can_explain(Lang::En, true, 1).is_ok()], [false, false, true]);
    }

    /// The question has the list, and the comparison when there is one.
    #[test]
    fn a_question_has_the_list_and_the_comparison() {
        let run = DupRun::default();
        let groups = [group(GroupKind::OldInstallers, vec![cand("a.zip", 7, Level::CheckFirst)])];
        let scan = || Scan { gen: 1, finished: SystemTime::UNIX_EPOCH, root: "x".into(), folders_not_read: 0 };
        let Subject::Cleanup { groups: got, compared: None, .. } = question(scan(), &groups, &run) else { panic!() };
        assert_eq!((got.len(), got[0].items[0].size), (1, 7));
        run.shared.lock().unwrap().outcome = Some(DupOutcome::Cancelled);
        assert!(matches!(question(scan(), &groups, &run), Subject::Cleanup { compared: Some(Compared::Cancelled), .. }));
        // A comparison that was started makes another list.
        let before = list_version(1, &run);
        assert_eq!(before, version_of(1, 0, false));
        run.shared.lock().unwrap().running = true;
        assert_ne!(list_version(1, &run), before);
        assert_ne!(list_version(1, &DupRun { runs: 1, ..DupRun::default() }), before);
    }

    /// What the assistant is told of the comparison: nothing while it runs or before there was one.
    #[test]
    fn only_a_comparison_that_ended_is_passed_on() {
        let run = DupRun::default();
        assert!(run.compared().is_none());
        let set = |running, outcome| {
            let mut g = run.shared.lock().unwrap();
            (g.running, g.outcome) = (running, outcome);
        };
        set(true, Some(DupOutcome::Cancelled));
        assert!(run.compared().is_none());
        set(false, Some(DupOutcome::Cancelled));
        assert_eq!(run.compared(), Some(Compared::Cancelled));
    }

    #[test]
    fn group_lines_say_why_or_what() {
        let g = group(GroupKind::LargeUntouched, vec![cand("a", 1024, Level::CheckFirst), cand("b", 1024, Level::YourDecision)]);
        assert_eq!(group_lines(Lang::En, &g), (format_bytes(2048.0), "2 items \u{2022} Check first / Your decision".to_string()));
        assert_eq!(group_lines(Lang::En, &group(GroupKind::OldInstallers, vec![])), ("Nothing found".into(), String::new()));
        let na = Group::new(GroupKind::Leftovers, GroupState::NotAvailable(candidates::NOT_AVAILABLE.into()));
        assert_eq!(group_lines(Lang::En, &na), ("Not available on this system yet".into(), String::new()), "never 'nothing found'");
        let nr = Group::new(GroupKind::Leftovers, GroupState::NotRead("apps unreadable".into()));
        assert_eq!(group_lines(Lang::En, &nr).0, "apps unreadable");
        assert_eq!(levels_text(Lang::En, &[]), "");
        assert_eq!(levels_text(Lang::En, &[cand("a", 1, Level::SafeToRemove)]), "Safe to remove");
        assert_eq!([0, 1, 2].map(|n| items_text(Lang::En, n)), ["0 items", "1 item", "2 items"]);
    }

    #[test]
    fn duplicates_row_per_state() {
        assert_eq!(dup_lines(Lang::En, &DupView::NotStarted, false), ("Run a scan first".into(), String::new(), None));
        let (top, sub, b) = dup_lines(Lang::En, &DupView::NotStarted, true);
        assert!(top == "Not compared yet" && sub.contains("nothing of their contents is stored or sent") && b == Some(DupButton::Compare));
        let p = Progress { files_done: 1, files_total: 2, bytes_read: 0, sets: 1, skips: Skips::default() };
        let (_, sub, b) = dup_lines(Lang::En, &DupView::Running(p.clone()), true);
        assert_eq!((sub.as_str(), b), (progress_text(Lang::En, &p).as_str(), Some(DupButton::Cancel)));
        assert!(progress_text(Lang::En, &p).starts_with("Comparing 1 of 2 files") && progress_text(Lang::En, &p).ends_with("1 set so far"));
        assert_eq!(dup_lines(Lang::En, &DupView::Cancelled, true).2, Some(DupButton::Compare));
        assert_eq!(dup_lines(Lang::En, &DupView::Failed("x".into()), true).0, "x");
        let (top, _, b) = dup_lines(Lang::En, &DupView::Done(group(GroupKind::Duplicates, vec![])), true);
        assert_eq!((top.as_str(), b), ("Nothing found", Some(DupButton::CompareAgain)));
        // Something was left out: never "nothing found", and the reasons with their counts.
        let noted = |items| Group { note: "Not compared: cloud or offline files (3), files under 1 MB".into(), ..group(GroupKind::Duplicates, items) };
        let (top, sub, _) = dup_lines(Lang::En, &DupView::Done(noted(vec![])), true);
        assert_eq!((top.as_str(), sub.as_str()), ("None in what was looked at", "Not compared: cloud or offline files (3), files under 1 MB"));
        let (_, sub, _) = dup_lines(Lang::En, &DupView::Done(noted(vec![cand("a", 1, Level::CheckFirst)])), true);
        assert!(sub.starts_with("1 item") && sub.ends_with("files under 1 MB"), "{sub}");
        let left = Group { note: "3 folders could not be read".into(), ..group(GroupKind::Leftovers, vec![]) };
        assert_eq!(group_lines(Lang::En, &left).0, "3 folders could not be read");
        // Found but protected is not "nothing found" either.
        let g = Group { blocked: 2, ..group(GroupKind::LargeUntouched, vec![]) };
        assert_eq!(group_lines(Lang::En, &g).1, "2 items found, but protected");
    }

    #[test]
    fn group_ticks() {
        let g = group(GroupKind::OldInstallers, vec![cand("a", 1, Level::CheckFirst), cand("b", 1, Level::CheckFirst)]);
        let mut t = HashMap::new();
        assert_eq!(group_tick(&g, &t), Tick::None, "nothing is ticked at first");
        t.insert(PathBuf::from("a"), true);
        assert_eq!(group_tick(&g, &t), Tick::Some);
        t.insert(PathBuf::from("b"), true);
        assert_eq!(group_tick(&g, &t), Tick::All);
        t.insert(PathBuf::from("b"), false);
        assert_eq!(group_tick(&g, &t), Tick::Some, "unticked again");
    }

    /// One copy always stays, also when the kept copy is ticked in another group; an item listed
    /// in two groups goes once.
    #[test]
    fn selection_keeps_one_copy_and_lists_each_path_once() {
        let large = group(GroupKind::LargeUntouched, vec![cand("k", 5, Level::CheckFirst), cand("x", 7, Level::CheckFirst)]);
        let dup = group(GroupKind::Duplicates, vec![cand("c", 5, Level::CheckFirst), cand("x", 7, Level::CheckFirst)]);
        let sets = [set(&["k", "c"], 0)];
        let ticked: HashMap<PathBuf, bool> = ["k", "c", "x"].into_iter().map(|p| (PathBuf::from(p), true)).collect();
        let (t, kept) = selected_targets(&[&large, &dup], &ticked, &sets);
        assert_eq!(t.iter().map(|t| t.path.to_str().unwrap()).collect::<Vec<_>>(), vec!["x", "c"]);
        assert_eq!(kept, 1);
        // Without a choice of the user nothing is selected, whatever the level.
        let all = group(GroupKind::OldInstallers, vec![cand("s", 1, Level::SafeToRemove), cand("c", 1, Level::CheckFirst), cand("y", 1, Level::YourDecision)]);
        let (t, _) = selected_targets(&[&all], &HashMap::new(), &[]);
        assert!(t.is_empty(), "nothing ticked, nothing to remove");
        assert_eq!(group_tick(&all, &HashMap::new()), Tick::None);
    }

    #[test]
    fn ticks_of_items_that_went_are_dropped() {
        let g = group(GroupKind::OldInstallers, vec![cand("a", 1, Level::CheckFirst)]);
        let mut t: HashMap<PathBuf, bool> = ["a", "gone"].into_iter().map(|p| (PathBuf::from(p), true)).collect();
        prune_choices(&mut t, &[&g]);
        assert_eq!(t.len(), 1);
        prune_choices(&mut t, &[]);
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

    /// A deleted folder takes the copies and ticks inside it along.
    #[test]
    fn a_deleted_folder_takes_its_copies_along() {
        let p = |a: &str, b: &str| PathBuf::from(a).join(b).display().to_string();
        let (k, c, other) = (p("old", "k"), p("x", "c"), p("older", "d"));
        let mut sets = vec![set(&[&k, &c], 0), set(&["k2", &other], 0)];
        let mut g = group(GroupKind::Duplicates, vec![cand(&c, 1, Level::CheckFirst), cand(&other, 1, Level::CheckFirst)]);
        forget_in_sets(&mut sets, &mut g, &[Path::new("old")].into_iter().collect());
        assert_eq!(g.items.iter().map(|c| c.path.display().to_string()).collect::<Vec<_>>(), vec![other.clone()], "the kept copy went with its folder: its duplicate is the last one");
        let mut ui = CandidatesUi::default();
        ui.choices.insert(PathBuf::from(&k), true);
        ui.choices.insert(PathBuf::from(&other), true);
        let rep = Report { deleted: vec![Target { path: "old".into(), size: 1, is_dir: true, node: None, file: None }], ..Default::default() };
        ui.after_delete(&rep);
        assert_eq!(ui.choices.keys().collect::<Vec<_>>(), vec![&PathBuf::from(&other)]);
    }

    /// Only a finished scan gives candidates; a stopped one says so (the scanner publishes its
    /// partial tree with `cancelled`).
    #[test]
    fn only_a_complete_scan_gives_candidates() {
        let p = |running, cancelled, finished| ScanProgress { running, cancelled, finished, ..Default::default() };
        assert_eq!(scan_gate(true, &p(false, false, true)), ScanGate::Complete);
        assert_eq!(scan_gate(true, &p(false, true, false)), ScanGate::Stopped);
        assert_eq!(scan_gate(true, &p(false, false, false)), ScanGate::Stopped, "a tree without a finished scan is not trusted");
        assert_eq!(scan_gate(true, &p(true, false, false)), ScanGate::Running, "partial results of a running scan");
        assert_eq!(scan_gate(false, &p(false, false, false)), ScanGate::NoScan);
        assert!(gate_text(Lang::En, ScanGate::Stopped).unwrap().contains("stopped") && gate_text(Lang::En, ScanGate::Stopped).unwrap().contains("complete scan"));
        assert_eq!(gate_text(Lang::En, ScanGate::Complete), None);
    }

    #[test]
    fn footer_words() {
        assert!(footer_text(Lang::En, 0, 0, 0).starts_with("Nothing is ticked"));
        assert!(footer_text(Lang::En, 2, 2048, 0).starts_with("2 items selected"));
        assert!(footer_text(Lang::En, 1, 1, 0).starts_with("1 item selected"));
        assert!(footer_text(Lang::En, 1, 1, 2).ends_with("2 items left out: the kept copy of a duplicate is in them"));
        assert!(!footer_text(Lang::En, 0, 0, 1).contains("Nothing is ticked"), "something is ticked, the kept copy took it out");
    }

    /// The duplicate worker: started on an empty tree, finishes, resets.
    #[test]
    fn duplicate_run_finishes_and_resets() {
        let mut run = DupRun::default();
        assert_eq!(run.view(), DupView::NotStarted);
        run.start(Arc::new(Tree::default()), Arc::new(Rules::default()), 1, Recorder::default());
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

    #[test]
    fn how_a_comparison_ended_is_told_as_it_was() {
        assert_eq!(DupOutcome::Cancelled.for_the_file(), Compared::Cancelled);
        assert_eq!(DupOutcome::Failed("why".into()).for_the_file(), Compared::Failed("why".into()));
        let group = group(GroupKind::Duplicates, vec![cand("a", 1, Level::CheckFirst)]);
        assert_eq!(DupOutcome::Done { sets: vec![], group: group.clone() }.for_the_file(), Compared::Done(group));
    }

    /// What the view writes for `TMOP --mcp`: the groups and the duplicates. A removal itself writes
    /// nothing (the page works the groups out again after one, see `tests/keep_list_frame.rs`).
    #[test]
    fn what_the_view_works_out_goes_to_the_file() {
        use crate::pro::candidates::saved::{read, LastScan, State};
        let dir = crate::testenv::TempDir::new("candfile");
        let (path, settings) = (dir.join("f"), dir.join("s"));
        std::fs::write(&settings, r#"{"version":1,"candidates":{"keepList":true}}"#).unwrap();
        let mut ui = CandidatesUi { recorder: Recorder::new(path.clone(), settings), ..Default::default() };
        let now = |ui: &CandidatesUi| {
            ui.recorder.settle();
            let LastScan::Scan(s) = read(&path) else { panic!("{:?}", read(&path)) };
            (s.rows.len(), s.categories[3].state)
        };
        let scan = Scan { gen: 1, finished: SystemTime::UNIX_EPOCH, root: "x".into(), folders_not_read: 0 };
        ui.work_out(1, Some(scan), || vec![group(GroupKind::LargeUntouched, vec![cand("a", 1, Level::CheckFirst), cand("b", 2, Level::CheckFirst)])]);
        while ui.groups.is_loading() {
            ui.groups.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(now(&ui), (2, State::NotCompared));
        ui.dupes.start(Arc::new(Tree::default()), Arc::new(Rules::default()), 1, ui.recorder.clone());
        let began = std::time::Instant::now();
        while now(&ui).1 != State::WorkedOut {
            assert!(began.elapsed() < Duration::from_secs(30), "the duplicates did not reach the file");
            std::thread::sleep(Duration::from_millis(2));
        }
        std::fs::write(&path, "x").unwrap();
        ui.after_delete(&Report { deleted: vec![Target { path: "a".into(), size: 1, is_dir: false, node: None, file: None }], ..Default::default() });
        ui.recorder.settle();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x", "the removal itself writes nothing");
    }

    /// What the view hands to the delete dialog: a check for every target and the guards of the
    /// duplicates among them.
    #[test]
    fn the_request_carries_checks_and_guards() {
        let large = group(GroupKind::LargeUntouched, vec![cand("x", 7, Level::CheckFirst), cand("k", 5, Level::CheckFirst)]);
        let dup = group(GroupKind::Duplicates, vec![cand("c", 5, Level::CheckFirst)]);
        let sets = [set(&["k", "c"], 0)];
        let ticks: HashMap<PathBuf, bool> = ["k", "c", "x"].into_iter().map(|p| (PathBuf::from(p), true)).collect();
        let (t, look, kept) = move_request(&[&large, &dup], &ticks, &sets);
        assert_eq!((t.len(), kept), (2, 1));
        assert!(t.iter().all(|t| look.checks.iter().any(|c| c.path == t.path && c.size == t.size)), "{look:?}");
        assert_eq!(look.guards.iter().map(|g| (g.item.path.to_str().unwrap(), g.kept.path.to_str().unwrap())).collect::<Vec<_>>(), vec![("c", "k")]);
    }

    /// The duplicate worker asks the delete classifier about every copy and says what it left out
    /// (temporary files).
    #[test]
    fn duplicates_go_through_the_classifier() {
        let d = crate::testenv::TempDir::new("dupview");
        let files: Vec<DupFile> = ["one.vmdk", "two-longer.vmdk"]
            .iter()
            .map(|n| {
                std::fs::write(d.join(n), vec![3u8; 9000]).unwrap();
                let md = std::fs::metadata(d.join(n)).unwrap();
                DupFile { path: d.join(n), size: crate::pro::diskspace::allocated(&md), len: 0, modified: None, web_mark: false }
            })
            .collect();
        let rules = Rules::default();
        let verdict = diskdelete::classify_resolved(&files[1].path, ItemMeta { is_dir: false, size: 9000 }, &rules);
        assert_ne!(verdict, Verdict::Allowed, "a virtual disk is at least a warning");
        let left = Skips { cloud: 2, small: 5, ..Default::default() };
        let out = dup_outcome(vec![files], left, &rules, &AtomicBool::new(false), &mut |_| {});
        let DupOutcome::Done { sets, group } = out else { panic!("{out:?}") };
        assert!(group.note.starts_with("Not compared: cloud or offline files (2)") && group.note.ends_with("files under 1 MB"), "{}", group.note);
        match verdict {
            Verdict::Warn(why) => {
                assert_eq!((sets.len(), group.items.len()), (1, 1));
                assert!(group.items[0].reason.contains(&why[0]), "{}", group.items[0].reason);
            }
            // macOS keeps its temporary files in a system folder.
            _ => assert!(group.items.is_empty(), "{group:?}"),
        }
    }
}
