//! Disk Space deletion UI: row selection, context menu, the confirm dialog, the worker results
//! and the "Restart as administrator" panel. The rules live in [`crate::pro::diskdelete`].

use super::disk_words::{self, reason};
use crate::i18n::{Lang, Piece};
use crate::{tr, tr_pieces};
use super::pro_pages::confirm_row;
use super::theme::{self, Palette};
use super::widgets::{self, draw_icon, Button, ButtonKind, ButtonSize, Icon};
use super::{kit, App};
use crate::pro::candidates::live::{Asks, Keeper, LastLook};
use crate::pro::candidates;
use crate::pro::diskdelete::{self, Assessed, ItemMeta, Mode, Report, Rules, Target, Verdict};
use crate::pro::recent::{Job, Origin};
use crate::pro::trash;
use crate::pro::diskspace::Tree;
use crate::pro::Loader;
use crate::platform::{os_name, OS};
use crate::process::{format_bytes, ProcessRow};
use eframe::egui::{self, pos2, vec2, Align2, Rect, RichText, Sense, Stroke};
use super::widgets::ScrollArea029 as _;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Inventory and system paths older than this are rebuilt on the next request.
const RULES_MAX_AGE: Duration = Duration::from_secs(120);
/// Height of the strip kept free at the bottom of the side panel for the floating "n selected" bar.
pub const BAR_H: f32 = 66.0;

/// Selected rows of the current side-panel list (positions in the list as drawn).
#[derive(Default)]
pub struct Selection {
    /// Identifies list + sort + scan version + folder; any change clears the selection.
    pub view: u64,
    pub cursor: u32,
    pub rows: HashSet<usize>,
    pub anchor: Option<usize>,
}

impl Selection {
    /// Clears the selection when the list, folder or scan version changed.
    pub fn reset(&mut self, view: u64, cursor: u32) {
        if (self.view, self.cursor) != (view, cursor) {
            *self = Selection { view, cursor, ..Default::default() };
        }
    }

    pub fn clear(&mut self) {
        self.rows.clear();
        self.anchor = None;
    }

    pub fn select_only(&mut self, i: usize) {
        self.rows.clear();
        self.rows.insert(i);
        self.anchor = Some(i);
    }

    /// Explorer rules. Returns true for a plain click (which keeps its navigation behaviour);
    /// Ctrl and Shift clicks only change the selection.
    pub fn click(&mut self, i: usize, ctrl: bool, shift: bool) -> bool {
        if ctrl {
            if !self.rows.remove(&i) {
                self.rows.insert(i);
            }
            self.anchor = Some(i);
            false
        } else if let (true, Some(a)) = (shift, self.anchor) {
            self.rows = (a.min(i)..=a.max(i)).collect();
            false
        } else {
            self.select_only(i);
            true
        }
    }

    /// Selected positions below `len`, ascending.
    pub fn sorted(&self, len: usize) -> Vec<usize> {
        let mut v: Vec<usize> = self.rows.iter().copied().filter(|&i| i < len).collect();
        v.sort_unstable();
        v
    }
}

pub struct PendingDelete {
    pub id: u64,
    pub targets: Vec<Target>,
    pub mode: Mode,
    pub ack: bool,
    /// False when some items of a Recycle have no Recycle Bin / Trash on their volume (known once
    /// assessed): those are skipped with the reason, never deleted permanently instead.
    pub has_bin: bool,
    /// Every drive has a Recycle Bin size limit on record (otherwise large items may be deleted for good).
    pub bin_capped: bool,
    pub assessed: Option<Vec<Assessed>>,
    /// Scan tree version the targets were taken from.
    pub epoch: u64,
    /// From the Candidates view (#339): Recycle Bin / Trash only, the dialog offers no permanent
    /// delete for items without a bin (they are skipped).
    pub recycle_only: bool,
    /// With `recycle_only`: what must still hold right before each item goes.
    pub look: LastLook,
}

/// [`trash::Volumes::check`]: why a path has no bin, and whether its bin keeps everything.
type BinCheck<'a> = dyn FnMut(&Path) -> (Option<String>, bool) + 'a;
/// [`diskdelete::run_checked`] with the rules filled in: targets, mode, the question before each
/// item, bin only.
type Runner<'a> = dyn Fn(Vec<Target>, Mode, &dyn Fn(&Target) -> Option<String>, bool) -> Report + 'a;

impl PendingDelete {
    /// The dialog's check, to hand to the worker.
    fn check_job(&self) -> CheckJob {
        CheckJob { targets: self.targets.clone(), id: self.id, mode: self.mode, strict: self.recycle_only }
    }

    /// The confirmed job, to hand to the worker: what the check did not block, and for the
    /// Candidates view the last look with it. `None` while the check still runs.
    fn move_job(self) -> Option<MoveJob> {
        let targets = self.assessed?.into_iter().filter(|a| !matches!(a.verdict, Verdict::Blocked(_))).map(|a| a.target).collect();
        Some(MoveJob { targets, mode: self.mode, look: self.recycle_only.then_some(self.look) })
    }
}

struct CheckJob {
    targets: Vec<Target>,
    id: u64,
    mode: Mode,
    strict: bool,
}

impl CheckJob {
    /// Classifies the targets (`assess`: [`diskdelete::assess`]), then (a Recycle) skips what has no bin, and for the Candidates view
    /// (`strict`) also what its bin would not keep next to what is in it. Nothing is ever deleted
    /// permanently instead.
    fn run(self, assess: &dyn Fn(Vec<Target>) -> Vec<Assessed>, bin: &mut BinCheck<'_>, room: &dyn Fn(&Path) -> trash::Room) -> AssessOut {
        let mut items = assess(self.targets);
        let (mut stay, mut bin_capped) = if self.mode == Mode::Recycle { diskdelete::block_untrashable_with(&mut items, bin) } else { (0, true) };
        if self.strict {
            stay += diskdelete::block_over_limit(&mut items, room);
            bin_capped = true; // what is left has a known limit and fits
        }
        AssessOut { id: self.id, items, has_bin: stay == 0, bin_capped }
    }
}

