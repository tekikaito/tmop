//! Disk Space "Clean up" view: the category list, its footer and the confirm dialog. The
//! categories and their measuring live in [`crate::pro::cleanup`]; deletion goes through the same
//! classifier, worker, log and skipped list as the manual delete in [`super::disk_delete`].

use super::disk_words;
use super::process_actions::elevation_name;
use crate::i18n::Lang;
use crate::{tr, tr_pieces};
use super::disk_delete::{apply_report, verdict_lists, JobOut};
use super::diskspace_page::{disk_list, disk_row};
use super::kit::{self, section_card, stat_grid, StatTile};
use super::pro_pages::{confirm_row, list_row, RowLook};
use super::theme::{self, Palette};
use super::widgets::{self, tracked_text, Button, ButtonKind, ButtonSize, Icon};
use super::{App, FrameData};
use crate::pro::cleanup::{self, Category, Measured};
use crate::pro::diskdelete::{self, Assessed, Mode, Report, SystemPaths, Target, Verdict};
use crate::pro::diskspace::Tree;
use crate::pro::recent::{self, Job, Origin};
use crate::pro::volcache::{self, Handler};
use crate::pro::{trash, Loader};
use crate::platform::{os_name, trash_word, Os, OS};
use crate::process::{format_bytes, ProcessRow};
use eframe::egui::{self, pos2, vec2, Align2, Rect, RichText, Sense, Stroke};
use super::widgets::ScrollArea029 as _;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// The name of a category of Clean up on `os`. The category itself (`pro::cleanup`) knows no text: a new one does not compile until it
/// has one here.
pub(super) fn category_title(lang: Lang, cat: Category, os: Os) -> &'static str {
    match cat {
        Category::UserCache => tr!(lang, clean_user_cache),
        Category::UserLogs => tr!(lang, clean_user_logs),
        Category::XcodeDerivedData => tr!(lang, clean_xcode_derived_data),
        Category::SystemJournal => tr!(lang, clean_system_journal),
        Category::PackageCache => tr!(lang, clean_package_cache),
        Category::SystemCaches => tr!(lang, clean_system_caches),
        Category::UserTemp => tr!(lang, clean_user_temp),
        Category::WindowsTemp => tr!(lang, clean_windows_temp),
        Category::BrowserCaches => tr!(lang, clean_browser_caches),
        Category::CrashDumps => tr!(lang, clean_crash_dumps),
        Category::WerReports => tr!(lang, clean_wer_reports),
        Category::ThumbnailCache => tr!(lang, clean_thumbnail_cache),
        Category::UpdateDownloads => tr!(lang, clean_update_downloads),
        Category::DeliveryOptimization => tr!(lang, clean_delivery_optimization),
        Category::RecycleBin if os == Os::Windows => tr!(lang, clean_recycle_bin_windows),
        Category::RecycleBin => tr!(lang, clean_recycle_bin),
        Category::OldDownloads => tr!(lang, clean_old_downloads),
        Category::DevArtifacts => tr!(lang, clean_dev_artifacts),
    }
}

/// The line under [`category_title`].
pub fn category_detail(lang: Lang, cat: Category, os: Os) -> &'static str {
    match cat {
        Category::UserCache if os == Os::MacOs => tr!(lang, clean_user_cache_macos_detail),
        Category::UserCache => tr!(lang, clean_user_cache_detail),
        Category::UserLogs => tr!(lang, clean_user_logs_detail),
        Category::XcodeDerivedData => tr!(lang, clean_xcode_derived_data_detail),
        Category::SystemJournal => tr!(lang, clean_system_journal_detail),
        Category::PackageCache => tr!(lang, clean_package_cache_detail),
        Category::SystemCaches => tr!(lang, clean_system_caches_detail),
        Category::ThumbnailCache if os != Os::Windows => tr!(lang, clean_thumbnail_cache_unix_detail),
        Category::UserTemp => tr!(lang, clean_user_temp_detail),
        Category::WindowsTemp => tr!(lang, clean_windows_temp_detail),
        Category::BrowserCaches => tr!(lang, clean_browser_caches_detail),
        Category::CrashDumps => tr!(lang, clean_crash_dumps_detail),
        Category::WerReports => tr!(lang, clean_wer_reports_detail),
        Category::ThumbnailCache => tr!(lang, clean_thumbnail_cache_detail),
        Category::UpdateDownloads => tr!(lang, clean_update_downloads_detail),
        Category::DeliveryOptimization => tr!(lang, clean_delivery_optimization_detail),
        Category::RecycleBin if os == Os::Windows => tr!(lang, clean_recycle_bin_windows_warning),
        Category::RecycleBin => tr!(lang, clean_recycle_bin_warning),
        Category::OldDownloads if os == Os::Windows => tr!(lang, clean_old_downloads_windows_detail),
        Category::OldDownloads => tr!(lang, clean_old_downloads_detail),
        Category::DevArtifacts if os == Os::Windows => tr!(lang, clean_dev_artifacts_windows_detail),
        Category::DevArtifacts => tr!(lang, clean_dev_artifacts_detail),
    }
}

const ROW_H: f32 = 56.0;
const LIST_ROW_H: f32 = 22.0;
const RULES_MAX_AGE: Duration = Duration::from_secs(120);

/// Analyze (treemap and lists), Clean up, Candidates (#339) or Recent (what was removed, #343); in the order of the switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiskMode {
    #[default]
    Analyze,
    Cleanup,
    Candidates,
    Recent,
}

/// Result of the background measuring of the fixed locations.
pub struct Fixed {
    pub sys: SystemPaths,
    pub measured: Vec<Measured>,
}

/// One checked category going into the dialog.
#[derive(Clone)]
pub struct CatSel {
    pub cat: Category,
    pub targets: Vec<Target>,
}

#[derive(Clone)]
pub struct CleanAssess {
    pub id: u64,
    /// Assessed items per `CleanPending::cats` entry, same order. Items of the Recycle Bin / Trash
    /// categories on a volume without one are Blocked with the reason (skipped, never deleted
    /// permanently instead).
    pub items: Vec<Vec<Assessed>>,
    /// Every bin those items go to has a size limit on record (else large items may be deleted for good).
    pub bin_capped: bool,
}

pub struct CleanPending {
    pub id: u64,
    pub cats: Vec<CatSel>,
    /// Checked Windows Disk Cleanup handlers (purged by Windows, not through the classifier).
    pub vols: Vec<Handler>,
    pub drive: String,
    /// Bytes in the Recycle Bin when "Empty Recycle Bin" is checked.
    pub bin_bytes: Option<u64>,
    pub ack: bool,
    pub assessed: Option<CleanAssess>,
    /// Scan tree version the tree-based items were taken from.
    pub epoch: u64,
    pub procs: Vec<(u32, String, Option<String>)>,
}

#[derive(Default)]
pub struct CleanupUi {
    pub fixed: Loader<Fixed>,
    /// The fixed locations were measured (cleared to measure again).
    pub started: bool,
    /// Old Downloads and developer artifacts, with the scan tree version they were measured for.
    pub tree_m: Loader<(u64, Vec<Measured>)>,
    pub tree_for: Option<u64>,
    pub checked: HashMap<Category, bool>,
    pub expanded: HashSet<Category>,
    pub pending: Option<CleanPending>,
    pub assess: Loader<CleanAssess>,
    /// Windows Disk Cleanup handlers of the system drive (helper process), measured with `fixed`.
    pub vols: Loader<Vec<Handler>>,
    pub vol_checked: HashMap<String, bool>,
    /// The handlers must be queried again; done as soon as no query is running. The previous answer stays
    /// in place meanwhile (the Loader keeps its value), so covered categories do not reappear.
    pub vols_dirty: bool,
    /// Set after a Clean up: measure again only the handlers it purged (the rest did not change); a full
    /// query takes seconds and keeps "Clean up selected" disabled meanwhile.
    pub vols_only: Option<Vec<String>>,
    /// Handlers the running partial query measures again (see `poll_vols`).
    vols_checking: Vec<String>,
    next_id: u64,
}

