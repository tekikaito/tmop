//! The command line: what `TMOP --version`, `--help` and an unknown option do (#106), and the
//! list of every argument TMOP understands.
//!
//! TMOP is also started by others: Windows passes Task Manager's own arguments when TMOP stands
//! in for it, the Run key, the updater and the elevation prompt start it with internal switches,
//! and macOS may add `-psn_...`. So only an argument that starts with `--` and is on no list
//! here is rejected, and never when Windows started TMOP as Task Manager.

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cli {
    /// Start as usual (windows, `--dump`, helper switches, ...).
    Run,
    /// `--version` / `-V`.
    Version,
    /// `--help` / `-h`.
    Help,
    /// An option starting with `--` that TMOP does not have.
    Unknown(String),
}

/// Options that carry a value: `--name=value`.
const VALUE_OPTIONS: &[&str] = &[
    // Meant for users.
    "--page=",
    "--device=",
    "--disk-root=",
    "--screenshot=",
    "--window-size=",
    "--theme=",
    "--settings-section=",
    "--wait=",
    "--frames=",
    "--every=",
    "--shot-home=",
    "--popout-skin=",
    "--record=",
    "--record-seconds=",
    "--bench=",
    "--json-level=",
    "--privacy=",
    // Aliases and test hooks.
    "--start-page=",
    "--start-device=",
    "--disk-scan=",
    "--docker-terminal=",
    "--docker-tab=",
    "--engine-test=",
    // TMOP's own helper processes.
    "--set-taskmgr-replacement=",
    "--volume-caches=",
];

/// Options without a value.
const FLAG_OPTIONS: &[&str] = &[
    "--dump",
    "--json",
    "--json-level",
    "--mcp",
    "--privacy",
    "--popout",
    "--maximized",
    "--opaque",
    "--record",
    "--restore-taskmgr",
    "--manual",
    // Test hook, only with `--screenshot=`.
    "--assistant-test",
    // The notification area (Windows): start hidden there (the Run entry passes `--tray`), and
    // ask a running TMOP to exit.
    crate::tray::FLAG,
    crate::tray::FLAG_ALIAS,
    "--exit",
    // Internal: a copy TMOP starts in its own place (update, restart as administrator).
    crate::tray::REPLACING_FLAG,
    // Internal: the Docker engine relay (Run key) and the elevated helpers.
    "--engine-relay",
    "--engine-relay-stop",
    "--open-taskmgr",
    "--clear-runasadmin",
];

fn known(arg: &str) -> bool {
    FLAG_OPTIONS.contains(&arg) || VALUE_OPTIONS.iter().any(|p| arg.starts_with(p))
}

/// Classifies the arguments after the program name.
pub fn parse(args: &[String]) -> Cli {
    if crate::taskmgr::taskmgr_launch(args).is_some() {
        return Cli::Run;
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        return Cli::Version;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        return Cli::Help;
    }
    match args.iter().find(|a| a.starts_with("--") && !known(a)) {
        Some(a) => Cli::Unknown(a.clone()),
        None => Cli::Run,
    }
}

/// Options with which TMOP does one thing and ends, without its window.
const COMMANDS: &[&str] = &[
    "--mcp",
    "--dump",
    "--json",
    "--json-level",
    "--json-level=",
    "--exit",
    "--engine-relay",
    "--engine-relay-stop",
    "--volume-caches=",
    "--set-taskmgr-replacement=",
    "--restore-taskmgr",
    "--clear-runasadmin",
    "--open-taskmgr",
];

/// Whether this start is a command and opens no window: such a start does not need the assistant's key
/// (rule 187).
pub fn is_command(args: &[String]) -> bool {
    let command = |a: &String| COMMANDS.iter().any(|c| if c.ends_with('=') { a.starts_with(c) } else { a == c });
    parse(args) != Cli::Run || args.iter().any(command)
}

/// `tmop <version>`.
pub fn version_text() -> String {
    format!("tmop {}\n", env!("CARGO_PKG_VERSION"))
}

