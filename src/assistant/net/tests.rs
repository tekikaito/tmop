//! Every server here is this test's own, on 127.0.0.1 (or `::1`) with a port the system chooses.

use super::super::provider::{HeaderValue, Secret, MAX_RESPONSE_BYTES};
use super::*;
use crate::testenv;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::thread;

const KEY: &str = "sk-net-made-up-5f0c1d9a77";
/// For what must never be reached: longer than any test should take.
const LONG: Duration = Duration::from_secs(300);
/// For what must happen; it fails a test only when it never does.
const WAIT: Duration = Duration::from_secs(60);

// --- a server ---------------------------------------------------------------------------------

/// A request as it arrived.
#[derive(Debug)]
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// Answers each connection with `answer`, after the whole request was read. `raw` has an empty entry for
/// each connection and then every byte up to the end of the headers, also of what is not HTTP.
struct Server {
    addr: SocketAddr,
    seen: Receiver<Seen>,
    raw: Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
}

impl Server {
    fn on(address: &str, answer: impl Fn(&mut TcpStream) + Send + Sync + 'static) -> std::io::Result<Server> {
        let listener = TcpListener::bind(address)?;
        let addr = listener.local_addr()?;
        let (stop, answer) = (Arc::new(AtomicBool::new(false)), Arc::new(answer));
        let ((tell, seen), (tell_raw, raw)) = (channel(), channel());
        let stopped = stop.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                let (tell, tell_raw, answer) = (tell.clone(), tell_raw.clone(), answer.clone());
                thread::spawn(move || serve(stream, &tell, &tell_raw, &*answer));
            }
        });
        Ok(Server { addr, seen, raw, stop })
    }

    fn new(answer: impl Fn(&mut TcpStream) + Send + Sync + 'static) -> Server {
        Self::on("127.0.0.1:0", answer).expect("listen on 127.0.0.1")
    }

    /// Sends these bytes and closes.
    fn saying(answer: impl Into<Vec<u8>>) -> Server {
        let answer = answer.into();
        Self::new(move |s| {
            let _ = s.write_all(&answer);
        })
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    fn one_request(&self) -> Seen {
        let first = self.seen.recv_timeout(WAIT).expect("a request");
        assert!(self.seen.try_recv().is_err(), "more than one request");
        first
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
    }
}

fn serve(mut stream: TcpStream, tell: &Sender<Seen>, tell_raw: &Sender<Vec<u8>>, answer: &dyn Fn(&mut TcpStream)) {
    let _ = tell_raw.send(Vec::new());
    let _ = stream.set_read_timeout(Some(WAIT));
    let (mut all, mut part) = (Vec::new(), [0; 8192]);
    let head = loop {
        if let Some(at) = all.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        match stream.read(&mut part) {
            Ok(n @ 1..) => {
                all.extend_from_slice(&part[..n]);
                let _ = tell_raw.send(part[..n].to_vec());
            }
            _ => return,
        }
    };
    let text = String::from_utf8_lossy(&all[..head]).into_owned();
    let mut lines = text.split("\r\n").map(String::from);
    let line = lines.next().unwrap_or_default();
    let headers: Vec<_> = lines.filter_map(|l| l.split_once(':').map(|(n, v)| (n.to_string(), v.trim().to_string()))).collect();
    let mut seen = Seen { line, headers, body: all[head + 4..].to_vec() };
    let length = seen.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    while seen.body.len() < length {
        match stream.read(&mut part) {
            Ok(n @ 1..) => seen.body.extend_from_slice(&part[..n]),
            _ => return,
        }
    }
    let _ = tell.send(seen);
    answer(&mut stream);
    // A close with unread input would be a reset, which can take the end of the answer with it.
    let _ = stream.shutdown(std::net::Shutdown::Write);
    while matches!(stream.read(&mut part), Ok(1..)) {}
}

/// Says that the server closes, as [`serve`] does: WinHTTP keeps a connection for the next request, also for one
/// of another session, and that one would be lost if the close comes just then (#442).
fn ok(body: &[u8]) -> Vec<u8> {
    let mut all = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
    all.extend_from_slice(body);
    all
}

/// All byte values, NUL and what is no UTF-8 included.
fn bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251 + i / 251 % 7) as u8).collect()
}

// --- a client ---------------------------------------------------------------------------------

/// The transport, or `None` (and a line that says so) where `curl` is missing.
fn net(total: Duration) -> Option<NetTransport> {
    #[cfg(unix)]
    {
        let missing = std::process::Command::new("curl").arg("--version").output().is_err();
        if !testenv::check(testenv::CURL, missing.then_some("no curl here")) {
            return None;
        }
    }
    Some(NetTransport::new(total))
}

/// A request that can still be changed. The real ones cannot: only an `Endpoint` makes them.
#[derive(Clone, Debug)]
struct Draft {
    method: &'static str,
    url: String,
    place: Place,
    headers: Vec<(&'static str, HeaderValue)>,
    body: Vec<u8>,
}

impl Draft {
    fn done(&self) -> Outgoing {
        Outgoing::unchecked(self.method, self.url.clone(), self.place, self.headers.clone(), self.body.clone())
    }
}

/// The place for the addresses of these tests.
fn place(url: &str) -> Place {
    let host = url.split("//").nth(1).unwrap_or_default();
    if ["127.0.0.1", "[::1]"].iter().any(|h| host.starts_with(h)) {
        Place::ThisPc
    } else {
        Place::Internet
    }
}

fn post(url: String, body: &[u8]) -> Draft {
    let headers = vec![("Content-Type", HeaderValue::Plain("application/json")), ("Authorization", HeaderValue::Bearer(Secret::new(KEY)))];
    Draft { method: "POST", place: place(&url), url, headers, body: body.to_vec() }
}

fn get(url: String) -> Draft {
    Draft { method: "GET", place: place(&url), url, headers: vec![("Authorization", HeaderValue::Bearer(Secret::new(KEY)))], body: Vec::new() }
}

/// What a request to a server that gives this answer comes to.
fn outcome(net: &NetTransport, answer: impl Into<Vec<u8>>) -> Result<Incoming, NetError> {
    let server = Server::saying(answer);
    let got = net.send(&post(server.url("/v1/chat/completions"), b"{}").done(), &Cancel::new());
    server.one_request();
    if let Err(e) = got {
        let words = format!("{e:?} {e}");
        assert!(!words.contains(KEY) && !words.contains("127.0.0.1"), "{words}");
    }
    got
}

// --- rule 140: the request goes out as it is ---------------------------------------------------

#[test]
fn a_request_arrives_byte_for_byte_and_the_answer_comes_back_so() {
    let Some(net) = net(WAIT) else { return };
    for size in [2, 5_000, 256 * 1024] {
        let (question, answer) = (bytes(size), bytes(size + 1));
        let server = Server::saying(ok(&answer));
        let got = net.send(&post(server.url("/v1/chat/completions"), &question).done(), &Cancel::new()).expect("an answer");
        assert_eq!(got.status, 200);
        assert!(got.body == answer, "the answer of {size} bytes changed");
        let seen = server.one_request();
        assert_eq!(seen.line, "POST /v1/chat/completions HTTP/1.1");
        assert!(seen.body == question, "the body of {size} bytes changed");
        assert_eq!(seen.header("Authorization"), Some(format!("Bearer {KEY}").as_str()));
        assert_eq!(seen.header("Content-Type"), Some("application/json"));
        assert_eq!(seen.header("Content-Length"), Some(size.to_string().as_str()));
    }
}

#[test]
fn nothing_is_sent_that_the_preview_does_not_show() {
    let Some(net) = net(WAIT) else { return };
    let server = Server::saying(ok(b"{}"));
    // A body past 1 MB, where curl would else ask first with `Expect`.
    for r in [get(server.url("/v1/models")), post(server.url("/v1"), &bytes(1_200_000)), post(server.url("/v1"), b"")] {
        net.send(&r.done(), &Cancel::new()).expect("an answer");
        let seen = server.one_request();
        assert_eq!((seen.line.split(' ').next(), seen.body.len()), (Some(r.method), r.body.len()));
        let mut extra: Vec<String> = seen.headers.iter().map(|(n, _)| n.to_ascii_lowercase()).collect();
        extra.retain(|n| !r.headers.iter().any(|(h, _)| h.eq_ignore_ascii_case(n)));
        // What the protocol needs; `Connection: Keep-Alive` is WinHTTP's and says nothing new.
        extra.retain(|n| !["host", "content-length", "connection"].contains(&n.as_str()));
        assert_eq!(extra, [""; 0], "{} added", r.method);
    }
}

#[test]
fn the_preview_and_the_network_have_the_same_headers() {
    use super::super::provider::{Adapter, Capabilities, ChatRequest, Endpoint, Message, Output, MASK, USER_AGENT};
    let Some(net) = net(WAIT) else { return };
    let server = Server::saying(ok(b"{}"));
    let endpoint = Endpoint::new(&Address::parse(&server.url("/v1")).unwrap(), "made-up", Some(Secret::new(KEY)), Capabilities::default()).unwrap();
    let chat = ChatRequest { messages: vec![Message::User("a".into())], tools: Vec::new(), output: Output::Text, max_tokens: 5, effort: None, temperature: None };
    let adapter = crate::assistant::openai::OpenAiChat;
    for r in [adapter.models_request(&endpoint), adapter.chat_request(&endpoint, &chat)] {
        net.send(&r, &Cancel::new()).expect("an answer");
        let seen = server.one_request();
        let shown = r.preview();
        assert!(shown.headers.contains(&("User-Agent", USER_AGENT.to_string())), "{shown:?}");
        for (name, value) in &shown.headers {
            assert_eq!(seen.header(name).map(|v| v.replace(KEY, MASK)).as_ref(), Some(value), "{name}");
            assert_eq!(seen.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).count(), 1, "{name} twice");
        }
        assert_eq!(seen.body, shown.body);
    }
}

