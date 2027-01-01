//! Rules 270 and 271 on made-up entries in the shape `journalctl --output=json` writes. No entry of a
//! real computer is in here; the kernel's messages are its own format strings with made-up values.

use super::*;
use crate::findings::Report;
use serde_json::json;
use std::io::{Error, ErrorKind};

const NOW: i64 = 1_798_135_331;

fn entry_at(time: i64, fields: Value) -> String {
    let mut all = json!({"__REALTIME_TIMESTAMP": format!("{}", time * 1_000_000 + 999_999), "__CURSOR": "made-up", "_BOOT_ID": "made-up"});
    all.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    all.to_string()
}

fn kernel(message: &str) -> String {
    entry_at(NOW - 60, json!({"_TRANSPORT": "kernel", "SYSLOG_IDENTIFIER": "kernel", "PRIORITY": "3", "MESSAGE": message}))
}

fn unit(name: &str, pid: &str) -> String {
    entry_at(NOW - 60, json!({"_TRANSPORT": "journal", "_PID": pid, "PRIORITY": "4", "MESSAGE_ID": UNIT_FAILED, "UNIT": name, "UNIT_RESULT": "exit-code", "MESSAGE": "made up"}))
}

fn crash(exe: &str, comm: &str, by: &str) -> String {
    entry_at(NOW - 60, json!({"_TRANSPORT": "journal", "_PID": "77", "_SYSTEMD_UNIT": by, "PRIORITY": "2", "MESSAGE_ID": COREDUMP, "COREDUMP_EXE": exe, "COREDUMP_COMM": comm, "COREDUMP_SIGNAL": "11", "COREDUMP_SIGNAL_NAME": "SIGSEGV", "MESSAGE": "Process 5 (secret) of user 1000 dumped core."}))
}

const BY_SYSTEMD: &str = "systemd-coredump@3-77-0.service";

fn read(lines: Vec<String>) -> SourceReport {
    report(Ok(Raw { lines, ..Raw::default() }), NOW)
}

fn findings(lines: Vec<String>) -> Vec<crate::findings::Finding> {
    Report::build(vec![read(lines)], NOW).findings
}

/// The rule and the subject a kernel message gives.
fn said(message: &str) -> Option<(&'static str, String)> {
    match judge(&decode(&kernel(message)).unwrap()) {
        Judged::Found(o) => Some((o.rule.id, o.subject)),
        Judged::Other => None,
        Judged::Unusable => Some(("unusable", String::new())),
    }
}

fn is(message: &str, rule: &Rule, subject: &str) {
    assert_eq!(said(message), Some((rule.id, subject.to_string())), "{message}");
}

#[test]
fn errors_of_a_disk() {
    for kind in ["I/O", "critical medium", "timeout", "protection"] {
        is(&format!("{kind} error, dev sda, sector 2048 op 0x0:(READ) flags 0x80700 phys_seg 1 prio class 2"), &IO_ERROR, "sda");
    }
    is("blk_update_request: I/O error, dev nvme0n1, sector 5 op 0x1:(WRITE) flags 0x0", &IO_ERROR, "nvme0n1");
    is("print_req_error: critical medium error, dev sdb, sector 5", &IO_ERROR, "sdb");
    for other in ["I/O error, dev sr0, sector 0", "I/O error, dev fd0, sector 0 op 0x0:(READ)", "critical target error, dev sda, sector 5 op 0x3:(DISCARD)", "operation not supported error, dev sda, sector 5", "Buffer I/O error on dev sda, logical block 0, async page read", "an I/O error, dev sda, sector 1"] {
        assert_eq!(said(other), None, "{other}");
    }
    is("I/O error, dev srv, sector 0", &IO_ERROR, "srv");
    for broken in ["I/O error, dev ", "I/O error, dev sda", "I/O error, dev , sector 1", "I/O error, dev a b, sector 1"] {
        assert_eq!(said(broken).unwrap().0, "unusable", "{broken}");
    }
}

