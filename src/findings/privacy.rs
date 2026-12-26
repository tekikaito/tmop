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
//!   occurs; the user name and the profile folder's own name (they can differ) wherever they stand
//!   as a whole word (not inside a longer word). The computer's name is replaced the same way.
//! - Spellings compare equal ([`units`]) whatever their case (Unicode case folding), slash or
//!   number of slashes, when a letter with an accent is written as one character or as letter and
//!   accent, when URL-encoded once ("%5CUsers%5Cname"), and with invisible characters in between.
//!   Limits: the accent rule covers the Latin letters in [`ACCENTED`] with one accent; text
//!   encoded in another way (base64, encoded twice) and nicknames are not found. Neither is a name
//!   with letters added ("alexs phone"; "alex's phone" is), nor a part of the full name that is not
//!   in the account name: "Alex Sample's phone" keeps "Sample" when the account is "alex".
//! - A name that is a common word ("user", "admin") is replaced where that word stands: the text
//!   loses sense, but nothing is leaked, and no placeholder is put inside another.
//! - [`redacted`] replaces them in every text field of a finding: subject, text, the data's names
//!   and values, and it empties `user_folders`. When a folder name cannot be told apart from what
//!   follows (no slash after it), more is replaced, never less.
//!
//! Nothing here reads the environment or the file system except [`Known::from_system`].

use super::Finding;
use std::collections::HashSet;

/// What a user folder is replaced with.
pub const PLACEHOLDER: &str = "<user folder>";
/// What the user name is replaced with.
pub const USER_PLACEHOLDER: &str = "<user>";

/// What the computer's name is replaced with.
pub const COMPUTER_PLACEHOLDER: &str = "<computer>";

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
    /// The computer's name, which a device or a share can carry ("Printer on DESK-1").
    /// Every form the system knows: the short name, the DNS host name, the full DNS name.
    pub computer: Vec<String>,
}

impl Known {
    /// From the environment: `USERNAME` and `USERPROFILE` on Windows, `USER` and `HOME` elsewhere;
    /// the computer's name from the system.
    pub fn from_system() -> Self {
        let var = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let computer = crate::platform::hostnames();
        if cfg!(windows) {
            Known { user_name: var("USERNAME"), profile: var("USERPROFILE"), computer }
        } else {
            Known { user_name: var("USER"), profile: var("HOME"), computer }
        }
    }
}

/// The user-profile folders in `texts`, each once (the first spelling), in the order found.
pub fn user_folders<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    for t in texts {
        for f in folders_in(&url_decoded(cut(t, MAX_SCAN))) {
            if seen.insert(folded(&f)) {
                out.push(f);
            }
        }
    }
    out
}

/// `text` with every occurrence of each of `folders` replaced by [`PLACEHOLDER`].
pub fn redact(text: &str, folders: &[String]) -> String {
    replace_all(text, folders.iter().map(String::as_str).collect(), Vec::new(), Vec::new())
}

/// `text` with the folders, the known profile and the known names replaced (rule 59).
pub fn redact_with(text: &str, folders: &[String], known: &Known) -> String {
    let found = user_folders([text]);
    let profile = known.profile.as_deref().map(|p| p.trim().trim_end_matches(['\\', '/'])).filter(|p| !p.is_empty());
    let all = folders.iter().chain(&found).map(String::as_str).chain(profile).collect();
    let profile_name = profile.and_then(|p| p.rsplit_once(['\\', '/'])).map(|(_, n)| n);
    let names = [known.user_name.as_deref(), profile_name].into_iter().flatten().map(str::trim).collect();
    let computer = known.computer.iter().map(|c| c.trim()).collect();
    replace_all(text, all, names, computer)
}

/// The pieces of a finding's text at its curly quotes. TMOP puts a name in such quotes and never
/// leaves one inside it ([`super::quoted`]), so a folder in quotes ends with them, and the words
/// after it are not taken for a part of its name.
pub(crate) fn pieces(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive(['\u{201c}', '\u{201d}']).map(|p| p.trim_end_matches(['\u{201c}', '\u{201d}']))
}

