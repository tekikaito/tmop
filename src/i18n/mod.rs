//! The texts of the interface in more than one language (#398).
//!
//! **English** is in the code, in the table of `texts.rs`. Every other language is one plain text file beside it
//! (`de.txt`, `zh-CN.txt`), built into the program. How to write one is at the top of each file; the rules are in
//! TESTING.md, "Languages".
//!
//! **In the code** a text is written with [`tr!`](crate::tr): the language, the name of the text and its arguments by name.
//! Each text of the table is a type of its own, so a name that does not exist, an argument too many, one missing or
//! one misspelled does not compile, and neither does an English text whose placeholders are not its arguments.
//!
//! ```
//! use tmop::i18n::Lang;
//! use tmop::tr;
//! assert_eq!(tr!(Lang::En, nav_summary), "Summary");
//! assert_eq!(tr!(Lang::En, processes, n = 1u64), "1 process");
//! assert_eq!(tr!(Lang::De, doing_end, app = "Mail"), "Mail beenden\u{2026}");
//! ```
//!
//! A text that is not there:
//! ```compile_fail,E0422
//! tmop::tr!(tmop::i18n::Lang::En, nav_sumary);
//! ```
//! An argument that is missing, one that the text does not have, and a word where a count belongs:
//! ```compile_fail,E0063
//! tmop::tr!(tmop::i18n::Lang::En, doing_end);
//! ```
//! ```compile_fail,E0560
//! tmop::tr!(tmop::i18n::Lang::En, doing_end, app = "Mail", size = "1 GB");
//! ```
//! ```compile_fail,E0277
//! tmop::tr!(tmop::i18n::Lang::En, processes, n = "many");
//! ```
//!
//! A text without arguments is a `&'static str`. It can also be named before the language is known, in a `const` table of
//! columns or buttons: [`label`] has a [`Label`] for each of them, and none for a text with arguments:
//! ```
//! use tmop::i18n::{label, Label, Lang};
//! const BUTTONS: [Label; 2] = [label::cancel, label::delete];
//! assert_eq!(BUTTONS.map(|b| b.show(Lang::De)), ["Abbrechen", "L\u{f6}schen"]);
//! ```
//! ```compile_fail,E0425
//! const LABEL: tmop::i18n::Label = tmop::i18n::label::doing_end;
//! ```
//!
//! **Data, not texts, outside the pages.** What is outside `src/ui` returns an enum and its values, never a sentence that
//! is only shown; the page turns it into a text with a `match` that names every case, so a new case does not compile until it
//! has a text. `disk_cleanup::category_title` is the example. What programs read too (the findings) keeps its English
//! text where it is, and the page has its own `match` beside it.
//!
//! **A page that is not translated yet** and uses texts of the table passes [`NOT_YET`], so that it stays in one language.
//!
//! **The language is a value.** [`Lang`] is passed to what writes a text (in a page it is `FrameData::lang`). There is no
//! current language to ask for and no default one, so a test chooses its own, and what is always English (`--dump`,
//! `--json`, the MCP server, CSV files, log lines, what a model is told) cannot pick up a translation by accident.
//! Only `src/ui` may use this module; a test checks that.

mod file;
mod texts;

#[cfg(test)]
mod tests;

pub use file::{fingerprint, Catalog, Mistake, Problem};
pub use texts::{label, text, Id, TABLE};

use crate::platform::languages::{chinese, Chinese};
use std::sync::OnceLock;

/// A language the interface can be shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    De,
    /// Chinese in simplified characters.
    ZhCn,
    /// No language: every text between guillemets, in English. The tests of the pages use it to find what is not in the table.
    /// It is not in [`Lang::ALL`], so no setting leads to it.
    #[doc(hidden)]
    Marked,
}

/// The language of a page, or a part of one, that is not translated yet.
pub const NOT_YET: Lang = Lang::En;

/// The language when no installed font has the characters of the chosen one.
pub const NO_FONT: Lang = Lang::En;

/// The language of what programs read: never another one, however the pages are shown (rule 226).
pub const PROGRAMS: Lang = Lang::En;

/// A form of a text that depends on a count. Which ones a language has: [`Lang::forms`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    One,
    Other,
}

impl Form {
    pub const ALL: [Form; 2] = [Form::One, Form::Other];

    /// The ending of the text's name in a language file: `processes.one`.
    pub fn suffix(self) -> &'static str {
        match self {
            Form::One => "one",
            Form::Other => "other",
        }
    }
}

/// `appearance.language` for the language of the system.
pub const SYSTEM: &str = "system";

