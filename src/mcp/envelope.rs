//! What the reader thread needs from a line, without building the request's params.
//!
//! The reader sorts each line ([`peek`]): it checks the JSON and the JSON-RPC envelope and takes
//! out the id and method, but walks over `params` without keeping it (serde's `IgnoredAny`), so a
//! queued request costs its bytes, not a tree of `Value`s. The worker parses the line again when
//! it runs it ([`params_of`]) and moves `params` out of the parsed object.
//!
//! When a line is not JSON that serde_json accepts (a lone surrogate escape such as `"\ud83d"`,
//! which JavaScript writes for a cut emoji, a number like `1e400`, a line over the limit, a cut
//! line), [`recover_id`] looks for a top-level string or integer `id` with one bounded pass, so
//! the error can still name the request (rule 83).

use super::protocol::{error, id_key, INVALID_PARAMS, INVALID_REQUEST, PARSE_ERROR};
use serde::de::{self, Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// The id and method of a request whose envelope is valid.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Head {
    /// The id as the client sent it, echoed in the reply.
    pub id: Value,
    /// The id as a key for cancellation ([`id_key`]).
    pub key: String,
    pub method: String,
}

/// One line from the client, sorted.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Incoming {
    Request(Head),
    /// `notifications/cancelled` for the request with this [`id_key`].
    Cancel(String),
    /// Nothing to do and nothing to answer: another notification, a response from the client, an
    /// empty line, or a malformed notification (a notification never gets a reply).
    Ignore,
    /// A reply to send as it is (an error about the line itself).
    Reply(Value),
}

/// Sorts one line (without its newline). Never panics, whatever the bytes.
pub(crate) fn peek(line: &[u8]) -> Incoming {
    // A UTF-8 byte order mark: RFC 8259 lets a parser ignore one, and some Windows tools write it.
    let line = line.strip_prefix(BOM).unwrap_or(line);
    if line.iter().all(|b| b.is_ascii_whitespace()) {
        return Incoming::Ignore;
    }
    // serde_json checks UTF-8 and stops at 128 levels of nesting, so a deep line is an error, not
    // a stack overflow.
    let env = match serde_json::from_slice::<Top>(line) {
        Ok(Top::Object(env)) => env,
        // Batches were removed in 2025-06-18:
        // https://modelcontextprotocol.io/specification/2025-06-18/changelog (major change 1).
        Ok(Top::Array) => return Incoming::Reply(error(None, INVALID_REQUEST, "Invalid Request: batches are not supported", None)),
        Ok(Top::Other) => return Incoming::Reply(error(None, INVALID_REQUEST, "Invalid Request: not an object", None)),
        Err(_) => return Incoming::Reply(error(recover_id(line).as_ref(), PARSE_ERROR, "Parse error", None)),
    };
    let has_id = env.id.is_some();
    let id = match env.id {
        Some(Id::Valid(id)) => Some(id),
        _ => None,
    };
    let Some(method) = env.method else {
        // A response from the client (stdio clients must not send them) is dropped; answering it
        // could start a loop.
        if env.response {
            return Incoming::Ignore;
        }
        return Incoming::Reply(error(id.as_ref(), INVALID_REQUEST, "Invalid Request: no method", None));
    };
    let version_ok = matches!(&env.jsonrpc, Some(Text::Str(v)) if v == "2.0");
    if !has_id {
        // A notification: "The receiver MUST NOT send a response."
        // https://modelcontextprotocol.io/specification/2026-07-28/basic/index#notifications
        if !version_ok || !matches!(&method, Text::Str(m) if m == "notifications/cancelled") {
            return Incoming::Ignore;
        }
        // Invalid cancellations SHOULD be ignored:
        // https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/cancellation#error-handling
        return match env.params {
            Some(Params::Object { request_id: Some(Id::Valid(rid)) }) => Incoming::Cancel(id_key(&rid).unwrap_or_default()),
            _ => Incoming::Ignore,
        };
    }
    let Some(id) = id else {
        return Incoming::Reply(error(None, INVALID_REQUEST, "Invalid Request: the id must be a string or an integer", None));
    };
    if !version_ok {
        return Incoming::Reply(error(Some(&id), INVALID_REQUEST, "Invalid Request: jsonrpc must be \"2.0\"", None));
    }
    let Text::Str(method) = method else {
        return Incoming::Reply(error(Some(&id), INVALID_REQUEST, "Invalid Request: the method must be a string", None));
    };
    if matches!(env.params, Some(Params::Other)) {
        return Incoming::Reply(error(Some(&id), INVALID_PARAMS, "Invalid params: params must be an object", None));
    }
    let key = id_key(&id).unwrap_or_default();
    Incoming::Request(Head { id, key, method })
}

