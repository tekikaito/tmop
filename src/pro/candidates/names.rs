//! Names and versions for the clean-up candidates (#339): which installed app an installer file
//! or an app data folder may belong to. Pure; every rule errs towards "it may belong to an app".

use super::AppRef;
use serde::Serialize;
use std::cmp::Ordering;

/// Words that say nothing about which app a name is: packaging, architecture, language, company
/// suffixes. Dropped before names are compared.
const NOISE: &[&str] = &[
    "setup", "install", "installer", "installation", "x64", "x86", "x32", "amd64", "arm64", "aarch64", "win", "win32", "win64", "windows", "64bit", "32bit", "bit", "full", "offline", "online", "web", "latest",
    "release", "stable", "portable", "user", "machine", "system", "en", "us", "gb", "de", "fr", "es", "multi", "lang", "msi", "exe", "inc", "llc", "ltd", "gmbh", "corp", "corporation", "co", "company",
    "software", "technologies", "the", "and", "for", "edition", "version", "update", "build", "bin",
];

/// Lower-case alphanumeric words of `s` (anything else separates).
pub fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect()
}

/// `s` lower-cased with only its letters and digits: "Visual Studio" -> "visualstudio".
pub fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// A word that is a number or a version piece (`120`, `v20`, `2b`... are not names).
fn numeric(w: &str) -> bool {
    let w = w.strip_prefix('v').unwrap_or(w);
    !w.is_empty() && w.chars().all(|c| c.is_ascii_digit())
}

/// The words of `s` that can name an app: no noise, no numbers.
pub fn name_words(s: &str) -> Vec<String> {
    words(s).into_iter().filter(|w| !numeric(w) && !NOISE.contains(&w.as_str())).collect()
}

/// The first version in `s`: at least two dot-separated numbers (`1.2`, `v20.10.0`, `3.12.1.4`),
/// at most six parts. A lone number is not a version (`7z2301`, `Setup64`). `None` when there is
/// none or a part does not fit.
pub fn version_in(s: &str) -> Option<Vec<u64>> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // Start at a digit that does not continue a word of letters, except a leading `v`.
        let starts = b[i].is_ascii_digit() && (i == 0 || !b[i - 1].is_ascii_alphanumeric() || (b[i - 1] == b'v' && (i < 2 || !b[i - 2].is_ascii_alphanumeric())));
        if !starts {
            i += 1;
            continue;
        }
        let mut parts = Vec::new();
        let mut j = i;
        loop {
            let k = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            parts.push(std::str::from_utf8(&b[k..j]).ok()?.parse::<u64>().ok()?);
            if j + 1 < b.len() && b[j] == b'.' && b[j + 1].is_ascii_digit() && parts.len() < 6 {
                j += 1;
            } else {
                break;
            }
        }
        if parts.len() >= 2 {
            return Some(parts);
        }
        i = j.max(i + 1);
    }
    None
}

/// Compares two versions part by part; a missing part counts as 0 (`1.2` == `1.2.0`).
pub fn cmp_version(a: &[u64], b: &[u64]) -> Ordering {
    for i in 0..a.len().max(b.len()) {
        match a.get(i).copied().unwrap_or(0).cmp(&b.get(i).copied().unwrap_or(0)) {
            Ordering::Equal => {}
            o => return o,
        }
    }
    Ordering::Equal
}

/// "1.2.3".
pub fn version_text(v: &[u64]) -> String {
    v.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(".")
}

/// Words that name a processor architecture: dropped from both names before they are compared
/// ([`arch_in`] compares them). Nothing else is, except one "setup" or "installer" of the file.
const ARCH_WORDS: &[&str] = &["x64", "x86", "amd64", "arm64", "aarch64", "i386", "i686", "win64", "64bit", "32bit"];

