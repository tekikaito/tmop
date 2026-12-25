//! The user's folder in a finding (#336).
//!
//! Event text can hold a path with the user's name in it ("C:\Users\name\AppData\..."). TMOP shows
//! it on this PC as it is, but each finding keeps the user-profile folders it found
//! ([`super::Finding::user_folders`]) so a feature that sends or saves findings can replace them.
//!
//! Rule 59 (TESTING.md): a user-profile folder is the part of a path up to and including the folder
//! under `Users` (Windows, any drive or device prefix, either slash, any case) or under `/home` or
//! `/Users` (Linux, macOS). The shared folders (Public, Default, Default User, All Users) are not a
//! user's. [`user_folders`] finds every such folder once (case ignored); [`redact`] replaces each
//! occurrence of them, in any case, by [`PLACEHOLDER`], and leaves the rest of the text as it is.
//! When a folder name cannot be told apart from what follows (no slash after it), more is replaced,
//! never less. Neither function reads the environment or the file system.

use super::Finding;

/// What a user folder is replaced with.
pub const PLACEHOLDER: &str = "<user folder>";

/// Folder names under `Users` that belong to no one user.
const SHARED: [&str; 5] = ["public", "default", "default user", "all users", "shared"];

/// The longest value looked at, in bytes; the rest of a longer one is not searched (rule 53).
const MAX_SCAN: usize = 64 * 1024;

/// The user-profile folders in `texts`, each once (the first spelling), in the order found.
pub fn user_folders<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in texts {
        let t = cut(t, MAX_SCAN);
        for f in folders_in(t) {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(&f)) {
                out.push(f);
            }
        }
    }
    out
}

/// `text` with every occurrence of each of `folders` (case ignored) replaced by [`PLACEHOLDER`].
pub fn redact(text: &str, folders: &[String]) -> String {
    // The longest first, so a folder that contains another is replaced whole.
    let mut sorted: Vec<&str> = folders.iter().map(|s| s.as_str()).filter(|s| !s.is_empty()).collect();
    sorted.sort_by_key(|s| std::cmp::Reverse(s.len()));
    let mut out = text.to_string();
    for f in sorted {
        out = replace_ignore_case(&out, f, PLACEHOLDER);
    }
    out
}

/// A finding's text with its user folders replaced.
pub fn redacted_text(f: &Finding) -> String {
    redact(&f.text, &f.user_folders)
}

/// A copy of `f` with its user folders replaced in the subject, the text and the data.
pub fn redacted(f: &Finding) -> Finding {
    let r = |s: &str| redact(s, &f.user_folders);
    Finding { subject: r(&f.subject), text: r(&f.text), data: f.data.iter().map(|(k, v)| (k.clone(), r(v))).collect(), user_folders: Vec::new(), ..f.clone() }
}

/// The folders in one text.
fn folders_in(t: &str) -> Vec<String> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        // A separator, then "users", "home" (Linux) and a separator.
        let sep = b[i];
        if sep != b'\\' && sep != b'/' {
            i += 1;
            continue;
        }
        let rest = &b[i + 1..];
        let word = if starts_ci(rest, b"users") {
            5
        } else if sep == b'/' && starts_ci(rest, b"home") {
            4
        } else {
            i += 1;
            continue;
        };
        let after = i + 1 + word;
        if after >= b.len() || (b[after] != b'\\' && b[after] != b'/') {
            i += 1;
            continue;
        }
        // The name: up to the next separator or a character no folder name has.
        let name_start = after + 1;
        let mut end = name_start;
        while end < b.len() && !ends_name(b[end]) {
            end += 1;
        }
        let name = t[name_start..end].trim_end();
        let end = name_start + name.len();
        if name.is_empty() || name == "." || name == ".." || SHARED.iter().any(|s| name.eq_ignore_ascii_case(s)) {
            i = after;
            continue;
        }
        // The prefix: the drive or device in front ("C:", "\Device\HarddiskVolume3", "\\?\C:").
        let mut start = i;
        while start > 0 && !starts_path(b[start - 1]) {
            start -= 1;
        }
        out.push(t[start..end].to_string());
        i = end;
    }
    out
}

/// A byte that cannot be part of a folder name (ASCII only, so a cut is on a char boundary).
fn ends_name(c: u8) -> bool {
    matches!(c, b'\\' | b'/' | b'"' | b'\'' | b'<' | b'>' | b'|' | b':' | b'*' | b'?' | b';' | b',' | b')' | b'(' | b'\r' | b'\n' | b'\t' | 0)
}

/// A byte before which a path cannot go on (the path starts after it).
fn starts_path(c: u8) -> bool {
    matches!(c, b' ' | b'"' | b'\'' | b'(' | b'=' | b'<' | b'>' | b'|' | b',' | b';' | b'\r' | b'\n' | b'\t' | 0)
}

fn starts_ci(b: &[u8], word: &[u8]) -> bool {
    b.len() >= word.len() && b[..word.len()].eq_ignore_ascii_case(word)
}