/// [`redact_with`] for a finding's text, piece by piece ([`pieces`]).
fn redact_text(text: &str, folders: &[String], known: &Known) -> String {
    let mut out = String::with_capacity(text.len());
    for p in text.split_inclusive(['\u{201c}', '\u{201d}']) {
        let piece = p.trim_end_matches(['\u{201c}', '\u{201d}']);
        out.push_str(&redact_with(piece, folders, known));
        out.push_str(&p[piece.len()..]);
    }
    out
}

/// A finding's text with its user folders replaced.
pub fn redacted_text(f: &Finding) -> String {
    redact(&f.text, &f.user_folders)
}

/// A copy of `f` safe to hand to another program: the user's folders and name replaced in the
/// subject, the text and the data's names and values; `user_folders` emptied (rule 59).
pub fn redacted(f: &Finding, known: &Known) -> Finding {
    let r = |s: &str| redact_with(s, &f.user_folders, known);
    Finding { subject: r(&f.subject), text: redact_text(&f.text, &f.user_folders, known), data: f.data.iter().map(|(k, v)| (r(k), r(v))).collect(), user_folders: Vec::new(), ..f.clone() }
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
    let mut found_to = 0;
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
                // Not into the folder found before, so a long text costs no more than its length.
                let mut start = i;
                while start > found_to && !starts_path(b[start - 1]) {
                    start -= 1;
                }
                out.push(t[start..end].to_string());
                found_to = end;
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

/// The lower-case Latin letters with one accent, each followed by its letter and its accent.
const ACCENTED: &str = "\
àa\u{300}áa\u{301}âa\u{302}ãa\u{303}äa\u{308}åa\u{30a}āa\u{304}ăa\u{306}ąa\u{328}ǎa\u{30c}\
çc\u{327}ćc\u{301}ĉc\u{302}ċc\u{307}čc\u{30c}ďd\u{30c}\
èe\u{300}ée\u{301}êe\u{302}ëe\u{308}ēe\u{304}ĕe\u{306}ėe\u{307}ęe\u{328}ěe\u{30c}\
ĝg\u{302}ğg\u{306}ġg\u{307}ģg\u{327}ĥh\u{302}\
ìi\u{300}íi\u{301}îi\u{302}ïi\u{308}ĩi\u{303}īi\u{304}ĭi\u{306}įi\u{328}ǐi\u{30c}ĵj\u{302}\
ķk\u{327}ĺl\u{301}ļl\u{327}ľl\u{30c}ñn\u{303}ńn\u{301}ņn\u{327}ňn\u{30c}\
òo\u{300}óo\u{301}ôo\u{302}õo\u{303}öo\u{308}ōo\u{304}ŏo\u{306}őo\u{30b}ǒo\u{30c}\
ŕr\u{301}ŗr\u{327}řr\u{30c}śs\u{301}ŝs\u{302}şs\u{327}šs\u{30c}șs\u{326}ţt\u{327}ťt\u{30c}țt\u{326}\
ùu\u{300}úu\u{301}ûu\u{302}üu\u{308}ũu\u{303}ūu\u{304}ŭu\u{306}ůu\u{30a}űu\u{30b}ųu\u{328}ǔu\u{30c}\
ŵw\u{302}ýy\u{301}ÿy\u{308}ŷy\u{302}źz\u{301}żz\u{307}žz\u{30c}";

/// One compared character of a text and the bytes it comes from. A character that folds to more
/// than one unit marks its first and last, so a match never splits it.
#[derive(Clone, Copy, Debug)]
struct Unit {
    c: char,
    from: usize,
    to: usize,
    first: bool,
    last: bool,
}

/// The character at the start of `s`, a URL escape ("%5C", or several for one character) decoded,
/// and its length in bytes.
fn next_char(s: &str) -> Option<(char, usize)> {
    let c = s.chars().next()?;
    if c == '%' {
        let hex = |i: usize| s.as_bytes().get(i).and_then(|b| (*b as char).to_digit(16)).map(|d| d as u8);
        let mut bytes = Vec::with_capacity(4);
        while bytes.len() < 4 && s.as_bytes().get(bytes.len() * 3) == Some(&b'%') {
            let at = bytes.len() * 3;
            let (Some(a), Some(b)) = (hex(at + 1), hex(at + 2)) else { break };
            bytes.push(a * 16 + b);
            if let Some(d) = std::str::from_utf8(&bytes).ok().and_then(|t| t.chars().next()) {
                return Some((d, bytes.len() * 3));
            }
        }
    }
    Some((c, c.len_utf8()))
}

/// `s` with its URL escapes decoded once.
fn url_decoded(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some((c, n)) = next_char(&s[i..]) {
        out.push(c);
        i += n;
    }
    out
}

/// The text as it is compared (rule 59): case folded, accents apart, URL escapes decoded, a run of
/// slashes as one "/", invisible characters left out.
fn units(s: &str) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::with_capacity(s.len());
    let mut i = 0;
    while let Some((c, n)) = next_char(&s[i..]) {
        let (from, to) = (i, i + n);
        i = to;
        if super::invisible(c) {
            continue;
        }
        if c == '\\' || c == '/' {
            match out.last_mut() {
                Some(u) if u.c == '/' => u.to = to,
                _ => out.push(Unit { c: '/', from, to, first: true, last: true }),
            }
            continue;
        }
        let start = out.len();
        // Upper then lower case folds the special cases too ("ß" and "SS", the two forms of sigma).
        for f in c.to_uppercase().flat_map(char::to_lowercase) {
            let mut push = |c| out.push(Unit { c, from, to, first: false, last: false });
            match accented(f) {
                Some((base, mark)) => {
                    push(base);
                    push(mark);
                }
                None => push(f),
            }
        }
        if let Some(u) = out.get_mut(start) {
            u.first = true;
        }
        if let Some(u) = out.last_mut() {
            u.last = true;
        }
    }
    out
}

