//! Whether a text holds an amount: a number with a unit ("40 GB", "85 °C", "forty gigabytes",
//! "GB: 40") or a number right after a measured quantity ("a temperature of 85"). Rule 130.
//!
//! TMOP shows such figures itself, from what it measured. One a model writes is kept only when it is the same
//! [`Figure`] as one TMOP sent ([`amounts`]; `super::answer` compares them). When in doubt it is an amount: a dropped sentence costs little, an invented figure looks like a reading.
//! Invisible characters, full-width forms, Markdown marks, simple HTML and punctuation between the
//! number and the unit do not hide it.
//!
//! Known limits, not found: other words between the number and its unit ("40 more GB"), an amount
//! without a number ("several days"), counts ("1,000 errors", "92 of 100"), letters of another script
//! that look like a unit, units in words of another language than English, some marks between the two
//! ("40 {GB}", "40 \GB", an accent on its own), a single letter after a space other than `B`, `C`, `W`, `V`, `s`, `h` ("2 A", "3 T",
//! "40 G"), "4K" and "8K", and a reading followed by an unknown word that ends like a plural ("load at 92 spikes").
//!
//! No amounts: a stop code ("0x7B"), a drive letter ("Disk 0 (C:)", "Disk 0 (C)"), an update
//! ("KB5034441"), "64-bit", the ordinal in "Disk 1 second partition", a time as the document writes it
//! ("2025-12-25T18:00:00Z"), the letter of a model name ("i7-13700K", "5600G", "I225-V", "T14s"), and a
//! number of things after a measured quantity ("health: 2 warnings").

use crate::mcp::pctext::hidden;

/// Words that are a unit in any letter case, besides those that end in "byte" or "bytes".
const WORDS: &[&str] = &[
    "kb", "mb", "gb", "tb", "pb", "kib", "mib", "gib", "tib", "pib", "kbs", "mbs", "gbs", "tbs", "gig", "gigs", "meg", "megs", "octets", "tbw", "pbw", "dwpd", "bit", "bits", "kbit", "mbit", "gbit", "tbit", "kbits", "mbits", "gbits", "kbps",
    "mbps", "gbps", "percent", "pct", "percentage", "per", "degree", "degrees", "deg", "degs", "celsius", "fahrenheit", "kelvin", "hz", "khz", "mhz", "ghz", "hertz", "megahertz", "gigahertz", "watt", "watts", "kw", "mw", "kwh", "wh", "volt", "volts",
    "mv", "amp", "amps", "mah", "ah", "mwh", "mt", "gt", "rpm", "fps", "iops", "ns", "ms", "\u{b5}s", "\u{3bc}s", "nanoseconds", "microseconds", "millisecond", "milliseconds", "sec", "secs", "second", "seconds", "min", "mins", "minute", "minutes", "hr", "hrs", "hour", "hours",
    "day", "days", "week", "weeks", "month", "months", "mo", "mos", "yr", "yrs", "year", "years", "times",
];
/// Units that also count when they stand before the number with only a space between ("GB 40").
const BEFORE: &[&str] = &["mb", "gb", "tb", "pb", "kib", "mib", "gib", "tib", "percent", "pct"];
/// Single letters that are a unit exactly as written: also after a space, or only right behind the number.
const LETTERS: [char; 6] = ['B', 'C', 'W', 'V', 's', 'h'];
const ATTACHED: [char; 14] = ['K', 'k', 'M', 'G', 'g', 'T', 'F', 'b', 'x', 'm', 'd', 'c', 'w', 'f'];

const NUMBER_WORDS: &[&str] = &[
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "thirty", "forty", "fifty", "sixty",
    "seventy", "eighty", "ninety", "hundred", "thousand", "million", "billion", "half", "quarter", "dozen", "tens", "dozens", "hundreds", "thousands", "millions", "billions",
];
/// Words after which "a" and "of" may stand before the unit ("half a terabyte", "tens of GB").
const ARTICLES: &[&str] = &["a", "an", "of"];

/// What is measured: a number right after one is a reading.
const QUANTITIES: &[&str] = &["temperature", "temperatures", "temp", "usage", "utilization", "utilisation", "load", "health", "wear", "free", "used", "voltage", "speed"];
/// What is measured too, but often only named ("CPU 0"): a number is a reading only after a link or a colon.
const THINGS: &[&str] = &["cpu", "gpu", "ram", "memory"];
/// Words that may stand between a quantity and its number.
const LINKS: &[&str] = &["of", "is", "was", "are", "were", "at", "to", "by", "reached", "reaches", "hit", "about", "around", "over", "above", "below", "under", "nearly", "almost", "only", "up", "now", "level"];
/// Number words that are more often no reading ("used one of them").
const VAGUE: &[&str] = &["one", "half", "quarter"];

