//! Settings page: a section list at the left and one column of section cards, each a stack of
//! rows (label at the left, control at the right) separated by hairlines.

use crate::history::store::{NotWritten, Problem};
use super::kit::{file_dialog, FileDialog};
use super::theme::{self, MetricColors, Palette, Role, CORE_ROLES, METRICS, MIN_CONTRAST, ROLES};
use super::widgets::{self, Button, ButtonSize, Icon};
use super::{App, FrameData, Page};
use crate::fonts;
use crate::i18n::{self, Lang};
use crate::palette::{self, PaletteCatalog, PaletteFile, SYSTEM};
use crate::platform::transparency::{Blocked, Note};
use crate::platform::{Caps, Os};
use crate::settings::{self, Settings, UpdateSpeed};
use crate::skin;
use crate::tr;
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, Layout, Rect, RichText, Sense, Stroke};
use super::widgets::ScrollArea029 as _;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// Palette edits are written to disk this long after the last change.
const AUTOSAVE_DELAY: Duration = Duration::from_millis(800);

/// Width of the palette picker with its frame and arrow.
const PICKER_W: f32 = 216.0;

/// Width of the section list, and the sections it lists (in page order).
const NAV_W: f32 = 180.0;
/// While the background is see-through (#365), how far the list's ground reaches beside and above it.
const NAV_PAD: f32 = 6.0;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Appearance,
    Graphs,
    General,
    Alerts,
    Window,
    Other,
    /// Only where the system has one (see [`shown_sections`]).
    Tray,
    /// Only on Windows.
    TaskManager,
    /// The history on disk (#338).
    History,
    /// Parts of TMOP that are off until someone wants them.
    Modules,
    /// The model TMOP may ask (#342).
    Assistant,
    Files,
    About,
}

const SECTIONS: [Section; 13] = [Section::Appearance, Section::Graphs, Section::General, Section::Alerts, Section::Window, Section::Other, Section::Tray, Section::TaskManager, Section::History, Section::Modules, Section::Assistant, Section::Files, Section::About];

impl Section {
    /// Its name in `--settings-section=`, whatever the language.
    fn name(self) -> &'static str {
        match self {
            Section::Appearance => "Appearance",
            Section::Graphs => "Graphs",
            Section::General => "General",
            Section::Alerts => "Alerts",
            Section::Window => "Window management",
            Section::Other => "Other options",
            Section::Tray => "Notification area",
            Section::TaskManager => "Task Manager",
            Section::History => "History",
            Section::Modules => "Modules",
            Section::Assistant => "Assistant",
            Section::Files => "Skins and files",
            Section::About => "About",
        }
    }

    /// What the list and the card show.
    fn title(self, lang: Lang) -> &'static str {
        match self {
            Section::Appearance => tr!(lang, section_appearance),
            Section::Graphs => tr!(lang, section_graphs),
            Section::General => tr!(lang, section_general),
            Section::Alerts => tr!(lang, section_alerts),
            Section::Window => tr!(lang, section_window),
            Section::Other => tr!(lang, section_other),
            Section::Tray => tr!(lang, section_tray),
            Section::TaskManager => tr!(lang, section_task_manager),
            Section::History => tr!(lang, section_history),
            Section::Modules => tr!(lang, section_modules),
            Section::Assistant => tr!(lang, section_assistant),
            Section::Files => tr!(lang, section_files),
            Section::About => tr!(lang, section_about),
        }
    }

    /// Its place among the sections `caps` shows.
    pub(super) fn place(self, caps: &Caps) -> Option<usize> {
        shown_sections(caps).iter().position(|s| *s == self)
    }
}

/// [`SECTIONS`] this OS shows. A hidden section's settings keep their values in the file.
fn shown_sections(caps: &Caps) -> Vec<Section> {
    SECTIONS.into_iter().filter(|s| (*s != Section::TaskManager || caps.taskmgr_replace) && (*s != Section::Tray || caps.tray) && (*s != Section::Modules || caps.games)).collect()
}

/// The choices of `general.highlightSeconds` (Settings → General → Highlight duration).
const HIGHLIGHT_SECS: [u32; 3] = [1, 2, 5];

/// The accent swatches after "Palette default": (name, `appearance.accent`).
fn accents(lang: Lang) -> [(&'static str, &'static str); 4] {
    [(tr!(lang, accent_teal), "#5EEAD4"), (tr!(lang, accent_indigo), "#8B9CFF"), (tr!(lang, accent_pink), "#FFB4C8"), (tr!(lang, accent_amber), "#F5B86B")]
}

/// The name of a colour role in the palette editor.
fn role_label(lang: Lang, role: Role) -> &'static str {
    match role {
        Role::Chrome => tr!(lang, role_chrome),
        Role::Body => tr!(lang, role_body),
        Role::Sidebar => tr!(lang, role_sidebar),
        Role::SidebarRule => tr!(lang, role_sidebar_rule),
        Role::Card => tr!(lang, role_card),
        Role::CardStroke => tr!(lang, role_card_stroke),
        Role::Panel => tr!(lang, role_panel),
        Role::PanelStroke => tr!(lang, role_panel_stroke),
        Role::Hover => tr!(lang, role_hover),
        Role::Selection => tr!(lang, role_selection),
        Role::Accent => tr!(lang, role_accent),
        Role::Text => tr!(lang, role_text),
        Role::TextDim => tr!(lang, role_text_dim),
        Role::TextFaint => tr!(lang, role_text_faint),
        Role::Grid => tr!(lang, role_grid),
        Role::LedBg => tr!(lang, role_led_bg),
        Role::LedDim => tr!(lang, role_led_dim),
        Role::LedLit => tr!(lang, role_led_lit),
        Role::Ok => tr!(lang, role_ok),
        Role::Warn => tr!(lang, role_warn),
        Role::Control => tr!(lang, role_control),
        Role::ControlStroke => tr!(lang, role_control_stroke),
    }
}

/// Palette controls and editor state (Settings → Appearance).
#[derive(Default)]
pub struct PaletteUi {
    /// The custom palette open in the editor, and its colours as its file had them when the
    /// editor opened ("Revert to file on disk").
    editing: Option<(String, Palette)>,
    /// Show all 22 roles, not only the core ones.
    advanced: bool,
    /// The name being typed for Rename.
    rename: Option<String>,
    confirm_delete: bool,
    /// When the unsaved edits are written.
    save_due: Option<Instant>,
    /// An open import (`None`) or export (`Some(palette id)`) dialog.
    dialog: Option<(Option<String>, Receiver<Option<PathBuf>>)>,
    /// The last duplicate/rename/delete/import/export problem, shown under the buttons.
    message: Option<String>,
    /// HWND of the main window, the owner of the import/export dialogs (0 for none).
    owner: isize,
}

impl PaletteUi {
    pub fn new(owner: isize) -> Self {
        Self { owner, ..Default::default() }
    }

    /// After a rescan of the palette folder: keeps the editor open only if its palette is
    /// still a custom one, and drops a pending rename or delete. Save edits before rescanning.
    fn rescanned(&mut self, pals: &PaletteCatalog) {
        if self.editing.as_ref().is_some_and(|(id, _)| pals.get(id).is_none_or(|p| p.is_built_in())) {
            self.editing = None;
        }
        self.rename = None;
        self.confirm_delete = false;
    }

    fn open_editor(&mut self, p: &PaletteFile) {
        let on_disk = match &p.source {
            palette::PaletteSource::File(path) => PaletteFile::load(path).map(|f| f.palette).unwrap_or(p.palette),
            palette::PaletteSource::BuiltIn => p.palette,
        };
        self.editing = Some((p.id.clone(), on_disk));
    }

    /// Writes pending edits when they are due (or at once with `now`). Returns an error line.
    fn flush(&mut self, lang: Lang, pals: &PaletteCatalog, now: bool) -> Option<String> {
        let due = self.save_due?;
        if !now && Instant::now() < due {
            return None;
        }
        self.save_due = None;
        let p = pals.get(&self.editing.as_ref()?.0)?;
        p.save().err().map(|e| tr!(lang, palette_save_failed, name = p.name.as_str(), error = e.to_string()))
    }

    /// The theme changed (Theme combo, or the header's light/dark button): saves the edits, closes
    /// the editor and drops a pending rename or delete, which belonged to the old palette.
    pub fn note_theme_change(&mut self, lang: Lang, pals: &PaletteCatalog) {
        self.message = self.close_editor(lang, pals);
        self.rename = None;
        self.confirm_delete = false;
    }

    /// Saves pending edits and closes the editor.
    fn close_editor(&mut self, lang: Lang, pals: &PaletteCatalog) -> Option<String> {
        let err = self.flush(lang, pals, true);
        self.editing = None;
        err
    }
}

/// Installed font families for the Display font picker, listed on a worker thread the first
/// time the Settings page is shown (enumerating every installed font takes a while).
#[derive(Default)]
pub struct FontList {
    families: Option<Vec<String>>,
    pending: Option<Receiver<Vec<String>>>,
}

impl FontList {
    /// The installed families, or `None` while they are being listed (the first call starts that).
    fn get(&mut self, ctx: &egui::Context) -> Option<&[String]> {
        if self.families.is_none() {
            match &self.pending {
                None => {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(fonts::installed());
                        ctx.request_repaint();
                    });
                    self.pending = Some(rx);
                }
                Some(rx) => match rx.try_recv() {
                    Ok(list) => self.families = Some(list),
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Disconnected) => self.families = Some(Vec::new()),
                },
            }
        }
        self.families.as_deref()
    }
}

/// The Display font picker's text for `saved`; `missing` when it fell back to the default.
fn font_label(lang: Lang, saved: &str, missing: bool) -> String {
    if fonts::is_built_in(saved) {
        tr!(lang, display_font_default, name = fonts::BUILT_IN_FAMILY)
    } else if fonts::is_classic(saved) {
        tr!(lang, display_font_built_in, name = fonts::CLASSIC_FAMILY)
    } else if missing {
        tr!(lang, not_installed, name = saved)
    } else {
        saved.into()
    }
}

/// What a button of [`Lang::ways_out`] needs beside its text: the icon, the margins and the gap to the next one.
const WAY_OUT_FRAME: f32 = 60.0;

/// The language (#398): that of the system, then each one by its own name. A saved value without a language here shows the
/// one in use (English) and is kept until something is picked, and so does one `no_font` can show. Returns whether it changed.
fn language_row(ui: &mut egui::Ui, pal: &Palette, lang: Lang, system: Lang, no_font: bool, a: &mut settings::Appearance) -> bool {
    let of_system = tr!(lang, language_system, name = system.name());
    let from_system = a.language == i18n::SYSTEM;
    let current = if from_system { of_system.as_str() } else { lang.listed() };
    let mut changed = false;
    let hint = if no_font { tr!(lang, language_no_font) } else { tr!(lang, language_hint) };
    row_hint(ui, pal, tr!(lang, language), hint, |ui| {
        egui::ComboBox::from_id_salt("language").width(200.0).selected_text(theme::button_text(current)).show_ui(ui, |ui| {
            let choices = std::iter::once((i18n::SYSTEM, of_system.as_str(), from_system)).chain(Lang::ALL.map(|l| (l.id(), l.listed(), !from_system && l == lang)));
            for (id, name, selected) in choices {
                if ui.selectable_label(selected, theme::button_text(name)).clicked() && a.language != id {
                    a.language = id.to_string();
                    changed = true;
                }
            }
        });
    });
    changed
}

