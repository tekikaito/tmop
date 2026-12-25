//! The user's folder and name in a finding (#336).
//!
//! Event text can hold a path with the user's name in it ("C:\Users\name\AppData\..."), or the
//! name on its own (an app called "name-tool.exe"). TMOP shows it on this PC as it is, but each
//! finding keeps the user-profile folders it found ([`super::Finding::user_folders`]), and
//! [`super::Report::redacted`] gives a copy safe to hand to another program.
//!
//! Rule 59 (TESTING.md):
//!
//! - A user-profile folder is the part of a path up to and including the folder under `Users` or
//!   `Documents and Settings` (Windows, any drive or device prefix, either slash, single or doubled
//!   as in escaped text, any case, `.` segments and a shared folder followed by `..` passed over)
//!   or under `/home` or `/Users` (Linux, macOS). The shared folders (Public, Default, Default User,
//!   All Users) are not a user's. [`user_folders`] finds each such folder once (case ignored).
//! - What no pattern can find (a profile moved to `D:\Profiles\name`, the name outside a path) the
//!   caller passes in from the system ([`Known`]): the profile folder is replaced wherever it
//!   occurs, with either slash, single or doubled; the user name wherever it stands as a whole word
//!   (not inside a longer word), case ignored.
//! - [`redacted`] replaces them in every text field of a finding: subject, text, the data's names
//!   and values, and it empties `user_folders`. When a folder name cannot be told apart from what
//!   follows (no slash after it), more is replaced, never less.
//!
//! Nothing here reads the environment or the file system except [`Known::from_system`].

use super::Finding;

/// What a user folder is replaced with.
pub const PLACEHOLDER: &str = "<user folder>";
/// What the user name is replaced with.
pub const USER_PLACEHOLDER: &str = "<user>";

/// Folder names under `Users` that belong to no one user.
const SHARED: [&str; 5] = ["public", "default", "default user", "all users", "shared"];

/// The longest value looked at, in bytes; the rest of a longer one is not searched (rule 53).
const MAX_SCAN: usize = 64 * 1024;

/// What the system says about the user: what no pattern can find.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    /// The account name ("alex").
    pub user_name: Option<String>,
    /// The profile folder ("C:\Users\alex", "D:\Profiles\alex", "/home/alex").
    pub profile: Option<String>,
}

impl Known {
    /// From the environment: `USERNAME` and `USERPROFILE` on Windows, `USER` and `HOME` elsewhere.
    pub fn from_system() -> Self {
        let var = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        if cfg!(windows) {
            Known { user_name: var("USERNAME"), profile: var("USERPROFILE") }
        } else {
            Known { user_name: var("USER"), profile: var("HOME") }
        }
    }
}

/// The user-profile folders in `texts`, each once (the first spelling), in the order found.
pub fn user_folders<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in texts {
        for f in folders_in(cut(t, MAX_SCAN)) {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(&f)) {
                out.push(f);
            }
        }
    }
    out
}

/// `text` with every occurrence of each of `folders` (case ignored) replaced by [`PLACEHOLDER`].
pub fn redact(text: &str, folders: &[String]) -> String {
    replace_longest_first(text, folders.iter().map(|s| s.as_str()).collect(), PLACEHOLDER)
}

/// `text` with the folders, the known profile and the known user name replaced (rule 59).
pub fn redact_with(text: &str, folders: &[String], known: &Known) -> String {
    let mut all: Vec<String> = folders.to_vec();
    all.extend(user_folders([text]));
    if let Some(p) = known.profile.as_deref().map(|p| p.trim_end_matches(['\\', '/'])).filter(|p| !p.is_empty()) {
        all.push(p.to_string());
        all.push(p.replace('\\', "\\\\"));
        all.push(p.replace('\\', "/"));
        all.push(p.replace('/', "\\"));
    }
    let out = replace_longest_first(text, all.iter().map(|s| s.as_str()).collect(), PLACEHOLDER);
    match known.user_name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => replace_word(&out, name, USER_PLACEHOLDER),
        None => out,
    }
}

