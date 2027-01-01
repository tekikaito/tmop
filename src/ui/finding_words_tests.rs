use super::*;
use crate::findings::cpulimit::{Sample, Tracker};
use crate::findings::devices::{DevStatus, RawDevice};
use crate::findings::eventlog::{ReadError, Stop};
use crate::findings::{group, Observation, Severity};
use crate::findings::{Report, SourceReport};

fn code(source: &str) -> &str {
    source.split("#[cfg(test)]\nmod tests").next().unwrap()
}

/// The code of the sources, without their tests.
fn sources() -> String {
    fn read(dir: &std::path::Path, out: &mut String) {
        for entry in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            if entry.is_dir() {
                read(&entry, out);
            } else if entry.file_name().is_some_and(|n| n != "tests.rs") {
                out.push_str(code(&std::fs::read_to_string(&entry).unwrap().replace("\r\n", "\n")));
            }
        }
    }
    let mut out = String::new();
    read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/findings"), &mut out);
    out
}

/// A finding of `rule` as the sources make it, seen `count` times.
fn found(rule: &'static Rule, subject: &str, count: u32, detail: Option<&str>) -> Finding {
    let one = Observation { rule, subject: subject.into(), time: 1, data: vec![], detail: detail.map(|d| format!(": {d}")), severity: None, forgeable: false };
    group(devices::SOURCE, vec![one; count as usize]).remove(0)
}

fn seen_device(name: &str, class: &str, problem: u32) -> Finding {
    let d = RawDevice { status: DevStatus::Read { status: devices::DN_HAS_PROBLEM, problem }, friendly: name.encode_utf16().flat_map(u16::to_le_bytes).collect(), description: vec![], class: class.into() };
    group(devices::SOURCE, vec![devices::observe(&d, 1).unwrap()]).remove(0)
}

const RESTARTS: &[&str] = &["", eventlog::POWER_BUTTON, eventlog::BLUE_SCREEN, "blue screen (stop code 0x0000009f)"];
const DISKS: &[&str] = &["", "Disk 3"];
const DRIVES: &[&str] = &["Disk 3", "Disk nvme0n1", "Disk ?", "Disk sda (\u{201c}Model (2) \u{201d})", "Disk 12 (\u{201c}Model (2) \u{201d})"];
const NAMES: &[&str] = &["", "name.made", "Name \"two\" (made)"];
const SERVICES: &[&str] = &["", "name.made", "name.made (per-user)"];

fn subjects(rule: &str) -> &'static [&'static str] {
    match rule {
        "F-unexpected-restart" => RESTARTS,
        "F-service-crash" => SERVICES,
        r if r.starts_with("F-disk-") => DISKS,
        r if r.starts_with("F-drive-") => DRIVES,
        r if r.starts_with("F-cpu-") => &["", cpulimit::ON_BATTERY],
        r if r.starts_with("F-hardware-") || r.starts_with("F-kernel-hardware-") || r == "F-journal-unclean" || ["F-mac-panic", "F-mac-hot", "F-mac-very-hot"].contains(&r) => &[""],
        r if r == "F-mac-crash" || journal::RULES.iter().any(|j| j.id == r) => &NAMES[1..],
        _ => NAMES,
    }
}

/// A new rule of any source is found here until it has a text in the languages.
#[test]
fn every_rule_has_words() {
    let sources = sources();
    let ids: std::collections::BTreeSet<&str> = sources.split('"').filter(|s| s.starts_with("F-") && s[2..].chars().all(|c| c.is_ascii_lowercase() || c == '-')).collect();
    let known: std::collections::BTreeSet<&str> = RULES.iter().map(|(r, _)| r.id).collect();
    assert_eq!(ids, known);
    assert_eq!(known.len(), RULES.len());
    // Nor is one made in another way than with its id written down.
    assert_eq!(sources.matches("rule!($name, $id,").count() + sources.matches("id: $id,").count(), 5, "the macros");
}

