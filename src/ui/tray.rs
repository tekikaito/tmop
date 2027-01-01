//! Keeping TMOP in the notification area: hiding and showing the main window (in
//! `App::logic`, which eframe also runs while the window is hidden), the Settings section with
//! the shortcut capture and "Start with Windows". The pieces without a window are in
//! [`crate::tray`].
//!
//! While the window is hidden and no popout is open, TMOP draws nothing and asks for no
//! repaints; sampling slows down to every 5 s unless the flight recorder is writing a
//! recording ([`crate::tray::hidden_interval`]), so the flight recorder's ring and timeline go
//! on; the per-process network counters and GPU detail stop. The CPU, memory and temperature
//! alerts ([`crate::alerts`]) run on the sampler thread and see every sample: their hold time
//! is measured between sample times, so at 5 s they fire at most one interval late and never
//! early. Container alerts go out as desktop notifications as they come, and the daily update
//! check still runs. The tray icon, the shortcut and a second start wake it.
//!
//! Hiding cancels the close, so `App::on_exit` (Docker terminals, recording, settings) runs
//! only on a real exit: Exit in the icon's menu, `TMOP --exit` and [`App::quit`] (see
//! [`crate::tray::Action::ends_tmop`]).

use super::settings_page::{note, row_hint, toggle_row_hint};
use super::theme::Palette;
use super::widgets::{self, Button, ButtonSize};
use super::{App, Page};
use crate::settings;
use crate::tray::autostart::{self, RunStore};
use crate::tray::{self, Action, Capture, Event, Shortcut, ShortcutError, Visibility};
use crate::i18n::Lang;
use crate::tr;
use eframe::egui::{self, ViewportCommand};
use std::time::{Duration, Instant};

pub struct TrayUi {
    /// `None` where there is no tray: another OS, or the popout-only window.
    tray: Option<tray::Tray>,
    pub vis: Visibility,
    /// The main window, for cloaking it during a `--tray` start.
    hwnd: isize,
    cloaked: bool,
    /// Why the icon could not be added.
    icon_error: Option<String>,
    /// The shortcut Windows has given TMOP.
    registered: Option<Shortcut>,
    /// Why the shortcut is not registered, or what to press.
    shortcut_message: Option<ShortcutNote>,
    /// The shortcut field is waiting for keys.
    capturing: bool,
    was_minimized: bool,
    /// The window was just shown and is brought to the front in the next pass.
    focus_pending: bool,
    autostart: autostart::State,
    autostart_read_at: Instant,
    autostart_message: Option<autostart::SetError>,
    /// Another TMOP has the tray (see [`crate::tray::owns_tray`]): this one shows a note.
    other_copy: bool,
    /// A `--replacing` start whose predecessor still holds the shortcut tries again.
    shortcut_retry: Option<(Shortcut, tray::Retry)>,
    /// Sampling was paused for a while the window was hidden (see `Action::Show`).
    unsampled: bool,
    /// The words of the icon's menu, also while there is no icon.
    words: tray::MenuWords,
}

/// What is said under the shortcut row.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ShortcutNote {
    Failed(Shortcut, ShortcutError),
    /// A key without Ctrl, Alt or the Windows key.
    NeedsModifier(egui::Key),
    Unsupported(egui::Key),
}

impl ShortcutNote {
    fn text(&self, lang: Lang) -> String {
        match self {
            ShortcutNote::Failed(s, ShortcutError::NotUsable) => tr!(lang, shortcut_not_usable, shortcut = widgets::keys(lang, &s.label())),
            ShortcutNote::Failed(s, ShortcutError::Taken) => tr!(lang, shortcut_taken, shortcut = widgets::keys(lang, &s.label())),
            ShortcutNote::Failed(_, ShortcutError::System(e)) => tr!(lang, shortcut_failed, error = e.as_str()),
            ShortcutNote::NeedsModifier(key) => tr!(lang, shortcut_needs_modifier, key = key.name()),
            ShortcutNote::Unsupported(key) => tr!(lang, shortcut_unsupported, key = key.name()),
        }
    }
}

/// What is said under "Start with Windows", if anything.
fn autostart_text(lang: Lang, state: &autostart::State) -> Option<String> {
    use autostart::State;
    match state {
        State::Off | State::On { approved: true } => None,
        State::On { approved: false } => Some(tr!(lang, autostart_switched_off).into()),
        State::Stale { path, exists: true } => Some(tr!(lang, autostart_other_copy, path = path.display().to_string())),
        State::Stale { path, exists: false } => Some(tr!(lang, autostart_gone, path = path.display().to_string())),
    }
}

