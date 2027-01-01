//! What programs read stays English (#398, rule 226): the built program with German in its settings file prints no German text
//! with `--dump`, `--dump --json`, `--version`, `--help` and as an MCP server. A failure names the text, never the output, which
//! is about the PC the test runs on.

use serde_json::json;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use tmop::i18n::{Catalog, Lang, TABLE};
use tmop::testenv::TempDir;

/// Runs the program with the settings of `home` and `input` on its standard input; both of its outputs.
fn run(home: &Path, args: &[&str], input: &str) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_TMOP"));
    c.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"] {
        c.env(name, home);
    }
    c.env("TMOP_TASKMGR_PIPE", format!("tmop-language-output-{}", std::process::id()));
    let mut child = c.spawn().expect("run TMOP");
    // A program that does not read its input may have ended already.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{args:?}: {:?}", out.status);
    format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The German texts to look for: those of more than one word, as a single one may be a program's name on this PC.
fn german() -> Vec<String> {
    let c = Catalog::read(Lang::De.file().unwrap(), TABLE, Lang::De.forms());
    let mut out = Vec::new();
    for (i, e) in TABLE.iter().enumerate() {
        for text in c.forms_of(i).unwrap_or_default() {
            // Of a text with arguments the longest piece between them.
            let plain = text.replace('*', "");
            let piece = plain.split('{').map(|p| p.split_once('}').map_or(p, |(_, after)| after).trim()).max_by_key(|p| p.len()).unwrap_or_default();
            if piece.split_whitespace().count() > 1 && !e.english.iter().any(|en| en.contains(piece)) {
                out.push(piece.to_string());
            }
        }
    }
    assert!(out.len() > 80, "{}", out.len());
    out
}

#[test]
fn what_programs_read_is_english_with_german_settings() {
    let home = TempDir::new("language-output");
    // Where each system keeps the settings, below the folders given to the program.
    for dir in ["TMOP", "tmop", "Library/Application Support/TMOP"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
        std::fs::write(home.join(dir).join("settings.json"), r#"{"version":1,"appearance":{"language":"de"}}"#).unwrap();
    }
    let ask = |id: i32, method: &str, params: serde_json::Value| format!("{}\n", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    let client = [
        ask(1, "initialize", json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "fake", "version": "0"}})),
        format!("{}\n", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})),
        ask(2, "tools/list", json!({})),
        ask(3, "tools/call", json!({"name": "get_snapshot", "arguments": {}})),
        // What was found and why a source was not read, as it is on this PC.
        ask(4, "tools/call", json!({"name": "list_findings", "arguments": {}})),
    ]
    .concat();
    let outputs = [
        ("--dump", run(&home, &["--dump"], "")),
        ("--dump --json", run(&home, &["--dump", "--json", "--json-level=numbers"], "")),
        ("--version", run(&home, &["--version"], "")),
        ("--help", run(&home, &["--help"], "")),
        ("--mcp", run(&home, &["--mcp", "--privacy", "numbers"], &client)),
    ];
    let german = german();
    for (what, text) in &outputs {
        assert!(!text.trim().is_empty(), "{what} said nothing");
        let found: Vec<&String> = german.iter().filter(|g| text.contains(g.as_str())).collect();
        assert!(found.is_empty(), "{what}: {found:?}");
    }
    assert!(outputs[1].1.contains("\"headline\"") && outputs[4].1.contains("get_snapshot"), "the documents are there");
}
