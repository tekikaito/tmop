//! Colours, fonts and egui style (dark and light palettes).

use super::decor::Decor;
use super::ground::over;
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, CornerRadius, Margin, Stroke, TextStyle, Vec2};
use std::sync::Arc;

pub const MICHROMA: &[u8] = include_bytes!("../../assets/fonts/Michroma-Regular.ttf");
pub const INTER_LIGHT: &[u8] = include_bytes!("../../assets/fonts/Inter-Light.ttf");
pub const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
pub const INTER_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
pub const JBMONO: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");
pub const JBMONO_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Medium.ttf");

/// Named font families registered by [`install_fonts`].
pub const F_UI: &str = "ui";
pub const F_UI_LIGHT: &str = "ui-light";
/// Inter has no heavier weight embedded: bold and semibold are both Medium.
pub const F_UI_BOLD: &str = "ui-bold";
pub const F_UI_SEMIBOLD: &str = "ui-semibold";
/// The display font: Inter Light or the `appearance.displayFont` family (see [`crate::fonts`]).
pub const F_DISPLAY: &str = "display";
pub const F_MONO: &str = "mono";
pub const F_MONO_MEDIUM: &str = "mono-medium";

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_DISPLAY.into()))
}
pub fn ui(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_UI.into()))
}
pub fn light(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_UI_LIGHT.into()))
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_UI_BOLD.into()))
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_UI_SEMIBOLD.into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_MONO.into()))
}
pub fn mono_medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_MONO_MEDIUM.into()))
}

/// A label for egui's own buttons, check boxes, radio buttons, combo boxes and selectable labels
/// in `TextStyle::Button` (semibold), as egui 0.29 drew them; since 0.37 they use `TextStyle::Body`.
pub fn button_text(text: impl Into<egui::RichText>) -> egui::RichText {
    text.into().text_style(TextStyle::Button)
}

/// Installs the application fonts (see [`font_definitions`]). Takes effect from the next frame.
pub fn install_fonts(ctx: &egui::Context, display: Option<crate::fonts::FontFile>) {
    ctx.set_fonts(font_definitions(display));
}

/// The application fonts, all embedded (SIL OFL): Inter for text, JetBrains Mono for numbers and
/// code, and `display` (an installed font, see [`crate::fonts::resolve`]) or else Inter Light for
/// display text. egui's bundled fonts stay behind them for symbols and emoji. What none of them
/// has comes from an installed font (see [`crate::fonts::provider`]).
pub fn font_definitions(display: Option<crate::fonts::FontFile>) -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let display = match display {
        Some(f) => FontData { index: f.index, ..FontData::from_owned(f.bytes) },
        None => FontData::from_static(INTER_LIGHT),
    };
    defs.font_data.insert(F_DISPLAY.into(), Arc::new(display));
    for (name, bytes) in [("inter-light", INTER_LIGHT), ("inter", INTER), ("inter-medium", INTER_MEDIUM), ("jbmono", JBMONO), ("jbmono-medium", JBMONO_MEDIUM)] {
        defs.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    let default_prop = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let default_mono = defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let fam = |primary: &str, rest: &[String]| -> Vec<String> {
        let mut v = vec![primary.to_string()];
        v.extend(rest.iter().cloned());
        v
    };
    let ui_fam = fam("inter", &default_prop);
    defs.families.insert(FontFamily::Proportional, ui_fam.clone());
    defs.families.insert(FontFamily::Name(F_UI.into()), ui_fam.clone());
    defs.families.insert(FontFamily::Name(F_UI_LIGHT.into()), fam("inter-light", &ui_fam));
    defs.families.insert(FontFamily::Name(F_UI_BOLD.into()), fam("inter-medium", &ui_fam));
    defs.families.insert(FontFamily::Name(F_UI_SEMIBOLD.into()), fam("inter-medium", &ui_fam));
    defs.families.insert(FontFamily::Name(F_DISPLAY.into()), fam(F_DISPLAY, &ui_fam));
    let mono_fam = fam("jbmono", &default_mono);
    defs.families.insert(FontFamily::Monospace, mono_fam.clone());
    defs.families.insert(FontFamily::Name(F_MONO.into()), mono_fam.clone());
    defs.families.insert(FontFamily::Name(F_MONO_MEDIUM.into()), fam("jbmono-medium", &mono_fam));
    defs
}

/// Application palette: 22 colour roles (see [`ROLES`]). Built-in and custom palettes
/// (`.tmoptheme` files) are listed by [`crate::palette`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// Title/status chrome.
    pub chrome: Color32,
    /// Page body behind the cards.
    pub body: Color32,
    pub sidebar: Color32,
    pub sidebar_rule: Color32,
    pub card: Color32,
    pub card_stroke: Color32,
    /// Settings cards, table headers.
    pub panel: Color32,
    pub panel_stroke: Color32,
    pub hover: Color32,
    /// Selected rows, tabs and nav entries. Text on it uses [`Palette::on_selection`], not `text`.
    pub selection: Color32,
    pub accent: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_faint: Color32,
    pub grid: Color32,
    pub led_bg: Color32,
    pub led_dim: Color32,
    pub led_lit: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub control: Color32,
    pub control_stroke: Color32,
    /// Window background gradient stops (highlight, mid, edge). Not a palette-file role: only the
    /// built-in Dark and Light have one, every other palette is flat `body`.
    pub backdrop: Option<[Color32; 3]>,
    /// The drawings of a decorated theme (#460). Not a palette-file role either: only built-in palettes have some.
    pub decor: Option<Decor>,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The main window's background, see [`Palette::background`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Background {
    /// What the window is cleared with (`eframe::App::clear_color`), premultiplied RGBA.
    pub clear: [f32; 4],
    /// The radial gradient drawn over it (highlight, mid, edge), if any.
    pub backdrop: Option<[Color32; 3]>,
    /// The warmer gradient the Summary page draws over its panel under pressure, if any.
    pub pressure_backdrop: Option<[Color32; 3]>,
}

/// The default dark palette (the redesign): navy surfaces, teal accent.
pub const DARK: Palette = Palette {
    dark: true,
    chrome: rgb(0x0B0F1C),
    body: rgb(0x0B0F1C),
    sidebar: rgb(0x0B0F1C),
    sidebar_rule: rgb(0x1F222E),
    card: rgb(0x141724),
    card_stroke: rgb(0x1C202C),
    panel: rgb(0x0E1322),
    panel_stroke: rgb(0x1F222E),
    hover: rgb(0x1A1D2A),
    selection: rgb(0x152932),
    accent: rgb(0x5EEAD4),
    text: rgb(0xE8ECF5),
    text_dim: rgb(0xA7B2C9),
    text_faint: rgb(0x7C8AA5),
    grid: rgb(0x1C202C),
    led_bg: rgb(0x070A12),
    led_dim: rgb(0x1C463F),
    led_lit: rgb(0x5EEAD4),
    ok: rgb(0x6EE7A8),
    warn: rgb(0xF5B86B),
    control: rgb(0x171B27),
    control_stroke: rgb(0x1F222E),
    backdrop: Some([rgb(0x16213A), rgb(0x0B0F1C), rgb(0x070A12)]),
    decor: None,
};

/// The default light palette: the same structure as [`DARK`] on pale surfaces.
pub const LIGHT: Palette = Palette {
    dark: false,
    chrome: rgb(0xEEF1F7),
    body: rgb(0xEEF1F7),
    sidebar: rgb(0xEEF1F7),
    sidebar_rule: rgb(0xD5DAE5),
    card: rgb(0xFAFBFD),
    card_stroke: rgb(0xDCE1EA),
    panel: rgb(0xF3F5F9),
    panel_stroke: rgb(0xD5DAE5),
    hover: rgb(0xE3E7EF),
    selection: rgb(0xCFEFEA),
    accent: rgb(0x0A7168),
    text: rgb(0x141A2B),
    text_dim: rgb(0x4A5670),
    text_faint: rgb(0x6F7A92),
    grid: rgb(0xDCE1EA),
    led_bg: rgb(0x141A2B),
    led_dim: rgb(0x1F3A3A),
    led_lit: rgb(0x0B7F75),
    ok: rgb(0x157349),
    warn: rgb(0x8E5916),
    control: rgb(0xFFFFFF),
    control_stroke: rgb(0xD5DAE5),
    backdrop: Some([rgb(0xFFFFFF), rgb(0xEEF1F7), rgb(0xE4E8F0)]),
    decor: None,
};

/// The previous Dark palette, kept as a built-in.
pub const CLASSIC_DARK: Palette = Palette {
    dark: true,
    chrome: Color32::from_rgb(0x20, 0x20, 0x20),
    body: Color32::from_rgb(0x18, 0x18, 0x18),
    sidebar: Color32::from_rgb(0x1A, 0x1A, 0x1A),
    sidebar_rule: Color32::from_rgb(0x37, 0x37, 0x37),
    card: Color32::from_rgb(0x26, 0x26, 0x26),
    card_stroke: Color32::from_rgb(0x60, 0x60, 0x60),
    panel: Color32::from_rgb(0x2B, 0x2B, 0x2B),
    panel_stroke: Color32::from_rgb(0x3C, 0x3C, 0x3C),
    hover: Color32::from_rgb(0x2E, 0x2E, 0x2E),
    selection: Color32::from_rgb(0x2D, 0x4A, 0x8B),
    accent: Color32::from_rgb(0x60, 0x82, 0xEB),
    text: Color32::from_rgb(0xF5, 0xF5, 0xF5),
    text_dim: Color32::from_rgb(0xB4, 0xB4, 0xB4),
    text_faint: Color32::from_rgb(0x92, 0x92, 0x92),
    grid: Color32::from_rgb(0x33, 0x33, 0x33),
    led_bg: Color32::from_rgb(0x00, 0x00, 0x00),
    led_dim: Color32::from_rgb(0x05, 0x2A, 0x57),
    led_lit: Color32::from_rgb(0x33, 0xEB, 0xFF),
    ok: Color32::from_rgb(0x4C, 0xD9, 0x64),
    warn: Color32::from_rgb(0xE0, 0x9A, 0x3C),
    control: Color32::from_rgb(0x33, 0x33, 0x33),
    control_stroke: Color32::from_rgb(0x4A, 0x4A, 0x4A),
    backdrop: None,
    decor: None,
};

/// The previous Light palette, kept as a built-in.
pub const CLASSIC_LIGHT: Palette = Palette {
    dark: false,
    chrome: Color32::from_rgb(0xF0, 0xF0, 0xF0),
    body: Color32::from_rgb(0xE9, 0xE9, 0xE9),
    sidebar: Color32::from_rgb(0xF3, 0xF3, 0xF3),
    sidebar_rule: Color32::from_rgb(0xD0, 0xD0, 0xD0),
    card: Color32::from_rgb(0xFB, 0xFB, 0xFB),
    card_stroke: Color32::from_rgb(0xC4, 0xC4, 0xC4),
    panel: Color32::from_rgb(0xF6, 0xF6, 0xF6),
    panel_stroke: Color32::from_rgb(0xD4, 0xD4, 0xD4),
    hover: Color32::from_rgb(0xE2, 0xE2, 0xE2),
    selection: Color32::from_rgb(0x2D, 0x4A, 0x8B),
    accent: Color32::from_rgb(0x37, 0x5D, 0xCE),
    text: Color32::from_rgb(0x16, 0x16, 0x16),
    text_dim: Color32::from_rgb(0x4A, 0x4A, 0x4A),
    text_faint: Color32::from_rgb(0x80, 0x80, 0x80),
    grid: Color32::from_rgb(0xDA, 0xDA, 0xDA),
    led_bg: Color32::from_rgb(0x10, 0x10, 0x10),
    led_dim: Color32::from_rgb(0x08, 0x30, 0x60),
    led_lit: Color32::from_rgb(0x33, 0xEB, 0xFF),
    ok: Color32::from_rgb(0x16, 0x75, 0x2C),
    warn: Color32::from_rgb(0x91, 0x58, 0x0D),
    control: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    control_stroke: Color32::from_rgb(0xBE, 0xBE, 0xBE),
    backdrop: None,
    decor: None,
};

