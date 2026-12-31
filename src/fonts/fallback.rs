//! Which installed font shows a character that TMOP's own fonts do not have (#397). A font counts
//! only when its `cmap` has the character; names and the system's languages only say which of
//! the fonts that have it goes first. The choice is a pure function ([`choose`]); reading the
//! fonts and giving them to egui is in [`super::provider`].

use super::cmap::Coverage;
use super::sfnt::{self, FaceInfo};
use crate::platform::xdg::Env;
use std::cmp::Reverse;
use std::path::PathBuf;
use std::sync::Arc;

/// Where a language writes Chinese characters its own way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Han {
    Simplified,
    Traditional,
    Japanese,
    Korean,
}

/// Without a hint from the system, and behind the languages it names.
const DEFAULT_ORDER: [Han; 4] = [Han::Simplified, Han::Japanese, Han::Traditional, Han::Korean];

impl Han {
    /// The families tried first. A name that is missing here costs nothing but the order.
    fn families(self) -> &'static [&'static str] {
        match self {
            Han::Simplified => &[
                "Microsoft YaHei",
                "PingFang SC",
                "Hiragino Sans GB",
                "Heiti SC",
                "Noto Sans CJK SC",
                "Noto Sans SC",
                "Source Han Sans SC",
                "WenQuanYi Zen Hei",
                "WenQuanYi Micro Hei",
                "Droid Sans Fallback",
                "SimSun",
            ],
            Han::Traditional => &["Microsoft JhengHei", "PingFang TC", "PingFang HK", "Heiti TC", "Noto Sans CJK TC", "Noto Sans CJK HK", "Noto Sans TC", "Source Han Sans TC", "PMingLiU"],
            Han::Japanese => &["Yu Gothic UI", "Yu Gothic", "Meiryo", "Hiragino Sans", "Hiragino Kaku Gothic ProN", "Noto Sans CJK JP", "Noto Sans JP", "Source Han Sans", "IPAexGothic", "IPAGothic", "VL Gothic", "TakaoGothic", "MS Gothic"],
            Han::Korean => &["Malgun Gothic", "Apple SD Gothic Neo", "Noto Sans CJK KR", "Noto Sans KR", "Source Han Sans K", "NanumGothic", "UnDotum", "Gulim"],
        }
    }

    /// The way of a language tag as `zh-Hant-TW`, `zh_CN.UTF-8` or `ja`; `None` for the languages
    /// without Chinese characters.
    fn of_tag(tag: &str) -> Option<Han> {
        let tag = tag.split(['.', '@']).next().unwrap_or_default().to_lowercase().replace('_', "-");
        let mut parts = tag.split('-');
        match parts.next()? {
            "ja" => Some(Han::Japanese),
            "ko" => Some(Han::Korean),
            "yue" => Some(Han::Traditional),
            "zh" => {
                let rest: Vec<&str> = parts.collect();
                let traditional = !rest.contains(&"hans") && rest.iter().any(|p| ["hant", "tw", "hk", "mo"].contains(p));
                Some(if traditional { Han::Traditional } else { Han::Simplified })
            }
            _ => None,
        }
    }
}

/// The order for the system's language tags, the first the most wanted: each way once.
pub fn han_order<S: AsRef<str>>(tags: &[S]) -> Vec<Han> {
    let mut out: Vec<Han> = Vec::new();
    for h in tags.iter().filter_map(|t| Han::of_tag(t.as_ref())).chain(DEFAULT_ORDER) {
        if !out.contains(&h) {
            out.push(h);
        }
    }
    out
}