#[test]
fn every_finding_of_every_rule_is_said_in_german() {
    let mut lines = std::collections::BTreeSet::new();
    for (rule, _) in RULES.iter().filter(|(r, _)| r.id != devices::DEVICE_PROBLEM.id) {
        for subject in subjects(rule.id) {
            for count in [1, 2, 5] {
                let f = found(rule, subject, count, None);
                let german = said(Lang::De, &f).unwrap_or_else(|| panic!("{}: {}", rule.id, f.text));
                assert_ne!(german, f.text);
                assert_eq!(text(Lang::En, &f), f.text);
                // The states of a drive are seen once in a read, and have no count.
                if !rule.is_state {
                    assert_eq!(german.contains(&format!("{count}-mal")), count > 1, "{german}");
                }
                // The four rules of the CPU differ in what was measured.
                lines.insert((german, rule.id));
            }
        }
    }
    let of = |rule, subject, count| text(Lang::De, &found(rule, subject, count, None));
    assert_eq!(of(&eventlog::UNEXPECTED_RESTART, "blue screen (stop code 0x0000009f)", 2), "Windows ist 2-mal mit einem Bluescreen (Stoppcode 0x0000009f) abgest\u{fc}rzt und wurde neu gestartet");
    assert_eq!(of(&eventlog::APP_CRASH, "a \"b\".exe", 1), "Im Anwendungsprotokoll steht einmal ein Absturz von \u{201e}a 'b'.exe\u{201c}");
    assert_eq!(of(&eventlog::SERVICE_CRASH, "name.made (per-user)", 3), "Eine Instanz des Benutzerdiensts \u{201e}name.made\u{201c} wurde 3-mal unerwartet beendet");
    assert_eq!(of(&eventlog::DISK_BAD_BLOCK, "Disk 3", 1), "Datentr\u{e4}ger 3 hat einmal einen fehlerhaften Block gemeldet");
}

#[test]
fn every_device_is_said_in_german() {
    assert_eq!(devices::TABLE.each_ref().map(|c| c.meaning), CODES.map(|c| c.show(Lang::En)), "the same codes in the same order");
    for c in &devices::TABLE {
        for (name, class) in [("name.made", "class.made"), ("name.made", ""), ("", "class.made"), ("", "")] {
            // This code is no problem ([`devices::problem_of`]).
            if c.code == devices::NOT_CONNECTED {
                continue;
            }
            let f = seen_device(name, class, c.code);
            let german = said(Lang::De, &f).unwrap_or_else(|| panic!("{}", f.text));
            assert!(german.starts_with("Ger\u{e4}t ") && german.contains(&format!("Problemcode {}: ", c.code)) && !german.contains(c.meaning), "{german}");
            assert!(german.contains(name) && german.contains(class));
        }
    }
    assert_eq!(text(Lang::De, &seen_device("Example Radio", "Bluetooth", 43)), "Ger\u{e4}t \u{201e}Example Radio\u{201c} (Klasse \u{201e}Bluetooth\u{201c}), Problemcode 43: Windows hat das Ger\u{e4}t angehalten, weil es Probleme gemeldet hat");
    // A code Microsoft has not named has no meaning.
    assert_eq!(text(Lang::De, &seen_device("Example Radio", "", 99)), "Ger\u{e4}t \u{201e}Example Radio\u{201c}, Problemcode 99");
    let two = RawDevice { status: DevStatus::Read { status: devices::DN_HAS_PROBLEM, problem: 28 }, ..Default::default() };
    let two = group(devices::SOURCE, vec![devices::observe(&two, 1).unwrap(); 2]).remove(0);
    assert_eq!(text(Lang::De, &two), "2 Ger\u{e4}te ohne Namen, Problemcode 28: Es ist kein Treiber daf\u{fc}r installiert");
}

