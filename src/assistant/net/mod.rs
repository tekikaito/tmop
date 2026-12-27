//! The network behind [`Transport`]: one request, one whole response (#342). Windows uses WinHTTP
//! ([`winhttp`]); Linux and macOS run `curl` ([`curl`]), since TMOP has no TLS code of its own.
//! Rules 140 to 153.
//!
//! The Test of Settings, Assistant uses it, and the measurement program `examples/assistant_eval`. Whether an address may
//! be used, and whether a key may go to it, is settled before: an [`Outgoing`] exists only for an address that
//! was checked. [`super::connect`] is the way in.

#[cfg(any(unix, test))]
mod curl;
#[cfg(windows)]
mod winhttp;

#[cfg(test)]
mod tests;

use super::address::{Address, Place};
use super::provider::{Incoming, NetError, Outgoing, Transport, MAX_RESPONSE_BYTES};
use crate::mcp::Cancel;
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
        check(r)?;
        let watch = Watch { cancel, end: Instant::now() + self.total };
        watch.check()?;
        #[cfg(windows)]
        return winhttp::send(self, r, &watch);
        #[cfg(unix)]
        return curl::send(self, r, &watch);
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

/// Whether a request goes past any proxy (rule 142): to this PC and in the person's own network. A proxy would
/// see what is asked and, over plain http, the key.
fn direct(r: &Outgoing) -> bool {
    match r.place() {
        Place::ThisPc | Place::YourNetwork => true,
        Place::Internet => false,
    }
}

/// Whether the request can be written as it is (rule 148). An `Endpoint` makes none that fails here, but for a
/// key that is too long. The host is looked at once more, and only to refuse: what decides about the proxy is
/// the place that came with the request.
fn check(r: &Outgoing) -> Result<(), NetError> {
    let token = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let value = |s: &str| s.len() <= MAX_LINE && s.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
    // `HEAD` has an answer without the body it announces; nothing here needs it, so it is not handled.
    let method = matches!(r.method(), "GET" | "POST");
    let url = r.url().len() <= MAX_LINE && r.url().bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'\\' | b'#'));
    if !url || !method || !r.headers().iter().all(|(n, v)| token(n) && value(&v.expose())) {
        return Err(NetError::NotSent);
    }
    let (scheme, rest) = r.url().split_once("://").ok_or(NetError::NotSent)?;
    let path = rest.split('?').next().unwrap_or_default();
    // WinHTTP takes these out of a path, so they would not go out as written.
    if path.split('/').skip(1).any(|part| matches!(part, "." | "..")) {
        return Err(NetError::NotSent);
    }
    let host = path.split('/').next().unwrap_or_default();
    match Address::parse(&format!("{scheme}://{host}")) {
        Ok(a) if a.place() == r.place() => Ok(()),
        _ => Err(NetError::NotSent),
    }
}
