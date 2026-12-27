//! The Test of Settings, Assistant (#342): four steps that find out what the service and the model at the address
//! of the settings can do. Rules 197 and 198.
//!
//! Everything it sends is fixed, made-up text ([`ASK_OK`], [`ASK_TOOL`], [`ASK_JSON`] and [`tool`]), so nothing
//! about this PC is in it. It goes the way of every request ([`super::connect`]): nothing is sent while the
//! assistant is off, when the address is refused or when a key may not go there.
//!
//! What it finds out is what a later request needs to know ([`Probe`]):
//! - `reasoning_effort: "none"`. A model that thinks can use up all tokens of its answer with it (seen with qwen3
//!   on Ollama), and this switches it off there. Other services answer 400 to the field or to the word. So it is
//!   tried first and left out when it is refused, and what worked is saved.
//! - the name of the token limit, as OpenAI's reasoning models refuse the older one.
//! - tools, and the strictest answer format that gave the JSON asked for.

use super::config::{Assistant, Probe, SavedAddress};
use super::connect::{service, Connection, NotReady, Service};
use super::keystore::KeyStore;
use super::provider::{Adapter, Capabilities, ChatRequest, ChatResponse, Effort, Failure, Message, NetError, Output, OutputMode, ProviderError, TokenField, ToolSpec, Transport};
use crate::mcp::Cancel;
use serde_json::{json, Map, Value};

pub const ASK_OK: &str = "Reply with OK and nothing else.";
pub const ASK_TOOL: &str = "Call the tool tmop_test with the word \"hello\". Do not answer in words.";
pub const ASK_JSON: &str = "Answer with a JSON object that has one field, \"ok\", with the value true. Answer with the JSON only.";
const TOOL: &str = "tmop_test";

/// The steps, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The list of models. The others do not need it.
    Models,
    /// Any answer at all.
    Answer,
    /// A call of a made-up tool, with arguments that can be read.
    Tool,
    /// An answer in a JSON schema, or in plain JSON mode when the service refuses a schema.
    Json,
}

impl Step {
    pub const ALL: [Step; 4] = [Step::Models, Step::Answer, Step::Tool, Step::Json];
}

/// How a step ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Passed(Found),
    Failed(Trouble),
    NotRun(Skipped),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// `chosen`: the model of the settings is in the list; `None` when none is chosen.
    Models { count: usize, chosen: Option<bool> },
    /// `as_asked`: the answer has the word it was asked for. `thought`: the model thought first.
    Answer { as_asked: bool, thought: bool },
    Tool,
    Json(OutputMode),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    Request(Failure),
    /// There was an answer, but no call of a tool.
    NoCall,
    /// It called something else, or with arguments that are not the ones of the tool.
    WrongCall,
    /// There was an answer, but not the JSON asked for.
    NotTheJson,
}

/// Why a step did not run. That is no result: nothing is known then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skipped {
    Cancelled,
    NoModel,
    /// The step before could not reach the service at all.
    NoConnection,
    /// The model did not answer the simple question.
    NoAnswer,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The key was read, or there is none.
    Ready { has_key: bool },
    Began(Step),
    Ended(Step, Outcome),
}

/// What a test found out.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// `None`: the list could not be read.
    pub models: Option<Vec<String>>,
    /// For the settings. `None` when the model was not asked or the test was cancelled: what was known stays.
    pub probe: Option<Probe>,
}

fn tool() -> ToolSpec {
    let parameters = json!({"type": "object", "properties": {"word": {"type": "string"}}, "required": ["word"], "additionalProperties": false});
    ToolSpec { name: TOOL.into(), description: "A test. It takes a word and does nothing.".into(), parameters }
}

fn schema() -> Value {
    json!({"type": "object", "properties": {"ok": {"type": "boolean"}}, "required": ["ok"], "additionalProperties": false})
}

