//! JSON-RPC 2.0 messages and the MCP methods: pure functions from one message to its reply.
//!
//! Rule 84: which protocol era serves a request is decided per request, as the dual-era rules say
//! (<https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning>, "A dual-era
//! server selects its behavior from how the client opens"):
//!
//! - A request whose `params._meta` holds `io.modelcontextprotocol/protocolVersion` is served
//!   statelessly by revision 2026-07-28: no earlier request matters, the version must be
//!   2026-07-28 (otherwise `-32022` with `data.supported`, which lists only 2026-07-28, and
//!   `data.requested`), the client capabilities must be there (otherwise `-32602`), and every result carries
//!   `resultType: "complete"` and the server's identity in `_meta`.
//! - `initialize` starts the older lifecycle (2025-11-25, 2025-06-18) for the rest of the
//!   process; after it, requests without that `_meta` are served by the negotiated revision, with
//!   results in its shape (no `resultType`).
//! - Any other request without that `_meta` and before `initialize` is malformed for 2026-07-28
//!   and gets `-32602`; `ping` is answered in the older lifecycle only (2026-07-28 removed it).
//! - A method the server does not implement gets `-32601`; an unknown tool `-32602`; arguments
//!   that do not fit the tool's input schema ([`schema::check_arguments`], run before the tool) or
//!   that the tool refuses come back as a tool result with `isError: true`.
//! - Client input quoted in an error (a tool name, a version) is cut to [`QUOTE_LIMIT`]
//!   characters with hidden characters made visible; the reply never grows with the input.
//! - Every string of a tool result is passed through [`make_all_visible`], and a tool's error
//!   text is the tool's own message plus, separately, the PC text it is about as a `pc_text`
//!   object (rule 85).
//!
//! Clients older than 2025-06-18 cannot connect: an `initialize` asking for 2025-03-26 or
//! 2024-11-05 is offered 2025-06-18, which such a client cannot speak, so it disconnects.
//! 2025-03-26 is not served because it requires JSON-RPC batches
//! (<https://modelcontextprotocol.io/specification/2025-03-26/basic>, "MUST support receiving
//! JSON-RPC batches"), which 2025-06-18 removed and this server refuses.

use super::envelope::Head;
use super::pctext::{make_all_visible, make_visible, pc_text, quote, NAME_LIMIT};
use super::{schema, Cancel, ServeOptions, ToolError, ToolInfo, ToolRegistry};
use serde_json::{json, Map, Value};

/// The stateless revision, served per request.
pub const MODERN_VERSION: &str = "2026-07-28";
/// The revisions of the older lifecycle (`initialize`), newest first.
pub const LEGACY_VERSIONS: [&str; 2] = ["2025-11-25", "2025-06-18"];
/// The revisions a request can name in `_meta`: what `server/discover` lists in
/// `supportedVersions` ("The client should choose one of these for subsequent requests",
/// <https://modelcontextprotocol.io/specification/2026-07-28/server/discover>) and `-32022` in
/// `data.supported` ("listing the versions it does support", "The client SHOULD select a mutually
/// supported version from the supported list and retry the request",
/// <https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning>). The older revisions
/// are not listed: they are served only after `initialize`, so a client retrying with one of them
/// in `_meta` would get `-32022` again and loop. The spec's own example lists `2025-11-25` there;
/// that fits a server that serves it per request, which this one does not.
pub const STATELESS_VERSIONS: [&str; 1] = [MODERN_VERSION];

// Error codes. https://modelcontextprotocol.io/specification/2026-07-28/basic/index#error-codes
pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
/// `UnsupportedProtocolVersionError`, <https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning>
pub const UNSUPPORTED_VERSION: i64 = -32022;

/// `_meta` keys of a 2026-07-28 request and result.
/// <https://modelcontextprotocol.io/specification/2026-07-28/basic/index#_meta>
pub const META_PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub const META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
pub const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// How long a client may cache `server/discover` and `tools/list` (the list is fixed for the
/// life of the process). `ttlMs` and `cacheScope` are required on both results in 2026-07-28:
/// <https://modelcontextprotocol.io/specification/2026-07-28/changelog> (minor change 5).
pub const CACHE_TTL_MS: u64 = 300_000;

