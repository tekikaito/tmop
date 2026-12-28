//! What Settings, Assistant says and offers. Pure: each function takes what is known and gives the words, so each
//! state can be tested without a window, a key store or a network. An error or something that is not known is
//! always said as that, never as "none" or "fine" (rule 201).

use crate::tr;
use crate::i18n::{Lang, NOT_YET};
use crate::assistant::address::{Address, BadAddress, KeyRule, Place};
use crate::assistant::config::{Assistant, Effective, Mode, Why};
use crate::assistant::keystore::{KeyError, StoreKind};
use crate::assistant::probe::{Found, Outcome, Skipped, Step, Thought, Trouble};
use crate::assistant::provider::{BadEndpoint, Failure, NetError, OutputMode, ProviderError};
use crate::mcp::pctext::make_visible;
use crate::snapshot::Privacy;
use crate::ui::widgets::counted;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Good,
    Warn,
}

/// One line under a control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub tone: Tone,
    pub text: String,
}

fn line(tone: Tone, text: impl Into<String>) -> Line {
    Line { tone, text: text.into() }
}

pub const INTRO: &str = "Experimental. Asks a model of your choice. TMOP brings no model and no key, and sends nothing to a model while this is off. When it is on and tested, two pages have a button to ask it: Disk Space, Candidates (explain the clean-up candidates) and Findings (a diagnosis). Before a question is sent you see what is sent, and the model can change nothing.";
pub const MODES: [(Mode, &str); 3] = [(Mode::Off, "Off"), (Mode::Local, "A model on this PC"), (Mode::Remote, "A model at another address")];
pub const NEVER_SENT: &str = "TMOP never sends the contents of files, command lines or window titles.";

/// A program that runs a model on this PC: the word in the settings, its name, the address it has unless it is
/// told otherwise. The one of llama.cpp is in its documentation (tools/server/README.md, read on 27 Dec 2026).
pub const PRESETS: [(&str, &str, &str); 3] = [("ollama", "Ollama", "http://localhost:11434/v1"), ("lm-studio", "LM Studio", "http://localhost:1234/v1"), ("llama-cpp", "llama.cpp server", "http://localhost:9931/v1")];
pub const PRESETS_HINT: &str = "Fills in the usual address of the program. Some set-ups of the llama.cpp server use the port 8080.";

/// The levels in the words that the README has for `--privacy=`.
pub fn privacy_words(level: Privacy) -> (&'static str, &'static str) {
    match level {
        Privacy::Numbers => ("Numbers", "measurements, times and counts; no name of any kind"),
        Privacy::Names => ("Names", "adds the names of programs, services, devices and drives, and of other files the ending; paths are left out"),
        Privacy::Paths => ("Paths", "adds paths. The profile folders of other people on this computer are replaced only in findings: elsewhere, such as in the path of a program they run, their names can show"),
    }
}

// ---------------------------------------------------------------------------------------------
// The address.

pub fn place_words(lang: Lang, place: Place) -> &'static str {
    match place {
        Place::ThisPc => tr!(lang, place_this_pc),
        Place::YourNetwork => tr!(lang, place_your_network),
        Place::Internet => tr!(lang, place_internet),
    }
}

/// The notice that stays in the header while data can leave this PC (rule 199).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    /// Its end says whose computer it is, so only its beginning may be left out.
    pub host: String,
    pub place: &'static str,
    /// What the notice is about, before the host.
    pub lead: &'static str,
}

impl Badge {
    /// The whole text, for the hover and the page.
    pub fn text(&self) -> String {
        format!("{} {}, {}", self.lead, self.host, self.place)
    }
}

pub fn badge(lang: Lang, settings: &Assistant) -> Option<Badge> {
    match settings.effective() {
        Effective::On(address) => address.notice().map(|n| Badge { host: n.host, place: place_words(lang, n.place), lead: tr!(lang, badge_leaves) }),
        Effective::Off(_) => None,
    }
}

