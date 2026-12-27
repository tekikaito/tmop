//! Data for a model as one line of JSON (rule 124). The document of a request and the result of a tool
//! both go through [`DataLine`], and only it makes the text of a [`super::provider::Message::Tool`].

use serde_json::Value;
use std::fmt;

/// What TMOP writes in place of a name; its `<` stays as it is.
const PLACEHOLDERS: [&str; 6] = [crate::snapshot::PATH, crate::snapshot::PROFILE, crate::snapshot::USER, crate::snapshot::COMPUTER, crate::snapshot::SERIAL, crate::findings::privacy::PLACEHOLDER];

/// One line of JSON in which no string holds a mark of a chat template: a `<` that does not begin a
/// placeholder of TMOP, and a `[` before a capital or a `/`, are written as JSON escapes. It reads back as
/// the same value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataLine(String);

impl DataLine {
    pub fn new(v: &Value) -> DataLine {
        let json = v.to_string();
        let mut out = String::with_capacity(json.len());
        let (mut inside, mut escaped) = (false, false);
        for (at, c) in json.char_indices() {
            let rest = &json[at..];
            match c {
                '<' if inside && !PLACEHOLDERS.iter().any(|p| rest.starts_with(p)) => out.push_str("\\u003c"),
                '[' if inside && rest[1..].starts_with(|n: char| n == '/' || n.is_ascii_uppercase()) => out.push_str("\\u005b"),
                _ => out.push(c),
            }
            if c == '"' && !escaped {
                inside = !inside;
            }
            escaped = inside && c == '\\' && !escaped;
        }
        DataLine(out)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// How many characters it has.
    pub fn chars(&self) -> usize {
        self.0.chars().count()
    }
}

impl fmt::Display for DataLine {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}
