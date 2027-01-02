//! `TMOP --mcp` (#341): the built program as an MCP client starts it, with pipes and with data
//! folders of its own. Nothing the real PC gave is printed, also when a test fails.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime};
use tmop::history::{day_of, file_name, format, store, Row, TopCpu};
use tmop::pro::candidates::saved::{self, Saved, Scan};
use tmop::pro::candidates::{Candidate, Group, GroupKind, GroupState, Level};
use tmop::testenv::{self, TempDir};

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

/// Every file below `dir` with its size and the time it was written.
fn files(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
        let m = e.metadata().unwrap();
        if m.is_dir() {
            out.extend(files(&e.path()));
        } else {
            out.push((e.path(), m.len(), m.modified().unwrap()));
        }
    }
    out.sort();
    out
}

/// Whether the program can say who this PC is; without that it refuses to show names (rule 114), and
/// a test that needs them has nothing to look at.
fn shows_names() -> bool {
    let home = TempDir::new("mcp-home");
    let out = command(&home, &["--mcp"]).stdin(Stdio::null()).output().unwrap();
    if out.status.code() == Some(1) && String::from_utf8_lossy(&out.stderr).contains("could not be read") {
        testenv::skipped(testenv::IDENTITY, "the user name or the computer name of this machine cannot be read, so TMOP --mcp shows no names here");
        return false;
    }
    assert_eq!(out.status.code(), Some(0));
    testenv::ran(testenv::IDENTITY);
    true
}

/// Writes one made-up row into the history below `home`.
fn seed(home: &Path) {
    let dir = history_dir(home);
    std::fs::create_dir_all(&dir).unwrap();
    let row = Row { start: T0, span_secs: 60, samples: 60, cpu_avg_pct: Some(12.3), top_cpu: Some(TopCpu { name: "in\u{202E}voice.exe".into(), avg_pct: 9.5 }), ..Default::default() };
    std::fs::write(dir.join(file_name(day_of(T0))), format!("{}\n{}", format::HEADER, format::encode(&row))).unwrap();
}

/// The file the app writes about a scan, below `home`.
fn candidates_file(home: &Path) -> PathBuf {
    history_dir(home).parent().unwrap().join(saved::FILE_NAME)
}

/// The settings file with the switch of the list.
fn switch_list(home: &Path, on: bool) {
    let path = if cfg!(target_os = "linux") { home.join("tmop/settings.json") } else { candidates_file(home).with_file_name("settings.json") };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("{{\"version\":1,\"candidates\":{{\"keepList\":{on}}}}}")).unwrap();
}

/// Writes that file with two made-up large files, of which the smaller is on the disk, and switches it on.
fn seed_candidates(home: &Path) {
    let root = home.join("someplace");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("wexlerfilm.mkv"), "").unwrap();
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(T0 as u64);
    let film = |name: &str, size| Candidate { path: root.join(name), size, is_dir: false, level: Level::YourDecision, reason: "Not changed for 2 years".into(), files: 1, newest: Some(at), node: None, file: None, warned: false, kept: None };
    let group = Group { items: vec![film("gone.mkv", 9000), film("wexlerfilm.mkv", 5000)], bytes: 14000, ..Group::new(GroupKind::LargeUntouched, GroupState::Ready) };
    let scan = Scan { gen: 1, finished: at, root, folders_not_read: 2 };
    saved::write(&candidates_file(home), Saved::new(&scan, &[group], None)).unwrap();
    switch_list(home, true);
}

/// The range of [`seed`].
fn seeded_range() -> Value {
    json!({"from": "2025-12-25T09:00:00Z", "to": "2025-12-25T11:00:00Z"})
}

/// The running program; ended when a test fails.
struct Server {
    child: Child,
    lines: Receiver<String>,
}

