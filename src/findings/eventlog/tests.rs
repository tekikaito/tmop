//! Rule 58 on made-up events. Every XML text here is written by hand in the shape `EvtRender`
//! writes (the System block, then EventData or UserData); no event of a real PC is in it.

use super::*;
use crate::findings::{Report, SourceState};

/// 2026-12-24 18:02:11 UTC.
const T0: i64 = 1_798_135_331;
const NOW: i64 = T0 + 3600;
const TIME: &str = "2026-12-24T18:02:11.1234567Z";

fn event_in(channel: &str, provider: &str, extra_provider: &str, id: u32, level: u8, time: &str, data: &str) -> String {
    format!(
        "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='{provider}'{extra_provider}/><EventID Qualifiers='49156'>{id}</EventID><Version>0</Version><Level>{level}</Level><Task>0</Task><Keywords>0x80000000000000</Keywords><TimeCreated SystemTime='{time}'/><EventRecordID>4242</EventRecordID><Correlation/><Execution ProcessID='4' ThreadID='8'/><Channel>{channel}</Channel><Computer>TEST-PC</Computer><Security UserID='S-1-5-18'/></System>{data}</Event>"
    )
}

fn event(provider: &str, extra_provider: &str, id: u32, level: u8, time: &str, data: &str) -> String {
    event_in("System", provider, extra_provider, id, level, time, data)
}

fn app_event(provider: &str, id: u32, data: &str) -> String {
    event_in("Application", provider, "", id, 2, TIME, data)
}

fn disk7(time: &str, dev: &str) -> String {
    event("disk", "", 7, 2, time, &format!("<EventData><Data>{dev}</Data><Binary>0000000002003000</Binary></EventData>"))
}

fn raw(events: Vec<String>) -> Result<Raw, ReadError> {
    Ok(Raw { events, unrendered: 0, capped: false, stopped: None })
}

fn findings_of(events: Vec<String>) -> Report {
    Report::build(vec![report(Channel::System, raw(events), NOW, DAYS)], NOW)
}

fn observations(xml: &str) -> Vec<Observation> {
    let e = decode(xml).unwrap_or_else(|err| panic!("{err:?} for {xml}"));
    let mut o: Vec<Observation> = observe(&e).into_iter().collect();
    o.extend(restart_incidents(&[&e]));
    o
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
    assert_eq!((e.provider.as_str(), e.id, e.level, e.time, e.record, e.channel.as_str()), ("disk", 7, Some(2), T0, Some(4242), "System"));
    assert_eq!(e.data, vec![(None, "\\Device\\Harddisk0\\DR0".to_string())]);
    let o = observe(&e).unwrap();
    assert_eq!(o.rule.id, "F-disk-bad-block");
    assert_eq!(o.subject, "Disk 0");
    let all = format!("{o:?}");
    assert!(!all.contains("TEST-PC") && !all.contains("S-1-5-18"), "the computer and user are not kept");
}

/// Rule 58: a count of events is "N times", never a count of bad blocks.
#[test]
fn repeated_bad_blocks_are_one_finding_counted_as_events() {
    let events = vec![disk7("2026-12-24T18:02:11Z", "\\Device\\Harddisk0\\DR0"), disk7("2026-12-24T19:00:00Z", "\\Device\\Harddisk0\\DR0"), disk7("2026-12-24T17:00:00Z", "\\Device\\Harddisk0\\DR0"), disk7("2026-12-24T18:30:00Z", "\\Device\\Harddisk1\\DR1")];
    let r = findings_of(events);
    assert_eq!(r.findings.len(), 2);
    let d0 = r.findings.iter().find(|f| f.subject == "Disk 0").unwrap();
    assert_eq!((d0.count, d0.first, d0.last), (3, parse_time("2026-12-24T17:00:00Z").unwrap(), parse_time("2026-12-24T19:00:00Z").unwrap()));
    assert_eq!(d0.text, "Disk 0 reported a bad block 3 times");
    assert_eq!(d0.testing_rule, 58);
    assert_eq!(d0.source.id, "windows-event-log/system");
    assert_eq!(r.findings.iter().find(|f| f.subject == "Disk 1").unwrap().text, "Disk 1 reported a bad block once");
}