/// The letter and the accent of a letter of [`ACCENTED`].
fn accented(c: char) -> Option<(char, char)> {
    if c.is_ascii() {
        return None;
    }
    let mut it = ACCENTED.chars();
    while let (Some(whole), Some(base), Some(mark)) = (it.next(), it.next(), it.next()) {
        if whole == c {
            return Some((base, mark));
        }
    }
    None
}

/// The characters `s` is compared by; two spellings are the same when these are.
fn folded(s: &str) -> Vec<char> {
    units(s).iter().map(|u| u.c).collect()
}

/// `text` with the folders replaced by [`PLACEHOLDER`], then the names (as whole words) by
/// [`USER_PLACEHOLDER`] and the computer's name by [`COMPUTER_PLACEHOLDER`], the longest first. What one replacement took, no other touches, nor a
/// placeholder that is already there, so none is ever put inside another.
fn replace_all(text: &str, folders: Vec<&str>, names: Vec<&str>, computer: Vec<&str>) -> String {
    let t = units(text);
    let mut taken: Vec<(usize, usize, &str)> = Vec::new();
    for p in [PLACEHOLDER, USER_PLACEHOLDER, COMPUTER_PLACEHOLDER] {
        taken.extend(text.match_indices(p).map(|(i, _)| (i, i + p.len(), p)));
    }
    // Which bytes are taken, so the check costs the length of a match and not all matches so far.
    let mut used = vec![false; text.len()];
    for (from, to, _) in &taken {
        used[*from..*to].fill(true);
    }
    for (pats, with, whole) in [(folders, PLACEHOLDER, false), (names, USER_PLACEHOLDER, true), (computer, COMPUTER_PLACEHOLDER, true)] {
        let mut pats: Vec<Vec<char>> = pats.iter().map(|p| folded(p)).filter(|p| !p.is_empty()).collect();
        pats.sort_by_key(|p| std::cmp::Reverse(p.len()));
        pats.dedup();
        for p in &pats {
            let mut i = 0;
            while i + p.len() <= t.len() {
                let m = &t[i..i + p.len()];
                let (from, to) = (m[0].from, m[m.len() - 1].to);
                let hit = m.iter().map(|u| u.c).eq(p.iter().copied()) && m[0].first && m[m.len() - 1].last;
                let bounded = !whole || (!(i > 0 && word_char(t[i - 1].c)) && !t.get(i + p.len()).is_some_and(|u| word_char(u.c)));
                if hit && bounded && !used[from..to].contains(&true) {
                    used[from..to].fill(true);
                    taken.push((from, to, with));
                    i += p.len();
                } else {
                    i += 1;
                }
            }
        }
    }
    taken.sort_unstable();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (from, to, with) in taken {
        out.push_str(&text[last..from]);
        out.push_str(with);
        last = to;
    }
    out.push_str(&text[last..]);
    out
}

