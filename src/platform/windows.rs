//! Windows backend of [`crate::platform`]: `%LOCALAPPDATA%`, Explorer, the administrator token.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Process creation flag that keeps a console child from opening a window.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `%LOCALAPPDATA%`, else the temp folder.
fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// `%LOCALAPPDATA%\TMOP`: settings, palettes, skins, recordings, benchmarks, engine.
pub fn data_dir() -> PathBuf {
    local_app_data().join(crate::APP_DIR)
}

/// Same as [`data_dir`].
pub fn config_dir() -> PathBuf {
    data_dir()
}

/// TMOP's skins, TMOG's per-user skins, then TMOG's installed skins, highest priority first.
pub fn skin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join(crate::APP_DIR).join("Skins"));
        dirs.push(local.join("TMOG").join("Skins"));
    }
    for base in ["ProgramW6432", "ProgramFiles"] {
        if let Some(pf) = std::env::var_os(base).map(PathBuf::from) {
            let d = pf.join("Task Manager TMOG").join("Skins");
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    dirs
}

/// `%LOCALAPPDATA%\TMOG`, where TMOG keeps its settings and skins.
pub fn tmog_dir() -> Option<PathBuf> {
    Some(local_app_data().join("TMOG"))
}

/// `%LOCALAPPDATA%\tmog-rs`, the data folder before the rename to TMOP.
pub fn legacy_data_dir() -> Option<PathBuf> {
    Some(local_app_data().join(crate::LEGACY_APP_DIR))
}

/// Local wall-clock time as (year, month, day, hour, minute, second).
pub fn local_time() -> (u16, u16, u16, u16, u16, u16) {
    // SAFETY: GetLocalTime only writes the returned struct.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// What [`fullscreen_app`] reads of the window in front. Rectangles are left, top, right, bottom in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FrontWindow<'a> {
    class: &'a str,
    /// It is maximized and has a title bar: an ordinary window, which covers the monitor only where the taskbar hides itself.
    framed: bool,
    window: [i32; 4],
    monitor: [i32; 4],
}

impl FrontWindow<'_> {
    /// Whether it fills its monitor and is not a part of the desktop itself.
    fn fills_the_screen(&self) -> bool {
        const SHELL: [&str; 6] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "XamlExplorerHostIslandWindow", "MultitaskingViewFrame"];
        let (w, m) = (self.window, self.monitor);
        let monitor = m[2] > m[0] && m[3] > m[1];
        monitor && !self.framed && !SHELL.contains(&self.class) && w[0] <= m[0] && w[1] <= m[1] && w[2] >= m[2] && w[3] >= m[3]
    }
}

/// The process whose window fills its monitor in front of the others (a game, a film), for
/// [`crate::games`]. Only window calls: the process is not opened.
pub fn fullscreen_app() -> Option<u32> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL};
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, GWL_STYLE, WS_CAPTION, WS_MAXIMIZE};
    // SAFETY: plain reads into local structs; a window that is gone meanwhile makes the calls fail.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL), &mut info).as_bool() {
            return None;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let (framed, m) = (WS_MAXIMIZE.0 | WS_CAPTION.0, info.rcMonitor);
        let front = FrontWindow { class: &String::from_utf16_lossy(&class[..n]), framed: style & framed == framed, window: [r.left, r.top, r.right, r.bottom], monitor: [m.left, m.top, m.right, m.bottom] };
        if !front.fills_the_screen() {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

/// [`local_time`] at `unix` seconds since 1970, with the summer time of that day; `None` for a time
/// Windows does not convert.
pub fn local_time_at(unix: i64) -> Option<(u16, u16, u16, u16, u16, u16)> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let ticks = u64::try_from(unix.checked_add(11_644_473_600)?.checked_mul(10_000_000)?).ok()?;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut t) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: both only read their input and write the out-struct.
    unsafe { FileTimeToSystemTime(&ft, &mut utc).and_then(|_| SystemTimeToTzSpecificLocalTime(None, &utc, &mut t)) }.ok()?;
    Some((t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond))
}

/// `%COMPUTERNAME%` (else `%HOSTNAME%`).
pub fn hostname() -> Option<String> {
    ["COMPUTERNAME", "HOSTNAME"].iter().find_map(|n| std::env::var(n).ok().filter(|v| !v.trim().is_empty()))
}