pub const HIGH_CONTRAST: Palette = Palette {
    dark: true,
    chrome: Color32::from_rgb(0x00, 0x00, 0x00),
    body: Color32::from_rgb(0x00, 0x00, 0x00),
    sidebar: Color32::from_rgb(0x00, 0x00, 0x00),
    sidebar_rule: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    card: Color32::from_rgb(0x0A, 0x0A, 0x0A),
    card_stroke: Color32::from_rgb(0xC8, 0xC8, 0xC8),
    panel: Color32::from_rgb(0x0A, 0x0A, 0x0A),
    panel_stroke: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    hover: Color32::from_rgb(0x30, 0x30, 0x30),
    selection: Color32::from_rgb(0x1A, 0x4F, 0xBF),
    accent: Color32::from_rgb(0xFF, 0xFF, 0x00),
    text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    text_dim: Color32::from_rgb(0xE6, 0xE6, 0xE6),
    text_faint: Color32::from_rgb(0xB4, 0xB4, 0xB4),
    grid: Color32::from_rgb(0x5A, 0x5A, 0x5A),
    led_bg: Color32::from_rgb(0x00, 0x00, 0x00),
    led_dim: Color32::from_rgb(0x00, 0x33, 0x3A),
    led_lit: Color32::from_rgb(0x00, 0xFF, 0xFF),
    ok: Color32::from_rgb(0x3F, 0xF2, 0x3F),
    warn: Color32::from_rgb(0xFF, 0xB0, 0x00),
    control: Color32::from_rgb(0x00, 0x00, 0x00),
    control_stroke: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    backdrop: None,
    decor: None,
};

/// Nord (Arctic Ice Studio): polar night surfaces, snow storm text, frost accent.
pub const NORD: Palette = Palette {
    dark: true,
    chrome: Color32::from_rgb(0x34, 0x3A, 0x48),
    body: Color32::from_rgb(0x2E, 0x34, 0x40),
    sidebar: Color32::from_rgb(0x2A, 0x2F, 0x3A),
    sidebar_rule: Color32::from_rgb(0x43, 0x4C, 0x5E),
    card: Color32::from_rgb(0x3B, 0x42, 0x52),
    card_stroke: Color32::from_rgb(0x4C, 0x56, 0x6A),
    panel: Color32::from_rgb(0x3F, 0x47, 0x58),
    panel_stroke: Color32::from_rgb(0x4C, 0x56, 0x6A),
    hover: Color32::from_rgb(0x43, 0x4C, 0x5E),
    selection: Color32::from_rgb(0x4C, 0x6A, 0x92),
    accent: Color32::from_rgb(0x88, 0xC0, 0xD0),
    text: Color32::from_rgb(0xEC, 0xEF, 0xF4),
    text_dim: Color32::from_rgb(0xD8, 0xDE, 0xE9),
    text_faint: Color32::from_rgb(0xAA, 0xB4, 0xC7),
    grid: Color32::from_rgb(0x43, 0x4C, 0x5E),
    led_bg: Color32::from_rgb(0x24, 0x29, 0x33),
    led_dim: Color32::from_rgb(0x2F, 0x40, 0x4E),
    led_lit: Color32::from_rgb(0x8F, 0xBC, 0xBB),
    ok: Color32::from_rgb(0xA3, 0xBE, 0x8C),
    warn: Color32::from_rgb(0xD0, 0x87, 0x70),
    control: Color32::from_rgb(0x43, 0x4C, 0x5E),
    control_stroke: Color32::from_rgb(0x4C, 0x56, 0x6A),
    backdrop: None,
    decor: None,
};

/// Solarized Light (Ethan Schoonover): base3/base2 surfaces, base02 text. `accent`, `ok` and
/// `textFaint` are a little darker than Solarized's blue, green and base0, enough for 3:1 on a table
/// row (#354); the 4.5:1 of normal text would not look like Solarized any more.
pub const SOLARIZED_LIGHT: Palette = Palette {
    dark: false,
    chrome: Color32::from_rgb(0xF6, 0xF0, 0xDD),
    body: Color32::from_rgb(0xEE, 0xE8, 0xD5),
    sidebar: Color32::from_rgb(0xF4, 0xEE, 0xDB),
    sidebar_rule: Color32::from_rgb(0xD9, 0xD2, 0xBC),
    card: Color32::from_rgb(0xFD, 0xF6, 0xE3),
    card_stroke: Color32::from_rgb(0xC9, 0xC2, 0xAC),
    panel: Color32::from_rgb(0xFA, 0xF3, 0xE0),
    panel_stroke: Color32::from_rgb(0xDD, 0xD6, 0xC1),
    hover: Color32::from_rgb(0xE8, 0xE2, 0xCF),
    selection: Color32::from_rgb(0x1F, 0x6F, 0xA8),
    accent: Color32::from_rgb(0x25, 0x88, 0xCE),
    text: Color32::from_rgb(0x07, 0x36, 0x42),
    text_dim: Color32::from_rgb(0x4A, 0x5F, 0x66),
    text_faint: Color32::from_rgb(0x76, 0x85, 0x87),
    grid: Color32::from_rgb(0xDD, 0xD6, 0xC1),
    led_bg: Color32::from_rgb(0x00, 0x2B, 0x36),
    led_dim: Color32::from_rgb(0x0B, 0x3B, 0x46),
    led_lit: Color32::from_rgb(0x2A, 0xA1, 0x98),
    ok: Color32::from_rgb(0x79, 0x8B, 0x00),
    warn: Color32::from_rgb(0xCB, 0x4B, 0x16),
    control: Color32::from_rgb(0xFF, 0xFB, 0xEF),
    control_stroke: Color32::from_rgb(0xC9, 0xC2, 0xAC),
    backdrop: None,
    decor: None,
};

/// Light pastel with a unicorn, rainbow and clouds (#460).
pub const UNICORN: Palette = Palette {
    dark: false,
    chrome: rgb(0xFCEAF5),
    body: rgb(0xFCEAF5),
    sidebar: rgb(0xFBE3F2),
    sidebar_rule: rgb(0xF0CBE2),
    card: rgb(0xFFFAFD),
    card_stroke: rgb(0xF3D3E7),
    panel: rgb(0xFFF3FA),
    panel_stroke: rgb(0xF0CBE2),
    hover: rgb(0xFADDEE),
    selection: rgb(0xFBCFE6),
    accent: rgb(0xB4246F),
    text: rgb(0x43204A),
    text_dim: rgb(0x74497B),
    text_faint: rgb(0x94699A),
    grid: rgb(0xF5DBEA),
    led_bg: rgb(0x3A1B45),
    led_dim: rgb(0x5A2C60),
    led_lit: rgb(0xFF8CC4),
    ok: rgb(0x1A704E),
    warn: rgb(0x93520F),
    control: rgb(0xFFFFFF),
    control_stroke: rgb(0xEBC4DC),
    backdrop: Some([rgb(0xFFFFFF), rgb(0xFCEAF5), rgb(0xEFE2FB)]),
    decor: Some(Decor::Unicorn),
};

/// Dark plum with a constellation, moon and hills (#460).
pub const STARRY_NIGHT: Palette = Palette {
    dark: true,
    chrome: rgb(0x1A0D2E),
    body: rgb(0x1A0D2E),
    sidebar: rgb(0x1A0D2E),
    sidebar_rule: rgb(0x38234F),
    card: rgb(0x25143E),
    card_stroke: rgb(0x3B2456),
    panel: rgb(0x201136),
    panel_stroke: rgb(0x38234F),
    hover: rgb(0x301B4C),
    selection: rgb(0x4A1D52),
    accent: rgb(0xFF7AC6),
    text: rgb(0xFBEFFA),
    text_dim: rgb(0xCDB4DD),
    text_faint: rgb(0xA58ABB),
    grid: rgb(0x352050),
    led_bg: rgb(0x110720),
    led_dim: rgb(0x4B1F4C),
    led_lit: rgb(0xFF8FD0),
    ok: rgb(0x7FE8B8),
    warn: rgb(0xFFC078),
    control: rgb(0x2C1846),
    control_stroke: rgb(0x442A62),
    backdrop: Some([rgb(0x371A57), rgb(0x1A0D2E), rgb(0x110720)]),
    decor: Some(Decor::Night),
};

/// Light rose with a blossoming branch and a butterfly (#460).
pub const CHERRY_BLOSSOM: Palette = Palette {
    dark: false,
    chrome: rgb(0xFBF1EE),
    body: rgb(0xFBF1EE),
    sidebar: rgb(0xF8EAE7),
    sidebar_rule: rgb(0xEBD2CD),
    card: rgb(0xFFFCFA),
    card_stroke: rgb(0xEFDAD5),
    panel: rgb(0xFDF6F3),
    panel_stroke: rgb(0xEBD2CD),
    hover: rgb(0xF6E3DF),
    selection: rgb(0xF6D3D8),
    accent: rgb(0xA62B50),
    text: rgb(0x40222A),
    text_dim: rgb(0x74505A),
    text_faint: rgb(0x967079),
    grid: rgb(0xF2E0DB),
    led_bg: rgb(0x3A1C24),
    led_dim: rgb(0x5A2B38),
    led_lit: rgb(0xF58FB2),
    ok: rgb(0x3C6F3C),
    warn: rgb(0x93520F),
    control: rgb(0xFFFFFF),
    control_stroke: rgb(0xE6CAC4),
    backdrop: Some([rgb(0xFFFFFF), rgb(0xFBF1EE), rgb(0xF6E1DE)]),
    decor: Some(Decor::Blossom),
};

/// Coal and ember with a dragon and a volcano (#460).
pub const DRAGON: Palette = Palette {
    dark: true,
    chrome: rgb(0x17100F),
    body: rgb(0x17100F),
    sidebar: rgb(0x17100F),
    sidebar_rule: rgb(0x362F2D),
    card: rgb(0x221817),
    card_stroke: rgb(0x3A2F2E),
    panel: rgb(0x1C1413),
    panel_stroke: rgb(0x362F2D),
    hover: rgb(0x312725),
    selection: rgb(0x45281B),
    accent: rgb(0xFF8A4C),
    text: rgb(0xF8EDE6),
    text_dim: rgb(0xBEB4AE),
    text_faint: rgb(0x9A908C),
    grid: rgb(0x352B2A),
    led_bg: rgb(0x0E0A09),
    led_dim: rgb(0x4F2E1C),
    led_lit: rgb(0xFF8A4C),
    ok: rgb(0x8FD694),
    warn: rgb(0xFFCB5C),
    control: rgb(0x2B211F),
    control_stroke: rgb(0x403634),
    backdrop: Some([rgb(0x3A1D18), rgb(0x17100F), rgb(0x0E0909)]),
    decor: Some(Decor::Dragon),
};

/// Dark blue with a rocket, a ringed planet and stars (#460).
pub const DEEP_SPACE: Palette = Palette {
    dark: true,
    chrome: rgb(0x0A1020),
    body: rgb(0x0A1020),
    sidebar: rgb(0x0A1020),
    sidebar_rule: rgb(0x292F3F),
    card: rgb(0x131B2F),
    card_stroke: rgb(0x2A3246),
    panel: rgb(0x0E1628),
    panel_stroke: rgb(0x292F3F),
    hover: rgb(0x222A3E),
    selection: rgb(0x1E374A),
    accent: rgb(0x6FD3F2),
    text: rgb(0xE8F0FF),
    text_dim: rgb(0xAEB6C5),
    text_faint: rgb(0x8B92A1),
    grid: rgb(0x262E42),
    led_bg: rgb(0x060A13),
    led_dim: rgb(0x26424B),
    led_lit: rgb(0x6FD3F2),
    ok: rgb(0x7FE3B0),
    warn: rgb(0xFFB454),
    control: rgb(0x1C2437),
    control_stroke: rgb(0x31394C),
    backdrop: Some([rgb(0x1B2A4C), rgb(0x0A1020), rgb(0x060A15)]),
    decor: Some(Decor::Space),
};

