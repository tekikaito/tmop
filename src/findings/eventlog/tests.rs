//! Rule 58 on made-up events. Every XML text here is written by hand in the shape `EvtRender`
//! writes (the System block, then EventData or UserData); no event of a real PC is in it.

use super::*;
use crate::findings::{Report, SourceState};

/// 2026-12-24 18:02:11 UTC.
const T0: i64 = 1_798_135_331;
const NOW: i64 = T0 + 3600;

fn event(provider: &str, extra_provider: &str, id: u32, level: u8, time: &str, data: &str) -> String {
    format!(
        "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='{provider}'{extra_provider}/><EventID Qualifiers='49156'>{id}</EventID><Version>0</Version><Level>{level}</Level><Task>0</Task><Keywords>0x80000000000000</Keywords><TimeCreated SystemTime='{time}'/><EventRecordID>4242</EventRecordID><Correlation/><Execution ProcessID='4' ThreadID='8'/><Channel>System</Channel><Computer>TEST-PC</Computer><Security UserID='S-1-5-18'/></System>{data}</Event>"
    )
}

fn disk7(time: &str, dev: &str) -> String {
    event("disk", "", 7, 2, time, &format!("<EventData><Data>{dev}</Data><Binary>0000000002003000</Binary></EventData>"))
}

const TIME: &str = "2026-12-24T18:02:11.1234567Z";

fn raw(events: Vec<String>) -> Result<Raw, ReadError> {
    Ok(Raw { events, unrendered: 0, capped: false })
}

#[test]
fn times_parse_as_utc() {
    assert_eq!(parse_time(TIME), Some(T0));
    assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_time("1600-12-31T23:59:59Z"), None, "before 1601 is not an event time");
    assert_eq!(parse_time("2024-02-29T00:00:00Z"), Some(1_709_164_800));
    for bad in ["", "2023-02-29T00:00:00Z", "2026-12-24T18:02:11", "2026-12-24 18:02:11Z", "2026-13-01T00:00:00Z", "2026-12-24T24:00:00Z", "2026-12-24T18:02:11.Z", "2026-12-24T18:02:11.1234567890Z", "２026-12-24T18:02:11Z", "+026-12-24T18:02:11Z", "2026-12-24T18:02:1xZ"] {
        assert_eq!(parse_time(bad), None, "{bad:?}");
    }
}

#[test]
fn the_query_filters_level_and_days() {
    assert_eq!(query(7), "*[System[(Level=1 or Level=2 or Level=3) and TimeCreated[timediff(@SystemTime) <= 604800000]]]");
    assert!(query(u32::MAX).contains("371085174288000000"), "no overflow for any number of days");
}

#[test]
fn a_bad_block_event_decodes_without_the_computer_or_user() {
    let e = decode(&disk7(TIME, "\\Device\\Harddisk0\\DR0")).unwrap();
    assert_eq!(e.provider, "disk");
    assert_eq!(e.id, 7);
    assert_eq!(e.level, Some(2));
    assert_eq!(e.time, T0);
    assert_eq!(e.record, Some(4242));
    assert_eq!(e.channel, "System");
    assert_eq!(e.data, vec![(None, "\\Device\\Harddisk0\\DR0".to_string())]);
    let o = observe(&e).unwrap();
    assert_eq!(o.rule.id, "F-disk-bad-block");
    assert_eq!(o.subject, "Disk 0");
    let all = format!("{o:?}");
    assert!(!all.contains("TEST-PC") && !all.contains("S-1-5-18"), "the computer and user are not kept");
}

