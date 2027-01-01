//! The one way out of TMOP's own window: everything that shows something elsewhere on the desktop (a folder, a web page, a
//! file dialog, a notification, a permission prompt, another program's window) goes through [`through`].
//!
//! Only the program itself opens the way, in `main` with [`allow`]. Until then a request is written down and nothing happens.
//! So no test, whatever it clicks, can open a window on the desktop it runs on, and a test can ask what would have opened
//! ([`take`]). A test that forgets about it is as safe as one that does not.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// What TMOP wants to show outside its window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// A folder, or a file selected in its folder, in the file manager.
    Reveal(PathBuf),
    /// A file in its default application.
    Open(PathBuf),
    /// The system's Properties dialog of a file.
    Properties(String),
    /// A web page in the browser.
    Browse(String),
    /// A dialog to choose a file or a folder.
    FileDialog,
    /// A desktop notification with this title.
    Notify(String),
    /// A message box of the system.
    Message,
    /// A program, as a command line.
    Run(String),
    /// A program with more rights, after a prompt of the system.
    Elevate(String),
}

static ALLOWED: AtomicBool = AtomicBool::new(false);
static REFUSED: Mutex<Vec<Request>> = Mutex::new(Vec::new());

/// Lets requests through from now on. Called by `main` and by nothing else.
pub fn allow() {
    ALLOWED.store(true, Ordering::Relaxed);
}

/// Whether this is the program and no test. A test must not start WSL or Docker on the PC it runs on, so what starts one of
/// them on its own (a check when TMOP starts, or while a page is drawn) asks here first.
pub fn is_program() -> bool {
    ALLOWED.load(Ordering::Relaxed)
}

/// Does `act` in the program. Elsewhere it writes `request` down and answers `instead`.
pub fn through<T>(request: Request, instead: T, act: impl FnOnce() -> T) -> T {
    if is_program() {
        return act();
    }
    REFUSED.lock().unwrap_or_else(|e| e.into_inner()).push(request);
    instead
}

/// What [`ShowError::Missing`] says before the path.
pub const NOTHING_AT: &str = "There is no file or folder at ";

/// Why a file or folder was not shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShowError {
    /// Nothing is at this path. The system was not asked.
    Missing(PathBuf),
    /// The system could not show it.
    Failed(String),
}

impl ShowError {
    /// The words for the place that asked to show `path`.
    pub fn message(&self, path: &Path) -> String {
        match self {
            ShowError::Missing(_) => self.to_string(),
            ShowError::Failed(e) => format!("Could not open {}: {e}", path.display()),
        }
    }
}

impl std::fmt::Display for ShowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShowError::Missing(path) => write!(f, "{NOTHING_AT}{}", path.display()),
            ShowError::Failed(e) => f.write_str(e),
        }
    }
}

/// [`through`] for a request about the file or folder at `path`: the one way to make a [`Request::Reveal`], [`Request::Open`]
/// or [`Request::Properties`]. When nothing is there the system is not asked, because Explorer opens the Documents folder
/// for a path it cannot find.
pub fn show(path: &Path, request: Request, act: impl FnOnce() -> Result<(), String>) -> Result<(), ShowError> {
    if is_missing(path) {
        return Err(ShowError::Missing(path.into()));
    }
    through(request, Ok(()), act).map_err(ShowError::Failed)
}

/// Whether nothing is at `path`. A path that may not be looked at is left to the system.
fn is_missing(path: &Path) -> bool {
    use std::io::ErrorKind::{InvalidFilename, InvalidInput, NotADirectory, NotFound};
    path.metadata().is_err_and(|e| matches!(e.kind(), NotFound | NotADirectory | InvalidInput | InvalidFilename))
}

/// Opens `url` in the browser.
pub fn browse(ctx: &eframe::egui::Context, url: &str) {
    through(Request::Browse(url.into()), (), || ctx.open_url(eframe::egui::OpenUrl::new_tab(url)));
}