/// Runs the test and tells each step as it begins and ends. Blocks for minutes, so never from the thread of the
/// window. `now`: the time for the result, in seconds since 1970, asked at the end.
pub fn run(settings: &Assistant, store: &dyn KeyStore, transport: &dyn Transport, adapter: &dyn Adapter, cancel: &Cancel, now: &dyn Fn() -> u64, tell: &mut dyn FnMut(Event)) -> Result<Report, NotReady> {
    let service = service(settings, store, transport)?;
    tell(Event::Ready { has_key: service.has_key() });
    let mut report = Report { models: None, probe: None };
    let mut probe = Probe { base_url: SavedAddress::Checked(address(settings)?), model: settings.model.clone(), ..Default::default() };
    // Why the steps from here on do not run.
    let mut skip = None;
    for step in Step::ALL {
        if step != Step::Models && settings.model.trim().is_empty() {
            skip = skip.or(Some(Skipped::NoModel));
        }
        if cancel.is_cancelled() {
            skip = Some(Skipped::Cancelled);
        }
        if let Some(why) = skip {
            tell(Event::Ended(step, Outcome::NotRun(why)));
            continue;
        }
        tell(Event::Began(step));
        let asker = Asker { service: &service, settings, adapter, cancel };
        let outcome = match step {
            Step::Models => service.models(adapter, cancel).map_err(Trouble::Request).map(|list| {
                let chosen = (!settings.model.is_empty()).then(|| list.contains(&settings.model));
                let count = list.len();
                report.models = Some(list);
                Found::Models { count, chosen }
            }),
            Step::Answer => asker.answer(&mut probe),
            Step::Tool => asker.tool(&mut probe),
            Step::Json => asker.json(&mut probe),
        };
        let outcome = match outcome {
            Ok(found) => Outcome::Passed(found),
            Err(Trouble::Request(Failure::Net(NetError::Cancelled))) => Outcome::NotRun(Skipped::Cancelled),
            Err(trouble) => {
                skip = after(step, &trouble);
                Outcome::Failed(trouble)
            }
        };
        tell(Event::Ended(step, outcome));
        if step == Step::Answer && skip != Some(Skipped::NoConnection) {
            report.probe = Some(probe.clone());
        }
    }
    // A cancelled test may have left out what the model can do, so nothing is learned from it.
    report.probe = report.probe.filter(|_| !cancel.is_cancelled() && skip != Some(Skipped::NoModel)).map(|_| Probe { at: now(), ..probe });
    Ok(report)
}

fn address(settings: &Assistant) -> Result<super::address::Address, NotReady> {
    match settings.effective() {
        super::config::Effective::On(a) => Ok(a.clone()),
        super::config::Effective::Off(why) => Err(NotReady::Off(why)),
    }
}

/// Whether the steps after this trouble are left out: with no connection each would only wait again, and
/// a model that gives no simple answer has nothing to show in the others. A list that a service does not give
/// says nothing about its model.
fn after(step: Step, trouble: &Trouble) -> Option<Skipped> {
    match (step, trouble) {
        (_, Trouble::Request(Failure::Net(NetError::NoConnection | NetError::NotSent | NetError::NoCurl | NetError::NotHttp))) => Some(Skipped::NoConnection),
        (Step::Answer, _) => Some(Skipped::NoAnswer),
        _ => None,
    }
}

/// Whether the service says that it does not take the request as it is written, so that another form may do.
fn refused(e: &Failure) -> bool {
    matches!(e, Failure::Provider { error: ProviderError::Status { status: 400 | 422, .. }, .. })
}

struct Asker<'a, 's> {
    service: &'a Service<'s>,
    settings: &'a Assistant,
    adapter: &'a dyn Adapter,
    cancel: &'a Cancel,
}

impl Asker<'_, '_> {
    fn ask(&self, text: &str, tools: Vec<ToolSpec>, output: Output, capabilities: Capabilities, effort: Option<Effort>) -> Result<ChatResponse, Failure> {
        let request = ChatRequest { messages: vec![Message::User(text.into())], tools, output, max_tokens: self.settings.max_tokens, effort, temperature: None };
        // The model is there and the key was taken once already, so this gives no reason.
        let connection: Connection = self.service.connection(&self.settings.model, capabilities).map_err(|_| Failure::Net(NetError::NotSent))?;
        connection.question(self.adapter, &request).send(1, self.cancel)
    }