struct MoveJob {
    targets: Vec<Target>,
    mode: Mode,
    /// Set for the Candidates view, and only then.
    look: Option<LastLook>,
}

impl MoveJob {
    /// Runs the job through `run` ([`diskdelete::run_checked`]). For the Candidates view every item
    /// is looked at again right before it goes and must fit into the bin ([`Keeper::skip`]).
    /// Otherwise the mode is the dialog's, never downgraded: items without a bin were blocked by
    /// the check and are left alone.
    fn run(self, asks: Asks<'_>, run: &Runner<'_>) -> Report {
        match &self.look {
            Some(look) => {
                let keeper = Keeper::new(look, asks);
                run(self.targets, Mode::Recycle, &|t| keeper.skip(&t.path), true)
            }
            None => run(self.targets, self.mode, &|_| None, false),
        }
    }
}

#[derive(Clone)]
pub struct AssessOut {
    pub id: u64,
    pub items: Vec<Assessed>,
    pub has_bin: bool,
    pub bin_capped: bool,
}

#[derive(Clone)]
pub struct JobOut {
    pub report: Report,
    /// The scan tree with the deleted items removed (None when the scan changed meanwhile).
    pub tree: Option<Arc<Tree>>,
    pub epoch: u64,
    /// Set for a Clean up.
    pub clean: Option<super::disk_cleanup::CleanDone>,
}

#[derive(Default)]
pub struct DiskDeleteUi {
    /// Deleting is offered (`Caps::delete_safe`, set by `App::new`). Off, Disk Space only
    /// analyzes and every delete entry says why ([`delete_off_reason`]).
    pub delete_safe: bool,
    pub elevated: Option<bool>,
    pub relaunch: Loader<()>,
    pub rules: Loader<Arc<Rules>>,
    pub sel: Selection,
    pub pending: Option<PendingDelete>,
    pub assess: Loader<AssessOut>,
    pub job: Loader<JobOut>,
    /// What a job did and its report with skipped items, shown after it.
    pub result: Option<(String, Report)>,
    /// The running job moves items to the bin (it deletes nothing).
    moving: bool,
    /// Bytes freed since the last scan started.
    pub freed: u64,
    next_id: u64,
    procs: Vec<(u32, String, Option<String>)>,
}

/// What a context menu asks for.
#[derive(Default)]
pub struct MenuOut {
    pub mode: Option<Mode>,
    pub target: Option<Target>,
    pub want_rules: bool,
}

// ---------------------------------------------------------------- pure helpers

/// Why Disk Space deletes and Clean up are unavailable while `Caps::delete_safe` is off.
pub fn delete_off_reason(lang: Lang) -> String {
    tr!(lang, delete_off_long, system = os_name())
}

/// (destination line, permanent) of the confirm dialog. `has_bin` false: some items
/// of a Recycle have no bin and are skipped; a Recycle never turns into a permanent delete.
pub fn summary_text(lang: Lang, mode: Mode, has_bin: bool, capped: bool) -> (String, bool) {
    match (mode, has_bin) {
        (Mode::Recycle, true) if !capped => (tr!(lang, goes_to_bin_large_warning, bin = disk_words::bin(lang), system = os_name()), true),
        (Mode::Recycle, true) => (tr!(lang, goes_to_bin, bin = disk_words::bin(lang)), false),
        (Mode::Recycle, false) => (tr!(lang, goes_without_bin_warning, bin = disk_words::bin(lang)), false),
        (Mode::Permanent, _) => (tr!(lang, goes_for_good_warning).into(), true),
    }
}

/// The confirm dialog offers "Delete all permanently instead": some items have no bin, and the
/// request did not come from the Candidates view.
pub fn offers_permanent(mode: Mode, has_bin: bool, assessed: bool, recycle_only: bool) -> bool {
    assessed && mode == Mode::Recycle && !has_bin && !recycle_only
}

/// The words of the confirm dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ConfirmText {
    title: Vec<Piece>,
    dest: String,
    goes_to: &'static str,
    button: String,
    permanent: bool,
}

/// What the confirm dialog says for `n` items. `assessed`: the check is done. A request from the
/// Candidates view (`recycle_only`) never speaks of a permanent delete, also not while the check
/// still runs and it is not known what the bin keeps.
fn confirm_text(lang: Lang, n: usize, mode: Mode, has_bin: bool, capped: bool, assessed: bool, recycle_only: bool) -> ConfirmText {
    let (mut dest, mut permanent) = summary_text(lang, mode, has_bin, capped);
    if recycle_only {
        permanent = false;
        dest = match (assessed, has_bin) {
            (false, _) => tr!(lang, bin_checking, bin = disk_words::bin(lang)),
            (true, true) => tr!(lang, goes_to_bin_later, bin = disk_words::bin(lang)),
            (true, false) => tr!(lang, goes_unsure_warning, bin = disk_words::bin(lang)),
        };
    }
    let title = if permanent {
        tr_pieces!(lang, delete_permanently_question, n = n as u64)
    } else if assessed && mode == Mode::Recycle && !has_bin && n == 0 {
        tr_pieces!(lang, move_to_bin_impossible, bin = disk_words::bin(lang))
    } else {
        tr_pieces!(lang, move_to_bin_question, bin = disk_words::bin(lang), n = n as u64)
    };
    let button = if permanent { tr!(lang, delete_permanently_warning).to_string() } else { tr!(lang, move_to_bin, bin = disk_words::bin(lang)) };
    ConfirmText { title, dest, goes_to: if permanent { tr!(lang, deleted_for_good_warning) } else { disk_words::bin(lang) }, button, permanent }
}

/// What a finished job did: (status line, first line of the skipped-items dialog). Moving to the
/// bin frees nothing yet. `clean`: a Clean up, which also empties and purges.
fn done_text(lang: Lang, rep: &Report, clean: bool) -> (String, String) {
    let (n, skipped, size) = (rep.deleted.len(), rep.skipped.len(), format_bytes(rep.freed as f64));
    if rep.mode == Mode::Recycle && !clean {
        let moved = tr!(lang, items_moved, size = size, bin = disk_words::bin(lang), n = n as u64);
        let status = if n == 0 { tr!(lang, nothing_moved).to_string() } else { moved.clone() };
        (status, tr!(lang, moved_and_skipped, moved = moved, skipped = skipped.to_string()))
    } else {
        (tr!(lang, space_freed, size = size.as_str()), tr!(lang, deleted_and_skipped, deleted = n.to_string(), skipped = skipped.to_string(), size = size))
    }
}

