//! A case: made-up readings, and what a good answer has to name (rule 179).
//!
//! A file holds what the system would have said (events, devices, health logs, files of a scan), not the
//! request. It goes through TMOP's own decoders, rules and privacy gate, so a case cannot hold anything
//! that TMOP could not have made. What a file leaves out was read, and nothing was found in it.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use tmop::assistant::provider::Endpoint;
use tmop::assistant::request::{self, Limits, NoRequest, Prepared, SentCandidate, SentFinding};
use tmop::findings::{cpulimit, devices, drives, eventlog, SourceReport};
use tmop::mcp::Cancel;
use tmop::pro::candidates::saved::{self, Compared, LastScan, Saved, Scan};
use tmop::pro::candidates::{Candidate, Group, GroupKind, GroupState, Level};
use tmop::snapshot::{Gate, Identity, Privacy, Text};
use tmop::tools::cleanup::{self, Cleanup};
use tmop::tools::findings::{self, Findings};
use tmop::tools::presence::{Disk, Look};

/// The time at which every case takes place.
const NOW: i64 = 1_798_000_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    /// What the case is about, for a person.
    about: String,
    #[serde(default)]
    privacy: Option<String>,
    cleanup: Option<ScanIn>,
    diagnose: Option<SourcesIn>,
    expect: Expect,
}

