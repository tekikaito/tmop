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
pub const ASK_JSON: &str = "Answer with a JSON object that has two fields: \"ok\" with the value true, and \"words\" with a list that has the one word \"hello\". Answer with the JSON only.";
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
    /// `as_asked`: the answer has the word it was asked for.
    Answer { as_asked: bool, thought: Thought },
    Tool,
    Json(OutputMode),
}

/// Whether the model thought before it answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thought {
    No,
    Yes,
    /// The service had taken the request not to.
    Anyway,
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
    /// For the settings. `None` when the model was not heard or the test was cancelled: what was known stays.
    pub probe: Option<Probe>,
}

fn tool() -> ToolSpec {
    let parameters = json!({"type": "object", "properties": {"word": {"type": "string"}}, "required": ["word"], "additionalProperties": false});
    ToolSpec { name: TOOL.into(), description: "A test. It takes a word and does nothing.".into(), parameters }
}

/// With a list of a limited length, as the answer to a diagnosis has them (rule 215): a service that refuses `maxItems`
/// is found out here and not by the first question.
fn schema() -> Value {
    json!({"type": "object", "properties": {"ok": {"type": "boolean"}, "words": {"type": "array", "items": {"type": "string"}, "maxItems": 3}}, "required": ["ok", "words"], "additionalProperties": false})
}

/// Runs the test and tells each step as it begins and ends. Blocks for minutes, so never from the thread of the
/// window. `now`: the time for the result, in seconds since 1970, asked at the end.
pub fn run(settings: &Assistant, store: &dyn KeyStore, transport: &dyn Transport, adapter: &dyn Adapter, cancel: &Cancel, now: &dyn Fn() -> u64, tell: &mut dyn FnMut(Event)) -> Result<Report, NotReady> {
    let service = service(settings, store, transport)?;
    tell(Event::Ready { has_key: service.has_key() });
    let mut report = Report { models: None, probe: None };
    let mut probe = Probe { base_url: SavedAddress::Checked(address(settings)?), model: settings.model.clone(), ..Default::default() };
    let before = settings.known().cloned();
    // Why the steps from here on do not run.
    let mut skip = None;
    // The simple question had an answer, good or bad.
    let mut heard = false;
    // An answer format that the service refused now, whatever an earlier test found.
    let mut refused_format = None;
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
            Step::Json => asker.json(&mut probe, &mut refused_format),
        };
        let outcome = match outcome {
            Ok(found) => Outcome::Passed(found),
            Err(Trouble::Request(Failure::Net(NetError::Cancelled))) => Outcome::NotRun(Skipped::Cancelled),
            Err(trouble) => {
                skip = after(step, &trouble);
                Outcome::Failed(trouble)
            }
        };
        heard |= step == Step::Answer && match &outcome {
            Outcome::Passed(_) => true,
            Outcome::Failed(trouble) => is_a_no(trouble),
            Outcome::NotRun(_) => false,
        };
        tell(Event::Ended(step, outcome));
    }
    // A cancelled test may have left out what the model can do, so nothing is learned from it.
    if heard && !cancel.is_cancelled() {
        // What this test could not find out stays as it was known for the same address and model.
        // It keeps its own time, so that it does not look newer than it is.
        if let Some(before) = before {
            let time = |own| if own > 0 { own } else { before.at };
            if let (None, Some(tools)) = (probe.tools, before.tools) {
                (probe.tools, probe.tools_at) = (Some(tools), time(before.tools_at));
            }
            if let (None, Some(mode)) = (probe.structured, before.structured.filter(|m| Some(*m) != refused_format)) {
                (probe.structured, probe.structured_at) = (Some(mode), time(before.structured_at));
            }
        }
        report.probe = Some(Probe { at: now(), ..probe });
    }
    Ok(report)
}

