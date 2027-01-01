//! The update check in the UI: the Settings rows (General), the start-up check and the "new
//! version" dialog. The network and file work is in [`crate::update`].

use crate::i18n::Lang;
use crate::{tr, tr_pieces};
use super::kit::{self, DialogButton};
use super::settings_page::{hint, note, toggle_row_hint};
use super::theme::{self, Palette};
use super::widgets::{self, Button, ButtonSize, Icon};
use super::App;
use crate::pro::Loader;
use crate::settings::General;
use crate::update::{self, Method, Release};
use eframe::egui::{self, RichText};
use super::widgets::ScrollArea029 as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct UpdateUi {
    check: Loader<Option<Release>>,
    /// The running check was asked for in Settings: report "up to date" and errors, and offer
    /// even a skipped version.
    manual: bool,
    /// The result of the last check in this session, shown in Settings.
    result: Option<Checked>,
    /// The release the dialog offers.
    offer: Option<Release>,
    /// The Windows update in progress; on success the exe to start.
    install: Loader<PathBuf>,
    /// Download progress of `install` (bytes done, total).
    progress: Arc<Mutex<(u64, u64)>>,
    /// When [`UpdateUi::check_on_start`] last looked whether a check is due.
    looked_at: Option<Instant>,
}

/// What the last check found.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Checked {
    Available(String),
    Newest,
    Failed(String),
}

fn checked_text(lang: Lang, found: &Checked) -> String {
    match found {
        Checked::Available(version) => tr!(lang, updates_available, version = version.as_str()),
        Checked::Newest => tr!(lang, updates_newest, version = update::current_version().to_string()),
        Checked::Failed(e) => tr!(lang, updates_failed, error = e.as_str()),
    }
}

/// How to update a TMOP that does not replace itself, for the dialog.
fn instructions(lang: Lang, method: Method, repo: &str) -> String {
    match method {
        Method::InPlace => String::new(),
        Method::InstallCommand => tr!(lang, update_how_command).into(),
        Method::Homebrew => tr!(lang, update_how_homebrew).into(),
        Method::Scoop => tr!(lang, update_how_scoop).into(),
        Method::Winget => tr!(lang, update_how_winget).into(),
        Method::Nix => tr!(lang, update_how_nix, repo = repo),
        Method::SystemPackage => tr!(lang, update_how_package).into(),
    }
}

/// How often a running TMOP (one that stays in the notification area for days) looks whether
/// the daily check is due.
pub const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);

/// Whether it is time to look again (never looked: yes).
fn look_due(looked_at: Option<Instant>, now: Instant) -> bool {
    looked_at.is_none_or(|t| now.saturating_duration_since(t) >= LOOK_EVERY)
}

impl UpdateUi {
    /// Starts a check of `general`'s update repository unless one is running.
    pub fn start_check(&mut self, general: &General, manual: bool) {
        if self.check.is_loading() {
            return;
        }
        self.manual = manual;
        let repo = update::repo(&general.update_repo).to_string();
        self.check.start(move || update::check(&repo));
    }

    /// The start-up check: only when switched on and a day has passed since the last one.
    pub fn check_on_start(&mut self, general: &General) {
        self.looked_at = Some(Instant::now());
        if general.check_for_updates && update::due(general.update_last_check, update::now_secs()) {
            self.start_check(general, false);
        }
    }

    /// While TMOP runs, shown or hidden in the notification area: once an hour it looks whether
    /// the daily check is due, so a TMOP that never restarts still checks once a day.
    pub fn check_while_running(&mut self, general: &General) {
        if look_due(self.looked_at, Instant::now()) {
            self.check_on_start(general);
        }
    }

    fn start_install(&mut self, release: Release) {
        let progress = self.progress.clone();
        *progress.lock().unwrap_or_else(|e| e.into_inner()) = (0, 0);
        self.install.start(move || install(&release, progress));
    }

    /// Once after an install has succeeded: the start of the new version. A failed one stays in the dialog,
    /// which shows the error.
    fn next_version(&mut self) -> Option<std::process::Command> {
        if !self.install.poll() {
            return None;
        }
        self.install.ok().map(|exe| new_version(exe))
    }
}

#[cfg(windows)]
fn install(release: &Release, progress: Arc<Mutex<(u64, u64)>>) -> Result<PathBuf, String> {
    update::install(release, move |done, total| {
        if let Ok(mut p) = progress.lock() {
            *p = (done, total);
        }
    })
}

#[cfg(not(windows))]
fn install(_: &Release, _: Arc<Mutex<(u64, u64)>>) -> Result<PathBuf, String> {
    Err("TMOP updates itself only on Windows".into())
}

