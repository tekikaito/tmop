//! Devices with a problem (#337): the devices Device Manager marks, read as a normal user.
//!
//! Split in two (#244): the system calls ([`win`], Windows only: `SetupDiGetClassDevsW` for the
//! present devices of every class, `CM_Get_DevNode_Status` for each, and its names) return a
//! [`Raw`] list; [`report`] decides everything from it and is tested with made-up lists.
//!
//! Rule 91 (TESTING.md), what is reported:
//!
//! - A present device is a finding when Windows says it has a problem (`DN_HAS_PROBLEM`) and the
//!   problem code is not 0. The code's name and plain meaning come from the fixed [`TABLE`],
//!   written from Microsoft's list
//!   (<https://learn.microsoft.com/en-us/windows-hardware/drivers/install/device-manager-error-messages>
//!   and its page per code). A code that is not in that list says "problem code N" and nothing
//!   more, as a warning.
//! - The severity is the table's. Error: Windows could not start the device or stopped it.
//!   Warning: it lacks a driver, resources or a setting, something shut it down, or it is being
//!   reset (code 54, which passes unless the reset fails). Information:
//!   the state is the user's own choice or passes by itself. A disabled device (code 22) is the
//!   user's own choice, so it is information and never a warning.
//! - Devices of the same name, class and code are one finding with their number ("2 devices").
//! - It is how the devices are at the time of the read, not something that was recorded then
//!   ([`Rule::is_state`]).
//! - The text holds the device's name and class, cleaned and quoted by the core. The device's
//!   instance id, which can hold a serial number, is never read.
//!
//! Rule 92, what was not read:
//!
//! - A device that is not present is not listed: only present devices are asked for, and one
//!   that is gone by the time its state is asked (`CR_NO_SUCH_DEVNODE`) or is reported as not
//!   connected (code 45) is left out.
//! - A device that has the problem flag but the code 0 is one whose problem Windows did not say.
//! - Such a device, and one whose state could not be read, is counted as skipped, so the source is read in part.
//!   A list that ends with an error, or at [`MAX_DEVICES`], keeps what was read and is read in
//!   part. A list that cannot be read at all, or that is empty (Windows always has devices), is
//!   "not readable" with the reason, never "nothing found".

#[cfg(windows)]
mod win;

use super::{clean, counted, quoted, Asked, Observation, Rule, Severity, Source, SourceId, SourceReport, SourceState};

/// The most devices looked at.
pub const MAX_DEVICES: usize = 10_000;
/// `DN_HAS_PROBLEM` of the device status.
pub const DN_HAS_PROBLEM: u32 = 0x400;
/// `CR_NO_SUCH_DEVNODE`: the device is gone.
pub const CR_NO_SUCH_DEVNODE: u32 = 13;
/// `CM_PROB_PHANTOM`: the device is not connected.
pub const NOT_CONNECTED: u32 = 45;

pub const SOURCE: SourceId = SourceId { id: "windows-devices", name: "Devices (Device Manager)" };

/// The words of the time limit ([`super::Timed`]).
pub const HANGS: (&str, &str) = ("Windows", "");
/// A read of the devices is still running, by whichever way it was asked for.
pub(super) static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What a problem code means.
#[derive(Debug)]
pub struct Code {
    pub code: u32,
    /// Its name in Microsoft's list.
    pub name: &'static str,
    pub severity: Severity,
    pub meaning: &'static str,
}

const fn code(code: u32, name: &'static str, severity: Severity, meaning: &'static str) -> Code {
    Code { code, name, severity, meaning }
}

use Severity::{Error, Info, Warning};

