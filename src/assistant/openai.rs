//! The chat interface of OpenAI, which Ollama, LM Studio and llama.cpp offer too: `GET {base}/models`
//! and `POST {base}/chat/completions`.
//!
//! Checked on 26 Dec 2026 against
//! <https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create>
//! and <https://docs.ollama.com/api/openai-compatibility>. Of these:
//! - `max_tokens` is deprecated at OpenAI and refused by its reasoning models; Ollama takes both names.
//!   Both limits count the thinking. Hence [`TokenField`].
//! - `reasoning_effort` is `none` to `max`. OpenAI can refuse an explicit `null`, so the field is
//!   left out when nothing is chosen. Ollama documents `none` as no thinking, except for models that cannot.
//! - Ollama does not support `tool_choice` and has no field for the context length, so neither is sent.
//! - `message.reasoning` is in neither document; Ollama 0.40.25 was seen to send it. Other servers name
//!   it `reasoning_content` (unconfirmed). Both are looked at to say that the model thought, and kept as
//!   [`Opaque`] to be sent back.
//! - The forms of an error that [`reported`] reads besides `{"error": {"message": ...}}` are not
//!   documented by either: they are tolerated because servers of this kind are said to use them.

use super::provider::*;
use serde_json::{json, Map, Value};

pub struct OpenAiChat;

const START: &str = "<think>";
const END: &str = "</think>";
/// Fields of a message that hold a model's thinking.
const THINKING: [&str; 3] = ["reasoning", "reasoning_content", "reasoning_details"];
/// Fields of a tool call that are read here; any other goes back as it came.
const CALL_FIELDS: [&str; 4] = ["id", "type", "index", "function"];

impl Adapter for OpenAiChat {
    fn models_request(&self, cfg: &Endpoint) -> Outgoing {
        Outgoing { method: "GET", url: format!("{}/models", cfg.base()), headers: headers(cfg, false), body: Vec::new() }
    }

    fn parse_models(&self, cfg: &Endpoint, status: u16, body: &[u8]) -> Result<Vec<String>, ProviderError> {
        let v = document(cfg, status, body)?;
        let list = v.get("data").and_then(Value::as_array).ok_or(ProviderError::Shape("there is no list of models"))?;
        Ok(list.iter().filter_map(|m| m.get("id")?.as_str()).filter(|id| !id.trim().is_empty() && !id.chars().any(crate::mcp::pctext::hidden)).filter(|id| cfg.scrub_answer(id) == *id).map(str::to_string).collect())
    }