/// The delete button is enabled: something is deletable and warnings are acknowledged.
pub fn can_confirm(assessed: &[Assessed], ack: bool) -> bool {
    let deletable = assessed.iter().any(|a| !matches!(a.verdict, Verdict::Blocked(_)));
    let warn = assessed.iter().any(|a| matches!(a.verdict, Verdict::Warn(_)));
    deletable && (!warn || ack)
}

/// The scan tree with `rep.deleted` removed. Files listed live have no index: they are looked
/// up by folder and name, or just subtracted when the scan never saw them.
pub fn apply_report(tree: &Tree, rep: &Report) -> Tree {
    let mut t = tree.clone();
    let (mut nodes, mut files) = diskdelete::tree_updates(&rep.deleted);
    for tg in rep.deleted.iter().filter(|x| x.node.is_none() && x.file.is_none()) {
        if tg.is_dir {
            // A folder deleted from outside the tree's own lists (Cleanup): find it by path.
            nodes.extend(t.find_node(&tg.path));
            continue;
        }
        let Some(dir) = tg.path.parent().and_then(|p| t.find_node(p)) else { continue };
        let name = tg.path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        match t.files_in(dir).into_iter().find(|&i| t.file_name(&t.files[i]).to_lowercase() == name) {
            Some(i) => files.push(i),
            None => t.forget_file(dir, tg.size),
        }
    }
    t.remove(&nodes, &files);
    t
}

pub fn file_target(t: &Tree, idx: usize) -> Option<Target> {
    let f = t.files.get(idx)?;
    Some(Target { path: t.file_path(f), size: f.size, is_dir: false, node: None, file: Some(idx) })
}

/// Context menu of one item. Delete entries are greyed with the reason when deleting is off
/// (`delete_safe` false) or the rules are loaded and block the item; otherwise the dialog does
/// the full check.
pub fn item_menu(ui: &mut egui::Ui, lang: Lang, t: &Target, rules: Option<&Rules>, delete_safe: bool, out: &mut MenuOut) {
    out.want_rules = delete_safe;
    if ui.button(theme::button_text(disk_words::show_in(lang, OS))).clicked() {
        kit::reveal_or_report(ui.ctx(), &t.path);
        ui.close();
    }
    if ui.button(theme::button_text(tr!(lang, copy_path))).clicked() {
        ui.ctx().copy_text(t.path.display().to_string());
        ui.close();
    }
    ui.separator();
    let blocked = if !delete_safe {
        Some(delete_off_reason(lang))
    } else {
        rules.and_then(|r| match diskdelete::classify(&t.path, ItemMeta { is_dir: t.is_dir, size: t.size }, r) {
            Verdict::Blocked(why) => Some(reason(lang, &why)),
            _ => None,
        })
    };
    // No file-system I/O here (the menu is drawn every frame): whether the item's volume has a
    // bin is asked by the dialog's background check, which skips it with the reason.
    for (label, mode) in [(tr!(lang, move_to_bin, bin = disk_words::bin(lang)), Mode::Recycle), (tr!(lang, delete_permanently_more_warning).to_string(), Mode::Permanent)] {
        let r = ui.add_enabled(blocked.is_none(), egui::Button::new(theme::button_text(label)));
        let r = match &blocked {
            Some(why) => r.on_disabled_hover_text(why),
            None => r,
        };
        if r.clicked() {
            out.mode = Some(mode);
            out.target = Some(t.clone());
            ui.close();
        }
    }
}

/// Highlight for a selected row: the table's selected-row wash with a 1 px accent inset.
pub fn paint_selected(p: &egui::Painter, r: Rect, pal: &Palette) {
    p.rect_filled(r, 4.0, pal.selected_row());
    p.rect_stroke(r.shrink(0.5), 4.0, Stroke::new(1.0_f32, pal.accent), egui::StrokeKind::Outside);
}

/// The warnings and the skipped items of a delete / clean up confirmation, in a scroll area:
/// each warning with its reasons, then "Will be skipped" with why. Nothing is drawn when both are
/// empty.
pub fn verdict_lists(ui: &mut egui::Ui, pal: &Palette, lang: Lang, warns: &[&Assessed], blocked: &[&Assessed]) {
    if warns.is_empty() && blocked.is_empty() {
        return;
    }
    let st = theme::status(pal);
    egui::ScrollArea::vertical().max_height(220.0).auto_shrink([true, true]).show_029(ui, [false, true], |ui| {
        for a in warns.iter().take(40) {
            let Verdict::Warn(reasons) = &a.verdict else { continue };
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                draw_icon(ui.painter(), r, Icon::Warning, st.yellow);
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(RichText::new(a.target.path.display().to_string()).font(theme::mono(12.0)).color(pal.text)).truncate());
                    ui.add(egui::Label::new(RichText::new(reasons.iter().map(|r| reason(lang, r)).collect::<Vec<_>>().join(" \u{2022} ")).font(theme::ui(12.0)).color(pal.text_dim)).wrap());
                });
            });
        }
        if warns.len() > 40 {
            ui.label(RichText::new(tr!(lang, more_warnings, count = (warns.len() - 40).to_string())).font(theme::ui(12.0)).color(pal.text_faint));
        }
        if !blocked.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(tr!(lang, will_be_skipped)).font(theme::semibold(13.0)).color(pal.text));
            for a in blocked.iter().take(40) {
                let Verdict::Blocked(why) = &a.verdict else { continue };
                ui.horizontal_top(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    draw_icon(ui.painter(), r, Icon::Shield, pal.text_faint);
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(RichText::new(a.target.path.display().to_string()).font(theme::mono(12.0)).color(pal.text_dim)).truncate());
                        ui.label(RichText::new(reason(lang, why)).font(theme::ui(12.0)).color(pal.text_faint));
                    });
                });
            }
        }
    });
    ui.add_space(6.0);
}