/// The Display font picker: Inter (the default) and Michroma first, then the installed `families` (`None` while they are
/// being listed). `missing`: the saved font isn't installed and the default is used instead.
/// Returns whether settings changed.
fn display_font_row(ui: &mut egui::Ui, pal: &Palette, lang: Lang, a: &mut settings::Appearance, families: Option<&[String]>, missing: bool) -> bool {
    let mut changed = false;
    row_hint(ui, pal, tr!(lang, display_font), tr!(lang, display_font_hint), |ui| {
        egui::ComboBox::from_id_salt("display-font").width(200.0).selected_text(theme::button_text(font_label(lang, &a.display_font, missing))).show_ui(ui, |ui| {
            let built_in = fonts::is_built_in(&a.display_font);
            if ui.selectable_label(built_in, theme::button_text(font_label(lang, fonts::BUILT_IN, false))).clicked() && !built_in {
                a.display_font = fonts::BUILT_IN.into();
                changed = true;
            }
            let classic = fonts::is_classic(&a.display_font);
            if ui.selectable_label(classic, theme::button_text(font_label(lang, fonts::CLASSIC, false))).clicked() && !classic {
                a.display_font = fonts::CLASSIC.into();
                changed = true;
            }
            match families {
                Some(list) => {
                    // Fonts load by name ignoring case, so a saved "arial" is the listed "Arial".
                    let current = a.display_font.to_lowercase();
                    for f in list {
                        let selected = f.to_lowercase() == current;
                        if ui.selectable_label(selected, theme::button_text(f)).clicked() && !selected {
                            a.display_font = f.clone();
                            changed = true;
                        }
                    }
                }
                None => {
                    ui.label(RichText::new(tr!(lang, display_font_listing)).font(theme::ui(12.0)).color(pal.text_faint));
                }
            }
        });
    });
    changed
}

/// One colour role: label, colour button, hex field and a contrast warning.
fn color_row(ui: &mut egui::Ui, pal: &Palette, lang: Lang, p: &mut Palette, r: Role) -> bool {
    let warning = p.worst_contrast(r.key()).filter(|c| *c < MIN_CONTRAST);
    let mut changed = false;
    row(ui, pal, role_label(lang, r), |ui| {
        let c = p.role_mut(r.key()).expect("palette role");
        if let Some(w) = warning {
            let hint = tr!(lang, palette_low_contrast, ratio = MIN_CONTRAST.to_string());
            ui.label(RichText::new(format!("{w:.1}:1")).font(theme::ui(12.0)).color(pal.warn)).on_hover_text(&hint);
            let (sign, resp) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            widgets::draw_icon(ui.painter(), sign, Icon::Warning, pal.warn);
            resp.on_hover_text(hint);
        }
        changed = widgets::color_edit(ui, pal, r.key(), c, tr!(lang, color_hex_hint));
    });
    changed
}

/// The name of a metric in [`METRICS`].
fn metric_label(lang: Lang, key: &'static str) -> &'static str {
    match key {
        "cpu" => "CPU",
        "disk" => tr!(lang, device_disk),
        "memory" => tr!(lang, device_memory),
        "network" => tr!(lang, device_network),
        "gpu" => "GPU",
        "thermal" => tr!(lang, metric_thermals),
        "clock" => tr!(lang, metric_clock),
        "power" => tr!(lang, metric_power),
        "kernel" => tr!(lang, metric_kernel),
        "docker" => "Docker",
        other => other,
    }
}

/// One row per metric (Settings → Graphs): its colour and a reset to the built-in one. While
/// Color Keyed Graphs is off the overrides aren't used, so the rows are shown dimmed (still
/// editable). `shown`: the colours in use, the theme's included. Returns whether settings changed.
fn metric_color_rows(ui: &mut egui::Ui, pal: &Palette, lang: Lang, g: &mut settings::Graphs, shown: MetricColors) -> bool {
    let mut changed = false;
    ui.scope(|ui| {
        if !g.color_keyed {
            ui.multiply_opacity(0.45);
        }
        for key in METRICS {
            let mut c = shown.get(key);
            row(ui, pal, metric_label(lang, key), |ui| {
                let reset = ui.add_enabled_ui(g.metric_colors.contains_key(key), |ui| Button::new(tr!(lang, reset)).size(ButtonSize::Small).icon(Icon::Refresh).show(ui, pal).on_hover_text(tr!(lang, metric_reset_hint)).clicked()).inner;
                if reset {
                    g.metric_colors.remove(key);
                    changed = true;
                }
                if widgets::color_edit(ui, pal, ("metric", key), &mut c, tr!(lang, color_hex_hint)) {
                    g.metric_colors.insert(key.into(), theme::to_skin(c).to_string());
                    changed = true;
                }
            });
        }
        let text = if g.color_keyed {
            tr!(lang, metric_colors_hint)
        } else {
            tr!(lang, metric_colors_unused)
        };
        hint(ui, pal, text);
    });
    changed
}

/// A small outline button of the palette row.
fn small_button(ui: &mut egui::Ui, pal: &Palette, label: &str) -> egui::Response {
    Button::new(label).size(ButtonSize::Small).show(ui, pal)
}

/// One palette in the picker: its name, and its background with its accent and card colours. Returns whether it was picked.
fn palette_choice(ui: &mut egui::Ui, p: &PaletteFile, theme_id: &mut String) -> bool {
    ui.spacing_mut().interact_size.y = 28.0;
    let r = ui.add_sized([ui.available_width(), 28.0], egui::Button::selectable(*theme_id == p.id, theme::button_text(&p.name)).right_text(" "));
    let at = Rect::from_center_size(pos2(r.rect.right() - 24.0, r.rect.center().y), vec2(32.0, 16.0));
    let c = &p.palette;
    ui.painter().rect(at, 4.0, c.body, Stroke::new(1.0, c.control_stroke), egui::StrokeKind::Inside);
    ui.painter().circle_filled(at.center() - vec2(6.0, 0.0), 4.0, c.accent);
    ui.painter().circle(at.center() + vec2(6.0, 0.0), 4.0, c.card, Stroke::new(1.0, c.text_faint));
    let changed = r.clicked() && *theme_id != p.id;
    if changed {
        *theme_id = p.id.clone();
    }
    changed
}

/// Theme, palette and the buttons next to it, and the palette editor. `current` is the id of
/// the palette in use. Returns whether settings changed.
fn palette_controls(ui: &mut egui::Ui, pal: &Palette, lang: Lang, s: &mut Settings, pals: &mut PaletteCatalog, pui: &mut PaletteUi, current: &str) -> bool {
    let mut changed = false;
    // System / Dark / Light are the three theme ids; a palette picked below shows none of them.
    let theme_ids = [SYSTEM, "dark", "light"];
    let active = theme_ids.iter().position(|id| *id == s.appearance.theme).unwrap_or(usize::MAX);
    row(ui, pal, tr!(lang, theme), |ui| {
        if let Some(i) = widgets::segmented(ui, &[tr!(lang, theme_system), tr!(lang, theme_dark), tr!(lang, theme_light)], active, pal, false) {
            s.appearance.theme = theme_ids[i].into();
            changed = true;
        }
    });
    if changed {
        pui.note_theme_change(lang, pals);
    }
    let Some(cur) = pals.get(current).cloned() else { return changed };
    let custom = !cur.is_built_in();
    let editing = pui.editing.as_ref().is_some_and(|(id, _)| id == current);
    let mut picked = false;
    let mut buttons = |ui: &mut egui::Ui, s: &mut Settings, pals: &mut PaletteCatalog| {
        ui.add_enabled_ui(pui.dialog.is_none(), |ui| {
            if small_button(ui, pal, tr!(lang, palette_export)).on_hover_text(tr!(lang, palette_export_hint, name = cur.name.as_str(), extension = palette::EXTENSION)).clicked() {
                let file_name = format!("{}.{}", cur.id, palette::EXTENSION);
                let d = FileDialog { save: true, title: tr!(lang, palette_export_title).into(), filter: (tr!(lang, palette_file_type).into(), palette::EXTENSION.into()), file_name, owner: pui.owner };
                pui.dialog = Some((Some(cur.id.clone()), file_dialog(d)));
            }
            if small_button(ui, pal, tr!(lang, palette_import)).clicked() {
                let d = FileDialog { save: false, title: tr!(lang, palette_import_title).into(), filter: (tr!(lang, palette_file_type).into(), palette::EXTENSION.into()), file_name: String::new(), owner: pui.owner };
                pui.dialog = Some((None, file_dialog(d)));
            }
        });
        ui.add_enabled_ui(custom, |ui| {
            if small_button(ui, pal, if editing { tr!(lang, palette_edit_done) } else { tr!(lang, palette_edit) }).clicked() {
                if editing {
                    pui.message = pui.close_editor(lang, pals);
                } else {
                    pui.open_editor(&cur);
                }
            }
        })
        .response
        .on_disabled_hover_text(tr!(lang, palette_read_only));
        if small_button(ui, pal, tr!(lang, palette_duplicate)).on_hover_text(tr!(lang, palette_duplicate_hint, name = cur.name.as_str())).clicked() {
            pui.message = pui.close_editor(lang, pals);
            match pals.duplicate(current) {
                Ok(id) => {
                    s.appearance.theme = id.clone();
                    changed = true;
                    if let Some(p) = pals.get(&id) {
                        pui.open_editor(p);
                    }
                }
                Err(e) => pui.message = Some(tr!(lang, palette_duplicate_failed, error = e.to_string())),
            }
        }
    };
    let mut picker = |ui: &mut egui::Ui, s: &mut Settings, pals: &PaletteCatalog| {
        let selected = if s.appearance.theme == SYSTEM {
            tr!(lang, palette_of_system, name = cur.name.as_str())
        } else {
            match pals.get(&s.appearance.theme) {
                Some(p) => p.name.clone(),
                None => tr!(lang, not_installed, name = s.appearance.theme.as_str()),
            }
        };
        egui::ComboBox::from_id_salt("theme").width(200.0).selected_text(theme::button_text(selected)).height(520.0).show_ui(ui, |ui| {
            // Side by side, so that the list stays short: the plain ones and the user's own, and those with drawings.
            let plain: Vec<&PaletteFile> = pals.palettes.iter().filter(|p| p.is_built_in() && p.palette.decor.is_none()).collect();
            let drawings: Vec<&PaletteFile> = pals.palettes.iter().filter(|p| p.palette.decor.is_some()).collect();
            let own: Vec<&PaletteFile> = pals.palettes.iter().filter(|p| !p.is_built_in()).collect();
            ui.horizontal_top(|ui| {
                for groups in [&[(tr!(lang, palettes_plain), plain), (tr!(lang, palettes_own), own)][..], &[(tr!(lang, palettes_drawings), drawings)]] {
                    ui.vertical(|ui| {
                        ui.set_width(196.0);
                        for (title, list) in groups.iter().filter(|g| !g.1.is_empty()) {
                            ui.label(RichText::new(*title).font(theme::ui(11.0)).color(pal.text_dim));
                            for p in list {
                                picked |= palette_choice(ui, p, &mut s.appearance.theme);
                            }
                        }
                    });
                }
            });
        });
    };
    // The buttons go under the picker where one line has no room for both.
    let labels = [tr!(lang, palette_export), tr!(lang, palette_import), if editing { tr!(lang, palette_edit_done) } else { tr!(lang, palette_edit) }, tr!(lang, palette_duplicate)];
    let of = |text: &str, font| widgets::text_width(ui.painter(), text, font);
    let needed = of(tr!(lang, palette), theme::ui(13.0)) + 24.0 + PICKER_W + labels.iter().map(|l| of(l, theme::semibold(13.0)) + 28.0 + 8.0).sum::<f32>();
    if needed <= ui.available_width() {
        row(ui, pal, tr!(lang, palette), |ui| {
            // Added right to left: Export is the rightmost, the picker the leftmost.
            buttons(ui, s, pals);
            picker(ui, s, pals);
        });
    } else {
        row(ui, pal, tr!(lang, palette), |ui| picker(ui, s, pals));
        row(ui, pal, "", |ui| buttons(ui, s, pals));
    }
    if picked {
        changed = true;
        pui.note_theme_change(lang, pals);
    }
    if cur.palette.decor.is_some() {
        changed |= toggle_row_hint(ui, pal, &mut s.appearance.decorations, tr!(lang, decorations), tr!(lang, decorations_hint));
    }
    if custom && pals.get(current).is_some() {
        let mut rename_done = None;
        row(ui, pal, tr!(lang, palette_this), |ui| {
            if small_button(ui, pal, tr!(lang, delete)).clicked() {
                pui.confirm_delete = true;
                pui.rename = None;
            }
            if small_button(ui, pal, tr!(lang, palette_rename)).clicked() {
                pui.rename = Some(cur.name.clone());
                pui.confirm_delete = false;
            }
        });
        if let Some(name) = &mut pui.rename {
            row(ui, pal, tr!(lang, palette_new_name), |ui| {
                if small_button(ui, pal, tr!(lang, cancel)).clicked() {
                    rename_done = Some(false);
                }
                if small_button(ui, pal, tr!(lang, palette_rename)).clicked() {
                    rename_done = Some(true);
                }
                let resp = ui.add(widgets::text_edit(egui::TextEdit::singleline(name).desired_width(200.0 + 8.0), true));
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    rename_done = Some(true);
                }
            });
        }
        if let Some(ok) = rename_done {
            let name = pui.rename.take().unwrap_or_default();
            if ok && !name.trim().is_empty() {
                if let Err(e) = pals.rename(current, &name) {
                    pui.message = Some(tr!(lang, palette_rename_failed, error = e.to_string()));
                }
            }
        }
        if pui.confirm_delete {
            let mut answer = None;
            row(ui, pal, &tr!(lang, palette_delete_question, name = cur.name.as_str()), |ui| {
                if small_button(ui, pal, tr!(lang, cancel)).clicked() {
                    answer = Some(false);
                }
                if Button::danger(tr!(lang, delete)).size(ButtonSize::Small).show(ui, pal).clicked() {
                    answer = Some(true);
                }
            });
            if let Some(yes) = answer {
                pui.confirm_delete = false;
                if yes {
                    // Save pending edits first: if the delete fails, the palette stays and keeps them.
                    pui.message = pui.flush(lang, pals, true);
                    match pals.delete(current) {
                        Ok(()) => {
                            pui.editing = None;
                            s.appearance.theme = SYSTEM.into();
                            changed = true;
                        }
                        Err(e) => pui.message = Some(tr!(lang, palette_delete_failed, error = e.to_string())),
                    }
                }
            }
        }
    }
    if let Some(m) = &pui.message {
        ui.label(RichText::new(m).font(theme::ui(12.0)).color(pal.warn));
    }
    if editing {
        palette_editor(ui, pal, lang, pals, pui, current);
    }
    changed
}