/// The language tags of a Unix environment: the list in `LANGUAGE`, then the locale of messages
/// (the first of `LC_ALL`, `LC_MESSAGES` and `LANG` that is set).
pub fn env_tags(env: Env) -> Vec<String> {
    let get = |k: &str| env(k).map(|v| v.to_string_lossy().into_owned()).filter(|v| !v.is_empty());
    let mut out: Vec<String> = get("LANGUAGE").map(|l| l.split(':').filter(|t| !t.is_empty()).map(str::to_string).collect()).unwrap_or_default();
    out.extend(["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(get));
    out
}

/// Families for all other scripts and for symbols, tried first in this order.
const GENERAL: [&str; 20] = [
    "Segoe UI",
    "Leelawadee UI",
    "Nirmala UI",
    "Nirmala Text",
    "Ebrima",
    "Gadugi",
    "Myanmar Text",
    "Segoe UI Symbol",
    "Segoe UI Emoji",
    "Segoe UI Historic",
    "Helvetica Neue",
    "Thonburi",
    "Kohinoor Devanagari",
    "Geeza Pro",
    "Arial Hebrew",
    "Apple Symbols",
    "Noto Sans",
    "DejaVu Sans",
    "Arial Unicode MS",
    "FreeSans",
];

/// A face that can be chosen.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub face: FaceInfo,
    pub path: PathBuf,
    pub coverage: Arc<Coverage>,
}

/// Whether a font is looked for at all. Not for control characters, for characters that are drawn
/// as nothing in every font, and for private ones, whose picture depends on the font.
pub fn searchable(c: char) -> bool {
    let hidden = matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{ffff}' | '\u{e0000}'..='\u{e0fff}');
    let private = matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}');
    !(c.is_control() || hidden || private)
}

/// Chinese characters, kana, Hangul, bopomofo and the signs and full-width forms used with them.
fn east_asian(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{9fff}' | '\u{a960}'..='\u{a97f}' | '\u{ac00}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe4f}' | '\u{ff00}'..='\u{ffef}' | '\u{1aff0}'..='\u{1b16f}' | '\u{1f200}'..='\u{1f2ff}' | '\u{20000}'..='\u{3ffff}')
}

/// The place of `family` among the East Asian families in the order of the languages.
pub fn han_rank(family: &str, order: &[Han]) -> Option<usize> {
    order.iter().flat_map(|h| h.families()).position(|f| f.eq_ignore_ascii_case(family))
}

/// Smaller is tried earlier. A font for Chinese characters is large, so it comes last for all
/// other scripts.
fn name_rank(family: &str, asian: bool, order: &[Han]) -> usize {
    let han = han_rank(family, order);
    let general = GENERAL.iter().position(|f| f.eq_ignore_ascii_case(family));
    match (han, general) {
        (Some(at), _) => at + if asian { 0 } else { 4000 },
        (None, Some(at)) => 1000 + at,
        (None, None) if family.starts_with("Noto Sans ") => 2000,
        (None, None) => 3000,
    }
}

/// The font for `c`: of the faces that have it, the one whose family comes first, then the upright
/// one nearest to normal width and regular weight. Hidden system families and those `skip` names are not taken.
pub fn choose(c: char, faces: &[Candidate], order: &[Han], skip: impl Fn(usize) -> bool) -> Option<usize> {
    if !searchable(c) {
        return None;
    }
    let asian = east_asian(c);
    fn rank<'a>(f: &'a Candidate, asian: bool, order: &[Han]) -> impl Ord + use<'a> {
        let style = (f.face.italic, f.face.width.abs_diff(5), f.face.weight.abs_diff(400));
        // Among East Asian fonts of unknown name the one with the most characters, so that few are loaded.
        let size = if asian { f.coverage.count() } else { 0 };
        // The path and the index at the end: the order of the list decides nothing.
        (name_rank(&f.face.family, asian, order), style, Reverse(size), f.face.family.to_lowercase(), &f.path, f.face.index)
    }
    let has = |&(i, f): &(usize, &Candidate)| f.coverage.has(c) && sfnt::listed(&f.face.family) && !skip(i);
    faces.iter().enumerate().filter(has).min_by(|a, b| rank(a.1, asian, order).cmp(&rank(b.1, asian, order))).map(|(i, _)| i)
}

/// The languages of this system's user interface, the most wanted first.
pub fn system_tags() -> Vec<String> {
    #[cfg(windows)]
    {
        windows_tags()
    }
    #[cfg(target_os = "macos")]
    {
        objc2_foundation::NSLocale::preferredLanguages().to_vec().iter().map(|s| s.to_string()).collect()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        env_tags(&|k: &str| std::env::var_os(k))
    }
}

