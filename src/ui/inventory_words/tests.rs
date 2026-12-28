use super::*;
use crate::pro::drivers::control::{self, Control, Offer};
use crate::pro::inventory::toggle::{self, Switch};

/// The words of `states`, `starts` and `kinds` of the readers of every system.
const WORDS: &[&str] = &[
    "Running", "Stopped", "Starting", "Stopping", "Continuing", "Pausing", "Paused", "Unknown", "Exited", "Failed", "Reloading", "Active", "Maintenance", "Loaded", "Loading", "Unloading", "Not loaded",
    "Boot", "System", "Automatic", "Manual", "Enabled", "Disabled", "Static", "Masked", "Indirect", "Generated", "Transient", "Alias", "Linked", "At load", "On demand", "In use", "Unused",
    "Kernel", "File system", "Own process", "Shared process", "Other", "In tree", "Out of tree", "Staging", "Proprietary", "Built in", "Extension", "Daemon", "Agent", "Job", "User",
];
const LOCATIONS: &[&str] = &[
    "Registry: current user", "Registry: all users", "Registry: all users (32-bit)", "Startup folder: current user", "Startup folder: all users", "Autostart: current user", "Autostart: all users", "systemd: current user", "Launch agent: current user", "Launch agent: all users", "Launch daemon: system",
];
/// `Type=` of systemd, whose names stay.
const UNIT_TYPES: &[&str] = &["Simple", "Exec", "Forking", "One-shot", "D-Bus", "Notify", "Notify (reload)", "Idle", ""];

fn marked(text: &str) -> bool {
    text.starts_with('\u{ab}')
}

/// The page's English is the word of the reader, and each word has a text.
#[test]
fn the_english_of_the_readers() {
    for w in WORDS {
        assert_eq!(word(Lang::En, w), *w);
        assert!(marked(word(Lang::Marked, w)), "{w}");
    }
    for l in LOCATIONS {
        assert_eq!(location(Lang::En, l), *l);
        assert!(marked(location(Lang::Marked, l)), "{l}");
    }
    assert_eq!(word(Lang::Marked, "One-shot"), "One-shot");
    // The numbers of the Service Control Manager.
    use crate::pro::drivers::{kind_name, start_name, state_name};
    for w in (0..9).map(state_name).chain((0..6).map(start_name)).chain([0x1, 0x2, 0x10, 0x20, 0x100].map(kind_name)) {
        assert!(WORDS.contains(&w), "{w}");
    }
}

/// A table saved as CSV keeps the English word.
#[test]
fn files_keep_the_english_word() {
    let cell = word_cell(Lang::De, "Running");
    assert_eq!((cell.text.as_str(), cell.csv.as_deref()), (word(Lang::De, "Running"), Some("Running")));
    assert_ne!(cell.text, "Running");
}

/// What the readers find on this computer has words too. Only read, nothing is changed.
#[test]
fn what_is_read_here_has_words() {
    use crate::pro::{drivers, inventory};
    for kind in [Kind::Services, Kind::Drivers] {
        for s in drivers::read(kind).unwrap_or_default() {
            for w in [s.state, s.kind.as_str()] {
                assert!(WORDS.contains(&w) || UNIT_TYPES.contains(&w), "{}: {w:?}", s.name);
            }
            assert!(s.start.is_empty() || marked(word(Lang::Marked, &s.start)), "{}: {:?}", s.name, s.start);
        }
    }
    for a in inventory::startup_apps().unwrap_or_default() {
        assert!(LOCATIONS.contains(&a.location.as_str()), "{:?}", a.location);
    }
    for (title, rows) in inventory::system_info().unwrap_or_default() {
        assert!(marked(section(Lang::Marked, title)), "{title}");
        assert_eq!(section(Lang::En, title), title);
        for (label, value) in rows {
            assert!(title == keys::GPUS || label == "BIOS" || marked(info_label(Lang::Marked, title, &label)), "{title}: {label}");
            assert_eq!(info_label(Lang::En, title, &label), label);
            assert_eq!(info_value(Lang::En, title, &label, &value), value);
        }
    }
}