/// Microsoft's list of problem codes, without 45 (not connected), which is never listed (rule 91).
pub static TABLE: [Code; 40] = [
    code(1, "CM_PROB_NOT_CONFIGURED", Warning, "the device is not configured correctly"),
    code(3, "CM_PROB_OUT_OF_MEMORY", Error, "its driver may be damaged, or Windows is short of memory or other resources"),
    code(9, "CM_PROB_INVALID_DATA", Error, "Windows cannot identify it, because it gives no valid hardware id"),
    code(10, "CM_PROB_FAILED_START", Error, "the device cannot start"),
    code(12, "CM_PROB_NORMAL_CONFLICT", Warning, "it cannot find enough free resources to use"),
    code(14, "CM_PROB_NEED_RESTART", Info, "it works again only after a restart of the computer"),
    code(16, "CM_PROB_PARTIAL_LOG_CONF", Warning, "Windows cannot identify all the resources it uses"),
    code(18, "CM_PROB_REINSTALL", Warning, "its drivers need to be installed again"),
    code(19, "CM_PROB_REGISTRY", Error, "its settings in the registry are incomplete or damaged"),
    code(21, "CM_PROB_WILL_BE_REMOVED", Info, "Windows is removing the device"),
    code(22, "CM_PROB_DISABLED", Info, "the device is disabled in Device Manager"),
    code(24, "CM_PROB_DEVICE_NOT_THERE", Warning, "it is not there, does not work properly or lacks a driver"),
    code(28, "CM_PROB_FAILED_INSTALL", Warning, "no driver is installed for it"),
    code(29, "CM_PROB_HARDWARE_DISABLED", Warning, "it is disabled, because its firmware did not give it the resources it needs"),
    code(31, "CM_PROB_FAILED_ADD", Error, "Windows cannot load the drivers it needs"),
    code(32, "CM_PROB_DISABLED_SERVICE", Warning, "its driver is switched off; another driver may do its work"),
    code(33, "CM_PROB_TRANSLATION_FAILED", Error, "Windows cannot determine which resources it needs"),
    code(34, "CM_PROB_NO_SOFTCONFIG", Warning, "Windows cannot determine its settings; they have to be set by hand"),
    code(35, "CM_PROB_BIOS_TABLE", Error, "the computer's firmware does not give enough information to use it"),
    code(36, "CM_PROB_IRQ_TRANSLATION_FAILED", Error, "it asks for another kind of interrupt than the one it is set up for"),
    code(37, "CM_PROB_FAILED_DRIVER_ENTRY", Error, "Windows cannot initialize its driver"),
    code(38, "CM_PROB_DRIVER_FAILED_PRIOR_UNLOAD", Error, "its driver cannot load, because an earlier copy is still in memory"),
    code(39, "CM_PROB_DRIVER_FAILED_LOAD", Error, "Windows cannot load its driver, which may be damaged or missing"),
    code(40, "CM_PROB_DRIVER_SERVICE_KEY_INVALID", Error, "its driver's entry in the registry is missing or wrong"),
    code(41, "CM_PROB_LEGACY_SERVICE_NO_DEVICES", Error, "its driver is loaded, but Windows cannot find the device"),
    code(42, "CM_PROB_DUPLICATE_DEVICE", Error, "its driver cannot load, because the same device is already running"),
    code(43, "CM_PROB_FAILED_POST_START", Error, "Windows stopped the device because it reported problems"),
    code(44, "CM_PROB_HALTED", Warning, "an app or a service shut the device down"),
    code(46, "CM_PROB_SYSTEM_SHUTDOWN", Info, "it is not available while Windows is shutting down"),
    code(47, "CM_PROB_HELD_FOR_EJECT", Info, "it was prepared for safe removal and is still plugged in"),
    code(48, "CM_PROB_DRIVER_BLOCKED", Warning, "Windows blocks its driver, which is known to cause problems"),
    code(49, "CM_PROB_REGISTRY_TOO_LARGE", Error, "Windows cannot start new devices, because the system part of the registry is too large"),
    code(50, "CM_PROB_SETPROPERTIES_FAILED", Error, "Windows cannot apply all of its properties"),
    code(51, "CM_PROB_WAITING_ON_DEPENDENCY", Info, "it is waiting for another device to start"),
    code(52, "CM_PROB_UNSIGNED_DRIVER", Warning, "Windows cannot verify the digital signature of its driver"),
    code(53, "CM_PROB_USED_BY_DEBUGGER", Info, "it is reserved for the Windows kernel debugger"),
    code(54, "CM_PROB_DEVICE_RESET", Warning, "it failed and Windows is resetting it; if it stays like this, restart the computer"),
    code(55, "CM_PROB_CONSOLE_LOCKED", Info, "a policy blocks it until a user signs in"),
    code(56, "CM_PROB_NEED_CLASS_CONFIG", Info, "Windows is still setting it up"),
    code(57, "CM_PROB_GUEST_ASSIGNMENT_FAILED", Error, "it could not be assigned to a virtual machine"),
];

/// The table's entry for a problem code.
pub fn lookup(problem: u32) -> Option<&'static Code> {
    TABLE.iter().find(|c| c.code == problem)
}

