//! The lists on made-up data (rules 290 to 292). That no name gets past its level is checked for every tool in
//! [`crate::tools::tests`].

use super::*;
use crate::pro::power::{Battery as Cell, PolicyRow, PolicyWord, Setting};
use crate::tools::tests::{id, NOW};
use crate::tools::{finish, LIST_BYTES};
use serde_json::json;
use std::net::IpAddr;

fn ask(args: Value) -> Ask {
    Ask::from_args(args.as_object().unwrap(), &Gate { privacy: Privacy::Names, id: &id() }).unwrap_or_else(|e| panic!("{}", e.message))
}

/// What `of` makes at `level`, as the client sees it.
fn at<T: crate::snapshot::Safe>(level: Privacy, of: impl FnOnce(&Gate) -> T) -> Value {
    let id = id();
    Value::Object(finish(&of(&Gate { privacy: level, id: &id })).unwrap_or_else(|e| panic!("{}", e.message)))
}

fn names<'a>(list: &'a Value, field: &str) -> Vec<&'a str> {
    list["value"].as_array().unwrap().iter().map(|r| r[field]["value"]["pc_text"].as_str().unwrap_or("-")).collect()
}

fn nothing() -> Value {
    json!({"reading": "not readable", "value": null})
}

fn p(pid: u32, name: &str, threads: Option<u32>, io: Option<f64>) -> ProcessRow {
    ProcessRow { pid, name: name.into(), threads, io_bps: io, private_working_set: Some(u64::from(pid) * 100), ..Default::default() }
}

#[test]
fn processes_of_one_name_are_one_row_with_their_sums() {
    let rows = [p(1, "a.exe", Some(5), Some(10.4)), p(2, "A.exe", Some(7), None), p(3, "b.exe", Some(9), None), ProcessRow { status: Running::NotResponding, ..p(4, "c.exe", None, Some(3.0)) }];
    let of = |args: Value| at(Privacy::Names, |g| processes(&rows, &ask(args), NOW, g));
    let v = of(json!({"sort_by": "threads"}));
    assert_eq!(names(&v["processes"], "name"), ["a.exe", "b.exe", "c.exe"], "one without a reading comes last");
    let a = &v["processes"]["value"][0];
    assert_eq!((&a["processes"], &a["pid"], &a["threads"]), (&json!(2), &Value::Null, &json!({"reading": "measured", "value": 12})));
    assert_eq!(a["io_bytes_per_s"], json!({"reading": "at least", "value": 10}), "one of the two has no reading");
    assert_eq!(v["processes"]["value"][1]["io_bytes_per_s"], nothing(), "no reading is not 0");
    assert_eq!((&v["processes"]["value"][2]["not_responding"]["value"], &v["processes"]["value"][2]["pid"]), (&if cfg!(windows) { json!(1) } else { Value::Null }, &json!(4)));
    assert_eq!((&v["total"]["value"], &v["cut"], &v["note"]), (&json!(3), &json!(false), &Value::Null));
    assert_eq!(names(&of(json!({"sort_by": "memory"}))["processes"], "name"), ["c.exe", "a.exe", "b.exe"]);
    let v = of(json!({"each": true, "sort_by": "threads", "limit": 2}));
    assert_eq!((names(&v["processes"], "name"), &v["total"]["value"], &v["cut"]), (vec!["b.exe", "A.exe"], &json!(4), &json!(true)));
    assert_eq!(v["note"], "showing the first 2 of 4 rows; use name_contains or a higher limit for others");
    let v = at(Privacy::Names, |g| processes(&[], &ask(json!({})), NOW, g));
    assert_eq!((&v["state"], &v["processes"]), (&json!("not readable"), &nothing()), "no computer has no process");
}

