//! What every provider of a model shares: the key, the address, the request and response shapes and
//! the traits for a provider's format ([`Adapter`]) and for the network ([`Transport`]). Rules 120 to 123.

use super::address::{Address, KeyRule, Place};
use super::data::DataLine;
use crate::findings::shorten;
use crate::mcp::pctext::{hidden, make_visible};
use crate::mcp::Cancel;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fmt;

/// What stands in place of a key wherever one could be seen.
pub const MASK: &str = "(hidden)";
/// The name TMOP gives itself. A header like the others, so the preview shows it. Some services refuse a
/// request without one.
pub const USER_AGENT: &str = concat!("TMOP/", env!("CARGO_PKG_VERSION"));
/// The largest response that is read.
pub const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
/// The most characters of a server's own error message that are kept.
pub const MAX_ERROR_TEXT: usize = 300;
/// The shortest part of a key that is taken out of a server's text.
pub(super) const KEY_PART: usize = 8;
/// A shorter key is a word a local server ignores ("ollama", "lm-studio"), which an answer may well use:
/// answers and model names are searched only for a longer one.
pub(super) const REAL_KEY: usize = 16;
/// What stands in place of a text that held the key in another spelling.
pub const KEY_IN_TEXT: &str = "(not shown: the text had the key in it)";

/// A key or token. It cannot be printed or serialized; only [`Secret::expose`] gives the value. Its bytes
/// are overwritten when it is dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value, for the one that writes the header to the network.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // Taking the text out and turning it into bytes copies nothing. The spare room behind the text can
        // have a longer earlier one, so it is made part of it; it is there already, so nothing moves.
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.resize(bytes.capacity(), 0);
        wipe(&mut bytes);
    }
}

/// Overwrites `bytes` with zeros. The writes are volatile, as a compiler may leave out others to memory
/// that is freed next. A test sees that this is called, for how many bytes, and that they are zero while
/// they can still be read. It cannot see memory after it is freed, so not what a plain write would become.
pub(super) fn wipe(bytes: &mut [u8]) {
    #[cfg(test)]
    WIPED.with(|w| w.set(w.get() + bytes.len()));
    for b in bytes.iter_mut() {
        // SAFETY: `b` is a valid reference. A volatile write is not optimized away.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
thread_local! {
    /// How many bytes [`wipe`] got on this thread.
    pub(super) static WIPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(MASK)
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(MASK)
    }
}

// ---------------------------------------------------------------------------------------------
// Where the model is and what it can.

/// How a model is told the shape of its answer, the strictest first (rule 127).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputMode {
    /// A JSON schema the server enforces.
    #[default]
    Schema,
    /// Any JSON object; the shape is described in the system message.
    JsonObject,
    /// No answer format; the shape is described in the system message.
    Described,
}

impl OutputMode {
    /// The one to try when a server refuses this one.
    pub fn simpler(self) -> Option<OutputMode> {
        match self {
            OutputMode::Schema => Some(OutputMode::JsonObject),
            OutputMode::JsonObject => Some(OutputMode::Described),
            OutputMode::Described => None,
        }
    }
}

/// The name of the field with the token limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TokenField {
    /// `max_tokens`: older, but the one most local servers know.
    #[default]
    MaxTokens,
    /// `max_completion_tokens`: OpenAI's reasoning models accept only this one.
    MaxCompletionTokens,
}

/// What the server and the model can, as a test of the connection found out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub tools: bool,
    pub output: OutputMode,
    pub token_field: TokenField,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self { tools: true, output: OutputMode::default(), token_field: TokenField::default() }
    }
}

/// Why a model or key cannot be used. No value is quoted: it could hold a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadEndpoint {
    Model,
    Key,
    /// There is a key, and this address must not get one ([`KeyRule::Refused`]).
    KeyNotAllowed,
}

impl fmt::Display for BadEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            BadEndpoint::Model => "No model is chosen",
            BadEndpoint::Key => "The key has a character in it that a key cannot have, such as a space or a line break",
            BadEndpoint::KeyNotAllowed => "TMOP does not send a key over plain http to the internet. Use an address that begins with https://",
        })
    }
}

impl std::error::Error for BadEndpoint {}

/// The model a request goes to (rule 185). Made only by [`Endpoint::new`], from an address that was checked and
/// with a key only where one may go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    address: Address,
    model: String,
    key: Option<Secret>,
    pub capabilities: Capabilities,
}