/// Words after a number that do not name things that are counted, though most end like a plural.
const NO_THINGS: &[&str] = &["is", "was", "has", "does", "as", "this", "its", "it's", "less", "plus", "minus", "versus", "vs", "across", "always", "besides", "perhaps", "sometimes", "whereas", "points", "units", "marks", "revolutions", "turns",
    // Verbs: "a load of 92 exceeds".
    "exceeds", "means", "indicates", "suggests", "shows", "needs", "seems", "looks", "causes", "makes", "says", "remains", "stays", "sounds", "requires", "explains", "affects", "leads", "slows", "hints", "reaches", "reflects", "signals", "confirms",
    "proves", "keeps", "leaves", "matters", "goes", "rises", "drops", "falls", "becomes", "gets", "comes", "appears", "puts", "tells", "wears", "hits", "exists", "happens", "lies", "sits", "gives",
];
/// Words after which no counted thing comes any more.
const FUNCTION: &[&str] = &[
    "is", "was", "are", "were", "and", "or", "but", "at", "in", "on", "of", "to", "for", "from", "by", "with", "without", "under", "over", "during", "after", "before", "since", "because", "if", "when", "while", "which", "that", "than", "then", "so",
    "as", "the", "a", "an", "this", "it", "its", "has", "had", "may", "can", "could", "should", "will", "would", "now", "today", "not", "also", "still", "already", "always", "right", "max", "maximum", "minimum", "average", "peak", "across", "versus",
];
/// What may stand between a number and the things it counts ("2 of the drives", "2 or 3 drives").
const COUNTING: &[&str] = &["of", "the", "your", "its", "these", "those", "or", "to"];
/// Words after "5G" that make it a kind of network.
const NETWORK: &[&str] = &["modem", "modems", "network", "networks", "networking", "adapter", "adapters", "router", "routers", "connection", "connections", "connectivity", "signal", "antenna", "mobile", "cellular", "band", "wifi", "wi", "wlan", "hotspot", "phone", "card"];

/// Words before a number that names a thing ("Disk 1").
const LABELS: &[&str] = &["disk", "drive", "partition", "volume"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Number,
    Word,
    /// "%", "°", "㎇": a unit on its own.
    Sign,
    /// Anything else, which ends every connection.
    Other,
}

struct Token {
    kind: Kind,
    /// As written, in the text without its hidden characters.
    text: String,
    start: usize,
    end: usize,
}

/// The length of a time as the document writes it that `s` begins with: "2025-12-25", also with a time of
/// day ("T18:00:00.5Z", "T18:00+01:00"), and the short form ("20251225T180000Z").
fn timestamp(s: &[char]) -> Option<usize> {
    let like = |from: usize, form: &str| s.len() >= from + form.len() && form.chars().zip(&s[from..]).all(|(f, c)| if f == '0' { c.is_ascii_digit() } else { f == *c });
    let mut end = if like(0, "0000-00-00T00:00") {
        16
    } else if like(0, "0000-00-00") {
        10
    } else if like(0, "00000000T0000") {
        13
    } else {
        return None;
    };
    if end > 10 {
        for form in [":00", "00"] {
            end += if like(end, form) { form.len() } else { 0 };
        }
        if like(end, ".0") {
            end = s[end + 1..].iter().position(|c| !c.is_ascii_digit()).map_or(s.len(), |n| end + 1 + n);
        }
        end += ["Z", "+00:00", "-00:00", "+0000", "-0000"].iter().find(|z| like(end, z)).map_or(0, |z| z.len());
    }
    s.get(end).is_none_or(|c| !c.is_alphanumeric()).then_some(end)
}

/// The text as it is compared: without invisible characters, line breaks as spaces, full-width forms as
/// the usual ones, HTML spaces and tags as spaces.
fn plain(text: &str) -> Vec<char> {
    let chars = text.chars().filter_map(|c| match c {
        _ if c.is_whitespace() || c.is_control() => Some(' '),
        _ if hidden(c) => None,
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0),
        _ => Some(c),
    });
    let chars: Vec<char> = chars.collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let rest = &chars[i..];
        let end = match chars[i] {
            '&' => space_entity(rest),
            '<' => tag(rest),
            _ => None,
        };
        out.push(if end.is_some() { ' ' } else { chars[i] });
        i += end.unwrap_or(1);
    }
    out
}

