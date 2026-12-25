//! JSON-RPC 2.0 messages and the MCP methods: pure functions from one message to its reply.
//!
//! Rule 84: which protocol era serves a request is decided per request, as the dual-era rules say
//! (<https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning>, "A dual-era
//! server selects its behavior from how the client opens"):
//!
//! - A request whose `params._meta` holds `io.modelcontextprotocol/protocolVersion` is served
//!   statelessly by revision 2026-07-28: no earlier request matters, the version must be
//!   2026-07-28 (otherwise `-32022` with `data.supported` and `data.requested`), the client
//!   capabilities must be there (otherwise `-32602`), and every result carries
//!   `resultType: "complete"` and the server's identity in `_meta`.
//! - `initialize` starts the older lifecycle (2025-11-25, 2025-06-18) for the rest of the
//!   process; after it, requests without that `_meta` are served by the negotiated revision, with
//!   results in its shape (no `resultType`).
//! - Any other request without that `_meta` and before `initialize` is malformed for 2026-07-28
//!   and gets `-32602`; `ping` is answered in the older lifecycle only (2026-07-28 removed it).
//! - A method the server does not implement gets `-32601`; an unknown tool `-32602`; arguments a
//!   tool refuses come back as a tool result with `isError: true`.

use super::{Cancel, ServeOptions, ToolError, ToolInfo, ToolRegistry};
use serde_json::{json, Map, Value};

/// The stateless revision, served per request.
pub const MODERN_VERSION: &str = "2026-07-28";
/// The revisions of the older lifecycle (`initialize`), newest first.
pub const LEGACY_VERSIONS: [&str; 2] = ["2025-11-25", "2025-06-18"];
/// Every supported revision, newest first, as listed in `server/discover` and in `-32022`.
pub const SUPPORTED_VERSIONS: [&str; 3] = [MODERN_VERSION, LEGACY_VERSIONS[0], LEGACY_VERSIONS[1]];

// Error codes. https://modelcontextprotocol.io/specification/2026-07-28/basic/index#error-codes
pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
/// `UnsupportedProtocolVersionError`, https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning
pub const UNSUPPORTED_VERSION: i64 = -32022;

/// `_meta` keys of a 2026-07-28 request and result.
/// https://modelcontextprotocol.io/specification/2026-07-28/basic/index#_meta
pub const META_PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub const META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
pub const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// How long a client may cache `server/discover` and `tools/list` (the list is fixed for the
/// life of the process). `ttlMs` and `cacheScope` are required on both results in 2026-07-28:
/// https://modelcontextprotocol.io/specification/2026-07-28/changelog (minor change 5).
pub const CACHE_TTL_MS: u64 = 300_000;

/// A request whose envelope is valid JSON-RPC 2.0 with an id MCP allows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Request {
    /// The id as the client sent it, echoed in the reply.
    pub id: Value,
    /// The id as a key for cancellation ([`id_key`]).
    pub key: String,
    pub method: String,
    /// The params object (an empty one when the request had none).
    pub params: Map<String, Value>,
}

/// One line from the client, sorted.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Incoming {
    Request(Request),
    /// `notifications/cancelled` for the request with this [`id_key`].
    Cancel(String),
    /// Nothing to do and nothing to answer: another notification, a response from the client, an
    /// empty line, or a malformed notification (a notification never gets a reply).
    Ignore,
    /// A reply to send as it is (an error about the line itself).
    Reply(Value),
}

/// The key of a request id: MCP ids are a string or an integer, never null
/// (https://modelcontextprotocol.io/specification/2026-07-28/basic/index#requests: "Requests MUST
/// include a string or integer ID", "the ID MUST NOT be null"). `None` for anything else.
pub(crate) fn id_key(id: &Value) -> Option<String> {
    match id {
        Value::String(s) => Some(format!("s:{s}")),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(format!("n:{n}")),
        _ => None,
    }
}

/// An error reply. `id` is left out when the request's id could not be read: the schema has
/// `id?: RequestId` on error responses
/// (https://modelcontextprotocol.io/specification/2026-07-28/basic/index#error-responses, "except
/// in error cases where the ID could not be read due to a malformed request").
pub(crate) fn error(id: Option<&Value>, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut err = Map::new();
    err.insert("code".into(), code.into());
    err.insert("message".into(), message.into());
    if let Some(data) = data {
        err.insert("data".into(), data);
    }
    let mut msg = Map::new();
    msg.insert("jsonrpc".into(), "2.0".into());
    if let Some(id) = id {
        msg.insert("id".into(), id.clone());
    }
    msg.insert("error".into(), Value::Object(err));
    Value::Object(msg)
}