impl Endpoint {
    /// `address` as the provider gives it, usually with `/v1` at the end. An empty key is none.
    pub fn new(address: &Address, model: &str, key: Option<Secret>, capabilities: Capabilities) -> Result<Endpoint, BadEndpoint> {
        let model = model.trim();
        if model.is_empty() {
            return Err(BadEndpoint::Model);
        }
        let key = key.map(|k| Secret::new(k.expose().trim())).filter(|k| !k.expose().is_empty());
        if key.as_ref().is_some_and(|k| !k.expose().bytes().all(|b| b.is_ascii_graphic())) {
            return Err(BadEndpoint::Key);
        }
        if key.is_some() && address.key_rule() == KeyRule::Refused {
            return Err(BadEndpoint::KeyNotAllowed);
        }
        Ok(Endpoint { address: address.clone(), model: model.to_string(), key, capabilities })
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    /// The address as it is written, without a slash at the end.
    pub fn base(&self) -> &str {
        self.address.as_str()
    }

    /// A request to `path` below the address, with these headers and the key, when there is one. The slash
    /// is put here, so no `path` can change the host.
    pub(super) fn request(&self, method: &'static str, path: &'static str, headers: &[(&'static str, &'static str)], body: Vec<u8>) -> Outgoing {
        let mut headers: Vec<_> = headers.iter().map(|(n, v)| (*n, HeaderValue::Plain(v))).collect();
        headers.extend(self.key.clone().map(|k| ("Authorization", HeaderValue::Bearer(k))));
        Outgoing { method, url: format!("{}/{path}", self.base()), place: self.address.place(), headers, body }
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn key(&self) -> Option<&Secret> {
        self.key.as_ref()
    }

    /// `text` without the key (rule 120): each part of it of [`KEY_PART`] characters or more is masked.
    /// When the key or such a part is still there in another spelling (other letter case, URL or JSON
    /// escapes, invisible characters in it), the whole text is replaced by [`KEY_IN_TEXT`]. That second
    /// look is not made for a key shorter than [`KEY_PART`].
    pub fn scrub(&self, text: &str) -> String {
        let Some(key) = self.key.as_ref().map(Secret::expose) else { return text.to_string() };
        let part = key.len().min(KEY_PART);
        let pieces: HashSet<&[u8]> = key.as_bytes().windows(part).collect();
        // Which bytes of the text belong to a part of the key. The key is ASCII, so a match never
        // begins or ends inside a character.
        let mut covered = vec![false; text.len()];
        for (at, w) in text.as_bytes().windows(part).enumerate() {
            if pieces.contains(w) {
                covered[at..at + part].fill(true);
            }
        }
        let mut out = String::with_capacity(text.len());
        let mut inside = false;
        for (at, c) in text.char_indices() {
            if !covered[at] {
                out.push(c);
            } else if !inside {
                out.push_str(MASK);
            }
            inside = covered[at];
        }
        if key.len() >= KEY_PART && self.disguised(&out) {
            return KEY_IN_TEXT.to_string();
        }
        out
    }

    /// Whether a part of the key is in `text` when letter case, escapes and invisible characters are
    /// taken away.
    fn disguised(&self, text: &str) -> bool {
        let Some(key) = self.key.as_ref().map(|k| k.expose().to_ascii_lowercase()) else { return false };
        let pieces: HashSet<&[u8]> = key.as_bytes().windows(KEY_PART).collect();
        let mut text: String = text.to_string();
        // Escapes can be in escapes ("%2573"); three rounds are more than any server makes.
        for _ in 0..4 {
            text = text.chars().filter(|c| !hidden(*c)).collect::<String>().to_ascii_lowercase();
            if text.as_bytes().windows(KEY_PART).any(|w| pieces.contains(w)) {
                return true;
            }
            let next = unescaped(&text);
            if next == text {
                break;
            }
            text = next;
        }
        false
    }

    /// An answer of the model without the key, see [`REAL_KEY`].
    pub(super) fn scrub_answer(&self, text: &str) -> String {
        if self.key.as_ref().is_some_and(|k| k.expose().len() >= REAL_KEY) {
            self.scrub(text)
        } else {
            text.to_string()
        }
    }
}

/// `text` with its URL escapes ("%41") and JSON escapes ("\u0041", "\/") undone once. An escape of
/// something that is not ASCII stays: a key has none.
fn unescaped(text: &str) -> String {
    let ascii = |hex: Option<&str>| hex.filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|h| u8::from_str_radix(h, 16).ok()).filter(u8::is_ascii).map(char::from);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let (c, len) = match c {
            '%' => ascii(rest.get(1..3)).map_or((c, 1), |c| (c, 3)),
            '\\' if rest[1..].starts_with("u00") => ascii(rest.get(4..6)).map_or((c, 1), |c| (c, 6)),
            '\\' if rest[1..].starts_with(['/', '\\', '"']) => (rest[1..].chars().next().unwrap_or(c), 2),
            c => (c, c.len_utf8()),
        };
        out.push(c);
        rest = &rest[len..];
    }
    out
}

