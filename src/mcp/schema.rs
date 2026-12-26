//! The arguments of a tool checked against its input schema, before the tool runs.
//!
//! [`super::serve`] runs [`check_arguments`] before every [`super::ToolRegistry::call`], so a tool
//! and the schema it shows the client cannot drift apart. Only a small subset of JSON Schema is
//! understood, the part the tools use; a schema with any other keyword is refused
//! ([`check_schema`], which a registry's own tests should run on every tool), so nothing is
//! silently left unchecked.
//!
//! Keywords: `type` (`object`, `string`, `integer`, `number`, `boolean`, `array`), `properties`,
//! `required`, `additionalProperties` (only `false`), `enum` (strings, numbers, booleans),
//! `minimum` and `maximum` (for `integer` and `number`), `items`, `minItems`, `maxItems`, and the
//! annotations `title`, `description`, `default`, `examples`, `$schema`. An `integer` is a JSON
//! number written without a fraction or exponent that fits 64 bits.

use super::pctext::quote;
use serde_json::{Map, Value};

const TYPES: [&str; 6] = ["object", "string", "integer", "number", "boolean", "array"];
const KEYWORDS: [&str; 15] = [
    "type",
    "properties",
    "required",
    "additionalProperties",
    "enum",
    "minimum",
    "maximum",
    "items",
    "minItems",
    "maxItems",
    "title",
    "description",
    "default",
    "examples",
    "$schema",
];

/// Whether `schema` uses only the subset above, with the root an object; the reason if not.
pub fn check_schema(schema: &Value) -> Result<(), String> {
    if schema.get("type").and_then(Value::as_str) != Some("object") {
        return Err("the root of an input schema must have \"type\": \"object\"".into());
    }
    check_node(schema, "(root)")
}

fn check_node(schema: &Value, at: &str) -> Result<(), String> {
    let Some(obj) = schema.as_object() else {
        return Err(format!("{at}: a schema must be an object"));
    };
    if let Some(k) = obj.keys().find(|k| !KEYWORDS.contains(&k.as_str())) {
        return Err(format!("{at}: unsupported keyword {k:?}"));
    }
    let ty = obj.get("type").and_then(Value::as_str);
    if !ty.is_some_and(|t| TYPES.contains(&t)) {
        return Err(format!("{at}: \"type\" must be one of {TYPES:?}"));
    }
    if let Some(props) = obj.get("properties") {
        let Some(props) = props.as_object() else {
            return Err(format!("{at}: \"properties\" must be an object"));
        };
        for (name, sub) in props {
            check_node(sub, &format!("{at}.{name}"))?;
        }
    }
    if let Some(req) = obj.get("required") {
        let names = req.as_array().filter(|r| r.iter().all(Value::is_string));
        let Some(names) = names else {
            return Err(format!("{at}: \"required\" must be a list of names"));
        };
        let props = obj.get("properties").and_then(Value::as_object);
        if let Some(n) = names.iter().find(|n| !props.is_some_and(|p| p.contains_key(n.as_str().unwrap_or_default()))) {
            return Err(format!("{at}: required {n} is not among the properties"));
        }
    }
    if obj.get("additionalProperties").is_some_and(|a| a != &Value::Bool(false)) {
        return Err(format!("{at}: \"additionalProperties\" may only be false"));
    }
    if let Some(e) = obj.get("enum") {
        if !e.as_array().is_some_and(|e| !e.is_empty() && e.iter().all(|v| v.is_string() || v.is_number() || v.is_boolean())) {
            return Err(format!("{at}: \"enum\" must be a list of strings, numbers or booleans"));
        }
    }
    for k in ["minimum", "maximum"] {
        if obj.get(k).is_some_and(|v| !v.is_number()) {
            return Err(format!("{at}: {k:?} must be a number"));
        }
    }
    for k in ["minItems", "maxItems"] {
        if obj.get(k).is_some_and(|v| !v.is_u64()) {
            return Err(format!("{at}: {k:?} must be a whole number"));
        }
    }
    if let Some(items) = obj.get("items") {
        check_node(items, &format!("{at}[]"))?;
    }
    Ok(())
}