fn result(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// Sorts one line (without its newline) into a request, a cancellation, a reply about the line, or
/// nothing. Never panics, whatever the bytes.
pub(crate) fn classify(line: &[u8]) -> Incoming {
    // A UTF-8 byte order mark: RFC 8259 lets a parser ignore one, and some Windows tools write it.
    let line = line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line);
    if line.iter().all(|b| b.is_ascii_whitespace()) {
        return Incoming::Ignore;
    }
    // serde_json checks UTF-8 and stops at 128 levels of nesting, so a deep line is an error, not
    // a stack overflow.
    let value: Value = match serde_json::from_slice(line) {
        Ok(v) => v,
        Err(_) => return Incoming::Reply(error(None, PARSE_ERROR, "Parse error", None)),
    };
    let obj = match value {
        Value::Object(obj) => obj,
        // Batches were removed in 2025-06-18:
        // https://modelcontextprotocol.io/specification/2025-06-18/changelog (major change 1).
        Value::Array(_) => {
            return Incoming::Reply(error(None, INVALID_REQUEST, "Invalid Request: batches are not supported", None))
        }
        _ => return Incoming::Reply(error(None, INVALID_REQUEST, "Invalid Request: not an object", None)),
    };
    let has_id = obj.contains_key("id");
    let id = obj.get("id").filter(|id| id_key(id).is_some());
    let Some(method) = obj.get("method") else {
        // A response from the client (stdio clients must not send them) is dropped; answering it
        // could start a loop.
        if obj.contains_key("result") || obj.contains_key("error") {
            return Incoming::Ignore;
        }
        return Incoming::Reply(error(id, INVALID_REQUEST, "Invalid Request: no method", None));
    };
    let version_ok = obj.get("jsonrpc").and_then(Value::as_str) == Some("2.0");
    if !has_id {
        // A notification: "The receiver MUST NOT send a response."
        // https://modelcontextprotocol.io/specification/2026-07-28/basic/index#notifications
        if !version_ok || method.as_str() != Some("notifications/cancelled") {
            return Incoming::Ignore;
        }
        // Invalid cancellations SHOULD be ignored:
        // https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/cancellation#error-handling
        return match obj.get("params").and_then(|p| p.get("requestId")).and_then(id_key) {
            Some(key) => Incoming::Cancel(key),
            None => Incoming::Ignore,
        };
    }
    let Some(id) = id else {
        return Incoming::Reply(error(None, INVALID_REQUEST, "Invalid Request: the id must be a string or an integer", None));
    };
    if !version_ok {
        return Incoming::Reply(error(Some(id), INVALID_REQUEST, "Invalid Request: jsonrpc must be \"2.0\"", None));
    }
    let Some(method) = method.as_str() else {
        return Incoming::Reply(error(Some(id), INVALID_REQUEST, "Invalid Request: the method must be a string", None));
    };
    let params = match obj.get("params") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(p)) => p.clone(),
        Some(_) => return Incoming::Reply(error(Some(id), INVALID_PARAMS, "Invalid params: params must be an object", None)),
    };
    Incoming::Request(Request { key: id_key(id).unwrap_or_default(), id: id.clone(), method: method.to_owned(), params })
}

/// The revision an `initialize` with `requested` gets. "If the server supports the requested
/// protocol version, it MUST respond with the same version. Otherwise, the server MUST respond with
/// another protocol version it supports. This SHOULD be the latest version supported by the
/// server." (https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle#version-negotiation)
/// The latest revision of this lifecycle is 2025-11-25; a client that asks for one older than
/// 2025-06-18 is offered 2025-06-18 instead, the revision closest to what it knows (the design of
/// #341). Dates compare as text, so anything that is not a date after 2025-06-18 counts as older.
pub fn negotiate_legacy(requested: &str) -> &'static str {
    if let Some(v) = LEGACY_VERSIONS.iter().find(|v| **v == requested) {
        return v;
    }
    let date_like = requested.len() == 10 && requested.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() });
    if date_like && requested > LEGACY_VERSIONS[1] {
        LEGACY_VERSIONS[0]
    } else {
        LEGACY_VERSIONS[1]
    }
}

/// What the server remembers between requests: only the revision `initialize` negotiated.
#[derive(Debug, Default)]
pub(crate) struct Session {
    pub legacy: Option<&'static str>,
}

/// Which revision's shape a result takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Era {
    Modern,
    Legacy,
}