/// What a finished Clean up hands back to the page.
#[derive(Clone)]
pub struct CleanDone {
    /// Handlers to query again: the purged ones plus the Recycle Bin (recycled items land there).
    pub requery: Vec<String>,
    /// The Recycle Bin read after the job (on the worker thread; it can be slow).
    pub recycle_bin: Measured,
}

impl CleanupUi {
    /// After a Clean up: drop what it deleted from the fixed locations instead of measuring them all again
    /// (seconds), take the Recycle Bin read by the job, and query only the handlers it changed (only with
    /// `volcache`: elsewhere no handler query runs that would clear the flag again).
    pub fn after_clean(&mut self, report: &Report, done: CleanDone, volcache: bool) {
        let gone: HashSet<&std::path::Path> = report.deleted.iter().map(|t| t.path.as_path()).collect();
        let loading = self.fixed.is_loading();
        match self.fixed.ok_mut() {
            // A measurement still running (Refresh during the job) may predate the deletes: measure again after it.
            Some(_) if loading => self.started = false,
            Some(f) => {
                for m in &mut f.measured {
                    if m.cat == Category::RecycleBin {
                        *m = done.recycle_bin.clone();
                    } else {
                        m.forget(&gone);
                    }
                }
            }
            None => self.started = false,
        }
        if volcache {
            self.vols_only = Some(done.requery);
            self.vols_dirty = true;
        }
    }

    /// A measurement or handler query is due or running, so a Clean up would act on stale sizes.
    pub fn measuring(&self, volcache: bool) -> bool {
        (volcache && self.vols_dirty) || self.vols.is_loading() || self.fixed.is_loading()
    }

    /// Polls the handler query. When a partial one leaves a handler that covers a category failed or missing,
    /// that category shows again with sizes from before the purge, so the fixed locations are measured again.
    pub fn poll_vols(&mut self) {
        if !self.vols.poll() {
            return;
        }
        let checked = std::mem::take(&mut self.vols_checking);
        let all = self.vols.ok().map(Vec::as_slice).unwrap_or_default();
        let failed = |id: &String| !volcache::covers(id).is_empty() && all.iter().find(|h| h.id.eq_ignore_ascii_case(id)).is_none_or(|h| h.error.is_some());
        if checked.iter().any(failed) {
            self.started = false;
        }
    }

    pub fn is_checked(&self, c: Category) -> bool {
        self.checked.get(&c).copied().unwrap_or(c.preselected())
    }

    pub fn is_vol_checked(&self, id: &str) -> bool {
        self.vol_checked.get(id).copied().unwrap_or_else(|| volcache::preselected(id))
    }

    /// Categories to show: all, minus those a working Windows handler replaces. When the helper failed
    /// (or has not answered yet) nothing is hidden, so nothing is lost.
    pub fn visible(&self, elevated: bool) -> Vec<Category> {
        let hidden = self.vols.ok().map(|v| volcache::hidden_categories(v, elevated)).unwrap_or_default();
        Category::all().iter().copied().filter(|c| c.supported() && !hidden.contains(c)).collect()
    }

    /// `cat` cannot be selected: root-only rows always, administrator-only ones unless elevated.
    pub fn locked(cat: Category, elevated: bool) -> bool {
        cat.read_only() || (cat.needs_admin() && !elevated)
    }

    /// Handlers shown in the "Windows Disk Cleanup" group.
    pub fn vol_list(&self, elevated: bool) -> Vec<Handler> {
        self.vols.ok().map(|v| volcache::listed(v, elevated)).unwrap_or_default()
    }

    /// Checked handlers a cleanup would purge (administrator-only ones only when elevated).
    pub fn selected_vols(&self, elevated: bool) -> Vec<Handler> {
        self.vol_list(elevated).into_iter().filter(|h| h.size > 0 && (elevated || !h.needs_admin) && self.is_vol_checked(&h.id)).collect()
    }

    /// Measurement of `cat`; the scan-based ones only when they match scan version `epoch`.
    pub fn measured(&self, cat: Category, epoch: u64) -> Option<&Measured> {
        if cat.needs_scan() {
            self.tree_m.ok().filter(|(e, _)| *e == epoch).and_then(|(_, v)| v.iter().find(|m| m.cat == cat))
        } else {
            self.fixed.ok().and_then(|f| f.measured.iter().find(|m| m.cat == cat))
        }
    }
}

// ---------------------------------------------------------------- pure helpers

/// (bytes, items) of what a cleanup would take from `m`; items needing administrator are left out
/// unless elevated.
pub fn selectable(m: &Measured, elevated: bool) -> (u64, u64) {
    if m.cat == Category::RecycleBin {
        return (m.bytes, m.count);
    }
    m.items.iter().filter(|i| elevated || !i.needs_admin).fold((0, 0), |(b, n), i| (b + i.size, n + 1))
}

/// (destination text, permanent) of a category in the confirm dialog. `capped`: the Recycle Bin has a size
/// limit on record, otherwise Windows may delete large items for good and the text must not promise a restore.
/// Items without a bin are not counted here: they are skipped (see [`CleanAssess::items`]).
pub fn dest_text(lang: Lang, cat: Category, capped: bool) -> (String, bool) {
    match (cat, cat.mode()) {
        (Category::RecycleBin, _) if cfg!(windows) => (tr!(lang, dest_emptied_windows_warning).into(), true),
        (Category::RecycleBin, _) => (tr!(lang, dest_emptied_warning).into(), true),
        (_, Mode::Recycle) if !capped => (tr!(lang, dest_bin_large_warning, bin = disk_words::bin(lang), system = os_name()), true),
        (_, Mode::Recycle) => (tr!(lang, dest_bin, bin = disk_words::bin(lang)), false),
        _ => (tr!(lang, dest_deleted_warning).into(), true),
    }
}

/// Footer summary: total bytes and number of categories that have something to clean.
pub fn footer_totals(ms: &[(&Measured, bool)], elevated: bool) -> (u64, usize) {
    let mut total = 0;
    let mut n = 0;
    for (m, checked) in ms {
        let (b, c) = selectable(m, elevated);
        if *checked && (c > 0 || b > 0) {
            total += b;
            n += 1;
        }
    }
    (total, n)
}


fn to_target(i: &cleanup::CleanItem) -> Target {
    Target { path: i.path.clone(), size: i.size, is_dir: i.is_dir, node: i.node, file: i.file }
}

/// Drops the items that another kept folder already holds (a cache folder that also has a
/// `node_modules` inside, the same folder in two categories), so nothing is counted or deleted
/// twice. `key` gives (path, is_dir, live): only a live (not Blocked) folder holds what is under
/// it, so an item inside a skipped folder stays in its own category, and a live copy of a path
/// wins over a Blocked one. Otherwise the first list to name a path keeps it.
pub fn keep_outermost<T>(lists: &mut [Vec<T>], key: impl Fn(&T) -> (&Path, bool, bool)) {
    let (mut live, mut live_dirs): (HashSet<PathBuf>, HashSet<PathBuf>) = Default::default();
    for (p, dir, _) in lists.iter().flatten().map(&key).filter(|k| k.2) {
        live.insert(p.to_path_buf());
        if dir {
            live_dirs.insert(p.to_path_buf());
        }
    }
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for l in lists.iter_mut() {
        l.retain(|x| {
            let (p, _, alive) = key(x);
            p.ancestors().skip(1).all(|a| !live_dirs.contains(a)) && (alive || !live.contains(p)) && seen.insert(p.to_path_buf())
        });
    }
}

/// [`keep_outermost`] over the assessed items of a clean up, run after the safety check so a
/// folder that is skipped does not take the items inside it along.
pub fn drop_nested(items: &mut [Vec<Assessed>]) {
    keep_outermost(items, |a| (a.target.path.as_path(), a.target.is_dir, !matches!(a.verdict, Verdict::Blocked(_))));
}

// ---------------------------------------------------------------- page