fn autostart_error(lang: Lang, e: &autostart::SetError) -> String {
    use autostart::SetError;
    match e {
        SetError::NotKept => tr!(lang, autostart_not_kept).into(),
        SetError::NotRemoved => tr!(lang, autostart_not_removed).into(),
        SetError::System(e) => tr!(lang, autostart_failed, error = e.as_str()),
    }
}

/// The words of the icon's menu.
fn menu_words(lang: Lang) -> tray::MenuWords {
    tray::MenuWords { open: tr!(lang, tray_open), exit: tr!(lang, exit) }
}

/// This copy's part in tray mode, decided at start-up.
#[derive(Clone, Copy, Debug, Default)]
pub struct Role {
    /// The primary copy: the tray icon and the shortcut are this TMOP's (when switched on).
    pub owns_tray: bool,
    /// Another TMOP is the primary copy; the Settings section says so.
    pub other_copy: bool,
    /// The start takes the place of an exiting TMOP (`--replacing`).
    pub replacing: bool,
}

/// The real Run key; none off Windows.
fn run_store() -> Option<Box<dyn RunStore>> {
    #[cfg(windows)]
    return Some(Box::new(autostart::Registry));
    #[cfg(not(windows))]
    None
}

/// What the Settings section says when another process holds the hand-off pipe. That process
/// may be an older TMOP (also the one Task Manager replacement starts), which has no tray
/// settings, so the text claims nothing about what it can do.
fn other_copy_note(lang: Lang, keep_running: bool) -> &'static str {
    if keep_running {
        tr!(lang, tray_other_copy_icon)
    } else {
        tr!(lang, tray_other_copy)
    }
}

fn exe() -> std::path::PathBuf {
    crate::taskmgr::this_exe()
}

fn read_autostart() -> autostart::State {
    run_store().map(|s| autostart::state(s.as_ref(), &exe(), |p| std::fs::canonicalize(p).ok())).unwrap_or(autostart::State::Off)
}

