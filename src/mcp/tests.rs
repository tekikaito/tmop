//! A fake client drives [`serve`] over in-memory pipes with a fake registry (rules 83, 84, 86).
//!
//! Every run checks the framing on its whole output: each line is one JSON-RPC 2.0 response with
//! a valid id or none, and the output ends with a newline. A run that does not return
//! within a generous limit fails as hung instead of blocking the test run.

use super::pctext::{pc_text, NAME_LIMIT};
use super::protocol::*;
use super::*;
use serde_json::json;
use std::io::{Cursor, Read};
use std::sync::mpsc::{Receiver, Sender};

/// Limit on waiting for something that must happen (it fails only when it never does).
const LIMIT: Duration = Duration::from_secs(20);

/// The fake tools: `echo`, `add`, `pc`, `boom` (panics), `wait` (runs until cancelled or
/// released), `fail` (an error about PC text), `raw` (hidden characters outside `pc_text`).
#[derive(Default)]
struct Fake {
    /// Told when `wait` has started.
    started: Mutex<Option<Sender<()>>>,
    /// Ends `wait` with a result.
    release: AtomicBool,
    /// The tools called, in order.
    calls: Mutex<Vec<String>>,
}

impl Fake {
    /// A fake whose `wait` reports its start on the returned channel.
    fn watched() -> (Arc<Fake>, Receiver<()>) {
        let (tx, rx) = mpsc::channel();
        let fake = Fake { started: Mutex::new(Some(tx)), ..Fake::default() };
        (Arc::new(fake), rx)
    }
}