impl App {
    /// The Clean up view in `rect`. True when the user asked for a scan from the "Run a scan first" state.
    pub fn cleanup_page(&mut self, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>, tree: Option<&Arc<Tree>>, scanning: bool, elevated: bool) -> bool {
        let pal = fd.pal;
        let lang = fd.lang;
        let p = ui.painter().clone();
        let epoch = self.pro.disk_epoch();
        // Off Windows: no Windows Disk Cleanup handlers, and measuring only until deletes are safe.
        let (volcache_on, delete_safe) = (self.caps.volcache, self.pro.del.delete_safe);
        {
            let c = &mut self.pro.clean;
            c.fixed.poll();
            c.tree_m.poll();
            c.poll_vols();
            if !c.started && !c.fixed.is_loading() {
                c.started = true;
                // Windows Disk Cleanup sizes (helper process), cached until the next Refresh or delete.
                c.vols_dirty = volcache_on;
                c.fixed.start(|| {
                    let sys = diskdelete::system_paths();
                    let mut measured = cleanup::measure_fixed(&sys, SystemTime::now());
                    measured.push(cleanup::measure_recycle_bin());
                    Ok(Fixed { sys, measured })
                });
            }
            if c.vols_dirty && !c.vols.is_loading() && volcache_on {
                c.vols_dirty = false;
                match (c.vols_only.take(), c.vols.ok().cloned()) {
                    (Some(ids), _) if ids.is_empty() => {}
                    (Some(ids), Some(prev)) => c.vols.start({
                        c.vols_checking = ids.clone();
                        move || {
                        let drive = volcache::system_drive();
                        // Should the partial query fail, measure everything rather than keep stale sizes.
                        volcache::query_ids(&drive, &ids).map(|fresh| volcache::merge(prev, fresh)).or_else(|_| volcache::query(&drive))
                        }
                    }),
                    _ => c.vols.start(|| volcache::query(&volcache::system_drive())),
                }
            }
            match tree {
                None => c.tree_for = None,
                Some(t) if !scanning && c.tree_for != Some(epoch) && !c.tree_m.is_loading() => {
                    if let Some(f) = c.fixed.ok() {
                        c.tree_for = Some(epoch);
                        let (t, sys) = (t.clone(), f.sys.clone());
                        c.tree_m.start(move || Ok((epoch, cleanup::measure_from_tree(&t, &sys, SystemTime::now()))));
                    }
                }
                _ => {}
            }
            if c.fixed.is_loading() || c.tree_m.is_loading() || c.vols.is_loading() {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }

        let st = theme::status(&pal);
        let busy = self.pro.clean.fixed.is_loading() || self.pro.clean.tree_m.is_loading() || self.pro.clean.vols.is_loading();
        let content = section_card(&p, rect, &pal, tr!(lang, disk_clean_up), "");
        // Refresh at the right end of the heading row; while measuring, a note beside the title.
        let mut refresh = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(rect.right() - 22.0 - 120.0, rect.top() + 10.0), vec2(120.0, 28.0))).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            refresh = Button::new(tr!(lang, refresh)).size(ButtonSize::Compact).show(ui, &pal).clicked();
        });
        if busy {
            p.text(pos2(rect.left() + 22.0 + 90.0_f32.max(widgets::text_width(&p, &tr!(lang, disk_clean_up).to_uppercase(), theme::semibold(12.0)) * 1.2 + 14.0), rect.top() + 24.0), Align2::LEFT_CENTER, tr!(lang, clean_measuring), theme::ui(12.0), pal.text_dim);
        }

        let mut toggles: Vec<(Category, bool)> = Vec::new();
        let mut expands: Vec<Category> = Vec::new();
        let mut vol_toggles: Vec<(String, bool)> = Vec::new();
        let mut want_scan = false;
        let c = &self.pro.clean;
        let visible = c.visible(elevated);
        let vol_rows = c.vol_list(elevated);
        let needs = tr!(lang, clean_needs, who = elevation_name(lang).to_string());

        // What is selected and what there is in total.
        let ms: Vec<(&Measured, bool)> = visible
            .iter()
            .filter(|&&cat| !CleanupUi::locked(cat, elevated))
            .filter_map(|&cat| c.measured(cat, epoch).map(|m| (m, c.is_checked(cat))))
            .collect();
        let (mut total, mut n) = footer_totals(&ms, elevated);
        let sel_vols = c.selected_vols(elevated);
        total += sel_vols.iter().map(|h| h.size).sum::<u64>();
        n += sel_vols.len();
        let everything: Vec<(&Measured, bool)> = ms.iter().map(|(m, _)| (*m, true)).collect();
        let (mut found, mut found_n) = footer_totals(&everything, elevated);
        for h in vol_rows.iter().filter(|h| h.size > 0 && (elevated || !h.needs_admin)) {
            found += h.size;
            found_n += 1;
        }
        let mut selected = StatTile::new(tr!(lang, clean_selected), format_bytes(total as f64), if n == 0 { tr!(lang, clean_none_selected).to_string() } else { tr!(lang, clean_categories, n = n as u64) });
        if found > 0 {
            selected = selected.bar((total as f32 / found as f32).min(1.0), pal.accent);
        }
        let tiles = [selected, StatTile::new(tr!(lang, clean_found), format_bytes(found as f64), tr!(lang, clean_across, n = found_n as u64))];
        let tiles_h = stat_grid(&p, content, &pal, &tiles, 190.0);
        let foot = Rect::from_min_max(pos2(content.left(), content.bottom() - 40.0), content.max);
        let list = Rect::from_min_max(pos2(content.left(), content.top() + tiles_h + 14.0), pos2(content.right(), foot.top() - 10.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                // Windows Disk Cleanup: the handlers Windows' own Disk Cleanup offers. They replace TMOP's
                // temp, thumbnail, Delivery Optimization, Recycle Bin and error report categories.
                if volcache_on {
                    let (hr, hresp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                    let p = ui.painter();
                    tracked_text(p, pos2(hr.left() + 2.0, hr.center().y), Align2::LEFT_CENTER, &tr!(lang, windows_disk_cleanup).to_uppercase(), theme::semibold(11.0), pal.text_faint, 0.14);
                    let (msg, col) = if c.vols.is_loading() {
                        (tr!(lang, clean_measuring).to_string(), pal.text_dim)
                    } else if let Some(e) = c.vols.error() {
                        (tr!(lang, clean_not_available, error = e), st.warn)
                    } else if vol_rows.is_empty() {
                        (tr!(lang, clean_nothing).to_string(), pal.text_dim)
                    } else {
                        (String::new(), pal.text_dim)
                    };
                    widgets::text_fit(p, pos2(hr.right() - 4.0, hr.center().y), Align2::RIGHT_CENTER, &msg, theme::ui(12.0), col, (hr.width() - 190.0).max(60.0));
                    if let Some(e) = c.vols.error() {
                        hresp.on_hover_text(tr!(lang, clean_own_instead, error = e));
                    }
                }
                for h in &vol_rows {
                    let locked = h.needs_admin && !elevated;
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
                    let resp = if h.description.is_empty() { resp } else { resp.on_hover_text(disk_words::handler(lang, &h.description)) };
                    list_row(ui.painter(), r, &pal, RowLook::Plain, resp.hovered());
                    let mut v = c.is_vol_checked(&h.id) && !locked;
                    let cb = Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(20.0, 20.0));
                    if ui.add_enabled_ui(!locked, |ui| ui.put(cb, egui::Checkbox::without_text(&mut v)).changed()).inner {
                        vol_toggles.push((h.id.clone(), v));
                    }
                    let p = ui.painter();
                    let dim = if locked { pal.text_faint } else { pal.text };
                    let left = r.left() + 46.0;
                    let right_w = 190.0;
                    let text_w = (r.width() - 46.0 - right_w - 34.0).max(60.0);
                    widgets::text_fit(p, pos2(left, r.top() + 18.0), Align2::LEFT_CENTER, disk_words::handler(lang, &h.name), theme::semibold(13.0), dim, text_w);
                    let detail = disk_words::handler(lang, &h.description).split_whitespace().collect::<Vec<_>>().join(" ");
                    widgets::text_fit(p, pos2(left, r.top() + 38.0), Align2::LEFT_CENTER, &detail, theme::ui(12.0), pal.text_dim, text_w);
                    let rx = r.right() - 34.0;
                    if locked {
                        widgets::text_fit(p, pos2(rx, r.top() + 18.0), Align2::RIGHT_CENTER, crate::metrics::reading::NONE_TEXT, theme::mono_medium(13.0), dim, right_w);
                        widgets::text_fit(p, pos2(rx, r.top() + 38.0), Align2::RIGHT_CENTER, &tr!(lang, clean_needs, who = tr!(lang, rights_administrator).to_string()), theme::ui(12.0), st.warn, right_w);
                    } else {
                        widgets::text_fit(p, pos2(rx, r.top() + 28.0), Align2::RIGHT_CENTER, &format_bytes(h.size as f64), theme::mono_medium(13.0), dim, right_w);
                    }
                }
                if !vol_rows.is_empty() || c.vols.is_loading() || c.vols.error().is_some() {
                    ui.add_space(4.0);
                }
                for cat in visible.iter().copied() {
                    let m = c.measured(cat, epoch);
                    let locked = CleanupUi::locked(cat, elevated);
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                    let can_expand = m.is_some_and(|m| !m.items.is_empty());
                    if resp.clicked() && can_expand {
                        expands.push(cat);
                    }
                    list_row(ui.painter(), r, &pal, RowLook::Plain, resp.hovered());
                    let mut v = c.is_checked(cat) && !locked;
                    let cb = Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(20.0, 20.0));
                    if ui.add_enabled_ui(!locked, |ui| ui.put(cb, egui::Checkbox::without_text(&mut v)).changed()).inner {
                        toggles.push((cat, v));
                    }
                    let p = ui.painter();
                    let dim = if locked { pal.text_faint } else { pal.text };
                    let left = r.left() + 46.0;
                    // Right block: size and item count, or why there is none.
                    let rx = r.right() - 34.0;
                    let no_scan = cat.needs_scan() && tree.is_none();
                    let (top, sub, sub_col) = if no_scan {
                        (tr!(lang, clean_scan_first).to_string(), String::new(), pal.text_dim)
                    } else if cat.needs_scan() && scanning {
                        (tr!(lang, clean_scanning).to_string(), String::new(), pal.text_dim)
                    } else if let Some(m) = m {
                        if let Some(e) = &m.error {
                            (disk_words::reason(lang, e), String::new(), pal.text_dim)
                        } else {
                            let admin_items = m.items.iter().filter(|i| i.needs_admin).count();
                            let (sub, col) = if locked {
                                (needs.clone(), st.warn)
                            } else if admin_items > 0 && !elevated {
                                (tr!(lang, clean_items_need, items = tr!(lang, items_count, n = m.count), count = admin_items.to_string(), who = elevation_name(lang).to_string()), st.warn)
                            } else {
                                (tr!(lang, items_count, n = m.count), pal.text_dim)
                            };
                            (format_bytes(m.bytes as f64), sub, col)
                        }
                    } else if locked {
                        (crate::metrics::reading::NONE_TEXT.to_string(), needs.clone(), st.warn)
                    } else {
                        (tr!(lang, clean_measuring).to_string(), String::new(), pal.text_dim)
                    };
                    let right_w = 190.0_f32.max(widgets::text_width(p, &sub, theme::ui(12.0)) + 2.0);
                    let text_w = (r.width() - 46.0 - right_w - 34.0).max(60.0);
                    let detail = category_detail(lang, cat, OS);
                    widgets::text_fit(p, pos2(left, r.top() + 18.0), Align2::LEFT_CENTER, category_title(lang, cat, OS), theme::semibold(13.0), dim, text_w);
                    widgets::text_fit(p, pos2(left, r.top() + 38.0), Align2::LEFT_CENTER, detail, theme::ui(12.0), pal.text_dim, text_w);
                    let only_by = if cat.read_only() { tr!(lang, clean_only_by, who = elevation_name(lang).to_string()) } else { String::new() };
                    if let Some(all) = disk_words::hover(p, detail, text_w, &only_by) {
                        resp.on_hover_text(all);
                    }
                    if no_scan && !scanning {
                        let br = Rect::from_min_size(pos2(rx - 92.0, r.center().y - 14.0), vec2(92.0, 28.0));
                        widgets::text_fit(p, pos2(br.left() - 10.0, r.center().y), Align2::RIGHT_CENTER, &top, theme::ui(12.0), pal.text_dim, 140.0);
                        ui.scope_builder(egui::UiBuilder::new().max_rect(br), |ui| {
                            if Button::new(tr!(lang, scan)).icon(Icon::Play).size(ButtonSize::Compact).show(ui, &pal).clicked() {
                                want_scan = true;
                            }
                        });
                    } else {
                        let p = ui.painter();
                        let font = if sub.is_empty() { theme::ui(12.0) } else { theme::mono_medium(13.0) };
                        widgets::text_fit(p, pos2(rx, r.top() + if sub.is_empty() { 28.0 } else { 18.0 }), Align2::RIGHT_CENTER, &top, font, dim, right_w);
                        if !sub.is_empty() {
                            widgets::text_fit(p, pos2(rx, r.top() + 38.0), Align2::RIGHT_CENTER, &sub, theme::ui(12.0), sub_col, right_w);
                        }
                    }
                    if can_expand {
                        let open = c.expanded.contains(&cat);
                        widgets::draw_icon(ui.painter(), Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(12.0, 12.0)), if open { Icon::ChevronDown } else { Icon::ChevronRight }, pal.text_faint);
                    }
                    if let (Some(m), true) = (m, c.expanded.contains(&cat)) {
                        let n = m.items.len();
                        let h = n.min(8) as f32 * LIST_ROW_H;
                        let (lr, _) = ui.allocate_exact_size(vec2((ui.available_width() - 24.0).max(40.0), h), Sense::hover());
                        let lr = lr.translate(vec2(24.0, 0.0));
                        let biggest = m.items.first().map(|i| i.size).unwrap_or(1).max(1) as f32;
                        disk_list(ui, lr, ("clean-list", cat), &pal, LIST_ROW_H, n, |ui, i, r, _| {
                            let it = &m.items[i];
                            let dim = it.needs_admin && !elevated;
                            disk_row(ui.painter(), r, &pal, &it.path.display().to_string(), dim, it.size, it.size as f32 / biggest, st.info, false, None, None);
                        });
                    }
                }
            });
        });

        // Footer: how the safety rules apply, and the action.
        p.hline(foot.x_range(), foot.top(), Stroke::new(1.0_f32, pal.row_rule()));
        let foot_text = if delete_safe { tr!(lang, clean_checked).to_string() } else { super::disk_delete::delete_off_reason(lang) };
        widgets::text_fit(&p, pos2(foot.left(), foot.center().y + 2.0), Align2::LEFT_CENTER, &foot_text, theme::ui(12.0), pal.text_faint, (foot.width() - 220.0).max(40.0));
        let can_go = delete_safe && n > 0 && !busy && c.pending.is_none() && !self.pro.del.job.is_loading();
        let mut want_clean = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(foot.left(), foot.top() + 6.0), foot.max)).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            ui.add_enabled_ui(can_go, |ui| {
                want_clean = Button::primary(tr!(lang, clean_go)).show(ui, &pal).clicked();
            });
        });

        let c = &mut self.pro.clean;
        for (cat, v) in toggles {
            c.checked.insert(cat, v);
        }
        for (id, v) in vol_toggles {
            c.vol_checked.insert(id, v);
        }
        for cat in expands {
            if !c.expanded.remove(&cat) {
                c.expanded.insert(cat);
            }
        }
        if refresh {
            c.started = false;
            c.vols_only = None;
            c.tree_for = None;
        }
        if want_clean {
            self.clean_request(fd.rows, elevated, epoch);
        }
        want_scan
    }

    /// Opens the confirm dialog for the checked categories.
    fn clean_request(&mut self, rows: &[ProcessRow], elevated: bool, epoch: u64) {
        let c = &self.pro.clean;
        if !self.pro.del.delete_safe || c.pending.is_some() || self.pro.del.pending.is_some() || self.pro.del.job.is_loading() || c.measuring(self.caps.volcache) {
            return;
        }
        let mut cats = Vec::new();
        let mut bin_bytes = None;
        for cat in c.visible(elevated) {
            if !c.is_checked(cat) || CleanupUi::locked(cat, elevated) {
                continue;
            }
            let Some(m) = c.measured(cat, epoch) else { continue };
            if cat == Category::RecycleBin {
                if m.bytes > 0 || m.count > 0 {
                    bin_bytes = Some(m.bytes);
                }
                continue;
            }
            let targets: Vec<Target> = m.items.iter().filter(|i| elevated || !i.needs_admin).map(to_target).collect();
            if !targets.is_empty() {
                cats.push(CatSel { cat, targets });
            }
        }
        let vols = c.selected_vols(elevated);
        if cats.is_empty() && bin_bytes.is_none() && vols.is_empty() {
            return;
        }
        let procs = rows.iter().map(|r| (r.pid, r.name.clone(), r.path.clone())).collect();
        let c = &mut self.pro.clean;
        c.next_id += 1;
        c.pending = Some(CleanPending { id: c.next_id, cats, vols, drive: volcache::system_drive(), bin_bytes, ack: false, assessed: None, epoch, procs });
        self.pro.del.ensure_rules(rows);
    }

    /// Polls the cleanup workers and shows the confirm dialog. Called every frame.
    pub fn clean_dialogs(&mut self, ctx: &egui::Context, pal: &Palette) {
        let (c, d) = (&mut self.pro.clean, &mut self.pro.del);
        c.fixed.poll();
        c.tree_m.poll();
        c.poll_vols();
        if c.assess.poll() {
            if let (Some(out), Some(p)) = (c.assess.ok().cloned(), c.pending.as_mut()) {
                if out.id == p.id {
                    p.assessed = Some(out);
                }
            }
        }
        if let Some(p) = &c.pending {
            if p.assessed.is_none() && !c.assess.is_loading() {
                if d.rules.stale(RULES_MAX_AGE) {
                    let procs = p.procs.clone();
                    d.rules.start(move || Ok(Arc::new(diskdelete::build_rules(procs))));
                } else if let Some(rules) = d.rules.ok().cloned() {
                    let id = p.id;
                    let cats: Vec<CatSel> = p.cats.clone();
                    c.assess.start(move || {
                        let counts: Vec<(usize, Mode)> = cats.iter().map(|cs| (cs.targets.len(), cs.cat.mode())).collect();
                        let flat: Vec<Target> = cats.into_iter().flat_map(|cs| cs.targets).collect();
                        let mut done = diskdelete::assess(flat, &rules).into_iter();
                        let mut items: Vec<Vec<Assessed>> = counts.iter().map(|&(n, _)| done.by_ref().take(n).collect()).collect();
                        // Bin categories: what has no bin on its volume is skipped with the reason.
                        let (mut vols, mut bin_capped) = (trash::Volumes::default(), true);
                        for (list, _) in items.iter_mut().zip(&counts).filter(|(_, (_, m))| *m == Mode::Recycle) {
                            bin_capped &= diskdelete::block_untrashable(list, &mut vols).1;
                        }
                        // Only now: a folder that is skipped must not take the items inside it along.
                        drop_nested(&mut items);
                        Ok(CleanAssess { id, items, bin_capped })
                    });
                }
            }
            if c.assess.is_loading() {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        self.clean_confirm_window(ctx, pal);
    }

    fn clean_confirm_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        let lang = self.lang();
        let Some(p) = self.pro.clean.pending.as_mut() else { return };
        let st = theme::status(pal);
        let a = p.assessed.as_ref();
        let capped = a.map(|a| a.bin_capped).unwrap_or(!cfg!(windows)); // off Windows the Trash keeps everything
        let vols = p.vols.clone();
        let live = |v: &Verdict| !matches!(v, Verdict::Blocked(_));
        // (category, items, bytes) of what will actually be deleted.
        let mut lines: Vec<(Category, u64, u64)> = Vec::new();
        // Until the check is done: an estimate that counts every folder once.
        let est = a.is_none().then(|| {
            let mut t: Vec<Vec<Target>> = p.cats.iter().map(|cs| cs.targets.clone()).collect();
            keep_outermost(&mut t, |x| (x.path.as_path(), x.is_dir, true));
            t
        });
        for (i, cs) in p.cats.iter().enumerate() {
            let (n, bytes) = match (a, &est) {
                (Some(a), _) => a.items[i].iter().filter(|x| live(&x.verdict)).fold((0u64, 0u64), |(n, b), x| (n + 1, b + x.target.size)),
                (None, Some(e)) => (e[i].len() as u64, e[i].iter().map(|t| t.size).sum()),
                (None, None) => (cs.targets.len() as u64, cs.targets.iter().map(|t| t.size).sum()),
            };
            if n > 0 {
                lines.push((cs.cat, n, bytes));
            }
        }
        if let Some(b) = p.bin_bytes {
            lines.push((Category::RecycleBin, 0, b));
        }
        let all: Vec<&Assessed> = a.map(|a| a.items.iter().flatten().collect()).unwrap_or_default();
        let warns: Vec<&Assessed> = all.iter().copied().filter(|x| matches!(x.verdict, Verdict::Warn(_))).collect();
        let blocked: Vec<&Assessed> = all.iter().copied().filter(|x| !live(&x.verdict)).collect();
        let deletable = !vols.is_empty() || lines.iter().any(|l| l.1 > 0 || l.0 == Category::RecycleBin);
        let total: u64 = lines.iter().map(|l| l.2).sum::<u64>() + vols.iter().map(|h| h.size).sum::<u64>();
        let count = lines.len() + vols.len();
        let skipped_in_use = diskdelete::in_use_skipped(all.iter().copied());
        let mut ack = p.ack;
        let ok_to_go = a.is_some() && deletable && (warns.is_empty() || ack);
        let mut answer = None;
        let title = tr_pieces!(lang, clean_up_question, size = format_bytes(total as f64), n = count as u64);
        kit::dialog(ctx, "disk-cleanup", |ui| {
            kit::dialog_header(ui, pal, Some((Icon::Disk, st.warn)), &title, tr!(lang, clean_locations_checked));
            ui.add_space(10.0);
            // One line per category: what it is, how much, and where the items go.
            let line = |ui: &mut egui::Ui, name: &str, amount: String, dest: &str, permanent: bool| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).font(theme::semibold(13.0)).color(pal.text));
                    ui.label(RichText::new(amount).font(theme::mono(12.0)).color(pal.text_faint));
                });
                ui.label(RichText::new(dest).font(theme::ui(12.0)).color(if permanent { st.danger_text } else { pal.text_dim }));
                ui.add_space(4.0);
            };
            for (cat, n, bytes) in &lines {
                let (dest, permanent) = dest_text(lang, *cat, capped);
                let count = if *cat == Category::RecycleBin { String::new() } else { format!("{} \u{2022} ", tr!(lang, items_count, n = *n)) };
                line(ui, category_title(lang, *cat, OS), format!("{count}{}", format_bytes(*bytes as f64)), &dest, permanent);
            }
            for h in &vols {
                line(ui, disk_words::handler(lang, &h.name), format_bytes(h.size as f64), tr!(lang, dest_disk_cleanup_warning), true);
            }
            if a.is_none() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(tr!(lang, checking_safety)).color(pal.text_dim));
                });
            }
            if skipped_in_use > 0 {
                ui.label(RichText::new(in_use_skipped_text(lang, skipped_in_use as u64, diskdelete::IN_USE_CAP)).font(theme::ui(12.0)).color(st.yellow));
                ui.add_space(4.0);
            }
            verdict_lists(ui, pal, lang, &warns, &blocked);
            if !warns.is_empty() {
                ui.checkbox(&mut ack, theme::button_text(tr!(lang, i_know_warning)));
                ui.add_space(4.0);
            }
            answer = confirm_row(ui, pal, tr!(lang, cancel), tr!(lang, disk_clean_up), ButtonKind::DangerFill, ok_to_go);
        });
        p.ack = ack;
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            answer = Some(false);
        }
        match answer {
            Some(true) => self.clean_start_job(),
            Some(false) => self.pro.clean.pending = None,
            None => {}
        }
    }

    /// Hands the deletable items of every category to the worker thread (the manual-delete job slot).
    fn clean_start_job(&mut self) {
        if !self.pro.del.delete_safe {
            self.pro.clean.pending = None;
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
        let Some(p) = self.pro.clean.pending.take() else { return };
        let Some(a) = p.assessed else { return };
        let groups: Vec<Cleaned> = p
            .cats
            .iter()
            .zip(a.items)
            .map(|(cs, items)| {
                // Never downgraded: bin items without a bin were blocked by the assessment.
                (cs.cat, cs.cat.mode(), items.into_iter().filter(|x| !matches!(x.verdict, Verdict::Blocked(_))).map(|x| x.target).collect::<Vec<_>>())
            })
            .filter(|g| !g.2.is_empty())
            .collect();
        let bin = p.bin_bytes;
        let (vols, drive) = (p.vols, p.drive);
        let mut requery: Vec<String> = vols.iter().map(|v| v.id.clone()).collect();
        if !requery.iter().any(|i| i.eq_ignore_ascii_case("Recycle Bin")) {
            requery.push("Recycle Bin".into()); // recycled items land there; one handler is cheap to query
        }
        let epoch = p.epoch;
        let rules = self.pro.del.rules.ok().cloned();
        let tree = self.pro.disk_tree.as_ref().filter(|_| self.pro.disk_epoch() == epoch).map(|(t, _)| t.clone());
        let job = Job::now(Origin::CleanUp);
        self.pro.del.job.start(move || {
            let report = clean_job(
                groups,
                bin,
                |bytes| {
                    let res = trash::empty();
                    log_entry(&job, trash_word(), bytes, &res);
                    res
                },
                |targets, mode, cat| diskdelete::run(targets, mode, rules.as_deref(), &job.at(cat)),
                |report| purge_vols(&job, &vols, &drive, report),
            );
            let tree = tree.map(|t| Arc::new(apply_report(&t, &report)));
            let clean = Some(CleanDone { requery, recycle_bin: cleanup::measure_recycle_bin() });
            Ok(JobOut { report, tree, epoch, clean })
        });
    }
}

