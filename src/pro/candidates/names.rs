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

/// Words of a setup file's name that are packaging: dropped from both names before an installer is
/// compared with an app. Few on purpose, any other word must be equal.
const PACKAGING: &[&str] = &[
    "setup", "install", "installer", "installation", "x64", "x86", "x32", "amd64", "arm64", "aarch64", "i386", "i686", "win", "win32", "win64", "windows", "64bit", "32bit", "bit", "msi", "exe",
    "en", "us", "offline", "online", "full", "release", "stable", "version",
];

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

/// The words that name a product, for the exact match: everything but dotted versions, the
/// architecture and [`PACKAGING`]. A lone number stays ("Tool 10" is not "Tool 11"), `+` and `#`
/// count as words ("Pad++" is not "Pad").
pub fn product_words(s: &str) -> Vec<String> {
    let low = s.to_lowercase().replace("x86_64", " x64 ").replace("x86-64", " x64 ").replace("64-bit", " x64 ").replace("32-bit", " x86 ").replace('+', " plus ").replace('#', " sharp ");
    words(&without_versions(&low)).into_iter().filter(|w| !PACKAGING.contains(&w.as_str())).collect()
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

/// What an installer file name says about the installed apps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallerMatch {
    /// Its name matches no installed app.
    None,
    /// It matches more than one installed app: TMOP cannot tell which.
    Several,
    /// It matches exactly one: the app's name, the installer's and the app's version where known,
    /// and whether the installer names an architecture that is not known to be the app's.
    One { app: String, installer: Option<Vec<u64>>, installed: Option<Vec<u64>>, arch_conflict: bool },
}

/// The installed app an installer file `name` (with extension) is for.
///
/// Rule: the installer's [`product_words`] *equal* the app's, and at least four letters of them
/// are in words that are not [`GENERIC`]. A part of the name is no match ("Example-Studio-2.0.exe"
/// is not "Example Studio Pro"). Exactly one app must match.
pub fn match_installer(name: &str, apps: &[AppRef]) -> InstallerMatch {
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    let want = product_words(stem);
    if want.iter().filter(|w| !GENERIC.contains(&w.as_str()) && !numeric(w)).map(|w| w.chars().count()).sum::<usize>() < 4 {
        return InstallerMatch::None;
    }
    let mut hits = apps.iter().filter(|a| product_words(&a.name) == want);
    let Some(first) = hits.next() else { return InstallerMatch::None };
    // One app listed twice the same way is still one app; another version or architecture is not.
    if hits.any(|a| !a.name.eq_ignore_ascii_case(&first.name) || a.version != first.version || a.arch != first.arch) {
        return InstallerMatch::Several;
    }
    let arch_conflict = arch_in(stem).is_some_and(|a| first.arch != Some(a));
    InstallerMatch::One { app: first.name.clone(), installer: version_in(stem), installed: version_in(&first.version), arch_conflict }
}