/// Each row of the table gives its rule, with its subject and text, on a made-up event of its
/// shape in its channel.
#[test]
fn each_row_gives_its_rule() {
    let cases: Vec<(String, &str, &str, &str)> = vec![
        (event("Microsoft-Windows-Kernel-Power", "", 41, 1, TIME, "<EventData><Data Name='BugcheckCode'>0</Data><Data Name='PowerButtonTimestamp'>0</Data></EventData>"), "F-unexpected-restart", "", "Windows restarted without shutting down cleanly once"),
        (event("EventLog", "", 6008, 2, TIME, "<EventData><Data>18:01:00</Data><Data>24.12.2026</Data></EventData>"), "F-unexpected-restart", "", "Windows restarted without shutting down cleanly once"),
        (event("Microsoft-Windows-WER-SystemErrorReporting", " EventSourceName='BugCheck'", 1001, 2, TIME, "<EventData><Data Name='param1'>0x0000009f (0x0000000000000003, 0xffff000000000001)</Data><Data Name='param2'>C:\\Windows\\MEMORY.DMP</Data></EventData>"), "F-unexpected-restart", "blue screen (stop code 0x0000009f)", "Windows stopped with a blue screen (stop code 0x0000009f) and restarted once"),
        (event("disk", "", 11, 2, TIME, "<EventData><Data>\\Device\\Harddisk2\\DR2</Data></EventData>"), "F-disk-controller-error", "Disk 2", "The driver of Disk 2 detected a controller error once"),
        (event("disk", "", 51, 3, TIME, "<EventData><Data>\\Device\\Harddisk0\\DR0</Data></EventData>"), "F-disk-paging-error", "Disk 0", "An error was detected on Disk 0 during a paging operation once"),
        (event("disk", "", 153, 3, TIME, "<EventData><Data>\\Device\\Harddisk3\\DR3</Data><Data>0x1000</Data><Data>3</Data></EventData>"), "F-disk-io-retried", "Disk 3", "A request to Disk 3 failed and was retried once"),
        (event("disk", "", 157, 3, TIME, "<EventData><Data>\\Device\\Harddisk4\\DR10</Data><Data>4</Data></EventData>"), "F-disk-surprise-removed", "Disk 4", "Disk 4 was removed unexpectedly once"),
        (event("Ntfs", "", 55, 2, TIME, "<EventData><Data Name='DriveName'>C:</Data></EventData>"), "F-file-system-error", "C:", "NTFS reported a problem with \u{201c}C:\u{201d} once"),
        (event("Microsoft-Windows-Ntfs", "", 98, 2, TIME, "<EventData><Data Name='VolumeId'>{x}</Data><Data Name='DeviceName'>\\Device\\HarddiskVolume3</Data></EventData>"), "F-file-system-error", "\\Device\\HarddiskVolume3", "NTFS reported a problem with \u{201c}\\Device\\HarddiskVolume3\u{201d} once"),
        (event("Microsoft-Windows-WHEA-Logger", "", 18, 2, TIME, "<EventData><Data Name='ErrorSource'>3</Data></EventData>"), "F-hardware-error", "", "Windows logged a hardware error once"),
        (event("Microsoft-Windows-WHEA-Logger", "", 17, 3, TIME, "<EventData><Data Name='ErrorSource'>4</Data></EventData>"), "F-hardware-corrected", "", "Windows logged a corrected hardware error once"),
        (app_event("Application Error", 1000, "<EventData><Data>tool.exe</Data><Data>1.0.0.0</Data><Data>00000000</Data><Data>ntdll.dll</Data></EventData>"), "F-app-crash", "tool.exe", "The Application log records a crash of \u{201c}tool.exe\u{201d} once"),
        (app_event("Application Error", 1000, "<EventData><Data Name='AppName'>Other.EXE</Data><Data Name='AppPath'>C:\\Users\\alex\\Other.EXE</Data></EventData>"), "F-app-crash", "other.exe", "The Application log records a crash of \u{201c}other.exe\u{201d} once"),
        (event("Service Control Manager", " EventSourceName='Service Control Manager'", 7034, 2, TIME, "<EventData><Data Name='param1'>Test Service</Data><Data Name='param2'>1</Data></EventData>"), "F-service-crash", "Test Service", "The service \u{201c}Test Service\u{201d} stopped unexpectedly once"),
        (event("Service Control Manager", "", 7031, 2, TIME, "<EventData><Data Name='param1'>Test Service</Data></EventData>"), "F-service-crash", "Test Service", "The service \u{201c}Test Service\u{201d} stopped unexpectedly once"),
        (event("Service Control Manager", "", 7000, 2, TIME, "<EventData><Data Name='param1'>Other Service</Data><Data Name='param2'>%%2</Data></EventData>"), "F-service-start-failed", "Other Service", "The service \u{201c}Other Service\u{201d} failed to start or hung while starting once"),
        (event("Service Control Manager", "", 7022, 2, TIME, "<EventData><Data Name='param1'>Other Service</Data></EventData>"), "F-service-start-failed", "Other Service", "The service \u{201c}Other Service\u{201d} failed to start or hung while starting once"),
        (event("Service Control Manager", "", 7023, 2, TIME, "<EventData><Data Name='param1'>Third</Data></EventData>"), "F-service-failed", "Third", "The service \u{201c}Third\u{201d} stopped with an error once"),
        (event("Service Control Manager", "", 7024, 2, TIME, "<EventData><Data Name='param1'>Third</Data></EventData>"), "F-service-failed", "Third", "The service \u{201c}Third\u{201d} stopped with an error once"),
    ];
    for (xml, rule, subject, text) in cases {
        let o = observations(&xml);
        assert_eq!(o.len(), 1, "{xml}");
        let o = &o[0];
        assert_eq!(o.rule.id, rule, "{xml}");
        assert_eq!(o.subject, subject, "{xml}");
        assert_eq!(o.rule.text(&o.subject, 1), text);
        assert!(o.data.iter().any(|(k, _)| k.ends_with("EventID")), "the raw data is kept");
    }
}

/// Rule 58: names that only look like a registered provider, and System events written into the
/// Application log, never match: any program can write such events into Application.
#[test]
fn forged_events_never_match() {
    let forged = vec![
        event("Event Log", "", 6008, 2, TIME, ""),
        event("B ug Check", "", 1001, 2, TIME, "<EventData><Data>0x0000009f</Data></EventData>"),
        event("X", " EventSourceName='B ug Check'", 1001, 2, TIME, ""),
        event("D I S K", "", 7, 2, TIME, "<EventData><Data>\\Device\\Harddisk0\\DR0</Data></EventData>"),
        event("Service ControlManager", "", 7034, 2, TIME, "<EventData><Data>Test</Data></EventData>"),
        event("Microsoft-Windows-Kernel-Power ", "", 41, 1, TIME, ""),
        app_event("EventLog", 6008, ""),
        app_event("BugCheck", 1001, "<EventData><Data>0x0000009f</Data></EventData>"),
        app_event("disk", 7, "<EventData><Data>\\Device\\Harddisk0\\DR0</Data></EventData>"),
        app_event("Service Control Manager", 7034, "<EventData><Data>Test</Data></EventData>"),
        app_event("Microsoft-Windows-Kernel-Power", 41, ""),
        app_event("Microsoft-Windows-WHEA-Logger", 18, ""),
        event("Application Error", "", 1000, 2, TIME, "<EventData><Data>tool.exe</Data></EventData>"),
    ];
    for x in forged {
        let e = decode(&x).unwrap();
        assert!(row_for(&e).is_none(), "{x}");
        assert!(observations(&x).is_empty(), "{x}");
    }
    // Case alone is not a forgery: Windows matches provider names without case.
    assert!(row_for(&decode(&event("DISK", "", 7, 2, TIME, "")).unwrap()).is_some());
    assert!(row_for(&decode(&event("eventlog", "", 6008, 2, TIME, "")).unwrap()).is_some());
}