#[test]
fn what_was_measured_on_a_drive_is_said_in_german() {
    let fine = drives::Health { warning: 0, spare: Some(100), spare_threshold: Some(10), used: 3, media_errors: Some(0) };
    let all: Vec<drives::Health> = (0..=u8::MAX)
        .map(|warning| drives::Health { warning, ..fine })
        .chain([90, 99, 100, 254, 255].map(|used| drives::Health { used, ..fine }))
        .chain([1, 2, u128::from(u64::MAX)].map(|n| drives::Health { media_errors: Some(n), ..fine }))
        .chain([drives::Health { spare: Some(4), ..fine }])
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    for h in all {
        for (rule, detail) in drives::judge(&h) {
            let f = found(rule, "Disk 3", 1, Some(&detail));
            let german = said(Lang::De, &f).unwrap_or_else(|| panic!("{}", f.text));
            assert!(german.starts_with("Datentr\u{e4}ger 3 "), "{german}");
            assert_eq!(german.matches("; ").count(), detail.matches("; ").count(), "{german}");
            seen.insert(rule.id);
        }
    }
    assert_eq!(seen.len(), 5);
    let german = |rule, detail: &str| text(Lang::De, &found(rule, "Disk 0", 1, Some(detail)));
    assert_eq!(german(&drives::WORN, "92 % used by the maker's estimate"), "Datentr\u{e4}ger 0 n\u{e4}hert sich dem Ende der angegebenen Lebensdauer: Nach Sch\u{e4}tzung des Herstellers zu 92 % verbraucht");
    assert_eq!(german(&drives::SPARE_LOW, "4 %, and the drive's own limit is 10 %"), "Datentr\u{e4}ger 0 hat zu wenig Reserve \u{fc}brig: 4 %, und die eigene Grenze des Datentr\u{e4}gers liegt bei 10 %");
}

/// A run of the CPU at `clock` % of its base clock for `secs` seconds.
fn slow(clock: f64, secs: u32, sample: Sample) -> Vec<Finding> {
    let mut t = Tracker::new();
    let cores = cpulimit::Cores { busy: 100.0, clock, clocks: cpulimit::Span { low: clock, high: clock } };
    for i in 0..=secs {
        t.push(&Sample { secs: f64::from(i), cores: Some(cores), ..sample });
    }
    group(cpulimit::SOURCE, t.report(1000, 0.0).observations)
}

#[test]
fn what_was_measured_on_the_cpu_is_said_in_german() {
    let mut seen = std::collections::BTreeSet::new();
    for sample in [Sample::default(), Sample { limit: Some(50.0), ..Default::default() }, Sample { plan: Some(50.0), ..Default::default() }, Sample { state: Some(50.0), ..Default::default() }] {
        for on_battery in [None, Some(false), Some(true)] {
            for secs in [60, 75, 119, 120, 600] {
                let f = slow(50.0, secs, Sample { on_battery, ..sample }).remove(0);
                let german = said(Lang::De, &f).unwrap_or_else(|| panic!("{}", f.text));
                assert_eq!(german.contains("im Akkubetrieb"), on_battery == Some(true), "{german}");
                assert!(german.contains(if secs < 120 { " Sekunden" } else { " Minuten" }) && german.contains("50 %"), "{german}");
                seen.insert(f.rule);
            }
        }
    }
    assert_eq!(seen.len(), 4, "each cause has a rule of its own");
    assert_eq!(text(Lang::De, &slow(50.0, 75, Sample::default())[0]), "Die CPU lief unter Last einmal unter ihrem Basistakt: 75 Sekunden lang bei durchschnittlich 50 %. TMOP kennt den Grund nicht: Ein Energiemodus, ein Effizienzmodus, W\u{e4}rme oder ein Leistungslimit kann das bewirken");
}

