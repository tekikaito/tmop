//! Times and time ranges a client passes to a tool (rule 111). Pure; the time now is passed in.
//!
//! A time is an RFC 3339 date and time with its zone (`Z` or an offset such as `+02:00`), so there
//! is never a question whether it is UTC or local. Everything that is not a usable range is a
//! [`ToolError`] with one of the fixed messages below, which quote nothing the client sent.

use super::ToolError;
use crate::history::{day_from_civil, KEEP_DAYS_RANGE};
use serde_json::{Map, Value};

/// The longest range in days: the most days the history can be set to keep, and the day running.
pub const MAX_RANGE_DAYS: i64 = *KEEP_DAYS_RANGE.end() as i64 + 1;
/// The longest range in minutes, the most `last_minutes` and `minutes_ago` take.
pub const MAX_RANGE_MINUTES: i64 = MAX_RANGE_DAYS * 1440;
/// How far ahead of this PC's clock a time may be, in seconds: a clock read a moment ago.
pub const AHEAD: i64 = 60;

pub const NOT_A_TIME: &str = "A time must be a date and time with its zone, such as 2026-01-31T18:00:00Z or 2026-01-31T20:00:00+02:00";
pub const REVERSED: &str = "The time range is empty or reversed: from must be earlier than to";
pub const IN_FUTURE: &str = "The time is in the future: nothing is recorded there yet";
pub const TOO_OLD: &str = "The time range is before 1970: nothing is recorded there";
pub const TOO_LONG: &str = "The time range is too long: at most 91 days";
pub const TWO_WAYS: &str = "Give the time range either as last_minutes or as from and to, not both";
pub const TWO_POINTS: &str = "Give the time either as time or as minutes_ago, not both";

/// A time range in seconds since 1970 UTC: from `from` up to, not including, `to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub from: i64,
    pub to: i64,
}

impl Range {
    /// The minutes it covers, a part of one as a whole one.
    pub fn minutes(&self) -> u64 {
        u64::try_from((self.to - self.from + 59).div_euclid(60)).unwrap_or(0)
    }
}

/// `YYYY-MM-DDTHH:MM:SS[.fraction](Z|+HH:MM|-HH:MM)` as seconds since 1970 UTC, the fraction
/// dropped; `None` for anything else, a date that does not exist or a time without a zone.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if !s.is_ascii() || !(20..=40).contains(&b.len()) {
        return None;
    }
    let num = |at: usize, len: usize| -> Option<i64> {
        let part = b.get(at..at + len)?;
        part.iter().all(u8::is_ascii_digit).then(|| part.iter().fold(0, |n, c| n * 10 + i64::from(c - b'0')))
    };
    if b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let day = day_from_civil(num(0, 4)?, num(5, 2)? as u32, num(8, 2)? as u32)?;
    let (h, m, sec) = (num(11, 2)?, num(14, 2)?, num(17, 2)?);
    // 60 is a leap second.
    if h > 23 || m > 59 || sec > 60 {
        return None;
    }
    let mut at = 19;
    if b.get(at) == Some(&b'.') {
        let digits = b[at + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        at += 1 + digits;
    }
    let offset = match b.get(at)? {
        b'Z' | b'z' if b.len() == at + 1 => 0,
        sign @ (b'+' | b'-') if b.len() == at + 6 && b[at + 3] == b':' => {
            let (oh, om) = (num(at + 1, 2)?, num(at + 4, 2)?);
            if oh > 23 || om > 59 {
                return None;
            }
            (oh * 3600 + om * 60) * if *sign == b'-' { -1 } else { 1 }
        }
        _ => return None,
    };
    Some(day * 86_400 + h * 3600 + m * 60 + sec - offset)
}

/// The time argument `name`, not in the future.
fn time(args: &Map<String, Value>, name: &str, now: i64) -> Result<Option<i64>, ToolError> {
    let Some(v) = args.get(name) else { return Ok(None) };
    let t = v.as_str().and_then(parse_rfc3339).ok_or_else(|| ToolError::new(NOT_A_TIME))?;
    if t > now.saturating_add(AHEAD) {
        return Err(ToolError::new(IN_FUTURE));
    }
    if t < 0 {
        return Err(ToolError::new(TOO_OLD));
    }
    Ok(Some(t))
}