// ---------------------------------------------------------------------------------------------
// A request and its preview (rule 121).

/// The value of a header: one that may be shown, or one with the key in it, which the preview masks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeaderValue {
    Plain(&'static str),
    /// `Bearer` and the key.
    Bearer(Secret),
    /// The key alone, for a header with a name of its own ("x-api-key").
    Key(Secret),
}

impl HeaderValue {
    /// The value as it goes to the network.
    pub fn expose(&self) -> String {
        match self {
            HeaderValue::Plain(v) => v.to_string(),
            HeaderValue::Bearer(key) => format!("Bearer {}", key.expose()),
            HeaderValue::Key(key) => key.expose().to_string(),
        }
    }

    /// The value as a person sees it.
    pub fn shown(&self) -> String {
        match self {
            HeaderValue::Plain(v) => v.to_string(),
            HeaderValue::Bearer(key) => format!("Bearer {key}"),
            HeaderValue::Key(key) => key.to_string(),
        }
    }
}

/// One HTTP request, complete: a transport adds only what the protocol needs (`Host`, `Content-Length`).
/// Only an [`Endpoint`] makes one, and nothing can be changed afterwards, so its address was checked and its
/// key is the one of that endpoint (rule 185).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outgoing {
    method: &'static str,
    url: String,
    place: Place,
    headers: Vec<(&'static str, HeaderValue)>,
    body: Vec<u8>,
}

/// What *What is sent?* shows. `body` is the body of the request itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview<'a> {
    pub method: &'static str,
    pub url: &'a str,
    pub headers: Vec<(&'static str, String)>,
    pub body: &'a [u8],
}

impl Outgoing {
    pub fn method(&self) -> &'static str {
        self.method
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Where it goes, as the checked address says.
    pub fn place(&self) -> Place {
        self.place
    }

    pub fn headers(&self) -> &[(&'static str, HeaderValue)] {
        &self.headers
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// Any request at all, for the tests of what a transport refuses.
    #[cfg(test)]
    pub(super) fn unchecked(method: &'static str, url: String, place: Place, headers: Vec<(&'static str, HeaderValue)>, body: Vec<u8>) -> Outgoing {
        Outgoing { method, url, place, headers, body }
    }

    pub fn preview(&self) -> Preview<'_> {
        Preview { method: self.method, url: &self.url, headers: self.headers.iter().map(|(n, v)| (*n, v.shown())).collect(), body: &self.body }
    }
}

/// What came back: the status, the body, and the one header that is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incoming {
    pub status: u16,
    pub body: Vec<u8>,
    /// `Retry-After` in seconds ([`retry_after`]).
    pub retry_after: Option<u64>,
}

impl Incoming {
    /// A response without `Retry-After`.
    pub fn new(status: u16, body: Vec<u8>) -> Self {
        Self { status, body, retry_after: None }
    }
}

/// The seconds of a `Retry-After` header, at most a day. `None` for a date (the other form it can have)
/// and for anything else.
pub fn retry_after(value: &str) -> Option<u64> {
    let value = value.trim();
    let digits = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| value.parse::<u64>().unwrap_or(u64::MAX).min(86_400))
}

/// Why there is no response. The words are fixed: no address, header or body is in them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetError {
    Cancelled,
    /// The address, the method or a header is written in a way that is not sent; nothing was tried.
    NotSent,
    /// No connection (nothing listens there, the name is not known, the certificate is refused).
    NoConnection,
    TimedOut,
    /// More than [`MAX_RESPONSE_BYTES`].
    TooLarge,
    /// The connection ended before the response did.
    Interrupted,
    /// What came back is not HTTP.
    NotHttp,
    /// On Linux and macOS the program `curl` does the request, and it is missing or too old.
    NoCurl,
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            NetError::Cancelled => "Cancelled",
            NetError::NotSent => "TMOP did not send this request, as it does not accept how its address or a header is written",
            NetError::NoConnection => "No connection to the model's address",
            NetError::TimedOut => "The model did not answer in time",
            NetError::TooLarge => TOO_LARGE,
            NetError::Interrupted => "The connection ended before the answer was complete",
            NetError::NotHttp => "What is at the model's address does not answer in HTTP",
            NetError::NoCurl => "TMOP needs the program curl (7.63 or newer) to ask a model, and could not use it",
        })
    }
}

