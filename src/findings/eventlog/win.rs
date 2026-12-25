//! The system call of the Event Log source: one query on one channel, newest first, each event
//! rendered as XML. Nothing here decides anything; [`super::report`] does (#244).

use super::{xml::MAX_INPUT, Channel, Raw, ReadError};
use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS};
use windows::Win32::System::EventLog::{EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender, EvtRenderEventXml, EVT_HANDLE};

/// Events fetched per `EvtNext` call.
const BATCH: usize = 64;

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

/// Reads at most `max` events of `channel` matching `query`, newest first.
pub fn read(channel: Channel, query: &str, max: u32) -> Result<Raw, ReadError> {
    let path = HSTRING::from(channel.path());
    let q = HSTRING::from(query);
    // SAFETY: both strings outlive the call; the returned handle is owned by `Handle`.
    let results = match unsafe { EvtQuery(None, &path, &q, EvtQueryChannelPath.0 | EvtQueryReverseDirection.0) } {
        Ok(h) => Handle(h),
        Err(e) => return Err(ReadError { code: code(&e), after: 0 }),
    };
    let mut raw = Raw { events: Vec::new(), unrendered: 0, capped: false };
    let mut buf: Vec<u16> = vec![0; 8 * 1024];
    let mut seen: u32 = 0;
    loop {
        if seen >= max {
            raw.capped = true;
            break;
        }
        let want = BATCH.min((max - seen) as usize);
        let mut handles = [0isize; BATCH];
        let mut returned = 0u32;
        // SAFETY: `handles` has room for `want` handles; each returned one is closed below.
        let next = unsafe { EvtNext(results.0, &mut handles[..want], u32::MAX, 0, &mut returned) };
        if let Err(e) = next {
            let c = code(&e);
            if c == ERROR_NO_MORE_ITEMS.0 {
                break;
            }
            return Err(ReadError { code: c, after: seen });
        }
        let got = (returned as usize).min(want);
        let owned: Vec<Handle> = handles[..got].iter().map(|h| Handle(EVT_HANDLE(*h))).collect();
        for h in &owned {
            seen += 1;
            match render(h.0, &mut buf) {
                Some(x) => raw.events.push(x),
                None => raw.unrendered += 1,
            }
        }
        if got == 0 {
            break;
        }
    }
    Ok(raw)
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

    /// The real call on this PC: it either reads or says why not, and every event it returns is
    /// XML the decoder takes. Nothing it returns is printed or kept.
    #[test]
    fn the_live_read_decodes_or_says_why_not() {
        for ch in Channel::ALL {
            match read(ch, &super::super::query(1), 50) {
                Ok(raw) => {
                    assert!(raw.events.len() <= 50);
                    let bad = raw.events.iter().filter(|x| super::super::decode(x).is_err()).count();
                    assert_eq!(bad, 0, "{} of the live events of {} did not decode", bad, ch.path());
                }
                Err(e) => assert!(!super::super::reason(e).is_empty()),
            }
        }
    }

    #[test]
    fn a_channel_that_does_not_exist_is_an_error_with_a_reason() {
        // Not a channel: the call fails and the report says so.
        let path = HSTRING::from("TMOP-Test-No-Such-Channel");
        let q = HSTRING::from("*");
        // SAFETY: as in `read`.
        let r = unsafe { EvtQuery(None, &path, &q, EvtQueryChannelPath.0) };
        match r {
            Ok(h) => drop(Handle(h)),
            Err(e) => assert_eq!(code(&e), super::super::ERROR_EVT_CHANNEL_NOT_FOUND),
        }
    }
}