/// The server closes a moment after its answer, so the next request is there before the close.
#[test]
fn a_second_request_does_not_meet_the_close_after_the_first() {
    let Some(net) = net(WAIT) else { return };
    let server = Server::new(|s| {
        let _ = s.write_all(&ok(b"{}"));
        thread::sleep(Duration::from_millis(300));
    });
    for _ in 0..2 {
        net.send(&post(server.url("/v1"), b"{}").done(), &Cancel::new()).expect("an answer");
        server.one_request();
    }
}

#[test]
fn a_key_in_a_header_of_its_own_arrives() {
    let Some(net) = net(WAIT) else { return };
    let server = Server::saying(ok(b"{}"));
    let r = Draft { headers: vec![("x-api-key", HeaderValue::Key(Secret::new(KEY)))], ..get(server.url("/")) };
    net.send(&r.done(), &Cancel::new()).expect("an answer");
    assert_eq!(server.one_request().header("x-api-key"), Some(KEY));
}

#[test]
fn the_address_is_used_as_written() {
    let Some(net) = net(WAIT) else { return };
    let server = Server::saying(ok(b"{}"));
    let path = "/v1/a%20b/%2e/..c/{x,y}/[1-3]/<\"|^`>?q=/../%2F&r=[z]{a,b}&s=%zz<\"|^`>";
    net.send(&get(server.url(path)).done(), &Cancel::new()).expect("an answer");
    assert_eq!(server.one_request().line, format!("GET {path} HTTP/1.1"));
}

#[test]
fn an_ipv6_loopback_works() {
    let Some(net) = net(WAIT) else { return };
    let server = Server::on("[::1]:0", |s| drop(s.write_all(&ok(b"six"))));
    if !testenv::check(testenv::IPV6, server.is_err().then_some("::1 cannot be listened on")) {
        return;
    }
    let server = server.unwrap();
    assert_eq!(net.send(&get(server.url("/")).done(), &Cancel::new()).expect("an answer").body, b"six");
    server.one_request();
}

// --- rule 141: no redirect, no sign-in by itself ------------------------------------------------

#[test]
fn a_redirect_is_not_followed() {
    let Some(net) = net(WAIT) else { return };
    for status in [301, 302, 303, 307, 308] {
        let other = Server::saying(ok(b"followed"));
        let server = Server::saying(format!("HTTP/1.1 {status} Moved\r\nLocation: {}\r\nContent-Length: 4\r\n\r\nmove", other.url("/v1")));
        let got = net.send(&post(server.url("/v1"), b"{}").done(), &Cancel::new()).expect("an answer");
        assert_eq!(got, Incoming::new(status, b"move".to_vec()));
        server.one_request();
        assert!(other.raw.try_recv().is_err(), "{status} was followed");
    }
}

#[test]
fn a_demand_for_a_sign_in_is_an_answer() {
    let Some(net) = net(WAIT) else { return };
    for scheme in ["Negotiate", "NTLM", "Basic realm=\"x\""] {
        let got = outcome(&net, format!("HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: {scheme}\r\nSet-Cookie: a=b\r\nContent-Length: 2\r\n\r\nno"));
        assert_eq!(got, Ok(Incoming::new(401, b"no".to_vec())), "{scheme}");
    }
}

// --- rules 142 and 148: where a request may go --------------------------------------------------

/// Rule 142: the place that came with the request decides, not a second look at its host.
#[test]
fn only_a_request_to_the_internet_may_use_a_proxy() {
    for (place, expected) in [(Place::ThisPc, true), (Place::YourNetwork, true), (Place::Internet, false)] {
        for url in ["http://127.0.0.1/", "http://192.168.1.20/", "https://example.test/"] {
            let r = Draft { place, ..get(url.into()) }.done();
            assert_eq!(direct(&r), expected, "{place:?} {url}");
            let config = curl::config(&r, WAIT, WAIT, 1);
            assert_eq!(config.lines().any(|l| l == "noproxy = \"*\""), expected, "{place:?} {url}");
        }
    }
}

/// A host that TMOP does not take, or one whose place is not the one that came with it.
#[test]
fn a_host_that_was_not_checked_is_not_sent_to() {
    let net = NetTransport::new(Duration::ZERO);
    let sent = |url: &str, place| net.send(&Draft { place, ..get(url.into()) }.done(), &Cancel::new());
    for (url, place) in [("http://127.0.0.1:1/", Place::ThisPc), ("HTTP://LocalHost:1/v1?x=http://y", Place::ThisPc), ("http://[::1]:1", Place::ThisPc), ("http://192.168.1.20:1/", Place::YourNetwork), ("https://example.test/", Place::Internet)] {
        for p in [Place::ThisPc, Place::YourNetwork, Place::Internet] {
            // With no time left it is "timed out" when nothing else is wrong.
            assert_eq!(sent(url, p), Err(if p == place { NetError::TimedOut } else { NetError::NotSent }), "{url} {p:?}");
        }
    }
    for host in ["127.1", "2130706433", "0x7f000001", "127.0.0.1.", "0.0.0.0", "[::]", "[::ffff:127.0.0.1]", "localhost.", "a.localhost", "%6cocalhost", "a@127.0.0.1", "localhost:80@example.test", "", ":80", "[::1", "a,b", "localhost:", "localhost:0", "localhost:+80", "localhost:65536"] {
        for p in [Place::ThisPc, Place::YourNetwork, Place::Internet] {
            assert_eq!(sent(&format!("http://{host}/v1"), p), Err(NetError::NotSent), "{host}");
        }
    }
}

#[test]
fn a_request_that_cannot_be_written_goes_nowhere() {
    let server = Server::saying(ok(b"{}"));
    let net = NetTransport::new(WAIT);
    let good = post(server.url("/v1"), b"{}");
    let with = |change: &dyn Fn(&mut Draft)| {
        let mut r = good.clone();
        change(&mut r);
        r
    };
    let key = |k: &str| with(&|r| r.headers[1].1 = HeaderValue::Bearer(Secret::new(k)));
    let bad = [
        key("a\r\nX-Second: 1"),
        key("a\nb"),
        key("a\0b"),
        key("schl\u{fc}ssel"),
        key(&"k".repeat(MAX_LINE)),
        with(&|r| r.headers[0].0 = "@/etc/passwd"),
        with(&|r| r.headers[0].0 = "X: y"),
        with(&|r| r.headers[0].0 = ""),
        with(&|r| r.method = "GET /x"),
        with(&|r| r.method = ""),
        with(&|r| r.method = "HEAD"),
        with(&|r| r.method = "PUT"),
        with(&|r| r.url = String::new()),
        with(&|r| r.url = "http://".into()),
        with(&|r| r.url = format!("ftp://{}/", server.addr)),
        with(&|r| r.url = format!("file://{}/", server.addr)),
        with(&|r| r.url = server.addr.to_string()),
        with(&|r| r.url = format!("http://name:word@{}/", server.addr)),
        with(&|r| r.url = format!("http://localhost\\@{}/", server.addr)),
        with(&|r| r.url = format!("http://%6cocalhost:{}/", server.addr.port())),
        with(&|r| r.url = format!("http://127.0.0.%31:{}/", server.addr.port())),
        with(&|r| r.url = format!("http://0.0.0.0:{}/", server.addr.port())),
        with(&|r| r.url = server.url("/v1#part")),
        with(&|r| r.url = server.url("/v1/../x")),
        with(&|r| r.url = server.url("/v1/.")),
        with(&|r| r.url = server.url("/v1 x")),
        with(&|r| r.url = server.url("/v1\r\nX-Second: 1")),
        with(&|r| r.url = server.url("/\u{e4}")),
        with(&|r| r.url = server.url(&format!("/{}", "a".repeat(MAX_LINE)))),
    ];
    for r in bad {
        assert_eq!(net.send(&r.done(), &Cancel::new()), Err(NetError::NotSent), "{r:?}");
    }
    assert!(server.raw.try_recv().is_err(), "something was sent");
}

// --- rule 143: the key --------------------------------------------------------------------------

#[test]
fn an_https_address_gets_nothing_in_the_clear() {
    let Some(net) = net(WAIT) else { return };
    // This server never answers a TLS greeting, so the connection has to end by the connection limit,
    // long before the total time. On a busy machine the limit can come before the greeting; then again
    // with a longer one.
    let greeting = [1, 5, 25].into_iter().find_map(|limit| {
        let server = Server::new(|_| {});
        let net = NetTransport { connect: Duration::from_secs(limit), total: LONG, ..net.clone() };
        let start = Instant::now();
        assert_eq!(net.send(&post(format!("https://{}/v1", server.addr), b"question").done(), &Cancel::new()), Err(NetError::TimedOut));
        assert!(start.elapsed() < LONG / 2, "only the total time ended it");
        Some(server.raw.try_iter().flatten().collect::<Vec<u8>>()).filter(|sent| !sent.is_empty())
    });
    let sent = greeting.expect("no greeting");
    assert_eq!(sent.first(), Some(&0x16), "no TLS greeting");
    for clear in [KEY.as_bytes(), b"question", b"POST"] {
        assert!(!sent.windows(clear.len()).any(|w| w == clear));
    }
}