const TOO_LARGE: &str = "The answer is larger than TMOP reads (2 MB)";

/// The network. It sends `r` as it is, follows no redirect (a header would go to another host), stops
/// reading past [`MAX_RESPONSE_BYTES`] and gives up soon after `cancel` was raised.
pub trait Transport: Send + Sync {
    fn send(&self, r: &Outgoing, cancel: &Cancel) -> Result<Incoming, NetError>;
}

// ---------------------------------------------------------------------------------------------
// A chat, in no provider's format.

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    System(String),
    User(String),
    /// What the model said earlier in the chat (for the tool loop).
    Assistant { content: Option<String>, tool_calls: Vec<ToolCall>, opaque: Opaque },
    /// The result of a tool call.
    Tool { call_id: String, content: DataLine },
}

/// Fields of a response that only its provider understands, such as a model's thinking. Some servers
/// refuse the next request without them, so they are sent back as they came. They are never shown as an
/// answer and never checked as one. Only the provider they came from gets them; what a model wrote in them
/// about the PC is not in `pc_text`.
#[derive(Clone, Default, PartialEq)]
pub struct Opaque(pub(super) Map<String, Value>);

impl Opaque {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Opaque {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Opaque({} fields)", self.0.len())
    }
}

/// A tool the model may ask for.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments.
    pub parameters: Value,
}

/// Why a tool call cannot be carried out. The others of the same answer can.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadCall {
    /// It names no tool.
    NoName,
    /// Its arguments are no JSON object.
    Arguments,
}

impl fmt::Display for BadCall {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            BadCall::NoName => "The call does not name a tool",
            BadCall::Arguments => "The arguments are not a JSON object",
        })
    }
}

/// The model asks for a tool. Name and arguments are the model's: check them before use, and never log
/// them, since they can hold whatever the server echoed, also the key. `Debug` prints only the size of the
/// arguments.
#[derive(Clone, PartialEq)]
pub struct ToolCall {
    /// The server's id, or one TMOP gave when there was none ("tmop_call_2_1": the first call of answer 2).
    pub id: String,
    /// Empty when there was none.
    pub name: String,
    /// The arguments as they came.
    pub raw: String,
    /// The arguments read, or why the call has to be answered with an error.
    pub arguments: Result<Map<String, Value>, BadCall>,
    pub opaque: Opaque,
}

impl fmt::Debug for ToolCall {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let arguments = self.arguments.as_ref().map(Map::len);
        write!(f, "ToolCall({} characters of name, {} bytes of arguments, fields: {arguments:?}, {:?})", self.name.chars().count(), self.raw.len(), self.opaque)
    }
}

/// The format of the answer in one request.
#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    Text,
    JsonObject,
    Schema { name: &'static str, schema: Value },
}

/// How much a model that can think may do so. Which of them a model knows is its own matter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effort {
    /// No thinking.
    Off,
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl Effort {
    pub const ALL: [Effort; 7] = [Effort::Off, Effort::Minimal, Effort::Low, Effort::Medium, Effort::High, Effort::XHigh, Effort::Max];

    pub fn word(self) -> &'static str {
        match self {
            Effort::Off => "none",
            Effort::Minimal => "minimal",
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::XHigh => "xhigh",
            Effort::Max => "max",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatRequest {
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub output: Output,
    /// The most tokens of the answer, a model's thinking included.
    pub max_tokens: u32,
    /// `None`: the field is not sent and the model's default holds.
    pub effort: Option<Effort>,
    /// `None`: not sent. Some reasoning models refuse it.
    pub temperature: Option<f64>,
}

/// Why the model stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    Stop,
    /// The token limit.
    Length,
    ToolCalls,
    ContentFilter,
    /// Anything else, or not said.
    Other,
}

/// Token counts, as far as the server says them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Fewer than the prompt must have can mean that the server cut it.
    pub prompt: Option<u64>,
    pub completion: Option<u64>,
}