/// The editor for custom palette `id`: core roles, optionally all roles, revert.
fn palette_editor(ui: &mut egui::Ui, pal: &Palette, lang: Lang, pals: &mut PaletteCatalog, pui: &mut PaletteUi, id: &str) {
    let Some(p) = pals.get_mut(id) else { return };
    let mut edited = false;
    ui.add_space(6.0);
    ui.label(RichText::new(tr!(lang, palette_editing, name = p.name.as_str())).font(theme::bold(13.0)).color(pal.text));
    edited |= toggle_row(ui, pal, &mut p.palette.dark, tr!(lang, palette_is_dark));
    for r in CORE_ROLES {
        if color_row(ui, pal, lang, &mut p.palette, r) {
            p.palette = p.palette.derived();
            edited = true;
        }
    }
    hint(ui, pal, tr!(lang, palette_core_hint));
    if !pui.advanced {
        // Warnings on roles the core view doesn't show (derived text or surfaces).
        let hidden: Vec<String> = p
            .palette
            .contrast_warnings()
            .into_iter()
            .filter(|(r, _)| !CORE_ROLES.contains(r))
            .map(|(k, c)| format!("{} {c:.1}:1", role_label(lang, k)))
            .collect();
        if !hidden.is_empty() {
            ui.label(RichText::new(tr!(lang, palette_low_contrast_hidden, ratio = MIN_CONTRAST.to_string(), roles = hidden.join(", "))).font(theme::ui(12.0)).color(pal.warn));
        }
    }
    toggle_row(ui, pal, &mut pui.advanced, tr!(lang, palette_advanced));
    if pui.advanced {
        for r in ROLES {
            edited |= color_row(ui, pal, lang, &mut p.palette, r);
        }
    }
    let mut revert = false;
    row(ui, pal, "", |ui| {
        revert = Button::new(tr!(lang, palette_revert)).size(ButtonSize::Small).icon(Icon::Refresh).show(ui, pal).on_hover_text(tr!(lang, palette_revert_hint)).clicked();
    });
    if revert {
        if let Some((_, original)) = pui.editing {
            p.palette = original;
            edited = true;
        }
    }
    if edited {
        pui.save_due = Some(Instant::now() + AUTOSAVE_DELAY);
    }
}

/// The accent swatches: "Palette default" (drawn with `base`, the palette's own accent) and four
/// fixed colours. Returns whether `appearance.accent` changed.
fn accent_row(ui: &mut egui::Ui, pal: &Palette, lang: Lang, a: &mut settings::Appearance, base: Color32) -> bool {
    let mut changed = false;
    row(ui, pal, tr!(lang, accent), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        // Right to left: the last swatch first.
        let swatches = std::iter::once((tr!(lang, accent_default), "", base)).chain(accents(lang).into_iter().map(|(n, hex)| (n, hex, skin::Color::parse(hex).map(theme::from_skin).unwrap_or(base))));
        for (name, hex, color) in swatches.collect::<Vec<_>>().into_iter().rev() {
            let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
            ui.painter().rect_filled(r, 6.0, color);
            let on = a.accent.trim().eq_ignore_ascii_case(hex);
            if on {
                ui.painter().rect_stroke(r.shrink(1.0), 5.0, Stroke::new(2.0_f32, pal.text), egui::StrokeKind::Outside);
            } else if resp.hovered() {
                ui.painter().rect_stroke(r.shrink(1.0), 5.0, Stroke::new(2.0_f32, pal.raise(0.4)), egui::StrokeKind::Outside);
            }
            if resp.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
                a.accent = hex.into();
                changed = true;
            }
        }
    });
    changed
}

// ---------------------------------------------------------------------------
// Rows and section cards
// ---------------------------------------------------------------------------

/// Index of the section titled `name` among the sections `caps` shows (any case, `-` for a
/// space, e.g. `graphs` or `notification-area`).
pub(super) fn section_index(name: &str, caps: &Caps) -> Option<usize> {
    let name = name.trim().replace('-', " ");
    shown_sections(caps).iter().position(|s| s.name().eq_ignore_ascii_case(&name))
}

/// Where the section list and the cards meet: the card tops of this frame and a pending jump.
#[derive(Default)]
struct Sections {
    tops: Vec<f32>,
    /// Lower edge of the last card.
    bottom: f32,
    /// Section to scroll to (set by a click in the list).
    target: Option<usize>,
}

/// A section card: its heading (11 px, uppercase, tracked, faint; none when `title` is empty)
/// and rows. Records its top for the section list and scrolls to itself when asked to.
fn section(ui: &mut egui::Ui, pal: &Palette, sections: &mut Sections, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    let index = sections.tops.len();
    let frame = widgets::stroke_outside(egui::Frame::new().fill(pal.card).stroke(Stroke::new(1.0_f32, pal.card_stroke)).corner_radius(10).inner_margin(egui::Margin { left: 22, right: 22, top: 18, bottom: 8 }));
    let out = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        if !title.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
            widgets::tracked_text(ui.painter(), r.left_top(), Align2::LEFT_TOP, &title.to_uppercase(), theme::semibold(11.0), pal.text_faint, 0.16);
            ui.add_space(8.0);
        }
        add(ui);
    });
    sections.tops.push(out.response.rect.top());
    sections.bottom = out.response.rect.bottom();
    if sections.target == Some(index) {
        sections.target = None;
        ui.scroll_to_rect(out.response.rect, Some(Align::TOP));
    }
    ui.add_space(14.0);
}

/// How to get out of a see-through window that cannot be used (#291): true for `os`, as only Windows can hand `--opaque`
/// to a running TMOP ([`opaque_start`]).
///
/// [`opaque_start`]: crate::platform::transparency::opaque_start
fn way_out(lang: Lang, os: Os) -> &'static str {
    if os == Os::Windows {
        tr!(lang, background_way_out_running)
    } else {
        tr!(lang, background_way_out_start)
    }
}

/// The text of a [`Note`] about the background; `None` for [`Note::None`].
fn note_text(lang: Lang, n: Note) -> Option<&'static str> {
    Some(match n {
        Note::None => return None,
        Note::Restart => tr!(lang, background_restart),
        Note::Failed => tr!(lang, background_failed),
        Note::Blocked(Blocked::NoCompositor) => tr!(lang, background_no_compositor),
        Note::Blocked(Blocked::NoArgbVisual) => tr!(lang, background_no_format),
        Note::Blocked(Blocked::Unsupported) => tr!(lang, background_unsupported),
        Note::Blocked(Blocked::SoftwareGl) => tr!(lang, background_software_gl),
        Note::Blocked(Blocked::CannotSave) => tr!(lang, background_cannot_save),
    })
}

/// The background opacity of the main window (#291), as [`transparency::controls`] decides:
/// on Windows the experimental switch first, with the slider only active while it is on;
/// elsewhere the slider alone; the note under it. `created`: the window was created see-through;
/// `blocked`: why it stays opaque here. Returns whether anything changed.
///
/// [`transparency::controls`]: crate::platform::transparency::controls
fn background_rows(ui: &mut egui::Ui, pal: &Palette, lang: Lang, a: &mut settings::Appearance, os: Os, created: bool, blocked: Option<Blocked>) -> bool {
    use crate::platform::transparency::{self, OPACITY_MAX, OPACITY_MIN};
    let mut changed = false;
    if transparency::controls(os, a, created, blocked).switch {
        changed |= toggle_row_hint(ui, pal, &mut a.background_transparency, tr!(lang, background_switch), &i18n::in_a_row([tr!(lang, background_switch_hint), way_out(lang, os)]));
    }
    let c = transparency::controls(os, a, created, blocked);
    let hint = note_text(lang, c.note).unwrap_or_else(|| if c.switch { "" } else { way_out(lang, os) });
    row_hint(ui, pal, tr!(lang, background_opacity), hint, |ui| {
        ui.add_sized([40.0, 20.0], egui::Label::new(RichText::new(format!("{}%", a.background_opacity)).font(theme::mono(12.0)).color(pal.text_faint)));
        ui.spacing_mut().slider_width = 180.0;
        changed |= ui.add_enabled(c.slider_enabled, egui::Slider::new(&mut a.background_opacity, OPACITY_MIN..=OPACITY_MAX).show_value(false)).changed();
    });
    if changed {
        transparency::control_changed(a);
    }
    changed
}

/// A row without a hint line.
fn row(ui: &mut egui::Ui, pal: &Palette, label: &str, controls: impl FnOnce(&mut egui::Ui)) {
    row_hint(ui, pal, label, "", controls);
}