    /// Tries the four forms of a request until the service takes one.
    fn answer(&self, probe: &mut Probe) -> Result<Found, Trouble> {
        let mut last = Failure::Net(NetError::NotSent);
        for (token_field, effort) in [(TokenField::MaxTokens, Some(Effort::Off)), (TokenField::MaxTokens, None), (TokenField::MaxCompletionTokens, Some(Effort::Off)), (TokenField::MaxCompletionTokens, None)] {
            match self.ask(ASK_OK, Vec::new(), Output::Text, Capabilities { token_field, ..Default::default() }, effort) {
                Ok(r) => {
                    (probe.answers, probe.token_field, probe.no_thinking) = (!r.content.is_empty(), token_field, effort.is_some());
                    // Without a word there is only a call of a tool that was never offered.
                    return if probe.answers { Ok(Found::Answer { as_asked: r.content.to_ascii_uppercase().contains("OK"), thought: r.thought }) } else { Err(Trouble::WrongCall) };
                }
                Err(e) if refused(&e) => last = e,
                Err(e) => return Err(Trouble::Request(e)),
            }
        }
        Err(Trouble::Request(last))
    }

    fn tool(&self, probe: &mut Probe) -> Result<Found, Trouble> {
        let r = self.ask(ASK_TOOL, vec![tool()], Output::Text, Capabilities { tools: true, ..probe.capabilities() }, probe.effort()).map_err(Trouble::Request)?;
        if r.tool_calls.is_empty() {
            return Err(Trouble::NoCall);
        }
        let good = |c: &super::provider::ToolCall| c.name == TOOL && c.arguments.as_ref().is_ok_and(|a| a.get("word").is_some_and(Value::is_string));
        probe.tools = r.tool_calls.iter().all(good);
        if probe.tools { Ok(Found::Tool) } else { Err(Trouble::WrongCall) }
    }

    /// Leaves [`OutputMode::Described`] when neither format gave the JSON.
    fn json(&self, probe: &mut Probe) -> Result<Found, Trouble> {
        let with = |output| self.ask(ASK_JSON, Vec::new(), output, probe.capabilities(), probe.effort());
        let (mode, answer) = match with(Output::Schema { name: TOOL, schema: schema() }) {
            Err(e) if refused(&e) => (OutputMode::JsonObject, with(Output::JsonObject)),
            answer => (OutputMode::Schema, answer),
        };
        let r = answer.map_err(Trouble::Request)?;
        let read = serde_json::from_str::<Map<String, Value>>(&r.content).ok();
        if !read.is_some_and(|o| o.get("ok").is_some_and(Value::is_boolean)) {
            return Err(Trouble::NotTheJson);
        }
        probe.structured = mode;
        Ok(Found::Json(mode))
    }
}

#[cfg(test)]
mod tests {
    use super::super::address::BadAddress;
    use super::super::config::{Mode, Why};
    use super::super::keystore::{KeyError, KeyId, MemoryStore, StoreKind};
    use super::super::openai::OpenAiChat;
    use super::super::provider::{BadEndpoint, Incoming, Secret};
    use super::super::tests::{answer as said, ScriptedTransport, KEY};
    use super::*;

    const HERE: &str = "http://localhost:11434/v1";
    const NOW: u64 = 1_800_000_000;

    type Answers = Vec<Result<Incoming, NetError>>;

    fn settings(address: &str, model: &str) -> Assistant {
        Assistant { mode: Mode::Remote, base_url: SavedAddress::from_text(address), model: model.into(), ..Default::default() }
    }

    fn ok(body: impl Into<Vec<u8>>) -> Result<Incoming, NetError> {
        Ok(Incoming::new(200, body.into()))
    }

    fn status(status: u16, body: &str) -> Result<Incoming, NetError> {
        Ok(Incoming::new(status, body.into()))
    }

    fn list(names: &[&str]) -> Result<Incoming, NetError> {
        ok(json!({"object": "list", "data": names.iter().map(|n| json!({"id": n})).collect::<Vec<_>>()}).to_string())
    }

    fn words(text: &str) -> Result<Incoming, NetError> {
        ok(said(text.into(), "stop"))
    }

    fn call(name: &str, arguments: &str) -> Result<Incoming, NetError> {
        ok(json!({"choices": [{"finish_reason": "tool_calls", "message": {"content": "", "tool_calls": [{"id": "a", "type": "function", "function": {"name": name, "arguments": arguments}}]}}]}).to_string())
    }

    struct Ran {
        result: Result<Report, NotReady>,
        events: Vec<Event>,
        /// Path and body.
        sent: Vec<(String, Value)>,
    }