#[test]
fn errors_of_a_file_system() {
    is("EXT4-fs error (device sda1): ext4_lookup:1855: inode #2: comm ls: deleted inode referenced: 12", &FILE_SYSTEM, "sda1");
    is("EXT4-fs error (device dm-0) in ext4_reserve_inode_write:5792: Corrupt filesystem", &FILE_SYSTEM, "dm-0");
    is("BTRFS error (device nvme0n1p2): bad tree block start", &FILE_SYSTEM, "nvme0n1p2");
    is("BTRFS error (device nvme0n1p2 state EA): bad tree block start", &FILE_SYSTEM, "nvme0n1p2");
    is("BTRFS error (device sdb): bdev /dev/sdb errs: wr 0, rd 1, flush 0, corrupt 0, gen 0", &FILE_SYSTEM, "sdb");
    is("BTRFS: error (device sdc1) in btrfs_commit:1: errno=-5 IO failure", &FILE_SYSTEM, "sdc1");
    is("BTRFS critical (device sdc1): corrupt leaf", &FILE_SYSTEM, "sdc1");
    for what in ["Internal error xfs_trans_cancel at line 1", "Corruption detected. Unmount and run xfs_repair", "Corruption of in-memory data detected", "Metadata corruption detected at xfs_agf", "Metadata CRC error detected at xfs_agf", "Log I/O Error (0x2) detected at a+0x1 (fs/xfs/a.c:1).  Shutting down filesystem.", "Metadata I/O Error (0x1) detected at a+0x1 (fs/xfs/a.c:1).  Shutting down filesystem.", "Block device removal (0x20) detected at a+0x1 (fs/xfs/a.c:1).  Shutting down filesystem.", "I/O Error Detected. Shutting down filesystem", "log I/O error -5", "Filesystem has been shut down due to log error (0x2).", "metadata I/O error in \"xfs_imap\" at daddr 0x1 len 1 error 5"] {
        is(&format!("XFS (sda2): {what}"), &FILE_SYSTEM, "sda2");
    }
    for other in ["EXT4-fs warning (device sda1): made up", "EXT4-fs (sda1): mounted filesystem", "BTRFS warning (device sda1): made up", "BTRFS info (device sda1): made up", "XFS (sda2): Ending clean mount", "XFS (sda2): User initiated shutdown received. Shutting down filesystem", "BTRFS error (device sda1): 'x' is not a valid subvolume", "BTRFS error (device sda1): cannot disable free-space-tree", "XFS (sda2)", "FAT-fs (sdb1): Volume was not properly unmounted"] {
        assert_eq!(said(other), None, "{other}");
    }
    assert_eq!(said("EXT4-fs error (device ): x").unwrap().0, "unusable");
}

/// Bit 61 of the status on both sides, and the words of the AMD decoder and of EDAC.
#[test]
fn hardware_errors_corrected_or_not() {
    for bad in ["mce: [Hardware Error]: CPU 0: Machine Check: 0 Bank 5: be00000000800400", "mce: [Hardware Error]: CPU 12: Machine Check Exception: 5 Bank 0: 2000000000000000", "mce: [Hardware Error]: CPU 0: Machine Check: 0 Bank 5: not-a-number", "[Hardware Error]: Uncorrected, software restartable error.", "[Hardware Error]: System Fatal error.", "[Hardware Error]: Deferred error, no action required.", "EDAC MC0: 1 UE memory read error on CPU_SrcID#0"] {
        is(bad, &HARDWARE_ERROR, "");
    }
    for fine in ["mce: [Hardware Error]: CPU 0: Machine Check: 0 Bank 5: 9c00000000800400", "mce: [Hardware Error]: CPU 0: Machine Check: 0 Bank 5: dfffffffffffffff", "[Hardware Error]: Corrected error, no action required.", "EDAC MC10: 2 CE memory scrubbing error on CPU_SrcID#0"] {
        is(fine, &HARDWARE_CORRECTED, "");
    }
    // The other lines of the same error are not further errors.
    for other in ["mce: [Hardware Error]: Machine check events logged", "mce: [Hardware Error]: TSC 0 ADDR 1", "mce: [Hardware Error]: PROCESSOR 0:1 TIME 1 SOCKET 0 APIC 0", "[Hardware Error]: CPU:0 (17:71:0) MC5_STATUS", "EDAC MC0: Giving out device to module", "EDAC MC: UE page 0x0", "EDAC MC0: x CE y", "EDAC MC0: 1 CEs", "pcieport 0000:00:1c.0: AER: Corrected error received"] {
        assert_eq!(said(other), None, "{other}");
    }
}

#[test]
fn a_program_ended_for_want_of_memory() {
    is("Out of memory: Killed process 1234 (example) total-vm:1kB, anon-rss:1kB, UID:1000", &OUT_OF_MEMORY, "example");
    is("Out of memory: Killed process 1234 (example), UID 1000, total-vm:1kB", &OUT_OF_MEMORY, "example");
    is("Out of memory: Killed process 1 (a (b) c) total-vm:1kB", &OUT_OF_MEMORY, "a (b) c");
    assert_eq!(said("Memory cgroup out of memory: Killed process 1234 (example) total-vm:1kB"), None, "the limit of a container");
    for broken in ["Out of memory: Killed process 1234", "Out of memory: Killed process 1234 (example", "Out of memory: Killed process 1 () total-vm:1kB"] {
        assert_eq!(said(broken).unwrap().0, "unusable", "{broken}");
    }
}

