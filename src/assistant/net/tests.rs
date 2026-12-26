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

fn ok(body: &[u8]) -> Vec<u8> {
    let mut all = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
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

fn post(url: String, body: &[u8]) -> Outgoing {
    let headers = vec![("Content-Type", HeaderValue::Plain("application/json")), ("Authorization", HeaderValue::Bearer(Secret::new(KEY)))];
    Outgoing { method: "POST", url, headers, body: body.to_vec() }
}

fn get(url: String) -> Outgoing {
    Outgoing { method: "GET", url, headers: vec![("Authorization", HeaderValue::Bearer(Secret::new(KEY)))], body: Vec::new() }
}

/// What a request to a server that gives this answer comes to.
fn outcome(net: &NetTransport, answer: impl Into<Vec<u8>>) -> Result<Incoming, NetError> {
    let server = Server::saying(answer);
    let got = net.send(&post(server.url("/v1/chat/completions"), b"{}"), &Cancel::new());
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
        let got = net.send(&post(server.url("/v1/chat/completions"), &question), &Cancel::new()).expect("an answer");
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
        net.send(&r, &Cancel::new()).expect("an answer");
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
fn the_address_is_used_as_written() {
    let Some(net) = net(WAIT) else { return };
    let server = Server::saying(ok(b"{}"));
    let path = "/v1/a%20b/%2e/..c/{x,y}/[1-3]/?q=/../%2F&r=[z]{a,b}";
    net.send(&get(server.url(path)), &Cancel::new()).expect("an answer");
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
    assert_eq!(net.send(&get(server.url("/")), &Cancel::new()).expect("an answer").body, b"six");
    server.one_request();
}

// --- rule 141: no redirect, no sign-in by itself ------------------------------------------------

#[test]
fn a_redirect_is_not_followed() {
    let Some(net) = net(WAIT) else { return };
    for status in [301, 302, 303, 307, 308] {
        let other = Server::saying(ok(b"followed"));
        let server = Server::saying(format!("HTTP/1.1 {status} Moved\r\nLocation: {}\r\nContent-Length: 4\r\n\r\nmove", other.url("/v1")));
        let got = net.send(&post(server.url("/v1"), b"{}"), &Cancel::new()).expect("an answer");
        assert_eq!(got, Incoming { status, body: b"move".to_vec() });
        server.one_request();
        assert!(other.raw.try_recv().is_err(), "{status} was followed");
    }
}

#[test]
fn a_demand_for_a_sign_in_is_an_answer() {
    let Some(net) = net(WAIT) else { return };
    for scheme in ["Negotiate", "NTLM", "Basic realm=\"x\""] {
        let got = outcome(&net, format!("HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: {scheme}\r\nSet-Cookie: a=b\r\nContent-Length: 2\r\n\r\nno"));
        assert_eq!(got, Ok(Incoming { status: 401, body: b"no".to_vec() }), "{scheme}");
    }
}

// --- rules 142 and 148: where a request may go --------------------------------------------------

#[test]
fn loopback_is_what_is_written_as_loopback() {
    for this_pc in ["127.0.0.1", "127.0.0.1:11434", "127.9.8.7:1", "localhost", "LocalHost:80", "[::1]", "[::1]:8080", "[0:0:0:0:0:0:0:1]", "[::ffff:127.0.0.1]:1"] {
        assert_eq!(is_loopback(this_pc), Some(true), "{this_pc}");
    }
    for other in ["128.0.0.1", "10.0.0.1:80", "0.0.0.0", "example.test", "localhost.example.test", "127.0.0.1.example.test", "xlocalhost", "[::2]:80", "[fe80::1]", "a1.b2"] {
        assert_eq!(is_loopback(other), Some(false), "{other}");
    }
    for odd in ["", ":80", "127.1", "2130706433", "0x7f.1", "0x7f000001", "127.0.0.01", "127.0.0.1.", "1.2.3.256", "a@127.0.0.1", "a@example.test", "localhost@example.test", "localhost:80@example.test", "localhost:", "localhost:x", "localhost:99999", "[::1", "[::1]x", "[::1%1]", "::1"] {
        assert_eq!(is_loopback(odd), None, "{odd}");
    }
}

#[test]
fn a_request_that_cannot_be_written_goes_nowhere() {
    let server = Server::saying(ok(b"{}"));
    let net = NetTransport::new(WAIT);
    let good = post(server.url("/v1"), b"{}");
    let with = |change: &dyn Fn(&mut Outgoing)| {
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
        with(&|r| r.url = String::new()),
        with(&|r| r.url = "http://".into()),
        with(&|r| r.url = format!("ftp://{}/", server.addr)),
        with(&|r| r.url = format!("file://{}/", server.addr)),
        with(&|r| r.url = server.addr.to_string()),
        with(&|r| r.url = format!("http://name:word@{}/", server.addr)),
        with(&|r| r.url = format!("http://localhost\\@{}/", server.addr)),
        with(&|r| r.url = server.url("/v1#part")),
        with(&|r| r.url = server.url("/v1/../x")),
        with(&|r| r.url = server.url("/v1/.")),
        with(&|r| r.url = server.url("/v1 x")),
        with(&|r| r.url = server.url("/v1\r\nX-Second: 1")),
        with(&|r| r.url = server.url("/\u{e4}")),
        with(&|r| r.url = server.url(&format!("/{}", "a".repeat(MAX_LINE)))),
    ];
    for r in bad {
        assert_eq!(net.send(&r, &Cancel::new()), Err(NetError::NoConnection), "{r:?}");
    }
    assert!(server.raw.try_recv().is_err(), "something was sent");
}

#[cfg(windows)]
#[test]
fn no_proxy_is_asked_for_this_pc() {
    use windows::Win32::Networking::WinHttp::{WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY};
    assert_eq!(winhttp::access_type(true), WINHTTP_ACCESS_TYPE_NO_PROXY);
    assert_eq!(winhttp::access_type(false), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY);
}

// --- rule 143: the key --------------------------------------------------------------------------

#[test]
fn an_https_address_gets_nothing_in_the_clear() {
    let Some(net) = net(WAIT) else { return };
    let server = Server::new(|_| {});
    // This server never answers a TLS greeting, so the connection has to end by the connection limit,
    // long before the total time.
    let net = NetTransport { connect: Duration::from_secs(1), total: LONG, ..net };
    let start = Instant::now();
    assert_eq!(net.send(&post(format!("https://{}/v1", server.addr), b"question"), &Cancel::new()), Err(NetError::TimedOut));
    assert!(start.elapsed() < LONG / 2, "only the total time ended it");
    let sent: Vec<u8> = server.raw.try_iter().flatten().collect();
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
    assert_eq!(net.send(&post(format!("https://{addr}/v1"), b"{}"), &Cancel::new()), Err(NetError::NoConnection));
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
    let asked = thread::spawn(move || net.send(&r, &Cancel::new()));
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
        if parent == Some(std::process::id().to_string()) && line.ends_with(b"curl\0-q\0-K\0-\0") {
            assert!(!environment.is_empty());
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
        assert_eq!(NetTransport::new(WAIT).send(&get(server.url("/")), &cancel), Err(NetError::Cancelled));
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
    let asked = thread::spawn(move || net.send(&r, &flag));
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
    assert_eq!(net.send(&get(server.url("/")), &cancel), Err(NetError::Cancelled));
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
        assert_eq!(net.send(&get(server.url("/")), &Cancel::new()), Err(NetError::TimedOut), "{size}");
    }
}

#[test]
fn a_server_that_never_answers_runs_into_the_total_time() {
    let Some(net) = net(Duration::from_secs(1)) else { return };
    let server = Server::new(|s| drop(s.read(&mut [0; 16])));
    assert_eq!(net.send(&post(server.url("/v1"), b"{}"), &Cancel::new()), Err(NetError::TimedOut));
    server.one_request();
    assert_eq!(NetTransport::new(Duration::ZERO).send(&get(server.url("/")), &Cancel::new()), Err(NetError::TimedOut));
    assert!(NetTransport::new(Duration::MAX).total == LONGEST);
}

/// A model may think for long: once the connection stands, its limit is over.
#[test]
fn the_connection_limit_does_not_end_a_slow_answer() {
    let Some(net) = net(LONG) else { return };
    let net = NetTransport { connect: Duration::from_secs(1), ..net };
    let server = Server::new(|s| {
        thread::sleep(Duration::from_millis(2_500));
        let _ = s.write_all(&ok(b"slow"));
    });
    assert_eq!(net.send(&post(server.url("/v1"), b"{}"), &Cancel::new()).expect("an answer").body, b"slow");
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
    assert_eq!(net.send(&get(server.url("/")), &Cancel::new()), Err(NetError::TooLarge));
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
        assert_eq!(got, Ok(Incoming { status, body: b"{\"error\":\"x\"}".to_vec() }));
    }
}

#[test]
fn bodies_of_every_framing() {
    let Some(net) = net(WAIT) else { return };
    let whole = |status, body: &[u8]| Ok(Incoming { status, body: body.to_vec() });
    let cases: [(&str, Result<Incoming, NetError>); 8] = [
        ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n1;x=y\r\n \r\n5\r\nworld\r\n0\r\n\r\n", whole(200, b"hello world")),
        ("HTTP/1.1 200 OK\r\n\r\nuntil the end", whole(200, b"until the end")),
        ("HTTP/1.0 200 OK\r\n\r\nold", whole(200, b"old")),
        ("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n", whole(200, b"")),
        ("HTTP/1.1 204 No Content\r\n\r\n", whole(204, b"")),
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
fn what_is_not_http_is_an_error() {
    let Some(net) = net(WAIT) else { return };
    for answer in ["", "hello, this is not HTTP\r\n\r\n", "HTTP/1.1 abc OK\r\n\r\nx", "HTTP/9.9.9 200\r\n\r\n", "\0\0\0\0\0\0\0\0\0\0\0\0", "SSH-2.0-OpenSSH_9.6\r\n", "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nhello\r\n0\r\n\r\n"] {
        let got = outcome(&net, answer);
        assert!(matches!(got, Err(NetError::NotHttp | NetError::Interrupted)), "{answer:?}: {got:?}");
    }
}

#[test]
fn nobody_there_is_no_connection() {
    let Some(net) = net(WAIT) else { return };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    assert_eq!(net.send(&get(format!("http://{addr}/")), &Cancel::new()), Err(NetError::NoConnection));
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
    let text = curl::config(&r, true, Some("/dev/fd/9"), Duration::from_millis(1_200), Duration::from_secs(60));
    assert!(text.ends_with('\n') && !text.contains("never in the config"));
    let (plain, set): (Vec<&str>, Vec<&str>) = text.lines().partition(|l| !l.contains(" = "));
    assert_eq!(plain, ["silent", "no-buffer", "globoff", "path-as-is"]);
    let set: Vec<(String, String)> = set.into_iter().map(unquoted).collect();
    let all = |name: &str| set.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
    assert_eq!(all("url"), [r.url.as_str()]);
    assert_eq!(all("request"), ["POST"]);
    assert_eq!(all("proto"), ["=http,https"]);
    assert_eq!(all("noproxy"), ["*"]);
    assert_eq!(all("data-binary"), ["@/dev/fd/9"]);
    assert_eq!((all("connect-timeout"), all("max-time")), (vec!["2"], vec!["65"]));
    assert_eq!(all("write-out"), ["%{stderr}tmop-status=%{http_code}"]);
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
    // Only a request to this PC goes past a proxy; a GET has no body.
    let remote = curl::config(&get("https://example.test/".into()), false, None, WAIT, WAIT);
    assert!(!remote.contains("noproxy") && !remote.contains("data-binary") && remote.contains("\"Content-Type:\""));
}

#[test]
fn curls_words_and_exit_codes() {
    assert_eq!(curl::status("tmop-status=200"), Some(200));
    assert_eq!(curl::status("Warning: tmop-status=1\ntmop-status=404"), Some(404));
    assert_eq!(curl::status("tmop-status=000"), Some(0));
    for none in ["", "200", "tmop-status=", "tmop-status=20", "tmop-status=\u{fc}\u{fc}", "curl: unknown --write-out variable: 'stderr'"] {
        assert_eq!(curl::status(none), None, "{none}");
    }
    for (code, error) in [(28, NetError::TimedOut), (6, NetError::NoConnection), (7, NetError::NoConnection), (35, NetError::NoConnection), (60, NetError::NoConnection), (1, NetError::NotHttp), (2, NetError::NoCurl), (18, NetError::Interrupted), (52, NetError::Interrupted), (56, NetError::Interrupted), (250, NetError::Interrupted)] {
        assert_eq!(curl::error(Some(code)), error, "{code}");
    }
    assert_eq!(curl::error(None), NetError::Interrupted);
}

#[cfg(unix)]
mod with_a_program {
    use super::*;
    use crate::testenv::TempDir;
    use std::ffi::OsString;

    fn through(command: &[&str], total: Duration) -> NetTransport {
        NetTransport { curl: command.iter().map(OsString::from).collect(), ..NetTransport::new(total) }
    }

    #[test]
    fn no_curl_and_an_old_curl_are_said() {
        let server = Server::saying(ok(b"{}"));
        for command in [
            vec!["tmop-no-such-program"],
            vec!["/dev/null"],
            vec![],
            // As curl before 7.63 does: the status on standard output.
            vec!["/bin/sh", "-c", "cat >/dev/null; printf 200"],
            vec!["/bin/sh", "-c", "echo 'option --path-as-is: is unknown' >&2; exit 2"],
            vec!["/bin/sh", "-c", "exec tmop-no-such-program"],
        ] {
            for r in [post(server.url("/v1"), &bytes(300_000)), get(server.url("/v1"))] {
                assert_eq!(through(&command, WAIT).send(&r, &Cancel::new()), Err(NetError::NoCurl), "{command:?}");
            }
        }
        assert!(server.raw.try_recv().is_err());
    }

    /// The program writes its own process id and then never ends, nor does what it started.
    #[test]
    fn a_cancelled_or_late_program_is_killed_and_reaped() {
        let dir = TempDir::new("net-kill");
        for (n, late) in [false, true].into_iter().enumerate() {
            let file = dir.join(format!("pid{n}"));
            let script = format!("echo $$ > '{0}.new'; mv '{0}.new' '{0}'; sleep 600 & wait", file.display());
            let net = through(&["/bin/sh", "-c", &script], if late { Duration::from_secs(2) } else { LONG });
            let cancel = Cancel::new();
            let flag = cancel.clone();
            let asked = thread::spawn(move || net.send(&post("http://127.0.0.1:1/".into(), &bytes(300_000)), &flag));
            if !late {
                while !file.exists() {
                    assert!(!asked.is_finished());
                    thread::sleep(Duration::from_millis(5));
                }
                cancel.cancel();
            }
            assert_eq!(asked.join().unwrap(), Err(if late { NetError::TimedOut } else { NetError::Cancelled }));
            // On a very busy machine the limit can come before the script's first line.
            let Ok(pid) = std::fs::read_to_string(&file) else { continue };
            let pid: libc::pid_t = pid.trim().parse().unwrap();
            // SAFETY: signal 0 only asks whether the process is there.
            let there = unsafe { libc::kill(pid, 0) } == 0;
            assert!(!there, "process {pid} is still there");
        }
    }

    #[test]
    fn no_curlrc_and_no_proxy_for_this_pc() {
        let Some(_) = net(WAIT) else { return };
        let dir = TempDir::new("net-curlrc");
        std::fs::write(dir.join(".curlrc"), "header = \"X-From-Curlrc: 1\"\n").unwrap();
        let (server, proxy) = (Server::saying(ok(b"direct")), Server::saying(ok(b"proxy")));
        let home = format!("CURL_HOME={}", dir.display());
        let (http, all) = (format!("http_proxy={}", proxy.url("")), format!("ALL_PROXY={}", proxy.url("")));
        let net = through(&["env", &home, &http, &all, "NO_PROXY=", "curl"], WAIT);
        assert_eq!(net.send(&get(server.url("/")), &Cancel::new()).expect("an answer").body, b"direct");
        assert_eq!(server.one_request().header("X-From-Curlrc"), None);
        assert!(proxy.raw.try_recv().is_err(), "the proxy was asked");
        // The same settings do reach a proxy for an address elsewhere, so the check above means something.
        assert_eq!(net.send(&get("http://example.test/".into()), &Cancel::new()).expect("an answer").body, b"proxy");
    }
}
