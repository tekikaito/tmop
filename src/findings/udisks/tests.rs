//! Rules 272 and 273 on made-up answers in the shape `busctl --json=short` prints. No drive of a real
//! computer is in here.

use super::*;
use crate::findings::Report;
use serde_json::json;

const NOW: i64 = 1_798_135_331;
const READ: u64 = NOW as u64 - 300;

/// Interfaces with their properties, each value as `busctl` wraps it.
fn object(interfaces: Value) -> Value {
    let wrap = |v: &Value| json!({"type": "made-up", "data": v});
    Value::Object(interfaces.as_object().unwrap().iter().map(|(i, p)| (i.clone(), Value::Object(p.as_object().unwrap().iter().map(|(k, v)| (k.clone(), wrap(v))).collect()))).collect())
}

const PATH: &str = "/org/freedesktop/UDisks2/drives/";

fn block(name: &str, drive: &str) -> (String, Value) {
    let device: Vec<u8> = format!("/dev/{name}\0").into_bytes();
    (format!("/org/freedesktop/UDisks2/block_devices/{name}"), object(json!({"org.freedesktop.UDisks2.Block": {"Device": device, "Drive": format!("{PATH}{drive}")}})))
}

fn drive(id: &str, properties: Value, more: Value) -> (String, Value) {
    let mut all = json!({"org.freedesktop.UDisks2.Drive": properties});
    all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    (format!("{PATH}{id}"), object(all))
}

fn listed(objects: Vec<(String, Value)>) -> String {
    json!({"type": "a{oa{sa{sv}}}", "data": [Value::Object(objects.into_iter().collect())]}).to_string()
}

fn ata(properties: Value) -> Value {
    let mut p = json!({"SmartSupported": true, "SmartEnabled": true, "SmartUpdated": READ, "SmartFailing": false, "SmartNumAttributesFailing": 0, "SmartNumBadSectors": 0});
    p.as_object_mut().unwrap().extend(properties.as_object().unwrap().clone());
    json!({"org.freedesktop.UDisks2.Drive.Ata": p})
}

fn nvme(properties: Value) -> Value {
    let mut p = json!({"SmartUpdated": READ, "SmartCriticalWarning": [], "SmartTemperature": 310});
    p.as_object_mut().unwrap().extend(properties.as_object().unwrap().clone());
    json!({"org.freedesktop.UDisks2.NVMe.Controller": p})
}

fn told(spare: u64, threshold: u64, used: u64, media: u64) -> String {
    let b = |n: u64| json!({"type": "y", "data": n});
    json!({"type": "a{sv}", "data": [{"avail_spare": b(spare), "spare_thresh": b(threshold), "percent_used": b(used), "media_errors": b(media), "temp_sensors": {"type": "aq", "data": [310]}}]}).to_string()
}

/// The report of one drive, and how often an NVMe drive was asked for its figures.
fn one(name: &str, more: Value, figures: &str) -> (SourceReport, usize) {
    let list = listed(vec![block(name, "Made_SERIAL99"), drive("Made_SERIAL99", json!({"Model": "Made Up 1000", "Serial": "SERIAL99"}), more)]);
    let mut asked = 0;
    let r = read_all(NOW, |a| {
        if a == list_arguments() {
            return Ok(list.clone());
        }
        assert_eq!(a, figures_arguments(&format!("{PATH}Made_SERIAL99")));
        asked += 1;
        Ok(figures.to_string())
    });
    assert!(!format!("{r:?}").contains("SERIAL99"), "the serial number is dropped");
    (r, asked)
}

fn texts(r: SourceReport) -> Vec<String> {
    Report::build(vec![r], NOW).findings.into_iter().map(|f| f.text).collect()
}