/// What the page does not know stays English as a whole.
#[test]
fn a_line_is_never_half_german() {
    static OTHER: Rule = Rule { id: "F-new", testing_rule: 57, severity: Severity::Info, at_next_start: false, is_state: false, describe: |_, _| "Something new".into() };
    let english = |f: Finding| assert_eq!(text(Lang::De, &f), f.text);
    english(found(&OTHER, "", 1, None));
    english(found(&eventlog::APP_CRASH, "name.made", 1, Some("something new")));
    english(found(&drives::CRITICAL_WARNING, "Disk 3", 1, Some("it is read-only now; something new")));
    english(found(&drives::WORN, "Disk 3", 1, Some("many % used by the maker's estimate")));
    english(found(&drives::WORN, "Drive 3", 1, None));
    english(found(&eventlog::DISK_REMOVED, "Disk x", 1, None));
    english(found(&cpulimit::HELD, "", 1, Some("at 50 % on average for a while. TMOP does not know why: a power mode, an efficiency mode, heat or a power limit can do this")));
    // The text belongs to another subject, count or rule, or to a device whose data says something else.
    let f = found(&eventlog::APP_CRASH, "name.made", 2, None);
    english(Finding { count: 3, ..f.clone() });
    english(Finding { subject: "other.made".into(), ..f.clone() });
    english(Finding { rule: eventlog::SERVICE_START.id, ..f });
    let f = seen_device("name.made", "", 28);
    english(Finding { data: vec![], ..f.clone() });
    english(Finding { data: f.data.iter().map(|(k, v)| (k.clone(), if k == "ProblemCode" { "29".into() } else { v.clone() })).collect(), ..f });
}

