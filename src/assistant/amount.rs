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

/// The text as it is compared: without invisible characters (also written as an escape), line breaks as spaces, full-width forms as
/// the usual ones, HTML spaces as spaces and characters written as numbers ("&#x31;") as themselves.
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
        // A real backslash in a name is sent as two, so what follows is no escape.
        if chars[i..].starts_with(&['\\', '\\', 'u']) {
            out.extend(['\\', '\\']);
            i += 2;
            continue;
        }
        if let Some((c, len)) = escape(&chars[i..]) {
            out.extend((c.is_whitespace() || c.is_control()).then_some(' '));
            i += len;
            continue;
        }
        let found = if chars[i] == '&' { entity(&chars[i..]) } else { None };
        let (c, len) = found.unwrap_or((chars[i], 1));
        // "95 \%"
        if !(c == '\\' && chars.get(i + 1) == Some(&'%')) {
            out.push(c);
        }
        i += len;
    }
    out
}

/// The hidden character that an escape as TMOP writes it in a name (`\u{200B}`, rule 85) stands for, and the
/// length of the escape. One of a visible character is none of TMOP's, and stays as it is.
fn escape(s: &[char]) -> Option<(char, usize)> {
    let hex = s.strip_prefix(&['\\', 'u', '{'])?;
    let len = hex.iter().take(7).position(|c| *c == '}').filter(|n| *n >= 4)?;
    let c = char::from_u32(u32::from_str_radix(&hex[..len].iter().collect::<String>(), 16).ok()?)?;
    hidden(c).then_some((c, len + 4))
}

/// The text with each HTML tag as a space, when there is one.
fn without_tags(s: &[char]) -> Option<Vec<char>> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let end = if s[i] == '<' { tag(&s[i..]) } else { None };
        out.push(if end.is_some() { ' ' } else { s[i] });
        i += end.unwrap_or(1);
    }
    (out.len() < s.len()).then_some(out)
}

/// The character an HTML entity ("&nbsp;", "&#160;", "&#x31;") stands for that `s` begins with, and its length.
fn entity(s: &[char]) -> Option<(char, usize)> {
    let end = s.iter().take(12).position(|c| *c == ';')?;
    let name = s[1..end].iter().collect::<String>().to_ascii_lowercase();
    let c = match name.strip_prefix('#') {
        Some(n) => char::from_u32(n.strip_prefix('x').map_or_else(|| n.parse(), |h| u32::from_str_radix(h, 16)).ok()?)?,
        None if matches!(name.as_str(), "nbsp" | "ensp" | "emsp" | "thinsp") => ' ',
        None if name == "percnt" => '%',
        None => return None,
    };
    Some((if c.is_whitespace() || c.is_control() || hidden(c) { ' ' } else { c }, end + 1))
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
    matches!(c, '%' | '\u{FE6A}' | '\u{2030}' | '\u{66A}' | '\u{B0}' | '\u{2103}' | '\u{2109}' | '\u{3380}'..='\u{33DF}')
}