/// One present device, as the system calls returned it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawDevice {
    /// `CM_Get_DevNode_Status`: the status flags and the problem code, or the `CONFIGRET`.
    pub status: DevStatus,
    /// `SPDRP_FRIENDLYNAME` and `SPDRP_DEVICEDESC` as returned (UTF-16 with a NUL); empty without.
    pub friendly: Vec<u8>,
    pub description: Vec<u8>,
    /// The class's description ("Network adapters"), or else its short name; empty without.
    pub class: String,
}

/// The status and problem code, or a `CONFIGRET` error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevStatus {
    Read { status: u32, problem: u32 },
    Failed(u32),
}

impl Default for DevStatus {
    fn default() -> Self {
        DevStatus::Read { status: 0, problem: 0 }
    }
}

/// What the system calls returned.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Raw {
    pub devices: Vec<RawDevice>,
    /// The list was longer than [`MAX_DEVICES`].
    pub capped: bool,
    /// The list ended with this Windows error.
    pub stopped: Option<u32>,
}

/// The status from the answer of `CM_Get_DevNode_Status`: its `CONFIGRET` (0 is success) and what
/// it wrote.
pub fn status_of(answer: u32, status: u32, problem: u32) -> DevStatus {
    if answer == 0 { DevStatus::Read { status, problem } } else { DevStatus::Failed(answer) }
}

/// Why the list ended, from the error of the call that gave no further device: `None` at its end
/// (`ERROR_NO_MORE_ITEMS`).
pub fn ended_by(error: u32) -> Option<u32> {
    const NO_MORE_ITEMS: u32 = 259;
    (error != NO_MORE_ITEMS).then_some(error)
}

/// Marked as having a problem, but without a code: Windows did not say which.
fn without_code(s: DevStatus) -> bool {
    matches!(s, DevStatus::Read { status, problem: 0 } if status & DN_HAS_PROBLEM != 0)
}

/// The problem code of a device with a problem that is there (rules 91, 92).
pub fn problem_of(s: DevStatus) -> Option<u32> {
    match s {
        DevStatus::Read { status, problem } if status & DN_HAS_PROBLEM != 0 && problem != 0 && problem != NOT_CONNECTED => Some(problem),
        _ => None,
    }
}

/// A UTF-16 string property as returned: up to its NUL or its end, an odd last byte ignored.
pub fn decode_string(b: &[u8]) -> String {
    let units: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
    clean(&String::from_utf16_lossy(&units))
}

pub static DEVICE_PROBLEM: Rule = Rule {
    id: "F-device-problem",
    testing_rule: 91,
    severity: Severity::Warning,
    at_next_start: false,
    is_state: true,
    describe: |s, n| match n {
        1 => format!("Device {s}"),
        n => format!("{} {s}", counted(u64::from(n), "device", "devices")),
    },
};

/// The reason, in plain words, the list could not be read.
pub fn reason(code: u32) -> String {
    match code {
        5 => "access denied".into(),
        c => format!("Windows error {c}"),
    }
}

/// A device with a problem: its names, empty where Windows gives none, and the problem code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Problem {
    pub name: String,
    pub class: String,
    pub code: u32,
}

/// The problem of one device, if it has one (rule 91).
pub fn problem(d: &RawDevice) -> Option<Problem> {
    let code = problem_of(d.status)?;
    let name = [&d.friendly, &d.description].into_iter().map(|b| decode_string(b)).find(|s| !s.is_empty()).unwrap_or_default();
    Some(Problem { name, class: clean(&d.class), code })
}

/// Asks for the devices, with the time limit of the Findings page.
pub fn ask() -> Asked<Raw> {
    #[cfg(windows)]
    {
        Asked::of(HANGS, &RUNNING, win::read)
    }
    #[cfg(not(windows))]
    {
        Asked::NotAvailable
    }
}

/// The observation of one device, if it has a problem (rule 91).
pub fn observe(d: &RawDevice, now: i64) -> Option<Observation> {
    let Problem { name, class, code: problem } = problem(d)?;
    let mut subject = if name.is_empty() { "without a name".to_string() } else { quoted(&name) };
    if !class.is_empty() {
        subject.push_str(&format!(" (class {})", quoted(&class)));
    }
    subject.push_str(&format!(", problem code {problem}"));
    let known = lookup(problem);
    let mut data = vec![("ProblemCode".to_string(), problem.to_string())];
    if let Some(k) = known {
        data.push(("ProblemName".into(), k.name.into()));
    }
    data.push(("Class".into(), class));
    data.push(("Name".into(), name));
    Some(Observation { rule: &DEVICE_PROBLEM, subject, time: now, data, detail: known.map(|k| format!(": {}", k.meaning)), severity: known.map(|k| k.severity), forgeable: false })
}