/// `scheme://host:port` and the path of a checked address.
fn split(address: &Address) -> (&str, &str) {
    let url = address.as_str();
    let after = url.find("://").map_or(0, |at| at + 3);
    url.split_at(url[after..].find('/').map_or(url.len(), |at| after + at))
}

/// What TMOP puts behind the address itself, as people copy it from a manual.
const ENDINGS: [&str; 3] = ["/chat/completions", "/completions", "/models"];

/// An address that is written well and still will not work, and the one that would.
fn wrong_ending(address: &Address) -> Option<String> {
    let url = address.as_str();
    let end = ENDINGS.into_iter().find(|e| split(address).1.ends_with(e))?;
    Some(format!("Leave out {end} at the end, TMOP adds it itself: {}", &url[..url.len() - end.len()]))
}

/// Whether a part of the path is a version, as `v1` or `v1beta`.
fn has_version(address: &Address) -> bool {
    split(address).1.split('/').any(|p| p.strip_prefix('v').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())))
}

/// What may be wrong with an address at which something else answered.
fn address_hint(address: &Address) -> Option<String> {
    wrong_ending(address).or_else(|| (!has_version(address)).then(|| format!("Most services need /v1 at the end: {}/v1", split(address).0)))
}

/// A name that people give to a computer at home. TMOP asks no name server, so it counts as the internet.
fn looks_near(host: &str) -> bool {
    !host.contains(['.', '[']) || [".local", ".lan", ".home", ".internal", ".home.arpa", ".fritz.box"].iter().any(|e| host.ends_with(e))
}

/// All that TMOP knows of a service on this PC. Ollama runs its cloud models through the same local address
/// (docs.ollama.com/cloud, read on 27 Dec 2026), and the documentation gives no sign that marks one there.
pub const ON_THIS_PC: &str = "TMOP sends nothing beyond it. A program there can still pass it on, such as Ollama with a cloud model.";

/// What is under the address field for the text in it. Nothing of a refused text is repeated: it could have a key
/// in it.
pub fn address_lines(text: &str, mode: Mode) -> Vec<Line> {
    let address = match Address::parse(text.trim()) {
        Ok(a) => a,
        Err(BadAddress::Empty) => return vec![line(Tone::Plain, "Enter the address of the service, usually with /v1 at the end.")],
        Err(why) => return vec![line(Tone::Warn, refused_address(text, why))],
    };
    let mut out = Vec::new();
    let place = address.place();
    out.push(match place {
        Place::ThisPc => line(Tone::Plain, format!("{} is on this PC. {ON_THIS_PC}", address.host())),
        _ => line(Tone::Plain, format!("{} is {}. What is sent there leaves this PC.", address.host(), place_words(NOT_YET, place))),
    });
    if place == Place::Internet && looks_near(address.host()) {
        out.push(line(Tone::Plain, "TMOP does not look a name up, so it treats this one as the internet. If the computer is in your network, use its IP address."));
    }
    if mode == Mode::Local && place != Place::ThisPc {
        out.push(line(Tone::Warn, format!("{}. Choose \u{201c}{}\u{201d} to use it.", Why::NotThisPc(place), MODES[2].1)));
    }
    if let Some(ending) = wrong_ending(&address) {
        out.push(line(Tone::Warn, ending));
    } else if split(&address).1.is_empty() {
        out.extend(address_hint(&address).map(|h| line(Tone::Plain, h)));
    }
    out
}