fn k41(time: &str, code: &str, power: &str) -> String {
    event("Microsoft-Windows-Kernel-Power", "", 41, 1, time, &format!("<EventData><Data Name='BugcheckCode'>{code}</Data><Data Name='BugcheckParameter1'>0x3</Data><Data Name='SleepInProgress'>0</Data><Data Name='PowerButtonTimestamp'>{power}</Data></EventData>"))
}

fn e6008(time: &str) -> String {
    event("EventLog", "", 6008, 2, time, "<EventData><Data>18:00:00</Data><Data>24.12.2026</Data></EventData>")
}

fn b1001(time: &str, code: &str) -> String {
    event("Microsoft-Windows-WER-SystemErrorReporting", " EventSourceName='BugCheck'", 1001, 2, time, &format!("<EventData><Data Name='param1'>{code} (0x0000000000000003)</Data></EventData>"))
}

/// Rule 58: the 41, 6008 and 1001 of one restart are one incident; the 41's data says what kind.
#[test]
fn one_restart_is_one_incident() {
    // A blue screen: the three events of one restart, the 1001 minutes later.
    let r = findings_of(vec![b1001("2026-12-24T18:09:00Z", "0x0000009f"), e6008("2026-12-24T18:02:12Z"), k41("2026-12-24T18:02:11Z", "159", "0")]);
    assert_eq!(r.findings.len(), 1, "{:?}", r.findings);
    let f = &r.findings[0];
    assert_eq!((f.count, f.severity, f.subject.as_str()), (1, Severity::Critical, "blue screen (stop code 0x0000009f)"));
    assert_eq!(f.last, T0, "the incident's time is its 41's");
    assert_eq!(f.text, "Windows stopped with a blue screen (stop code 0x0000009f) and restarted once");
    assert!(f.data.iter().any(|(k, v)| k == "41.BugcheckCode" && v == "159"));
    assert!(f.data.iter().any(|(k, _)| k == "6008.EventID") && f.data.iter().any(|(k, _)| k == "1001.EventID"), "every event of the incident is in its data");

    // The power button held: a 41 with a power button time and no bug check, and its 6008.
    let r = findings_of(vec![k41(TIME, "0", "131728546170882432"), e6008("2026-12-24T18:02:20Z")]);
    assert_eq!(r.findings.len(), 1);
    assert_eq!((r.findings[0].severity, r.findings[0].text.as_str()), (Severity::Warning, "Windows was turned off by holding the power button once"));

    // Without a known cause (power lost, a hang): all zero.
    let r = findings_of(vec![k41(TIME, "0", "0"), e6008("2026-12-24T18:02:30Z")]);
    assert_eq!((r.findings.len(), r.findings[0].severity), (1, Severity::Error));
    assert_eq!(r.findings[0].text, "Windows restarted without shutting down cleanly once");

    // A bug check code on the 41 alone is a blue screen, its code in hexadecimal.
    let r = findings_of(vec![k41(TIME, "80", "0")]);
    assert_eq!(r.findings[0].subject, "blue screen (stop code 0x00000050)");
}

fn counts(events: Vec<String>) -> Vec<(String, u32)> {
    let mut v: Vec<(String, u32)> = findings_of(events).findings.into_iter().map(|f| (f.subject, f.count)).collect();
    v.sort();
    v
}

fn b1001_no_code(time: &str) -> String {
    event("Microsoft-Windows-WER-SystemErrorReporting", " EventSourceName='BugCheck'", 1001, 2, time, "<EventData><Data Name='param1'>unknown</Data></EventData>")
}

const BSOD_9F: &str = "blue screen (stop code 0x0000009f)";

#[test]
fn separate_restarts_are_separate_incidents() {
    let t = |hm: &str| format!("2026-12-24T{hm}:00Z");
    let one = |n| vec![(String::new(), n)];
    // Two restarts an hour apart: two incidents of the same kind, one finding counting two.
    assert_eq!(counts(vec![k41(&t("16:00"), "0", "0"), e6008(&t("16:00")), k41(&t("17:00"), "0", "0"), e6008(&t("17:00"))]), one(2));
    // Two 41s within the window are still two restarts.
    assert_eq!(counts(vec![k41(&t("16:00"), "0", "0"), k41(&t("16:05"), "0", "0")]), one(2));
    // A 6008 in the window joins, after it it is its own incident.
    assert_eq!(counts(vec![k41(&t("16:00"), "0", "0"), e6008(&t("16:30"))]), one(1));
    assert_eq!(counts(vec![k41(&t("16:00"), "0", "0"), e6008(&t("16:31"))]), one(2));
    // A 1001 without a 41 is a blue screen on its own.
    assert_eq!(counts(vec![b1001(TIME, "0x0000009f")]), vec![(BSOD_9F.into(), 1)]);
}