impl Lang {
    /// The languages offered, in the order of the settings.
    pub const ALL: [Lang; 3] = [Lang::En, Lang::De, Lang::ZhCn];

    /// The value of `appearance.language`.
    pub fn id(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::De => "de",
            Lang::ZhCn => "zh-CN",
            Lang::Marked => "",
        }
    }

    /// The language's name in itself.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::De => "Deutsch",
            Lang::ZhCn => "\u{7b80}\u{4f53}\u{4e2d}\u{6587}",
            Lang::Marked => "\u{ab}\u{bb}",
        }
    }

    /// The name in the list of languages: one that nobody who speaks it has read through says so, in itself.
    pub fn listed(self) -> &'static str {
        match self {
            // "experimental"
            Lang::ZhCn => "\u{7b80}\u{4f53}\u{4e2d}\u{6587}\u{ff08}\u{5b9e}\u{9a8c}\u{6027}\u{ff09}",
            _ => self.name(),
        }
    }

    /// The ways out of this language, for somebody who chose it by mistake and cannot read its letters: each language with other
    /// letters, and the words for it in that language. Empty for one in Latin letters, where "Deutsch" and "English" are easy to find.
    pub fn ways_out(self) -> Vec<(Lang, &'static str)> {
        match self {
            Lang::ZhCn => [Lang::En, Lang::De].map(|l| (l, crate::tr!(l, language_back))).to_vec(),
            _ => Vec::new(),
        }
    }

    /// The language for `appearance.language`: `system` is the language `system`; a value without a language here (a typing
    /// mistake, one of a newer TMOP) is English.
    pub fn of_setting(value: &str, system: Lang) -> Lang {
        if value == SYSTEM {
            return system;
        }
        Lang::ALL.into_iter().find(|l| l.id() == value).unwrap_or(Lang::En)
    }

    /// The language for the system's list of languages, the most wanted first ([`crate::platform::languages::preferred`]):
    /// the first one TMOP has ([`id_of_tag`]), else English. A list that ends in the locale `C` or `POSIX` is English, as for
    /// other programs.
    pub fn of_tags<S: AsRef<str>>(tags: &[S]) -> Lang {
        if tags.last().is_some_and(|t| matches!(primary(t.as_ref()).as_str(), "c" | "posix")) {
            return Lang::En;
        }
        tags.iter().filter_map(|t| id_of_tag(t.as_ref())).find_map(|id| Lang::ALL.into_iter().find(|l| l.id() == id)).unwrap_or(Lang::En)
    }

    /// The forms a text with a count has in this language.
    pub fn forms(self) -> &'static [Form] {
        match self {
            Lang::En | Lang::De | Lang::Marked => &Form::ALL,
            Lang::ZhCn => &[Form::Other],
        }
    }

    /// The form for the count `n`: one of [`Lang::forms`].
    pub fn form(self, n: u64) -> Form {
        match self {
            Lang::En | Lang::De | Lang::Marked if n == 1 => Form::One,
            Lang::En | Lang::De | Lang::Marked | Lang::ZhCn => Form::Other,
        }
    }

    /// The language file; English has none.
    pub fn file(self) -> Option<&'static str> {
        match self {
            Lang::En | Lang::Marked => None,
            Lang::De => Some(include_str!("de.txt")),
            Lang::ZhCn => Some(include_str!("zh-CN.txt")),
        }
    }

    /// The texts of the language file, read once. What is wrong in the file is left out here and shown in English; a test
    /// finds it before a release.
    fn catalog(self) -> Option<&'static Catalog> {
        static DE: OnceLock<Catalog> = OnceLock::new();
        static ZH_CN: OnceLock<Catalog> = OnceLock::new();
        let cell = match self {
            Lang::En | Lang::Marked => return None,
            Lang::De => &DE,
            Lang::ZhCn => &ZH_CN,
        };
        Some(cell.get_or_init(|| Catalog::read(self.file().unwrap_or_default(), TABLE, self.forms())))
    }
}

fn primary(tag: &str) -> String {
    tag.split(['-', '_', '.', '@']).next().unwrap_or_default().to_ascii_lowercase()
}

/// The value of `appearance.language` for a tag of the system, whether TMOP has the language or not; `None` for one that has no
/// value. The region does not matter (`de-AT`, `de_CH.UTF-8`), except that Chinese in traditional characters (`zh-TW`,
/// `zh-Hant-HK`) is not `zh-CN`: to its readers that is another way of writing.
pub fn id_of_tag(tag: &str) -> Option<&'static str> {
    match primary(tag).as_str() {
        "en" => Some("en"),
        "de" => Some("de"),
        "zh" => (chinese(tag) == Some(Chinese::Simplified)).then_some("zh-CN"),
        _ => None,
    }
}