/// Words that never identify a product on their own: an installer named only by them ("driver",
/// "update") says nothing about which app it is for.
const GENERIC: &[&str] = &[
    "driver", "drivers", "update", "updater", "upgrade", "patch", "hotfix", "tool", "tools", "utility", "utilities", "app", "application", "client", "launcher", "runtime", "redistributable",
    "redist", "package", "sdk", "service", "plugin", "addon", "helper", "agent", "manager", "suite", "program", "download", "downloader", "software", "system", "web", "portable", "server",
];

/// `s` without its dotted versions ("1.2", "v20.10.0").
fn without_versions(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for part in s.split_inclusive(|c: char| !(c.is_alphanumeric() || c == '.')) {
        let end = part.char_indices().next_back().filter(|(_, c)| !(c.is_alphanumeric() || *c == '.')).map(|(i, _)| i).unwrap_or(part.len());
        // Keep what is not a version, in a run like "studio.2.1.x64".
        let pieces: Vec<&str> = part[..end].split('.').collect();
        let num = |i: usize| pieces.get(i).is_some_and(|p| numeric(p));
        for (i, p) in pieces.iter().enumerate() {
            let in_version = num(i) && ((i > 0 && num(i - 1)) || num(i + 1));
            if !in_version {
                out.push_str(p);
            }
            out.push(' ');
        }
    }
    out
}

/// The words that name a product, for the exact match: everything but dotted versions and the
/// architecture. A lone number stays ("Tool 10" is not "Tool 11"), `+` and `#`
/// count as words ("Pad++" is not "Pad").
pub fn product_words(s: &str) -> Vec<String> {
    let low = s.to_lowercase().replace("x86_64", " x64 ").replace("x86-64", " x64 ").replace("64-bit", " x64 ").replace("32-bit", " x86 ").replace('+', " plus ").replace('#', " sharp ");
    words(&without_versions(&low)).into_iter().filter(|w| !ARCH_WORDS.contains(&w.as_str())).collect()
}

/// A processor architecture named in a file or app name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Arch {
    X86,
    X64,
    Arm64,
}

/// The architecture `s` names: `x86`, `i386`, `i686`, "32-bit" are [`Arch::X86`]; `x64`,
/// `amd64`, `x86_64`, `win64`, "64-bit" are [`Arch::X64`]; `arm64`, `aarch64` are
/// [`Arch::Arm64`]. `None` when it names none or more than one.
pub fn arch_in(s: &str) -> Option<Arch> {
    let low = s.to_lowercase();
    let mut found: Vec<Arch> = Vec::new();
    let mut add = |a: Arch| {
        if !found.contains(&a) {
            found.push(a)
        }
    };
    // `x86_64` / `x86-64` before the words: split, it would read as "x86" and "64".
    let rest = low.replace("x86_64", " x64 ").replace("x86-64", " x64 ");
    let w = words(&rest);
    for (i, word) in w.iter().enumerate() {
        let bit = w.get(i + 1).is_some_and(|n| n == "bit");
        match word.as_str() {
            "x86" | "i386" | "i686" | "32bit" => add(Arch::X86),
            "32" if bit => add(Arch::X86),
            "x64" | "amd64" | "win64" | "64bit" => add(Arch::X64),
            "64" if bit => add(Arch::X64),
            "arm64" | "aarch64" => add(Arch::Arm64),
            _ => {}
        }
    }
    match found.as_slice() {
        [a] => Some(*a),
        _ => None,
    }
}

/// Words that mark a file name as a setup file. One of them is dropped from it.
const MARKERS: &[&str] = &["setup", "installer"];

/// What an installer file name says about the installed apps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallerMatch {
    /// Its name matches no installed app, or it is not named like a setup file.
    None,
    /// It matches more than one installed app: TMOP cannot tell which.
    Several,
    One(AppRef),
}

