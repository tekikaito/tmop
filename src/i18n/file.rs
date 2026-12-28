//! The language file: plain text, one `name = text` per line. See the top of `de.txt`.

use super::{Entry, Form};
use std::collections::BTreeSet;

/// The texts of one language file, and what is wrong with it.
#[derive(Debug, Default)]
pub struct Catalog {
    /// By the place in the table: the forms of the text in the order of the language's forms (one for a text without a count),
    /// `None` where the English text is shown.
    texts: Vec<Option<Vec<String>>>,
    /// The mistakes. A text with a mistake is shown in English.
    pub problems: Vec<Problem>,
    /// The texts without a translation, by name.
    pub missing: Vec<&'static str>,
    /// Questions and warnings whose translation was made from another English text than the one of now, by name.
    pub outdated: Vec<&'static str>,
    /// The other texts whose English changed since they were translated, by name. The translation is still shown.
    pub changed: Vec<&'static str>,
}

/// A mistake in a language file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The line, from 1; for a missing part the line of the text's first part.
    pub line: usize,
    pub key: String,
    pub mistake: Mistake,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mistake {
    /// No `name = text`.
    Syntax,
    /// A name the table does not have.
    UnknownKey,
    /// The name was there before.
    Duplicate,
    /// Nothing after the `=`.
    Empty,
    /// A backslash that is neither `\n` nor `\\`.
    Escape,
    /// A brace without its other half, or a name in braces that is no name.
    Braces,
    /// Not the placeholders of the English text.
    Placeholders,
    /// The English text marks a part with `*` and this one does not, or the other way round; a mark without its other half,
    /// or around nothing.
    Mark,
    /// `.one` on a text without a count, a form this language does not have, or a form that is missing.
    WrongForm,
    /// A question or warning without the English text it was made from (`name.en`), or that line on another text.
    Source,
    /// No fingerprint of the English text (`name #1a2b`), or one on a question or warning, which has the text itself.
    Fingerprint,
}

/// The parts of the names in a file: `key`, `key.one`, `key.en`, `key.en.one`.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Slot {
    source: bool,
    form: Option<Form>,
}

struct Line {
    line: usize,
    slot: Slot,
    /// The fingerprint, as written.
    made_from: Option<String>,
    text: String,
}

/// Four hexadecimal digits for an English text, written behind the name of its translation: when they are not those of the
/// text in the table, the text has changed since. (FNV-1a, folded to 16 bits: one change in 65536 goes unnoticed.)
pub fn fingerprint(english: &[&str]) -> String {
    let bytes = english.iter().flat_map(|t| t.bytes().chain([0]));
    let h = bytes.fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    format!("{:04x}", (h >> 16) ^ (h & 0xffff))
}

impl Catalog {
    /// Reads `file` for the texts of `table`, in a language with these `forms`.
    pub fn read(file: &str, table: &[Entry], forms: &[Form]) -> Catalog {
        let mut out = Catalog::default();
        let mut found: Vec<Vec<Line>> = table.iter().map(|_| Vec::new()).collect();
        for (i, raw) in file.trim_start_matches('\u{feff}').lines().enumerate() {
            let (line, raw) = (i + 1, raw.trim());
            if raw.is_empty() || raw.starts_with('#') {
                continue;
            }
            let mut wrong = |key: &str, mistake| out.problems.push(Problem { line, key: key.to_string(), mistake });
            let Some((name, text)) = raw.split_once('=').map(|(n, t)| (n.trim(), t.trim())).filter(|(n, _)| !n.is_empty()) else {
                wrong(raw, Mistake::Syntax);
                continue;
            };
            let (name, made_from) = match name.split_once('#') {
                Some((n, f)) => (n.trim(), Some(f.trim().to_string())),
                None => (name, None),
            };
            let mut parts = name.split('.');
            let key = parts.next().unwrap_or_default();
            let Some(index) = table.iter().position(|e| e.key == key) else {
                wrong(name, Mistake::UnknownKey);
                continue;
            };
            let Some(slot) = slot(&parts.collect::<Vec<_>>()) else {
                wrong(name, Mistake::WrongForm);
                continue;
            };
            if found[index].iter().any(|l| l.slot == slot) {
                wrong(name, Mistake::Duplicate);
                continue;
            }
            // Also when it is wrong: what is said about the text is then this mistake, not that it is missing.
            let text = match unescape(text) {
                Some(t) if t.is_empty() => {
                    wrong(name, Mistake::Empty);
                    String::new()
                }
                Some(t) => t,
                None => {
                    wrong(name, Mistake::Escape);
                    String::new()
                }
            };
            found[index].push(Line { line, slot, made_from, text });
        }
        for (entry, lines) in table.iter().zip(&found) {
            let text = out.take(entry, lines, forms);
            out.texts.push(text);
        }
        out.problems.sort_by_key(|p| p.line);
        out
    }

    /// The forms of the text at `index` of the table, when the file has a translation that can be shown.
    pub fn forms_of(&self, index: usize) -> Option<&[String]> {
        self.texts.get(index)?.as_deref()
    }