/// Checks `arguments` against `schema` (the subset above). The error says what to change, in
/// words a model can act on; it names properties as the schema does and quotes the client's own
/// names only shortened and with hidden characters made visible.
pub fn check_arguments(schema: &Value, arguments: &Map<String, Value>) -> Result<(), String> {
    check_schema(schema).map_err(|e| format!("the tool's input schema is not supported: {e}"))?;
    check_object(schema, arguments, "")
}

fn check_object(schema: &Value, obj: &Map<String, Value>, at: &str) -> Result<(), String> {
    let props = schema.get("properties").and_then(Value::as_object);
    for name in schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        if !obj.contains_key(name) {
            return Err(format!("missing required argument {at}{name}"));
        }
    }
    for (name, value) in obj {
        match props.and_then(|p| p.get(name)) {
            Some(sub) => check_value(sub, value, &format!("{at}{name}"))?,
            None if schema.get("additionalProperties") == Some(&Value::Bool(false)) => {
                let allowed: Vec<&str> = props.map(|p| p.keys().map(String::as_str).collect()).unwrap_or_default();
                return Err(format!("unknown argument {at}{} (allowed: {})", quote(name, 64), allowed.join(", ")));
            }
            None => {}
        }
    }
    Ok(())
}

fn integer(v: &Value) -> Option<i128> {
    v.as_i64().map(i128::from).or_else(|| v.as_u64().map(i128::from))
}

