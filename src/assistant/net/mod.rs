//! The network behind [`Transport`]: one request, one whole response (#342). Windows uses WinHTTP
//! ([`winhttp`]); Linux and macOS run `curl` ([`curl`]), since TMOP has no TLS code of its own.
//! Rules 140 to 149.
//!
//! Nothing calls it yet. It does not decide whether an address may be used, or whether a key may go
//! to it: that is for the caller to settle before a request is made.

#[cfg(any(unix, test))]
mod curl;
#[cfg(windows)]
mod winhttp;

#[cfg(test)]
mod tests;

use super::provider::{Incoming, NetError, Outgoing, Transport, MAX_RESPONSE_BYTES};
use crate::mcp::Cancel;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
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
    /// The program and what goes before its own arguments.
    #[cfg(unix)]
    curl: Vec<std::ffi::OsString>,
}

impl NetTransport {
    /// `total` is the most time one request may take, from the start to the last byte.
    pub fn new(total: Duration) -> Self {
        Self {
            total: total.min(LONGEST),
            connect: CONNECT_TIMEOUT,
            max_bytes: MAX_RESPONSE_BYTES,
            #[cfg(unix)]
            curl: vec!["curl".into()],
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

/// Whether the request can be written as it is, and whether it goes to this PC. An `Endpoint` lets
/// through nothing that fails here, except a few odd ways to write an address.
fn check(r: &Outgoing) -> Result<bool, NetError> {
    let token = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let value = |s: &str| s.len() <= MAX_LINE && s.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
    let url = r.url.len() <= MAX_LINE && r.url.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'\\' | b'#'));
    if !url || !token(r.method) || !r.headers.iter().all(|(n, v)| token(n) && value(&v.expose())) {
        return Err(NetError::NoConnection);
    }
    let rest = ["http://", "https://"].iter().find_map(|s| r.url.get(..s.len()).filter(|p| p.eq_ignore_ascii_case(s)).map(|_| &r.url[s.len()..]));
    let rest = rest.ok_or(NetError::NoConnection)?;
    let path = rest.split('?').next().unwrap_or_default();
    // WinHTTP takes these out of a path, so they would not go out as written.
    if path.split('/').skip(1).any(|part| matches!(part, "." | "..")) {
        return Err(NetError::NoConnection);
    }
    is_loopback(path.split('/').next().unwrap_or_default()).ok_or(NetError::NoConnection)
}

/// Whether `host[:port]` is this PC: `127.0.0.0/8`, `::1` or `localhost`. `None`: not a host this
/// takes. That includes numbers that systems read as an address without them being written as one
/// (`127.1`, `0x7f000001`): one would count as remote here and still go to this PC.
fn is_loopback(authority: &str) -> Option<bool> {
    let port = |p: &str| p.is_empty() || p.strip_prefix(':').is_some_and(|p| p.parse::<u16>().is_ok());
    if let Some(v6) = authority.strip_prefix('[') {
        let (host, rest) = v6.split_once(']')?;
        let ip: Ipv6Addr = host.parse().ok()?;
        return port(rest).then(|| ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback()));
    }
    let (host, rest) = authority.split_at(authority.find(':').unwrap_or(authority.len()));
    if host.is_empty() || host.contains('@') || !port(rest) {
        return None;
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return Some(IpAddr::V4(ip).is_loopback());
    }
    let last = host.trim_end_matches('.').rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    let number = !last.is_empty() && (last.bytes().all(|b| b.is_ascii_digit()) || last.starts_with("0x"));
    (!number).then(|| host.eq_ignore_ascii_case("localhost"))
}
