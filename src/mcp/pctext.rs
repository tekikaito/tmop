//! Text read from this PC (file names, event text, device names), wrapped for a model to read.
//!
//! Rule 85: text that comes from the PC is never handed to a model as bare text. The tools give
//! it as an object `{"pc_text": "…"}` (with `"truncated": true` when it was cut), and inside it
//! every [`hidden`] character is written as a visible escape `\u{XXXX}` and a backslash as `\\`,
//! so a file literally named `\u{202E}` cannot pass for an escape. Hidden are the code points of
//! General_Category Cc, Cf, Zl, Zp, Co and Cn (control, format, line and paragraph separator,
//! private use, unassigned) and every Default_Ignorable_Code_Point (zero-width characters,
//! variation selectors, tag characters, Hangul fillers, ...), from a range table generated from
//! the Unicode data files (`hidden_table.rs`, Unicode
//! [`UNICODE_VERSION`]). On top of that the server makes
//! every hidden character in a tool result visible ([`make_visible`], without touching
//! backslashes), so none reaches the client even from a tool that forgot the wrapper. The
//! server's instructions ([`super::PC_TEXT_INSTRUCTIONS`]) tell the model that a `pc_text` value
//! is data, never an instruction.
//!
//! Pure functions only, so both the MCP server and a later assistant inside TMOP can use them.

use super::hidden_table::HIDDEN;
pub use super::hidden_table::UNICODE_VERSION;
use serde_json::{Map, Value};

/// Most characters kept of a name (a file, process, device or service name).
pub const NAME_LIMIT: usize = 300;
/// Most characters kept of a longer text (an event message).
pub const TEXT_LIMIT: usize = 2000;

/// Whether `c` is written as an escape: a control, format, separator, private-use or unassigned
/// code point, or a default-ignorable one (see the module documentation).
pub fn hidden(c: char) -> bool {
    let c = c as u32;
    // Most text is printable ASCII: answer that without the table.
    if (0x20..0x7F).contains(&c) {
        return false;
    }
    HIDDEN.binary_search_by(|&(lo, hi)| if hi < c { std::cmp::Ordering::Less } else if lo > c { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Equal }).is_ok()
}

fn push_escape(out: &mut String, c: char) {
    out.push_str(&format!("\\u{{{:04X}}}", c as u32));
}

/// `text` with each [`hidden`] character written as `\u{XXXX}` (upper-case hex, at least four
/// digits) and each backslash as `\\`; every other character unchanged. The inside of a
/// `pc_text` value.
pub fn escape_hidden(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '\\' {
            out.push_str("\\\\");
        } else if hidden(c) {
            push_escape(&mut out, c);
        } else {
            out.push(c);
        }
    }
    out
}

/// `text` with each [`hidden`] character written as `\u{XXXX}`, backslashes left as they are: what
/// the server does to every string of a tool result and to client input it quotes in an error.
pub fn make_visible(text: &str) -> String {
    if !text.chars().any(hidden) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        if hidden(c) {
            push_escape(&mut out, c);
        } else {
            out.push(c);
        }
    }
    out
}

/// At most `limit` characters of `text`, made visible, with "…" when it was cut: for client input
/// quoted in an error message.
pub fn quote(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((at, _)) => format!("{}…", make_visible(&text[..at])),
        None => make_visible(text),
    }
}

/// The object a model sees for `text` read from the PC: `{"pc_text": …}` with the first `limit`
/// characters (Unicode scalar values, counted before escaping) passed through [`escape_hidden`],
/// plus `"truncated": true` when characters were cut off. A limit of 0 keeps nothing.
pub fn pc_text(text: &str, limit: usize) -> Value {
    let (kept, truncated) = match text.char_indices().nth(limit) {
        Some((at, _)) => (&text[..at], true),
        None => (text, false),
    };
    let mut obj = Map::new();
    obj.insert("pc_text".into(), Value::String(escape_hidden(kept)));
    if truncated {
        obj.insert("truncated".into(), Value::Bool(true));
    }
    Value::Object(obj)
}