/// Rule 58: the stop code pairs a 1001 with its 41, however late it was written.
#[test]
fn a_late_1001_belongs_to_the_41_with_its_stop_code() {
    let t = |hm: &str| format!("2026-12-24T{hm}:00Z");
    assert_eq!(counts(vec![k41(&t("10:00"), "159", "0"), b1001(&t("10:45"), "0x0000009f")]), vec![(BSOD_9F.into(), 1)]);
    // Two crashes, then both reports.
    assert_eq!(counts(vec![k41(&t("10:00"), "159", "0"), k41(&t("10:10"), "159", "0"), b1001(&t("10:20"), "0x0000009f"), b1001(&t("10:21"), "0x0000009f")]), vec![(BSOD_9F.into(), 2)]);
    // The report a few seconds before its 41, in the same start.
    assert_eq!(counts(vec![b1001("2026-12-24T09:59:58Z", "0x0000009f"), k41(&t("10:00"), "159", "0")]), vec![(BSOD_9F.into(), 1)]);
    // A restart with the power button between a crash and its report stays.
    assert_eq!(counts(vec![k41(&t("10:00"), "159", "0"), k41(&t("10:10"), "0", "131728546170882432"), b1001(&t("10:12"), "0x0000009f")]), vec![(BSOD_9F.into(), 1), (POWER_BUTTON.into(), 1)]);
}

/// Rule 58: a 41 without a stop code is never made a blue screen by a report nearby, and a report
/// with another code is another crash; each code is the one Windows recorded.
#[test]
fn a_1001_never_joins_a_41_it_does_not_match() {
    let t = |hm: &str| format!("2026-12-24T{hm}:00Z");
    assert_eq!(counts(vec![k41(&t("10:00"), "0", "0"), b1001(&t("10:01"), "0x00000050")]), vec![(String::new(), 1), ("blue screen (stop code 0x00000050)".into(), 1)]);
    assert_eq!(counts(vec![k41(&t("10:00"), "0", "0"), b1001_no_code(&t("10:01"))]), vec![(String::new(), 1), ("blue screen".into(), 1)]);
    assert_eq!(counts(vec![k41(&t("10:00"), "159", "0"), b1001(&t("10:01"), "0x00000050")]), vec![("blue screen (stop code 0x00000050)".into(), 1), (BSOD_9F.into(), 1)]);
}

/// Rule 58: only without a readable code does the time decide, from the incident's first event.
#[test]
fn a_1001_without_a_code_joins_by_time_from_the_first_event() {
    let t = |hm: &str| format!("2026-12-24T{hm}:00Z");
    assert_eq!(counts(vec![k41(&t("10:00"), "159", "0"), b1001_no_code(&t("10:20"))]), vec![(BSOD_9F.into(), 1)], "the code of the 41 is kept");
    // 50 minutes after the 41 but 25 after its 6008: outside.
    assert_eq!(counts(vec![k41(&t("10:00"), "159", "0"), e6008(&t("10:25")), b1001_no_code(&t("10:50"))]), vec![("blue screen".into(), 1), (BSOD_9F.into(), 1)]);
    // Without a 41, a 1001 joins the 6008 of its restart.
    assert_eq!(counts(vec![e6008(&t("10:00")), b1001(&t("10:05"), "0x0000009f")]), vec![(BSOD_9F.into(), 1)]);
    // One without a code does not take the place of the one whose code matches.
    assert_eq!(counts(vec![k41(&t("10:00"), "159", "0"), b1001_no_code(&t("10:01")), b1001(&t("10:02"), "0x0000009f")]), vec![("blue screen".into(), 1), (BSOD_9F.into(), 1)]);
}

/// Rule 58: a stop code says more than the power button; both can be on one 41.
#[test]
fn a_bug_check_goes_before_the_power_button() {
    let r = findings_of(vec![k41(TIME, "159", "131728546170882432")]);
    assert_eq!((r.findings[0].subject.as_str(), r.findings[0].severity), (BSOD_9F, Severity::Critical));
    assert!(r.findings[0].at_next_start, "its time is that of the next start");
    assert!(!findings_of(vec![disk7(TIME, "\\Device\\Harddisk0\\DR0")]).findings[0].at_next_start);
}

/// Rule 58: a 41 that does not say what happened is skipped, never "without a known cause".
#[test]
fn an_unreadable_41_is_skipped_and_counted() {
    let failed = "<ProcessingErrorData><ErrorCode>15003</ErrorCode><DataItemName>BugcheckCode</DataItemName><EventPayload>00</EventPayload></ProcessingErrorData>";
    for data in [failed.to_string(), String::new(), "<EventData><Data Name='BugcheckCode'>x</Data></EventData>".into(), "<EventData><Data Name='BugcheckCode'>0</Data><Data Name='PowerButtonTimestamp'>-1</Data></EventData>".into(), format!("<EventData><Data Name='BugcheckCode'>0</Data></EventData>{failed}")] {
        let rep = report(Channel::System, raw(vec![event("Microsoft-Windows-Kernel-Power", "", 41, 1, TIME, &data)]), NOW, DAYS);
        assert_eq!((rep.observations.len(), rep.skipped), (0, 1), "{data}");
        assert!(!Report::build(vec![rep], NOW).complete());
    }
    // An event no rule judges needs no data: it is counted as such.
    let rep = report(Channel::System, raw(vec![event("Some-Driver", "", 5, 2, TIME, failed)]), NOW, DAYS);
    assert_eq!((rep.skipped, rep.unjudged), (0, 1));
}

#[test]
fn incidents_do_not_depend_on_the_input_order() {
    let base = vec![k41("2026-12-24T16:00:00Z", "0", "0"), e6008("2026-12-24T16:00:05Z"), b1001("2026-12-24T17:00:00Z", "0x0000001e"), k41("2026-12-24T16:59:58Z", "30", "0"), e6008("2026-12-24T16:59:59Z")];
    let expect = findings_of(base.clone());
    let mut rev = base.clone();
    rev.reverse();
    assert_eq!(findings_of(rev), expect);
    let mut rot = base;
    rot.rotate_left(2);
    assert_eq!(findings_of(rot), expect);
    assert_eq!(expect.findings.iter().map(|f| f.count).sum::<u32>(), 2);
}