/// The rows in Settings → General. Returns true when a setting changed.
pub fn settings_rows(ui: &mut egui::Ui, pal: &Palette, lang: Lang, general: &mut General, u: &mut UpdateUi) -> bool {
    let mut changed = toggle_row_hint(ui, pal, &mut general.check_for_updates, tr!(lang, updates_on_start), tr!(lang, updates_on_start_hint));
    if changed {
        u.check_on_start(general);
    }
    ui.add_space(4.0);
    let busy = u.check.is_loading();
    let mut now = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
        ui.add_enabled_ui(!busy, |ui| now = Button::new(tr!(lang, updates_check_now)).size(ButtonSize::Medium).icon(Icon::Refresh).show(ui, pal).clicked());
        let text = if busy { tr!(lang, updates_asking).to_string() } else { u.result.as_ref().map(|r| checked_text(lang, r)).unwrap_or_default() };
        if !text.is_empty() {
            note(ui, pal, &text);
        }
    });
    if now {
        u.start_check(general, true);
    }
    changed |= update_source_row(ui, pal, lang, general);
    ui.add_space(8.0);
    changed
}

/// "Update source": the GitHub repository updates come from, for forks of TMOP.
fn update_source_row(ui: &mut egui::Ui, pal: &Palette, lang: Lang, general: &mut General) -> bool {
    ui.add_space(6.0);
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
        ui.label(RichText::new(tr!(lang, updates_source)).font(theme::ui(13.0)).color(pal.text));
        let edit = widgets::text_edit(egui::TextEdit::singleline(&mut general.update_repo).hint_text(update::RELEASE_REPO).desired_width(220.0 + 8.0).font(theme::mono(12.0)), true);
        changed = ui.add(edit).changed();
        if !general.update_repo.trim().is_empty() && Button::ghost(tr!(lang, reset)).size(ButtonSize::Small).show(ui, pal).clicked() {
            general.update_repo.clear();
            changed = true;
        }
    });
    let entry = general.update_repo.trim();
    let text = if entry.is_empty() {
        tr!(lang, updates_source_default, repo = (update::RELEASE_REPO).to_string())
    } else if update::valid_repo(entry) {
        tr!(lang, updates_source_fork, repo = entry.to_string())
    } else {
        tr!(lang, updates_source_bad, repo = (update::RELEASE_REPO).to_string())
    };
    hint(ui, pal, &text);
    if changed {
        // Another repository has other releases: the daily check starts over, and a version
        // skipped in the old one isn't hidden in the new one.
        general.update_last_check = 0;
        general.update_skipped.clear();
    }
    changed
}

/// Formats bytes as MB with one decimal.
fn mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
}

/// The start of the updated TMOP, which takes the place of this one.
fn new_version(exe: &std::path::Path) -> std::process::Command {
    let mut command = std::process::Command::new(exe);
    // The variable, not `--replacing`: a newer version from before tray mode would reject the option and
    // not start (see `tray::REPLACING_ENV`).
    command.env(crate::tray::REPLACING_ENV, "1");
    // This TMOP has taken it out of its environment, so the new one would not find it there.
    crate::assistant::keystore::hand_on(&mut command);
    command
}