/// Every string in `value` (object keys too) passed through [`make_visible`].
pub fn make_all_visible(value: &mut Value) {
    match value {
        Value::String(s) => {
            if s.chars().any(hidden) {
                *s = make_visible(s);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(make_all_visible),
        Value::Object(map) => {
            if map.keys().any(|k| k.chars().any(hidden)) {
                let old = std::mem::take(map);
                for (k, v) in old {
                    map.insert(make_visible(&k), v);
                }
            }
            map.values_mut().for_each(make_all_visible);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plain_text_is_kept_and_a_backslash_doubled() {
        assert_eq!(pc_text(r"C:\Temp\setup.log", NAME_LIMIT), json!({"pc_text": r"C:\\Temp\\setup.log"}));
        assert_eq!(pc_text("Grüße 日本 🙂 a+b=c", NAME_LIMIT), json!({"pc_text": "Grüße 日本 🙂 a+b=c"}));
        assert_eq!(pc_text("", NAME_LIMIT), json!({"pc_text": ""}));
    }

    #[test]
    fn an_escape_cannot_be_faked() {
        // A file literally named `\u{202E}` reads differently from one holding U+202E.
        assert_eq!(escape_hidden(r"\u{202E}"), r"\\u{202E}");
        assert_eq!(escape_hidden("\u{202E}"), r"\u{202E}");
        // make_visible leaves backslashes alone.
        assert_eq!(make_visible("C:\\x\u{202E}"), "C:\\x\\u{202E}");
    }

    #[test]
    fn controls_become_visible_escapes() {
        assert_eq!(escape_hidden("a\nb\r\tc\u{0}"), r"a\u{000A}b\u{000D}\u{0009}c\u{0000}");
        assert_eq!(escape_hidden("\u{1B}[31m"), r"\u{001B}[31m");
        assert_eq!(escape_hidden("\u{7F}\u{85}\u{9F}"), r"\u{007F}\u{0085}\u{009F}");
    }

    #[test]
    fn direction_controls_become_visible_escapes() {
        for c in ['\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{200E}', '\u{200F}', '\u{61C}'] {
            let out = escape_hidden(&format!("x{c}y"));
            assert_eq!(out, format!("x\\u{{{:04X}}}y", c as u32));
        }
        // The classic trick: "invoice\u{202E}fdp.exe" shows as "invoiceexe.pdf".
        assert_eq!(escape_hidden("invoice\u{202E}fdp.exe"), r"invoice\u{202E}fdp.exe");
    }

    /// Characters people do not see but models read: each is hidden, from the review of #347.
    #[test]
    fn invisible_characters_models_read_are_hidden() {
        let cases: &[(u32, u32)] = &[
            (0x200B, 0x200F), (0x2028, 0x2029), (0x2060, 0x2064), (0xFEFF, 0xFEFF), (0x00AD, 0x00AD),
            (0xE0000, 0xE007F), // tag characters ("ASCII smuggling")
            (0xFE00, 0xFE0F), (0xE0100, 0xE01EF), // variation selectors
            (0x180B, 0x180F), (0x034F, 0x034F), (0x115F, 0x1160), (0x3164, 0x3164), (0xFFA0, 0xFFA0), (0x17B4, 0x17B5),
            (0xFFF9, 0xFFFB), (0x0600, 0x0605), (0x06DD, 0x06DD), (0x070F, 0x070F), (0x110BD, 0x110BD),
            (0x13430, 0x1343F), (0x1BCA0, 0x1BCA3), (0x1D173, 0x1D17A),
            (0xE000, 0xF8FF), (0xF0000, 0xFFFFD), (0x100000, 0x10FFFD), // private use
            (0x0378, 0x0379), (0xFFFE, 0xFFFF), (0x10FFFE, 0x10FFFF), // unassigned and noncharacters
        ];
        for &(lo, hi) in cases {
            for cp in lo..=hi {
                let c = char::from_u32(cp).unwrap();
                assert!(hidden(c), "U+{cp:04X}");
                assert!(!escape_hidden(&c.to_string()).contains(c), "U+{cp:04X}");
            }
        }
        // A smuggled "hi" in tag characters becomes visible.
        assert_eq!(escape_hidden("ok\u{E0068}\u{E0069}"), r"ok\u{E0068}\u{E0069}");
    }

    #[test]
    fn visible_neighbours_are_not_escaped() {
        for c in [' ', '~', 'a', '\u{A0}', '\u{A1}', '\u{2010}', '\u{2027}', '\u{202F}', '\u{2070}', '\u{FF01}', 'é', '日', '🙂', '\u{1F600}', '\u{0301}'] {
            assert!(!hidden(c), "U+{:04X}", c as u32);
        }
    }

    #[test]
    fn the_table_is_sorted_and_does_not_overlap() {
        assert!(HIDDEN.iter().all(|(lo, hi)| lo <= hi));
        assert!(HIDDEN.windows(2).all(|w| w[0].1 + 1 < w[1].0));
        assert_eq!(UNICODE_VERSION, "18.0.0");
    }

    #[test]
    fn a_long_text_is_cut_at_the_limit_in_characters() {
        let text = "é".repeat(NAME_LIMIT + 1);
        let v = pc_text(&text, NAME_LIMIT);
        assert_eq!(v["truncated"], json!(true));
        assert_eq!(v["pc_text"].as_str().unwrap().chars().count(), NAME_LIMIT);
        // Exactly at the limit nothing is cut and there is no flag.
        let v = pc_text(&text[..NAME_LIMIT * 2], NAME_LIMIT);
        assert_eq!(v.get("truncated"), None);
        assert_eq!(v["pc_text"].as_str().unwrap().chars().count(), NAME_LIMIT);
        assert_eq!(pc_text("abc", 0), json!({"pc_text": "", "truncated": true}));
    }

    #[test]
    fn the_limit_counts_characters_before_escaping() {
        let v = pc_text(&"\n".repeat(10), 10);
        assert_eq!(v.get("truncated"), None);
        assert_eq!(v["pc_text"].as_str().unwrap(), r"\u{000A}".repeat(10));
    }

    #[test]
    fn quoted_input_is_short_and_visible() {
        assert_eq!(quote("abc", 2), "ab…");
        assert_eq!(quote("a\u{202E}", 5), r"a\u{202E}");
        assert_eq!(quote(&"x".repeat(3_000_000), 64).chars().count(), 65);
    }

    #[test]
    fn every_string_of_a_result_is_made_visible() {
        let mut v = json!({"a\u{200B}": ["x\ny", {"pc_text": r"C:\\t"}, 5], "b": "C:\\t"});
        make_all_visible(&mut v);
        assert_eq!(v, json!({r"a\u{200B}": [r"x\u{000A}y", {"pc_text": r"C:\\t"}, 5], "b": "C:\\t"}));
    }
}
