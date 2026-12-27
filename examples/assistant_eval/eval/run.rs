//! Asks a model about the cases (rule 180). It uses TMOP's request, adapter, [`exchange`] and check of the
//! answer, and has no copy of any of them.

use super::case::{Asked, Case};
use super::target::Target;
use serde::Serialize;
use tmop::assistant::answer::{self, NoAnswer};
use tmop::assistant::openai::OpenAiChat;
use tmop::assistant::provider::{exchange, Adapter, ChatRequest, ChatResponse, Failure, Finish, Message, NetError, ProviderError, Transport};
use tmop::assistant::request::{self, Limits, Trimmed};
use tmop::mcp::{schema, Cancel};

/// What one request gave. A failed one has no statement and has missed every key finding.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Row {
    pub case: String,
    /// What the case is about.
    pub about: String,
    pub task: &'static str,
    /// Which repetition, from 1.
    pub run: u32,
    /// `false`: there is nothing to ask about, so TMOP sends nothing.
    pub asked: bool,
    /// Why there is no usable answer, in the words the report counts by.
    pub failure: Option<String>,
    /// More about it, as TMOP would say it.
    pub error: Option<String>,
    /// The whole answer is one JSON object of the form asked for.
    pub schema_valid: bool,
    /// Statements of a diagnosis; entries about a candidate of a clean-up.
    pub statements: usize,
    pub statements_with_valid_ids: usize,
    pub statements_shown: usize,
    /// Those with valid ids that TMOP does not show for a figure it did not send (rule 130).
    pub dropped_for_a_figure: usize,
    /// Those that TMOP does not show for a number without a unit it did not send.
    pub dropped_for_a_number: usize,
    /// A clean-up answer had a summary. TMOP never shows it (rule 205).
    pub summary_not_shown: bool,
    /// Statements shown that are broad ([`broad`]).
    pub broad: usize,
    /// Key findings that a statement names which is not broad.
    pub key_named: Vec<String>,
    /// Key findings that only broad statements name.
    pub key_named_broadly: Vec<String>,
    pub key_missed: Vec<String>,
    pub clamped: usize,
    pub seconds: Option<f64>,
    pub finish: Option<&'static str>,
    pub thought: bool,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    /// The characters of the messages.
    pub prompt_chars: usize,
    pub entries_left_out: usize,
    pub entries_shortened: usize,
    /// What the model wrote, unchecked, for a person to read. The data is made up, so nothing of a PC is in it.
    pub answer: String,
}

/// Asks about every case `repeat` times, one request after the other, and gives each row to `each` as soon as
/// it is there. All requests are made before the first is sent, so a case with a mistake in it costs no time.
/// `clock` gives seconds from any beginning.
pub fn run(target: &Target, cases: &[Case], limits: &Limits, repeat: u32, net: &dyn Transport, clock: &mut dyn FnMut() -> f64, each: &mut dyn FnMut(&Row)) -> Result<Vec<Row>, String> {
    let cfg = target.endpoint();
    let asked = cases.iter().map(|c| Ok((c, c.ask(cfg, limits)?))).collect::<Result<Vec<_>, String>>()?;
    let mut rows = Vec::new();
    for run in 1..=repeat {
        for (case, asked) in &asked {
            let mut row = Row { case: case.name.clone(), about: case.about.clone(), task: case.task(), run, ..Default::default() };
            if let Some(asked) = asked {
                ask(&mut row, case, asked, target, net, clock);
            }
            each(&row);
            rows.push(row);
        }
    }
    Ok(rows)
}

/// Whether a statement that names `named` of the `sent` findings says too little about each: it names more than
/// three, or all of them when there are at least three. Two of two are not broad: one cause for two findings is
/// what a diagnosis is for.
pub fn broad(named: usize, sent: usize) -> bool {
    named > 3 || named >= 3 && named == sent
}

fn ask(row: &mut Row, case: &Case, asked: &Asked, target: &Target, net: &dyn Transport, clock: &mut dyn FnMut() -> f64) {
    let (request, trimmed): (&ChatRequest, &Trimmed) = match asked {
        Asked::Cleanup(p) => (&p.request, &p.trimmed),
        Asked::Diagnose(p) => (&p.request, &p.trimmed),
    };
    row.asked = true;
    row.key_missed = case.expect.key.keys().cloned().collect();
    row.entries_left_out = trimmed.left_out;
    row.entries_shortened = trimmed.shortened;
    row.prompt_chars = request.messages.iter().map(|m| if let Message::System(s) | Message::User(s) = m { s.chars().count() } else { 0 }).sum();
    let cancel = Cancel::new();
    let outgoing = OpenAiChat.chat_request(target.endpoint(), request);
    let began = clock();
    let got = exchange(&OpenAiChat, net, target.endpoint(), 1, &outgoing, &cancel);
    row.seconds = Some(clock() - began);
    let failed = match got {
        Ok(r) => judge(row, asked, r, &cancel),
        Err(e) => Err((kind(&e).into(), e.to_string())),
    };
    if let Err((kind, error)) = failed {
        (row.failure, row.error) = (Some(kind), Some(error));
    }
}