/// The same words from anybody but the kernel are nothing: the fields that start with `_` decide.
#[test]
fn only_the_kernel_speaks_for_the_kernel() {
    let message = "I/O error, dev sda, sector 1 op 0x0:(READ)";
    for (transport, by) in [("journal", "kernel"), ("syslog", "kernel"), ("stdout", "kernel"), ("kernel", "example"), ("kernel", "systemd-journald")] {
        let e = entry_at(NOW, json!({"_TRANSPORT": transport, "SYSLOG_IDENTIFIER": by, "PRIORITY": "3", "MESSAGE": message}));
        assert!(matches!(judge(&decode(&e).unwrap()), Judged::Other), "{transport} {by}");
    }
    let f = findings(vec![kernel(message)]).remove(0);
    assert_eq!((f.severity, f.forgeable, f.testing_rule, f.last), (Severity::Error, false, 270, NOW - 60));
    assert_eq!(f.text, "The kernel logged an error while reading or writing the disk \u{201c}sda\u{201d} once");
    assert_eq!(f.data, [("Priority".to_string(), "3".to_string()), ("Message".into(), message.into())]);
}

#[test]
fn a_journal_that_was_not_closed() {
    let of = |transport: &str, by: &str, message: &str| matches!(judge(&decode(&entry_at(NOW, json!({"_TRANSPORT": transport, "SYSLOG_IDENTIFIER": by, "MESSAGE": message}))).unwrap()), Judged::Found(o) if o.rule.id == JOURNAL_UNCLEAN.id && !o.forgeable);
    let message = "File /var/log/journal/0123/system.journal corrupted or uncleanly shut down, renaming and replacing.";
    assert!(of("kernel", "systemd-journald", message));
    assert!(!of("syslog", "systemd-journald", message), "not through the kernel's buffer");
    assert!(!of("kernel", "kernel", message));
    assert!(!of("kernel", "systemd-journald", &message.replace("system.journal", "user-1000.journal")), "one restart is one entry");
}

#[test]
fn a_unit_that_failed_is_said_by_systemd_itself() {
    let f = findings(vec![unit("example.service", "1"), unit("example.service", "1"), unit("other.socket", "1")]);
    assert_eq!(f.iter().map(|f| (f.text.as_str(), f.forgeable)).collect::<Vec<_>>(), [("The system unit \u{201c}example.service\u{201d} failed twice", false), ("The system unit \u{201c}other.socket\u{201d} failed once", false)]);
    assert!(f[0].data.contains(&("UnitResult".into(), "exit-code".into())));
    let r = read(vec![unit("example.service", "1234")]);
    assert_eq!((r.observations.len(), r.unjudged), (0, 1), "systemd of a user, or a program that says so");
    let r = read(vec![unit("", "1")]);
    assert_eq!((r.observations.len(), r.skipped), (0, 1));
}

#[test]
fn a_mount_is_named_by_its_folder() {
    for (unit, name) in [
        ("home-alex-My\\x20Files.mount", "/home/alex/My Files"),
        ("home-alex\\x2db-x.automount", "/home/alex-b/x"),
        ("dev-sda2.swap", "/dev/sda2"),
        ("mnt-\\xc3\\xa4.mount", "/mnt/\u{e4}"),
        ("mnt-\\xzz\u{e4}\\x.mount", "/mnt/\\xzz\u{e4}\\x"),
        ("-.mount", "/"),
        (".mount", ".mount"),
        ("a-b.service", "a-b.service"),
    ] {
        assert_eq!(unit_name(unit), name, "{unit}");
    }
    assert_eq!(findings(vec![unit("home-alex-Files.mount", "1")])[0].text, "The system unit \u{201c}/home/alex/Files\u{201d} failed once");
}