/// Paths in an inset box (the first `max`, then "+n more").
pub fn path_box<'a>(ui: &mut egui::Ui, pal: &Palette, lang: Lang, paths: impl ExactSizeIterator<Item = &'a std::path::Path>, max: usize) {
    let total = paths.len();
    widgets::stroke_outside(egui::Frame::new().fill(pal.well()).stroke(Stroke::new(1.0_f32, pal.row_rule())).corner_radius(6).inner_margin(egui::Margin::symmetric(12, 8))).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        for p in paths.take(max) {
            ui.add(egui::Label::new(RichText::new(p.display().to_string()).font(theme::mono(12.0)).color(pal.text_code())).truncate());
        }
        if total > max {
            ui.label(RichText::new(tr!(lang, more_items, count = (total - max).to_string())).font(theme::ui(12.0)).color(pal.text_faint));
        }
    });
}

// ---------------------------------------------------------------- state machine

impl DiskDeleteUi {
    /// Starts building the rules (installed apps, services, ...) unless they are fresh.
    pub fn ensure_rules(&mut self, rows: &[ProcessRow]) {
        if self.rules.stale(RULES_MAX_AGE) {
            let procs: Vec<_> = rows.iter().map(|r| (r.pid, r.name.clone(), r.path.clone())).collect();
            self.rules.start(move || Ok(Arc::new(diskdelete::build_rules(procs))));
        }
    }

    /// Opens the confirm dialog for `targets`.
    pub fn request(&mut self, targets: Vec<Target>, mode: Mode, epoch: u64, rows: &[ProcessRow]) {
        if !self.delete_safe || targets.is_empty() || self.pending.is_some() || self.job.is_loading() {
            return;
        }
        self.next_id += 1;
        self.procs = rows.iter().map(|r| (r.pid, r.name.clone(), r.path.clone())).collect();
        self.pending = Some(PendingDelete { id: self.next_id, targets, mode, ack: false, has_bin: true, bin_capped: false, assessed: None, epoch, recycle_only: false, look: LastLook::default() });
    }

    /// Opens the confirm dialog for moving `targets` to the Recycle Bin / Trash, with no way to a
    /// permanent delete (the Candidates view).
    pub fn request_recycle_only(&mut self, targets: Vec<Target>, look: LastLook, epoch: u64, rows: &[ProcessRow]) {
        let before = self.next_id;
        self.request(targets, Mode::Recycle, epoch, rows);
        // Only the dialog this call opened (another one may be open already).
        if let Some(p) = self.pending.as_mut().filter(|p| self.next_id != before && p.id == self.next_id) {
            p.recycle_only = true;
            p.look = look;
        }
    }

    /// Plain/Ctrl/Shift click on row `i`. True for a plain click.
    pub fn on_click(&mut self, ui: &egui::Ui, i: usize) -> bool {
        let m = ui.input(|x| x.modifiers);
        self.sel.click(i, m.ctrl || m.command, m.shift)
    }

    /// Context menu of row `i`. A right-clicked row outside the selection replaces it.
    pub fn row_menu(&mut self, lang: Lang, resp: &egui::Response, i: usize, mk: &dyn Fn(usize) -> Option<Target>, rules: Option<&Rules>, out: &mut MenuOut) {
        if resp.secondary_clicked() && !self.sel.rows.contains(&i) {
            self.sel.select_only(i);
        }
        kit::context_menu(resp, |ui| {
            if let Some(t) = mk(i) {
                item_menu(ui, lang, &t, rules, self.delete_safe, out);
            }
        });
    }

    /// Bottom bar, Del / Shift+Del and menu requests for a list of `len` rows. `mk` and `size_of`
    /// describe row i; `menu` is what a context menu asked for this frame.
    #[allow(clippy::too_many_arguments)]
    pub fn finish(&mut self, ui: &mut egui::Ui, pal: &Palette, lang: Lang, bar: Rect, len: usize, size_of: &dyn Fn(usize) -> u64, mk: &dyn Fn(usize) -> Option<Target>, menu: Option<Mode>, epoch: u64, rows: &[ProcessRow]) {
        let picked = self.sel.sorted(len);
        let mut mode = menu;
        if !picked.is_empty() {
            let total: u64 = picked.iter().map(|&i| size_of(i)).sum();
            // The bar floats above the bottom of the reserved strip (see [`BAR_H`]) and stays out
            // of the way of a dialog that is open for this selection.
            if self.pending.is_none() && !self.job.is_loading() {
                kit::floating_bar(ui, bar.translate(vec2(0.0, 12.0)), "disk-selection", |ui| {
                    ui.label(RichText::new(tr!(lang, rows_selected, count = picked.len().to_string(), size = format_bytes(total as f64))).font(theme::semibold(13.0)).color(pal.text));
                    ui.add_space(8.0);
                    if !self.delete_safe {
                        ui.add(egui::Label::new(RichText::new(tr!(lang, delete_off, system = os_name())).font(theme::ui(12.0)).color(pal.text_faint))).on_hover_text(delete_off_reason(lang));
                        return;
                    }
                    if Button::new(&tr!(lang, move_to_bin, bin = disk_words::bin(lang))).size(ButtonSize::Medium).show(ui, pal).clicked() {
                        mode = Some(Mode::Recycle);
                    }
                    if Button::danger(tr!(lang, delete_permanently_warning)).size(ButtonSize::Medium).show(ui, pal).clicked() {
                        mode = Some(Mode::Permanent);
                    }
                });
            }
            if self.delete_safe && mode.is_none() && self.pending.is_none() && !ui.ctx().egui_wants_keyboard_input() {
                let (del, shift) = ui.input(|i| (i.key_pressed(egui::Key::Delete), i.modifiers.shift));
                if del {
                    mode = Some(if shift { Mode::Permanent } else { Mode::Recycle });
                }
            }
        }
        if let (Some(m), false) = (mode, picked.is_empty()) {
            self.request(picked.iter().filter_map(|&i| mk(i)).collect(), m, epoch, rows);
        }
    }
}

// ---------------------------------------------------------------- App glue

