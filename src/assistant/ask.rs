//! One question that a page asks the model: from what the page has to an answer that was checked (#342). Rules 208 to
//! 213. There is no window in here; the panels are in `crate::ui::assistant`.
//!
//! [`run`] goes the whole way on one thread. It makes the request, hands what a person has to see before anything is
//! sent to `ready` and waits there. Only when that says yes it sends the very [`super::connect::Question`] whose
//! preview it gave. So what was shown and what is sent cannot be two different things, and the key stays on this
//! thread.

use super::address::Place;
use super::answer::{self, Diagnosis, Explained, NoAnswer};
use super::config::{Assistant, Effective, Probe};
use super::connect::{connect, NotReady};
use super::keystore::KeyStore;
use super::openai::OpenAiChat;
use super::provider::{ChatRequest, ChatResponse, Endpoint, Failure, Finish, NetError, Preview, Transport};
use super::request::{self, Limits, NoRequest, SentCandidate, SentFinding, Trimmed};
use crate::findings::SourceReport;
use crate::mcp::Cancel;
use crate::pro::candidates::saved::{Compared, LastScan, Saved, Scan};
use crate::pro::candidates::Group;
use crate::snapshot::{Identity, Privacy, Unreadable};
use crate::tools::presence::Disk;
use crate::tools::{cleanup, findings, gate};
use serde_json::{json, Map};
use std::path::Path;
use std::sync::Arc;

/// The most characters of the messages of one request. It is what the measurement in TESTING.md was made with: Ollama
/// has room for 4,096 tokens unless it is told otherwise, and cuts a longer prompt without a word.
pub const MAX_CHARS: usize = 7_500;

/// Which page asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cleanup,
    Findings,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Cleanup, Kind::Findings];
}

/// How far back a diagnosis looks from the read of the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Span {
    #[default]
    Day,
    /// All that the page shows.
    Week,
}

/// What a page has when it asks.
#[derive(Clone)]
pub enum Subject {
    /// What the Candidates view worked out for a scan. `compared`: `None` while the duplicates were not compared.
    Cleanup { scan: Scan, groups: Vec<Group>, compared: Option<Compared> },
    /// What the sources gave at the read of the Findings page.
    Findings { sources: Arc<Vec<SourceReport>>, read_at: i64, span: Span },
}

impl Subject {
    pub fn kind(&self) -> Kind {
        match self {
            Subject::Cleanup { .. } => Kind::Cleanup,
            Subject::Findings { .. } => Kind::Findings,
        }
    }
}

/// The data at the privacy level in force, as `TMOP --mcp` would give it, with TMOP's own entries behind it (rule 210).
pub enum About {
    Cleanup(Box<cleanup::Listed>),
    Findings(Box<findings::Listed>, Span),
}

impl About {
    /// The level the data was made at, so the one of the request.
    pub fn privacy(&self) -> Privacy {
        match self {
            About::Cleanup(l) => l.result.privacy,
            About::Findings(l, _) => l.result.privacy,
        }
    }

    /// How many entries can be asked about.
    fn entries(&self) -> usize {
        match self {
            About::Cleanup(l) => l.result.candidates.value.as_ref().map_or(0, Vec::len),
            About::Findings(l, _) => [&l.result.findings, &l.result.as_it_is_now.findings].iter().map(|f| f.value.as_ref().map_or(0, Vec::len)).sum(),
        }
    }

    fn prepare(&self, cfg: &Endpoint, limits: &Limits) -> Result<(ChatRequest, Sent, Trimmed), NoRequest> {
        match self {
            About::Cleanup(l) => request::explain(&l.result, cfg, limits).map(|p| (p.request, Sent::Candidates(p.sent), p.trimmed)),
            About::Findings(l, _) => request::diagnose(&l.result, cfg, limits).map(|p| (p.request, Sent::Findings(p.sent), p.trimmed)),
        }
    }
}