/// A city at night in yellow, cyan and magenta (#460).
pub const NEON_CITY: Palette = Palette {
    dark: true,
    chrome: rgb(0x0B161C),
    body: rgb(0x0B161C),
    sidebar: rgb(0x0B161C),
    sidebar_rule: rgb(0x2A353B),
    card: rgb(0x12212A),
    card_stroke: rgb(0x2A3841),
    panel: rgb(0x0E1C23),
    panel_stroke: rgb(0x2A353B),
    hover: rgb(0x213038),
    selection: rgb(0x3A3E22),
    accent: rgb(0xF5E03A),
    text: rgb(0xE9F6F7),
    text_dim: rgb(0xAFBCBE),
    text_faint: rgb(0x8C989B),
    grid: rgb(0x25343C),
    led_bg: rgb(0x070D11),
    led_dim: rgb(0x4C4617),
    led_lit: rgb(0xF5E03A),
    ok: rgb(0x6FE3A1),
    warn: rgb(0xFF9F5A),
    control: rgb(0x1B2A32),
    control_stroke: rgb(0x303F47),
    backdrop: Some([rgb(0x163440), rgb(0x0B161C), rgb(0x070E12)]),
    decor: Some(Decor::City),
};

/// Light grey-blue with snowy peaks and a balloon (#460).
pub const MOUNTAINS: Palette = Palette {
    dark: false,
    chrome: rgb(0xEDF1F5),
    body: rgb(0xEDF1F5),
    sidebar: rgb(0xEDF1F5),
    sidebar_rule: rgb(0xD0D5DB),
    card: rgb(0xFBFCFD),
    card_stroke: rgb(0xE3E5E7),
    panel: rgb(0xF4F6F9),
    panel_stroke: rgb(0xD0D5DB),
    hover: rgb(0xE1E5EA),
    selection: rgb(0xC3D0DD),
    accent: rgb(0x2F5D86),
    text: rgb(0x1D2A38),
    text_dim: rgb(0x535E69),
    text_faint: rgb(0x707A84),
    grid: rgb(0xE7E9EB),
    led_bg: rgb(0x192430),
    led_dim: rgb(0x14212D),
    led_lit: rgb(0x8DA6BC),
    ok: rgb(0x1F6B45),
    warn: rgb(0x8A5212),
    control: rgb(0xFFFFFF),
    control_stroke: rgb(0xDCDFE1),
    backdrop: Some([rgb(0xFFFFFF), rgb(0xEDF1F5), rgb(0xDCE5EE)]),
    decor: Some(Decor::Mountains),
};

/// Dark green with firs, a fox and fireflies (#460).
pub const FOREST: Palette = Palette {
    dark: true,
    chrome: rgb(0x0F1C16),
    body: rgb(0x0F1C16),
    sidebar: rgb(0x0F1C16),
    sidebar_rule: rgb(0x2E3A33),
    card: rgb(0x172820),
    card_stroke: rgb(0x2E3E36),
    panel: rgb(0x13221B),
    panel_stroke: rgb(0x2E3A33),
    hover: rgb(0x26362E),
    selection: rgb(0x29402D),
    accent: rgb(0x8FD18A),
    text: rgb(0xEAF2E4),
    text_dim: rgb(0xB1BAAE),
    text_faint: rgb(0x8E988D),
    grid: rgb(0x2A3A32),
    led_bg: rgb(0x09110D),
    led_dim: rgb(0x2F422E),
    led_lit: rgb(0x8FD18A),
    ok: rgb(0x8FE0A0),
    warn: rgb(0xF0B65A),
    control: rgb(0x1F3028),
    control_stroke: rgb(0x35443B),
    backdrop: Some([rgb(0x1F3B2C), rgb(0x0F1C16), rgb(0x0A130F)]),
    decor: Some(Decor::Forest),
};

/// Light sea colours with a whale, a lighthouse and a boat (#460).
pub const OCEAN: Palette = Palette {
    dark: false,
    chrome: rgb(0xE9F5F6),
    body: rgb(0xE9F5F6),
    sidebar: rgb(0xE9F5F6),
    sidebar_rule: rgb(0xCBDADC),
    card: rgb(0xFBFEFE),
    card_stroke: rgb(0xE1E8E9),
    panel: rgb(0xF2FAFA),
    panel_stroke: rgb(0xCBDADC),
    hover: rgb(0xDCE9EB),
    selection: rgb(0xB8D6DA),
    accent: rgb(0x0B6675),
    text: rgb(0x12323D),
    text_dim: rgb(0x4A656D),
    text_faint: rgb(0x688087),
    grid: rgb(0xE6ECED),
    led_bg: rgb(0x0F2A34),
    led_dim: rgb(0x0A2428),
    led_lit: rgb(0x79ABB3),
    ok: rgb(0x1B6E4B),
    warn: rgb(0x8A5212),
    control: rgb(0xFFFFFF),
    control_stroke: rgb(0xDAE1E3),
    backdrop: Some([rgb(0xFFFFFF), rgb(0xE9F5F6), rgb(0xD3ECEF)]),
    decor: Some(Decor::Ocean),
};

/// A colour role of a [`Palette`]. Its name in the editor is `settings_page::role_label`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Chrome,
    Body,
    Sidebar,
    SidebarRule,
    Card,
    CardStroke,
    Panel,
    PanelStroke,
    Hover,
    Selection,
    Accent,
    Text,
    TextDim,
    TextFaint,
    Grid,
    LedBg,
    LedDim,
    LedLit,
    Ok,
    Warn,
    Control,
    ControlStroke,
}

impl Role {
    /// The key in a `.tmoptheme` file.
    pub const fn key(self) -> &'static str {
        match self {
            Role::Chrome => "chrome",
            Role::Body => "body",
            Role::Sidebar => "sidebar",
            Role::SidebarRule => "sidebarRule",
            Role::Card => "card",
            Role::CardStroke => "cardStroke",
            Role::Panel => "panel",
            Role::PanelStroke => "panelStroke",
            Role::Hover => "hover",
            Role::Selection => "selection",
            Role::Accent => "accent",
            Role::Text => "text",
            Role::TextDim => "textDim",
            Role::TextFaint => "textFaint",
            Role::Grid => "grid",
            Role::LedBg => "ledBg",
            Role::LedDim => "ledDim",
            Role::LedLit => "ledLit",
            Role::Ok => "ok",
            Role::Warn => "warn",
            Role::Control => "control",
            Role::ControlStroke => "controlStroke",
        }
    }
}

/// All 22 roles, in file order.
pub const ROLES: [Role; 22] = [
    Role::Chrome,
    Role::Body,
    Role::Sidebar,
    Role::SidebarRule,
    Role::Card,
    Role::CardStroke,
    Role::Panel,
    Role::PanelStroke,
    Role::Hover,
    Role::Selection,
    Role::Accent,
    Role::Text,
    Role::TextDim,
    Role::TextFaint,
    Role::Grid,
    Role::LedBg,
    Role::LedDim,
    Role::LedLit,
    Role::Ok,
    Role::Warn,
    Role::Control,
    Role::ControlStroke,
];

/// The roles the editor shows by default; [`Palette::derived`] computes the others from them.
pub const CORE_ROLES: [Role; 8] = [Role::Body, Role::Card, Role::Sidebar, Role::Accent, Role::Text, Role::Ok, Role::Warn, Role::Grid];

/// Text roles that must stay readable (WCAG AA, 4.5:1) on every [`SURFACE_ROLES`] colour.
pub const TEXT_ROLES: [&str; 2] = ["text", "textDim"];
/// Roles text is drawn on.
pub const SURFACE_ROLES: [&str; 7] = ["chrome", "body", "sidebar", "card", "panel", "hover", "control"];
/// Minimum text contrast (WCAG AA).
pub const MIN_CONTRAST: f32 = 4.5;
/// Minimum contrast of muted and faint text.
pub const MUTED_CONTRAST: f32 = 3.0;
/// Alpha of the accent wash of the hottest heat-map cell, where the text allows it.
const HEAT_ALPHA: f32 = 0.18;
/// Alpha of the wash of a new or exited process at its strongest, where the text allows it.
const MARK_ALPHA: f32 = 0.24;
/// The alpha (of 255) such a wash may have where the text allows less: below it the row looks unmarked.
pub const MARK_SEEN: u8 = 8;
/// Share of `text` washed over a light card for [`Palette::well`].
const WELL_WASH_LIGHT: f32 = 0.05;

/// The recorder's seven-segment display (status bar and Flight Recorder page).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lcd {
    pub bg: Color32,
    pub rim: Color32,
    /// Segments while not recording (recording uses red).
    pub lit: Color32,
    pub unlit: Color32,
}

impl Palette {
    /// The colour of role `key` (a [`ROLES`] key).
    pub fn role(&self, key: &str) -> Option<Color32> {
        let mut p = *self;
        p.role_mut(key).map(|c| *c)
    }

    pub fn role_mut(&mut self, key: &str) -> Option<&mut Color32> {
        Some(match key {
            "chrome" => &mut self.chrome,
            "body" => &mut self.body,
            "sidebar" => &mut self.sidebar,
            "sidebarRule" => &mut self.sidebar_rule,
            "card" => &mut self.card,
            "cardStroke" => &mut self.card_stroke,
            "panel" => &mut self.panel,
            "panelStroke" => &mut self.panel_stroke,
            "hover" => &mut self.hover,
            "selection" => &mut self.selection,
            "accent" => &mut self.accent,
            "text" => &mut self.text,
            "textDim" => &mut self.text_dim,
            "textFaint" => &mut self.text_faint,
            "grid" => &mut self.grid,
            "ledBg" => &mut self.led_bg,
            "ledDim" => &mut self.led_dim,
            "ledLit" => &mut self.led_lit,
            "ok" => &mut self.ok,
            "warn" => &mut self.warn,
            "control" => &mut self.control,
            "controlStroke" => &mut self.control_stroke,
            _ => return None,
        })
    }

    /// This palette with every non-core role recomputed from the [`CORE_ROLES`] and `dark`.
    pub fn derived(&self) -> Palette {
        let (body, card, text) = (self.body, self.card, self.text);
        let control = if self.dark { mix(card, text, 0.06) } else { lighten(card, 0.8) };
        Palette {
            chrome: mix(body, card, 0.5),
            sidebar_rule: mix(self.sidebar, text, 0.15),
            card_stroke: mix(card, text, 0.28),
            panel: mix(card, text, 0.025),
            panel_stroke: mix(card, text, 0.1),
            hover: mix(card, text, 0.06),
            selection: dim(self.accent, 0.6),
            text_dim: mix(text, body, 0.3),
            text_faint: mix(text, body, 0.5),
            led_bg: dim(body, 0.1),
            led_dim: dim(self.accent, 0.3),
            led_lit: lighten(self.accent, 0.35),
            control,
            control_stroke: mix(control, text, 0.15),
            ..*self
        }
    }

    /// Text on [`Palette::selection`]: white or black, whichever reads better.
    pub fn on_selection(&self) -> Color32 {
        if contrast(Color32::WHITE, self.selection) >= contrast(Color32::BLACK, self.selection) {
            Color32::WHITE
        } else {
            Color32::BLACK
        }
    }

    /// Table body text (between `text` and `text_dim`).
    pub fn text_table(&self) -> Color32 {
        mix(self.text, self.text_dim, 0.3)
    }

    /// Inactive navigation icons and labels.
    pub fn text_rail(&self) -> Color32 {
        mix(self.text_faint, self.text_dim, 0.35)
    }

    /// Code and log text.
    pub fn text_code(&self) -> Color32 {
        mix(self.text, self.text_dim, 0.5)
    }

    /// Inset boxes (paths, command lines, per-core cells, log panes, the facts of a dialog): a
    /// little darker than the card they sit in. On a dark palette that is a wash of `led_bg`; a
    /// light palette keeps `led_bg` dark for the status bar's LCD, and the same wash would turn
    /// the box mid-grey under text made for a light surface, so there it is a faint wash of `text`.
    pub fn well(&self) -> Color32 {
        if self.dark {
            with_alpha(self.led_bg, 0.3)
        } else {
            with_alpha(self.text, WELL_WASH_LIGHT)
        }
    }

    /// A hairline wash of `text` over whatever is below: secondary buttons (0.06), their border
    /// (0.10..0.12), segmented-control highlights (0.12).
    pub fn raise(&self, alpha: f32) -> Color32 {
        with_alpha(self.text, alpha)
    }

    /// Rule between table rows and list entries.
    pub fn row_rule(&self) -> Color32 {
        with_alpha(self.text, 0.06)
    }