fn refused_address(text: &str, why: BadAddress) -> String {
    match why {
        BadAddress::Unspecified => {
            // Shown only as the checked form of what comes out.
            let here = Address::parse(&text.trim().replacen("0.0.0.0", "localhost", 1).replacen("[::]", "localhost", 1));
            let here = here.as_ref().map_or("localhost", Address::as_str);
            format!("{why}. For a model on this PC use {here}")
        }
        BadAddress::Query => format!("{why}. Services that need one, such as ?api-version= at Azure, do not work with TMOP yet"),
        why => why.to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// The key.

/// What the key store is doing or was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Look,
    Set,
    Remove,
}

/// Whether there is a key for the address: `None` not asked, an error not known.
pub type Has = Option<Result<bool, KeyError>>;

/// What is known after the store has answered to `work`, given what was known before (rule 201). The trait
/// says which errors leave the earlier key in place.
pub fn known_after(work: Work, answer: Result<bool, KeyError>, before: Has) -> Has {
    use KeyError::*;
    match (work, answer) {
        (_, Ok(has)) => Some(Ok(has)),
        (Work::Look, Err(e)) => Some(Err(e)),
        (Work::Set, Err(NoStore | Refused | FromEnvironment | BadAddress | BadKey | TimedOut | Failed(_))) => before,
        (Work::Remove, Err(FromEnvironment | BadAddress | NoStore | TimedOut)) => before,
        (Work::Set | Work::Remove, Err(e)) => Some(Err(e)),
    }
}

/// What the page offers for the key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyControls {
    /// The field and *Store*.
    pub store: bool,
    pub remove: bool,
    pub read_again: bool,
}

pub fn key_controls(kind: Option<StoreKind>, has: Has, rule: KeyRule, busy: bool) -> KeyControls {
    if busy || !matches!(kind, Some(StoreKind::System | StoreKind::UntilClosed)) || has.is_none() {
        return KeyControls::default();
    }
    KeyControls { store: rule != KeyRule::Refused, remove: has != Some(Ok(false)), read_again: matches!(has, Some(Err(_))) }
}

/// Whether to offer "Keep it until TMOP closes" after *Store* gave `e`: the store could not take the key. Not when
/// the key itself is no good.
pub fn offer_memory(kind: Option<StoreKind>, e: KeyError) -> bool {
    use KeyError::*;
    kind == Some(StoreKind::System) && matches!(e, NoStore | Refused | Unconfirmed | OldKeyGone | TimedOut | Unreadable | Failed(_))
}

/// Where keys are kept in memory by the person's choice, and what may be behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Memory {
    NotChosen,
    /// The store of the system said that it has no key for this address.
    Chosen,
    /// It may have one. This TMOP does not ask it any more.
    ChosenOverAnother,
}

/// Whether there is a key and where.
pub fn key_line(kind: Option<StoreKind>, has: Has, work: Option<Work>, memory: Memory) -> Line {
    let mut line = key_words(kind, has, work, memory != Memory::NotChosen);
    if memory == Memory::ChosenOverAnother && work.is_none() {
        line.tone = Tone::Warn;
        line.text.push_str(" An earlier key for this address may still be in the key store of this system. TMOP would use it again after a restart, and it can be removed here then.");
    }
    line
}

fn key_words(kind: Option<StoreKind>, has: Has, work: Option<Work>, chosen: bool) -> Line {
    match (work, kind, has) {
        (Some(Work::Look), ..) => line(Tone::Plain, "Asking the key store. It may want you to unlock it."),
        (Some(Work::Set), ..) => line(Tone::Plain, "Storing the key. The key store may want you to unlock it."),
        (Some(Work::Remove), ..) => line(Tone::Plain, "Removing the key. The key store may want you to unlock it."),
        (None, None, _) | (None, _, None) => line(Tone::Plain, "The key store has not been asked yet."),
        (None, Some(StoreKind::Environment), Some(Ok(_))) => line(Tone::Good, "The key comes from the environment variable TMOP_ASSISTANT_KEY and can only be changed there. It belongs to no address: TMOP uses it for the one above, but never over plain http to the internet."),
        (None, Some(StoreKind::Environment), Some(Err(_))) => line(Tone::Warn, "The environment variable TMOP_ASSISTANT_KEY is set, but what is in it cannot be a key. Correct it or take it away, then start TMOP again."),
        (None, Some(StoreKind::System), Some(Ok(true))) => line(Tone::Good, "A key for this address is in the key store of this system."),
        (None, Some(StoreKind::System), Some(Ok(false))) => line(Tone::Plain, "No key is stored for this address. Many models on a PC need none."),
        (None, Some(StoreKind::UntilClosed), Some(Ok(true))) if chosen => line(Tone::Good, "As you chose, the key is only in memory, until TMOP closes."),
        (None, Some(StoreKind::UntilClosed), Some(Ok(true))) => line(Tone::Good, "TMOP cannot reach a key store now. The key is only in memory, until TMOP closes."),
        (None, Some(StoreKind::UntilClosed), Some(Ok(false))) if chosen => line(Tone::Plain, "As you chose, a key you store is only kept in memory, until TMOP closes. There is none in memory for this address."),
        (None, Some(StoreKind::UntilClosed), Some(Ok(false))) => line(Tone::Plain, "TMOP cannot reach a key store now, so it cannot tell whether one has a key. A key you store here is kept in memory, until TMOP closes."),
        (None, Some(_), Some(Err(e))) => line(Tone::Warn, format!("It is not known whether there is a key for this address. {e}.")),
    }
}