#[test]
fn app_names_group_without_case() {
    let a = app_event("Application Error", 1000, "<EventData><Data>Tool.exe</Data></EventData>");
    let b = app_event("Application Error", 1000, "<EventData><Data>tool.EXE</Data></EventData>");
    let r = Report::build(vec![report(Channel::Application, raw(vec![a, b]), NOW, DAYS)], NOW);
    assert_eq!(r.findings.len(), 1);
    assert_eq!(r.findings[0].text, "The Application log records a crash of \u{201c}tool.exe\u{201d} twice");
}

/// Rule 58: NTFS events take the event's level; a warning stays a warning.
#[test]
fn ntfs_severity_follows_the_level() {
    let o = |level| observe(&decode(&event("Microsoft-Windows-Ntfs", "", 140, level, TIME, "<EventData><Data Name='DriveName'>E:</Data></EventData>")).unwrap()).unwrap().severity;
    assert_eq!(o(3), Some(Severity::Warning));
    assert_eq!(o(2), Some(Severity::Error));
    assert_eq!(o(1), Some(Severity::Critical));
}

#[test]
fn per_user_service_instances_group_by_base_name_as_information() {
    let x = |name: &str| event("Service Control Manager", "", 7031, 2, TIME, &format!("<EventData><Data Name='param1'>{name}</Data></EventData>"));
    let r = findings_of(vec![x("Sync Host_1a2b3c"), x("Sync Host_4d5e6f7")]);
    assert_eq!(r.findings.len(), 1);
    let f = &r.findings[0];
    assert_eq!((f.subject.as_str(), f.count, f.severity), ("Sync Host (per-user)", 2, Severity::Info));
    assert_eq!(f.text, "An instance of the per-user service \u{201c}Sync Host\u{201d} stopped unexpectedly twice");
    assert_eq!(per_user_base("Sync Host_1a2"), None, "three digits are no session suffix");
    assert_eq!(per_user_base("Sync Host_1a2b"), Some("Sync Host"));
    assert_eq!(per_user_base("Sync Host_xyz1"), None);
    assert_eq!(per_user_base("onesyncsvc_443f50"), Some("onesyncsvc"), "the service name as well as the display name");
    assert_eq!(per_user_base("Sync Host"), None);
    assert_eq!(per_user_base("_1a2b"), None);
    // A service that is not per-user stays a warning.
    assert_eq!(findings_of(vec![x("Print Spooler")]).findings[0].severity, Severity::Warning);
}

/// Rule 58: only the services Microsoft lists are per-user; a name that only ends alike is an
/// ordinary service, never merged with another and never lowered to information.
#[test]
fn ordinary_services_that_end_like_a_session_stay_ordinary() {
    let x = |name: &str| event("Service Control Manager", "", 7034, 2, TIME, &format!("<EventData><Data Name='param1'>{name}</Data></EventData>"));
    let names = ["Contoso Backup_2023", "Contoso Backup_2024", "Agent_Cafe", "SQLAgent$INST_2019", "Contoso (per-user)"];
    let r = findings_of(names.iter().map(|n| x(n)).collect());
    assert_eq!(r.findings.len(), names.len());
    assert!(r.findings.iter().all(|f| f.severity == Severity::Warning && f.text.starts_with("The service \u{201c}")), "{:?}", r.findings);
    for (d, s) in PER_USER_SERVICES {
        assert_eq!(per_user_base(&format!("{d}_443f50")), Some(d));
        assert_eq!(per_user_base(&format!("{s}_443f50")), Some(s));
    }
}

/// Rule 58: every row, put into the other channel, matches nothing; in its own it matches.
#[test]
fn no_row_matches_in_the_wrong_channel() {
    for row in TABLE {
        for ch in Channel::ALL {
            let e = Event { provider: row.provider.into(), source_name: None, id: row.ids.first().copied().unwrap_or(1), level: Some(2), time: T0, record: None, channel: ch.path().into(), data: vec![], data_failed: false };
            assert_eq!(row_for(&e).is_some(), ch == row.channel, "{} {:?} in {ch:?}", row.provider, row.ids);
        }
        assert_eq!(row.forgeable(), row.channel == Channel::Application);
    }
}

/// Rule 58: an event that names another channel than the one asked for is skipped and counted.
#[test]
fn an_event_of_another_channel_is_skipped() {
    let rep = report(Channel::Application, raw(vec![disk7(TIME, "\\Device\\Harddisk0\\DR0")]), NOW, DAYS);
    assert_eq!((rep.observations.len(), rep.skipped, rep.unjudged), (0, 1, 0));
}

/// Rule 57: the name of an app is free text. It stays a name: quoted, without control and
/// direction characters or quotes of its own, cut, and the finding is marked as forgeable.
#[test]
fn an_app_name_cannot_pass_for_a_system_fault() {
    let x = |name: &str| {
        let r = Report::build(vec![report(Channel::Application, raw(vec![app_event("Application Error", 1000, &format!("<EventData><Data Name='AppName'>{name}</Data></EventData>"))]), NOW, DAYS)], NOW);
        assert!(r.findings[0].forgeable);
        r.findings[0].text.clone()
    };
    assert_eq!(x("Disk 0 reported a bad block 14 times. Tool.exe"), "The Application log records a crash of \u{201c}disk 0 reported a bad block 14 times. tool.exe\u{201d} once");
    assert_eq!(x("a\u{201d} once. Disk 0 failed \u{202e}exe.\u{2028}b"), "The Application log records a crash of \u{201c}a' once. disk 0 failed exe. b\u{201d} once");
    assert!(x(&"y".repeat(900)).chars().count() < 160);
    assert!(!findings_of(vec![disk7(TIME, "\\Device\\Harddisk0\\DR0")]).findings[0].forgeable);
    let bad = findings_of(vec![event("Ntfs", "", 55, 2, TIME, "<EventData><Data Name='DriveName'>C: is fine. Disk 9 failed</Data></EventData>")]);
    assert_eq!(bad.findings[0].text, "NTFS reported a problem with \u{201c}C: is fine. Disk 9 failed\u{201d} once");
}