/// A settings row: a hairline, the label (and a faint hint line under it) at the left and the
/// controls at the right. Controls are added right to left: the first one added is the rightmost.
pub(super) fn row_hint(ui: &mut egui::Ui, pal: &Palette, label: &str, hint: &str, controls: impl FnOnce(&mut egui::Ui)) {
    let w = ui.available_width();
    let text_w = if hint.is_empty() { w } else { (w * 0.62).clamp(160.0, 560.0) };
    let label_g = ui.painter().layout(label.to_string(), theme::ui(13.0), pal.text, text_w);
    let hint_g = (!hint.is_empty()).then(|| ui.painter().layout(hint.to_string(), theme::ui(12.0), pal.text_faint, text_w));
    let text_h = label_g.size().y + hint_g.as_ref().map(|g| 3.0 + g.size().y).unwrap_or(0.0);
    let content_h = text_h.max(32.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, content_h + 20.0), Sense::hover());
    let p = ui.painter().clone();
    p.line_segment([rect.left_top() + vec2(0.0, 0.5), rect.right_top() + vec2(0.0, 0.5)], Stroke::new(1.0_f32, pal.row_rule()));
    let y = rect.top() + 10.0 + (content_h - text_h) / 2.0;
    let label_h = label_g.size().y;
    p.galley(pos2(rect.left(), y), label_g, pal.text);
    if let Some(g) = hint_g {
        p.galley(pos2(rect.left(), y + label_h + 3.0), g, pal.text_faint);
    }
    let area = Rect::from_min_max(pos2(rect.left(), rect.top() + 10.0), pos2(rect.right(), rect.bottom() - 10.0));
    // A child of its own: the row has been allocated above, the controls must not allocate it again.
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(Layout::right_to_left(Align::Center)));
    child.spacing_mut().item_spacing.x = 8.0;
    controls(&mut child);
}

/// The Alerts card: a switch, a limit and a time per alert. The temperature alert is left out
/// where TMOP has no temperature source. Returns whether anything changed.
fn alerts_rows(ui: &mut egui::Ui, pal: &Palette, lang: Lang, a: &mut settings::Alerts, thermal: bool, fahrenheit: bool, paused: bool) -> bool {
    let mut changed = false;
    hint(ui, pal, tr!(lang, alerts_hint));
    if paused {
        hint(ui, pal, tr!(lang, alerts_paused));
    }
    let limit_row = |ui: &mut egui::Ui, label: &str, enabled: &mut bool, above: &mut u32, seconds: &mut u32| {
        let mut changed = false;
        row(ui, pal, label, |ui| {
            changed |= widgets::toggle(ui, enabled, pal).changed();
            changed |= ui.add(egui::DragValue::new(seconds).range(1..=3600).prefix(format!("{} ", tr!(lang, alert_for))).suffix(" s")).changed();
            changed |= ui.add(egui::DragValue::new(above).range(1..=100).suffix(" %")).changed();
        });
        changed
    };
    changed |= limit_row(ui, tr!(lang, alert_cpu_above), &mut a.cpu_enabled, &mut a.cpu_above, &mut a.cpu_seconds);
    changed |= limit_row(ui, tr!(lang, alert_memory_above), &mut a.memory_enabled, &mut a.memory_above, &mut a.memory_seconds);
    if thermal {
        row(ui, pal, tr!(lang, alert_temperature_above), |ui| {
            changed |= widgets::toggle(ui, &mut a.temperature_enabled, pal).changed();
            changed |= ui.add(egui::DragValue::new(&mut a.temperature_seconds).range(1..=3600).prefix(format!("{} ", tr!(lang, alert_for))).suffix(" s")).changed();
            // Stored in °C; shown in the temperature unit.
            if fahrenheit {
                let mut f = (a.temperature_above_c * 9.0 / 5.0 + 32.0).round();
                if ui.add(egui::DragValue::new(&mut f).range(86.0..=302.0).max_decimals(0).suffix(" \u{b0}F")).changed() {
                    a.temperature_above_c = (f - 32.0) * 5.0 / 9.0;
                    changed = true;
                }
            } else {
                let mut c = a.temperature_above_c.round();
                if ui.add(egui::DragValue::new(&mut c).range(30.0..=150.0).max_decimals(0).suffix(" \u{b0}C")).changed() {
                    a.temperature_above_c = c;
                    changed = true;
                }
            }
        });
    }
    if let Some(e) = crate::alerts::failure() {
        hint(ui, pal, &tr!(lang, alerts_failed, error = e.to_string()));
    }
    changed
}

/// The choices of `history.keepDays`.
const HISTORY_DAYS: [u32; 6] = [1, 3, 7, 14, 30, 90];

/// What the History card asks the App to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HistoryActions {
    /// A setting changed (save the settings).
    changed: bool,
    /// The switch was flipped by the user: on (`Some(true)`) or off.
    switched: Option<bool>,
    /// Delete history was confirmed.
    delete: bool,
}

/// The History card (#338): the switch, the days to keep, what it takes on disk and where, and
/// "Delete history" with a confirm step.
fn history_rows(ui: &mut egui::Ui, pal: &Palette, lang: Lang, h: &mut settings::History, status: &crate::history::Status) -> HistoryActions {
    let mut out = HistoryActions::default();
    let hint = tr!(lang, history_hint);
    if toggle_row_hint(ui, pal, &mut h.enabled, tr!(lang, history_keep), hint) {
        out.changed = true;
        out.switched = Some(h.enabled);
    }
    row(ui, pal, tr!(lang, history_days), |ui| {
        // The days in use, which a file edited by hand can differ from.
        let kept = crate::history::Config::from_settings(h).keep_days;
        egui::ComboBox::from_id_salt("history-days").width(200.0).selected_text(theme::button_text(days_label(lang, kept))).show_ui(ui, |ui| {
            for d in HISTORY_DAYS {
                if ui.selectable_label(kept == d, theme::button_text(days_label(lang, d))).clicked() && h.keep_days != d {
                    h.keep_days = d;
                    out.changed = true;
                }
            }
        });
    });
    let confirm_id = egui::Id::unique("history-delete-confirm");
    let confirming = ui.data_mut(|d| d.get_temp::<bool>(confirm_id)).unwrap_or(false);
    row(ui, pal, &history_line(lang, status), |ui| {
        if !confirming && Button::new(tr!(lang, history_delete)).size(ButtonSize::Medium).show(ui, pal).clicked() {
            ui.data_mut(|d| d.insert_temp(confirm_id, true));
        }
    });
    if confirming {
        let mut answer = None;
        row(ui, pal, tr!(lang, history_delete_question), |ui| {
            if small_button(ui, pal, tr!(lang, cancel)).clicked() {
                answer = Some(false);
            }
            if Button::danger(tr!(lang, delete)).size(ButtonSize::Small).show(ui, pal).clicked() {
                answer = Some(true);
            }
        });
        if let Some(yes) = answer {
            ui.data_mut(|d| d.insert_temp(confirm_id, false));
            out.delete = yes;
        }
    }
    ui.add_space(6.0);
    note(ui, pal, &tr!(lang, history_folder, path = status.dir.display().to_string()));
    ui.add_space(8.0);
    out
}

/// The History card on `history`: draws it and does what was clicked. Returns whether a setting
/// changed.
fn history_card(ui: &mut egui::Ui, pal: &Palette, lang: Lang, h: &mut settings::History, history: &crate::history::Handle) -> bool {
    let a = history_rows(ui, pal, lang, h, &history.status());
    if let Some(on) = a.switched {
        history.user_switched(on);
    }
    if a.delete {
        history.delete();
    }
    a.changed
}

/// The switch for the list of clean-up candidates (#341). Returns whether it was flipped.
fn candidates_row(ui: &mut egui::Ui, pal: &Palette, lang: Lang, c: &mut settings::Candidates) -> bool {
    toggle_row_hint(ui, pal, &mut c.keep_list, tr!(lang, keep_list), tr!(lang, keep_list_hint))
}

/// "1 day", "14 days".
fn days_label(lang: Lang, d: u32) -> String {
    tr!(lang, days, n = u64::from(d))
}

/// Why no line is written.
fn not_written_text(lang: Lang, why: &NotWritten) -> String {
    match why {
        NotWritten::NoThread => tr!(lang, history_no_thread).into(),
        NotWritten::Full => tr!(lang, history_full).into(),
        NotWritten::System(e) => e.clone(),
    }
}

/// What went wrong beside the writing.
fn problem_text(lang: Lang, problem: &Problem) -> String {
    match problem {
        Problem::OnNotSaved(e) => tr!(lang, history_on_not_saved, error = e.as_str()),
        Problem::OffNotSaved(e) => tr!(lang, history_off_not_saved, error = e.as_str()),
        Problem::NotEmptied(e) => tr!(lang, history_not_emptied, error = e.as_str()),
        Problem::NotDeleted { file, error } => tr!(lang, history_not_deleted, file = file.as_str(), error = error.as_str()),
    }
}

/// The line beside "Delete history": the size on disk, who writes, and what went wrong.
fn history_line(lang: Lang, status: &crate::history::Status) -> String {
    use crate::history::store::Writing;
    let size = crate::process::format_bytes(status.bytes as f64);
    let line = match &status.writing {
        Writing::Starting | Writing::Writing if status.size_limited => tr!(lang, history_disk_limited, size = size.to_string()),
        Writing::Starting | Writing::Writing => tr!(lang, history_disk, size = size.to_string()),
        Writing::Off => tr!(lang, history_disk_off, size = size.to_string()),
        Writing::OtherTmop => tr!(lang, history_disk_other, size = size.to_string()),
        Writing::Failed(e) => tr!(lang, history_disk_failed, size = size.to_string(), error = not_written_text(lang, e)),
    };
    match &status.problem {
        Some(p) => format!("{line} \u{b7} {}", problem_text(lang, p)),
        None => line,
    }
}

/// A row with an on/off switch at the right.
pub(super) fn toggle_row(ui: &mut egui::Ui, pal: &Palette, on: &mut bool, label: &str) -> bool {
    toggle_row_hint(ui, pal, on, label, "")
}

/// [`toggle_row`] with a hint line under the label.
pub(super) fn toggle_row_hint(ui: &mut egui::Ui, pal: &Palette, on: &mut bool, label: &str, hint: &str) -> bool {
    let mut changed = false;
    row_hint(ui, pal, label, hint, |ui| changed = widgets::toggle(ui, on, pal).changed());
    changed
}

/// What the update speeds are called.
fn speed_label(lang: Lang, speed: UpdateSpeed) -> &'static str {
    match speed {
        UpdateSpeed::Fast => tr!(lang, speed_fast),
        UpdateSpeed::High => tr!(lang, speed_high),
        UpdateSpeed::Normal => tr!(lang, speed_normal),
        UpdateSpeed::Slow => tr!(lang, speed_slow),
        UpdateSpeed::Paused => tr!(lang, speed_paused),
    }
}

/// The project's pages, opened only when a link is clicked.
const REPO_URL: &str = "https://github.com/tekikaito/tmop";
const ISSUES_URL: &str = "https://github.com/tekikaito/tmop/issues/new/choose";

/// The release page of `version`.
fn release_notes_url(version: &str) -> String {
    format!("{REPO_URL}/releases/tag/v{version}")
}

/// The About links: plain links that open in the browser when clicked and do nothing else.
fn about_links(ui: &mut egui::Ui, pal: &Palette, lang: Lang) {
    let links = [(tr!(lang, about_project), REPO_URL.to_string()), (tr!(lang, about_report), ISSUES_URL.to_string()), (tr!(lang, about_release_notes), release_notes_url(env!("CARGO_PKG_VERSION"))), (tr!(lang, about_star), REPO_URL.to_string())];
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(18.0, 6.0);
        // A link that has no room goes to the next line as a whole.
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        for (label, url) in links {
            let link = egui::Link::new(RichText::new(label).font(theme::ui(13.0)).color(pal.accent));
            if ui.add(link).on_hover_text(&url).clicked() {
                crate::platform::outside::browse(ui.ctx(), &url);
            }
        }
    });
    ui.add_space(8.0);
}