/// The ids `--page=` accepts, one per page, wrapped to continuation lines of the help text.
fn page_ids_text() -> String {
    const INDENT: &str = "                           ";
    let mut out = String::new();
    let mut line = String::from("start on one of: ");
    let ids: Vec<&str> = crate::ui::Page::NAV.iter().chain([&crate::ui::Page::Settings]).map(|p| p.id()).collect();
    for (i, id) in ids.iter().enumerate() {
        let piece = if i + 1 < ids.len() { format!("{id}, ") } else { (*id).to_string() };
        if INDENT.len() + line.len() + piece.trim_end().len() > 90 {
            out.push_str(line.trim_end());
            out.push('\n');
            out.push_str(INDENT);
            line.clear();
        }
        line.push_str(&piece);
    }
    out.push_str(&line);
    out
}

/// The usage text: only the options meant for users.
pub fn help_text() -> String {
    format!(
        "tmop {} - Task Manager OverPowered

Usage: tmop [options]

Options:
  --page=<id>              {pages}
                           (an unknown id starts on summary)
  --device=<id>            start on this device of the Performance page
  --disk-root=<path>       start on Disk Space and scan <path>
  --maximized              start with a maximized window
  --window-size=<W>x<H>    start with this window size
  --opaque                 switch background transparency off (Settings > Appearance),
                           for a window that became unusable: a running TMOP turns
                           opaque at once (Windows); otherwise this start opens an opaque
                           window (on Linux and macOS close the running TMOP first)
  --popout                 open only the skinned pop-out window
  --popout-skin=<id>       use this pop-out skin
  --dump                   print two samples of CPU, memory, disk, network, GPU and the
                           biggest processes to stdout and exit (no window)
  --dump --json            print the same facts as one JSON document and exit;
                           --json-level=numbers|names|paths chooses what it holds
                           (default names; paths adds program paths). Your user name
                           and computer name are replaced in names and paths, and must
                           be readable, else use numbers. --json and --json-level also
                           work without --dump
  --mcp                    run an MCP server with read-only tools over standard input and
                           output, for an assistant you use, until the input ends (no
                           window, no network); --privacy=numbers|names|paths chooses
                           what the tools show (default names), as --json-level does
  --screenshot=<file.png>  render the window's own frame to a PNG and exit; with
                           --theme=<built-in theme id>,
                           --settings-section=<name>, --wait=<s>,
                           --frames=<n> --every=<ms> and --shot-home=<dir>; without
                           --shot-home= each run uses a folder of its own and removes it
                           at the end
  --record[=<folder>]      start the flight recorder at launch; the CSV goes to <folder>,
                           else to the recording folder of Settings
  --record-seconds=<s>     with --record: stop after <s> seconds (default: record until
                           stopped)
  --bench=<ids>            run benchmarks at launch: all, or a comma-separated list of
                           cpu-single, cpu-multi, mem-bandwidth, mem-latency, disk-write,
                           disk-read, disk-random
  --restore-taskmgr        stop opening TMOP in place of Windows Task Manager (Windows)
  --tray, --hidden         start hidden in the notification area when Settings keeps TMOP
                           running there (Windows)
  --exit                   ask the running TMOP to exit (Windows)
  -V, --version            print the version and exit
  -h, --help               print this text and exit
",
        env!("CARGO_PKG_VERSION"),
        pages = page_ids_text()
    )
}

/// The message for an unknown option, on stderr.
pub fn unknown_text(arg: &str) -> String {
    format!("tmop: unknown option '{arg}'\nTry 'tmop --help' for the options.\n")
}

/// On Linux a window needs an X11 or Wayland session. `has(name)` tells whether an environment
/// variable is set. winit takes Wayland from `WAYLAND_DISPLAY` or `WAYLAND_SOCKET`, X11 from
/// `DISPLAY`; with none of them it cannot connect.
pub fn display_missing(has: impl Fn(&str) -> bool) -> bool {
    !(has("DISPLAY") || has("WAYLAND_DISPLAY") || has("WAYLAND_SOCKET"))
}

/// The one line printed for [`display_missing`].
pub const NO_DISPLAY_TEXT: &str = "tmop: no display found (neither DISPLAY nor WAYLAND_DISPLAY is set). Start TMOP in a desktop session, or use --dump for a text report.\n";

/// Whether this process was started without a standard input or output (a GUI-subsystem program
/// started from a console or by a double click on Windows). Elsewhere there always are both.
pub fn no_stdio() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
        // SAFETY: reads the process's standard handles.
        [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE].into_iter().any(|h| unsafe { GetStdHandle(h) }.map(|h| h.is_invalid()).unwrap_or(true))
    }
    #[cfg(not(windows))]
    false
}