impl Server {
    fn start(home: &Path, args: &[&str]) -> Server {
        Server::of(command(home, args))
    }
    fn of(mut command: Command) -> Server {
        let mut child = command.stderr(Stdio::null()).spawn().expect("start TMOP --mcp");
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
    if !shows_names() {
        return;
    }
    let home = TempDir::new("mcp-home");
    seed(&home);
    seed_candidates(&home);
    let before = files(&home);

    let mut s = Server::start(&home, &["--mcp"]);
    let hello = s.hello();
    assert!(hello["result"]["instructions"].as_str().unwrap().contains("Privacy level in force: names"));
    s.send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let tools: Vec<String> = s.reply()["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(tools, tmop::tools::NAMES);

    let h = s.call(3, "get_history", seeded_range());
    assert_eq!(h["structuredContent"]["privacy"], "names", "the level without --privacy");
    assert_eq!(h["structuredContent"]["source"]["recording"], "on");
    assert_eq!(h["structuredContent"]["source"]["state"], "rows");
    assert_eq!(h["structuredContent"]["rows"]["value"][0]["top_cpu"]["name"]["value"]["pc_text"], r"in\u{202E}voice.exe");
    let b = s.call(4, "get_busiest_processes", json!({"time": "2025-12-25T10:00:00Z"}));
    assert_eq!(b["structuredContent"]["by_cpu"]["total"], 1);
    let snapshot = s.call(5, "get_snapshot", json!({}));
    assert_eq!((&snapshot["isError"], &snapshot["structuredContent"]["snapshot"]["version"]), (&json!(false), &json!(1)));
    let findings = s.call(6, "list_findings", json!({}));
    assert_eq!(findings["isError"], false);
    let sources = findings["structuredContent"]["sources"].as_array().unwrap();
    // Every source of the Findings page, in its order: one that has nothing to say here says so.
    let ids: Vec<&str> = sources.iter().map(|s| s["id"].as_str().unwrap()).collect();
    if cfg!(target_os = "linux") {
        assert_eq!(ids, ["systemd-journal", "drive-health"]);
        assert!(["read", "read in part", "not readable", "not available on this system"].contains(&sources[0]["state"].as_str().unwrap()), "{}", sources[0]["state"]);
    } else if cfg!(target_os = "macos") {
        assert_eq!(ids, ["macos-crash-reports", "macos-log", "drive-health", "macos-thermal-state"]);
    } else {
        assert_eq!(ids, ["windows-event-log/system", "windows-event-log/application", "windows-devices", "cpu-limit", "drive-health"]);
        assert_eq!(sources[3]["state"], "not readable");
        assert!(sources[3]["reason"]["value"].as_str().unwrap().starts_with("only an open TMOP window watches the CPU's clock"));
    }
    let c = s.call(7, "get_cleanup_candidates", json!({}))["structuredContent"].clone();
    assert_eq!((&c["state"], &c["scan"]["finished_utc"], &c["total_worked_out"]["value"]), (&json!("a scan"), &json!("2025-12-25T10:00:00Z"), &json!(2)));
    assert_eq!((&c["shown"], &c["left_out_gone"]["value"], &c["not_checked"]), (&json!(1), &json!(1), &json!(0)), "one of them is not there");
    let film = &c["candidates"]["value"][0];
    assert_eq!((&film["size_bytes"], &film["still_there_checked"]), (&json!(5000), &json!(true)));
    assert_eq!((&film["safety"], &film["name"]["reading"], &film["extension"]["value"]), (&json!("your_decision"), &json!("withheld"), &json!("mkv")));
    let d = s.call(8, "get_drives_and_devices", json!({}));
    assert!(d["isError"] == false, "get_drives_and_devices failed");
    for part in ["drives", "devices"] {
        let part = &d["structuredContent"][part];
        // Read or not: the state says which, and a list that was not read is none.
        let list = part.get("list").or(part.get("with_a_problem")).unwrap();
        assert!(part["state"].is_string() && list["value"].is_array() == part["total"]["value"].is_u64());
        assert!(cfg!(windows) || part["state"] == "not available on this system");
    }
    // The lists: read or not, the state says which, and no value is printed.
    let lists = [("list_processes", "processes"), ("list_services", "services"), ("list_drivers", "drivers"), ("list_startup_apps", "startup_apps"), ("list_installed_apps", "installed_apps"), ("list_connections", "connections"), ("get_power_settings", "settings")];
    for (id, (name, list)) in (9..).zip(lists) {
        let r = s.call(id, name, json!({}));
        assert!(r["isError"] == false, "{name} failed");
        let c = &r["structuredContent"];
        assert!(c["state"] == "read" || (c["state"] == "not readable" && c[list]["value"].is_null() && c["reason"].is_object()), "{name}: a state that does not fit its list");
        assert!(name != "list_processes" || c["shown"].as_u64() > Some(0), "no process");
        assert!(!cfg!(windows) || c["state"] == "read", "{name} could not be read");
    }
    assert_eq!(s.end(), Some(0));

    assert!(before == files(&home), "the program wrote, changed or removed a file in its data folder");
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
    let c = s.call(4, "get_cleanup_candidates", json!({}));
    assert_eq!((&c["structuredContent"]["state"], &c["structuredContent"]["candidates"]["value"]), (&json!("switched off"), &Value::Null));
    let d = s.call(5, "get_drives_and_devices", json!({}))["structuredContent"].to_string();
    assert!(!d.contains("pc_text"), "text of the PC at numbers");
    assert_eq!(s.end(), Some(0));
}

/// The file of the last scan as the program finds it: damaged or of a newer TMOP is not "no scan".
#[test]
fn a_candidates_file_that_cannot_be_read_says_so() {
    let home = TempDir::new("mcp-home");
    seed_candidates(&home);
    let file = candidates_file(&home);
    let good = std::fs::read_to_string(&file).unwrap();
    let mut s = Server::start(&home, &["--mcp", "--privacy=numbers"]);
    s.hello();
    let newer = good.replacen("\"version\":1", "\"version\":2", 1);
    for (id, (text, state, why)) in (2..).zip([(good.as_str(), "a scan", "from the last scan"), (&good[..good.len() / 2], "not readable", "it is damaged"), (&newer, "not readable", "a newer version of TMOP wrote it")]) {
        std::fs::write(&file, text).unwrap();
        let c = s.call(id, "get_cleanup_candidates", json!({}))["structuredContent"].clone();
        assert_eq!(c["state"], state);
        assert!(c["explanation"].as_str().unwrap().contains(why), "{}", c["explanation"]);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text, "the file was changed");
    }
    // Switched off it says nothing of the file, also while that is there; without a file no scan.
    let mut state = |id| s.call(id, "get_cleanup_candidates", json!({}))["structuredContent"]["state"].clone();
    std::fs::write(&file, &good).unwrap();
    switch_list(&home, false);
    assert_eq!(state(8), "switched off");
    switch_list(&home, true);
    assert_eq!(state(9), "a scan");
    std::fs::remove_file(&file).unwrap();
    assert_eq!(state(10), "no scan");
    assert_eq!(s.end(), Some(0));
}

/// The level of the command line is the one the instructions name and the tools answer at.
#[test]
fn each_level_is_the_one_in_force() {
    if !shows_names() {
        return;
    }
    let home = TempDir::new("mcp-home");
    seed(&home);
    for level in ["numbers", "names", "paths"] {
        let mut s = Server::start(&home, &["--mcp", &format!("--privacy={level}")]);
        assert!(s.hello()["result"]["instructions"].as_str().unwrap().contains(&format!("Privacy level in force: {level} (")));
        let h = s.call(2, "get_history", seeded_range())["structuredContent"].clone();
        assert_eq!(h["privacy"], level);
        assert_eq!(h["rows"]["value"][0]["top_cpu"]["name"]["reading"], if level == "numbers" { "withheld" } else { "measured" });
        let snapshot = s.call(3, "get_snapshot", json!({}))["structuredContent"].clone();
        assert_eq!((&snapshot["privacy"], &snapshot["snapshot"]["privacy"]), (&json!(level), &json!(level)));
        assert_eq!(s.end(), Some(0));
    }
}

/// Whether the history is recorded is read from the off marker and the settings as TMOP reads them.
#[test]
fn the_off_marker_and_damaged_settings_are_said() {
    let recording = |prepare: &dyn Fn(&Path)| {
        let home = TempDir::new("mcp-home");
        seed(&home);
        prepare(&history_dir(&home));
        let before = files(&home);
        let mut s = Server::start(&home, &["--mcp", "--privacy=numbers"]);
        s.hello();
        let h = s.call(2, "get_history", seeded_range())["structuredContent"]["source"].clone();
        assert_eq!(s.end(), Some(0));
        assert!(before == files(&home), "a file was written, changed or removed");
        assert_eq!(h["state"], "rows");
        (h["recording"].as_str().unwrap().to_string(), h["keep_days"].clone())
    };
    let settings = |text: &'static str| move |history: &Path| std::fs::write(history.parent().unwrap().join("settings.json"), text).unwrap();
    let days = |n: u32| json!({"reading": "measured", "value": n});
    let unknown = json!({"reading": "not readable", "value": null});
    assert_eq!(recording(&|_| ()), ("on".into(), days(14)));
    assert_eq!(recording(&|d| std::fs::write(d.join(store::OFF_MARKER), "").unwrap()), ("off".into(), days(14)));
    // A folder of that name is not the marker, for TMOP neither.
    assert_eq!(recording(&|d| std::fs::create_dir(d.join(store::OFF_MARKER)).unwrap()), ("on".into(), days(14)));
    assert_eq!(recording(&settings("{\"version\": 1, \"history\": {\"enabled\": false, \"keepDays\": 30}}")), ("off".into(), days(30)));
    assert_eq!(recording(&settings("{\"version\": 1, \"history\": ")), ("not readable".into(), unknown.clone()));
    assert_eq!(recording(&settings("{\"version\": 99}")), ("not readable".into(), unknown));
}

/// The client closed the output and keeps the input open: after an answer that cannot be written the
/// program ends, 12 seconds later at most (and some for a busy machine).
#[test]
fn the_program_ends_after_an_answer_nobody_reads() {
    let home = TempDir::new("mcp-home");
    let mut child = command(&home, &["--mcp", "--privacy=numbers"]).stderr(Stdio::null()).spawn().unwrap();
    drop(child.stdout.take());
    let mut input = child.stdin.take().unwrap();
    // Takes a second, so the program waits for more input when the answer fails; were it still between
    // two lines then, it would end by itself at once.
    let meta = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}});
    writeln!(input, "{}", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "get_snapshot", "arguments": {}, "_meta": meta}})).unwrap();
    let began = Instant::now();
    let mut server = Server { child, lines: mpsc::channel().1 };
    let status = loop {
        if let Some(status) = server.child.try_wait().unwrap() {
            break status;
        }
        assert!(began.elapsed() < Duration::from_secs(60), "the program goes on with nobody to answer");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.code(), Some(0));
    assert!(began.elapsed() > Duration::from_secs(5), "it ended by itself: this did not test the end after the grace time");
    drop(input);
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