#[cfg(windows)]
fn windows_tags() -> Vec<String> {
    use windows::core::PWSTR;
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let (mut count, mut len) = (0u32, 0u32);
    // SAFETY: the first call has no buffer and only gives the length; the second gets a buffer of
    // that length and writes no more than that.
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_err() {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buf.as_mut_ptr())), &mut len).is_err() {
            return Vec::new();
        }
        buf.split(|u| *u == 0).filter(|t| !t.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    pub fn face(family: &str, chars: &str) -> Candidate {
        Candidate { face: FaceInfo { family: family.into(), weight: 400, italic: false, width: 5, index: 0 }, path: PathBuf::from(family), coverage: Arc::new(Coverage::of(chars)) }
    }

    fn chosen<'a>(c: char, faces: &'a [Candidate], tags: &[&str]) -> Option<&'a str> {
        choose(c, faces, &han_order(tags), |_| false).map(|i| faces[i].face.family.as_str())
    }

    /// Rule 216: only a font that has the character, whatever the names say.
    #[test]
    fn a_name_without_the_character_is_not_taken() {
        let faces = [face("Microsoft YaHei", "abc"), face("Nobody Knows", "中文")];
        assert_eq!(chosen('中', &faces, &["zh-CN"]), Some("Nobody Knows"));
        assert_eq!(chosen('ไ', &faces, &["zh-CN"]), None);
        assert_eq!(chosen('中', &[], &[]), None);
    }

    /// Rule 217: the order of the system's languages.
    #[test]
    fn the_language_of_the_system_goes_first() {
        let faces = ["Malgun Gothic", "Microsoft JhengHei", "Yu Gothic UI", "Microsoft YaHei"].map(|f| face(f, "中"));
        for (tags, want) in [
            (&["zh-CN"][..], "Microsoft YaHei"),
            (&["zh-Hant-TW"], "Microsoft JhengHei"),
            (&["ja-JP", "zh-TW"], "Yu Gothic UI"),
            (&["de-DE", "ko", "ja"], "Malgun Gothic"),
            (&["en-US"], "Microsoft YaHei"),
            (&[], "Microsoft YaHei"),
        ] {
            assert_eq!(chosen('中', &faces, tags), Some(want), "{tags:?}");
        }
        // The second language is tried before the default order.
        assert_eq!(chosen('中', &faces[..2], &["ja", "ko"]), Some("Malgun Gothic"));
    }

    #[test]
    fn tags_and_their_order() {
        use Han::*;
        for (tag, want) in [
            ("zh", Some(Simplified)),
            ("zh_CN.UTF-8", Some(Simplified)),
            ("zh-SG", Some(Simplified)),
            ("zh_TW.UTF-8", Some(Traditional)),
            ("zh-HK", Some(Traditional)),
            ("zh-MO", Some(Traditional)),
            ("ZH-hant", Some(Traditional)),
            ("zh-Hans-HK", Some(Simplified)),
            ("yue-HK", Some(Traditional)),
            ("ja_JP.eucJP@x", Some(Japanese)),
            ("ko", Some(Korean)),
            ("kok-IN", None),
            ("en-US", None),
            ("C.UTF-8", None),
            ("", None),
        ] {
            assert_eq!(Han::of_tag(tag), want, "{tag}");
        }
        assert_eq!(han_order::<&str>(&[]), [Simplified, Japanese, Traditional, Korean]);
        assert_eq!(han_order(&["en", "ko-KR", "zh-TW", "ko"]), [Korean, Traditional, Simplified, Japanese]);
    }

    #[test]
    fn languages_of_the_environment() {
        let tags = |vars: &[(&str, &str)]| env_tags(&|k: &str| vars.iter().find(|v| v.0 == k).map(|v| OsString::from(v.1)));
        assert_eq!(tags(&[("LANGUAGE", "ja:zh_TW::en"), ("LANG", "de_DE.UTF-8")]), ["ja", "zh_TW", "en", "de_DE.UTF-8"]);
        assert_eq!(tags(&[("LC_ALL", "ko_KR.UTF-8"), ("LC_MESSAGES", "ja_JP"), ("LANG", "zh_CN")]), ["ko_KR.UTF-8"]);
        assert_eq!(tags(&[("LC_ALL", ""), ("LC_MESSAGES", "ja_JP"), ("LANG", "zh_CN")]), ["ja_JP"]);
        assert_eq!(tags(&[("LANG", "zh_CN.UTF-8")]), ["zh_CN.UTF-8"]);
        assert!(tags(&[]).is_empty());
    }

    #[test]
    fn upright_regular_and_visible_families() {
        let styled = |weight, italic| Candidate { face: FaceInfo { weight, italic, ..face("Leelawadee UI", "").face }, ..face("", "ไ") };
        let faces = [styled(400, true), styled(700, false), styled(300, false), styled(350, false)];
        let pick = |faces: &[Candidate]| choose('ไ', faces, &han_order(&["en"]), |_| false);
        assert_eq!((pick(&faces), pick(&faces[..3]), pick(&faces[..1])), (Some(3), Some(2), Some(0)));
        assert_eq!(pick(&[face(".Hidden UI", "ไ"), face("LastResort", "ไ")]), None);
        let known = [face("Aaa", "ไ"), face("Noto Sans Thai", "ไ"), face("Tahoma", "ไ"), face("leelawadee ui", "ไ")];
        assert_eq!((pick(&known), pick(&known[..3]), pick(&[face("Zzz", "ไ"), face("bbb", "ไ")])), (Some(3), Some(1), Some(1)));
        assert_eq!(choose('ไ', &known, &DEFAULT_ORDER, |i| i == 3), Some(1), "skipped");
    }

    /// A Thai letter does not load a large Chinese font when a small one has it, and of unknown
    /// fonts with Chinese characters the fullest is taken.
    #[test]
    fn large_fonts_only_for_their_scripts() {
        let faces = [face("Microsoft YaHei", "ไ中→"), face("Zzz", "ไ中文→")];
        assert_eq!((chosen('ไ', &faces, &["zh"]), chosen('→', &faces, &["zh"])), (Some("Zzz"), Some("Zzz")));
        assert_eq!(chosen('中', &faces, &["en"]), Some("Microsoft YaHei"));
        assert_eq!(chosen('中', &[face("Aaa", "中"), face("Zzz", "中文")], &["en"]), Some("Zzz"));
        for c in ['中', 'の', 'ア', '한', 'ᄀ', 'ㄅ', '，', '𠀀', '豈'] {
            assert!(east_asian(c), "{c}");
        }
        for c in ['ไ', 'अ', 'א', 'ع', '→', '😀', 'Ж'] {
            assert!(!east_asian(c), "{c}");
        }
    }

    /// Regular before bold, normal before condensed, upright before italic, whatever the size, the
    /// name or the path say.
    #[test]
    fn a_regular_face_beats_a_fuller_and_an_earlier_one() {
        let styled = |family: &str, chars: &str, path: &str, style: (u16, u16, bool)| {
            let mut f = face(family, chars);
            (f.face.weight, f.face.width, f.face.italic, f.path) = (style.0, style.1, style.2, path.into());
            f
        };
        let paths = |c: char, mut faces: Vec<Candidate>| {
            let first = choose(c, &faces, &DEFAULT_ORDER, |_| false).map(|i| faces[i].path.clone());
            faces.reverse();
            assert_eq!(first, choose(c, &faces, &DEFAULT_ORDER, |_| false).map(|i| faces[i].path.clone()), "the order of the list");
            first.unwrap().to_string_lossy().into_owned()
        };
        for family in ["Microsoft YaHei", "Unknown"] {
            let bold = |style| vec![styled(family, "中文字", "a", style), styled(family, "中文", "b", (400, 5, false))];
            for style in [(700, 5, false), (400, 5, true), (400, 3, false), (400, 7, false)] {
                assert_eq!(paths('中', bold(style)), "b", "{family} {style:?}");
            }
        }
        let thai = |a, b| vec![styled("Noto Sans Thai", "ไ", "NotoSansThai-Condensed.ttf", a), styled("Noto Sans Thai", "ไ", "NotoSansThai-Regular.ttf", b)];
        assert_eq!(paths('ไ', thai((400, 3, false), (400, 5, false))), "NotoSansThai-Regular.ttf");
        assert_eq!(paths('ไ', thai((400, 3, false), (700, 5, false))), "NotoSansThai-Regular.ttf", "width before weight");
        assert_eq!(paths('ไ', thai((400, 5, false), (400, 5, false))), "NotoSansThai-Condensed.ttf", "the path when all else is the same");
        assert_eq!(paths('ไ', vec![styled("Aaa Black", "ไ", "a", (900, 5, false)), styled("Zzz Sans", "ไ", "z", (400, 5, false))]), "z");
        // The language still goes before the style.
        assert_eq!(paths('中', vec![styled("Microsoft YaHei", "中", "y", (700, 5, false)), styled("Unknown", "中", "u", (400, 5, false))]), "y");
    }

    #[test]
    fn no_search_for_what_has_no_picture() {
        for c in ['\n', '\u{7f}', '\u{200b}', '\u{202e}', '\u{3164}', '\u{fe0f}', '\u{e000}', '\u{f8ff}', '\u{f0000}', '\u{10ffff}', '\u{ffff}', '\u{e0041}'] {
            assert!(!searchable(c), "{:x}", c as u32);
            assert_eq!(choose(c, &[face("Segoe UI", &c.to_string())], &DEFAULT_ORDER, |_| false), None);
        }
        for c in ['中', 'ไ', 'अ', '\u{3000}', '\u{f900}', '😀', '\u{2027}', '\u{2010}'] {
            assert!(searchable(c), "{:x}", c as u32);
        }
    }

    pub mod props {
        use super::*;
        use proptest::prelude::*;

        const NAMES: [&str; 9] = ["Microsoft YaHei", "Microsoft JhengHei", "Yu Gothic UI", "Malgun Gothic", "Segoe UI", "Noto Sans Thai", "Unknown A", "Unknown B", ".Hidden"];
        const CHARS: [char; 6] = ['中', 'の', '한', 'ไ', '😀', '\u{e000}'];

        /// A face is known by its file and its place in that file, so no two of the list may share
        /// both: `sfnt::font_files` lists each file once. Faces of one path are one collection.
        fn in_files(mut faces: Vec<Candidate>) -> Vec<Candidate> {
            for i in 0..faces.len() {
                faces[i].face.index = faces[..i].iter().filter(|f| f.path == faces[i].path).count() as u32;
            }
            faces
        }

        /// The case of #429: two faces of one weight, one a step condensed and one a step
        /// expanded, are equally near to normal width.
        #[test]
        fn equally_near_to_normal_width_the_order_of_the_list_decides_nothing() {
            let wide = |width| {
                let mut f = face("Microsoft JhengHei", "😀");
                (f.face.weight, f.face.width) = (972, width);
                f
            };
            let faces = in_files(vec![wide(6), wide(4)]);
            let turned: Vec<Candidate> = faces.iter().rev().cloned().collect();
            let width = |faces: &[Candidate]| choose('😀', faces, &DEFAULT_ORDER, |_| false).map(|i| faces[i].face.width);
            assert_eq!(width(&faces), width(&turned));
        }

        fn faces() -> impl Strategy<Value = Vec<Candidate>> {
            let one = (0..NAMES.len(), prop::collection::vec(0..CHARS.len(), 0..5), 1u16..1000, any::<bool>(), 1u16..10).prop_map(|(n, chars, weight, italic, width)| {
                let mut f = face(NAMES[n], &chars.iter().map(|&c| CHARS[c]).collect::<String>());
                (f.face.weight, f.face.italic, f.face.width) = (weight, italic, width);
                f
            });
            prop::collection::vec(one, 0..12).prop_map(in_files)
        }

        proptest! {
            /// Rules 216 and 217 for any set of fonts, order of languages and fonts that failed.
            #[test]
            fn a_font_is_chosen_when_and_only_when_one_has_the_character(
                faces in faces(),
                c in prop::sample::select(CHARS.to_vec()),
                tags in prop::collection::vec(prop::sample::select(vec!["zh-CN", "zh-TW", "ja", "ko", "en", ""]), 0..4),
                failed in prop::collection::vec(0usize..12, 0..4),
            ) {
                let order = han_order(&tags);
                prop_assert_eq!(order.len(), 4);
                let usable = |i: usize| faces[i].coverage.has(c) && !faces[i].face.family.starts_with('.') && !failed.contains(&i);
                match choose(c, &faces, &order, |i| failed.contains(&i)) {
                    None => prop_assert!(!searchable(c) || !(0..faces.len()).any(usable)),
                    Some(i) => {
                        prop_assert!(usable(i) && searchable(c));
                        // No usable font of a language that comes earlier, for a Chinese character.
                        let place = |i: usize| han_rank(&faces[i].face.family, &order).unwrap_or(usize::MAX);
                        if c == '中' {
                            prop_assert!((0..faces.len()).filter(|&j| usable(j)).all(|j| place(i) <= place(j)));
                        }
                        // The order of the list does not change the face.
                        let turned: Vec<Candidate> = faces.iter().rev().cloned().collect();
                        let there = choose(c, &turned, &order, |i| failed.contains(&(faces.len() - 1 - i))).map(|i| &turned[i]);
                        prop_assert_eq!(there.map(|f| (&f.face, &f.path)), Some((&faces[i].face, &faces[i].path)));
                        // The other fonts do not change it: it is chosen alone too.
                        prop_assert_eq!(choose(c, &faces[i..=i], &order, |_| false), Some(0));
                    }
                }
            }
        }
    }
}