    /// Fill of a selected table row (the row also gets a 1 px accent inset).
    pub fn selected_row(&self) -> Color32 {
        with_alpha(self.accent, 0.07)
    }

    /// The strongest alpha (of 255) the heat wash has on this palette: [`HEAT_ALPHA`], or less
    /// where the table's text would lose its contrast on the hottest cell ([`heat_cap`]).
    pub fn heat_cap(&self) -> u8 {
        // The search costs some hundred contrasts and every heat cell of every frame asks.
        thread_local!(static LAST: std::cell::Cell<Option<(Palette, u8)>> = const { std::cell::Cell::new(None) });
        LAST.with(|last| match last.get() {
            Some((pal, cap)) if pal == *self => cap,
            _ => {
                let cap = heat_cap(self);
                last.set(Some((*self, cap)));
                cap
            }
        })
    }

    /// The wash over a heat-map cell of intensity `heat` (0..1) on a plain row: the accent, from
    /// nothing up to [`Palette::heat_cap`] (rule 137).
    pub fn heat_wash(&self, heat: f32) -> Color32 {
        accent_wash(self.accent, unit(heat) * f32::from(self.heat_cap()) / 255.0)
    }

    /// The fill of a heat-map cell (rule 137). `nested` and `mark` are what the row is washed
    /// with below and above the fill (transparent for none), `ink` the colour of the cell's
    /// quietest text.
    ///
    /// That is [`Palette::heat_wash`] where the text keeps its contrast with it. On a row that is
    /// lighter than a plain one (a nested row) it can be the way to the plain row's hottest cell
    /// instead, and where neither does, the cell gets no heat. A barely warm cell of a plain row
    /// whose wash is too weak to bring the text to its contrast gets a slightly stronger one.
    pub fn heat_fill(&self, heat: f32, nested: Color32, mark: Color32, ink: Color32) -> Color32 {
        let heat = unit(heat);
        let row = self.table_row();
        let under = [over(nested, row), over(nested, over(self.hover, row))];
        let mut inks = vec![(self.text, MIN_CONTRAST), (self.text_table(), MIN_CONTRAST)];
        if ink == self.text_faint || ink == self.text_dim {
            inks.push((ink, MUTED_CONTRAST));
        }
        // No worse than the target, or than the row is without heat where that is already less.
        let fits = |fill: Color32| {
            inks.iter().all(|&(ink, least)| {
                under.iter().zip([least, MUTED_CONTRAST]).all(|(under, least)| {
                    let bare = contrast(ink, over(mark, *under));
                    contrast(ink, over(mark, over(fill, *under))) >= least.min(bare)
                })
            })
        };
        let wash = self.heat_wash(heat);
        let fill = if fits(self.heat_wash(1.0)) {
            wash
        } else {
            let hottest = over(self.heat_wash(1.0), row);
            let part = |v: u8| (f32::from(v) * heat).round() as u8;
            Color32::from_rgba_premultiplied(part(hottest.r()), part(hottest.g()), part(hottest.b()), part(255))
        };
        if !fits(fill) {
            return Color32::TRANSPARENT;
        }
        // Solarized Light's faint text is short of 3:1 on a hovered row without heat, and the
        // weakest washes do not make that up (#401).
        let reads = |fill: Color32| inks.iter().all(|&(ink, least)| under.iter().zip([least, MUTED_CONTRAST]).all(|(under, least)| contrast(ink, over(fill, *under)) >= least));
        let plain = nested == Color32::TRANSPARENT && mark == Color32::TRANSPARENT;
        if !plain || fill == Color32::TRANSPARENT || reads(fill) {
            return fill;
        }
        // Not beyond a twentieth of the scale: a palette that needs more keeps its heat as it is.
        (1..=50u8).map(|i| self.heat_wash(f32::from(i) / 1000.0)).find(|w| reads(*w)).unwrap_or(fill)
    }

    /// The colour of text in a heat-map cell that would be `preferred` without the heat.
    /// `washes` are what the cell paints over its row, the heat fill among them. The table's own
    /// text colours stay; another colour (the yellow of a hot figure) stays where it reads on the
    /// cell, and is the table's text where it does not (rule 137).
    pub fn heat_text(&self, preferred: Color32, washes: &[Color32]) -> Color32 {
        if [self.text, self.text_table(), self.text_dim, self.text_faint].contains(&preferred) {
            return preferred;
        }
        let row = self.table_row();
        let reads = |under: Color32, least: f32| contrast(preferred, washes.iter().fold(under, |u, w| over(*w, u))) >= least;
        if reads(row, MIN_CONTRAST) && reads(over(self.hover, row), MUTED_CONTRAST) {
            preferred
        } else {
            self.text_table()
        }
    }

    /// The wash of a new or exited process over its row: `c`, at `share` (0..1) of the strongest
    /// it gets there ([`mark_cap`], rule 310). `below` is what the row is washed with under it: nothing, a
    /// nested row or the selection.
    pub fn mark_wash(&self, c: Color32, share: f32, below: Color32) -> Color32 {
        // As in [`Palette::heat_cap`]: every cell of a marked row asks, for one of a few washes.
        type Key = (Palette, Color32, Color32);
        thread_local!(static LAST: std::cell::Cell<[Option<(Key, u8)>; 6]> = const { std::cell::Cell::new([None; 6]) });
        let key = (*self, c, below);
        let mut last = LAST.get();
        let cap = match last.iter().flatten().find(|(k, _)| *k == key) {
            Some((_, cap)) => *cap,
            None => {
                let cap = mark_cap(self, c, below);
                last.rotate_right(1);
                last[0] = Some((key, cap));
                LAST.set(last);
                cap
            }
        };
        accent_wash(c, unit(share) * f32::from(cap) / 255.0)
    }

    /// The palette for the texts of a row painted over with `washes`: faint and dim text are moved
    /// towards `text` as far as it takes to read as on a plain row (rule 310).
    pub fn on_washes(&self, washes: &[Color32]) -> Palette {
        Palette { text_dim: self.ink_on(self.text_dim, washes), text_faint: self.ink_on(self.text_faint, washes), ..*self }
    }

    /// `preferred` on a table row painted over with `washes`, moved towards `text` until it has the
    /// contrast there that it has on the plain row, or 4.5:1 where that is more; `text` where no
    /// step has that.
    pub fn ink_on(&self, preferred: Color32, washes: &[Color32]) -> Color32 {
        let row = self.table_row();
        let behind = washes.iter().fold(row, |u, w| over(*w, u));
        let least = contrast(preferred, row).min(MIN_CONTRAST);
        (0..16u8).map(|i| mix(preferred, self.text, f32::from(i) / 16.0)).find(|c| contrast(*c, behind) >= least).unwrap_or(self.text)
    }

    /// The colour for text that would be `preferred`, on `behind` (opaque). `preferred` where it
    /// has a contrast of `least` there; otherwise the first of `text` and the background colour
    /// that has it (the theme's own light and dark), otherwise black or white, one of which has
    /// 4.5:1 on any colour (#354).
    pub fn readable(&self, preferred: Color32, behind: Color32, least: f32) -> Color32 {
        [preferred, self.text, self.ground_color(), Color32::WHITE, Color32::BLACK]
            .into_iter()
            .find(|c| contrast(*c, behind) >= least)
            // Only for a `least` above 4.5.
            .unwrap_or_else(|| self.on_selection())
    }

    /// The colour of a label or icon on a [`Palette::selection`] fill: `preferred` where it
    /// reads there, otherwise as [`Palette::readable`] picks (rule 138).
    pub fn text_on_selection(&self, preferred: Color32) -> Color32 {
        self.readable(preferred, over(self.selection, self.ground_color()), MIN_CONTRAST)
    }

    /// The lowest text contrast that involves role `key`, if it is a text or surface role:
    /// a text role over every surface, or every text role over a surface.
    pub fn worst_contrast(&self, key: &str) -> Option<f32> {
        let pairs: Vec<(&str, &str)> = if TEXT_ROLES.contains(&key) {
            SURFACE_ROLES.iter().map(|s| (key, *s)).collect()
        } else if SURFACE_ROLES.contains(&key) {
            TEXT_ROLES.iter().map(|t| (*t, key)).collect()
        } else {
            return None;
        };
        let mut worst = f32::MAX;
        for (fg, bg) in pairs {
            worst = worst.min(contrast(self.role(fg)?, self.role(bg)?));
        }
        if key == "selection" {
            worst = worst.min(contrast(self.on_selection(), self.selection));
        }
        Some(worst)
    }

    /// Roles whose [`Palette::worst_contrast`] is below [`MIN_CONTRAST`], with that contrast.
    pub fn contrast_warnings(&self) -> Vec<(Role, f32)> {
        ROLES.iter().filter_map(|r| self.worst_contrast(r.key()).filter(|c| *c < MIN_CONTRAST).map(|c| (*r, c))).collect()
    }

    /// Tuned so Dark reproduces the old fixed LCD (#0A1626, rim #1A2C44, lit #9CB8D8, unlit #16263A).
    pub fn lcd(&self) -> Lcd {
        let tint = |t: f32, haze: f32| lighten(mix(self.led_bg, self.led_dim, t), haze);
        Lcd { bg: tint(0.35, 0.035), rim: tint(0.55, 0.09), lit: lighten(mix(self.led_dim, self.accent, 0.65), 0.51), unlit: tint(0.48, 0.08) }
    }

    /// Card background used behind graphs on the light theme (graphs stay dark-ish for contrast).
    pub fn graph_bg(&self) -> Color32 {
        if self.dark {
            self.card
        } else {
            mix(self.card, self.body, 0.5)
        }
    }

    /// The triangle that marks the current value at the right edge of a graph (rule 230): the
    /// text colour, or what [`Palette::readable`] takes where that has not 3:1 on the graph.
    pub fn graph_marker(&self) -> Color32 {
        self.readable(self.text, self.graph_bg(), MUTED_CONTRAST)
    }

    /// The record ball of the status bar while it records (rule 280): red in every palette, in the
    /// shade nearest to the usual one that is seen on the bar.
    pub fn record_ball(&self) -> Color32 {
        shade_to_read(rgb(0xE02020), &[self.ground_color(), self.body], MUTED_CONTRAST)
    }

    /// The record ball at rest: its fill, and the ring around it where the dark red alone is not
    /// seen on the bar. Brighter red would look as if a recording ran.
    pub fn record_ball_idle(&self) -> (Color32, Option<Color32>) {
        let fill = rgb(0x6A1818);
        let seen = [self.ground_color(), self.body].iter().all(|b| contrast(fill, *b) >= MUTED_CONTRAST);
        (fill, (!seen).then_some(self.text_faint))
    }

    /// The recorder's digits while it records: red, readable on the glass of [`Palette::lcd`].
    pub fn record_digits(&self) -> Color32 {
        shade_to_read(rgb(0xFF6A6A), &[self.lcd().bg], MIN_CONTRAST)
    }

    /// The knob of a toggle switch on its `track` (rule 280).
    pub fn toggle_knob(&self, track: Color32) -> Color32 {
        self.readable(rgb(0xE4E4E4), track, MUTED_CONTRAST)
    }

    /// The square that stands in for an app's icon: its gradient, a tint of the accent over the
    /// card, and the letter on it (rule 280).
    pub fn icon_box(&self) -> (Color32, Color32, Color32) {
        let tint = |t: f32| mix(self.card, self.accent, t);
        let (from, to, ink) = if self.dark { (tint(0.34), tint(0.16), self.text) } else { (tint(0.16), tint(0.30), self.text_dim) };
        (from, to, self.readable(self.readable(ink, from, MIN_CONTRAST), to, MIN_CONTRAST))
    }

    /// The traces of a graph without colour keying (`graphs.colorKeyed` off): one blue, later
    /// traces nearer to the background, each still seen on what graphs stand on (rule 280).
    pub fn neutral_traces(&self) -> [Color32; 3] {
        // Asked every frame, as the heat cap is.
        thread_local!(static LAST: std::cell::Cell<Option<(Palette, [Color32; 3])>> = const { std::cell::Cell::new(None) });
        if let Some((_, traces)) = LAST.get().filter(|(pal, _)| pal == self) {
            return traces;
        }
        let behind = [self.graph_bg(), self.card, self.panel, self.ground_color()];
        // In a table row there is only ever the first trace.
        let blue = shade_to_read(shade_to_read(rgb(0x4FB4FF), &behind, MIN_CONTRAST), &[self.table_row()], MUTED_CONTRAST);
        let faded = |t: f32| mix(blue, behind[0], t);
        let seen = |t: &f32| behind.iter().all(|b| contrast(faded(*t), *b) >= MUTED_CONTRAST);
        let most = (0..=60u8).map(|i| f32::from(i) / 100.0).take_while(seen).last().unwrap_or(0.0);
        let traces = [blue, faded(most / 2.0), faded(most)];
        LAST.set(Some((*self, traces)));
        traces
    }

