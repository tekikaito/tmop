//! Whether macOS holds the Mac back because it is hot. Rule 277 (TESTING.md):
//!
//! - `NSProcessInfo.thermalState`, which any program may ask
//!   (<https://developer.apple.com/documentation/foundation/processinfo/thermalstate-swift.enum>):
//!   "serious" is a warning and "critical" an error, as macOS then slows the Mac down. "nominal" and
//!   "fair" (slightly raised) are nothing to report, and the source's line says which it is.
//! - It is the state at the time of the read: macOS keeps no history of it. Another number is no reading.

use crate::findings::{Observation, Rule, Severity, Source, SourceId, SourceReport, SourceState};

pub const SOURCE: SourceId = SourceId { id: "macos-thermal-state", name: "Temperature of the Mac" };

pub static HOT: Rule = Rule { id: "F-mac-hot", testing_rule: 277, severity: Severity::Warning, at_next_start: false, is_state: true, describe: |_, _| "The Mac is hot, and macOS slows it down".into() };
pub static VERY_HOT: Rule = Rule { id: "F-mac-very-hot", testing_rule: 277, severity: Severity::Error, at_next_start: false, is_state: true, describe: |_, _| "The Mac is much too hot, and macOS slows it down a lot".into() };

/// The report from the number of the state (rule 277). Pure.
pub fn report(state: isize, now: i64) -> SourceReport {
    let (scope, rule): (_, Option<&'static Rule>) = match state {
        0 => ("the temperature is normal", None),
        1 => ("the temperature is slightly raised", None),
        2 => ("the temperature is high", Some(&HOT)),
        3 => ("the temperature is critical", Some(&VERY_HOT)),
        _ => return SourceReport::without(SOURCE, SourceState::NotReadable("the read failed".into()), 0),
    };
    let found = rule.map(|rule| Observation { rule, subject: String::new(), time: now, data: Vec::new(), detail: None, severity: None, forgeable: false });
    SourceReport { examined: 1, scope: Some(scope.into()), observations: found.into_iter().collect(), ..SourceReport::without(SOURCE, SourceState::Readable, 0) }
}

pub struct Thermal;

impl Source for Thermal {
    fn id(&self) -> SourceId {
        SOURCE
    }

    fn read(&self, now: i64) -> SourceReport {
        #[cfg(target_os = "macos")]
        {
            report(objc2_foundation::NSProcessInfo::processInfo().thermalState().0, now)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = now;
            SourceReport::without(SOURCE, SourceState::NotAvailable, 0)
        }
    }
}
