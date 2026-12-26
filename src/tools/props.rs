//! Property tests of the tools (rules 110 to 113). Run by `scripts/property-tests.sh` with the other
//! `props` modules.

use super::history::{Read, Recording};
use super::tests::{id, readable, row, NOW};
use super::*;
use crate::findings::{drives, Observation, Rule, Severity};
use crate::history::{RangeReport, Row, TopCpu};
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

    /// A written time reads back.
    #[test]
    fn a_time_reads_back(t in 0i64..253_402_300_800) {
        prop_assert_eq!(time::parse_rfc3339(crate::snapshot::Text::utc(t).as_str()), Some(t));
    }
}
