//! Installed applications. Read-only: nothing is ever uninstalled from here.
//!
//! Windows reads the `Uninstall` registry keys (machine 64-bit, machine 32-bit and per-user);
//! Linux the package databases present (dpkg, rpm, pacman, Flatpak, Snap); macOS the `.app`
//! bundles in `/Applications` and `~/Applications` plus the Homebrew Cellar.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub mod parse;

#[cfg(target_os = "linux")]
pub use linux::read;
#[cfg(target_os = "macos")]
pub use macos::{read, sizes};

/// Whether the list comes without sizes and [`sizes`] fills them in afterwards (macOS).
pub const SIZES_LATER: bool = cfg!(target_os = "macos");

/// Sizes of the install locations; nothing where `read` already has them. A location whose size
/// could not be read is left out, so its app keeps no size.
#[cfg(not(target_os = "macos"))]
pub fn sizes(_locations: Vec<String>) -> Result<Vec<(String, u64)>, String> {
    Ok(Vec::new())
}

/// Puts `sizes` (location, bytes) into `apps`; returns how many were set.
pub fn apply_sizes(apps: &mut [App], sizes: &[(String, u64)]) -> usize {
    let by_location: std::collections::HashMap<&str, u64> = sizes.iter().map(|(l, s)| (l.as_str(), *s)).collect();
    let mut n = 0;
    for a in apps.iter_mut() {
        if let Some(s) = by_location.get(a.location.as_str()) {
            a.size = Some(*s);
            n += 1;
        }
    }
    n
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// `YYYY-MM-DD` when the key carries an `InstallDate`.
    pub install_date: String,
    /// Bytes, as the source gives them; `None` when it gives no size, never 0 for that (rules 33,
    /// 34). Windows: `EstimatedSize` (KiB), none when the value is missing or 0 (no installed
    /// program takes 0 bytes: an installer writes 0 when it gives no size). Linux: the package
    /// database's size (dpkg `Installed-Size` in KiB, rpm `%{SIZE}`, pacman `%SIZE%`, Flatpak's
    /// size column, a Snap's file), none when it is missing or not a number; a size of 0 given
    /// there is a reading (a package without files). macOS: the allocated bytes of the bundle or
    /// Cellar folder, filled in later by [`sizes`], none until then and when the folder cannot be
    /// read.
    pub size: Option<u64>,
    pub location: String,
    /// Where the entry comes from: "Machine (64-bit)", "Machine (32-bit)" or "User" on Windows;
    /// "dpkg", "rpm", "pacman", "Flatpak", "Flatpak (user)", "Snap" or "Desktop entry" on Linux;
    /// "Application", "User" or "Homebrew" on macOS.
    pub scope: &'static str,
    pub key: String,
}

/// `20240131` -> `2024-01-31`.
pub fn format_install_date(s: &str) -> String {
    let s = s.trim();
    if s.len() == 8 && s.chars().all(|c| c.is_ascii_digit()) {
        format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..])
    } else {
        s.to_string()
    }
}

