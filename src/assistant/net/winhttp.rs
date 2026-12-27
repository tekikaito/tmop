//! The request through WinHTTP, in its asynchronous mode: only there a request that waits can be
//! ended from outside, by closing its handle
//! (<https://learn.microsoft.com/windows/win32/api/winhttp/nf-winhttp-winhttpclosehandle>).

use super::{direct, framing, take, NetTransport, Watch};
use crate::assistant::provider::{retry_after, Incoming, NetError, Outgoing};
use crate::engine::http::{crack, Handle};
use crate::pro::winutil::wide;
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::*;

/// Read size for the body.
const CHUNK: usize = 64 * 1024;

/// What the callback reports.
#[derive(Debug)]
enum Event {
    /// The connection stands (with TLS) and the request goes out.
    Sending,
    Sent,
    Headers,
    /// This many bytes are in the buffer; 0 at the end.
    Read(usize),
    Failed(u32),
}

/// What WinHTTP uses while the request runs. The callback holds one reference, which it gives back
/// with the last call for the handle, so nothing here goes away before WinHTTP is done with it.
struct Shared {
    events: Sender<Event>,
    body: Vec<u8>,
    buffer: UnsafeCell<Vec<u8>>,
}

// SAFETY: `buffer` is written only by WinHTTP between WinHttpReadData and the event for that read, and
// read only by `send` after that event; `Sender` and `Vec` can be shared.
unsafe impl Sync for Shared {}

unsafe extern "system" fn callback(_handle: *mut c_void, context: usize, status: u32, info: *mut c_void, len: u32) {
    let shared = context as *const Shared;
    if shared.is_null() {
        return;
    }
    let event = match status {
        WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING => {
            // SAFETY: the reference given away in `start`; this is the last call for the handle.
            drop(unsafe { Arc::from_raw(shared) });
            return;
        }
        WINHTTP_CALLBACK_STATUS_SENDING_REQUEST => Event::Sending,
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => Event::Sent,
        WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Event::Headers,
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Event::Read(len as usize),
        // SAFETY: for this status `info` points to a WINHTTP_ASYNC_RESULT.
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => Event::Failed(unsafe { info.cast::<WINHTTP_ASYNC_RESULT>().as_ref() }.map_or(0, |r| r.dwError)),
        _ => return,
    };
    // SAFETY: the callback's reference is given back only above. Nobody listens any more after a
    // cancel, and then the event is dropped.
    let _ = unsafe { &*shared }.events.send(event);
}

/// Which proxy setting a request uses: a direct one none at all, so no proxy detection either.
fn access_type(direct: bool) -> WINHTTP_ACCESS_TYPE {
    if direct {
        WINHTTP_ACCESS_TYPE_NO_PROXY
    } else {
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
    }
}

/// A session and the proxy setting it was opened with. WinHTTP itself tells only what comes of it on this PC.
struct Session {
    handle: Handle,
    #[cfg(test)]
    access: WINHTTP_ACCESS_TYPE,
}

fn session(direct: bool) -> Result<Session, NetError> {
    let access = access_type(direct);
    // SAFETY: no string is given; a null result is checked.
    let handle = unsafe { WinHttpOpen(PCWSTR::null(), access, PCWSTR::null(), PCWSTR::null(), WINHTTP_FLAG_ASYNC) };
    if handle.is_null() {
        return Err(NetError::NoConnection);
    }
    Ok(Session {
        handle: Handle(handle),
        #[cfg(test)]
        access,
    })
}

/// How far a request is.
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// No connection yet (or no TLS).
    Connecting,
    /// The request goes out, or its answer is waited for.
    Asked,
    /// The headers are here.
    Answering,
}

/// The error for a WinHTTP code.
fn error(code: u32, phase: Phase) -> NetError {
    match code {
        ERROR_WINHTTP_TIMEOUT => NetError::TimedOut,
        // For a body it means one in chunks that ends too early or is wrong.
        ERROR_WINHTTP_INVALID_SERVER_RESPONSE | ERROR_WINHTTP_HEADER_SIZE_OVERFLOW | ERROR_WINHTTP_HEADER_COUNT_EXCEEDED if phase != Phase::Answering => NetError::NotHttp,
        _ if phase == Phase::Connecting => NetError::NoConnection,
        _ => NetError::Interrupted,
    }
}

fn code(e: windows::core::Error) -> u32 {
    // The low half of an HRESULT made of a Windows error code is that code.
    e.code().0 as u32 & 0xffff
}

