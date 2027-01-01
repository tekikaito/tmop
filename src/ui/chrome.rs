//! Window chrome: the header bar, the navigation rail, the status bar and the page title block.

use crate::lowpower::{self, Why};
use super::theme::{self, Palette};
use super::widgets::{self, draw_icon, Icon};
use super::{fmt_clock, fmt_hms, kit, App, Page, HEADER_H, PAGE_PAD, RAIL_W, STATUS_H, TOP_BAR_H};
use crate::i18n::Lang;
use super::age_words::AgeWords as _;
use crate::metrics::age::Age;
use crate::metrics::reading::{pct0, NONE_TEXT};
use crate::metrics::Snapshot;
use crate::tr;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Id, Key, Rect, Response, Sense, Stroke};
use std::time::{Duration, Instant};

/// The hover text of a readout that is not of now, which is drawn faint: a GPU's held reading
/// (rule 44) or a value that is old (rule 258).
fn readout_hint(lang: Lang, held: bool, age: Age) -> Option<String> {
    let old = age.mark(lang).map(|m| tr!(lang, last_reading_warning, age = m));
    old.or_else(|| held.then(|| tr!(lang, header_gpu_held).to_string()))
}

/// Header width below which it drops the live readouts: a window of 1100 px.
const READOUTS_MIN_W: f32 = 1100.0 - RAIL_W;
/// The widest text a header readout is meant to say.
const WIDEST_READOUT: &str = "100%";

/// The room a header readout's value gets: that of [`WIDEST_READOUT`], whatever it says now. So neither the
/// readouts nor the search beside them move when a value gets longer or shorter (rule 257).
fn readout_slot(p: &egui::Painter) -> f32 {
    widgets::text_width(p, WIDEST_READOUT, theme::mono_medium(12.0))
}

/// A readout's value, cut off with "\u{2026}" where it is longer than its `slot`.
fn readout_value(p: &egui::Painter, value: &str, slot: f32, color: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(value.to_string(), theme::mono_medium(12.0), color);
    // Half a pixel more, so that rounding does not cut the widest one.
    job.wrap = egui::text::TextWrapping::truncate_at_width(slot + 0.5);
    p.layout_job(job)
}

/// How wide the readouts of the header are, with the space after each.
pub(super) fn readouts_width(p: &egui::Painter, readouts: &[(&str, String, bool)]) -> f32 {
    readouts.iter().map(|(label, _, _)| readout_slot(p) + widgets::text_width(p, label, theme::mono(12.0)) + 6.0 + 14.0).sum()
}

/// The smallest width of the search field; with less room it is left out.
pub(super) const SEARCH_MIN_W: f32 = 140.0;
const RAIL_ITEM: (f32, f32) = (60.0, 46.0);
const RAIL_GAP: f32 = 2.0;
/// The top of the rail, which holds the T; the page list starts below it.
const RAIL_LOGO_H: f32 = TOP_BAR_H - 8.0;
/// Centre line of the header's controls, and of the T beside them, below the top edge.
const HEADER_CY: f32 = 36.0;
const RAIL_MIN_STEP: f32 = 38.0;
/// Height of the arrow strips at the ends of a rail list that scrolls.
const RAIL_ARROW_H: f32 = 16.0;

/// Whether a rail entry spanning `top..bottom` lies whole inside the list area `view_top..view_bottom`.
fn rail_entry_visible(top: f32, bottom: f32, view_top: f32, view_bottom: f32) -> bool {
    top >= view_top - 0.5 && bottom <= view_bottom + 0.5
}

/// "HOST · user": [`crate::platform::hostname`] and the user from the environment (Windows:
/// `USERNAME`; elsewhere `USER`); empty parts are skipped.
pub(super) fn machine_line() -> String {
    let user = ["USERNAME", "USER"].iter().find_map(|n| std::env::var(n).ok().filter(|v| !v.trim().is_empty()));
    join_machine(crate::platform::hostname(), user)
}

fn join_machine(host: Option<String>, user: Option<String>) -> String {
    [host, user].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ")
}

/// An icon button of the header (40 x 40; the compact mode has smaller ones): faint icon with a bright lit part, all bright on hover,
/// `selection` fill when `on`.
pub(super) fn icon_button(ui: &mut egui::Ui, rect: Rect, id: &str, icon: Icon, pal: &Palette, on: bool, tip: &str) -> Response {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(rect, 6.0, pal.selection);
    } else if resp.hovered() {
        p.rect_filled(rect, 6.0, pal.raise(0.06));
    }
    let color = if on { pal.text_on_selection(pal.accent) } else if resp.hovered() { pal.text } else { pal.text_faint };
    let lit = if on { pal.text_on_selection(pal.text) } else { pal.text };
    super::cut_icons::draw(p, Rect::from_center_size(rect.center(), vec2(18.0, 18.0)), icon, color, lit);
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Where a rail entry's icon goes: a square box centred above the label. Squeezed entries (a short
/// window) get a smaller one so the label still fits below it. The icons fill their whole box, so under 40 px
/// they get a smaller box still, set a little higher, or the label's ascenders touch them (#280).
fn rail_glyph(rect: Rect) -> Rect {
    let (glyph, top) = if rect.height() < 40.0 {
        (17.0, 2.5)
    } else {
        (if rect.height() >= 44.0 { 22.0 } else { 20.0 }, 3.5)
    };
    Rect::from_center_size(pos2(rect.center().x, rect.top() + top + glyph / 2.0), vec2(glyph, glyph))
}