impl TrayUi {
    /// Sets up the icon and the shortcut as `s` asks, when `role.owns_tray`. `start_hidden`:
    /// `--tray`.
    pub fn new(ctx: &egui::Context, hwnd: isize, s: &settings::Tray, role: Role, start_hidden: bool, lang: Lang) -> Self {
        let mut ui = TrayUi {
            tray: None,
            vis: Visibility::new(false),
            hwnd,
            cloaked: false,
            icon_error: None,
            registered: None,
            shortcut_message: None,
            capturing: false,
            was_minimized: false,
            focus_pending: false,
            autostart: autostart::State::Off,
            autostart_read_at: Instant::now(),
            autostart_message: None,
            other_copy: role.other_copy,
            shortcut_retry: None,
            unsampled: false,
            words: menu_words(lang),
        };
        if !role.owns_tray {
            return ui;
        }
        let wake = ctx.clone();
        ui.tray = Some(tray::Tray::new(move || wake.request_repaint()));
        ui.set_language(lang);
        ui.autostart = read_autostart();
        if s.keep_running {
            ui.set_icon(true);
            if s.shortcut_enabled {
                let shortcut = Shortcut::parse(&s.shortcut);
                if !ui.register(shortcut) && role.replacing {
                    // The TMOP this one replaces may still hold it for a moment.
                    if let Some(s) = shortcut.filter(Shortcut::is_valid) {
                        ui.shortcut_message = None;
                        ui.shortcut_retry = Some((s, tray::Retry::new(Instant::now(), tray::CLAIM_RETRY)));
                    }
                }
            }
        }
        if start_hidden && ui.keeps_running(s) {
            tray::cloak(hwnd, true);
            ui.cloaked = true;
            ui.vis = Visibility::new(true);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        ui
    }

    /// Tray mode is on and the icon is there to bring the window back.
    pub fn keeps_running(&self, s: &settings::Tray) -> bool {
        s.keep_running && self.tray.as_ref().is_some_and(|t| t.has_icon())
    }

    /// The words of the icon's menu in `lang`.
    pub fn set_language(&mut self, lang: Lang) {
        self.words = menu_words(lang);
        if let Some(t) = &mut self.tray {
            t.set_words(self.words);
        }
    }

    /// The words the icon's menu has now, or would have with an icon.
    pub fn words(&self) -> tray::MenuWords {
        self.words
    }

    fn set_icon(&mut self, on: bool) -> bool {
        let Some(t) = &mut self.tray else { return false };
        match t.set_icon(on) {
            Ok(()) => {
                self.icon_error = None;
                true
            }
            Err(e) => {
                self.icon_error = Some(e);
                false
            }
        }
    }

    /// Registers `shortcut` (`None`: unregisters). Returns whether it is registered now.
    fn register(&mut self, shortcut: Option<Shortcut>) -> bool {
        let Some(t) = &mut self.tray else { return false };
        self.registered = None;
        let Some(s) = shortcut.filter(Shortcut::is_valid) else {
            let _ = t.set_shortcut(None);
            return false;
        };
        match t.set_shortcut(Some(&s)) {
            Ok(()) => {
                self.registered = Some(s);
                self.shortcut_message = None;
                true
            }
            Err(e) => {
                self.shortcut_message = Some(ShortcutNote::Failed(s, e));
                false
            }
        }
    }

    /// Stops a capture that is no longer on screen, giving the old shortcut back.
    pub fn end_capture(&mut self, s: &settings::Tray) {
        if self.capturing {
            self.capturing = false;
            self.shortcut_message = None;
            if s.keep_running && s.shortcut_enabled {
                self.register(Shortcut::parse(&s.shortcut));
            }
        }
    }

    /// The shortcut field is waiting for keys (TMOP's own shortcuts wait meanwhile).
    pub fn capturing(&self) -> bool {
        self.capturing
    }

    /// Removes the icon and the shortcut (TMOP is exiting).
    pub fn shut_down(&mut self) {
        self.register(None);
        self.set_icon(false);
        self.tray = None;
    }
}

impl App {
    /// Per pass, shown or hidden: the window's close and minimize, the tray icon and the
    /// shortcut, and launches handed over by later copies.
    pub fn window_logic(&mut self, ctx: &egui::Context) {
        if self.tray_ui.focus_pending && !self.tray_ui.vis.hidden {
            self.tray_ui.focus_pending = false;
            // When Windows refuses, the taskbar button flashes, as it should. There is no
            // fallback to `ViewportCommand::Focus`: winit forces the foreground with a
            // synthetic Alt key press.
            tray::bring_to_front(self.tray_ui.hwnd);
        }
        self.retry_shortcut(ctx);
        let lang = self.lang();
        self.tray_ui.set_language(lang);
        let mut events = self.tray_ui.tray.as_ref().map(|t| t.events()).unwrap_or_default();
        if let Some(message) = self.replace.take_request() {
            // `--opaque` from a later start (#291): the option off, saved; opaque at once.
            if message == tray::OPAQUE_REQUEST && crate::platform::transparency::opaque_request(&mut self.settings.appearance, crate::platform::OS) {
                self.save_settings();
            }
            match tray::request_event(&message) {
                Some(Event::SecondStart) => {
                    if let Some(page) = tray::requested_page(&message) {
                        self.open_page(Page::from_id_on(page, &self.caps));
                    }
                    events.push(Event::SecondStart);
                }
                Some(e) => events.push(e),
                None => {}
            }
        }
        if self.tray_ui.tray.is_some() {
            let (close, minimized) = ctx.input(|i| (i.viewport().close_requested(), i.viewport().minimized == Some(true)));
            if close {
                events.push(Event::CloseRequested);
            }
            if minimized && !self.tray_ui.was_minimized {
                events.push(Event::Minimized);
            }
            self.tray_ui.was_minimized = minimized;
        }
        let keep = self.tray_ui.keeps_running(&self.settings.tray);
        for e in events {
            let action = if self.tray_ui.tray.is_some() {
                self.tray_ui.vis.on(e, keep)
            } else {
                match e {
                    Event::SecondStart => Action::Show,
                    Event::Exit => Action::Exit,
                    _ => Action::Nothing,
                }
            };
            self.apply_window_action(ctx, action);
        }
        if self.tray_ui.vis.hidden && !self.popout_open {
            let interval = tray::hidden_interval(self.interval(), self.recorder.is_recording());
            self.tray_ui.unsampled |= interval.is_none();
            self.set_sample_interval(interval);
            // Container alerts go out as they come, not as a burst of toasts at the next Show.
            self.docker.notify_while_hidden(self.lang());
        }
    }

