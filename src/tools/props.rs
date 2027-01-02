//! Property tests of the tools (rules 110 to 118). Run by `scripts/property-tests.sh` with the other
//! `props` modules.

use super::history::{Read, Recording};
use super::tests::{id, readable, row, NOW};
use super::presence::Look;
use super::*;
use crate::findings::devices::{DevStatus, Raw, RawDevice, DN_HAS_PROBLEM};
use crate::findings::{drives, Asked, Observation, Rule, Severity};
use crate::history::{RangeReport, Row, TopCpu};
use crate::pro::candidates::saved::tests::{cand, group, scan};
use crate::pro::candidates::saved::Saved;
use crate::pro::candidates::{Group, GroupKind};
use proptest::prelude::*;

static ANY: Rule = Rule { id: "F-any", testing_rule: 57, severity: Severity::Error, at_next_start: false, is_state: false, describe: |s, n| format!("{s} {n}") };

/// Data of any text at all.
struct Any(Vec<String>);

impl Data for Any {
    fn now(&self) -> i64 {
        NOW
    }
    fn sample(&self, _: &Cancel) -> Option<(Snapshot, Vec<ProcessRow>)> {
        let mut s = Snapshot::default();
        s.cpu.name = self.0.concat();
        Some((s, self.0.iter().map(|n| ProcessRow { name: n.clone(), path: Some(n.clone()), ..Default::default() }).collect()))
    }
    fn findings(&self, _: i64, _: &Cancel) -> Option<Vec<SourceReport>> {
        let o = self.0.iter().map(|s| Observation { rule: &ANY, subject: s.clone(), time: NOW, data: vec![(s.clone(), s.clone())], detail: Some(s.clone()), severity: None, forgeable: false });
        let mut r = readable(drives::SOURCE, o.collect(), 0);
        r.stopped = self.0.first().cloned();
        Some(vec![r])
    }
    fn history(&self, _: i64, _: i64, _: &Cancel) -> Option<Read> {
        let rows = self.0.iter().zip(0..).map(|(n, m)| Row { top_cpu: Some(TopCpu { name: n.clone(), avg_pct: 1.0 }), ..row(m, "") }).collect();
        Some(Read { recording: Recording::On, keep_days: None, rows: Ok(RangeReport { folder: true, rows, ..Default::default() }) })
    }
    fn last_scan(&self) -> LastScan {
        let items = || self.0.iter().flat_map(|s| [Level::CheckFirst, Level::YourDecision].map(|l| crate::pro::candidates::Candidate { reason: s.clone(), ..cand(s, 1, l) })).collect();
        LastScan::Scan(Saved::new(&scan(1), &GroupKind::ALL.map(|k| Group { note: self.0.concat(), ..group(k, items()) }), None))
    }
    fn disk(&self, _: &Path, _: &Cancel) -> Box<dyn presence::Disk> {
        super::tests::disk(|_| Look::There)
    }
    fn hardware(&self, _: &Cancel) -> Option<hardware::Read> {
        let wide = |s: &String| s.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let devices = self.0.iter().map(|s| RawDevice { status: DevStatus::Read { status: DN_HAS_PROBLEM, problem: 10 }, friendly: wide(s), description: vec![], class: s.clone() }).collect();
        let drives = self.0.iter().map(|s| drives::RawDrive { number: 0, descriptor: Ok([&[0; 16][..], &[36, 0, 0, 0], &[0; 16], s.as_bytes()].concat()), health: Some(Ok(s.clone().into_bytes())) }).collect();
        Some(hardware::Read { drives: Asked::Answered(Ok(drives)), devices: Asked::Answered(Ok(Raw { devices, ..Raw::default() })) })
    }
    fn services(&self, _: Kind, _: &Cancel) -> Option<Result<Vec<Service>, String>> {
        Some(Ok(self.0.iter().map(|s| Service { name: s.clone(), display: s.clone(), start: s.clone(), company: s.clone(), version: s.clone(), ..Default::default() }).collect()))
    }
    fn startup(&self, _: &Cancel) -> Option<Result<Vec<StartupApp>, String>> {
        Some(Ok(self.0.iter().map(|s| StartupApp { name: s.clone(), location: s.clone(), publisher: s.clone(), ..Default::default() }).collect()))
    }
    fn installed(&self, _: &Cancel) -> Option<Result<Vec<App>, String>> {
        Some(Ok(self.0.iter().map(|s| App { name: s.clone(), version: s.clone(), publisher: s.clone(), install_date: s.clone(), ..Default::default() }).collect()))
    }
    fn connections(&self, cancel: &Cancel) -> Option<Connected> {
        Some((Err(self.0.concat()), self.sample(cancel)?.1))
    }
    fn power(&self, _: &Cancel) -> Option<Result<PowerInfo, String>> {
        use crate::pro::power::{PolicyRow, PolicyValue, Setting};
        let policy = self.0.iter().map(|s| PolicyRow { setting: Setting::MaxState, ac: PolicyValue::Figure(s.clone()), dc: PolicyValue::Empty }).collect();
        Some(Ok(PowerInfo { scheme_name: self.0.concat(), policy, ..Default::default() }))
    }
}