/// The length of an HTML space ("&nbsp;", "&#160;") that `s` begins with.
fn space_entity(s: &[char]) -> Option<usize> {
    let end = s.iter().take(12).position(|c| *c == ';')?;
    let name = s[1..end].iter().collect::<String>().to_ascii_lowercase();
    let known = matches!(name.as_str(), "nbsp" | "ensp" | "emsp" | "thinsp" | "#32" | "#160" | "#xa0" | "#x20" | "#8201" | "#8239" | "#x2009" | "#x202f");
    known.then_some(end + 1)
}

/// The length of a tag ("<b>", "</b>", "<span class=x>") that `s` begins with.
fn tag(s: &[char]) -> Option<usize> {
    let name = if s.get(1) == Some(&'/') { 2 } else { 1 };
    s.get(name).filter(|c| c.is_ascii_alphabetic())?;
    s.iter().take(60).position(|c| *c == '>').map(|end| end + 1)
}

/// What may stand between a number and its unit. No full stop: it ends a sentence.
fn glue(c: char) -> bool {
    c == ' ' || matches!(c, '*' | '_' | '`' | '~' | '(' | ')' | '[' | ']' | '"' | '\'' | '-' | '+' | ':' | ',' | '/' | '|' | '=' | '\u{2010}'..='\u{2015}' | '\u{2018}'..='\u{201F}' | '\u{2212}')
}

/// U+3380 to U+33DF are squared units ("㎇").
fn sign(c: char) -> bool {
    matches!(c, '%' | '\u{2030}' | '\u{66A}' | '\u{B0}' | '\u{2103}' | '\u{2109}' | '\u{3380}'..='\u{33DF}')
}

fn tokens(s: &[char]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&c) = s.get(i) {
        let start = i;
        let run = |from: usize, keep: fn(char) -> bool| s[from..].iter().position(|c| !keep(*c)).map_or(s.len(), |n| from + n);
        let kind = if sign(c) {
            i += 1;
            Kind::Sign
        } else if let Some(n) = timestamp(&s[i..]).filter(|_| !i.checked_sub(1).is_some_and(|b| s[b].is_alphanumeric())) {
            i += n;
            Kind::Other
        } else if c == '0' && matches!(s.get(i + 1), Some('x' | 'X')) && s.get(i + 2).is_some_and(char::is_ascii_hexdigit) {
            i = run(i + 2, |c| c.is_ascii_hexdigit());
            Kind::Number
        } else if c.is_numeric() {
            i = run(i, char::is_numeric);
            // "1,234.5"
            while matches!(s.get(i), Some('.' | ',')) && s.get(i + 1).is_some_and(|c| c.is_numeric()) {
                i = run(i + 1, char::is_numeric);
            }
            Kind::Number
        } else if c.is_alphabetic() {
            i = run(i, char::is_alphabetic);
            Kind::Word
        } else {
            i += 1;
            // "40.GB", but not the end of a sentence.
            if glue(c) || c == '.' && s.get(i).is_some_and(|c| c.is_alphabetic()) {
                continue;
            }
            Kind::Other
        };
        out.push(Token { kind, text: s[start..i].iter().collect(), start, end: i });
    }
    out
}

fn is_unit_word(w: &str) -> bool {
    WORDS.contains(&w) || ["byte", "bytes", "watt", "watts", "volt", "volts", "hertz"].iter().any(|u| w.ends_with(u))
}

/// Whether the letter at `unit` belongs to a name of which `n` is a part: "T14s", "I225-V", "i7-13700K",
/// "5600G", "802.11g", "2x2".
fn in_a_name(n: &Token, unit: &Token, s: &[char], after: Option<&Token>) -> bool {
    let (c, attached) = (s[unit.start], n.end == unit.start);
    if !attached && s[n.end..unit.start] != ['-'] {
        return false;
    }
    let before = &s[..n.start];
    let run = |s: &[char], keep: fn(&char) -> bool| s.iter().rev().take_while(|c| keep(c)).count();
    // Letters right before the number, as a name has them, not the end of a word.
    let letters = &before[before.len() - run(before, |c| c.is_alphabetic())..];
    if letters.len() == 1 || (2..=4).contains(&letters.len()) && letters.iter().all(|c| c.is_uppercase()) {
        return true;
    }
    // "i7-" before it.
    if let Some((&'-', rest)) = before.split_last() {
        let part = &rest[rest.len() - run(rest, |c| c.is_alphanumeric())..];
        if part.first().is_some_and(|c| c.is_alphabetic()) && part.iter().any(char::is_ascii_digit) {
            return true;
        }
    }
    let digits = n.text.bytes().all(|b| b.is_ascii_digit());
    attached
        && match c {
            'x' if s.get(unit.end).is_some_and(char::is_ascii_digit) => true,
            'b' | 'g' if n.text == "802.11" => true,
            'K' if matches!(n.text.as_str(), "4" | "8") => true,
            'G' if matches!(n.text.as_str(), "2" | "3" | "4" | "5" | "6") => after.is_some_and(|a| NETWORK.contains(&a.text.to_lowercase().as_str())),
            'K' | 'F' | 'G' => digits && matches!(n.text.len(), 4 | 5),
            _ => false,
        }
}