/// Every reason a source gives, from the functions that make it.
#[test]
fn every_reason_is_said_in_german() {
    let error = |code, after| ReadError { code, after };
    let mut all: Vec<String> = Vec::new();
    for after in [0, 1, 2, 4000] {
        all.extend([5, 1460, 15007, 15001, 1722].map(|c| eventlog::reason(error(c, after))));
        all.push(eventlog::stop_reason(Stop::TimeLimit { after }));
        all.push(eventlog::stop_reason(Stop::Error(error(6, after))));
    }
    let of = |r: SourceReport| match (r.state, r.stopped) {
        (SourceState::NotReadable(why), _) | (_, Some(why)) => why,
        other => panic!("{other:?}"),
    };
    let raw = |status, stopped| devices::Raw { devices: vec![RawDevice { status, ..Default::default() }], capped: false, stopped };
    all.push(of(devices::report(Err(5), 0)));
    all.push(of(devices::report(Err(1168), 0)));
    all.push(of(devices::report(Ok(devices::Raw::default()), 0)));
    all.push(of(devices::report(Ok(raw(DevStatus::Failed(3), None)), 0)));
    all.push(of(devices::report(Ok(raw(DevStatus::default(), Some(8))), 0)));
    all.push(of(drives::report(Err(5), 0)));
    all.push(of(drives::report(Ok(&[]), 0)));
    let descriptor = |bus: u32| {
        let mut b = vec![0u8; 41];
        b[28..32].copy_from_slice(&bus.to_le_bytes());
        b
    };
    let drive = |number, descriptor, health| drives::RawDrive { number, descriptor, health };
    let some = [drive(0, Err(5), None), drive(1, Err(1117), None), drive(2, Ok(vec![0; 8]), None), drive(3, Ok(descriptor(11)), None), drive(4, Ok(descriptor(7)), None), drive(5, Ok(descriptor(17)), None), drive(6, Ok(descriptor(17)), Some(Err(1))), drive(7, Ok(descriptor(17)), Some(Ok(vec![]))), drive(8, Ok(descriptor(11)), None)];
    all.extend(some.iter().map(|d| of(drives::report(Ok(std::slice::from_ref(d)), 0))));
    let together = of(drives::report(Ok(&some), 0));
    assert!(together.contains("Disks 3, 8: ") && together.matches(" \u{b7} ").count() == 7, "{together}");
    all.push(together);
    // The parts of a log that make no sense ([`drives::report`]).
    all.extend(["Disk 0: its available spare could not be read \u{b7} Disks 0, 1: its media errors could not be read".to_string()]);
    all.extend(["Windows still has not answered an earlier read, so nothing was asked again", "one drive still has not answered an earlier read, so nothing was asked again", "Windows did not answer in 10 s", "one drive did not answer in 10 s, and the others were not read because of it", "could not start a thread: message.made", "the read failed"].map(String::from));
    // The journal's.
    let ran = |lines: usize, timed_out, code, messages: &str| Ok(crate::findings::program::Printed { lines: vec!["{}".into(); lines], timed_out, code, messages: messages.into(), ..Default::default() });
    let hint = "You are currently not seeing messages from the system";
    for run in [Err(std::io::Error::other("message.made")), ran(0, false, Some(1), "due to insufficient permissions"), ran(0, false, Some(0), "No journal files were found."), ran(0, true, None, ""), ran(0, false, Some(1), ""), ran(1, true, None, hint), ran(2, true, None, hint), ran(1, false, Some(1), "ignoring file")] {
        all.push(of(journal::report(journal::answer(run, false), 0)));
    }
    // UDisks2's.
    let bus = |code, messages: &str| Ok(crate::findings::program::Printed { code, messages: messages.into(), ..Default::default() });
    for run in [Err(std::io::Error::other("message.made")), Err(std::io::ErrorKind::PermissionDenied.into()), Ok(crate::findings::program::Printed { timed_out: true, ..Default::default() }), bus(Some(0), ""), bus(Some(1), "unrecognized option"), bus(Some(1), "not activatable"), bus(Some(1), "Failed to connect to bus"), bus(Some(1), ""), bus(None, "")] {
        let mut run = Some(run);
        all.push(of(udisks::read_all(0, |_| udisks::answer(run.take().unwrap()))));
    }
    all.push(of(udisks::report(&[], 0)));
    use udisks::{Ata, Kind, Nvme};
    let on = Ata { supported: true, enabled: true, updated: 1, ..Default::default() };
    let some: Vec<_> = [Kind::Other, Kind::NvmeUnread, Kind::Nvme(Nvme::default()), Kind::Nvme(Nvme { updated: 1, ..Default::default() }), Kind::Ata(Ata::default()), Kind::Ata(Ata { enabled: false, ..on }), Kind::Ata(Ata { updated: 0, ..on }), Kind::Ata(on)].into_iter().map(|kind| (udisks::Drive { name: "sda".into(), model: String::new(), kind }, None)).collect();
    all.extend(some.iter().map(|d| of(udisks::report(std::slice::from_ref(d), 0))));
    all.push(of(udisks::report(&some, 0)));
    all.push(of(udisks::report(&[(udisks::Drive { name: "sda".into(), model: String::new(), kind: Kind::Ata(Ata { at_limit: Some(0), bad_sectors: Some(0), ..on }) }, None)], 1_000_000)));
    // Those of macOS.
    {
        use macos::{drives, log, reports};
        let folder = |own, denied: bool| reports::Folder { own, files: if denied { Err(std::io::ErrorKind::PermissionDenied) } else { Ok(reports::Files::default()) } };
        for (a, b) in [(true, true), (true, false), (false, true)] {
            all.push(of(reports::report(&[folder(true, a), folder(false, b)], 0)));
        }
        let ran = |lines: usize, more, timed_out, code, messages: &str| Ok(crate::findings::program::Printed { lines: vec!["{}".into(); lines], more, timed_out, code, messages: messages.into() });
        for run in [Err(std::io::Error::other("message.made")), ran(0, false, true, None, ""), ran(0, false, false, Some(64), ""), ran(0, false, false, None, ""), ran(0, false, false, Some(1), "Operation not permitted"), ran(1, false, true, None, ""), ran(1, true, false, None, "")] {
            all.push(of(log::report(run, || true, 0)));
        }
        all.push(of(log::report(ran(0, false, false, Some(0), ""), || false, 0)));
        for run in [Err(std::io::Error::other("message.made")), ran(0, false, true, None, ""), ran(0, false, false, Some(1), ""), ran(0, false, false, None, ""), ran(0, false, false, Some(0), "")] {
            let mut run = Some(run);
            all.push(of(drives::read_all(0, |_| drives::answer(run.take().unwrap()))));
        }
        all.push(of(drives::read_all(0, |_| Ok("<plist><dict><key>WholeDisks</key><array/></dict></plist>".into()))));
    }
    for (state, said) in [(0, "macOS meldet kein Hitzeproblem"), (1, "macOS meldet, dass der Mac etwas warm ist"), (2, "macOS meldet, dass der Mac hei\u{df} ist"), (3, "macOS meldet, dass der Mac viel zu hei\u{df} ist")] {
        assert_eq!(scope(Lang::De, &macos::thermal::report(state, 0).scope.unwrap()), said);
    }
    // The CPU's source.
    all.push(cpulimit::judged(None).unwrap_err().into());
    all.push("more than 64 processors".into());
    let judged = |secs: f64| Sample { secs, cores: Some(cpulimit::Cores { busy: 0.0, clock: 0.0, clocks: cpulimit::Span { low: 0.0, high: 0.0 } }), ..Default::default() };
    let (mut short, mut long, mut gap) = (Tracker::new(), Tracker::new(), Tracker::new());
    all.push(of(short.report(0, 0.0)));
    (0..30).for_each(|i| short.push(&judged(f64::from(i))));
    (0..90).for_each(|i| long.push(&judged(f64::from(i))));
    (0..90).chain(4000..4090).for_each(|i| gap.push(&judged(f64::from(i))));
    for later in [0.0, 45.0, 600.0, 7200.0, 7500.0] {
        all.extend([&short, &long, &gap].map(|t| of(t.report(0, later))));
    }
    long.push(&Sample { cores: None, ..judged(95.0) });
    all.push(of(long.report(0, 50.0)));
    assert!(all.iter().any(|w| w.starts_with("no reading of each processor for the last ")) && all.iter().any(|w| w.matches("; ").count() == 2), "{all:?}");
    for why in &all {
        let german = known_reason(Lang::De, why).unwrap_or_else(|| panic!("{why}"));
        assert_ne!(&german, why);
        assert_eq!(reason(Lang::En, why), *why);
        for state in [SourceState::NotReadable(why.clone()), SourceState::NotReadable(String::new())] {
            assert!(super::state(Lang::De, &state).starts_with("nicht lesbar") && state.text().starts_with("not readable"));
        }
    }
    assert_eq!(reason(Lang::De, "access denied; something new"), "access denied; something new");
    assert_eq!(reason(Lang::De, "Disks 3, 8: access denied"), "Datentr\u{e4}ger 3, 8: Zugriff verweigert");
    let watched = long.report(0, 0.0).scope.unwrap();
    assert_eq!((watched.as_str(), scope(Lang::De, &watched).as_str(), scope(Lang::De, "something new").as_str()), ("watched 1 min, busy 0 s", "1 Min. beobachtet, davon 0 s ausgelastet", "something new"));
}

