//! The system call of the Event Log source: one query on one channel, newest first, each event
//! rendered as XML, a batch at a time behind [`super::Fetch`]. Nothing here decides anything:
//! [`super::read_loop`] keeps to the cap and [`super::report`] decides the rest (#244).

use super::{xml::MAX_INPUT, Batch, Fetch, Raw, ReadError, BATCH};
use std::time::Instant;
use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS};
use windows::Win32::System::EventLog::{EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender, EvtRenderEventXml, EVT_HANDLE};

/// Closes an event log handle when dropped.
struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the handle came from EvtQuery or EvtNext and is closed once, here.
            let _ = unsafe { EvtClose(self.0) };
        }
    }
}

/// The Win32 error code of a `windows` error.
fn code(e: &windows::core::Error) -> u32 {
    let h = e.code().0 as u32;
    // HRESULT_FROM_WIN32: 0x8007xxxx.
    if h & 0xFFFF_0000 == 0x8007_0000 {
        h & 0xFFFF
    } else {
        h
    }
}

/// An open query.
struct Query {
    results: Handle,
    buf: Vec<u16>,
    began: Instant,
}

impl Fetch for Query {
    fn next(&mut self, want: usize, timeout_ms: u32) -> Result<Batch, u32> {
        let want = want.clamp(1, BATCH);
        let mut handles = [0isize; BATCH];
        let mut returned = 0u32;
        // SAFETY: `handles` has room for `want` handles; each returned one is closed below. The
        // call waits at most `timeout_ms` and then fails with ERROR_TIMEOUT.
        if let Err(e) = unsafe { EvtNext(self.results.0, &mut handles[..want], timeout_ms, 0, &mut returned) } {
            let c = code(&e);
            return if c == ERROR_NO_MORE_ITEMS.0 { Ok(Batch::End) } else { Err(c) };
        }
        let got = (returned as usize).min(want);
        let owned: Vec<Handle> = handles[..got].iter().map(|h| Handle(EVT_HANDLE(*h))).collect();
        Ok(Batch::Events(owned.iter().map(|h| render(h.0, &mut self.buf)).collect()))
    }

    fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.began.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// Reads at most `max` events of the channel at `path` matching `query`, newest first.
pub fn read(path: &str, query: &str, max: u32) -> Result<Raw, ReadError> {
    let began = Instant::now();
    let path = HSTRING::from(path);
    let q = HSTRING::from(query);
    // SAFETY: both strings outlive the call; the returned handle is owned by `Handle`.
    let results = match unsafe { EvtQuery(None, &path, &q, EvtQueryChannelPath.0 | EvtQueryReverseDirection.0) } {
        Ok(h) => Handle(h),
        Err(e) => return Err(ReadError { code: code(&e), after: 0 }),
    };
    super::read_loop(&mut Query { results, buf: vec![0; 8 * 1024], began }, max)
}

/// The event's XML, or `None` when it cannot be rendered or is larger than the decoder takes.
fn render(event: EVT_HANDLE, buf: &mut Vec<u16>) -> Option<String> {
    for _ in 0..2 {
        let mut used = 0u32;
        let mut count = 0u32;
        let bytes = (buf.len() * 2) as u32;
        // SAFETY: `buf` holds `bytes` bytes; EvtRender writes at most that many and says how many.
        let r = unsafe { EvtRender(None, event, EvtRenderEventXml.0, bytes, Some(buf.as_mut_ptr().cast()), &mut used, &mut count) };
        match r {
            Ok(()) => {
                let n = (used as usize / 2).min(buf.len());
                // The XML ends with a NUL.
                let end = buf[..n].iter().position(|c| *c == 0).unwrap_or(n);
                return Some(String::from_utf16_lossy(&buf[..end]));
            }
            Err(e) if code(&e) == ERROR_INSUFFICIENT_BUFFER.0 && (used as usize) <= MAX_INPUT * 2 => {
                buf.resize(used as usize / 2 + 1, 0);
            }
            Err(_) => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::eventlog::{decode, query, Channel, ERROR_EVT_CHANNEL_NOT_FOUND};

    /// The real call reads both channels as the user running the tests (a normal user can read
    /// them; the CI runner can), and every event it returns decodes. Nothing it returns is printed
    /// or kept.
    #[test]
    fn the_live_read_reads_both_channels_and_every_event_decodes() {
        for ch in Channel::ALL {
            let raw = read(ch.path(), &query(1), 50).unwrap_or_else(|e| panic!("{} could not be read: {}", ch.path(), super::super::reason(e)));
            assert!(raw.events.len() <= 50 && raw.stopped.is_none());
            let bad = raw.events.iter().filter(|x| !decode(x).is_ok_and(|e| e.channel == ch.path())).count();
            assert_eq!(bad, 0, "{bad} of the live events of {} did not decode or name another channel", ch.path());
        }
    }

    /// A channel that does not exist fails with ERROR_EVT_CHANNEL_NOT_FOUND, which the report
    /// turns into "this log does not exist on this PC".
    #[test]
    fn a_channel_that_does_not_exist_is_not_found() {
        let e = read("TMOP-Test-No-Such-Channel", "*", 10).expect_err("no such channel");
        assert_eq!(e, ReadError { code: ERROR_EVT_CHANNEL_NOT_FOUND, after: 0 });
    }
}