/// Whether `unit` is the unit of the number `n`, which stands before it; `label` is the word before the
/// number and `after` what follows the unit.
fn unit_of(n: &Token, unit: &Token, s: &[char], label: Option<&Token>, after: Option<&Token>) -> bool {
    if unit.kind == Kind::Sign {
        return true;
    }
    let between = &s[n.end..unit.start];
    let next = s.get(unit.end).copied();
    let thing = label.is_some_and(|l| l.kind == Kind::Word && LABELS.contains(&l.text.to_lowercase().as_str())) && n.text.parse::<u32>().is_ok_and(|n| n < 16);
    let mut chars = unit.text.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        // "C:" and "(C)" are drives, and so is the C of "Disk 0 C".
        let drive = next == Some(':') || between.last() == Some(&'(') && next == Some(')') || thing;
        return !drive && !in_a_name(n, unit, s, after) && (LETTERS.contains(&c) || between.is_empty() && ATTACHED.contains(&c));
    }
    let w = unit.text.to_lowercase();
    match w.as_str() {
        // "64-bit", "64 bit".
        "bit" => !(between == ['-'] || matches!(n.text.as_str(), "32" | "64")),
        // "Disk 1 second partition".
        "second" => !thing,
        // "one per folder", but "40 per cent".
        "per" => after.is_some_and(|a| a.text.eq_ignore_ascii_case("cent")),
        // "Event ID 41, times and".
        "times" => !between.contains(&','),
        "day" if n.text.eq_ignore_ascii_case("zero") => false,
        // "Windows 11 KB5034441", also with a space.
        "kb" => !after.is_some_and(|a| a.kind == Kind::Number && (a.start == unit.end || a.text.len() >= 6)),
        w if is_unit_word(w) => true,
        // "40GBfree"
        _ => between.is_empty() && ["KB", "MB", "GB", "TB"].iter().any(|u| unit.text.starts_with(u)),
    }
}

/// Whether the number at `i` counts things: "2 warnings", "3 other programs", "2 of the 5 drives", "1 crash".
fn counts(all: &[Token], lower: &[String], s: &[char], i: usize) -> bool {
    let word = |n: usize| all.get(n).filter(|t| t.kind == Kind::Word && s[all[n - 1].end..t.start].iter().all(|c| *c == ' ')).map(|_| lower[n].as_str());
    let number = |n: usize| all.get(n).is_some_and(|t| t.kind == Kind::Number) || word(n).is_some_and(|w| NUMBER_WORDS.contains(&w));
    let mut n = i + 1;
    while number(n) || word(n).is_some_and(|w| COUNTING.contains(&w)) {
        n += 1;
    }
    let things = |w: &str| w == "people" || w.len() > 2 && w.ends_with('s') && !w.ends_with("ss") && !NO_THINGS.contains(&w);
    let Some(first) = word(n).filter(|w| !FUNCTION.contains(w) && !NO_THINGS.contains(w)) else { return false };
    let one = n == i + 1 && matches!(all[i].text.as_str(), "1" | "one" | "One");
    one || things(first) || word(n + 1).is_some_and(things)
}

/// Whether `text` holds an amount.
pub fn has_amount(text: &str) -> bool {
    !amounts(text).is_empty()
}

/// A number with its unit, in the one form in which two are compared (rule 130).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Figure {
    number: String,
    unit: &'static str,
}

impl Figure {
    pub fn new(number: u64, unit: &'static str) -> Figure {
        Figure { number: number.to_string(), unit }
    }
}

pub const TIMES: &str = "times";
pub const BYTES: &str = "bytes";
pub const DAYS: &str = "days";

