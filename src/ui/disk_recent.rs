//! Disk Space "Recent" view (#343): what was removed in the last 30 days, one row per press of a delete button, and the way
//! back for what is still in the Recycle Bin / Trash. The list comes from [`crate::pro::recent`].

use super::disk_cleanup::category_title;
use super::diskspace_page::disk_list;
use super::kit::{empty_state, section_card, stat_grid, StatTile};
use super::theme;
use super::widgets::{self, Button, ButtonSize, Icon};
use super::{cut_icons, disk_words, App, FrameData};
use crate::i18n::Lang;
use crate::metrics::reading::NONE_TEXT;
use crate::platform::OS;
use crate::pro::recent::{self, Held, Item, Origin, Run, State, What};
use crate::pro::Loader;
use crate::process::format_bytes;
use crate::tr;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, Sense, Stroke};
use super::widgets::ScrollArea029 as _;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

const ROW_H: f32 = 56.0;
const ITEM_H: f32 = 32.0;
const MAX_ROWS: usize = 10;
/// The bin can change outside of TMOP while the list is open.
const LIST_MAX_AGE: Duration = Duration::from_secs(30);

/// Which run: when it began and where.
pub type RunId = (i64, Option<Origin>);
/// What goes back, with its size.
type Wanted = Vec<(Held, u64)>;
type Results = Vec<(PathBuf, Result<(), String>)>;

#[derive(Default)]
pub struct RecentUi {
    pub list: Loader<Vec<Run>>,
    /// Something was removed or put back since the list was read.
    pub stale: bool,
    pub expanded: HashSet<RunId>,
    /// What the last presses of Restore did, until the view is opened again.
    pub results: HashMap<(i64, PathBuf), Result<(), String>>,
    job: Loader<(i64, Results)>,
    running: Option<RunId>,
}

impl RecentUi {
    /// The view was opened: what is shown is read again, and results seen before go.
    pub fn opened(&mut self) {
        self.stale = true;
        self.results.clear();
    }

    /// Takes in what a press of Restore did; true while one is at work. Nothing is removed in that time: an emptied bin would
    /// take what is still to come back.
    pub fn restoring(&mut self) -> bool {
        if self.job.poll() {
            self.running = None;
            self.stale = true;
            if let Some((started, results)) = self.job.ok().cloned() {
                self.results.extend(results.into_iter().map(|(path, r)| ((started, path), r)));
            }
        }
        self.job.is_loading()
    }

    /// Reads the list again when it is old. True while a worker is busy.
    fn poll(&mut self) -> bool {
        self.list.poll();
        self.restoring();
        if !self.list.is_loading() && !self.job.is_loading() && (self.stale || self.list.stale(LIST_MAX_AGE)) {
            self.stale = false;
            self.list.start(recent::load);
        }
        self.list.is_loading() || self.job.is_loading()
    }

    /// Starts to put `items` of `run` back.
    fn restore(&mut self, run: RunId, items: Wanted) {
        if self.job.is_loading() || items.is_empty() {
            return;
        }
        for (held, _) in &items {
            self.results.remove(&(run.0, held.original.clone()));
        }
        self.running = Some(run);
        self.job.start(move || Ok((run.0, recent::restore(run.0, items))));
    }
}

/// How an item stands, with what the last press of Restore did.
#[derive(Clone, Debug, PartialEq)]
enum Now<'a> {
    InBin(&'a Held),
    /// Still in the bin: it could not be put back, and why.
    Stayed(&'a Held, &'a str),
    Back,
    Gone,
    Permanent,
    Unknown,
}

fn now<'a>(started: i64, item: &'a Item, results: &'a HashMap<(i64, PathBuf), Result<(), String>>) -> Now<'a> {
    match &item.state {
        State::InBin(h) => match results.get(&(started, h.original.clone())) {
            Some(Ok(())) => Now::Back,
            Some(Err(why)) => Now::Stayed(h, why),
            None => Now::InBin(h),
        },
        State::Restored => Now::Back,
        State::Gone | State::There => Now::Gone,
        State::Permanent => Now::Permanent,
        State::Unknown => Now::Unknown,
    }
}