    fn chat_request(&self, cfg: &Endpoint, req: &ChatRequest) -> Outgoing {
        let mut body = Map::new();
        body.insert("model".into(), cfg.model().into());
        body.insert("messages".into(), req.messages.iter().map(message).collect());
        let limit = match cfg.capabilities.token_field {
            TokenField::MaxTokens => "max_tokens",
            TokenField::MaxCompletionTokens => "max_completion_tokens",
        };
        body.insert(limit.into(), req.max_tokens.into());
        if let Some(e) = req.effort {
            body.insert("reasoning_effort".into(), e.word().into());
        }
        // serde_json writes a number that is not finite as null, which a server can refuse.
        if let Some(t) = req.temperature.filter(|t| t.is_finite()) {
            body.insert("temperature".into(), t.into());
        }
        body.insert("stream".into(), false.into());
        if cfg.capabilities.tools && !req.tools.is_empty() {
            let tools = req.tools.iter().map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}));
            body.insert("tools".into(), tools.collect());
        } else {
            match &req.output {
                Output::Text => {}
                Output::JsonObject => {
                    body.insert("response_format".into(), json!({"type": "json_object"}));
                }
                Output::Schema { name, schema } => {
                    body.insert("response_format".into(), json!({"type": "json_schema", "json_schema": {"name": name, "strict": true, "schema": schema}}));
                }
            }
        }
        Outgoing { method: "POST", url: format!("{}/chat/completions", cfg.base()), headers: headers(cfg, true), body: Value::Object(body).to_string().into_bytes() }
    }

    fn parse_chat(&self, cfg: &Endpoint, turn: u32, status: u16, body: &[u8]) -> Result<ChatResponse, ProviderError> {
        let v = document(cfg, status, body)?;
        let choice = v.get("choices").and_then(Value::as_array).and_then(|c| c.first()).ok_or(ProviderError::Shape("there is no answer in it"))?;
        let error = choice.get("error").filter(|e| is_error(e));
        if error.is_some() || choice.get("finish_reason").and_then(Value::as_str) == Some("error") {
            return Err(ProviderError::Status { status, message: error.and_then(words).and_then(|m| server_text(cfg, m)) });
        }
        let message = choice.get("message").and_then(Value::as_object).ok_or(ProviderError::Shape("there is no message in it"))?;
        let finish = match choice.get("finish_reason").and_then(Value::as_str) {
            Some("stop") => Finish::Stop,
            Some("length") => Finish::Length,
            Some("tool_calls") => Finish::ToolCalls,
            Some("content_filter") => Finish::ContentFilter,
            _ => Finish::Other,
        };
        let written = match message.get("content") {
            None | Some(Value::Null) => "",
            Some(Value::String(s)) => s,
            Some(_) => return Err(ProviderError::Shape("the content is not a text")),
        };
        if let Some(r) = message.get("refusal").and_then(Value::as_str).filter(|r| !r.trim().is_empty()) {
            return Err(ProviderError::Refused(server_text(cfg, r).unwrap_or_default()));
        }
        let (content, inline) = without_thinking(written);
        // Only what is not empty: a server that says it did not think is not told of thinking.
        let thinking = |name: &&str| message.get(*name).is_some_and(|v| v.as_str().map_or(v.is_array() || v.is_object(), |s| !s.trim().is_empty()));
        let opaque = Opaque(THINKING.iter().filter(|n| thinking(n)).map(|n| (n.to_string(), message[*n].clone())).collect());
        let thought = inline || !opaque.is_empty();
        let tool_calls = match message.get("tool_calls") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(calls)) => calls.iter().zip(1..).map(|(c, n)| tool_call(c, turn, n)).collect(),
            Some(_) => return Err(ProviderError::Shape("the tool calls are not a list")),
        };
        if content.is_empty() && tool_calls.is_empty() {
            return Err(if finish == Finish::Length { ProviderError::CutOffEmpty { thought } } else { ProviderError::Empty });
        }
        let count = |name: &str| v.get("usage")?.get(name)?.as_u64();
        Ok(ChatResponse { content: cfg.scrub_answer(content), tool_calls, finish, usage: Usage { prompt: count("prompt_tokens"), completion: count("completion_tokens") }, thought, opaque })
    }
}

fn headers(cfg: &Endpoint, body: bool) -> Vec<(&'static str, HeaderValue)> {
    let mut h = vec![("Accept", HeaderValue::Plain("application/json")), ("User-Agent", HeaderValue::Plain(USER_AGENT))];
    if body {
        h.push(("Content-Type", HeaderValue::Plain("application/json")));
    }
    h.extend(cfg.key().map(|k| ("Authorization", HeaderValue::Bearer(k.clone()))));
    h
}

fn message(m: &Message) -> Value {
    match m {
        Message::System(s) => json!({"role": "system", "content": s}),
        Message::User(s) => json!({"role": "user", "content": s}),
        Message::Assistant { content, tool_calls, opaque } => {
            let mut v = opaque.0.clone();
            v.insert("role".into(), "assistant".into());
            v.insert("content".into(), content.clone().into());
            if !tool_calls.is_empty() {
                v.insert("tool_calls".into(), tool_calls.iter().map(call).collect());
            }
            Value::Object(v)
        }
        Message::Tool { call_id, content } => json!({"role": "tool", "tool_call_id": call_id, "content": content.as_str()}),
    }
}

/// A tool call as it goes back to the server. Arguments that could not be read go back as none: a server
/// can refuse the whole request because of them.
fn call(c: &ToolCall) -> Value {
    let arguments = if c.arguments.is_ok() && !c.raw.trim().is_empty() { c.raw.as_str() } else { "{}" };
    let name = if c.name.is_empty() { "unknown" } else { c.name.as_str() };
    let mut v = c.opaque.0.clone();
    v.insert("id".into(), c.id.clone().into());
    v.insert("type".into(), "function".into());
    v.insert("function".into(), json!({"name": name, "arguments": arguments}));
    Value::Object(v)
}