/// Rule 292.
#[test]
fn a_search_finds_only_what_is_shown() {
    let user = crate::tools::tests::USER;
    let rows = [p(1, user, None, None), p(2, "Tool.exe", None, None), p(3, &format!(r"C:\x\{user}\hidden.exe"), None, None)];
    let found = |level, text: &str| at(level, |g| processes(&rows, &ask(json!({"name_contains": text})), NOW, g))["total"]["value"].clone();
    for (text, n) in [("tOOl", 1), (user, 0), ("<user>", 1), ("hidden", 0), ("  ", 3)] {
        assert_eq!(found(Privacy::Names, text), n, "{text}");
    }
    assert_eq!((found(Privacy::Paths, "hidden"), found(Privacy::Paths, user)), (json!(1), json!(0)));
    let id = id();
    let at_numbers = |args: Value| Ask::from_args(args.as_object().unwrap(), &Gate { privacy: Privacy::Numbers, id: &id }).err().map(|e| e.message);
    assert_eq!(at_numbers(json!({"name_contains": "tool"})), Some(NO_SEARCH.to_string()));
    assert_eq!(at_numbers(json!({"name_contains": " "})), None);
}

fn service(name: &str, start: &str, running: bool, company: &str) -> Service {
    Service { name: name.into(), display: format!("{name} display"), state: if running { "Running" } else { "Stopped" }, running, start: start.into(), pid: if running { 77 } else { 0 }, company: company.into(), third_party: !company.is_empty() && company != "Maker", ..Default::default() }
}

#[test]
fn services_and_drivers_are_chosen_by_their_state() {
    let all = || Ok(vec![service("one", "Automatic", true, "Maker"), service("two", "Automatic", false, "Other"), service("three", "Manual", false, ""), service("four", "Unknown", false, "Other")]);
    let drivers_of = |which: &str| at(Privacy::Names, |g| drivers(all(), &ask(json!({"which": which})), NOW, g));
    for (which, want) in [("all", vec!["one", "two", "three", "four"]), ("running", vec!["one"]), ("automatic_but_not_running", vec!["two"]), ("not_from_the_system_maker", vec!["two", "four"])] {
        assert_eq!(names(&drivers_of(which)["drivers"], "name"), want, "{which}");
    }
    let v = drivers_of("all");
    assert_eq!((&v["drivers"]["value"][2]["maker"], &v["drivers"]["value"][3]["start"]), (&nothing(), &nothing()), "not known is not empty");
    let v = at(Privacy::Numbers, |g| services(all(), &ask(json!({})), NOW, g));
    let first = &v["services"]["value"][0];
    assert_eq!((&first["state"], &first["start"]["value"], &first["pid"], &first["name"]["reading"]), (&json!("Running"), &json!("Automatic"), &json!(77), &json!("withheld")));
    assert_eq!(v["services"]["value"][1]["pid"], Value::Null);
}

/// Every way of starting that the readers name is one of TMOP's own words, so `numbers` shows it.
#[test]
fn the_ways_of_starting_are_known() {
    for word in ["Transient", "Alias", "Linked"] {
        assert!(STARTS.contains(&word), "{word}: a word of the reader on Linux");
    }
    for n in 0..5 {
        assert!(STARTS.contains(&crate::pro::drivers::start_name(n)), "{n}");
    }
}

/// Rule 290: of every list, not read is not empty, and the reason is there.
#[test]
fn a_list_that_was_not_read_is_no_empty_list() {
    let why = || "quux".to_string();
    let a = ask(json!({}));
    for level in Privacy::ALL {
        let all = [
            (at(level, |g| services(Err(why()), &a, NOW, g)), at(level, |g| services(Ok(vec![]), &a, NOW, g)), "services"),
            (at(level, |g| drivers(Err(why()), &a, NOW, g)), at(level, |g| drivers(Ok(vec![]), &a, NOW, g)), "drivers"),
            (at(level, |g| startup(Err(why()), &a, NOW, g)), at(level, |g| startup(Ok(vec![]), &a, NOW, g)), "startup_apps"),
            (at(level, |g| installed(Err(why()), &a, NOW, g)), at(level, |g| installed(Ok(vec![]), &a, NOW, g)), "installed_apps"),
            (at(level, |g| connections(Err(why()), &[], &a, NOW, g)), at(level, |g| connections(Ok(vec![]), &[], &a, NOW, g)), "connections"),
        ];
        for (not, empty, list) in all {
            assert_eq!((&not["state"], &not[list], &not["total"]), (&json!("not readable"), &nothing(), &nothing()), "{list}");
            assert_eq!(not["reason"]["reading"], if level == Privacy::Numbers { "withheld" } else { "measured" });
            assert_eq!((&empty["state"], &empty[list]["value"], &empty["total"]["value"], &empty["reason"]), (&json!("read"), &json!([]), &json!(0), &Value::Null), "{list}");
        }
        let v = at(level, |g| power(Err(why()), NOW, g));
        assert_eq!((&v["state"], &v["settings"], &v["plan"]), (&json!("not readable"), &nothing(), &nothing()));
    }
}

