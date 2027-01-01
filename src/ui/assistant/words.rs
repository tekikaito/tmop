//! What Settings, Assistant says and offers. Pure: each function takes what is known and gives the words, so each
//! state can be tested without a window, a key store or a network. An error or something that is not known is
//! always said as that, never as "none" or "fine" (rule 201).

use crate::tr;
use crate::assistant::ask::Kind;
use crate::assistant::connect::NotReady;
use crate::i18n::{sentences, Lang};
use crate::assistant::address::{Address, BadAddress, KeyRule, Place};
use crate::assistant::config::{Assistant, Effective, Mode, Why};
use crate::assistant::keystore::{KeyError, StoreKind};
use crate::assistant::probe::{Found, Outcome, Skipped, Step, Thought, Trouble};
use crate::assistant::provider::{BadEndpoint, Failure, NetError, OutputMode, ProviderError};
use crate::mcp::pctext::make_visible;
use crate::snapshot::Privacy;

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

pub const MODES: [Mode; 3] = [Mode::Off, Mode::Local, Mode::Remote];

pub fn mode_name(lang: Lang, mode: Mode) -> &'static str {
    match mode {
        Mode::Off => tr!(lang, off),
        Mode::Local => tr!(lang, assistant_local),
        Mode::Remote => tr!(lang, assistant_remote),
    }
}


/// A program that runs a model on this PC: the word in the settings, its name, the address it has unless it is
/// told otherwise. The one of llama.cpp is in its documentation (tools/server/README.md, read on 27 Dec 2026).
pub const PRESETS: [(&str, &str, &str); 3] = [("ollama", "Ollama", "http://localhost:11434/v1"), ("lm-studio", "LM Studio", "http://localhost:1234/v1"), ("llama-cpp", "llama.cpp server", "http://localhost:9931/v1")];

/// The levels in the words that the README has for `--privacy=`.
pub fn privacy_words(lang: Lang, level: Privacy) -> (&'static str, &'static str) {
    match level {
        Privacy::Numbers => (tr!(lang, privacy_numbers), tr!(lang, privacy_numbers_what)),
        Privacy::Names => (tr!(lang, privacy_names), tr!(lang, privacy_names_what)),
        Privacy::Paths => (tr!(lang, privacy_paths), tr!(lang, privacy_paths_what)),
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
fn wrong_ending(lang: Lang, address: &Address) -> Option<String> {
    let url = address.as_str();
    let end = ENDINGS.into_iter().find(|e| split(address).1.ends_with(e))?;
    Some(tr!(lang, address_leave_out, ending = end.to_string(), address = url[..url.len() - end.len()].to_string()))
}

/// Whether a part of the path is a version, as `v1` or `v1beta`.
fn has_version(address: &Address) -> bool {
    split(address).1.split('/').any(|p| p.strip_prefix('v').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())))
}

/// What may be wrong with an address at which something else answered.
fn address_hint(lang: Lang, address: &Address) -> Option<String> {
    wrong_ending(lang, address).or_else(|| (!has_version(address)).then(|| tr!(lang, address_needs_v1, address = (split(address).0).to_string())))
}

/// A name that people give to a computer at home. TMOP asks no name server, so it counts as the internet.
fn looks_near(host: &str) -> bool {
    !host.contains(['.', '[']) || [".local", ".lan", ".home", ".internal", ".home.arpa", ".fritz.box"].iter().any(|e| host.ends_with(e))
}