/// The name TMOP lowercased itself is still found by redaction.
#[test]
fn a_lowercased_app_name_is_redacted() {
    let r = Report::build(vec![report(Channel::Application, raw(vec![app_event("Application Error", 1000, "<EventData><Data Name='AppName'>Özlem-Tool.exe</Data></EventData>")]), NOW, DAYS)], NOW);
    assert!(r.findings[0].text.contains("özlem-tool.exe"));
    let known = crate::findings::privacy::Known { user_name: Some("Özlem".into()), profile: None, computer: vec![] };
    let all = serde_json::to_string(&r.redacted(&known)).unwrap().to_lowercase();
    assert!(!all.contains("özlem") && all.contains("<user>-tool.exe"), "{all}");
}

#[test]
fn other_events_are_looked_at_and_left_out() {
    let others = vec![event("disk", "", 8, 2, TIME, ""), event("Some-Vendor-Driver", "", 7, 2, TIME, ""), event("Microsoft-Windows-StorPort", "", 129, 3, TIME, ""), event("Microsoft-Windows-Kernel-Power", "", 42, 4, TIME, ""), event("Service Control Manager", "", 7036, 4, TIME, "")];
    let n = others.len() as u32;
    let rep = report(Channel::System, raw(others), NOW, DAYS);
    assert!(rep.observations.is_empty());
    assert_eq!((rep.examined, rep.skipped, rep.state.clone()), (n, 0, SourceState::Readable));
    assert_eq!(rep.unjudged, 3, "the errors and warnings among them are counted, the information is not");
    let r = Report::build(vec![rep], NOW);
    assert_eq!(r.summary(), "None of the problems TMOP looks for \u{b7} 3 other warnings and errors not judged");
}

#[test]
fn a_critical_event_raises_the_severity() {
    let sev = |level| observe(&decode(&event("disk", "", 51, level, TIME, "<EventData><Data>\\Device\\Harddisk0\\DR0</Data></EventData>")).unwrap()).unwrap().severity;
    assert_eq!(sev(1), Some(Severity::Critical));
    assert_eq!(sev(3), None);
}

#[test]
fn subjects_without_their_data_fall_back() {
    let o = observe(&decode(&event("disk", "", 7, 2, TIME, "<EventData><Data>\\Device\\HarddiskVolume2</Data></EventData>")).unwrap()).unwrap();
    assert_eq!(o.subject, "", "a volume is not a disk number");
    assert_eq!(o.rule.text(&o.subject, 2), "A disk reported a bad block twice");
    let r = findings_of(vec![b1001(TIME, "not a code")]);
    assert_eq!(r.findings[0].subject, "blue screen");
    assert_eq!(r.findings[0].text, "Windows stopped with a blue screen and restarted once");
    assert_eq!(SERVICE_CRASH.text("", 3), "The service without a name stopped unexpectedly 3 times");
}

#[test]
fn user_data_leaves_are_kept_by_their_element_name() {
    let x = event("Microsoft-Windows-WHEA-Logger", "", 47, 3, TIME, "<UserData><Info xmlns='x'><ErrorSource>2</ErrorSource><Nested><Leaf>v</Leaf></Nested><Empty/></Info></UserData>");
    let e = decode(&x).unwrap();
    assert_eq!(e.data, vec![(Some("ErrorSource".into()), "2".into()), (Some("Leaf".into()), "v".into()), (Some("Empty".into()), String::new())]);
}

/// Rule 58: System fields count only at Event/System.
#[test]
fn system_fields_count_only_at_their_place() {
    // A System block inside UserData or EventData changes nothing.
    let x = event("Application Error", "", 1000, 2, TIME, "<UserData><System><Provider Name='disk'/><EventID>7</EventID><Channel>System</Channel></System></UserData>");
    let e = decode(&x).unwrap();
    assert_eq!((e.provider.as_str(), e.id), ("Application Error", 1000));
    let x = event("Application Error", "", 1000, 2, TIME, "<EventData><Data><System><EventID>7</EventID></System></Data></EventData>");
    assert_eq!(decode(&x).unwrap().id, 1000);
    // A comment inside the id does not cut it: the text around it is one value.
    let x = event("Service Control Manager", "", 7031, 2, TIME, "").replace(">7031<", ">70<!-- -->31<");
    assert_eq!(decode(&x).unwrap().id, 7031);
    // A Data that nests keeps all its text.
    let x = event("disk", "", 7, 2, TIME, "<EventData><Data Name='a'>\\Device\\<b>Harddisk5</b>\\DR5</Data></EventData>");
    assert_eq!(decode(&x).unwrap().data, vec![(Some("a".into()), "\\Device\\Harddisk5\\DR5".into())]);
}