/// Every row of System Info on the three systems, also those this one does not have.
#[test]
fn rows_of_system_info() {
    for l in ["Edition", "Version", "OS build", "Kernel", "Architecture", "Installed on", "Registered owner", "Up time", "Firmware", "Firmware version", "Secure Boot", "Computer name", "Domain / workgroup", "User", "Time zone", "System root", "Desktop", "Manufacturer", "Model", "Motherboard", "BIOS date", "Processor", "Identifier", "Rated speed", "Maximum speed", "Physical cores", "Logical processors", "Installed memory", "Memory speed"] {
        assert_eq!(info_label(Lang::En, "Device", l), l);
        assert!(marked(info_label(Lang::Marked, "Device", l)), "{l}");
        assert_eq!(info_label(Lang::Marked, keys::GPUS, l), l, "the name of an adapter");
    }
    let value = |label, v| info_value(Lang::De, "Operating system", label, v);
    assert_eq!([value("Secure Boot", "On"), value("Secure Boot", "Off"), value("Secure Boot", "Unsupported"), value("Firmware", "UEFI"), value("Edition", "On")], ["Ein", "Aus", "Nicht unterst\u{fc}tzt", "UEFI", "On"]);
    let gpu = |lang, v| info_value(lang, keys::GPUS, "Made Up GPU", v);
    for v in ["8.0 GB, driver 32.0.1", "driver amdgpu", "10 GPU cores", "1536 MB, 8 GPU cores", ""] {
        assert_eq!(gpu(Lang::En, v), v);
    }
    assert_eq!([gpu(Lang::De, "8.0 GB, driver 32.0.1"), gpu(Lang::De, "10 GPU cores")], ["8.0 GB, Treiber 32.0.1", "10 GPU-Kerne"]);
}

fn service(name: &str, state: &'static str, control: Control) -> Service {
    Service { name: name.into(), state, control, ..Default::default() }
}

/// Every reason the rules of a service and of a startup entry give has a text, whose English is the reason.
#[test]
fn reasons_have_words() {
    let known = |why: &'static str| {
        assert_eq!(reason(Lang::En, why), why);
        assert!(marked(reason(Lang::Marked, why)), "{why}");
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut controls = vec![Control::Scm { accepted: 0 }, Control::Scm { accepted: control::ACCEPT_STOP }];
    for (a, b) in [(false, false), (false, true), (true, false), (true, true)] {
        controls.push(Control::Systemd { unit: "made.service".into(), user: a, can_start: a, can_stop: b });
        controls.push(Control::Systemd { unit: "made.service".into(), user: a, can_start: b, can_stop: a });
        controls.push(Control::Launchd { label: "made".into(), daemon: a, keep_alive: b });
    }
    for control in controls {
        for state in WORDS {
            for start in ["Automatic", "Disabled", "Masked"] {
                let svc = Service { start: start.into(), ..service("made", state, control.clone()) };
                for action in Action::ALL {
                    for privileged in [false, true] {
                        if let Offer::Greyed(why) = control::offer(&svc, action, privileged) {
                            seen.insert(why);
                        }
                    }
                }
            }
        }
    }
    let free = service("made", "Running", Control::Scm { accepted: control::ACCEPT_STOP });
    for offer in [control::toolbar_offer(None, Action::Stop, true, false), control::toolbar_offer(Some(&free), Action::Stop, true, true)] {
        let Offer::Greyed(why) = offer else { panic!("{offer:?}") };
        seen.insert(why);
    }
    for switch in [Switch::None, Switch::Approved { machine: true, sub: "Run", name: "made".into() }, Switch::Desktop { path: "/made".into(), user: false }, Switch::Launchd { label: "made".into(), system: true }] {
        seen.extend(toggle::unavailable(&StartupApp { switch, ..Default::default() }, false));
    }
    // What two readers give as a fixed reason.
    seen.extend(["No job file: TMOP does not know which launchd domain it is in", "systemd user units are switched with systemctl, not by TMOP"]);
    assert_eq!(seen.len(), 24, "{seen:#?}");
    seen.into_iter().for_each(known);
}

#[test]
fn confirmations_name_the_service_and_its_dependents() {
    let ask = |action, svc: &Service, deps: &[&str], os| {
        let (title, body, button) = confirm_text(Lang::En, action, svc, &deps.iter().map(|d| d.to_string()).collect::<Vec<_>>(), os);
        (crate::i18n::joined(title), body, button)
    };
    let s = Service { name: "Spooler".into(), display: "Print Spooler".into(), ..Default::default() };
    let (title, body, button) = ask(Action::Stop, &s, &[], Os::Windows);
    assert_eq!((title.as_str(), button), ("Stop Print Spooler?", "Stop service"));
    assert_eq!(body, "Spooler is stopped. Programs that use it lose it until it is started again.");
    let (_, body, _) = ask(Action::Stop, &s, &["Fax"], Os::Windows);
    assert!(body.ends_with("This running service depends on it and stops first: Fax."), "{body}");
    let (_, body, _) = ask(Action::Restart, &s, &["Fax"], Os::Windows);
    assert_eq!(body, "Spooler is stopped and started again. This running service depends on it and stops first: Fax. It is started again afterwards.");
    let (title, body, button) = ask(Action::Restart, &s, &["Fax", "Other"], Os::Windows);
    assert_eq!((title.as_str(), button), ("Restart Print Spooler?", "Restart service"));
    assert_eq!(body, "Spooler is stopped and started again. These running services depend on it and stop first: Fax, Other. They are started again afterwards.");
    let cron = Service { name: "cron".into(), display: "Regular background program processing daemon".into(), ..Default::default() };
    let (title, body, _) = ask(Action::Stop, &cron, &[], Os::Linux);
    assert_eq!(title, "Stop cron?");
    assert!(body.ends_with("systemd also stops the units that require this one."));
    assert!(ask(Action::Stop, &cron, &[], Os::MacOs).1.contains("SIGTERM"));
    assert!(ask(Action::Restart, &cron, &[], Os::MacOs).1.ends_with("kills the running process and starts it again."));
    // The name is the part that is set apart, as in the other dialogs.
    let (title, ..) = confirm_text(Lang::De, Action::Stop, &s, &[], Os::Windows);
    assert_eq!(crate::i18n::with_mark(title), ("Print Spooler beenden?".to_string(), "Print Spooler".to_string()));
}