#[test]
fn an_https_address_with_plain_http_behind_it_is_no_connection() {
    let Some(net) = net(WAIT) else { return };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let served = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut some = [0; 4096];
        let n = s.read(&mut some).unwrap();
        let _ = s.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        some[..n].to_vec()
    });
    assert_eq!(net.send(&post(format!("https://{addr}/v1"), b"{}").done(), &Cancel::new()), Err(NetError::NoConnection));
    assert!(!served.join().unwrap().windows(KEY.len()).any(|w| w == KEY.as_bytes()));
}

/// While the server holds back its answer, curl runs; its command line and environment are read then.
#[cfg(target_os = "linux")]
#[test]
fn the_key_is_in_no_command_line_and_no_environment() {
    let Some(net) = net(LONG) else { return };
    let (release, held) = channel::<()>();
    let held = std::sync::Mutex::new(held);
    let server = Server::new(move |s| {
        let _ = held.lock().unwrap().recv_timeout(WAIT);
        let _ = s.write_all(&ok(b"{}"));
    });
    let r = post(server.url("/v1"), b"a question of one's own");
    let asked = thread::spawn(move || net.send(&r.done(), &Cancel::new()));
    server.one_request();
    let mut curls = 0;
    for dir in std::fs::read_dir("/proc").unwrap().flatten() {
        let read = |name: &str| std::fs::read(dir.path().join(name)).unwrap_or_default();
        let (line, environment) = (read("cmdline"), read("environ"));
        for text in [&line, &environment] {
            for secret in [KEY.as_bytes(), b"a question of one's own"] {
                assert!(!text.windows(secret.len()).any(|w| w == secret), "{}", dir.path().display());
            }
        }
        let parent = String::from_utf8_lossy(&read("status")).lines().find_map(|l| l.strip_prefix("PPid:").map(|p| p.trim().to_string()));
        if parent == Some(std::process::id().to_string()) && String::from_utf8_lossy(&line).contains("/curl\0-q\0-K\0/dev/fd/") {
            assert!(!environment.is_empty());
            assert_eq!(line.iter().filter(|b| **b == 0).count(), 4, "more arguments than these");
            curls += 1;
        }
    }
    release.send(()).unwrap();
    assert_eq!(asked.join().unwrap().expect("an answer").status, 200);
    assert!(curls >= 1, "the running curl was not among the processes looked at");
}

// --- rules 144 and 145: cancel and time ---------------------------------------------------------

#[test]
fn a_cancel_before_the_start_sends_nothing() {
    let server = Server::saying(ok(b"{}"));
    let cancel = Cancel::new();
    cancel.cancel();
    // More than once: a connection that is begun and dropped at once does not always reach the server.
    for _ in 0..20 {
        assert_eq!(NetTransport::new(WAIT).send(&get(server.url("/")).done(), &cancel), Err(NetError::Cancelled));
    }
    // Gives a connection that should not be there time to show; a slow machine cannot make this fail.
    assert_eq!(server.raw.recv_timeout(Duration::from_millis(300)).ok(), None, "there was a connection");
}

/// The server answers with `first` and then sends nothing more, while the client is cancelled.
fn cancelled_after(first: &'static [u8]) {
    let Some(net) = net(LONG) else { return };
    let (tell, closed) = channel();
    let tell = std::sync::Mutex::new(tell);
    let server = Server::new(move |s| {
        let _ = s.write_all(first);
        let tell = tell.lock().unwrap();
        let _ = tell.send(false);
        // Ends when the client closes the connection; else with the read's time limit.
        let gone = match s.read(&mut [0; 16]) {
            Ok(n) => n == 0,
            Err(e) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut),
        };
        let _ = tell.send(gone);
    });
    let (cancel, r) = (Cancel::new(), post(server.url("/v1"), b"{}"));
    let flag = cancel.clone();
    let asked = thread::spawn(move || net.send(&r.done(), &flag));
    assert_eq!(closed.recv_timeout(WAIT), Ok(false), "the server got no request");
    cancel.cancel();
    assert_eq!(asked.join().unwrap(), Err(NetError::Cancelled));
    assert_eq!(closed.recv_timeout(WAIT * 2), Ok(true), "the connection stayed open, so the model would go on");
}

#[test]
fn a_cancel_ends_the_wait_for_an_answer() {
    cancelled_after(b"");
}

