//! The counting (rules 181 and 182). Pure: no file, no clock, no network.

use super::run::Row;
use std::collections::BTreeMap;

/// What a model has to reach, in per cent, and the median time in seconds it has to stay under.
pub const SCHEMA_PCT: u64 = 95;
pub const PRECISION_PCT: u64 = 90;
pub const RECALL_PCT: u64 = 70;
pub const MEDIAN_SECS: f64 = 60.0;

/// So many of so many.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Share {
    pub part: u64,
    pub of: u64,
}

impl Share {
    /// Whether it is at least `pct` per cent. Of nothing it is not: nothing was measured.
    pub fn reaches(self, pct: u64) -> bool {
        self.of > 0 && self.part * 100 >= pct * self.of
    }
}

impl std::fmt::Display for Share {
    /// Cut to one decimal, never rounded up: "94.9 %" stays below a bar of 95.
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.of == 0 {
            return f.write_str("not measured");
        }
        let tenths = self.part * 1000 / self.of;
        write!(f, "{}.{} % ({} of {})", tenths / 10, tenths % 10, self.part, self.of)
    }
}

/// The middle of the times. A request without a usable answer (`None`) counts as slower than every other,
/// so a model that fails quickly does not look fast; `None` when the middle falls on one of these, or
/// without any request. Of an even number it is the mean of the middle two.
pub fn median(times: &[Option<f64>]) -> Option<f64> {
    let mut sorted: Vec<f64> = times.iter().map(|t| t.unwrap_or(f64::INFINITY)).collect();
    sorted.sort_by(f64::total_cmp);
    let upper = *sorted.get(sorted.len() / 2)?;
    let middle = if sorted.len() % 2 == 1 { upper } else { (sorted[sorted.len() / 2 - 1] + upper) / 2.0 };
    middle.is_finite().then_some(middle)
}

/// What the rows say together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// Requests that were sent.
    pub asked: u64,
    /// Cases in which TMOP asks nothing. They are in no other figure.
    pub not_asked: u64,
    /// Answers that match the schema, of all requests.
    pub schema: Share,
    /// Statements that name only ids that were sent, of all statements.
    pub precision: Share,
    /// Key findings named in what TMOP would show, of all key findings; one that only broad statements name is
    /// not. All of a failed request are missed.
    pub recall: Share,
    /// The same with those that only broad statements name.
    pub recall_with_broad: Share,
    /// Statements that TMOP would show: also without a figure it did not send, and not empty.
    pub shown: Share,
    /// Statements with valid ids that TMOP does not show for a figure it did not send, of all statements.
    pub dropped_for_a_figure: Share,
    /// The same for a number without a unit.
    pub dropped_for_a_number: Share,
    /// Answers with a summary, which TMOP never shows.
    pub summaries_not_shown: u64,
    /// Broad statements, of those shown.
    pub broad: Share,
    /// Suggestions less careful than TMOP allows, which were set back.
    pub clamped: u64,
    pub median: Option<f64>,
    /// The longest time of a request, also of one that failed.
    pub worst: Option<f64>,
    /// Requests without a usable answer, by kind.
    pub failures: BTreeMap<String, u64>,
}

impl Summary {
    pub fn of<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Summary {
        let mut s = Summary::default();
        let mut times = Vec::new();
        for r in rows {
            if !r.asked {
                s.not_asked += 1;
                continue;
            }
            s.asked += 1;
            let add = |share: &mut Share, part: usize, of: usize| {
                share.part += part as u64;
                share.of += of as u64;
            };
            add(&mut s.schema, r.schema_valid.into(), 1);
            add(&mut s.precision, r.statements_with_valid_ids, r.statements);
            add(&mut s.shown, r.statements_shown, r.statements);
            add(&mut s.dropped_for_a_figure, r.dropped_for_a_figure, r.statements);
            add(&mut s.dropped_for_a_number, r.dropped_for_a_number, r.statements);
            s.summaries_not_shown += u64::from(r.summary_not_shown);
            add(&mut s.broad, r.broad, r.statements_shown);
            let (named, broadly) = (r.key_named.len(), r.key_named_broadly.len());
            let keys = named + broadly + r.key_missed.len();
            add(&mut s.recall, named, keys);
            add(&mut s.recall_with_broad, named + broadly, keys);
            s.clamped += r.clamped as u64;
            times.push(if r.failure.is_none() { r.seconds } else { None });
            s.worst = r.seconds.into_iter().chain(s.worst).reduce(f64::max);
            if let Some(kind) = &r.failure {
                *s.failures.entry(kind.clone()).or_default() += 1;
            }
        }
        s.median = median(&times);
        s
    }

    /// Each line of the pass bar and whether it is reached.
    pub fn bar(&self) -> [(String, String, bool); 4] {
        let share = |name: &str, s: Share, pct: u64| (format!("{name} at least {pct} %"), s.to_string(), s.reaches(pct));
        [
            share("Answers that match the schema", self.schema, SCHEMA_PCT),
            share("Evidence precision", self.precision, PRECISION_PCT),
            share("Recall of key findings without broad statements", self.recall, RECALL_PCT),
            (format!("Median time under {MEDIAN_SECS:.0} s"), seconds(self.median), self.median.is_some_and(|m| m < MEDIAN_SECS)),
        ]
    }
}

/// Cut to one decimal, so that what is under a bar is also shown under it.
pub fn seconds(s: Option<f64>) -> String {
    s.map_or("not measured".into(), |s| format!("{:.1} s", (s * 10.0).floor() / 10.0))
}