#[test]
fn every_source_has_a_name() {
    let ids: Vec<SourceId> = crate::findings::default_sources().iter().map(|s| s.id()).collect();
    assert_eq!(ids.len(), if cfg!(target_os = "linux") { 2 } else if cfg!(target_os = "macos") { 4 } else { 5 });
    let ids = ids.into_iter().chain([journal::SOURCE, drives::SOURCE, macos::reports::SOURCE, macos::log::SOURCE, macos::thermal::SOURCE]);
    for s in ids {
        assert_eq!(source(Lang::En, &s), s.name);
        assert_ne!(source(Lang::De, &s), s.name);
    }
    assert_eq!(source(Lang::De, &SourceId { id: "new", name: "New source" }), "New source");
}

/// The page makes its line beside the finding: what programs and the model read has no language.
#[test]
fn the_data_stays_english() {
    let sources = vec![SourceReport { observations: slow_ones(), ..SourceReport::without(cpulimit::SOURCE, SourceState::Readable, 7) }, SourceReport::without(devices::SOURCE, SourceState::NotReadable(devices::reason(5)), 7)];
    let report = Report::build(sources, 1);
    let before = serde_json::to_string(&report).unwrap();
    for f in &report.findings {
        assert_ne!(text(Lang::De, f), f.text);
    }
    assert_ne!(state(Lang::De, &report.sources[1].state), report.sources[1].state.text());
    assert_eq!(serde_json::to_string(&report).unwrap(), before);
    assert!(before.contains("The CPU ran below its base clock") && before.contains("access denied"));
}

fn slow_ones() -> Vec<Observation> {
    let one = |rule, subject: &str| Observation { rule, subject: subject.into(), time: 1, data: vec![], detail: None, severity: None, forgeable: false };
    vec![one(&cpulimit::HELD, ""), one(&eventlog::SERVICE_FAILED, "name.made")]
}
