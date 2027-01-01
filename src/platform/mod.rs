//! The operating-system seam: folders, local time, host name, file-manager hand-off, console
//! hiding, elevation, subprocess capture and the words the UI uses for OS concepts.
//!
//! One backend per target, chosen at compile time and re-exported here with identical free
//! functions: `windows.rs`, `linux.rs`, `macos.rs`, and `stub.rs` for anything else. Pure helpers
//! (XDG resolution, file URIs) live in [`xdg`] and are tested on every host.
//!
//! | | Windows | Linux | macOS |
//! |---|---|---|---|
//! | [`data_dir`] | `%LOCALAPPDATA%\TMOP` | `$XDG_DATA_HOME/tmop` (`~/.local/share/tmop`) | `~/Library/Application Support/TMOP` |
//! | [`config_dir`] | `%LOCALAPPDATA%\TMOP` | `$XDG_CONFIG_HOME/tmop` (`~/.config/tmop`) | `~/Library/Application Support/TMOP` |
//! | [`skin_dirs`] | `TMOP\Skins`, `TMOG\Skins`, `Program Files\Task Manager TMOG\Skins` | `<data>/skins`, `$XDG_DATA_DIRS/tmop/skins` | `<data>/Skins` |
//! | [`reveal`] | `explorer /select,` | FileManager1 `ShowItems` over D-Bus, else `xdg-open` of the parent | `open -R` |
//! | [`is_elevated`] | administrator token | `geteuid() == 0` | `geteuid() == 0` |
//! | [`notify`] | WinRT toast | `notify-send`, else `gdbus` | `osascript` |

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub mod caps;
pub mod desktop;
pub mod languages;
pub mod outside;
pub mod transparency;
pub mod xdg;

pub use caps::Caps;

#[cfg(unix)]
mod unix;

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(not(any(windows, target_os = "linux", target_os = "macos")), path = "stub.rs")]
mod imp;

pub use imp::*;

/// The process whose window fills its monitor in front of the others (a game, a film), for
/// [`crate::games`]. Only window calls: the process is not opened. `None` where there is no such window, and off Windows,
/// where nothing is asked ([`Caps::games`]).
#[cfg(not(windows))]
pub fn fullscreen_app() -> Option<u32> {
    None
}

/// Opens a folder (or selects a file) in the file manager.
pub fn reveal(path: &std::path::Path) -> Result<(), outside::ShowError> {
    outside::show(path, outside::Request::Reveal(path.into()), || imp::reveal(path))
}

/// Opens a file with its default application (or a folder in the file manager).
pub fn open_path(path: &std::path::Path) -> Result<(), outside::ShowError> {
    outside::show(path, outside::Request::Open(path.into()), || imp::open_path(path))
}

/// Shows a desktop notification. Blocks for a moment; call it off the UI thread.
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    outside::through(outside::Request::Notify(title.into()), Ok(()), || imp::notify(title, body))
}

/// Every name the system has for this computer, without repeats: [`hostname`], and on Windows the
/// DNS host name (the short one is cut to 15 characters) and the full DNS name.
pub fn hostnames() -> Vec<String> {
    each_name(hostname(), dns_names())
}

/// The names and the first part of each full DNS name, without repeats (any case).
fn each_name(short: Option<String>, dns: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in short.into_iter().chain(dns).flat_map(|n| [n.split('.').next().unwrap_or_default().trim().to_string(), n.trim().to_string()]) {
        if !n.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&n)) {
            out.push(n);
        }
    }
    out
}

#[cfg(not(windows))]
fn dns_names() -> Vec<String> {
    Vec::new()
}

/// The operating system this build targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    Linux,
    MacOs,
    Other,
}

/// This build's [`Os`].
pub const OS: Os = if cfg!(windows) {
    Os::Windows
} else if cfg!(target_os = "linux") {
    Os::Linux
} else if cfg!(target_os = "macos") {
    Os::MacOs
} else {
    Os::Other
};

/// "Windows", "Linux", "macOS" (else the target's name).
pub const fn os_name() -> &'static str {
    match OS {
        Os::Windows => "Windows",
        Os::Linux => "Linux",
        Os::MacOs => "macOS",
        Os::Other => std::env::consts::OS,
    }
}

/// The file manager, as in "Open in Explorer".
pub const fn file_manager() -> &'static str {
    match OS {
        Os::Windows => "Explorer",
        Os::MacOs => "Finder",
        _ => "file manager",
    }
}

/// Where deleted files go: "Recycle Bin" or "Trash".
pub const fn trash_word() -> &'static str {
    match OS {
        Os::Windows => "Recycle Bin",
        _ => "Trash",
    }
}

/// Disk-backed virtual memory: "Page file" or "Swap".
pub const fn swap_word() -> &'static str {
    match OS {
        Os::Windows => "Page file",
        _ => "Swap",
    }
}

/// Who may do everything: "administrator" or "root".
pub const fn elevation_word() -> &'static str {
    match OS {
        Os::Windows => "administrator",
        _ => "root",
    }
}