/// A faint explanation under a group of rows.
pub(super) fn hint(ui: &mut egui::Ui, pal: &Palette, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).font(theme::ui(12.0)).color(pal.text_faint));
    ui.add_space(6.0);
}

/// A mono hint line (paths, counts).
pub(super) fn note(ui: &mut egui::Ui, pal: &Palette, text: &str) {
    ui.label(RichText::new(text).font(theme::mono(12.0)).color(pal.text_faint));
}

/// Index of the section whose card is at the top of the viewport (`top`); at the end of the
/// scroll the one last clicked, if it is still further down, else the last.
fn active_section(tops: &[f32], top: f32, at_end: bool, picked: Option<usize>) -> usize {
    let by_scroll = tops.iter().rposition(|t| *t <= top + 24.0).unwrap_or(0);
    if at_end && !tops.is_empty() {
        picked.filter(|p| *p >= by_scroll && *p < tops.len()).unwrap_or(tops.len() - 1)
    } else {
        by_scroll
    }
}

impl App {
    pub fn settings_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let pal = fd.pal;
        let (lang, system_lang, no_font) = (fd.lang, self.system_lang, self.lang() != self.chosen_lang());
        let caps = self.caps;
        let software_gl = self.software_gl;
        let subtitle = tr!(lang, settings_subtitle, path = settings::default_path().display().to_string(), shortcut = widgets::keys(lang, Page::Settings.shortcut()));
        // In the title row of every section, where it is seen without reading a word of the page.
        let ways_out = lang.ways_out();
        let need = ways_out.iter().map(|(_, text)| widgets::text_width(ui.painter(), text, theme::ui(13.0)) + WAY_OUT_FRAME).sum::<f32>();
        let body = self.page_title_beside(ui, &pal, Page::Settings.title(lang), &subtitle, need);
        let (tools, below) = super::pro_pages::page_layout(body, need);
        let top = if ways_out.is_empty() { body.top() + 4.0 } else { below.top() };
        let way_out = super::pro_pages::toolbar(ui, tools, |ui| {
            ways_out.iter().rev().filter(|(_, text)| widgets::button(ui, text, &pal, Some(Icon::Globe)).clicked()).map(|(l, _)| *l).last()
        });
        if let Some(l) = way_out {
            self.settings.appearance.language = l.id().into();
            self.settings_dirty = true;
        }
        let area = Rect::from_min_max(pos2(body.left(), top), pos2(body.right(), body.bottom()));
        let nav = Rect::from_min_size(area.min, vec2(NAV_W, area.height()));
        let column = super::kit::to_status_bar(Rect::from_min_max(pos2(nav.right() + 20.0, area.top()), pos2(area.right() + super::SCROLL_PAD, area.bottom())));
        let mut changed = false;
        let catalog_names: Vec<(String, String)> = self.catalog.skins.iter().map(|k| (k.id.clone(), k.name.clone())).collect();
        let mut reload_skins = false;
        let mut import = false;
        let mut open_folder = false;
        let mut popout_change: Option<&'static str> = None;
        let current_palette = self.palette_id();
        let shown_metric_colors = self.themed_metric_colors(MetricColors::from_map(&self.settings.graphs.metric_colors));
        let base_accent = self.palettes.get(&current_palette).map(|p| p.palette.accent).unwrap_or(pal.accent);
        let font_missing = self.display_font.1;
        let docker_found = self.docker.found();
        let has_battery = self.battery_known();
        let background = self.background;
        let mut background_changed = false;
        let font_families: Option<Vec<String>> = self.font_list.get(ui.ctx()).map(<[String]>::to_vec);
        let nav_id = egui::Id::unique("settings-nav");
        let mut sections = Sections { target: ui.data_mut(|d| d.get_temp(nav_id.with("target"))).or(self.pending_section.take()), ..Default::default() };
        // A click in the section list asked for a scroll, which starts with this frame.
        let scroll_asked = sections.target.is_some();
        // The cards are laid out inside the scroll area (not at fixed screen rects), so the area
        // knows the content height and actually scrolls it.
        let scroll = ui
            .scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("settings-scroll")
                    .auto_shrink([false, false])
                    .show_029(ui, [false, true], |ui| {
                        // Leave room for the scroll bar so the cards aren't covered by it.
                        ui.set_max_width(ui.available_width() - super::SCROLL_PAD);
                        let s = &mut self.settings;
                        let (pals, pui) = (&mut self.palettes, &mut self.palette_ui);
                        section(ui, &pal, &mut sections, Section::Appearance.title(lang), |ui| {
                            changed |= language_row(ui, &pal, lang, system_lang, no_font, &mut s.appearance);
                            changed |= palette_controls(ui, &pal, lang, s, pals, pui, &current_palette);
                            changed |= accent_row(ui, &pal, lang, &mut s.appearance, base_accent);
                            changed |= display_font_row(ui, &pal, lang, &mut s.appearance, font_families.as_deref(), font_missing);
                            changed |= toggle_row(ui, &pal, &mut s.appearance.flat_icons, tr!(lang, flat_icons));
                            if background_rows(ui, &pal, lang, &mut s.appearance, crate::platform::OS, background.created, background.blocked) {
                                changed = true;
                                background_changed = true;
                            }
                            row(ui, &pal, tr!(lang, temperature_unit), |ui| {
                                if let Some(i) = widgets::segmented(ui, &["\u{b0}C", "\u{b0}F"], s.fahrenheit() as usize, &pal, false) {
                                    s.general.temperature_unit = if i == 0 { "celsius" } else { "fahrenheit" }.into();
                                    changed = true;
                                }
                            });
                            let mut mode = s.popout.mode.clone();
                            row(ui, &pal, tr!(lang, popout), |ui| {
                                egui::ComboBox::from_id_salt("popout-mode").width(200.0).selected_text(theme::button_text(popout_mode_label(lang, &mode, &caps))).show_ui(ui, |ui| {
                                    for &m in popout_modes(&caps) {
                                        if ui.selectable_value(&mut mode, m.to_string(), theme::button_text(mode_text(lang, m))).changed() {
                                            popout_change = Some(m);
                                        }
                                    }
                                });
                            });
                            row(ui, &pal, tr!(lang, popout_skin), |ui| {
                                let current = catalog_names.iter().find(|(id, _)| *id == s.popout.skin).map(|(_, n)| n.clone()).unwrap_or_else(|| s.popout.skin.clone());
                                egui::ComboBox::from_id_salt("skin").width(200.0).selected_text(theme::button_text(current)).show_ui(ui, |ui| {
                                    for (id, name) in &catalog_names {
                                        changed |= ui.selectable_value(&mut s.popout.skin, id.clone(), theme::button_text(name)).changed();
                                    }
                                });
                            });
                            row(ui, &pal, tr!(lang, popout_opacity), |ui| {
                                let mut pct = (s.popout.opacity * 100.0).round();
                                ui.add_sized([40.0, 20.0], egui::Label::new(RichText::new(format!("{pct:.0}%")).font(theme::mono(12.0)).color(pal.text_faint)));
                                ui.spacing_mut().slider_width = 180.0;
                                if ui.add(egui::Slider::new(&mut pct, 20.0..=100.0).show_value(false)).changed() {
                                    s.popout.opacity = pct / 100.0;
                                    changed = true;
                                }
                            });
                            changed |= toggle_row_hint(ui, &pal, &mut s.popout.opaque_on_hover, tr!(lang, popout_full_on_hover), tr!(lang, popout_full_on_hover_hint));
                            let hf_hint = if software_gl {
                                tr!(lang, high_frequency_software)
                            } else {
                                tr!(lang, high_frequency_hint)
                            };
                            row_hint(ui, &pal, tr!(lang, high_frequency), hf_hint, |ui| {
                                let on = s.appearance.high_frequency_visuals && !software_gl;
                                let label = if on { tr!(lang, frames_per_second, rate = s.appearance.frame_rate.to_string()) } else { tr!(lang, off).to_string() };
                                ui.add_enabled_ui(!software_gl, |ui| egui::ComboBox::from_id_salt("hf").width(200.0).selected_text(theme::button_text(label)).show_ui(ui, |ui| {
                                    if ui.selectable_label(!s.appearance.high_frequency_visuals, theme::button_text(tr!(lang, off))).clicked() {
                                        s.appearance.high_frequency_visuals = false;
                                        changed = true;
                                    }
                                    for fps in [30u32, 60, 120] {
                                        if ui.selectable_label(s.appearance.high_frequency_visuals && s.appearance.frame_rate == fps, theme::button_text(tr!(lang, frames_per_second, rate = fps.to_string()))).clicked() {
                                            s.appearance.high_frequency_visuals = true;
                                            s.appearance.frame_rate = fps;
                                            changed = true;
                                        }
                                    }
                                }));
                            });
                            changed |= toggle_row(ui, &pal, &mut s.appearance.bloom, tr!(lang, bloom));
                            row(ui, &pal, tr!(lang, bloom_level), |ui| {
                                ui.add_sized([40.0, 20.0], egui::Label::new(RichText::new(format!("{}", s.appearance.bloom_level)).font(theme::mono(12.0)).color(pal.text_faint)));
                                ui.spacing_mut().slider_width = 180.0;
                                changed |= ui.add(egui::Slider::new(&mut s.appearance.bloom_level, 1..=10).show_value(false)).changed();
                            });
                        });
                        let s = &mut self.settings;
                        section(ui, &pal, &mut sections, Section::Graphs.title(lang), |ui| {
                            changed |= toggle_row(ui, &pal, &mut s.graphs.color_keyed, tr!(lang, graphs_color_keyed));
                            changed |= metric_color_rows(ui, &pal, lang, &mut s.graphs, shown_metric_colors);
                            changed |= toggle_row(ui, &pal, &mut s.graphs.dashed_summary, tr!(lang, graphs_dashed));
                            changed |= toggle_row(ui, &pal, &mut s.graphs.smooth_curves, tr!(lang, graphs_smooth));
                            changed |= toggle_row(ui, &pal, &mut s.graphs.compressed_time, tr!(lang, graphs_compress));
                            let history_hint = tr!(lang, graphs_history_hint);
                            row_hint(ui, &pal, tr!(lang, graphs_history), history_hint, |ui| {
                                egui::ComboBox::from_id_salt("hist").width(200.0).selected_text(theme::button_text(tr!(lang, graphs_history_times, times = s.graphs.history_multiplier.to_string()))).show_ui(ui, |ui| {
                                    for m in [1u32, 3, 7, 15] {
                                        changed |= ui.selectable_value(&mut s.graphs.history_multiplier, m, theme::button_text(tr!(lang, graphs_history_times, times = m.to_string()))).changed();
                                    }
                                });
                            });
                            row_hint(ui, &pal, tr!(lang, graphs_pixels), tr!(lang, graphs_pixels_hint), |ui| {
                                egui::ComboBox::from_id_salt("ppu").width(200.0).selected_text(theme::button_text(s.graphs.pixels_per_update.to_string())).show_ui(ui, |ui| {
                                    for px in [4u32, 8, 12, 16, 24, 32] {
                                        changed |= ui.selectable_value(&mut s.graphs.pixels_per_update, px, theme::button_text(px.to_string())).changed();
                                    }
                                });
                            });
                        });
                        section(ui, &pal, &mut sections, Section::General.title(lang), |ui| {
                            row(ui, &pal, tr!(lang, update_speed), |ui| {
                                let cur = s.update_speed();
                                egui::ComboBox::from_id_salt("speed").width(200.0).selected_text(theme::button_text(speed_label(lang, cur))).show_ui(ui, |ui| {
                                    for sp in UpdateSpeed::ALL {
                                        if ui.selectable_label(cur == sp, theme::button_text(speed_label(lang, sp))).clicked() {
                                            s.general.update_speed = sp.token().into();
                                            changed = true;
                                        }
                                    }
                                });
                            });
                            changed |= toggle_row_hint(ui, &pal, &mut s.general.low_power, tr!(lang, low_power_mode), tr!(lang, low_power_hint));
                            if has_battery {
                                changed |= toggle_row_hint(ui, &pal, &mut s.general.low_power_on_battery, tr!(lang, low_power_battery), tr!(lang, low_power_battery_hint));
                            }
                            row(ui, &pal, tr!(lang, start_page), |ui| {
                                let cur = Page::from_id_on(&s.general.default_page, &caps).title(lang);
                                egui::ComboBox::from_id_salt("page").width(200.0).selected_text(theme::button_text(cur)).show_ui(ui, |ui| {
                                    for p in Page::start_choices(&caps) {
                                        changed |= ui.selectable_value(&mut s.general.default_page, p.id().to_string(), theme::button_text(p.title(lang))).changed();
                                    }
                                });
                            });
                            changed |= toggle_row(ui, &pal, &mut s.general.show_self_in_reports, tr!(lang, self_in_reports));
                            changed |= toggle_row(ui, &pal, &mut s.general.per_core_cpu_statistics, tr!(lang, per_core_statistics));
                            changed |= toggle_row_hint(ui, &pal, &mut s.general.highlight_processes, tr!(lang, highlight), tr!(lang, highlight_hint));
                            row(ui, &pal, tr!(lang, highlight_duration), |ui| {
                                let active = HIGHLIGHT_SECS.iter().position(|v| *v == s.general.highlight_seconds).unwrap_or(1);
                                ui.add_enabled_ui(s.general.highlight_processes, |ui| {
                                    if let Some(i) = widgets::segmented(ui, &["1 s", "2 s", "5 s"], active, &pal, false) {
                                        s.general.highlight_seconds = HIGHLIGHT_SECS[i];
                                        changed = true;
                                    }
                                });
                            });
                            if caps.pawnio {
                                changed |= toggle_row_hint(
                                    ui,
                                    &pal,
                                    &mut s.general.pawnio_cpu_temperature,
                                    tr!(lang, pawnio),
                                    tr!(lang, pawnio_hint),
                                );
                            }
                            changed |= super::updates::settings_rows(ui, &pal, lang, &mut s.general, &mut self.updates);
                        });
                        section(ui, &pal, &mut sections, Section::Alerts.title(lang), |ui| {
                            changed |= alerts_rows(ui, &pal, lang, &mut s.alerts, caps.thermal, s.general.temperature_unit.eq_ignore_ascii_case("fahrenheit"), s.general.update_speed == UpdateSpeed::Paused.token());
                        });
                        section(ui, &pal, &mut sections, Section::Window.title(lang), |ui| {
                            if caps.window_levels {
                                changed |= toggle_row(ui, &pal, &mut s.window.always_on_top, tr!(lang, header_on_top));
                            }
                            changed |= toggle_row(ui, &pal, &mut s.window.uptime_visible, tr!(lang, show_uptime));
                        });
                        section(ui, &pal, &mut sections, Section::Other.title(lang), |ui| {
                            if caps.proc.efficiency {
                                changed |= toggle_row(ui, &pal, &mut s.general.confirm_efficiency_mode, &tr!(lang, confirm_efficiency, mode = super::processes::efficiency_name(lang)));
                            }
                            changed |= toggle_row(ui, &pal, &mut s.general.disk_space_suppress_stop_confirm, tr!(lang, stop_scan_unasked));
                            changed |= toggle_row(ui, &pal, &mut s.general.show_full_account_name, tr!(lang, full_account_name));
                            // One switch per case; each one clears the other, so the page is
                            // never hidden by a switch that is not on screen.
                            if docker_found || !caps.engine {
                                if toggle_row(ui, &pal, &mut s.docker.hide_page, tr!(lang, docker_hide)) {
                                    s.docker.show_page &= !s.docker.hide_page;
                                    changed = true;
                                }
                            } else {
                                let mut shown = s.docker.show_page && !s.docker.hide_page;
                                if toggle_row_hint(ui, &pal, &mut shown, tr!(lang, docker_show), tr!(lang, docker_show_hint)) {
                                    s.docker.show_page = shown;
                                    s.docker.hide_page = false;
                                    changed = true;
                                }
                            }
                        });
                        if caps.tray {
                            section(ui, &pal, &mut sections, Section::Tray.title(lang), |ui| self.tray_section(ui, &pal));
                        }
                        if caps.taskmgr_replace {
                            section(ui, &pal, &mut sections, Section::TaskManager.title(lang), |ui| self.replace_section(ui, &pal));
                        }
                        section(ui, &pal, &mut sections, Section::History.title(lang), |ui| {
                            changed |= history_card(ui, &pal, lang, &mut self.settings.history, &self.history);
                            if candidates_row(ui, &pal, lang, &mut self.settings.candidates) {
                                self.keep_list_switched = true;
                                changed = true;
                            }
                        });
                        if caps.games {
                            section(ui, &pal, &mut sections, Section::Modules.title(lang), |ui| {
                                changed |= toggle_row_hint(ui, &pal, &mut self.settings.games.enabled, tr!(lang, games_keep), tr!(lang, games_keep_hint));
                            });
                        }
                        section(ui, &pal, &mut sections, Section::Assistant.title(lang), |ui| {
                            let (a, u) = (&mut self.settings.assistant, &mut self.assistant_ui);
                            super::assistant::rows(ui, &pal, lang, a, u, crate::update::now_secs(), &mut changed);
                        });
                        section(ui, &pal, &mut sections, Section::Files.title(lang), |ui| {
                            ui.add_space(2.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                                reload_skins |= Button::new(tr!(lang, reload_skins)).size(ButtonSize::Medium).icon(Icon::Refresh).show(ui, &pal).clicked();
                                import |= Button::new(tr!(lang, import_tmog)).size(ButtonSize::Medium).show(ui, &pal).clicked();
                                open_folder |= Button::new(tr!(lang, open_settings_folder)).size(ButtonSize::Medium).show(ui, &pal).clicked();
                            });
                            ui.add_space(10.0);
                            ui.spacing_mut().item_spacing.y = 4.0;
                            note(ui, &pal, &tr!(lang, files_loaded, skins = self.catalog.skins.len().to_string(), palettes = self.palettes.palettes.len().to_string()));
                            note(ui, &pal, &tr!(lang, files_settings, path = settings::default_path().display().to_string()));
                            note(ui, &pal, &tr!(lang, files_skins, paths = skin::default_skin_dirs().iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("; ").to_string()));
                            note(ui, &pal, &tr!(lang, files_palettes, path = self.palettes.dir.display().to_string()));
                            note(ui, &pal, &tr!(lang, files_recordings, path = crate::pro::recorder::default_dir().display().to_string()));
                            for (p, e) in &self.catalog.errors {
                                note(ui, &pal, &tr!(lang, skin_error, path = p.display().to_string(), error = e.to_string()));
                            }
                            for (p, e) in &self.palettes.errors {
                                note(ui, &pal, &tr!(lang, palette_error, path = p.display().to_string(), error = e.to_string()));
                            }
                            ui.add_space(8.0);
                        });
                        section(ui, &pal, &mut sections, "", |ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), if caps.pawnio { 72.0 } else { 56.0 }), Sense::hover());
                            let p = ui.painter();
                            widgets::logo(p, pos2(r.left() + 20.0, r.center().y), 40.0, pal.accent, pal.text);
                            let title = p.text(pos2(r.left() + 56.0, r.center().y - 17.0), Align2::LEFT_CENTER, format!("{} \u{2014} {}", crate::APP_NAME, crate::APP_LONG_NAME), theme::semibold(16.0), pal.text);
                            p.text(pos2(title.right() + 10.0, title.center().y), Align2::LEFT_CENTER, format!("{} \u{b7} {}", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH), theme::mono(12.0), pal.text_faint);
                            let text = tr!(lang, about_license);
                            widgets::text_fit(p, pos2(r.left() + 56.0, r.center().y + 10.0), Align2::LEFT_CENTER, text, theme::ui(12.0), pal.text_faint, r.width() - 56.0);
                            if caps.pawnio {
                                let notice = tr!(lang, about_pawnio);
                                widgets::text_fit(p, pos2(r.left() + 56.0, r.center().y + 26.0), Align2::LEFT_CENTER, notice, theme::ui(12.0), pal.text_faint, r.width() - 56.0);
                            }
                            ui.horizontal(|ui| {
                                ui.add_space(56.0);
                                ui.add(egui::Label::new(egui::RichText::new(tr!(lang, about_privacy)).font(theme::ui(12.0)).color(pal.text_faint)).wrap());
                            });
                            ui.add_space(6.0);
                            about_links(ui, &pal, lang);
                        });
                        ui.add_space(sections.bottom + super::PAGE_PAD - ui.cursor().top());
                    })
            })
            .inner;

        // The section list: the active entry follows the scroll position.
        let at_end = scroll.state.unclamped_offset().y + scroll.inner_rect.height() >= scroll.content_size.y - 1.0;
        let picked: Option<usize> = ui.data_mut(|d| d.get_temp(nav_id.with("picked")));
        let active = active_section(&sections.tops, scroll.inner_rect.top(), at_end, picked);
        // The click is forgotten once the view rests somewhere short of the end. Not earlier: the
        // scroll to a clicked section is animated, and forgetting the click on its first frame
        // made the list light up "About" for every section that cannot reach the top.
        let offset = scroll.state.unclamped_offset().y;
        let last_offset: Option<f32> = ui.data_mut(|d| d.get_temp(nav_id.with("offset")));
        ui.data_mut(|d| d.insert_temp(nav_id.with("offset"), offset));
        // Any change counts: the animation eases out in steps far below a pixel.
        let moving = scroll_asked || last_offset != Some(offset);
        if !at_end && !moving && picked.is_some() {
            ui.data_mut(|d| d.remove_temp::<usize>(nav_id.with("picked")));
        }
        ui.data_mut(|d| d.remove_temp::<usize>(nav_id.with("target")));
        // While see-through, one ground for the whole list, as high as the cards beside it (#365).
        // Without it each name would get its own, as wide as its text (`ground::plates`).
        if let Some(ground) = pal.ground(self.background_opacity()) {
            let surface = Rect::from_min_max(nav.min - vec2(NAV_PAD, NAV_PAD), pos2(nav.right() + NAV_PAD, nav.bottom()));
            ui.painter().rect_filled(surface, 8.0, ground);
        }
        for (i, name) in shown_sections(&caps).into_iter().enumerate() {
            let r = Rect::from_min_size(nav.min + vec2(0.0, i as f32 * 36.0), vec2(NAV_W, 34.0));
            let resp = ui.interact(r, nav_id.with(i), Sense::click());
            let on = i == active;
            if on {
                ui.painter().rect_filled(r, 6.0, pal.selection);
            } else if resp.hovered() {
                ui.painter().rect_filled(r, 6.0, pal.hover);
            }
            let (font, color) = if on { (theme::semibold(13.0), pal.text_on_selection(pal.accent)) } else { (theme::ui(13.0), if resp.hovered() { pal.text } else { pal.text_dim }) };
            ui.painter().text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, name.title(lang), font, color);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                ui.data_mut(|d| {
                    d.insert_temp(nav_id.with("target"), i);
                    d.insert_temp(nav_id.with("picked"), i);
                });
                ui.ctx().request_repaint();
            }
        }

        if changed {
            self.settings_dirty = true;
        }
        if background_changed {
            self.background_changed();
        }
        match popout_change {
            Some("off") => self.set_popout(false),
            Some(m) => {
                self.settings.popout.mode = m.into();
                self.settings_dirty = true;
                self.set_popout(true);
            }
            None => {}
        }
        if open_folder {
            if let Some(dir) = settings::default_path().parent() {
                if let Err(e) = super::kit::reveal(dir) {
                    self.status = super::process_actions::not_shown(lang, &e, dir);
                }
            }
        }
        if reload_skins {
            self.catalog = skin::scan(&skin::default_skin_dirs());
            // Write pending palette edits first so the rescan reads them back; if that fails,
            // keep the palettes (and the edits) as they are.
            match self.palette_ui.flush(lang, &self.palettes, true) {
                Some(e) => self.status = tr!(lang, palettes_not_reloaded, error = e.to_string()),
                None => {
                    self.palettes = palette::scan(&self.palettes.dir);
                    self.palette_ui.rescanned(&self.palettes);
                    let errors = self.catalog.errors.len() + self.palettes.errors.len();
                    self.status = tr!(lang, skins_reloaded, skins = self.catalog.skins.len().to_string(), palettes = self.palettes.palettes.len().to_string(), errors = errors.to_string());
                }
            }
        }
        if import {
            match settings::import_tmog() {
                Ok(load) => {
                    self.status = imported_text(lang, &load);
                    // A read-only file (newer TMOP, or no backup) stays protected after an
                    // import, and tray mode stays as it is (its icon and shortcut do too).
                    self.settings = settings::after_import(&self.settings, load.settings);
                    self.settings_dirty = true;
                }
                Err(e) => self.status = tr!(lang, import_failed, error = e.to_string()),
            }
        }
    }
}