    impl Ran {
        fn outcomes(&self) -> Vec<Outcome> {
            self.events.iter().filter_map(|e| if let Event::Ended(_, o) = e { Some(o.clone()) } else { None }).collect()
        }
        fn probe(&self) -> Option<Probe> {
            self.result.as_ref().unwrap().probe.clone()
        }
    }

    fn go(settings: &Assistant, store: &dyn KeyStore, net: ScriptedTransport) -> Ran {
        let mut events = Vec::new();
        let result = run(settings, store, &net, &OpenAiChat, &Cancel::new(), &|| NOW, &mut |e| events.push(e));
        let sent = net.sent().iter().map(|r| (r.url().to_string(), serde_json::from_slice(r.body()).unwrap_or(Value::Null))).collect();
        Ran { result, events, sent }
    }

    /// With the key and the model of the tests.
    fn test(answers: Answers) -> Ran {
        let (s, store) = (settings(HERE, "m:4b"), MemoryStore::new());
        store.set(&KeyId::for_address(s.base_url.address().unwrap()).unwrap(), &Secret::new(KEY)).unwrap();
        let ran = go(&s, &store, ScriptedTransport::of(answers));
        assert!(!format!("{:?} {:?}", ran.events, ran.result).contains(KEY), "the key can be seen");
        ran
    }

    fn failed(status: u16, message: Option<&str>) -> Outcome {
        Outcome::Failed(Trouble::Request(Failure::Provider { error: ProviderError::Status { status, message: message.map(str::to_string) }, retry_after: None }))
    }

