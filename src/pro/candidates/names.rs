//! Names and versions for the clean-up candidates (#339): which installed app an installer file
//! or an app data folder may belong to. Pure; every rule errs towards "it may belong to an app".

use super::AppRef;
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

/// What an installer file name says about the installed apps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallerMatch {
    /// Its name matches no installed app.
    None,
    /// It matches more than one installed app: TMOP cannot tell which.
    Several,
    /// It matches exactly one: the app's name, the installer's and the app's version where known.
    One { app: String, installer: Option<Vec<u64>>, installed: Option<Vec<u64>> },
}

/// The installed app an installer file `name` (with extension) is for.
///
/// Rule: the installer's name words (no noise, no numbers) must be non-empty, together at least
/// four letters long, and appear as consecutive words in the app's name words
/// ("Firefox Setup 120.0.exe" matches "Mozilla Firefox (x64 en-US)", "node-v20.10.0-x64.msi"
/// matches "Node.js"). Exactly one app must match; versions are taken from the file name and from
/// the app's version field.
pub fn match_installer(name: &str, apps: &[AppRef]) -> InstallerMatch {
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    let want = name_words(stem);
    if want.is_empty() || want.iter().map(|w| w.len()).sum::<usize>() < 4 {
        return InstallerMatch::None;
    }
    let mut hits = apps.iter().filter(|a| {
        let have = name_words(&a.name);
        have.windows(want.len()).any(|w| w == want.as_slice())
    });
    let Some(first) = hits.next() else { return InstallerMatch::None };
    // The same app listed twice (64-bit and 32-bit entries, say) is still one app.
    if hits.any(|a| !a.name.eq_ignore_ascii_case(&first.name)) {
        return InstallerMatch::Several;
    }
    InstallerMatch::One { app: first.name.clone(), installer: version_in(stem), installed: version_in(&first.version) }
}

/// The installed app whose name or publisher folder `folder` may be, if any.
///
/// Rule (any of these is a match): the squashed folder name equals the squashed app name words or
/// publisher words; it has at least four characters and is contained in either; either has at
/// least four characters and is contained in it; or a word of at least four letters of the folder
/// name equals such a word of the app name or publisher. Generous on purpose: a match keeps the
/// folder off the leftovers list.
pub fn folder_app(folder: &str, apps: &[AppRef]) -> Option<String> {
    let fk = squash(folder);
    if fk.is_empty() {
        return None;
    }
    let fw: Vec<String> = name_words(folder).into_iter().filter(|w| w.chars().count() >= 4).collect();
    for a in apps {
        let (aw, pw) = (name_words(&a.name), name_words(&a.publisher));
        for words in [&aw, &pw] {
            let k: String = words.concat();
            if k.is_empty() {
                continue;
            }
            let hit = fk == k || (fk.chars().count() >= 4 && k.contains(&fk)) || (k.chars().count() >= 4 && fk.contains(&k)) || fw.iter().any(|w| words.contains(w));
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
        AppRef { name: name.into(), publisher: publisher.into(), version: version.into() }
    }

    #[test]
    fn versions_from_names() {
        assert_eq!(version_in("Firefox Setup 120.0"), Some(vec![120, 0]));
        assert_eq!(version_in("node-v20.10.0-x64"), Some(vec![20, 10, 0]));
        assert_eq!(version_in("tool_3.12.1.4_setup"), Some(vec![3, 12, 1, 4]));
        assert_eq!(version_in("7z2301-x64"), None, "a lone number glued to letters is no version");
        assert_eq!(version_in("Setup64"), None);
        assert_eq!(version_in("app 2024"), None, "a lone number is no version");
        assert_eq!(version_in("abc1.2"), None, "digits glued to a word are part of the word");
        assert_eq!(version_in("1.2.3.4.5.6.7"), Some(vec![1, 2, 3, 4, 5, 6]), "at most six parts");
        assert_eq!(version_in("x 99999999999999999999.1"), None, "too large is no reading, not a wrap");
        assert_eq!(version_in(""), None);
        assert_eq!(version_in("1."), None);
        assert_eq!(version_in("..1.2.."), Some(vec![1, 2]));
    }

    #[test]
    fn versions_compare_with_missing_parts_as_zero() {
        assert_eq!(cmp_version(&[1, 2], &[1, 2, 0]), Ordering::Equal);
        assert_eq!(cmp_version(&[1, 10], &[1, 9, 9]), Ordering::Greater);
        assert_eq!(cmp_version(&[2], &[10]), Ordering::Less, "numbers, not text");
        assert_eq!(cmp_version(&[], &[]), Ordering::Equal);
        assert_eq!(version_text(&[1, 2, 3]), "1.2.3");
    }

    #[test]
    fn installer_names_against_a_made_up_inventory() {
        let apps = [app("Mozilla Firefox (x64 en-US)", "Mozilla", "121.0.1"), app("Node.js", "Node.js Foundation", "20.10.0"), app("Example Photo Studio", "Example Labs GmbH", "")];
        let one = |a: &str, i: Option<Vec<u64>>, v: Option<Vec<u64>>| InstallerMatch::One { app: a.into(), installer: i, installed: v };
        assert_eq!(match_installer("Firefox Setup 120.0.exe", &apps), one("Mozilla Firefox (x64 en-US)", Some(vec![120, 0]), Some(vec![121, 0, 1])));
        assert_eq!(match_installer("node-v20.10.0-x64.msi", &apps), one("Node.js", Some(vec![20, 10, 0]), Some(vec![20, 10, 0])));
        assert_eq!(match_installer("photo-studio-setup.exe", &apps), one("Example Photo Studio", None, None), "words in a row; no version on either side");
        assert_eq!(match_installer("studio-photo.exe", &apps), InstallerMatch::None, "the words must be in the app's order");
        assert_eq!(match_installer("setup.exe", &apps), InstallerMatch::None, "nothing but noise");
        assert_eq!(match_installer("abc-1.0.msi", &apps), InstallerMatch::None, "fewer than four letters never match");
        assert_eq!(match_installer("unrelated-tool-2.0.msi", &apps), InstallerMatch::None);
        let twins = [app("Example Studio", "", "1.0"), app("Example Studio Pro", "", "2.0")];
        assert_eq!(match_installer("Example Studio 1.0.exe", &twins), InstallerMatch::Several, "two different apps match: no guess");
        let doubled = [app("Example Studio", "", "1.0"), app("Example Studio", "", "1.0")];
        assert!(matches!(match_installer("example-studio-1.0.exe", &doubled), InstallerMatch::One { .. }), "one app listed twice is one app");
        assert_eq!(match_installer("", &apps), InstallerMatch::None);
        assert_eq!(match_installer("no-extension", &[]), InstallerMatch::None);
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
        assert_eq!(folder_app("Zet", &apps), None, "three letters are too few to match a part");
        assert_eq!(folder_app("", &apps), None);
        assert_eq!(folder_app("Gone Tool", &[]), None);
        assert_eq!(folder_app("---", &apps), None);
    }

    #[test]
    fn noise_and_numbers_are_not_names() {
        assert_eq!(name_words("Tool-Setup-x64-v2.1 (64-bit) EN"), vec!["tool"]);
        assert_eq!(squash("Visual Studio Code!"), "visualstudiocode");
        assert_eq!(words("A_b-C d"), vec!["a", "b", "c", "d"]);
    }
}
