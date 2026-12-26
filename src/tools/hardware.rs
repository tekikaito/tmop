//! `get_drives_and_devices`: every drive with its health and every device with a problem code, from
//! the readers of the Findings page ([`drives`], [`devices`]). Pure: what they gave is passed in.
//!
//! **Rule 118.** Unlike the findings, the list has every drive Windows names, also a healthy one and
//! one whose health was not read: that one is "not readable" with its own reason, never "no
//! problem". A list that could not be read, or that Windows ended early, says so with the reason. A
//! drive without a problem is one that reports none about itself. Serial numbers, firmware versions
//! and device instance ids are not even decoded by the readers. At `numbers` there is no model,
//! device or class name; the number of a drive, a problem code and its meaning are TMOP's own words.

use super::findings::{reason, severity_word, state_of};
use super::{count, cut_note, fit, LIST_BYTES};
use crate::findings::devices::{self, lookup, Problem, Raw};
use crate::findings::drives::{self, judge, states, warnings, Bus, DriveState, RawDrive};
use crate::findings::{Asked, Report, Severity, SourceId, SourceReport, SourceState, SourceStatus};
use crate::snapshot::{output, Figure, Gate, Privacy, Text};
use std::collections::BTreeMap;

/// The most drives and devices of a result.
pub const MAX_DRIVES: usize = 100;
pub const MAX_DEVICES: usize = 200;

/// What the readers gave.
#[derive(Clone, Debug)]
pub struct Read {
    pub drives: Asked<Vec<RawDrive>>,
    pub devices: Asked<Raw>,
}

output! {
    /// The result of `get_drives_and_devices`.
    pub struct Hardware {
        pub privacy: Privacy,
        pub read_at_utc: Text,
        /// What can be said from what was read; never "no problems".
        pub conclusion: Text,
        pub drives: Drives,
        pub devices: Devices,
    }

    pub struct Drives {
        /// The health of the drives together: "read", "read in part", "not readable" or "not available
        /// on this system".
        pub state: Text,
        pub reason: Option<Figure<Text>>,
        pub total: Figure<u64>,
        pub shown: u64,
        pub cut: bool,
        pub note: Option<Text>,
        pub list: Figure<Vec<Drive>>,
    }

    pub struct Drive {
        /// "Disk 0", as Windows counts them.
        pub drive: Text,
        pub model: Figure<Text>,
        /// "NVMe", "behind a RAID driver", "SATA" or "another kind"; not readable when it did not say.
        pub kind: Figure<Text>,
        /// "reports a problem", "reports no problem", "reports no problem in what could be read" or "not
        /// readable".
        pub health: Text,
        /// Why its health was not read, or only in part.
        pub reason: Option<Figure<Text>>,
        pub problems: Vec<DriveProblem>,
        pub available_spare_pct: Figure<u32>,
        /// The drive's own limit for its spare.
        pub available_spare_threshold_pct: Figure<u32>,
        /// Of the rated life, by the maker's estimate; can be over 100.
        pub rated_life_used_pct: Figure<u32>,
        /// Times it could not recover data, over its life.
        pub media_errors: Figure<u64>,
    }

    pub struct DriveProblem {
        /// The id of the rule, as in `list_findings`.
        pub rule: Text,
        pub severity: Text,
        pub text: Text,
    }

    pub struct Devices {
        pub state: Text,
        pub reason: Option<Figure<Text>>,
        /// Devices looked at, and those of them whose state Windows did not give.
        pub looked_at: Figure<u32>,
        pub without_a_state: Figure<u32>,
        /// Lines of the list; devices of the same name, class and code are one line.
        pub total: Figure<u64>,
        pub shown: u64,
        pub cut: bool,
        pub note: Option<Text>,
        /// Those with a problem code, the worst first.
        pub with_a_problem: Figure<Vec<Device>>,
    }

    pub struct Device {
        pub name: Figure<Text>,
        /// Its class in Device Manager, in the language of Windows.
        pub class: Figure<Text>,
        pub problem_code: u32,
        /// "CM_PROB_FAILED_START"; `null` for a code that is not in Microsoft's list.
        pub problem_name: Option<Text>,
        pub meaning: Option<Text>,
        pub severity: Text,
        pub count: u64,
    }
}