#[test]
fn startup_entries_never_show_their_command() {
    let all = vec![StartupApp { name: "Sync".into(), command: "sync.exe --token=geheim".into(), location: "Registry: current user".into(), enabled: false, publisher: String::new(), ..Default::default() }];
    for level in Privacy::ALL {
        let v = at(level, |g| startup(Ok(all.clone()), &ask(json!({})), NOW, g));
        assert!(!v.to_string().contains("geheim") && !v.to_string().contains("sync.exe"));
        assert_eq!(v["startup_apps"]["value"][0]["enabled"], false);
    }
    let v = at(Privacy::Names, |g| startup(Ok(all), &ask(json!({})), NOW, g));
    assert_eq!((names(&v["startup_apps"], "name"), &v["startup_apps"]["value"][0]["publisher"]), (vec!["Sync"], &nothing()));
}

#[test]
fn the_newest_app_comes_first() {
    let app = |name: &str, date: &str, size| App { name: name.into(), install_date: date.into(), size, ..Default::default() };
    let all = vec![app("b", "", None), app("old", "2024-01-31", Some(5)), app("a", "31.01.2024", None), app("new", "2025-12-24", None)];
    let v = at(Privacy::Names, |g| installed(Ok(all), &ask(json!({})), NOW, g));
    assert_eq!(names(&v["installed_apps"], "name"), ["new", "old", "a", "b"]);
    let rows = &v["installed_apps"]["value"];
    assert_eq!((&rows[0]["size_bytes"], &rows[1]["size_bytes"]["value"]), (&nothing(), &json!(5)), "no size is not 0");
    assert_eq!((&rows[0]["installed_on"]["value"]["pc_text"], &rows[2]["installed_on"]), (&json!("2025-12-24"), &nothing()));
}

/// Rule 291: no address at any level, only where the other end is.
#[test]
fn connections_say_where_and_never_whom() {
    let ip = |s: &str| s.parse::<IpAddr>().unwrap();
    let c = |pid, remote: Option<&str>, port, state| Conn { proto: Proto::Tcp, local: ip("192.168.77.5"), local_port: 50_000, remote: remote.map(ip), remote_port: port, state, pid };
    let all = vec![c(1, Some("93.184.216.34"), 443, 5), c(1, Some("93.184.216.99"), 443, 5), c(1, Some("192.168.77.9"), 445, 5), c(2, Some("0.0.0.0"), 0, 2), c(9, Some("127.0.0.1"), 80, 5)];
    for level in Privacy::ALL {
        let v = at(level, |g| connections(Ok(all.clone()), &[p(1, "web.exe", None, None), p(2, "srv.exe", None, None)], &ask(json!({})), NOW, g));
        let text = v.to_string();
        for never in ["93.184", "192.168", "127.0", "0.0.0.0"] {
            assert!(!text.contains(never), "{never} at {level:?}");
        }
        let rows: Vec<_> = v["connections"]["value"].as_array().unwrap().iter().map(|r| (r["pid"].as_u64().unwrap(), r["other_end"].as_str().unwrap(), r["port"].as_u64().unwrap(), r["count"].as_u64().unwrap(), r["state"].as_str().unwrap())).collect();
        assert_eq!(rows[0], (1, "internet", 443, 2, "Established"));
        assert!(rows.contains(&(1, "local network", 445, 1, "Established")) && rows.contains(&(9, "this computer", 80, 1, "Established")), "{rows:?}");
        assert!(rows.contains(&(2, "none yet", 50_000, 1, "Listening")), "the own port of one that waits: {rows:?}");
        if level == Privacy::Names {
            assert_eq!(names(&v["connections"], "process"), ["web.exe", "web.exe", "srv.exe", "-"], "a process that is gone has no name");
        }
    }
}

