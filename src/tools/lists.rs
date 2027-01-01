//! The lists of TMOP's pages for an assistant (#395): processes, services, drivers, startup apps, installed apps,
//! connections, and the power settings. Pure: what the readers gave is passed in.
//!
//! - **Rule 290, a list says how it stands.** One that could not be read is "not readable" with the reason and never
//!   empty; `total` counts what the arguments chose, before the cut (rule 112). In a program of several processes a
//!   sum with an unread part is "at least".
//! - **Rule 291, what is in no list at any level:** command lines (a startup entry has only its name, maker and place),
//!   window titles, accounts, and network addresses. Of the other end of a connection there is its port and where
//!   it is: on this computer, in the local network or in the internet.
//! - **Rule 292, a search sees only what is shown.** `name_contains` is compared with the names as the level shows
//!   them, so it cannot be used to find out a replaced or withheld one. At `numbers` it is a tool error.

use super::findings::reason;
use super::{count, cut_note, fit, limit, ToolError, LIST_BYTES};
use crate::pro::apps::App;
use crate::pro::connections::{Conn, Proto, Scope};
use crate::pro::drivers::{starts_at_boot, Service};
use crate::pro::inventory::StartupApp;
use crate::pro::power::{PolicyValue, PowerInfo};
use crate::process::{ProcessRow, Status as Running};
use crate::snapshot::{output, Figure, Gate, Privacy, Text};
use serde_json::{Map, Value};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

pub const DEFAULT_ROWS: usize = 25;
pub const MAX_ROWS: usize = 200;
/// What the processes can be sorted by, the default first.
pub const SORTS: [&str; 6] = ["cpu", "memory", "io", "gpu", "threads", "handles"];
/// Which services or drivers are listed, the default first. The last is for drivers: TMOP does not read who made a service.
pub const WHICH: [&str; 4] = ["all", "running", "automatic_but_not_running", "not_from_the_system_maker"];

const NO_SEARCH: &str = "At the privacy level numbers there are no names, so name_contains cannot be used";
const CUT: &str = "showing the first {} of {} rows; use name_contains or a higher limit for others";
const TOO_LARGE: &str = "the first of {} rows alone is larger than this server sends in one list, so none is shown";