    /// A `--replacing` start: registers the shortcut again until the TMOP it replaces has let
    /// go of it, and reports "taken" only after the last try.
    fn retry_shortcut(&mut self, ctx: &egui::Context) {
        let Some((shortcut, mut retry)) = self.tray_ui.shortcut_retry.take() else { return };
        let s = &self.settings.tray;
        // The user changed something in the meantime: that wins.
        if self.tray_ui.capturing || self.tray_ui.registered.is_some() || !s.keep_running || !s.shortcut_enabled || Shortcut::parse(&s.shortcut) != Some(shortcut) {
            return;
        }
        let now = Instant::now();
        match retry.attempt(now) {
            tray::Attempt::Wait => {
                ctx.request_repaint_after(retry.wait(now));
                self.tray_ui.shortcut_retry = Some((shortcut, retry));
            }
            tray::Attempt::Try => {
                if !self.tray_ui.register(Some(shortcut)) {
                    self.tray_ui.shortcut_message = None;
                    ctx.request_repaint_after(retry.wait(now));
                    self.tray_ui.shortcut_retry = Some((shortcut, retry));
                }
            }
            tray::Attempt::Last => {
                self.tray_ui.register(Some(shortcut));
            }
        }
    }

    /// Ends TMOP (File → Exit, an update, a restart as administrator), also in tray mode, where
    /// a plain close only hides the window.
    pub fn quit(&mut self, ctx: &egui::Context) {
        let keep = self.tray_ui.keeps_running(&self.settings.tray);
        let action = self.tray_ui.vis.on(Event::Exit, keep);
        self.apply_window_action(ctx, action);
    }

