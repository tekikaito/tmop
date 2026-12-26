//! Whether a text holds a number with a unit ("40 GB", "85 °C", "3 days", "forty gigabytes"): rule 130.
//!
//! TMOP shows such figures itself, from what it measured; one a model writes cannot be checked.
//! Invisible characters, full-width forms, Markdown marks, brackets and hyphens between the number and
//! the unit do not hide it.
//!
//! Known limits: units are symbols and English words; a number and its unit with other words between them
//! ("40 more GB") and a count of things ("3 crashes") are not found. A stop code ("0x7B") and a drive
//! letter ("Disk 0 (C:)") are no units.

use crate::mcp::pctext::hidden;

/// Words that are a unit in any letter case.
const WORDS: &[&str] = &[
    "byte", "bytes", "kilobyte", "kilobytes", "megabyte", "megabytes", "gigabyte", "gigabytes", "terabyte", "terabytes", "petabyte", "petabytes", "kibibyte", "kibibytes", "mebibyte", "mebibytes", "gibibyte", "gibibytes",
    "tebibyte", "tebibytes", "kb", "mb", "gb", "tb", "pb", "kib", "mib", "gib", "tib", "pib", "kbs", "mbs", "gbs", "tbs", "gig", "gigs", "meg", "megs", "bit", "bits", "kbit", "mbit", "gbit", "kbps", "mbps", "gbps", "percent", "pct",
    "percentage", "degree", "degrees", "celsius", "fahrenheit", "kelvin", "hz", "khz", "mhz", "ghz", "hertz", "megahertz", "gigahertz", "watt", "watts", "kw", "mw", "kwh", "wh", "volt", "volts", "mv", "amps", "rpm", "fps", "iops", "ns",
    "ms", "nanoseconds", "microseconds", "millisecond", "milliseconds", "sec", "secs", "second", "seconds", "min", "mins", "minute", "minutes", "hr", "hrs", "hour", "hours", "day", "days", "week", "weeks", "month", "months", "year",
    "years", "times",
];
/// Single letters, exactly as written: with a space before them too, or only right behind the number.
const LETTERS: [char; 6] = ['B', 'C', 'W', 'V', 's', 'h'];
const ATTACHED: [char; 9] = ['K', 'k', 'M', 'G', 'g', 'T', 'F', 'b', 'x'];

const NUMBER_WORDS: &[&str] = &[
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "thirty", "forty", "fifty", "sixty",
    "seventy", "eighty", "ninety", "hundred", "thousand", "million", "billion", "half", "quarter", "dozen",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    Number,
    /// A number written as a word, after which "a" may stand ("half a terabyte").
    NumberWord,
    Unit,
    Article,
    Other,
}

/// The text as it is compared: without invisible characters, line breaks as spaces, full-width
/// forms as the usual ones.
fn plain(text: &str) -> Vec<char> {
    text.chars()
        .filter_map(|c| match c {
            _ if c.is_whitespace() || c.is_control() => Some(' '),
            _ if hidden(c) => None,
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0),
            _ => Some(c),
        })
        .collect()
}

/// What may stand between a number and its unit.
fn glue(c: char) -> bool {
    c == ' ' || matches!(c, '*' | '_' | '`' | '~' | '(' | ')' | '[' | ']' | '"' | '\'' | '-' | '\u{2010}'..='\u{2015}' | '\u{2018}'..='\u{201F}' | '\u{2212}')
}

/// A sign that is a unit on its own; U+3380 to U+33DF are squared units ("㎇").
fn sign(c: char) -> bool {
    matches!(c, '%' | '\u{2030}' | '\u{66A}' | '\u{B0}' | '\u{2103}' | '\u{2109}' | '\u{3380}'..='\u{33DF}')
}

fn word(w: &str, attached: bool, next: Option<char>) -> Token {
    let mut chars = w.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        // "C:" is a drive.
        if next != Some(':') && (LETTERS.contains(&c) || attached && ATTACHED.contains(&c)) {
            return Token::Unit;
        }
    }
    let w = w.to_lowercase();
    match w.as_str() {
        "a" | "an" | "of" => Token::Article,
        w if WORDS.contains(&w) => Token::Unit,
        w if NUMBER_WORDS.contains(&w) => Token::NumberWord,
        // Units with a sign in them: "µs", "μs".
        "\u{b5}s" | "\u{3bc}s" => Token::Unit,
        _ => Token::Other,
    }
}

/// Whether `text` holds a number with a unit.
pub fn has_amount(text: &str) -> bool {
    let s = plain(text);
    let mut last = Token::Other;
    let mut i = 0;
    let mut end_of_last = 0;
    while let Some(&c) = s.get(i) {
        let start = i;
        let run = |from: usize, keep: fn(char) -> bool| s[from..].iter().position(|c| !keep(*c)).map_or(s.len(), |n| from + n);
        let token = if sign(c) {
            i += 1;
            Token::Unit
        } else if c == '0' && matches!(s.get(i + 1), Some('x' | 'X')) && s.get(i + 2).is_some_and(char::is_ascii_hexdigit) {
            i = run(i, char::is_alphanumeric);
            Token::Other
        } else if c.is_numeric() {
            i = run(i, char::is_numeric);
            // "1,234.5"
            while matches!(s.get(i), Some('.' | ',')) && s.get(i + 1).is_some_and(|c| c.is_numeric()) {
                i = run(i + 1, char::is_numeric);
            }
            Token::Number
        } else if c.is_alphabetic() {
            i = run(i, char::is_alphabetic);
            word(&s[start..i].iter().collect::<String>(), start == end_of_last, s.get(i).copied())
        } else {
            i += 1;
            if glue(c) {
                continue;
            }
            Token::Other
        };
        end_of_last = i;
        match (last, token) {
            (Token::Number | Token::NumberWord, Token::Unit) => return true,
            (Token::NumberWord, Token::Article) => {}
            _ => last = token,
        }
    }
    false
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
        ] {
            assert!(has_amount(t), "{t:?}");
        }
    }

    #[test]
    fn a_number_without_a_unit_is_not() {
        for t in [
            "", "Disk 0 reported bad blocks", "Windows 11 is installed", "event 7", "stop code 0x7B", "stop code 0x0000007b", "Disk 0 (C:) is old", "Disk 0 C: is old", "finding f1 and f2", "KB5034441 was installed", "41.BugcheckCode",
            "Look at the drive first", "gigabytes of old files", "GB 40", "one of the drives", "at one time", "3 crashes", "M.2 slot", "Disk 0 M.2", "half of it", "version 1.2.3", "a day later", "x86 program", "%", "40, GB", "a second drive",
        ] {
            assert!(!has_amount(t), "{t:?}");
        }
    }
}
