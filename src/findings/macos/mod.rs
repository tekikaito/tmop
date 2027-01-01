//! The sources of findings on macOS (#343), read as a normal user:
//!
//! - [`reports`]: the crash reports macOS writes,
//! - [`log`]: disk errors of the kernel in the system log,
//! - [`drives`]: what each drive says about itself (its SMART status),
//! - [`thermal`]: whether macOS holds the Mac back because it is hot.
//!
//! Each is split in two (#244): the calls are in [`system`] (macOS only), everything that is decided
//! is pure and tested with made-up data.

pub mod drives;
pub mod log;
pub mod reports;
#[cfg(target_os = "macos")]
mod system;
pub mod thermal;

use super::eventlog::parse_time;
use super::Source;

/// The sources, in the order of the page.
pub fn sources() -> Vec<Box<dyn Source>> {
    vec![Box::new(reports::CrashReports), Box::new(log::SystemLog), Box::new(drives::DriveStatus), Box::new(thermal::Thermal)]
}

/// "2026-12-24 18:02:11.25 +0100", also without the fraction or the last space, as seconds since 1970
/// UTC; `None` for anything else.
fn local_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let (day, rest) = s.split_once(' ')?;
    let at = rest.rfind(['+', '-'])?;
    let (time, zone) = (rest[..at].trim_end(), &rest.as_bytes()[at..]);
    if zone.len() != 5 || !zone[1..].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let two = |i: usize| i64::from(zone[i] - b'0') * 10 + i64::from(zone[i + 1] - b'0');
    let (hours, minutes) = (two(1), two(3));
    if hours > 14 || minutes > 59 {
        return None;
    }
    let east = (hours * 60 + minutes) * 60;
    Some(parse_time(&format!("{day}T{time}Z"))? - if zone[0] == b'-' { -east } else { east })
}

#[cfg(test)]
mod tests;