fn schema(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

impl ToolRegistry for Fake {
    fn tools(&self) -> Vec<ToolInfo> {
        let tool = |name: &str, input_schema: Value| ToolInfo {
            name: name.into(),
            title: None,
            description: format!("The fake {name} tool."),
            input_schema,
            output_schema: None,
            annotations: ToolAnnotations::read_only(),
        };
        let mut echo = tool("echo", schema(json!({"text": {"type": "string"}}), &["text"]));
        echo.title = Some("Echo".into());
        echo.output_schema = Some(schema(json!({"text": {"type": "string"}}), &["text"]));
        let mut boom = tool("boom", schema(json!({}), &[]));
        boom.annotations = ToolAnnotations::default();
        vec![
            echo,
            tool("add", schema(json!({"a": {"type": "integer", "minimum": i64::MIN, "maximum": i64::MAX}, "b": {"type": "integer", "minimum": i64::MIN, "maximum": i64::MAX}}), &["a", "b"])),
            tool("pc", schema(json!({"text": {"type": "string"}}), &["text"])),
            boom,
            tool("wait", schema(json!({}), &[])),
            tool("fail", schema(json!({"text": {"type": "string"}}), &["text"])),
            tool("raw", schema(json!({"text": {"type": "string"}}), &["text"])),
        ]
    }

    fn call(&self, name: &str, args: &Map<String, Value>, cancel: &Cancel) -> Result<Map<String, Value>, ToolError> {
        self.calls.lock().unwrap().push(name.to_owned());
        // The server checked the arguments against the schema; these unwraps would catch a gap.
        let text = || Ok::<_, ToolError>(args["text"].as_str().expect("checked by the schema"));
        let int = |k: &str| Ok::<_, ToolError>(args[k].as_i64().expect("checked by the schema"));
        let obj = |v: Value| match v {
            Value::Object(m) => m,
            _ => unreachable!(),
        };
        match name {
            "echo" => Ok(obj(json!({"text": text()?}))),
            "add" => {
                let sum = int("a")?.checked_add(int("b")?).ok_or_else(|| ToolError::new("the sum is out of range"))?;
                Ok(obj(json!({"sum": sum})))
            }
            "pc" => Ok(obj(json!({"value": pc_text(text()?, NAME_LIMIT)}))),
            "fail" => Err(ToolError::about("Cannot open the file\u{202E}", text()?)),
            "raw" => Ok(obj(json!({"name": text()?}))),
            "boom" => panic!("the fake tool failed"),
            "wait" => {
                if let Some(tx) = self.started.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                loop {
                    if cancel.is_cancelled() {
                        return Err(ToolError::new("cancelled"));
                    }
                    if self.release.load(Ordering::SeqCst) {
                        return Ok(obj(json!({"released": true})));
                    }
                    thread::sleep(Duration::from_millis(1));
                }
            }
            other => panic!("the server called an unknown tool {other}"),
        }
    }
}

fn opts() -> ServeOptions {
    ServeOptions::new("fake-server", "1.2.3")
}

fn meta() -> Value {
    json!({META_PROTOCOL_VERSION: MODERN_VERSION, META_CLIENT_CAPABILITIES: {}, "io.modelcontextprotocol/clientInfo": {"name": "fake", "version": "0"}})
}

fn line(v: Value) -> String {
    format!("{v}\n")
}

fn request(id: Value, method: &str, params: Value) -> String {
    line(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
}

fn modern(id: i64, method: &str, mut params: Value) -> String {
    params["_meta"] = meta();
    request(json!(id), method, params)
}

fn initialize(version: &str) -> String {
    request(json!(0), "initialize", json!({"protocolVersion": version, "capabilities": {}, "clientInfo": {"name": "fake", "version": "0"}}))
}

const INITIALIZED: &str = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n";

/// Checks rule 83 on a whole output and returns its messages.
fn messages(out: &[u8]) -> Vec<Value> {
    if out.is_empty() {
        return vec![];
    }
    assert_eq!(out.last(), Some(&b'\n'), "the output ends with a newline");
    let text = std::str::from_utf8(out).expect("UTF-8 output");
    text.lines()
        .map(|l| {
            assert!(!l.contains('\r'), "no raw CR in {l}");
            let v: Value = serde_json::from_str(l).unwrap_or_else(|e| panic!("not JSON ({e}): {l}"));
            assert_eq!(v["jsonrpc"], json!("2.0"), "{l}");
            assert!(v.get("method").is_none(), "the server sends no request or notification: {l}");
            assert!(v.get("result").is_some() != v.get("error").is_some(), "a result or an error: {l}");
            if let Some(id) = v.get("id") {
                assert!(id_key(id).is_some(), "a valid id: {l}");
            }
            if let Some(e) = v.get("error") {
                assert!(e["code"].is_i64() && e["message"].is_string(), "{l}");
            }
            v
        })
        .collect()
}

/// Runs `f` on its own thread; fails when it does not return within [`LIMIT`] instead of
/// hanging the test run.
pub(super) fn with_limit<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(LIMIT).expect("serve did not return")
}

/// Runs [`serve`] on `input` with `options`; fails when it does not return.
fn run_with(input: impl Into<Vec<u8>>, options: ServeOptions) -> (io::Result<()>, Vec<Value>) {
    let input = input.into();
    let (r, out) = with_limit(move || {
        let mut out = Vec::new();
        let r = serve(Cursor::new(input), &mut out, &Fake::default(), &options);
        (r, out)
    });
    (r, messages(&out))
}

fn run(input: impl Into<Vec<u8>>) -> Vec<Value> {
    let (r, out) = run_with(input, opts());
    r.expect("serve ended with an error");
    out
}

/// The single reply of a one-line input.
fn one(input: impl Into<Vec<u8>>) -> Value {
    let mut out = run(input);
    assert_eq!(out.len(), 1, "{out:?}");
    out.remove(0)
}

fn code(v: &Value) -> i64 {
    v["error"]["code"].as_i64().unwrap_or_else(|| panic!("not an error: {v}"))
}

// ---- Both flows end to end -------------------------------------------------------------------

#[test]
fn the_older_lifecycle_initialize_list_call() {
    let input = [
        initialize("2025-11-25"),
        INITIALIZED.to_owned(),
        request(json!(1), "ping", json!({})),
        request(json!(2), "tools/list", json!({})),
        request(json!("c"), "tools/call", json!({"name": "echo", "arguments": {"text": "hi"}})),
    ]
    .concat();
    let out = run(input);
    assert_eq!(out.len(), 4, "{out:?}");
    let init = &out[0]["result"];
    assert_eq!(out[0]["id"], json!(0));
    assert_eq!(init["protocolVersion"], json!("2025-11-25"));
    assert_eq!(init["capabilities"], json!({"tools": {}}));
    assert_eq!(init["serverInfo"], json!({"name": "fake-server", "version": "1.2.3"}));
    assert!(init["instructions"].as_str().unwrap().contains("pc_text"));
    assert_eq!(out[1], json!({"jsonrpc": "2.0", "id": 1, "result": {}}));
    let tools = out[2]["result"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["echo", "add", "pc", "boom", "wait", "fail", "raw"], "the registry's order");
    assert_eq!(tools[0]["title"], json!("Echo"));
    assert_eq!(tools[0]["annotations"], json!({"readOnlyHint": true, "openWorldHint": false}));
    assert!(tools[0]["outputSchema"].is_object());
    assert!(tools[1].get("outputSchema").is_none() && tools[1].get("title").is_none());
    assert!(tools[3].get("annotations").is_none());
    assert!(out[2]["result"].get("resultType").is_none(), "no resultType in the older revisions");
    let call = &out[3];
    assert_eq!(call["id"], json!("c"));
    assert_eq!(
        call["result"],
        json!({"content": [{"type": "text", "text": "{\"text\":\"hi\"}"}], "structuredContent": {"text": "hi"}, "isError": false})
    );
}

#[test]
fn the_stateless_revision_discover_list_call() {
    let input = [
        modern(1, "server/discover", json!({})),
        modern(2, "tools/list", json!({})),
        modern(3, "tools/call", json!({"name": "add", "arguments": {"a": 2, "b": 40}})),
    ]
    .concat();
    let out = run(input);
    assert_eq!(out.len(), 3, "{out:?}");
    for (i, m) in out.iter().enumerate() {
        assert_eq!(m["id"], json!(i + 1));
        assert_eq!(m["result"]["resultType"], json!("complete"));
        assert_eq!(m["result"]["_meta"][META_SERVER_INFO], json!({"name": "fake-server", "version": "1.2.3"}));
    }
    let d = &out[0]["result"];
    assert_eq!(d["supportedVersions"], json!(["2026-07-28"]), "only what a request can name in _meta");
    assert_eq!(d["capabilities"], json!({"tools": {}}));
    assert_eq!(d["instructions"], json!(PC_TEXT_INSTRUCTIONS));
    assert_eq!((d["ttlMs"].as_u64(), d["cacheScope"].as_str()), (Some(CACHE_TTL_MS), Some("public")));
    let l = &out[1]["result"];
    assert_eq!(l["tools"].as_array().unwrap().len(), 7);
    assert_eq!((l["ttlMs"].as_u64(), l["cacheScope"].as_str()), (Some(CACHE_TTL_MS), Some("public")));
    let c = &out[2]["result"];
    assert_eq!(c["structuredContent"], json!({"sum": 42}));
    assert_eq!(c["content"], json!([{"type": "text", "text": "{\"sum\":42}"}]));
    assert_eq!(c["isError"], json!(false));
}

#[test]
fn a_stateless_request_needs_no_earlier_request() {
    // tools/call as the very first message, and again after an initialize: both stateless.
    let out = run([modern(1, "tools/call", json!({"name": "echo", "arguments": {"text": "x"}})), initialize("2025-06-18"), modern(2, "tools/list", json!({}))].concat());
    assert_eq!(out[0]["result"]["resultType"], json!("complete"));
    assert_eq!(out[1]["result"]["protocolVersion"], json!("2025-06-18"));
    assert_eq!(out[2]["result"]["resultType"], json!("complete"));
}

#[test]
fn an_older_client_is_offered_2025_06_18() {
    let out = run(initialize("2024-11-05"));
    assert_eq!(out[0]["result"]["protocolVersion"], json!("2025-06-18"));
    let out = run(initialize("2026-07-28"));
    assert_eq!(out[0]["result"]["protocolVersion"], json!("2025-11-25"));
    let bad = one(request(json!(1), "initialize", json!({"protocolVersion": 5})));
    assert_eq!(code(&bad), INVALID_PARAMS);
}

/// A client on real pipes: it writes a line, waits for the reply, and only then writes the next.
struct Client {
    to_server: Option<Sender<Vec<u8>>>,
    from_server: Receiver<Vec<u8>>,
    done: Receiver<io::Result<()>>,
}

/// The server's end of the client's input.
struct PipeReader {
    rx: Receiver<Vec<u8>>,
    buf: Vec<u8>,
    pos: usize,
}

impl Read for PipeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let avail = self.fill_buf()?;
        let n = avail.len().min(out.len());
        out[..n].copy_from_slice(&avail[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for PipeReader {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        while self.pos == self.buf.len() {
            match self.rx.recv() {
                Ok(chunk) => {
                    self.buf = chunk;
                    self.pos = 0;
                }
                Err(_) => return Ok(&[]),
            }
        }
        Ok(&self.buf[self.pos..])
    }
    fn consume(&mut self, n: usize) {
        self.pos += n;
    }
}

/// The server's end of the client's output: one message per `send`.
struct PipeWriter {
    tx: Sender<Vec<u8>>,
    line: Vec<u8>,
}

impl Write for PipeWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.line.extend_from_slice(data);
        while let Some(i) = self.line.iter().position(|&b| b == b'\n') {
            let rest = self.line.split_off(i + 1);
            let msg = std::mem::replace(&mut self.line, rest);
            self.tx.send(msg).map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Client {
    fn start(registry: Arc<Fake>) -> Self {
        Self::start_with(registry, opts())
    }
    fn start_with(registry: Arc<Fake>, options: ServeOptions) -> Self {
        let (to_server, rx) = mpsc::channel();
        let (tx, from_server) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        thread::spawn(move || {
            let reader = PipeReader { rx, buf: Vec::new(), pos: 0 };
            let writer = PipeWriter { tx, line: Vec::new() };
            let _ = done_tx.send(serve(reader, writer, &*registry, &options));
        });
        Client { to_server: Some(to_server), from_server, done }
    }
    fn send(&self, line: &str) {
        self.to_server.as_ref().unwrap().send(line.as_bytes().to_vec()).unwrap();
    }
    fn recv(&self) -> Value {
        let bytes = self.from_server.recv_timeout(LIMIT).expect("no reply");
        messages(&bytes).remove(0)
    }
    fn ask(&self, line: &str) -> Value {
        self.send(line);
        self.recv()
    }
    fn close(mut self) -> io::Result<()> {
        self.to_server = None;
        let r = self.done.recv_timeout(LIMIT).expect("serve did not return after the input closed");
        assert!(self.from_server.try_recv().is_err(), "nothing after the end");
        r
    }
}

#[test]
fn both_flows_over_pipes_one_message_at_a_time() {
    let c = Client::start(Arc::default());
    assert_eq!(c.ask(&initialize("2025-11-25"))["result"]["protocolVersion"], json!("2025-11-25"));
    c.send(INITIALIZED);
    assert_eq!(c.ask(&request(json!(1), "tools/list", json!({})))["result"]["tools"][0]["name"], json!("echo"));
    let r = c.ask(&request(json!(2), "tools/call", json!({"name": "echo", "arguments": {"text": "a\nb"}})));
    // Every hidden character of a result is made visible, a newline too.
    assert_eq!(r["result"]["structuredContent"], json!({"text": r"a\u{000A}b"}));
    assert_eq!(c.ask(&modern(3, "server/discover", json!({})))["result"]["resultType"], json!("complete"));
    assert_eq!(c.ask(&modern(4, "tools/list", json!({})))["result"]["tools"][4]["name"], json!("wait"));
    // A line the reader answers itself: a parse error.
    assert_eq!(code(&c.ask("{\n")), PARSE_ERROR);
    let r = c.ask(&modern(5, "tools/call", json!({"name": "add", "arguments": {"a": -1, "b": 1}})));
    assert_eq!(r["result"]["structuredContent"], json!({"sum": 0}));
    c.close().unwrap();
}

// ---- Rule 86: cancel, panics, never blocking --------------------------------------------------

const CANCEL_7: &str = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":7,\"reason\":\"test\"}}\n";

/// A line the reader answers itself: once its reply has come, every line before it was read.
const SYNC: &str = "{\n";

#[test]
fn a_tool_that_runs_until_cancelled_is_stopped_by_the_cancel() {
    let (fake, started) = Fake::watched();
    let c = Client::start(fake);
    c.send(&modern(7, "tools/call", json!({"name": "wait"})));
    started.recv_timeout(LIMIT).expect("the tool did not start");
    c.send(CANCEL_7);
    // The next reply is the ping's: the cancelled request gets none.
    let r = c.ask(&request(json!(8), "ping", json!({})));
    assert_eq!(r["id"], json!(8));
    c.close().unwrap();
}

#[test]
fn a_cancel_before_the_request_runs_skips_it() {
    let (fake, started) = Fake::watched();
    let c = Client::start(fake.clone());
    c.send(&modern(7, "tools/call", json!({"name": "wait"})));
    started.recv_timeout(LIMIT).expect("the tool did not start");
    // Request 2 waits behind 7, and is cancelled while it waits.
    c.send(&modern(2, "tools/call", json!({"name": "echo", "arguments": {"text": "x"}})));
    c.send("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":2}}\n");
    assert_eq!(code(&c.ask(SYNC)), PARSE_ERROR);
    fake.release.store(true, Ordering::SeqCst);
    assert_eq!(c.recv()["id"], json!(7));
    assert_eq!(c.ask(&request(json!(3), "ping", json!({})))["id"], json!(3));
    c.close().unwrap();
    assert_eq!(*fake.calls.lock().unwrap(), ["wait"], "echo never ran");
}

#[test]
fn a_cancel_naming_an_id_of_the_other_type_cancels_nothing() {
    let (fake, started) = Fake::watched();
    let c = Client::start(fake.clone());
    c.send(&modern(7, "tools/call", json!({"name": "wait"})));
    started.recv_timeout(LIMIT).expect("the tool did not start");
    c.send("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":\"7\"}}\n");
    assert_eq!(code(&c.ask(SYNC)), PARSE_ERROR);
    fake.release.store(true, Ordering::SeqCst);
    let r = c.recv();
    assert_eq!((r["id"].clone(), r["result"]["structuredContent"].clone()), (json!(7), json!({"released": true})));
    c.close().unwrap();
}

#[test]
fn the_end_of_input_cancels_a_running_request_after_the_grace() {
    let (fake, started) = Fake::watched();
    let mut o = opts();
    o.eof_grace = Duration::ZERO;
    let c = Client::start_with(fake, o);
    c.send(&modern(1, "tools/call", json!({"name": "wait"})));
    started.recv_timeout(LIMIT).expect("the tool did not start");
    // Closing the input ends the tool (it checks its flag) with no reply, and serve returns.
    c.close().unwrap();
}

#[test]
fn a_flood_of_requests_is_refused_past_the_queue_limit() {
    let (fake, started) = Fake::watched();
    let mut o = opts();
    o.max_queued = 4;
    let c = Client::start_with(fake.clone(), o);
    c.send(&modern(1, "tools/call", json!({"name": "wait"})));
    started.recv_timeout(LIMIT).expect("the tool did not start");
    for id in 2..=11 {
        c.send(&request(json!(id), "ping", json!({})));
    }
    // While the tool blocks, the four that fit wait and the other six are refused at once.
    for id in 6..=11 {
        let r = c.recv();
        assert_eq!((r["id"].clone(), code(&r)), (json!(id), INTERNAL_ERROR), "{r}");
        assert!(r["error"]["message"].as_str().unwrap().contains("too many requests"));
    }
    // A cancel is still read at once.
    c.send("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":1}}\n");
    for id in 2..=5 {
        assert_eq!(c.recv(), json!({"jsonrpc": "2.0", "id": id, "result": {}}));
    }
    c.close().unwrap();
}

#[test]
fn waiting_lines_are_limited_in_bytes() {
    let (fake, started) = Fake::watched();
    let mut o = opts();
    let ping = request(json!(10), "ping", json!({}));
    o.max_queued_bytes = 2 * ping.len();
    let c = Client::start_with(fake.clone(), o);
    c.send(&modern(1, "tools/call", json!({"name": "wait"})));
    started.recv_timeout(LIMIT).expect("the tool did not start");
    for id in 10..=12 {
        c.send(&request(json!(id), "ping", json!({})));
    }
    // Two pings fit the bytes (each line without its newline), the third is refused.
    let r = c.recv();
    assert_eq!((r["id"].clone(), code(&r)), (json!(12), INTERNAL_ERROR));
    fake.release.store(true, Ordering::SeqCst);
    let ids: Vec<_> = (0..3).map(|_| c.recv()["id"].clone()).collect();
    assert_eq!(ids, [json!(1), json!(10), json!(11)]);
    c.close().unwrap();
}

#[test]
fn a_cancel_for_an_unknown_id_is_ignored() {
    let out = run([
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":99}}\n".to_owned(),
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":{\"x\":1}}}\n".to_owned(),
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\"}\n".to_owned(),
        request(json!(1), "ping", json!({})),
    ]
    .concat());
    assert_eq!(out, [json!({"jsonrpc": "2.0", "id": 1, "result": {}})]);
}

#[test]
fn a_panicking_tool_gives_an_internal_error_and_the_server_goes_on() {
    let out = run([modern(1, "tools/call", json!({"name": "boom"})), modern(2, "tools/call", json!({"name": "echo", "arguments": {"text": "ok"}}))].concat());
    assert_eq!((out[0]["id"].clone(), code(&out[0])), (json!(1), INTERNAL_ERROR));
    assert_eq!(out[1]["result"]["structuredContent"], json!({"text": "ok"}));
}

/// A writer whose reader has gone.
struct Closed;
impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A writer that takes `n` bytes, then fails.
struct FailsAfter(usize, Vec<u8>);
impl Write for FailsAfter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.1.len() >= self.0 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let n = data.len().min(self.0 - self.1.len());
        self.1.extend_from_slice(&data[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_closed_output_ends_serve_with_its_error() {
    let input = [initialize("2025-11-25"), request(json!(1), "ping", json!({})), request(json!(2), "tools/call", json!({"name": "wait"})), "{\n".to_owned()].concat().repeat(50);
    let i2 = input.clone();
    let r = with_limit(move || serve(Cursor::new(i2.into_bytes()), Closed, &Fake::default(), &opts()));
    assert_eq!(r.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    let (r, written) = with_limit(move || {
        let mut w = FailsAfter(30, Vec::new());
        let r = serve(Cursor::new(input.into_bytes()), &mut w, &Fake::default(), &opts());
        (r, w.1.len())
    });
    assert_eq!(r.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(written, 30);
}

// ---- Rule 83 and 84: hostile input -------------------------------------------------------------

#[test]
fn invalid_json_gets_a_parse_error() {
    for input in ["{", "{\"jsonrpc\":\"2.0\",", "nope", "{\"a\":1}}", "\"\\x\""] {
        let r = one(format!("{input}\n"));
        assert_eq!(code(&r), PARSE_ERROR, "{input}");
        assert!(r.get("id").is_none());
    }
}

#[test]
fn a_line_over_the_limit_is_refused_and_the_next_one_served() {
    let mut big = request(json!(1), "tools/call", json!({"name": "echo", "arguments": {"text": "x".repeat(MAX_LINE_BYTES)}}));
    big.push_str(&request(json!(2), "ping", json!({})));
    let out = run(big);
    assert_eq!(out.len(), 2);
    assert_eq!(code(&out[0]), INVALID_REQUEST);
    assert_eq!(out[0]["id"], json!(1), "the id is found in the head of the long line");
    assert_eq!(out[1]["id"], json!(2));
    // Just under the limit is read.
    let mut o = opts();
    let msg = request(json!(3), "ping", json!({}));
    o.line_limit = msg.len() - 1;
    let (_, out) = run_with(msg, o);
    assert_eq!(out[0]["result"], json!({}));
}

#[test]
fn line_ends_cr_bom_and_blank_lines() {
    let ping = |id: i64| format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"ping\"}}");
    let input = format!("{}\r\n\r\n\n\r\r\n\u{FEFF}{}\n{{\"jsonrpc\":\"2.0\",\r\"id\":3,\"method\":\"ping\"}}\n", ping(1), ping(2));
    let out = run(input);
    let ids: Vec<_> = out.iter().map(|m| m["id"].clone()).collect();
    assert_eq!(ids, [json!(1), json!(2), json!(3)], "{out:?}");
}

#[test]
fn invalid_utf8_gets_a_parse_error() {
    let mut input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"pi\xFFng\"}\n".to_vec();
    input.extend_from_slice(b"\xC3\x28\n");
    let out = run(input);
    assert_eq!(out.iter().map(code).collect::<Vec<_>>(), [PARSE_ERROR, PARSE_ERROR]);
    assert_eq!((out[0]["id"].clone(), out[1].get("id")), (json!(1), None));
}

#[test]
fn strange_ids() {
    for id in ["null", "{\"a\":1}", "[1]", "1.5", "1e400", "true"] {
        let out = run(format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"ping\"}}\n"));
        assert_eq!(out.len(), 1, "{id}");
        assert!(matches!(code(&out[0]), INVALID_REQUEST | PARSE_ERROR), "{id}");
        assert!(out[0].get("id").is_none(), "{id}");
    }
    for id in [json!(0), json!(-1), json!(i64::MIN), json!(u64::MAX), json!(""), json!("𝄞 \u{202E}")] {
        let r = one(request(id.clone(), "ping", json!({})));
        assert_eq!(r["id"], id);
    }
}

#[test]
fn duplicate_ids_are_each_answered() {
    let out = run([initialize("2025-11-25"), request(json!(1), "ping", json!({})), request(json!(1), "tools/list", json!({}))].concat());
    assert_eq!(out.len(), 3);
    assert_eq!(out[1]["result"], json!({}));
    assert!(out[2]["result"]["tools"].is_array());
}

#[test]
fn a_batch_is_refused() {
    let r = one(format!("[{},{}]\n", request(json!(1), "ping", json!({})).trim(), request(json!(2), "ping", json!({})).trim()));
    assert_eq!(code(&r), INVALID_REQUEST);
    assert_eq!(code(&one("[]\n")), INVALID_REQUEST);
}

#[test]
fn deeply_nested_params() {
    let deep = format!("{}1{}", "[".repeat(100_000), "]".repeat(100_000));
    let r = one(format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"echo\",\"arguments\":{{\"text\":{deep}}}}}}}\n"));
    assert_eq!(code(&r), PARSE_ERROR);
    // Nesting the parser accepts reaches the tool, which refuses it.
    let ok = format!("{}1{}", "[".repeat(100), "]".repeat(100));
    let r = one(format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"echo\",\"arguments\":{{\"text\":{ok}}},\"_meta\":{}}}}}\n", meta()));
    assert_eq!(r["result"]["isError"], json!(true));
}

#[test]
fn a_missing_meta_is_invalid_params() {
    for method in ["server/discover", "tools/list", "tools/call"] {
        let r = one(request(json!(1), method, json!({"name": "echo"})));
        assert_eq!(code(&r), INVALID_PARAMS, "{method}");
    }
    // _meta without the client capabilities, or with a version that is not text.
    let r = one(request(json!(1), "tools/list", json!({"_meta": {META_PROTOCOL_VERSION: MODERN_VERSION}})));
    assert_eq!(code(&r), INVALID_PARAMS);
    let r = one(request(json!(1), "tools/list", json!({"_meta": {META_PROTOCOL_VERSION: MODERN_VERSION, META_CLIENT_CAPABILITIES: []}})));
    assert_eq!(code(&r), INVALID_PARAMS);
    let r = one(request(json!(1), "tools/list", json!({"_meta": {META_PROTOCOL_VERSION: 20260728, META_CLIENT_CAPABILITIES: {}}})));
    assert_eq!(code(&r), INVALID_PARAMS);
    // A _meta with only a progress token is not a stateless request.
    let r = one(request(json!(1), "tools/list", json!({"_meta": {"progressToken": 1}})));
    assert_eq!(code(&r), INVALID_PARAMS);
}

#[test]
fn an_unknown_version_gets_the_supported_list() {
    for v in ["1900-01-01", "2025-11-25", "2025-06-18", ""] {
        let r = one(request(json!(1), "tools/list", json!({"_meta": {META_PROTOCOL_VERSION: v, META_CLIENT_CAPABILITIES: {}}})));
        assert_eq!(code(&r), UNSUPPORTED_VERSION, "{v}");
        assert_eq!(r["error"]["data"], json!({"supported": ["2026-07-28"], "requested": v}));
    }
    // Retrying with a version from the list works: no loop.
    let r = one(request(json!(1), "tools/list", json!({"_meta": {META_PROTOCOL_VERSION: STATELESS_VERSIONS[0], META_CLIENT_CAPABILITIES: {}}})));
    assert!(r["result"]["tools"].is_array());
    // A huge version is quoted short.
    let r = one(request(json!(1), "tools/list", json!({"_meta": {META_PROTOCOL_VERSION: "9".repeat(1_000_000), META_CLIENT_CAPABILITIES: {}}})));
    assert!(r.to_string().len() < 1000);
}

#[test]
fn unknown_methods_and_ping_in_the_stateless_revision() {
    assert_eq!(code(&one(request(json!(1), "resources/list", json!({})))), METHOD_NOT_FOUND);
    assert_eq!(code(&one(modern(1, "resources/list", json!({})))), METHOD_NOT_FOUND);
    assert_eq!(code(&one(modern(1, "ping", json!({})))), METHOD_NOT_FOUND);
    assert_eq!(code(&one(request(json!(1), "", json!({})))), METHOD_NOT_FOUND);
    // A notification of any kind gets no reply.
    assert!(run("{\"jsonrpc\":\"2.0\",\"method\":\"tools/call\",\"params\":{\"name\":\"boom\"}}\n").is_empty());
}

#[test]
fn bad_arguments_are_a_tool_error_and_a_bad_call_a_protocol_error() {
    let call = |args: Value| one(modern(1, "tools/call", json!({"name": "add", "arguments": args})));
    for args in [json!({"a": "1", "b": 2}), json!({"a": 1}), json!({"a": 1.5, "b": 1}), json!({"a": 1, "b": 2, "c": 3}), json!({"a": 1e300, "b": 1}), json!({"a": 18446744073709551615u64, "b": 1}), json!({"a": i64::MAX, "b": 1})] {
        let r = call(args.clone());
        assert_eq!(r["result"]["isError"], json!(true), "{args}");
        assert!(r["result"]["content"][0]["text"].is_string());
        assert!(r["result"].get("structuredContent").is_none());
    }
    assert_eq!(call(json!({"a": i64::MIN, "b": i64::MAX}))["result"]["structuredContent"], json!({"sum": -1}));
    // Not the CallToolRequest shape: protocol errors.
    for params in [json!({"name": "add", "arguments": [1, 2]}), json!({"name": "add", "arguments": "a=1"}), json!({"name": 5}), json!({})] {
        assert_eq!(code(&one(modern(1, "tools/call", params.clone()))), INVALID_PARAMS, "{params}");
    }
    // An unknown tool is a protocol error too; its name is quoted with hidden characters escaped.
    let r = one(modern(1, "tools/call", json!({"name": "rm\u{202E}-rf"})));
    assert_eq!(code(&r), INVALID_PARAMS);
    assert!(r["error"]["message"].as_str().unwrap().contains("\\u{202E}"));
    // A huge unknown name is quoted short: the reply does not grow with the input.
    let r = one(modern(1, "tools/call", json!({"name": "x".repeat(3_000_000)})));
    assert_eq!(code(&r), INVALID_PARAMS);
    assert!(r.to_string().len() < 1000);
    // No arguments at all is an empty object.
    assert_eq!(one(modern(1, "tools/call", json!({"name": "add"})))["result"]["isError"], json!(true));
}

#[test]
fn huge_and_negative_numbers_in_params() {
    let r = one("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"add\",\"arguments\":{\"a\":1e999,\"b\":1}}}\n");
    assert_eq!(code(&r), PARSE_ERROR);
    let big = format!("1{}", "0".repeat(5000));
    let r = one(format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"add\",\"arguments\":{{\"a\":{big},\"b\":-1}},\"_meta\":{}}}}}\n", meta()));
    assert!(r.get("error").is_some() || r["result"]["isError"] == json!(true), "{r}");
}