/// Paints a rail entry's icon and label; returns the label's rectangle. `lit` is the colour of the icon's lit
/// part (the front-facing icons have none).
#[allow(clippy::too_many_arguments)]
fn rail_art(flat: bool, p: &egui::Painter, rect: Rect, icon: Icon, label: &str, active: bool, color: Color32, lit: Color32) -> Rect {
    if flat {
        super::flat_icons::draw(p, rail_glyph(rect), icon, color);
    } else {
        super::cut_icons::draw(p, rail_glyph(rect), icon, color, lit);
    }
    let font = if active { theme::semibold(10.0) } else { theme::ui(10.0) };
    widgets::tracked_text(p, pos2(rect.center().x, rect.bottom() - 4.0), Align2::CENTER_BOTTOM, label, font, color, 0.04)
}

impl App {
    /// The 64 px header bar, right of the rail: machine name, global search, live readouts, and the pin,
    /// theme and overflow buttons. `gpu_shown`: [`super::FrameData::gpu_shown`].
    pub(super) fn header_bar(&mut self, root: &mut egui::Ui, pal: &Palette, snap: &Snapshot, gpu_shown: bool, age: Age) {
        let ctx = root.ctx().clone();
        let lang = self.lang();
        let focus = std::mem::take(&mut self.focus_search);
        let frame = egui::Frame::new();
        egui::Panel::top("header").exact_size(TOP_BAR_H).resizable(false).frame(frame).show_separator_line(false).show(root, |ui| {
            let full = ui.max_rect();
            if self.own_title_bar {
                super::titlebar::drag_area(ui, full);
            }
            let p = ui.painter().clone();
            let cy = full.top() + HEADER_CY;
            // Left: the machine, in line with the left edge of the pages' cards.
            let mut left = full.left() + PAGE_PAD;
            let machine_w = if self.machine.is_empty() { 0.0 } else { widgets::text_width(&p, &self.machine, theme::ui(12.0)) };
            // Right: buttons, then the readouts.
            let mut right = full.right() - 28.0;
            if self.own_title_bar {
                right = super::titlebar::window_buttons(ui, full.right() - 12.0, cy, pal, lang) - 10.0;
            }
            let button = |x: f32| Rect::from_min_size(pos2(x, cy - 20.0), vec2(40.0, 40.0));
            let dots_rect = button(right - 40.0);
            let theme_rect = button(right - 84.0);
            let compact_rect = button(right - 128.0);
            // No pin where the window manager ignores window levels (Wayland).
            let pin_rect = self.caps.window_levels.then(|| button(right - 172.0));
            right -= if pin_rect.is_some() { 172.0 } else { 128.0 } + 14.0;
            let mut readouts: Vec<(&str, String, bool)> = vec![("CPU", self.smooth.cpu_share().text(pct0), false), ("RAM", self.smooth.memory_share().text(pct0), false)];
            // A disk without a reading this sample (the first one, a failed read) keeps its place
            // with a dash (#243), so the header does not jump.
            if snap.disk_known() || !snap.disk.drives.is_empty() {
                readouts.push((tr!(lang, header_disk), self.smooth.disk_share().text(pct0), false));
            }
            // The same for a GPU without a reading (asleep, no counters this sample); none where
            // there is no GPU at all (#243, rule 42, `FrameData::gpu_shown`).
            if gpu_shown {
                // A held utilisation (the GPU's last reading) is drawn faint, with a hover saying so
                // (#243, rule 44).
                readouts.push(("GPU", self.smooth.gpu_share().text(pct0), snap.gpu.utilization_held()));
            }
            // While data can leave this PC the header says so (#342, rule 199). It comes before the readouts of the
            // machine and the search, which keeps its smallest width.
            let badge = super::assistant::badge(lang, &self.settings.assistant);
            let show_readouts = full.width() >= READOUTS_MIN_W && super::assistant::readouts_can_stay(&p, badge.as_ref(), left + 8.0, right, readouts_width(&p, &readouts), 20.0, SEARCH_MIN_W);
            if show_readouts {
                let (mut x, slot) = (right, readout_slot(&p));
                for (label, value, held) in readouts.iter().rev() {
                    let hint = readout_hint(lang, *held, age);
                    x -= slot;
                    let color = if hint.is_some() { pal.text_faint } else { pal.text };
                    let text = readout_value(&p, value, slot, color);
                    let r = Align2::LEFT_CENTER.anchor_size(pos2(x, cy), text.size());
                    p.galley(r.min, text, color);
                    if let Some(hint) = hint {
                        ui.interact(r, ui.scope_id().with(("readout-held", *label)), Sense::hover()).on_hover_text(hint);
                    }
                    let lw = widgets::text_width(&p, label, theme::mono(12.0)) + 6.0;
                    x -= lw;
                    p.text(pos2(x, cy), Align2::LEFT_CENTER, label, theme::mono(12.0), pal.text_faint);
                    x -= 14.0;
                }
                right = x;
            }
            if let Some(badge) = badge {
                let room = super::assistant::badge_room(left + 8.0, right, 20.0, SEARCH_MIN_W);
                let rect = super::assistant::header_badge(&p, right, cy, room, &badge, pal);
                if super::assistant::badge_response(ui, lang, rect, &badge).clicked() {
                    self.open_assistant_settings();
                }
                right = rect.left();
            }
            // The machine line yields first when space gets short, then the search narrows.
            let mut avail = right - 20.0 - (left + machine_w + 20.0);
            let show_machine = machine_w > 0.0 && avail >= 260.0;
            if show_machine {
                p.text(pos2(left, cy), Align2::LEFT_CENTER, &self.machine, theme::ui(12.0), pal.text_faint);
                left += machine_w + 20.0;
            } else {
                left += 8.0;
                avail = right - 20.0 - left;
            }
            let w = avail.clamp(0.0, 520.0);
            if w >= SEARCH_MIN_W {
                let search = Rect::from_min_size(pos2(left + (avail - w) / 2.0, cy - 20.0), vec2(w, 40.0));
                p.rect_filled(search, 6.0, pal.control);
                p.rect_stroke(search, 6.0, Stroke::new(1.0_f32, pal.control_stroke), egui::StrokeKind::Outside);
                draw_icon(&p, Rect::from_center_size(pos2(search.left() + 22.0, cy), vec2(16.0, 16.0)), Icon::Search, pal.text_faint);
                let id = Id::unique("global-search");
                // The key that matters next: Ctrl+K to get here, Esc to drop the search typed.
                let key = if ui.memory(|m| m.has_focus(id)) && !self.filter.is_empty() { "Esc".to_string() } else { widgets::keys(lang, "Ctrl K") };
                let key = key.as_str();
                let hint_w = if w >= 300.0 { widgets::key_hint(&p, pos2(search.right() - 14.0 - widgets::text_width(&p, key, theme::mono(11.0)) - 12.0, cy), key, pal).width() + 14.0 } else { 0.0 };
                let edit = Rect::from_min_max(pos2(search.left() + 38.0, cy - 12.0), pos2(search.right() - 12.0 - hint_w, cy + 12.0));
                let resp = ui.put(
                    edit,
                    widgets::text_edit(
                        egui::TextEdit::singleline(&mut self.filter)
                            .id(id)
                            .hint_text(egui::RichText::new(tr!(lang, header_search)).color(pal.text_faint))
                            .font(theme::ui(14.0))
                            .align(egui::Align2::LEFT_CENTER)
                            .desired_width(edit.width() + 8.0),
                        false,
                    ),
                );
                if focus {
                    resp.request_focus();
                }
                widgets::clear_on_escape(ui, &resp, &mut self.filter);
                if resp.changed() && self.page != Page::Processes {
                    self.page = Page::Processes;
                }
            }
            // Pin: always on top.
            let on_top = self.settings.window.always_on_top;
            if let Some(pin_rect) = pin_rect {
                if icon_button(ui, pin_rect, "hdr-pin", Icon::Pin, pal, on_top, if on_top { tr!(lang, header_on_top_on) } else { tr!(lang, header_on_top) }).clicked() {
                    self.settings.window.always_on_top = !on_top;
                    self.settings_dirty = true;
                }
            }
            // The compact mode (#441); an open dialog comes first.
            if icon_button(ui, compact_rect, "hdr-compact", Icon::Compact, pal, false, tr!(lang, compact_mode)).clicked() && !kit::dialog_open(ui.ctx()) {
                self.set_window_mode(super::window_mode::Mode::Compact);
            }
            // Theme: the other polarity.
            let icon = if pal.dark { Icon::Moon } else { Icon::Sun };
            // The button always lands on the built-in theme of the other polarity.
            let tip = match (self.settings.appearance.theme.as_str(), pal.dark) {
                ("dark" | "light", true) => tr!(lang, header_theme_light),
                ("dark" | "light", false) => tr!(lang, header_theme_dark),
                (_, true) => tr!(lang, header_theme_built_in_light),
                (_, false) => tr!(lang, header_theme_built_in_dark),
            };
            if icon_button(ui, theme_rect, "hdr-theme", icon, pal, false, tip).clicked() {
                self.settings.appearance.theme = if pal.dark { "light" } else { "dark" }.into();
                self.settings_dirty = true;
                self.palette_ui.note_theme_change(lang, &self.palettes);
            }
            // Overflow menu.
            let dots = icon_button(ui, dots_rect, "hdr-dots", Icon::Dots, pal, false, tr!(lang, header_more));
            let menu_id = ui.scope_id().with("hdr-menu");
            if dots.clicked() {
                egui::Popup::toggle_id(ui.ctx(), menu_id);
            }
            let mut close = false;
            kit::popup_below_widget(ui, menu_id, &dots, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                ui.set_min_width(240.0);
                if kit::menu_item(ui, tr!(lang, menu_refresh), Some("F5"), false) {
                    self.sampler.refresh();
                    close = true;
                }
                close |= self.replace_menu_item(ui);
                if crate::pro::inuse::AVAILABLE && kit::menu_item(ui, tr!(lang, menu_file_in_use), None, false) {
                    self.open_file_in_use();
                    close = true;
                }
                let label = if self.popout_open { tr!(lang, menu_popout_on) } else { tr!(lang, menu_popout_off) };
                if kit::menu_item(ui, label, None, false) {
                    let open = !self.popout_open;
                    self.set_popout(open);
                    close = true;
                }
                ui.separator();
                ui.add_space(2.0);
                // A top-down, unjustified layout: the popup's own would spread the words of these lines.
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    let line = |ui: &mut egui::Ui, text: egui::RichText| ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
                    line(ui, egui::RichText::new(format!("{} ({})", crate::APP_NAME, crate::APP_LONG_NAME)).font(theme::semibold(13.0)).color(pal.text));
                    line(ui, egui::RichText::new(tr!(lang, menu_about, system = crate::platform::os_name().to_string())).font(theme::ui(12.0)).color(pal.text_dim));
                    // Wrapped, so that this long line does not widen the menu.
                    ui.set_max_width(ABOUT_PRIVACY_WIDTH);
                    ui.add(egui::Label::new(egui::RichText::new(tr!(lang, about_privacy)).font(theme::ui(12.0)).color(pal.text_dim)).wrap());
                });
                ui.separator();
                if kit::menu_item(ui, tr!(lang, exit), None, false) {
                    self.quit(&ctx);
                }
            });
            if close {
                egui::Popup::close_id(ui.ctx(), menu_id);
            }
        });
    }

    /// One rail entry (60 x 46): icon above a tracked 10 px label. Returns the response.
    #[allow(clippy::too_many_arguments)]
    fn rail_item(flat: bool, ui: &mut egui::Ui, p: &egui::Painter, rect: Rect, hit: Rect, id: &str, icon: Icon, label: &str, active: bool, pal: &Palette) -> Response {
        let resp = ui.interact(hit, ui.scope_id().with(id), Sense::click());
        if active {
            p.rect_filled(rect, 8.0, pal.selection);
            p.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.top() + 5.0), pos2(rect.left() + 2.0, rect.bottom() - 5.0)), 1.0, pal.accent);
        } else if resp.hovered() {
            p.rect_filled(rect, 8.0, pal.hover);
        }
        let color = if active {
            pal.text_on_selection(pal.accent)
        } else if resp.hovered() {
            pal.text_dim
        } else {
            pal.text_rail()
        };
        // The lit part is bright, not in the accent, so that only the selected entry shows the accent (#411).
        let lit = if active { pal.text_on_selection(pal.text) } else { pal.text };
        rail_art(flat, p, rect, icon, label, active, color, lit);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    /// The 84 px navigation rail over the window's whole height: the T, every page, then Settings and
    /// the popout toggle at the bottom.
    pub(super) fn rail(&mut self, root: &mut egui::Ui, pal: &Palette) {
        let lang = self.lang();
        egui::Panel::left("rail").exact_size(RAIL_W).resizable(false).frame(egui::Frame::new()).show_separator_line(false).show(root, |ui| {
            let mut full = ui.max_rect();
            if self.own_title_bar {
                super::titlebar::drag_area(ui, Rect::from_min_size(full.min, vec2(full.width(), RAIL_LOGO_H)));
            }
            let p = ui.painter().clone();
            p.line_segment([pos2(full.right() - 0.5, full.top()), pos2(full.right() - 0.5, full.bottom())], Stroke::new(1.0_f32, pal.sidebar_rule));
            widgets::logo(&p, pos2(full.center().x - 0.5, full.top() + HEADER_CY), 32.0, pal.accent, pal.text);
            full.min.y += RAIL_LOGO_H;
            let x = full.left() + (RAIL_W - RAIL_ITEM.0) / 2.0 - 0.5;
            let pages = self.visible_pages();
            // Every entry gets the same pitch: the full size when the window is tall enough, squeezed down to
            // RAIL_MIN_STEP when it isn't; below that the page list scrolls.
            let fit = (full.height() - 12.0 - 16.0 - 8.0) / (pages.len() + 2) as f32;
            let step = fit.clamp(RAIL_MIN_STEP, RAIL_ITEM.1 + RAIL_GAP);
            let item_h = step - RAIL_GAP;
            let bottom_top = full.bottom() - 16.0 - 2.0 * step + RAIL_GAP;
            let strip = Rect::from_min_max(pos2(full.left(), full.top() + 12.0), pos2(full.right(), (bottom_top - 8.0).max(full.top() + 12.0)));
            let nav_h = pages.len() as f32 * step;
            // A list that does not fit scrolls, with an arrow strip at each end that says so.
            let scrolls = nav_h > strip.height();
            let nav_rect = if scrolls { strip.shrink2(vec2(0.0, RAIL_ARROW_H)) } else { strip };
            let scroll_id = ui.scope_id().with("nav-scroll");
            let max_scroll = (nav_h - nav_rect.height()).max(0.0);
            let mut scroll = ui.data(|d| d.get_temp::<f32>(scroll_id)).unwrap_or(0.0);
            if max_scroll > 0.0 && ui.rect_contains_pointer(strip) {
                scroll -= ui.input(|i| i.smooth_scroll_delta.y);
            }
            if scrolls {
                for (up, arrow) in [(true, Rect::from_min_size(strip.min, vec2(strip.width(), RAIL_ARROW_H))), (false, Rect::from_min_max(pos2(strip.left(), strip.bottom() - RAIL_ARROW_H), strip.max))] {
                    let more = if up { scroll > 0.5 } else { scroll < max_scroll - 0.5 };
                    let resp = ui.interact(arrow, ui.scope_id().with(if up { "nav-up" } else { "nav-down" }), Sense::click());
                    if more && resp.clicked() {
                        scroll += if up { -2.0 } else { 2.0 } * step;
                    }
                    let (c, d) = (pos2(arrow.center().x, arrow.center().y), if up { -1.0 } else { 1.0 });
                    let color = if !more { pal.text_faint.gamma_multiply(0.35) } else if resp.hovered() { pal.accent } else { pal.text_rail() };
                    let s = Stroke::new(1.6_f32, color);
                    p.line_segment([pos2(c.x - 6.0, c.y - 2.0 * d), pos2(c.x, c.y + 2.0 * d)], s);
                    p.line_segment([pos2(c.x, c.y + 2.0 * d), pos2(c.x + 6.0, c.y - 2.0 * d)], s);
                    if more {
                        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    }
                }
            }
            // A page picked elsewhere (shortcut, link) is scrolled into view.
            let seen_id = ui.scope_id().with("nav-seen");
            if ui.data(|d| d.get_temp::<Page>(seen_id)) != Some(self.page) {
                ui.data_mut(|d| d.insert_temp(seen_id, self.page));
                if let Some(i) = pages.iter().position(|&q| q == self.page) {
                    let (top, bottom) = (i as f32 * step, i as f32 * step + item_h);
                    scroll = scroll.min(top).max(bottom - nav_rect.height());
                }
            }
            scroll = scroll.clamp(0.0, max_scroll);
            ui.data_mut(|d| d.insert_temp(scroll_id, scroll));
            let clip = p.with_clip_rect(nav_rect);
            let mut y = nav_rect.top() - scroll;
            for page in pages {
                let rect = Rect::from_min_size(pos2(x, y), vec2(RAIL_ITEM.0, item_h));
                y += step;
                // Only whole entries are drawn: a half one would show an icon without its label.
                if !rail_entry_visible(rect.top(), rect.bottom(), nav_rect.top(), nav_rect.bottom()) {
                    continue;
                }
                let resp = Self::rail_item(self.settings.appearance.flat_icons, ui, &clip, rect, rect, page.id(), page.icon(), page.rail_label(lang), self.page == page, pal);
                let tip = if page.shortcut().is_empty() { page.title(lang).to_string() } else { format!("{}  {}", page.title(lang), widgets::keys(lang, page.shortcut())) };
                if resp.on_hover_text(tip).clicked() {
                    self.page = page;
                }
            }
            let settings = Rect::from_min_size(pos2(x, bottom_top), vec2(RAIL_ITEM.0, item_h));
            let resp = Self::rail_item(self.settings.appearance.flat_icons, ui, &p, settings, settings, "nav-settings", Icon::Gear, Page::Settings.rail_label(lang), self.page == Page::Settings, pal);
            if resp.on_hover_text(format!("{}  {}", Page::Settings.title(lang), widgets::keys(lang, Page::Settings.shortcut()))).clicked() {
                self.page = Page::Settings;
            }
            let popout = Rect::from_min_size(pos2(x, bottom_top + step), vec2(RAIL_ITEM.0, item_h));
            let resp = Self::rail_item(self.settings.appearance.flat_icons, ui, &p, popout, popout, "nav-popout", Icon::Popout, tr!(lang, rail_popout), self.popout_open, pal);
            if resp.on_hover_text(if self.popout_open { tr!(lang, rail_popout_close) } else { tr!(lang, rail_popout_open) }).clicked() {
                let open = !self.popout_open;
                self.set_popout(open);
            }
        });
    }

    /// The message of the last action, for a while after it came.
    pub(super) fn fresh_status(&mut self) -> Option<String> {
        if self.status != self.status_seen.0 {
            self.status_seen = (self.status.clone(), Instant::now());
        }
        (!self.status_seen.0.is_empty() && self.status_seen.1.elapsed() < Duration::from_secs(10)).then(|| self.status_seen.0.clone())
    }

    pub(super) fn status_bar(&mut self, root: &mut egui::Ui, pal: &Palette, snap: &Snapshot, age: Age) {
        let lang = self.lang();
        // Transient messages fade out after a while; the provider line stays.
        let message = self.fresh_status();
        // A screenshot run shows no address.
        if self.shot.is_none() && self.ip.1.map(|t| t.elapsed() > Duration::from_secs(30)).unwrap_or(true) {
            self.ip = (crate::pro::connections::primary_ipv4().map(|a| a.to_string()), Some(Instant::now()));
        }
        let st = theme::status(pal);
        egui::Panel::bottom("status").exact_size(STATUS_H).resizable(false).frame(egui::Frame::new()).show_separator_line(false).show(root, |ui| {
            let r = ui.max_rect();
            let p = ui.painter();
            p.line_segment([pos2(r.left(), r.top() + 0.5), pos2(r.right(), r.top() + 0.5)], Stroke::new(1.0_f32, pal.sidebar_rule));
            // Without a sample for a while nothing says that all is well (rule 258).
            let (healthy, gone) = (snap.errors.is_empty() && !age.is_gone(), age.is_gone());
            let dot = if healthy { st.ok } else { st.warn };
            let mut x = r.left() + 16.0;
            p.circle_filled(pos2(x, r.center().y), 3.0, dot);
            x += 10.0;
            // Low-power mode says so (#194): what it reduces, and whether the battery turned it on.
            if let Some(why) = self.low_power() {
                let chip = widgets::chip(p, pos2(x, r.center().y), tr!(lang, low_power), pal.accent, None);
                let tip = low_power_tip(lang, why, self.settings.update_speed().interval(), self.recorder.is_recording());
                let resp = ui.interact(chip, ui.scope_id().with("status-low-power"), Sense::click()).on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    self.page = Page::Settings;
                    self.pending_section = super::settings_page::Section::General.place(&self.caps);
                }
                x = chip.right() + 10.0;
            }
            let p = ui.painter();
            let mut parts: Vec<(String, Color32)> = vec![
                (if gone { tr!(lang, gone_status_warning).to_string() } else if healthy { tr!(lang, status_healthy).to_string() } else { snap.errors[0].clone() }, pal.text_faint),
                (process_count_text(lang, snap.process_count), pal.text_faint),
            ];
            if let Some(ip) = &self.ip.0 {
                parts.push((format!("IP {ip}"), pal.accent));
            }
            parts.push((tr!(lang, status_generation, number = snap.seq.to_string()), pal.text_faint));
            if self.settings.window.uptime_visible {
                parts.push((tr!(lang, status_uptime, time = snap.uptime.map_or_else(|| NONE_TEXT.to_string(), fmt_hms).to_string()), pal.text_faint));
            }
            let facts = parts.len();
            // After the figures of the sample, so none of them moves (rule 258).
            let ago = age.ago(lang);
            let ago_w = ago.as_ref().map_or(0.0, |m| 22.0 + widgets::text_width(p, m, theme::mono(11.0)));
            parts.extend(ago.map(|m| (m, pal.text_faint)));
            if let Some(message) = message {
                parts.push((message, pal.text));
            }
            let right_reserved = 300.0;
            let end = r.right() - right_reserved;
            let clip = p.with_clip_rect(Rect::from_min_max(r.min, pos2(end, r.bottom())));
            for (i, (s, c)) in parts.iter().enumerate() {
                // A figure that is cut off reads as another one. It is left out where a language or a long address takes its room.
                // The age of the figures has its place before them (rule 258).
                if (2..facts).contains(&i) && x + 12.0 + widgets::text_width(p, s, theme::mono(11.0)) + ago_w > end {
                    continue;
                }
                if i > 0 {
                    clip.text(pos2(x, r.center().y), Align2::LEFT_CENTER, "\u{b7}", theme::mono(11.0), pal.text_faint);
                    x += 12.0;
                }
                let rr = clip.text(pos2(x, r.center().y), Align2::LEFT_CENTER, s, theme::mono(11.0), *c);
                // What follows stays where it was.
                let room = if gone && i == 0 { widgets::text_width(p, tr!(lang, status_healthy), theme::mono(11.0)) } else { 0.0 };
                x += rr.width().max(room) + 10.0;
            }
            // Recorder transport and clock.
            let rec = self.recorder.is_recording();
            let clock = match self.recorder.elapsed() {
                Some(d) => fmt_clock(d),
                None => "00:00:00.00".to_string(),
            };
            let h = 15.0;
            let cw = widgets::seven_segment_width(&clock, h, p.pixels_per_point());
            let lcd = Rect::from_min_size(pos2(r.right() - 14.0 - cw - 14.0, r.center().y - 11.0), vec2(cw + 14.0, 22.0));
            let lcd_pal = pal.lcd();
            p.rect_filled(lcd, 3.0, lcd_pal.bg);
            p.rect_stroke(lcd, 3.0, Stroke::new(1.0_f32, lcd_pal.rim), egui::StrokeKind::Outside);
            let lit = if rec { pal.record_digits() } else { lcd_pal.lit };
            widgets::seven_segment(p, pos2(lcd.left() + 7.0, lcd.top() + 3.5), &clock, h, lit, lcd_pal.unlit, if rec { self.bloom() } else { 0.0 });
            let lap = pos2(lcd.left() - 18.0, r.center().y);
            p.circle_filled(lap, 3.5, pal.control_stroke);
            let stop = Rect::from_center_size(pos2(lap.x - 34.0, r.center().y), vec2(24.0, 20.0));
            let stop_resp = ui.interact(stop, ui.scope_id().with("status-stop"), Sense::click());
            let p = ui.painter();
            p.rect_filled(stop, 3.0, if stop_resp.hovered() && rec { pal.hover } else { pal.control });
            p.rect_filled(Rect::from_center_size(stop.center(), vec2(9.0, 9.0)), 1.0, if rec { pal.text } else { pal.control_stroke });
            p.line_segment([pos2(stop.right() + 9.5, r.top() + 6.0), pos2(stop.right() + 9.5, r.bottom() - 6.0)], Stroke::new(1.0_f32, pal.panel_stroke));
            let ball = pos2(stop.left() - 26.0, r.center().y);
            let rec_resp = ui.interact(Rect::from_center_size(ball, vec2(22.0, 22.0)), ui.scope_id().with("status-rec"), Sense::click());
            let p = ui.painter();
            let (base, ring) = if rec { (pal.record_ball(), None) } else { pal.record_ball_idle() };
            if rec && self.bloom() > 0.0 {
                p.circle_filled(ball, 13.0, theme::with_alpha(base, 0.22 * self.bloom()));
            }
            p.circle_filled(ball, 8.0, theme::dim(base, 0.75));
            p.circle_filled(ball + vec2(-1.0, -1.0), 6.5, base);
            p.circle_filled(ball + vec2(-2.5, -2.5), 2.5, theme::with_alpha(Color32::WHITE, if rec { 0.45 } else { 0.18 }));
            if let Some(ring) = ring {
                p.circle_stroke(ball, 8.0, Stroke::new(1.0_f32, ring));
            }
            if rec_resp.hovered() {
                p.circle_stroke(ball, 9.5, Stroke::new(1.0_f32, pal.text_dim));
            }
            p.line_segment([pos2(ball.x - 17.5, r.top() + 6.0), pos2(ball.x - 17.5, r.bottom() - 6.0)], Stroke::new(1.0_f32, pal.panel_stroke));
            p.line_segment([pos2(ball.x + 17.5, r.top() + 6.0), pos2(ball.x + 17.5, r.bottom() - 6.0)], Stroke::new(1.0_f32, pal.panel_stroke));
            if rec_resp.clicked() && !rec {
                if let Err(e) = self.recorder.start(None) {
                    self.status = tr!(lang, recording_failed, error = e.to_string());
                }
            }
            if stop_resp.clicked() && rec {
                if let Some(path) = self.recorder.stop() {
                    self.status = tr!(lang, recording_saved, path = path.display().to_string());
                }
            }
            rec_resp.on_hover_text(if rec { tr!(lang, recording_runs) } else { tr!(lang, recording_start) });
            stop_resp.on_hover_text(tr!(lang, recording_stop));
        });
    }

    /// Page title block: the title in Light 30 and, below it, a mono 12 `subtitle` (live facts such
    /// as "312 services . Ctrl+8"). Returns the rect left for the page body.
    pub fn page_title(&self, ui: &mut egui::Ui, pal: &Palette, title: &str, subtitle: &str) -> Rect {
        self.page_title_beside(ui, pal, title, subtitle, 0.0)
    }

    /// [`App::page_title`] with a subtitle that ends before the page's toolbar, `need` px wide, where that is on the same row.
    pub(super) fn page_title_beside(&self, ui: &mut egui::Ui, pal: &Palette, title: &str, subtitle: &str, need: f32) -> Rect {
        let full = ui.max_rect();
        let body = Rect::from_min_max(pos2(full.left(), full.top() + HEADER_H), full.max);
        let (tools, _) = super::pro_pages::page_layout(body, need);
        let room = (full.width() - 400.0).max(200.0);
        let room = if need > 0.0 && tools.top() < body.top() { room.min(tools.left() - 16.0 - full.left()) } else { room };
        let p = ui.painter();
        let x = full.left();
        if subtitle.is_empty() {
            p.text(pos2(x, full.top() + HEADER_H / 2.0), Align2::LEFT_CENTER, title, theme::light(30.0), pal.text);
        } else {
            p.text(pos2(x, full.top() + 1.0), Align2::LEFT_TOP, title, theme::light(30.0), pal.text);
            // Too long for the row: the trailing parts go, not the end of a word.
            super::elide::text_fit_parts(p, pos2(x + 1.0, full.top() + 44.0), Align2::LEFT_TOP, subtitle, theme::mono(12.0), pal.text_faint, room);
        }
        body
    }

    pub(super) fn open_assistant_settings(&mut self) {
        self.page = Page::Settings;
        self.pending_section = super::settings_page::Section::Assistant.place(&self.caps);
    }

    /// Ctrl+K focuses the header search on the next frame.
    pub(super) fn search_shortcut(ctx: &egui::Context) -> bool {
        ctx.input(|i| super::ctrl_pressed(i, Key::K))
    }
}