fn millis(d: Duration) -> i32 {
    // 0 would mean "no limit".
    d.as_millis().clamp(1, i32::MAX as u128) as i32
}

/// The handles of one request; the request is closed first, which also ends it. (In the other order
/// WinHTTP was seen to keep the session until the request is gone, so no test can tell.)
struct Handles {
    request: Handle,
    _connect: Handle,
    _session: Session,
}

/// Makes the request ready to be sent, with the callback in place.
fn open(net: &NetTransport, r: &Outgoing) -> Result<(Handles, Arc<Shared>, Receiver<Event>), NetError> {
    let failed = |_| NetError::NoConnection;
    let handle = |h: *mut c_void| if h.is_null() { Err(NetError::NoConnection) } else { Ok(Handle(h)) };
    let (host, port, path, secure) = crack(r.url()).map_err(|_| NetError::NoConnection)?;
    let (host, path, verb) = (wide(&host), wide(&path), wide(r.method()));
    // As written: WinHTTP would else escape characters in the address.
    let mut flags = WINHTTP_FLAG_ESCAPE_DISABLE | WINHTTP_FLAG_ESCAPE_DISABLE_QUERY;
    if secure {
        flags |= WINHTTP_FLAG_SECURE;
    }
    // The limits of this module are the ones that count. WinHTTP's own must not end a request before:
    // its default for the first byte of an answer is 90 seconds, too short for a slow model.
    let (connect_ms, total_ms) = (millis(net.connect), millis(net.total));
    let off = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES;

    let session = session(direct(r))?;
    // SAFETY: every string is NUL-terminated and alive for its call; null results are checked.
    unsafe {
        WinHttpSetTimeouts(session.handle.0, connect_ms, connect_ms, total_ms, total_ms).map_err(failed)?;
        WinHttpSetOption(Some(session.handle.0), WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, Some(&(total_ms as u32).to_ne_bytes())).map_err(failed)?;
        let connect = handle(WinHttpConnect(session.handle.0, PCWSTR(host.as_ptr()), port, 0))?;
        let request = handle(WinHttpOpenRequest(connect.0, PCWSTR(verb.as_ptr()), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off.to_ne_bytes())).map_err(failed)?;
        if secure {
            // A server may offer to read a client certificate. Without this that alone is an error.
            WinHttpSetOption(Some(request.0), WINHTTP_OPTION_CLIENT_CERT_CONTEXT, None).map_err(failed)?;
            #[cfg(test)]
            if net.any_issuer {
                WinHttpSetOption(Some(request.0), WINHTTP_OPTION_SECURITY_FLAGS, Some(&SECURITY_FLAG_IGNORE_UNKNOWN_CA.to_ne_bytes())).map_err(failed)?;
            }
        }
        for (name, value) in r.headers() {
            let line = wide(&format!("{name}: {}", value.expose()));
            WinHttpAddRequestHeaders(request.0, &line[..line.len() - 1], WINHTTP_ADDREQ_FLAG_ADD).map_err(failed)?;
        }

        let (events, receiver) = channel();
        let shared = Arc::new(Shared { events, body: r.body().to_vec(), buffer: UnsafeCell::new(vec![0; CHUNK]) });
        let notify = WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS;
        // The callback first: until the context is set it is called with none and does nothing. Once
        // the context is set, closing the handle always brings the call that gives the reference back.
        // A null result means "no callback before"; the value for a failure is all ones.
        if WinHttpSetStatusCallback(request.0, Some(callback), notify, 0).is_some_and(|f| f as usize == usize::MAX) {
            return Err(NetError::NoConnection);
        }
        let context = Arc::into_raw(shared.clone());
        if WinHttpSetOption(Some(request.0), WINHTTP_OPTION_CONTEXT_VALUE, Some(&(context as usize).to_ne_bytes())).is_err() {
            drop(Arc::from_raw(context));
            return Err(NetError::NoConnection);
        }
        Ok((Handles { request, _connect: connect, _session: session }, shared, receiver))
    }
}