fn tokens(s: &[char]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&c) = s.get(i) {
        let start = i;
        let run = |from: usize, keep: fn(char) -> bool| s[from..].iter().position(|c| !keep(*c)).map_or(s.len(), |n| from + n);
        // "14 ×", but not "2×2".
        let factor = c == '\u{D7}' && out.last().is_some_and(|t: &Token| t.kind == Kind::Number) && !s[i + 1..].iter().find(|c| **c != ' ').is_some_and(|c| c.is_numeric());
        let kind = if sign(c) || factor {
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

/// Of the other tokens only a date or time as the document writes it begins with a digit.
fn is_date(t: &Token) -> bool {
    t.kind == Kind::Other && t.text.starts_with(|c: char| c.is_ascii_digit())
}

/// A letter as names and units have them. Not one without upper and lower case, nor a letter that is an apostrophe:
/// beside a number such a letter can be a separator or change it ("1\u{2BC}912").
fn cased(c: char) -> bool {
    (c.is_lowercase() || c.is_uppercase()) && !matches!(c, '\u{2B0}'..='\u{2FF}' | '\u{A78B}' | '\u{A78C}')
}

/// The number at `i` together with the one before it, when nothing says that they are two: only marks between them
/// and no space ("1'912", "1/2", "10-14"), or only spaces ("1 912"). Which marks separate thousands differs from
/// country to country, so none is trusted. With it comes where the first one is.
fn joined(s: &[char], all: &[Token], i: usize) -> Option<(usize, String)> {
    let p = (0..i).rev().find(|p| all[*p].kind == Kind::Number || is_date(&all[*p]))?;
    let gap = &s[all[p].end..all[i].start];
    // A sign ends the number before it: "55%;24 min".
    let marks = gap.iter().all(|c| *c != ' ' && !c.is_numeric() && !cased(*c) && !sign(*c));
    let spaces = !is_date(&all[p]) && gap.iter().all(|c| matches!(c, ' ' | '*' | '_' | '`'));
    // TMOP sends a backslash in a name as two, and a model may write one.
    let text = || s[all[p].start..all[i].end].iter().collect::<String>().to_lowercase().replace("\\\\", "\\");
    (marks || spaces).then(|| (p, text()))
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
    // The "x" of "30x5x" and the "h" of "2h30m" belong to the number before them.
    let of_a_number = before.iter().rev().nth(1).is_some_and(|c| c.is_numeric()) && letters.iter().all(|c| c.is_lowercase());
    if letters.len() == 1 && !of_a_number || (2..=4).contains(&letters.len()) && letters.iter().all(|c| c.is_uppercase()) {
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
        // "14 x", but not "3 x 4".
        let factor = c == 'x' && !between.is_empty() && !after.is_some_and(|a| a.kind == Kind::Number);
        return !drive && !in_a_name(n, unit, s, after) && (factor || LETTERS.contains(&c) || between.is_empty() && ATTACHED.contains(&c));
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
        // Nor is "Disk 1 times out" an amount.
        "times" => !between.contains(&',') && !(thing && after.is_some_and(|a| a.text == "out")),
        "day" if n.text.eq_ignore_ascii_case("zero") => false,
        // "Windows 11 KB5034441", also with a space.
        "kb" => !after.is_some_and(|a| a.kind == Kind::Number && (a.start == unit.end || a.text.len() >= 6)),
        w if is_unit_word(w) => true,
        // "40 giga bytes"
        "kilo" | "mega" | "giga" | "tera" | "kibi" | "mebi" | "gibi" | "tebi" => after.is_some_and(|a| is_unit_word(&a.text.to_lowercase())),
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

/// Every amount in `text`: as the figure it is, or `None` when it is not clear which one.
pub fn amounts(text: &str) -> Vec<Option<Figure>> {
    readings(text).into_iter().flat_map(|r| r.amounts).collect()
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
    ("%", &["%", "\u{FE6A}", "percent", "pct"]),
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
/// Units that are compared as written: "Gb" is not "GB".
const SIZES: [&str; 4] = ["KB", "MB", "GB", "TB"];
/// Words after a figure that make another one of it, besides the comparatives ("2 days longer").
const CHANGES: &[&str] = &["a", "an", "per", "each", "every", "daily", "hourly", "weekly", "monthly", "yearly", "nightly", "the", "its", "as", "than", "more", "less", "worse", "point", "points", "out"];
/// Words that end like a comparative and are none.
const NO_COMPARATIVES: &[&str] = &["after", "over", "under", "however", "whether", "either", "neither", "together", "other", "another", "never", "ever", "rather", "per", "folder", "installer", "driver", "container", "user"];
/// Only these words may come after "14 times". Others can make a factor of it ("14 times hotter", "14 times its size").
const AFTER_TIMES: &[&str] = &[
    "and", "but", "or", "so", "which", "while", "when", "because", "since", "due", "on", "in", "at", "by", "for", "from", "with", "without", "between", "before", "after", "during", "until", "within", "through", "throughout", "recently", "already",
    "now", "overall", "altogether", "total", "is", "was", "has", "have", "had", "are", "were", "may", "might", "can", "could", "indicating", "suggesting", "showing", "causing", "meaning", "leading", "including",
];
/// Words of time. "14 times" with one anywhere in the text is a rate or another count ("14 times in the last hour").
const TIME_WORDS: &[&str] = &[
    "minute", "minutes", "hour", "hours", "day", "days", "night", "nights", "week", "weeks", "weekend", "weekends", "month", "months", "year", "years", "today", "yesterday", "tonight", "morning", "evening", "afternoon", "hourly", "daily", "nightly", "weekly", "monthly",
    "yearly", "annually", "seconds", "fortnight", "fortnights", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "mondays", "tuesdays", "wednesdays", "thursdays", "fridays", "saturdays", "sundays", "starts", "boots", "each", "every", "per",
];
/// Words behind a number that multiply it, besides the [`NUMBER_WORDS`]. As written.
const MULTIPLIERS: &[&str] = &["k", "K", "M", "bn", "Bn", "mn", "Mn", "mio", "Mio", "trillion", "trillions"];
/// Words before "2 problems" with which it says more than how many findings are named.
const NOT_JUST_NAMED: &[&str] = &["of", "than", "another", "other", "further", "additional", "only", "just", "all", "over", "under", "above", "below", "least", "most", "exactly"];
/// What a statement may count: the findings it names.
const PROBLEMS: &[&str] = &["problem", "problems", "issue", "issues", "finding", "findings"];
/// Words between two numbers that make one figure of both ("10 to 14 times").
const JOINS: &[&str] = &["to", "and", "or", "by", "through", "until", "plus", "x", "times"];
/// Words before a number that change it.
const SIGNS: &[&str] = &["minus", "negative", "point", "dot", "comma", "once", "twice", "thrice", "double", "triple"];
/// Words that may stand between a number and the "to" of its range ("50 % and up to 60 %").
const BEFORE_TO: &[&str] = &["up", "down", "close", "all", "the", "way", "right", "even", "and", "or", "then"];
const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// "1,912" and "1912", "1.0" and "1" are the same number. `None` when it is not clear which one it is:
/// "14.000" is fourteen thousand for many.
fn number(text: &str) -> Option<String> {
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let groups: Vec<&str> = whole.split(',').collect();
    let grouped = groups.len() == 1 || (1..=3).contains(&groups[0].len()) && groups[1..].iter().all(|g| g.len() == 3);
    let whole = groups.concat();
    if whole.is_empty() || !digits(&whole) || !digits(part) || part.len() == 3 || !grouped || whole.len() > 1 && whole.starts_with('0') {
        return None;
    }
    let part = part.trim_end_matches('0');
    Some(if part.is_empty() { whole } else { format!("{whole}.{part}") })
}

/// A text cut into tokens, with what is known of each.
struct Parts {
    s: Vec<char>,
    all: Vec<Token>,
    lower: Vec<String>,
    /// Whether the text has a word of time that belongs to no number.
    timed: bool,
}

impl Parts {
    fn new(s: Vec<char>) -> Parts {
        let all = tokens(&s);
        let lower: Vec<String> = all.iter().map(|t| if t.kind == Kind::Word { t.text.to_lowercase() } else { String::new() }).collect();
        let mut parts = Parts { timed: false, s, all, lower };
        parts.timed = (0..parts.all.len()).any(|i| parts.of_time(i));
        parts
    }

    fn of_time(&self, i: usize) -> bool {
        let before = |n: usize| i.checked_sub(n).map_or("", |k| self.lower[k].as_str());
        match self.lower[i].as_str() {
            _ if i > 0 && self.with_unit(i - 1) => false,
            // "the second app", but not "in a second".
            "second" => !matches!(before(1), "the" | "a" | "this" | "its" | "and" | "or") || matches!(before(2), "in" | "within" | "during"),
            // "failed to start", "did not start", "couldn't start", but not "at each start".
            "start" | "boot" => !matches!(before(1), "to" | "not" | "cannot" | "t" | "or"),
            w => TIME_WORDS.contains(&w),
        }
    }

    fn at(&self, i: usize) -> Option<&Token> {
        self.all.get(i)
    }

    /// Whether the token is a number and the next one its unit.
    fn with_unit(&self, i: usize) -> bool {
        self.all[i].kind == Kind::Number && self.at(i + 1).is_some_and(|u| unit_of(&self.all[i], u, &self.s, i.checked_sub(1).and_then(|p| self.at(p)), self.at(i + 2)))
    }

    fn is_number(&self, i: usize) -> bool {
        self.all[i].kind == Kind::Number || NUMBER_WORDS.contains(&self.lower[i].as_str())
    }

    /// Whether the word at `to` is the "to" of a range: a number stands before it, with or without its unit, or
    /// somewhere behind a "from" ("50 % to", "50 up to", "from 50 % of its base clock to"). Without one the number
    /// after it is a figure like any other ("limited to 60 %").
    fn ends_range(&self, to: usize) -> bool {
        if self.lower[to] != "to" {
            return false;
        }
        let number = |k: usize| self.is_number(k) || is_date(&self.all[k]);
        let near = (0..to).rev().find(|k| number(*k) || self.all[*k].kind != Kind::Other && !BEFORE_TO.contains(&self.lower[*k].as_str()));
        if near.is_some_and(|k| number(k) || k > 0 && self.with_unit(k - 1)) {
            return true;
        }
        let sentence = (0..to).rev().take_while(|k| !matches!(self.all[*k].text.as_str(), "." | "!" | "?" | ";"));
        let mut numbers = false;
        for k in sentence {
            numbers |= number(k);
            if numbers && self.lower[k] == "from" {
                return true;
            }
        }
        false
    }

    /// Whether nothing before the number at `i` could make another one of it.
    fn clear_before(&self, i: usize) -> bool {
        let (s, all, lower) = (&self.s, &self.all, &self.lower);
        let n = &all[i];
        let spaces = |from: usize, to: usize| s[from..to].iter().all(|c| matches!(c, ' ' | '*' | '_' | '`'));
        // Before: only the end of a word, or a mark that cannot belong to the number.
        let before = &s[..n.start];
        let near = before.iter().rposition(|c| !matches!(c, ' ' | '*' | '_' | '`' | '(' | '[' | '"' | '\'' | '\u{2018}' | '\u{201C}'));
        if let Some(at) = near {
            let apart = at + 1 < n.start;
            let fine = match s[at] {
                c if c.is_alphabetic() => apart,
                '.' | ',' => apart && !s[..at].iter().rev().find(|c| !matches!(c, ' ' | '.' | ',')).is_some_and(|c| c.is_numeric()),
                ':' | ';' | '!' | '?' | ')' | ']' | '%' | '\u{2019}' | '\u{201D}' => true,
                _ => false,
            };
            if !fine {
                return false;
            }
        }
        // "2;14 times"
        if joined(s, all, i).is_some() {
            return false;
        }
        if let Some(p) = i.checked_sub(1) {
            let joined = JOINS.contains(&lower[p].as_str()) && p.checked_sub(1).is_some_and(|q| self.is_number(q));
            // "1 h 20 min"
            let second = p > 0 && self.with_unit(p - 1) && spaces(all[p].end, n.start);
            if self.is_number(p) || joined || second || self.ends_range(p) || SIGNS.contains(&lower[p].as_str()) {
                return false;
            }
        }
        true
    }

    /// Whether the number at `i` says how many problems there are: it stands directly before the word, and is no
    /// part of a larger number ("2 of 5 problems") or of a rate ("2 problems a day").
    fn of_problems(&self, i: usize) -> bool {
        let (n, Some(noun)) = (&self.all[i], self.at(i + 1)) else { return false };
        let markup = |c: &char| matches!(c, ' ' | '*' | '_' | '`');
        let gap = &self.s[n.end..noun.start];
        let direct = gap.contains(&' ') && gap.iter().all(markup) && PROBLEMS.contains(&self.lower[i + 1].as_str());
        // "only 2 problems", "all the 2 findings"
        let word = (0..i).rev().map(|k| self.lower[k].as_str()).find(|w| !matches!(*w, "the" | "these" | "those"));
        let part = word.is_some_and(|w| NOT_JUST_NAMED.contains(&w));
        let next = self.lower.get(i + 2).map_or("", String::as_str);
        let same_part = self.at(i + 2).is_some_and(|a| self.s[noun.end..a.start].iter().all(markup));
        let more = same_part && (matches!(next, "a" | "an" | "per" | "each" | "every" | "out" | "more" | "other" | "further" | "only" | "x" | "times" | "hourly" | "daily" | "nightly" | "weekly" | "monthly" | "yearly") || self.is_number(i + 2) || next == "of" && i + 3 < self.all.len() && self.is_number(i + 3));
        let sign = self.s[noun.end..].iter().find(|c| !markup(c)).is_some_and(|c| matches!(c, '/' | '+' | '\u{D7}' | '\u{B1}' | '^' | '='));
        // "up to 2 problems" does not say how many there are.
        let limit = i > 0 && self.lower[i - 1] == "to";
        direct && !part && !more && !sign && !limit && self.clear_before(i)
    }

    /// The figure that the number at `i` makes with the unit after it; `None` when anything around it could
    /// make another figure of it.
    fn figure(&self, i: usize) -> Option<Figure> {
        let (s, all, lower) = (&self.s, &self.all, &self.lower);
        let (n, u) = (&all[i], &all[i + 1]);
        let markup = |c: &char| matches!(c, ' ' | '*' | '_' | '`');
        let spaces = |from: usize, to: usize| s[from..to].iter().all(markup);

        let between: Vec<char> = s[n.end..u.start].iter().filter(|c| !markup(c)).copied().collect();
        if !matches!(between[..], [] | ['-']) {
            return None;
        }
        let written = if u.kind == Kind::Sign { u.text.as_str() } else { lower[i + 1].as_str() };
        // "Mo" is a megabyte in French.
        let size = SIZES.iter().find(|z| **z == u.text).copied().or((u.text == "B").then_some(BYTES));
        let unit = size.or_else(|| SAME.iter().find(|(_, spellings)| spellings.contains(&written) && u.text != "Mo").map(|(unit, _)| *unit))?;

        if !self.clear_before(i) {
            return None;
        }

        // After: no rate, no comparison, and no second part.
        let rest = &s[u.end..];
        let glued = rest.first().is_some_and(|c| !(c.is_whitespace() || matches!(c, '*' | '_' | '`' | '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '"' | '\'' | '\u{2019}' | '\u{201D}')));
        let next = rest.iter().find(|c| !markup(c));
        if glued || next.is_some_and(|c| matches!(c, '/' | '^' | '+' | '\u{B1}' | '\u{D7}' | '(' | '[')) {
            return None;
        }
        // "by 14 times" and "it rose to 14 times" can be a factor.
        if unit == TIMES && (self.timed || i > 0 && matches!(lower[i - 1].as_str(), "by" | "to")) {
            return None;
        }
        if let Some(a) = all.get(i + 2) {
            let w = lower[i + 2].as_str();
            // With a comma or a full stop between them the words are of another part of the sentence.
            let same_part = !s[u.end..a.start].iter().any(|c| matches!(c, ',' | ';' | ':' | '.' | '!' | '?'));
            let compares = CHANGES.contains(&w) || w.ends_with("er") && !NO_COMPARATIVES.contains(&w);
            let factor = unit == TIMES && a.kind == Kind::Word && !AFTER_TIMES.contains(&w);
            if same_part && (compares || factor) || self.is_number(i + 2) && spaces(u.end, a.start) {
                return None;
            }
        }
        Some(Figure { number: number(&n.text)?, unit })
    }

    fn amounts(&self) -> Vec<Option<Figure>> {
        let (s, all, lower) = (&self.s, &self.all, &self.lower);
        let within = |i: usize, words: &[&str]| lower.get(i).is_some_and(|w| words.contains(&w.as_str()));
        let at = |i: usize| self.at(i);
        let with_unit = |i: usize| self.with_unit(i);
        // `Some(None)` is an amount that is no clear figure.
        let found = |i: usize| -> Option<Option<Figure>> {
            let t = &all[i];
            let w = lower[i].as_str();
            let unclear = |is: bool| is.then_some(None);
            // The first token after `i` that is none of `words`.
            let past = |words: &[&str]| (i + 1..).find(|n| !within(*n, words)).unwrap_or(i + 1);
            if t.kind == Kind::Number {
                return with_unit(i).then(|| self.figure(i));
            }
            if NUMBER_WORDS.contains(&w) {
                let n = past(ARTICLES);
                return unclear(at(n).is_some_and(|u| unit_of(t, u, s, None, at(n + 1))));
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
                    told && number && !compound && !with_unit(n) && !counts(all, lower, s, n)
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

    /// The day and month the number at `i` stands for beside the name of a month ("December 22", "22 December").
    fn day(&self, i: usize) -> Option<(usize, u32)> {
        let day = self.all[i].text.parse().ok().filter(|d| (1..=31).contains(d))?;
        let near = |a: usize, b: usize, marks: &str| self.s[self.all[a].end..self.all[b].start].iter().all(|c| marks.contains(*c));
        let month = |k: usize| {
            let (w, capital) = (self.lower[k].as_str(), self.all[k].text.starts_with(char::is_uppercase));
            // "may" and "march" are words too, and short forms can be the beginning of a name.
            let wants_capital = w.len() == 3 || w == "march";
            (capital || !wants_capital).then(|| MONTHS.iter().position(|m| *m == w || w.len() == 3 && m.starts_with(w))).flatten()
        };
        // "Dec. 22": the full stop is a token.
        let stop = i > 1 && self.all[i - 1].text == ".";
        let before = i.checked_sub(if stop { 2 } else { 1 }).filter(|k| near(*k, i, " *_`.")).and_then(month);
        let after = || {
            let k = i + 1;
            let found = month(k).filter(|_| near(i, k, " *_`"))?;
            // "Disk 1 May ..." is no date, "on 1 May" and "1 May 2026" are.
            let year = self.at(k + 1).is_some_and(|y| y.kind == Kind::Number && y.text.len() == 4 && near(k, k + 1, " ,"));
            let dated = i > 0 && matches!(self.lower[i - 1].as_str(), "on" | "since" | "until" | "from" | "before" | "after" | "by" | "to" | "between" | "and");
            (self.lower[k] != "may" || year || dated).then_some(found)
        };
        let month = before.or_else(|| self.at(i + 1).and_then(|_| after()))?;
        Some((month + 1, day))
    }

    /// Whether the number at `i` is a part of a name or an ordinal ("x64", "USB3", "KB5031234", "13th"). Not when
    /// three or more small letters touch it ("912blocks"): that is a missing space.
    fn in_word(&self, i: usize) -> bool {
        let t = &self.all[i];
        let small = |c: &&char| c.is_lowercase();
        let (before, after) = (&self.s[..t.start], &self.s[t.end..]);
        let touched = before.last().is_some_and(|c| cased(*c)) || after.first().is_some_and(|c| cased(*c));
        let ordinary = before.iter().rev().take_while(small).count() >= 3 || after.iter().take_while(small).count() >= 3;
        let win = matches!(t.text.as_str(), "32" | "64") && i > 0 && self.lower[i - 1] == "win";
        touched && (!ordinary || win)
    }

    /// Whether a word beside the number at `i` makes another one of it ("14 thousand errors", "twice 14 errors").
    fn multiplied(&self, i: usize) -> bool {
        let t = &self.all[i];
        let number = |w: &str| NUMBER_WORDS.contains(&w) && !VAGUE.contains(&w);
        let close = |a: usize, b: usize| self.s[a..b].iter().all(|c| matches!(c, ' ' | '*' | '_' | '`' | '-'));
        let after = self.at(i + 1).is_some_and(|a| {
            // Not the M of "Disk 0 M.2".
            let short = MULTIPLIERS.contains(&a.text.as_str()) && self.s.get(a.end) != Some(&'.') && !(a.start == t.end && a.text.eq_ignore_ascii_case("k"));
            close(t.end, a.start) && (short || number(&self.lower[i + 1]))
        });
        let before = i.checked_sub(1).is_some_and(|p| {
            let w = self.lower[p].as_str();
            close(self.all[p].end, t.start) && (number(w) || matches!(w, "minus" | "negative" | "point" | "dot" | "twice" | "thrice" | "double" | "triple"))
        });
        after || before
    }

    /// The numbers without a unit that stand alone.
    fn bare(&self) -> Vec<Bare> {
        // "1) ... 2) ...": the numbers of a list, each at the beginning of a part.
        let mark = |i: usize, n: usize| {
            let t = &self.all[i];
            let begins = match self.s[..t.start].iter().rposition(|c| *c != ' ') {
                None => true,
                Some(at) => matches!(self.s[at], '.' | ':' | ';' | ',') && at + 1 < t.start || i > 0 && matches!(self.lower[i - 1].as_str(), "and" | "or") && self.all[i - 1].end == at + 1,
            };
            t.kind == Kind::Number && t.text == n.to_string() && self.s.get(t.end) == Some(&')') && begins
        };
        let mut marks = Vec::new();
        for i in 0..self.all.len() {
            if mark(i, marks.len() + 1) {
                marks.push(i);
            }
        }
        let list = marks.len() > 1;
        // Two numbers that can be one have to be sent like that. Not "i7-13700K", "11 24H2" and "December 22 2026".
        let pair = |i: usize| {
            let (p, text) = Some(i).filter(|i| self.all[*i].kind == Kind::Number).and_then(|i| joined(&self.s, &self.all, i))?;
            let year = self.all[i].text.len() == 4 && self.day(p).is_some();
            let apart = self.in_word(p) || self.s[self.all[p].end] == ' ' && (self.in_word(i) || year);
            (!apart).then_some(Bare::Number(text))
        };
        let pairs = (0..self.all.len()).filter_map(pair);
        (0..self.all.len())
            .filter_map(|i| {
                let t = &self.all[i];
                match t.kind {
                    Kind::Other if is_date(t) => Some(Bare::Date(t.text.clone())),
                    Kind::Number if self.with_unit(i) || list && marks.contains(&i) => None,
                    Kind::Number if self.multiplied(i) => Some(Bare::Unclear),
                    Kind::Number if written(&self.s, &self.all, i) != t.text.to_lowercase() => Some(Bare::Number(written(&self.s, &self.all, i))),
                    Kind::Number if !self.in_word(i) => {
                        // "64-bit" says what kind of program it is.
                        let kind = matches!(t.text.as_str(), "32" | "64") && self.lower.get(i + 1).is_some_and(|w| w == "bit");
                        let plain = || if self.of_problems(i) { Bare::Problems(t.text.clone()) } else { Bare::Number(t.text.to_lowercase()) };
                        (!kind).then(|| self.day(i).map_or_else(plain, |(month, day)| Bare::Day(month, day)))
                    }
                    _ => None,
                }
            })
            .chain(pairs)
            .collect()
    }
}

/// The number at `i` with what belongs to it: a minus sign, an exponent or a "K" ("-14", "14e3", "4k").
fn written(s: &[char], all: &[Token], i: usize) -> String {
    let t = &all[i];
    let end = |from: usize| from + s[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let begins = |at: usize| !at.checked_sub(1).is_some_and(|b| s[b].is_alphanumeric());
    let minus = t.start.checked_sub(1).filter(|m| matches!(s[*m], '-' | '\u{2212}' | '\u{2013}') && begins(*m)).map_or("", |_| "-");
    let mut to = t.end;
    // Not in "i7-13700K" or "a14e3f".
    if begins(t.start) && (minus == "-" || !t.start.checked_sub(1).is_some_and(|b| s[b] == '-')) {
        let from = t.end + if matches!(s.get(t.end + 1), Some('+' | '-')) { 2 } else { 1 };
        match s.get(t.end) {
            Some('e' | 'E') if from <= s.len() && end(from) > from && !s.get(end(from)).is_some_and(|c| c.is_alphabetic()) => to = end(from),
            Some('k' | 'K') if !s.get(t.end + 1).is_some_and(|c| c.is_alphanumeric()) => to = t.end + 1,
            _ => {}
        }
    }
    format!("{minus}{}", s[t.start..to].iter().collect::<String>().to_lowercase())
}

/// A number without a unit.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Bare {
    Number(String),
    /// One directly before "problems", "issues" or "findings".
    Problems(String),
    /// One that a word beside it changes. It is never the same as another.
    Unclear,
    /// Month and day.
    Day(usize, u32),
    /// A date or time as the document writes it.
    Date(String),
}

struct Reading {
    amounts: Vec<Option<Figure>>,
    bare: Vec<Bare>,
}

/// `text` as it is shown, and once more with its HTML tags taken for spaces: a figure can stand in a tag, and a
/// tag can stand in a figure. Both have to pass.
fn readings(text: &str) -> Vec<Reading> {
    let s = plain(text);
    let tags = without_tags(&s);
    let read = |s: Vec<char>| {
        let parts = Parts::new(s);
        Reading { amounts: parts.amounts(), bare: parts.bare() }
    };
    [Some(s), tags].into_iter().flatten().map(read).collect()
}

/// What TMOP sent about one entry of a request, as numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sent {
    /// Figures in TMOP's own words.
    figures: Vec<Figure>,
    numbers: Vec<String>,
    dates: Vec<String>,
}

impl Sent {
    pub fn of(figures: Vec<Figure>) -> Sent {
        Sent { figures, ..Default::default() }
    }

    /// Every number in `text` may be repeated without a unit.
    pub fn add(&mut self, text: &str) {
        let s = plain(text);
        let all = tokens(&s);
        for (i, t) in all.iter().enumerate() {
            match t.kind {
                Kind::Number => {
                    self.numbers.push(written(&s, &all, i));
                    self.numbers.extend(joined(&s, &all, i).map(|(_, both)| both));
                    self.numbers.extend(number(&t.text));
                    self.numbers.push(t.text.to_lowercase());
                }
                Kind::Other if is_date(t) => {
                    self.numbers.extend(t.text.get(..4).map(String::from));
                    self.dates.push(t.text.clone());
                }
                _ => {}
            }
        }
    }

    fn has(&self, n: &Bare) -> bool {
        match n {
            Bare::Number(raw) | Bare::Problems(raw) => self.numbers.contains(raw) || number(raw).is_some_and(|n| self.numbers.contains(&n)),
            Bare::Unclear => false,
            Bare::Day(month, day) => self.dates.iter().any(|d| d.get(4..10).is_some_and(|d| d == format!("-{month:02}-{day:02}"))),
            Bare::Date(date) => self.dates.iter().any(|d| d.starts_with(date.as_str())),
        }
    }
}

/// Why a text is not kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsent {
    /// An amount that TMOP did not send, or not clearly.
    Figure,
    /// A number without a unit that TMOP did not send.
    Number,
}

/// Whether every amount in `text` is a figure of one of `figures`, and every other number one of `numbers`.
/// `cited` is how many findings a statement names: it may say "2 problems" of two.
pub fn check(text: &str, figures: &[&Sent], numbers: &[&Sent], cited: Option<usize>) -> Result<(), Unsent> {
    let read = readings(text);
    let known = |a: &Option<Figure>| a.as_ref().is_some_and(|f| figures.iter().any(|s| s.figures.contains(f)));
    if !read.iter().flat_map(|r| &r.amounts).all(known) {
        return Err(Unsent::Figure);
    }
    let counted = |n: &Bare| matches!((n, cited), (Bare::Problems(n), Some(c)) if *n == c.to_string());
    if !read.iter().flat_map(|r| &r.bare).all(|n| counted(n) || numbers.iter().any(|s| s.has(n))) {
        return Err(Unsent::Number);
    }
    Ok(())
}

/// Words that may stand before a figure without changing it, for the tests.
#[cfg(test)]
pub const BEFORE_A_FIGURE: &[&str] = &["to", "up to", "down to", "close to", "at", "by", "of", "under", "over", "about", "around", "nearly", "almost", "below", "above", "only", "at most", "at least", "than", "with", "near", "within", "from", "until", "through", "for", "in", "on", "and", "or"];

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
            "zero-day", "one per folder", "2 per drive", "Event ID 41, times and names", "it used one of them", "Disk 1 times out",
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
            (&["14 times", "It failed 14 times.", "It failed to start 14 times", "It did not start and failed 14 times", "The second app failed 14 times", "**14** times", "14\u{A0}times", "\u{FF11}4 times", "(14 times)", "14-times", "14.0 times", "14.00 times", "<b>14</b> times", "&#x31;&#x34; times", "14times", "Failed: 14 times, then no more", "14 times: a crash", "seen \u{201C}14 times\u{201D}"][..], "14", TIMES),
            (&["15 months", "15 month", "15 mo", "15 mos", "15 Months", "for 15 months."], "15", "months"),
            (&["1912 B", "1912 bytes", "1,912 bytes", "1,912.00 bytes"], "1912", BYTES),
            (&["104 \u{FE6A}", "104 \\%", "104&percnt;", "104 %", "104%", "104 percent", "it has used 104 % of its life", "the wear is at 104 %"], "104", "%"),
            (&["24 min", "24 minutes", "24min"], "24", "min"),
            (&["0.5 h", "0.50 hours"], "0.5", "h"),
            (&["a file (2.2 GB) that is old", "a 2.2 GB folder", "a 2.2 GB installer", "2.2 GB", "2.20 GB", "2.2GB", "&#x32;.&#50; GB"], "2.2", "GB"),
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
            "14x", "14 Gb", "14 degrees", "14 \u{B0}C", "14 C", "14m", "14d", "14 percentage", "14 per cent", "14\u{2030}", "14: times",
            // A rate, a comparison, a second part.
            "14 times a day", "14 times (a day)", "14 times per day", "14 times/day", "14 % / h", "14 %/h", "14 times as many", "14 times more", "14 % higher", "14 % points", "14 percent points", "14-day-old", "14 days\u{B2}", "14 times 3", "14 times two", "14 times+",
            "14 times hotter than normal", "14 times older", "14 times its normal size", "14 times in the last hour", "14 times in an hour", "14 times this hour", "14 times that of others", "14 times over", "14 times under load", "14 times on each start", "each app failed 14 times", "every app failed 14 times", "14 times in a second", "14 times in 1 second. It is every one", "14 times at start", "14 times since the last boot",
            "14 times in a fortnight", "14 times on Monday", "It failed 14 times. That was in the last week", "It was last week; it failed 14 times", "hotter by 14 times", "14 times, a day", "14 times nightly", "14 times out of 20", "3 up to 14 times", "10 .. 14 times", "10;14 times", "10!14 times", "10?14 times",
            "twice 14 times", "14 times (x1000)", "14 days (x1000)", "14 % (a month)", "Today it failed 14 times", "14 times faster", "14 % worse", "14 GB larger", "14 % of it more or 14 % smaller",
            // Marks and spellings that once hid them.
            "14.000 times", "14.000 %", "15 Mo", "14 \u{D7}", "14 x", "It ended. 14 times it hung", "14 times, the last one today", "14 giga bytes", "14 mega bytes", "<about 14 GB>", "<b 14 %>", "<b>14 times</b>",
            // The unit first, or none.
            "%: 14", "bytes = 14", "days: 14", "load at 14", "used 14",
        ] {
            assert!(has_amount(t), "{t:?}");
            assert!(amounts(t).contains(&None), "{t:?}: {:?}", amounts(t));
        }
        assert_eq!(amounts("1 h 20 min"), [None, None]);
        assert_eq!(amounts("1 h 20 min 5 s"), [None, None, None]);
    }

    /// The figures and numbers of a finding about a CPU held at 60 %, and more that a text could mix up.
    fn held() -> Sent {
        let mut sent = Sent::of(amounts("at most 60 %; 50 % on average; 6 min; 14 times; 2.2 GB; 4 GB").into_iter().flatten().collect());
        sent.add("60, 50, 6, 14, 2.2, 4");
        sent
    }

    /// "to" before a figure is the end of a range only after another number.
    #[test]
    fn a_figure_after_to_is_compared_like_any_other() {
        let held = held();
        let wrong: Vec<&str> = [
            "a power plan limiting it to 60%", "the power plan limiting the CPU to 60 %", "which limits the CPU's clock speed to 60% of its base clock", "Limited to 60 percent.", "limited to **60** %", "limited to: 60 %", "limited to (60 %)", "To 60 %",
            "limited to up to 60 %", "up to 60 %", "down to 60 %", "close to 60 %", "due to 60 %", "equal to 60 %", "compared to 60 %", "it grew to 2.2 GB", "limited to 60 % for 6 min", "It ran for 6 min. Then it was limited to 60 %", "at 50 % it was limited to 60 %",
            "It was held for 6 min and limited to 60 %", "from the power plan, which limits it to 60 %", "from 6 min on. It is limited to 60 %", "<b>limited</b> to 60 %",
            // The meaning is not checked, and none of these is right.
            "it rose to 60 %", "to 60 % from 50 %", "50 % of its base clock to 60 %",
        ].into_iter().filter(|t| check(t, &[&held], &[&held], None) != Ok(())).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert_eq!(amounts("limited to 80 %"), [Some(Figure::new(80, "%"))]);
        assert_eq!(amounts("50 % to 60 %"), [Some(Figure::new(50, "%")), None]);
    }

    /// Both ends of these ranges were sent, so only the reading of the range drops them.
    #[test]
    fn a_range_is_no_figure_though_both_ends_were_sent() {
        let held = held();
        let wrong: Vec<&str> = [
            "50 to 60 %", "50 % to 60 %", "50% to 60%", "50 percent to 60 percent", "from 50 to 60 %", "from 50 % to 60 %", "50-60 %", "50 %-60 %", "50 \u{2013} 60 %", "**50** % to **60** %", "50 % (to 60 %)", "50 %, to 60 %", "50 % \u{2026} to 60 %", "50 <b>to</b> 60 %", "50 % <b>to</b> 60 %",
            "2.2 GB to 4 GB", "2.2 to 4 GB", "14 % to 60 %", "50 up to 60 %", "50 % up to 60 %", "60 % down to 50 %", "50 % and up to 60 %", "50 % or even up to 60 %", "50 % all the way up to 60 %", "6 to 14 times", "6 up to 14 times", "fifty to 60 %", "zero to 60 %", "fifty percent to 60 %",
            "rose from 50 % of its base clock to 60 %", "from 50 % on average to 60 %", "from 50 on average to 60 %", "from 2.2 GB used to 4 GB used", "from 50 % from the first hour to 60 %", "from fifty on average to 60 %", "limited to 50 to 60 %", "limited to 50 % to 60 %", "limited to 50-60 %", "limited to 50 or 60 %", "on 2025-12-25 to 60 %",
        ].into_iter().filter(|t| check(t, &[&held], &[&held], None) != Err(Unsent::Figure)).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// What was dropped before a figure after "to" was compared, and has to stay so.
    #[test]
    fn nothing_else_passes_with_a_to_before_it() {
        let held = held();
        let wrong: Vec<&str> = [
            // Not sent.
            "limited to 80 %", "up to 80 %", "close to 80 %", "down to 80 %", "due to 80 %", "rose to 80 %", "limited to 60.5 %", "limited to 6 %", "limited to 60 GB", "limited to 60 \u{B0}C", "limited to 60 days",
            "80 to 60 %", "60 to 80 %", "60 % to 80 %", "from 80 % to 60 %", "from 60 to 80 %", "60-80 %", "80-60 %", "80 % down to 60 %", "to 60 % from 80 %", "limited to 60 or 80 %",
            // Another number or unit made of it.
            "to twice 60 %", "to 2 x 60 %", "to 60 thousand bytes", "to hundred 60 %", "to 3 60 %", "to -60 %", "to minus 60 %", "to ~60 %", "to <60 %", "to 1/60 %", "to 60+ %", "to 0.60.1 %", "to 60.000 %", "to 60 % \u{D7} 2", "to 60 % points", "to sixty percent", "to sixty %", "limited to-60 %",
            // Comparatives and rates.
            "to 60 % more", "to 60 % less", "to 60 % higher", "to 60 % slower", "to 60 % per hour", "to 60 %/h", "to 6 min longer", "to 60 % a day",
            // "It rose to 14 times": a factor, as with "by 14 times".
            "it rose to 14 times", "up to 14 times", "to 14 times a day", "up to 14 times in the last hour", "up to 14 times. That was today", "to 14 times hotter", "to 14 times its size", "to 14x", "by 14 times", "to fourteen times",
        ].into_iter().filter(|t| check(t, &[&held], &[&held], None) != Err(Unsent::Figure)).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        let wrong: Vec<&str> = ["up to 2 problems", "limited to 2 problems", "it comes to **2** issues", "from 1 to 2 problems"].into_iter().filter(|t| check(t, &[&held], &[&held], Some(2)) != Err(Unsent::Number)).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert_eq!(check("due to the 2 problems", &[&held], &[&held], Some(2)), Ok(()));
    }

    /// How a figure is read after each of these words, alone and behind another number.
    #[test]
    fn a_word_before_a_figure_does_not_change_it() {
        let held = held();
        let is = |t: String| check(&t, &[&held], &[&held], None);
        let wrong: Vec<&str> = BEFORE_A_FIGURE.iter().copied().filter(|w| is(format!("The clock was held {w} 60 % of its base")) != Ok(())).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
        let wrong: Vec<&str> = BEFORE_A_FIGURE.iter().copied().filter(|w| is(format!("The clock was held {w} 80 % of its base")) != Err(Unsent::Figure)).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
        // What still makes another figure of it.
        for w in ["minus", "negative", "point", "twice", "double", "triple", "fifty", "50", "50 to", "50 % to", "50 or", "~", "<", "-"] {
            assert_eq!(is(format!("The clock was held {w} 60 % of its base")), Err(Unsent::Figure), "{w}");
        }
    }

    /// "May" is a month and a word.
    #[test]
    fn a_month_after_a_number_is_a_date_only_when_it_can_be_one() {
        let mut sent = Sent::default();
        sent.add("Disk 1");
        sent.add("2026-12-22T10:00:00Z");
        let is = |t: &str| check(t, &[], &[&sent], None);
        for t in ["Disk 1 may be failing.", "Disk 1, may be failing", "Disk 1 may fail soon", "Disk 1 May fail", "It is Disk 1. May be a cable.", "Disk 1 mar", "Disk 1 march", "on 22 December", "on 22 december", "December 22", "Dec. 22", "22 Dec 2026", "It may fail. 1 more", "since December 22, 2026", "December 22 2026"] {
            assert_eq!(is(t), Ok(()), "{t}");
        }
        // Dates that were not sent, though the 1 and the 22 were.
        for t in ["on 1 May", "since 1 May", "1 May 2026", "1 May, 2026", "May 1", "May 22", "1 December", "1 March", "1 Mar", "March 1", "Dec. 1", "22 June", "June 22", "22 Jan", "Jan 22", "December 1"] {
            assert_eq!(is(t), Err(Unsent::Number), "{t}");
        }
    }

    /// Nothing beside a sent number may make another one of it.
    #[test]
    fn a_sent_number_is_not_multiplied() {
        let mut sent = Sent::default();
        sent.add("14 files, code -7, Movie 4K.mkv, 3e5, x64, disk_912_a, M.2");
        let is = |t: &str| check(t, &[], &[&sent], None);
        for t in ["14 errors", "Disk 14", "code -7", "Movie 4K", "3e5", "disk_912_a", "912blocks", "14errors", "14 of one kind", "10-14".trim_start_matches("10-"), "Disk 14 M.2 slot"] {
            assert_eq!(is(t), Ok(()), "{t}");
        }
        for t in [
            "14 thousand errors", "14 million files", "14 hundred errors", "14 dozen errors", "14-hundred", "14 trillion", "14 k errors", "14 K errors", "14 M files", "14bn files", "14 bn", "14 mio", "14e3 errors", "14E3 errors", "14e+3 errors", "-14 errors", "\u{2212}14 errors", "minus 14 errors",
            "twice 14 errors", "hundred 14 errors", "zero point 14", "8K errors", "14 **thousand** errors", "913blocks lost", "913errors", "lost913 blocks", "disk_913_errors", "4e5", "-4",
        ] {
            assert_eq!(is(t), Err(Unsent::Number), "{t}");
        }
        assert!(is("14k errors").is_err() && is("14K errors").is_err() && is("14M files").is_err());
        // Parts of a name and ordinals are not looked at.
        for t in ["x86", "KB5031234", "13th", "32-bit", "64bit", "win32", "USB3", "T14s"] {
            assert_eq!(is(t), Ok(()), "{t}");
        }
    }

    /// Two numbers with only a mark or a space between them can be one number, so each of them having been sent is not enough.
    #[test]
    fn two_sent_numbers_do_not_make_a_third() {
        let mut sent = Sent::of(vec![Figure::new(1, TIMES), Figure::new(912, TIMES)]);
        sent.add("1, 912");
        let is = |t: String| check(&t, &[&sent], &[&sent], None);
        let marks = [
            "'", "\u{2019}", "\u{2018}", "\u{2BC}", "\u{2B9}", "\u{A78C}", "`", "\u{B4}", "\u{2032}", "_", " ", "\u{A0}", "\u{2009}", "\u{202F}", "&nbsp;", "&#39;", "\u{B7}", "\u{2E31}", "\u{66B}", "\u{66C}", "\u{640}", "\u{60C}", "\u{3001}", ".,", "..", "\u{2026}", ";", ":", "!", "?", "/", "\u{2044}", "|", "~", "^",
            "-", "\u{2011}", "\u{2013}", "\u{2014}", "+", "\u{D7}", "*", "**", " **", "\u{338}", "\u{20E3}", "\u{20E3}\u{FE0F}", "\\", "\"", "(", ")", "</b>", "<b>", "\u{200B}'", "\u{4E07}",
        ];
        let wrong: Vec<String> = marks.iter().flat_map(|m| [format!("It has 1{m}912 bad blocks"), format!("It failed 1{m}912 times")]).filter(|t| is(t.clone()).is_ok()).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        // As it was sent, a part of a longer one too, it may be repeated.
        for m in marks.iter().filter(|m| !m.contains('<')) {
            let mut sent = Sent::default();
            sent.add(&format!("file 1{m}912{m}7 x"));
            assert_eq!(check(&format!("The file 1{m}912{m}7 is old"), &[], &[&sent], None), Ok(()), "{m:?}");
            assert_eq!(check(&format!("The file 1{m}912 is old"), &[], &[&sent], None), Ok(()), "{m:?}");
        }
    }

    /// Where the text says that there are two numbers, each is compared on its own.
    #[test]
    fn numbers_that_are_clearly_apart_are_compared_one_by_one() {
        let mut sent = Sent::of(amounts("912 times; 60 %; 24 min; 2.1 times; 1,234 MB").into_iter().flatten().collect());
        sent.add("Disk 1, code 912, 41, C:\\\\1\\\\912, 2025-12-25T10:00:00Z, Windows 11");
        for t in [
            "Disk 1: 912 bad blocks", "Disk 1, 912 bad blocks", "Disk 1 has 912 bad blocks", "Disk 1. 912 bad blocks", "Disk 1 - 912 bad blocks", "Disk 1 \u{2013} 912 bad blocks", "Disk 1 (912 bad blocks)", "Disk 1; 912 bad blocks", "codes 1, 41 and 912", "codes 1 and 912", "Disk 1 failed 912 times",
            "It failed 912 times", "It failed 2.1 times", "a file of 1,234 MB", "a file of 1234 MB", "at 60 %, 24 min", "at 60%; 24 min", "on 2025-12-25 912 bad blocks", "Windows 11 24H2", "C:\\1\\912", "C:\\\\1\\\\912", "Core i7-13700K", "USB3 912", "a 2x2 grid",
        ] {
            assert_eq!(check(t, &[&sent], &[&sent], None), Ok(()), "{t}");
        }
    }

    /// Factors written without a space are no name: of "30x5x" neither was looked at (#408).
    #[test]
    fn units_glued_to_the_next_number_are_seen() {
        for t in ["It failed 2'1x0x", "It failed 30x5x", "It failed 30x5x7x", "It took 3x30m", "It took 3x5s"] {
            assert!(amounts(t).contains(&None), "{t}");
            assert_eq!(check(t, &[], &[], None), Err(Unsent::Figure), "{t}");
        }
        for t in ["a 2x2 grid", "1920x1080", "ThinkPad T14s", "Ryzen 7 9800X3D", "Intel I225-V", "24H2"] {
            assert!(!has_amount(t), "{t}");
        }
    }

    /// A letter without upper and lower case makes no name of a number, as in "x64".
    #[test]
    fn a_number_beside_a_letter_of_another_script_is_looked_at() {
        let mut sent = Sent::default();
        sent.add("\u{6587}\u{4EF6}14\u{53F7}");
        for (t, is) in [("\u{6587}\u{4EF6}14\u{53F7}", Ok(())), ("\u{6587}\u{4EF6}15\u{53F7}", Err(Unsent::Number)), ("15\u{2BC} errors", Err(Unsent::Number)), ("x64", Ok(()))] {
            assert_eq!(check(t, &[], &[&sent], None), is, "{t}");
        }
    }

    /// Only two or more marks that begin a part are those of a list.
    #[test]
    fn the_marks_of_a_list_are_no_numbers() {
        let nothing = Sent::default();
        for t in ["1) Look. 2) Wait.", "Two things: 1) a disk, 2) a fan, and 3) nothing."] {
            assert_eq!(check(t, &[], &[&nothing], None), Ok(()), "{t}");
        }
        for t in ["1) Look.", "It has 1) and 2) in it", "The codes (1) and (2)", "1) Look. 3) Wait.", "1) Look. 2) Wait 5."] {
            assert_eq!(check(t, &[], &[&nothing], None), Err(Unsent::Number), "{t}");
        }
    }

    /// "2 problems" of two findings, and nothing wider.
    #[test]
    fn only_the_number_of_cited_findings_may_count_problems() {
        let nothing = Sent::default();
        let two = |t: &str| check(t, &[], &[&nothing], Some(2));
        for t in ["There are 2 problems.", "2 issues", "The computer has 2 findings: a disk and a fan.", "It has **2** problems", "It has 2 problems as it is now.", "2 problems of this computer"] {
            assert_eq!(two(t), Ok(()), "{t}");
            assert_eq!(check(t, &[], &[&nothing], None), Err(Unsent::Number), "{t}");
        }
        assert_eq!(check("1 problem", &[], &[&nothing], Some(1)), Ok(()));
        assert_eq!(check("1 issue, 1 finding", &[], &[&nothing], Some(1)), Ok(()));
        for t in [
            // Another noun, or a word in between.
            "2 errors", "2 devices", "2 files", "2 current problems", "2 problematic devices", "2, problems", "2-problem", "problems: 2", "2",
            // Another number, or another way to write it.
            "1 problem", "3 problems", "02 problems", "2.0 problems", "22 problems", "0x2 problems",
            // Part of another number or a rate.
            "2 of 5 problems", "5 of 2 problems", "one of 2 problems", "more than 2 problems", "1 or 2 problems", "1-2 problems", "1/2 problems", "-2 problems", "~2 problems", "twice 2 problems", "10 2 problems", "another 2 problems", "2 problems a day", "2 problems per hour",
            "2 problems/day", "2 problems each", "2 problems of 5", "2 problems out of 5", "2 problems \u{D7} 3", "2 <of 5> problems", "Only 2 problems were found.", "only the 2 problems", "just 2 issues", "All 2 findings are harmless", "all the 2 findings", "at least 2 problems", "at most 2 problems", "over 2 problems", "under 2 problems", "exactly 2 problems", "fewer than 2 problems",
            "less than 2 problems", "other 2 problems", "2 other problems", "2 more problems", "2 further issues", "2 problems more", "2 <b>problems</b>", "2 problems <of 5>",
        ] {
            assert_eq!(two(t), Err(Unsent::Number), "{t}");
        }
        assert_eq!(two("2 times"), Err(Unsent::Figure));
        assert_eq!(check("2 of 5 problems", &[], &[&nothing], Some(5)), Err(Unsent::Number));
        let mut sent = Sent::default();
        sent.add("2");
        assert_eq!(check("2 of 5 problems", &[], &[&sent], Some(5)), Err(Unsent::Number), "also when the 2 was sent");
    }

    /// A name is sent with its hidden characters as escapes; their digits are none of the text.
    #[test]
    fn an_escape_of_a_hidden_character_is_read_as_that_character() {
        for t in ["the folder 'Pho\\u{200B}to\\u{200D}St\\u{FEFF}ore'", "'Notes\\u{000A}\\u{000A}Task'", "a\\u{E0041}b", "a\\u{200b}b"] {
            assert_eq!(check(t, &[], &[], None), Ok(()), "{t}");
        }
        for t in ["4\\u{200B}0 GB", "40\\u{200B}GB", "40\\u{000A}GB"] {
            assert_eq!(check(t, &[], &[], None), Err(Unsent::Figure), "{t}");
        }
        assert_eq!(check("Film\\u{000A}40", &[], &[], None), Err(Unsent::Number));
        // Not one that TMOP writes: a visible character, no end, a real backslash in the name.
        for t in ["\\u{9120} blocks", "\\u{200B blocks", "\\\\u{200B} x", "\\u{20} x"] {
            assert!(check(t, &[], &[], None).is_err(), "{t}");
        }
    }

    /// What rule 130 names as its limits. A change here is a change of that list.
    #[test]
    fn the_known_limits() {
        for t in ["40 more GB", "several days", "1,000 errors", "92 of 100", "14 \u{B7} times", "14. times", "1\u{20E3}4\u{20E3} hotter", "2 a day", "40 G\u{412}", "40 Gigaoctet", "drei Tage", "40 {GB}", "40 \\GB", "2 A", "3 T", "40 G", "frees 4K", "load at 92 spikes", "14\u{338} times"] {
            assert!(!has_amount(t), "{t:?}");
        }
    }
}
