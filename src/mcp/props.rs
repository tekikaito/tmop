//! Property tests of rules 83 and 85. Same settings as [`crate::metrics::props`]: a fixed seed
//! and 256 cases unless `PROPTEST_RNG_SEED` / `PROPTEST_CASES` say otherwise; a failure writes its
//! seed to `proptest-regressions/mcp/props.txt`.
//!
//! - Any string put into `pc_text` (newlines, quotes, backslashes, direction controls, zero-width
//!   and tag characters, 10,000 characters) comes out as one line that parses back to the same
//!   object, holds no raw newline, CR or hidden character, and is cut at the limit with
//!   `"truncated": true`.
//! - Any line of bytes given to [`super::serve`] gives valid JSON-RPC on its output (one reply or
//!   none) and a clean return, never a panic.

use super::pctext::{escape_hidden, hidden, pc_text, NAME_LIMIT, TEXT_LIMIT};
use super::*;
use crate::metrics::props::config;
use proptest::prelude::*;
use std::io::Cursor;

const CASES: u32 = 256;

/// Characters that lean on the awkward ones: controls, the direction and zero-width characters,
/// quotes and backslashes, surrogate-pair characters, and plain text.
fn awkward_char() -> impl Strategy<Value = char> {
    prop_oneof![
        3 => any::<char>(),
        2 => prop::sample::select(vec![
            '\n', '\r', '\t', '\0', '\u{1B}', '\u{7F}', '\u{85}', '"', '\\', '/', '\u{202A}', '\u{202B}', '\u{202C}',
            '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{200B}', '\u{200D}', '\u{FEFF}',
            '\u{2028}', '\u{2029}', '\u{AD}', '𝄞', '🙂', 'é', '\u{E0041}', '\u{E007F}', '\u{FE0F}', '\u{3164}',
            '\u{E000}', '\u{10FFFF}',
        ]),
        2 => prop::char::range('a', 'z'),
    ]
}

fn awkward_text() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => prop::collection::vec(awkward_char(), 0..400).prop_map(|v| v.into_iter().collect()),
        1 => prop::collection::vec(awkward_char(), 9_990..10_010).prop_map(|v| v.into_iter().collect()),
    ]
}

proptest! {
    #![proptest_config(config(CASES))]

    #[test]
    fn pc_text_is_one_clean_line(text in awkward_text(), limit in prop::sample::select(vec![0, 1, NAME_LIMIT, TEXT_LIMIT, 20_000])) {
        let v = pc_text(&text, limit);
        let line = serde_json::to_string(&serde_json::json!({"result": {"value": v}})).unwrap();
        prop_assert!(!line.contains('\n') && !line.contains('\r'));
        let back: Value = serde_json::from_str(&line).unwrap();
        prop_assert_eq!(&back["result"]["value"], &v);
        let shown = v["pc_text"].as_str().unwrap();
        prop_assert!(!shown.chars().any(hidden), "a hidden character is left in {:?}", shown);
        let raw_hidden = line.chars().any(hidden);
        prop_assert!(!raw_hidden, "a hidden character in the line {:?}", line);
        let count = text.chars().count();
        prop_assert_eq!(v.get("truncated").is_some(), count > limit);
        let kept: String = text.chars().take(limit).collect();
        prop_assert_eq!(shown, escape_hidden(&kept));
    }

    #[test]
    fn any_line_gives_valid_json_rpc(bytes in prop_oneof![
        prop::collection::vec(any::<u8>(), 0..200),
        // Near-JSON: a request with random bytes spliced into it.
        (prop::collection::vec(any::<u8>(), 0..20), 0usize..60).prop_map(|(junk, at)| {
            let mut v = br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"echo","arguments":{"text":"a"}}}"#.to_vec();
            let at = at.min(v.len());
            v.splice(at..at, junk);
            v
        }),
    ]) {
        let mut input = bytes.clone();
        input.push(b'\n');
        let out = super::tests::with_limit(move || {
            let mut out = Vec::new();
            serve(Cursor::new(input), &mut out, &Fixed, &ServeOptions::new("p", "0")).unwrap();
            out
        });
        let text = std::str::from_utf8(&out).unwrap();
        // Pieces between newlines in the input can be several messages; each output line stands alone.
        prop_assert!(text.is_empty() || text.ends_with('\n'));
        for line in text.lines() {
            let v: Value = serde_json::from_str(line).unwrap();
            prop_assert_eq!(&v["jsonrpc"], &serde_json::json!("2.0"));
            prop_assert!(v.get("result").is_some() != v.get("error").is_some());
        }
        prop_assert!(text.lines().count() <= bytes.split(|&b| b == b'\n').count());
    }
}

/// One harmless tool, `echo`.
struct Fixed;

impl ToolRegistry for Fixed {
    fn tools(&self) -> Vec<ToolInfo> {
        vec![ToolInfo {
            name: "echo".into(),
            title: None,
            description: "echo".into(),
            input_schema: serde_json::json!({"type": "object"}),
            output_schema: None,
            annotations: ToolAnnotations::read_only(),
        }]
    }
    fn call(&self, _: &str, arguments: &Map<String, Value>, _: &Cancel) -> Result<Map<String, Value>, ToolError> {
        Ok(arguments.clone())
    }
}