/// The units that are compared, each with its spellings. Any other never matches.
const SAME: &[(&str, &[&str])] = &[
    (TIMES, &["times"]),
    ("%", &["%", "percent", "pct"]),
    (BYTES, &["byte", "bytes"]),
    ("ms", &["ms", "millisecond", "milliseconds"]),
    ("s", &["s", "sec", "secs", "second", "seconds"]),
    ("min", &["min", "mins", "minute", "minutes"]),
    ("h", &["h", "hr", "hrs", "hour", "hours"]),
    (DAYS, &["day", "days"]),
    ("weeks", &["week", "weeks"]),
    ("months", &["month", "months", "mo", "mos"]),
    ("years", &["year", "years", "yr", "yrs"]),
];
/// Words after a figure that make another one of it: a rate ("14 times a day"), a comparison ("14 times as
/// many", "2 days longer"), or points instead of per cent.
const CHANGES: &[&str] = &[
    "a", "an", "per", "each", "every", "daily", "hourly", "weekly", "monthly", "yearly", "the", "as", "than", "more", "less", "fewer", "larger", "bigger", "greater", "higher", "lower", "smaller", "slower", "faster", "longer", "shorter", "worse", "better",
    "point", "points",
];
/// Words between two numbers that make one figure of both ("10 to 14 times").
const JOINS: &[&str] = &["to", "and", "or", "by", "through", "until", "plus", "x", "times"];
/// Words before a number that change it.
const SIGNS: &[&str] = &["minus", "negative", "point", "dot", "comma"];

/// "1,912" and "1912", "1.0" and "1" are the same number. `None` when it is not clear which one it is.
fn number(text: &str) -> Option<String> {
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let groups: Vec<&str> = whole.split(',').collect();
    let grouped = groups.len() == 1 || (1..=3).contains(&groups[0].len()) && groups[1..].iter().all(|g| g.len() == 3);
    let whole = groups.concat();
    if whole.is_empty() || !digits(&whole) || !digits(part) || !grouped || whole.len() > 1 && whole.starts_with('0') {
        return None;
    }
    let part = part.trim_end_matches('0');
    Some(if part.is_empty() { whole } else { format!("{whole}.{part}") })
}