/// A letter, a digit or an accent: what makes a name part of a longer word.
fn word_char(c: char) -> bool {
    c.is_alphanumeric() || ('\u{300}'..='\u{36f}').contains(&c)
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
        let known = Known { user_name: Some("alex".into()), profile: Some("D:\\Profiles\\alex".into()), computer: vec![] };
        assert_eq!(redact_with("at D:\\Profiles\\alex\\x.exe", &[], &known), "at <user folder>\\x.exe", "a redirected profile");
        assert_eq!(redact_with("at D:\\\\Profiles\\\\alex\\\\x.exe", &[], &known), "at <user folder>\\\\x.exe", "escaped");
        assert_eq!(redact_with("at d:/profiles/ALEX/x.exe", &[], &known), "at <user folder>/x.exe");
        assert_eq!(redact_with("alex-tool.exe crashed", &[], &known), "<user>-tool.exe crashed", "the name outside a path");
        assert_eq!(redact_with("Service Alex_1a2b", &[], &known), "Service <user>_1a2b");
        assert_eq!(redact_with("alexander and malex stay", &[], &known), "alexander and malex stay", "only as a whole word");
        assert_eq!(redact_with("C:\\Users\\bo\\x", &[], &Known::default()), "<user folder>\\x", "patterns work without anything known");
        assert_eq!(redact_with("x", &[], &Known { user_name: Some("  ".into()), profile: Some(String::new()), computer: vec![] }), "x");
    }

    #[test]
    fn the_computer_name_is_replaced_as_a_whole_word() {
        let known = Known { user_name: Some("alex".into()), profile: None, computer: vec!["DESK-1".into()] };
        assert_eq!(redact_with("Printer on desk-1 (alex)", &[], &known), "Printer on <computer> (<user>)");
        assert_eq!(redact_with("DESK-12 stays", &[], &known), "DESK-12 stays");
        let full = Known { computer: vec!["LONGCOMPUTERNAM".into(), "longcomputername-7".into(), "longcomputername-7.example.test".into()], ..Known::default() };
        assert_eq!(redact_with("on LongComputerName-7.example.test, LONGCOMPUTERNAM and longcomputername-7", &[], &full), "on <computer>, <computer> and <computer>");
        assert_eq!(redact_with("alex's phone, alexs phone", &[], &known), "<user>'s phone, alexs phone", "the documented limit");
        let same = Known { user_name: Some("alex".into()), profile: None, computer: vec!["alex".into()] };
        assert_eq!(redact_with("alex", &[], &same), "<user>");
    }

    /// What the system says goes in: without it the computer's name would never be replaced.
    #[test]
    fn the_system_gives_the_computers_name() {
        let known = Known::from_system();
        if let Some(short) = crate::platform::hostname() {
            let short = short.trim();
            assert!(known.computer.iter().any(|c| c.eq_ignore_ascii_case(short)));
            assert_eq!(redact_with(&format!("x {short} y"), &[], &Known { computer: known.computer, ..Known::default() }), "x <computer> y");
        }
    }

    #[test]
    fn non_ascii_names_are_found_and_replaced() {
        let f = user_folders(["C:\\Users\\Jürgen Öz\\AppData\\x.exe"]);
        assert_eq!(f, vec!["C:\\Users\\Jürgen Öz"]);
        assert_eq!(redact("at C:\\Users\\Jürgen Öz\\AppData", &f), "at <user folder>\\AppData");
        assert_eq!(redact("ééé", &["é".to_string()]), "<user folder><user folder><user folder>");
        let known = Known { user_name: Some("Jürgen".into()), profile: None, computer: vec![] };
        assert_eq!(redact_with("Jürgen-tool.exe; xJürgen", &[], &known), "<user>-tool.exe; xJürgen");
    }

    /// Names compare without case in every alphabet, and with accents written either way.
    #[test]
    fn names_are_found_in_any_case_and_accent_spelling() {
        let k = |n: &str| Known { user_name: Some(n.into()), profile: None, computer: vec![] };
        for (name, text) in [("Özlem", "özlem-tool.exe"), ("özlem", "ÖZLEM-tool.exe"), ("JÜRGEN", "Jürgen-tool.exe"), ("Jürgen", "ju\u{308}rgen-tool.exe"), ("Ju\u{308}rgen", "JÜRGEN-tool.exe"), ("Groß", "GROSS-tool.exe"), ("Νίκος", "ΝΊΚΟΣ-tool.exe"), ("Łukasz", "łukasz-tool.exe"), ("alex", "al\u{200b}ex-tool.exe")] {
            assert_eq!(redact_with(text, &[], &k(name)).to_lowercase(), "<user>-tool.exe", "{name} in {text}");
        }
        assert_eq!(redact_with("jose\u{301}", &[], &k("jose")), "jose\u{301}", "another name is not a whole word");
        let f = Known { user_name: None, profile: Some("D:\\Profile\\Özlem".into()), computer: vec![] };
        assert_eq!(redact_with("d:/PROFILE/ÖZLEM/x", &[], &f), "<user folder>/x");
        assert_eq!(ACCENTED.chars().count() % 3, 0);
        for t in ACCENTED.chars().collect::<Vec<_>>().chunks(3) {
            assert!(!t[0].is_ascii() && t[1].is_ascii_lowercase() && ('\u{300}'..='\u{36f}').contains(&t[2]), "{t:?}");
        }
    }

    /// The profile folder's name can differ from the account's; both are names.
    #[test]
    fn the_profile_folders_own_name_is_replaced_too() {
        let known = Known { user_name: Some("Zed Phyr".into()), profile: Some("C:\\Users\\zephyr1".into()), computer: vec![] };
        assert_eq!(redact_with("zephyr1-tool.exe of Zed Phyr in C:\\Users\\zephyr1\\x", &[], &known), "<user>-tool.exe of <user> in <user folder>\\x");
        assert_eq!(redact_with("zephyr12", &[], &known), "zephyr12");
    }

    #[test]
    fn placeholders_are_never_nested() {
        let known = Known { user_name: Some("User".into()), profile: Some("C:\\Users\\folder".into()), computer: vec![] };
        let once = redact_with("the user at C:\\Users\\folder\\x in a folder", &[], &known);
        assert_eq!(once, "the <user> at <user folder>\\x in a <user>");
        assert_eq!(redact_with(&once, &[], &known), once, "redacting twice changes nothing");
    }

    #[test]
    fn url_encoded_paths_and_names_are_found() {
        assert_eq!(user_folders(["C:%5CUsers%5Calex%5Cx"]), vec!["C:\\Users\\alex"]);
        assert_eq!(redact_with("at C:%5CUsers%5Calex%5Cx", &[], &Known::default()), "at <user folder>%5Cx");
        assert_eq!(redact_with("file:///C%3A/Users/alex%20b/x", &[], &Known::default()), "<user folder>/x");
        let known = Known { user_name: Some("Özlem K".into()), profile: Some("D:\\P\\ok1".into()), computer: vec![] };
        assert_eq!(redact_with("q=%C3%96zlem%20K&p=d%3a%5cp%5cok1%5cx&n=%5Cok1", &[], &known), "q=<user>&p=<user folder>%5cx&n=%5C<user>");
        assert_eq!(redact_with("100% %zz %C3 %", &[], &known), "100% %zz %C3 %");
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
        let _ = redact_with(&big, &[], &Known { user_name: Some("U".into()), profile: Some("C:\\".into()), computer: vec![] });
    }

    static RULE: Rule = Rule { id: "F-test", testing_rule: 59, severity: Severity::Warning, at_next_start: false, is_state: false, describe: |s, _| format!("{s} crashed") };
    const SRC: SourceId = SourceId { id: "test", name: "Test" };

    #[test]
    fn a_finding_is_redacted_in_text_subject_and_data() {
        let o = Observation { rule: &RULE, subject: "C:\\Users\\alex\\tool.exe".into(), time: 10, data: vec![("AppPath".into(), "C:\\Users\\alex\\tool.exe".into())], detail: None, severity: None, forgeable: false };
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

    #[test]
    fn a_folder_in_quotes_ends_with_them() {
        static QUOTED: Rule = Rule { describe: |s, n| format!("{} crashed {n} times", crate::findings::quoted(s)), ..RULE };
        let o = |t| Observation { rule: &QUOTED, subject: "C:\\Users\\alex b".into(), time: t, data: vec![], detail: None, severity: None, forgeable: false };
        let f = crate::findings::group(SRC, vec![o(1), o(2)]).remove(0);
        assert_eq!(f.user_folders, vec!["C:\\Users\\alex b"]);
        assert_eq!(f.redacted(&Known::default()).text, "\u{201c}<user folder>\u{201d} crashed 2 times");
    }

    /// A path that appears only in the data, not in the text or the subject, is found and replaced.
    #[test]
    fn a_path_only_in_the_data_is_redacted() {
        let o = Observation { rule: &RULE, subject: "tool.exe".into(), time: 10, data: vec![("AppPath".into(), "C:\\Users\\alex\\tool.exe".into()), ("Module".into(), "C:\\\\Users\\\\alex\\\\m.dll".into())], detail: None, severity: None, forgeable: false };
        let report = Report::build(vec![SourceReport { source: SRC, state: SourceState::Readable, observations: vec![o], examined: 1, skipped: 0, capped: false, unjudged: 0, stopped: None, by_design: false, scope: None, days: 7, back_to: None }], 20);
        assert!(!report.findings[0].text.contains("alex"));
        assert_eq!(report.findings[0].user_folders, vec!["C:\\Users\\alex"], "the escaped spelling is the same folder");
        let r = report.redacted(&Known::default());
        let all = serde_json::to_string(&r).unwrap();
        assert!(!all.contains("alex"), "{all}");
        assert_eq!(r.sources, report.sources);
    }

    /// Every text field of a finding goes through redaction: a field added later and forgotten
    /// would keep the name and fail here.
    #[test]
    fn the_redacted_report_holds_the_name_in_no_field() {
        let known = Known { user_name: Some("alex".into()), profile: Some("D:\\Profiles\\alex".into()), computer: vec![] };
        let o = Observation { rule: &RULE, subject: "alex-tool.exe".into(), time: 10, data: vec![("alex".into(), "D:\\Profiles\\alex\\x".into())], detail: None, severity: None, forgeable: false };
        let report = Report::build(vec![SourceReport { source: SRC, state: SourceState::Readable, observations: vec![o], examined: 1, skipped: 0, capped: false, unjudged: 0, stopped: None, by_design: false, scope: None, days: 7, back_to: None }], 20);
        let all = serde_json::to_string(&report.redacted(&known)).unwrap().to_lowercase();
        assert!(!all.contains("alex"), "{all}");
    }
}