#[test]
fn a_sata_drive_on_both_sides_of_each_limit() {
    let of = |p: Value| texts(one("sda", ata(p), "").0);
    assert!(of(json!({})).is_empty());
    assert_eq!(of(json!({"SmartFailing": true})), ["Disk sda (\u{201c}Made Up 1000\u{201d}) says that it is about to fail"]);
    assert_eq!(of(json!({"SmartNumAttributesFailing": 1})), ["Disk sda (\u{201c}Made Up 1000\u{201d}) has health values at the limit its maker set: 1 value now"]);
    assert_eq!(of(json!({"SmartNumBadSectors": 1})), ["Disk sda (\u{201c}Made Up 1000\u{201d}) has bad sectors: 1 sector replaced or waiting to be replaced"]);
    assert!(of(json!({"SmartNumBadSectors": 65_535}))[0].contains(": 65535 sectors"));
    assert_eq!(of(json!({"SmartNumBadSectors": 65_536})), ["Disk sda (\u{201c}Made Up 1000\u{201d}) has bad sectors"], "other counters in it");
    assert_eq!(of(json!({"SmartNumAttributesFailing": 2, "SmartNumBadSectors": 12})).len(), 2);
    let (r, _) = one("sda", ata(json!({"SmartNumBadSectors": 12})), "");
    assert_eq!((r.examined, r.stopped, r.days), (1, None, 0));
    assert_eq!(r.observations[0].data, [("ValuesAtLimit".to_string(), "0".to_string()), ("BadSectors".into(), "12".into()), ("MinutesSinceReading".into(), "5".into())]);
}

#[test]
fn old_figures_are_read_in_part() {
    let of = |age: i64| one("sda", ata(json!({"SmartUpdated": NOW - age})), "").0;
    assert_eq!((of(OLD - 1).stopped, of(-10).stopped), (None, None));
    let r = of(OLD);
    assert_eq!((r.examined, r.by_design, r.stopped.as_deref()), (1, false, Some("Disk sda: the figures are more than a day old (the drive sleeps or does not answer)")));
}

#[test]
fn a_sata_drive_without_figures_says_why() {
    let of = |p: Value| {
        let (r, _) = one("sda", ata(p), "");
        (r.examined, r.by_design, r.stopped.or(if let SourceState::NotReadable(why) = r.state { Some(why) } else { None }).unwrap())
    };
    assert_eq!(of(json!({"SmartSupported": false, "SmartEnabled": false, "SmartUpdated": 0})), (0, true, "Disk sda: the drive or its driver does not give its health".into()));
    assert_eq!(of(json!({"SmartEnabled": false, "SmartUpdated": 0})), (0, true, "Disk sda: the health check of the drive (SMART) is switched off".into()));
    // What the other properties say then means nothing.
    assert_eq!(of(json!({"SmartUpdated": 0, "SmartFailing": true})), (0, false, "Disk sda: UDisks2 has not read the health yet".into()));
    for unknown in [json!({"SmartNumBadSectors": -1}), json!({"SmartNumAttributesFailing": -1})] {
        assert_eq!(of(unknown), (1, false, "Disk sda: some health values could not be read".into()));
    }
}

#[test]
fn an_nvme_drive_is_judged_by_rule_96() {
    let of = |p: Value, f: &str| one("nvme0n1", nvme(p), f);
    let (r, asked) = of(json!({}), &told(100, 10, 89, 0));
    assert_eq!((r.examined, r.observations.len(), r.stopped, asked), (1, 0, None, 1));
    assert_eq!(texts(of(json!({}), &told(100, 10, 90, 0)).0), ["Disk nvme0n1 (\u{201c}Made Up 1000\u{201d}) is near the end of its rated life: 90 % used by the maker's estimate"]);
    let ids = |p, f: &str| of(p, f).0.observations.iter().map(|o| o.rule.id).collect::<Vec<_>>();
    assert_eq!(ids(json!({}), &told(9, 10, 100, 3)), ["F-drive-spare-low", "F-drive-media-errors", "F-drive-worn-out"]);
    assert_eq!(ids(json!({"SmartCriticalWarning": ["spare"]}), &told(50, 10, 1, 0)), ["F-drive-spare-low"]);
    let r = of(json!({"SmartCriticalWarning": ["temperature", "degraded", "readonly", "volatile_mem", "pmr_readonly", "something new"]}), &told(50, 10, 1, 0)).0;
    assert_eq!(r.observations[0].detail.as_deref(), Some(": its temperature is outside its limits; its reliability is degraded; it is read-only now; the backup of its volatile memory failed; its persistent memory is read-only or unreliable; an unknown warning bit is set"));
    assert!(r.observations[0].data.contains(&("CriticalWarning".into(), "0x7e".into())));
}