/// Both versions read in the same scheme: the same major version (a 3.2 installer is not
/// compared with an installed 2024.1, nor 2.7 with 3.12).
pub fn same_scheme(a: &[u64], b: &[u64]) -> bool {
    a.len() >= 2 && b.len() >= 2 && a[0] == b[0]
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
        AppRef { name: name.into(), publisher: publisher.into(), version: version.into(), arch: arch_in(name) }
    }

    fn one(a: &str, i: Option<Vec<u64>>, v: Option<Vec<u64>>) -> InstallerMatch {
        InstallerMatch::One { app: a.into(), installer: i, installed: v, arch_conflict: false }
    }

    #[test]
    fn installer_names_against_a_made_up_inventory() {
        let apps = [app("Mozilla Firefox (x64 en-US)", "Mozilla", "121.0.1"), app("Example Photo Studio", "Example Labs GmbH", "")];
        assert_eq!(match_installer("Firefox Setup 120.0.exe", &apps), InstallerMatch::None, "not the whole name");
        assert_eq!(match_installer("Mozilla Firefox Setup 120.0.exe", &apps), one("Mozilla Firefox (x64 en-US)", Some(vec![120, 0]), Some(vec![121, 0, 1])));
        assert_eq!(match_installer("example-photo-studio-setup.exe", &apps), one("Example Photo Studio", None, None), "same words; no version on either side");
        assert_eq!(match_installer("photo-studio-setup.exe", &apps), InstallerMatch::None, "a part of the name is no match");
        assert_eq!(match_installer("studio-photo-example.exe", &apps), InstallerMatch::None, "the words must be in the app's order");
        assert_eq!(match_installer("setup.exe", &apps), InstallerMatch::None, "nothing but noise");
        assert_eq!(match_installer("abc-1.0.msi", &[app("Abc", "", "1.0")]), InstallerMatch::None, "fewer than four letters never match");
        assert_eq!(match_installer("unrelated-tool-2.0.msi", &apps), InstallerMatch::None);
        let twins = [app("Example Studio", "", "1.0"), app("Example-Studio", "", "2.0")];
        assert_eq!(match_installer("Example Studio 1.0.exe", &twins), InstallerMatch::Several, "two different apps match: no guess");
        let doubled = [app("Example Studio", "", "1.0"), app("Example Studio", "", "1.0")];
        assert!(matches!(match_installer("example-studio-1.0.exe", &doubled), InstallerMatch::One { .. }), "one app listed twice is one app");
        assert_eq!(match_installer("", &apps), InstallerMatch::None);
        assert_eq!(match_installer("no-extension", &[]), InstallerMatch::None);
    }

    /// The review's examples (#339): none of these is the installed app's own installer.
    #[test]
    fn near_misses_are_no_match_or_no_safe_pair() {
        let pro = [app("Example Studio Pro", "Example", "3.0")];
        assert_eq!(match_installer("Example-Studio-2.0.exe", &pro), InstallerMatch::None, "a word subsequence is no match");
        let drv = [app("Example Audio Driver", "Example", "5.1")];
        assert_eq!(match_installer("driver-1.2.exe", &drv), InstallerMatch::None, "a generic word never counts");
        let py = [app("Python 3.12.0 (64-bit)", "Python Software Foundation", "3.12.150.0")];
        let InstallerMatch::One { installer: Some(iv), installed: Some(av), .. } = match_installer("python-2.7.18.amd64.msi", &py) else { panic!("same product") };
        assert!(!same_scheme(&iv, &av), "2.7 and 3.12 are different major versions");
        let x64 = [app("Example Tool (x64)", "", "2.0")];
        assert!(matches!(match_installer("example-tool-2.0-x86.exe", &x64), InstallerMatch::One { arch_conflict: true, .. }), "an x86 installer for an x64 app");
        assert!(matches!(match_installer("example-tool-2.0-x86.exe", &[app("Example Tool", "", "2.0")]), InstallerMatch::One { arch_conflict: true, .. }), "the app's architecture is not known");
        assert!(matches!(match_installer("example-tool-2.0-x64.exe", &x64), InstallerMatch::One { arch_conflict: false, .. }));
        assert!(!same_scheme(&[3, 2], &[2024, 1]), "3.2 is not compared with 2024.1");
        assert!(same_scheme(&[3, 2], &[3, 12, 1]) && !same_scheme(&[3], &[3, 1]));
    }

    /// Only packaging words are dropped: another generic word, a lone number or a sign is a
    /// different product.
    #[test]
    fn other_products_of_a_family_do_not_match() {
        let none = |file: &str, name: &str| assert_eq!(match_installer(file, &[app(name, "Example", "9.0")]), InstallerMatch::None, "{file} / {name}");
        none("example-client-2.0.exe", "Example Manager");
        none("example-update-2.0.exe", "Example");
        none("example-10-2.0.exe", "Example 11");
        none("example-1.0.exe", "Example++");
        none("example-1.0-rc1.exe", "Example");
        assert_eq!(product_words("Example.Studio.2.1.3.x86_64-setup"), ["example", "studio"]);
        let two = [app("Example Tool", "", "1.0"), app("Example Tool", "", "3.0")];
        assert_eq!(match_installer("example-tool-1.0.exe", &two), InstallerMatch::Several, "two versions side by side: no guess");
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