pub(super) fn send(net: &NetTransport, r: &Outgoing, watch: &Watch) -> Result<Incoming, NetError> {
    let length = u32::try_from(r.body().len()).map_err(|_| NetError::NoConnection)?;
    let (handles, shared, events) = open(net, r)?;
    let request = handles.request.0;

    // Until the connection stands its own limit holds as well.
    let connecting = Watch { cancel: watch.cancel, end: watch.end.min(Instant::now() + net.connect) };
    let body = (!shared.body.is_empty()).then(|| shared.body.as_ptr() as *const c_void);
    // SAFETY: `shared` owns the body and lives until the handle is closed for good.
    unsafe { WinHttpSendRequest(request, None, body, length, length, Arc::as_ptr(&shared) as usize) }.map_err(|e| error(code(e), Phase::Connecting))?;

    let mut phase = Phase::Connecting;
    let mut got = Vec::new();
    let mut status = 0;
    let mut announced = None;
    let mut again = None;
    loop {
        let event = if phase == Phase::Connecting { &connecting } else { watch }.next(&events)?.ok_or(NetError::Interrupted)?;
        match event {
            Event::Sending => phase = Phase::Asked,
            Event::Sent => {
                phase = Phase::Asked;
                // SAFETY: the handle is open and the request was sent.
                unsafe { WinHttpReceiveResponse(request, std::ptr::null_mut()) }.map_err(|e| error(code(e), phase))?;
            }
            Event::Headers => {
                phase = Phase::Answering;
                status = headers(request, WINHTTP_QUERY_STATUS_CODE)?.first().and_then(|s| s.parse::<u16>().ok()).filter(|s| *s >= 100).ok_or(NetError::NotHttp)?;
                announced = framing(&headers(request, WINHTTP_QUERY_TRANSFER_ENCODING)?, &headers(request, WINHTTP_QUERY_CONTENT_LENGTH)?)?;
                // Only a hint, so one that cannot be read is none.
                again = headers(request, WINHTTP_QUERY_RETRY_AFTER).ok().and_then(|v| retry_after(v.first()?));
                read(request, &shared)?;
            }
            Event::Read(0) => break,
            Event::Read(n) => {
                // SAFETY: the read is complete, so WinHTTP does not touch the buffer now.
                let part = unsafe { &(&*shared.buffer.get())[..n.min(CHUNK)] };
                take(&mut got, part, net.max_bytes)?;
                read(request, &shared)?;
            }
            Event::Failed(code) => return Err(error(code, phase)),
        }
    }
    // WinHTTP reports a connection that closes too early as the end of the body.
    let bodiless = matches!(status, 204 | 304);
    if !bodiless && announced.is_some_and(|n| n != got.len() as u64) {
        return Err(NetError::Interrupted);
    }
    Ok(Incoming { retry_after: again, ..Incoming::new(status, got) })
}

/// Asks for the next part of the body.
fn read(request: *mut c_void, shared: &Shared) -> Result<(), NetError> {
    // SAFETY: no other read runs; the buffer has CHUNK bytes and lives until the handle is closed for good.
    unsafe { WinHttpReadData(request, (*shared.buffer.get()).as_mut_ptr().cast(), CHUNK as u32, std::ptr::null_mut()) }.map_err(|e| error(code(e), Phase::Answering))
}