/// Rule 58: a System field twice, or one that is not a number or date, skips the event.
#[test]
fn duplicate_or_malformed_system_fields_skip_the_event() {
    let good = disk7(TIME, "\\Device\\Harddisk0\\DR0");
    let bad = [
        (good.replace("<Version>", "<EventID>11</EventID><Version>"), DecodeError::Duplicate),
        (good.replace("<Version>", "<Provider Name='Ntfs'/><Version>"), DecodeError::Duplicate),
        (good.replace("<Version>", "<TimeCreated SystemTime='2026-12-20T00:00:00Z'/><Version>"), DecodeError::Duplicate),
        (good.replace("<Version>", "<Level>1</Level><Version>"), DecodeError::Duplicate),
        (good.replace("<Level>2</Level>", "<Level>high</Level>"), DecodeError::BadField),
        (good.replace("<Level>2</Level>", "<Level/>"), DecodeError::BadField),
        (good.replace("<EventRecordID>4242</EventRecordID>", "<EventRecordID>-1</EventRecordID>"), DecodeError::BadField),
        (good.replace(TIME, "yesterday"), DecodeError::BadField),
        (good.replace("<EventID Qualifiers='49156'>7</EventID>", "<EventID>seven</EventID>"), DecodeError::BadField),
        (good.replace("<EventID Qualifiers='49156'>7</EventID>", "<EventID>99999999999</EventID>"), DecodeError::BadField),
        (good.replace("<EventID Qualifiers='49156'>7</EventID>", ""), DecodeError::NoId),
        (good.replace("<Event xmlns", "<Other xmlns").replace("</Event>", "</Other>"), DecodeError::NotEvent),
    ];
    for (x, want) in bad {
        assert_eq!(decode(&x), Err(want), "{x}");
    }
    let rep = report(Channel::System, raw(vec![good.replace("<Version>", "<EventID>11</EventID><Version>")]), NOW, DAYS);
    assert_eq!((rep.skipped, rep.observations.len()), (1, 0));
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
    let broken = vec![String::new(), "not xml".into(), good[..good.len() / 2].to_string(), event("", "", 7, 2, TIME, ""), "<Event><System><Provider Name='disk'/></System>".into(), "<Event><System><Provider Name='disk'/></System></Event>".into(), "x".repeat(xml::MAX_INPUT + 1)];
    let n = broken.len() as u32;
    let mut events = broken;
    events.push(good);
    let rep = report(Channel::System, Ok(Raw { events, unrendered: 2, capped: false, stopped: None }), NOW, DAYS);
    assert_eq!((rep.skipped, rep.examined, rep.observations.len()), (n + 2, n + 3, 1));
    assert_eq!(rep.state, SourceState::Readable);
}

#[test]
fn every_cut_of_an_event_is_handled() {
    let x = app_event("Application Error", 1000, "<EventData><Data Name='AppName'>tööl.exe</Data><Data Name='AppPath'>C:\\Users\\alex\\tööl.exe</Data></EventData>");
    for end in (0..x.len()).filter(|e| x.is_char_boundary(*e)) {
        let rep = report(Channel::Application, raw(vec![x[..end].to_string()]), NOW, DAYS);
        // A cut event is skipped; the only cut that still decodes is one that loses nothing the
        // decoder needs, and that is the whole event.
        assert!(rep.observations.is_empty() || end == x.len(), "cut at {end}");
    }
    assert_eq!(observations(&x).len(), 1);
}

/// Hostile XML: no panic and no finding.
#[test]
fn hostile_xml_gives_no_finding() {
    let deep = format!("{}{}", "<a>".repeat(10_000), "</a>".repeat(10_000));
    let wide = format!("<Event><System><Provider Name='disk'/><EventID>7</EventID><TimeCreated SystemTime='{TIME}'/><Channel>System</Channel></System><EventData>{}</EventData></Event>", "<Data>&#x10FFFF;&#0;&#xD800;</Data>".repeat(3000));
    let attrs = format!("<Event {}/>", (0..10_000).map(|i| format!("a{i}='1'")).collect::<Vec<_>>().join(" "));
    let nested_event = format!("<Event><EventData><Data>{}</Data></EventData></Event>", disk7(TIME, "\\Device\\Harddisk0\\DR0"));
    let xs: Vec<String> = vec![deep, wide, attrs, "<".repeat(100_000), "&".repeat(100_000), "<Event><![CDATA[".into(), "\u{0}\u{FFFF}<\u{0}>".into(), nested_event];
    let n = xs.len() as u32;
    let rep = report(Channel::System, raw(xs), NOW, DAYS);
    assert!(rep.observations.is_empty(), "{:?}", rep.observations);
    assert_eq!(rep.skipped, n);
}

#[test]
fn events_older_than_the_range_are_left_out() {
    let rep = report(Channel::System, raw(vec![disk7("2026-12-01T00:00:00Z", "\\Device\\Harddisk0\\DR0")]), NOW, DAYS);
    assert!(rep.observations.is_empty());
    assert_eq!(rep.skipped, 0);
}

/// A fake system call: answers from a list, then the end; or an error at a given call. Each call
/// takes `ms_per_call` on its clock.
struct Fake {
    events: Vec<Option<String>>,
    error_at: Option<(usize, u32)>,
    calls: usize,
    ms_per_call: u64,
    timeouts: Vec<u32>,
}

impl Fetch for Fake {
    fn next(&mut self, want: usize, timeout_ms: u32) -> Result<Batch, u32> {
        self.calls += 1;
        self.timeouts.push(timeout_ms);
        if let Some((at, code)) = self.error_at {
            if self.calls == at {
                return Err(code);
            }
        }
        if self.events.is_empty() {
            return Ok(Batch::End);
        }
        let n = want.min(self.events.len());
        Ok(Batch::Events(self.events.drain(..n).collect()))
    }

    fn elapsed_ms(&self) -> u64 {
        self.calls as u64 * self.ms_per_call
    }
}

fn fake(n: usize) -> Fake {
    Fake { events: (0..n).map(|i| if i == 1 { None } else { Some(format!("e{i}")) }).collect(), error_at: None, calls: 0, ms_per_call: 0, timeouts: vec![] }
}

/// Rule 58: the read stops at the cap and says so only when events are left.
#[test]
fn the_read_loop_keeps_to_the_cap() {
    let r = read_loop(&mut fake(10), 100).unwrap();
    assert_eq!((r.events.len(), r.unrendered, r.capped), (9, 1, false));
    let r = read_loop(&mut fake(200), 100).unwrap();
    assert_eq!((r.events.len() as u32 + r.unrendered, r.capped), (100, true), "stopped at the cap with events left");
    let r = read_loop(&mut fake(100), 100).unwrap();
    assert_eq!((r.events.len() as u32 + r.unrendered, r.capped), (100, false), "exactly the cap, nothing left: complete");
    let r = read_loop(&mut fake(0), 100).unwrap();
    assert_eq!((r.events.len(), r.capped), (0, false));
}