    /// `c`, one of the pastels that tell categories apart, for this palette. On a light one it is
    /// darkened until it reads as text on a page, a card, a well and a table row. On a dark one it
    /// stays as it is, or takes the nearest shade with [`MUTED_CONTRAST`] there (#474).
    pub fn category(&self, c: Color32) -> Color32 {
        let behind = [self.ground_color(), self.card, over(self.well(), self.card), self.table_row()];
        if self.dark {
            shade_to_read(c, &behind, MUTED_CONTRAST)
        } else {
            darken_to_read(darken_for(self, c), &behind)
        }
    }

    /// `c`, one of the same pastels, for a broad area on a card. On a light palette it gets a
    /// stronger colour, then a darker one, only until it has [`MUTED_CONTRAST`]; the hue stays (#474).
    pub fn category_area(&self, c: Color32) -> Color32 {
        if self.dark {
            return self.category(c);
        }
        let [r, g, b, _] = c.to_array();
        let (most, least) = (f32::from(r.max(g).max(b)), f32::from(r.min(g).min(b)));
        // The weakest channel goes down to a quarter of the strongest at most.
        let full = if most > least { (most * 0.75 / (most - least)).max(1.0) } else { 1.0 };
        let strong = |t: f32| {
            let v = |x: u8| (most - (most - f32::from(x)) * (1.0 + (full - 1.0) * t)).round() as u8;
            Color32::from_rgb(v(r), v(g), v(b))
        };
        let steps = || (0..=100u8).map(|k| f32::from(k) / 100.0);
        steps().map(strong).chain(steps().map(|t| dim(strong(1.0), 1.0 - t))).find(|s| contrast(*s, self.card) >= MUTED_CONTRAST).unwrap_or(c)
    }

    /// The colour of a UDP socket's dot, which has no state to show.
    pub fn udp(&self) -> Color32 {
        darken_for(self, PURPLE)
    }

    /// The main window's background at `opacity` percent (#291): the clear colour and the
    /// backdrop gradient, the only see-through parts. Panels, cards, tiles, text, graphs, icons
    /// and status colours keep this palette as it is: they are drawn opaque on top, so the page
    /// stays readable. What is drawn straight on the background gets the theme's own colour
    /// behind it ([`super::ground`]). At 100 % this is exactly the background TMOP always drew.
    ///
    /// Below 100 % the clear colour gets that alpha (premultiplied, as the compositors read it)
    /// and the gradient of built-in Dark and Light is left out: drawn over a see-through clear
    /// colour its layers would add up to more than the asked alpha, so the background is the
    /// gradient's flat edge colour, the colour the window is cleared with anyway.
    ///
    /// `pressure`: the Summary page shows critical load (a status cue). At 100 % the page draws
    /// its warm gradient ([`Background::pressure_backdrop`], tinted towards red); below, the
    /// flat background itself takes that tint, with the same alpha. Palettes without a gradient
    /// have no warm one either.
    pub fn background(&self, opacity: u32, pressure: bool) -> Background {
        let edge = self.backdrop.map(|b| b[2]).unwrap_or(self.body);
        if opacity >= 100 {
            let c = edge;
            let pressure_backdrop = self.backdrop.filter(|_| pressure).map(|[hi, mid, edge]| [mix(hi, RED, 0.25), mid, edge]);
            return Background { clear: [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0], backdrop: self.backdrop, pressure_backdrop };
        }
        let c = if pressure && self.backdrop.is_some() { mix(edge, RED, 0.25) } else { edge };
        let a = opacity as f32 / 100.0;
        Background { clear: [c.r() as f32 / 255.0 * a, c.g() as f32 / 255.0 * a, c.b() as f32 / 255.0 * a, a], backdrop: None, pressure_backdrop: None }
    }

    /// Applies the palette to egui's own widgets (combos, sliders, text edits, menus). egui keeps
    /// one style per OS theme; both get this palette, so a Windows theme change can't swap it out.
    pub fn apply(&self, ctx: &egui::Context) {
        self.apply_at(ctx, 100);
    }

    /// [`Palette::apply`] for a window whose background is drawn at `opacity` percent: dialogs,
    /// menus and tooltips are opaque below 100 % ([`Palette::window_fill`], #352).
    pub fn apply_at(&self, ctx: &egui::Context, opacity: u32) {
        let mut style = (*ctx.global_style()).clone();
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = self.body;
        // Glass: dialogs, menus and popups let the backdrop show through a little.
        v.window_fill = self.window_fill(opacity);
        v.window_stroke = Stroke::new(1.0_f32, with_alpha(self.text, 0.10));
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.extreme_bg_color = self.control;
        v.faint_bg_color = self.hover;
        v.code.bg_color = self.control;
        v.override_text_color = Some(self.text);
        v.hyperlink_color = self.accent;
        v.selection.bg_fill = self.selection;
        v.selection.stroke = Stroke::new(1.0_f32, self.on_selection());
        v.widgets.noninteractive.bg_fill = self.panel;
        v.widgets.noninteractive.weak_bg_fill = self.panel;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.panel_stroke);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text_dim);
        v.widgets.inactive.bg_fill = self.control;
        v.widgets.inactive.weak_bg_fill = self.control;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, self.control_stroke);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text);
        v.widgets.inactive.corner_radius = CornerRadius::same(6);
        v.widgets.hovered.bg_fill = self.hover;
        v.widgets.hovered.weak_bg_fill = self.hover;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.accent);
        v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.text);
        v.widgets.hovered.corner_radius = CornerRadius::same(6);
        v.widgets.active.bg_fill = self.selection;
        v.widgets.active.weak_bg_fill = self.selection;
        v.widgets.active.bg_stroke = Stroke::new(1.0_f32, self.accent);
        v.widgets.active.fg_stroke = Stroke::new(1.0_f32, self.on_selection());
        v.widgets.active.corner_radius = CornerRadius::same(6);
        v.widgets.open.bg_fill = self.control;
        v.widgets.open.weak_bg_fill = self.control;
        v.widgets.open.bg_stroke = Stroke::new(1.0_f32, self.accent);
        v.widgets.open.fg_stroke = Stroke::new(1.0_f32, self.text);
        v.widgets.open.corner_radius = CornerRadius::same(6);
        v.slider_trailing_fill = true;
        v.popup_shadow = egui::epaint::Shadow { offset: [0, 16], blur: 48, spread: 0, color: Color32::from_black_alpha(140) };
        v.window_shadow = v.popup_shadow;
        // egui 0.38 stripes tables by default and pads each table cell by 4 x 2 px; TMOP's tables
        // paint their own rows edge to edge (they set no item spacing), as with 0.37.
        v.grid.striped = false;
        v.table.striped = false;
        v.table.cell_margin = Margin::ZERO;
        // egui 0.37 defaults that differ from 0.29, set back so the look stays the same: round
        // slider handles, hovered/pressed widgets expanded by 1 px, 2 px rounding on non-interactive
        // frames, and weak text as a tint towards the panel rather than translucent text.
        v.handle_shape = egui::style::HandleShape::Circle;
        v.widgets.noninteractive.corner_radius = CornerRadius::same(2);
        v.widgets.hovered.expansion = 1.0;
        v.widgets.active.expansion = 1.0;
        v.weak_text_color = Some(egui::ecolor::tint_color_towards(self.text, self.panel));
        style.visuals = v;
        // Likewise: 0.29 animated in 1/12 s (0.37: 0.2 s), had no faded scroll-area edges and no
        // rubber-band overscroll, a 5 px window resize grab, and no "Unaligned" debug marks.
        style.animation_time = 1.0 / 12.0;
        style.spacing.scroll.fade.strength = 0.0;
        style.spacing.scroll.kinetic.rubber_band = false;
        style.interaction.resize_grab_radius_side = 5.0;
        #[cfg(debug_assertions)]
        {
            style.debug.show_unaligned = false;
        }
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.spacing.interact_size = Vec2::new(40.0, 30.0);
        style.spacing.combo_width = 180.0;
        style.spacing.slider_width = 160.0;
        // 6 and 10 px inside the 1 px border, which egui (since 0.31) counts into the margin.
        style.spacing.menu_margin = Margin::same(5);
        style.spacing.window_margin = Margin::same(9);
        style.text_styles = [
            (TextStyle::Small, ui(11.0)),
            (TextStyle::Body, ui(13.0)),
            (TextStyle::Button, semibold(13.0)),
            (TextStyle::Heading, light(20.0)),
            (TextStyle::Monospace, mono(12.0)),
        ]
        .into_iter()
        .collect();
        let style = Arc::new(style);
        ctx.set_style_of(egui::Theme::Dark, style.clone());
        ctx.set_style_of(egui::Theme::Light, style);
    }
}

/// Metrics with a colour of their own (`graphs.metricColors` keys). Settings → Graphs has their names.
pub const METRICS: [&str; 10] = ["cpu", "disk", "memory", "network", "gpu", "thermal", "clock", "power", "kernel", "docker"];

// Fixed accent colours: the built-in metric colours, plus yellow for the middle of the
// green/yellow/red ramps. Status and severity colours (ok/warning/danger ramps, process,
// connection and service states, summary-card accents) use these rather than a metric's colour,
// so `graphs.metricColors` overrides never reach them. They are pastels meant for dark surfaces:
// on light palettes read them through [`status`].
pub const GREEN: Color32 = rgb(0x6EE7A8);
pub const YELLOW: Color32 = rgb(0xF5D28F);
pub const RED: Color32 = rgb(0xFF7A8A);
pub const ORANGE: Color32 = rgb(0xF5B86B);
pub const BLUE: Color32 = rgb(0x8FB4FF);
pub const PURPLE: Color32 = rgb(0xC9A6FF);
pub const INDIGO: Color32 = rgb(0x8B9CFF);
pub const PINK: Color32 = rgb(0xFFB4C8);
/// Danger text (labels, "Remove…" buttons).
pub const RED_TEXT: Color32 = rgb(0xFF9AA6);
/// Fill of the primary danger button, and the text on it.
pub const DANGER_FILL: Color32 = rgb(0xFF6B7E);
pub const ON_DANGER: Color32 = rgb(0x1A0E12);

/// Severity colours that read on `pal`: the pastel constants on dark palettes, darkened on light ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    pub ok: Color32,
    pub warn: Color32,
    pub danger: Color32,
    pub danger_text: Color32,
    pub info: Color32,
    pub yellow: Color32,
}

/// The severity colours for `pal` (see [`Status`]). On a light palette each is darkened as far
/// as it takes to read as text on the background and on a table row (rule 139).
pub fn status(pal: &Palette) -> Status {
    let c = |c: Color32| if pal.dark { c } else { darken_to_read(darken_for(pal, c), &[pal.ground_color(), pal.table_row()]) };
    Status { ok: c(GREEN), warn: c(ORANGE), danger: c(RED), danger_text: c(RED_TEXT), info: c(BLUE), yellow: c(YELLOW) }
}

/// `c` as is on a dark palette, darkened to stay readable on a light one.
pub fn darken_for(pal: &Palette, c: Color32) -> Color32 {
    if pal.dark {
        c
    } else {
        dim(c, 0.62)
    }
}

/// The largest alpha, up to [`HEAT_ALPHA`], at which the accent washed over a table row leaves
/// the table's text ([`Palette::text`], [`Palette::text_table`]) 4.5:1 on it, and 3:1 on the row
/// under the pointer; every weaker wash does too. A palette whose text has less on the bare row
/// keeps what it has there.
fn heat_cap(pal: &Palette) -> u8 {
    let row = pal.table_row();
    let rows = [(row, MIN_CONTRAST), (over(pal.hover, row), MUTED_CONTRAST)];
    let reads = |alpha: u8| {
        let wash = accent_wash(pal.accent, f32::from(alpha) / 255.0);
        [pal.text, pal.text_table()].iter().all(|&ink| rows.iter().all(|&(under, least)| contrast(ink, over(wash, under)) >= least.min(contrast(ink, under))))
    };
    let full = (HEAT_ALPHA * 255.0).round() as u8;
    (1..=full).take_while(|&a| reads(a)).last().unwrap_or(0)
}