/// A finding's text with its user folders replaced.
pub fn redacted_text(f: &Finding) -> String {
    redact(&f.text, &f.user_folders)
}

/// A copy of `f` safe to hand to another program: the user's folders and name replaced in the
/// subject, the text and the data's names and values; `user_folders` emptied (rule 59).
pub fn redacted(f: &Finding, known: &Known) -> Finding {
    let r = |s: &str| redact_with(s, &f.user_folders, known);
    Finding { subject: r(&f.subject), text: r(&f.text), data: f.data.iter().map(|(k, v)| (r(k), r(v))).collect(), user_folders: Vec::new(), ..f.clone() }
}

fn is_sep(c: u8) -> bool {
    c == b'\\' || c == b'/'
}

/// The next path segment from `k`: its start, its end (trailing spaces off) and where reading stopped.
fn segment(t: &str, mut k: usize) -> (usize, usize, usize) {
    let b = t.as_bytes();
    while k < b.len() && is_sep(b[k]) {
        k += 1;
    }
    let start = k;
    while k < b.len() && !ends_name(b[k]) {
        k += 1;
    }
    (start, start + t[start..k].trim_end().len(), k)
}

/// The folders in one text.
fn folders_in(t: &str) -> Vec<String> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !is_sep(b[i]) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < b.len() && is_sep(b[j]) {
            j += 1;
        }
        let word = if starts_ci(&b[j..], b"users") {
            5
        } else if starts_ci(&b[j..], b"documents and settings") {
            22
        } else if b[i] == b'/' && starts_ci(&b[j..], b"home") {
            4
        } else {
            i = j;
            continue;
        };
        let mut k = j + word;
        if k >= b.len() || !is_sep(b[k]) {
            i = j;
            continue;
        }
        // The segments after it: "." is passed over, a shared folder followed by ".." too.
        let mut name_end = None;
        loop {
            let (s0, s1, next) = segment(t, k);
            let seg = &t[s0..s1];
            k = next;
            if seg.is_empty() || seg == ".." {
                break;
            }
            if seg == "." {
                continue;
            }
            if SHARED.iter().any(|s| seg.eq_ignore_ascii_case(s)) {
                let (n0, n1, after) = segment(t, k);
                if &t[n0..n1] == ".." {
                    k = after;
                    continue;
                }
                break;
            }
            name_end = Some(s1);
            break;
        }
        match name_end {
            Some(end) => {
                // The prefix: the drive or device in front ("C:", "\Device\HarddiskVolume3", "\\?\C:").
                let mut start = i;
                while start > 0 && !starts_path(b[start - 1]) {
                    start -= 1;
                }
                out.push(t[start..end].to_string());
                i = end;
            }
            None => i = k.max(j),
        }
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

/// Replaces each of `pats` (the longest first, so one that contains another goes whole).
fn replace_longest_first(text: &str, mut pats: Vec<&str>, with: &str) -> String {
    pats.retain(|p| !p.is_empty());
    pats.sort_by_key(|p| std::cmp::Reverse(p.len()));
    pats.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    let mut out = text.to_string();
    for p in pats {
        out = replace_ignore_case(&out, p, with, false);
    }
    out
}

/// `s` with `word` replaced where it stands as a whole word (no letter or digit on either side).
fn replace_word(s: &str, word: &str, with: &str) -> String {
    replace_ignore_case(s, word, with, true)
}

