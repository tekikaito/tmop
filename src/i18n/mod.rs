//! The texts of the interface in more than one language (#398).
//!
//! **English** is in the code, in the table of `texts.rs`. Every other language is one plain text file beside it
//! (`de.txt`), built into the program. How to write one is at the top of that file; the rules are in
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
//! ```compile_fail
//! tmop::tr!(tmop::i18n::Lang::En, nav_sumary);
//! ```
//! An argument that is missing, one that the text does not have, and a word where a count belongs:
//! ```compile_fail
//! tmop::tr!(tmop::i18n::Lang::En, doing_end);
//! ```
//! ```compile_fail
//! tmop::tr!(tmop::i18n::Lang::En, doing_end, app = "Mail", size = "1 GB");
//! ```
//! ```compile_fail
//! tmop::tr!(tmop::i18n::Lang::En, processes, n = "many");
//! ```
//!
//! **The language is a value.** [`Lang`] is passed to what writes a text (in a page it is `FrameData::lang`). There is no
//! current language to ask for and no default one, so a test chooses its own, and what is always English (`--dump`,
//! `--json`, the MCP server, CSV files, log lines, what a model is told) cannot pick up a translation by accident.
//! Only `src/ui` may use this module; a test checks that.

mod file;
mod texts;

#[cfg(test)]
mod tests;

pub use file::{Catalog, Mistake, Problem};
pub use texts::{text, Id, TABLE};

use std::sync::OnceLock;

/// A language the interface can be shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    De,
}

/// A form of a text that depends on a count. Which ones a language has: [`Lang::forms`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    One,
    Other,
}

impl Form {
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
    pub const ALL: [Lang; 2] = [Lang::En, Lang::De];

    /// The value of `appearance.language`.
    pub fn id(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::De => "de",
        }
    }

    /// The language's name in itself.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::De => "Deutsch",
        }
    }

    /// The language for `appearance.language`: `system` is the language `system`; a value without a language here (`zh-CN`
    /// until its file is there, a typing mistake, one of a newer TMOP) is English.
    pub fn of_setting(value: &str, system: Lang) -> Lang {
        if value == SYSTEM {
            return system;
        }
        Lang::ALL.into_iter().find(|l| l.id() == value).unwrap_or(Lang::En)
    }

    /// The language for the system's list of languages, the most wanted first ([`crate::platform::languages::preferred`]):
    /// the first one TMOP has, else English. The region does not matter (`de-AT`, `de_CH.UTF-8`). A list that ends in the
    /// locale `C` or `POSIX` is English, as for other programs.
    pub fn of_tags<S: AsRef<str>>(tags: &[S]) -> Lang {
        let primary = |t: &str| t.split(['-', '_', '.', '@']).next().unwrap_or_default().to_ascii_lowercase();
        if tags.last().is_some_and(|t| matches!(primary(t.as_ref()).as_str(), "c" | "posix")) {
            return Lang::En;
        }
        tags.iter().find_map(|t| Lang::ALL.into_iter().find(|l| l.id() == primary(t.as_ref()))).unwrap_or(Lang::En)
    }

    /// The forms a text with a count has in this language.
    pub fn forms(self) -> &'static [Form] {
        match self {
            Lang::En | Lang::De => &[Form::One, Form::Other],
        }
    }

    /// The form for the count `n`: one of [`Lang::forms`].
    pub fn form(self, n: u64) -> Form {
        match self {
            Lang::En | Lang::De if n == 1 => Form::One,
            Lang::En | Lang::De => Form::Other,
        }
    }

    /// The language file; English has none.
    pub fn file(self) -> Option<&'static str> {
        match self {
            Lang::En => None,
            Lang::De => Some(include_str!("de.txt")),
        }
    }

    /// The texts of the language file, read once. What is wrong in the file is left out here and shown in English; a test
    /// finds it before a release.
    fn catalog(self) -> Option<&'static Catalog> {
        static DE: OnceLock<Catalog> = OnceLock::new();
        let cell = match self {
            Lang::En => return None,
            Lang::De => &DE,
        };
        Some(cell.get_or_init(|| Catalog::read(self.file().unwrap_or_default(), TABLE, self.forms())))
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

    /// The text in `lang`, in pieces: what the sentence says itself, and the arguments with their names.
    fn pieces(self, lang: Lang) -> Vec<Piece> {
        let index = Self::ID as usize;
        let template = template(lang, lang.catalog(), &TABLE[index], index, self.count());
        fill(template, self.args())
    }

    /// The text in `lang`.
    fn show(self, lang: Lang) -> String {
        self.pieces(lang).into_iter().map(|p| p.text).collect()
    }
}

/// A piece of a text, for a sentence that sets its arguments apart (a name in bold).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    /// The argument this is; `None` for the words around the arguments.
    pub arg: Option<&'static str>,
}

/// The words for a text and a count: those of the language file `catalog`, else the English ones.
fn template<'a>(lang: Lang, catalog: Option<&'a Catalog>, entry: &Entry, index: usize, count: Option<u64>) -> &'a str {
    let place = |lang: Lang| count.map_or(0, |n| lang.forms().iter().position(|f| *f == lang.form(n)).unwrap_or(0));
    match catalog.and_then(|c| c.forms_of(index)).and_then(|forms| forms.get(place(lang))) {
        Some(t) => t,
        None => entry.english[place(Lang::En).min(entry.english.len() - 1)],
    }
}

/// `template` with its arguments put in. An argument is never looked at for placeholders of its own.
fn fill(template: &str, args: Vec<(&'static str, String)>) -> Vec<Piece> {
    file::split(template)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|part| match part {
            file::Part::Words(w) => Some(Piece { text: w.to_string(), arg: None }),
            file::Part::Arg(name) => args.iter().find(|a| a.0 == name).map(|(name, value)| Piece { text: value.clone(), arg: Some(name) }),
        })
        .collect()
}

/// A text that marks a part of itself with asterisks ("Memory is \*almost full\*."): the text without them, and the part
/// (empty without a mark).
pub fn marked(text: &str) -> (String, String) {
    match text.split('*').collect::<Vec<_>>()[..] {
        [before, part, after] => (format!("{before}{part}{after}"), part.to_string()),
        _ => (text.to_string(), String::new()),
    }
}

/// A text of the interface in a language: `tr!(lang, doing_end, app = name)`. The arguments go by name, in any order. A
/// count is a `u64`, everything else is text.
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