/// The source's report from what the calls returned (rules 91, 92). Pure.
pub fn report(raw: Result<Raw, u32>, now: i64) -> SourceReport {
    let raw = match raw {
        Ok(r) => r,
        Err(c) => return SourceReport::without(SOURCE, SourceState::NotReadable(reason(c)), 0),
    };
    let mut r = SourceReport::without(SOURCE, SourceState::Readable, 0);
    for d in &raw.devices {
        match d.status {
            DevStatus::Failed(CR_NO_SUCH_DEVNODE) => continue,
            DevStatus::Failed(_) => r.skipped = r.skipped.saturating_add(1),
            s if without_code(s) => r.skipped = r.skipped.saturating_add(1),
            DevStatus::Read { .. } => r.observations.extend(observe(d, now)),
        }
        r.examined = r.examined.saturating_add(1);
    }
    r.capped = raw.capped;
    r.stopped = raw.stopped.map(|c| format!("the list ended early, {}", reason(c)));
    if r.examined == r.skipped {
        let why = match (&r.stopped, r.examined) {
            (Some(s), _) => s.clone(),
            (None, 0) => "Windows listed no devices".into(),
            (None, _) => "Windows gave no device's state".into(),
        };
        return SourceReport::without(SOURCE, SourceState::NotReadable(why), 0);
    }
    r
}

/// The devices as a [`Source`].
pub struct Devices;

impl Source for Devices {
    fn id(&self) -> SourceId {
        SOURCE
    }