/// Most characters of client input quoted in an error message or its data.
pub const QUOTE_LIMIT: usize = 64;

/// A request whose envelope is valid JSON-RPC 2.0 with an id MCP allows, with its params.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Request {
    pub head: Head,
    /// The params object (an empty one when the request had none).
    pub params: Map<String, Value>,
}

/// The key of a request id: MCP ids are a string or an integer, never null
/// (<https://modelcontextprotocol.io/specification/2026-07-28/basic/index#requests:> "Requests MUST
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
/// (<https://modelcontextprotocol.io/specification/2026-07-28/basic/index#error-responses>, "except
/// in error cases where the ID could not be read due to a malformed request"; the same in the
/// 2025-11-25 schema). The 2025-06-18 schema (`JSONRPCError.id: RequestId`) and JSON-RPC 2.0
/// (`"id": null`) expect one, and clients differ (the TypeScript SDK accepts a missing id and
/// refuses null, the Python SDK the other way round), so [`super::envelope::recover_id`] finds
/// the id wherever it can; a reply without one remains only when there is none to find.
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

/// The revision an `initialize` with `requested` gets. "If the server supports the requested
/// protocol version, it MUST respond with the same version. Otherwise, the server MUST respond with
/// another protocol version it supports. This SHOULD be the latest version supported by the
/// server." (<https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle#version-negotiation>)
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
    let id = &req.head.id;
    if req.head.method == "initialize" {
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
                "Unsupported protocol version: 2025-11-25 and 2025-06-18 are served only after initialize, without _meta"
            } else {
                "Unsupported protocol version"
            };
            let data = json!({"supported": STATELESS_VERSIONS, "requested": quote(version, QUOTE_LIMIT)});
            return error(Some(id), UNSUPPORTED_VERSION, message, Some(data));
        }
        if !meta.and_then(|m| m.get(META_CLIENT_CAPABILITIES)).is_some_and(Value::is_object) {
            return error(Some(id), INVALID_PARAMS, "Invalid params: _meta must hold io.modelcontextprotocol/clientCapabilities", None);
        }
        return match req.head.method.as_str() {
            "server/discover" => modern(id, discover(options), options),
            "tools/list" => list_tools(req, registry, Era::Modern, options),
            "tools/call" => call_tool(req, registry, Era::Modern, options, cancel),
            // ping was removed in 2026-07-28: https://modelcontextprotocol.io/specification/2026-07-28/changelog (major change 5).
            _ => error(Some(id), METHOD_NOT_FOUND, "Method not found", None),
        };
    }
    match (req.head.method.as_str(), session.legacy) {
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
/// (<https://modelcontextprotocol.io/specification/2026-07-28/basic/index#resulttype>) and the
/// server SHOULD name itself in each result's `_meta` (#_meta, per-response protocol fields).
fn modern(id: &Value, mut body: Map<String, Value>, options: &ServeOptions) -> Value {
    body.insert("resultType".into(), "complete".into());
    let mut meta = Map::new();
    meta.insert(META_SERVER_INFO.into(), server_info(options));
    body.insert("_meta".into(), Value::Object(meta));
    result(id, Value::Object(body))
}

/// <https://modelcontextprotocol.io/specification/2026-07-28/server/discover> (DiscoverResult).
fn discover(options: &ServeOptions) -> Map<String, Value> {
    let mut body = Map::new();
    body.insert("supportedVersions".into(), json!(STATELESS_VERSIONS));
    body.insert("capabilities".into(), capabilities());
    body.insert("instructions".into(), options.instructions.clone().into());
    body.insert("ttlMs".into(), CACHE_TTL_MS.into());
    body.insert("cacheScope".into(), "public".into());
    body
}

/// <https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle#initialization>
fn initialize(session: &mut Session, req: &Request, options: &ServeOptions) -> Value {
    let Some(requested) = req.params.get("protocolVersion").and_then(Value::as_str) else {
        return error(Some(&req.head.id), INVALID_PARAMS, "Invalid params: protocolVersion must be a string", None);
    };
    let version = negotiate_legacy(requested);
    session.legacy = Some(version);
    result(
        &req.head.id,
        json!({
            "protocolVersion": version,
            "capabilities": capabilities(),
            "serverInfo": server_info(options),
            "instructions": options.instructions,
        }),
    )
}

/// One tool as `tools/list` shows it:
/// <https://modelcontextprotocol.io/specification/2026-07-28/server/tools#tool> (and the same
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
        return error(Some(&req.head.id), INVALID_PARAMS, "Invalid params: unknown cursor", None);
    }
    let tools: Vec<Value> = registry.tools().iter().map(tool_json).collect();
    let mut body = Map::new();
    body.insert("tools".into(), Value::Array(tools));
    match era {
        Era::Modern => {
            body.insert("ttlMs".into(), CACHE_TTL_MS.into());
            body.insert("cacheScope".into(), "public".into());
            modern(&req.head.id, body, options)
        }
        Era::Legacy => result(&req.head.id, Value::Object(body)),
    }
}