/// A GUI-subsystem TMOP on Windows has no console of its own. When it was started from one
/// without redirected output, attaches to the parent's console and points stdout and stderr
/// there, so `--version`, `--help` and the error reach the terminal. No effect elsewhere, or
/// for a stream that is already redirected (`> file`, `| more`).
pub fn attach_console() {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Console::{AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE};
        fn missing(which: STD_HANDLE) -> bool {
            // SAFETY: reads the process's standard handle.
            unsafe { GetStdHandle(which) }.map(|h| h.is_invalid()).unwrap_or(true)
        }
        if !missing(STD_OUTPUT_HANDLE) && !missing(STD_ERROR_HANDLE) {
            return;
        }
        // SAFETY: plain console call.
        if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_err() {
            return;
        }
        for which in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            if !missing(which) {
                continue;
            }
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
                let handle = HANDLE(f.as_raw_handle());
                // The handle stays the standard handle until the process exits.
                std::mem::forget(f);
                // SAFETY: `handle` is a valid, never-closed console handle.
                let _ = unsafe { SetStdHandle(which, handle) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Cli {
        parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn version_and_help() {
        assert_eq!(p(&["--version"]), Cli::Version);
        assert_eq!(p(&["-V"]), Cli::Version);
        assert_eq!(p(&["--help"]), Cli::Help);
        assert_eq!(p(&["-h"]), Cli::Help);
        assert_eq!(p(&["--page=docker", "--help"]), Cli::Help);
        assert_eq!(p(&["--help", "--version"]), Cli::Version);
    }

    #[test]
    fn user_options_run() {
        for a in [
            &[][..],
            &["--dump"],
            &["--screenshot=a.png", "--page=performance", "--device=disk", "--window-size=1584x877", "--theme=light"],
            &["--screenshot=a.png", "--frames=3", "--every=500", "--wait=2", "--shot-home=x", "--settings-section=graphs"],
            &["--popout", "--popout-skin=x", "--maximized"],
            &["--opaque"],
            &["--mcp", "--privacy=names", "--privacy", "names"],
            &["--disk-root=C:\\", "--disk-scan=/", "--start-page=summary", "--start-device=cpu"],
            &["--record", "--record=x.csv", "--record-seconds=5", "--bench=all"],
            &["--docker-terminal=web;sh", "--docker-tab=images", "--engine-test=setup"],
        ] {
            assert_eq!(p(a), Cli::Run, "{a:?}");
        }
    }

    /// Every option is on one side; a new one has to be put on one here.
    #[test]
    fn a_command_opens_no_window() {
        let is = |a: &[&str]| is_command(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let window = ["--page=", "--device=", "--disk-root=", "--screenshot=", "--window-size=", "--theme=", "--settings-section=", "--wait=", "--frames=", "--every=", "--shot-home=", "--popout-skin=", "--record=", "--record-seconds=", "--bench=", "--start-page=", "--start-device=", "--disk-scan=", "--docker-terminal=", "--docker-tab=", "--engine-test=", "--popout", "--maximized", "--opaque", "--record", "--manual", "--assistant-test", crate::tray::FLAG, crate::tray::FLAG_ALIAS, crate::tray::REPLACING_FLAG];
        // Only with `--mcp`; alone they are an error.
        let level = ["--privacy", "--privacy="];
        for o in VALUE_OPTIONS.iter().chain(FLAG_OPTIONS) {
            let sides = [window.contains(o), COMMANDS.contains(o), level.contains(o)];
            assert_eq!(sides.iter().filter(|s| **s).count(), 1, "{o}");
            assert_eq!(is(&["--maximized", &format!("{o}{}", if o.ends_with('=') { "x" } else { "" })]), COMMANDS.contains(o), "{o}");
        }
        for a in [&["--version"][..], &["-V"], &["--help"], &["-h"], &["--no-such-option"], &["--mcp", "--privacy", "names"], &["--dump", "--json"]] {
            assert!(is(a), "{a:?}");
        }
        assert!(!is(&[]) && !is(&["--page=--dump"]));
    }

    #[test]
    fn internal_options_are_still_known() {
        for a in [
            "--restore-taskmgr",
            "--set-taskmgr-replacement=on",
            "--open-taskmgr",
            "--clear-runasadmin",
            "--engine-relay",
            "--engine-relay-stop",
            "--volume-caches=query:C",
            "--manual",
            "--replacing",
        ] {
            assert_eq!(p(&[a]), Cli::Run, "{a}");
        }
        assert_eq!(p(&["--page=disk-space", "--disk-root=\"C:\\Program Files\""]), Cli::Run);
    }

    /// The notification-area switches: the Run entry starts `"<exe>" --tray`, scripts run
    /// `--exit`, and the updater and the elevated restart pass `--replacing`. Rejecting any of
    /// them would end that start with exit code 2 before the window opens.
    #[test]
    fn tray_switches_are_known() {
        for a in [crate::tray::FLAG, crate::tray::FLAG_ALIAS, crate::tray::REPLACING_FLAG, "--exit"] {
            assert_eq!(p(&[a]), Cli::Run, "{a}");
        }
        assert_eq!(p(&["--tray", "--page=processes"]), Cli::Run);
        assert_eq!(p(&["--replacing", "--page=settings"]), Cli::Run);
        // The Run entry's own command line, split as Windows passes it.
        let cmd = crate::tray::autostart::command(std::path::Path::new(r"C:\Apps\TMOP.exe"));
        let args: Vec<&str> = cmd.split(' ').skip(1).collect();
        assert_eq!(p(&args), Cli::Run, "{cmd}");
        assert_eq!(p(&["--tray=1"]), Cli::Unknown("--tray=1".into()));
        assert_eq!(p(&["--exits"]), Cli::Unknown("--exits".into()));
    }

    #[test]
    fn unknown_double_dash_is_rejected() {
        assert_eq!(p(&["--frobnicate"]), Cli::Unknown("--frobnicate".into()));
        assert_eq!(p(&["--page=docker", "--versoin"]), Cli::Unknown("--versoin".into()));
        assert_eq!(p(&["--dump=1"]), Cli::Unknown("--dump=1".into()));
    }

    #[test]
    fn other_launchers_arguments_are_not_rejected() {
        // Screensaver conventions, macOS' process serial number, single-dash and slash switches.
        for a in [&["/s"][..], &["/p", "1234"], &["/c:99"], &["-s"], &["-psn_0_12345"], &["-x"], &["somefile"]] {
            assert_eq!(p(a), Cli::Run, "{a:?}");
        }
    }

    // Task Manager's path is a Win32 path; elsewhere `\` is not a separator.
    #[cfg(windows)]
    #[test]
    fn task_manager_launches_are_never_rejected() {
        assert_eq!(p(&[r"C:\WINDOWS\system32\taskmgr.exe", "/7"]), Cli::Run);
        assert_eq!(p(&[r"C:\Windows\System32\Taskmgr.exe", "/0", "/startup"]), Cli::Run);
        assert_eq!(p(&[r"C:\Windows\System32\Taskmgr.exe", "--whatever"]), Cli::Run);
        assert_eq!(p(&["\"C:\\Windows\\System32\\taskmgr.exe\"", "/0"]), Cli::Run);
    }

    #[test]
    fn texts() {
        assert_eq!(version_text(), format!("tmop {}\n", env!("CARGO_PKG_VERSION")));
        let help = help_text();
        for o in ["--dump", "--mcp", "--privacy=", "--screenshot=<file.png>", "--version", "--help", "--page=<id>", "--tray", "--hidden", "--exit", "--opaque"] {
            assert!(help.contains(o), "{o}");
        }
        for o in ["--record[=<folder>]", "--record-seconds=<s>", "--bench=<ids>"] {
            assert!(help.contains(o), "{o}");
        }
        assert!(unknown_text("--x").contains("--help"));
    }

    #[test]
    fn help_lists_every_page_id_and_bench_id() {
        use crate::ui::Page;
        let help = help_text();
        for page in Page::NAV.iter().chain([&Page::Settings]) {
            let id = page.id();
            assert_eq!(Page::from_id(id), *page, "{id} is not accepted by --page");
            assert!(help.contains(id), "{id} missing from the help");
        }
        for t in crate::pro::bench::Test::ALL {
            assert!(help.contains(t.id()), "{} missing from the help", t.id());
        }
        assert!(help.lines().all(|l| l.len() <= 92), "a help line is too wide");
    }

    #[test]
    fn display_check() {
        assert!(display_missing(|_| false));
        assert!(!display_missing(|n| n == "DISPLAY"));
        assert!(!display_missing(|n| n == "WAYLAND_DISPLAY"));
        assert!(!display_missing(|n| n == "WAYLAND_SOCKET"));
    }
}