/// The reply to one request (requests always get one).
pub(crate) fn handle<T: ToolRegistry + ?Sized>(
    session: &mut Session,
    req: &Request,
    registry: &T,
    options: &ServeOptions,
    cancel: &Cancel,
) -> Value {
    let id = &req.id;
    if req.method == "initialize" {
        return initialize(session, req, options);
    }
    let meta = req.params.get("_meta").and_then(Value::as_object);
    if let Some(version) = meta.and_then(|m| m.get(META_PROTOCOL_VERSION)) {
        // https://modelcontextprotocol.io/specification/2026-07-28/basic/index#_meta, per-request
        // protocol fields: protocolVersion and clientCapabilities are required.
        let Some(version) = version.as_str() else {
            return error(Some(id), INVALID_PARAMS, "Invalid params: _meta protocolVersion must be a string", None);
        };
        if version != MODERN_VERSION {
            // https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning#protocol-version-negotiation
            let message = if LEGACY_VERSIONS.contains(&version) {
                "Unsupported protocol version: this revision is served only after initialize"
            } else {
                "Unsupported protocol version"
            };
            return error(Some(id), UNSUPPORTED_VERSION, message, Some(json!({"supported": SUPPORTED_VERSIONS, "requested": version})));
        }
        if !meta.and_then(|m| m.get(META_CLIENT_CAPABILITIES)).is_some_and(Value::is_object) {
            return error(Some(id), INVALID_PARAMS, "Invalid params: _meta must hold io.modelcontextprotocol/clientCapabilities", None);
        }
        return match req.method.as_str() {
            "server/discover" => modern(id, discover(options), options),
            "tools/list" => list_tools(req, registry, Era::Modern, options),
            "tools/call" => call_tool(req, registry, Era::Modern, options, cancel),
            // ping was removed in 2026-07-28: https://modelcontextprotocol.io/specification/2026-07-28/changelog (major change 5).
            _ => error(Some(id), METHOD_NOT_FOUND, "Method not found", None),
        };
    }
    match (req.method.as_str(), session.legacy) {
        // https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/ping: an empty result.
        // Allowed before initialize too (lifecycle: "SHOULD NOT send requests other than pings").
        ("ping", _) => result(id, json!({})),
        ("tools/list", Some(_)) => list_tools(req, registry, Era::Legacy, options),
        ("tools/call", Some(_)) => call_tool(req, registry, Era::Legacy, options, cancel),
        // "A request missing any required field is malformed; the server MUST reject it with
        // JSON-RPC error code -32602": https://modelcontextprotocol.io/specification/2026-07-28/basic/index#_meta
        ("server/discover" | "tools/list" | "tools/call", _) => error(
            Some(id),
            INVALID_PARAMS,
            "Invalid params: _meta must hold io.modelcontextprotocol/protocolVersion (2026-07-28), or send initialize first (2025-11-25, 2025-06-18)",
            None,
        ),
        _ => error(Some(id), METHOD_NOT_FOUND, "Method not found", None),
    }
}

fn server_info(options: &ServeOptions) -> Value {
    json!({"name": options.server_name, "version": options.server_version})
}

/// The tools capability: the list never changes while the process runs, so no `listChanged`.
fn capabilities() -> Value {
    json!({"tools": {}})
}

/// A 2026-07-28 result: `resultType` is required on every result
/// (https://modelcontextprotocol.io/specification/2026-07-28/basic/index#resulttype) and the
/// server SHOULD name itself in each result's `_meta` (#_meta, per-response protocol fields).
fn modern(id: &Value, mut body: Map<String, Value>, options: &ServeOptions) -> Value {
    body.insert("resultType".into(), "complete".into());
    let mut meta = Map::new();
    meta.insert(META_SERVER_INFO.into(), server_info(options));
    body.insert("_meta".into(), Value::Object(meta));
    result(id, Value::Object(body))
}

/// https://modelcontextprotocol.io/specification/2026-07-28/server/discover (DiscoverResult).
fn discover(options: &ServeOptions) -> Map<String, Value> {
    let mut body = Map::new();
    body.insert("supportedVersions".into(), json!(SUPPORTED_VERSIONS));
    body.insert("capabilities".into(), capabilities());
    body.insert("instructions".into(), options.instructions.clone().into());
    body.insert("ttlMs".into(), CACHE_TTL_MS.into());
    body.insert("cacheScope".into(), "public".into());
    body
}