#[test]
fn extra_properties_are_ignored_by_the_protocol_and_refused_by_the_tool() {
    let r = one(line(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "extra": true, "params": {"name": "echo", "arguments": {"text": "a"}, "more": 1, "_meta": meta()}})));
    assert_eq!(r["result"]["structuredContent"], json!({"text": "a"}));
    let r = one(modern(1, "tools/call", json!({"name": "echo", "arguments": {"text": "a", "x": 1}})));
    assert_eq!(r["result"]["isError"], json!(true));
}

#[test]
fn an_unknown_cursor_is_invalid_params() {
    assert_eq!(code(&one(modern(1, "tools/list", json!({"cursor": "next"})))), INVALID_PARAMS);
    assert!(one(modern(1, "tools/list", json!({"cursor": null})))["result"]["tools"].is_array());
}

#[test]
fn a_lone_surrogate_gets_a_parse_error_with_the_id() {
    // JavaScript writes a cut emoji this way; serde_json refuses it.
    let r = one("{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"ping\",\"params\":{\"x\":\"\\ud83d\"}}\n");
    assert_eq!((r["id"].clone(), code(&r)), (json!(9), PARSE_ERROR));
    let r = one("{\"jsonrpc\":\"2.0\",\"id\":\"q\",\"x\":\"\\ud83d\",\"method\":7}\n");
    assert_eq!(r["id"], json!("q"));
    let r = one("{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"ping\",\"params\":{\"x\":1e400}}\n");
    assert_eq!((r["id"].clone(), code(&r)), (json!(10), PARSE_ERROR));
}