/// The largest alpha, up to [`MARK_ALPHA`], at which `c` washed over a table row leaves
/// [`Palette::text`] 4.5:1 on it. Where that is next to nothing (a palette whose text has little
/// more on the bare row, as Nord), up to [`MARK_SEEN`], so the mark is still seen: as far as the text
/// has 3:1, or three quarters of what it has without the mark where that is less.
fn mark_cap(pal: &Palette, c: Color32, below: Color32) -> u8 {
    let row = over(below, pal.table_row());
    let full = (MARK_ALPHA * 255.0).round() as u8;
    let strongest = |most: u8, least: f32| (1..=most).take_while(|&a| contrast(pal.text, over(accent_wash(c, f32::from(a) / 255.0), row)) >= least).last().unwrap_or(0);
    let cap = strongest(full, MIN_CONTRAST);
    if cap >= MARK_SEEN {
        return cap;
    }
    cap.max(strongest(MARK_SEEN, MUTED_CONTRAST.min(contrast(pal.text, row) * 0.75)))
}

/// [`with_alpha`] without rounding the colour to the steps of the alpha byte first, so a capped
/// heat scale of a few alpha steps still has its shades.
fn accent_wash(c: Color32, alpha: f32) -> Color32 {
    use egui::ecolor::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8};
    let [r, g, b, _] = srgba_unmultiplied(c);
    let m = |v: u8| gamma_u8_from_linear_f32(linear_f32_from_gamma_u8(v) * alpha);
    Color32::from_rgba_premultiplied(m(r), m(g), m(b), (alpha * 255.0).round() as u8)
}

/// `v` within 0..1; 0 for no number.
fn unit(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(0.0, 1.0)
    }
}

/// `c`, or the lightest shade of it (scaled towards black, so the hue stays) with [`MIN_CONTRAST`]
/// on every colour in `behind`. `c` itself where no shade has it: a "light" palette with a dark
/// background.
fn darken_to_read(c: Color32, behind: &[Color32]) -> Color32 {
    (0..=255u8).map(|k| dim(c, 1.0 - f32::from(k) / 255.0)).find(|s| behind.iter().all(|b| contrast(*s, *b) >= MIN_CONTRAST)).unwrap_or(c)
}

/// `c`, or the shade nearest to it, lighter or darker, with a contrast of `least` on every colour
/// in `behind`. `c` itself where no shade has it.
fn shade_to_read(c: Color32, behind: &[Color32], least: f32) -> Color32 {
    (0..=255u8)
        .flat_map(|k| [lighten(c, f32::from(k) / 255.0), dim(c, 1.0 - f32::from(k) / 255.0)])
        .find(|s| behind.iter().all(|b| contrast(*s, *b) >= least))
        .unwrap_or(c)
}

/// Built-in metric colours. Unknown keys are grey.
pub fn default_metric_color(key: &str) -> Color32 {
    match key {
        "cpu" => rgb(0x5EEAD4),
        "memory" => INDIGO,
        "disk" => PURPLE,
        "gpu" => PINK,
        "network" => rgb(0xE8ECF5),
        "thermal" | "clock" => ORANGE,
        "power" => YELLOW,
        "kernel" => rgb(0x7C8AA5),
        "docker" => BLUE,
        _ => Color32::from_rgb(0x9A, 0x9A, 0x9A),
    }
}

/// The colours that identify a metric:[`default_metric_color`] with the `graphs.metricColors`
/// overrides applied. Resolved once per frame (see [`super::FrameData::metric`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MetricColors {
    /// Overrides, indexed like [`METRICS`].
    custom: [Option<Color32>; METRICS.len()],
}

impl MetricColors {
    /// Overrides from the settings. Without colour keying there are none (graphs use one blue
    /// and every other accent keeps its built-in colour); values that aren't colours are ignored.
    pub fn from_settings(g: &crate::settings::Graphs) -> Self {
        if g.color_keyed {
            Self::from_map(&g.metric_colors)
        } else {
            Self::default()
        }
    }

    /// Overrides from a `graphs.metricColors` map, whether or not colour keying is on.
    pub fn from_map(map: &std::collections::BTreeMap<String, String>) -> Self {
        let mut m = Self::default();
        for (i, key) in METRICS.iter().enumerate() {
            m.custom[i] = map.get(*key).and_then(|v| crate::skin::Color::parse(v)).map(from_skin);
        }
        m
    }

    /// These, with `more` for the metrics that have none.
    pub fn or(mut self, more: &[(&str, Color32)]) -> Self {
        for (i, key) in METRICS.iter().enumerate() {
            self.custom[i] = self.custom[i].or_else(|| more.iter().find(|(k, _)| k == key).map(|m| m.1));
        }
        self
    }

    /// The colour of metric `key`.
    pub fn get(&self, key: &str) -> Color32 {
        self.custom(key).unwrap_or_else(|| default_metric_color(key))
    }

    /// The override for `key`, if there is one.
    pub fn custom(&self, key: &str) -> Option<Color32> {
        METRICS.iter().position(|k| *k == key).and_then(|i| self.custom[i])
    }
}

/// `Color32::from_rgba_unmultiplied` as egui 0.29 had it: alpha premultiplied in linear space.
/// Since 0.32 egui premultiplies in gamma space, which makes translucent colours darker; TMOP's
/// colours (hairlines, washes, glass) are tuned to the old result.
pub fn rgba_unmultiplied(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    use egui::ecolor::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8, linear_f32_from_linear_u8};
    match a {
        0 => Color32::TRANSPARENT,
        255 => Color32::from_rgb(r, g, b),
        a => {
            let alpha = linear_f32_from_linear_u8(a);
            let m = |v: u8| gamma_u8_from_linear_f32(linear_f32_from_gamma_u8(v) * alpha);
            Color32::from_rgba_premultiplied(m(r), m(g), m(b), a)
        }
    }
}

/// `Color32::to_srgba_unmultiplied` as egui 0.29 had it, the inverse of [`rgba_unmultiplied`].
pub fn srgba_unmultiplied(c: Color32) -> [u8; 4] {
    use egui::ecolor::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8, linear_f32_from_linear_u8, linear_u8_from_linear_f32};
    let [r, g, b, a] = c.to_array();
    let alpha = linear_f32_from_linear_u8(a);
    let m = |v: u8| {
        let l = linear_f32_from_gamma_u8(v);
        gamma_u8_from_linear_f32(if alpha == 0.0 { l } else { l / alpha })
    };
    [m(r), m(g), m(b), linear_u8_from_linear_f32(alpha)]
}

/// `ColorImage::from_rgba_unmultiplied` with [`rgba_unmultiplied`] (egui 0.29's premultiplication).
pub fn color_image_unmultiplied(size: [usize; 2], rgba: &[u8]) -> egui::ColorImage {
    egui::ColorImage::new(size, rgba.as_chunks::<4>().0.iter().map(|&[r, g, b, a]| rgba_unmultiplied(r, g, b, a)).collect())
}