/// One text of the table.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// Its name, in the code and in the language files.
    pub key: &'static str,
    /// The names of its arguments, a count included.
    pub args: &'static [&'static str],
    /// The English text; for a text with a count the one for 1 and the one for any other count.
    pub english: &'static [&'static str],
    /// It asks before something is deleted or warns of something: a translation made from another English text is not shown.
    pub warning: bool,
}

/// A text of the table with its arguments. Made by [`tr!`](crate::tr).
pub trait Text: Sized {
    const ID: Id;

    /// The arguments by name.
    fn args(self) -> Vec<(&'static str, String)>;

    /// The count, for a text that depends on one.
    fn count(&self) -> Option<u64>;

    /// What [`tr!`](crate::tr) gives: `&'static str` for a text without arguments, else `String`.
    type Shown;

    /// The text in `lang`, without the marks.
    fn show(self, lang: Lang) -> Self::Shown;

    /// The text in `lang`, in pieces: what the sentence says itself, and the arguments with their names.
    fn pieces(self, lang: Lang) -> Vec<Piece> {
        let index = Self::ID as usize;
        let template = template(lang, lang.catalog(), &TABLE[index], index, self.count());
        fill(lang, template, self.args())
    }
}

/// A text without arguments, named before the language is known. Made by [`label`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label(Id);

impl Label {
    /// The text in `lang`, without the marks. Put together once per language and run.
    pub fn show(self, lang: Lang) -> &'static str {
        static SHOWN: [OnceLock<Vec<String>>; 4] = [const { OnceLock::new() }; 4];
        let all = SHOWN[lang as usize].get_or_init(|| {
            let one = |(i, e): (usize, &Entry)| if e.args.is_empty() { joined(fill(lang, template(lang, lang.catalog(), e, i, None), Vec::new())) } else { String::new() };
            TABLE.iter().enumerate().map(one).collect()
        });
        &all[self.0 as usize]
    }
}

/// A piece of a text, for a sentence that sets a part of itself apart (a name in bold).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    /// The argument this is; `None` for the words around the arguments.
    pub arg: Option<&'static str>,
    /// Between the asterisks of the text ("Memory is \*almost full\*."). Read from the text itself, never from an argument.
    pub mark: bool,
}

impl Piece {
    /// Words that are not in the table, for a title that is not translated yet.
    pub fn words(text: impl Into<String>) -> Piece {
        Piece { text: text.into(), arg: None, mark: false }
    }

    /// [`Piece::words`], highlighted.
    pub fn strong(text: impl Into<String>) -> Piece {
        Piece { mark: true, ..Piece::words(text) }
    }
}

/// The pieces as one text.
pub fn joined(pieces: Vec<Piece>) -> String {
    pieces.into_iter().map(|p| p.text).collect()
}

/// The pieces as one text, and its highlighted part (empty without one).
pub fn with_mark(pieces: Vec<Piece>) -> (String, String) {
    let part = pieces.iter().filter(|p| p.mark).map(|p| p.text.as_str()).collect();
    (joined(pieces), part)
}

/// Two texts that each are a sentence, the first without its full stop, with the sign the language has for it.
pub fn sentences(lang: Lang, first: impl std::fmt::Display, second: impl std::fmt::Display) -> String {
    match lang {
        Lang::ZhCn => format!("{first}\u{3002}{second}"),
        _ => format!("{first}. {second}"),
    }
}

/// Whole sentences one after the other: with a space between them, but not behind a full-width full stop, which brings its own.
pub fn in_a_row<T: AsRef<str>>(sentences: impl IntoIterator<Item = T>) -> String {
    let mut all = String::new();
    for s in sentences {
        if !all.is_empty() && !all.ends_with('\u{3002}') {
            all.push(' ');
        }
        all.push_str(s.as_ref());
    }
    all
}

/// The words for a text and a count: those of the language file `catalog`, else the English ones.
fn template<'a>(lang: Lang, catalog: Option<&'a Catalog>, entry: &Entry, index: usize, count: Option<u64>) -> &'a str {
    let place = |lang: Lang| count.map_or(0, |n| lang.forms().iter().position(|f| *f == lang.form(n)).unwrap_or(0));
    match catalog.and_then(|c| c.forms_of(index)).and_then(|forms| forms.get(place(lang))) {
        Some(t) => t,
        None => entry.english[place(Lang::En).min(entry.english.len() - 1)],
    }
}