    #[test]
    fn a_good_service_passes_all_four() {
        let ran = test(vec![list(&["m:4b", "other"]), words("OK"), call(TOOL, r#"{"word":"hello"}"#), words(r#"{"ok":true}"#)]);
        assert_eq!(ran.outcomes(), [Outcome::Passed(Found::Models { count: 2, chosen: Some(true) }), Outcome::Passed(Found::Answer { as_asked: true, thought: false }), Outcome::Passed(Found::Tool), Outcome::Passed(Found::Json(OutputMode::Schema))]);
        // Each step is told as it begins, so a page can show them one by one.
        assert_eq!(ran.events[0], Event::Ready { has_key: true });
        for (at, step) in Step::ALL.into_iter().enumerate() {
            assert_eq!(ran.events[1 + at * 2], Event::Began(step));
            assert!(matches!(&ran.events[2 + at * 2], Event::Ended(s, _) if *s == step));
        }
        let probe = Probe { base_url: SavedAddress::from_text(HERE), model: "m:4b".into(), answers: true, tools: true, structured: OutputMode::Schema, no_thinking: true, token_field: TokenField::MaxTokens, at: NOW };
        assert_eq!(ran.result.unwrap(), Report { models: Some(vec!["m:4b".into(), "other".into()]), probe: Some(probe) });
        let urls: Vec<_> = ran.sent.iter().map(|(u, _)| u.as_str()).collect();
        assert_eq!(urls, ["http://localhost:11434/v1/models", "http://localhost:11434/v1/chat/completions", "http://localhost:11434/v1/chat/completions", "http://localhost:11434/v1/chat/completions"]);
    }

    /// Rule 197: the whole of what goes out, so that nothing about this PC can get into it unseen.
    #[test]
    fn only_fixed_text_is_sent() {
        let ran = test(vec![list(&[]), words("OK"), call(TOOL, r#"{"word":"hello"}"#), words(r#"{"ok":true}"#)]);
        let bodies: Vec<_> = ran.sent.into_iter().map(|(_, b)| b).collect();
        let base = |ask: &str| json!({"model": "m:4b", "messages": [{"role": "user", "content": ask}], "max_tokens": 2000, "reasoning_effort": "none", "stream": false});
        let mut tool = base(ASK_TOOL);
        tool["tools"] = json!([{"type": "function", "function": {"name": "tmop_test", "description": "A test. It takes a word and does nothing.", "parameters": {"type": "object", "properties": {"word": {"type": "string"}}, "required": ["word"], "additionalProperties": false}}}]);
        let mut json = base(ASK_JSON);
        json["response_format"] = json!({"type": "json_schema", "json_schema": {"name": "tmop_test", "strict": true, "schema": {"type": "object", "properties": {"ok": {"type": "boolean"}}, "required": ["ok"], "additionalProperties": false}}});
        assert_eq!(bodies, [Value::Null, base(ASK_OK), tool, json]);
    }

    /// A step that failed is a failure, one that did not run is not known, and neither is a pass.
    #[test]
    fn a_service_that_does_not_answer_fails_with_its_reason() {
        let skipped = Outcome::NotRun(Skipped::NoAnswer);
        let page = "<!DOCTYPE html><html><body>Welcome</body></html>";
        let provider = |error| Outcome::Failed(Trouble::Request(Failure::Provider { error, retry_after: None }));
        for (list_says, answer_says, first, second) in [
            (status(401, r#"{"error":{"message":"no key"}}"#), status(401, r#"{"error":{"message":"no key"}}"#), failed(401, Some("no key")), failed(401, Some("no key"))),
            // A base without /v1, as Ollama answers it.
            (status(404, "404 page not found"), status(404, "404 page not found"), failed(404, None), failed(404, None)),
            (ok(page), ok(page), provider(ProviderError::NotJson), provider(ProviderError::NotJson)),
            (ok(r#"{"data":[{"id":"m"#), ok(r#"{"choices":[{"mess"#), provider(ProviderError::NotJson), provider(ProviderError::NotJson)),
            (Err(NetError::TimedOut), Err(NetError::TimedOut), Outcome::Failed(Trouble::Request(Failure::Net(NetError::TimedOut))), Outcome::Failed(Trouble::Request(Failure::Net(NetError::TimedOut)))),
            (list(&["m:4b"]), status(500, ""), Outcome::Passed(Found::Models { count: 1, chosen: Some(true) }), failed(500, None)),
        ] {
            let ran = test(vec![list_says, answer_says]);
            assert_eq!(ran.outcomes(), [first, second, skipped.clone(), skipped.clone()]);
            let probe = ran.probe().expect("the model was asked, and that is known now");
            assert_eq!((probe.answers, probe.tools, probe.structured, probe.at), (false, false, OutputMode::Described, NOW));
        }
        // Without a connection the rest is not tried. An earlier result stays, as nothing is known of the model.
        for e in [NetError::NoConnection, NetError::NotHttp, NetError::NoCurl, NetError::NotSent] {
            let ran = test(vec![Err(e)]);
            assert_eq!(ran.outcomes()[1..], [Outcome::NotRun(Skipped::NoConnection), Outcome::NotRun(Skipped::NoConnection), Outcome::NotRun(Skipped::NoConnection)]);
            assert_eq!((ran.sent.len(), ran.probe()), (1, None));
            let ran = test(vec![list(&["m:4b"]), Err(e)]);
            assert_eq!((ran.outcomes()[2..].to_vec(), ran.probe()), (vec![Outcome::NotRun(Skipped::NoConnection); 2], None));
        }
    }

    /// A list that cannot be read is not an empty one, and does not end the test.
    #[test]
    fn a_missing_list_does_not_stop_the_test() {
        let rest = || vec![words("ok."), call(TOOL, r#"{"word":"hello"}"#), words(r#"{"ok":true}"#)];
        for bad in [status(404, ""), status(501, ""), ok("{}"), Err(NetError::Interrupted), Err(NetError::TimedOut)] {
            let ran = test([vec![bad], rest()].concat());
            assert!(matches!(ran.outcomes()[0], Outcome::Failed(_)));
            let report = ran.result.unwrap();
            assert_eq!(report.models, None);
            assert!(report.probe.is_some_and(|p| p.answers && p.tools && p.structured == OutputMode::Schema));
        }
        let ran = test([vec![list(&[])], rest()].concat());
        assert_eq!(ran.outcomes()[0], Outcome::Passed(Found::Models { count: 0, chosen: Some(false) }));
        assert_eq!(ran.result.unwrap().models, Some(vec![]));
    }

    #[test]
    fn a_model_that_ignores_the_tool_or_calls_it_wrong_has_no_tools() {
        for (reply, trouble) in [
            (words("Hello!"), Trouble::NoCall),
            (call("other", r#"{"word":"hello"}"#), Trouble::WrongCall),
            (call(TOOL, r#"{"word":"#), Trouble::WrongCall),
            (call(TOOL, r#"{"word":7}"#), Trouble::WrongCall),
            (call(TOOL, "{}"), Trouble::WrongCall),
        ] {
            let ran = test(vec![list(&[]), words("OK"), reply, words(r#"{"ok":false}"#)]);
            assert_eq!(ran.outcomes()[2], Outcome::Failed(trouble));
            let probe = ran.probe().unwrap();
            assert_eq!((probe.answers, probe.tools, probe.structured), (true, false, OutputMode::Schema), "the last step still runs");
        }
        // A service that refuses tools altogether.
        let ran = test(vec![list(&[]), words("OK"), status(400, r#"{"error":"m does not support tools"}"#), words(r#"{"ok":true}"#)]);
        assert_eq!(ran.outcomes()[2], failed(400, Some("m does not support tools")));
        assert!(!ran.probe().unwrap().tools);
    }

    #[test]
    fn a_schema_that_is_refused_is_followed_by_plain_json_mode() {
        let until = || vec![list(&[]), words("OK"), call(TOOL, r#"{"word":"hello"}"#)];
        let ran = test([until(), vec![status(400, ""), words(r#"{"ok":true}"#)]].concat());
        assert_eq!(ran.outcomes()[3], Outcome::Passed(Found::Json(OutputMode::JsonObject)));
        assert_eq!(ran.probe().unwrap().structured, OutputMode::JsonObject);
        assert_eq!(ran.sent[4].1["response_format"], json!({"type": "json_object"}));

        for (replies, want) in [
            (vec![status(400, ""), status(400, "")], failed(400, None)),
            (vec![status(500, "")], failed(500, None)),
            // The format was taken and not kept to.
            (vec![words("Sure! {\"ok\":true}")], Outcome::Failed(Trouble::NotTheJson)),
            (vec![words(r#"{"ok":"yes"}"#)], Outcome::Failed(Trouble::NotTheJson)),
            (vec![words("[true]")], Outcome::Failed(Trouble::NotTheJson)),
            (vec![status(400, ""), words("{}")], Outcome::Failed(Trouble::NotTheJson)),
        ] {
            let ran = test([until(), replies].concat());
            assert_eq!(ran.outcomes()[3], want);
            let probe = ran.probe().unwrap();
            assert_eq!((probe.tools, probe.structured), (true, OutputMode::Described));
        }
    }

    /// qwen3 on Ollama when it thinks: all tokens are used up and there is no answer.
    #[test]
    fn thinking_alone_is_no_answer() {
        let thinking = json!({"choices": [{"finish_reason": "length", "message": {"content": "", "reasoning": "Okay, the user wants"}}]}).to_string();
        let ran = test(vec![list(&["m:4b"]), ok(thinking)]);
        assert_eq!(ran.outcomes()[1], Outcome::Failed(Trouble::Request(Failure::Provider { error: ProviderError::CutOffEmpty { thought: true }, retry_after: None })));
        assert!(!ran.probe().unwrap().answers);
        let both = json!({"choices": [{"finish_reason": "stop", "message": {"content": "Fine", "reasoning": "Okay"}}]}).to_string();
        let ran = test(vec![list(&["m:4b"]), ok(both), words("no"), words("no")]);
        assert_eq!(ran.outcomes()[1], Outcome::Passed(Found::Answer { as_asked: false, thought: true }));
    }

    /// The first form a service takes is the one that is saved and used from then on.
    #[test]
    fn a_field_the_service_refuses_is_left_out_and_that_is_saved() {
        let no = || status(400, r#"{"error":{"message":"Unsupported parameter"}}"#);
        for (refusals, field, no_thinking) in [(0, "max_tokens", true), (1, "max_tokens", false), (2, "max_completion_tokens", true), (3, "max_completion_tokens", false)] {
            let answers = std::iter::once(list(&[])).chain((0..refusals).map(|_| no())).chain([words("OK"), call(TOOL, r#"{"word":"hello"}"#), words(r#"{"ok":true}"#)]);
            let ran = test(answers.collect());
            let probe = ran.probe().unwrap();
            assert_eq!((probe.no_thinking, probe.answers, probe.tools), (no_thinking, true, true));
            for (_, body) in &ran.sent[1 + refusals..] {
                assert_eq!((body.get(field).is_some(), body.get("reasoning_effort").is_some()), (true, no_thinking), "{body}");
                assert!(!(body.get("max_tokens").is_some() && body.get("max_completion_tokens").is_some()));
            }
        }
        let ran = test(vec![list(&[]), no(), no(), no(), no()]);
        assert_eq!((ran.sent.len(), ran.outcomes()[1].clone()), (5, failed(400, Some("Unsupported parameter"))));
        // Any other error is no reason to ask in another form.
        assert_eq!(test(vec![list(&[]), status(429, "")]).sent.len(), 2);
    }

    /// Without a model only the list is asked for, so that one can be chosen from it.
    #[test]
    fn without_a_model_only_the_list_is_read() {
        let ran = go(&settings(HERE, ""), &MemoryStore::new(), ScriptedTransport::of(vec![list(&["a", "b"])]));
        let no = Outcome::NotRun(Skipped::NoModel);
        assert_eq!(ran.outcomes(), [Outcome::Passed(Found::Models { count: 2, chosen: None }), no.clone(), no.clone(), no]);
        assert_eq!((ran.events[0].clone(), ran.sent.len()), (Event::Ready { has_key: false }, 1));
        assert_eq!(ran.result.unwrap(), Report { models: Some(vec!["a".into(), "b".into()]), probe: None });
    }

    /// Rule 196: nothing goes out when the way in says no, and no step is said to have run.
    #[test]
    fn what_may_not_be_asked_gets_no_request() {
        let key = |address: &str| {
            let store = MemoryStore::new();
            store.set(&KeyId::for_address(&super::super::address::Address::parse(address).unwrap()).unwrap(), &Secret::new(KEY)).unwrap();
            store
        };
        let broken = |e| MemoryStore::fake(StoreKind::System, Some(e));
        for (s, store, why) in [
            (Assistant { mode: Mode::Off, ..settings(HERE, "m") }, broken(KeyError::Refused), NotReady::Off(Why::SwitchedOff)),
            (settings("http://127.1:11434", "m"), broken(KeyError::Refused), NotReady::Off(Why::BadAddress(BadAddress::Ipv4))),
            (settings("https://a.example/v1?api-version=1", "m"), MemoryStore::new(), NotReady::Off(Why::BadAddress(BadAddress::Query))),
            (settings("", "m"), MemoryStore::new(), NotReady::Off(Why::NoAddress)),
            (Assistant { mode: Mode::Local, ..settings("https://a.example", "m") }, MemoryStore::new(), NotReady::Off(Why::NotThisPc(super::super::address::Place::Internet))),
            (settings(HERE, "m"), broken(KeyError::Refused), NotReady::KeyStore(KeyError::Refused)),
            (settings(HERE, "m"), broken(KeyError::TimedOut), NotReady::KeyStore(KeyError::TimedOut)),
            (settings("http://a.example/v1", "m"), key("http://a.example"), NotReady::Endpoint(BadEndpoint::KeyNotAllowed)),
        ] {
            let ran = go(&s, &store, ScriptedTransport::of(vec![]));
            assert_eq!((ran.result, ran.events, ran.sent.len()), (Err(why), vec![], 0));
        }
    }

    /// A cancel stops at once, and nothing is learned from a test that did not end.
    #[test]
    fn a_cancelled_test_changes_nothing() {
        let cancelled = Outcome::NotRun(Skipped::Cancelled);
        // While the first request runs.
        let net = ScriptedTransport::of(vec![list(&["a"])]).cancelling();
        let ran = go(&settings(HERE, "m"), &MemoryStore::new(), net);
        assert_eq!((ran.outcomes(), ran.sent.len()), (vec![cancelled.clone(); 4], 1));
        assert_eq!(ran.result.unwrap(), Report { models: None, probe: None });
        // Between two steps, after the model has answered.
        let (net, cancel, mut ended) = (ScriptedTransport::of(vec![list(&["a"]), words("OK")]), Cancel::new(), Vec::new());
        let report = run(&settings(HERE, "m"), &MemoryStore::new(), &net, &OpenAiChat, &cancel, &|| panic!("no result has a time"), &mut |e| {
            if let Event::Ended(step, o) = e {
                ended.push(o);
                if step == Step::Answer {
                    cancel.cancel();
                }
            }
        });
        assert_eq!(report.unwrap(), Report { models: Some(vec!["a".into()]), probe: None });
        assert_eq!((ended[2..].to_vec(), net.sent().len()), (vec![cancelled.clone(), cancelled], 2));
    }
}
