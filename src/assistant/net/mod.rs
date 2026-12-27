//! The network behind [`Transport`]: one request, one whole response (#342). Windows uses WinHTTP
//! ([`winhttp`]); Linux and macOS run `curl` ([`curl`]), since TMOP has no TLS code of its own.
//! Rules 140 to 153.
//!
//! Nothing in TMOP calls it yet, only the measurement program `examples/assistant_eval`. It does not
//! decide whether an address may be used, or whether a key may go to it: that is for the caller to settle before a request is made.

#[cfg(any(unix, test))]
mod curl;
#[cfg(windows)]
mod winhttp;

#[cfg(test)]
mod tests;

use super::provider::{Incoming, NetError, Outgoing, Transport, MAX_RESPONSE_BYTES};
use crate::mcp::Cancel;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// The most time until a connection (with TLS) stands.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest total time; a longer one is cut to this.
const LONGEST: Duration = Duration::from_secs(24 * 60 * 60);
/// How often a wait looks at the cancel flag.
const LOOK: Duration = Duration::from_millis(50);
/// The longest address and the longest header. An older `curl` reads lines of up to 100 KB.
const MAX_LINE: usize = 32 * 1024;

/// The real network. One value can send any number of requests, also at the same time.
#[derive(Clone, Debug)]
pub struct NetTransport {
    total: Duration,
    connect: Duration,
    max_bytes: usize,
    /// What a test runs in place of the `curl` in PATH: a program and its first arguments.
    #[cfg(all(unix, test))]
    program: Option<Vec<std::ffi::OsString>>,
    /// What a test adds to the environment, as if TMOP had been started with it.
    #[cfg(all(unix, test))]
    environment: Vec<(&'static str, std::ffi::OsString)>,
    /// `curl` starts only once a test lets go of this.
    #[cfg(all(unix, test))]
    held: std::sync::Arc<std::sync::Mutex<()>>,
    /// A test's own certificates come from nobody Windows knows. Every other fault of one still counts.
    #[cfg(all(windows, test))]
    any_issuer: bool,
}

impl NetTransport {
    /// `total` is the most time one request may take, from the start to the last byte.
    pub fn new(total: Duration) -> Self {
        Self {
            total: total.min(LONGEST),
            connect: CONNECT_TIMEOUT,
            max_bytes: MAX_RESPONSE_BYTES,
            #[cfg(all(unix, test))]
            program: None,
            #[cfg(all(unix, test))]
            environment: Vec::new(),
            #[cfg(all(unix, test))]
            held: Default::default(),
            #[cfg(all(windows, test))]
            any_issuer: false,
        }
    }
}

impl Transport for NetTransport {
    fn send(&self, r: &Outgoing, cancel: &Cancel) -> Result<Incoming, NetError> {
        let loopback = check(r)?;
        let watch = Watch { cancel, end: Instant::now() + self.total };
        watch.check()?;
        #[cfg(windows)]
        return winhttp::send(self, r, loopback, &watch);
        #[cfg(unix)]
        return curl::send(self, r, loopback, &watch);
    }
}

/// The cancel flag and the end of the total time.
struct Watch<'a> {
    cancel: &'a Cancel,
    end: Instant,
}

impl Watch<'_> {
    fn check(&self) -> Result<(), NetError> {
        if self.cancel.is_cancelled() {
            Err(NetError::Cancelled)
        } else if Instant::now() >= self.end {
            Err(NetError::TimedOut)
        } else {
            Ok(())
        }
    }

    /// The next message, or `None` when no more can come. Looks at the flag and the clock before each
    /// message too, so a server that keeps sending does not hold off either.
    fn next<T>(&self, from: &Receiver<T>) -> Result<Option<T>, NetError> {
        loop {
            self.check()?;
            match from.recv_timeout(LOOK) {
                Ok(m) => return Ok(Some(m)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
            }
        }
    }
}

/// Adds a part of the body, or refuses it when the body would pass the limit.
fn take(body: &mut Vec<u8>, part: &[u8], max: usize) -> Result<(), NetError> {
    if part.len() > max.saturating_sub(body.len()) {
        return Err(NetError::TooLarge);
    }
    body.extend_from_slice(part);
    Ok(())
}