/// What came of *Store* and *Remove*, when they failed.
pub fn key_trouble(work: Work, e: KeyError) -> String {
    match (work, e) {
        // These say themselves what became of the key.
        (_, KeyError::Unconfirmed | KeyError::OldKeyGone) => format!("{e}."),
        (Work::Set, e) => format!("The key was not stored. {e}."),
        (Work::Remove, e) => format!("The key was not removed. {e}."),
        (Work::Look, e) => format!("The key could not be read. {e}."),
    }
}

/// `id`: the address the last key that was seen belongs to.
pub fn key_elsewhere(id: &str) -> Line {
    line(Tone::Warn, format!("The stored key belongs to {id} and is not used for the address above. If this one needs a key, store it here."))
}

/// What to say about a key on its way to this address: `true` for a warning that must not be missed.
pub fn key_on_the_way(rule: KeyRule, has: Has) -> Option<(bool, String)> {
    match (rule, has) {
        (KeyRule::Allowed, _) => None,
        (KeyRule::Warn, Some(Ok(false))) => Some((true, "This address uses plain http. A key stored here would go over it, and others in your network could read it on the way.".into())),
        (KeyRule::Warn, _) => Some((true, format!("{}. An address with https:// avoids that.", crate::assistant::connect::KEY_IN_THE_OPEN))),
        (KeyRule::Refused, Some(Ok(false))) => Some((false, format!("{}.", BadEndpoint::KeyNotAllowed))),
        (KeyRule::Refused, _) => Some((true, format!("{}. Nothing is sent there while there is a key.", BadEndpoint::KeyNotAllowed))),
    }
}

// ---------------------------------------------------------------------------------------------
// The test.

pub const TEST_HINT: &str = "Asks the service for its models and then the model a few short, fixed, made-up questions, without a preview. Nothing about this PC is sent; a key, if there is one, goes with the questions. It can take minutes when the model has to be loaded first.";

/// Why the test cannot be started now; `Ok` when it can.
pub fn may_test(settings: &Assistant, has: Has, busy: bool) -> Result<(), String> {
    let address = match settings.effective() {
        Effective::On(address) => address,
        Effective::Off(why) => return Err(format!("{why}.")),
    };
    match has {
        _ if busy => Err("The key store is still busy.".into()),
        None => Err("The key store has not been asked yet.".into()),
        Some(Err(_)) => Err("First TMOP has to know whether there is a key (see above).".into()),
        Some(Ok(true)) if address.key_rule() == KeyRule::Refused => Err(format!("{}.", BadEndpoint::KeyNotAllowed)),
        Some(Ok(_)) => Ok(()),
    }
}