/// What a category gives to a Clean up job.
type Cleaned = (Category, Mode, Vec<Target>);

/// The steps of a Clean up job. The bin is emptied (`empty`) and the Windows handlers purged
/// (`purge`, which may include the Recycle Bin) before any category runs (`del`): emptying
/// afterwards would destroy for good what the bin categories had just moved there.
fn clean_job(
    groups: Vec<Cleaned>,
    bin: Option<u64>,
    empty: impl FnOnce(u64) -> Result<(), String>,
    mut del: impl FnMut(Vec<Target>, Mode, Category) -> Report,
    purge: impl FnOnce(&mut Report),
) -> Report {
    let mut report = Report { mode: Mode::Permanent, ..Default::default() };
    if let Some(bytes) = bin {
        match empty(bytes) {
            Ok(()) => report.freed += bytes,
            Err(e) => report.skipped.push((Target { path: PathBuf::from(trash_word()), size: bytes, is_dir: false, node: None, file: None }, e)),
        }
    }
    purge(&mut report);
    for (cat, mode, targets) in groups {
        let r = del(targets, mode, cat);
        report.deleted.extend(r.deleted);
        report.skipped.extend(r.skipped);
        report.freed += r.freed;
    }
    report
}

/// One `deletions.log` line for a purge by Windows (`label` is the Recycle Bin or `cleanmgr:<handler id>`).
fn log_entry(job: &Job, label: &str, bytes: u64, res: &Result<(), String>) {
    use std::io::Write;
    let path = diskdelete::default_log();
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let line = recent::job_line(&crate::pro::display_stamp(), Mode::Permanent, job, bytes, res, std::path::Path::new(label));
        let _ = writeln!(f, "{line}");
    }
}