impl App {
    /// Amber banner at the top of Disk Space while TMOP is not elevated (Windows: the relaunch
    /// needs `Caps::elevate_relaunch`).
    pub fn disk_admin_panel(&mut self, ui: &mut egui::Ui, rect: Rect, pal: &Palette, lang: Lang) {
        let st = theme::status(pal);
        let p = ui.painter().clone();
        widgets::tinted_card(&p, rect, pal, st.warn);
        draw_icon(&p, Rect::from_center_size(pos2(rect.left() + 26.0, rect.center().y), vec2(18.0, 18.0)), Icon::Alert, st.warn);
        let busy = self.pro.del.relaunch.is_loading();
        let btn_w = widgets::text_width(&p, tr!(lang, restart_as_admin), theme::ui(12.0)).max(150.0) + 60.0;
        let txt_w = (rect.width() - 46.0 - btn_w - 28.0).max(40.0);
        widgets::text_fit(&p, pos2(rect.left() + 46.0, rect.center().y), Align2::LEFT_CENTER, tr!(lang, disk_not_admin), theme::ui(13.0), st.yellow, txt_w);
        let btn = Rect::from_min_max(pos2(rect.right() - btn_w - 8.0, rect.top()), pos2(rect.right() - 8.0, rect.bottom()));
        let mut clicked = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(btn).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                clicked = Button::new(tr!(lang, restart_as_admin)).icon(Icon::Shield).size(ButtonSize::Small).show(ui, pal).clicked();
            });
        });
        if clicked {
            let root = self.pro.disk_tree.as_ref().map(|(t, _)| t.root.clone()).unwrap_or_else(|| PathBuf::from(self.pro.disk_root.trim()));
            self.pro.del.relaunch.start(move || diskdelete::relaunch_elevated(&root));
        }
    }

    /// Polls the delete workers and shows the dialogs. Called every frame.
    pub fn disk_delete_dialogs(&mut self, ctx: &egui::Context, pal: &Palette) {
        let lang = self.lang();
        // --- elevation relaunch
        if self.pro.del.relaunch.poll() {
            match self.pro.del.relaunch.get() {
                Some(Ok(())) => self.quit(ctx),
                Some(Err(e)) => self.status = e.clone(),
                None => {}
            }
        }
        // --- rules, assessment
        let d = &mut self.pro.del;
        d.rules.poll();
        if d.assess.poll() {
            if let (Some(out), Some(p)) = (d.assess.ok(), d.pending.as_mut()) {
                if out.id == p.id {
                    p.has_bin = out.has_bin;
                    p.bin_capped = out.bin_capped;
                    p.assessed = Some(out.items.clone());
                }
            }
        }
        if let Some(p) = &d.pending {
            if d.rules.stale(RULES_MAX_AGE) {
                let procs = d.procs.clone();
                d.rules.start(move || Ok(Arc::new(diskdelete::build_rules(procs))));
            } else if p.assessed.is_none() && !d.assess.is_loading() && !d.rules.is_loading() {
                if let Some(rules) = d.rules.ok().cloned() {
                    let job = p.check_job();
                    d.assess.start(move || {
                        let mut vols = trash::Volumes::default();
                        Ok(job.run(&|t| diskdelete::assess(t, &rules), &mut |p| vols.check(p), &trash::room))
                    });
                }
            }
        }
        if d.assess.is_loading() || d.rules.is_loading() || d.job.is_loading() || d.relaunch.is_loading() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        // --- finished job
        if self.pro.del.job.poll() {
            match self.pro.del.job.ok().cloned() {
                Some(out) => self.disk_job_done(out),
                None => {
                    self.pro.del.moving = false;
                    self.status = self.pro.del.job.error().map_or_else(|| tr!(lang, delete_failed).to_string(), str::to_string);
                }
            }
        }
        self.clean_dialogs(ctx, pal);
        self.disk_confirm_window(ctx, pal);
        self.disk_progress_and_result_windows(ctx, pal);
    }

    fn disk_job_done(&mut self, out: JobOut) {
        let rep = out.report;
        if let Some(t) = out.tree {
            if let Some((_, g)) = &self.pro.disk_tree {
                if self.pro.disk_epoch() == out.epoch {
                    self.pro.disk_tree = Some((t, *g));
                    self.pro.disk_edits += 1;
                }
            }
        }
        let (status, head) = done_text(self.lang(), &rep, out.clean.is_some());
        let d = &mut self.pro.del;
        d.moving = false;
        if rep.mode == Mode::Permanent || out.clean.is_some() {
            d.freed += rep.freed;
        }
        d.sel.clear();
        self.pro.cand.after_delete(&rep);
        self.pro.recent.stale = true;
        match out.clean {
            Some(done) => self.pro.clean.after_clean(&rep, done, self.caps.volcache),
            None => self.pro.clean.started = false, // Cleanup measures again
        }
        self.status = status;
        self.pro.disk_files_for = None;
        self.pro.volumes.start(|| Ok(crate::pro::diskspace::volumes()));
        if !rep.skipped.is_empty() {
            self.pro.del.result = Some((head, rep));
        }
    }

    fn disk_confirm_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        let lang = self.lang();
        let Some(p) = self.pro.del.pending.as_mut() else { return };
        let st = theme::status(pal);
        let assessed = p.assessed.as_deref();
        let all: Vec<&Target> = match assessed {
            Some(a) => a.iter().filter(|x| !matches!(x.verdict, Verdict::Blocked(_))).map(|x| &x.target).collect(),
            None => p.targets.iter().collect(),
        };
        let size: u64 = all.iter().map(|t| t.size).sum();
        let ConfirmText { title, dest, goes_to, button, permanent } = confirm_text(lang, all.len(), p.mode, p.has_bin, p.bin_capped, assessed.is_some(), p.recycle_only);
        let warns: Vec<&Assessed> = assessed.map(|a| a.iter().filter(|x| matches!(x.verdict, Verdict::Warn(_))).collect()).unwrap_or_default();
        let blocked: Vec<&Assessed> = assessed.map(|a| a.iter().filter(|x| matches!(x.verdict, Verdict::Blocked(_))).collect()).unwrap_or_default();
        let skipped_in_use = assessed.map(diskdelete::in_use_skipped).unwrap_or(0);
        let mut ack = p.ack;
        let ok_to_go = assessed.map(|a| can_confirm(a, ack)).unwrap_or(false);
        let mut answer = None;
        let n = all.len();
        // Some items have no bin: they are skipped, and the user may choose a permanent delete instead.
        let no_bin = assessed.is_some() && p.mode == Mode::Recycle && !p.has_bin;
        let mut go_permanent = false;
        let icon = if permanent { (Icon::Octagon, st.danger) } else if no_bin { (Icon::Alert, st.warn) } else { (Icon::Disk, st.info) };
        let warn_count = if assessed.is_none() { tr!(lang, warnings_checking).to_string() } else if warns.is_empty() { tr!(lang, warnings_none).to_string() } else { warns.len().to_string() };
        kit::dialog(ctx, "disk-delete", |ui| {
            kit::dialog_header(ui, pal, Some(icon), &title, &dest);
            ui.add_space(12.0);
            kit::fact_box(
                ui,
                pal,
                &[(tr!(lang, fact_items), &n.to_string(), None), (tr!(lang, size), &format_bytes(size as f64), None), (tr!(lang, fact_goes_to), goes_to, Some(if permanent { st.danger_text } else { st.ok })), (tr!(lang, fact_warnings), &warn_count, (!warns.is_empty()).then_some(st.yellow))],
            );
            ui.add_space(10.0);
            path_box(ui, pal, lang, all.iter().map(|t| t.path.as_path()), 5);
            ui.add_space(8.0);
            if assessed.is_none() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(tr!(lang, checking_safety)).color(pal.text_dim));
                });
            }
            if skipped_in_use > 0 {
                ui.label(RichText::new(super::disk_cleanup::in_use_skipped_text(lang, skipped_in_use as u64, diskdelete::IN_USE_CAP)).font(theme::ui(12.0)).color(st.yellow));
                ui.add_space(4.0);
            }
            verdict_lists(ui, pal, lang, &warns, &blocked);
            if !warns.is_empty() {
                ui.checkbox(&mut ack, theme::button_text(tr!(lang, i_know_warning)));
                ui.add_space(4.0);
            }
            if offers_permanent(p.mode, p.has_bin, assessed.is_some(), p.recycle_only) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!(lang, only_for_good_warning, bin = disk_words::bin(lang))).font(theme::ui(12.0)).color(pal.text_dim));
                    // It turns the whole selection into a permanent delete (shown again to confirm).
                    go_permanent = Button::danger(tr!(lang, delete_all_instead_warning)).size(ButtonSize::Small).show(ui, pal).clicked();
                });
                ui.add_space(4.0);
            }
            answer = confirm_row(ui, pal, tr!(lang, cancel), &button, if permanent { ButtonKind::DangerFill } else { ButtonKind::Primary }, ok_to_go);
        });
        p.ack = ack;
        if go_permanent {
            // A new request in permanent mode, checked again and confirmed again in the dialog.
            p.mode = Mode::Permanent;
            p.ack = false;
            p.assessed = None;
            self.pro.del.next_id += 1;
            if let Some(p) = self.pro.del.pending.as_mut() {
                p.id = self.pro.del.next_id;
            }
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            answer = Some(false);
        }
        match answer {
            Some(true) => self.disk_start_job(),
            Some(false) => self.pro.del.pending = None,
            None => {}
        }
    }

    /// Hands the deletable targets to the worker thread.
    fn disk_start_job(&mut self) {
        if !self.pro.del.delete_safe {
            self.pro.del.pending = None;
            return;
        }
        if self.pro.del.job.is_loading() {
            self.status = tr!(self.lang(), delete_running).into();
            return;
        }
        if self.pro.recent.restoring() {
            self.status = tr!(self.lang(), recent_restoring).into();
            return;
        }
        let Some(p) = self.pro.del.pending.take() else { return };
        let epoch = p.epoch;
        let Some(job) = p.move_job() else { return };
        let rules = self.pro.del.rules.ok().cloned();
        self.pro.del.moving = job.mode == Mode::Recycle;
        let tree = self.pro.disk_tree.as_ref().filter(|_| self.pro.disk_epoch() == epoch).map(|(t, _)| t.clone());
        let tag = Job::now(if job.look.is_some() { Origin::Candidates } else { Origin::Hand });
        self.pro.del.job.start(move || {
            let asks = Asks { inputs: &candidates::inputs_now, room: &trash::room, clock: &Instant::now };
            let report = job.run(asks, &|t, m, skip, bin_only| diskdelete::run_checked(t, m, rules.as_deref(), skip, bin_only, &tag));
            let tree = tree.map(|t| Arc::new(apply_report(&t, &report)));
            Ok(JobOut { report, tree, epoch, clean: None })
        });
    }

    fn disk_progress_and_result_windows(&mut self, ctx: &egui::Context, pal: &Palette) {
        let st = theme::status(pal);
        let lang = self.lang();
        if self.pro.del.job.is_loading() {
            let title = if self.pro.del.moving { tr_pieces!(lang, moving_to_bin, bin = disk_words::bin(lang)) } else { tr_pieces!(lang, deleting) };
            kit::dialog(ctx, "disk-deleting", |ui| {
                kit::dialog_header(ui, pal, None, &title, "");
                ui.add_space(6.0);
                ui.spinner();
            });
            return;
        }
        let Some((head, rep)) = &self.pro.del.result else { return };
        let mut close = false;
        kit::dialog(ctx, "disk-skipped", |ui| {
            kit::dialog_header(ui, pal, Some((Icon::Alert, st.warn)), &tr_pieces!(lang, items_skipped), head);
            ui.add_space(10.0);
            egui::ScrollArea::vertical().max_height(300.0).auto_shrink([true, true]).show_029(ui, [false, true], |ui| {
                for (t, why) in &rep.skipped {
                    ui.add(egui::Label::new(RichText::new(disk_words::skipped_name(lang, &t.path)).font(theme::mono(12.0)).color(pal.text)).truncate());
                    ui.label(RichText::new(reason(lang, why)).font(theme::ui(12.0)).color(pal.text_dim));
                    ui.add_space(2.0);
                }
            });
            ui.add_space(8.0);
            close = kit::dialog_buttons(ui, pal, &[kit::DialogButton::Secondary(tr!(lang, close))]).is_some();
        });
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.pro.del.result = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::trash_word;
    use crate::pro::candidates::live::ItemCheck;
    use crate::pro::candidates::{GroupKind, Level};
    use crate::pro::diskspace::{FileRec, Names, Node, ScanMethod, NO_PARENT};

    fn asm(path: &str, verdict: Verdict) -> Assessed {
        Assessed { target: Target { path: PathBuf::from(path), size: 1, is_dir: false, node: None, file: None }, verdict }
    }

    #[test]
    fn selection_click_rules() {
        let mut s = Selection::default();
        assert!(s.click(3, false, false));
        assert_eq!((s.rows.len(), s.anchor), (1, Some(3)));
        assert!(!s.click(5, true, false));
        assert_eq!(s.sorted(10), vec![3, 5]);
        assert!(!s.click(3, true, false));
        assert_eq!(s.sorted(10), vec![5]);
        // Shift selects anchor..=i in either direction and keeps the anchor.
        s.click(5, false, false);
        assert!(!s.click(8, false, true));
        assert_eq!(s.sorted(20), vec![5, 6, 7, 8]);
        assert!(!s.click(2, false, true));
        assert_eq!(s.sorted(20), vec![2, 3, 4, 5]);
        // Shift without an anchor behaves like a plain click.
        let mut s = Selection::default();
        assert!(s.click(4, false, true));
        assert_eq!(s.sorted(20), vec![4]);
        assert_eq!(s.sorted(4), Vec::<usize>::new());
    }

    #[test]
    fn selection_resets_on_navigation() {
        let mut s = Selection::default();
        s.reset(1, 0);
        s.click(2, false, false);
        s.reset(1, 0);
        assert_eq!(s.rows.len(), 1);
        s.reset(2, 0);
        assert!(s.rows.is_empty() && s.anchor.is_none());
        s.click(2, false, false);
        s.reset(2, 7);
        assert!(s.rows.is_empty());
    }

    #[test]
    fn dialog_summary_text() {
        let (b, perm) = summary_text(Lang::En, Mode::Recycle, true, true);
        assert!(b.contains(trash_word()) && !perm);
        // No bin for some items: they are skipped, never deleted permanently instead.
        let (b, perm) = summary_text(Lang::En, Mode::Recycle, false, true);
        assert!(b.contains(&format!("no {}", trash_word())) && b.contains("nothing is deleted permanently") && !perm);
        let (b, perm) = summary_text(Lang::En, Mode::Permanent, true, true);
        assert!(b.contains("cannot be undone") && perm);
        let (b, _) = summary_text(Lang::En, Mode::Recycle, true, false);
        assert!(b.contains("may be deleted permanently") && !b.contains("can be restored"));
    }

    /// The Candidates view's request is Recycle only and marked so; it never takes over a dialog
    /// that is already open.
    #[test]
    fn recycle_only_requests() {
        let mut d = DiskDeleteUi { delete_safe: true, ..Default::default() };
        let t = Target { path: PathBuf::from("c:\\x"), size: 1, is_dir: false, node: None, file: None };
        let look = LastLook { checks: vec![ItemCheck { path: t.path.clone(), is_dir: false, size: 1, files: 1, newest: None, kind: GroupKind::OldInstallers, level: Level::CheckFirst }], guards: vec![] };
        d.request_recycle_only(vec![t.clone()], look, 0, &[]);
        let p = d.pending.as_ref().unwrap();
        assert!(p.recycle_only && p.mode == Mode::Recycle);
        assert_eq!(p.look.checks.len(), 1, "what must still hold comes along");
        // The dialog's check asks what the bin still takes; the normal delete does not.
        let allowed = |t: Vec<Target>| t.into_iter().map(|target| Assessed { target, verdict: Verdict::Allowed }).collect::<Vec<_>>();
        let full = |_: &Path| trash::Room::Unknown("not known".into());
        let out = p.check_job().run(&allowed, &mut |_| (None, false), &full);
        assert!(matches!(&out.items[0].verdict, Verdict::Blocked(_)) && !out.has_bin);
        d.pending = None;
        d.request(vec![t.clone()], Mode::Recycle, 0, &[]);
        let out = d.pending.as_ref().unwrap().check_job().run(&allowed, &mut |_| (None, false), &full);
        assert!(!out.bin_capped && out.has_bin, "it warns instead");
        d.pending = None;
        d.request(vec![t.clone()], Mode::Permanent, 0, &[]);
        d.request_recycle_only(vec![t], LastLook::default(), 0, &[]);
        let p = d.pending.as_ref().unwrap();
        assert!(!p.recycle_only && p.mode == Mode::Permanent, "the open dialog is left as it was");
    }

    /// The permanent way out of the dialog exists only after the check, for items without a bin,
    /// and never for the Candidates view.
    #[test]
    fn candidates_are_never_offered_a_permanent_delete() {
        assert!(offers_permanent(Mode::Recycle, false, true, false));
        assert!(!offers_permanent(Mode::Recycle, false, true, true), "from the Candidates view");
        assert!(!offers_permanent(Mode::Recycle, true, true, false) && !offers_permanent(Mode::Recycle, false, false, false) && !offers_permanent(Mode::Permanent, false, true, false));
        // Not in any state of the dialog, also while the check runs and nothing is known yet.
        for (n, has_bin, capped, assessed) in (0..24).map(|i| (i / 8, i & 1 != 0, i & 2 != 0, i & 4 != 0)) {
            let t = confirm_text(Lang::En, n, Mode::Recycle, has_bin, capped, assessed, true);
            let all = format!("{t:?}").replace("permanent: false", "").to_lowercase();
            assert!(!t.permanent && !all.contains("permanent") && !all.contains("for good"), "{t:?}");
        }
        assert!(confirm_text(Lang::En, 3, Mode::Permanent, true, true, true, false).permanent);
    }

    /// The hand-over from the confirmed dialog to the worker: a Candidates request always carries
    /// its last look, the bin's budget and the bin-only mode; any other delete keeps its own mode
    /// and has no such question (a made-up runner: nothing is touched).
    #[test]
    fn the_job_carries_the_last_look() {
        let d = crate::testenv::TempDir::new("handover");
        std::fs::write(d.join("a.img"), vec![1u8; 5000]).unwrap();
        let md = std::fs::metadata(d.join("a.img")).unwrap();
        let size = crate::pro::diskspace::allocated(&md);
        let t = |p: &str| Target { path: d.join(p), size, is_dir: false, node: None, file: None };
        let look = LastLook { checks: vec![ItemCheck { path: d.join("a.img"), is_dir: false, size, files: 1, newest: md.modified().ok(), kind: GroupKind::LargeUntouched, level: Level::CheckFirst }], guards: vec![] };
        let ok = |t: Target| Assessed { target: t, verdict: Verdict::Allowed };
        let inputs = || candidates::Inputs::new(&Rules::default(), Ok(vec![]), candidates::AccessClock::Unknown, true, std::time::SystemTime::UNIX_EPOCH);
        // (mode, bin only, the reasons to skip) as the runner gets them.
        let job = |d: &mut DiskDeleteUi, limit: u64| {
            let mut p = d.pending.take().unwrap();
            assert!(p.assessed.is_none());
            p.assessed = Some(vec![ok(t("a.img")), ok(t("unknown.img")), Assessed { target: t("blocked"), verdict: Verdict::Blocked("x".into()) }]);
            let seen = std::cell::RefCell::new(None);
            let room = move |_: &Path| trash::Room::Limited { drive: "x:".into(), limit, used: 0 };
            p.move_job().unwrap().run(Asks { inputs: &inputs, room: &room, clock: &Instant::now }, &|targets, mode, skip, bin_only| {
                *seen.borrow_mut() = Some((mode, bin_only, targets.iter().map(skip).collect::<Vec<_>>()));
                Report::default()
            });
            seen.into_inner().unwrap()
        };
        let mut ui = DiskDeleteUi { delete_safe: true, ..Default::default() };
        ui.request_recycle_only(vec![t("a.img")], look.clone(), 0, &[]);
        let (mode, bin_only, why) = job(&mut ui, u64::MAX);
        assert!(mode == Mode::Recycle && bin_only && why.len() == 2, "the blocked item is not handed over");
        assert!(why[0].is_none() && why[1].as_ref().unwrap().contains("scan again"), "{why:?}");
        ui.request_recycle_only(vec![t("a.img")], look, 0, &[]);
        assert!(job(&mut ui, 1).2[0].as_ref().unwrap().contains("would not fit"), "the budget comes along");
        ui.request(vec![t("a.img")], Mode::Permanent, 0, &[]);
        assert_eq!(job(&mut ui, 1), (Mode::Permanent, false, vec![None, None]));
        ui.request(vec![t("a.img")], Mode::Recycle, 0, &[]);
        assert!(ui.pending.take().unwrap().move_job().is_none(), "not before the check is done");
    }

    /// Moving to the bin frees nothing yet, and the texts say so.
    #[test]
    fn a_move_to_the_bin_is_not_freed_space() {
        let t = Target { path: "a".into(), size: 1024, is_dir: false, node: None, file: None };
        let rep = |mode| Report { mode, deleted: vec![t.clone()], freed: 1024, ..Default::default() };
        let (status, head) = done_text(Lang::En, &rep(Mode::Recycle), false);
        for s in [&status, &head] {
            assert!(s.contains(&format!("moved to the {}; space is freed when the bin is emptied", trash_word())) && !s.contains("deleted"), "{s}");
        }
        let (status, head) = done_text(Lang::En, &rep(Mode::Permanent), false);
        assert!(status.ends_with("freed") && head.contains("1 deleted"));
        assert!(done_text(Lang::En, &rep(Mode::Recycle), true).0.ends_with("freed"), "a Clean up also empties");
        assert_eq!(done_text(Lang::En, &Report::default(), false).0, "Nothing was moved");
    }

    #[test]
    fn confirm_gating() {
        let blocked = asm("c:\\a", Verdict::Blocked("x".into()));
        let warn = asm("c:\\b", Verdict::Warn(vec!["y".into()]));
        let ok = asm("c:\\c", Verdict::Allowed);
        assert!(!can_confirm(&[], true));
        assert!(!can_confirm(std::slice::from_ref(&blocked), true));
        assert!(can_confirm(&[ok.clone(), blocked.clone()], false));
        assert!(!can_confirm(&[ok.clone(), warn.clone()], false));
        assert!(can_confirm(&[ok, warn], true));
    }

    #[test]
    fn report_updates_tree() {
        let mut names = Names::default();
        let mut files = Vec::new();
        for (dir, name, size) in [(0u32, "r.txt", 1u64), (1, "a.bin", 10), (1, "b.bin", 100)] {
            let (o, l) = names.push(name);
            files.push(FileRec { size, mtime: 0, dir, name_off: o, name_len: l, atime: 0, flags: 0 });
        }
        let mk = |name: &str, parent: u32, size: u64, own: u64, files: u64, children: Vec<u32>| Node { name: name.into(), parent, size, own, files, children, ..Default::default() };
        let nodes = vec![mk("r", NO_PARENT, 111, 1, 3, vec![1]), mk("a", 0, 110, 110, 2, vec![])];
        let t = Tree { root: PathBuf::from("r"), nodes, files, names, extensions: vec![], method: ScanMethod::Walker };
        let rep = Report { deleted: vec![file_target(&t, 2).unwrap()], freed: 100, ..Default::default() };
        let t2 = apply_report(&t, &rep);
        assert_eq!((t2.nodes[0].size, t2.nodes[1].size, t2.files.len()), (11, 10, 2));
        assert_eq!(t.files.len(), 3, "the input tree is untouched");
        let rep = Report { deleted: vec![crate::pro::diskdelete::folder_target(&t, 1)], ..Default::default() };
        let t3 = apply_report(&t, &rep);
        assert!(t3.nodes[1].removed && t3.nodes[0].size == 1 && t3.files.len() == 1);
    }
}