fn no_pc_text(v: &Value) -> bool {
    match v {
        Value::Array(a) => a.iter().all(no_pc_text),
        Value::Object(o) => !o.contains_key("pc_text") && o.values().all(no_pc_text),
        _ => true,
    }
}

fn all_visible(v: &Value) -> bool {
    match v {
        Value::String(s) => !s.chars().any(crate::mcp::pctext::hidden),
        Value::Array(a) => a.iter().all(all_visible),
        Value::Object(o) => o.values().all(all_visible),
        _ => true,
    }
}

proptest! {
    /// Any text of the PC: no panic, nothing hidden in a result, and at numbers no such text.
    #[test]
    fn any_text_of_the_pc(texts in proptest::collection::vec(any::<String>(), 0..6)) {
        for level in Privacy::ALL {
            let tools = Tools::new(Any(texts.clone()), level, id());
            for name in NAMES {
                let v = Value::Object(tools.call(name, &Map::new(), &Cancel::new()).unwrap());
                prop_assert!(all_visible(&v), "{name}");
                prop_assert!(level != Privacy::Numbers || no_pc_text(&v), "{name}");
            }
        }
    }

    /// Any argument text or number is a range or one of the fixed errors.
    #[test]
    fn any_time_argument(s in ".{0,45}", n in any::<i64>()) {
        prop_assert!(time::parse_rfc3339(&s).is_none_or(|t| crate::snapshot::Text::utc(t).as_str().ends_with('Z')));
        for args in [json!({"from": s}), json!({"to": s, "from": s}), json!({"last_minutes": n}), json!({"time": s}), json!({"minutes_ago": n})] {
            let args = args.as_object().unwrap();
            if let Ok(r) = time::range(args, NOW, 60) {
                prop_assert!(r.from < r.to && r.to <= NOW + time::AHEAD);
            }
            if let Ok(t) = time::point(args, NOW) {
                prop_assert!(t <= NOW + time::AHEAD);
            }
        }
    }

    /// The findings listed are the first of: the worst, then those not any program could have written,
    /// then the newest, then by name; the total counts all of them.
    #[test]
    fn the_findings_are_cut_in_their_order(made in proptest::collection::vec((0..4usize, 0..5i64, any::<bool>()), 0..80), limit in 1..=findings::MAX_LIMIT) {
        const LEVELS: [Severity; 4] = [Severity::Info, Severity::Warning, Severity::Error, Severity::Critical];
        let o = made.iter().zip(0..).map(|(&(s, age, forgeable), n): (_, u32)| Observation { rule: &ANY, subject: format!("s{n:03}"), time: NOW - 10 - age, data: vec![], detail: None, severity: Some(LEVELS[s]), forgeable });
        let ask = findings::Ask::from_args(serde_json::json!({ "limit": limit }).as_object().unwrap(), NOW).unwrap();
        let system = crate::findings::eventlog::Channel::System.source();
        let got = findings::build(vec![readable(system, o.collect(), 7)], &ask, NOW, &Gate { privacy: Privacy::Names, id: &id() });
        let mut expect: Vec<_> = made.iter().zip(0..).map(|(&(s, age, forgeable), n): (_, u32)| (std::cmp::Reverse(s), forgeable, age, format!("s{n:03}"))).collect();
        expect.sort();
        let listed: Vec<String> = got.findings.value.iter().flatten().map(|l| l.about.as_ref().and_then(|a| a.value.as_ref()).map_or(String::new(), |t| t.as_str().to_string())).collect();
        prop_assert_eq!(listed, expect.iter().take(limit).map(|e| e.3.clone()).collect::<Vec<_>>());
        prop_assert_eq!(got.total, made.len() as u64);
    }

    /// A written time reads back.
    #[test]
    fn a_time_reads_back(t in 0i64..253_402_300_800) {
        prop_assert_eq!(time::parse_rfc3339(crate::snapshot::Text::utc(t).as_str()), Some(t));
    }
}
