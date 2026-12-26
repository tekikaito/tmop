//! A small XML reader for the event XML `EvtRender` writes: elements, attributes, text and the
//! five entities plus character references. No DTD, no namespaces beyond dropping the prefix.
//! Input that is not well formed gives an error, never a panic (rule 53); limits keep a hostile
//! input from costing much.

#![deny(unsafe_code)]

/// One piece of the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    /// `<name a='b'>` or, with `empty`, `<name a='b'/>`. The name without its prefix.
    Start { name: String, attrs: Vec<(String, String)>, empty: bool },
    End { name: String },
    Text(String),
}

/// Why a document was not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XmlError {
    TooLarge,
    TooManyTokens,
    Unterminated,
    BadTag,
    Mismatched,
    TooDeep,
}

/// The most input read, in bytes. Event XML is a few kilobytes.
pub const MAX_INPUT: usize = 256 * 1024;
/// The most tokens one document may have.
const MAX_TOKENS: usize = 4096;
/// The most attributes one element may have.
const MAX_ATTRS: usize = 32;
/// The deepest nesting.
pub const MAX_DEPTH: usize = 32;

/// Splits `s` into tokens and checks that the elements nest. Comments, processing instructions
/// and a doctype are skipped; CDATA is text.
pub fn tokens(s: &str) -> Result<Vec<Token>, XmlError> {
    if s.len() > MAX_INPUT {
        return Err(XmlError::TooLarge);
    }
    let mut out = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        if out.len() >= MAX_TOKENS {
            return Err(XmlError::TooManyTokens);
        }
        let Some(lt) = rest.find('<') else {
            push_text(&mut out, rest);
            break;
        };
        if lt > 0 {
            push_text(&mut out, &rest[..lt]);
        }
        rest = &rest[lt..];
        if let Some(r) = rest.strip_prefix("<!--") {
            let end = r.find("-->").ok_or(XmlError::Unterminated)?;
            rest = &r[end + 3..];
        } else if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let end = r.find("]]>").ok_or(XmlError::Unterminated)?;
            if end > 0 {
                out.push(Token::Text(r[..end].to_string()));
            }
            rest = &r[end + 3..];
        } else if let Some(r) = rest.strip_prefix("<?") {
            let end = r.find("?>").ok_or(XmlError::Unterminated)?;
            rest = &r[end + 2..];
        } else if let Some(r) = rest.strip_prefix("<!") {
            let end = r.find('>').ok_or(XmlError::Unterminated)?;
            rest = &r[end + 1..];
        } else if let Some(r) = rest.strip_prefix("</") {
            let end = r.find('>').ok_or(XmlError::Unterminated)?;
            let name = local(r[..end].trim());
            if name.is_empty() {
                return Err(XmlError::BadTag);
            }
            match stack.pop() {
                Some(open) if open == name => {}
                _ => return Err(XmlError::Mismatched),
            }
            out.push(Token::End { name });
            rest = &r[end + 1..];
        } else {
            let (tag, after) = tag_body(&rest[1..])?;
            let (name, attrs, empty) = parse_tag(tag)?;
            if !empty {
                if stack.len() >= MAX_DEPTH {
                    return Err(XmlError::TooDeep);
                }
                stack.push(name.clone());
            }
            out.push(Token::Start { name, attrs, empty });
            rest = after;
        }
    }
    if !stack.is_empty() {
        return Err(XmlError::Unterminated);
    }
    Ok(out)
}

/// The inside of a start tag up to its `>` (quotes respected), and what follows it.
fn tag_body(s: &str) -> Result<(&str, &str), XmlError> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Ok((&s[..i], &s[i + 1..])),
            (None, '<') => return Err(XmlError::BadTag),
            _ => {}
        }
    }
    Err(XmlError::Unterminated)
}

/// An element's name, its attributes and whether it is empty (`/>`).
type Tag = (String, Vec<(String, String)>, bool);

/// Name, attributes and whether the element is empty (`/>`).
fn parse_tag(tag: &str) -> Result<Tag, XmlError> {
    let (tag, empty) = match tag.strip_suffix('/') {
        Some(t) => (t, true),
        None => (tag, false),
    };
    let tag = tag.trim_start();
    let name_end = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
    let name = local(&tag[..name_end]);
    if name.is_empty() || name.contains(['=', '"', '\'', '/']) {
        return Err(XmlError::BadTag);
    }
    let mut attrs = Vec::new();
    let mut rest = tag[name_end..].trim_start();
    while !rest.is_empty() {
        if attrs.len() >= MAX_ATTRS {
            return Err(XmlError::BadTag);
        }
        let eq = rest.find('=').ok_or(XmlError::BadTag)?;
        let key = local(rest[..eq].trim());
        if key.is_empty() || key.contains(char::is_whitespace) {
            return Err(XmlError::BadTag);
        }
        let after = rest[eq + 1..].trim_start();
        let q = after.chars().next().ok_or(XmlError::BadTag)?;
        if q != '"' && q != '\'' {
            return Err(XmlError::BadTag);
        }
        let body = &after[1..];
        let close = body.find(q).ok_or(XmlError::BadTag)?;
        attrs.push((key, unescape(&body[..close])));
        rest = body[close + 1..].trim_start();
    }
    Ok((name, attrs, empty))
}

