//! A font for characters that TMOP's own fonts do not have: an installed font counts only when it
//! really has the characters. Names only say which fonts are tried first.

use super::FontFile;
use ab_glyph::Font as _;

/// Families with Simplified Chinese characters, tried before the others.
const PREFERRED: [&str; 11] = [
    "Microsoft YaHei",
    "微软雅黑",
    "PingFang SC",
    "Hiragino Sans GB",
    "Heiti SC",
    "Noto Sans CJK SC",
    "Noto Sans SC",
    "Source Han Sans SC",
    "WenQuanYi Zen Hei",
    "WenQuanYi Micro Hei",
    "Droid Sans Fallback",
];

/// The first installed font that has every character of `text`: the preferred families, then all others.
pub fn find(text: &str, mut load: impl FnMut(&str) -> Option<FontFile>, installed: impl FnOnce() -> Vec<String>) -> Option<FontFile> {
    let mut probe = |name: &str| {
        load(name).filter(|file| {
            ab_glyph::FontRef::try_from_slice_and_index(&file.bytes, file.index).is_ok_and(|face| face.units_per_em().is_some() && text.chars().all(|ch| face.glyph_id(ch).0 != 0))
        })
    };
    PREFERRED.iter().find_map(|name| probe(name)).or_else(|| installed().iter().filter(|name| !PREFERRED.contains(&name.as_str())).find_map(|name| probe(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, bytes: &[u8]) -> Option<FontFile> {
        Some(FontFile { family: name.into(), bytes: bytes.to_vec(), index: 0 })
    }

    #[test]
    fn missing_or_invalid_fonts_give_none() {
        assert_eq!(find("简体", |_| None, || vec!["Other".into()]), None);
        assert_eq!(find("简体", |name| file(name, &[0; 8]), || vec!["Other".into()]), None);
        // A font that parses and lacks the characters.
        assert_eq!(find("简体", |name| file(name, crate::ui::theme::MICHROMA), || vec!["Other".into()]), None);
    }

    #[test]
    fn a_font_with_the_characters_is_found_under_any_name() {
        let found = find("abc", |name| (name == "Other").then(|| file(name, crate::ui::theme::MICHROMA)).flatten(), || vec!["Other".into()]);
        assert_eq!(found.map(|f| f.family).as_deref(), Some("Other"));
    }
}