/// https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle#initialization
fn initialize(session: &mut Session, req: &Request, options: &ServeOptions) -> Value {
    let Some(requested) = req.params.get("protocolVersion").and_then(Value::as_str) else {
        return error(Some(&req.id), INVALID_PARAMS, "Invalid params: protocolVersion must be a string", None);
    };
    let version = negotiate_legacy(requested);
    session.legacy = Some(version);
    result(
        &req.id,
        json!({
            "protocolVersion": version,
            "capabilities": capabilities(),
            "serverInfo": server_info(options),
            "instructions": options.instructions,
        }),
    )
}

/// One tool as `tools/list` shows it:
/// https://modelcontextprotocol.io/specification/2026-07-28/server/tools#tool (and the same
/// fields in 2025-11-25 and 2025-06-18).
fn tool_json(t: &ToolInfo) -> Value {
    let mut o = Map::new();
    o.insert("name".into(), t.name.clone().into());
    if let Some(title) = &t.title {
        o.insert("title".into(), title.clone().into());
    }
    o.insert("description".into(), t.description.clone().into());
    o.insert("inputSchema".into(), t.input_schema.clone());
    if let Some(schema) = &t.output_schema {
        o.insert("outputSchema".into(), schema.clone());
    }
    let a = &t.annotations;
    let mut ann = Map::new();
    for (key, value) in [
        ("readOnlyHint", a.read_only),
        ("destructiveHint", a.destructive),
        ("idempotentHint", a.idempotent),
        ("openWorldHint", a.open_world),
    ] {
        if let Some(v) = value {
            ann.insert(key.into(), v.into());
        }
    }
    if !ann.is_empty() {
        o.insert("annotations".into(), Value::Object(ann));
    }
    Value::Object(o)
}

fn list_tools<T: ToolRegistry + ?Sized>(req: &Request, registry: &T, era: Era, options: &ServeOptions) -> Value {
    // The whole list fits one page, so no cursor is ever handed out and any cursor is invalid:
    // "Invalid cursors SHOULD result in an error with code -32602"
    // (https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/pagination#error-handling).
    if req.params.get("cursor").is_some_and(|c| !c.is_null()) {
        return error(Some(&req.id), INVALID_PARAMS, "Invalid params: unknown cursor", None);
    }
    let tools: Vec<Value> = registry.tools().iter().map(tool_json).collect();
    let mut body = Map::new();
    body.insert("tools".into(), Value::Array(tools));
    match era {
        Era::Modern => {
            body.insert("ttlMs".into(), CACHE_TTL_MS.into());
            body.insert("cacheScope".into(), "public".into());
            modern(&req.id, body, options)
        }
        Era::Legacy => result(&req.id, Value::Object(body)),
    }
}