/// Declares the result of a tool that gives one list.
macro_rules! listing {
    ($(#[$doc:meta])* $name:ident, $field:ident: $row:ty) => {
        output! {
            $(#[$doc])*
            pub struct $name {
                pub privacy: Privacy,
                pub read_at_utc: Text,
                /// "read" or "not readable".
                pub state: Text,
                pub reason: Option<Figure<Text>>,
                /// What the arguments chose, before the cut.
                pub total: Figure<u64>,
                pub shown: u64,
                pub cut: bool,
                pub note: Option<Text>,
                pub $field: Figure<Vec<$row>>,
            }
        }

        impl $name {
            fn of(all: Result<Vec<$row>, String>, rows: usize, now: i64, g: &Gate) -> Self {
                let (privacy, read_at_utc) = (g.privacy, Text::utc(now));
                match all {
                    Err(why) => $name { privacy, read_at_utc, state: Text::fixed("not readable"), reason: Some(reason(&why, g)), total: Figure::not_readable(), shown: 0, cut: false, note: None, $field: Figure::not_readable() },
                    Ok(all) => {
                        let total = count(all.len());
                        let list = fit(all, rows, LIST_BYTES);
                        let shown = count(list.len());
                        $name { privacy, read_at_utc, state: Text::fixed("read"), reason: None, total: Figure::known(total), shown, cut: shown < total, note: cut_note(shown, total, CUT, TOO_LARGE), $field: Figure::known(list) }
                    }
                }
            }
        }
    };
}

listing!(
    /// The result of `list_processes`.
    Processes, processes: Program
);
listing!(
    /// The result of `list_services`.
    Services, services: OneService
);
listing!(
    /// The result of `list_drivers`.
    Drivers, drivers: Driver
);
listing!(
    /// The result of `list_startup_apps`.
    StartupApps, startup_apps: Startup
);
listing!(
    /// The result of `list_installed_apps`.
    InstalledApps, installed_apps: Installed
);
listing!(
    /// The result of `list_connections`.
    Connections, connections: Connection
);

output! {
    /// A program with its processes together, or one process.
    pub struct Program {
        pub name: Figure<Text>,
        /// The program's file, at `paths` only.
        pub path: Figure<Text>,
        pub processes: u64,
        /// Of one process; `null` for several together.
        pub pid: Option<u32>,
        pub cpu_pct: Figure<f32>,
        pub memory_bytes: Figure<u64>,
        /// Reads and writes, not only of disks.
        pub io_bytes_per_s: Figure<u64>,
        pub gpu_pct: Figure<f32>,
        pub threads: Figure<u64>,
        pub handles: Figure<u64>,
        pub not_responding: u64,
        pub suspended: u64,
    }

    pub struct OneService {
        pub name: Figure<Text>,
        pub display_name: Figure<Text>,
        pub state: Text,
        /// How it is started; not readable when its configuration was not.
        pub start: Figure<Text>,
        /// Its process, while it has one.
        pub pid: Option<u32>,
    }

    pub struct Driver {
        pub name: Figure<Text>,
        pub display_name: Figure<Text>,
        pub state: Text,
        pub start: Figure<Text>,
        pub maker: Figure<Text>,
        pub version: Figure<Text>,
    }

    pub struct Startup {
        pub name: Figure<Text>,
        pub publisher: Figure<Text>,
        pub enabled: bool,
        /// "Registry: current user", "Startup folder: all users".
        pub place: Figure<Text>,
    }

    pub struct Installed {
        pub name: Figure<Text>,
        pub version: Figure<Text>,
        pub publisher: Figure<Text>,
        /// As the installer wrote it: "2025-12-24".
        pub installed_on: Figure<Text>,
        pub size_bytes: Figure<u64>,
    }

    /// Connections of one process that are alike.
    pub struct Connection {
        pub process: Figure<Text>,
        pub pid: u32,
        pub protocol: Text,
        pub state: Text,
        /// Where the other end is: "internet", "local network", "this computer", "several computers" or "none yet".
        pub other_end: Text,
        /// The port at the other end, or the own one of a program that waits for others.
        pub port: u32,
        pub count: u64,
    }

    /// The result of `get_power_settings`.
    pub struct Power {
        pub privacy: Privacy,
        pub read_at_utc: Text,
        pub state: Text,
        pub reason: Option<Figure<Text>>,
        /// The active power plan.
        pub plan: Figure<Text>,
        /// "mains" or "battery".
        pub source: Figure<Text>,
        pub settings: Figure<Vec<PowerSetting>>,
        /// `null` when there is no battery, or none that the system names.
        pub battery: Option<Battery>,
    }

    pub struct PowerSetting {
        pub setting: Text,
        /// On mains, or the one value of a system that has no other on battery.
        pub value: Figure<Text>,
        /// `null` on a system with one value.
        pub on_battery: Option<Figure<Text>>,
    }

    pub struct Battery {
        pub charge_pct: Figure<u32>,
        pub charging: bool,
        /// Full charge against the design.
        pub health_pct: Figure<u32>,
        pub cycles: Figure<u32>,
    }
}

/// What the arguments ask of a list.
pub struct Ask {
    rows: usize,
    search: Option<String>,
    sort_by: &'static str,
    each: bool,
    which: &'static str,
}

impl Ask {
    pub fn from_args(args: &Map<String, Value>, g: &Gate) -> Result<Ask, ToolError> {
        let search = args.get("name_contains").and_then(Value::as_str).map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
        if search.is_some() && g.privacy == Privacy::Numbers {
            return Err(ToolError::new(NO_SEARCH));
        }
        let each = args.get("each").and_then(Value::as_bool).unwrap_or(false);
        Ok(Ask { rows: limit(args, DEFAULT_ROWS, MAX_ROWS), search, sort_by: word(args, "sort_by", &SORTS), each, which: word(args, "which", &WHICH) })
    }

    /// Whether one of the names, as they are shown, has what is searched for (rule 292).
    fn finds(&self, names: &[&Figure<Text>]) -> bool {
        let Some(search) = &self.search else { return true };
        names.iter().filter_map(|n| n.value.as_ref()).any(|n| n.as_str().to_lowercase().contains(search.as_str()))
    }
}

/// A text the system gave; an empty one is no answer.
fn name(text: &str, g: &Gate) -> Figure<Text> {
    if text.trim().is_empty() { Figure::not_readable() } else { g.value(text) }
}

/// The word of `args` that is one of `all`; the first one without it.
fn word(args: &Map<String, Value>, name: &str, all: &[&'static str]) -> &'static str {
    let asked = args.get(name).and_then(Value::as_str);
    all.iter().find(|w| Some(**w) == asked).unwrap_or(&all[0])
}

// ---------------------------------------------------------------------------------------------
// Processes.

/// The sum of `parts`; "at least" when one has no reading, not readable when none has.
fn sum(parts: impl Iterator<Item = Option<f64>>) -> (Option<f64>, bool) {
    let (mut total, mut missing) = (None, false);
    for p in parts {
        match p.filter(|p| p.is_finite()) {
            Some(p) => total = Some(total.unwrap_or(0.0) + p),
            None => missing = true,
        }
    }
    (total, missing)
}

fn figure<T: crate::metrics::reading::Value>((total, missing): (Option<f64>, bool), to: impl Fn(f64) -> T) -> Figure<T> {
    let f = Figure::measured(total.map(to));
    if missing { f.at_least() } else { f }
}

/// One decimal, as the page shows it.
fn tenth(v: f64) -> f32 {
    ((v * 10.0).round() / 10.0) as f32
}

fn program(rows: &[&ProcessRow], g: &Gate) -> Program {
    let add = |of: &dyn Fn(&ProcessRow) -> Option<f64>| sum(rows.iter().map(|p| of(p)));
    let whole = |v: f64| v.round() as u64;
    let first = rows[0];
    let same_file = rows.iter().all(|p| p.path == first.path);
    Program {
        name: name(&first.name, g),
        path: if same_file { g.path(first.path.as_deref()) } else { Figure::not_readable() },
        processes: count(rows.len()),
        pid: (rows.len() == 1).then_some(first.pid),
        cpu_pct: figure(add(&|p| p.cpu().value().map(f64::from)), tenth),
        memory_bytes: figure(add(&|p| p.memory().value().map(|v| v as f64)), whole),
        io_bytes_per_s: figure(add(&|p| p.io_bps), whole),
        gpu_pct: figure(add(&|p| p.gpu().value().map(f64::from)), tenth),
        threads: figure(add(&|p| p.threads.map(f64::from)), whole),
        handles: figure(add(&|p| p.handles.map(f64::from)), whole),
        not_responding: count(rows.iter().filter(|p| p.status == Running::NotResponding).count()),
        suspended: count(rows.iter().filter(|p| p.status == Running::Suspended).count()),
    }
}

fn amount(p: &Program, by: &str) -> f64 {
    let whole = |f: &Figure<u64>| f.value.map(|v| v as f64);
    let v = match by {
        "memory" => whole(&p.memory_bytes),
        "io" => whole(&p.io_bytes_per_s),
        "gpu" => p.gpu_pct.value.map(f64::from),
        "threads" => whole(&p.threads),
        "handles" => whole(&p.handles),
        _ => p.cpu_pct.value.map(f64::from),
    };
    v.unwrap_or(-1.0)
}

/// The processes, those of one name together unless the arguments say `each`.
pub fn processes(rows: &[ProcessRow], ask: &Ask, now: i64, g: &Gate) -> Processes {
    let mut groups: BTreeMap<(String, u32), Vec<&ProcessRow>> = BTreeMap::new();
    for p in rows {
        groups.entry((p.name.to_lowercase(), if ask.each { p.pid } else { 0 })).or_default().push(p);
    }
    let mut all: Vec<Program> = groups.values().map(|rows| program(rows, g)).filter(|p| ask.finds(&[&p.name])).collect();
    all.sort_by(|a, b| amount(b, ask.sort_by).total_cmp(&amount(a, ask.sort_by)));
    let all = if rows.is_empty() { Err("the processes could not be read".into()) } else { Ok(all) };
    Processes::of(all, ask.rows, now, g)
}

// ---------------------------------------------------------------------------------------------
// Services and drivers.

/// The ways of starting that TMOP's readers name.
const STARTS: [&str; 14] = ["Boot", "System", "Automatic", "Manual", "Disabled", "Enabled", "Static", "Masked", "Indirect", "Generated", "At load", "On demand", "In use", "Unused"];

/// How `s` is started; what the system did not say is not readable.
fn start(s: &Service, g: &Gate) -> Figure<Text> {
    match STARTS.iter().find(|w| **w == s.start) {
        Some(w) => Figure::known(Text::fixed(w)),
        None if s.start == "Unknown" => Figure::not_readable(),
        None => name(&s.start, g),
    }
}

/// Those the arguments chose.
fn chosen<T>(all: Result<Vec<Service>, String>, ask: &Ask, row: impl Fn(&Service) -> T, found: impl Fn(&T) -> bool) -> Result<Vec<T>, String> {
    let wanted = |s: &&Service| match ask.which {
        "running" => s.running,
        "automatic_but_not_running" => !s.running && starts_at_boot(&s.start),
        "not_from_the_system_maker" => s.third_party,
        _ => true,
    };
    Ok(all?.iter().filter(wanted).map(row).filter(found).collect())
}

pub fn services(all: Result<Vec<Service>, String>, ask: &Ask, now: i64, g: &Gate) -> Services {
    let row = |s: &Service| OneService { name: name(&s.name, g), display_name: name(&s.display, g), state: Text::fixed(s.state), start: start(s, g), pid: Some(s.pid).filter(|p| *p != 0) };
    Services::of(chosen(all, ask, row, |s| ask.finds(&[&s.name, &s.display_name])), ask.rows, now, g)
}

pub fn drivers(all: Result<Vec<Service>, String>, ask: &Ask, now: i64, g: &Gate) -> Drivers {
    let row = |s: &Service| Driver { name: name(&s.name, g), display_name: name(&s.display, g), state: Text::fixed(s.state), start: start(s, g), maker: name(&s.company, g), version: name(&s.version, g) };
    Drivers::of(chosen(all, ask, row, |s| ask.finds(&[&s.name, &s.display_name, &s.maker])), ask.rows, now, g)
}

// ---------------------------------------------------------------------------------------------
// Startup apps and installed apps.

pub fn startup(all: Result<Vec<StartupApp>, String>, ask: &Ask, now: i64, g: &Gate) -> StartupApps {
    let all = all.map(|all| {
        let rows = all.iter().map(|a| Startup { name: name(&a.name, g), publisher: name(&a.publisher, g), enabled: a.enabled, place: name(&a.location, g) });
        rows.filter(|a| ask.finds(&[&a.name, &a.publisher])).collect()
    });
    StartupApps::of(all, ask.rows, now, g)
}

/// Whether `s` is a date as "2025-12-24".
fn is_date(s: &str) -> bool {
    s.len() == 10 && s.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
}

/// The installed apps, the newest first; those without a date come last, by name.
pub fn installed(all: Result<Vec<App>, String>, ask: &Ask, now: i64, g: &Gate) -> InstalledApps {
    let all = all.map(|mut all| {
        let date = |a: &App| is_date(&a.install_date).then(|| a.install_date.clone());
        all.sort_by_key(|a| (Reverse(date(a)), a.name.to_lowercase()));
        let rows = all.iter().map(|a| Installed {
            name: name(&a.name, g),
            version: name(&a.version, g),
            publisher: name(&a.publisher, g),
            installed_on: date(a).map_or_else(Figure::not_readable, |d| g.name(&d)),
            size_bytes: Figure::measured(a.size),
        });
        rows.filter(|a| ask.finds(&[&a.name, &a.publisher])).collect()
    });
    InstalledApps::of(all, ask.rows, now, g)
}

// ---------------------------------------------------------------------------------------------
// Connections.

fn other_end(s: Scope) -> &'static str {
    match s {
        Scope::Internet => "internet",
        Scope::Lan | Scope::LinkLocal => "local network",
        Scope::Loopback => "this computer",
        Scope::Multicast => "several computers",
        Scope::Local => "none yet",
    }
}

/// The connections, like ones of a process as one row, the most first. `names`: the processes.
pub fn connections(all: Result<Vec<Conn>, String>, names: &[ProcessRow], ask: &Ask, now: i64, g: &Gate) -> Connections {
    let names: HashMap<u32, &str> = names.iter().map(|p| (p.pid, p.name.as_str())).collect();
    let all = all.map(|all| {
        let mut alike: BTreeMap<(u32, &str, &str, &str, u16), u64> = BTreeMap::new();
        for c in &all {
            let end = other_end(c.scope());
            let port = if c.remote.is_none_or(|r| r.is_unspecified()) { c.local_port } else { c.remote_port };
            *alike.entry((c.pid, if c.proto == Proto::Tcp { "TCP" } else { "UDP" }, c.state_name(), end, port)).or_default() += 1;
        }
        let mut rows: Vec<Connection> = alike
            .into_iter()
            .map(|((pid, protocol, state, end, port), count)| Connection {
                process: names.get(&pid).map_or_else(Figure::not_readable, |n| g.value(n)),
                pid,
                protocol: fixed(protocol, &["TCP", "UDP"]),
                state: fixed(state, &["Open", "Closed", "Listening", "SYN sent", "SYN received", "Established", "FIN wait 1", "FIN wait 2", "Close wait", "Closing", "Last ACK", "Time wait", "Delete TCB"]),
                other_end: fixed(end, &["internet", "local network", "this computer", "several computers", "none yet"]),
                port: port.into(),
                count,
            })
            .filter(|c| ask.finds(&[&c.process]))
            .collect();
        rows.sort_by_key(|c| (Reverse(c.count), c.pid));
        rows
    });
    Connections::of(all, ask.rows, now, g)
}

/// `word` as TMOP's own text, when it is one of `all`.
fn fixed(word: &str, all: &[&'static str]) -> Text {
    Text::fixed(all.iter().find(|w| **w == word).unwrap_or(&"other"))
}

// ---------------------------------------------------------------------------------------------
// Power.

/// A value of the power plan. A number with its unit is a measurement, also at `numbers`; anything else the
/// system gives is a name.
fn setting(v: &PolicyValue, g: &Gate) -> Option<Figure<Text>> {
    Some(match v {
        PolicyValue::Empty => return None,
        PolicyValue::Missing => Figure::not_readable(),
        PolicyValue::Word(w) => Figure::known(Text::fixed(w.name())),
        PolicyValue::Preference(n) => Figure::known(Text::filled("{} % (0 is performance, 100 is saving power)", &[u64::from(*n)])),
        PolicyValue::Figure(text) => {
            let digits = text.bytes().take_while(u8::is_ascii_digit).count();
            let (n, unit) = text.split_at(digits);
            let template = [("%", "{} %"), ("h", "{} hours"), ("min", "{} minutes"), ("MHz", "{} MHz")].into_iter().find(|(u, _)| *u == unit.trim());
            match (n.parse(), template) {
                (Ok(n), Some((_, t))) => Figure::known(Text::filled(t, &[n])),
                _ => g.value(text),
            }
        }
    })
}

pub fn power(info: Result<PowerInfo, String>, now: i64, g: &Gate) -> Power {
    let (privacy, read_at_utc) = (g.privacy, Text::utc(now));
    let info = match info {
        Ok(info) => info,
        Err(why) => return Power { privacy, read_at_utc, state: Text::fixed("not readable"), reason: Some(reason(&why, g)), plan: Figure::not_readable(), source: Figure::not_readable(), settings: Figure::not_readable(), battery: None },
    };
    let settings: Vec<PowerSetting> = info.policy.iter().map(|r| PowerSetting { setting: Text::fixed(r.setting.name()), value: setting(&r.ac, g).unwrap_or_else(Figure::not_readable), on_battery: setting(&r.dc, g) }).collect();
    Power {
        privacy,
        read_at_utc,
        state: Text::fixed("read"),
        reason: None,
        plan: name(&info.scheme_name, g),
        source: info.ac_online.map_or_else(Figure::not_readable, |ac| Figure::known(Text::fixed(if ac { "mains" } else { "battery" }))),
        settings: if settings.is_empty() { Figure::not_readable() } else { Figure::known(settings) },
        battery: info.battery.map(|b| Battery { charge_pct: Figure::measured(b.charge().value()), charging: b.charging, health_pct: Figure::measured(b.health()), cycles: Figure::measured(b.cycles) }),
    }
}

#[cfg(test)]
#[path = "lists_tests.rs"]
mod tests;