/// Every state a connection can have is one of the words.
#[test]
fn every_state_of_a_connection_has_its_word() {
    for state in 1..=12 {
        let c = Conn { proto: Proto::Tcp, local: "::1".parse().unwrap(), local_port: 1, remote: None, remote_port: 0, state, pid: 1 };
        let v = at(Privacy::Numbers, |g| connections(Ok(vec![c.clone()]), &[], &ask(json!({})), NOW, g));
        assert_eq!(v["connections"]["value"][0]["state"], c.state_name());
    }
}

#[test]
fn power_settings_keep_their_figures_at_numbers() {
    let row = |setting, ac, dc| PolicyRow { setting, ac, dc };
    let info = || PowerInfo {
        scheme_name: "Quux plan".into(),
        ac_online: Some(false),
        policy: vec![
            row(Setting::MaxState, PolicyValue::Figure("80%".into()), PolicyValue::Missing),
            row(Setting::SleepAfter, PolicyValue::Word(PolicyWord::Never), PolicyValue::Figure("2 h".into())),
            row(Setting::DisplaySleepAfter, PolicyValue::Figure("15 min".into()), PolicyValue::Empty),
            row(Setting::EnergyPreference, PolicyValue::Preference(33), PolicyValue::Figure("quux".into())),
        ],
        battery: Some(Cell { percent: Some(55), full_mwh: Some(40), design_mwh: Some(50), ..Default::default() }),
        ..Default::default()
    };
    let v = at(Privacy::Numbers, |g| power(Ok(info()), NOW, g));
    let s = &v["settings"]["value"];
    assert_eq!((&v["plan"]["reading"], &v["source"]["value"]), (&json!("withheld"), &json!("battery")));
    assert_eq!((&s[0]["value"]["value"], &s[0]["on_battery"]), (&json!("80 %"), &nothing()));
    assert_eq!((&s[1]["value"]["value"], &s[1]["on_battery"]["value"]), (&json!("Never"), &json!("2 hours")));
    assert_eq!((&s[2]["value"]["value"], &s[2]["on_battery"]), (&json!("15 minutes"), &Value::Null));
    assert_eq!((&s[3]["value"]["value"], &s[3]["on_battery"]["reading"]), (&json!("33 % (0 is performance, 100 is saving power)"), &json!("withheld")));
    assert_eq!((&v["battery"]["charge_pct"]["value"], &v["battery"]["health_pct"]["value"], &v["battery"]["cycles"]), (&json!(55), &json!(80), &nothing()));
    let v = at(Privacy::Names, |g| power(Ok(PowerInfo { battery: None, policy: vec![], ac_online: None, ..info() }), NOW, g));
    assert_eq!((&v["plan"]["value"]["pc_text"], &v["source"], &v["settings"], &v["battery"]), (&json!("Quux plan"), &nothing(), &nothing(), &Value::Null));
}

/// A list of long names is cut to its room, and says so.
#[test]
fn a_list_cut_by_size_says_so() {
    let long = "\u{E0041}".repeat(400);
    let all = (0..200).map(|n| service(&format!("{n}{long}"), "Automatic", true, &long)).collect();
    let v = at(Privacy::Names, |g| drivers(Ok(all), &ask(json!({"limit": 200})), NOW, g));
    let shown = v["shown"].as_u64().unwrap();
    assert!(shown > 0 && shown < 200 && v["cut"] == true && v["note"].is_string() && v["drivers"]["value"].to_string().len() <= LIST_BYTES + 2, "{shown}");
}