#[test]
fn repeated_bad_blocks_are_one_finding_with_a_count() {
    let events = vec![disk7("2026-12-24T18:02:11Z", "\\Device\\Harddisk0\\DR0"), disk7("2026-12-24T19:00:00Z", "\\Device\\Harddisk0\\DR0"), disk7("2026-12-24T17:00:00Z", "\\Device\\Harddisk0\\DR0"), disk7("2026-12-24T18:30:00Z", "\\Device\\Harddisk1\\DR1")];
    let r = Report::build(vec![report(Channel::System, raw(events), NOW, DAYS)], NOW);
    assert_eq!(r.findings.len(), 2);
    let d0 = r.findings.iter().find(|f| f.subject == "Disk 0").unwrap();
    assert_eq!(d0.count, 3);
    assert_eq!(d0.first, parse_time("2026-12-24T17:00:00Z").unwrap());
    assert_eq!(d0.last, parse_time("2026-12-24T19:00:00Z").unwrap());
    assert_eq!(d0.text, "Disk 0 reported 3 bad blocks");
    assert_eq!(d0.testing_rule, 58);
    assert_eq!(d0.source.id, "windows-event-log/system");
    let d1 = r.findings.iter().find(|f| f.subject == "Disk 1").unwrap();
    assert_eq!(d1.text, "Disk 1 reported 1 bad block");
}

/// Each row of the table gives its rule, with its subject, on a made-up event of its shape.
#[test]
fn each_row_gives_its_rule() {
    let cases: Vec<(String, &str, &str, &str)> = vec![
        (event("Microsoft-Windows-Kernel-Power", "", 41, 1, TIME, "<EventData><Data Name='BugcheckCode'>0</Data><Data Name='PowerButtonTimestamp'>0</Data></EventData>"), "F-unclean-restart", "", "Windows restarted without shutting down cleanly once"),
        (event("EventLog", "", 6008, 2, TIME, "<EventData><Data>18:01:00</Data><Data>24.12.2026</Data></EventData>"), "F-unexpected-shutdown", "", "Windows recorded an unexpected shutdown once"),
        (event("Microsoft-Windows-WER-SystemErrorReporting", " EventSourceName='BugCheck'", 1001, 2, TIME, "<EventData><Data Name='param1'>0x0000009f (0x0000000000000003, 0xffff000000000001)</Data><Data Name='param2'>C:\\Windows\\MEMORY.DMP</Data></EventData>"), "F-bugcheck", "stop code 0x0000009f", "Windows stopped with a blue screen (stop code 0x0000009f) once"),
        (event("disk", "", 11, 2, TIME, "<EventData><Data>\\Device\\Harddisk2\\DR2</Data></EventData>"), "F-disk-controller-error", "Disk 2", "The controller of Disk 2 reported an error once"),
        (event("disk", "", 51, 3, TIME, "<EventData><Data>\\Device\\Harddisk0\\DR0</Data></EventData>"), "F-disk-paging-error", "Disk 0", "Disk 0 had an error while Windows paged memory once"),
        (event("disk", "", 153, 3, TIME, "<EventData><Data>\\Device\\Harddisk3\\DR3</Data><Data>0x1000</Data><Data>3</Data></EventData>"), "F-disk-io-retried", "Disk 3", "Disk 3 had to retry a read or write once"),
        (event("disk", "", 157, 3, TIME, "<EventData><Data>\\Device\\Harddisk4\\DR10</Data><Data>4</Data></EventData>"), "F-disk-surprise-removed", "Disk 4", "Disk 4 disappeared while in use once"),
        (event("Ntfs", "", 55, 2, TIME, "<EventData><Data Name='DriveName'>C:</Data></EventData>"), "F-file-system-error", "C:", "The file system on C: reported a problem once"),
        (event("Microsoft-Windows-Ntfs", "", 98, 2, TIME, "<EventData><Data Name='VolumeId'>{x}</Data><Data Name='DeviceName'>\\Device\\HarddiskVolume3</Data></EventData>"), "F-file-system-error", "\\Device\\HarddiskVolume3", "The file system on \\Device\\HarddiskVolume3 reported a problem once"),
        (event("Microsoft-Windows-WHEA-Logger", "", 18, 2, TIME, "<EventData><Data Name='ErrorSource'>3</Data></EventData>"), "F-hardware-error", "", "Windows recorded 1 hardware error"),
        (event("Microsoft-Windows-WHEA-Logger", "", 17, 3, TIME, "<EventData><Data Name='ErrorSource'>4</Data></EventData>"), "F-hardware-corrected", "", "Windows recorded 1 corrected hardware error"),
        (event("Application Error", "", 1000, 2, TIME, "<EventData><Data>tool.exe</Data><Data>1.0.0.0</Data><Data>00000000</Data><Data>ntdll.dll</Data></EventData>"), "F-app-crash", "tool.exe", "tool.exe crashed once"),
        (event("Application Error", "", 1000, 2, TIME, "<EventData><Data Name='AppName'>other.exe</Data><Data Name='AppPath'>C:\\Users\\alex\\other.exe</Data></EventData>"), "F-app-crash", "other.exe", "other.exe crashed once"),
        (event("Service Control Manager", " EventSourceName='Service Control Manager'", 7034, 2, TIME, "<EventData><Data Name='param1'>Test Service</Data><Data Name='param2'>1</Data></EventData>"), "F-service-crash", "Test Service", "The service \u{201c}Test Service\u{201d} stopped unexpectedly once"),
        (event("Service Control Manager", "", 7031, 2, TIME, "<EventData><Data Name='param1'>Test Service</Data></EventData>"), "F-service-crash", "Test Service", "The service \u{201c}Test Service\u{201d} stopped unexpectedly once"),
        (event("Service Control Manager", "", 7000, 2, TIME, "<EventData><Data Name='param1'>Other Service</Data><Data Name='param2'>%%2</Data></EventData>"), "F-service-start-failed", "Other Service", "The service \u{201c}Other Service\u{201d} failed to start once"),
        (event("Service Control Manager", "", 7022, 2, TIME, "<EventData><Data Name='param1'>Other Service</Data></EventData>"), "F-service-start-failed", "Other Service", "The service \u{201c}Other Service\u{201d} failed to start once"),
        (event("Service Control Manager", "", 7023, 2, TIME, "<EventData><Data Name='param1'>Third</Data></EventData>"), "F-service-failed", "Third", "The service \u{201c}Third\u{201d} stopped with an error once"),
        (event("Service Control Manager", "", 7024, 2, TIME, "<EventData><Data Name='param1'>Third</Data></EventData>"), "F-service-failed", "Third", "The service \u{201c}Third\u{201d} stopped with an error once"),
    ];
    for (xml, rule, subject, text) in cases {
        let e = decode(&xml).unwrap_or_else(|err| panic!("{err:?} for {xml}"));
        let o = observe(&e).unwrap_or_else(|| panic!("no observation for {xml}"));
        assert_eq!(o.rule.id, rule, "{xml}");
        assert_eq!(o.subject, subject, "{xml}");
        assert_eq!(o.rule.text(&o.subject, 1), text);
        assert!(o.data.iter().any(|(k, v)| k == "EventID" && *v == e.id.to_string()), "the raw data is kept");
    }
}