/// What came of the import: the outcome in the word of the program, and the keys that were left out.
fn imported_text(lang: Lang, load: &settings::Load) -> String {
    let outcome = format!("{:?}", load.outcome);
    if load.unknown_keys.is_empty() {
        tr!(lang, tmog_imported, outcome = outcome)
    } else {
        tr!(lang, tmog_imported_in_part, outcome = outcome, keys = load.unknown_keys.join(", "))
    }
}

impl App {
    /// Writes the palette being edited once its last change is [`AUTOSAVE_DELAY`] old, or at
    /// once with `now`.
    pub fn save_palette_edits(&mut self, now: bool) {
        if let Some(e) = self.palette_ui.flush(self.lang(), &self.palettes, now) {
            self.status = e;
        }
    }

    /// Finishes an import or export once its file dialog has closed.
    pub fn poll_palette_dialog(&mut self) {
        let lang = self.lang();
        let Some((export, rx)) = &self.palette_ui.dialog else { return };
        let path = match rx.try_recv() {
            Ok(p) => p,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        let export = export.clone();
        self.palette_ui.dialog = None;
        let Some(path) = path else { return };
        let pui = &mut self.palette_ui;
        match export {
            Some(id) => {
                let Some(p) = self.palettes.get(&id) else { return };
                match palette::export(p, &path) {
                    Ok(()) => {
                        pui.message = None;
                        self.status = tr!(lang, palette_exported, name = p.name.as_str(), path = path.display().to_string());
                    }
                    Err(e) => pui.message = Some(tr!(lang, palette_export_failed, error = e.to_string())),
                }
            }
            None => match self.palettes.import(&path) {
                Ok(id) => {
                    pui.message = pui.close_editor(lang, &self.palettes);
                    let name = self.palettes.get(&id).map(|p| p.name.clone()).unwrap_or_default();
                    self.status = tr!(lang, palette_imported, name = name, id = id.as_str());
                    self.settings.appearance.theme = id;
                    self.settings_dirty = true;
                }
                Err(e) => pui.message = Some(tr!(lang, palette_import_failed, path = path.display().to_string(), error = e.to_string())),
            },
        }
    }
}

/// The popout modes offered: `desktop` and `topMost` are window levels, which Wayland ignores.
fn popout_modes(caps: &Caps) -> &'static [&'static str] {
    if caps.window_levels {
        &["off", "desktop", "normal", "topMost"]
    } else {
        &["off", "normal"]
    }
}