/// What the row of a run has at its right end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Restore,
    Done,
    Permanent,
    Gone,
    Unknown,
}

fn run_end(items: &[Now<'_>]) -> End {
    let any = |f: fn(&Now<'_>) -> bool| items.iter().any(f);
    if any(|n| matches!(n, Now::InBin(_))) {
        End::Restore
    } else if any(|n| *n == Now::Back) {
        End::Done
    } else if any(|n| matches!(n, Now::Stayed(..))) {
        End::Restore // another try
    } else if any(|n| *n == Now::Unknown) {
        End::Unknown
    } else if any(|n| *n == Now::Gone) {
        End::Gone
    } else {
        End::Permanent
    }
}

/// The second line of a run: how much it was, how much of it can come back, or how much did.
fn run_line(lang: Lang, run: &Run, items: &[Now<'_>]) -> String {
    let back = items.iter().filter(|n| **n == Now::Back).count() as u64;
    let here = items.iter().filter(|n| matches!(n, Now::InBin(_) | Now::Stayed(..))).count() as u64;
    // All that went to the bin, also what is no longer there.
    let went = items.iter().filter(|n| **n != Now::Permanent).count() as u64;
    if back > 0 {
        return tr!(lang, recent_back, done = back.to_string(), n = went);
    }
    if here > 0 && here < items.len() as u64 {
        return tr!(lang, recent_part, size = format_bytes(run.in_bin() as f64), total = format_bytes(run.total() as f64));
    }
    format!("{} \u{b7} {}", tr!(lang, items_count, n = run.count()), format_bytes(run.total() as f64))
}

/// "Today, 14:20 · Candidates".
fn run_title(lang: Lang, run: &Run, now: i64) -> String {
    let (day, secs) = (run.started.div_euclid(86_400), run.started.rem_euclid(86_400));
    let name = match now.div_euclid(86_400) - day {
        0 => tr!(lang, today).to_string(),
        1 => tr!(lang, yesterday).to_string(),
        _ => {
            let (_, m, d) = crate::history::civil(day);
            tr!(lang, recent_day, day = format!("{d:02}"), month = format!("{m:02}"))
        }
    };
    let at = format!("{name}, {:02}:{:02}", secs / 3600, secs / 60 % 60);
    match run.origin {
        Some(Origin::Hand) => format!("{at} \u{b7} {}", tr!(lang, recent_by_hand)),
        Some(Origin::CleanUp) => format!("{at} \u{b7} {}", tr!(lang, disk_clean_up)),
        Some(Origin::Candidates) => format!("{at} \u{b7} {}", tr!(lang, disk_candidates)),
        None => at,
    }
}

/// The name of an item, and the folder it was in.
fn item_name(lang: Lang, what: &What) -> (String, String) {
    match what {
        What::Path(p) => {
            let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
            (name, p.parent().map(|d| d.display().to_string()).unwrap_or_default())
        }
        What::Category(c) => (category_title(lang, *c, OS).into(), String::new()),
        What::Bin => (tr!(lang, recent_emptied, bin = disk_words::bin(lang)), String::new()),
        What::Handler(id) => {
            let name = crate::pro::volcache::english(id).map_or(id.as_str(), |(name, _)| name);
            (format!("{}: {}", tr!(lang, windows_disk_cleanup), disk_words::handler(lang, name)), String::new())
        }
    }
}

fn state_word(lang: Lang, n: &Now<'_>) -> String {
    match n {
        Now::Permanent => tr!(lang, recent_for_good).into(),
        Now::Gone => tr!(lang, recent_gone, bin = disk_words::bin(lang)),
        Now::Unknown if !recent::LISTS_BIN => tr!(lang, recent_finder).into(),
        Now::Unknown => tr!(lang, recent_unread, bin = disk_words::bin(lang)),
        Now::Back => tr!(lang, recent_put_back).into(),
        Now::InBin(_) | Now::Stayed(..) => String::new(),
    }
}

/// The two figures on top. What a bin that could not be read holds is not known, which is not nothing.
fn tiles(lang: Lang, runs: &[Run], results: &HashMap<(i64, PathBuf), Result<(), String>>) -> [StatTile; 2] {
    let (mut here, mut unknown) = (0u64, false);
    for (run, i) in runs.iter().flat_map(|r| r.items.iter().map(move |i| (r, i))) {
        match now(run.started, i, results) {
            Now::InBin(_) | Now::Stayed(..) => here = here.saturating_add(i.size),
            Now::Unknown => unknown = true,
            _ => {}
        }
    }
    let lost = runs.iter().map(Run::lost).fold(0, u64::saturating_add);
    let (value, sub) = match (unknown, recent::LISTS_BIN) {
        (false, _) => (format_bytes(here as f64), tr!(lang, recent_in_bin, bin = disk_words::bin(lang))),
        (true, false) => (NONE_TEXT.into(), tr!(lang, recent_finder).into()),
        (true, true) if here > 0 => (tr!(lang, at_least, value = format_bytes(here as f64)), tr!(lang, recent_in_bin, bin = disk_words::bin(lang))),
        (true, true) => (NONE_TEXT.into(), tr!(lang, recent_unread, bin = disk_words::bin(lang))),
    };
    [StatTile::new(tr!(lang, recent_restorable), value, sub), StatTile::new(tr!(lang, recent_lost), format_bytes(lost as f64), tr!(lang, recent_days, days = recent::DAYS.to_string()))]
}

/// A line of an open run: an item, or why the item above it stayed in the bin.
#[derive(Clone, Copy)]
enum Line {
    Item(usize),
    Why(usize),
}

impl App {
    /// The Recent view in `rect`.
    pub fn recent_page(&mut self, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>) {
        let (pal, lang) = (fd.pal, fd.lang);
        let st = theme::status(&pal);
        if self.pro.recent.poll() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let can = self.pro.del.delete_safe && !self.pro.del.job.is_loading() && !self.pro.recent.job.is_loading();
        let r = &self.pro.recent;
        let p = ui.painter().clone();
        let content = section_card(&p, rect, &pal, tr!(lang, recent_card), "");
        let runs: &[Run] = match r.list.get() {
            Some(Ok(runs)) if !runs.is_empty() => runs,
            other => {
                let text = match other {
                    None => tr!(lang, cand_working).to_string(),
                    Some(Err(e)) => tr!(lang, recent_no_list, error = disk_words::reason(lang, e)),
                    Some(Ok(_)) => tr!(lang, recent_nothing, days = recent::DAYS.to_string()),
                };
                empty_state(&p, content, &pal, &text);
                return;
            }
        };
        let tiles_h = stat_grid(&p, content, &pal, &tiles(lang, runs, &r.results), 190.0);
        let foot = Rect::from_min_max(pos2(content.left(), content.bottom() - 28.0), content.max);
        let list = Rect::from_min_max(pos2(content.left(), content.top() + tiles_h + 10.0), pos2(content.right(), foot.top() - 8.0));
        let today = recent::now_secs();
        let (mut toggle, mut wanted): (Option<RunId>, Option<(RunId, Wanted)>) = (None, None);
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().id_salt("recent").auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                for run in runs {
                    let id = (run.started, run.origin);
                    let states: Vec<Now<'_>> = run.items.iter().map(|i| now(run.started, i, &r.results)).collect();
                    let open = r.expanded.contains(&id);
                    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                    if resp.clicked() {
                        toggle = Some(id);
                    }
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(row, 4.0, pal.raise(0.04));
                    }
                    p.hline(row.x_range(), row.top(), Stroke::new(1.0_f32, pal.row_rule()));
                    widgets::draw_icon(p, Rect::from_center_size(pos2(row.left() + 14.0, row.center().y), vec2(12.0, 12.0)), if open { Icon::ChevronDown } else { Icon::ChevronRight }, pal.text_faint);
                    let (left, mut right) = (row.left() + 32.0, row.right() - 8.0);
                    let end = run_end(&states);
                    let restoring = r.running == Some(id);
                    match end {
                        End::Restore if restoring => right = grey(p, right, row.center().y, tr!(lang, recent_restoring), pal.text_dim),
                        End::Restore => {
                            let label = tr!(lang, recent_restore);
                            let w = widgets::text_width(p, label, theme::semibold(13.0)) + 50.0;
                            let at = Rect::from_center_size(pos2(right - w / 2.0, row.center().y), vec2(w, ButtonSize::Compact.height()));
                            let mut pressed = false;
                            // A child of its own: a scope would pull the next row up to the button.
                            let mut over = ui.new_child(egui::UiBuilder::new().id_salt(("restore", id)).max_rect(at));
                            over.add_enabled_ui(can, |ui| pressed = Button::new(label).icon(Icon::PutBack).size(ButtonSize::Compact).show(ui, &pal).clicked());
                            if pressed {
                                wanted = Some((id, run.items.iter().zip(&states).filter_map(|(i, n)| held(n).map(|h| (h.clone(), i.size))).collect()));
                            }
                            right = at.left();
                        }
                        End::Done => {
                            let at = Rect::from_center_size(pos2(right - 9.0, row.center().y), vec2(18.0, 18.0));
                            widgets::draw_icon(p, at, Icon::Check, st.ok);
                            right = at.left();
                        }
                        End::Permanent => right = grey(p, right, row.center().y, &state_word(lang, &Now::Permanent), pal.text_faint),
                        End::Gone => right = grey(p, right, row.center().y, &state_word(lang, &Now::Gone), pal.text_faint),
                        End::Unknown => right = grey(p, right, row.center().y, &state_word(lang, &Now::Unknown), pal.text_faint),
                    }
                    let p = ui.painter();
                    let w = (right - left - 14.0).max(40.0);
                    widgets::text_fit(p, pos2(left, row.top() + 19.0), Align2::LEFT_CENTER, &run_title(lang, run, today), theme::semibold(13.0), pal.text, w);
                    widgets::text_fit(p, pos2(left, row.top() + 38.0), Align2::LEFT_CENTER, &run_line(lang, run, &states), theme::ui(12.0), if end == End::Done { st.ok } else { pal.text_dim }, w);
                    if !open {
                        continue;
                    }
                    let lines: Vec<Line> = states.iter().enumerate().flat_map(|(i, n)| [Some(Line::Item(i)), matches!(n, Now::Stayed(..)).then_some(Line::Why(i))]).flatten().collect();
                    let (at, _) = ui.allocate_exact_size(vec2(ui.available_width(), lines.len().min(MAX_ROWS) as f32 * ITEM_H), Sense::hover());
                    disk_list(ui, at.with_min_x(at.left() + 24.0), ("recent-items", run.started, run.origin), &pal, ITEM_H, lines.len(), |ui, at, row, resp| {
                        let (left, right) = (row.left() + 8.0, row.right() - 8.0);
                        let (i, why) = match lines[at] {
                            Line::Item(i) => (i, false),
                            Line::Why(i) => (i, true),
                        };
                        if why {
                            if let Now::Stayed(_, why) = states[i] {
                                let why = disk_words::reason(lang, why);
                                widgets::text_fit(ui.painter(), pos2(left, row.center().y - 4.0), Align2::LEFT_CENTER, &why, theme::ui(12.0), st.yellow, right - left);
                                resp.on_hover_text(why);
                            }
                            return;
                        }
                        let (item, state) = (&run.items[i], &states[i]);
                        let p = ui.painter().clone();
                        p.hline(row.x_range(), row.top(), Stroke::new(1.0_f32, pal.row_rule()));
                        let icon = Rect::from_center_size(pos2(right - 9.0, row.center().y), vec2(16.0, 16.0));
                        let word = state_word(lang, state);
                        let edge = match state {
                            Now::InBin(h) | Now::Stayed(h, _) => {
                                let hit = ui.interact(icon.expand(5.0), ui.scope_id().with(("put-back", at)), if can { Sense::click() } else { Sense::hover() });
                                let (main, lit) = if can { (if hit.hovered() { pal.text } else { pal.text_dim }, widgets::lit_on(pal.accent, pal.text, pal.card)) } else { (pal.text_faint, pal.text_faint) };
                                cut_icons::draw(&p, icon, Icon::PutBack, main, lit);
                                if hit.clicked() {
                                    wanted = Some((id, vec![((*h).clone(), item.size)]));
                                }
                                let hit = hit.on_hover_text(tr!(lang, recent_restore));
                                if can {
                                    hit.on_hover_cursor(egui::CursorIcon::PointingHand);
                                }
                                icon.left()
                            }
                            Now::Back => {
                                widgets::draw_icon(&p, icon, Icon::Check, st.ok);
                                icon.left()
                            }
                            _ => grey(&p, right, row.center().y, &word, pal.text_faint),
                        };
                        let size = p.text(pos2(edge - 12.0, row.center().y), Align2::RIGHT_CENTER, format_bytes(item.size as f64), theme::mono(12.0), pal.text_dim);
                        let (name, folder) = item_name(lang, &item.what);
                        let room = (size.left() - 14.0 - left).max(40.0);
                        let drawn = widgets::text_fit(&p, pos2(left, row.center().y), Align2::LEFT_CENTER, &name, theme::ui(13.0), pal.text, room);
                        let rest = room - drawn.width() - 12.0;
                        if rest > 60.0 && !folder.is_empty() {
                            widgets::text_fit(&p, pos2(drawn.right() + 12.0, row.center().y), Align2::LEFT_CENTER, &folder, theme::ui(12.0), pal.text_faint, rest);
                        }
                        if let What::Path(path) = &item.what {
                            resp.on_hover_text(whole(path));
                        }
                    });
                }
            });
        });
        p.hline(foot.x_range(), foot.top(), Stroke::new(1.0_f32, pal.row_rule()));
        let text = if recent::LISTS_BIN { tr!(lang, recent_foot) } else { tr!(lang, recent_foot_finder) };
        widgets::text_fit(&p, pos2(foot.left(), foot.center().y + 4.0), Align2::LEFT_CENTER, text, theme::ui(12.0), pal.text_faint, foot.width());
        let over = ui.interact(foot, ui.scope_id().with("recent-foot"), Sense::hover());
        if widgets::text_width(&p, text, theme::ui(12.0)) > foot.width() {
            over.on_hover_text(text);
        }

        let r = &mut self.pro.recent;
        if let Some(id) = toggle {
            if !r.expanded.remove(&id) {
                r.expanded.insert(id);
            }
        }
        if let Some((id, items)) = wanted {
            r.expanded.insert(id); // what happened to each item is in the open run
            r.restore(id, items);
            self.pro.clean.started = false; // the bin and the folders have other sizes now
        }
    }
}

fn whole(path: &Path) -> String {
    path.display().to_string()
}

fn held<'a>(n: &Now<'a>) -> Option<&'a Held> {
    match n {
        Now::InBin(h) | Now::Stayed(h, _) => Some(h),
        _ => None,
    }
}

/// `text` with its right end at `right`; gives its left end.
fn grey(p: &egui::Painter, right: f32, y: f32, text: &str, color: Color32) -> f32 {
    p.text(pos2(right, y), Align2::RIGHT_CENTER, text, theme::ui(12.0), color).left()
}