#[test]
fn provider_names_match_without_case_or_spaces() {
    for p in ["EventLog", "Event Log", "eventlog", "EVENT LOG"] {
        let e = decode(&event(p, "", 6008, 2, TIME, "")).unwrap();
        assert_eq!(observe(&e).map(|o| o.rule.id), Some("F-unexpected-shutdown"), "{p}");
    }
}

#[test]
fn other_events_are_looked_at_and_left_out() {
    let others = vec![
        event("disk", "", 8, 2, TIME, ""),
        event("Some-Vendor-Driver", "", 7, 2, TIME, ""),
        event("Application Hang", "", 1002, 2, TIME, ""),
        event("Microsoft-Windows-Kernel-Power", "", 42, 4, TIME, ""),
        event("Service Control Manager", "", 7036, 4, TIME, ""),
    ];
    let n = others.len() as u32;
    let rep = report(Channel::System, raw(others), NOW, DAYS);
    assert!(rep.observations.is_empty());
    assert_eq!(rep.examined, n);
    assert_eq!(rep.skipped, 0);
    assert_eq!(rep.state, SourceState::Readable);
}

#[test]
fn a_critical_event_raises_the_severity() {
    let e = decode(&event("disk", "", 51, 1, TIME, "<EventData><Data>\\Device\\Harddisk0\\DR0</Data></EventData>")).unwrap();
    assert_eq!(observe(&e).unwrap().severity, Some(Severity::Critical));
    let e = decode(&event("disk", "", 51, 3, TIME, "<EventData><Data>\\Device\\Harddisk0\\DR0</Data></EventData>")).unwrap();
    assert_eq!(observe(&e).unwrap().severity, None);
}

