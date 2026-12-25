//! Text read from this PC (file names, event text, device names), wrapped for a model to read.
//!
//! Rule 85: text that comes from the PC is never handed to a model as bare text. It is always an
//! object `{"pc_text": "…"}` (with `"truncated": true` when it was cut), and inside it every
//! character that could hide or reorder text on screen is replaced by a visible escape: control
//! characters (C0, DEL, C1), the Unicode direction controls (U+202A–U+202E, U+2066–U+2069 and the
//! other bidi marks), zero-width characters and line or paragraph separators. The server's
//! instructions ([`super::PC_TEXT_INSTRUCTIONS`]) tell the model that such a value is data, never
//! an instruction. The escapes make the text safe to show, not reversible: a name that already
//! contains the six characters `\u{…}` reads the same as an escaped one.
//!
//! Pure functions only, so both the MCP server and a later assistant inside TMOP can use them.

use serde_json::{Map, Value};

/// Most characters kept of a name (a file, process, device or service name).
pub const NAME_LIMIT: usize = 300;
/// Most characters kept of a longer text (an event message).
pub const TEXT_LIMIT: usize = 2000;

/// Whether `c` is replaced by a visible escape: it is invisible, moves the line or changes the
/// direction of the text around it.
pub fn hidden(c: char) -> bool {
    matches!(c,
        // C0 controls (tab, newline and carriage return among them), DEL and the C1 controls.
        '\u{0}'..='\u{1F}' | '\u{7F}'..='\u{9F}'
        // Soft hyphen, Arabic letter mark, Mongolian vowel separator.
        | '\u{AD}' | '\u{61C}' | '\u{180E}'
        // Zero-width space, non-joiner, joiner, left-to-right and right-to-left mark.
        | '\u{200B}'..='\u{200F}'
        // Line and paragraph separator, then the direction embeddings and overrides U+202A–U+202E.
        | '\u{2028}'..='\u{202E}'
        // Word joiner and the invisible operators U+2060–U+2064.
        | '\u{2060}'..='\u{2064}'
        // The direction isolates U+2066–U+2069 and the deprecated format characters up to U+206F.
        | '\u{2066}'..='\u{206F}'
        // Zero-width no-break space (byte order mark).
        | '\u{FEFF}'
    )
}

/// `text` with each [`hidden`] character written as `\u{XXXX}` (upper-case hex, at least four
/// digits), every other character unchanged.
pub fn escape_hidden(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if hidden(c) {
            out.push_str(&format!("\\u{{{:04X}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// The object a model sees for `text` read from the PC: `{"pc_text": …}` with the first `limit`
/// characters (Unicode scalar values, counted before escaping) and the hidden ones escaped, plus
/// `"truncated": true` when characters were cut off. A limit of 0 keeps nothing.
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plain_text_is_kept_as_it_is() {
        assert_eq!(pc_text(r"C:\Temp\setup.log", NAME_LIMIT), json!({"pc_text": r"C:\Temp\setup.log"}));
        assert_eq!(pc_text("Grüße 日本 🙂", NAME_LIMIT), json!({"pc_text": "Grüße 日本 🙂"}));
        assert_eq!(pc_text("", NAME_LIMIT), json!({"pc_text": ""}));
    }

    #[test]
    fn controls_become_visible_escapes() {
        assert_eq!(escape_hidden("a\nb\r\tc\u{0}"), "a\\u{000A}b\\u{000D}\\u{0009}c\\u{0000}");
        assert_eq!(escape_hidden("\u{1B}[31m"), "\\u{001B}[31m");
        assert_eq!(escape_hidden("\u{7F}\u{85}\u{9F}"), "\\u{007F}\\u{0085}\\u{009F}");
    }

    #[test]
    fn direction_controls_become_visible_escapes() {
        for c in ['\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}'] {
            let out = escape_hidden(&format!("x{c}y"));
            assert_eq!(out, format!("x\\u{{{:04X}}}y", c as u32));
        }
        // The classic trick: "invoice\u{202E}fdp.exe" shows as "invoiceexe.pdf".
        assert_eq!(escape_hidden("invoice\u{202E}fdp.exe"), "invoice\\u{202E}fdp.exe");
    }

    #[test]
    fn zero_width_characters_become_visible_escapes() {
        for c in ['\u{200B}', '\u{200C}', '\u{200D}', '\u{200E}', '\u{200F}', '\u{2060}', '\u{FEFF}', '\u{AD}', '\u{2028}', '\u{2029}'] {
            assert!(hidden(c), "{:04X}", c as u32);
            assert!(!escape_hidden(&c.to_string()).contains(c));
        }
    }

    #[test]
    fn visible_neighbours_are_not_escaped() {
        for c in [' ', '~', '\u{A0}', '\u{A1}', '\u{2010}', '\u{2027}', '\u{202F}', '\u{2065}', '\u{2070}', '\u{FEFE}', '\u{FF01}'] {
            assert!(!hidden(c), "{:04X}", c as u32);
        }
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
        // Ten newlines within the limit of ten: all kept, each written as an escape.
        let v = pc_text(&"\n".repeat(10), 10);
        assert_eq!(v.get("truncated"), None);
        assert_eq!(v["pc_text"].as_str().unwrap(), "\\u{000A}".repeat(10));
    }
}