#[test]
fn notes_say_what_the_list_read_after_shows() {
    let a = service("A", "Running", Control::None);
    let list = [a.clone()];
    let note = |svc: &Service, action, note: Option<&str>, list: &[Service]| ServiceNote::of(svc.clone(), action, Done { note: note.map(String::from) }, list).text(Lang::En);
    assert_eq!(note(&a, Action::Start, None, &list), "A now reads as running");
    assert_eq!(note(&service("B", "", Control::None), Action::Stop, None, &list), "B is no longer listed");
    assert_eq!(note(&a, Action::Stop, Some("A is still stopping after 31 s"), &list), "Stop: A is still stopping after 31 s; A now reads as running");
    // A system and a user unit of the same name are two rows: the note after an action on one reads that one, and the
    // confirmation says which.
    let unit = |user: bool, state| service("dbus", state, Control::Systemd { unit: "dbus.service".into(), user, can_start: true, can_stop: true });
    let list = [unit(false, "Running"), unit(true, "Stopped")];
    assert_eq!(note(&unit(true, "Running"), Action::Stop, None, &list), "dbus (user) now reads as stopped");
    assert_eq!(note(&unit(false, "Stopped"), Action::Start, None, &list), "dbus now reads as running");
    assert_eq!(note(&unit(true, "Running"), Action::Stop, None, &list[..1]), "dbus (user) is no longer listed");
    let title = |user| crate::i18n::joined(confirm_text(Lang::En, Action::Stop, &unit(user, "Running"), &[], Os::Linux).0);
    assert_eq!([title(true), title(false)], ["Stop dbus (user)?", "Stop dbus?"]);
}

#[test]
fn what_runs_and_what_failed() {
    let s = service("A", "Running", Control::None);
    assert_eq!(Action::ALL.map(|a| acting(Lang::En, a, &s)), ["Starting A\u{2026}", "Stopping A\u{2026}", "Restarting A\u{2026}"]);
    assert_eq!(Action::ALL.map(|a| crate::i18n::joined(action_failed(Lang::En, Some(&(s.clone(), a))))), ["Could not start A", "Could not stop A", "Could not restart A"]);
    assert_eq!(crate::i18n::joined(action_failed(Lang::En, None)), "The service action failed");
    let entry = |enabled| StartupApp { name: "A".into(), enabled, ..Default::default() };
    assert_eq!([entry(true), entry(false)].map(|e| crate::i18n::joined(switch_failed(Lang::En, Some(&e)))), ["Could not disable A", "Could not enable A"]);
}

#[test]
fn startup_notes_say_what_the_list_read_after_the_change_shows() {
    let entry = |name: &str, enabled, switch| StartupApp { name: name.into(), enabled, switch, location: "L".into(), ..Default::default() };
    let before = entry("A", true, Switch::Approved { machine: false, sub: "Run", name: "A".into() });
    let off = StartupApp { enabled: false, ..before.clone() };
    let note = |before: &StartupApp, list: &[StartupApp], os| StartupNote::of(before, list).text(Lang::En, os);
    assert_eq!(note(&before, std::slice::from_ref(&off), Os::Windows), "A disabled, from the next sign-in");
    assert_eq!(note(&off, std::slice::from_ref(&before), Os::Linux), "A enabled, from the next sign-in");
    assert_eq!(note(&before, std::slice::from_ref(&off), Os::MacOs), "A disabled, from the next login");
    assert_eq!(note(&off, std::slice::from_ref(&before), Os::MacOs), "A enabled, from the next login");
    assert_eq!(note(&before, std::slice::from_ref(&before), Os::Windows), "A still reads as enabled");
    assert_eq!(note(&off, std::slice::from_ref(&off), Os::Windows), "A still reads as disabled");
    assert_eq!(note(&before, &[], Os::Windows), "A is no longer listed");
    // An all-users autostart entry turned off shows up as the user's copy.
    let sys = entry("B", true, Switch::Desktop { path: "/etc/xdg/autostart/b.desktop".into(), user: false });
    let copy = entry("B", false, Switch::Desktop { path: "/home/u/.config/autostart/b.desktop".into(), user: true });
    assert!(note(&sys, &[copy], Os::Linux).starts_with("B disabled"));
}