/// Purges exactly the checked Windows Disk Cleanup handlers through the helper process, logs each one
/// (`cleanmgr:<id>`, size before, result) and adds the outcome to `report`. They are not in `report.deleted`
/// (no paths): the scan tree is not touched.
fn purge_vols(job: &Job, vols: &[Handler], drive: &str, report: &mut Report) {
    if vols.is_empty() {
        return;
    }
    let ids: Vec<String> = vols.iter().map(|v| v.id.clone()).collect();
    // The purge can run for a long time in a detached helper: record the intent first so it is never unlogged.
    for v in vols {
        log_entry(job, &format!("cleanmgr:{}", v.id), v.size, &Err("started".into()));
    }
    let (done, failure) = volcache::purge(drive, &ids);
    add_purged(vols, &done, failure, report, &|label, size, res| log_entry(job, label, size, res));
}

/// Writes a line of the log: label, size, result.
type LogEntry<'a> = dyn Fn(&str, u64, &Result<(), String>) + 'a;

/// What the helper answered for each of `vols`: a line for the log, and the outcome in `report`.
fn add_purged(vols: &[Handler], done: &[Handler], failure: Option<String>, report: &mut Report, log: &LogEntry<'_>) {
    for v in vols {
        let d = done.iter().find(|d| d.id.eq_ignore_ascii_case(&v.id));
        // What the helper measured at purge time (0 = nothing was left); the queried size only when it did not answer.
        let before = match d {
            Some(d) if d.error.is_none() => d.size,
            _ => v.size,
        };
        let res: Result<(), String> = match d {
            Some(d) => d.error.clone().map_or(Ok(()), Err),
            None => Err(failure.clone().unwrap_or_else(|| "not run".into())),
        };
        log(&format!("cleanmgr:{}", v.id), before, &res);
        match res {
            Ok(()) => report.freed += before,
            Err(e) => report.skipped.push((Target { path: PathBuf::from(format!("{}{}", disk_words::HANDLER, v.name)), size: before, is_dir: false, node: None, file: None }, e)),
        }
    }
}