/// What is under the address field for the text in it. Nothing of a refused text is repeated: it could have a key
/// in it.
pub fn address_lines(lang: Lang, text: &str, mode: Mode) -> Vec<Line> {
    let address = match Address::parse(text.trim()) {
        Ok(a) => a,
        Err(BadAddress::Empty) => return vec![line(Tone::Plain, tr!(lang, address_enter))],
        Err(why) => return vec![line(Tone::Warn, refused_address(lang, text, why))],
    };
    let mut out = Vec::new();
    let place = address.place();
    out.push(match place {
        Place::ThisPc => line(Tone::Plain, tr!(lang, address_on_this_pc, host = address.host())),
        Place::YourNetwork => line(Tone::Plain, tr!(lang, address_in_your_network, host = address.host())),
        Place::Internet => line(Tone::Plain, tr!(lang, address_on_the_internet, host = address.host())),
    });
    if place == Place::Internet && looks_near(address.host()) {
        out.push(line(Tone::Plain, tr!(lang, address_no_lookup)));
    }
    if mode == Mode::Local && place != Place::ThisPc {
        out.push(line(Tone::Warn, sentences(lang, why_text(lang, &Why::NotThisPc(place)), tr!(lang, address_choose_mode, mode = mode_name(lang, Mode::Remote)))));
    }
    if let Some(ending) = wrong_ending(lang, &address) {
        out.push(line(Tone::Warn, ending));
    } else if split(&address).1.is_empty() {
        out.extend(address_hint(lang, &address).map(|h| line(Tone::Plain, h)));
    }
    out
}

fn refused_address(lang: Lang, text: &str, why: BadAddress) -> String {
    match why {
        BadAddress::Unspecified => {
            // Shown only as the checked form of what comes out.
            let here = Address::parse(&text.trim().replacen("0.0.0.0", "localhost", 1).replacen("[::]", "localhost", 1));
            let here = here.as_ref().map_or("localhost", Address::as_str);
            sentences(lang, bad_address(lang, why), tr!(lang, address_use, address = here))
        }
        BadAddress::Query => sentences(lang, bad_address(lang, why), tr!(lang, address_query_services)),
        why => bad_address(lang, why).into(),
    }
}

// ---------------------------------------------------------------------------------------------
// The errors. What the assistant's own code calls them is English everywhere; here they have the words of the page.

pub fn bad_address(lang: Lang, e: BadAddress) -> &'static str {
    match e {
        BadAddress::Empty => tr!(lang, bad_address_empty),
        BadAddress::TooLong => tr!(lang, bad_address_too_long),
        BadAddress::Characters => tr!(lang, bad_address_characters),
        BadAddress::WhiteSpaceAround => tr!(lang, bad_address_white_space_around),
        BadAddress::NoScheme => tr!(lang, bad_address_no_scheme),
        BadAddress::Scheme => tr!(lang, bad_address_scheme),
        BadAddress::UserInfo => tr!(lang, bad_address_user_info),
        BadAddress::Query => tr!(lang, bad_address_query),
        BadAddress::Fragment => tr!(lang, bad_address_fragment),
        BadAddress::Host => tr!(lang, bad_address_host),
        BadAddress::Ipv4 => tr!(lang, bad_address_ipv4),
        BadAddress::Ipv6 => tr!(lang, bad_address_ipv6),
        BadAddress::Ipv4InIpv6 => tr!(lang, bad_address_ipv4_in_ipv6),
        BadAddress::Unspecified => tr!(lang, bad_address_unspecified),
        BadAddress::NotOneComputer => tr!(lang, bad_address_not_one_computer),
        BadAddress::Port => tr!(lang, bad_address_port),
        BadAddress::Path => tr!(lang, bad_address_path),
    }
}

/// Why the assistant is off.
pub fn why_text(lang: Lang, why: &Why) -> &'static str {
    match why {
        Why::SwitchedOff => tr!(lang, assistant_is_off),
        Why::NoAddress => bad_address(lang, BadAddress::Empty),
        Why::BadAddress(e) => bad_address(lang, *e),
        Why::NotThisPc(_) => tr!(lang, address_not_this_pc),
    }
}

pub fn key_error(lang: Lang, e: KeyError) -> String {
    match e {
        KeyError::NoStore => tr!(lang, key_error_no_store).into(),
        KeyError::Refused => tr!(lang, key_error_refused).into(),
        KeyError::FromEnvironment => tr!(lang, key_error_from_environment).into(),
        KeyError::BadAddress => tr!(lang, key_error_bad_address).into(),
        KeyError::BadKey => tr!(lang, key_error_bad_key).into(),
        KeyError::Unreadable => tr!(lang, key_error_unreadable).into(),
        KeyError::TimedOut => tr!(lang, key_error_timed_out).into(),
        KeyError::Unconfirmed => tr!(lang, key_error_unconfirmed).into(),
        KeyError::OldKeyGone => tr!(lang, key_error_old_key_gone).into(),
        KeyError::Failed(code) => tr!(lang, key_error_failed, code = code.to_string()),
    }
}