/// `c` with its alpha replaced.
pub fn with_alpha(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = srgba_unmultiplied(c);
    rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// `c` scaled towards black (alpha preserved).
pub fn dim(c: Color32, factor: f32) -> Color32 {
    let [r, g, b, a] = srgba_unmultiplied(c);
    let m = |v: u8| (v as f32 * factor.clamp(0.0, 1.0)).round() as u8;
    rgba_unmultiplied(m(r), m(g), m(b), a)
}

/// `c` mixed towards white by `t`.
pub fn lighten(c: Color32, t: f32) -> Color32 {
    let [r, g, b, a] = srgba_unmultiplied(c);
    let m = |v: u8| (v as f32 + (255.0 - v as f32) * t.clamp(0.0, 1.0)).round() as u8;
    rgba_unmultiplied(m(r), m(g), m(b), a)
}

/// WCAG contrast ratio of `fg` over the opaque `bg` (see [`crate::skin::contrast`]).
pub fn contrast(fg: Color32, bg: Color32) -> f32 {
    crate::skin::contrast(to_skin(fg), to_skin(bg))
}

pub fn to_skin(c: Color32) -> crate::skin::Color {
    let [r, g, b, a] = srgba_unmultiplied(c);
    crate::skin::Color::rgba(r, g, b, a)
}

pub fn from_skin(c: crate::skin::Color) -> Color32 {
    rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

/// Gamma-space mix of two colours.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [r0, g0, b0, a0] = srgba_unmultiplied(a);
    let [r1, g1, b1, a1] = srgba_unmultiplied(b);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    rgba_unmultiplied(m(r0, r1), m(g0, g1), m(b0, b1), m(a0, a1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At 100 % the background is bit for bit what TMOP drew before #291 (the old
    /// `clear_color` and `pal.backdrop`), for every built-in palette and with a custom accent.
    #[test]
    fn background_at_100_is_unchanged() {
        let old_clear = |pal: &Palette| {
            let c = pal.backdrop.map(|b| b[2]).unwrap_or(pal.body);
            [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
        };
        let bits = |v: [f32; 4]| v.map(f32::to_bits);
        for p in crate::palette::built_in() {
            for pal in [p.palette, Palette { accent: rgb(0xFF00AA), ..p.palette }] {
                for pressure in [false, true] {
                    let b = pal.background(100, pressure);
                    assert_eq!(bits(b.clear), bits(old_clear(&pal)), "{} {pressure}", p.id);
                    assert_eq!(b.backdrop, pal.backdrop, "{}", p.id);
                    // The Summary page's warm gradient as it drew it before (#291).
                    let old_warm = if pressure { pal.backdrop.map(|[hi, mid, edge]| [mix(hi, RED, 0.25), mid, edge]) } else { None };
                    assert_eq!(b.pressure_backdrop, old_warm, "{} {pressure}", p.id);
                }
            }
        }
    }

    /// Below 100 % only the background is see-through: the clear colour gets exactly that alpha
    /// (premultiplied), the gradient is left out, and the palette's other colours are untouched.
    #[test]
    fn background_below_100_has_that_alpha() {
        for p in crate::palette::built_in() {
            let pal = p.palette;
            let full = pal.background(100, false).clear;
            for pct in [30, 60, 99] {
                let b = pal.background(pct, false);
                let a = pct as f32 / 100.0;
                assert_eq!(b.clear[3], a, "{} {pct}", p.id);
                for i in 0..3 {
                    assert!((b.clear[i] - full[i] * a).abs() < 1e-6, "{} {pct}: premultiplied", p.id);
                }
                assert_eq!(b.backdrop, None, "{} {pct}", p.id);
                assert_eq!(b.pressure_backdrop, None, "{} {pct}", p.id);
            }
        }
    }

    /// The pressure cue stays while see-through: the flat background takes the warm tint, with
    /// the same alpha, on the palettes that have the warm gradient at 100 %.
    #[test]
    fn pressure_stays_visible_while_see_through() {
        for p in crate::palette::built_in() {
            let pal = p.palette;
            let calm = pal.background(60, false).clear;
            let hot = pal.background(60, true).clear;
            assert_eq!(hot[3], calm[3], "{}: same alpha", p.id);
            if pal.backdrop.is_some() {
                assert_ne!(hot, calm, "{}: the cue is visible", p.id);
            } else {
                assert_eq!(hot, calm, "{}: no warm gradient at 100 % either", p.id);
            }
        }
    }

    /// Text in an inset box (per-core cells, code boxes, dialog facts) reads about as well as on
    /// the card around it, on every built-in palette. Light's box used to be a 30 % wash of its
    /// dark `led_bg`: mid-grey, with the faint labels at 2.2:1.
    #[test]
    fn wells_stay_readable() {
        for p in crate::palette::built_in() {
            let pal = p.palette;
            let well = pal.well();
            let ground = mix(pal.card, Color32::from_rgb(well.r(), well.g(), well.b()), well.a() as f32 / 255.0);
            let on_well = |c: Color32| contrast(c, ground);
            assert!(on_well(pal.text_dim) >= MIN_CONTRAST, "{}: textDim on a well is {:.2}:1", p.id, on_well(pal.text_dim));
            assert!(on_well(pal.text_faint) >= 2.5, "{}: textFaint on a well is {:.2}:1", p.id, on_well(pal.text_faint));
            let lost = contrast(pal.text_faint, pal.card) - on_well(pal.text_faint);
            assert!(lost < 0.6, "{}: a well costs faint text {lost:.2} of contrast", p.id);
        }
    }

    /// The recorder's LCD stays readable on every built-in look: lit segments against the glass.
    #[test]
    fn lcd_stays_readable() {
        for (name, p) in [("dark", DARK), ("light", LIGHT), ("classic dark", CLASSIC_DARK), ("classic light", CLASSIC_LIGHT), ("nord", NORD)] {
            let l = p.lcd();
            let r = contrast(l.lit, l.bg);
            assert!(r >= 3.0, "{name}: lit vs bg is {r:.2}:1");
        }
    }

    /// Without overrides every metric has its built-in colour; each key has one of its own.
    #[test]
    fn metric_colors_default_to_the_built_in_ones() {
        let m = MetricColors::from_settings(&crate::settings::Graphs::default());
        assert_eq!(m, MetricColors::default());
        let hex = Color32::from_rgb;
        for (k, c) in [
            ("cpu", hex(0x5E, 0xEA, 0xD4)),
            ("memory", hex(0x8B, 0x9C, 0xFF)),
            ("disk", hex(0xC9, 0xA6, 0xFF)),
            ("gpu", hex(0xFF, 0xB4, 0xC8)),
            ("network", hex(0xE8, 0xEC, 0xF5)),
            ("thermal", hex(0xF5, 0xB8, 0x6B)),
            ("clock", hex(0xF5, 0xB8, 0x6B)),
            ("power", hex(0xF5, 0xD2, 0x8F)),
            ("kernel", hex(0x7C, 0x8A, 0xA5)),
            ("docker", hex(0x8F, 0xB4, 0xFF)),
        ] {
            assert_eq!(m.get(k), c, "{k}");
            assert_eq!(m.custom(k), None);
        }
        assert_ne!(m.get("cpu"), m.get("disk"));
        assert_eq!(m.get("yellow"), default_metric_color("yellow"));
        assert_eq!(m.get("nope"), default_metric_color("nope"));
    }

    /// Severity colours are the pastel constants on dark palettes and darker on light ones, where
    /// they must stay readable on a card.
    #[test]
    fn status_colors_follow_the_palette() {
        assert_eq!(status(&DARK).ok, GREEN);
        assert_eq!(status(&NORD).danger, RED);
        for pal in [LIGHT, CLASSIC_LIGHT, SOLARIZED_LIGHT] {
            let s = status(&pal);
            assert_ne!(s.ok, GREEN);
            for (name, c) in [("ok", s.ok), ("warn", s.warn), ("danger", s.danger), ("danger_text", s.danger_text), ("info", s.info), ("yellow", s.yellow)] {
                let r = contrast(c, pal.card);
                assert!(r >= 3.0, "{name} on a light card is {r:.2}:1");
            }
        }
    }

    /// Each key is its own override: changing CPU leaves Disk (which shared its colour) alone.
    #[test]
    fn metric_color_overrides_are_per_key() {
        let mut g = crate::settings::Graphs::default();
        g.metric_colors.insert("cpu".into(), "#112233".into());
        g.metric_colors.insert("kernel".into(), "abc".into());
        g.metric_colors.insert("gpu".into(), "not a colour".into());
        g.metric_colors.insert("yellow".into(), "#000000".into());
        let m = MetricColors::from_settings(&g);
        assert_eq!(m.get("cpu"), Color32::from_rgb(0x11, 0x22, 0x33));
        assert_eq!(m.custom("cpu"), Some(Color32::from_rgb(0x11, 0x22, 0x33)));
        assert_eq!(m.get("disk"), default_metric_color("disk"));
        assert_eq!(m.get("kernel"), Color32::from_rgb(0xAA, 0xBB, 0xCC));
        assert_eq!(m.get("clock"), default_metric_color("clock"));
        assert_eq!((m.get("gpu"), m.custom("gpu")), (default_metric_color("gpu"), None), "an invalid value is ignored");
        assert_eq!(m.get("yellow"), default_metric_color("yellow"), "only metric keys can be overridden");
        // Colour keying off: overrides are kept in the settings but not used.
        g.color_keyed = false;
        assert_eq!(MetricColors::from_settings(&g), MetricColors::default());
        assert_eq!(MetricColors::from_map(&g.metric_colors), m);
    }

    /// The display font is Inter Light, Michroma or the installed one, falling back to the UI fonts for
    /// missing glyphs; body text never uses it.
    #[test]
    fn display_font_only_changes_the_display_family() {
        let family = |d: &FontDefinitions, f: FontFamily| d.families.get(&f).cloned().unwrap_or_default();
        let bytes = |d: &FontDefinitions| -> Vec<u8> { (*d.font_data[F_DISPLAY].font).as_ref().to_vec() };
        let builtin = font_definitions(None);
        assert_eq!(bytes(&builtin), INTER_LIGHT);
        let classic = font_definitions(crate::fonts::resolve(crate::fonts::CLASSIC, crate::fonts::load).0);
        assert_eq!(bytes(&classic), MICHROMA);
        let file = crate::fonts::FontFile { family: "Other".into(), bytes: vec![7; 16], index: 2 };
        let custom = font_definitions(Some(file));
        assert_eq!((bytes(&custom), custom.font_data[F_DISPLAY].index), (vec![7u8; 16], 2));
        for d in [&builtin, &classic, &custom] {
            let display = family(d, FontFamily::Name(F_DISPLAY.into()));
            assert_eq!(display[0], F_DISPLAY);
            assert_eq!(display[1..], family(d, FontFamily::Name(F_UI.into())));
            for f in [FontFamily::Proportional, FontFamily::Name(F_UI.into()), FontFamily::Name(F_UI_LIGHT.into()), FontFamily::Name(F_UI_BOLD.into()), FontFamily::Name(F_MONO.into()), FontFamily::Monospace] {
                assert!(!family(d, f.clone()).iter().any(|n| n == F_DISPLAY), "{f:?}");
            }
        }
    }

    /// egui keeps a style per OS theme; a palette restyles both, so Windows' theme can't undo it.
    #[test]
    fn apply_styles_both_os_themes() {
        let ctx = egui::Context::default();
        NORD.apply(&ctx);
        for t in [egui::Theme::Dark, egui::Theme::Light] {
            let s = ctx.style_of(t);
            assert_eq!((s.visuals.panel_fill, s.visuals.dark_mode), (NORD.body, true), "{t:?}");
        }
    }

    /// The washes a table row can have below and above the heat fill: none, a nested row, and
    /// the new and exited marks at their strongest and while they fade (rule 310).
    pub(super) fn heat_rows(pal: &Palette) -> Vec<(Color32, Color32)> {
        let st = status(pal);
        let none = Color32::TRANSPARENT;
        let marks = [(st.ok, 0.0), (st.ok, 1.0), (st.ok, 0.25), (st.danger, 1.0), (st.danger, 1.0 / 3.0)];
        [none, with_alpha(pal.text, 0.025)].iter().flat_map(|&n| marks.map(|(c, share)| (n, pal.mark_wash(c, share, n)))).collect()
    }

    /// Rule 137 for one heat cell: what is short on it, if anything.
    pub(super) fn heat_short(pal: &Palette, heat: f32, nested: Color32, mark: Color32) -> Option<String> {
        let row = pal.table_row();
        let plain = nested == Color32::TRANSPARENT && mark == Color32::TRANSPARENT;
        let yellow = status(pal).yellow;
        for (ink, least) in [(pal.text, MIN_CONTRAST), (pal.text_table(), MIN_CONTRAST), (yellow, MIN_CONTRAST), (pal.text_faint, MUTED_CONTRAST)] {
            let fill = pal.heat_fill(heat, nested, mark, ink);
            let picked = pal.heat_text(ink, &[nested, fill, mark]);
            if ink == yellow {
                if picked != yellow && picked != pal.text_table() {
                    return Some(format!("a hot figure turned {picked:?}"));
                }
            } else if picked != ink {
                return Some(format!("heat {heat}: {ink:?} became {picked:?}"));
            }
            for (under, place, least) in [(row, "resting", least), (over(pal.hover, row), "hovered", MUTED_CONTRAST)] {
                let under = over(nested, under);
                // A hot figure that fell back to the table's text is held to that text's row.
                let bare = contrast(picked, over(mark, under));
                let need = if plain { least } else { least.min(bare) };
                let c = contrast(picked, over(mark, over(fill, under)));
                if fill != Color32::TRANSPARENT && c < need {
                    return Some(format!("heat {heat} {place} {ink:?} on {nested:?}/{mark:?} is {c:.2}:1, needs {need:.2}"));
                }
            }
        }
        None
    }

    /// Text colours that stay below the 4.5:1 of normal text, with the least they have instead.
    /// Solarized's blue, green and orange are fixed by its design: they are held at 3:1, what
    /// WCAG asks of large text, as darker shades that reach 4.5:1 would not be Solarized.
    /// A heat-map cell under the pointer, whose row changes colour, is held at 3:1.
    const EXCEPTIONS: [(&str, &str, f32); 3] = [("solarized-light", "accent", 3.0), ("solarized-light", "ok", 3.0), ("solarized-light", "warn", 3.0)];

    /// Rules 137 to 139, and the targets of #354 at 100 %, for every built-in palette. Text and
    /// muted text on the background, the bars, the cards and a table row; accents and status
    /// colours as text on the same places of the light palettes.
    #[test]
    fn built_in_palettes_meet_the_contrast_targets() {
        let mut short = Vec::new();
        let mut used = Vec::new();
        for p in crate::palette::built_in() {
            let pal = p.palette;
            let st = status(&pal);
            let places = [("page", pal.ground_color()), ("card", pal.card), ("panel", pal.panel), ("chrome", pal.chrome), ("sidebar", pal.sidebar), ("table row", pal.table_row())];
            let mut texts = vec![("text", pal.text, MIN_CONTRAST), ("table text", pal.text_table(), MIN_CONTRAST), ("code", pal.text_code(), MIN_CONTRAST), ("dim", pal.text_dim, MUTED_CONTRAST), ("rail", pal.text_rail(), MUTED_CONTRAST), ("faint", pal.text_faint, MUTED_CONTRAST)];
            if !pal.dark {
                let colored = [("accent", pal.accent), ("ok", pal.ok), ("warn", pal.warn), ("status ok", st.ok), ("status warn", st.warn), ("danger", st.danger), ("danger text", st.danger_text), ("info", st.info), ("yellow", st.yellow)];
                texts.extend(colored.map(|(name, c)| (name, c, MIN_CONTRAST)));
            }
            for (name, color, mut least) in texts {
                let worst = places.iter().map(|(_, b)| contrast(color, *b)).fold(f32::INFINITY, f32::min);
                if let Some(&(id, what, floor)) = EXCEPTIONS.iter().find(|(id, what, _)| (*id, *what) == (p.id.as_str(), name)) {
                    if worst < least {
                        used.push((id, what, floor));
                        least = floor;
                    }
                }
                for (place, behind) in places {
                    let c = contrast(color, behind);
                    if c < least {
                        short.push(format!("{}: {name} on {place} is {c:.2}:1, needs {least}", p.id));
                    }
                }
            }
            // The selected rail entry, header button, Settings section and terminal tab.
            for preferred in [pal.accent, pal.text] {
                let c = contrast(pal.text_on_selection(preferred), pal.selection);
                if c < MIN_CONTRAST {
                    short.push(format!("{}: text on the selection is {c:.2}:1", p.id));
                }
            }
            // Heat-map cells of every strength, on a plain, a nested, a new and an exited row.
            for step in 0..=50 {
                for (nested, mark) in heat_rows(&pal) {
                    short.extend(heat_short(&pal, step as f32 / 50.0, nested, mark).map(|e| format!("{}: {e}", p.id)));
                }
            }
        }
        assert!(short.is_empty(), "{} short, first: {:#?}", short.len(), &short[..short.len().min(20)]);
        assert_eq!(used, EXCEPTIONS, "an exception that is not needed any more must go");
    }

    /// Rule 280 (#416): the marks that once had a fixed colour are seen on every built-in palette,
    /// 3:1 as the other marks, and what is read on them has 4.5:1.
    #[test]
    fn marks_are_seen_on_every_built_in_palette() {
        let mut short = Vec::new();
        for p in crate::palette::built_in() {
            let pal = p.palette;
            let mut need = |what: &str, c: Color32, behind: Color32, least: f32| {
                let has = contrast(c, behind);
                if has < least {
                    short.push(format!("{}: {what} is {has:.2}:1, needs {least}", p.id));
                }
            };
            for bar in [pal.ground_color(), pal.body] {
                need("the record ball", pal.record_ball(), bar, MUTED_CONTRAST);
                let (fill, ring) = pal.record_ball_idle();
                need("the record ball at rest", ring.unwrap_or(fill), bar, MUTED_CONTRAST);
            }
            let [r, g, b, _] = pal.record_ball().to_array();
            assert!(r > 2 * g && r > 2 * b, "{}: the record ball is red", p.id);
            need("recording digits", pal.record_digits(), pal.lcd().bg, MIN_CONTRAST);
            for (what, track) in [("the knob, off", pal.control_stroke), ("the knob, on", pal.accent)] {
                need(what, pal.toggle_knob(track), track, MUTED_CONTRAST);
            }
            let (from, to, ink) = pal.icon_box();
            for behind in [from, to] {
                need("the letter of a stand-in icon", ink, behind, MIN_CONTRAST);
            }
            let traces = pal.neutral_traces();
            need("the neutral trace in a table row", traces[0], pal.table_row(), MUTED_CONTRAST);
            for behind in [pal.graph_bg(), pal.card, pal.panel, pal.ground_color()] {
                need("the neutral trace", traces[0], behind, MIN_CONTRAST);
                need("the second neutral trace", traces[1], behind, MUTED_CONTRAST);
                need("the third neutral trace", traces[2], behind, MUTED_CONTRAST);
            }
            let on_graph = traces.map(|t| contrast(t, pal.graph_bg()));
            assert!(on_graph[0] > on_graph[1] + 0.3 && on_graph[1] > on_graph[2] + 0.3, "{}: three traces to tell apart, {on_graph:?}", p.id);
            let least = if pal.dark { MUTED_CONTRAST } else { MIN_CONTRAST };
            let categories: Vec<Color32> = (0..8).map(|i| crate::ui::kit::category_color(&pal, i)).collect();
            for (i, c) in categories.iter().enumerate() {
                for behind in [pal.ground_color(), pal.card, over(pal.well(), pal.card), pal.table_row()] {
                    need(&format!("category {i}"), *c, behind, least);
                }
                assert!(!categories[..i].contains(c), "{}: category {i} has a colour of its own", p.id);
            }
            let shares = crate::ui::kit::share_colors(&pal);
            for (i, c) in shares.iter().enumerate() {
                need(&format!("share {i}"), *c, pal.card, MUTED_CONTRAST);
                assert!(!shares[..i].contains(c), "{}: share {i} has a colour of its own", p.id);
            }
            need("the UDP dot", pal.udp(), pal.table_row(), MUTED_CONTRAST);
            need("a process without an icon", pal.text_faint, pal.table_row(), MUTED_CONTRAST);
        }
        assert!(short.is_empty(), "{short:#?}");
    }

    /// Text that reads where it stands keeps its colour; else the theme's light or dark is taken.
    #[test]
    fn readable_keeps_what_reads() {
        assert_eq!(DARK.readable(DARK.accent, DARK.card, MIN_CONTRAST), DARK.accent);
        assert_eq!(DARK.text_on_selection(DARK.accent), DARK.accent);
        assert_eq!(SOLARIZED_LIGHT.text_on_selection(SOLARIZED_LIGHT.accent), Color32::WHITE);
        assert_eq!(CLASSIC_LIGHT.text_on_selection(CLASSIC_LIGHT.accent), CLASSIC_LIGHT.ground_color());
        assert_eq!(NORD.text_on_selection(NORD.accent), NORD.text);
    }

    /// The heat scale of every built-in palette runs from the bare row to its strongest cell,
    /// each step at least as far from the row as the one before, and the cap is in use.
    #[test]
    fn heat_scale_runs_from_nothing_to_the_cap() {
        for p in crate::palette::built_in() {
            let pal = p.palette;
            let row = pal.table_row();
            let away = |heat: f32| {
                let c = over(pal.heat_wash(heat), row);
                [(c.r(), row.r()), (c.g(), row.g()), (c.b(), row.b())].map(|(a, b)| u32::from(a.abs_diff(b))).iter().sum::<u32>()
            };
            assert!(pal.heat_cap() > 0 && pal.heat_cap() <= 46, "{}: {}", p.id, pal.heat_cap());
            assert_eq!(away(0.0), 0, "{}", p.id);
            let steps: Vec<u32> = (0..=20).map(|i| away(i as f32 / 20.0)).collect();
            // Two units of play: each channel is rounded on its own.
            assert!(steps.windows(2).all(|w| w[1] + 2 >= w[0]), "{}: {steps:?}", p.id);
            assert!(steps[20] >= 15 && steps[20] > steps[5], "{}: {steps:?}", p.id);
            assert_eq!(pal.heat_wash(1.0).a(), pal.heat_cap(), "{}", p.id);
        }
    }

    /// #401: Solarized Light's faint text has 2.96:1 on a hovered row without heat, and the wash of
    /// a barely warm cell left it at 2.98:1.
    #[test]
    fn a_barely_warm_solarized_light_cell_reads() {
        let pal = SOLARIZED_LIGHT;
        let fill = pal.heat_fill(0.003598485, Color32::TRANSPARENT, Color32::TRANSPARENT, pal.text_faint);
        assert_ne!(fill, Color32::TRANSPARENT);
        let c = contrast(pal.text_faint, over(fill, over(pal.hover, pal.table_row())));
        assert!(c >= MUTED_CONTRAST, "{c:.5}:1");
    }

    /// The caps of the built-in palettes, so a change to one is seen.
    #[test]
    fn heat_caps_of_the_built_in_palettes() {
        let caps: Vec<(String, u8)> = crate::palette::built_in().into_iter().map(|p| (p.id, p.palette.heat_cap())).collect();
        let caps: Vec<(&str, u8)> = caps.iter().map(|(id, c)| (id.as_str(), *c)).collect();
        assert_eq!(caps, [("dark", 10), ("light", 46), ("high-contrast", 15), ("nord", 1), ("solarized-light", 46), ("classic-dark", 19), ("classic-light", 46), ("unicorn", 46), ("starry-night", 19), ("cherry-blossom", 46), ("dragon", 19), ("deep-space", 12), ("neon-city", 9), ("mountains", 46), ("forest", 10), ("ocean", 46)]);
    }

    /// An extreme accent of a palette file, and a heat that is no share at all, stay in range.
    #[test]
    fn heat_of_an_odd_palette_is_in_range() {
        for accent in [Color32::BLACK, Color32::WHITE, Color32::TRANSPARENT, rgb(0xFF00FF), rgba_unmultiplied(255, 255, 0, 3)] {
            for base in [DARK, LIGHT, Palette { text: DARK.body, ..DARK }] {
                let pal = Palette { accent, ..base };
                for heat in [f32::NAN, f32::NEG_INFINITY, -1.0, 0.0, 0.5, 1.0, 7.0, f32::INFINITY] {
                    assert!(pal.heat_wash(heat).a() <= 46);
                    let fill = pal.heat_fill(heat, pal.raise(0.025), pal.raise(0.2), pal.text_faint);
                    let _ = pal.heat_text(pal.accent, &[fill]);
                }
                assert_eq!(pal.heat_wash(f32::NAN), pal.heat_wash(0.0));
                assert_eq!(pal.heat_wash(7.0), pal.heat_wash(1.0));
            }
        }
    }

    /// A palette that says it is light and has a dark background keeps its status colours: no
    /// darker shade would read better.
    #[test]
    fn status_is_not_darkened_on_a_dark_background() {
        let odd = Palette { dark: false, ..DARK };
        assert_eq!(status(&odd).danger, darken_for(&odd, RED));
    }
}

/// Rules 137 to 139 on generated input.
#[cfg(test)]
mod props {
    use super::*;
    use proptest::prelude::*;

    fn color() -> impl Strategy<Value = Color32> {
        any::<[u8; 3]>().prop_map(|[r, g, b]| Color32::from_rgb(r, g, b))
    }

    proptest! {
        #![proptest_config(crate::metrics::props::config(512))]

        /// Rule 138 for any palette: on one opaque colour the text picked always has the contrast
        /// asked for (black or white has 4.5:1 on anything), and a colour that has it is kept.
        #[test]
        fn picked_text_reads(preferred in color(), text in color(), body in color(), behind in color(), least in 1.0f32..=MIN_CONTRAST) {
            let pal = Palette { text, body, backdrop: None, ..DARK };
            let picked = pal.readable(preferred, behind, least);
            prop_assert!(contrast(picked, behind) >= least, "{picked:?}");
            if contrast(preferred, behind) >= least {
                prop_assert_eq!(picked, preferred);
            }
        }

        /// Rule 137 for every built-in palette and every heat: the table's text keeps its colour
        /// and its contrast, a dimmed row's faint text too, with and without the nested wash and
        /// the marks.
        #[test]
        fn heat_cells_of_built_in_palettes_read(which in 0usize..crate::palette::built_in().len(), heat in 0.0f32..=1.0, row in 0usize..10) {
            let p = &crate::palette::built_in()[which];
            let (nested, mark) = super::tests::heat_rows(&p.palette)[row];
            let short = super::tests::heat_short(&p.palette, heat, nested, mark);
            prop_assert!(short.is_none(), "{}: {}", p.id, short.unwrap_or_default());
        }

        /// Rule 137 for any palette: the capped wash never takes the table's text below 4.5:1,
        /// or below what it has on the bare row, and no heat gives an alpha above the cap.
        #[test]
        fn any_palette_heat_stays_readable(accent in color(), text in color(), body in color(), hover in color(), heat in any::<f32>()) {
            let pal = Palette { accent, text, text_dim: text, body, hover, backdrop: None, ..DARK };
            let row = pal.table_row();
            let wash = pal.heat_wash(heat);
            prop_assert!(wash.a() <= pal.heat_cap() && pal.heat_cap() <= 46);
            let had = contrast(pal.text, row);
            let has = contrast(pal.text, over(pal.heat_wash(1.0), row));
            prop_assert!(has >= had.min(MIN_CONTRAST), "{has} after {had}");
        }

        /// Rule 139: a darkened colour is never lighter than it was, and reads where any shade of
        /// it can.
        #[test]
        fn any_palette_graph_marker_is_seen(text in color(), card in color(), body in color(), dark in any::<bool>()) {
            let pal = Palette { text, card, body, dark, ..DARK };
            prop_assert!(contrast(pal.graph_marker(), pal.graph_bg()) >= MUTED_CONTRAST);
        }

        #[test]
        fn any_palette_knob_is_seen(text in color(), body in color(), track in color()) {
            let pal = Palette { text, body, ..DARK };
            prop_assert!(contrast(pal.toggle_knob(track), track) >= MUTED_CONTRAST);
        }

        /// One background: some shade always reads on it.
        #[test]
        fn any_palette_record_digits_read(led_bg in color(), led_dim in color()) {
            let pal = Palette { led_bg, led_dim, ..DARK };
            prop_assert!(contrast(pal.record_digits(), pal.lcd().bg) >= MIN_CONTRAST);
        }

        #[test]
        fn darkening_reads_or_leaves_alone(c in color(), a in color(), b in color()) {
            let out = darken_to_read(c, &[a, b]);
            prop_assert!(out.r() <= c.r() && out.g() <= c.g() && out.b() <= c.b());
            let reads = |x: Color32| contrast(x, a) >= MIN_CONTRAST && contrast(x, b) >= MIN_CONTRAST;
            prop_assert!(reads(out) || (out == c && !reads(Color32::BLACK)));
        }
    }
}