#[test]
fn the_end_of_input_in_the_middle_of_a_line() {
    // A whole message without its newline is still served; a cut one is a parse error.
    assert_eq!(one("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}")["result"], json!({}));
    assert_eq!(code(&one("{\"jsonrpc\":\"2.0\",\"id\":1,\"meth")), PARSE_ERROR);
    assert!(run("").is_empty());
}

#[test]
fn text_from_the_pc_reaches_the_client_escaped_on_one_line() {
    let text = "line1\nline2\r\"quoted\" \u{202E}gnp.exe\u{200B}\u{2066}";
    let r = one(modern(1, "tools/call", json!({"name": "pc", "arguments": {"text": text}})));
    let value = &r["result"]["structuredContent"]["value"];
    assert_eq!(value, &json!({"pc_text": "line1\\u{000A}line2\\u{000D}\"quoted\" \\u{202E}gnp.exe\\u{200B}\\u{2066}"}));
}

#[test]
fn a_tool_error_about_pc_text_reaches_the_client_escaped() {
    let r = one(modern(1, "tools/call", json!({"name": "fail", "arguments": {"text": "bad\u{202E}gnp.exe\nnext"}})));
    assert_eq!(r["result"]["isError"], json!(true));
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!text.chars().any(super::pctext::hidden), "{text:?}");
    assert_eq!(text, r#"Cannot open the file\u{202E} {"pc_text":"bad\\u{202E}gnp.exe\\u{000A}next"}"#);
}