/// What a rule of the drives says, without a name.
fn drive_text(rule: &str) -> &'static str {
    match rule {
        "F-drive-critical-warning" => "it reports a critical warning",
        "F-drive-spare-low" => "it has too little spare left (see available_spare_pct)",
        "F-drive-media-errors" => "it could not recover data at times (see media_errors)",
        "F-drive-worn" => "it is near the end of its rated life by the maker's estimate",
        "F-drive-worn-out" => "it has used up its rated life by the maker's estimate; it may go on working",
        _ => "see the rule",
    }
}

fn drive(d: &DriveState, g: &Gate) -> Drive {
    let pct = |v: Option<u8>| Figure::measured(v.map(u32::from));
    let read = d.health.as_ref().ok();
    let problems: Vec<DriveProblem> = read
        .map(|h| {
            judge(h).into_iter().map(|(rule, _)| {
                let mut text = vec![Text::fixed(drive_text(rule.id))];
                if rule.id == drives::CRITICAL_WARNING.id {
                    text.extend(warnings(h.warning).into_iter().map(Text::fixed));
                }
                DriveProblem { rule: Text::fixed(rule.id), severity: Text::fixed(severity_word(rule.severity)), text: Text::joined(&text, "; ") }
            })
        })
        .into_iter()
        .flatten()
        .collect();
    let missing: Vec<Text> = read
        .map(|h| [(!h.spare_read(), "its available spare could not be read"), (h.media_errors.is_none(), "its media errors could not be read")])
        .into_iter()
        .flatten()
        .filter(|(missing, _)| *missing)
        .map(|(_, why)| Text::fixed(why))
        .collect();
    Drive {
        drive: Text::filled("Disk {}", &[u64::from(d.number)]),
        model: d.what.as_ref().map_or_else(Figure::not_readable, |w| g.name(&w.model)),
        kind: d.what.as_ref().map_or_else(Figure::not_readable, |w| {
            Figure::known(Text::fixed(match w.bus {
                Bus::Nvme => "NVMe",
                Bus::Raid => "behind a RAID driver",
                Bus::Sata => "SATA",
                Bus::Image | Bus::Other => "another kind",
            }))
        }),
        health: Text::fixed(match &d.health {
            Err(_) => "not readable",
            Ok(_) if !problems.is_empty() => "reports a problem",
            Ok(_) if !missing.is_empty() => "reports no problem in what could be read",
            Ok(_) => "reports no problem",
        }),
        reason: match &d.health {
            Err(why) => Some(reason(why.text(), g)),
            Ok(_) => (!missing.is_empty()).then(|| Figure::known(Text::joined(&missing, "; "))),
        },
        problems,
        available_spare_pct: pct(read.and_then(|h| h.spare)),
        available_spare_threshold_pct: pct(read.and_then(|h| h.spare_threshold)),
        rated_life_used_pct: match read.map(|h| h.used) {
            Some(u8::MAX) => pct(Some(u8::MAX)).at_least(),
            used => pct(used),
        },
        media_errors: match read.and_then(|h| h.media_errors).map(u64::try_from) {
            Some(Ok(n)) => Figure::known(n),
            Some(Err(_)) => Figure::known(u64::MAX).at_least(),
            None => Figure::not_readable(),
        },
    }
}

fn device(p: &Problem, n: u64, g: &Gate) -> Device {
    let known = lookup(p.code);
    Device {
        name: g.value(&p.name),
        class: g.value(&p.class),
        problem_code: p.code,
        problem_name: known.map(|k| Text::fixed(k.name)),
        meaning: known.map(|k| Text::fixed(k.meaning)),
        severity: Text::fixed(severity_word(severity(p))),
        count: n,
    }
}

/// The severity of a problem; a code that is not in the list is a warning (rule 91).
fn severity(p: &Problem) -> Severity {
    lookup(p.code).map_or(Severity::Warning, |k| k.severity)
}

/// The state of a reader, as the findings have it, and what it answered.
fn answer<T>(source: SourceId, asked: Asked<T>, now: i64, report: impl Fn(Result<&T, u32>) -> SourceReport) -> (SourceStatus, Option<T>) {
    let (report, list) = match asked {
        Asked::NotAvailable => (SourceReport::without(source, SourceState::NotAvailable, 0), None),
        Asked::NoAnswer(why) => (SourceReport::without(source, SourceState::NotReadable(why), 0), None),
        Asked::Answered(Err(code)) => (report(Err(code)), None),
        Asked::Answered(Ok(list)) => (report(Ok(&list)), Some(list)),
    };
    (Report::build(vec![report], now).sources.remove(0), list)
}

