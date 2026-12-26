//! `TMOP --mcp` (#341): the built program as an MCP client starts it, with pipes and with data
//! folders of its own. Nothing the real PC gave is printed, also when a test fails.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use tmop::history::{day_of, file_name, format, Row, TopCpu};
use tmop::testenv::TempDir;

/// Limit on waiting for an answer: the Event Log read alone may take two minutes.
const LIMIT: Duration = Duration::from_secs(300);
/// 2025-12-25 10:00:00 UTC, a made-up time.
const T0: i64 = 1_766_620_800 + 36_000;

/// The program, kept away from the user's data and from a running TMOP.
fn command(home: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_TMOP"));
    c.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for name in ["LOCALAPPDATA", "APPDATA", "HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"] {
        c.env(name, home);
    }
    c.env("TMOP_TASKMGR_PIPE", format!("tmop-mcp-test-{}", std::process::id()));
    c
}

/// Where the program looks for its history below `home`.
fn history_dir(home: &Path) -> PathBuf {
    let data = if cfg!(windows) {
        home.join("TMOP")
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support/TMOP")
    } else {
        home.join("tmop")
    };
    data.join("history")
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
        if e.path().is_dir() {
            files(&e.path(), out);
        } else {
            out.push(e.path());
        }
    }
}

/// The running program; ended when a test fails.
struct Server {
    child: Child,
    lines: Receiver<String>,
}

impl Server {
    fn start(home: &Path, args: &[&str]) -> Server {
        let mut child = command(home, args).stderr(Stdio::null()).spawn().expect("start TMOP --mcp");
        let out = BufReader::new(child.stdout.take().unwrap());
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || out.lines().map_while(Result::ok).try_for_each(|l| tx.send(l)));
        Server { child, lines }
    }
    fn send(&mut self, v: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{v}").unwrap();
    }
    /// The next line, which must be a JSON-RPC reply: nothing else belongs on standard output.
    fn reply(&mut self) -> Value {
        let line = self.lines.recv_timeout(LIMIT).expect("no answer");
        let v: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("a line that is not JSON on standard output ({e})"));
        assert_eq!(v["jsonrpc"], "2.0", "a line that is not JSON-RPC on standard output");
        v
    }
    fn call(&mut self, id: i64, name: &str, arguments: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}}));
        let r = self.reply();
        assert_eq!(r["id"], id);
        r["result"].clone()
    }
    fn hello(&mut self) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "fake", "version": "0"}}}));
        let r = self.reply();
        self.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        r
    }
    /// Closes the input and waits for the end: the exit code, with nothing more written.
    fn end(mut self) -> Option<i32> {
        drop(self.child.stdin.take());
        let began = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(self.lines.recv_timeout(LIMIT).is_err(), "more on standard output after the end");
                return status.code();
            }
            assert!(began.elapsed() < LIMIT, "the program did not end with its input");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_client_calls_every_tool_of_the_built_program() {
    let home = TempDir::new("mcp-home");
    let dir = history_dir(&home);
    std::fs::create_dir_all(&dir).unwrap();
    let row = Row { start: T0, span_secs: 60, samples: 60, cpu_avg_pct: Some(12.3), top_cpu: Some(TopCpu { name: "in\u{202E}voice.exe".into(), avg_pct: 9.5 }), ..Default::default() };
    std::fs::write(dir.join(file_name(day_of(T0))), format!("{}\n{}", format::HEADER, format::encode(&row))).unwrap();
    let mut before = Vec::new();
    files(&home, &mut before);

    let mut s = Server::start(&home, &["--mcp"]);
    let hello = s.hello();
    assert!(hello["result"]["instructions"].as_str().unwrap().contains("Privacy level in force: names"));
    s.send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let tools: Vec<String> = s.reply()["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(tools, tmop::tools::NAMES);

    let range = json!({"from": "2025-12-25T09:00:00Z", "to": "2025-12-25T11:00:00Z"});
    let h = s.call(3, "get_history", range);
    assert_eq!(h["structuredContent"]["source"]["state"], "rows");
    assert_eq!(h["structuredContent"]["rows"]["value"][0]["top_cpu"]["name"]["value"]["pc_text"], r"in\u{202E}voice.exe");
    let b = s.call(4, "get_busiest_processes", json!({"time": "2025-12-25T10:00:00Z"}));
    assert_eq!(b["structuredContent"]["by_cpu"]["total"], 1);
    let snapshot = s.call(5, "get_snapshot", json!({}));
    assert_eq!((&snapshot["isError"], &snapshot["structuredContent"]["snapshot"]["version"]), (&json!(false), &json!(1)));
    let findings = s.call(6, "list_findings", json!({}));
    assert_eq!(findings["isError"], false);
    assert!(!findings["structuredContent"]["sources"].as_array().unwrap().is_empty());
    assert_eq!(s.end(), Some(0));

    let mut after = Vec::new();
    files(&home, &mut after);
    before.sort();
    after.sort();
    assert!(before == after, "the program wrote or removed a file in its data folder");
}

#[test]
fn numbers_names_nothing_and_a_missing_history_says_so() {
    let home = TempDir::new("mcp-home");
    let mut s = Server::start(&home, &["--mcp", "--privacy=numbers"]);
    s.hello();
    let snapshot = s.call(2, "get_snapshot", json!({}))["structuredContent"].to_string();
    assert!(!snapshot.contains("pc_text"), "text of the PC at numbers");
    let h = s.call(3, "get_history", json!({}));
    assert_eq!(h["structuredContent"]["privacy"], "numbers");
    assert_eq!(h["structuredContent"]["source"]["state"], "no history yet");
    assert_eq!(s.end(), Some(0));
}

fn refused(args: &[&str]) -> Output {
    let home = TempDir::new("mcp-home");
    let out = command(&home, args).stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{args:?}");
    assert!(out.stdout.is_empty(), "{args:?}: words on standard output");
    out
}

#[test]
fn arguments_that_do_not_fit_end_with_two_and_a_line() {
    for (args, want) in [
        (&["--mcp", "--privacy=everything"][..], "numbers, names or paths"),
        (&["--mcp", "--page=docker"], "cannot be combined with '--page=docker'"),
        (&["--mcp", "--popout"], "cannot be combined with '--popout'"),
        (&["--mcp", "--exit"], "cannot be combined with '--exit'"),
        (&["--privacy=paths"], "belongs to --mcp"),
    ] {
        let err = String::from_utf8(refused(args).stderr).unwrap();
        assert!(err.contains(want) && err.lines().count() == 1, "{args:?}: {err}");
    }
}