#[test]
fn tag_characters_and_other_hidden_ones_never_reach_the_client() {
    let smuggled = "ok\u{E0049}\u{E0067}\u{E006E}\u{FE0F}\u{3164}\u{E0100}";
    let r = one(modern(1, "tools/call", json!({"name": "pc", "arguments": {"text": smuggled}})));
    assert_eq!(r["result"]["structuredContent"]["value"]["pc_text"], json!(r"ok\u{E0049}\u{E0067}\u{E006E}\u{FE0F}\u{3164}\u{E0100}"));
    // A tool that forgot the wrapper: the server still makes every hidden character visible,
    // in structuredContent and in the text copy, and leaves backslashes alone there.
    let r = one(modern(1, "tools/call", json!({"name": "raw", "arguments": {"text": "C:\\a\u{E0041}\u{202E}"}})));
    assert_eq!(r["result"]["structuredContent"], json!({"name": r"C:\a\u{E0041}\u{202E}"}));
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!text.chars().any(super::pctext::hidden));
}

#[test]
fn arguments_are_checked_against_the_schema_before_the_tool_runs() {
    let fake = Arc::new(Fake::default());
    let f = fake.clone();
    let out = with_limit(move || {
        let mut out = Vec::new();
        let input = [modern(1, "tools/call", json!({"name": "echo", "arguments": {"text": 5}})), modern(2, "tools/call", json!({"name": "echo"}))].concat();
        serve(Cursor::new(input.into_bytes()), &mut out, &*f, &opts()).unwrap();
        out
    });
    let out = messages(&out);
    assert_eq!(out[0]["result"]["content"][0]["text"], json!("Invalid arguments: text must be a string"));
    assert_eq!(out[1]["result"]["content"][0]["text"], json!("Invalid arguments: missing required argument text"));
    assert!(fake.calls.lock().unwrap().is_empty(), "the tool never ran");
}