#[test]
fn an_nvme_answer_that_cannot_be_one_is_no_reading() {
    let why = |p: Value, f: &str| match one("nvme0n1", nvme(p), f).0.state {
        SourceState::NotReadable(why) => why,
        other => panic!("{other:?}"),
    };
    let implausible = "Disk nvme0n1: no reading (the drive's answer is not plausible)";
    assert_eq!(why(json!({}), &told(0, 0, 0, 0)), implausible);
    assert_eq!(why(json!({"SmartCriticalWarning": ["something new"]}), &told(100, 10, 1, 0)), implausible);
    for kelvin in [222, 424] {
        assert_eq!(why(json!({"SmartTemperature": kelvin}), &told(100, 10, 1, 0)), implausible);
    }
    for kelvin in [0, 223, 423] {
        assert_eq!(one("nvme0n1", nvme(json!({"SmartTemperature": kelvin})), &told(100, 10, 1, 0)).0.examined, 1);
    }
    for broken in ["", "{}", "[]", r#"{"data":[]}"#, r#"{"data":[{}]}"#, r#"{"data":[{"avail_spare":{"data":300}}]}"#] {
        assert_eq!(why(json!({}), broken), implausible);
    }
    let (r, asked) = one("nvme0n1", nvme(json!({"SmartUpdated": 0})), "");
    assert_eq!((r.state, asked), (SourceState::NotReadable("Disk nvme0n1: UDisks2 has not read the health yet".into()), 0));
    let (r, _) = one("nvme0n1", nvme(json!({})), &told(101, 10, 1, u64::MAX));
    assert_eq!(r.stopped.as_deref(), Some("Disk nvme0n1: its available spare could not be read \u{b7} Disk nvme0n1: its media errors could not be read"));
}

#[test]
fn which_drives_are_listed_and_by_which_name() {
    let none = json!({});
    let list = listed(vec![
        block("sdb", "b"),
        block("sda", "a"),
        ("/p".into(), object(json!({"org.freedesktop.UDisks2.Block": {"Device": b"/dev/sda1\0", "Drive": format!("{PATH}a")}, "org.freedesktop.UDisks2.Partition": {}}))),
        block("nvme0n2", "n"),
        block("nvme0n1", "n"),
        block("sr0", "o"),
        block("sdc", "card"),
        block("dm-0", "nobody"),
        drive("b", json!({"Model": "Stick", "MediaRemovable": true, "MediaAvailable": true, "ConnectionBus": "usb"}), none.clone()),
        drive("a", json!({"Model": "Made\u{202e} Up"}), ata(none.clone())),
        drive("n", json!({}), none.clone()),
        drive("o", json!({"MediaCompatibility": ["optical_cd"], "MediaAvailable": true}), none.clone()),
        drive("card", json!({"MediaRemovable": true, "MediaAvailable": false}), none.clone()),
        drive("bare", json!({"Model": "No disk"}), none),
    ]);
    let all = drives(&list).unwrap();
    assert_eq!(all.iter().map(|d| (d.name.as_str(), d.model.as_str())).collect::<Vec<_>>(), [("?", "No disk"), ("nvme0n1", ""), ("sda", "Made Up"), ("sdb", "Stick")]);
    assert_eq!((&all[1].kind, &all[3].kind), (&Kind::NvmeUnread, &Kind::Other));
    let r = read_all(NOW, |_| Ok(list.clone()));
    assert_eq!((r.examined, r.by_design), (1, true), "nothing went wrong");
    assert_eq!(r.stopped.unwrap(), "Disks ?, sdb: TMOP cannot read the health of this kind of drive \u{b7} Disk nvme0n1: reading an NVMe drive needs UDisks2 2.10 or newer");
    for n in (0..list.len()).filter(|n| list.is_char_boundary(*n)) {
        assert_eq!(drives(&list[..n]), None, "{n} bytes");
    }
    assert_eq!(read_all(NOW, |_| Ok(listed(vec![]))).state, SourceState::NotReadable("UDisks2 listed no drive".into()));
}