/// The tooltip of the "Low power" chip in the status bar: why the mode is on and what it does, with the sample interval in
/// use when that is not the user's own.
fn low_power_tip(lang: Lang, why: Why, configured: Option<Duration>, recording: bool) -> String {
    let secs = |d: Duration| format!("{:.2}", d.as_secs_f32()).trim_end_matches('0').trim_end_matches('.').to_string();
    let reason = match why {
        Why::Setting => tr!(lang, low_power_on),
        Why::Battery => tr!(lang, low_power_on_battery),
    };
    let does = match (lowpower::interval(configured, true, recording), configured) {
        _ if recording => tr!(lang, low_power_recording).to_string(),
        (None, _) => tr!(lang, low_power_paused).to_string(),
        (Some(d), Some(c)) if d != c => tr!(lang, low_power_every_instead, seconds = secs(d), set = secs(c)),
        (Some(d), _) => tr!(lang, low_power_every, seconds = secs(d)),
    };
    format!("{reason}\n{does}")
}

/// The process count in the status bar: "1 process", "N processes"; the dash without a reading
/// ("— processes", as before). Exactly one is singular (#322).
fn process_count_text(lang: Lang, n: Option<usize>) -> String {
    match n {
        Some(n) => tr!(lang, processes, n = n as u64),
        None => tr!(lang, processes_unknown).to_string(),
    }
}