/// How long the body says it is, from all values of `Transfer-Encoding` and `Content-Length`. An error where
/// a part could pass for the whole: with both, with an encoding that is not just `chunked`, with lengths that
/// differ or are no number. WinHTTP and curl take each of these in one way or another, and then do not
/// always notice the end of a connection. RFC 9112, 6.1 and 6.3, lets a client treat them as an error.
fn framing(encodings: &[String], lengths: &[String]) -> Result<Option<u64>, NetError> {
    match (encodings, lengths) {
        ([], []) => Ok(None),
        ([one], []) if one.trim().eq_ignore_ascii_case("chunked") => Ok(None),
        ([], [first, more @ ..]) if more.iter().all(|m| m.trim() == first.trim()) => Some(first.trim()).filter(|v| v.bytes().all(|b| b.is_ascii_digit())).and_then(|v| v.parse().ok()).map(Some).ok_or(NetError::NotHttp),
        _ => Err(NetError::NotHttp),
    }
}

/// Whether the request can be written as it is, and whether it goes to this PC. An `Endpoint` lets
/// through nothing that fails here, except a few odd ways to write an address.
fn check(r: &Outgoing) -> Result<bool, NetError> {
    let token = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let value = |s: &str| s.len() <= MAX_LINE && s.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
    // `HEAD` has an answer without the body it announces; nothing here needs it, so it is not handled.
    let method = matches!(r.method, "GET" | "POST");
    let url = r.url.len() <= MAX_LINE && r.url.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'\\' | b'#'));
    if !url || !method || !r.headers.iter().all(|(n, v)| token(n) && value(&v.expose())) {
        return Err(NetError::NotSent);
    }
    let rest = ["http://", "https://"].iter().find_map(|s| r.url.get(..s.len()).filter(|p| p.eq_ignore_ascii_case(s)).map(|_| &r.url[s.len()..]));
    let rest = rest.ok_or(NetError::NotSent)?;
    let path = rest.split('?').next().unwrap_or_default();
    // WinHTTP takes these out of a path, so they would not go out as written.
    if path.split('/').skip(1).any(|part| matches!(part, "." | "..")) {
        return Err(NetError::NotSent);
    }
    is_loopback(path.split('/').next().unwrap_or_default()).ok_or(NetError::NotSent)
}

/// Whether `host[:port]` is this PC: `127.0.0.0/8`, `::1` or `localhost`. `None`: not a host this
/// takes. That includes every other way to write this PC that is known here, since it would count as
/// remote and still go to this PC: numbers that systems read as an address (`127.1`, `0x7f000001`), a
/// percent sign (curl decodes it, WinHTTP does not), `0.0.0.0` and `::`, and `localhost.` and
/// `a.localhost`, which some systems look up at a name server. A name that a name server gives an
/// address of this PC is not seen.
fn is_loopback(authority: &str) -> Option<bool> {
    // Digits only, as `parse` takes a plus sign too; 0 would mean the default port to WinHTTP.
    let number = |p: &str| p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|p| p > 0);
    let port = |p: &str| p.is_empty() || p.strip_prefix(':').is_some_and(number);
    if let Some(v6) = authority.strip_prefix('[') {
        let (host, rest) = v6.split_once(']')?;
        let ip: Ipv6Addr = host.parse().ok()?;
        let v4 = ip.to_ipv4_mapped();
        if !port(rest) || ip.is_unspecified() || v4.is_some_and(|v4| v4.is_unspecified()) {
            return None;
        }
        return Some(ip.is_loopback() || v4.is_some_and(|v4| v4.is_loopback()));
    }
    let (host, rest) = authority.split_at(authority.find(':').unwrap_or(authority.len()));
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_')) || !port(rest) {
        return None;
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return (!ip.is_unspecified()).then(|| ip.is_loopback());
    }
    if host.eq_ignore_ascii_case("localhost") {
        return Some(true);
    }
    let last = host.trim_end_matches('.').rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    let number = match last.strip_prefix("0x") {
        Some(hex) => hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => last.bytes().all(|b| b.is_ascii_digit()),
    };
    (!number && last != "localhost").then_some(false)
}