/// The installed app an installer file `name` (with extension) is for.
///
/// Rule: the file is named like a setup file (one of [`MARKERS`] as a word, or a Windows package:
/// `.msi`, `.msix`, `.appx`), and its [`product_words`] without that one marker *equal* the app's,
/// at least four letters of them in words that are not [`GENERIC`]. Any other word more or less is
/// no match: "quillby-full-setup" is not "Quillby". Exactly one app must match, and no other app
/// may be named like the file with its marker ("Quillby Installer").
pub fn match_installer(name: &str, apps: &[AppRef]) -> InstallerMatch {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let full = product_words(stem);
    let mut want = full.clone();
    let marker = want.iter().rposition(|w| MARKERS.contains(&w.as_str()));
    if let Some(i) = marker {
        want.remove(i);
    } else if !matches!(ext.to_lowercase().as_str(), "msi" | "msix" | "msixbundle" | "appx" | "appxbundle") {
        return InstallerMatch::None;
    }
    if want.iter().filter(|w| !GENERIC.contains(&w.as_str()) && !numeric(w)).map(|w| w.chars().count()).sum::<usize>() < 4 {
        return InstallerMatch::None;
    }
    let mut hits = apps.iter().filter(|a| product_words(&a.name) == want);
    let Some(first) = hits.next() else { return InstallerMatch::None };
    // One app listed twice the same way is still one app; another version, architecture
    // or publisher is not.
    let other = hits.any(|a| !a.name.eq_ignore_ascii_case(&first.name) || a.version != first.version || a.arch != first.arch || !a.publisher.trim().eq_ignore_ascii_case(first.publisher.trim()));
    if other || (marker.is_some() && apps.iter().any(|a| product_words(&a.name) == full)) {
        return InstallerMatch::Several;
    }
    InstallerMatch::One(first.clone())
}

/// How the version of a setup file stands to the installed app's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pair {
    /// Same major and minor version, and the file is not newer than anything the app says.
    Covered { file: Vec<u64>, installed: Vec<u64> },
    /// Same major and minor version, but the file is newer.
    Newer { file: Vec<u64>, installed: Vec<u64> },
    /// Another major or minor version: 3.11 and 3.12 can be installed side by side.
    OtherLine { file: Vec<u64>, installed: Vec<u64> },
    /// The file names an architecture that is not known to be the app's.
    OtherArch,
    /// A version is missing, there are several, or the app's own two versions disagree.
    Unclear,
}

/// The versions in `s`, one per run of letters, digits and dots.
fn versions_in(s: &str) -> Vec<Vec<u64>> {
    s.split(|c: char| !(c.is_alphanumeric() || c == '.')).filter_map(version_in).collect()
}

/// Compares setup file `name` with `app`: with the registry's version and, when the app's name
/// states one ("Python 3.12.0 (64-bit)", registry 3.12.150.0), with that one as well.
pub fn pair(name: &str, app: &AppRef) -> Pair {
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    if arch_in(stem).is_some_and(|a| app.arch != Some(a)) {
        return Pair::OtherArch;
    }
    let (files, shown) = (versions_in(stem), versions_in(&app.name));
    let ([file], Some(reg)) = (files.as_slice(), version_in(&app.version)) else { return Pair::Unclear };
    let shown = match shown.as_slice() {
        [] => None,
        [v] => Some(v.clone()),
        _ => return Pair::Unclear,
    };
    let line = |v: &[u64]| [v[0], v[1]];
    if shown.as_deref().is_some_and(|s| line(s) != line(&reg)) {
        return Pair::Unclear;
    }
    let installed = shown.clone().unwrap_or_else(|| reg.clone());
    let file = file.clone();
    if line(&file) != line(&reg) {
        return Pair::OtherLine { file, installed };
    }
    if cmp_version(&file, &reg) == Ordering::Greater || cmp_version(&file, &installed) == Ordering::Greater {
        return Pair::Newer { file, installed };
    }
    // Without a version in the app's name: a registry version of another length may count its
    // third part differently (2.0.51234.0 for 2.0.3), so the shared parts must be equal.
    let k = file.len().min(reg.len());
    if shown.is_none() && file.len() != reg.len() && file[..k] != reg[..k] {
        return Pair::Unclear;
    }
    Pair::Covered { file, installed }
}