/// Whether the value of a field `error` reports one: some servers send `null` or `false` with a good answer.
fn is_error(e: &Value) -> bool {
    !matches!(e, Value::Null | Value::Bool(false)) && e.as_str() != Some("")
}

/// The words of an error: a text, or an object (or a list whose first entry is one) with a `message` or `msg`.
fn words(e: &Value) -> Option<&str> {
    let e = e.as_array().map_or(Some(e), |a| a.first())?;
    e.as_str().or_else(|| e.get("message")?.as_str()).or_else(|| e.get("msg")?.as_str())
}

/// Whether `v` reports an error, and its words. `detail` counts only without an answer beside it.
fn reported(v: &Value) -> Option<Option<&str>> {
    if let Some(e) = v.get("error").filter(|e| is_error(e)) {
        return Some(words(e));
    }
    if v.get("object").and_then(Value::as_str) == Some("error") {
        return Some(words(v));
    }
    let answer = v.get("choices").is_some() || v.get("data").is_some();
    v.get("detail").filter(|d| !answer && is_error(d)).map(words)
}

/// The JSON object of a good response, or the error the server reported.
fn document(cfg: &Endpoint, status: u16, body: &[u8]) -> Result<Value, ProviderError> {
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(ProviderError::TooLarge);
    }
    let v = serde_json::from_slice::<Value>(body);
    // One error in a list.
    let whole = v.as_ref().ok().map(|v| v.as_array().filter(|a| a.len() == 1).map_or(v, |a| &a[0]));
    let error = whole.and_then(reported);
    if error.is_some() || !(200..300).contains(&status) {
        let said = error.flatten().or_else(|| words(whole?)).and_then(|m| server_text(cfg, m));
        return Err(ProviderError::Status { status, message: said });
    }
    match v {
        Ok(v) if v.is_object() => Ok(v),
        Ok(_) => Err(ProviderError::Shape("it is not an object")),
        Err(_) => Err(ProviderError::NotJson),
    }
}

/// The answer without the thinking written into it, and whether there was any (rule 123). The answer is
/// what follows the last end of thinking: some templates send that without its beginning. Thinking
/// that begins after it has no end, so it goes to the end of the text. A text that is one JSON object is the
/// answer as it is: a mark in it is in one of its texts.
fn without_thinking(content: &str) -> (&str, bool) {
    if serde_json::from_str::<Map<String, Value>>(content.trim()).is_ok() {
        return (content.trim(), false);
    }
    let (rest, ended) = content.rsplit_once(END).map_or((content, false), |(_, rest)| (rest, true));
    let (answer, begun) = rest.split_once(START).map_or((rest, false), |(answer, _)| (answer, true));
    (answer.trim(), ended || begun)
}

/// The `n`th call of the answer number `turn` of a chat. A call that cannot be read keeps what there is, so that it can be
/// answered with an error and the others carried out.
fn tool_call(v: &Value, turn: u32, n: usize) -> ToolCall {
    let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or_default().to_string();
    let function = v.get("function");
    let id = Some(text(v.get("id"))).filter(|id| !id.is_empty()).unwrap_or_else(|| format!("tmop_call_{turn}_{n}"));
    let name = text(function.and_then(|f| f.get("name")));
    let arguments = function.and_then(|f| f.get("arguments"));
    let raw = arguments.map_or_else(String::new, |a| a.as_str().map_or_else(|| a.to_string(), str::to_string));
    let read = match arguments.and_then(Value::as_str).map(|a| (a, serde_json::from_str(a))) {
        _ if name.trim().is_empty() => Err(BadCall::NoName),
        Some((_, Ok(Value::Object(o)))) => Ok(o),
        // A tool without arguments.
        Some((a, _)) if a.trim().is_empty() => Ok(Map::new()),
        _ => Err(BadCall::Arguments),
    };
    let others = v.as_object().into_iter().flatten().filter(|(k, _)| !CALL_FIELDS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    ToolCall { id, name, raw, arguments: read, opaque: Opaque(others) }
}
