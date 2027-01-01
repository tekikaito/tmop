//! Rules 274 to 277 on made-up data.

use super::*;
use crate::findings::program::Printed;
use crate::findings::{Report, Severity, SourceState};
use serde_json::json;
use std::io::{Error, ErrorKind};

const NOW: i64 = 1_798_135_331;
/// Ten minutes before [`NOW`], in a zone east of Greenwich.
const TIME: &str = "2026-12-24 18:52:11.25 +0100";

#[test]
fn a_time_with_its_zone() {
    assert_eq!(local_time(TIME), Some(NOW - 600));
    for same in ["2026-12-24 17:52:11 +0000", "2026-12-24 12:22:11.123456-0530", "2026-12-25 03:22:11+0930"] {
        assert_eq!(local_time(same), Some(NOW - 600), "{same}");
    }
    for bad in ["", "2026-12-24", "2026-12-24 18:52:11", "2026-12-24 18:52:11 +1500", "2026-12-24 18:52:11 +0160", "2026-12-24 18:52:11 +010", "2026-12-24 18:52:11 +01\u{e4}", "2026-02-30 18:52:11 +0100", "18:52:11 +0100"] {
        assert_eq!(local_time(bad), None, "{bad}");
    }
}

mod reports_274 {
    use super::*;
    use crate::findings::macos::reports::*;

    fn ips(kind: &str, app: &str, time: &str) -> Option<Vec<u8>> {
        Some(format!("{}\n{{\"procPath\":\"/Users/alex/secret\"}}", json!({"app_name": app, "timestamp": time, "bug_type": kind, "name": "fallback"})).into_bytes())
    }

    fn folder(own: bool, heads: Vec<Option<Vec<u8>>>) -> Folder {
        Folder { own, files: Ok(Files { heads, more: false }) }
    }

    fn no_folder(own: bool, why: ErrorKind) -> Folder {
        Folder { own, files: Err(why) }
    }

    #[test]
    fn crashes_and_panics_are_found_and_the_rest_counted() {
        let old = "2026-12-01 18:52:11 +0100";
        let r = report(&[folder(true, vec![ips("309", "Example", TIME), ips("309", "Example", TIME), ips("309", "Example", old), ips("298", "x", TIME), ips("210", "", TIME), ips("210", "", old), None, Some(b"{}".to_vec())]), folder(false, vec![ips("210", "", TIME), ips("309", "daemon", TIME)])], NOW);
        assert_eq!((r.examined, r.skipped, r.unjudged, r.stopped.as_ref()), (10, 2, 1, None));
        assert!(!format!("{r:?}").contains("secret"));
        let f = Report::build(vec![r], NOW).findings;
        let said: Vec<_> = f.iter().map(|f| (f.text.as_str(), f.severity, f.forgeable, f.at_next_start)).collect();
        assert_eq!(said, [
            ("macOS itself crashed (kernel panic) once", Severity::Critical, false, true),
            ("macOS wrote a crash report for \u{201c}Example\u{201d} twice", Severity::Warning, true, false),
            ("macOS wrote a crash report for \u{201c}daemon\u{201d} once", Severity::Warning, false, false),
        ]);
    }

    #[test]
    fn the_beginning_of_a_report() {
        assert_eq!(decode(&ips("309", "", TIME).unwrap()), Some(Said::Crash { program: "fallback".into(), time: NOW - 600 }));
        // macOS 11.
        let old = format!("Process:               Made Up [3] [1234]\nPath:                  /Applications/x\nIdentifier:            x\n\nDate/Time:             {TIME}\n");
        assert_eq!(decode(old.as_bytes()), Some(Said::Crash { program: "Made Up [3]".into(), time: NOW - 600 }));
        for bad in [&b""[..], b"{}", b"[]", b"\xff\xfe", b"Process: x [1]", b"Date/Time: 2026-12-24 18:52:11 +0100"] {
            assert_eq!(decode(bad), None);
        }
        let good = ips("309", "Example", TIME).unwrap();
        let first = good.iter().position(|b| *b == b'\n').unwrap();
        for n in 0..first {
            assert_eq!(decode(&good[..n]), None, "{n} bytes");
        }
    }