#[test]
fn a_crash_keeps_the_name_and_the_signal_only() {
    let f = findings(vec![crash("/home/alex/bin/example", "ex", BY_SYSTEMD)]).remove(0);
    assert_eq!(f.text, "The journal records a crash of \u{201c}example\u{201d} once");
    assert!(!f.forgeable);
    assert_eq!(f.data, [("Priority".to_string(), "2".to_string()), ("Signal".into(), "SIGSEGV".into())]);
    assert!(f.user_folders.is_empty());
    let subject = |exe: &str, comm: &str| findings(vec![crash(exe, comm, BY_SYSTEMD)]).first().map(|f| f.subject.clone());
    assert_eq!(subject("/usr/bin/example (deleted)", ""), Some("example".into()));
    assert_eq!(subject("", "comm"), Some("comm".into()));
    assert_eq!(subject("", ""), None);
    for by in ["user@1000.service", "", "app-systemd-coredump@1.service"] {
        assert!(findings(vec![crash("/usr/bin/example", "", by)])[0].forgeable, "{by:?}: any program of the user");
    }
    // One of them is enough for the finding.
    assert!(findings(vec![crash("/usr/bin/example", "", BY_SYSTEMD), crash("/usr/bin/example", "", "")])[0].forgeable);
}

#[test]
fn a_name_from_an_entry_is_made_harmless() {
    let f = findings(vec![unit("a\u{202e}b\"\n.service", "1")]).remove(0);
    assert_eq!(f.text, "The system unit \u{201c}ab' .service\u{201d} failed once");
}

#[test]
fn a_value_is_text_bytes_or_the_first_of_several() {
    let message = |v: Value| decode(&entry_at(NOW, json!({"MESSAGE": v}))).unwrap().get("MESSAGE").to_string();
    assert_eq!(message(json!("text")), "text");
    assert_eq!(message(json!([72, 105, 255])), "Hi\u{fffd}");
    assert_eq!(message(json!(["first", "second"])), "first");
    assert_eq!(message(json!([[72, 105], "second"])), "Hi");
    for none in [json!(null), json!(7), json!([300]), json!([[["deep"]]]), json!({"a": 1}), json!([])] {
        assert_eq!(message(none), "");
    }
}

#[test]
fn an_entry_without_a_time_is_skipped() {
    let good = kernel("made up");
    for n in 0..good.len() {
        assert_eq!(decode(&good[..n]), None, "{n} bytes");
    }
    assert_eq!(decode(&good).unwrap().time, NOW - 60, "whole seconds");
    for bad in ["[]", "null", "{}", r#"{"__REALTIME_TIMESTAMP":1}"#, r#"{"__REALTIME_TIMESTAMP":"x"}"#, r#"{"__REALTIME_TIMESTAMP":"-1"}"#, r#"{"__REALTIME_TIMESTAMP":["1"]}"#] {
        assert_eq!(decode(bad), None, "{bad}");
    }
    let r = read(vec!["{}".into(), good, entry_at(NOW - 8 * 86_400, json!({}))]);
    assert_eq!((r.examined, r.skipped, r.unjudged), (3, 1, 1), "one is older than the range");
}

#[test]
fn what_is_asked_for() {
    let a = arguments(NOW);
    assert_eq!(a, ["--no-pager", "--output=json", "--reverse", "--priority=warning", "--since=@1797530531", &format!("--output-fields={}", FIELDS.join(",")), "--lines=5001"]);
    assert!(!a.iter().any(|a| a.contains("CMDLINE") || a.contains("ENVIRON") || a.contains("HOSTNAME") || a.contains("quiet")), "and the hints about rights are wanted");
    assert!(arguments(0).contains(&"--since=@0".to_string()));
}

fn printed(lines: usize, code: Option<i32>, messages: &str) -> Printed {
    Printed { lines: vec![kernel("made up"); lines], code, messages: messages.into(), ..Default::default() }
}

const HINT: &str = "Hint: You are currently not seeing messages from other users and the system.\n      Users in groups 'adm', 'systemd-journal' can see all messages.\n      Pass -q to turn off this notice.\n";

#[test]
fn a_journal_that_was_not_read_says_why() {
    let why = |run, persistent| match answer(run, persistent) {
        Err(Failure::NotReadable(why)) => why,
        other => panic!("{other:?}"),
    };
    assert_eq!(answer(Err(Error::from(ErrorKind::NotFound)), true), Err(Failure::Missing));
    assert_eq!(report(Err(Failure::Missing), NOW).state, SourceState::NotAvailable);
    assert_eq!(why(Err(Error::from(ErrorKind::PermissionDenied)), true), "access denied");
    assert!(why(Err(Error::other("made up")), true).starts_with("could not start journalctl: made up"));
    let closed = format!("{HINT}No journal files were opened due to insufficient permissions.\n");
    assert_eq!(why(Ok(printed(0, Some(1), &closed)), true), "access denied (this account may not read this log)");
    assert_eq!(why(Ok(printed(0, Some(0), "No journal files were found.\n")), false), "this system keeps no journal");
    assert_eq!(why(Ok(printed(0, Some(1), "made up")), true), "journalctl ended with error 1");
    assert_eq!(why(Ok(printed(0, None, "")), true), "the read failed");
    assert_eq!(why(Ok(Printed { timed_out: true, ..printed(0, None, "") }), true), "journalctl did not answer in 60 s");
}