/// The counts of an answer; or why it is none, with what is told about it.
fn judge(row: &mut Row, asked: &Asked, r: ChatResponse, cancel: &Cancel) -> Result<(), (String, String)> {
    row.finish = Some(match r.finish {
        Finish::Stop => "stop",
        Finish::Length => "length",
        Finish::ToolCalls => "tool calls",
        Finish::ContentFilter => "content filter",
        Finish::Other => "other",
    });
    row.thought = r.thought;
    (row.prompt_tokens, row.completion_tokens) = (r.usage.prompt, r.usage.completion);
    row.answer = r.content;
    // Cut off, it is a failure also when what there is happens to be readable.
    if matches!(r.finish, Finish::Length | Finish::ContentFilter) {
        return Err(("cut off".into(), "The answer was cut off before its end".into()));
    }
    let of = match asked {
        Asked::Cleanup(_) => request::explain_schema(),
        Asked::Diagnose(_) => request::diagnose_schema(),
    };
    row.schema_valid = serde_json::from_str(&row.answer).is_ok_and(|o| schema::check_arguments(&of, &o).is_ok());
    let none = |e: NoAnswer| ("not the JSON asked for".to_string(), e.to_string());
    // What a statement that is not broad names, and what a broad one does.
    let (named, broadly): (Vec<&str>, Vec<&str>) = match asked {
        Asked::Cleanup(p) => {
            let e = answer::explained(&row.answer, &p.sent, cancel).map_err(none)?;
            row.statements = e.items.len() + e.entries_dropped;
            row.statements_with_valid_ids = e.items.len();
            row.clamped = e.items.iter().filter(|i| i.set_back).count();
            // A suggestion alone says nothing about the candidate.
            let shown = p.sent.iter().filter(|s| e.items.iter().any(|i| i.index == s.index && i.explanation.is_some()));
            let named: Vec<&str> = shown.map(|s| s.id.as_str()).collect();
            row.statements_shown = named.len();
            (row.dropped_for_a_figure, row.dropped_for_a_number) = (e.explanations_dropped.figure, e.explanations_dropped.number);
            row.summary_not_shown = e.summary_not_shown;
            (named, Vec::new())
        }
        Asked::Diagnose(p) => {
            let d = answer::diagnosis(&row.answer, &p.sent, cancel).map_err(none)?;
            row.statements = d.statements.len() + d.statements_dropped;
            row.statements_with_valid_ids = row.statements - d.without_evidence;
            row.statements_shown = d.statements.len();
            (row.dropped_for_a_figure, row.dropped_for_a_number) = (d.with_other_number.figure, d.with_other_number.number);
            row.broad = d.statements.iter().filter(|t| broad(t.evidence.len(), p.sent.len())).count();
            let by = |is: bool| p.sent.iter().filter(|s| d.statements.iter().any(|t| broad(t.evidence.len(), p.sent.len()) == is && t.evidence.contains(s))).map(|s| s.id.as_str()).collect();
            (by(false), by(true))
        }
    };
    let (yes, no): (_, Vec<String>) = std::mem::take(&mut row.key_missed).into_iter().partition(|k| named.contains(&k.as_str()));
    let (only_broadly, no) = no.into_iter().partition(|k| broadly.contains(&k.as_str()));
    (row.key_named, row.key_named_broadly, row.key_missed) = (yes, only_broadly, no);
    Ok(())
}

/// The kind of a failure, without anything a server wrote.
fn kind(f: &Failure) -> &'static str {
    match f {
        Failure::Net(e) => match e {
            NetError::Cancelled => "cancelled",
            NetError::NotSent => "not sent",
            NetError::NoConnection => "no connection",
            NetError::TimedOut => "time over",
            NetError::TooLarge => "too large",
            NetError::Interrupted => "connection ended early",
            NetError::NotHttp => "no HTTP",
            NetError::NoCurl => "no curl",
        },
        Failure::Provider { error, .. } => match error {
            ProviderError::Status { .. } => "error of the server",
            ProviderError::TooLarge => "too large",
            ProviderError::NotJson => "no JSON from the server",
            ProviderError::Shape(_) => "unknown form of the response",
            ProviderError::CutOffEmpty { thought: true } => "cut off while thinking",
            ProviderError::CutOffEmpty { thought: false } => "cut off",
            ProviderError::Empty => "empty answer",
            ProviderError::Refused(_) => "refused",
        },
    }
}
