//! `TMOP --dump --json` (#340): the built program prints one JSON document, at every level, and
//! refuses an unknown level. Runs on every CI system, as the other tests of the built program.

use std::process::{Command, Stdio};

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_TMOP")).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).output().expect("run TMOP")
}

fn parsed(args: &[&str]) -> serde_json::Value {
    let out = run(args);
    assert!(out.status.success(), "exit status {:?}, stderr: {}", out.status, String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(&out.stdout)))
}

#[test]
fn dump_json_prints_one_versioned_document_at_the_default_level() {
    let d = parsed(&["--dump", "--json"]);
    assert_eq!(d["version"], 1);
    assert_eq!(d["privacy"], "names");
    for section in ["system", "cpu", "memory", "disks", "gpu", "network", "health", "processes"] {
        assert!(d[section].is_object(), "no {section}");
    }
    // No process of the document is a plain number where a reading may be missing.
    assert!(d["cpu"]["usage_pct"]["reading"].is_string());
}

#[test]
fn every_level_parses_and_numbers_names_no_process() {
    for level in ["numbers", "names", "paths"] {
        let d = parsed(&["--dump", "--json", &format!("--json-level={level}")]);
        assert_eq!(d["privacy"], level);
    }
    let d = parsed(&["--dump", "--json", "--json-level", "numbers"]);
    let first = &d["processes"]["top_by_memory"]["value"][0];
    assert_eq!(first["name"]["reading"], "withheld");
}

#[test]
fn a_repeated_level_is_an_error() {
    let out = run(&["--dump", "--json-level=names", "--json-level=numbers"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("more than once"));
}

#[test]
fn an_unknown_level_is_an_error() {
    let out = run(&["--dump", "--json", "--json-level=everything"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("everything") && err.contains("numbers, names or paths"), "{err}");
}