fn check_value(schema: &Value, value: &Value, at: &str) -> Result<(), String> {
    let ty = schema.get("type").and_then(Value::as_str).unwrap_or_default();
    let fits = match ty {
        "object" => value.is_object(),
        "string" => value.is_string(),
        "integer" => integer(value).is_some(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        _ => false,
    };
    if !fits {
        let an = if ty == "integer" || ty == "object" || ty == "array" { "an" } else { "a" };
        return Err(format!("{at} must be {an} {ty}"));
    }
    if let Some(options) = schema.get("enum").and_then(Value::as_array) {
        if !options.contains(value) {
            let list: Vec<String> = options.iter().map(Value::to_string).collect();
            return Err(format!("{at} must be one of {}", list.join(", ")));
        }
    }
    for (k, below) in [("minimum", true), ("maximum", false)] {
        let Some(limit) = schema.get(k) else { continue };
        let outside = match (integer(value), integer(limit)) {
            (Some(v), Some(l)) => if below { v < l } else { v > l },
            _ => match (value.as_f64(), limit.as_f64()) {
                (Some(v), Some(l)) => if below { v < l } else { v > l },
                _ => false,
            },
        };
        if outside {
            return Err(format!("{at} must be {} {limit}", if below { "at least" } else { "at most" }));
        }
    }
    match value {
        Value::Object(obj) => check_object(schema, obj, &format!("{at}.")),
        Value::Array(items) => {
            if let Some(min) = schema.get("minItems").and_then(Value::as_u64) {
                if (items.len() as u64) < min {
                    return Err(format!("{at} must have at least {min} items"));
                }
            }
            if let Some(max) = schema.get("maxItems").and_then(Value::as_u64) {
                if (items.len() as u64) > max {
                    return Err(format!("{at} must have at most {max} items"));
                }
            }
            if let Some(sub) = schema.get("items") {
                for (i, item) in items.iter().enumerate() {
                    check_value(sub, item, &format!("{at}[{i}]"))?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "metrics": {"type": "array", "items": {"type": "string", "enum": ["cpu", "memory"]}, "minItems": 1, "maxItems": 2},
                "last_minutes": {"type": "integer", "minimum": 1, "maximum": 1440, "description": "How far back."},
                "step": {"type": "number", "minimum": 0.5},
                "verbose": {"type": "boolean"},
                "range": {"type": "object", "properties": {"from": {"type": "string"}}, "required": ["from"], "additionalProperties": false},
            },
            "required": ["metrics"],
            "additionalProperties": false,
        })
    }

    fn check(args: Value) -> Result<(), String> {
        check_arguments(&schema(), args.as_object().unwrap())
    }

    #[test]
    fn good_arguments_pass() {
        check(json!({"metrics": ["cpu"]})).unwrap();
        check(json!({"metrics": ["cpu", "memory"], "last_minutes": 1440, "step": 0.5, "verbose": false, "range": {"from": "x"}})).unwrap();
        check(json!({"metrics": ["cpu"], "last_minutes": 1})).unwrap();
    }

    #[test]
    fn each_broken_rule_is_named() {
        let cases = [
            (json!({}), "missing required argument metrics"),
            (json!({"metrics": "cpu"}), "metrics must be an array"),
            (json!({"metrics": []}), "metrics must have at least 1 items"),
            (json!({"metrics": ["cpu", "cpu", "cpu"]}), "metrics must have at most 2 items"),
            (json!({"metrics": ["disk"]}), "metrics[0] must be one of \"cpu\", \"memory\""),
            (json!({"metrics": ["cpu"], "last_minutes": 0}), "last_minutes must be at least 1"),
            (json!({"metrics": ["cpu"], "last_minutes": 1441}), "last_minutes must be at most 1440"),
            (json!({"metrics": ["cpu"], "last_minutes": -5}), "last_minutes must be at least 1"),
            (json!({"metrics": ["cpu"], "last_minutes": 1.5}), "last_minutes must be an integer"),
            (json!({"metrics": ["cpu"], "last_minutes": 1e300}), "last_minutes must be an integer"),
            (json!({"metrics": ["cpu"], "last_minutes": u64::MAX}), "last_minutes must be at most 1440"),
            (json!({"metrics": ["cpu"], "last_minutes": "5"}), "last_minutes must be an integer"),
            (json!({"metrics": ["cpu"], "step": 0.25}), "step must be at least 0.5"),
            (json!({"metrics": ["cpu"], "verbose": 1}), "verbose must be a boolean"),
            (json!({"metrics": ["cpu"], "range": {}}), "missing required argument range.from"),
            (json!({"metrics": ["cpu"], "range": {"from": "a", "to": "b"}}), "unknown argument range.to (allowed: from)"),
        ];
        for (args, want) in cases {
            assert_eq!(check(args.clone()), Err(want.to_owned()), "{args}");
        }
        let err = check(json!({"metrics": ["cpu"], "x\u{202E}y": 1})).unwrap_err();
        assert!(err.starts_with("unknown argument x\\u{202E}y (allowed: "), "{err}");
        let long = "n".repeat(1_000_000);
        let err = check(json!({"metrics": ["cpu"], long: 1})).unwrap_err();
        assert!(err.len() < 300, "{}", err.len());
    }

    #[test]
    fn only_the_subset_is_accepted_as_a_schema() {
        check_schema(&schema()).unwrap();
        check_schema(&json!({"type": "object", "additionalProperties": false})).unwrap();
        for (bad, why) in [
            (json!({"type": "array"}), "root"),
            (json!({"type": "object", "properties": {"a": {"type": "string", "pattern": "x"}}}), "unsupported keyword \"pattern\""),
            (json!({"type": "object", "oneOf": []}), "unsupported keyword \"oneOf\""),
            (json!({"type": "object", "properties": {"a": {"type": ["string", "null"]}}}), "\"type\" must be"),
            (json!({"type": "object", "additionalProperties": true}), "only be false"),
            (json!({"type": "object", "required": ["a"]}), "not among the properties"),
            (json!({"type": "object", "properties": {"a": {"type": "string", "enum": []}}}), "\"enum\""),
            (json!({"type": "object", "properties": {"a": {"type": "integer", "minimum": "1"}}}), "\"minimum\""),
        ] {
            let err = check_schema(&bad).unwrap_err();
            assert!(err.contains(why), "{bad}: {err}");
        }
        // A tool with an unsupported schema refuses every call instead of running unchecked.
        let err = check_arguments(&json!({"type": "object", "properties": {"a": {"type": "string", "format": "date"}}}), &Map::new()).unwrap_err();
        assert!(err.contains("not supported"), "{err}");
    }
}