/// Rule 291 on Linux: what a unit of a template was made for is an address or an account.
#[cfg(not(windows))]
#[test]
fn a_unit_of_a_template_does_not_say_for_whom() {
    let unit = |name: &str, display: &str| Service { display: display.into(), ..service(name, "Static", true, "") };
    let all = vec![unit("sshd@0-192.168.77.5:22-203.0.113.7:51234.service", "OpenSSH (203.0.113.7:51234)"), unit("syncthing@bob.service", "Syncthing for bob"), unit("getty@.service", "Getty")];
    let v = at(Privacy::Paths, |g| services(Ok(all), &ask(json!({})), NOW, g));
    assert_eq!(names(&v["services"], "name"), ["sshd@<instance>.service", "syncthing@<instance>.service", "getty@.service"]);
    for never in ["203.0", "192.168", "bob"] {
        assert!(!v.to_string().contains(never), "{never}: {v}");
    }
}

/// Rule 292: what is cut off a long name is not found either.
#[test]
fn a_search_does_not_see_the_cut_end_of_a_name() {
    let long = format!("{}quux", "a".repeat(crate::mcp::pctext::NAME_LIMIT));
    let found = |text: &str| at(Privacy::Names, |g| processes(&[p(1, &long, None, None)], &ask(json!({"name_contains": text})), NOW, g))["total"]["value"].clone();
    assert_eq!((found("aaa"), found("quux")), (json!(1), json!(0)));
}

#[test]
fn programs_of_one_name_from_two_folders_are_said_at_paths() {
    let of = |path: &str, pid| ProcessRow { path: Some(path.into()), ..p(pid, "tool.exe", None, None) };
    let rows = [of(r"C:\a\tool.exe", 1), of(r"C:\b\tool.exe", 2)];
    for (level, reading, differ) in [(Privacy::Numbers, "withheld", Value::Null), (Privacy::Names, "withheld", Value::Null), (Privacy::Paths, "not readable", json!(true))] {
        let v = at(level, |g| processes(&rows, &Ask::from_args(&Map::new(), g).ok().unwrap(), NOW, g));
        let row = &v["processes"]["value"][0];
        assert_eq!((&row["path"]["reading"], &row["different_files"]), (&json!(reading), &differ), "{level:?}");
    }
}

/// The names are withheld at `numbers`, and so is their order.
#[test]
fn at_numbers_the_order_says_nothing_of_the_names() {
    let pids = |rows: &[ProcessRow]| {
        let v = at(Privacy::Numbers, |g| processes(rows, &ask(json!({"sort_by": "gpu"})), NOW, g));
        v["processes"]["value"].as_array().unwrap().iter().map(|r| r["pid"].as_u64().unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(pids(&[p(3, "a", None, None), p(1, "b", None, None), p(2, "c", None, None)]), [1, 2, 3]);
}

/// Rule 290: the owner that is not known is no process 0, and a power plan that was not read is not "read".
#[test]
fn what_the_system_does_not_say_is_not_zero() {
    let c = Conn { proto: Proto::Tcp, local: "::1".parse().unwrap(), local_port: 1, remote: None, remote_port: 0, state: 2, pid: 0 };
    let v = at(Privacy::Names, |g| connections(Ok(vec![c]), &[p(0, "System Idle Process", None, None)], &ask(json!({})), NOW, g));
    assert_eq!((&v["connections"]["value"][0]["pid"], &v["connections"]["value"][0]["process"]), (&Value::Null, &nothing()));
    let v = at(Privacy::Names, |g| power(Ok(PowerInfo::default()), NOW, g));
    assert_eq!((&v["state"], &v["settings"], v["reason"].is_null()), (&json!("not readable"), &nothing(), false));
    let v = at(Privacy::Numbers, |g| power(Ok(PowerInfo { policy: vec![PolicyRow { setting: Setting::MaxFrequency, ac: PolicyValue::Figure("3.05 GHz".into()), dc: PolicyValue::Empty }], ..Default::default() }), NOW, g));
    assert_eq!((&v["state"], &v["settings"]["value"][0]["value"]["value"]), (&json!("read"), &json!("3050 MHz")));
}
