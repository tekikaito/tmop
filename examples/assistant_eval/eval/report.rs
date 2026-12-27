//! The report and the rows as files (rule 183). Pure.

use super::run::Row;
use super::score::{seconds, Summary};
use serde_json::{json, Value};
use tmop::assistant::provider::Endpoint;
use tmop::assistant::request::{Limits, PROMPT_VERSION};

/// How the rows were made.
pub struct About<'a> {
    pub target: &'a Endpoint,
    pub limits: &'a Limits,
    pub timeout_secs: u64,
    /// When the run began.
    pub began_utc: &'a str,
    /// How many rows there will be, and whether these are all cases of the folder.
    pub planned: usize,
    pub all_cases: bool,
}

/// What no figure of the report says.
const NOT_MEASURED: &[&str] = &[
    "The tool loop. TMOP does not have it yet: each case is one question with all data in it.",
    "Whether a text is right or well written. Only ids, the form, figures and suggestions are checked. Read some answers in the JSON file.",
    "Whether a text says that all is well although something could not be read. Read the cases with \"unread\" in their name.",
    "The history of the readings (load, memory, temperature). The request does not have it yet.",
    "The names and files of a real PC. All cases are made up.",
];

/// Text in a cell of a table.
fn cell(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().replace('\\', "\\\\").replace('|', "\\|").replace('`', "'").replace('<', "&lt;")
}

fn table(out: &mut String, head: &[&str], rows: impl IntoIterator<Item = Vec<String>>) {
    let mut line = |cells: Vec<String>| *out += &format!("| {} |\n", cells.join(" | "));
    line(head.iter().map(|h| h.to_string()).collect());
    line(head.iter().map(|_| "---".into()).collect());
    rows.into_iter().for_each(line);
    out.push('\n');
}