/// The params object of a line [`peek`] took for a request (an empty one when there were none),
/// moved out of the parsed line. `None` if the line no longer parses that way.
pub(crate) fn params_of(line: &[u8]) -> Option<Map<String, Value>> {
    let line = line.strip_prefix(BOM).unwrap_or(line);
    match serde_json::from_slice::<Value>(line).ok()? {
        Value::Object(mut obj) => match obj.remove("params") {
            None | Some(Value::Null) => Some(Map::new()),
            Some(Value::Object(params)) => Some(params),
            Some(_) => None,
        },
        _ => None,
    }
}

/// A top-level string or integer `"id"` of a line serde_json refused, found with one pass over
/// its bytes (no allocation but the id, no recursion): the line must start an object, and the key
/// must be written `"id"` at its top level, before anything that breaks the scan. `None` when
/// there is no such id or it is not a string or an integer (MCP ids,
/// <https://modelcontextprotocol.io/specification/2026-07-28/basic/index#requests>).
pub(crate) fn recover_id(line: &[u8]) -> Option<Value> {
    let line = line.strip_prefix(BOM).unwrap_or(line);
    let mut i = skip_ws(line, 0);
    if line.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    let mut depth = 1usize;
    let mut expect_key = true;
    while i < line.len() {
        match line[i] {
            b'"' => {
                let end = string_end(line, i)?;
                if depth == 1 && expect_key {
                    let colon = skip_ws(line, end);
                    if line.get(colon) != Some(&b':') {
                        return None;
                    }
                    let value = skip_ws(line, colon + 1);
                    if &line[i..end] == b"\"id\"" {
                        return id_value(line, value);
                    }
                    expect_key = false;
                    i = value;
                } else {
                    i = end;
                }
                continue;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return None;
                }
            }
            b',' if depth == 1 => expect_key = true,
            _ => {}
        }
        i += 1;
    }
    None
}

fn skip_ws(line: &[u8], mut i: usize) -> usize {
    while matches!(line.get(i), Some(b' ' | b'\t' | b'\r' | b'\n')) {
        i += 1;
    }
    i
}