/// The computer's DNS host name and its full DNS name (names that cannot be read are left out).
pub(super) fn dns_names() -> Vec<String> {
    use windows::core::PWSTR;
    use windows::Win32::System::SystemInformation::{ComputerNamePhysicalDnsFullyQualified, ComputerNamePhysicalDnsHostname, GetComputerNameExW};
    [ComputerNamePhysicalDnsHostname, ComputerNamePhysicalDnsFullyQualified]
        .into_iter()
        .filter_map(|kind| {
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            // SAFETY: the buffer is writable for `len` characters; `len` becomes the name's length.
            unsafe { GetComputerNameExW(kind, Some(PWSTR(buf.as_mut_ptr())), &mut len) }.ok()?;
            Some(String::from_utf16_lossy(buf.get(..len as usize)?)).filter(|n| !n.trim().is_empty())
        })
        .collect()
}

/// True when the process runs elevated (administrator token).
pub fn is_elevated() -> bool {
    // SAFETY: no arguments.
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() }
}

/// Keeps console windows of child processes from flashing.
pub fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

/// Opens a folder (or selects a file) in Explorer.
pub fn reveal(path: &Path) -> Result<(), String> {
    let mut cmd = Command::new("explorer.exe");
    if path.is_file() {
        cmd.arg(format!("/select,{}", path.display()));
    } else {
        cmd.arg(path);
    }
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Opens a file with its default application (or a folder in Explorer).
pub fn open_path(path: &Path) -> Result<(), String> {
    let mut cmd = Command::new("explorer.exe");
    cmd.arg(path);
    hide_console(&mut cmd);
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// App id of the toast notifications, registered per user so the toasts carry the app name.
const TOAST_APP_ID: &str = "TMOP";

/// Shows a WinRT toast notification. Blocks for a moment; call it off the UI thread.
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    use std::sync::OnceLock;
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

    static REGISTERED: OnceLock<()> = OnceLock::new();
    REGISTERED.get_or_init(register_toast_app_id);

    let xml = format!(
        r#"<toast><visual><binding template="ToastText02"><text id="1">{}</text><text id="2">{}</text></binding></visual></toast>"#,
        xml_escape(title),
        xml_escape(body)
    );
    let doc = XmlDocument::new().map_err(|e| e.to_string())?;
    doc.LoadXml(&HSTRING::from(xml)).map_err(|e| e.to_string())?;
    let toast = ToastNotification::CreateToastNotification(&doc).map_err(|e| e.to_string())?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(TOAST_APP_ID)).map_err(|e| e.to_string())?;
    notifier.Show(&toast).map_err(|e| e.to_string())
}

/// Writes `DisplayName = TMOP` under `HKCU\Software\Classes\AppUserModelId\TMOP`. Errors are
/// ignored: toasts still work without the registration, only the app name may be missing.
fn register_toast_app_id() {
    use std::process::Stdio;
    let key = format!(r"HKCU\Software\Classes\AppUserModelId\{TOAST_APP_ID}");
    let mut cmd = Command::new("reg");
    cmd.args(["add", &key, "/v", "DisplayName", "/t", "REG_SZ", "/d", TOAST_APP_ID, "/f"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    hide_console(&mut cmd);
    let _ = cmd.status();
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The folders are where TMOP 0.5 put them.
    #[test]
    fn paths_unchanged() {
        let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return };
        assert_eq!(data_dir(), local.join("TMOP"));
        assert_eq!(config_dir(), local.join("TMOP"));
        assert_eq!(tmog_dir(), Some(local.join("TMOG")));
        assert_eq!(legacy_data_dir(), Some(local.join("tmog-rs")));
        assert_eq!(skin_dirs()[..2], [local.join("TMOP").join("Skins"), local.join("TMOG").join("Skins")]);
    }

    // Written from the documentation of the window calls, not captured.
    #[test]
    fn a_window_that_fills_the_screen() {
        let game = FrontWindow { class: "GameWindow", framed: false, window: [0, 0, 2560, 1440], monitor: [0, 0, 2560, 1440] };
        assert!(game.fills_the_screen());
        assert!(FrontWindow { window: [-1, -1, 2561, 1441], ..game }.fills_the_screen(), "a border outside");
        assert!(FrontWindow { window: [-1920, 0, 0, 1080], monitor: [-1920, 0, 0, 1080], ..game }.fills_the_screen(), "a monitor to the left");
        assert!(!FrontWindow { window: [0, 0, 2560, 1392], ..game }.fills_the_screen(), "the taskbar is there");
        assert!(!FrontWindow { framed: true, window: [-8, -8, 2568, 1448], ..game }.fills_the_screen(), "maximized over a hidden taskbar");
        assert!(!FrontWindow { class: "WorkerW", ..game }.fills_the_screen(), "the desktop");
        assert!(!FrontWindow { monitor: [0; 4], window: [0; 4], ..game }.fills_the_screen(), "no monitor");
    }

    #[test]
    fn the_window_in_front_reads_without_a_panic() {
        let _ = fullscreen_app();
    }
}