/// The entries of a request.
#[derive(Clone, Debug, PartialEq)]
pub enum Sent {
    Candidates(Vec<SentCandidate>),
    Findings(Vec<SentFinding>),
}

impl Sent {
    pub fn count(&self) -> usize {
        match self {
            Sent::Candidates(s) => s.len(),
            Sent::Findings(s) => s.len(),
        }
    }
}

/// The request that is ready, for a person to look at.
#[derive(Clone, Debug, PartialEq)]
pub struct Asks {
    pub sent: Sent,
    pub trimmed: Trimmed,
    /// The first line and the headers, the key masked.
    pub head: String,
    /// The body, byte for byte.
    pub body: String,
    pub has_key: bool,
    /// [`super::connect::Connection::key_warning`].
    pub key_warning: Option<&'static str>,
}

/// What a page shows before anything is sent.
pub struct Sheet {
    pub about: About,
    /// The request, or why there is none.
    pub asks: Result<Asks, NoRequest>,
}

fn head(p: &Preview) -> String {
    let headers: String = p.headers.iter().map(|(name, value)| format!("{name}: {value}\n")).collect();
    format!("{} {}\n{headers}", p.method, p.url)
}

/// An answer after the check.
#[derive(Clone, Debug, PartialEq)]
pub enum Checked {
    Cleanup(Explained),
    Findings(Diagnosis),
}

/// Why the model cannot be asked yet (rule 209).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotTested {
    /// No test of this address and model.
    Unknown,
    /// The last one had no answer.
    NoAnswer,
}

/// Why there is no answer to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    NotReady(NotReady),
    NotTested(NotTested),
    /// The names to replace are not known, so nothing with names is made (rule 80).
    Identity(Unreadable),
    /// The candidates are not what TMOP's rules can give, so they are not passed on (rule 115).
    List,
    /// `ready` said no, or there was nothing to send.
    NotSent,
    /// Before anything was sent, or after it.
    Cancelled,
    Failed(Failure),
    /// The answer reached the token limit, so its end is missing.
    CutOff { thought: bool },
    /// The service ended the answer by its content filter.
    Filtered,
    NotCheckable,
}

/// What [`run`] takes from outside. A test has made-up ones.
pub struct World<'a> {
    pub store: &'a dyn KeyStore,
    pub net: &'a dyn Transport,
    pub identity: &'a dyn Fn() -> Result<Identity, Unreadable>,
    pub disk: &'a dyn Fn(&Path, &Cancel) -> Box<dyn Disk>,
    /// Seconds since 1970 UTC.
    pub now: i64,
}

/// The test result a request needs: one of exactly this address and model, in which the model answered. What it says of
/// tools and JSON may be "not known"; the request then describes the JSON in words.
pub fn tested(settings: &Assistant) -> Result<&Probe, NotTested> {
    match settings.known() {
        None => Err(NotTested::Unknown),
        Some(p) if !p.answers => Err(NotTested::NoAnswer),
        Some(p) => Ok(p),
    }
}

/// The limits of a request. As in the measurement a model on this PC is asked with the temperature 0. Another service may
/// refuse the field, so it gets none.
pub fn limits(settings: &Assistant, probe: &Probe) -> Limits {
    let here = settings.base_url.address().is_some_and(|a| a.place() == Place::ThisPc);
    Limits { max_chars: MAX_CHARS, max_tokens: settings.max_tokens, effort: probe.effort(), temperature: here.then_some(0.0) }
}