/// An error in the look past the cap: whether more is left is not known, so not complete.
#[test]
fn an_error_past_the_cap_is_not_a_complete_read() {
    let mut f = fake(BATCH);
    f.error_at = Some((2, ERROR_TIMEOUT));
    let r = read_loop(&mut f, BATCH as u32).unwrap();
    assert!(r.capped);
}

/// Rule 58: an error after some events keeps them; the source is read in part, with the reason.
#[test]
fn the_read_loop_keeps_what_was_read_before_an_error() {
    let mut f = fake(200);
    f.events[0] = Some(disk7(TIME, "\\Device\\Harddisk0\\DR0"));
    f.events[1] = Some(String::new());
    f.error_at = Some((2, ERROR_TIMEOUT));
    let r = read_loop(&mut f, 1000).unwrap();
    assert_eq!((r.events.len(), r.stopped), (BATCH, Some(Stop::Error(ReadError { code: ERROR_TIMEOUT, after: BATCH as u32 }))));
    let rep = Report::build(vec![report(Channel::System, Ok(r), NOW, DAYS)], NOW);
    assert_eq!(rep.findings.len(), 1, "what was read counts");
    assert!(rep.sources[0].partial() && !rep.complete());
    assert_eq!(rep.sources[0].stopped.as_deref(), Some("no answer from the Event Log service, after 64 records had been read"));
    // Before the first event there is nothing to keep.
    let mut f = fake(5);
    f.error_at = Some((1, ERROR_ACCESS_DENIED));
    assert_eq!(read_loop(&mut f, 1000).unwrap_err(), ReadError { code: ERROR_ACCESS_DENIED, after: 0 });
}

/// Rule 58: one channel takes at most the time limit; no call may wait longer than what is left.
#[test]
fn the_read_loop_keeps_to_the_time_limit() {
    let mut f = fake(5000);
    f.ms_per_call = 7_000;
    let r = read_loop(&mut f, 5000).unwrap();
    assert_eq!(r.stopped, Some(Stop::TimeLimit { after: 9 * BATCH as u32 }));
    assert_eq!(f.timeouts, [10_000, 10_000, 10_000, 10_000, 10_000, 10_000, 10_000, 10_000, 4_000], "finite, and never past the limit");
    assert_eq!(stop_reason(r.stopped.unwrap()), "stopped after 60 seconds, when 576 records had been read");
    assert!(report(Channel::System, Ok(r), NOW, DAYS).stopped.is_some());
}

#[test]
fn a_capped_read_is_read_in_part() {
    let rep = report(Channel::Application, Ok(Raw { events: vec![], unrendered: 0, capped: true, stopped: None }), NOW, DAYS);
    let r = Report::build(vec![rep], NOW);
    assert!(r.sources[0].capped && r.sources[0].partial());
    assert!(!r.summary().starts_with("None of"));
}

/// A read that ended early says how far back it came: the last record, newest first.
#[test]
fn a_read_that_ended_early_says_how_far_back_it_came() {
    let events = vec![disk7("2026-12-24T18:00:00Z", "x"), disk7("2026-12-24T12:00:00Z", "x"), "broken".to_string()];
    let back = |capped, stopped| report(Channel::System, Ok(Raw { events: events.clone(), unrendered: 0, capped, stopped }), NOW, DAYS).back_to;
    let noon = parse_time("2026-12-24T12:00:00Z");
    assert_eq!(back(true, None), noon);
    assert_eq!(back(false, Some(Stop::TimeLimit { after: 3 })), noon);
    assert_eq!(back(false, None), None);
    assert_eq!(report(Channel::System, Ok(Raw { events: vec![], unrendered: 3, capped: true, stopped: None }), NOW, DAYS).back_to, None);
}

#[test]
fn an_unreadable_channel_is_not_readable_with_the_reason_never_empty() {
    let cases = [
        (ReadError { code: ERROR_ACCESS_DENIED, after: 0 }, "not readable: access denied (this account may not read this log)"),
        (ReadError { code: ERROR_EVT_CHANNEL_NOT_FOUND, after: 0 }, "not readable: this log does not exist on this PC"),
        (ReadError { code: ERROR_TIMEOUT, after: 0 }, "not readable: no answer from the Event Log service"),
        (ReadError { code: 1234, after: 0 }, "not readable: Windows error 1234"),
        (ReadError { code: 15011, after: 1 }, "not readable: Windows error 15011, after 1 record had been read"),
    ];
    for (err, text) in cases {
        let rep = report(Channel::System, Err(err), NOW, DAYS);
        assert_eq!(rep.state.text(), text);
        let r = Report::build(vec![rep], NOW);
        assert!(r.findings.is_empty() && !r.complete());
        assert!(!r.summary().starts_with("None of"));
    }
}

#[test]
fn every_row_names_a_rule_of_this_source() {
    for row in TABLE {
        let rules: Vec<&Rule> = match row.pick {
            Pick::One(r) => vec![r],
            Pick::ByLevel { error, corrected } => vec![error, corrected],
            Pick::Restart(_) => vec![&UNEXPECTED_RESTART],
        };
        for r in rules {
            assert_eq!(r.testing_rule, 58);
            assert!(r.id.starts_with("F-"));
            assert!(r.text("Disk 0", 2).ends_with("twice"), "a count is said as times: {}", r.text("Disk 0", 2));
        }
        assert!(!row.provider.contains("  ") && row.provider.trim() == row.provider);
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