/// <https://modelcontextprotocol.io/specification/2026-07-28/server/tools#error-handling>: an
/// unknown tool or a request that does not fit `CallToolRequest` is a protocol error; what the
/// tool refuses or fails at is a result with `isError: true`.
fn call_tool<T: ToolRegistry + ?Sized>(req: &Request, registry: &T, era: Era, options: &ServeOptions, cancel: &Cancel) -> Value {
    let id = &req.head.id;
    let Some(name) = req.params.get("name").and_then(Value::as_str) else {
        return error(Some(id), INVALID_PARAMS, "Invalid params: name must be a string", None);
    };
    let empty = Map::new();
    let arguments = match req.params.get("arguments") {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(a)) => a,
        Some(_) => return error(Some(id), INVALID_PARAMS, "Invalid params: arguments must be an object", None),
    };
    let Some(tool) = registry.tools().into_iter().find(|t| t.name == name) else {
        return error(Some(id), INVALID_PARAMS, &format!("Unknown tool: {}", quote(name, QUOTE_LIMIT)), None);
    };
    let outcome = match schema::check_arguments(&tool.input_schema, arguments) {
        Ok(()) => registry.call(name, arguments, cancel),
        Err(why) => Err(ToolError::new(format!("Invalid arguments: {why}"))),
    };
    let mut body = Map::new();
    match outcome {
        // "a tool that returns structured content SHOULD also return the serialized JSON in a
        // TextContent block": https://modelcontextprotocol.io/specification/2026-07-28/server/tools#structured-content
        Ok(output) => {
            let mut output = Value::Object(output);
            make_all_visible(&mut output);
            let text = serde_json::to_string(&output).unwrap_or_default();
            body.insert("content".into(), json!([{"type": "text", "text": text}]));
            body.insert("structuredContent".into(), output);
            body.insert("isError".into(), false.into());
        }
        Err(e) => {
            body.insert("content".into(), json!([{"type": "text", "text": error_text(&e)}]));
            body.insert("isError".into(), true.into());
        }
    }
    match era {
        Era::Modern => modern(id, body, options),
        Era::Legacy => result(id, Value::Object(body)),
    }
}

/// The text of a tool error: the tool's own message (hidden characters made visible), then the
/// PC text it is about as a `pc_text` object (rule 85).
pub(crate) fn error_text(e: &ToolError) -> String {
    let message = make_visible(&e.message);
    match &e.pc_text {
        Some(text) => format!("{message} {}", pc_text(text, NAME_LIMIT)),
        None => message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_tool_error_keeps_pc_text_apart_and_escaped() {
        let e = ToolError::about("Cannot read the file", "a\nb\u{202E}c\\d");
        assert_eq!(error_text(&e), r#"Cannot read the file {"pc_text":"a\\u{000A}b\\u{202E}c\\\\d"}"#);
        assert_eq!(error_text(&ToolError::new("bad\u{200B}")), r"bad\u{200B}");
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
