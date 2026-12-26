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
//!   it `reasoning_content` (unconfirmed). Both are only looked at to say that the model thought.

use super::provider::*;
use serde_json::{json, Map, Value};

pub struct OpenAiChat;

const START: &str = "<think>";
const END: &str = "</think>";

impl Adapter for OpenAiChat {
    fn models_request(&self, cfg: &Endpoint) -> Outgoing {
        Outgoing { method: "GET", url: format!("{}/models", cfg.base()), headers: headers(cfg, false), body: Vec::new() }
    }

    fn parse_models(&self, cfg: &Endpoint, status: u16, body: &[u8]) -> Result<Vec<String>, ProviderError> {
        let v = document(cfg, status, body)?;
        let list = v.get("data").and_then(Value::as_array).ok_or(ProviderError::Shape("there is no list of models"))?;
        Ok(list.iter().filter_map(|m| m.get("id")?.as_str()).filter(|id| !id.trim().is_empty() && !id.chars().any(crate::mcp::pctext::hidden)).map(str::to_string).collect())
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

    fn parse_chat(&self, cfg: &Endpoint, status: u16, body: &[u8]) -> Result<ChatResponse, ProviderError> {
        let v = document(cfg, status, body)?;
        let choice = v.get("choices").and_then(Value::as_array).and_then(|c| c.first()).ok_or(ProviderError::Shape("there is no answer in it"))?;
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
        let field = |name: &str| message.get(name).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty());
        let thought = inline || field("reasoning") || field("reasoning_content");
        let tool_calls = match message.get("tool_calls") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(calls)) => calls.iter().map(tool_call).collect::<Result<_, _>>()?,
            Some(_) => return Err(ProviderError::Shape("the tool calls are not a list")),
        };
        if content.is_empty() && tool_calls.is_empty() {
            return Err(if finish == Finish::Length { ProviderError::CutOffEmpty { thought } } else { ProviderError::Empty });
        }
        let count = |name: &str| v.get("usage")?.get(name)?.as_u64();
        Ok(ChatResponse { content: content.to_string(), tool_calls, finish, usage: Usage { prompt: count("prompt_tokens"), completion: count("completion_tokens") }, thought })
    }
}

fn headers(cfg: &Endpoint, body: bool) -> Vec<(&'static str, HeaderValue)> {
    let mut h = vec![("Accept", HeaderValue::Plain("application/json"))];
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
        Message::Assistant { content, tool_calls } => {
            let mut v = json!({"role": "assistant", "content": content});
            if !tool_calls.is_empty() {
                v["tool_calls"] = tool_calls.iter().map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": Value::Object(c.arguments.clone()).to_string()}})).collect();
            }
            v
        }
        Message::Tool { call_id, content } => json!({"role": "tool", "tool_call_id": call_id, "content": content}),
    }
}

/// The JSON object of a good response, or the error the server reported.
fn document(cfg: &Endpoint, status: u16, body: &[u8]) -> Result<Value, ProviderError> {
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(ProviderError::TooLarge);
    }
    let v = serde_json::from_slice::<Value>(body);
    // `{"error": {"message": "..."}}` or `{"error": "..."}`; some servers send it with status 200.
    let error = v.as_ref().ok().and_then(|v| v.get("error")).filter(|e| !e.is_null());
    if error.is_some() || !(200..300).contains(&status) {
        let message = error.and_then(|e| e.as_str().or_else(|| e.get("message")?.as_str())).and_then(|m| server_text(cfg, m));
        return Err(ProviderError::Status { status, message });
    }
    match v {
        Ok(v) if v.is_object() => Ok(v),
        Ok(_) => Err(ProviderError::Shape("it is not an object")),
        Err(_) => Err(ProviderError::NotJson),
    }
}

/// The answer without a `<think>` part before it, and whether there was one. One without an end is
/// all thinking.
fn without_thinking(content: &str) -> (&str, bool) {
    let content = content.trim();
    match content.strip_prefix(START) {
        None => (content, false),
        Some(rest) => (rest.split_once(END).map_or("", |(_, answer)| answer.trim()), true),
    }
}

fn tool_call(v: &Value) -> Result<ToolCall, ProviderError> {
    let function = v.get("function").ok_or(ProviderError::Shape("a tool call without a function"))?;
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty());
    let id = text(v.get("id")).ok_or(ProviderError::Shape("a tool call without an id"))?;
    let name = text(function.get("name")).ok_or(ProviderError::Shape("a tool call without a name"))?;
    let arguments = function.get("arguments").and_then(Value::as_str).ok_or(ProviderError::ToolArguments)?;
    match serde_json::from_str(arguments) {
        Ok(Value::Object(arguments)) => Ok(ToolCall { id, name, arguments }),
        // A tool without arguments.
        _ if arguments.trim().is_empty() => Ok(ToolCall { id, name, arguments: Map::new() }),
        _ => Err(ProviderError::ToolArguments),
    }
}