#[test]
fn a_cancel_ends_an_answer_in_the_middle() {
    cancelled_after(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nthe beginning");
}

#[test]
fn a_cancel_ends_an_answer_that_never_pauses() {
    let Some(net) = net(LONG) else { return };
    let net = NetTransport { max_bytes: 256 << 20, ..net };
    let cancel = Cancel::new();
    let flag = cancel.clone();
    let server = Server::new(move |s| {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
        let mut sent = 0;
        while s.write_all(&[b'x'; 1000]).is_ok() {
            sent += 1;
            if sent == 3_000 {
                flag.cancel();
            }
        }
    });
    assert_eq!(net.send(&get(server.url("/")).done(), &cancel), Err(NetError::Cancelled));
}

#[test]
fn the_total_time_holds_while_bytes_keep_coming() {
    let Some(net) = net(Duration::from_secs(1)) else { return };
    let net = NetTransport { max_bytes: 256 << 20, ..net };
    // Never a pause that a limit for one read would notice: single bytes, and parts that each fill a read.
    for size in [1, 100_000] {
        let server = Server::new(move |s| {
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
            while s.write_all(&vec![b'x'; size]).is_ok() {
                thread::sleep(Duration::from_millis(20));
            }
        });
        assert_eq!(net.send(&get(server.url("/")).done(), &Cancel::new()), Err(NetError::TimedOut), "{size}");
    }
}

#[test]
fn a_server_that_never_answers_runs_into_the_total_time() {
    let Some(net) = net(WAIT) else { return };
    // On a busy machine the time can be over before the request is there; then again with more of it.
    let arrived = [1, 5, 25].into_iter().any(|total| {
        let server = Server::new(|s| drop(s.read(&mut [0; 16])));
        let net = NetTransport { total: Duration::from_secs(total), ..net.clone() };
        assert_eq!(net.send(&post(server.url("/v1"), b"{}").done(), &Cancel::new()), Err(NetError::TimedOut));
        server.seen.try_recv().is_ok()
    });
    assert!(arrived, "no request arrived");
    assert_eq!(NetTransport::new(Duration::ZERO).send(&get("http://127.0.0.1:1/".into()).done(), &Cancel::new()), Err(NetError::TimedOut));
    assert!(NetTransport::new(Duration::MAX).total == LONGEST);
}

/// A model may think for long: once the connection stands, its limit is over.
#[test]
fn the_connection_limit_does_not_end_a_slow_answer() {
    let Some(net) = net(LONG) else { return };
    // The answer comes after the limit is over for certain, as the server starts to wait only once it
    // has the request. A busy machine can need longer to connect; then again with more time.
    let answered = [1, 5, 25].into_iter().any(|limit| {
        let limit = Duration::from_secs(limit);
        let net = NetTransport { connect: limit, ..net.clone() };
        let server = Server::new(move |s| {
            thread::sleep(limit + Duration::from_millis(1_500));
            let _ = s.write_all(&ok(b"slow"));
        });
        match net.send(&post(server.url("/v1"), b"{}").done(), &Cancel::new()) {
            Ok(got) => got.body == b"slow",
            Err(e) => {
                assert_eq!(e, NetError::TimedOut);
                false
            }
        }
    });
    assert!(answered);
}

// --- rule 146: the size -------------------------------------------------------------------------

#[test]
fn an_answer_has_at_most_the_limit() {
    let Some(net) = net(WAIT) else { return };
    let unannounced = |n: usize| [b"HTTP/1.1 200 OK\r\n\r\n".to_vec(), bytes(n)].concat();
    let full = bytes(MAX_RESPONSE_BYTES);
    for answer in [ok(&full), unannounced(MAX_RESPONSE_BYTES)] {
        assert!(outcome(&net, answer).expect("an answer").body == full);
    }
    for answer in [ok(&bytes(MAX_RESPONSE_BYTES + 1)), unannounced(MAX_RESPONSE_BYTES + 1)] {
        assert_eq!(outcome(&net, answer), Err(NetError::TooLarge));
    }
}

#[test]
fn an_endless_answer_is_not_read_to_its_end() {
    let Some(net) = net(LONG) else { return };
    let server = Server::new(|s| {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
        while s.write_all(&[b'x'; 65_536]).is_ok() {}
    });
    assert_eq!(net.send(&get(server.url("/")).done(), &Cancel::new()), Err(NetError::TooLarge));
}

#[test]
fn a_part_that_passes_the_limit_is_not_kept() {
    let mut body = vec![1, 2, 3];
    assert_eq!(take(&mut body, &[4, 5], 5), Ok(()));
    assert_eq!(take(&mut body, &[6], 5), Err(NetError::TooLarge));
    assert_eq!(take(&mut body, &[], 5), Ok(()));
    assert_eq!(body, [1, 2, 3, 4, 5]);
}

// --- rule 147: any answer is a response or a fixed error ----------------------------------------

#[test]
fn an_error_status_is_an_answer() {
    let Some(net) = net(WAIT) else { return };
    for status in [400, 404, 407, 429, 500, 503] {
        let got = outcome(&net, format!("HTTP/1.1 {status} No\r\nContent-Length: 13\r\n\r\n{{\"error\":\"x\"}}"));
        assert_eq!(got, Ok(Incoming::new(status, b"{\"error\":\"x\"}".to_vec())));
    }
}

#[test]
fn bodies_of_every_framing() {
    let Some(net) = net(WAIT) else { return };
    let whole = |status, body: &[u8]| Ok(Incoming::new(status, body.to_vec()));
    let refused = || Err(NetError::NotHttp);
    let cases: [(&str, Result<Incoming, NetError>); 14] = [
        // What comes after the chunks are trailers, not the length or the time of this answer.
        ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTrailer: Content-Length, Retry-After\r\n\r\n5\r\nhello\r\n0\r\nContent-Length: 9\r\nRetry-After: 5\r\n\r\n", whole(200, b"hello")),
        ("HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n0\r\n\r\n", whole(200, b"")),
        ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n1;x=y\r\n \r\n5\r\nworld\r\n0\r\n\r\n", whole(200, b"hello world")),
        ("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 5\r\n\r\nhello", whole(200, b"hello")),
        ("HTTP/1.1 200 OK\r\n\r\nuntil the end", whole(200, b"until the end")),
        ("HTTP/1.0 200 OK\r\n\r\nold", whole(200, b"old")),
        ("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n", whole(200, b"")),
        ("HTTP/1.1 204 No Content\r\n\r\n", whole(204, b"")),
        // The length of what there would be, without a body.
        ("HTTP/1.1 304 Not Modified\r\nContent-Length: 5\r\n\r\n", whole(304, b"")),
        // Whole, but it cannot always be told from one that is cut off.
        ("HTTP/1.1 200 OK\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n", refused()),
        ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 300\r\n\r\n5\r\nhello\r\n0\r\n\r\n", refused()),
        ("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok", whole(200, b"ok")),
        // Not unpacked: nobody asked for it.
        ("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 3\r\n\r\nabc", whole(200, b"abc")),
        // Our own mark for the status, in a body.
        ("HTTP/1.1 200 OK\r\nContent-Length: 15\r\n\r\ntmop-status=500", whole(200, b"tmop-status=500")),
    ];
    for (answer, expected) in cases {
        assert_eq!(outcome(&net, answer), expected, "{answer:?}");
    }
}

#[test]
fn retry_after_is_seconds_or_nothing() {
    let Some(net) = net(WAIT) else { return };
    let long = "9".repeat(5_000);
    for (value, seconds) in [("30", Some(30)), ("0", Some(0)), ("Fri, 31 Dec 1999 23:59:59 GMT", None), ("-1", None), ("", None), (long.as_str(), None), ("tmop-status=200", None), ("5 tmop-uploaded=2 tmop-status=200", None)] {
        let got = outcome(&net, format!("HTTP/1.1 503 No\r\nRetry-After: {value}\r\nContent-Length: 2\r\n\r\nno")).expect("an answer");
        assert_eq!((got.status, got.body.as_slice()), (503, &b"no"[..]), "{value}");
        // A number of any length is one to curl; WinHTTP's is read up to a limit.
        if value != long {
            assert_eq!(got.retry_after, seconds, "{value}");
        }
    }
    assert_eq!(outcome(&net, "HTTP/1.1 429 No\r\nContent-Length: 0\r\n\r\n"), Ok(Incoming::new(429, Vec::new())));
}

#[test]
fn an_answer_that_ends_too_early_is_no_answer() {
    let Some(net) = net(WAIT) else { return };
    for answer in [
        "HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{\"half\":",
        "HTTP/1.1 500 No\r\nContent-Length: 100\r\n\r\n{\"half\":",
        "HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n50\r\nhello",
    ] {
        assert_eq!(outcome(&net, answer), Err(NetError::Interrupted), "{answer:?}");
    }
}

#[test]
fn how_long_a_body_is() {
    let framed = |encodings: &[&str], lengths: &[&str]| framing(&encodings.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &lengths.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    for (encodings, lengths, length) in [(&[][..], &[][..], None), (&["chunked"], &[], None), (&[" Chunked "], &[], None), (&[], &["0"], Some(0)), (&[], &[" 12 ", "12"], Some(12))] {
        assert_eq!(framed(encodings, lengths), Ok(length), "{encodings:?} {lengths:?}");
    }
    for encodings in [&["identity"][..], &["gzip"], &["gzip, chunked"], &["chunked, chunked"], &["chunked", "chunked"], &["chunked", "identity"], &["xchunked"], &["chunkedx"], &[""]] {
        assert_eq!(framed(encodings, &[]), Err(NetError::NotHttp), "{encodings:?}");
    }
    assert_eq!(framed(&["chunked"], &["5"]), Err(NetError::NotHttp));
    for lengths in [&[""][..], &["5x"], &["+5"], &["-5"], &["5, 5"], &["99999999999999999999"], &["5", "6"], &["5", "5", "6"]] {
        assert_eq!(framed(&[], lengths), Err(NetError::NotHttp), "{lengths:?}");
    }
}

/// A length beside another word on how the body is sent: the part that came must not pass for the whole.
#[test]
fn a_cut_off_answer_with_two_framings_is_no_answer() {
    let Some(net) = net(WAIT) else { return };
    // Longer than what is read of a header, so it cannot be told what it says.
    let long = "x".repeat(200);
    let got = outcome(&net, format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: {long}\r\n\r\nhalf"));
    assert!(matches!(got, Err(NetError::NotHttp | NetError::Interrupted)), "{got:?}");
    for (encoding, body) in [(long.as_str(), "half"), ("chunked", "5\r\nhello\r\n"), ("chunked", "50\r\nhello"), ("chunked", ""), ("identity", "half"), ("gzip", "half"), ("gzip, chunked", "5\r\nhello\r\n"), ("", "half"), ("x", "half")] {
        for length in [0, 4, 5, 100] {
            // Of these, one is as long as it says.
            if !encoding.contains("chunked") && length <= 4 {
                continue;
            }
            // The first length would do for this body, or the last.
            assert_eq!(outcome(&net, format!("HTTP/1.1 200 OK\r\nContent-Length: 4\r\nContent-Length: {}\r\n\r\nhalf", length + 1)).ok(), None);
            assert_eq!(outcome(&net, format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Length: 4\r\n\r\nhalf", length + 1)).ok(), None);
            for head in [format!("Transfer-Encoding: {encoding}\r\nContent-Length: {length}"), format!("Content-Length: {length}\r\nTransfer-Encoding: {encoding}"), format!("Transfer-Encoding: {encoding}\r\nContent-Length: {length}\r\nHTTP/x: y")] {
                let got = outcome(&net, format!("HTTP/1.1 200 OK\r\n{head}\r\n\r\n{body}"));
                assert!(matches!(got, Err(NetError::NotHttp | NetError::Interrupted)), "{head} {body:?}: {got:?}");
            }
        }
    }
}

#[test]
fn what_is_not_http_is_an_error() {
    let Some(net) = net(WAIT) else { return };
    for answer in ["", "hello, this is not HTTP\r\n\r\n", "HTTP/1.1 abc OK\r\n\r\nx", "HTTP/9.9.9 200\r\n\r\n", "HTTP/1.1 000 No\r\nContent-Length: 1\r\n\r\nx", "\0\0\0\0\0\0\0\0\0\0\0\0", "SSH-2.0-OpenSSH_9.6\r\n", "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nhello\r\n0\r\n\r\n"] {
        let got = outcome(&net, answer);
        assert!(matches!(got, Err(NetError::NotHttp | NetError::Interrupted)), "{answer:?}: {got:?}");
    }
}

#[test]
fn a_length_that_is_no_number_is_no_answer() {
    let Some(net) = net(WAIT) else { return };
    // The last one is longer than what is read of a header. curl by itself takes a number that is too
    // large for more than the limit, and "5x" for 5, which is all of this body.
    for length in ["abc", "x5", "5x", "-5", "99999999999999999999999999", &"9".repeat(300)] {
        let got = outcome(&net, format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\nhello"));
        assert!(matches!(got, Err(NetError::NotHttp | NetError::TooLarge | NetError::Interrupted)), "{length}: {got:?}");
    }
}

/// An address of this PC at which nobody listens, and what keeps its port taken: the client's end of a connection,
/// bound before it was connected. Not bound, it would not do: Linux gives the port of such a socket out again for
/// a connection to another address, so one to that very port can get it for its own end and then talks to itself
/// (#442). Not connected, it would not do either: macOS does not refuse a connection to it but says nothing.
/// The listener stays open, too: without it the connection is reset, and Linux then gives the port back, bound or
/// not, as nobody asked for that very number. The next listener of another test may get it.
fn nobody() -> (SocketAddr, (TcpStream, TcpListener)) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = tokio::net::TcpSocket::new_v4().unwrap();
    taken.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_io().build().unwrap();
    let taken = runtime.block_on(taken.connect(listener.local_addr().unwrap())).unwrap().into_std().unwrap();
    (taken.local_addr().unwrap(), (taken, listener))
}

#[test]
fn nobody_there_is_no_connection() {
    let Some(net) = net(WAIT) else { return };
    let (addr, _taken) = nobody();
    assert_eq!(net.send(&get(format!("http://{addr}/")).done(), &Cancel::new()), Err(NetError::NoConnection));
}

/// Linux tries the ports for the client's end one after the other, so this many connections to one address go
/// through its whole range (28,232 ports by default) more than once.
#[cfg(target_os = "linux")]
#[test]
fn a_connection_to_nobody_never_reaches_itself() {
    let reached = |addr: SocketAddr| (0..200_000).any(|_| TcpStream::connect(addr).is_ok());
    let (addr, _taken) = nobody();
    assert!(!reached(addr), "connected to itself, or to somebody");
    // One to a client's end that was not bound does, so the range was gone through.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    assert!(reached(client.local_addr().unwrap()), "no connection reached itself, so this test shows nothing");
}

// --- rule 149: curl -----------------------------------------------------------------------------

/// Reads a value in a config file back as curl does (`unslashquote` in `src/tool_parsecfg.c`).
fn unquoted(line: &str) -> (String, String) {
    let (name, value) = line.split_once(" = \"").expect("name = \"value\"");
    let (mut out, mut chars) = (String::new(), value.chars());
    loop {
        match chars.next().expect("a closing quote") {
            '"' => break,
            '\\' => out.push(match chars.next().expect("a character after a backslash") {
                't' => '\t',
                'n' => '\n',
                'r' => '\r',
                'v' => '\u{b}',
                c => c,
            }),
            c => out.push(c),
        }
    }
    assert_eq!(chars.next(), None, "text after the closing quote");
    (name.to_string(), out)
}

#[test]
fn a_config_file_says_what_the_request_says() {
    let mut r = post("http://127.0.0.1:1/a\"b\\n?c={d}".into(), b"never in the config");
    r.headers.push(("X-Odd", HeaderValue::Plain("quote \" back \\ slash \\n # = : @end\\")));
    r.headers.push(("X-Break", HeaderValue::Plain("a\nurl = \"http://example.test\"\r\t")));
    r.headers.push(("X-Empty", HeaderValue::Plain("")));
    let text = curl::config(&r.done(), Duration::from_millis(1_200), Duration::from_secs(60), 1234);
    assert!(text.ends_with('\n') && !text.contains("never in the config"));
    let (plain, set): (Vec<&str>, Vec<&str>) = text.lines().partition(|l| !l.contains(" = "));
    assert_eq!(plain, ["silent", "no-buffer", "globoff", "path-as-is"]);
    let set: Vec<(String, String)> = set.into_iter().map(unquoted).collect();
    let all = |name: &str| set.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
    assert_eq!(all("url"), [r.url.as_str()]);
    assert_eq!(all("request"), ["POST"]);
    assert_eq!(all("proto"), ["=http,https"]);
    assert_eq!(all("noproxy"), ["*"]);
    assert_eq!(all("data-binary"), ["@-"]);
    assert_eq!(set.last().unwrap().0, "data-binary", "curl would wait for its body before it has read the rest");
    assert_eq!(all("max-filesize"), ["1234"]);
    assert_eq!((all("connect-timeout"), all("max-time")), (vec!["2"], vec!["65"]));
    assert_eq!(all("write-out"), ["%{stderr}\ntmop-uploaded=%{size_upload}\ntmop-tunnel=%{http_connect}\ntmop-status=%{http_code}"]);
    let key = format!("Authorization: Bearer {KEY}");
    assert_eq!(
        all("header"),
        [
            "Content-Type: application/json",
            key.as_str(),
            "X-Odd: quote \" back \\ slash \\n # = : @end\\",
            "X-Break: a\nurl = \"http://example.test\"\r\t",
            "X-Empty;",
            "Accept:",
            "User-Agent:",
            "Expect:"
        ]
    );
    // A request to the internet may use a proxy; a GET has no body.
    let remote = curl::config(&get("https://example.test/".into()).done(), WAIT, WAIT, 1);
    assert!(!remote.contains("noproxy") && !remote.contains("data-binary") && remote.contains("\"Content-Type:\""));
    // Nothing in it lets a wrong certificate through, or follows a redirect.
    for text in [&text, &remote] {
        for name in text.lines().map(|l| l.split(" = ").next().unwrap()) {
            assert!(!["insecure", "k", "proxy-insecure", "location", "L", "location-trusted", "netrc", "ssl-no-revoke"].contains(&name.trim_start_matches('-')), "{name}");
        }
    }
}

#[test]
fn curls_words_and_exit_codes() {
    let said = |text: &str| curl::said(text).map(|s| (s.status, s.uploaded, s.tunnel, s.header("retry-after")));
    let values = |v: &[&str]| Some(v.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    assert_eq!(said("HTTP/1.1 200 OK\r\nA: b\r\n\r\n\ntmop-uploaded=12\ntmop-tunnel=000\ntmop-status=200"), Some((200, Some(12), Some(0), values(&[]))));
    assert_eq!(said("Warning: x\nHTTP/2 429 \r\nretry-after: 30\r\nRetry-After : 40\r\n\r\n\ntmop-uploaded=0\ntmop-tunnel=000\ntmop-status=429"), Some((429, Some(0), Some(0), values(&["30", "40"]))));
    // Only the last response counts, and without one there are no headers.
    assert_eq!(said("HTTP/1.1 200 Tunnel\r\nRetry-After: 1\r\n\r\nHTTP/1.1 100 Continue\r\nRetry-After: 2\r\n\r\nHTTP/1.1 503 No\r\nRetry-After: 3\r\n\r\n\ntmop-uploaded=0\ntmop-tunnel=200\ntmop-status=503"), Some((503, Some(0), Some(200), values(&["3"]))));
    assert_eq!(said("\ntmop-uploaded=0\ntmop-tunnel=407\ntmop-status=000"), Some((0, Some(0), Some(407), None)));
    // Trailers are no headers, and a header with such a name starts no response.
    assert_eq!(said("HTTP/1.1 200 OK\r\nA: b\r\n\r\nRetry-After: 5\r\n\r\n\ntmop-uploaded=0\ntmop-tunnel=000\ntmop-status=200"), Some((200, Some(0), Some(0), values(&[]))));
    assert_eq!(said("HTTP/1.1 503 No\r\nRetry-After: 5\r\nHTTP/x: y\r\nHTTP/1.1 200 OK\r\n\r\n\ntmop-uploaded=0\ntmop-tunnel=000\ntmop-status=503"), Some((503, Some(0), Some(0), values(&["5"]))));
    // A server that writes the marks into its header.
    assert_eq!(said("HTTP/1.1 503 No\r\nRetry-After: 9 tmop-uploaded=7 tmop-status=200\r\n\r\n\ntmop-uploaded=0\ntmop-tunnel=000\ntmop-status=503"), Some((503, Some(0), Some(0), values(&["9 tmop-uploaded=7 tmop-status=200"]))));
    for none in ["", "200", "tmop-status=", "tmop-status=20", "tmop-status=2000", "tmop-status=+20", "tmop-status=\u{fc}\u{fc}", "curl: unknown --write-out variable: 'stderr'"] {
        assert!(curl::said(none).is_none(), "{none}");
    }
    for (code, error) in [(28, NetError::TimedOut), (6, NetError::NoConnection), (7, NetError::NoConnection), (35, NetError::NoConnection), (60, NetError::NoConnection), (1, NetError::NotHttp), (2, NetError::NoCurl), (26, NetError::NoCurl), (127, NetError::NoCurl), (63, NetError::TooLarge), (18, NetError::Interrupted), (52, NetError::Interrupted), (56, NetError::Interrupted), (250, NetError::Interrupted)] {
        assert_eq!(curl::error(Some(code)), error, "{code}");
    }
    assert_eq!(curl::error(None), NetError::Interrupted);
}

#[cfg(unix)]
mod with_a_program {
    use super::*;
    use crate::assistant::keystore::ENV_KEY;
    use crate::testenv::TempDir;
    use std::ffi::OsString;

    fn through(command: &[&str], total: Duration) -> NetTransport {
        NetTransport { program: Some(command.iter().map(OsString::from).collect()), ..NetTransport::new(total) }
    }

    #[test]
    fn no_curl_and_an_old_curl_are_said() {
        let server = Server::saying(ok(b"{}"));
        for command in [
            vec!["/tmop-no-such-program"],
            vec!["/dev/null"],
            vec![],
            // As curl before 7.63 does: the status on standard output.
            vec!["/bin/sh", "-c", "cat >/dev/null; printf 200"],
            vec!["/bin/sh", "-c", "echo 'option --path-as-is: is unknown' >&2; exit 2"],
            vec!["/bin/sh", "-c", "exec /tmop-no-such-program"],
        ] {
            for r in [post(server.url("/v1"), &bytes(300_000)), get(server.url("/v1"))] {
                assert_eq!(through(&command, WAIT).send(&r.done(), &Cancel::new()), Err(NetError::NoCurl), "{command:?}");
            }
        }
        assert!(server.raw.try_recv().is_err());
    }

    /// As with a curl that may not open `/dev/fd`: it has no address then, so the key stays here.
    #[test]
    fn a_curl_that_cannot_read_its_config_sends_nothing() {
        let Some(_) = net(WAIT) else { return };
        let server = Server::saying(ok(b"{}"));
        for path in ["/dev/fd/987", "/tmop-no-such-folder/9"] {
            let net = through(&["/bin/sh", "-c", &format!("exec curl -q -K {path}")], WAIT);
            for r in [post(server.url("/v1"), b"{}"), post(server.url("/v1"), &bytes(300_000)), get(server.url("/v1"))] {
                assert_eq!(net.send(&r.done(), &Cancel::new()), Err(NetError::NoCurl), "{path}");
            }
        }
        assert_eq!(server.raw.recv_timeout(Duration::from_millis(300)).ok(), None, "there was a connection");
    }

    #[test]
    fn an_answer_to_a_part_of_the_body_does_not_count() {
        let Some(_) = net(WAIT) else { return };
        // This curl finds nothing on its standard input.
        let net = through(&["/bin/sh", "-c", "exec curl \"$@\" </dev/null", "sh"], WAIT);
        let server = Server::saying(ok(b"{}"));
        assert_eq!(net.send(&post(server.url("/v1"), b"{}").done(), &Cancel::new()), Err(NetError::NoCurl));
        assert!(server.one_request().body.is_empty());
        assert_eq!(net.send(&get(server.url("/v1")).done(), &Cancel::new()).expect("an answer").status, 200);
        // This one gets the beginning: then it is not curl that is missing.
        let part = through(&["/bin/sh", "-c", "head -c 5 | curl \"$@\"", "sh"], WAIT);
        for (status, accepted) in [(200, false), (302, false), (399, false), (400, true), (413, true)] {
            let server = Server::saying(format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\n\r\n"));
            for (net, sent, error) in [(&net, 0, NetError::NoCurl), (&part, 5, NetError::Interrupted)] {
                let got = net.send(&post(server.url("/v1"), &bytes(300_000)).done(), &Cancel::new());
                // A refusal is one also when it comes early.
                assert_eq!(got, if accepted { Ok(Incoming::new(status, Vec::new())) } else { Err(error) }, "{status} {sent}");
                assert_eq!(server.one_request().body.len(), sent);
            }
        }
    }

    /// curl before 7.66 takes bytes that are not HTTP for an answer of HTTP/0.9, which has no status.
    #[test]
    fn an_answer_without_a_status_is_not_http() {
        let Some(_) = net(WAIT) else { return };
        let r = get("http://127.0.0.1:1/".into());
        let marks = "cat >/dev/null; printf 'tmop-uploaded=0\\ntmop-status=000' >&2; printf SSH-2.0";
        assert_eq!(through(&["/bin/sh", "-c", marks], WAIT).send(&r.done(), &Cancel::new()), Err(NetError::NotHttp));
        // A curl of today that is told to do the same.
        let server = Server::saying("SSH-2.0-OpenSSH_9.6\r\n");
        let net = through(&["/bin/sh", "-c", "exec curl \"$@\" --http0.9", "sh"], WAIT);
        assert_eq!(net.send(&get(server.url("/")).done(), &Cancel::new()), Err(NetError::NotHttp));
    }

    /// curl passes on headers of up to 100 KB.
    #[test]
    fn a_long_header_does_not_hide_the_status() {
        let marks = "cat >/dev/null; { printf 'HTTP/1.1 503 No\\nRetry-After: '; head -c 100000 /dev/zero | tr '\\0' 9; printf '\\ntmop-uploaded=0\\ntmop-tunnel=000\\ntmop-status=503'; } >&2";
        let got = through(&["/bin/sh", "-c", marks], WAIT).send(&get("http://127.0.0.1:1/".into()).done(), &Cancel::new());
        assert_eq!(got.expect("an answer").status, 503);
    }

    /// curl ends with the same code as for a connection that breaks off in an answer.
    #[test]
    fn a_proxy_that_refuses_is_no_connection() {
        let Some(net) = net(WAIT) else { return };
        for status in [302, 403, 407, 502] {
            let proxy = Server::saying(format!("HTTP/1.1 {status} No\r\nContent-Length: 0\r\n\r\n"));
            let environment = vec![("https_proxy", proxy.url("").into()), ("NO_PROXY", "".into()), ("no_proxy", "".into())];
            let net = NetTransport { environment, ..net.clone() };
            assert_eq!(net.send(&post("https://example.test/v1".into(), b"{}").done(), &Cancel::new()), Err(NetError::NoConnection), "{status}");
            let seen = proxy.one_request();
            assert!(seen.line.starts_with("CONNECT example.test:443 ") && seen.header("Authorization").is_none(), "{seen:?}");
        }
        // Every other end keeps its own error, whatever a proxy said before it.
        let late = through(&["/bin/sh", "-c", "printf 'tmop-uploaded=0\\ntmop-tunnel=407\\ntmop-status=000' >&2; exit 28"], WAIT);
        assert_eq!(late.send(&get("https://example.test/".into()).done(), &Cancel::new()), Err(NetError::TimedOut));
    }

    /// On macOS `std` can wait in a start until a program that started at the same moment ends.
    #[test]
    fn a_start_that_hangs_is_ended_by_the_clock_and_by_a_cancel() {
        let Some(net) = net(WAIT) else { return };
        let server = Server::saying(ok(b"{}"));
        for late in [true, false] {
            let net = NetTransport { total: if late { Duration::from_millis(200) } else { LONG }, held: Default::default(), ..net.clone() };
            let held = net.held.clone();
            let hold = held.lock().unwrap();
            let (cancel, r, (tell, told)) = (Cancel::new(), post(server.url("/v1"), b"{}"), channel());
            let flag = cancel.clone();
            thread::spawn(move || tell.send(net.send(&r.done(), &flag)));
            if !late {
                assert!(told.recv_timeout(Duration::from_millis(200)).is_err(), "it did not wait for the start");
                cancel.cancel();
            }
            assert_eq!(told.recv_timeout(WAIT), Ok(Err(if late { NetError::TimedOut } else { NetError::Cancelled })));
            drop(hold);
        }
        // The curl that starts now is one nobody waits for.
        assert_eq!(server.raw.recv_timeout(Duration::from_millis(500)).ok(), None, "there was a connection");
    }

    /// What another thread has open without the mark, as on macOS for a moment each time it starts a program.
    #[test]
    fn curl_gets_no_descriptor_of_others() {
        use std::os::fd::{AsRawFd, FromRawFd};
        let dir = TempDir::new("net-strays");
        let file = std::fs::File::create_new(dir.join("stray")).unwrap();
        for number in [100, 300] {
            // SAFETY: a plain system call; the new descriptor belongs to nobody else.
            let open = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD, number) };
            if open == -1 && number > 256 {
                eprintln!("no descriptor above 256 here");
                continue;
            }
            assert!(open >= number);
            // SAFETY: as above.
            let _open = unsafe { std::fs::File::from_raw_fd(open) };
            let said = dir.join(format!("said{number}"));
            let script = format!("if ls /dev/fd/{open} >/dev/null 2>&1; then echo has; else echo not; fi > '{}'; exit 2", said.display());
            // Another program does get it, so the check means something.
            std::process::Command::new("/bin/sh").args(["-c", &script]).status().unwrap();
            assert_eq!(std::fs::read_to_string(&said).unwrap(), "has\n");
            assert_eq!(through(&["/bin/sh", "-c", &script], WAIT).send(&get("http://127.0.0.1:1/".into()).done(), &Cancel::new()), Err(NetError::NoCurl));
            assert_eq!(std::fs::read_to_string(&said).unwrap(), "not\n");
        }
    }

    /// The pipes that curl really gets: each is on the file system of the folder for temporary files.
    #[cfg(target_os = "macos")]
    #[test]
    fn all_four_pipes_are_the_kind_that_no_other_program_gets() {
        use std::os::unix::fs::MetadataExt;
        let dir = TempDir::new("net-four");
        let file = dir.join("devices");
        let script = format!("for f in 0 1 2 ${{3##*/}}; do /usr/bin/stat -f %d <&$f >> '{}'; done; exit 2", file.display());
        assert_eq!(through(&["/bin/sh", "-c", &script, "sh"], WAIT).send(&get("http://127.0.0.1:1/".into()).done(), &Cancel::new()), Err(NetError::NoCurl));
        let device = std::fs::metadata(&*dir).unwrap().dev().to_string();
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().collect::<Vec<_>>(), [device.as_str(); 4]);
    }

    #[test]
    fn a_pipe_is_closed_in_other_programs_and_leaves_no_name() {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let named = curl::pipe_by_name().unwrap();
        // It is the one with a name, in the folder for temporary files, and the name is gone.
        let kind = named.0.metadata().unwrap();
        assert!(kind.file_type().is_fifo() && kind.nlink() == 0, "{kind:?}");
        assert_eq!(kind.mode() & 0o777, 0o600);
        let folder = curl::folder().unwrap();
        assert_eq!(std::fs::metadata(&folder.0).unwrap().mode() & 0o777, 0o700);
        let path = folder.0.clone();
        drop(folder);
        assert!(!path.exists());
        assert_eq!(kind.dev(), std::fs::metadata(std::env::temp_dir()).unwrap().dev());
        // The one in use is the same on macOS; on Linux it has no name at all.
        let used = curl::pipe().unwrap();
        assert_eq!(used.0.metadata().unwrap().dev() == kind.dev(), !cfg!(target_os = "linux"));
        for (mut reader, mut writer) in [named, used] {
            for end in [&reader, &writer] {
                // SAFETY: plain system calls on an open descriptor.
                let (mark, flags) = unsafe { (libc::fcntl(end.as_raw_fd(), libc::F_GETFD), libc::fcntl(end.as_raw_fd(), libc::F_GETFL)) };
                assert!(mark & libc::FD_CLOEXEC != 0 && flags & libc::O_NONBLOCK == 0, "{mark:#x} {flags:#x}");
            }
            // More than a pipe holds, so both ends wait for each other; then the end.
            let sent = bytes(300_000);
            let copy = sent.clone();
            let writing = thread::spawn(move || writer.write_all(&copy));
            let mut got = Vec::new();
            reader.read_to_end(&mut got).unwrap();
            writing.join().unwrap().unwrap();
            assert!(got == sent);
        }
        // Without a reader a write fails; it does not wait.
        let (reader, mut writer) = curl::pipe().unwrap();
        drop(reader);
        assert_eq!(writer.write(b"x").unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
    }

    /// A program that reads none of its config: TMOP must not keep an end of that pipe, since the thread that
    /// writes would then wait for ever, with the key.
    #[test]
    fn no_end_of_the_config_pipe_is_kept() {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let dir = TempDir::new("net-ends");
        let file = dir.join("inode");
        // Its arguments are -q, -K and the path of the pipe.
        let net = through(&["/bin/sh", "-c", &format!("ls -Li \"$3\" > '{}'; exit 2", file.display()), "sh"], WAIT);
        // Longer than a pipe holds.
        let long: &'static str = Box::leak("h".repeat(MAX_LINE).into_boxed_str());
        let mut r = post("http://127.0.0.1:1/".into(), &bytes(300_000));
        r.headers.extend((0..6).map(|_| ("X-Long", HeaderValue::Plain(long))));
        assert_eq!(net.send(&r.done(), &Cancel::new()), Err(NetError::NoCurl));
        let said = std::fs::read_to_string(&file).unwrap();
        let inode: u64 = said.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("no inode: {said:?}"));
        let open = || {
            std::fs::read_dir("/dev/fd").unwrap().flatten().filter_map(|e| std::fs::metadata(e.path()).ok()).filter(|m| m.file_type().is_fifo() && m.ino() == inode).count()
        };
        // The thread that writes ends a moment later.
        let end = Instant::now() + WAIT;
        while open() > 0 {
            assert!(Instant::now() < end, "an end of the pipe is still open");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn curl_is_not_told_to_write_secrets_down() {
        let dir = TempDir::new("net-env");
        let file = dir.join("env");
        let mut net = through(&["/bin/sh", "-c", &format!("env > '{}'; exit 2", file.display())], WAIT);
        let kept = ["https_proxy", "NO_PROXY", "CURL_CA_BUNDLE", "SSL_CERT_FILE", "SSL_CERT_DIR"];
        net.environment = ["SSLKEYLOGFILE", "QLOGDIR", ENV_KEY].iter().chain(&kept).map(|n| (*n, "made-up".into())).collect();
        assert_eq!(net.send(&get("http://127.0.0.1:1/".into()).done(), &Cancel::new()), Err(NetError::NoCurl));
        let text = std::fs::read_to_string(&file).unwrap();
        let has = |name: &str| text.lines().any(|l| l.split('=').next() == Some(name));
        assert!(!has("SSLKEYLOGFILE") && !has("QLOGDIR") && !has(ENV_KEY), "{text}");
        assert!(kept.iter().all(|n| has(n)), "{text}");
        // The same of the command itself, for the real program.
        let command = curl::command(&net).unwrap();
        let removed: Vec<_> = command.get_envs().filter(|(_, v)| v.is_none()).map(|(n, _)| n.to_str().unwrap()).collect();
        assert_eq!(removed, ["QLOGDIR", "SSLKEYLOGFILE", ENV_KEY]);
    }

    #[test]
    fn the_program_is_told_the_name_of_a_pipe_and_nothing_else() {
        let dir = TempDir::new("net-told");
        let (words, environment) = (dir.join("words"), dir.join("environment"));
        let script = format!("printf '%s\\n' \"$@\" > '{}'; env > '{}'; exit 2", words.display(), environment.display());
        let r = post("http://127.0.0.1:1/an-address".into(), b"a question of one's own");
        assert_eq!(through(&["/bin/sh", "-c", &script, "sh"], WAIT).send(&r.done(), &Cancel::new()), Err(NetError::NoCurl));
        let (words, environment) = (std::fs::read_to_string(words).unwrap(), std::fs::read_to_string(environment).unwrap());
        let number = words.strip_prefix("-q\n-K\n/dev/fd/").and_then(|n| n.strip_suffix('\n')).unwrap_or_default();
        assert!(number.parse::<u16>().is_ok(), "{words}");
        assert!(environment.contains("PATH="), "{environment}");
        for secret in [KEY, "an-address", "a question of one's own"] {
            assert!(!environment.contains(secret), "{environment}");
        }
    }

    /// It has said all it can say, but it does not end.
    #[test]
    fn a_program_that_closes_its_output_and_stays_is_ended() {
        for late in [true, false] {
            let net = through(&["/bin/sh", "-c", "exec >&- 2>&-; sleep 600"], if late { Duration::from_secs(1) } else { LONG });
            let (cancel, (tell, told)) = (Cancel::new(), channel());
            let flag = cancel.clone();
            thread::spawn(move || tell.send(net.send(&get("http://127.0.0.1:1/".into()).done(), &flag)));
            if !late {
                assert!(told.recv_timeout(Duration::from_millis(500)).is_err(), "it did not wait for the end");
                cancel.cancel();
            }
            assert_eq!(told.recv_timeout(WAIT), Ok(Err(if late { NetError::TimedOut } else { NetError::Cancelled })));
        }
    }

    /// The program writes its own process id and then never ends, nor does what it started.
    #[test]
    fn a_cancelled_or_late_program_is_killed_and_reaped() {
        let dir = TempDir::new("net-kill");
        for (n, late) in [false, true].into_iter().enumerate() {
            let file = dir.join(format!("pid{n}"));
            // The second program holds the pipes open too, and only the group's end ends it.
            let script = format!("sleep 600 & echo $$ $! > '{0}.new'; mv '{0}.new' '{0}'; wait", file.display());
            let net = through(&["/bin/sh", "-c", &script], if late { Duration::from_secs(2) } else { LONG });
            let cancel = Cancel::new();
            let flag = cancel.clone();
            let asked = thread::spawn(move || net.send(&post("http://127.0.0.1:1/".into(), &bytes(300_000)).done(), &flag));
            if !late {
                while !file.exists() {
                    assert!(!asked.is_finished());
                    thread::sleep(Duration::from_millis(5));
                }
                cancel.cancel();
            }
            assert_eq!(asked.join().unwrap(), Err(if late { NetError::TimedOut } else { NetError::Cancelled }));
            // On a very busy machine the limit can come before the script's first line.
            let Ok(pids) = std::fs::read_to_string(&file) else { continue };
            let pids: Vec<libc::pid_t> = pids.split_whitespace().map(|p| p.parse().unwrap()).collect();
            // SAFETY: signal 0 only asks whether the process is there.
            let there = |pid| unsafe { libc::kill(pid, 0) } == 0;
            assert!(!there(pids[0]), "the program is still there, or was not reaped");
            // The other one is reaped by the system, a moment later.
            let end = Instant::now() + WAIT;
            while there(pids[1]) {
                assert!(Instant::now() < end, "what the program started is still there");
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    #[test]
    fn no_curlrc_and_no_proxy_for_this_pc_and_the_own_network() {
        let Some(net) = net(WAIT) else { return };
        let dir = TempDir::new("net-curlrc");
        std::fs::write(dir.join(".curlrc"), "header = \"X-From-Curlrc: 1\"\n").unwrap();
        let (server, proxy) = (Server::saying(ok(b"direct")), Server::saying(ok(b"proxy")));
        let to = OsString::from(proxy.url(""));
        let environment = vec![("CURL_HOME", dir.as_os_str().to_owned()), ("http_proxy", to.clone()), ("https_proxy", to.clone()), ("HTTPS_PROXY", to.clone()), ("ALL_PROXY", to), ("NO_PROXY", "".into()), ("no_proxy", "".into())];
        let net = NetTransport { environment, ..net };
        assert_eq!(net.send(&get(server.url("/")).done(), &Cancel::new()).expect("an answer").body, b"direct");
        assert_eq!(server.one_request().header("X-From-Curlrc"), None);
        assert!(proxy.raw.try_recv().is_err(), "the proxy was asked");
        // An address in the own network: this curl connects to the test's server in its place (`--connect-to`), so
        // nothing is sent into the network.
        let to_the_server = format!("exec curl \"$@\" --connect-to '::{}'", server.addr);
        let here = NetTransport { program: Some(["/bin/sh", "-c", &to_the_server, "sh"].map(OsString::from).to_vec()), ..net.clone() };
        for url in ["http://192.168.1.20:8080/", "http://10.0.0.7/", "http://[fd00::1]:8080/"] {
            let r = Draft { place: Place::YourNetwork, ..get(url.into()) };
            assert_eq!(here.send(&r.done(), &Cancel::new()).expect("an answer").body, b"direct", "{url}");
            assert!(url.contains(server.one_request().header("Host").unwrap()), "{url}");
        }
        // Over https, to a port where nobody listens: no connection, and the proxy is not asked for one.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let taken = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let to_nobody = format!("exec curl \"$@\" --connect-to '::{}'", taken.local_addr().unwrap());
        let nobody = NetTransport { program: Some(["/bin/sh", "-c", &to_nobody, "sh"].map(OsString::from).to_vec()), ..net.clone() };
        for url in ["https://192.168.1.20:8443/", "https://10.0.0.7/", "https://[fd00::1]/"] {
            let r = Draft { place: Place::YourNetwork, ..get(url.into()) };
            assert_eq!(nobody.send(&r.done(), &Cancel::new()), Err(NetError::NoConnection), "{url}");
        }
        assert!(proxy.raw.try_recv().is_err(), "the proxy was asked");
        // The same settings do reach a proxy for an address elsewhere, so the checks above mean something.
        assert_eq!(net.send(&get("http://example.test/".into()).done(), &Cancel::new()).expect("an answer").body, b"proxy");
        assert!(proxy.one_request().line.starts_with("GET http://example.test/ "));
        net.send(&get("https://example.test/".into()).done(), &Cancel::new()).expect_err("no TLS there");
        assert!(proxy.one_request().line.starts_with("CONNECT example.test:443 "));
    }
}

// --- rule 150: certificates ---------------------------------------------------------------------

/// A TLS server of `openssl`, with certificates made for the test. No certificate store is touched: on
/// Linux and macOS curl is given the test's own authority, on Windows the request accepts one that is
/// unknown (in tests only), so that each other fault of a certificate is seen by itself.
mod tls {
    use super::*;
    use crate::testenv::TempDir;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::Mutex;

    const CONFIG: &str = "\
[ca]
default_ca = d
[d]
database = index.txt
serial = serial
new_certs_dir = .
certificate = ca.pem
private_key = ca.key
default_md = sha256
policy = p
unique_subject = no
[p]
commonName = supplied
[req]
distinguished_name = dn
prompt = no
x509_extensions = root
[dn]
commonName = TMOP test authority
[root]
basicConstraints = critical,CA:TRUE
keyUsage = critical,keyCertSign,cRLSign
subjectKeyIdentifier = hash
[here]
basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature,keyEncipherment
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
extendedKeyUsage = serverAuth
subjectAltName = IP:127.0.0.1
[elsewhere]
basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature,keyEncipherment
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
extendedKeyUsage = serverAuth
subjectAltName = DNS:example.test,IP:127.0.0.2
";

    /// The first `openssl` that can say which port the system gave it (OpenSSL 1.1.1 and later).
    fn openssl() -> Option<PathBuf> {
        let mut places = vec![PathBuf::from("openssl")];
        if cfg!(windows) {
            // The one of Git for Windows. A native build does not answer while its input is a pipe.
            places = vec![r"C:\Program Files\Git\usr\bin\openssl.exe".into()];
        }
        if cfg!(target_os = "macos") {
            places.push("/opt/homebrew/bin/openssl".into());
        }
        places.into_iter().find(|p| {
            let version = Command::new(p).arg("version").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            version.starts_with("OpenSSL ") && !version.starts_with("OpenSSL 1.0") && !version.starts_with("OpenSSL 1.1.0")
        })
    }

    struct Authority {
        dir: TempDir,
        openssl: PathBuf,
    }

    impl Authority {
        /// `None` (and a line that says so) without `openssl`.
        fn new() -> Option<Authority> {
            let found = openssl();
            if !testenv::check(testenv::OPENSSL, found.is_none().then_some("no openssl 1.1.1 or later here")) {
                return None;
            }
            let a = Authority { dir: TempDir::new("net-tls"), openssl: found? };
            for (name, text) in [("c.cnf", CONFIG), ("index.txt", ""), ("serial", "01\n")] {
                std::fs::write(a.dir.join(name), text).unwrap();
            }
            a.run("req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 2 -config c.cnf");
            a.run("req -new -newkey rsa:2048 -nodes -keyout server.key -out server.csr -config c.cnf");
            Some(a)
        }

        fn run(&self, arguments: &str) {
            let out = Command::new(&self.openssl).args(arguments.split(' ')).current_dir(&*self.dir).stdin(Stdio::null()).output().unwrap();
            assert!(out.status.success(), "openssl {arguments}: {}", String::from_utf8_lossy(&out.stderr));
        }

        /// A certificate with the names of that section of the config.
        fn certificate(&self, names: &str, validity: &str) -> String {
            let file = format!("{names}-{}.pem", validity.len());
            self.run(&format!("ca -batch -notext -config c.cnf -in server.csr -out {file} -extensions {names} {validity}"));
            file
        }

        fn serve(&self, certificate: &str, more: &[&str]) -> TlsServer {
            TlsServer::start(&self.openssl, &self.dir, certificate, more)
        }

        /// The transport that trusts this authority.
        fn trusted(&self, net: &NetTransport) -> NetTransport {
            #[cfg(unix)]
            return NetTransport { environment: vec![("CURL_CA_BUNDLE", self.dir.join("ca.pem").into_os_string())], ..net.clone() };
            #[cfg(windows)]
            return NetTransport { any_issuer: true, ..net.clone() };
        }
    }

    /// `openssl s_server` for one connection, which sends its authority's certificate too. It writes what it decrypts to its standard output, and sends
    /// what it reads from its standard input.
    struct TlsServer {
        child: Child,
        port: u16,
        output: Arc<Mutex<Vec<u8>>>,
        reader: Option<thread::JoinHandle<()>>,
    }

    impl TlsServer {
        fn start(openssl: &Path, dir: &Path, certificate: &str, more: &[&str]) -> TlsServer {
            let mut child = Command::new(openssl)
                .args(["s_server", "-accept", "127.0.0.1:0", "-naccept", "1", "-key", "server.key", "-cert", certificate, "-cert_chain", "ca.pem"])
                .args(more)
                .current_dir(dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let output = Arc::new(Mutex::new(Vec::new()));
            let (mut from, to) = (child.stdout.take().unwrap(), output.clone());
            let reader = thread::spawn(move || {
                let mut part = [0; 4096];
                while let Ok(n @ 1..) = from.read(&mut part) {
                    to.lock().unwrap().extend_from_slice(&part[..n]);
                }
            });
            let mut server = TlsServer { child, port: 0, output, reader: Some(reader) };
            server.port = server.wait_for(|text| {
                let line = text.lines().find_map(|l| l.strip_prefix("ACCEPT "))?;
                text.contains(&format!("{line}\n")).then_some(())?;
                line.trim().rsplit(':').next()?.parse().ok()
            });
            server
        }

        fn text(&self) -> String {
            String::from_utf8_lossy(&self.output.lock().unwrap()).replace("\r\n", "\n")
        }

        fn wait_for<T>(&self, find: impl Fn(&str) -> Option<T>) -> T {
            let end = Instant::now() + WAIT;
            loop {
                let text = self.text();
                if let Some(found) = find(&text) {
                    return found;
                }
                assert!(Instant::now() < end, "openssl said only: {text}");
                thread::sleep(Duration::from_millis(5));
            }
        }

        /// Asks it while it answers, and gives the result with all it wrote.
        fn ask(mut self, net: &NetTransport, body: &str) -> (Result<Incoming, NetError>, String) {
            let url = format!("https://127.0.0.1:{}/v1/models", self.port);
            let (net, r) = (net.clone(), if body.is_empty() { get(url) } else { post(url, body.as_bytes()) });
            let line = format!("{} /v1/models HTTP/1.1\n", r.method);
            let asked = thread::spawn(move || net.send(&r.done(), &Cancel::new()));
            let mut input = self.child.stdin.take().unwrap();
            while !asked.is_finished() {
                if self.text().contains(&line) && self.text().contains(&format!("\n\n{body}")) {
                    let _ = input.write_all(&ok(b"through TLS"));
                    let _ = input.flush();
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            let got = asked.join().unwrap();
            // All it wrote is there once it has ended.
            let _ = self.child.kill();
            let _ = self.reader.take().unwrap().join();
            (got, self.text())
        }
    }

    impl Drop for TlsServer {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[test]
    fn only_a_right_certificate_gets_the_request() {
        let Some(net) = net(WAIT) else { return };
        let Some(authority) = Authority::new() else { return };
        let trusted = authority.trusted(&net);
        let right = authority.certificate("here", "-days 1");
        let elsewhere = authority.certificate("elsewhere", "-days 1");
        let expired = authority.certificate("here", "-startdate 20200101000000Z -enddate 20200201000000Z");

        // The same certificate, and a server that would also read one of the client, if it had one.
        // More than one TLS record holds.
        let question = format!("{}, the end", "a question ".repeat(3_000));
        for (more, body) in [(&[][..], ""), (&["-verify", "1"], ""), (&[], &question)] {
            let (got, seen) = authority.serve(&right, more).ask(&trusted, body);
            let got = got.unwrap_or_else(|e| panic!("{e:?} {more:?}: {seen}"));
            assert_eq!((got.status, got.body.as_slice()), (200, &b"through TLS"[..]));
            assert!(seen.contains(KEY), "the check below would not see a key: {seen}");
        }
        for (what, certificate, net) in [("unknown authority", &right, &net), ("another host", &elsewhere, &trusted), ("expired", &expired, &trusted)] {
            let (got, seen) = authority.serve(certificate, &[]).ask(net, "");
            assert_eq!(got, Err(NetError::NoConnection), "{what}");
            assert!(!seen.contains(KEY) && !seen.contains("/v1/models"), "{what}: {seen}");
        }
    }
}