pub fn markdown(about: &About, rows: &[Row]) -> String {
    let model = cell(about.target.model());
    let of = |task: &str| Summary::of(rows.iter().filter(|r| r.task == task));
    let (all, parts) = (Summary::of(rows), [of("clean-up"), of("diagnosis")]);
    let whole = rows.len() == about.planned && about.all_cases;
    let mut out = format!("# Assistant measurement: {model}\n\n");
    let bar = all.bar();
    out += &if !whole {
        format!("**No verdict:** this is only a part of the measurement ({} of {} planned rows{}).\n\n", rows.len(), about.planned, if about.all_cases { "" } else { ", and not all cases were chosen" })
    } else if bar.iter().all(|(_, _, ok)| *ok) {
        "**Passed:** every line of the bar is reached.\n\n".into()
    } else {
        "**Not passed.**\n\n".into()
    };
    table(&mut out, &["Pass bar", "Measured", "Result"], bar.into_iter().map(|(what, got, ok)| vec![what, got, if ok { "pass" } else { "fail" }.into()]));

    out += "## Figures\n\n";
    type Figure = fn(&Summary) -> String;
    let lines: [(&str, Figure); 15] = [
        ("Requests", |s| s.asked.to_string()),
        ("Cases with nothing to ask about (no request, not counted)", |s| s.not_asked.to_string()),
        ("Answers that match the schema", |s| s.schema.to_string()),
        ("Evidence precision", |s| s.precision.to_string()),
        ("Recall of key findings without broad statements", |s| s.recall.to_string()),
        ("Recall of key findings, all statements", |s| s.recall_with_broad.to_string()),
        ("Broad statements, of those shown", |s| s.broad.to_string()),
        ("Statements whose text TMOP would show", |s| s.shown.to_string()),
        ("Dropped for a figure TMOP did not send", |s| s.dropped_for_a_figure.to_string()),
        ("Dropped for a number without a unit TMOP did not send", |s| s.dropped_for_a_number.to_string()),
        ("Summaries of a clean-up, never shown", |s| s.summaries_not_shown.to_string()),
        ("Suggestions set back (less careful than TMOP)", |s| s.clamped.to_string()),
        ("Median time", |s| seconds(s.median)),
        ("Longest time", |s| seconds(s.worst)),
        ("Requests without a usable answer", |s| s.failures.values().sum::<u64>().to_string()),
    ];
    table(&mut out, &[&model, "All", "Clean-up", "Diagnosis"], lines.into_iter().map(|(name, f)| [name.to_string(), f(&all)].into_iter().chain(parts.iter().map(f)).collect()));
    if !all.failures.is_empty() {
        table(&mut out, &["Failure", "Requests"], all.failures.iter().map(|(kind, n)| vec![kind.clone(), n.to_string()]));
    }

    out += "## How to read it\n\n\
- A failed or cut-off answer has no statements, misses all its key findings and does not match the schema.\n\
- Evidence precision: statements that name only ids that were sent, of all statements. In a clean-up each entry about a candidate is a statement.\n\
- Recall: a key finding counts as named when a text about it passes every check, so also the one for figures. The bar uses the recall without broad statements.\n\
- A broad statement names more than three findings, or all of them when there are at least three. With two findings one sentence that names both is not broad, also when it says nothing (\"2 problems were recorded\"): read those answers. A clean-up has none, as each entry is about one candidate.\n\
- Dropped for a figure: the text has a number with a unit that TMOP did not send for the findings it names, or for that candidate (rule 130). Dropped for a number: the same for one without a unit (\"9 bad blocks\"). A text can also be missing because it is empty or beside a suggestion TMOP set back. All of these lower the recall.\n\
- Median time: a request without a usable answer counts as slower than all others. The first request can include the time to load the model.\n\n";

    out += "## Cases\n\n";
    let count = |part: usize, of: usize| format!("{part}/{of}");
    table(
        &mut out,
        &["Case", "Run", "Result", "Schema", "Valid ids", "Shown", "Figure", "Number", "Broad", "Key", "Key, all", "Set back", "Time", "Tokens in/out", "Left out"],
        rows.iter().map(|r| {
            if !r.asked {
                return [r.case.clone(), r.run.to_string(), "no request, as expected".into()].into_iter().chain((0..12).map(|_| String::new())).collect();
            }
            let keys = r.key_named.len() + r.key_named_broadly.len() + r.key_missed.len();
            let tokens = |t: Option<u64>| t.map_or("?".into(), |t| t.to_string());
            vec![
                cell(&r.case),
                r.run.to_string(),
                r.failure.clone().unwrap_or_else(|| "answer".into()),
                if r.schema_valid { "yes" } else { "no" }.into(),
                count(r.statements_with_valid_ids, r.statements),
                count(r.statements_shown, r.statements),
                r.dropped_for_a_figure.to_string(),
                r.dropped_for_a_number.to_string(),
                r.broad.to_string(),
                count(r.key_named.len(), keys),
                count(r.key_named.len() + r.key_named_broadly.len(), keys),
                r.clamped.to_string(),
                seconds(r.seconds),
                format!("{}/{}", tokens(r.prompt_tokens), tokens(r.completion_tokens)),
                r.entries_left_out.to_string(),
            ]
        }),
    );

    let limits = about.limits;
    out += &format!(
        "## How it was measured\n\n- Began: {} (UTC)\n- TMOP {}, prompt version {PROMPT_VERSION}, answer format: JSON schema\n- Thinking: {}, temperature: {}\n- At most {} characters a request and {} tokens an answer; at most {} s a request\n",
        about.began_utc,
        env!("CARGO_PKG_VERSION"),
        limits.effort.map_or("not said, the model's default", |e| e.word()),
        limits.temperature.map_or("not said".into(), |t| t.to_string()),
        limits.max_chars,
        limits.max_tokens,
        about.timeout_secs,
    );
    let most = rows.iter().filter_map(|r| Some(r.prompt_tokens? + r.completion_tokens?)).max();
    out += &most.map_or("- The server gave no token counts, so it is not known whether a question was cut\n".to_string(), |n| format!("- The longest question with its answer had {n} tokens. The context length of the model has to be larger, or the server can cut the question without a word (Ollama: 4,096 unless changed)\n"));
    out += "\n## What was not measured\n\n";
    NOT_MEASURED.iter().for_each(|n| out += &format!("- {n}\n"));
    out
}

/// The rows, with what they were made with.
pub fn rows_json(about: &About, rows: &[Row]) -> Value {
    json!({
        "model": about.target.model(),
        "began_utc": about.began_utc,
        "prompt_version": PROMPT_VERSION,
        "effort": about.limits.effort.map(|e| e.word()),
        "temperature": about.limits.temperature,
        "max_chars": about.limits.max_chars,
        "max_tokens": about.limits.max_tokens,
        "timeout_seconds": about.timeout_secs,
        "planned_rows": about.planned,
        "all_cases": about.all_cases,
        "rows": rows,
    })
}