/// The OS as the subject of a sentence, as in "{} moves data to disk": "Windows" or "the system".
pub const fn os_subject() -> &'static str {
    match OS {
        Os::Windows => "Windows",
        _ => "the system",
    }
}

/// What the OS does when memory runs out: "paging" or "swapping".
pub const fn paging_word() -> &'static str {
    match OS {
        Os::Windows => "paging",
        _ => "swapping",
    }
}

/// The Windows folder as text: `%SystemRoot%`, else `C:\Windows`. Here rather than in the Windows
/// module because the code that makes plain paths of service image paths, and its tests, build
/// on every OS.
pub fn system_root() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())
}

/// The soft limit [`raise_open_files_limit`] aims for.
pub const OPEN_FILES_WANTED: u64 = 8192;

/// Raises the soft limit on open files towards [`OPEN_FILES_WANTED`] (never above the hard
/// limit), best effort. A macOS GUI app starts with 256, below what a permanent delete of a deeply
/// nested folder holds open (one descriptor per level). No-op on Windows.
pub fn raise_open_files_limit() {
    #[cfg(unix)]
    {
        // SAFETY: an all-zero rlimit is valid; getrlimit/setrlimit only read and write `r`.
        let mut r: libc::rlimit = unsafe { std::mem::zeroed() };
        if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) } != 0 {
            return;
        }
        let want = OPEN_FILES_WANTED.min(r.rlim_max);
        if r.rlim_cur < want {
            r.rlim_cur = want;
            // SAFETY: as above.
            unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &r) };
        }
    }
}

/// True when the session is a Wayland one (winit then picks its Wayland backend): no window
/// levels, no taskbar hiding and possibly no server-side decorations.
pub fn is_wayland() -> bool {
    OS == Os::Linux && xdg::wayland_session(&|k| std::env::var_os(k))
}

/// How long [`run_capture`] still waits for the output pipes after the child exits. A reader
/// still blocked then (a grandchild holds the pipe open) is abandoned with what it has not read.
const READER_GRACE: Duration = Duration::from_secs(2);

/// Runs `cmd args` with `LC_ALL=C`, no stdin and no console window and returns its stdout.
/// Fails with a short text when it cannot start, exits non-zero (the first stderr line) or
/// runs longer than `timeout` (it is killed). Blocks; call it off the UI thread.
pub fn run_capture(cmd: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
    let (status, stdout, stderr) = run_output(cmd, args, timeout)?;
    if status.success() {
        return Ok(stdout);
    }
    let why = stderr.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| format!(": {l}")).unwrap_or_default();
    Err(match status.code() {
        Some(code) => format!("{cmd} failed with exit code {code}{why}"),
        None => format!("{cmd} was terminated{why}"),
    })
}

/// [`run_capture`] for tools whose exit code is not a verdict (`lsof` exits 1 when it could not
/// see some files): (exit code, stdout, stderr) of a run that finished, else why it did not.
pub fn run_capture_any(cmd: &str, args: &[&str], timeout: Duration) -> Result<(Option<i32>, String, String), String> {
    run_output(cmd, args, timeout).map(|(status, out, err)| (status.code(), out, err))
}

fn run_output(cmd: &str, args: &[&str], timeout: Duration) -> Result<(std::process::ExitStatus, String, String), String> {
    let mut command = Command::new(cmd);
    command.args(args).env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hide_console(&mut command);
    let mut child = command.spawn().map_err(|e| format!("could not start {cmd}: {e}"))?;
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = mpsc::channel();
        if let Some(mut pipe) = pipe {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = pipe.read_to_end(&mut buf);
                let _ = tx.send(buf);
            });
        }
        rx
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{cmd} timed out after {:.1} s", timeout.as_secs_f32()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("waiting for {cmd} failed: {e}"));
            }
        }
    };
    let grace = Instant::now() + READER_GRACE;
    let collect = |rx: mpsc::Receiver<Vec<u8>>| String::from_utf8_lossy(&rx.recv_timeout(grace.saturating_duration_since(Instant::now())).unwrap_or_default()).into_owned();
    Ok((status, collect(out), collect(err)))
}