    fn apply_window_action(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Nothing | Action::Close => {}
            Action::HideInsteadOfClose => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_window(ctx);
            }
            Action::Hide => self.hide_window(ctx),
            Action::Show => {
                if std::mem::take(&mut self.tray_ui.cloaked) {
                    tray::cloak(self.tray_ui.hwnd, false);
                }
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                // The window is shown at the end of this pass; it comes to the front in the next.
                self.tray_ui.focus_pending = true;
                if std::mem::take(&mut self.tray_ui.unsampled) {
                    // Paused while hidden: the next sample is compared with one from before, and
                    // would list every process start and exit in between at the time of this Show.
                    self.recorder.resync_processes();
                }
                self.set_sample_interval(self.interval());
                self.sampler.refresh();
                ctx.request_repaint();
            }
            Action::Exit => {
                ctx.send_viewport_cmd(ViewportCommand::Close);
                ctx.request_repaint();
            }
        }
    }

    fn hide_window(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        self.tray_ui.end_capture(&self.settings.tray);
        // Nothing shows them now; the next shown frame turns them back on where needed.
        crate::process::netio::set_wanted(false);
        crate::metrics::set_gpu_detail(false);
        crate::metrics::drive_temp::set_wanted(false);
    }

    /// The Settings section.
    pub fn tray_section(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.lang();
        if self.tray_ui.other_copy {
            note(ui, pal, other_copy_note(lang, self.settings.tray.keep_running));
            ui.add_space(8.0);
            return;
        }
        if self.tray_ui.autostart_read_at.elapsed() > Duration::from_secs(2) {
            self.tray_ui.autostart = read_autostart();
            self.tray_ui.autostart_read_at = Instant::now();
        }
        let mut on = self.tray_ui.keeps_running(&self.settings.tray);
        let explain = tr!(lang, tray_keep_running_hint);
        if toggle_row_hint(ui, pal, &mut on, tr!(lang, tray_keep_running), explain) {
            self.set_keep_running(on);
        }
        ui.spacing_mut().item_spacing.y = 4.0;
        if let Some(e) = &self.tray_ui.icon_error {
            ui.add_space(4.0);
            note(ui, pal, &tr!(lang, tray_icon_failed, error = e.as_str()));
        }
        if on && self.tray_ui.icon_error.is_none() {
            ui.add_space(4.0);
            note(ui, pal, tr!(lang, tray_icon_hint));
        }
        if on {
            self.shortcut_row(ui, pal);
        }
        if on || self.tray_ui.autostart.has_entry() {
            self.autostart_row(ui, pal, on);
        }
        ui.add_space(8.0);
    }

    fn set_keep_running(&mut self, on: bool) {
        if on {
            if !self.tray_ui.set_icon(true) {
                return;
            }
            self.settings.tray.keep_running = true;
            if self.settings.tray.shortcut_enabled {
                self.tray_ui.register(Shortcut::parse(&self.settings.tray.shortcut));
            }
        } else {
            self.settings.tray.keep_running = false;
            self.tray_ui.capturing = false;
            self.tray_ui.register(None);
            self.tray_ui.set_icon(false);
            // Starting hidden at sign-in makes no sense without the icon.
            if self.tray_ui.autostart.has_entry() {
                self.set_autostart(false);
            }
        }
        self.settings_dirty = true;
    }

    fn shortcut_row(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let lang = self.lang();
        let ctx = ui.ctx().clone();
        if self.tray_ui.capturing {
            self.capture_keys(&ctx);
        }
        let stored = Shortcut::parse(&self.settings.tray.shortcut);
        let mut enabled = self.tray_ui.registered.is_some();
        let (mut toggled, mut field) = (false, false);
        let explain = tr!(lang, tray_shortcut_hint);
        row_hint(ui, pal, tr!(lang, tray_shortcut), explain, |ui| {
            toggled = ui.add_enabled_ui(stored.is_some() && !self.tray_ui.capturing, |ui| widgets::toggle(ui, &mut enabled, pal).changed()).inner;
            let text = if self.tray_ui.capturing {
                tr!(lang, tray_shortcut_press).to_string()
            } else {
                stored.map(|s| widgets::keys(lang, &s.label())).unwrap_or_else(|| tr!(lang, tray_shortcut_choose).into())
            };
            let button = if self.tray_ui.capturing { Button::primary(&text) } else { Button::new(&text) };
            field = button.size(ButtonSize::Medium).show(ui, pal).clicked();
        });
        if field {
            if self.tray_ui.capturing {
                self.tray_ui.end_capture(&self.settings.tray);
            } else {
                // The current shortcut is let go, so pressing it again can be captured.
                self.tray_ui.register(None);
                self.tray_ui.capturing = true;
                self.tray_ui.shortcut_message = None;
            }
        }
        if toggled {
            self.settings.tray.shortcut_enabled = enabled && self.tray_ui.register(stored);
            if !enabled {
                self.tray_ui.register(None);
                self.tray_ui.shortcut_message = None;
            }
            self.settings_dirty = true;
        }
        if let Some(m) = &self.tray_ui.shortcut_message {
            note(ui, pal, &m.text(lang));
        }
    }

    /// Reads this frame's key presses into the shortcut field.
    fn capture_keys(&mut self, ctx: &egui::Context) {
        let press = ctx.input(|i| i.events.iter().find_map(|e| match e {
            egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
            _ => None,
        }));
        let Some((key, mods)) = press else { return };
        ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_))));
        match Shortcut::capture(key, mods, tray::win_key_down()) {
            Capture::Done(s) => {
                self.tray_ui.capturing = false;
                self.settings.tray.shortcut = s.to_setting();
                // Choosing a combination means using it, if Windows lets TMOP have it.
                self.settings.tray.shortcut_enabled = self.tray_ui.register(Some(s));
                self.settings_dirty = true;
            }
            Capture::Cancel => self.tray_ui.end_capture(&self.settings.tray),
            Capture::NeedsModifier => self.tray_ui.shortcut_message = Some(ShortcutNote::NeedsModifier(key)),
            Capture::Unsupported => self.tray_ui.shortcut_message = Some(ShortcutNote::Unsupported(key)),
        }
    }

    fn autostart_row(&mut self, ui: &mut egui::Ui, pal: &Palette, keep_running: bool) {
        let lang = self.lang();
        let state = self.tray_ui.autostart.clone();
        let mut on = state.has_entry();
        let explain = tr!(lang, autostart_hint);
        let changed = ui.add_enabled_ui(keep_running || on, |ui| toggle_row_hint(ui, pal, &mut on, tr!(lang, autostart), explain)).inner;
        if changed {
            self.set_autostart(on);
        }
        if let Some(text) = autostart_text(lang, &self.tray_ui.autostart) {
            note(ui, pal, &text);
            if matches!(self.tray_ui.autostart, autostart::State::Stale { .. }) && keep_running {
                ui.add_space(4.0);
                if Button::new(tr!(lang, autostart_this_copy)).size(ButtonSize::Medium).show(ui, pal).clicked() {
                    self.set_autostart(true);
                }
            }
        }
        if let Some(m) = &self.tray_ui.autostart_message {
            note(ui, pal, &autostart_error(lang, m));
        }
    }

    fn set_autostart(&mut self, on: bool) {
        let lang = self.lang();
        let Some(mut store) = run_store() else { return };
        let result = autostart::set(store.as_mut(), on, &exe(), |p| std::fs::canonicalize(p).ok());
        self.tray_ui.autostart_message = result.as_ref().err().cloned();
        self.tray_ui.autostart = read_autostart();
        self.tray_ui.autostart_read_at = Instant::now();
        self.status = match result {
            Ok(_) if on => tr!(lang, autostart_on).into(),
            Ok(_) => tr!(lang, autostart_off).into(),
            Err(e) => autostart_error(lang, &e),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_copy_note_does_not_claim_settings_live_elsewhere() {
        for keep in [false, true] {
            let t = other_copy_note(Lang::En, keep);
            assert!(t.contains("possibly an older version"), "{t}");
            assert!(t.contains("start this") && t.contains("again"), "{t}");
            assert!(!t.contains("changed there") && !t.contains("Change these settings in that"), "{t}");
        }
    }

    #[test]
    fn the_icon_hint_names_the_chevron() {
        let hint = tr!(Lang::En, tray_icon_hint);
        assert!(hint.contains("hidden icons (^)") && hint.contains("Drag it"));
    }

    /// The words outside the window: the menu of the icon, and a shortcut with the names the keys have on the keyboard.
    #[test]
    fn the_menu_and_the_keys_follow_the_language() {
        assert_eq!(menu_words(Lang::En), tray::MenuWords::default());
        assert_eq!(menu_words(Lang::De), tray::MenuWords { open: "TMOP \u{f6}ffnen", exit: "Beenden" });
        assert_eq!(widgets::keys(Lang::En, "Ctrl + Alt + Shift + Del"), "Ctrl + Alt + Shift + Del");
        assert_eq!(widgets::keys(Lang::De, "Ctrl + Alt + Shift + Del"), "Strg + Alt + Umschalt + Entf");
    }

    /// Each reason and each state has a text of its own, with what the system said and the path in it.
    #[test]
    fn why_a_shortcut_or_the_start_entry_is_not_there() {
        use autostart::{SetError, State};
        let s = Shortcut::parse("Ctrl+Alt+T").unwrap();
        let en = |n: ShortcutNote| n.text(Lang::En);
        let system = || ShortcutError::System("made-up reason".into());
        assert_eq!(en(ShortcutNote::Failed(s, ShortcutError::NotUsable)), "Ctrl + Alt + T cannot be used as a shortcut.");
        assert_eq!(en(ShortcutNote::Failed(s, ShortcutError::Taken)), "Ctrl + Alt + T is taken: another program or Windows itself uses it. Choose another combination.");
        assert_eq!(ShortcutNote::Failed(s, ShortcutError::Taken).text(Lang::De), "Strg + Alt + T ist belegt: Ein anderes Programm oder Windows selbst verwendet diese Kombination. Eine andere w\u{e4}hlen.");
        assert_eq!(en(ShortcutNote::NeedsModifier(egui::Key::T)), "T alone is not a shortcut: hold Ctrl, Alt or the Windows key with it.");
        assert!(en(ShortcutNote::Unsupported(egui::Key::T)).starts_with("T cannot be used. Use a letter"));
        let stale = |exists| State::Stale { path: r"D:\Old\TMOP.exe".into(), exists };
        for lang in Lang::ALL {
            assert!(ShortcutNote::Failed(s, system()).text(lang).replace('\u{ff1a}', ": ").ends_with(": made-up reason"));
            assert!(autostart_error(lang, &SetError::System("made-up reason".into())).replace('\u{ff1a}', ": ").ends_with(": made-up reason"));
            assert_ne!(autostart_error(lang, &SetError::NotKept), autostart_error(lang, &SetError::NotRemoved));
            assert_eq!([State::Off, State::On { approved: true }].map(|s| autostart_text(lang, &s)), [None, None]);
        }
        assert!(autostart_text(Lang::En, &State::On { approved: false }).unwrap().contains("Startup apps"));
        assert!(autostart_text(Lang::En, &stale(false)).unwrap().contains(r"D:\Old\TMOP.exe, which no longer exists"));
        assert_eq!(autostart_text(Lang::En, &stale(true)).unwrap(), r"Windows starts another copy of TMOP: D:\Old\TMOP.exe");
    }
}