/// All values of a header. One that cannot be read is an error.
fn headers(request: *mut c_void, which: u32) -> Result<Vec<String>, NetError> {
    let mut all = Vec::new();
    // Set to the next one by each call.
    let mut index = 0;
    loop {
        let mut text = [0u16; 128];
        let mut bytes = std::mem::size_of_val(&text) as u32;
        // SAFETY: `bytes` is the size of `text`; a longer value is an error.
        match unsafe { WinHttpQueryHeaders(request, which, PCWSTR::null(), Some(text.as_mut_ptr().cast()), &mut bytes, &mut index) } {
            Ok(()) => all.push(String::from_utf16_lossy(text.get(..bytes as usize / 2).unwrap_or_default())),
            Err(e) if code(e.clone()) == ERROR_WINHTTP_HEADER_NOT_FOUND => return Ok(all),
            Err(_) => return Err(NetError::NotHttp),
        }
        // There is only one status, and it has no index.
        if which == WINHTTP_QUERY_STATUS_CODE {
            return Ok(all);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::address::Place;
    use crate::assistant::provider::{HeaderValue, Secret};
    use Place::*;
    use crate::mcp::Cancel;

    fn request(url: &str, place: Place) -> Outgoing {
        Outgoing::unchecked("POST", url.into(), place, vec![("Authorization", HeaderValue::Bearer(Secret::new("made-up")))], vec![1; 1000])
    }

    fn option<T: Copy>(handle: &Handle, which: u32, mut value: T) -> T {
        let mut len = std::mem::size_of::<T>() as u32;
        // SAFETY: `len` is the size of `value`, which is a plain number or struct.
        unsafe { WinHttpQueryOption(handle.0, which, Some((&mut value as *mut T).cast()), &mut len) }.unwrap();
        value
    }

    /// What WinHTTP itself says about the handles that `send` uses. Nothing is sent.
    #[test]
    fn the_handles_have_the_settings() {
        let net = NetTransport { connect: Duration::from_secs(7), ..NetTransport::new(Duration::from_secs(600)) };
        for (url, place, access) in [
            ("http://127.0.0.1:9/", ThisPc, WINHTTP_ACCESS_TYPE_NO_PROXY),
            ("http://192.168.1.20:9/", YourNetwork, WINHTTP_ACCESS_TYPE_NO_PROXY),
            ("https://[fd00::1]/", YourNetwork, WINHTTP_ACCESS_TYPE_NO_PROXY),
            ("https://example.test/", Internet, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY),
            // The place decides, not the host.
            ("https://example.test/", YourNetwork, WINHTTP_ACCESS_TYPE_NO_PROXY),
            ("http://127.0.0.1:9/", Internet, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY),
        ] {
            let (handles, _shared, _events) = open(&net, &request(url, place)).unwrap();
            assert_eq!(handles._session.access, access, "{url}");
            for (which, ms) in [
                (WINHTTP_OPTION_RESOLVE_TIMEOUT, 7_000),
                (WINHTTP_OPTION_CONNECT_TIMEOUT, 7_000),
                (WINHTTP_OPTION_SEND_TIMEOUT, 600_000),
                (WINHTTP_OPTION_RECEIVE_TIMEOUT, 600_000),
                (WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, 600_000),
            ] {
                assert_eq!(option(&handles.request, which, 0u32), ms, "{url} {which}");
            }
            let ignored = SECURITY_FLAG_IGNORE_UNKNOWN_CA | SECURITY_FLAG_IGNORE_CERT_CN_INVALID | SECURITY_FLAG_IGNORE_CERT_DATE_INVALID | SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE;
            assert_eq!(option(&handles.request, WINHTTP_OPTION_SECURITY_FLAGS, 0u32) & ignored, 0, "{url}");
        }
    }

    #[test]
    fn codes_and_their_errors() {
        use Phase::*;
        for (at, code, expected) in [
            (Connecting, ERROR_WINHTTP_TIMEOUT, NetError::TimedOut),
            (Asked, ERROR_WINHTTP_TIMEOUT, NetError::TimedOut),
            (Answering, ERROR_WINHTTP_TIMEOUT, NetError::TimedOut),
            (Connecting, ERROR_WINHTTP_SECURE_FAILURE, NetError::NoConnection),
            (Connecting, ERROR_WINHTTP_NAME_NOT_RESOLVED, NetError::NoConnection),
            (Asked, ERROR_WINHTTP_CONNECTION_ERROR, NetError::Interrupted),
            (Asked, ERROR_WINHTTP_INVALID_SERVER_RESPONSE, NetError::NotHttp),
            (Answering, ERROR_WINHTTP_INVALID_SERVER_RESPONSE, NetError::Interrupted),
            (Asked, ERROR_WINHTTP_HEADER_SIZE_OVERFLOW, NetError::NotHttp),
        ] {
            assert_eq!(error(code, at), expected, "{code}");
        }
    }

    /// The callback gives its reference back with the last call, so nothing (the body, for one) stays
    /// in memory after a request, be it never sent or ended while it waits.
    #[test]
    fn nothing_is_kept_after_a_request() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let r = request(&format!("http://{}/", listener.local_addr().unwrap()), ThisPc);
        let net = NetTransport::new(Duration::from_secs(60));
        for sent in [false, true] {
            let (handles, shared, events) = open(&net, &r).unwrap();
            if sent {
                // SAFETY: as in `send`.
                unsafe { WinHttpSendRequest(handles.request.0, None, Some(shared.body.as_ptr().cast()), 1000, 1000, Arc::as_ptr(&shared) as usize) }.unwrap();
                let cancel = Cancel::new();
                let watch = Watch { cancel: &cancel, end: Instant::now() + net.total };
                while !matches!(watch.next(&events).unwrap().unwrap(), Event::Sending) {}
            }
            let left = Arc::downgrade(&shared);
            drop(shared);
            assert!(left.upgrade().is_some(), "WinHTTP can still use it");
            drop(handles);
            let end = Instant::now() + net.total;
            while left.strong_count() > 0 {
                assert!(Instant::now() < end, "still kept, sent: {sent}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}