fn counted(n: u64, one: &'static str, many: &'static str) -> Text {
    Text::counts(if n == 1 { one } else { many }, &[n])
}

const DRIVES_CUT: &str = "showing the first {} of {} drives: a result has at most 100, fewer when there is much to say about them";
const DEVICES_CUT: &str = "showing {} of {} lines, the worst first: a result has at most 200, fewer when their names are long";
const FIRST_TOO_LARGE: &str = "the first of {} alone is larger than this server sends in one list, so none is shown";

/// The result at `now`.
pub fn build(read: Read, now: i64, g: &Gate) -> Hardware {
    let mut said = Vec::new();

    let (status, raw) = answer(drives::SOURCE, read.drives, now, |r| drives::report(r.map(Vec::as_slice), now));
    let (state, why) = state_of(&status, g);
    let all = raw.map(|r| states(&r)).filter(|d| !d.is_empty());
    let drives = match all {
        None => {
            said.push(Text::fixed("The drives could not be read, so nothing is known about their health."));
            Drives { state: Text::fixed(state), reason: why, total: Figure::not_readable(), shown: 0, cut: false, note: None, list: Figure::not_readable() }
        }
        Some(all) => {
            let total = count(all.len());
            let bad = count(all.iter().filter(|d| d.health.as_ref().is_ok_and(|h| !judge(h).is_empty())).count());
            let unread = count(all.iter().filter(|d| d.health.is_err()).count());
            said.push(Text::counts(if bad == 1 { "{} of {} drives reports a problem." } else { "{} of {} drives report a problem." }, &[bad, total]));
            if unread > 0 {
                said.push(Text::counts("The health of {} of {} drives was not read, so nothing is known about it.", &[unread, total]));
            }
            let list = fit(all.iter().map(|d| drive(d, g)).collect(), MAX_DRIVES, LIST_BYTES / 2);
            let shown = count(list.len());
            Drives { state: Text::fixed(state), reason: why, total: Figure::known(total), shown, cut: shown < total, note: cut_note(shown, total, DRIVES_CUT, FIRST_TOO_LARGE), list: Figure::known(list) }
        }
    };

    let (status, raw) = answer(devices::SOURCE, read.devices, now, |r| devices::report(r.cloned(), now));
    let (state, why) = state_of(&status, g);
    let devices = match raw.filter(|_| status.state == SourceState::Readable) {
        None => {
            said.push(Text::fixed("The devices could not be read, so nothing is known about their problems."));
            Devices { state: Text::fixed(state), reason: why, looked_at: Figure::not_readable(), without_a_state: Figure::not_readable(), total: Figure::not_readable(), shown: 0, cut: false, note: None, with_a_problem: Figure::not_readable() }
        }
        Some(raw) => {
            let mut same: BTreeMap<Problem, u64> = BTreeMap::new();
            raw.devices.iter().filter_map(devices::problem).for_each(|p| *same.entry(p).or_default() += 1);
            let n = same.values().sum();
            said.push(counted(n, "{} device has a problem code.", "{} devices have a problem code."));
            if !status.complete() {
                said.push(Text::fixed("The devices were read only in part, so there can be more."));
            }
            let mut all: Vec<(Problem, u64)> = same.into_iter().collect();
            all.sort_by_key(|(p, _)| std::cmp::Reverse(severity(p)));
            let total = count(all.len());
            let list = fit(all.iter().map(|(p, n)| device(p, *n, g)).collect(), MAX_DEVICES, LIST_BYTES / 2);
            let shown = count(list.len());
            Devices {
                state: Text::fixed(state),
                reason: why,
                looked_at: Figure::known(status.examined),
                without_a_state: Figure::known(status.skipped),
                total: Figure::known(total),
                shown,
                cut: shown < total,
                note: cut_note(shown, total, DEVICES_CUT, FIRST_TOO_LARGE),
                with_a_problem: Figure::known(list),
            }
        }
    };
    said.push(Text::fixed("This is what drives and devices say about themselves now, which does not cover every problem."));
    Hardware { privacy: g.privacy, read_at_utc: Text::utc(now), conclusion: Text::joined(&said, " "), drives, devices }
}