/// The name without a namespace prefix.
fn local(name: &str) -> String {
    name.rsplit(':').next().unwrap_or("").to_string()
}

fn push_text(out: &mut Vec<Token>, raw: &str) {
    if !raw.is_empty() {
        out.push(Token::Text(unescape(raw)));
    }
}

/// Replaces the five entities and character references; anything else is kept as it is. A
/// reference to no character (0, a surrogate, past U+10FFFF) gives U+FFFD.
pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        // An entity is short; a ';' far away is not its end.
        let semi = rest[1..].find(';').map(|i| i + 1).filter(|i| *i <= 12);
        let Some(semi) = semi else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..semi];
        let ch = match ent {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent.strip_prefix('#').map(|num| {
                let code = match num.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => num.parse::<u32>().ok(),
                };
                code.filter(|c| *c != 0).and_then(char::from_u32).unwrap_or('\u{FFFD}')
            }),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(name: &str, attrs: &[(&str, &str)], empty: bool) -> Token {
        Token::Start { name: name.into(), attrs: attrs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), empty }
    }

    #[test]
    fn elements_attributes_and_text() {
        let t = tokens("<?xml version='1.0'?><!-- c --><a x='1' y=\"two\"><b/>hi &amp; &lt;bye&gt;</a>").unwrap();
        assert_eq!(t, vec![start("a", &[("x", "1"), ("y", "two")], false), start("b", &[], true), Token::Text("hi & <bye>".into()), Token::End { name: "a".into() }]);
    }

    #[test]
    fn prefixes_are_dropped_and_quotes_may_hold_angle_brackets() {
        let t = tokens("<e:Event xmlns:e='x'><Data Name='a>b'>v</Data></e:Event>").unwrap();
        assert_eq!(t[0], start("Event", &[("e", "x")], false));
        assert_eq!(t[1], start("Data", &[("Name", "a>b")], false));
    }

    #[test]
    fn character_references() {
        assert_eq!(unescape("&#65;&#x42;&#X43;"), "ABC");
        assert_eq!(unescape("&#0;&#xD800;&#x110000;&#xZZ;"), "\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}");
        assert_eq!(unescape("a & b &unknown; &"), "a & b &unknown; &");
        assert_eq!(unescape("&ampxxxxxxxxxxxxxxxxx;"), "&ampxxxxxxxxxxxxxxxxx;");
        assert_eq!(unescape("CDATA"), "CDATA");
    }

    #[test]
    fn cdata_is_text() {
        assert_eq!(tokens("<a><![CDATA[<x>&amp;]]></a>").unwrap()[1], Token::Text("<x>&amp;".into()));
    }

    #[test]
    fn malformed_input_is_an_error_not_a_panic() {
        for bad in ["<a>", "<a></b>", "</a>", "<a", "<a x=1/>", "<a x='1/>", "<a><!-- x</a>", "<a <b>", "<>", "< />", "<a='x'/>", "<a x='1' x/>", "<![CDATA[", "<?x", "<!x", "<a></>"] {
            assert!(tokens(bad).is_err(), "{bad:?} should not parse");
        }
    }

    #[test]
    fn limits_hold() {
        assert_eq!(tokens(&"x".repeat(MAX_INPUT + 1)), Err(XmlError::TooLarge));
        let deep = "<a>".repeat(MAX_DEPTH + 1) + &"</a>".repeat(MAX_DEPTH + 1);
        assert_eq!(tokens(&deep), Err(XmlError::TooDeep));
        assert_eq!(tokens(&"<a/>".repeat(MAX_TOKENS + 1)), Err(XmlError::TooManyTokens));
        let many_attrs = format!("<a {}/>", (0..40).map(|i| format!("k{i}='v'")).collect::<Vec<_>>().join(" "));
        assert_eq!(tokens(&many_attrs), Err(XmlError::BadTag));
    }

    #[test]
    fn every_cut_of_a_document_is_handled() {
        let doc = "<Event xmlns='x'><System><Provider Name='disk'/><EventID>7</EventID></System><EventData><Data>\\Device\\Harddisk0\\DR0 &amp; é</Data></EventData></Event>";
        for end in (0..=doc.len()).filter(|e| doc.is_char_boundary(*e)) {
            let _ = tokens(&doc[..end]);
        }
        assert!(tokens(doc).is_ok());
    }
}