/// What was read only in part says so, and how far back it reaches only when that is known.
#[test]
fn a_journal_read_in_part_says_what_is_missing() {
    let of = |p: Printed, persistent| {
        let r = report(answer(Ok(p), persistent), NOW);
        assert_eq!(r.state, SourceState::Readable);
        let status = Report::build(vec![r.clone()], NOW).sources.remove(0);
        (status.complete(), r.stopped.unwrap_or_default(), r.by_design, r.back_to)
    };
    assert_eq!(of(printed(3, Some(0), ""), true), (true, String::new(), false, None));
    assert_eq!(of(printed(0, Some(0), ""), true), (true, String::new(), false, None), "a quiet week is a whole read");
    assert_eq!(of(printed(3, Some(0), HINT), true), (false, OWN_ONLY.into(), false, None));
    assert_eq!(of(printed(0, Some(0), HINT), true), (false, OWN_ONLY.into(), false, None));
    assert_eq!(of(printed(3, Some(0), ""), false), (false, IN_MEMORY.into(), true, None), "nothing failed");
    assert_eq!(of(printed(3, Some(0), HINT), false), (false, format!("{OWN_ONLY} \u{b7} {IN_MEMORY}"), false, None));
    assert_eq!(of(printed(3, Some(0), "Journal file /x.journal corrupted, ignoring file."), true), (false, IGNORED.into(), false, None));
    let late = Printed { timed_out: true, ..printed(1, None, "") };
    assert_eq!(of(late.clone(), true), (false, "stopped after 60 seconds, when 1 record had been read".into(), false, Some(NOW - 60)));
    assert_eq!(of(late, false).3, None);
    assert_eq!(of(printed(3, Some(1), ""), true), (false, "journalctl ended with error 1".into(), false, Some(NOW - 60)));
}

#[test]
fn the_cap_on_both_sides() {
    let of = |lines, more| report(answer(Ok(Printed { more, ..printed(lines, (!more).then_some(0), "") }), true), NOW);
    let r = of(MAX_ENTRIES, false);
    assert_eq!((r.examined as usize, r.capped, r.back_to), (MAX_ENTRIES, false, None));
    for r in [of(MAX_ENTRIES, true), of(MAX_ENTRIES + 1, false)] {
        assert_eq!((r.examined as usize, r.capped, r.back_to, r.stopped), (MAX_ENTRIES, true, Some(NOW - 60), None));
    }
}

mod props {
    //! Rule 53 for the entries: any line decodes or is skipped, and every entry is counted once.

    use super::*;
    use proptest::prelude::*;

    fn message() -> impl Strategy<Value = String> {
        let start = prop::sample::select(vec!["", "I/O error, dev ", "EXT4-fs error (device ", "BTRFS: error (device ", "XFS (", "XFS (a): Corruption", "[Hardware Error]: ", "[Hardware Error]: CPU 0: Machine Check", "EDAC MC", "EDAC MC0: 1 ", "Out of memory: Killed process ", "Out of memory: Killed process 1 ("]);
        (start, ".{0,40}").prop_map(|(a, b)| format!("{a}{b}"))
    }

    proptest! {
        #![proptest_config(crate::metrics::props::config(256))]

        #[test]
        fn any_entry_is_counted_once(messages in prop::collection::vec((message(), prop::sample::select(vec!["kernel", "journal"]), prop::sample::select(vec!["", UNIT_FAILED, COREDUMP]), ".{0,20}"), 0..8), junk in ".{0,60}") {
            let mut lines: Vec<String> = messages.iter().map(|(m, t, id, name)| entry_at(NOW, json!({"_TRANSPORT": t, "SYSLOG_IDENTIFIER": "kernel", "_PID": "1", "MESSAGE": m, "MESSAGE_ID": id, "UNIT": name, "COREDUMP_EXE": name}))).collect();
            lines.push(junk);
            let r = read(lines);
            prop_assert_eq!(r.examined as usize, messages.len() + 1);
            prop_assert_eq!(r.observations.len() + (r.skipped + r.unjudged) as usize, messages.len() + 1);
            for o in &r.observations {
                prop_assert!(o.subject == clean(&o.subject));
                prop_assert!(o.data.iter().all(|(_, v)| v.chars().count() <= MAX_VALUE + 1));
            }
        }
    }
}