#[cfg(windows)]
pub fn read() -> Result<Vec<App>, String> {
    use super::winutil::{Key, View};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    let sources = [
        (HKEY_LOCAL_MACHINE, View::Wow64_64, "Machine (64-bit)"),
        (HKEY_LOCAL_MACHINE, View::Wow64_32, "Machine (32-bit)"),
        (HKEY_CURRENT_USER, View::Default, "User"),
    ];
    let mut out: Vec<App> = Vec::new();
    for (root, view, scope) in sources {
        let Some(base) = Key::open(root, PATH, view) else { continue };
        for sub in base.subkeys() {
            let Some(k) = base.subkey(&sub) else { continue };
            let Some(name) = k.string("DisplayName") else { continue };
            // Hide updates and components the way Apps & features does.
            if k.u32("SystemComponent") == Some(1) || k.string("ParentKeyName").is_some() || k.string("ReleaseType").map(|r| r.contains("Update")).unwrap_or(false) {
                continue;
            }
            let app = App {
                name: name.trim().to_string(),
                publisher: k.string("Publisher").unwrap_or_default().trim().to_string(),
                version: k.string("DisplayVersion").unwrap_or_default(),
                install_date: k.string("InstallDate").map(|d| format_install_date(&d)).unwrap_or_default(),
                size: estimated_size(k.u32("EstimatedSize")),
                location: k.string("InstallLocation").unwrap_or_default().trim_matches('"').to_string(),
                scope,
                key: sub,
            };
            if !out.iter().any(|a| a.name == app.name && a.version == app.version) {
                out.push(app);
            }
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    Ok(out)
}

/// Bytes from a registry `EstimatedSize` (KiB): none when the value is missing or 0, which is
/// what an installer writes when it gives no size (see [`App::size`]).
#[cfg_attr(not(windows), allow(dead_code))]
fn estimated_size(kib: Option<u32>) -> Option<u64> {
    kib.filter(|k| *k > 0).map(|k| u64::from(k) * 1024)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn read() -> Result<Vec<App>, String> {
    Err(format!("installed apps are not implemented on {}", crate::platform::os_name()))
}

/// Drops repeats of a (source, key) and sorts by name.
#[cfg_attr(windows, allow(dead_code))]
fn finish(apps: &mut Vec<App>) {
    let mut seen = std::collections::HashSet::new();
    apps.retain(|a| seen.insert((a.scope, a.key.clone())));
    apps.sort_by_key(|a| a.name.to_lowercase());
}

/// The sources in a list, most entries first, as "dpkg, Flatpak and Snap".
pub fn sources(apps: &[App]) -> String {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for a in apps {
        let base = a.scope.split(" (").next().unwrap_or(a.scope);
        match counts.iter_mut().find(|c| c.0 == base) {
            Some(c) => c.1 += 1,
            None => counts.push((base, 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let names: Vec<&str> = counts.iter().map(|c| c.0).collect();
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_matched_by_location() {
        let app = |loc: &str| App { location: loc.into(), ..Default::default() };
        let mut apps = vec![app("/Applications/A.app"), app("/Applications/B.app"), app("")];
        let n = apply_sizes(&mut apps, &[("/Applications/B.app".into(), 42), ("/x".into(), 7)]);
        assert_eq!((n, apps[0].size, apps[1].size, apps[2].size), (1, None, Some(42), None), "a location without a size keeps none");
        let n = apply_sizes(&mut apps, &[("/Applications/A.app".into(), 0)]);
        assert_eq!((n, apps[0].size), (1, Some(0)), "a size of 0 that was read is a reading");
    }

    /// `EstimatedSize`: KiB to bytes; missing or 0 is no size (the installer gave none).
    #[test]
    fn estimated_size_of_0_is_no_size() {
        assert_eq!(estimated_size(Some(612)), Some(612 * 1024));
        assert_eq!(estimated_size(Some(u32::MAX)), Some(u64::from(u32::MAX) * 1024), "no overflow");
        assert_eq!(estimated_size(Some(0)), None);
        assert_eq!(estimated_size(None), None);
    }

    #[test]
    fn date_format() {
        assert_eq!(format_install_date("20240131"), "2024-01-31");
        assert_eq!(format_install_date("1/2/2024"), "1/2/2024");
    }

    #[test]
    fn source_lists() {
        let app = |scope| App { scope, ..Default::default() };
        assert_eq!(sources(&[]), "");
        assert_eq!(sources(&[app("Snap")]), "Snap");
        assert_eq!(sources(&[app("Snap"), app("dpkg"), app("dpkg"), app("dpkg"), app("Flatpak (user)"), app("Flatpak")]), "dpkg, Flatpak and Snap");
        let named = |name: &str, scope| App { name: name.into(), key: "x".into(), scope, ..Default::default() };
        let mut list = vec![named("b", "dpkg"), named("B", "dpkg"), named("a", "Snap")];
        finish(&mut list);
        assert_eq!(list.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    }

    #[cfg(windows)]
    #[test]
    fn lists_some_apps() {
        let apps = read().unwrap();
        assert!(!apps.is_empty(), "every Windows install lists at least one app");
        assert!(apps.iter().all(|a| !a.name.is_empty()));
    }
}