pub fn bad_endpoint(lang: Lang, e: BadEndpoint) -> &'static str {
    match e {
        BadEndpoint::Model => tr!(lang, endpoint_model),
        BadEndpoint::Key => tr!(lang, endpoint_key),
        BadEndpoint::KeyNotAllowed => tr!(lang, endpoint_key_not_allowed),
    }
}

pub fn not_ready(lang: Lang, why: &NotReady) -> String {
    match why {
        NotReady::Off(why) => why_text(lang, why).into(),
        NotReady::KeyStore(e) => key_error(lang, *e),
        NotReady::Endpoint(e) => bad_endpoint(lang, *e).into(),
    }
}

fn net_error(lang: Lang, e: &NetError) -> &'static str {
    match e {
        NetError::Cancelled => tr!(lang, net_error_cancelled),
        NetError::NotSent => tr!(lang, net_error_not_sent),
        NetError::NoConnection => tr!(lang, net_error_no_connection),
        NetError::TimedOut => tr!(lang, net_error_timed_out),
        NetError::Interrupted => tr!(lang, net_error_interrupted),
        NetError::NotHttp => tr!(lang, net_error_not_http),
        NetError::NoCurl => tr!(lang, net_error_no_curl),
        NetError::TooLarge => tr!(lang, answer_too_large),
    }
}

/// In TMOP's words only: what the server or the model wrote is left out, see [`foreign_words`].
fn answer_error(lang: Lang, e: &ProviderError) -> String {
    match e {
        ProviderError::Status { status, .. } => tr!(lang, answer_status, status = status.to_string()),
        ProviderError::TooLarge => tr!(lang, answer_too_large).into(),
        ProviderError::NotJson => tr!(lang, answer_not_json).into(),
        ProviderError::Shape(what) => tr!(lang, answer_shape, what = *what),
        // Its own words name two switches that this page does not have.
        ProviderError::CutOffEmpty { thought: true } => tr!(lang, answer_all_thinking).into(),
        ProviderError::CutOffEmpty { thought: false } => tr!(lang, answer_cut_off).into(),
        ProviderError::Empty => tr!(lang, answer_empty).into(),
        ProviderError::Refused(_) => tr!(lang, answer_refused).into(),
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
pub fn key_line(lang: Lang, kind: Option<StoreKind>, has: Has, work: Option<Work>, memory: Memory) -> Line {
    let mut line = key_words(lang, kind, has, work, memory != Memory::NotChosen);
    if memory == Memory::ChosenOverAnother && work.is_none() {
        line.tone = Tone::Warn;
        line.text = crate::i18n::in_a_row([line.text.as_str(), tr!(lang, key_earlier)]);
    }
    line
}

fn key_words(lang: Lang, kind: Option<StoreKind>, has: Has, work: Option<Work>, chosen: bool) -> Line {
    match (work, kind, has) {
        (Some(Work::Look), ..) => line(Tone::Plain, tr!(lang, key_asking)),
        (Some(Work::Set), ..) => line(Tone::Plain, tr!(lang, key_storing)),
        (Some(Work::Remove), ..) => line(Tone::Plain, tr!(lang, key_removing)),
        (None, None, _) | (None, _, None) => line(Tone::Plain, tr!(lang, key_not_asked)),
        (None, Some(StoreKind::Environment), Some(Ok(_))) => line(Tone::Good, tr!(lang, key_from_environment)),
        (None, Some(StoreKind::Environment), Some(Err(_))) => line(Tone::Warn, tr!(lang, key_environment_bad)),
        (None, Some(StoreKind::System), Some(Ok(true))) => line(Tone::Good, tr!(lang, key_in_store)),
        (None, Some(StoreKind::System), Some(Ok(false))) => line(Tone::Plain, tr!(lang, key_none)),
        (None, Some(StoreKind::UntilClosed), Some(Ok(true))) if chosen => line(Tone::Good, tr!(lang, key_in_memory_chosen)),
        (None, Some(StoreKind::UntilClosed), Some(Ok(true))) => line(Tone::Good, tr!(lang, key_in_memory)),
        (None, Some(StoreKind::UntilClosed), Some(Ok(false))) if chosen => line(Tone::Plain, tr!(lang, key_none_in_memory_chosen)),
        (None, Some(StoreKind::UntilClosed), Some(Ok(false))) => line(Tone::Plain, tr!(lang, key_none_in_memory)),
        (None, Some(_), Some(Err(e))) => line(Tone::Warn, tr!(lang, key_not_known, error = key_error(lang, e))),
    }
}

/// What came of *Store* and *Remove*, when they failed.
pub fn key_trouble(lang: Lang, work: Work, e: KeyError) -> String {
    let error = key_error(lang, e);
    match (work, e) {
        // These say themselves what became of the key.
        (_, KeyError::Unconfirmed | KeyError::OldKeyGone) => format!("{error}."),
        (Work::Set, _) => tr!(lang, key_not_stored, error = error),
        (Work::Remove, _) => tr!(lang, key_not_removed, error = error),
        (Work::Look, _) => tr!(lang, key_not_read, error = error),
    }
}

/// `id`: the address the last key that was seen belongs to.
pub fn key_elsewhere(lang: Lang, id: &str) -> Line {
    line(Tone::Warn, tr!(lang, key_elsewhere, address = id.to_string()))
}

/// What to say about a key on its way to this address: `true` for a warning that must not be missed.
pub fn key_on_the_way(lang: Lang, rule: KeyRule, has: Has) -> Option<(bool, String)> {
    match (rule, has) {
        (KeyRule::Allowed, _) => None,
        (KeyRule::Warn, Some(Ok(false))) => Some((true, tr!(lang, key_would_be_open).into())),
        (KeyRule::Warn, _) => Some((true, tr!(lang, key_in_the_open).into())),
        (KeyRule::Refused, Some(Ok(false))) => Some((false, format!("{}.", bad_endpoint(lang, BadEndpoint::KeyNotAllowed)))),
        (KeyRule::Refused, _) => Some((true, sentences(lang, bad_endpoint(lang, BadEndpoint::KeyNotAllowed), tr!(lang, key_blocks_sending)))),
    }
}

// ---------------------------------------------------------------------------------------------
// The test.


/// Which other request runs: one at a time, whoever asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Running {
    Question(Kind),
    /// A cancelled one that has not ended yet.
    Ending,
}

/// Why the test cannot be started now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CannotTest {
    Off(Why),
    KeyNotAllowed,
    StoreBusy,
    StoreNotAsked,
    KeyNotKnown,
    Running(Running),
}