/// The note under a selection too large to check for open files: "In-use check skipped for 1 file (more than N selected)" (#322).
pub(super) fn in_use_skipped_text(lang: Lang, skipped: u64, cap: impl std::fmt::Display) -> String {
    tr!(lang, in_use_unchecked_warning, cap = cap.to_string(), n = skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rule 226: `deletions.log` names an entry of Windows Disk Cleanup by its id and gives the English reason, whatever the page calls it.
    #[test]
    fn the_log_names_a_handler_by_its_id() {
        let handler = |id: &str, error: Option<&str>| Handler { id: id.into(), name: "Thumbnails".into(), size: 7, error: error.map(String::from), ..Default::default() };
        let vols = [handler("Thumbnail Cache", None), handler("Setup Log Files", None), handler("Gone", None)];
        let done = [handler("thumbnail cache", None), handler("Setup Log Files", Some("timed out"))];
        let lines = std::cell::RefCell::new(Vec::new());
        let mut report = Report::default();
        add_purged(&vols, &done, None, &mut report, &|label, size, res| lines.borrow_mut().push(diskdelete::log_line("then", Mode::Permanent, size, res, std::path::Path::new(label))));
        assert_eq!(lines.into_inner(), ["then\tpermanent\t7\tok\tcleanmgr:Thumbnail Cache", "then\tpermanent\t7\tfailed: timed out\tcleanmgr:Setup Log Files", "then\tpermanent\t7\tfailed: not run\tcleanmgr:Gone"]);
        assert_eq!(report.freed, 7);
        assert_eq!(disk_words::skipped_name(Lang::De, &report.skipped[0].0.path), "Datentr\u{e4}gerbereinigung: Miniaturansichten");
    }
    use crate::platform::elevation_word;
    use crate::pro::cleanup::CleanItem;

    /// Each category says what it is, on each system and in each language, and the trash has the name the system gives it.
    #[test]
    fn categories_have_titles() {
        for lang in Lang::ALL {
            for os in [Os::Windows, Os::Linux, Os::MacOs] {
                let titles: std::collections::BTreeSet<&str> = Category::all().iter().map(|c| category_title(lang, *c, os)).collect();
                assert_eq!(titles.len(), Category::all().len(), "{lang:?} {os:?}: {titles:?}");
                assert!(Category::all().iter().all(|c| !category_detail(lang, *c, os).is_empty()));
            }
        }
        let bin = |lang, os| (category_title(lang, Category::RecycleBin, os), category_detail(lang, Category::DevArtifacts, os));
        for (lang, os, word) in [(Lang::En, Os::Windows, "Recycle Bin"), (Lang::En, Os::Linux, "Trash"), (Lang::De, Os::Windows, "Papierkorb")] {
            let (title, detail) = bin(lang, os);
            assert!(title.contains(word) && detail.contains(word), "{lang:?} {os:?}: {title}, {detail}");
        }
        assert!(bin(Lang::En, OS).0.ends_with(trash_word()));
    }

    /// Counts on the cleanup page (#322).
    #[test]
    fn cleanup_counts_words() {
        assert_eq!([0, 1, 2].map(|n| tr!(Lang::En, items_count, n = n as u64)), ["0 items", "1 item", "2 items"]);
        assert_eq!(in_use_skipped_text(Lang::En, 0, 500), "In-use check skipped for 0 files (more than 500 selected)");
        assert_eq!(in_use_skipped_text(Lang::En, 1, 500), "In-use check skipped for 1 file (more than 500 selected)");
        assert_eq!(in_use_skipped_text(Lang::En, 2, 500), "In-use check skipped for 2 files (more than 500 selected)");
    }

    fn item(size: u64, admin: bool) -> CleanItem {
        CleanItem { path: PathBuf::from("x"), size, is_dir: false, needs_admin: admin, node: None, file: None }
    }

    fn measured(cat: Category, items: Vec<CleanItem>) -> Measured {
        Measured { cat, bytes: items.iter().map(|i| i.size).sum(), count: items.len() as u64, items, error: None }
    }

    /// "Empty Trash" together with "Old Downloads" (moved to the Trash): the bin is emptied
    /// first, so what the job itself moves there survives and can still be restored.
    #[test]
    fn emptying_the_bin_never_destroys_what_the_same_job_recycles() {
        use std::cell::RefCell;
        let bin: RefCell<Vec<PathBuf>> = RefCell::new(vec![PathBuf::from("/old/in-bin.txt")]);
        let purged = RefCell::new(false);
        let t = |p: &str| Target { path: PathBuf::from(p), size: 10, is_dir: false, node: None, file: None };
        let groups = vec![(Category::OldDownloads, Mode::Recycle, vec![t("/home/me/Downloads/tax-2019.pdf")]), (Category::UserCache, Mode::Permanent, vec![t("/home/me/.cache/x")])];
        let rep = clean_job(
            groups,
            Some(5),
            |_| {
                bin.borrow_mut().clear();
                Ok(())
            },
            |targets, mode, cat| {
                assert_eq!(cat.mode(), mode);
                assert!(*purged.borrow(), "the Windows handlers (Recycle Bin among them) run before the categories");
                if mode == Mode::Recycle {
                    bin.borrow_mut().extend(targets.iter().map(|t| t.path.clone()));
                }
                Report { freed: targets.iter().map(|t| t.size).sum(), deleted: targets, ..Default::default() }
            },
            |_| *purged.borrow_mut() = true,
        );
        assert_eq!(*bin.borrow(), [PathBuf::from("/home/me/Downloads/tax-2019.pdf")]);
        assert_eq!((rep.freed, rep.deleted.len()), (25, 2));
    }

    #[test]
    fn selectable_skips_admin_items_unless_elevated() {
        let m = measured(Category::CrashDumps, vec![item(10, false), item(100, true)]);
        assert_eq!(selectable(&m, false), (10, 1));
        assert_eq!(selectable(&m, true), (110, 2));
        let bin = Measured { cat: Category::RecycleBin, items: vec![], bytes: 5, count: 2, error: None };
        assert_eq!(selectable(&bin, false), (5, 2));
    }

    #[test]
    fn footer_counts_checked_categories_with_content() {
        let a = measured(Category::UserTemp, vec![item(10, false)]);
        let b = measured(Category::BrowserCaches, vec![item(20, false)]);
        let empty = measured(Category::ThumbnailCache, vec![]);
        assert_eq!(footer_totals(&[(&a, true), (&b, false), (&empty, true)], true), (10, 1));
        assert_eq!(footer_totals(&[], true), (0, 0));
    }

    #[test]
    fn destinations_per_category() {
        assert_eq!(dest_text(Lang::En, Category::UserTemp, true), ("deleted permanently".to_string(), true));
        assert_eq!(dest_text(Lang::En, Category::DevArtifacts, true), (format!("moved to the {}", trash_word()), false));
        assert!(dest_text(Lang::En, Category::RecycleBin, true).1);
        if cfg!(windows) {
            assert_eq!(dest_text(Lang::En, Category::DevArtifacts, true).0, "moved to the Recycle Bin");
        }
        // No size limit on record for the volume: no promise of a restore.
        let (t, perm) = dest_text(Lang::En, Category::DevArtifacts, false);
        assert!(t.contains("large items may be deleted permanently") && perm);
    }

    #[test]
    fn bin_items_without_a_bin_are_skipped_not_deleted_permanently() {
        let mk = |p: &str| Assessed { target: Target { path: PathBuf::from(p), size: 1, is_dir: false, node: None, file: None }, verdict: Verdict::Allowed };
        // An item that exists (a missing one is not a question of its volume's bin).
        let x = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let mut items = vec![mk(x), Assessed { verdict: Verdict::Blocked("protected".into()), ..mk("y") }];
        let mut vols = trash::Volumes::default();
        let (n, _) = diskdelete::block_untrashable(&mut items, &mut vols);
        // Whatever this host says about the bin of "x", a missing one blocks it with the reason.
        match &items[0].verdict {
            Verdict::Blocked(why) => assert!(n == 1 && why.contains(trash_word()), "{why}"),
            v => assert!(n == 0 && *v == Verdict::Allowed),
        }
        assert_eq!(items[1].verdict, Verdict::Blocked("protected".into()), "already blocked items keep their reason");
    }

    #[test]
    fn root_only_rows_are_never_selectable() {
        for elevated in [false, true] {
            for cat in [Category::SystemJournal, Category::PackageCache, Category::SystemCaches] {
                assert!(CleanupUi::locked(cat, elevated), "{cat:?} even as {}", elevation_word());
            }
            assert_eq!(CleanupUi::locked(Category::WindowsTemp, elevated), !elevated);
            assert!(!CleanupUi::locked(Category::UserCache, elevated) && !CleanupUi::locked(Category::UserTemp, elevated));
        }
        // Checking one by hand does not change that.
        let mut c = CleanupUi::default();
        c.checked.insert(Category::PackageCache, true);
        assert!(c.is_checked(Category::PackageCache) && CleanupUi::locked(Category::PackageCache, true));
    }

    #[test]
    fn nested_targets_are_cleaned_once() {
        let base = std::env::temp_dir().join("tmop-nested");
        let t = |rel: &str, is_dir: bool| Target { path: rel.split('/').fold(base.clone(), |p, c| p.join(c)), size: 1, is_dir, node: None, file: None };
        let ok = |rel: &str, is_dir: bool| Assessed { target: t(rel, is_dir), verdict: Verdict::Allowed };
        let no = |rel: &str, is_dir: bool| Assessed { target: t(rel, is_dir), verdict: Verdict::Blocked("in use".into()) };
        let paths = |items: &[Vec<Assessed>]| items.iter().map(|l| l.iter().map(|x| x.target.path.clone()).collect()).collect::<Vec<Vec<PathBuf>>>();
        let p = |rel: &str| t(rel, true).path;
        let mut items = vec![
            vec![ok("cache/tool", true), ok("cache/lock", false)],
            vec![ok("cache/tool/node_modules", true), ok("proj/node_modules", true), ok("cache/lock", false)],
            vec![ok("cache/tool/x.zip", false)],
        ];
        drop_nested(&mut items);
        assert_eq!(paths(&items), vec![vec![p("cache/tool"), p("cache/lock")], vec![p("proj/node_modules")], vec![]], "lists stay aligned with their categories");
        // A skipped folder holds nothing: what is inside it is cleaned by its own category.
        let mut items = vec![vec![no("tmp/x", true)], vec![ok("tmp/x/node_modules", true)]];
        drop_nested(&mut items);
        assert_eq!(paths(&items), vec![vec![p("tmp/x")], vec![p("tmp/x/node_modules")]]);
        // A live copy of a path wins over a Blocked one (no bin for the Trash category, say).
        let mut items = vec![vec![no("tmp/x", true)], vec![ok("tmp/x/node_modules", true), ok("tmp/x", true)]];
        drop_nested(&mut items);
        assert_eq!(paths(&items), vec![vec![], vec![p("tmp/x")]]);
        // A file named like a folder prefix is not a parent.
        let mut items = vec![vec![ok("a", false), ok("ab", true), ok("a/b", false)]];
        drop_nested(&mut items);
        assert_eq!(items[0].len(), 3);
    }

    #[test]
    fn checked_defaults_to_preselection() {
        let mut c = CleanupUi::default();
        assert!(c.is_checked(Category::UserTemp) && !c.is_checked(Category::DevArtifacts));
        c.checked.insert(Category::UserTemp, false);
        c.checked.insert(Category::DevArtifacts, true);
        assert!(!c.is_checked(Category::UserTemp) && c.is_checked(Category::DevArtifacts));
    }

    fn with_vols(r: Result<Vec<Handler>, String>) -> CleanupUi {
        let mut c = CleanupUi::default();
        c.vols.start(move || r);
        while !c.vols.poll() {
            std::thread::sleep(Duration::from_millis(1));
        }
        c
    }

    fn handler(id: &str, size: u64, admin: bool) -> Handler {
        Handler { id: id.into(), name: id.into(), size, needs_admin: admin, ..Default::default() }
    }

    #[test]
    fn windows_handlers_replace_overlapping_categories() {
        let c = with_vols(Ok(vec![handler("Temporary Files", 10, false), handler("Recycle Bin", 5, false), handler("Thumbnail Cache", 0, false)]));
        let vis = c.visible(true);
        for hidden in [Category::UserTemp, Category::WindowsTemp, Category::RecycleBin, Category::ThumbnailCache] {
            assert!(!vis.contains(&hidden), "{hidden:?}");
        }
        let listed = [Category::BrowserCaches, Category::UpdateDownloads, Category::CrashDumps, Category::OldDownloads, Category::DevArtifacts, Category::WerReports];
        for kept in listed.into_iter().filter(|c| Category::all().contains(c)) {
            assert!(vis.contains(&kept), "{kept:?}");
        }
        // The helper failed: nothing is hidden.
        let failed = with_vols(Err("timed out".into()));
        let all: Vec<Category> = Category::all().iter().copied().filter(|c| c.supported()).collect();
        assert_eq!(failed.visible(true), all);
        assert_eq!(CleanupUi::default().visible(true), all);
    }

    fn done(ids: &[&str], bin: u64) -> CleanDone {
        CleanDone { requery: ids.iter().map(|s| s.to_string()).collect(), recycle_bin: Measured { bytes: bin, ..measured(Category::RecycleBin, vec![]) } }
    }

    fn with_fixed(c: &mut CleanupUi, measured: Vec<Measured>) {
        c.fixed.start(move || Ok(Fixed { sys: Default::default(), measured }));
        while !c.fixed.poll() {
            std::thread::sleep(Duration::from_millis(1));
        }
        c.started = true;
    }

    #[test]
    fn after_clean_forgets_deleted_items_and_requeries_only_changed_handlers() {
        let mut c = with_vols(Ok(vec![handler("Temporary Files", 10, false)]));
        let (a, b) = (CleanItem { path: PathBuf::from("a"), ..item(5, false) }, CleanItem { path: PathBuf::from("b"), ..item(7, false) });
        with_fixed(&mut c, vec![measured(Category::BrowserCaches, vec![a, b]), measured(Category::RecycleBin, vec![])]);
        let gone = Target { path: PathBuf::from("a"), size: 5, is_dir: false, node: None, file: None };
        c.after_clean(&Report { deleted: vec![gone], ..Default::default() }, done(&["Thumbnail Cache", "Recycle Bin"], 42), true);
        let m = c.measured(Category::BrowserCaches, 0).unwrap();
        assert_eq!((m.bytes, m.count), (7, 1));
        assert_eq!(c.measured(Category::RecycleBin, 0).unwrap().bytes, 42);
        assert!(c.started, "fixed locations are not measured again");
        assert!(c.vols_dirty && c.vols_only == Some(vec!["Thumbnail Cache".to_string(), "Recycle Bin".to_string()]));
        assert!(c.measuring(true), "the next Clean up waits for the handler query");
    }

    #[test]
    fn after_clean_without_volcache_does_not_block_the_next_clean_up() {
        let mut c = CleanupUi::default();
        with_fixed(&mut c, vec![measured(Category::RecycleBin, vec![])]);
        c.after_clean(&Report::default(), done(&["Recycle Bin"], 0), false);
        assert!(!c.vols_dirty && c.vols_only.is_none());
        assert!(!c.measuring(false));
        // A stale flag never blocks where no handler query would clear it.
        c.vols_dirty = true;
        assert!(!c.measuring(false) && c.measuring(true));
    }

    #[test]
    fn after_clean_during_a_running_measurement_measures_again() {
        let mut c = CleanupUi::default();
        with_fixed(&mut c, vec![]);
        c.fixed.start(|| {
            std::thread::sleep(Duration::from_millis(300));
            Ok(Fixed { sys: Default::default(), measured: vec![] })
        });
        c.after_clean(&Report::default(), done(&["Recycle Bin"], 0), true);
        assert!(!c.started);
    }

    #[test]
    fn failed_partial_requery_of_a_covering_handler_measures_again() {
        for (answer, again) in [(handler("Temporary Files", 0, false), false), (Handler { error: Some("timed out".into()), ..handler("Temporary Files", 0, false) }, true)] {
            let mut c = with_vols(Ok(vec![handler("Temporary Files", 10, false)]));
            c.started = true;
            c.vols_checking = vec!["Temporary Files".into()];
            c.vols.start(move || Ok(vec![answer]));
            while c.vols.is_loading() {
                c.poll_vols();
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(!c.started, again);
        }
    }

    #[test]
    fn requery_keeps_covered_categories_hidden() {
        let mut c = with_vols(Ok(vec![handler("Temporary Files", 10, false)]));
        c.vols.start(|| {
            std::thread::sleep(Duration::from_millis(300));
            Ok(vec![handler("Temporary Files", 0, false)])
        });
        assert!(c.vols.is_loading());
        assert!(!c.visible(true).contains(&Category::UserTemp));
        // A needs-admin handler covers nothing when not elevated.
        let adm = with_vols(Ok(vec![handler("Temporary Files", 10, true)]));
        // (User temp is a Windows category.)
        assert_eq!(adm.visible(false).contains(&Category::UserTemp), Category::all().contains(&Category::UserTemp));
        assert!(!adm.visible(true).contains(&Category::UserTemp));
    }

    #[test]
    fn windows_handler_selection() {
        let mut c = with_vols(Ok(vec![
            handler("Temporary Files", 10, false),
            handler("Recycle Bin", 20, false),
            handler("Update Cleanup", 0, true),
            handler("D3D Shader Cache", 30, false),
            handler("DownloadsFolder", 99, false),
        ]));
        let ids = |v: Vec<Handler>| v.into_iter().map(|h| h.id).collect::<Vec<_>>();
        // Only the pre-selected ones; never Recycle Bin, Update Cleanup or DownloadsFolder.
        assert_eq!(ids(c.selected_vols(false)), vec!["D3D Shader Cache", "Temporary Files"]);
        c.vol_checked.insert("Recycle Bin".into(), true);
        c.vol_checked.insert("Update Cleanup".into(), true);
        c.vol_checked.insert("DownloadsFolder".into(), true);
        // Administrator-only handlers are listed (greyed) but not selectable until elevated.
        assert_eq!(ids(c.vol_list(false)), vec!["D3D Shader Cache", "Recycle Bin", "Temporary Files", "Update Cleanup"]);
        assert_eq!(ids(c.selected_vols(false)), vec!["D3D Shader Cache", "Recycle Bin", "Temporary Files"]);
        assert!(!ids(c.vol_list(true)).iter().any(|i| i == "DownloadsFolder"));
        c.vol_checked.insert("Temporary Files".into(), false);
        assert_eq!(ids(c.selected_vols(true)), vec!["D3D Shader Cache", "Recycle Bin"]);
    }
}
