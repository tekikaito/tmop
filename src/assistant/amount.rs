//! Whether a text holds an amount: a number with a unit ("40 GB", "85 °C", "forty gigabytes",
//! "GB: 40") or a number right after a measured quantity ("a temperature of 85"). Rule 130.
//!
//! TMOP shows such figures itself, from what it measured; one a model writes cannot be checked. When in
//! doubt it is an amount: a dropped sentence costs little, an invented figure looks like a reading.
//! Invisible characters, full-width forms, Markdown marks, simple HTML and punctuation between the
//! number and the unit do not hide it.
//!
//! Known limits, not found: other words between the number and its unit ("40 more GB"), an amount
//! without a number ("several days"), counts ("1,000 errors", "92 of 100"), letters of another script
//! that look like a unit, and units in words of another language than English.
//!
//! No amounts: a stop code ("0x7B"), a drive letter ("Disk 0 (C:)", "Disk 0 (C)"), an update
//! ("KB5034441"), "64-bit", and the ordinal in "Disk 1 second partition".

use crate::mcp::pctext::hidden;

/// Words that are a unit in any letter case, besides those that end in "byte" or "bytes".
const WORDS: &[&str] = &[
    "kb", "mb", "gb", "tb", "pb", "kib", "mib", "gib", "tib", "pib", "kbs", "mbs", "gbs", "tbs", "gig", "gigs", "meg", "megs", "octets", "tbw", "pbw", "dwpd", "bit", "bits", "kbit", "mbit", "gbit", "tbit", "kbits", "mbits", "gbits", "kbps",
    "mbps", "gbps", "percent", "pct", "percentage", "per", "degree", "degrees", "celsius", "fahrenheit", "kelvin", "hz", "khz", "mhz", "ghz", "hertz", "megahertz", "gigahertz", "watt", "watts", "kw", "mw", "kwh", "wh", "volt", "volts",
    "mv", "amps", "rpm", "fps", "iops", "ns", "ms", "\u{b5}s", "\u{3bc}s", "nanoseconds", "microseconds", "millisecond", "milliseconds", "sec", "secs", "second", "seconds", "min", "mins", "minute", "minutes", "hr", "hrs", "hour", "hours",
    "day", "days", "week", "weeks", "month", "months", "yr", "yrs", "year", "years", "times",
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
const QUANTITIES: &[&str] = &["temperature", "temperatures", "temp", "usage", "utilization", "utilisation", "load", "health", "wear", "free", "used"];
/// Words that may stand between a quantity and its number.
const LINKS: &[&str] = &["of", "is", "was", "are", "were", "at", "to", "by", "reached", "reaches", "hit", "about", "around", "over", "above", "below", "under", "nearly", "almost", "only", "up", "now"];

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
    WORDS.contains(&w) || w.ends_with("byte") || w.ends_with("bytes")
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
        return !drive && LETTERS.contains(&c) || between.is_empty() && ATTACHED.contains(&c);
    }
    let w = unit.text.to_lowercase();
    match w.as_str() {
        // "64-bit", "64 bit".
        "bit" => !(between == ['-'] || matches!(n.text.as_str(), "32" | "64")),
        // "Disk 1 second partition".
        "second" => !thing,
        // "Windows 11 KB5034441", also with a space.
        "kb" => !after.is_some_and(|a| a.kind == Kind::Number && (a.start == unit.end || a.text.len() >= 6)),
        w if is_unit_word(w) => true,
        // "40GBfree"
        _ => between.is_empty() && ["KB", "MB", "GB", "TB"].iter().any(|u| unit.text.starts_with(u)),
    }
}

/// Whether `text` holds an amount.
pub fn has_amount(text: &str) -> bool {
    let s = plain(text);
    let all = tokens(&s);
    let lower: Vec<String> = all.iter().map(|t| if t.kind == Kind::Word { t.text.to_lowercase() } else { String::new() }).collect();
    let within = |i: usize, words: &[&str]| lower.get(i).is_some_and(|w| words.contains(&w.as_str()));
    let at = |i: usize| all.get(i);
    (0..all.len()).any(|i| {
        let t = &all[i];
        let w = lower[i].as_str();
        // The first token after `i` that is none of `words`.
        let past = |words: &[&str]| (i + 1..).find(|n| !within(*n, words)).unwrap_or(i + 1);
        if t.kind == Kind::Number {
            return at(i + 1).is_some_and(|u| unit_of(t, u, &s, i.checked_sub(1).and_then(at), at(i + 2)));
        }
        if NUMBER_WORDS.contains(&w) {
            let n = past(ARTICLES);
            return at(n).is_some_and(|u| unit_of(t, u, &s, None, at(n + 1)));
        }
        // "FortyGB"
        if NUMBER_WORDS.iter().any(|n| w.strip_prefix(n).is_some_and(is_unit_word)) {
            return true;
        }
        if QUANTITIES.contains(&w) {
            // Not the 1 of "f1".
            return at(past(LINKS)).is_some_and(|n| n.kind == Kind::Number && !s[..n.start].last().is_some_and(|c| c.is_alphabetic()));
        }
        let unit = t.kind == Kind::Sign || is_unit_word(w);
        unit && at(i + 1).is_some_and(|n| {
            let between = &s[t.end..n.start];
            let told = between.iter().any(|c| matches!(c, ':' | '='));
            n.kind == Kind::Number && (told || !between.is_empty() && (t.kind == Kind::Sign || BEFORE.contains(&w) || w.ends_with("byte") || w.ends_with("bytes")))
        })
    })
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
        ] {
            assert!(has_amount(t) || t == "{t:?}");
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
        ] {
            assert!(!has_amount(t), "{t:?}");
        }
    }

    /// What rule 130 names as its limits. A change here is a change of that list.
    #[test]
    fn the_known_limits() {
        for t in ["40 more GB", "several days", "1,000 errors", "92 of 100", "40 G\u{412}", "40 Gigaoctet", "drei Tage"] {
            assert!(!has_amount(t), "{t:?}");
        }
    }
}