/// The words that depend on the system, in English and with a text in each.
#[test]
fn words_of_each_system() {
    let of = |os| (source(Lang::En, Kind::Drivers, os), source(Lang::En, Kind::Services, os), of_all(Lang::En, Kind::Drivers, os, 2), select_driver(Lang::En, os));
    assert_eq!(of(Os::Windows), ("kernel drivers from the Service Control Manager", "Service Control Manager", "of 2 drivers".into(), "Select a driver to see its file."));
    assert_eq!(of(Os::Linux), ("loaded kernel modules from /proc/modules", "systemd", "of 2 modules".into(), "Select a module to see its file."));
    assert_eq!(of(Os::MacOs), ("loaded kernel extensions from kmutil", "launchd", "of 2 extensions".into(), "Select an extension to see its file."));
    assert_eq!(of_all(Lang::En, Kind::Services, Os::Linux, 3), "of 3 services");
    assert_eq!(reading(Lang::En, Kind::Drivers, Os::Windows), reading(Lang::En, Kind::Services, Os::Windows));
    for os in [Os::Windows, Os::Linux, Os::MacOs] {
        assert!(marked(startup_disabled(Lang::Marked, os)) && marked(reading(Lang::Marked, Kind::Services, os)));
        // What a tile counts by is the English beginning of the locations.
        for (prefix, title, about) in startup_groups(Lang::De, os) {
            assert!(LOCATIONS.iter().any(|l| l.starts_with(prefix)), "{prefix}");
            assert!(!title.is_empty() && !about.is_empty());
        }
    }
}

/// The description TMOP makes for a unit is said in the language; one that comes with a service or a module stays.
#[test]
fn unit_descriptions() {
    let unit = |text: &str| Service { description: text.into(), ..service("cron", "Running", Control::Systemd { unit: "cron.service".into(), user: false, can_start: true, can_stop: true }) };
    let both = "Unit file: /lib/systemd/system/cron.service. Documentation: man:cron(8), https://example.org/cron.";
    for text in [both, "Unit file: /lib/a.service.", "Documentation: man:cron(8).", "", "Something else."] {
        assert_eq!(unit_text(Lang::En, &unit(text)), text);
    }
    assert_eq!(unit_text(Lang::De, &unit(both)), "Unit-Datei: /lib/systemd/system/cron.service. Dokumentation: man:cron(8), https://example.org/cron.");
    let module = Service { description: "Unit file: x.".into(), ..Default::default() };
    assert_eq!(unit_text(Lang::De, &module), "Unit file: x.");
}

/// In English the toolbars go beside the title from the widths they always did.
#[test]
fn toolbar_widths() {
    let ctx = egui::Context::default();
    theme::DARK.apply(&ctx);
    theme::install_fonts(&ctx, None);
    ctx.run_ui(egui::RawInput::default(), |root| {
        let en = Lang::En;
        let refresh = tr!(en, refresh);
        let services = [refresh, tr!(en, svc_start), tr!(en, svc_stop), tr!(en, svc_restart)];
        let pages: [(&str, f32, &[&str], f32); 6] = [
            ("info", INFO_FRAME, &[refresh, tr!(en, info_copy_report)], 230.0),
            ("history", HISTORY_FRAME, &[tr!(en, reset)], 290.0),
            ("startup", STARTUP_FRAME, &[refresh, tr!(en, startup_switch)], 450.0),
            ("users", USERS_FRAME, &[refresh], 110.0),
            ("services", SERVICES_FRAME, &services, 530.0),
            ("drivers", DRIVERS_FRAME, &[refresh], 360.0),
        ];
        let off: Vec<String> = pages.iter().map(|(name, frame, texts, was)| (name, toolbar_width(root.painter(), *frame, texts) - was)).filter(|(_, d)| d.abs() > 1.0).map(|(name, d)| format!("{name}: {d:+.1}")).collect();
        assert!(off.is_empty(), "{off:?}");
    }).drop_without_applying_deltas();
}