/// `template` with its arguments put in. An argument is never looked at for placeholders or marks of its own.
fn fill(lang: Lang, template: &str, args: Vec<(&'static str, String)>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut mark = false;
    let guillemet = |text: &'static str| (lang == Lang::Marked).then(|| Piece::words(text));
    out.extend(guillemet("\u{ab}"));
    for part in file::split(template).unwrap_or_default() {
        match part {
            file::Part::Mark => mark = !mark,
            file::Part::Words(w) => match out.last_mut() {
                // A brace is a part of its own in the file, but not a piece.
                Some(p) if p.arg.is_none() && p.mark == mark => p.text.push_str(w),
                _ => out.push(Piece { text: w.to_string(), arg: None, mark }),
            },
            file::Part::Arg(name) => out.extend(args.iter().find(|a| a.0 == name).map(|(name, value)| Piece { text: value.clone(), arg: Some(name), mark })),
        }
    }
    out.extend(guillemet("\u{bb}"));
    out
}

/// A sentence that TMOP itself made in English for programs too, said in `lang`: the first of `ids` whose English it is, with
/// the arguments cut out of it. `arg` gives an argument of this name in the language, or as it is. `None` when none of them fits: then the
/// page shows the English as a whole. Specific texts go before general ones ("Could not remove image {name}" before "Could
/// not remove {name}").
pub fn said_in_english(lang: Lang, english: &str, ids: &[Id], arg: impl Fn(&str, &str) -> String) -> Option<String> {
    ids.iter().find_map(|&id| again(lang, id as usize, english, &arg))
}

/// [`said_in_english`] for the text at `index`.
fn again(lang: Lang, index: usize, english: &str, arg: &dyn Fn(&str, &str) -> String) -> Option<String> {
    let entry = &TABLE[index];
    entry.english.iter().enumerate().find_map(|(form, text)| {
        let parts: Vec<file::Part> = file::split(text)?.into_iter().filter(|p| !matches!(p, file::Part::Mark)).collect();
        let mut found = Vec::new();
        if !cut_out(&parts, english, &mut found) {
            return None;
        }
        let value = |name: &str| found.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
        let count = match (entry.english.len() > 1, value("n")) {
            (false, _) => None,
            // The text for 1 can do without the number.
            (true, None) => Some(1),
            (true, Some(n)) => Some(n.parse::<u64>().ok().filter(|c| c.to_string() == n)?),
        };
        if count.is_some_and(|n| usize::from(Lang::En.form(n) != Form::One) != form) {
            return None;
        }
        let args = entry.args.iter().map(|&a| {
            let v = value(a).unwrap_or("1");
            (a, if count.is_some() && a == "n" { v.into() } else { arg(a, v) })
        });
        Some(joined(fill(lang, template(lang, lang.catalog(), entry, index, count), args.collect())))
    })
}

/// The arguments of `parts` in `text`, each as short as it can be. An argument that is there twice is the same both times.
fn cut_out<'a>(parts: &[file::Part<'a>], text: &'a str, found: &mut Vec<(&'a str, &'a str)>) -> bool {
    match parts {
        [] => text.is_empty(),
        [file::Part::Words(w), rest @ ..] => text.strip_prefix(w).is_some_and(|t| cut_out(rest, t, found)),
        [file::Part::Mark, rest @ ..] => cut_out(rest, text, found),
        [file::Part::Arg(name), rest @ ..] => {
            let ends = text.char_indices().skip(1).map(|(i, _)| i).chain((!text.is_empty()).then_some(text.len()));
            for end in ends {
                let value = &text[..end];
                if found.iter().any(|(n, v)| n == name && *v != value) {
                    continue;
                }
                found.push((name, value));
                if cut_out(rest, &text[end..], found) {
                    return true;
                }
                found.pop();
            }
            false
        }
    }
}

/// A text of the interface in a language: `tr!(lang, doing_end, app = name)`. The arguments go by name, in any order. A
/// count is a `u64`, everything else is text. A `&'static str` for a text without arguments, else a `String`.
#[macro_export]
macro_rules! tr {
    ($lang:expr, $key:ident $(, $arg:ident = $value:expr)* $(,)?) => {
        $crate::i18n::Text::show($crate::i18n::text::$key { $($arg: ($value).into()),* }, $lang)
    };
}

/// [`tr!`](crate::tr) in pieces, for a sentence that sets its arguments apart ([`Piece`]).
#[macro_export]
macro_rules! tr_pieces {
    ($lang:expr, $key:ident $(, $arg:ident = $value:expr)* $(,)?) => {
        $crate::i18n::Text::pieces($crate::i18n::text::$key { $($arg: ($value).into()),* }, $lang)
    };
}