    #[test]
    fn a_folder_that_was_not_read_says_so() {
        use ErrorKind::{NotFound, PermissionDenied};
        let of = |a, b| {
            let r = report(&[a, b], NOW);
            (r.state, r.stopped)
        };
        assert_eq!(of(no_folder(true, NotFound), no_folder(false, NotFound)), (SourceState::Readable, None), "no crash yet");
        assert_eq!(of(no_folder(true, NotFound), no_folder(false, PermissionDenied)), (SourceState::Readable, Some("not all reports of the system and of other accounts could be read; administrators can read them".into())));
        assert_eq!(of(no_folder(true, PermissionDenied), folder(false, vec![])).1.as_deref(), Some("not all reports of your own programs could be read"));
        assert_eq!(of(no_folder(true, PermissionDenied), no_folder(false, PermissionDenied)).0, SourceState::NotReadable("access denied".into()));
        let four = [no_folder(true, PermissionDenied), folder(true, vec![ips("309", "Example", TIME)]), no_folder(false, NotFound), folder(false, vec![])];
        let r = report(&four, NOW);
        assert_eq!((r.observations.len(), r.stopped.as_deref()), (1, Some("not all reports of your own programs could be read")), "only the older ones are denied");
        assert_eq!(of(no_folder(true, ErrorKind::Other), no_folder(false, PermissionDenied)).0, SourceState::NotReadable("the read failed".into()));
        assert!(report(&[Folder { own: true, files: Ok(Files { heads: vec![], more: true }) }], NOW).capped);
    }

    #[test]
    fn the_names_of_reports() {
        assert!(["a-2026-12-24-185211.ips", "a.crash", "Kernel.panic"].iter().all(|n| is_report(n)));
        assert!([".a.ips", "a.diag", "ips", "a.ips.synced"].iter().all(|n| !is_report(n)));
    }
}

mod log_275 {
    use super::*;
    use crate::findings::macos::log::*;

    fn entry(message: &str, process: u64) -> String {
        json!({"timestamp": "2026-12-24 18:52:11.123456+0100", "eventMessage": message, "processID": process, "processImagePath": "/kernel"}).to_string()
    }

    #[test]
    fn a_failed_read_of_the_kernel_is_found() {
        for (message, disk) in [("disk2s1: I/O error.", Some("disk2s1")), ("disk0: media error.", Some("disk0")), ("disk1: I/O error.\n", Some("disk1")), ("disk0s1s1: I/O timeout.", Some("disk0s1s1")), ("disk3: device error.", Some("disk3")), ("disk3: no space for data.", None), ("disk: I/O error.", None), ("disk2 x: I/O error.", None), ("disk2: a: I/O error.", None), ("x: I/O error.", None), ("disk2: I/O error", None)] {
            assert_eq!(decode(&entry(message, 0)).unwrap(), disk.map(|d| (d.to_string(), NOW - 600)), "{message}");
            assert_eq!(decode(&entry(message, 1)), Ok(None), "another program");
        }
        for bad in ["", "{}", "[]", r#"{"timestamp":"x","eventMessage":"disk2: I/O error."}"#] {
            assert_eq!(decode(bad), Err(()));
        }
        let r = report(Ok(Printed { lines: vec![entry("disk2: I/O error.", 0), entry("other", 0), "{".into()], code: Some(0), ..Default::default() }), || panic!("not asked"), NOW);
        assert_eq!((r.examined, r.skipped, r.unjudged, r.observations.len(), r.stopped.as_ref()), (3, 1, 1, 1, None));
        assert!(Report::build(vec![r], NOW).findings[0].text.contains("\u{201c}disk2\u{201d} once"));
    }

    #[test]
    fn what_is_asked_for() {
        assert_eq!(arguments()[..6], ["show", "--style", "ndjson", "--last", "1d", "--predicate"]);
        assert!(arguments()[6].starts_with("processID == 0 AND eventMessage BEGINSWITH \"disk\" AND (eventMessage CONTAINS \": I/O error.\" OR "));
        assert!(is_entry("{\"a\":1}") && !is_entry("{\"count\":0,\"finished\":1}") && !is_entry("Timestamp") && !is_entry(""));
    }