/// `s` with each occurrence of `pat` (ASCII case ignored) replaced by `with`; with `whole`, only
/// where no letter or digit touches it.
fn replace_ignore_case(s: &str, pat: &str, with: &str, whole: bool) -> String {
    let (b, p) = (s.as_bytes(), pat.as_bytes());
    if p.is_empty() || p.len() > b.len() {
        return s.to_string();
    }
    let word_char = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    let mut i = 0;
    while i + p.len() <= b.len() {
        let end = i + p.len();
        // A match starts and ends on a char boundary: `pat` is valid UTF-8 and only ASCII bytes are
        // compared without case.
        let hit = s.is_char_boundary(i) && s.is_char_boundary(end) && b[i..end].eq_ignore_ascii_case(p);
        let bounded = hit && (!whole || (!word_char(s[..i].chars().next_back()) && !word_char(s[end..].chars().next())));
        if hit && bounded {
            out.push_str(&s[last..i]);
            out.push_str(with);
            i = end;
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
    use crate::findings::{Observation, Report, Rule, Severity, SourceId, SourceReport, SourceState};

    // All names and paths here are made up.

    #[test]
    fn a_windows_profile_folder_is_found_with_its_drive() {
        assert_eq!(user_folders(["C:\\Users\\alex\\AppData\\Local\\Tool\\tool.exe"]), vec!["C:\\Users\\alex"]);
        assert_eq!(user_folders(["d:/users/Sam Lee/Desktop/x.txt"]), vec!["d:/users/Sam Lee"]);
        assert_eq!(user_folders(["\\Device\\HarddiskVolume3\\Users\\alex\\x.dll"]), vec!["\\Device\\HarddiskVolume3\\Users\\alex"]);
        assert_eq!(user_folders(["\\\\?\\C:\\Users\\alex\\x"]), vec!["\\\\?\\C:\\Users\\alex"]);
    }

    #[test]
    fn escaped_dotted_and_old_style_paths_are_found() {
        assert_eq!(user_folders(["C:\\\\Users\\\\alex\\\\x"]), vec!["C:\\\\Users\\\\alex"], "doubled backslashes, as in escaped text");
        assert_eq!(user_folders(["C:\\Users\\.\\alex\\x"]), vec!["C:\\Users\\.\\alex"]);
        assert_eq!(user_folders(["C:\\Users\\Public\\..\\alex\\x"]), vec!["C:\\Users\\Public\\..\\alex"]);
        assert_eq!(user_folders(["C:\\Documents and Settings\\alex\\x"]), vec!["C:\\Documents and Settings\\alex"]);
        assert!(user_folders(["C:\\Users\\..\\Windows\\x"]).is_empty(), "\"..\" leaves the Users folder");
        for t in ["C:\\\\Users\\\\alex\\\\x", "C:\\Users\\.\\alex\\x", "C:\\Users\\Public\\..\\alex\\x", "C:\\Documents and Settings\\alex\\x"] {
            let r = redact(t, &user_folders([t]));
            assert!(!r.contains("alex"), "{t} -> {r}");
        }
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
    fn a_known_profile_and_name_are_replaced_where_no_pattern_finds_them() {
        let known = Known { user_name: Some("alex".into()), profile: Some("D:\\Profiles\\alex".into()) };
        assert_eq!(redact_with("at D:\\Profiles\\alex\\x.exe", &[], &known), "at <user folder>\\x.exe", "a redirected profile");
        assert_eq!(redact_with("at D:\\\\Profiles\\\\alex\\\\x.exe", &[], &known), "at <user folder>\\\\x.exe", "escaped");
        assert_eq!(redact_with("at d:/profiles/ALEX/x.exe", &[], &known), "at <user folder>/x.exe");
        assert_eq!(redact_with("alex-tool.exe crashed", &[], &known), "<user>-tool.exe crashed", "the name outside a path");
        assert_eq!(redact_with("Service Alex_1a2b", &[], &known), "Service <user>_1a2b");
        assert_eq!(redact_with("alexander and malex stay", &[], &known), "alexander and malex stay", "only as a whole word");
        assert_eq!(redact_with("C:\\Users\\bo\\x", &[], &Known::default()), "<user folder>\\x", "patterns work without anything known");
        assert_eq!(redact_with("x", &[], &Known { user_name: Some("  ".into()), profile: Some(String::new()) }), "x");
    }

    #[test]
    fn non_ascii_names_are_found_and_replaced() {
        let f = user_folders(["C:\\Users\\Jürgen Öz\\AppData\\x.exe"]);
        assert_eq!(f, vec!["C:\\Users\\Jürgen Öz"]);
        assert_eq!(redact("at C:\\Users\\Jürgen Öz\\AppData", &f), "at <user folder>\\AppData");
        assert_eq!(redact("ééé", &["é".to_string()]), "<user folder><user folder><user folder>");
        let known = Known { user_name: Some("Jürgen".into()), profile: None };
        assert_eq!(redact_with("Jürgen-tool.exe; xJürgen", &[], &known), "<user>-tool.exe; xJürgen");
    }

    #[test]
    fn a_name_without_a_separator_after_it_takes_the_rest() {
        // More is replaced, never less: the name is not leaked.
        assert_eq!(user_folders(["path C:\\Users\\alex crashed"]), vec!["C:\\Users\\alex crashed"]);
    }

    #[test]
    fn huge_and_odd_input_does_not_panic() {
        let big = "C:\\Users\\".repeat(20_000) + "é";
        let _ = user_folders([big.as_str()]);
        let _ = user_folders(["\\users\\\u{0}\\", "/home/\u{0}", "\\Users\\é", "\\Users\\Public\\", "\\Users\\Public\\..", "\\Users\\.\\.\\."]);
        let _ = redact(&big, &["C:\\Users\\".into()]);
        let _ = redact_with(&big, &[], &Known { user_name: Some("U".into()), profile: Some("C:\\".into()) });
    }

    static RULE: Rule = Rule { id: "F-test", testing_rule: 59, severity: Severity::Warning, describe: |s, _| format!("{s} crashed") };
    const SRC: SourceId = SourceId { id: "test", name: "Test" };

    #[test]
    fn a_finding_is_redacted_in_text_subject_and_data() {
        let o = Observation { rule: &RULE, subject: "C:\\Users\\alex\\tool.exe".into(), time: 10, data: vec![("AppPath".into(), "C:\\Users\\alex\\tool.exe".into())], severity: None };
        let f = crate::findings::group(SRC, vec![o]).remove(0);
        assert_eq!(f.user_folders, vec!["C:\\Users\\alex"]);
        assert_eq!(f.text, "C:\\Users\\alex\\tool.exe crashed", "shown on this PC as it is");
        assert_eq!(redacted_text(&f), "<user folder>\\tool.exe crashed");
        let r = f.redacted(&Known::default());
        assert_eq!(r.subject, "<user folder>\\tool.exe");
        assert_eq!(r.data[0].1, "<user folder>\\tool.exe");
        assert!(r.user_folders.is_empty());
        assert!(!format!("{r:?}").contains("alex"));
    }

    /// A path that appears only in the data, not in the text or the subject, is found and replaced.
    #[test]
    fn a_path_only_in_the_data_is_redacted() {
        let o = Observation { rule: &RULE, subject: "tool.exe".into(), time: 10, data: vec![("AppPath".into(), "C:\\Users\\alex\\tool.exe".into()), ("Module".into(), "C:\\\\Users\\\\alex\\\\m.dll".into())], severity: None };
        let report = Report::build(vec![SourceReport { source: SRC, state: SourceState::Readable, observations: vec![o], examined: 1, skipped: 0, capped: false, days: 7 }], 20);
        assert!(!report.findings[0].text.contains("alex"));
        assert_eq!(report.findings[0].user_folders.len(), 2);
        let r = report.redacted(&Known::default());
        let all = serde_json::to_string(&r).unwrap();
        assert!(!all.contains("alex"), "{all}");
        assert_eq!(r.sources, report.sources);
    }

    /// Every text field of a finding goes through redaction: a field added later and forgotten
    /// would keep the name and fail here.
    #[test]
    fn the_redacted_report_holds_the_name_in_no_field() {
        let known = Known { user_name: Some("alex".into()), profile: Some("D:\\Profiles\\alex".into()) };
        let o = Observation { rule: &RULE, subject: "alex-tool.exe".into(), time: 10, data: vec![("alex".into(), "D:\\Profiles\\alex\\x".into())], severity: None };
        let report = Report::build(vec![SourceReport { source: SRC, state: SourceState::Readable, observations: vec![o], examined: 1, skipped: 0, capped: false, days: 7 }], 20);
        let all = serde_json::to_string(&report.redacted(&known)).unwrap().to_lowercase();
        assert!(!all.contains("alex"), "{all}");
    }
}