/// Whether a failed step is an answer of the model or of the service about it, and not only a request that went
/// wrong: a time-out, an error of the server or too many requests say nothing about what the model can do.
fn is_a_no(trouble: &Trouble) -> bool {
    match trouble {
        Trouble::NoCall | Trouble::WrongCall | Trouble::NotTheJson => true,
        Trouble::Request(f) => refused(f) || matches!(f, Failure::Provider { error: ProviderError::CutOffEmpty { .. } | ProviderError::Empty | ProviderError::Refused(_), .. }),
    }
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
                    probe.thinks_anyway = r.thought && probe.no_thinking;
                    let thought = match (r.thought, probe.no_thinking) {
                        (false, _) => Thought::No,
                        (true, false) => Thought::Yes,
                        (true, true) => Thought::Anyway,
                    };
                    // Without a word there is only a call of a tool that was never offered.
                    return if probe.answers { Ok(Found::Answer { as_asked: r.content.to_ascii_uppercase().contains("OK"), thought }) } else { Err(Trouble::WrongCall) };
                }
                Err(e) if refused(&e) => last = e,
                Err(e) => {
                    // The form was taken, and there is still no answer.
                    if let Failure::Provider { error: error @ (ProviderError::CutOffEmpty { .. } | ProviderError::Empty | ProviderError::Refused(_)), .. } = &e {
                        (probe.token_field, probe.no_thinking) = (token_field, effort.is_some());
                        probe.thinks_anyway = probe.no_thinking && *error == ProviderError::CutOffEmpty { thought: true };
                    }
                    return Err(Trouble::Request(e));
                }
            }
        }
        Err(Trouble::Request(last))
    }

    /// Every call has to be right: a request that has to sort out wrong ones cannot rely on the right one.
    fn tool(&self, probe: &mut Probe) -> Result<Found, Trouble> {
        let asked = self.ask(ASK_TOOL, vec![tool()], Output::Text, Capabilities { tools: true, ..probe.capabilities() }, probe.effort());
        let r = asked.map_err(|e| {
            probe.tools = refused(&e).then_some(false);
            Trouble::Request(e)
        })?;
        probe.tools = Some(false);
        if r.tool_calls.is_empty() {
            return Err(Trouble::NoCall);
        }
        let good = |c: &super::provider::ToolCall| c.name == TOOL && c.arguments.as_ref().is_ok_and(|a| a.get("word").is_some_and(Value::is_string));
        let all = r.tool_calls.iter().all(good);
        probe.tools = Some(all);
        if all { Ok(Found::Tool) } else { Err(Trouble::WrongCall) }
    }

    /// [`OutputMode::Described`] when neither format gave the JSON. `refused_format`: the schema, when the service
    /// does not take it; whether it takes the other format may still be not known.
    fn json(&self, probe: &mut Probe, refused_format: &mut Option<OutputMode>) -> Result<Found, Trouble> {
        let with = |output| self.ask(ASK_JSON, Vec::new(), output, probe.capabilities(), probe.effort());
        let (mode, answer) = match with(Output::Schema { name: TOOL, schema: schema() }) {
            Err(e) if refused(&e) => {
                *refused_format = Some(OutputMode::Schema);
                (OutputMode::JsonObject, with(Output::JsonObject))
            }
            answer => (OutputMode::Schema, answer),
        };
        let r = answer.map_err(|e| {
            probe.structured = refused(&e).then_some(OutputMode::Described);
            Trouble::Request(e)
        })?;
        let read = serde_json::from_str::<Map<String, Value>>(&r.content).ok();
        let words = |o: &Map<String, Value>| o.get("words").and_then(Value::as_array).is_some_and(|w| w.iter().all(Value::is_string));
        if !read.is_some_and(|o| o.get("ok").is_some_and(Value::is_boolean) && words(&o)) {
            probe.structured = Some(OutputMode::Described);
            return Err(Trouble::NotTheJson);
        }
        probe.structured = Some(mode);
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
        let ran = test(vec![list(&["m:4b", "other"]), words("OK"), call(TOOL, r#"{"word":"hello"}"#), words(r#"{"ok":true,"words":["hello"]}"#)]);
        assert_eq!(ran.outcomes(), [Outcome::Passed(Found::Models { count: 2, chosen: Some(true) }), Outcome::Passed(Found::Answer { as_asked: true, thought: Thought::No }), Outcome::Passed(Found::Tool), Outcome::Passed(Found::Json(OutputMode::Schema))]);
        // Each step is told as it begins, so a page can show them one by one.
        assert_eq!(ran.events[0], Event::Ready { has_key: true });
        for (at, step) in Step::ALL.into_iter().enumerate() {
            assert_eq!(ran.events[1 + at * 2], Event::Began(step));
            assert!(matches!(&ran.events[2 + at * 2], Event::Ended(s, _) if *s == step));
        }
        let probe = Probe { base_url: SavedAddress::from_text(HERE), model: "m:4b".into(), answers: true, tools: Some(true), structured: Some(OutputMode::Schema), tools_at: 0, structured_at: 0, no_thinking: true, thinks_anyway: false, token_field: TokenField::MaxTokens, at: NOW };
        assert_eq!(ran.result.unwrap(), Report { models: Some(vec!["m:4b".into(), "other".into()]), probe: Some(probe) });
        let urls: Vec<_> = ran.sent.iter().map(|(u, _)| u.as_str()).collect();
        assert_eq!(urls, ["http://localhost:11434/v1/models", "http://localhost:11434/v1/chat/completions", "http://localhost:11434/v1/chat/completions", "http://localhost:11434/v1/chat/completions"]);
    }

    /// Rule 197: the whole of what goes out, so that nothing about this PC can get into it unseen.
    #[test]
    fn only_fixed_text_is_sent() {
        let ran = test(vec![list(&[]), words("OK"), call(TOOL, r#"{"word":"hello"}"#), words(r#"{"ok":true,"words":["hello"]}"#)]);
        let bodies: Vec<_> = ran.sent.into_iter().map(|(_, b)| b).collect();
        let base = |ask: &str| json!({"model": "m:4b", "messages": [{"role": "user", "content": ask}], "max_tokens": 2000, "reasoning_effort": "none", "stream": false});
        let mut tool = base(ASK_TOOL);
        tool["tools"] = json!([{"type": "function", "function": {"name": "tmop_test", "description": "A test. It takes a word and does nothing.", "parameters": {"type": "object", "properties": {"word": {"type": "string"}}, "required": ["word"], "additionalProperties": false}}}]);
        let mut json = base(ASK_JSON);
        json["response_format"] = json!({"type": "json_schema", "json_schema": {"name": "tmop_test", "strict": true, "schema": {"type": "object", "properties": {"ok": {"type": "boolean"}, "words": {"type": "array", "items": {"type": "string"}, "maxItems": 3}}, "required": ["ok", "words"], "additionalProperties": false}}});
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
            assert_eq!(ran.probe(), None, "nothing was heard of the model");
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
        let rest = || vec![words("ok."), call(TOOL, r#"{"word":"hello"}"#), words(r#"{"ok":true,"words":["hello"]}"#)];
        for bad in [status(404, ""), status(501, ""), ok("{}"), Err(NetError::Interrupted), Err(NetError::TimedOut)] {
            let ran = test([vec![bad], rest()].concat());
            assert!(matches!(ran.outcomes()[0], Outcome::Failed(_)));
            let report = ran.result.unwrap();
            assert_eq!(report.models, None);
            assert!(report.probe.is_some_and(|p| p.answers && p.tools == Some(true) && p.structured == Some(OutputMode::Schema)));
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
            // One right call among wrong ones is not enough.
            (ok(json!({"choices": [{"finish_reason": "tool_calls", "message": {"content": "", "tool_calls": [
                {"id": "a", "type": "function", "function": {"name": TOOL, "arguments": "{\"word\":\"hello\"}"}},
                {"id": "b", "type": "function", "function": {"name": "other", "arguments": "{}"}}]}}]}).to_string()), Trouble::WrongCall),
        ] {
            let ran = test(vec![list(&[]), words("OK"), reply, words(r#"{"ok":false,"words":[]}"#)]);
            assert_eq!(ran.outcomes()[2], Outcome::Failed(trouble));
            let probe = ran.probe().unwrap();
            assert_eq!((probe.answers, probe.tools, probe.structured), (true, Some(false), Some(OutputMode::Schema)), "the last step still runs");
        }
        // A service that refuses tools altogether.
        let ran = test(vec![list(&[]), words("OK"), status(400, r#"{"error":"m does not support tools"}"#), words(r#"{"ok":true,"words":["hello"]}"#)]);
        assert_eq!(ran.outcomes()[2], failed(400, Some("m does not support tools")));
        assert_eq!(ran.probe().unwrap().tools, Some(false));
    }

    #[test]
    fn a_schema_that_is_refused_is_followed_by_plain_json_mode() {
        let until = || vec![list(&[]), words("OK"), call(TOOL, r#"{"word":"hello"}"#)];
        let ran = test([until(), vec![status(400, ""), words(r#"{"ok":true,"words":["hello"]}"#)]].concat());
        assert_eq!(ran.outcomes()[3], Outcome::Passed(Found::Json(OutputMode::JsonObject)));
        assert_eq!(ran.probe().unwrap().structured, Some(OutputMode::JsonObject));
        assert_eq!(ran.sent[4].1["response_format"], json!({"type": "json_object"}));

        for (replies, want) in [
            (vec![status(400, ""), status(400, "")], failed(400, None)),
            // The format was taken and not kept to.
            (vec![words("Sure! {\"ok\":true,\"words\":[]}")], Outcome::Failed(Trouble::NotTheJson)),
            (vec![words(r#"{"ok":"yes","words":["hello"]}"#)], Outcome::Failed(Trouble::NotTheJson)),
            (vec![words(r#"{"ok":true}"#)], Outcome::Failed(Trouble::NotTheJson)),
            (vec![words(r#"{"ok":true,"words":"hello"}"#)], Outcome::Failed(Trouble::NotTheJson)),
            (vec![words("[true]")], Outcome::Failed(Trouble::NotTheJson)),
            (vec![status(400, ""), words("{}")], Outcome::Failed(Trouble::NotTheJson)),
        ] {
            let ran = test([until(), replies].concat());
            assert_eq!(ran.outcomes()[3], want);
            let probe = ran.probe().unwrap();
            assert_eq!((probe.tools, probe.structured), (Some(true), Some(OutputMode::Described)));
        }
    }

    /// qwen3 on Ollama when it thinks: all tokens are used up and there is no answer.
    #[test]
    fn thinking_alone_is_no_answer() {
        let thinking = json!({"choices": [{"finish_reason": "length", "message": {"content": "", "reasoning": "Okay, the user wants"}}]}).to_string();
        let ran = test(vec![list(&["m:4b"]), ok(thinking)]);
        assert_eq!(ran.outcomes()[1], Outcome::Failed(Trouble::Request(Failure::Provider { error: ProviderError::CutOffEmpty { thought: true }, retry_after: None })));
        let probe = ran.probe().unwrap();
        assert_eq!((probe.answers, probe.no_thinking, probe.thinks_anyway, probe.tools, probe.structured), (false, true, true, None, None));
        let both = json!({"choices": [{"finish_reason": "stop", "message": {"content": "Fine", "reasoning": "Okay"}}]}).to_string();
        let ran = test(vec![list(&["m:4b"]), ok(both), words("no"), words("no")]);
        assert_eq!(ran.outcomes()[1], Outcome::Passed(Found::Answer { as_asked: false, thought: Thought::Anyway }));
        assert!(ran.probe().unwrap().thinks_anyway);
        // Where the switch was refused, thinking is what to expect.
        let both = json!({"choices": [{"finish_reason": "stop", "message": {"content": "OK", "reasoning": "Okay"}}]}).to_string();
        let ran = test(vec![list(&["m:4b"]), status(400, ""), ok(both), words("no"), words("no")]);
        assert_eq!(ran.outcomes()[1], Outcome::Passed(Found::Answer { as_asked: true, thought: Thought::Yes }));
        assert!(!ran.probe().unwrap().thinks_anyway);
    }

    /// The first form a service takes is the one that is saved and used from then on.
    #[test]
    fn a_field_the_service_refuses_is_left_out_and_that_is_saved() {
        let no = || status(400, r#"{"error":{"message":"Unsupported parameter"}}"#);
        for code in [400, 422] {
            let ran = test(vec![list(&[]), status(code, ""), words("OK"), words("no"), status(code, ""), words(r#"{"ok":true,"words":["hello"]}"#)]);
            assert_eq!((ran.sent.len(), ran.probe().unwrap().structured), (6, Some(OutputMode::JsonObject)), "{code}");
        }
        for (refusals, field, no_thinking) in [(0, "max_tokens", true), (1, "max_tokens", false), (2, "max_completion_tokens", true), (3, "max_completion_tokens", false)] {
            let answers = std::iter::once(list(&[])).chain((0..refusals).map(|_| no())).chain([words("OK"), call(TOOL, r#"{"word":"hello"}"#), words(r#"{"ok":true,"words":["hello"]}"#)]);
            let ran = test(answers.collect());
            let probe = ran.probe().unwrap();
            assert_eq!((probe.no_thinking, probe.answers, probe.tools), (no_thinking, true, Some(true)));
            for (_, body) in &ran.sent[1 + refusals..] {
                assert_eq!((body.get(field).is_some(), body.get("reasoning_effort").is_some()), (true, no_thinking), "{body}");
                assert!(!(body.get("max_tokens").is_some() && body.get("max_completion_tokens").is_some()));
            }
        }
        // The form is known also when what came in it was no answer.
        let nothing = |finish: &str, message: Value| ok(json!({"choices": [{"finish_reason": finish, "message": message}]}).to_string());
        for (refusals, field, no_thinking) in [(0, TokenField::MaxTokens, true), (1, TokenField::MaxTokens, false), (2, TokenField::MaxCompletionTokens, true), (3, TokenField::MaxCompletionTokens, false)] {
            for (reply, thinks) in [
                (nothing("stop", json!({"content": ""})), false),
                (nothing("length", json!({"content": ""})), false),
                (nothing("length", json!({"content": "", "reasoning": "Okay"})), no_thinking),
                (nothing("stop", json!({"content": "", "refusal": "I cannot"})), false),
            ] {
                let ran = test(std::iter::once(list(&[])).chain((0..refusals).map(|_| no())).chain([reply.clone()]).collect());
                let p = ran.probe().expect("the model was heard");
                assert_eq!((p.answers, p.token_field, p.no_thinking, p.thinks_anyway), (false, field, no_thinking, thinks), "{reply:?}");
            }
        }
        let ran = test(vec![list(&[]), no(), no(), no(), no()]);
        assert_eq!((ran.sent.len(), ran.outcomes()[1].clone()), (5, failed(400, Some("Unsupported parameter"))));
        assert!(ran.probe().is_some_and(|p| !p.answers), "the service says no to every form");
        // Any other error is no reason to ask in another form.
        assert_eq!(test(vec![list(&[]), status(429, "")]).sent.len(), 2);
    }

    /// Rule 197: only an answer can say that the model cannot do something. After anything else it is not known, or
    /// stays as an earlier test found it.
    #[test]
    fn a_request_that_went_wrong_says_nothing_about_the_model() {
        let hello = || call(TOOL, r#"{"word":"hello"}"#);
        let json = || words(r#"{"ok":true,"words":["hello"]}"#);
        let wrong = || [status(500, ""), status(429, ""), status(401, ""), status(404, ""), ok("<html>"), ok(r#"{"choices":[{"mess"#), Err(NetError::TimedOut), Err(NetError::Interrupted), Err(NetError::NoConnection)];
        let schema = Some(OutputMode::Schema);
        let mut cases: Vec<(Answers, Option<bool>, Option<OutputMode>)> = Vec::new();
        // In these the service refuses the schema, so an earlier result with it is not true any more.
        let no_schema = |replies: &Answers| replies.len() == 3;
        for bad in wrong() {
            let gone = bad == Err(NetError::NoConnection);
            cases.push((vec![bad.clone(), json()], None, if gone { None } else { schema }));
            cases.push((vec![hello(), bad.clone()], Some(true), None));
            cases.push((vec![words("Hello!"), bad.clone()], Some(false), None));
            cases.push((vec![bad.clone(), bad.clone()], None, None));
            // The schema is refused, and what comes then is not heard.
            cases.push((vec![hello(), status(400, ""), bad], Some(true), None));
        }
        cases.push((vec![status(422, ""), status(400, ""), status(422, "")], Some(false), Some(OutputMode::Described)));
        for (replies, tools, structured) in cases {
            for earlier in [None, Some((Some(true), schema)), Some((Some(true), Some(OutputMode::JsonObject))), Some((Some(false), Some(OutputMode::Described)))] {
                let mut s = settings(HERE, "m:4b");
                if let Some((tools, structured)) = earlier {
                    s.probe = Probe { base_url: s.base_url.clone(), model: s.model.clone(), answers: true, tools, structured, at: 5, ..Default::default() };
                }
                let ran = go(&s, &MemoryStore::new(), ScriptedTransport::of([vec![list(&[]), words("OK")], replies.clone()].concat()));
                let p = ran.probe().expect("the model answered");
                let (was_tools, was_structured) = earlier.unwrap_or_default();
                let was_structured = was_structured.filter(|m| !(no_schema(&replies) && *m == OutputMode::Schema));
                assert_eq!((p.answers, p.tools, p.structured, p.at), (true, tools.or(was_tools), structured.or(was_structured), NOW), "{replies:?} {earlier:?}");
                // What is from the earlier test has the time of that one, and only that.
                let time = |now: bool, was: bool| if !now && was { 5 } else { 0 };
                assert_eq!((p.tools_at, p.structured_at), (time(tools.is_some(), was_tools.is_some()), time(structured.is_some(), was_structured.is_some())), "{replies:?} {earlier:?}");
                // The next test that finds nothing does not make it newer.
                let again = Assistant { probe: Probe { at: 9, ..p.clone() }, ..s.clone() };
                let later = go(&again, &MemoryStore::new(), ScriptedTransport::of(vec![list(&[]), words("OK"), status(500, ""), status(500, "")])).probe().unwrap();
                let time = |own: u64, known: bool| if !known { 0 } else if own > 0 { own } else { 9 };
                assert_eq!((later.tools, later.structured, later.tools_at, later.structured_at), (p.tools, p.structured, time(p.tools_at, p.tools.is_some()), time(p.structured_at, p.structured.is_some())));
                // One about another model is not this one's.
                s.probe.model = "other".into();
                let ran = go(&s, &MemoryStore::new(), ScriptedTransport::of([vec![list(&[]), words("OK")], replies.clone()].concat()));
                assert_eq!(ran.probe().map(|p| (p.tools, p.structured)), Some((tools, structured)));
            }
        }
        // The simple question itself.
        for bad in wrong() {
            assert_eq!(test(vec![list(&[]), bad]).probe(), None);
        }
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