    #[test]
    fn a_log_that_was_not_read_says_why() {
        let of = |lines: Vec<String>, timed_out, more, code, messages: &str| {
            let r = report(Ok(Printed { lines, timed_out, more, code, messages: messages.into() }), || true, NOW);
            (r.state, r.stopped)
        };
        let not = |why: &str| (SourceState::NotReadable(why.into()), None);
        let part = |why: &str| (SourceState::Readable, Some(why.to_string()));
        let one = || vec![entry("disk2: I/O error.", 0)];
        assert_eq!(of(vec![], false, false, Some(0), ""), (SourceState::Readable, None), "a quiet day");
        assert_eq!(of(vec![], false, false, Some(77), "log: Could not open local log store: Operation not permitted"), not("access denied (this account may not read this log)"));
        assert_eq!(of(vec![], false, false, Some(64), "x"), not("log ended with error 64"));
        assert_eq!(of(vec![], true, false, None, ""), not("log did not answer in 60 s"));
        assert_eq!(of(one(), true, false, None, ""), part("log did not answer in 60 s"));
        assert_eq!(of(one(), false, true, None, ""), part("there were more entries than TMOP reads, and the newest are missing"));
        assert_eq!(of(one(), false, false, Some(1), ""), part("log ended with error 1"));
        // An account without the right may get an empty answer and no error.
        let empty = || Ok(Printed { code: Some(0), ..Default::default() });
        assert_eq!(report(empty(), || false, NOW).state, SourceState::NotReadable("log showed this account no entry at all; administrators can read it".into()));
        assert_eq!(report(Err(Error::from(ErrorKind::NotFound)), || true, NOW).state, SourceState::NotAvailable);
    }
}

mod drives_276 {
    use super::*;
    use crate::findings::macos::drives::*;

    fn dict(inner: &str) -> String {
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>{inner}</dict></plist>")
    }

    fn of(disks: &[(&str, &str)]) -> SourceReport {
        let list = dict(&format!("<key>WholeDisks</key><array>{}</array>", disks.iter().map(|(d, _)| format!("<string>{d}</string>")).collect::<String>()));
        read_all(NOW, |a| match a {
            ["list", "-plist", "physical"] => Ok(list.clone()),
            ["info", "-plist", disk] => Ok(dict(&format!("<key>MediaName</key><string>Made Up</string><key>SerialNumber</key><string>SERIAL99</string>{}", disks.iter().find(|(d, _)| d == disk).unwrap().1))),
            other => panic!("{other:?}"),
        })
    }

    use crate::findings::SourceReport;

    #[test]
    fn each_word_of_the_status() {
        let word = |w: &str| format!("<key>SMARTStatus</key><string>{w}</string>");
        let (good, bad, no, new) = (word("Verified"), word("Failing"), word("Not Supported"), word("Something new"));
        let r = of(&[("disk0", &good), ("disk1", &bad), ("disk2", &no), ("disk3", &new), ("disk4", ""), ("../x", &bad)]);
        assert_eq!((r.examined, r.by_design), (2, false));
        assert_eq!(r.stopped.as_deref(), Some("Disks disk3, disk4: no reading (the drive's answer is not plausible) \u{b7} Disk disk2: TMOP cannot read the health of this kind of drive"));
        let f = Report::build(vec![r], NOW).findings;
        assert_eq!(f.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["Disk disk1 (\u{201c}Made Up\u{201d}) says that it is about to fail"]);
        assert!(!format!("{f:?}").contains("SERIAL99"));
        let r = of(&[("disk2", &no)]);
        assert!(matches!(r.state, SourceState::NotReadable(_)) && r.by_design, "a virtual machine");
        assert_eq!(of(&[]).state, SourceState::NotReadable("macOS listed no drive".into()));
    }

    #[test]
    fn an_answer_that_did_not_come_says_why() {
        let run = |code, timed_out| answer(Ok(Printed { code, timed_out, lines: vec!["a".into(), "b".into()], ..Default::default() }));
        assert_eq!(run(Some(0), false), Ok("a\nb".into()));
        assert_eq!(run(Some(1), false), Err("diskutil ended with error 1".into()));
        assert_eq!(run(None, true), Err("diskutil did not answer in 20 s".into()));
        assert_eq!(read_all(NOW, |_| Ok("x".into())).state, SourceState::NotReadable("the reply could not be decoded".into()));
    }
}

#[test]
fn each_thermal_state() {
    let of = |state| {
        let r = thermal::report(state, NOW);
        (r.state.clone(), r.observations.first().map(|o| (o.rule.id, o.rule.severity)))
    };
    assert_eq!([of(0), of(1)], [(SourceState::Readable, None), (SourceState::Readable, None)]);
    assert_eq!(of(2).1, Some(("F-mac-hot", Severity::Warning)));
    assert_eq!(of(3).1, Some(("F-mac-very-hot", Severity::Error)));
    for other in [-1, 4] {
        assert_eq!(of(other).0, SourceState::NotReadable("the read failed".into()));
    }
}