impl App {
    /// Per-frame work: finished checks and installs.
    pub fn updates_poll(&mut self, ctx: &egui::Context) {
        let lang = self.lang();
        let u = &mut self.updates;
        if u.check.poll() {
            match u.check.get() {
                Some(Ok(found)) => {
                    self.settings.general.update_last_check = update::now_secs();
                    self.settings_dirty = true;
                    u.result = Some(match found {
                        Some(r) => Checked::Available(r.version.clone()),
                        None => Checked::Newest,
                    });
                    if let Some(r) = found {
                        if (u.manual || r.tag != self.settings.general.update_skipped) && !u.install.is_loading() {
                            u.offer = Some(r.clone());
                            // A fresh offer, without an earlier attempt's error.
                            u.install = Loader::default();
                        }
                    }
                }
                Some(Err(e)) => u.result = Some(Checked::Failed(e.to_string())),
                None => {}
            }
        }
        if let Some(mut next) = u.next_version() {
            self.save_settings();
            let not_started = Err(std::io::ErrorKind::PermissionDenied.into());
            match crate::platform::outside::through(crate::platform::outside::Request::Run(format!("{next:?}")), not_started, || next.spawn()) {
                Ok(_) => self.quit(ctx),
                Err(e) => {
                    self.updates.offer = None;
                    self.status = tr!(lang, update_start_again, error = e.to_string());
                }
            }
        }
        if self.updates.check.is_loading() || self.updates.install.is_loading() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// Opens the "new version" dialog for `release`, after an attempt that `failed`; the tests draw it.
    #[doc(hidden)]
    pub fn show_offer(&mut self, release: Release, failed: Option<String>) {
        self.updates.install = Loader::default();
        if let Some(e) = failed {
            self.updates.install.start(move || Err(e));
            while !self.updates.install.poll() {
                std::thread::yield_now();
            }
        }
        self.updates.offer = Some(release);
    }

    /// The "new version" dialog.
    pub fn updates_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(release) = self.updates.offer.clone() else { return };
        let lang = self.lang();
        let method = update::method(&release.repo);
        let installing = self.updates.install.is_loading();
        let error = self.updates.install.error().map(str::to_string);
        let (done, total) = *self.updates.progress.lock().unwrap_or_else(|e| e.into_inner());
        let notes = update::plain_notes(&release.notes);
        let accent = pal.accent;
        let buttons: Vec<DialogButton> = match &method {
            Method::InPlace => vec![DialogButton::Ghost(tr!(lang, update_skip)), DialogButton::Secondary(tr!(lang, update_later)), DialogButton::Primary(if error.is_some() { tr!(lang, try_again) } else { tr!(lang, update_now) })],
            Method::InstallCommand | Method::Homebrew | Method::Scoop | Method::Winget => vec![DialogButton::Ghost(tr!(lang, update_skip)), DialogButton::Secondary(tr!(lang, update_later)), DialogButton::Primary(tr!(lang, copy_command))],
            Method::Nix | Method::SystemPackage => vec![DialogButton::Ghost(tr!(lang, update_skip)), DialogButton::Primary(tr!(lang, update_later))],
        };
        let answer = kit::dialog(ctx, "update-available", |ui| {
            let body = tr!(lang, update_body, version = update::current_version().to_string());
            kit::dialog_header(ui, pal, Some((Icon::Refresh, accent)), &tr_pieces!(lang, update_title, version = release.version.as_str()), &body);
            ui.add_space(10.0);
            egui::Frame::new().fill(pal.card).corner_radius(6).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show_029(ui, [false, true], |ui| {
                    let text = if notes.is_empty() { tr!(lang, update_no_notes) } else { notes.as_str() };
                    ui.label(RichText::new(text).font(theme::ui(13.0)).color(pal.text_dim));
                });
            });
            ui.add_space(6.0);
            let page = ui.link(RichText::new(tr!(lang, update_page)).font(theme::ui(13.0)));
            if page.clicked() || page.clicked_with_open_in_background() {
                crate::platform::outside::browse(ui.ctx(), &release.page);
            }
            if let Some(cmd) = method.command(&release.repo) {
                ui.add_space(8.0);
                ui.label(RichText::new(instructions(lang, method, &release.repo)).font(theme::ui(13.0)).color(pal.text));
                ui.label(RichText::new(cmd).font(theme::mono(12.0)).color(pal.text));
            } else if method.hint_only() {
                ui.add_space(8.0);
                ui.label(RichText::new(instructions(lang, method, &release.repo)).font(theme::ui(13.0)).color(pal.text));
            }
            if installing {
                ui.add_space(8.0);
                let text = if total > 0 { tr!(lang, update_downloading_part, version = release.version.to_string(), done = mb(done).to_string(), total = mb(total).to_string()) } else { tr!(lang, update_downloading, version = release.version.to_string()) };
                ui.label(RichText::new(text).font(theme::ui(13.0)).color(pal.text_dim));
            } else if let Some(e) = &error {
                ui.add_space(8.0);
                ui.label(RichText::new(tr!(lang, update_failed, error = e.to_string())).font(theme::ui(13.0)).color(theme::status(pal).warn));
            }
            ui.add_space(12.0);
            ui.add_enabled_ui(!installing, |ui| kit::dialog_buttons(ui, pal, &buttons)).inner
        })
        .flatten()
        // Esc is "Later", unless the download is running (its buttons are off then, too).
        .or_else(|| (!installing && super::processes::key_once(ctx, egui::Key::Escape)).then_some(1));
        let Some(i) = answer else { return };
        match i {
            0 => {
                self.settings.general.update_skipped = release.tag.clone();
                self.settings_dirty = true;
                self.updates.offer = None;
            }
            1 => self.updates.offer = None,
            _ => match method {
                Method::InPlace => self.updates.start_install(release),
                Method::Nix | Method::SystemPackage => self.updates.offer = None,
                Method::InstallCommand | Method::Homebrew | Method::Scoop | Method::Winget => {
                    ctx.copy_text(method.command(&release.repo).unwrap_or_default());
                    self.status = tr!(lang, update_copied).into();
                    self.updates.offer = None;
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_to_update_an_install_of_a_package_manager() {
        let r = "tekikaito/tmop";
        let nix = instructions(Lang::En, Method::Nix, r);
        assert!(nix.contains("nix flake update tmop") && nix.contains("nix run github:tekikaito/tmop --refresh"));
        let pkg = instructions(Lang::En, Method::SystemPackage, r);
        assert!(pkg.contains(".deb") && pkg.contains(".rpm") && pkg.contains("release page"));
        assert_eq!(instructions(Lang::En, Method::InstallCommand, r), "Installed with the install command? Run it again in a terminal to update. Otherwise download the new version from the release page.");
        assert_eq!(instructions(Lang::En, Method::Winget, r), "TMOP was installed with winget. It can take some days until winget has a new version. To update, exit TMOP and run this in a terminal:");
        for lang in Lang::ALL {
            let nix = instructions(lang, Method::Nix, "someone/fork");
            assert!(nix.contains("`nix flake update tmop`") && nix.contains("`nix run github:someone/fork --refresh`"), "{nix}");
            let winget = instructions(lang, Method::Winget, r);
            assert!(winget.contains("winget") && winget.ends_with([':', '：']), "the command follows: {winget}");
        }
    }

    #[test]
    fn what_a_check_found() {
        let now = update::current_version().to_string();
        assert_eq!(checked_text(Lang::En, &Checked::Available("9.9.9".into())), "TMOP 9.9.9 is available.");
        assert_eq!(checked_text(Lang::En, &Checked::Newest), format!("TMOP {now} is the newest version."));
        assert_eq!(checked_text(Lang::De, &Checked::Newest), format!("TMOP {now} ist die neueste Version."));
        assert_eq!(checked_text(Lang::De, &Checked::Failed("made-up reason".into())), "Suche nach Updates fehlgeschlagen: made-up reason");
    }

    #[test]
    fn megabytes_have_one_decimal() {
        assert_eq!(mb(0), "0.0");
        assert_eq!(mb(15 * 1024 * 1024 + 512 * 1024), "15.5");
    }

    const START: &str = "TMOP_TEST_UPDATE_CHILD";

    /// Runs in the child process of the test below, since the environment belongs to the whole process.
    #[test]
    fn child_starts_the_new_version() {
        if std::env::var_os(START).is_none() {
            return;
        }
        use crate::assistant::keystore::{take_environment, ENV_KEY};
        let has = |c: &std::process::Command, name: &str| c.get_envs().find(|(n, _)| *n == name).and_then(|(_, v)| v?.to_str().map(str::to_string));
        let exe = std::path::Path::new("made-up");
        assert_eq!(has(&new_version(exe), ENV_KEY), None, "nothing was taken yet");
        take_environment(true);
        let c = new_version(exe);
        assert_eq!((c.get_program(), has(&c, crate::tray::REPLACING_ENV).as_deref()), (exe.as_os_str(), Some("1")));
        assert_eq!(has(&c, ENV_KEY).as_deref(), Some("made-up-key"));

        // What a finished install leads to, which is all that `updates_poll` can start.
        let finished = |result: Result<PathBuf, String>| {
            let mut u = UpdateUi::default();
            assert!(u.next_version().is_none(), "nothing was installed");
            let (tell, told) = std::sync::mpsc::channel::<()>();
            u.install.start(move || {
                let _ = told.recv();
                result
            });
            assert!(u.next_version().is_none(), "it still runs");
            drop(tell);
            let end = Instant::now() + Duration::from_secs(60);
            let next = loop {
                let next = u.next_version();
                if !u.install.is_loading() {
                    break next;
                }
                assert!(Instant::now() < end, "the install does not end");
                std::thread::sleep(Duration::from_millis(1));
            };
            assert!(u.next_version().is_none(), "it starts once");
            next
        };
        let next = finished(Ok("made-up-new".into())).unwrap();
        assert_eq!((next.get_program(), has(&next, ENV_KEY).as_deref()), (std::ffi::OsStr::new("made-up-new"), Some("made-up-key")));
        assert_eq!(has(&next, crate::tray::REPLACING_ENV).as_deref(), Some("1"));
        assert!(finished(Err("made up".into())).is_none());
    }

    /// Rule 187: the updated TMOP gets the key this one was started with.
    #[test]
    fn the_new_version_gets_the_key_from_the_environment() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["ui::updates::tests::child_starts_the_new_version", "--exact", "--test-threads=1"])
            .env(START, "1")
            .env(crate::assistant::keystore::ENV_KEY, "made-up-key")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && text.contains("1 passed"), "{text}");
    }

    #[test]
    fn a_running_tmop_looks_once_an_hour() {
        let t0 = Instant::now();
        assert!(look_due(None, t0));
        assert!(!look_due(Some(t0), t0 + Duration::from_secs(59 * 60)));
        assert!(look_due(Some(t0), t0 + LOOK_EVERY));
        // With the switch off nothing is asked, also later.
        let mut u = UpdateUi::default();
        u.check_while_running(&General::default());
        assert!(u.looked_at.is_some() && !u.check.is_loading());
    }

    #[test]
    fn start_up_check_needs_the_switch() {
        let mut u = UpdateUi::default();
        u.check_on_start(&General::default());
        assert!(!u.check.is_loading(), "off by default: no request");
    }
}