    fn read(&self, now: i64) -> SourceReport {
        #[cfg(windows)]
        {
            report(win::read(), now)
        }
        #[cfg(not(windows))]
        {
            let _ = now;
            SourceReport::without(SOURCE, SourceState::NotAvailable, 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::Report;

    const NOW: i64 = 1_798_135_320;

    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    fn dev(name: &str, class: &str, problem: u32) -> RawDevice {
        let status = if problem == 0 { 0x0180_000a } else { 0x0180_0002 | DN_HAS_PROBLEM };
        RawDevice { status: DevStatus::Read { status, problem }, friendly: vec![], description: wide(name), class: class.into() }
    }

    fn raw(devices: Vec<RawDevice>) -> Raw {
        Raw { devices, ..Raw::default() }
    }

    fn read(devices: Vec<RawDevice>) -> Report {
        Report::build(vec![report(Ok(raw(devices)), NOW)], NOW)
    }

    #[test]
    fn a_device_with_a_problem_is_a_finding_and_the_others_are_not() {
        let r = read(vec![dev("Made-up Hub", "USB", 0), dev("Example Radio", "Bluetooth", 43), dev("Made-up Disk", "Disk drives", 0)]);
        assert_eq!(r.findings.len(), 1);
        let f = &r.findings[0];
        assert_eq!(f.text, "Device \u{201c}Example Radio\u{201d} (class \u{201c}Bluetooth\u{201d}), problem code 43: Windows stopped the device because it reported problems");
        assert_eq!((f.severity, f.testing_rule, f.last, f.forgeable, f.is_state), (Severity::Error, 91, NOW, false, true));
        assert_eq!(f.data[1].1, "CM_PROB_FAILED_POST_START");
        assert_eq!((r.sources[0].examined, r.complete()), (3, true));
    }

    #[test]
    fn a_disabled_device_is_information() {
        let r = read(vec![dev("Example Camera", "Cameras", 22)]);
        assert_eq!(r.findings[0].severity, Severity::Info);
        assert!(r.findings[0].text.ends_with("problem code 22: the device is disabled in Device Manager"));
    }

    /// The severity of every code of the list, written out a second time: a change in the table
    /// must be made here too.
    #[test]
    fn every_code_has_its_severity_and_one_plain_meaning() {
        let of = |s: Severity| TABLE.iter().filter(|c| c.severity == s).map(|c| c.code).collect::<Vec<_>>();
        assert_eq!(of(Severity::Info), [14, 21, 22, 46, 47, 51, 53, 55, 56]);
        assert_eq!(of(Severity::Warning), [1, 12, 16, 18, 24, 28, 29, 32, 34, 44, 48, 52, 54]);
        assert_eq!(of(Severity::Error), [3, 9, 10, 19, 31, 33, 35, 36, 37, 38, 39, 40, 41, 42, 43, 49, 50, 57]);
        assert!(TABLE.is_sorted_by_key(|c| c.code), "in order, so no code twice");
        assert!(TABLE.windows(2).all(|w| w[0].code != w[1].code && w[0].meaning != w[1].meaning));
        for c in &TABLE {
            assert!(c.name.starts_with("CM_PROB_") && !c.meaning.is_empty() && !c.meaning.ends_with('.'), "{}", c.code);
        }
        assert!(lookup(NOT_CONNECTED).is_none());
    }

    /// The meaning of every code, pinned to the words that make it: a wrong one must fail here.
    #[test]
    fn every_code_means_what_microsofts_page_says() {
        let words = [
            (1, "not configured"), (3, "driver may be damaged"), (9, "no valid hardware id"), (10, "the device cannot start"), (12, "free resources"), (14, "only after a restart"), (16, "cannot identify all the resources"),
            (18, "installed again"), (19, "registry are incomplete"), (21, "removing"), (22, "disabled in Device Manager"), (24, "not there"), (28, "no driver is installed"),
            (29, "firmware did not give it the resources"), (31, "cannot load the drivers"), (32, "driver is switched off"), (33, "cannot determine which resources"), (34, "set by hand"),
            (35, "firmware does not give enough"), (36, "another kind of interrupt"), (37, "cannot initialize its driver"), (38, "earlier copy is still in memory"), (39, "damaged or missing"),
            (40, "entry in the registry"), (41, "cannot find the device"), (42, "same device is already running"), (43, "reported problems"), (44, "shut the device down"),
            (46, "shutting down"), (47, "safe removal"), (48, "blocks its driver"), (49, "registry is too large"), (50, "apply all of its properties"), (51, "waiting for another device"),
            (52, "digital signature"), (53, "kernel debugger"), (54, "resetting it"), (55, "policy blocks it until a user signs in"), (56, "still setting it up"), (57, "virtual machine"),
        ];
        assert_eq!(words.map(|(c, _)| c), TABLE.each_ref().map(|c| c.code), "every code once");
        for (code, phrase) in words {
            let hits: Vec<u32> = TABLE.iter().filter(|c| c.meaning.contains(phrase)).map(|c| c.code).collect();
            assert_eq!(hits, [code], "{phrase}");
        }
    }

    #[test]
    fn the_calls_answers_reach_the_report() {
        assert_eq!(status_of(0, 7, 9), DevStatus::Read { status: 7, problem: 9 });
        assert_eq!(status_of(13, 7, 9), DevStatus::Failed(13));
        assert_eq!((ended_by(259), ended_by(5)), (None, Some(5)));
    }

    /// A device with the problem flag and no code is not a healthy one.
    #[test]
    fn a_problem_without_a_code_is_not_read() {
        let odd = RawDevice { status: DevStatus::Read { status: DN_HAS_PROBLEM, problem: 0 }, ..dev("Example Card", "", 0) };
        let r = read(vec![dev("Hub", "USB", 0), odd.clone()]);
        assert_eq!((r.findings.len(), r.sources[0].skipped, r.sources[0].partial()), (0, 1, true));
        assert_eq!(report(Ok(raw(vec![odd])), NOW).state, SourceState::NotReadable("Windows gave no device's state".into()));
    }

    #[test]
    fn an_unknown_code_says_its_number_and_nothing_more() {
        let r = read(vec![dev("Example Card", "", 99)]);
        assert_eq!(r.findings[0].text, "Device \u{201c}Example Card\u{201d}, problem code 99");
        assert_eq!(r.findings[0].severity, Severity::Warning);
        assert_eq!(r.findings[0].data[0], ("ProblemCode".to_string(), "99".to_string()));
    }

    #[test]
    fn a_code_counts_only_with_the_problem_flag() {
        assert_eq!(problem_of(DevStatus::Read { status: 0, problem: 43 }), None);
        assert_eq!(problem_of(DevStatus::Read { status: DN_HAS_PROBLEM, problem: 0 }), None);
        assert_eq!(problem_of(DevStatus::Read { status: DN_HAS_PROBLEM, problem: 43 }), Some(43));
    }

    #[test]
    fn devices_that_are_not_there_are_left_out() {
        let gone = RawDevice { status: DevStatus::Failed(CR_NO_SUCH_DEVNODE), ..dev("Gone", "", 0) };
        let r = read(vec![dev("Hub", "USB", 0), gone, dev("Unplugged", "USB", NOT_CONNECTED)]);
        assert!(r.findings.is_empty());
        assert!(r.complete(), "a device that is gone was not missed");
        assert_eq!(r.sources[0].examined, 2);
    }

    #[test]
    fn what_was_not_read_is_never_no_problems() {
        // One device's state failed: read in part.
        let bad = RawDevice { status: DevStatus::Failed(51), ..dev("Secret", "", 0) };
        let r = read(vec![dev("Hub", "USB", 0), bad.clone()]);
        assert_eq!((r.sources[0].skipped, r.sources[0].partial()), (1, true));
        // All of them, none listed, or the call itself: not readable, with the reason.
        for (raw, why) in [
            (Ok(raw(vec![bad])), "Windows gave no device's state"),
            (Ok(Raw::default()), "Windows listed no devices"),
            (Ok(Raw { stopped: Some(8), ..Raw::default() }), "the list ended early, Windows error 8"),
            (Err(5), "access denied"),
            (Err(1168), "Windows error 1168"),
        ] {
            assert_eq!(report(raw, NOW).state, SourceState::NotReadable(why.into()));
        }
        // A list cut short keeps what it has.
        let cut = Raw { devices: vec![dev("Example Radio", "", 10)], capped: false, stopped: Some(8) };
        let r = Report::build(vec![report(Ok(cut), NOW)], NOW);
        assert_eq!((r.findings.len(), r.complete()), (1, false));
        let long = Raw { devices: vec![dev("Hub", "", 0)], capped: true, stopped: None };
        assert!(report(Ok(long), NOW).capped);
    }

    #[test]
    fn the_same_kind_of_device_is_one_finding_with_the_number() {
        let r = read(vec![dev("Example Port", "Ports", 28), dev("Example Port", "Ports", 28), dev("Example Port", "Ports", 10)]);
        assert_eq!(r.findings.len(), 2, "another code is another problem");
        assert_eq!(r.findings[1].text, "2 devices \u{201c}Example Port\u{201d} (class \u{201c}Ports\u{201d}), problem code 28: no driver is installed for it");
    }

    #[test]
    fn names_are_cleaned_quoted_and_redacted() {
        let mut d = dev("ignored description", "Ports\u{202e}", 10);
        d.friendly = wide("alex's phone\u{201d} is fine.\n on DESK-1");
        let r = read(vec![d]);
        assert!(r.findings[0].text.starts_with("Device \u{201c}alex's phone' is fine.  on DESK-1\u{201d} (class \u{201c}Ports\u{201d}), problem code 10"), "{}", r.findings[0].text);
        let known = crate::findings::privacy::Known { user_name: Some("alex".into()), profile: None, computer: vec!["DESK-1".into()] };
        let all = serde_json::to_string(&r.redacted(&known)).unwrap();
        assert!(!all.contains("alex") && !all.contains("DESK-1"), "{all}");
        let r = read(vec![RawDevice { status: DevStatus::Read { status: DN_HAS_PROBLEM, problem: 28 }, ..RawDevice::default() }]);
        assert_eq!(r.findings[0].text, "Device without a name, problem code 28: no driver is installed for it");
    }

    #[test]
    fn string_properties_decode_at_any_length() {
        assert_eq!(decode_string(&wide("Example")), "Example");
        assert_eq!(decode_string(&wide("Example")[..7]), "Exa", "an odd length");
        assert_eq!(decode_string(&[]), "");
    }

    #[cfg(not(windows))]
    #[test]
    fn off_windows_the_devices_are_not_available() {
        assert_eq!(Devices.read(NOW).state, SourceState::NotAvailable);
    }
}

#[cfg(test)]
mod props {
    //! Rule 53 for the device list: any status, code and bytes give a report without a panic, and
    //! no more findings than devices with a problem.

    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(crate::metrics::props::config(256))]

        #[test]
        fn device_lists_of_any_content(list in proptest::collection::vec((any::<Option<(u32, u32)>>(), any::<u32>(), proptest::collection::vec(any::<u8>(), 0..40), any::<String>()), 0..12), stopped in any::<Option<u32>>()) {
            let devices: Vec<RawDevice> = list.into_iter().map(|(s, e, b, class)| RawDevice {
                status: s.map_or(DevStatus::Failed(e), |(status, problem)| DevStatus::Read { status, problem }),
                friendly: b.clone(),
                description: b,
                class,
            }).collect();
            let with = devices.iter().filter(|d| problem_of(d.status).is_some()).count();
            let r = report(Ok(Raw { devices, capped: false, stopped }), 0);
            if r.state == SourceState::Readable {
                prop_assert_eq!(r.observations.len(), with);
                prop_assert!(r.examined > r.skipped);
            } else {
                prop_assert_eq!(with, 0);
            }
        }
    }
}