/// The range of the arguments `last_minutes`, or `from` and `to`; what is not given is the time
/// now, and `default_minutes` before the end.
pub fn range(args: &Map<String, Value>, now: i64, default_minutes: i64) -> Result<Range, ToolError> {
    let (from, to) = (time(args, "from", now)?, time(args, "to", now)?);
    let range = match args.get("last_minutes") {
        Some(_) if from.is_some() || to.is_some() => return Err(ToolError::new(TWO_WAYS)),
        Some(v) => {
            let n = v.as_i64().filter(|n| *n >= 1).ok_or_else(|| ToolError::new(REVERSED))?;
            if n > MAX_RANGE_MINUTES {
                return Err(ToolError::new(TOO_LONG));
            }
            Range { from: now - n * 60, to: now }
        }
        None => {
            let to = to.unwrap_or(now);
            Range { from: from.unwrap_or(to - default_minutes * 60), to }
        }
    };
    if range.from >= range.to {
        return Err(ToolError::new(REVERSED));
    }
    if range.from < 0 {
        return Err(ToolError::new(TOO_OLD));
    }
    if range.to - range.from > MAX_RANGE_DAYS * 86_400 {
        return Err(ToolError::new(TOO_LONG));
    }
    Ok(range)
}

/// The point in time of the arguments `time` or `minutes_ago`; without either, now.
pub fn point(args: &Map<String, Value>, now: i64) -> Result<i64, ToolError> {
    match (time(args, "time", now)?, args.get("minutes_ago")) {
        (Some(_), Some(_)) => Err(ToolError::new(TWO_POINTS)),
        (Some(t), None) => Ok(t),
        (None, None) => Ok(now),
        (None, Some(v)) => match v.as_i64() {
            Some(n) if n < 0 => Err(ToolError::new(IN_FUTURE)),
            Some(n) if n <= MAX_RANGE_MINUTES => Ok(now - n * 60),
            _ => Err(ToolError::new(TOO_LONG)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::Text;
    use serde_json::json;

    const NOW: i64 = 1_766_620_800 + 43_200; // 2025-12-25 12:00:00 UTC, a made-up time

    fn args(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn times_with_a_zone_parse() {
        for (s, want) in [
            ("1970-01-01T00:00:00Z", 0),
            ("2025-12-25T12:00:00Z", NOW),
            ("2025-12-25t12:00:00z", NOW),
            ("2025-12-25T14:00:00+02:00", NOW),
            ("2025-12-25T06:30:00-05:30", NOW),
            ("2025-12-25T12:00:00.999Z", NOW),
            ("2024-02-29T00:00:00Z", 1_709_164_800),
        ] {
            assert_eq!(parse_rfc3339(s), Some(want), "{s}");
        }
        assert_eq!(Text::utc(NOW).as_str(), "2025-12-25T12:00:00Z");
        assert_eq!(Text::utc(-1).as_str(), "1969-12-31T23:59:59Z");
    }

    #[test]
    fn anything_else_is_not_a_time() {
        for s in [
            "", "now", "yesterday", "2025-12-25", "2025-12-25T12:00:00", "2025-12-25T12:00:00.5", "2025-12-25T12:00:00.123456789", "2025-12-25 12:00:00Z", "2025-02-29T00:00:00Z", "2025-13-01T00:00:00Z", "2025-12-25T24:00:00Z", "2025-12-25T12:60:00Z",
            "2025-12-25T12:00:00.Z", "2025-12-25T12:00:00+2:00", "2025-12-25T12:00:00+02:00x", "2025-12-25T12:00:00+24:00", "+025-12-25T12:00:00Z", "2025-12-25T12:00:00Zjunk", "2025-12-25T12:00:0\u{e9}Z", "1766620800",
        ] {
            assert_eq!(parse_rfc3339(s), None, "{s}");
        }
    }

    #[test]
    fn a_range_is_given_in_one_way() {
        let r = |v| range(&args(v), NOW, 60);
        assert_eq!(r(json!({})), Ok(Range { from: NOW - 3600, to: NOW }));
        assert_eq!(r(json!({"last_minutes": 5})), Ok(Range { from: NOW - 300, to: NOW }));
        assert_eq!(r(json!({"from": "2025-12-25T11:00:00Z"})), Ok(Range { from: NOW - 3600, to: NOW }));
        assert_eq!(r(json!({"to": "2025-12-25T11:00:00Z"})), Ok(Range { from: NOW - 7200, to: NOW - 3600 }));
        assert_eq!(r(json!({"from": "2025-12-25T10:00:00Z", "to": "2025-12-25T12:00:00+01:00"})), Ok(Range { from: NOW - 7200, to: NOW - 3600 }));
        assert_eq!(r(json!({"from": "2025-12-25T11:59:01Z"})).unwrap().minutes(), 1);
    }

    #[test]
    fn an_unusable_range_is_an_error_with_its_fixed_message() {
        for (v, want) in [
            (json!({"from": "2025-12-25T11:00:00Z", "to": "2025-12-25T10:00:00Z"}), REVERSED),
            (json!({"from": "2025-12-25T11:00:00Z", "to": "2025-12-25T11:00:00Z"}), REVERSED),
            (json!({"from": "2025-12-25T12:00:30Z"}), REVERSED),
            (json!({"from": "2025-12-26T00:00:00Z"}), IN_FUTURE),
            (json!({"from": "2025-12-25T11:00:00Z", "to": "2030-01-01T00:00:00Z"}), IN_FUTURE),
            (json!({"from": "2025-01-01T00:00:00Z"}), TOO_LONG),
            (json!({"from": "0000-01-01T00:00:00Z"}), TOO_OLD),
            (json!({"from": "1969-12-31T23:59:59Z"}), TOO_OLD),
            (json!({"to": "0000-01-01T00:00:00Z"}), TOO_OLD),
            (json!({"to": "1970-01-01T00:10:00Z"}), TOO_OLD),
            (json!({"last_minutes": MAX_RANGE_MINUTES + 1}), TOO_LONG),
            (json!({"last_minutes": i64::MAX}), TOO_LONG),
            (json!({"last_minutes": 0}), REVERSED),
            (json!({"from": "last week"}), NOT_A_TIME),
            (json!({"to": 5}), NOT_A_TIME),
            (json!({"last_minutes": 5, "from": "2025-12-25T11:00:00Z"}), TWO_WAYS),
        ] {
            assert_eq!(range(&args(v.clone()), NOW, 60), Err(ToolError::new(want)), "{v}");
        }
        assert!(TOO_LONG.contains(&format!("{MAX_RANGE_DAYS} days")));
        let longest = json!({"last_minutes": MAX_RANGE_MINUTES});
        assert!(range(&args(longest), NOW, 60).is_ok());
    }

    #[test]
    fn a_point_in_time() {
        let p = |v| point(&args(v), NOW);
        assert_eq!(p(json!({})), Ok(NOW));
        assert_eq!(p(json!({"minutes_ago": 10})), Ok(NOW - 600));
        assert_eq!(p(json!({"time": "2025-12-25T11:00:00Z"})), Ok(NOW - 3600));
        assert_eq!(p(json!({"time": "2025-12-25T12:01:01Z"})), Err(ToolError::new(IN_FUTURE)));
        assert_eq!(p(json!({"time": "0000-01-01T00:00:00Z"})), Err(ToolError::new(TOO_OLD)));
        assert_eq!(p(json!({"minutes_ago": -1})), Err(ToolError::new(IN_FUTURE)));
        assert_eq!(p(json!({"minutes_ago": i64::MAX})), Err(ToolError::new(TOO_LONG)));
        assert_eq!(p(json!({"time": "x"})), Err(ToolError::new(NOT_A_TIME)));
        assert_eq!(p(json!({"time": "2025-12-25T11:00:00Z", "minutes_ago": 1})), Err(ToolError::new(TWO_POINTS)));
    }
}