#[test]
fn subjects_without_their_data_fall_back() {
    let e = decode(&event("disk", "", 7, 2, TIME, "<EventData><Data>\\Device\\HarddiskVolume2</Data></EventData>")).unwrap();
    let o = observe(&e).unwrap();
    assert_eq!(o.subject, "", "a volume is not a disk number");
    assert_eq!(o.rule.text(&o.subject, 2), "A disk reported 2 bad blocks");
    let e = decode(&event("BugCheck", "", 1001, 2, TIME, "<EventData><Data>not a code</Data></EventData>")).unwrap();
    assert_eq!(observe(&e).unwrap().subject, "");
    let e = decode(&event("Service Control Manager", "", 7034, 2, TIME, "")).unwrap();
    assert_eq!(observe(&e).unwrap().rule.text("", 3), "The service \u{201c}?\u{201d} stopped unexpectedly 3 times");
}

#[test]
fn user_data_leaves_are_kept_by_their_element_name() {
    let x = event("Microsoft-Windows-WHEA-Logger", "", 47, 3, TIME, "<UserData><Info xmlns='x'><ErrorSource>2</ErrorSource><Nested><Leaf>v</Leaf></Nested><Empty/></Info></UserData>");
    let e = decode(&x).unwrap();
    assert_eq!(e.data, vec![(Some("ErrorSource".into()), "2".into()), (Some("Leaf".into()), "v".into()), (Some("Empty".into()), String::new())]);
}

#[test]
fn values_are_capped_and_entities_decoded() {
    let long = "x".repeat(MAX_VALUE + 50);
    let items: String = (0..MAX_DATA + 10).map(|i| format!("<Data Name='n{i}'>{}</Data>", if i == 0 { long.as_str() } else { "a &amp; b" })).collect();
    let e = decode(&event("disk", "", 7, 2, TIME, &format!("<EventData>{items}</EventData>"))).unwrap();
    assert_eq!(e.data.len(), MAX_DATA);
    assert_eq!(e.data[0].1.chars().count(), MAX_VALUE + 1);
    assert!(e.data[0].1.ends_with('\u{2026}'));
    assert_eq!(e.data[1].1, "a & b");
}

#[test]
fn broken_events_are_skipped_and_counted() {
    let good = disk7(TIME, "\\Device\\Harddisk0\\DR0");
    let broken = vec![
        String::new(),
        "not xml".into(),
        good[..good.len() / 2].to_string(),
        event("", "", 7, 2, TIME, ""),
        event("disk", "", 7, 2, "yesterday", ""),
        good.replace("<EventID Qualifiers='49156'>7</EventID>", "<EventID>seven</EventID>"),
        good.replace("<EventID Qualifiers='49156'>7</EventID>", "<EventID>99999999999</EventID>"),
        "<Event><System><Provider Name='disk'/></System>".into(),
        "x".repeat(xml::MAX_INPUT + 1),
    ];
    let n = broken.len() as u32;
    let mut events = broken;
    events.push(good);
    let rep = report(Channel::System, Ok(Raw { events, unrendered: 2, capped: false }), NOW, DAYS);
    assert_eq!(rep.skipped, n + 2);
    assert_eq!(rep.examined, n + 3);
    assert_eq!(rep.observations.len(), 1);
    assert_eq!(rep.state, SourceState::Readable);
}