/// The environment another process of this user has now. 64-bit Windows only, by the layout of its process
/// parameters (the same on x86_64 and ARM64).
#[cfg(all(windows, target_pointer_width = "64"))]
fn environment_of(child: &Child) -> Vec<String> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(process: *mut c_void, class: u32, out: *mut c_void, size: u32, needed: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn ReadProcessMemory(process: *mut c_void, at: *const c_void, out: *mut c_void, size: usize, read: *mut usize) -> i32;
    }
    let process = child.as_raw_handle();
    let read = |at: usize, size: usize| {
        let (mut out, mut got) = (vec![0u8; size], 0);
        // SAFETY: `out` has room for `size` bytes, and the handle of our own child is open. An address that is
        // not there is an error.
        let ok = unsafe { ReadProcessMemory(process, at as *const c_void, out.as_mut_ptr().cast(), size, &mut got) };
        assert!(ok != 0 && got == size, "the memory of the child cannot be read");
        out
    };
    let number = |at: usize| usize::from_le_bytes(read(at, 8).try_into().unwrap());
    // PROCESS_BASIC_INFORMATION; the second field is the address of the PEB.
    let mut basic = [0usize; 6];
    // SAFETY: `basic` has the size that is given.
    let status = unsafe { NtQueryInformationProcess(process, 0, basic.as_mut_ptr().cast(), 48, std::ptr::null_mut()) };
    assert_eq!(status, 0);
    // PEB.ProcessParameters, and in it Environment and EnvironmentSize.
    let parameters = number(basic[1] + 0x20);
    let block = read(number(parameters + 0x80), number(parameters + 0x3F0));
    let units: Vec<u16> = block.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    units.split(|u| *u == 0).take_while(|v| !v.is_empty()).map(String::from_utf16_lossy).collect()
}

/// Rule 187, seen from outside: the built program has taken the assistant's key out of its environment, so no
/// program it starts can inherit it.
#[cfg(all(windows, target_pointer_width = "64"))]
#[test]
fn the_built_program_does_not_keep_the_key_in_its_environment() {
    let home = TempDir::new("mcp-key");
    let mut c = command(&home, &["--mcp", "--privacy=numbers"]);
    c.env("TMOP_ASSISTANT_KEY", "made-up-key").env("TMOP_TEST_OTHER", "made-up-other");
    let mut s = Server::of(c);
    // After its answer the start is over.
    s.hello();
    let environment = environment_of(&s.child);
    assert!(environment.iter().any(|v| v == "TMOP_TEST_OTHER=made-up-other"), "the environment was not read");
    assert!(!environment.iter().any(|v| v.to_ascii_uppercase().starts_with("TMOP_ASSISTANT_KEY=") || v.contains("made-up-key")), "the key is still there");
    assert_eq!(s.end(), Some(0));
}