/// What the server answered. Its `Debug` output has `content` in it, which can hold whatever a server echoed
/// (a short key is not searched for there): never log it.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatResponse {
    /// The answer without the model's thinking; empty only when there are tool calls.
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish: Finish,
    pub usage: Usage,
    /// The model also gave its thinking, which is not part of `content`.
    pub thought: bool,
    /// For [`Message::Assistant`], when the chat goes on.
    pub opaque: Opaque,
}

/// Why a response is no answer (rules 122 and 123). A text in it is the server's, made visible, short
/// and without the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderError {
    /// The server reported an error: the status and its own words, when it gave any.
    Status { status: u16, message: Option<String> },
    TooLarge,
    NotJson,
    /// JSON, but not of this interface: what is wrong.
    Shape(&'static str),
    /// No answer, because the token limit was used up; `thought`: by the model's thinking.
    CutOffEmpty { thought: bool },
    /// No answer, and not because of the limit.
    Empty,
    /// The model refused.
    Refused(String),
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ProviderError::Status { status, message: Some(m) } => write!(f, "The server reported an error ({status}): {m}"),
            ProviderError::Status { status, message: None } => write!(f, "The server reported an error ({status})"),
            ProviderError::TooLarge => f.write_str(TOO_LARGE),
            ProviderError::NotJson => f.write_str("The answer is not JSON: something else may be at this address"),
            ProviderError::Shape(what) => write!(f, "The answer does not have the expected form: {what}"),
            ProviderError::CutOffEmpty { thought: true } => f.write_str("Empty answer, cut off at the token limit: the model used all of it for thinking. Raise the limit or turn thinking off"),
            ProviderError::CutOffEmpty { thought: false } => f.write_str("Empty answer, cut off at the token limit"),
            ProviderError::Empty => f.write_str("The model gave an empty answer"),
            ProviderError::Refused(m) => write!(f, "The model refused: {m}"),
        }
    }
}

impl std::error::Error for ProviderError {}

/// A server's own words, safe to show: without the key, visible, short.
pub(super) fn server_text(cfg: &Endpoint, text: &str) -> Option<String> {
    // The key goes before the cut, which could leave a part of it that is too short to be found. Of a
    // very long text only the beginning is looked at; the end of that can be such a part, so it goes.
    let near = text.char_indices().nth(MAX_ERROR_TEXT * 20).map(|(at, _)| &text[..at]);
    let mut text = cfg.scrub(near.unwrap_or(text).trim());
    if near.is_some() {
        let keep = text.chars().count().saturating_sub(KEY_PART);
        text = text.chars().take(keep).collect();
    }
    (!text.is_empty()).then(|| shorten(&make_visible(&text), MAX_ERROR_TEXT))
}

/// A provider's format. Pure: it makes requests and reads responses, and sends nothing.
pub trait Adapter: Send + Sync {
    /// The request for the list of models.
    fn models_request(&self, cfg: &Endpoint) -> Outgoing;
    fn parse_models(&self, cfg: &Endpoint, status: u16, body: &[u8]) -> Result<Vec<String>, ProviderError>;
    fn chat_request(&self, cfg: &Endpoint, req: &ChatRequest) -> Outgoing;
    /// `turn`: the number of this request in its chat, for the ids of tool calls that came without one.
    fn parse_chat(&self, cfg: &Endpoint, turn: u32, status: u16, body: &[u8]) -> Result<ChatResponse, ProviderError>;
}

/// Why [`exchange`] gave no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Net(NetError),
    /// The response is no answer. `retry_after`: the seconds after which the server wants to be asked again.
    Provider { error: ProviderError, retry_after: Option<u64> },
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Failure::Net(e) => e.fmt(f),
            Failure::Provider { error, .. } => error.fmt(f),
        }
    }
}

impl std::error::Error for Failure {}

/// Sends a request made before (the one the preview showed) and reads the answer. An answer that
/// comes after `cancel` was raised is dropped. `turn` is the number of this request in its chat: a caller that
/// goes on with a chat counts it up, so that no made-up id of a tool call is in it twice.
pub fn exchange(adapter: &dyn Adapter, transport: &dyn Transport, cfg: &Endpoint, turn: u32, request: &Outgoing, cancel: &Cancel) -> Result<ChatResponse, Failure> {
    let cancelled = || if cancel.is_cancelled() { Err(Failure::Net(NetError::Cancelled)) } else { Ok(()) };
    cancelled()?;
    let got = transport.send(request, cancel);
    cancelled()?;
    let got = got.map_err(Failure::Net)?;
    adapter.parse_chat(cfg, turn, got.status, &got.body).map_err(|error| Failure::Provider { error, retry_after: got.retry_after })
}