/// The index after the closing quote of the string that starts at `start`.
fn string_end(line: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    while i < line.len() {
        match line[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn id_value(line: &[u8], at: usize) -> Option<Value> {
    match *line.get(at)? {
        b'"' => {
            let end = string_end(line, at)?;
            serde_json::from_slice::<String>(&line[at..end]).ok().map(Value::String)
        }
        b'-' | b'0'..=b'9' => {
            let end = at + 1 + line[at + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
            if matches!(line.get(end), Some(b'.' | b'e' | b'E')) {
                return None;
            }
            let text = std::str::from_utf8(&line[at..end]).ok()?;
            match text.parse::<i64>() {
                Ok(n) => Some(n.into()),
                Err(_) => text.parse::<u64>().ok().map(Into::into),
            }
        }
        _ => None,
    }
}

// ---- The envelope, read with serde without keeping params ----------------------------------------

enum Top {
    Object(Envelope),
    Array,
    Other,
}

#[derive(Default)]
struct Envelope {
    jsonrpc: Option<Text>,
    id: Option<Id>,
    method: Option<Text>,
    params: Option<Params>,
    /// Has `result` or `error`.
    response: bool,
}

/// A string, or anything else (walked over).
enum Text {
    Str(String),
    Other,
}

/// A request id: a string or an integer, or anything else (walked over).
enum Id {
    Valid(Value),
    Invalid,
}

/// `params`: only `requestId` is kept (for `notifications/cancelled`).
enum Params {
    Null,
    Object { request_id: Option<Id> },
    Other,
}

fn drain_seq<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<(), A::Error> {
    while seq.next_element::<IgnoredAny>()?.is_some() {}
    Ok(())
}

fn drain_map<'de, A: MapAccess<'de>>(mut map: A) -> Result<(), A::Error> {
    while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
    Ok(())
}

impl<'de> Deserialize<'de> for Top {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Top;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON-RPC message")
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Top, E> {
                Ok(Top::Other)
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Top, E> {
                Ok(Top::Other)
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Top, E> {
                Ok(Top::Other)
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Top, E> {
                Ok(Top::Other)
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Top, E> {
                Ok(Top::Other)
            }
            fn visit_unit<E: de::Error>(self) -> Result<Top, E> {
                Ok(Top::Other)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Top, A::Error> {
                drain_seq(seq)?;
                Ok(Top::Array)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Top, A::Error> {
                let mut env = Envelope::default();
                while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                    match &*key {
                        "jsonrpc" => env.jsonrpc = Some(map.next_value()?),
                        "id" => env.id = Some(map.next_value()?),
                        "method" => env.method = Some(map.next_value()?),
                        "params" => env.params = Some(map.next_value()?),
                        "result" | "error" => {
                            env.response = true;
                            map.next_value::<IgnoredAny>()?;
                        }
                        _ => {
                            map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                Ok(Top::Object(env))
            }
        }
        d.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Text;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a string")
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Text, E> {
                Ok(Text::Other)
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Text, E> {
                Ok(Text::Other)
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Text, E> {
                Ok(Text::Other)
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Text, E> {
                Ok(Text::Other)
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Text, E> {
                Ok(Text::Str(v.to_owned()))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Text, E> {
                Ok(Text::Other)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Text, A::Error> {
                drain_seq(seq)?;
                Ok(Text::Other)
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Text, A::Error> {
                drain_map(map)?;
                Ok(Text::Other)
            }
        }
        d.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Id;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a string or an integer")
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Id, E> {
                Ok(Id::Invalid)
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Id, E> {
                Ok(Id::Valid(v.into()))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Id, E> {
                Ok(Id::Valid(v.into()))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Id, E> {
                Ok(Id::Invalid)
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Id, E> {
                Ok(Id::Valid(Value::String(v.to_owned())))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Id, E> {
                Ok(Id::Invalid)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Id, A::Error> {
                drain_seq(seq)?;
                Ok(Id::Invalid)
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Id, A::Error> {
                drain_map(map)?;
                Ok(Id::Invalid)
            }
        }
        d.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for Params {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Params;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object")
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Params, E> {
                Ok(Params::Other)
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Params, E> {
                Ok(Params::Other)
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Params, E> {
                Ok(Params::Other)
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Params, E> {
                Ok(Params::Other)
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Params, E> {
                Ok(Params::Other)
            }
            fn visit_unit<E: de::Error>(self) -> Result<Params, E> {
                Ok(Params::Null)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Params, A::Error> {
                drain_seq(seq)?;
                Ok(Params::Other)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Params, A::Error> {
                let mut request_id = None;
                while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                    if key == "requestId" {
                        request_id = Some(map.next_value::<Id>()?);
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(Params::Object { request_id })
            }
        }
        d.deserialize_any(V)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn head(line: &str) -> Head {
        match peek(line.as_bytes()) {
            Incoming::Request(h) => h,
            other => panic!("not a request: {other:?}"),
        }
    }

    fn reply(line: &[u8]) -> (Option<Value>, i64) {
        match peek(line) {
            Incoming::Reply(v) => (v.get("id").cloned(), v["error"]["code"].as_i64().unwrap()),
            other => panic!("not a reply: {other:?}"),
        }
    }

    #[test]
    fn a_request_is_read_without_its_params() {
        let line = r#"{"jsonrpc":"2.0","id":"a","method":"tools/list","params":{"x":[1,{"y":2}]}}"#;
        let h = head(line);
        assert_eq!((h.id, h.key.as_str(), h.method.as_str()), (json!("a"), "s:a", "tools/list"));
        assert_eq!(params_of(line.as_bytes()).unwrap()["x"], json!([1, {"y": 2}]));
        let line = "\u{FEFF}{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}";
        assert_eq!(head(line).id, json!(3));
        assert_eq!(params_of(line.as_bytes()).unwrap().len(), 0);
    }

    #[test]
    fn bad_lines_get_an_error() {
        assert_eq!(reply(b"{"), (None, PARSE_ERROR));
        assert_eq!(reply(b"\xFF\xFE{}"), (None, PARSE_ERROR));
        assert_eq!(reply(b"[{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}]"), (None, INVALID_REQUEST));
        assert_eq!(reply(b"42"), (None, INVALID_REQUEST));
        assert_eq!(reply(br#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#), (None, INVALID_REQUEST));
        assert_eq!(reply(br#"{"jsonrpc":"2.0","id":{"a":1},"method":"ping"}"#), (None, INVALID_REQUEST));
        assert_eq!(reply(br#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#), (None, INVALID_REQUEST));
        // Walking over a value is not recursive in serde_json, so deep nesting is just a batch here
        // (the worker's full parse stops at 128 levels).
        let deep = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
        assert_eq!(reply(deep.as_bytes()), (None, INVALID_REQUEST));
        let deep = format!(r#"{{"jsonrpc":"2.0","id":4,"method":"x","params":{{"a":{}{}}}}}"#, "[".repeat(10_000), "]".repeat(10_000));
        assert_eq!(head(&deep).id, json!(4));
        assert_eq!(params_of(deep.as_bytes()), None);
        assert_eq!(reply(br#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#), (Some(json!(1)), INVALID_REQUEST));
        assert_eq!(reply(br#"{"jsonrpc":"2.0","id":1,"method":7}"#), (Some(json!(1)), INVALID_REQUEST));
        assert_eq!(reply(br#"{"jsonrpc":"2.0","id":1}"#), (Some(json!(1)), INVALID_REQUEST));
        assert_eq!(reply(br#"{"jsonrpc":"2.0","id":1,"method":"ping","params":[1]}"#), (Some(json!(1)), INVALID_PARAMS));
    }

    #[test]
    fn a_parse_error_names_the_request_when_its_id_can_be_found() {
        let cases: &[(&[u8], Option<Value>)] = &[
            (br#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"x\ud83d"}}"#, Some(json!(7))),
            (br#"{"id":"abc","jsonrpc":"2.0","method":"x","params":{"a":1e400}}"#, Some(json!("abc"))),
            (br#" {"method":"x", "params":{"id":5}, "id" : -3 , "x":"#, Some(json!(-3))),
            (br#"{"a":"\"id\":9","id":18446744073709551615,"#, Some(json!(u64::MAX))),
            (br#"{"jsonrpc":"2.0","id":1.5,"x":1e400}"#, None),
            (br#"{"jsonrpc":"2.0","id":null,"x":1e400}"#, None),
            (br#"{"jsonrpc":"2.0","id":"\ud83d","x":1}"#, None),
            (br#"{"params":{"id":5},"x":1e400}"#, None),
            (br#"[{"id":5}"#, None),
            (b"{\"id\"", None),
            (b"{\"id\":", None),
            (b"{\"id\":\"unterminated", None),
            (b"\"", None),
            (b"", None),
            (b"{\"\\", None),
            (b"}}}]]]", None),
        ];
        for (line, want) in cases {
            assert_eq!(recover_id(line), *want, "{}", String::from_utf8_lossy(line));
        }
        // serde's IgnoredAny lets the lone surrogate pass, so the reader queues the request with its
        // id, and the worker's full parse fails: it answers the parse error with that id.
        let line = br#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"x\ud83d"}}"#;
        assert_eq!(head(std::str::from_utf8(line).unwrap()).id, json!(7));
        assert_eq!(params_of(line), None);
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
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1.5}}"#,
            r#"{"jsonrpc":"1.0","method":"notifications/cancelled","params":{"requestId":1}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
            r#"{"jsonrpc":"2.0","error":{"code":1,"message":"x"}}"#,
        ] {
            assert_eq!(peek(line.as_bytes()), Incoming::Ignore, "{line}");
        }
        let cancel = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"x","reason":"r"}}"#;
        assert_eq!(peek(cancel.as_bytes()), Incoming::Cancel("s:x".into()));
        let cancel = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#;
        assert_eq!(peek(cancel.as_bytes()), Incoming::Cancel("n:1".into()));
    }
}