/// The data of the page through the tools and the gate that `TMOP --mcp` has (rule 210).
pub fn about(subject: Subject, privacy: Privacy, world: &World, cancel: &Cancel) -> Result<About, Stop> {
    // At this level no name is let through, so none has to be known.
    let id = if privacy == Privacy::Numbers { Identity::default() } else { (world.identity)().map_err(Stop::Identity)? };
    let gate = gate(privacy, &id).ok_or(Stop::Identity(Unreadable { user: true, computer: true }))?;
    match subject {
        Subject::Cleanup { scan, groups, compared } => {
            let last = LastScan::Scan(Saved::new(&scan, &groups, compared.as_ref()).checked().ok_or(Stop::List)?);
            let ask = cleanup::Ask::from_args(&Map::new()).map_err(|_| Stop::List)?;
            let listed = cleanup::build_listed(&last, &ask, world.now, &gate, |root| (world.disk)(root, cancel), cancel);
            listed.map(|l| About::Cleanup(Box::new(l))).ok_or(Stop::Cancelled)
        }
        Subject::Findings { sources, read_at, span } => {
            let args = match span {
                Span::Day => json!({"last_minutes": 1440}),
                Span::Week => json!({}),
            };
            // The page is of its read, so the range ends there too.
            let ask = findings::Ask::from_args(args.as_object().unwrap_or(&Map::new()), read_at).map_err(|_| Stop::List)?;
            Ok(About::Findings(Box::new(findings::build_listed(sources.to_vec(), &ask, read_at, &gate)), span))
        }
    }
}

/// The checked answer. A cut one is not looked at: its end could be what matters.
fn check(sent: &Sent, r: &ChatResponse, cancel: &Cancel) -> Result<Checked, Stop> {
    match r.finish {
        Finish::Length => return Err(Stop::CutOff { thought: r.thought }),
        Finish::ContentFilter => return Err(Stop::Filtered),
        Finish::Stop | Finish::ToolCalls | Finish::Other => {}
    }
    let checked = match sent {
        Sent::Candidates(s) => answer::explained(&r.content, s, cancel).map(Checked::Cleanup),
        Sent::Findings(s) => answer::diagnosis(&r.content, s, cancel).map(Checked::Findings),
    };
    checked.map_err(|e| match e {
        NoAnswer::NotCheckable => Stop::NotCheckable,
        NoAnswer::Cancelled => Stop::Cancelled,
    })
}

/// Prepares the question, gives what is to be shown to `ready`, and sends it when that returns `true`. The caller looks
/// at the settings again before it says so. Asks the key store, so it can block for as long as that does.
pub fn run(settings: &Assistant, subject: Subject, world: &World, cancel: &Cancel, ready: impl FnOnce(Arc<Sheet>) -> bool) -> Result<Checked, Stop> {
    // Before anything of this PC is read.
    if let Effective::Off(why) = settings.effective() {
        return Err(Stop::NotReady(NotReady::Off(why)));
    }
    let probe = tested(settings).map_err(Stop::NotTested)?;
    let about = about(subject, settings.privacy, world, cancel)?;
    let none = |about, why| Arc::new(Sheet { about, asks: Err(why) });
    if about.entries() == 0 {
        ready(none(about, NoRequest::Nothing));
        return Err(Stop::NotSent);
    }
    if cancel.is_cancelled() {
        return Err(Stop::Cancelled);
    }
    let connection = connect(settings, probe.capabilities(), world.store, world.net).map_err(Stop::NotReady)?;
    let (request, sent, trimmed) = match about.prepare(connection.endpoint(), &limits(settings, probe)) {
        Ok(p) => p,
        Err(why) => {
            ready(none(about, why));
            return Err(Stop::NotSent);
        }
    };
    let question = connection.question(&OpenAiChat, &request);
    let preview = question.preview();
    let asks = Asks {
        sent: sent.clone(),
        trimmed,
        head: head(&preview),
        body: String::from_utf8_lossy(preview.body).into_owned(),
        has_key: connection.endpoint().key().is_some(),
        key_warning: connection.key_warning(),
    };
    if !ready(Arc::new(Sheet { about, asks: Ok(asks) })) {
        return Err(Stop::NotSent);
    }
    let answer = question.send(1, cancel).map_err(|f| if f == Failure::Net(NetError::Cancelled) { Stop::Cancelled } else { Stop::Failed(f) })?;
    check(&sent, &answer, cancel)
}

#[cfg(test)]
#[path = "ask_tests.rs"]
pub(crate) mod tests;