#[test]
fn every_cut_of_an_event_is_handled() {
    let x = event("Application Error", "", 1000, 2, TIME, "<EventData><Data Name='AppName'>tööl.exe</Data><Data Name='AppPath'>C:\\Users\\alex\\tööl.exe</Data></EventData>");
    for end in (0..x.len()).filter(|e| x.is_char_boundary(*e)) {
        if let Ok(e) = decode(&x[..end]) {
            let _ = observe(&e);
        }
    }
    assert!(decode(&x).is_ok());
}

#[test]
fn hostile_xml_does_not_panic() {
    let deep = format!("{}{}", "<a>".repeat(10_000), "</a>".repeat(10_000));
    let wide = format!("<Event><System><Provider Name='disk'/><EventID>7</EventID><TimeCreated SystemTime='{TIME}'/></System><EventData>{}</EventData></Event>", "<Data>&#x10FFFF;&#0;&#xD800;</Data>".repeat(3000));
    let attrs = format!("<Event {}/>", (0..10_000).map(|i| format!("a{i}='1'")).collect::<Vec<_>>().join(" "));
    for x in [deep, wide, attrs, "<".repeat(100_000), "&".repeat(100_000), "<Event><![CDATA[".into(), "\u{0}\u{FFFF}<\u{0}>".into()] {
        let _ = decode(&x);
    }
}

#[test]
fn events_older_than_the_range_are_left_out() {
    let old = disk7("2026-12-01T00:00:00Z", "\\Device\\Harddisk0\\DR0");
    let rep = report(Channel::System, raw(vec![old]), NOW, DAYS);
    assert!(rep.observations.is_empty());
    assert_eq!(rep.skipped, 0);
}

#[test]
fn a_capped_read_says_so() {
    let rep = report(Channel::Application, Ok(Raw { events: vec![], unrendered: 0, capped: true }), NOW, DAYS);
    assert!(rep.capped);
    let r = Report::build(vec![rep], NOW);
    assert!(r.sources[0].capped);
}

#[test]
fn an_unreadable_channel_is_not_readable_with_the_reason_never_empty() {
    let cases = [
        (ReadError { code: ERROR_ACCESS_DENIED, after: 0 }, "not readable: access denied (this account may not read this log)"),
        (ReadError { code: ERROR_EVT_CHANNEL_NOT_FOUND, after: 0 }, "not readable: this log does not exist on this PC"),
        (ReadError { code: 1234, after: 0 }, "not readable: Windows error 1234"),
        (ReadError { code: 15011, after: 64 }, "not readable: Windows error 15011, after 64 events had been read"),
        (ReadError { code: 15011, after: 1 }, "not readable: Windows error 15011, after 1 event had been read"),
    ];
    for (err, text) in cases {
        let rep = report(Channel::System, Err(err), NOW, DAYS);
        assert_eq!(rep.state.text(), text);
        let r = Report::build(vec![rep], NOW);
        assert!(r.findings.is_empty());
        assert!(!r.all_read());
        assert_ne!(r.summary(), "No problems found in the sources read");
    }
}

#[test]
fn every_row_names_a_rule_of_this_source() {
    for row in TABLE {
        let rules: Vec<&Rule> = match row.pick {
            Pick::One(r) => vec![r],
            Pick::ByLevel { error, corrected } => vec![error, corrected],
        };
        for r in rules {
            assert_eq!(r.testing_rule, 58);
            assert!(r.id.starts_with("F-"));
            assert!(!r.text("Disk 0", 2).is_empty());
        }
    }
}

#[cfg(not(windows))]
#[test]
fn off_windows_the_event_log_is_not_available() {
    for s in sources() {
        let r = s.read(NOW);
        assert_eq!(r.state, SourceState::NotAvailable);
        assert_eq!(r.state.text(), "not available on this system yet");
    }
}