/// `s` cut to at most `max` bytes, on a char boundary.
fn cut(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// `s` with each occurrence of `pat` (ASCII case ignored) replaced by `with`.
fn replace_ignore_case(s: &str, pat: &str, with: &str) -> String {
    let (b, p) = (s.as_bytes(), pat.as_bytes());
    if p.is_empty() || p.len() > b.len() {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    let mut i = 0;
    while i + p.len() <= b.len() {
        // Both start on a char boundary: `pat` is valid UTF-8 and its first byte is matched exactly
        // unless it is ASCII, so a match never starts inside a character.
        if s.is_char_boundary(i) && b[i..i + p.len()].eq_ignore_ascii_case(p) && s.is_char_boundary(i + p.len()) {
            out.push_str(&s[last..i]);
            out.push_str(with);
            i += p.len();
            last = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&s[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::{Severity, SourceId};

    // All names and paths here are made up.

    #[test]
    fn a_windows_profile_folder_is_found_with_its_drive() {
        assert_eq!(user_folders(["C:\\Users\\alex\\AppData\\Local\\Tool\\tool.exe"]), vec!["C:\\Users\\alex"]);
        assert_eq!(user_folders(["d:/users/Sam Lee/Desktop/x.txt"]), vec!["d:/users/Sam Lee"]);
        assert_eq!(user_folders(["\\Device\\HarddiskVolume3\\Users\\alex\\x.dll"]), vec!["\\Device\\HarddiskVolume3\\Users\\alex"]);
        assert_eq!(user_folders(["\\\\?\\C:\\Users\\alex\\x"]), vec!["\\\\?\\C:\\Users\\alex"]);
    }

    #[test]
    fn unix_home_folders_are_found() {
        assert_eq!(user_folders(["/home/kim/.cache/x"]), vec!["/home/kim"]);
        assert_eq!(user_folders(["/Users/kim/Library/Logs"]), vec!["/Users/kim"]);
    }

    #[test]
    fn shared_folders_and_no_name_are_not_a_users() {
        assert!(user_folders(["C:\\Users\\Public\\Documents\\a.txt", "C:\\Users\\Default\\NTUSER.DAT", "C:\\Users\\All Users\\x", "C:\\Users\\", "C:\\Users", "C:\\Usersx\\alex"]).is_empty());
        assert!(user_folders(["no path here", "", "\\\\\\\\", "/home/", "/home"]).is_empty());
    }

    #[test]
    fn each_folder_is_listed_once_case_ignored() {
        let f = user_folders(["C:\\Users\\alex\\a", "c:\\users\\ALEX\\b", "C:\\Users\\bo\\c"]);
        assert_eq!(f, vec!["C:\\Users\\alex", "C:\\Users\\bo"]);
    }

    #[test]
    fn redact_replaces_every_occurrence_in_any_case_and_nothing_else() {
        let folders = vec!["C:\\Users\\alex".to_string()];
        let text = "tool.exe at C:\\Users\\alex\\AppData\\tool.exe and c:\\USERS\\ALEX\\x.dll crashed";
        assert_eq!(redact(text, &folders), "tool.exe at <user folder>\\AppData\\tool.exe and <user folder>\\x.dll crashed");
        assert_eq!(redact("nothing to replace", &folders), "nothing to replace");
        assert_eq!(redact("C:\\Users\\alexander\\x", &folders), "<user folder>ander\\x", "a longer name sharing the prefix is cut, more replaced rather than less");
        assert_eq!(redact("x", &[]), "x");
        assert_eq!(redact("x", &[String::new()]), "x");
    }

    #[test]
    fn redact_takes_the_longest_folder_first() {
        let folders = vec!["C:\\Users\\al".to_string(), "D:\\Data\\C:\\Users\\al".to_string()];
        assert_eq!(redact("D:\\Data\\C:\\Users\\al\\x", &folders), "<user folder>\\x");
    }

    #[test]
    fn non_ascii_names_are_found_and_replaced() {
        let f = user_folders(["C:\\Users\\Jürgen Öz\\AppData\\x.exe"]);
        assert_eq!(f, vec!["C:\\Users\\Jürgen Öz"]);
        assert_eq!(redact("at C:\\Users\\Jürgen Öz\\AppData", &f), "at <user folder>\\AppData");
        // A match never starts or ends inside a character.
        assert_eq!(redact("ééé", &["é".to_string()]), "<user folder><user folder><user folder>");
    }

    #[test]
    fn a_name_without_a_separator_after_it_takes_the_rest() {
        // More is replaced, never less: the name is not leaked.
        let f = user_folders(["path C:\\Users\\alex crashed"]);
        assert_eq!(f, vec!["C:\\Users\\alex crashed"]);
    }

    #[test]
    fn huge_and_odd_input_does_not_panic() {
        let big = "C:\\Users\\".repeat(20_000) + "é";
        let _ = user_folders([big.as_str()]);
        let _ = user_folders(["\\users\\\u{0}\\", "/home/\u{0}", "\\Users\\é"]);
        let _ = redact(&big, &["C:\\Users\\".into()]);
    }

    #[test]
    fn a_finding_is_redacted_in_text_subject_and_data() {
        static RULE: crate::findings::Rule = crate::findings::Rule { id: "F-test", testing_rule: 59, severity: Severity::Warning, describe: |s, _| format!("{s} crashed") };
        let src = SourceId { id: "test", name: "Test" };
        let o = crate::findings::Observation { rule: &RULE, subject: "C:\\Users\\alex\\tool.exe".into(), time: 10, data: vec![("AppPath".into(), "C:\\Users\\alex\\tool.exe".into())], severity: None };
        let f = crate::findings::group(src, vec![o]).remove(0);
        assert_eq!(f.user_folders, vec!["C:\\Users\\alex"]);
        assert_eq!(f.text, "C:\\Users\\alex\\tool.exe crashed", "shown on this PC as it is");
        assert_eq!(redacted_text(&f), "<user folder>\\tool.exe crashed");
        let r = redacted(&f);
        assert_eq!(r.subject, "<user folder>\\tool.exe");
        assert_eq!(r.data[0].1, "<user folder>\\tool.exe");
        assert!(r.user_folders.is_empty());
        assert!(!format!("{r:?}").contains("alex"));
    }
}