/// The width at which the text `about_privacy` wraps in the More menu.
const ABOUT_PRIVACY_WIDTH: f32 = 260.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::flat_icons::painted_bounds;

    #[test]
    fn the_tooltip_says_why_and_what() {
        let t = low_power_tip(Lang::En, Why::Battery, Some(Duration::from_millis(500)), false);
        assert!(t.contains("battery") && t.contains("every 1 s instead of 0.5 s") && t.contains("no glide"), "{t}");
        let t = low_power_tip(Lang::En, Why::Setting, Some(Duration::from_secs(2)), false);
        assert!(!t.contains("battery") && t.contains("every 2 s") && !t.contains("instead"), "{t}");
        assert!(low_power_tip(Lang::En, Why::Setting, Some(Duration::from_millis(500)), true).contains("set rate while recording"));
        assert!(low_power_tip(Lang::En, Why::Setting, None, false).contains("paused"));
    }

    /// Rules 44 and 258: a faint readout says why on hover, a current one has nothing to say.
    #[test]
    fn a_readout_that_is_not_of_now_says_so() {
        for (lang, old) in [(Lang::En, "Last reading, 12 s ago."), (Lang::De, "Letzter Messwert, vor 12 s.")] {
            assert_eq!(readout_hint(lang, false, Age::Now), None);
            assert_eq!(readout_hint(lang, true, Age::Now).as_deref(), Some(tr!(lang, header_gpu_held)));
            for held in [false, true] {
                assert_eq!(readout_hint(lang, held, Age::Old(12)).as_deref(), Some(old));
            }
            assert_eq!(readout_hint(lang, false, Age::Gone(30)), None, "a dash needs no age");
        }
    }

    /// The More menu's last line (#334) does not claim "no network access": TMOP does make some requests.
    #[test]
    fn about_line_does_not_claim_no_network() {
        let line = tr!(Lang::En, about_privacy);
        assert!(!line.to_lowercase().contains("no network"));
        assert!(line.ends_with("TMOP sends data to a model only when you switch on the assistant and press Send (or Test)."));
    }

    /// The status bar's process count (#322): "1 process", "0 processes", "2 processes", a dash without a reading.
    #[test]
    fn process_count_words() {
        assert_eq!(process_count_text(Lang::En, Some(0)), "0 processes");
        assert_eq!(process_count_text(Lang::En, Some(1)), "1 process");
        assert_eq!(process_count_text(Lang::En, Some(2)), "2 processes");
        assert_eq!(process_count_text(Lang::En, Some(312)), "312 processes");
        assert_eq!(process_count_text(Lang::En, None), format!("{NONE_TEXT} processes"));
    }

    /// The squeezed sidebar entry (a short window: `RAIL_MIN_STEP` less the gap), with either set of icons:
    /// the lowest point of every icon is above the top of the label under it, for every page and the
    /// gear and the popout. (#280: they used to touch it.)
    #[test]
    fn icon_clears_the_label_in_a_short_window() {
        assert_eq!(RAIL_MIN_STEP - RAIL_GAP, 36.0);
        for height in [36.0, 39.9, 40.0, 43.9, 44.0, 46.0] {
        let entry = Rect::from_min_size(pos2(12., 40.), vec2(RAIL_ITEM.0, height));
        let mut items: Vec<(Icon, &str)> = Page::NAV.iter().map(|p| (p.icon(), p.rail_label(Lang::En))).collect();
        items.extend([(Icon::Gear, "Settings"), (Icon::Popout, "Popout")]);
        for (icon, label) in &items {
            let icon = *icon;
            for (active, flat) in [(false, true), (true, true), (false, false), (true, false)] {
                let (_, label_rect) = painted_bounds(|p| rail_art(flat, p, entry, icon, label, active, Color32::WHITE, Color32::WHITE));
                let glyph = rail_glyph(entry);
                let (b, _) = painted_bounds(|p| {
                    if flat {
                        super::super::flat_icons::draw(p, glyph, icon, Color32::WHITE);
                    } else {
                        super::super::cut_icons::draw(p, glyph, icon, Color32::WHITE, Color32::WHITE);
                    }
                });
                let b = b.unwrap();
                assert!(glyph.contains_rect(b.shrink(1.0)), "{label}: icon leaves its box {b:?} / {glyph:?}");
                // Half a pixel of the tessellator's feathering is not ink.
                assert!(b.bottom() - 0.5 <= label_rect.top(), "{label} at {height} px: the icon reaches y {} but the label starts at y {}", b.bottom(), label_rect.top());
            }
        }
        }
    }

    /// Rule 229: the short names of every language and every system fit the sidebar entry, also in the heavier type of the
    /// page shown.
    #[test]
    fn rail_labels_fit_in_every_language() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        let mut wide = Vec::new();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            for lang in Lang::ALL {
                let labels = [
                    tr!(lang, rail_kernel_modules),
                    tr!(lang, rail_kernel_extensions),
                    tr!(lang, rail_drivers),
                    tr!(lang, rail_popout),
                ];
                for label in Page::NAV.into_iter().chain([Page::Findings, Page::Settings]).map(|p| p.rail_label(lang)).chain(labels) {
                    let w = [theme::ui(10.0), theme::semibold(10.0)].map(|f| widgets::tracked_width(ui.painter(), label, f, 0.04)).into_iter().fold(0.0, f32::max);
                    assert!(w > 5.0, "{label:?} was measured");
                    if w > RAIL_ITEM.0 {
                        wide.push(format!("{label}: {w}"));
                    }
                }
            }
        })
        .drop_without_applying_deltas();
        assert_eq!(wide, Vec::<String>::new());
    }

    /// Rule 228 for Chinese: the pages are laid out and tested for English and German, so a text that is not wider than the wider
    /// of the two, or by no more than a character, has room; the others are written down here, when they were looked at. A Chinese character is as wide as the type is high in every font for it, so none is needed here.
    #[test]
    fn no_chinese_text_is_wider_than_the_others() {
        use crate::i18n::{Catalog, TABLE};
        const SEEN: &[&str] = &[
            // Lists and fields with room for them: 200 points wide in the settings, 420 in the Docker dialog, and a column of 100.
            "language_system", "palette_of_system", "docker_ports_hint", "docker_col_age",
            // Messages and sentences, which wrap or have the page's width.
            "alert_above", "root_ended", "root_priority", "root_signal", "del_holds", "cand_same_content",
            // Labels above or below a value, with a longer one in the same place.
            "swap", "bench_short_cpu_multi", "info_os_build",
        ];
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        let read = |lang: Lang| Catalog::read(lang.file().unwrap(), TABLE, lang.forms());
        let (de, zh) = (read(Lang::De), read(Lang::ZhCn));
        let mut wide = Vec::new();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = theme::ui(10.0);
            let width = |text: &str| -> f32 {
                let line = |l: &str| l.chars().map(|c| if matches!(c, '\u{3000}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}') { 10.0 } else { ui.fonts_mut(|f| f.glyph_width(&font, c)) }).sum::<f32>();
                text.split('\n').map(line).fold(0.0, f32::max)
            };
            for (i, e) in TABLE.iter().enumerate() {
                let known = e.english.iter().copied().chain(de.forms_of(i).unwrap_or_default().iter().map(String::as_str)).map(width).fold(0.0, f32::max);
                let most = zh.forms_of(i).unwrap_or_default().iter().map(|t| width(t)).fold(0.0, f32::max);
                if most > known + 10.5 && !SEEN.contains(&e.key) {
                    wide.push(format!("{}: {most:.0} instead of {known:.0}: {}", e.key, zh.forms_of(i).unwrap()[0]));
                }
            }
        })
        .drop_without_applying_deltas();
        assert!(wide.is_empty(), "{} texts:\n{}", wide.len(), wide.join("\n"));
    }

    #[test]
    fn rail_shows_whole_entries_only() {
        assert!(rail_entry_visible(100.0, 136.0, 100.0, 400.0));
        assert!(rail_entry_visible(364.0, 400.0, 100.0, 400.0));
        // Cut by the bottom or the top edge: left out, so no icon shows without its label.
        assert!(!rail_entry_visible(380.0, 416.0, 100.0, 400.0));
        assert!(!rail_entry_visible(90.0, 126.0, 100.0, 400.0));
    }

    #[test]
    fn machine_line_skips_empty_parts() {
        assert_eq!(join_machine(Some("PC-1".into()), Some("alex".into())), "PC-1 \u{b7} alex");
        assert_eq!(join_machine(Some("PC-1".into()), None), "PC-1");
        assert_eq!(join_machine(None, Some("alex".into())), "alex");
        assert_eq!(join_machine(None, None), "");
    }
}