    /// Checks the lines of one text and puts its forms in order.
    fn take(&mut self, entry: &Entry, lines: &[Line], forms: &[Form]) -> Option<Vec<String>> {
        let Some(first) = lines.first() else {
            self.missing.push(entry.key);
            return None;
        };
        let counted = entry.english.len() > 1;
        let mut wrong = Vec::new();
        let now = fingerprint(entry.english);
        for l in lines {
            let known = match l.slot {
                Slot { source: true, .. } if !entry.warning => {
                    wrong.push((l.line, Mistake::Source));
                    continue;
                }
                // The English text has the English forms.
                Slot { form: Some(_), source: true } => counted,
                Slot { form: Some(f), source: false } => counted && forms.contains(&f),
                Slot { form: None, .. } => !counted,
            };
            if !known {
                wrong.push((l.line, Mistake::WrongForm));
            } else if !l.slot.source && !l.text.is_empty() {
                wrong.extend(compare(&l.text, entry, l.slot.form).map(|m| (l.line, m)));
            }
            if l.made_from.is_some() == entry.warning {
                wrong.push((l.line, Mistake::Fingerprint));
            }
        }
        let get = |source: bool, form: Option<Form>| lines.iter().find(|l| l.slot == Slot { source, form }).map(|l| l.text.clone());
        let all = |source: bool, forms: &[Form]| -> Option<Vec<String>> {
            if counted {
                forms.iter().map(|f| get(source, Some(*f))).collect()
            } else {
                get(source, None).map(|t| vec![t])
            }
        };
        let text = all(false, forms);
        if text.is_none() && wrong.is_empty() {
            wrong.push((first.line, Mistake::WrongForm));
        }
        let source = all(true, &Form::ALL);
        if entry.warning && source.is_none() && wrong.is_empty() {
            wrong.push((first.line, Mistake::Source));
        }
        let clean = wrong.is_empty() && lines.iter().all(|l| !l.text.is_empty());
        self.problems.extend(wrong.into_iter().map(|(line, mistake)| Problem { line, key: entry.key.to_string(), mistake }));
        if clean && entry.warning && source.is_some_and(|s| s != entry.english) {
            self.outdated.push(entry.key);
            return None;
        }
        if clean && lines.iter().any(|l| l.made_from.as_ref().is_some_and(|f| *f != now)) {
            self.changed.push(entry.key);
        }
        text.filter(|_| clean)
    }
}

fn slot(parts: &[&str]) -> Option<Slot> {
    let form = |p: &str| Form::ALL.into_iter().find(|f| f.suffix() == p);
    Some(match parts {
        [] => Slot { source: false, form: None },
        ["en"] => Slot { source: true, form: None },
        ["en", f] => Slot { source: true, form: Some(form(f)?) },
        [f] => Slot { source: false, form: Some(form(f)?) },
        _ => return None,
    })
}

/// `\n` is a line break and `\\` a backslash; `None` for anything else after a backslash.
fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next()? {
                'n' => '\n',
                '\\' => '\\',
                _ => return None,
            },
            c => c,
        });
    }
    Some(out)
}

/// What is wrong with a translation beside the English text. The form for 1 can do without the number ("Diesen Eintrag
/// l\u{f6}schen?"), as `one` means exactly 1 in every language here; one where it means 21 too needs the number there.
fn compare(text: &str, entry: &Entry, form: Option<Form>) -> Option<Mistake> {
    let Some(parts) = split(text) else { return Some(Mistake::Braces) };
    let mut names = arguments(&parts);
    let mut wanted: BTreeSet<&str> = entry.args.iter().copied().collect();
    if form == Some(Form::One) {
        if let Some(count) = entry.args.last() {
            names.remove(count);
            wanted.remove(count);
        }
    }
    if names != wanted {
        return Some(Mistake::Placeholders);
    }
    let english = split(entry.english[0]).and_then(|p| marks(&p));
    (marks(&parts).is_none() || marks(&parts) != english).then_some(Mistake::Mark)
}

/// The names of the arguments in a text.
pub(super) fn arguments<'a>(parts: &[Part<'a>]) -> BTreeSet<&'a str> {
    parts.iter().filter_map(|p| if let Part::Arg(a) = p { Some(*a) } else { None }).collect()
}

/// Whether a text highlights a part; `None` when the asterisks are not one pair with something between them. An asterisk to
/// be shown goes in as an argument.
pub(super) fn marks(parts: &[Part]) -> Option<bool> {
    let at: Vec<usize> = (0..parts.len()).filter(|i| parts[*i] == Part::Mark).collect();
    match at[..] {
        [] => Some(false),
        [a, b] if b > a + 1 => Some(true),
        _ => None,
    }
}

/// A part of a text of the table or a language file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part<'a> {
    Words(&'a str),
    Arg(&'a str),
    /// An asterisk: the highlighted part begins or ends.
    Mark,
}

/// Splits a text at its placeholders and marks; `{{` and `}}` are a brace. `None` when a brace has no other half or the name
/// is no name.
pub(super) fn split(text: &str) -> Option<Vec<Part<'_>>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}', '*']) {
        let (words, tail) = rest.split_at(at);
        if !words.is_empty() {
            out.push(Part::Words(words));
        }
        if let Some(after) = tail.strip_prefix('*') {
            out.push(Part::Mark);
            rest = after;
        } else if tail.starts_with("{{") || tail.starts_with("}}") {
            out.push(Part::Words(&tail[..1]));
            rest = &tail[2..];
        } else {
            let (name, after) = tail.strip_prefix('{')?.split_once('}')?;
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                return None;
            }
            out.push(Part::Arg(name));
            rest = after;
        }
    }
    if !rest.is_empty() {
        out.push(Part::Words(rest));
    }
    Some(out)
}