/// The requests written down since the last call.
pub fn take() -> Vec<Request> {
    std::mem::take(&mut *REFUSED.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// What was written down so far. Not [`take`]: the tests of this process run at the same time, and one would take away
    /// what another looks for.
    pub(crate) fn written_down() -> Vec<Request> {
        REFUSED.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The ways to show something outside, or to start a program.
    const WAYS: [&str; 17] = [
        "Command::new(", "ShellExecuteW(", "ShellExecuteExW(", "CreateProcessW(", "MessageBoxW(", "rfd::", "FileOpenDialog", "OpenUrl", "open_url(", "hyperlink", "Hyperlink", "ToastNotifier", "CommandBuilder", "posix_spawn", "execv", "WinExec", "ShellExecuteA(",
    ];

    /// Each file with such a way: how many, and why it is right. "gate": it is behind [`through`]. "hidden": it starts a program
    /// without a window to read or to do something, and no page shows it. A new one belongs behind the gate.
    const KNOWN: &[(&str, usize, &str)] = &[
        ("src/assistant/keystore/linux.rs", 1, "hidden: secret-tool"),
        ("src/assistant/net/curl.rs", 1, "hidden: curl"),
        ("src/docker/client.rs", 1, "hidden: ssh"),
        ("src/docker/stack.rs", 2, "hidden: docker compose"),
        ("src/engine/winreg.rs", 2, "gate: the permission prompt; hidden: the engine's relay"),
        ("src/engine/wsl.rs", 2, "hidden: wsl"),
        ("src/findings/journal/system.rs", 1, "hidden: journalctl"),
        ("src/findings/macos/system.rs", 3, "hidden: log, diskutil"),
        ("src/findings/udisks/system.rs", 1, "hidden: busctl"),
        ("src/launch.rs", 2, "gate: Run new task"),
        ("src/platform/linux.rs", 2, "gate: the file manager"),
        ("src/platform/macos.rs", 2, "gate: the file manager"),
        ("src/platform/mod.rs", 1, "hidden: programs whose output is read"),
        ("src/platform/windows.rs", 4, "gate: Explorer, notifications and the name they need in the registry"),
        ("src/pro/volcache.rs", 1, "hidden: the helper of the clean-up"),
        ("src/pro/winutil.rs", 1, "hidden: a junction for a test"),
        ("src/process/linux.rs", 1, "gate: pkexec"),
        ("src/process/win.rs", 5, "gate: Explorer and Properties; hidden: ping for tests"),
        ("src/snapshot.rs", 1, "hidden: scutil"),
        ("src/startup.rs", 1, "gate: a start that failed"),
        ("src/taskmgr.rs", 3, "gate: the permission prompt, Task Manager, a message"),
        ("src/ui/docker/detail.rs", 3, "gate: file dialogs"),
        ("src/ui/docker/engine_wizard.rs", 1, "gate: a file dialog"),
        ("src/ui/docker/wizards.rs", 3, "gate: file dialogs"),
        ("src/ui/kit.rs", 2, "gate: file dialogs"),
        ("src/ui/theme.rs", 1, "only the colour of links"),
        ("src/ui/updates.rs", 1, "gate: the new version"),
        ("src/update.rs", 2, "hidden: curl, and reg for the version in the registry"),
    ];

    fn files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() {
                files(&e.path(), out);
            } else if e.path().extension().is_some_and(|x| x == "rs") {
                out.push(e.path());
            }
        }
    }

    fn read(dir: &str) -> BTreeMap<String, String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut all = Vec::new();
        files(&root.join(dir), &mut all);
        all.into_iter().map(|f| (f.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read_to_string(&f).unwrap())).collect()
    }

    /// The code of a file without its tests, comments and imports.
    fn code(text: &str) -> String {
        let text = text.split("\n#[cfg(test)]\nmod ").next().unwrap();
        text.lines().map(str::trim).filter(|l| !l.starts_with("//") && !l.starts_with("use ") && !l.starts_with("pub use ")).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn nothing_opens_beside_the_gate() {
        let mut found = BTreeMap::new();
        for (name, text) in read("src") {
            if name.ends_with("/tests.rs") || name == "src/platform/outside.rs" {
                continue;
            }
            let code = code(&text);
            let n: usize = WAYS.iter().map(|w| code.matches(w).count()).sum();
            if n > 0 {
                found.insert(name, n);
            }
        }
        let known: BTreeMap<String, usize> = KNOWN.iter().map(|(f, n, _)| (f.to_string(), *n)).collect();
        assert_eq!(found, known, "put a new way out of the window behind platform::outside::through, then count it here");
    }

    /// Only the program lets requests through: no test, no example, no page.
    #[test]
    fn only_the_program_opens_the_way() {
        let callers: Vec<String> = ["src", "tests", "examples"].iter().flat_map(|d| read(d)).filter(|(name, text)| name != "src/platform/outside.rs" && text.contains("outside::allow")).map(|(name, _)| name).collect();
        assert_eq!(callers, ["src/main.rs"]);
    }

    /// A file or folder is only asked for with [`show`], which looks first whether it is there.
    #[test]
    fn files_are_only_asked_for_with_show() {
        for (name, text) in read("src") {
            if name == "src/platform/outside.rs" || name.ends_with("/tests.rs") {
                continue;
            }
            for line in code(&text).lines().filter(|l| ["Request::Reveal(", "Request::Open(", "Request::Properties("].iter().any(|w| l.contains(w))) {
                assert!(line.contains("outside::show("), "{name}: {line}");
            }
        }
    }

    #[test]
    fn a_path_with_nothing_there_is_not_asked_for() {
        let dir = crate::testenv::TempDir::new("show-missing");
        let gone = dir.join("gone.txt");
        for e in [crate::platform::reveal(&gone), crate::platform::open_path(&gone), crate::ui::kit::reveal(&gone)] {
            assert_eq!(e, Err(ShowError::Missing(gone.clone())));
        }
        assert_eq!(ShowError::Missing(gone.clone()).message(&gone), format!("There is no file or folder at {}", gone.display()));
        let seen = written_down();
        assert!(!seen.contains(&Request::Reveal(gone.clone())) && !seen.contains(&Request::Open(gone.clone())), "{seen:?}");
        // An empty path and a path below a file are nothing, too.
        std::fs::write(dir.join("file"), "x").unwrap();
        assert!(is_missing(Path::new("")) && is_missing(&dir.join("file").join("below")));
        assert!(!is_missing(&dir.join("file")) && !is_missing(&dir.join(".")));
    }

    /// Every way that TMOP has, in a test: written down, and nothing happens.
    #[test]
    fn a_test_only_writes_down() {
        let dir = crate::testenv::TempDir::new("write-down");
        let path = dir.join("made-up.file");
        std::fs::write(&path, "made up").unwrap();
        crate::platform::reveal(&path).unwrap();
        crate::platform::open_path(&path).unwrap();
        crate::platform::notify("made-up title", "made up").unwrap();
        crate::ui::kit::reveal(&path).unwrap();
        browse(&Default::default(), "https://example.invalid/made-up");
        let d = crate::ui::kit::FileDialog { save: false, title: "made up".into(), filter: ("made up".into(), "*".into()), file_name: String::new(), owner: 0 };
        assert_eq!(crate::ui::kit::file_dialog(d).recv().unwrap(), None);
        assert_eq!(crate::launch::run("made-up program", true), Ok(crate::launch::Outcome::Cancelled));
        // Other tests of this process may ask, too.
        let seen = written_down();
        for want in [Request::Reveal(path.clone()), Request::Open(path), Request::Notify("made-up title".into()), Request::Browse("https://example.invalid/made-up".into()), Request::FileDialog, Request::Run("made-up program".into())] {
            assert!(seen.contains(&want), "{want:?} is not in {seen:?}");
        }
    }
}