/// The installed app whose name or publisher folder `folder` may be, if any.
///
/// Rule (any of these is a match): the squashed folder name and the squashed app name, its
/// product words or the publisher's start with one another (at least three characters: "3-Tab"
/// is "3-Tab 1.2 (x64)", "7-Zip" is "7-Zip 23.01"); one of the squashed product words or
/// publisher words has at least four characters and is contained in the other; or a word of at
/// least four letters of the folder name equals such a word of the app name or publisher.
/// Generous on purpose: a match keeps the folder off the leftovers list.
pub fn folder_app(folder: &str, apps: &[AppRef]) -> Option<String> {
    let fk = squash(folder);
    if fk.is_empty() {
        return None;
    }
    let fw: Vec<String> = name_words(folder).into_iter().filter(|w| w.chars().count() >= 4).collect();
    let prefix = |a: &str, b: &str| {
        let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
        short.chars().count() >= 3 && long.starts_with(short)
    };
    for a in apps {
        if prefix(&fk, &squash(&a.name)) || prefix(&fk, &squash(&a.publisher)) {
            return Some(a.name.clone());
        }
        let (aw, pw) = (name_words(&a.name), name_words(&a.publisher));
        for words in [&aw, &pw] {
            let k: String = words.concat();
            if k.is_empty() {
                continue;
            }
            let hit = prefix(&fk, &k) || (fk.chars().count() >= 4 && k.contains(&fk)) || (k.chars().count() >= 4 && fk.contains(&k)) || fw.iter().any(|w| words.contains(w));
            if hit {
                return Some(a.name.clone());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, publisher: &str, version: &str) -> AppRef {
        AppRef { name: name.into(), publisher: publisher.into(), version: version.into(), arch: arch_in(name), home: vec![] }
    }

    /// The name of the one app that matches.
    fn one(file: &str, apps: &[AppRef]) -> Option<String> {
        match match_installer(file, apps) {
            InstallerMatch::One(a) => Some(a.name),
            _ => None,
        }
    }

    #[test]
    fn installer_names_against_a_made_up_inventory() {
        let apps = [app("Example Browser (x64 en-US)", "Example", "121.0.1"), app("Example Photo Studio", "Example Labs GmbH", "")];
        assert_eq!(match_installer("Browser Setup 120.0.exe", &apps), InstallerMatch::None, "not the whole name");
        assert_eq!(match_installer("Example Browser Setup 120.0.exe", &apps), InstallerMatch::None, "the language is part of the name");
        assert_eq!(one("example-photo-studio-setup.exe", &apps).as_deref(), Some("Example Photo Studio"));
        assert_eq!(one("Example Photo Studio Installer (x64).exe", &apps).as_deref(), Some("Example Photo Studio"));
        assert_eq!(match_installer("photo-studio-setup.exe", &apps), InstallerMatch::None, "a part of the name is no match");
        assert_eq!(match_installer("studio-photo-example-setup.exe", &apps), InstallerMatch::None, "the words must be in the app's order");
        assert_eq!(match_installer("setup.exe", &apps), InstallerMatch::None, "nothing but the marker");
        assert_eq!(match_installer("abc-1.0.msi", &[app("Abc", "", "1.0")]), InstallerMatch::None, "fewer than four letters never match");
        assert_eq!(match_installer("unrelated-tool-2.0.msi", &apps), InstallerMatch::None);
        let twins = [app("Example Studio", "", "1.0"), app("Example-Studio", "", "2.0")];
        assert_eq!(match_installer("Example Studio Setup 1.0.exe", &twins), InstallerMatch::Several, "two different apps match: no guess");
        let doubled = [app("Example Studio", "", "1.0"), app("Example Studio", "", "1.0")];
        assert!(matches!(match_installer("example-studio-1.0.msi", &doubled), InstallerMatch::One(_)), "one app listed twice is one app");
        let vendors = [app("Example Studio", "Example", "1.0"), app("Example Studio", "Other Example", "1.0")];
        assert_eq!(match_installer("example-studio-1.0.msi", &vendors), InstallerMatch::Several, "two publishers are two apps");
        assert_eq!(match_installer("", &apps), InstallerMatch::None);
        assert_eq!(match_installer("no-extension", &[]), InstallerMatch::None);
    }

    /// Any word more than the app's name and one marker is another product or edition.
    #[test]
    fn only_a_marker_and_the_architecture_are_dropped() {
        let q = [app("Quillby 2.1", "Quill Example", "2.1")];
        assert!(one("quillby-setup-2.0.exe", &q).is_some() && one("quillby-2.0-x64.msi", &q).is_some());
        for f in [
            "quillby-full-setup-2.0.exe", "quillby-online-setup-2.0.exe", "quillby-offline-setup-2.0.exe", "quillby-stable-setup-2.0.exe", "quillby-release-setup-2.0.exe", "quillby-pro-setup-2.0.exe",
            "quillby-setup-installer-2.0.exe", "quillby-update-setup-2.0.exe", "quillby-1.0-rc1-setup.exe", "quillby-uninstall-setup-2.0.exe",
        ] {
            assert_eq!(match_installer(f, &q), InstallerMatch::None, "{f}");
        }
        // No marker and no Windows package: a program, not a setup file.
        for f in ["quillby-2.0.exe", "quillby-viewer-2.0.exe", "quillby-install-2.0.exe"] {
            assert_eq!(match_installer(f, &q), InstallerMatch::None, "{f}");
        }
        // Another app is named like the file with its marker.
        let both = [app("Quillby", "", "2.1"), app("Quillby Installer", "", "2.1")];
        assert_eq!(match_installer("quillby-installer-2.0.exe", &both), InstallerMatch::Several);
        assert_eq!(match_installer("quillby-setup-2.0.exe", &[app("Quillby Installer", "", "2.1")]), InstallerMatch::None);
        assert_eq!(product_words("Example.Studio.2.1.3.x86_64-setup"), ["example", "studio", "setup"]);
        let none = |file: &str, name: &str| assert_eq!(match_installer(file, &[app(name, "Example", "9.0")]), InstallerMatch::None, "{file} / {name}");
        none("example-client-setup-2.0.exe", "Example Manager");
        none("example-10-setup-2.0.exe", "Example 11");
        none("example-setup-1.0.exe", "Example++");
        none("example-studio-setup-2.0.exe", "Example Studio Pro");
        none("driver-setup-1.2.exe", "Example Audio Driver");
    }

    /// The version rule: same major and minor, not newer than the registry's nor the name's.
    #[test]
    fn versions_of_a_setup_and_the_installed_app() {
        let py = app("Python 3.12.0 (64-bit)", "", "3.12.150.0");
        let covered = |f: &str, a: &AppRef| matches!(pair(f, a), Pair::Covered { .. });
        assert!(covered("python-3.12.0-amd64.exe", &py));
        assert!(matches!(pair("python-3.12.7-amd64.exe", &py), Pair::Newer { .. }), "newer than the name says, whatever the registry counts");
        assert!(matches!(pair("python-3.11.9-amd64.exe", &py), Pair::OtherLine { .. }), "3.11 lives beside 3.12");
        assert!(matches!(pair("python-2.7.18.amd64.msi", &py), Pair::OtherLine { .. }));
        assert_eq!(pair("python-3.12.0.exe", &app("Python 3.12.0", "", "3.13.0")), Pair::Unclear, "the app's own versions disagree");
        assert!(matches!(pair("tool-3.12.5.msi", &app("Tool 3.12.9", "", "3.12.1")), Pair::Newer { .. }), "newer than the registry's");
        let t = app("Quillby", "", "2.1.4");
        assert!(covered("quillby-setup-2.1.4.exe", &t) && covered("quillby-setup-2.1.3.exe", &t));
        assert!(matches!(pair("quillby-setup-2.0.exe", &t), Pair::OtherLine { .. }), "another minor version");
        assert!(matches!(pair("quillby-setup-2.1.5.exe", &t), Pair::Newer { .. }));
        assert_eq!(pair("quillby-setup-2.0.3.exe", &app("Quillby", "", "2.0.51234.0")), Pair::Unclear, "third parts that count differently");
        assert_eq!(pair("quillby-setup.exe", &t), Pair::Unclear, "no version in the file name");
        assert_eq!(pair("quillby-2.1.1-setup-2.1.4.exe", &t), Pair::Unclear, "two versions in the file name");
        assert_eq!(pair("quillby-setup-2.1.4.exe", &app("Quillby", "", "")), Pair::Unclear);
        // The architecture must be known to be the app's.
        let x64 = app("Example Tool (x64)", "", "2.0");
        assert_eq!(pair("example-tool-setup-2.0-x86.exe", &x64), Pair::OtherArch);
        assert_eq!(pair("example-tool-setup-2.0-x86.exe", &app("Example Tool", "", "2.0")), Pair::OtherArch);
        assert!(covered("example-tool-setup-2.0-x64.exe", &x64));
    }

    #[test]
    fn architectures_in_names() {
        assert_eq!(arch_in("tool-x86_64.msi"), Some(Arch::X64), "x86_64 is not x86");
        assert_eq!(arch_in("Python 3.12 (64-bit)"), Some(Arch::X64));
        assert_eq!(arch_in("tool (32-bit)"), Some(Arch::X86));
        assert_eq!(arch_in("tool-arm64.exe"), Some(Arch::Arm64));
        assert_eq!(arch_in("tool-x86-x64-bundle.exe"), None, "two architectures: not known");
        assert_eq!(arch_in("tool.exe"), None);
    }

    #[test]
    fn folders_against_a_made_up_inventory() {
        let apps = [app("Example Photo Studio", "Example Labs GmbH", "3.1"), app("Zeta Player", "Zeta Media", "1.0")];
        assert_eq!(folder_app("ExamplePhotoStudio", &apps).as_deref(), Some("Example Photo Studio"), "squashed name");
        assert_eq!(folder_app("Example Labs", &apps).as_deref(), Some("Example Photo Studio"), "publisher folder");
        assert_eq!(folder_app("Zeta", &apps).as_deref(), Some("Zeta Player"), "a four-letter part of the name");
        assert_eq!(folder_app("Zeta Media Updater", &apps).as_deref(), Some("Zeta Player"), "the publisher inside the folder name");
        assert_eq!(folder_app("Studio Backups", &apps).as_deref(), Some("Example Photo Studio"), "one shared word of four letters is enough");
        assert_eq!(folder_app("Gone Tool", &apps), None);
        assert_eq!(folder_app("Ze", &apps), None, "two letters are too few to match a part");
        assert_eq!(folder_app("", &apps), None);
        assert_eq!(folder_app("Gone Tool", &[]), None);
        assert_eq!(folder_app("---", &apps), None);
    }

    /// Short and digit-led names (#339 review): "3-Tab 1.2 (x64)" owns the folder `3-Tab`.
    #[test]
    fn short_and_digit_led_names_match_their_folder() {
        let apps = [app("3-Tab 1.2 (x64)", "", "1.2"), app("7-Zip 23.01 (x64)", "Igor Example", "23.01")];
        assert_eq!(folder_app("3-Tab", &apps).as_deref(), Some("3-Tab 1.2 (x64)"));
        assert_eq!(folder_app("7-Zip", &apps).as_deref(), Some("7-Zip 23.01 (x64)"));
        assert_eq!(folder_app("Abc", &[app("ABC Tool", "", "")]).as_deref(), Some("ABC Tool"));
    }

    #[test]
    fn noise_and_numbers_are_not_names() {
        assert_eq!(name_words("Tool-Setup-x64-v2.1 (64-bit) EN"), vec!["tool"]);
        assert_eq!(squash("Visual Studio Code!"), "visualstudiocode");
        assert_eq!(words("A_b-C d"), vec!["a", "b", "c", "d"]);
    }
}