/// The figure that the number at `i` makes with the unit after it; `None` when anything around it could make
/// another figure of it.
fn figure(all: &[Token], lower: &[String], s: &[char], i: usize) -> Option<Figure> {
    let (n, u) = (&all[i], &all[i + 1]);
    let markup = |c: &char| matches!(c, ' ' | '*' | '_' | '`');
    let is_number = |i: usize| all[i].kind == Kind::Number || NUMBER_WORDS.contains(&lower[i].as_str());
    let spaces = |from: usize, to: usize| s[from..to].iter().all(markup);

    let between: Vec<char> = s[n.end..u.start].iter().filter(|c| !markup(c)).copied().collect();
    let written = if u.kind == Kind::Sign { u.text.as_str() } else { lower[i + 1].as_str() };
    let unit = SAME.iter().find(|(_, spellings)| spellings.contains(&written)).map(|(unit, _)| *unit)?;
    if !matches!(between[..], [] | ['-']) {
        return None;
    }

    // Before: only the end of a word, or a mark that cannot belong to the number.
    let before = &s[..n.start];
    let near = before.iter().rposition(|c| !matches!(c, ' ' | '*' | '_' | '`' | '(' | '[' | '"' | '\'' | '\u{2018}' | '\u{201C}'));
    if let Some(at) = near {
        let apart = at + 1 < n.start;
        let fine = match s[at] {
            c if c.is_alphabetic() => apart,
            '.' | ',' => apart && !s[..at].iter().rev().find(|c| **c != ' ').is_some_and(|c| c.is_numeric()),
            ':' | ';' | '!' | '?' | ')' | ']' | '%' | '\u{2019}' | '\u{201D}' => true,
            _ => false,
        };
        if !fine {
            return None;
        }
    }
    if let Some(p) = i.checked_sub(1) {
        let joined = JOINS.contains(&lower[p].as_str()) && p.checked_sub(1).is_some_and(is_number);
        // "1 h 20 min"
        let second = p > 0 && all[p - 1].kind == Kind::Number && unit_of(&all[p - 1], &all[p], s, None, Some(n)) && spaces(all[p].end, n.start);
        if is_number(p) || joined || second || SIGNS.contains(&lower[p].as_str()) {
            return None;
        }
    }

    // After: no rate, no comparison, and no second part.
    let rest = &s[u.end..];
    let glued = rest.first().is_some_and(|c| !(c.is_whitespace() || matches!(c, '*' | '_' | '`' | '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '"' | '\'' | '\u{2019}' | '\u{201D}')));
    let next = rest.iter().find(|c| !markup(c));
    if glued || next.is_some_and(|c| matches!(c, '/' | '^' | '+' | '\u{B1}')) {
        return None;
    }
    // With a comma or a full stop between them the words are of another part of the sentence.
    let same_part = |a: &Token| !s[u.end..a.start].iter().any(|c| matches!(c, ',' | ';' | ':' | '.' | '!' | '?'));
    if all.get(i + 2).is_some_and(|a| CHANGES.contains(&lower[i + 2].as_str()) && same_part(a) || is_number(i + 2) && spaces(u.end, a.start)) {
        return None;
    }
    Some(Figure { number: number(&n.text)?, unit })
}

/// Every amount in `text`: as the figure it is, or `None` when it is not clear which one.
pub fn amounts(text: &str) -> Vec<Option<Figure>> {
    let s = plain(text);
    let all = tokens(&s);
    let lower: Vec<String> = all.iter().map(|t| if t.kind == Kind::Word { t.text.to_lowercase() } else { String::new() }).collect();
    let within = |i: usize, words: &[&str]| lower.get(i).is_some_and(|w| words.contains(&w.as_str()));
    let at = |i: usize| all.get(i);
    let with_unit = |i: usize| all[i].kind == Kind::Number && at(i + 1).is_some_and(|u| unit_of(&all[i], u, &s, i.checked_sub(1).and_then(at), at(i + 2)));
    // `Some(None)` is an amount that is no clear figure.
    let found = |i: usize| -> Option<Option<Figure>> {
        let t = &all[i];
        let w = lower[i].as_str();
        let unclear = |is: bool| is.then_some(None);
        // The first token after `i` that is none of `words`.
        let past = |words: &[&str]| (i + 1..).find(|n| !within(*n, words)).unwrap_or(i + 1);
        if t.kind == Kind::Number {
            return with_unit(i).then(|| figure(&all, &lower, &s, i));
        }
        if NUMBER_WORDS.contains(&w) {
            let n = past(ARTICLES);
            return unclear(at(n).is_some_and(|u| unit_of(t, u, &s, None, at(n + 1))));
        }
        // "FortyGB"
        if NUMBER_WORDS.iter().any(|n| w.strip_prefix(n).is_some_and(is_unit_word)) {
            return Some(None);
        }
        if QUANTITIES.contains(&w) || THINGS.contains(&w) {
            let n = past(LINKS);
            return unclear(at(n).is_some_and(|t| {
                let told = QUANTITIES.contains(&w) || n > i + 1 || s[all[i].end..t.start].iter().any(|c| matches!(c, ':' | '='));
                let number = match t.kind {
                    // Not the 1 of "f1", no address in memory, and not the "13th".
                    Kind::Number => !s[..t.start].last().is_some_and(|c| c.is_alphabetic()) && !t.text.starts_with("0x") && !(at(n + 1).is_some_and(|a| a.start == t.end) && within(n + 1, &["st", "nd", "rd", "th"])),
                    Kind::Word => NUMBER_WORDS.contains(&lower[n].as_str()) && !VAGUE.contains(&lower[n].as_str()),
                    _ => false,
                };
                // "used by 7-Zip", "used by 32-bit apps".
                let compound = t.kind == Kind::Number && s.get(t.end) == Some(&'-') && s.get(t.end + 1).is_some_and(|c| c.is_alphabetic());
                // One with a unit of its own is found there.
                told && number && !compound && !with_unit(n) && !counts(&all, &lower, &s, n)
            }));
        }
        let unit = t.kind == Kind::Sign || is_unit_word(w) && !matches!(w, "times" | "per");
        unclear(unit && at(i + 1).is_some_and(|n| {
            let between = &s[t.end..n.start];
            let told = between.iter().any(|c| matches!(c, ':' | '='));
            // The unit of the number before it is not that of the next one ("6 %, and" but also "55 %, 24 min").
            let taken = i > 0 && with_unit(i - 1);
            n.kind == Kind::Number && (told || !taken && !between.is_empty() && (t.kind == Kind::Sign || BEFORE.contains(&w) || w.ends_with("byte") || w.ends_with("bytes")))
        }))
    };
    (0..all.len()).filter_map(found).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_with_a_unit_is_found_however_it_is_written() {
        for t in [
            "frees 40 GB", "frees 40GB", "40 gb", "40.5 GB", "1,234.5 MB", "1 234 MB", "12 KiB", "**40** GB", "40 *GB*", "(40) GB", "a 40-GB file", "40\u{A0}GB", "40\nGB", "4\u{200B}0 G\u{200B}B", "\u{FF14}\u{FF10}\u{FF27}\u{FF22}",
            "40\u{3387}", "at 92 %", "92%", "92 percent", "85 \u{B0}C", "85\u{2103}", "85 C", "85 degrees", "3 days", "14 times", "5 s", "5s", "20 ms", "4 GHz", "4.2GHz", "65 W", "12V", "40G free", "120 MB/s", "7200 rpm", "forty gigabytes",
            "Forty Gigabytes", "half a terabyte", "a hundred gigs", "\u{BD} GB", "\u{664}\u{660} GB", "from 40 to 50 GB", "4e10 bytes", "10 \u{B5}s", "\u{201C}40\u{201D} GB", "40 \u{2013} GB",
            // Forms that were once missed.
            "40+ GB", "40 per cent", "40 GByte", "40 MBytes", "600 TBW", "2 yrs", "1 yr", "30m", "zero percent", "zero bytes free", "hundreds of gigabytes", "dozens of gigabytes", "tens of GB", "thousands of MB", "millions of bytes", "40: GB",
            "40, GB", "40/GB", "40 | GB", "40&nbsp;GB", "40&#160;GB", "40 <b>GB</b>", "<b>40</b><span class=\"x\">GB</span>", "0x28 GB", "FortyGB", "40GBfree", "40.GB", "40 KB", "40 KB, 3 files", "took 1 second", "Drive 45 C", "CPU 1 second",
            // The unit first, and a number after what is measured.
            "GB: 40", "GB 40", "bytes = 40", "CPU %: 92", "hours: 40", "a temperature of 85", "Temperature: 85", "the load was at 92", "usage is about 92", "health 3", "wear reached 90", "used: 40", "used 40", "free 12",
            "temperature is eighty-five", "load at ninety", "CPU at 92", "CPU: 92", "wear level 90", "voltage 12", "fan speed 1200", "memory: 12", "the load was 92 and rose", "health 3 is low", "usage at 92 across all cores",
            "temperature 85 is too much", "the load was at 92 points", "a temperature of 85 exceeds the limits", "a load of 92 means trouble", "a load of 92 slows programs", "load at 92 with spikes", "2025-12-25GB", "used by 3", "load at 1",
            // More units.
            "15 mo", "15 mos", "3000 mAh", "50000 mWh", "6000 MT/s", "85 deg", "40 kilowatts",
            // Close to a name or a time, but amounts.
            "a 40K file", "free40G", "frees 5G", "CPU-92C", "disk is 100G", "10x faster", "2h30", "40 times", "on 2025-12-25 it took 5 s", "2025-12-25T18:00:00Z 40 GB", "zero days", "i7-13700K at 92%", "20251225T GB: 4",
        ] {
            assert!(has_amount(t), "{t:?}");
        }
    }

    #[test]
    fn a_number_without_a_unit_is_not() {
        for t in [
            "", "Disk 0 reported bad blocks", "Windows 11 is installed", "event 7", "stop code 0x7B", "stop code 0x0000007b", "Disk 0 (C:) is old", "Disk 0 C: is old", "finding f1 and f2", "KB5034441 was installed", "41.BugcheckCode",
            "Look at the drive first", "gigabytes of old files", "one of the drives", "at one time", "3 crashes", "M.2 slot", "Disk 0 M.2", "half of it", "version 1.2.3", "a day later", "x86 program", "%", "a second drive",
            // Correct statements that were once dropped.
            "64-bit Windows", "64 bit Windows", "the 32-bit version", "a 128-bit key", "Windows 11 (C)", "Windows 11 KB5034441 update", "Windows 11 KB 5034441 update", "Disk 0 (C)", "Disk 0 C", "Disk 1 second partition", "the temperature of Disk 0", "the load (f1) is high",
            "Disk 0. Bytes were lost", "it ran for days. 3 drivers failed", "tension often rises", "hundreds of errors", "x < 5 and y > 3",
            // Times as the document gives them.
            "2025-12-25T18:00:00Z", "at 2025-12-25T18:00:00Z, then", "2025-12-25T18:00:00.123+01:00", "2025-12-25T18:00", "20251225T180000Z", "The load rose at 2025-12-25T18:00:00Z", "load at 2025-12-25", "times: 2025-12-25T18:00:00Z",
            // A number of things after a quantity.
            "The file is used by 2 programs", "It is used by 3 services", "health: 2 warnings", "The health of 2 drives is bad", "under load: 2 crashes", "free up 3 folders", "used by 2 other programs", "used by two programs", "health of 1 of 5 drives",
            "used by 7-Zip", "used by 32-bit apps", "health: 1 warning", "used by 2 or 3 people", "The health of 2 of the drives", "memory: 2 errors",
            // Names of models and standards.
            "Core i7-13700K", "Core i7-13700", "i5-12400F", "i5-450M", "Ryzen 5 5600G", "4K monitor", "5G modem", "802.11g", "USB 3.2 Gen 2x2", "Intel I225-V", "ThinkPad T14s", "RTX 5070", "CPU 0", "GPU: RTX 5070", "the CPU is 13th generation",
            "the memory at 0x7ffe1234 could not be read", "24H2", "port 443", "3 of 5 drives", "Disk 1 (D:)", "on 2025-12-25",
            "zero-day", "one per folder", "2 per drive", "Event ID 41, times and names", "it used one of them",
        ] {
            assert!(!has_amount(t), "{t:?}");
        }
    }

    #[test]
    fn one_figure_has_one_form() {
        let one = |t: &str| match amounts(t).as_slice() {
            [Some(f)] => (f.number.clone(), f.unit),
            other => panic!("{t:?}: {other:?}"),
        };
        for (texts, number, unit) in [
            (&["14 times", "It failed 14 times.", "**14** times", "14\u{A0}times", "\u{FF11}4 times", "(14 times)", "14-times", "14.0 times", "14times", "Failed: 14 times, then no more", "14 times, the last one today", "14 times: a crash", "It ended. 14 times it hung", "seen \u{201C}14 times\u{201D}"][..], "14", TIMES),
            (&["15 months", "15 month", "15 mo", "15 mos", "15 Months", "for 15 months."], "15", "months"),
            (&["1912 bytes", "1,912 bytes", "1,912.00 bytes"], "1912", BYTES),
            (&["104 %", "104%", "104 percent", "it has used 104 % of its life", "the wear is at 104 %"], "104", "%"),
            (&["24 min", "24 minutes", "24min"], "24", "min"),
            (&["0.5 h", "0.50 hours"], "0.5", "h"),
            (&["8 s", "8 seconds"], "8", "s"),
        ] {
            for t in texts {
                assert_eq!(one(t), (number.to_string(), unit), "{t:?}");
            }
        }
        assert_eq!(amounts("6 %, and the limit is 10 %"), [Some(Figure::new(6, "%")), Some(Figure::new(10, "%"))]);
        assert_eq!(amounts("at 55 %, 24 min"), [Some(Figure::new(55, "%")), Some(Figure::new(24, "min"))]);
        assert_eq!(amounts("used 12, failed 14 times"), [None, Some(Figure::new(14, TIMES))]);
    }

    /// Each is an amount, but no figure that could be the same as another.
    #[test]
    fn what_could_be_another_figure_is_none() {
        for t in [
            // Of another number.
            "fourteen times", "twenty 14 times", "3 14 times", "1'014 times", "1 014 times", "1,14 times", "0.14.2 times", "014 times", ".14 times", "0. 14 times", "0.<b>14</b> times", "-14 times", "\u{2212}14 times", "\u{2013} 14 times", "minus 14 times",
            "\u{B1}14 %", "~14 times", "<14 times", "> 14 times", "1/14 times", "10 to 14 times", "10 or 14 times", "10-14 times", "ten to 14 times", "3 x 14 times", "x14 times", "2e14 bytes", "0x14 bytes", "\u{661}\u{664} times", "14\u{B2} times",
            "14+ times", "14 thousand bytes", "zero point 14 times", "\u{20AC}14 times",
            // Of another unit.
            "14x", "14 GB", "14 Gb", "14 degrees", "14 \u{B0}C", "14 C", "14m", "14d", "14 percentage", "14 per cent", "14\u{2030}", "14: times",
            // A rate, a comparison, a second part.
            "14 times a day", "14 times (a day)", "14 times per day", "14 times/day", "14 % / h", "14 %/h", "14 times as many", "14 times more", "14 % higher", "14 % points", "14 percent points", "14-day-old", "14 days\u{B2}", "14 times 3", "14 times two", "14 times+",
            // The unit first, or none.
            "%: 14", "bytes = 14", "days: 14", "load at 14", "used 14",
        ] {
            assert!(has_amount(t), "{t:?}");
            assert!(amounts(t).contains(&None), "{t:?}: {:?}", amounts(t));
        }
        assert_eq!(amounts("1 h 20 min"), [None, None]);
        assert_eq!(amounts("1 h 20 min 5 s"), [None, None, None]);
    }

    /// What rule 130 names as its limits. A change here is a change of that list.
    #[test]
    fn the_known_limits() {
        for t in ["40 more GB", "several days", "1,000 errors", "92 of 100", "40 G\u{412}", "40 Gigaoctet", "drei Tage", "40 {GB}", "40 \\GB", "2 A", "3 T", "40 G", "frees 4K", "load at 92 spikes", "14\u{338} times"] {
            assert!(!has_amount(t), "{t:?}");
        }
    }
}