pub fn step_name(step: Step) -> &'static str {
    match step {
        Step::Models => "List of models",
        Step::Answer => "Simple answer",
        Step::Tool => "Use of a tool",
        Step::Json => "Answer as JSON",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum StepState {
    Waiting,
    Running,
    Ended(Outcome),
}

/// The result of one step. `has_key`: the test was made with a key.
pub fn step_line(step: Step, state: &StepState, address: &Address, has_key: bool) -> Line {
    let name = step_name(step);
    match state {
        StepState::Waiting => line(Tone::Plain, format!("{name}: waiting")),
        StepState::Running => line(Tone::Plain, format!("{name}: running\u{2026}")),
        StepState::Ended(Outcome::Passed(found)) => {
            let (tone, text) = found_words(*found);
            line(tone, format!("{name}: {text}"))
        }
        StepState::Ended(Outcome::Failed(trouble)) => line(Tone::Warn, format!("{name}: {}", trouble_words(step, trouble, address, has_key))),
        StepState::Ended(Outcome::NotRun(why)) => {
            let why = match why {
                Skipped::Cancelled => "cancelled",
                Skipped::NoModel => "no model is chosen",
                Skipped::NoConnection => "there was no connection",
                Skipped::NoAnswer => "the model gave no simple answer",
            };
            line(Tone::Plain, format!("{name}: not run, {why}"))
        }
    }
}

const THINKS_ANYWAY: &str = "The service accepted the request not to think, and the model still did";

fn found_words(found: Found) -> (Tone, String) {
    match found {
        Found::Models { count: 0, .. } => (Tone::Warn, "the service answered and names no model".into()),
        Found::Models { count, chosen: Some(false) } => (Tone::Warn, format!("{}, and the one you entered is not among them", counted(count as u64, "model", "models"))),
        Found::Models { count, .. } => (Tone::Good, format!("ok, {}", counted(count as u64, "model", "models"))),
        Found::Answer { as_asked, thought } => {
            let mut text = String::from("ok");
            if !as_asked {
                text.push_str(", but the answer was not the word TMOP asked for");
            }
            match thought {
                Thought::No => {}
                Thought::Yes => text.push_str(". The model thinks before it answers, which takes time and a part of its answer's length"),
                Thought::Anyway => text.push_str(&format!(". {THINKS_ANYWAY}")),
            }
            (Tone::Good, text)
        }
        Found::Tool => (Tone::Good, "ok".into()),
        Found::Json(OutputMode::Schema) => (Tone::Good, "ok, with a schema".into()),
        Found::Json(_) => (Tone::Good, "ok, without a schema, which the service does not take".into()),
    }
}

fn trouble_words(step: Step, trouble: &Trouble, address: &Address, has_key: bool) -> String {
    match trouble {
        Trouble::Request(f) if step == Step::Models => format!("could not be read. {}", failure_words(f, address, has_key)),
        Trouble::Request(f) => format!("failed. {}", failure_words(f, address, has_key)),
        Trouble::NoCall => "failed. The model answered without using the tool".into(),
        Trouble::WrongCall => "failed. The model did not use the tool as it was told".into(),
        Trouble::NotTheJson => "failed. The answer was not the JSON that was asked for".into(),
    }
}

/// How much of a text that TMOP did not write is shown with an error.
const FOREIGN_CHARS: usize = 200;

/// What the server or the model wrote in place of an answer, on a line of its own under a label: nothing checks it, so it
/// is never inside a sentence of TMOP.
pub fn foreign_words(f: &Failure) -> Option<Line> {
    let (who, text) = match f {
        Failure::Provider { error: ProviderError::Status { message: Some(m), .. }, .. } => ("server", m),
        Failure::Provider { error: ProviderError::Refused(m), .. } => ("model", m),
        _ => return None,
    };
    let words = make_visible(&text.split_whitespace().collect::<Vec<_>>().join(" "));
    let mut short: String = words.chars().take(FOREIGN_CHARS).collect();
    if short.len() < words.len() {
        short.push('\u{2026}');
    }
    (!short.is_empty()).then(|| line(Tone::Plain, format!("What the {who} wrote (TMOP did not check it): {short}")))
}

/// [`foreign_words`] of a step of the test.
pub fn step_foreign_words(state: &StepState) -> Option<Line> {
    match state {
        StepState::Ended(Outcome::Failed(Trouble::Request(f))) => foreign_words(f),
        _ => None,
    }
}

/// The reason of a failed request, with what can be done about it where TMOP can tell. In TMOP's words only: see
/// [`foreign_words`].
pub fn failure_words(f: &Failure, address: &Address, has_key: bool) -> String {
    let hint = match f {
        Failure::Provider { error: ProviderError::Status { status: 401 | 403, .. }, .. } => Some(if has_key { "The service may not accept the key".into() } else { "The service may need a key".to_string() }),
        Failure::Provider { error: ProviderError::Status { status: 404 | 405, .. } | ProviderError::NotJson | ProviderError::Shape(_), .. } => address_hint(address),
        Failure::Net(NetError::NoConnection) if address.place() == Place::ThisPc => Some("Is the program that runs the model started, and is the port right?".into()),
        _ => None,
    };
    let what = match f {
        // Its own words name two switches that this page does not have.
        Failure::Provider { error: ProviderError::CutOffEmpty { thought: true }, .. } => "The model used all of the token limit for thinking and gave no answer. The limit is maxTokens in the settings file".into(),
        Failure::Provider { error: ProviderError::Status { status, .. }, .. } => ProviderError::Status { status: *status, message: None }.to_string(),
        Failure::Provider { error: ProviderError::Refused(_), .. } => "The model refused to answer".into(),
        f => f.to_string(),
    };
    match hint {
        Some(hint) => format!("{what}. {hint}"),
        None => what,
    }
}

/// What the settings know from the last test (rule 198). `now` in seconds since 1970.
pub fn last_test(settings: &Assistant, now: u64) -> Line {
    let Some(p) = settings.known() else {
        return line(Tone::Plain, if settings.probe.at == 0 { "Nothing is known from a test yet." } else { "The last test result is for another address or model. Test this one before you use it." });
    };
    let part = |text: &str, at: u64| if at == 0 { text.to_string() } else { format!("{text} (from an earlier test, {})", when(at, now)) };
    let when = when(p.at, now);
    let thinking = if p.thinks_anyway { format!(" {THINKS_ANYWAY}.") } else { String::new() };
    if !p.answers {
        return line(Tone::Warn, format!("Known from tests, last result {when}: the model gave no answer.{thinking}"));
    }
    let tools = match p.tools {
        Some(true) => "it can use tools",
        Some(false) => "it cannot use tools",
        None => "it is not known whether it can use tools",
    };
    let json = match p.structured {
        Some(OutputMode::Schema) => "it answers in JSON with a schema",
        Some(OutputMode::JsonObject) => "it answers in JSON without a schema",
        Some(OutputMode::Described) => "it does not answer in JSON reliably",
        None => "it is not known whether it answers in JSON",
    };
    let (tools, json) = (part(tools, p.tools_at), part(json, p.structured_at));
    // Good is what one test found good.
    let all = p.tools_at == 0 && p.structured_at == 0 && p.tools == Some(true) && matches!(p.structured, Some(OutputMode::Schema | OutputMode::JsonObject));
    line(if all { Tone::Good } else { Tone::Plain }, format!("Known from tests, last result {when}: the model answers, {tools}, and {json}.{thinking}"))
}

/// How long ago. The file can say any time, also one that has not come yet.
fn when(at: u64, now: u64) -> String {
    let Some(ago) = now.checked_sub(at) else { return "at a time that is not known".into() };
    match ago {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} ago", counted(ago / 60, "minute", "minutes")),
        3600..=86_399 => format!("{} ago", counted(ago / 3600, "hour", "hours")),
        _ => format!("{} ago", counted(ago / 86_400, "day", "days")),
    }
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