/// Whether the test can be started now, as far as the settings and the key go.
pub fn may_test(settings: &Assistant, has: Has, busy: bool) -> Result<(), CannotTest> {
    let address = match settings.effective() {
        Effective::On(address) => address,
        Effective::Off(why) => return Err(CannotTest::Off(why)),
    };
    match has {
        _ if busy => Err(CannotTest::StoreBusy),
        None => Err(CannotTest::StoreNotAsked),
        Some(Err(_)) => Err(CannotTest::KeyNotKnown),
        Some(Ok(true)) if address.key_rule() == KeyRule::Refused => Err(CannotTest::KeyNotAllowed),
        Some(Ok(_)) => Ok(()),
    }
}

pub fn cannot_test(lang: Lang, why: &CannotTest) -> String {
    match why {
        CannotTest::Off(why) => format!("{}.", why_text(lang, why)),
        CannotTest::KeyNotAllowed => format!("{}.", bad_endpoint(lang, BadEndpoint::KeyNotAllowed)),
        CannotTest::StoreBusy => tr!(lang, key_store_busy).into(),
        CannotTest::StoreNotAsked => tr!(lang, key_not_asked).into(),
        CannotTest::KeyNotKnown => tr!(lang, test_needs_key_known).into(),
        CannotTest::Running(r) => running_text(lang, *r).into(),
    }
}

pub fn running_text(lang: Lang, running: Running) -> &'static str {
    match running {
        Running::Question(Kind::Cleanup) => tr!(lang, still_asking_candidates),
        Running::Question(Kind::Findings) => tr!(lang, still_asking_findings),
        Running::Ending => tr!(lang, still_ending),
    }
}