/// https://modelcontextprotocol.io/specification/2026-07-28/server/tools#error-handling: an
/// unknown tool or a request that does not fit `CallToolRequest` is a protocol error; what the
/// tool refuses or fails at is a result with `isError: true`.
fn call_tool<T: ToolRegistry + ?Sized>(req: &Request, registry: &T, era: Era, options: &ServeOptions, cancel: &Cancel) -> Value {
    let id = &req.id;
    let Some(name) = req.params.get("name").and_then(Value::as_str) else {
        return error(Some(id), INVALID_PARAMS, "Invalid params: name must be a string", None);
    };
    let empty = Map::new();
    let arguments = match req.params.get("arguments") {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(a)) => a,
        Some(_) => return error(Some(id), INVALID_PARAMS, "Invalid params: arguments must be an object", None),
    };
    if !registry.tools().iter().any(|t| t.name == name) {
        return error(Some(id), INVALID_PARAMS, &format!("Unknown tool: {}", super::pctext::escape_hidden(name)), None);
    }
    let mut body = Map::new();
    match registry.call(name, arguments, cancel) {
        // "a tool that returns structured content SHOULD also return the serialized JSON in a
        // TextContent block": https://modelcontextprotocol.io/specification/2026-07-28/server/tools#structured-content
        Ok(output) => {
            let text = serde_json::to_string(&output).unwrap_or_default();
            body.insert("content".into(), json!([{"type": "text", "text": text}]));
            body.insert("structuredContent".into(), Value::Object(output));
            body.insert("isError".into(), false.into());
        }
        Err(ToolError(message)) => {
            body.insert("content".into(), json!([{"type": "text", "text": message}]));
            body.insert("isError".into(), true.into());
        }
    }
    match era {
        Era::Modern => modern(id, body, options),
        Era::Legacy => result(id, Value::Object(body)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(line: &str) -> Request {
        match classify(line.as_bytes()) {
            Incoming::Request(r) => r,
            other => panic!("not a request: {other:?}"),
        }
    }

    fn reply_code(line: &[u8]) -> (Option<Value>, i64) {
        match classify(line) {
            Incoming::Reply(v) => (v.get("id").cloned(), v["error"]["code"].as_i64().unwrap()),
            other => panic!("not a reply: {other:?}"),
        }
    }

    #[test]
    fn ids_are_strings_or_integers() {
        assert_eq!(id_key(&json!(1)), Some("n:1".into()));
        assert_eq!(id_key(&json!(-7)), Some("n:-7".into()));
        assert_eq!(id_key(&json!(u64::MAX)), Some(format!("n:{}", u64::MAX)));
        assert_eq!(id_key(&json!("1")), Some("s:1".into()));
        for bad in [json!(null), json!(1.5), json!(1e300), json!({"a": 1}), json!([1]), json!(true)] {
            assert_eq!(id_key(&bad), None, "{bad}");
        }
    }

    #[test]
    fn a_request_is_read_with_its_params() {
        let r = req(r#"{"jsonrpc":"2.0","id":"a","method":"tools/list","params":{"x":1}}"#);
        assert_eq!((r.id, r.key.as_str(), r.method.as_str()), (json!("a"), "s:a", "tools/list"));
        assert_eq!(r.params["x"], json!(1));
        let r = req("\u{FEFF}{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}");
        assert_eq!((r.id, r.params.len()), (json!(3), 0));
    }

    #[test]
    fn bad_lines_get_an_error_without_an_id() {
        assert_eq!(reply_code(b"{"), (None, PARSE_ERROR));
        assert_eq!(reply_code(b"\xFF\xFE{}"), (None, PARSE_ERROR));
        assert_eq!(reply_code(b"[{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}]"), (None, INVALID_REQUEST));
        assert_eq!(reply_code(b"42"), (None, INVALID_REQUEST));
        assert_eq!(reply_code(br#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#), (None, INVALID_REQUEST));
        assert_eq!(reply_code(br#"{"jsonrpc":"2.0","id":{"a":1},"method":"ping"}"#), (None, INVALID_REQUEST));
        assert_eq!(reply_code(br#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#), (None, INVALID_REQUEST));
        let deep = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
        assert_eq!(reply_code(deep.as_bytes()), (None, PARSE_ERROR));
    }

    #[test]
    fn bad_requests_with_a_readable_id_echo_it() {
        assert_eq!(reply_code(br#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#), (Some(json!(1)), INVALID_REQUEST));
        assert_eq!(reply_code(br#"{"jsonrpc":"2.0","id":1,"method":7}"#), (Some(json!(1)), INVALID_REQUEST));
        assert_eq!(reply_code(br#"{"jsonrpc":"2.0","id":1}"#), (Some(json!(1)), INVALID_REQUEST));
        assert_eq!(reply_code(br#"{"jsonrpc":"2.0","id":1,"method":"ping","params":[1]}"#), (Some(json!(1)), INVALID_PARAMS));
    }

    #[test]
    fn notifications_and_responses_are_never_answered() {
        for line in [
            "",
            "   ",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","method":"no/such/thing"}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":null}}"#,
            r#"{"jsonrpc":"1.0","method":"notifications/cancelled","params":{"requestId":1}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
            r#"{"jsonrpc":"2.0","error":{"code":1,"message":"x"}}"#,
        ] {
            assert_eq!(classify(line.as_bytes()), Incoming::Ignore, "{line}");
        }
        let cancel = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"x","reason":"r"}}"#;
        assert_eq!(classify(cancel.as_bytes()), Incoming::Cancel("s:x".into()));
    }

    #[test]
    fn initialize_offers_a_revision_of_the_older_lifecycle() {
        assert_eq!(negotiate_legacy("2025-11-25"), "2025-11-25");
        assert_eq!(negotiate_legacy("2025-06-18"), "2025-06-18");
        assert_eq!(negotiate_legacy("2025-03-26"), "2025-06-18");
        assert_eq!(negotiate_legacy("2024-11-05"), "2025-06-18");
        assert_eq!(negotiate_legacy("2025-09-01"), "2025-11-25");
        assert_eq!(negotiate_legacy("2026-07-28"), "2025-11-25");
        assert_eq!(negotiate_legacy("2099-01-01"), "2025-11-25");
        assert_eq!(negotiate_legacy(""), "2025-06-18");
        assert_eq!(negotiate_legacy("latest"), "2025-06-18");
        assert_eq!(negotiate_legacy("9999-99-99x"), "2025-06-18");
    }
}