/// Opens `path` for reading when it is a regular file, and an error of the kind `InvalidInput`
/// otherwise. A pipe of that name does not make it wait.
pub fn open_regular(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let regular = |m: std::fs::Metadata| if m.is_file() { Ok(()) } else { Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file")) };
    // Asked first: opening some devices already does something.
    regular(std::fs::metadata(path)?)?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let f = options.open(path)?;
    regular(f.metadata()?)?;
    Ok(f)
}

/// The bytes of the regular file `path`; one larger than `most` is an error of the kind
/// `FileTooLarge`, found after reading `most` + 1 bytes.
pub fn read_regular(path: &std::path::Path, most: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    open_regular(path)?.take(most as u64 + 1).read_to_end(&mut out)?;
    if out.len() > most {
        return Err(std::io::Error::new(std::io::ErrorKind::FileTooLarge, "the file is too large"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_match_the_target() {
        if cfg!(windows) {
            assert_eq!((os_name(), file_manager(), trash_word(), swap_word(), elevation_word()), ("Windows", "Explorer", "Recycle Bin", "Page file", "administrator"));
        } else {
            assert_eq!((trash_word(), swap_word(), elevation_word()), ("Trash", "Swap", "root"));
        }
        assert!(!os_name().is_empty());
    }

    #[test]
    fn dirs_are_absolute_and_named_for_tmop() {
        for dir in [data_dir(), config_dir()] {
            assert!(dir.is_absolute(), "{}", dir.display());
            assert!(dir.file_name().unwrap().eq_ignore_ascii_case(crate::APP_DIR), "{}", dir.display());
        }
        assert!(!skin_dirs().is_empty());
    }

    #[test]
    fn local_time_is_plausible() {
        let (y, mo, d, h, mi, s) = local_time();
        assert!(y >= 2024 && (1..=12).contains(&mo) && (1..=31).contains(&d) && h < 24 && mi < 60 && s < 61, "{y}-{mo}-{d} {h}:{mi}:{s}");
    }

    #[test]
    fn hostname_is_known() {
        assert!(hostname().is_some_and(|h| !h.trim().is_empty()));
    }

    #[cfg(windows)]
    fn shell(script: &str) -> (&'static str, Vec<String>) {
        ("cmd", vec!["/C".into(), script.into()])
    }

    #[cfg(not(windows))]
    fn shell(script: &str) -> (&'static str, Vec<String>) {
        ("sh", vec!["-c".into(), script.into()])
    }

    fn run(script: &str, timeout: Duration) -> Result<String, String> {
        let (cmd, args) = shell(script);
        run_capture(cmd, &args.iter().map(String::as_str).collect::<Vec<_>>(), timeout)
    }

    #[test]
    fn the_computers_names_hold_the_short_one_once() {
        let made_up = each_name(Some("LONGCOMPUTERNAM".into()), vec!["longcomputername-7".into(), "LongComputerName-7.example.test".into(), " ".into()]);
        assert_eq!(made_up, ["LONGCOMPUTERNAM", "longcomputername-7", "LongComputerName-7.example.test"]);
        assert_eq!(each_name(Some("desk".into()), vec!["DESK".into()]), ["desk"]);
        assert!(each_name(None, vec![]).is_empty());
        let all = hostnames();
        if let Some(h) = hostname() {
            assert_eq!(all.iter().filter(|n| n.eq_ignore_ascii_case(h.trim())).count(), 1);
        }
        #[cfg(windows)]
        assert!(!dns_names().is_empty() && dns_names().iter().all(|n| all.iter().any(|a| a.eq_ignore_ascii_case(n))));
    }

    #[test]
    fn run_capture_returns_stdout_with_c_locale() {
        let script = if cfg!(windows) { "echo %LC_ALL%" } else { "echo $LC_ALL" };
        assert_eq!(run(script, Duration::from_secs(20)).unwrap().trim(), "C");
    }

    #[test]
    fn run_capture_reports_failures() {
        let err = run("echo nope 1>&2 && exit 3", Duration::from_secs(20)).unwrap_err();
        assert!(err.contains("exit code 3") && err.contains("nope"), "{err}");
        let (cmd, args) = shell("echo out && echo nope 1>&2 && exit 3");
        let (code, out, err) = run_capture_any(cmd, &args.iter().map(String::as_str).collect::<Vec<_>>(), Duration::from_secs(20)).unwrap();
        assert_eq!((code, out.trim(), err.trim()), (Some(3), "out", "nope"));
        let err = run_capture("tmop-no-such-program", &[], Duration::from_secs(5)).unwrap_err();
        assert!(err.starts_with("could not start tmop-no-such-program"), "{err}");
    }

    #[test]
    fn run_capture_kills_on_timeout() {
        let script = if cfg!(windows) { "ping -n 6 127.0.0.1 >NUL" } else { "sleep 5" };
        let start = Instant::now();
        let err = run(script, Duration::from_millis(300)).unwrap_err();
        assert!(err.contains("timed out"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn only_a_regular_file_of_a_bounded_size_is_read() {
        use std::io::ErrorKind;
        let dir = crate::testenv::TempDir::new("regular");
        let kind = |name: &str, most| super::read_regular(&dir.join(name), most).map_err(|e| e.kind());
        std::fs::write(dir.join("f"), "12345").unwrap();
        assert_eq!(kind("f", 5), Ok(b"12345".to_vec()));
        assert_eq!(kind("f", 4), Err(ErrorKind::FileTooLarge));
        assert_eq!(kind("none", 4), Err(ErrorKind::NotFound));
        std::fs::create_dir(dir.join("d")).unwrap();
        assert_eq!(kind("d", 4), Err(ErrorKind::InvalidInput));
        #[cfg(unix)]
        {
            // Nobody writes into it, so a plain open would wait.
            assert!(std::process::Command::new("mkfifo").arg(dir.join("p")).status().unwrap().success());
            assert_eq!(kind("p", 4), Err(ErrorKind::InvalidInput));
        }
    }
}