/// Why a test ended without results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Its thread is gone.
    Lost,
    /// Nothing was sent.
    NotReady(NotReady),
}

pub fn ended_text(lang: Lang, ended: &Ended) -> String {
    match ended {
        Ended::Lost => tr!(lang, test_lost).into(),
        Ended::NotReady(why) => tr!(lang, test_not_sent, reason = not_ready(lang, why)),
    }
}

pub fn step_name(lang: Lang, step: Step) -> &'static str {
    match step {
        Step::Models => tr!(lang, step_list),
        Step::Answer => tr!(lang, step_answer),
        Step::Tool => tr!(lang, step_tool),
        Step::Json => tr!(lang, step_json),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum StepState {
    Waiting,
    Running,
    Ended(Outcome),
}

/// The result of one step. `has_key`: the test was made with a key.
pub fn step_line(lang: Lang, step: Step, state: &StepState, address: &Address, has_key: bool) -> Line {
    let name = step_name(lang, step);
    match state {
        StepState::Waiting => line(Tone::Plain, format!("{name}: {}", tr!(lang, step_waiting))),
        StepState::Running => line(Tone::Plain, format!("{name}: {}", tr!(lang, step_running))),
        StepState::Ended(Outcome::Passed(found)) => {
            let (tone, text) = found_words(lang, *found);
            line(tone, format!("{name}: {text}"))
        }
        StepState::Ended(Outcome::Failed(trouble)) => line(Tone::Warn, format!("{name}: {}", trouble_words(lang, step, trouble, address, has_key))),
        StepState::Ended(Outcome::NotRun(why)) => {
            let why = match why {
                Skipped::Cancelled => tr!(lang, step_not_run_cancelled),
                Skipped::NoModel => tr!(lang, step_not_run_no_model),
                Skipped::NoConnection => tr!(lang, step_not_run_no_connection),
                Skipped::NoAnswer => tr!(lang, step_not_run_no_answer),
            };
            line(Tone::Plain, format!("{name}: {why}"))
        }
    }
}

fn found_words(lang: Lang, found: Found) -> (Tone, String) {
    match found {
        Found::Models { count: 0, .. } => (Tone::Warn, tr!(lang, step_no_models).into()),
        Found::Models { count, chosen: Some(false) } => (Tone::Warn, tr!(lang, step_models_not_chosen, n = count as u64)),
        Found::Models { count, .. } => (Tone::Good, tr!(lang, step_models, n = count as u64)),
        Found::Answer { as_asked, thought } => {
            let text = if as_asked { tr!(lang, step_ok) } else { tr!(lang, step_other_word) };
            let text = match thought {
                Thought::No => text.into(),
                Thought::Yes => sentences(lang, text, tr!(lang, model_thinks)),
                Thought::Anyway => sentences(lang, text, tr!(lang, model_thinks_anyway)),
            };
            (Tone::Good, text)
        }
        Found::Tool => (Tone::Good, tr!(lang, step_ok).into()),
        Found::Json(OutputMode::Schema) => (Tone::Good, tr!(lang, step_json_schema).into()),
        Found::Json(_) => (Tone::Good, tr!(lang, step_json_plain).into()),
    }
}

fn trouble_words(lang: Lang, step: Step, trouble: &Trouble, address: &Address, has_key: bool) -> String {
    match trouble {
        Trouble::Request(f) if step == Step::Models => tr!(lang, step_not_read, reason = failure_words(lang, f, address, has_key)),
        Trouble::Request(f) => tr!(lang, step_failed, reason = failure_words(lang, f, address, has_key)),
        Trouble::NoCall => tr!(lang, step_no_call).into(),
        Trouble::WrongCall => tr!(lang, step_wrong_call).into(),
        Trouble::NotTheJson => tr!(lang, step_not_the_json).into(),
    }
}

/// How much of a text that TMOP did not write is shown with an error.
const FOREIGN_CHARS: usize = 200;

/// What the server or the model wrote in place of an answer, on a line of its own under a label: nothing checks it, so it
/// is never inside a sentence of TMOP.
pub fn foreign_words(lang: Lang, f: &Failure) -> Option<Line> {
    let (of_the_server, text) = match f {
        Failure::Provider { error: ProviderError::Status { message: Some(m), .. }, .. } => (true, m),
        Failure::Provider { error: ProviderError::Refused(m), .. } => (false, m),
        _ => return None,
    };
    let words = make_visible(&text.split_whitespace().collect::<Vec<_>>().join(" "));
    let mut short: String = words.chars().take(FOREIGN_CHARS).collect();
    if short.len() < words.len() {
        short.push('\u{2026}');
    }
    (!short.is_empty()).then(|| line(Tone::Plain, if of_the_server { tr!(lang, server_wrote, text = short) } else { tr!(lang, model_wrote, text = short) }))
}

/// [`foreign_words`] of a step of the test.
pub fn step_foreign_words(lang: Lang, state: &StepState) -> Option<Line> {
    match state {
        StepState::Ended(Outcome::Failed(Trouble::Request(f))) => foreign_words(lang, f),
        _ => None,
    }
}

/// The reason of a failed request, with what can be done about it where TMOP can tell. In TMOP's words only: see
/// [`foreign_words`].
pub fn failure_words(lang: Lang, f: &Failure, address: &Address, has_key: bool) -> String {
    let hint = match f {
        Failure::Provider { error: ProviderError::Status { status: 401 | 403, .. }, .. } => Some(if has_key { tr!(lang, service_refuses_key).into() } else { tr!(lang, service_needs_key).into() }),
        Failure::Provider { error: ProviderError::Status { status: 404 | 405, .. } | ProviderError::NotJson | ProviderError::Shape(_), .. } => address_hint(lang, address),
        Failure::Net(NetError::NoConnection) if address.place() == Place::ThisPc => Some(tr!(lang, is_it_started).into()),
        _ => None,
    };
    let what = match f {
        Failure::Net(e) => net_error(lang, e).to_string(),
        Failure::Provider { error, .. } => answer_error(lang, error),
    };
    match hint {
        Some(hint) => sentences(lang, what, hint),
        None => what,
    }
}

/// What the settings know from the last test (rule 198). `now` in seconds since 1970.
pub fn last_test(lang: Lang, settings: &Assistant, now: u64) -> Line {
    let Some(p) = settings.known() else {
        return line(Tone::Plain, if settings.probe.at == 0 { tr!(lang, test_none) } else { tr!(lang, test_of_another) });
    };
    let part = |text: &str, at: u64| if at == 0 { text.to_string() } else { tr!(lang, test_part_earlier, part = text, when = when(lang, at, now)) };
    let when = when(lang, p.at, now);
    let thinking = if p.thinks_anyway { format!(" {}.", tr!(lang, model_thinks_anyway)) } else { String::new() };
    if !p.answers {
        return line(Tone::Warn, format!("{}{thinking}", tr!(lang, test_no_answer, when = when)));
    }
    let tools = match p.tools {
        Some(true) => tr!(lang, can_use_tools),
        Some(false) => tr!(lang, cannot_use_tools),
        None => tr!(lang, tools_not_known),
    };
    let json = match p.structured {
        Some(OutputMode::Schema) => tr!(lang, json_schema),
        Some(OutputMode::JsonObject) => tr!(lang, json_plain),
        Some(OutputMode::Described) => tr!(lang, json_unreliable),
        None => tr!(lang, json_not_known),
    };
    let (tools, json) = (part(tools, p.tools_at), part(json, p.structured_at));
    // Good is what one test found good.
    let all = p.tools_at == 0 && p.structured_at == 0 && p.tools == Some(true) && matches!(p.structured, Some(OutputMode::Schema | OutputMode::JsonObject));
    line(if all { Tone::Good } else { Tone::Plain }, format!("{}{thinking}", tr!(lang, test_known, when = when, tools = tools, json = json)))
}

/// How long ago. The file can say any time, also one that has not come yet.
fn when(lang: Lang, at: u64, now: u64) -> String {
    let Some(ago) = now.checked_sub(at) else { return tr!(lang, time_not_known).into() };
    match ago {
        0..=59 => tr!(lang, just_now).into(),
        60..=3599 => tr!(lang, minutes_ago, n = ago / 60),
        3600..=86_399 => tr!(lang, hours_ago, n = ago / 3600),
        _ => tr!(lang, days_ago, n = ago / 86_400),
    }
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