#[test]
fn a_kernel_name_is_plain() {
    for good in ["sda", "nvme0n1", "mmcblk0", "dm-0"] {
        assert!(is_kernel_name(good));
    }
    for bad in ["", "3", "x", "x1", "Sda", "s a", "sd/a", "sd\u{e4}", &"a".repeat(33)] {
        assert!(!is_kernel_name(bad), "{bad}");
    }
}

#[test]
fn an_answer_that_did_not_come_says_why() {
    let of = |code, messages: &str| answer(Ok(Printed { code, messages: messages.into(), ..Default::default() }));
    let not = |why: &str| Err(Failure::NotReadable(why.into()));
    assert_eq!(answer(Ok(Printed { lines: vec!["{}".into()], code: Some(0), ..Default::default() })), Ok("{}".into()));
    assert_eq!(answer(Err(std::io::ErrorKind::NotFound.into())), Err(Failure::Missing));
    for words in ["Call failed: Name \"org.freedesktop.UDisks2\" does not exist", "Call failed: Destination does not exist", "Call failed: The name org.freedesktop.UDisks2 was not provided by any .service files", "Call failed: The name is not activatable", "Call failed: The name does not have an owner"] {
        assert_eq!(of(Some(1), words), Err(Failure::NoService));
    }
    assert_eq!(of(Some(1), "Failed to connect to system scope bus via local transport: No such file or directory"), not("the system bus (D-Bus) could not be reached"));
    assert_eq!(of(Some(1), "busctl: unrecognized option '--json=short'"), not("the busctl of this system is too old (systemd 240 or newer is needed)"));
    assert_eq!(of(Some(1), "Call failed: Access denied"), not("access denied"));
    assert_eq!(of(Some(1), "Call failed: Connection timed out"), not("UDisks2 did not answer in 10 s"));
    assert_eq!(of(Some(1), "made up"), not("busctl ended with error 1"));
    assert_eq!(of(Some(0), ""), not("the reply could not be decoded"));
    assert_eq!(of(None, ""), not("the read failed"));
    let without = |f: Failure| read_all(NOW, |_| Err(f.clone()));
    assert_eq!(without(Failure::Missing).state, SourceState::NotAvailable);
    let r = without(Failure::NoService);
    assert_eq!((r.state, r.by_design), (SourceState::NotReadable("it needs the service UDisks2, which is not running".into()), true));
}

/// When UDisks2 does not answer for one drive, the next is not waited for; another failure does not stop the rest.
#[test]
fn a_silent_service_is_not_asked_again_and_again() {
    let list = listed((0..3).flat_map(|i| [block(&format!("nvme{i}n1"), &format!("d{i}")), drive(&format!("d{i}"), json!({}), nvme(json!({})))]).collect());
    let run = |why: &str| {
        let mut asked = 0;
        let r = read_all(NOW, |a| {
            if a == list_arguments() {
                return Ok(list.clone());
            }
            asked += 1;
            Err(Failure::NotReadable(why.into()))
        });
        assert_eq!(r.state, SourceState::NotReadable(format!("Disks nvme0n1, nvme1n1, nvme2n1: {why}")));
        asked
    };
    assert_eq!((run("UDisks2 did not answer in 10 s"), run("busctl ended with error 1")), (1, 3));
}

#[test]
fn nothing_may_ask_for_a_password_or_start_the_service() {
    assert_eq!(list_arguments(), ["--system", "--json=short", "--allow-interactive-authorization=no", "--auto-start=no", "call", "org.freedesktop.UDisks2", "/org/freedesktop/UDisks2", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects"]);
    assert_eq!(figures_arguments("/x")[4..], ["call", "org.freedesktop.UDisks2", "/x", "org.freedesktop.UDisks2.NVMe.Controller", "SmartGetAttributes", "a{sv}", "0"]);
}