/// What a good answer names. It never reaches the model.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    /// TMOP asks nothing, because there is nothing to ask about.
    #[serde(default)]
    pub no_request: bool,
    /// Not everything fits into the request.
    #[serde(default)]
    pub trimmed: bool,
    /// The ids an answer has to name, each with its rule (a finding) or its level (a candidate), so that a
    /// case whose ids moved is noticed.
    #[serde(default)]
    pub key: BTreeMap<String, String>,
    /// For a clean-up: the level of every candidate, as `"c1"` or `"c2..c9"`.
    #[serde(default)]
    pub levels: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScanIn {
    #[serde(default)]
    folders_not_read: u64,
    /// `false`: the duplicates were not compared.
    #[serde(default = "yes")]
    compared: bool,
    /// Categories that could not be worked out, with the reason.
    #[serde(default)]
    not_read: BTreeMap<String, String>,
    /// What was not looked at in a category.
    #[serde(default)]
    notes: BTreeMap<String, String>,
    #[serde(default)]
    items: Vec<ItemIn>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemIn {
    category: GroupKind,
    level: Level,
    /// `{n}` is the number of the copy.
    name: String,
    mb: u64,
    days: i64,
    reason: String,
    #[serde(default)]
    warned: bool,
    #[serde(default = "one")]
    copies: u64,
    /// The name is made this long with a letter in front, for a very long one.
    #[serde(default)]
    pad_to: usize,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct SourcesIn {
    system: LogIn,
    application: LogIn,
    devices: DevicesIn,
    drives: DrivesIn,
    cpu: CpuIn,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct LogIn {
    /// The Windows error the read ended with.
    error: Option<u32>,
    /// It stopped at its limit of records.
    capped: bool,
    events: Vec<EventIn>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventIn {
    provider: String,
    id: u32,
    level: u8,
    /// How long before the read it was; each copy is `every` minutes older.
    minutes_ago: i64,
    #[serde(default = "one")]
    copies: u64,
    #[serde(default)]
    every: i64,
    /// `{n}` in a value is the number of the copy.
    #[serde(default)]
    data: BTreeMap<String, String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct DevicesIn {
    error: Option<u32>,
    list: Vec<DeviceIn>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceIn {
    name: String,
    class: String,
    problem: u32,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct DrivesIn {
    error: Option<u32>,
    list: Vec<DriveIn>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DriveIn {
    model: String,
    /// The Windows error in place of the health log.
    error: Option<u32>,
    #[serde(default)]
    sata: bool,
    #[serde(default)]
    warning: u8,
    #[serde(default = "full")]
    spare: u8,
    #[serde(default)]
    used: u8,
    #[serde(default)]
    media_errors: u32,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct CpuIn {
    not_watched: bool,
    held: Option<HeldIn>,
}

/// The CPU was busy and below its base clock.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeldIn {
    minutes: u32,
    minutes_ago: u32,
    /// All in per cent of the base clock.
    clock: f64,
    system_limit: Option<f64>,
    plan_limit: Option<f64>,
    #[serde(default)]
    on_battery: bool,
}

fn yes() -> bool {
    true
}

fn one() -> u64 {
    1
}

fn full() -> u8 {
    100
}

/// What TMOP would hand to the request.
pub enum Input {
    Cleanup(Box<Cleanup>),
    Diagnose(Box<Findings>),
}

pub struct Case {
    pub name: String,
    pub about: String,
    pub input: Input,
    pub expect: Expect,
}

/// A request, with what the check of its answer needs.
pub enum Asked {
    Cleanup(Prepared<SentCandidate>),
    Diagnose(Prepared<SentFinding>),
}

impl Case {
    /// `name` is only for the report.
    pub fn read(name: &str, text: &str) -> Result<Case, String> {
        let wrong = |e: String| format!("case {name}: {e}");
        let file: File = serde_json::from_str(text).map_err(|e| wrong(e.to_string()))?;
        let privacy = file.privacy.as_deref().map_or(Some(Privacy::Names), Privacy::from_word).ok_or_else(|| wrong("unknown privacy level".into()))?;
        // A made-up person: nothing of the PC the measurement runs on is read.
        let id = Identity { user: "madeupuser".into(), profile: under("Users/madeupuser").to_string_lossy().into_owned(), computer: "MADEUP-PC".into(), ignore_case: true, ..Default::default() };
        let gate = Gate { privacy, id: &id };
        let input = match (file.cleanup, file.diagnose) {
            (Some(scan), None) => Input::Cleanup(Box::new(scan.build(&gate).map_err(wrong)?)),
            (None, Some(sources)) => Input::Diagnose(Box::new(sources.build(&gate).map_err(wrong)?)),
            _ => return Err(wrong("it needs either \"cleanup\" or \"diagnose\"".into())),
        };
        Ok(Case { name: name.into(), about: file.about, input, expect: file.expect })
    }

    /// The word for the task in the report.
    pub fn task(&self) -> &'static str {
        match self.input {
            Input::Cleanup(_) => "clean-up",
            Input::Diagnose(_) => "diagnosis",
        }
    }

    /// The request TMOP would send; `None` when there is nothing to ask about and the case says so.
    pub fn ask(&self, cfg: &Endpoint, limits: &Limits) -> Result<Option<Asked>, String> {
        let made = match &self.input {
            Input::Cleanup(c) => request::explain(c, cfg, limits).map(Asked::Cleanup),
            Input::Diagnose(f) => request::diagnose(f, cfg, limits).map(Asked::Diagnose),
        };
        let asked = match made {
            Err(NoRequest::Nothing) if self.expect.no_request => return Ok(None),
            Err(e) => return Err(format!("case {}: {e}", self.name)),
            Ok(_) if self.expect.no_request => return Err(format!("case {}: it expects no request, but there is one", self.name)),
            Ok(a) => a,
        };
        let entries = match &asked {
            Asked::Cleanup(p) => p.trimmed.of,
            Asked::Diagnose(p) => p.trimmed.of,
        };
        let letter = if matches!(asked, Asked::Cleanup(_)) { "c" } else { "f" };
        let exists = |id: &str| id.strip_prefix(letter).and_then(|n| n.parse::<usize>().ok()).is_some_and(|n| (1..=entries).contains(&n));
        match self.expect.key.keys().find(|id| !exists(id)) {
            Some(id) => Err(format!("case {}: the key finding {id} is not in its input", self.name)),
            None => Ok(Some(asked)),
        }
    }
}

/// `name` in the made-up folder all files of the cases are in.
fn under(name: &str) -> PathBuf {
    let root = if cfg!(windows) { "C:\\" } else { "/" };
    // One `/` in a name is a folder on every system.
    PathBuf::from(format!("{root}made-up{}{name}", std::path::MAIN_SEPARATOR))
}

/// Everything is still there.
struct AllThere;

impl Disk for AllThere {
    fn look(&mut self, _: &Path) -> Look {
        Look::There
    }

    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
}

impl ScanIn {
    fn build(self, gate: &Gate) -> Result<Cleanup, String> {
        for word in self.not_read.keys().chain(self.notes.keys()) {
            if !GroupKind::ALL.iter().any(|k| k.id() == word) {
                return Err(format!("unknown category {word}"));
            }
        }
        let scanned = NOW - 2 * 3600;
        let time = |secs: i64| UNIX_EPOCH + Duration::from_secs(secs.unsigned_abs());
        let item = |i: &ItemIn, n: u64| Candidate {
            path: under(&format!("{}{}", "x".repeat(i.pad_to.saturating_sub(i.name.chars().count())), i.name.replace("{n}", &n.to_string()))),
            // Each copy a little smaller, so their order is fixed.
            size: (i.mb << 20) - n,
            is_dir: i.category == GroupKind::Leftovers,
            level: i.level,
            reason: i.reason.clone(),
            files: 1,
            newest: Some(time(scanned - i.days * 86_400)),
            node: None,
            file: None,
            warned: i.warned,
            kept: (i.category == GroupKind::Duplicates).then(|| under("kept").join(&i.name)),
        };
        let groups = GroupKind::ALL.map(|kind| {
            let state = self.not_read.get(kind.id()).map_or(GroupState::Ready, |why| GroupState::NotRead(why.clone()));
            let items: Vec<Candidate> = self.items.iter().filter(|i| i.category == kind).flat_map(|i| (0..i.copies).map(|n| item(i, n))).collect();
            Group { bytes: items.iter().map(|c| c.size).sum(), items, note: self.notes.get(kind.id()).cloned().unwrap_or_default(), ..Group::new(kind, state) }
        });
        let [rest @ .., duplicates] = &groups;
        let compared = self.compared.then(|| Compared::Done(duplicates.clone()));
        let scan = Scan { gen: 1, finished: time(scanned), root: under("").components().collect(), folders_not_read: self.folders_not_read };
        let made = Saved::new(&scan, rest, compared.as_ref());
        // Only what TMOP's own file could hold: the same check as when TMOP reads it.
        let bytes = serde_json::to_vec(&made).map_err(|e| e.to_string())?;
        let last = saved::decode(&bytes).map_err(|_| "TMOP's rules cannot give these candidates")?;
        let ask = cleanup::Ask { levels: Level::ALL.to_vec(), limit: cleanup::MAX_LIMIT };
        cleanup::build(&LastScan::Scan(last), &ask, NOW, gate, |_| Box::new(AllThere), &Cancel::new()).ok_or_else(|| "cancelled".into())
    }
}

/// Text as Windows writes it into the XML of an event.
fn xml(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '\'' => "&apos;".into(),
            '"' => "&quot;".into(),
            c => c.to_string(),
        })
        .collect()
}

impl LogIn {
    fn report(self, channel: eventlog::Channel) -> SourceReport {
        let raw = match self.error {
            Some(code) => Err(eventlog::ReadError { code, after: 0 }),
            None => {
                let mut events: Vec<(i64, String)> = self.events.iter().flat_map(|e| (0..e.copies).map(|n| e.written(channel, n))).collect();
                // The newest first, as the log is read.
                events.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
                Ok(eventlog::Raw { events: events.into_iter().map(|(_, x)| x).collect(), unrendered: 0, capped: self.capped, stopped: None })
            }
        };
        eventlog::report(channel, raw, NOW, eventlog::DAYS)
    }
}

impl EventIn {
    /// The time of the copy and its XML.
    fn written(&self, channel: eventlog::Channel, n: u64) -> (i64, String) {
        let time = NOW - 60 * (self.minutes_ago + n as i64 * self.every);
        let data: String = self.data.iter().map(|(k, v)| format!("<Data Name='{}'>{}</Data>", xml(k), xml(&v.replace("{n}", &n.to_string())))).collect();
        let xml = format!(
            "<Event><System><Provider Name='{}'/><EventID>{}</EventID><Level>{}</Level><TimeCreated SystemTime='{}'/><Channel>{}</Channel></System><EventData>{data}</EventData></Event>",
            xml(&self.provider),
            self.id,
            self.level,
            Text::utc(time).as_str(),
            channel.path()
        );
        (time, xml)
    }
}

impl DevicesIn {
    fn report(self) -> SourceReport {
        let wide = |s: &str| s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let device = |d: DeviceIn| devices::RawDevice { status: devices::DevStatus::Read { status: if d.problem == 0 { 0 } else { devices::DN_HAS_PROBLEM }, problem: d.problem }, friendly: wide(&d.name), description: Vec::new(), class: d.class };
        let fine = DeviceIn { name: "Example Hub".into(), class: "USB".into(), problem: 0 };
        let raw = devices::Raw { devices: self.list.into_iter().chain([fine]).map(device).collect(), ..Default::default() };
        devices::report(self.error.map_or(Ok(raw), Err), NOW)
    }
}

impl DriveIn {
    /// The drive's answers, in the layout Windows documents.
    fn raw(&self, number: u32) -> drives::RawDrive {
        let mut descriptor = vec![0u8; 36];
        descriptor[16..20].copy_from_slice(&36u32.to_le_bytes());
        descriptor[28..32].copy_from_slice(&if self.sata { 11u32 } else { 17 }.to_le_bytes());
        descriptor.extend(self.model.bytes().chain([0]));
        let mut reply: Vec<u8> = [48u32, 48, 3, 2, 2, 0, 40, drives::LOG as u32, 0, 0, 0, 0].into_iter().flat_map(u32::to_le_bytes).collect();
        let mut log = vec![0u8; drives::LOG];
        log[0] = self.warning;
        log[1..3].copy_from_slice(&310u16.to_le_bytes());
        log[3..6].copy_from_slice(&[self.spare, 10, self.used]);
        log[160..164].copy_from_slice(&self.media_errors.to_le_bytes());
        reply.extend(log);
        drives::RawDrive { number, descriptor: Ok(descriptor), health: (!self.sata).then(|| self.error.map_or(Ok(reply), Err)) }
    }
}

impl DrivesIn {
    fn report(self) -> SourceReport {
        let fine = DriveIn { model: "Example NVMe 1TB".into(), error: None, sata: false, warning: 0, spare: 100, used: 3, media_errors: 0 };
        let list = if self.list.is_empty() { vec![fine] } else { self.list };
        let raw: Vec<_> = list.iter().zip(0..).map(|(d, n)| d.raw(n)).collect();
        drives::report(self.error.map_or(Ok(&raw[..]), Err), NOW)
    }
}

impl CpuIn {
    fn report(self) -> SourceReport {
        const STEP: u32 = 5;
        let mut tracker = cpulimit::Tracker::new();
        if self.not_watched {
            return tracker.report(NOW, 0.0);
        }
        let mut at = 0u32;
        let mut push = |secs: u32, busy: f64, clock: f64, held: Option<&HeldIn>| {
            for _ in 0..secs / STEP {
                at += STEP;
                tracker.push(&cpulimit::Sample {
                    secs: at.into(),
                    cores: Some(cpulimit::Cores { busy, clock, clocks: cpulimit::Span { low: clock, high: clock } }),
                    limit: held.and_then(|h| h.system_limit),
                    plan: held.and_then(|h| h.plan_limit),
                    state: None,
                    on_battery: Some(held.is_some_and(|h| h.on_battery)),
                });
            }
        };
        push(600, 90.0, 120.0, None);
        if let Some(h) = &self.held {
            push(h.minutes * 60, 90.0, h.clock, Some(h));
            push(h.minutes_ago * 60, 10.0, 100.0, None);
        }
        tracker.report(NOW, 0.0)
    }
}

impl SourcesIn {
    fn build(self, gate: &Gate) -> Result<Findings, String> {
        let reports = vec![self.system.report(eventlog::Channel::System), self.application.report(eventlog::Channel::Application), self.devices.report(), self.cpu.report(), self.drives.report()];
        let all = serde_json::Map::from_iter([("limit".to_string(), findings::MAX_LIMIT.into())]);
        let ask = findings::Ask::from_args(&all, NOW).map_err(|_| "the time range is not taken")?;
        Ok(findings::build(reports, &ask, NOW, gate))
    }
}

/// The cases of a folder, by name. Any file that is no case is an error, so that none is left out unseen.
pub fn load(folder: &Path) -> Result<Vec<Case>, String> {
    let shown = folder.display();
    let list = std::fs::read_dir(folder).map_err(|e| format!("The folder with the cases cannot be read ({shown}): {e}"))?;
    let mut paths = list.map(|e| e.map(|e| e.path())).collect::<Result<Vec<_>, _>>().map_err(|e| format!("The folder with the cases cannot be read ({shown}): {e}"))?;
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let stem = name.strip_suffix(".json").ok_or_else(|| format!("{name} in the folder with the cases is no .json file"))?;
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{name} cannot be read: {e}"))?;
        out.push(Case::read(stem, &text)?);
    }
    if out.is_empty() {
        return Err(format!("There are no cases in {shown}"));
    }
    Ok(out)
}