/// The popout combo's text for the saved `mode`. A window level this session cannot apply shows
/// as Normal (the popout opens as a normal window); the saved value is kept.
fn popout_mode_label(lang: Lang, mode: &str, caps: &Caps) -> String {
    if caps.window_levels || popout_modes(caps).contains(&mode) {
        mode_text(lang, mode)
    } else {
        mode_text(lang, "normal")
    }
}

/// The name of the popout mode `mode` ([`popout_modes`]); an unknown one from the settings file, whose value is kept, with a
/// capital letter.
fn mode_text(lang: Lang, mode: &str) -> String {
    match mode {
        "off" => tr!(lang, off).into(),
        "desktop" => tr!(lang, popout_desktop).into(),
        "normal" => tr!(lang, popout_normal).into(),
        "topMost" => tr!(lang, popout_topmost).into(),
        other => {
            let mut c = other.chars();
            c.next().map_or_else(String::new, |first| first.to_uppercase().chain(c).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line beside "Delete history" (#338): the size on disk always, and why nothing is
    /// written where nothing is.
    #[test]
    fn the_history_line_says_size_and_writer() {
        use crate::history::store::Writing;
        let st = |writing| crate::history::Status { writing, bytes: 1536, dir: PathBuf::new(), rows_written: 0, rows_dropped: 0, problem: None, size_limited: false };
        let size = crate::process::format_bytes(1536.0);
        assert_eq!(history_line(Lang::En, &st(Writing::Writing)), format!("On disk: {size}"));
        assert_eq!(history_line(Lang::En, &st(Writing::Starting)), format!("On disk: {size}"));
        assert!(history_line(Lang::En, &st(Writing::Off)).ends_with("off, no new lines"));
        let limited = crate::history::Status { size_limited: true, ..st(Writing::Writing) };
        assert!(history_line(Lang::En, &limited).ends_with("the size limit, not the days, decides what is kept"));
        assert!(history_line(Lang::En, &st(Writing::OtherTmop)).ends_with("another TMOP writes it"));
        assert!(history_line(Lang::En, &st(Writing::Failed(NotWritten::System("disk full".into())))).ends_with("not written: disk full"));
        let unsaved = crate::history::Status { problem: Some(Problem::OffNotSaved("made up".into())), ..st(Writing::Off) };
        assert!(history_line(Lang::En, &unsaved).ends_with("off, no new lines \u{b7} switching off could not be saved, it may be on again after a restart: made up"));
        assert!(history_line(Lang::De, &unsaved).ends_with("aus, keine neuen Zeilen \u{b7} das Ausschalten konnte nicht gespeichert werden, nach einem Neustart ist der Verlauf m\u{f6}glicherweise wieder an: made up"));
        assert_eq!(days_label(Lang::En, 1), "1 day");
        assert_eq!(days_label(Lang::En, 14), "14 days");
    }

    /// A click on the History card's switch reaches the history itself (#338): off leaves the
    /// marker file, on removes it. The card shows the days in use, not a stored value out of range.
    #[test]
    fn the_history_switch_reaches_the_history() {
        fn texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.pos)),
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let dir = std::env::temp_dir().join(format!("tmop-history-card-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let history = crate::history::Handle::start_in(dir.clone(), crate::history::Config::default(), Duration::from_millis(20));
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        let frame = |h: &mut settings::History, events: Vec<egui::Event>| {
            let mut changed = false;
            let mut out = ctx.run_ui(egui::RawInput { events, screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0))), ..Default::default() }, |root| {
                egui::CentralPanel::default().show(root, |ui| changed = history_card(ui, &theme::DARK, Lang::En, h, &history));
            });
            out.textures_delta.clear();
            let mut found = Vec::new();
            out.shapes.iter().for_each(|c| texts(&c.shape, &mut found));
            (changed, found)
        };
        for (stored, shown) in [(365, "90 days"), (0, "1 day"), (14, "14 days")] {
            let (changed, found) = frame(&mut settings::History { enabled: true, keep_days: stored }, Vec::new());
            assert!(!changed && found.iter().any(|(t, _)| t == shown), "{stored}: {found:?}");
        }
        let mut h = settings::History::default();
        let (_, found) = frame(&mut h, Vec::new());
        let label = found.iter().find(|(t, _)| t == "Keep a history of readings").expect("the switch's row").1;
        let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for on in [false, true] {
            // The switch is at the right end of the row, somewhere below the label's top.
            for dy in (0..80).step_by(8) {
                let pos = pos2(875.0, label.y + dy as f32);
                frame(&mut h, vec![egui::Event::PointerMoved(pos)]);
                frame(&mut h, vec![press(pos, true)]);
                if frame(&mut h, vec![press(pos, false)]).0 {
                    break;
                }
            }
            assert_eq!(h.enabled, on, "the switch was clicked");
            let until = Instant::now() + Duration::from_secs(60);
            while crate::history::store::off_marked(&dir) == on {
                assert!(Instant::now() < until, "the marker does not follow the switch (on: {on})");
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(history.off_marked(), !on);
        }
        history.stop_and_wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The switch for the list of candidates (#341) flips the setting and says what is kept, where, and
    /// what off does.
    #[test]
    fn the_switch_for_the_list_of_candidates() {
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        let mut c = settings::Candidates::default();
        let mut flips = 0;
        let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for y in (0..120).step_by(8) {
            let pos = pos2(875.0, y as f32);
            for events in [vec![egui::Event::PointerMoved(pos)], vec![press(pos, true)], vec![press(pos, false)]] {
                let mut out = ctx.run_ui(egui::RawInput { events, screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0))), ..Default::default() }, |root| {
                    egui::CentralPanel::default().show(root, |ui| flips += u32::from(candidates_row(ui, &theme::DARK, Lang::En, &mut c)));
                });
                out.textures_delta.clear();
            }
            if flips > 0 {
                break;
            }
        }
        assert_eq!((flips, c.keep_list), (1, true));
        for part in ["the paths of the files", crate::pro::candidates::saved::FILE_NAME, "TMOP's data folder", "only TMOP --mcp on this computer", "a saved list is deleted"] {
            assert!(tr!(Lang::En, keep_list_hint).contains(part), "{part}");
        }
    }

    /// Delete history needs a second click (#338): a click on "Delete history" only asks, the
    /// answer "Delete" deletes, "Cancel" does not.
    #[test]
    fn delete_history_asks_first() {
        use crate::history::store::Writing;
        fn find(shape: &egui::Shape, text: &str, out: &mut Option<egui::Pos2>) {
            match shape {
                egui::Shape::Text(t) if t.galley.text().eq_ignore_ascii_case(text) => *out = Some(t.pos + t.galley.rect.center().to_vec2()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| find(s, text, out)),
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        let status = crate::history::Status { writing: Writing::Writing, bytes: 0, dir: PathBuf::new(), rows_written: 0, rows_dropped: 0, problem: None, size_limited: false };
        let mut h = settings::History::default();
        let mut frame = |events: Vec<egui::Event>| {
            let mut got = HistoryActions::default();
            let mut out = ctx.run_ui(egui::RawInput { events, screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0))), ..Default::default() }, |root| {
                egui::CentralPanel::default().show(root, |ui| got = history_rows(ui, &theme::DARK, Lang::En, &mut h, &status));
            });
            out.textures_delta.clear();
            (got, out.shapes)
        };
        let at = |shapes: &[egui::epaint::ClippedShape], text: &str| {
            let mut p = None;
            shapes.iter().for_each(|c| find(&c.shape, text, &mut p));
            p
        };
        let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        macro_rules! click {
            ($pos:expr) => {{
                let pos: egui::Pos2 = $pos;
                frame(vec![egui::Event::PointerMoved(pos)]);
                frame(vec![press(pos, true)]);
                frame(vec![press(pos, false)]).0
            }};
        }
        let (_, shapes) = frame(Vec::new());
        let button = at(&shapes, "Delete history").expect("the button is drawn");
        assert_eq!(at(&shapes, "Delete the whole history?"), None);
        assert!(!click!(button).delete, "the first click only asks");
        let (got, shapes) = frame(Vec::new());
        assert!(!got.delete);
        assert!(at(&shapes, "Delete the whole history?").is_some(), "the question is shown");
        let cancel = at(&shapes, "Cancel").expect("Cancel");
        assert!(!click!(cancel).delete, "Cancel deletes nothing");
        let (_, shapes) = frame(Vec::new());
        assert_eq!(at(&shapes, "Delete the whole history?"), None, "the question is gone");
        click!(at(&shapes, "Delete history").unwrap());
        let (_, shapes) = frame(Vec::new());
        let yes = at(&shapes, "Delete").expect("the Delete answer");
        assert!(click!(yes).delete, "the answer deletes");
    }

    /// Words that other parts of TMOP say too are the same there.
    #[test]
    fn words_shared_with_the_rest_of_tmop() {
        assert_eq!(tr!(Lang::En, keep_list), crate::pro::candidates::saved::SWITCH);
        assert_eq!(super::super::processes::efficiency_name(Lang::En), crate::process::efficiency_word());
        for lang in Lang::ALL {
            let names: std::collections::BTreeSet<&str> = METRICS.iter().map(|k| metric_label(lang, k)).collect();
            assert!(names.len() == METRICS.len() && METRICS.iter().all(|k| !names.contains(k)), "{lang:?}: {names:?}");
            let speeds: std::collections::BTreeSet<&str> = UpdateSpeed::ALL.iter().map(|s| speed_label(lang, *s)).collect();
            assert_eq!(speeds.len(), UpdateSpeed::ALL.len());
        }
    }

    /// Every section and every colour role has a title of its own, and the English ones are the names `--settings-section=`
    /// takes: the identifier does not follow the language.
    #[test]
    fn sections_and_roles_have_titles() {
        for lang in Lang::ALL {
            let titles: std::collections::BTreeSet<&str> = SECTIONS.iter().map(|s| s.title(lang)).collect();
            assert_eq!(titles.len(), SECTIONS.len(), "{lang:?}: {titles:?}");
            let roles: std::collections::BTreeSet<&str> = ROLES.iter().map(|r| role_label(lang, *r)).collect();
            assert_eq!(roles.len(), ROLES.len(), "{lang:?}: {roles:?}");
        }
        for s in SECTIONS {
            assert_eq!(s.title(Lang::En), s.name());
        }
        assert_eq!((Section::Tray.title(Lang::De), section_index("Infobereich", &Caps::WINDOWS)), ("Infobereich", None));
    }

    #[test]
    fn font_labels() {
        let en = |saved, missing| font_label(Lang::En, saved, missing);
        assert_eq!((en("Michroma", false), en("", true)), ("Inter (default)".into(), "Inter (default)".into()));
        assert_eq!(en(fonts::CLASSIC, false), "Michroma (built-in)");
        assert_eq!(en("Consolas", false), "Consolas");
        assert_eq!(en("Nope Sans", true), "Nope Sans (not installed)");
        assert_eq!(font_label(Lang::De, "Nope Sans", true), "Nope Sans (nicht installiert)");
    }

    /// The way out of a see-through window is the one that works on each system, in every language.
    #[test]
    fn the_way_out_follows_the_system() {
        for lang in Lang::ALL {
            assert_eq!(note_text(lang, Note::None), None);
            assert_ne!(way_out(lang, Os::Windows), way_out(lang, Os::Linux));
            assert_eq!(way_out(lang, Os::Linux), way_out(lang, Os::MacOs));
            assert!([Os::Windows, Os::Linux].iter().all(|os| way_out(lang, *os).contains("tmop --opaque")));
        }
        assert!(way_out(Lang::En, Os::Windows).contains("running TMOP turns opaque"));
        assert!(way_out(Lang::En, Os::Linux).contains("close TMOP, then start it with tmop --opaque"));
        assert!(note_text(Lang::En, Note::Restart).unwrap().contains("next time TMOP starts"));
    }

    /// The notification area, Task Manager and Modules sections are Windows-only; the others stay in
    /// page order.
    #[test]
    fn sections_follow_caps() {
        assert_eq!(shown_sections(&Caps::WINDOWS), SECTIONS.to_vec());
        let linux = shown_sections(&Caps::LINUX);
        assert_eq!(linux.len(), SECTIONS.len() - 3);
        assert!(!linux.contains(&Section::TaskManager) && !linux.contains(&Section::Tray) && !linux.contains(&Section::Modules) && linux.last() == Some(&Section::About));
        assert_eq!(shown_sections(&Caps { tray: false, ..Caps::WINDOWS }).len(), SECTIONS.len() - 1);
    }

    /// Without window levels (Wayland) the popout offers no desktop or topmost mode, and a saved
    /// one reads as Normal.
    #[test]
    fn popout_modes_follow_window_levels() {
        let wayland = Caps { window_levels: false, ..Caps::LINUX };
        assert_eq!(popout_modes(&Caps::WINDOWS), ["off", "desktop", "normal", "topMost"]);
        assert_eq!(popout_modes(&wayland), ["off", "normal"]);
        assert_eq!(popout_mode_label(Lang::En, "topMost", &Caps::WINDOWS), "TopMost");
        assert_eq!(popout_mode_label(Lang::En, "topMost", &wayland), "Normal");
        assert_eq!(popout_mode_label(Lang::En, "desktop", &wayland), "Normal");
        assert_eq!(popout_mode_label(Lang::En, "off", &wayland), "Off");
        assert_eq!(popout_mode_label(Lang::De, "bottom", &Caps::WINDOWS), "Bottom", "one TMOP does not know keeps its name");
    }

    /// The metric rows lay out with colour keying on and off and leave the settings alone
    /// until something is edited.
    #[test]
    fn metric_color_rows_draw_without_changing_settings() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        let mut g = settings::Graphs::default();
        g.metric_colors.insert("cpu".into(), "#112233".into());
        for keyed in [true, false] {
            g.color_keyed = keyed;
            let before = g.clone();
            let mut changed = true;
            ctx.run_ui(egui::RawInput::default(), |root| {
                egui::CentralPanel::default().show(root, |ui| changed = {
                    let shown = MetricColors::from_map(&g.metric_colors);
                    metric_color_rows(ui, &theme::DARK, Lang::En, &mut g, shown)
                });
            }).drop_without_applying_deltas();
            assert!(!changed);
            assert_eq!(g, before);
        }
    }

    /// The display font picker lays out while the families are being listed, with them, and
    /// for a saved font that isn't installed, and leaves the settings alone.
    #[test]
    fn display_font_row_draws_without_changing_settings() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, None);
        let list = ["Arial".to_string(), "Consolas".to_string()];
        for (font, families, missing) in [("Michroma", None, false), ("Arial", Some(&list[..]), false), ("Nope Sans", Some(&list[..]), true)] {
            let mut a = settings::Appearance { display_font: font.into(), ..Default::default() };
            let before = a.clone();
            let mut changed = true;
            ctx.run_ui(egui::RawInput::default(), |root| {
                egui::CentralPanel::default().show(root, |ui| changed = display_font_row(ui, &theme::DARK, Lang::En, &mut a, families, missing));
            }).drop_without_applying_deltas();
            assert!(!changed);
            assert_eq!(a, before);
        }
    }

    /// Section cards stack their rows, record where they start and take a hint line without
    /// changing the value they show.
    #[test]
    fn sections_stack_rows() {
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        let mut sections = Sections::default();
        let (mut on, mut changed) = (true, true);
        ctx.run_ui(egui::RawInput::default(), |root| {
            egui::CentralPanel::default().show(root, |ui| {
                section(ui, &theme::DARK, &mut sections, "Appearance", |ui| {
                    changed = toggle_row_hint(ui, &theme::DARK, &mut on, "Visual bloom", "A long hint that wraps onto a second line when the row is narrow enough to need it.");
                    note(ui, &theme::DARK, "C:\\Users\\x\\settings.json");
                });
                section(ui, &theme::DARK, &mut sections, "", |ui| hint(ui, &theme::DARK, "About"));
            });
        }).drop_without_applying_deltas();
        assert!(!changed && on);
        assert_eq!(sections.tops.len(), 2);
        assert!(sections.tops[0] < sections.tops[1]);
    }

    #[test]
    fn release_notes_url_names_the_version_tag() {
        assert_eq!(release_notes_url("0.13.0"), "https://github.com/tekikaito/tmop/releases/tag/v0.13.0");
    }

    /// The About links lay out and open nothing until clicked.
    #[test]
    fn about_links_draw_without_opening_anything() {
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        let out = ctx.run_ui(egui::RawInput::default(), |root| {
            egui::CentralPanel::default().show(root, |ui| about_links(ui, &theme::DARK, Lang::En));
        });
        assert!(out.platform_output.commands.is_empty());
        out.drop_without_applying_deltas();
    }

    #[test]
    fn sections_are_found_by_name() {
        let w = Caps::WINDOWS;
        assert_eq!(section_index("graphs", &w), Some(1));
        assert_eq!(section_index("alerts", &w), Some(3));
        assert_eq!(section_index(" About ", &w), Some(12));
        assert_eq!(section_index("assistant", &w), Some(10));
        assert_eq!(section_index("history", &w), Some(8));
        assert_eq!(section_index("nope", &w), None);
        // The Windows-only sections take a spelling without spaces for --settings-section=.
        assert_eq!(section_index("notification-area", &w), Some(6));
        assert_eq!(section_index("Notification area", &w), Some(6));
        assert_eq!(section_index("task-manager", &w), Some(7));
        // The index counts the cards this OS shows, so a later section is found where it is drawn.
        let linux = Caps::LINUX;
        assert_eq!(section_index("notification-area", &linux), None);
        assert_eq!(section_index("history", &linux), Some(6));
        assert_eq!(section_index("skins-and-files", &linux), Some(8));
        assert_eq!(section_index("about", &linux), Some(9));
    }

    /// The accent swatches lay out and change nothing until clicked; the active entry follows the
    /// scroll position.
    #[test]
    fn accent_row_and_section_list() {
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        for accent in ["", "#8B9CFF", "#123456"] {
            let mut a = settings::Appearance { accent: accent.into(), ..Default::default() };
            let before = a.clone();
            let mut changed = true;
            ctx.run_ui(egui::RawInput::default(), |root| {
                egui::CentralPanel::default().show(root, |ui| changed = accent_row(ui, &theme::DARK, Lang::En, &mut a, theme::DARK.accent));
            }).drop_without_applying_deltas();
            assert!(!changed);
            assert_eq!(a, before);
        }
        let tops = [100.0, 400.0, 700.0, 900.0];
        assert_eq!(active_section(&tops, 100.0, false, None), 0);
        assert_eq!(active_section(&tops, 390.0, false, None), 1);
        assert_eq!(active_section(&tops, 5000.0, false, None), 3);
        assert_eq!(active_section(&tops, 500.0, true, None), 3, "the end of the scroll shows the last entry");
        assert_eq!(active_section(&tops, 500.0, true, Some(2)), 2, "or the one that was clicked");
    }
}
