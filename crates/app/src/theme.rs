//! Rosé Pine (main variant). The only place with colors.

use gpui::{Hsla, rgb, rgba};
use markdown::blocks::CalloutKind;
use markdown::preview::{Style, Token};

use crate::code::CodeColor;

pub const BASE: u32 = 0x191724;
pub const SURFACE: u32 = 0x1f1d2e;
pub const OVERLAY: u32 = 0x26233a;
pub const MUTED: u32 = 0x6e6a86;
pub const SUBTLE: u32 = 0x908caa;
pub const TEXT: u32 = 0xe0def4;
pub const LOVE: u32 = 0xeb6f92;
pub const GOLD: u32 = 0xf6c177;
pub const ROSE: u32 = 0xebbcba;
pub const PINE: u32 = 0x31748f;
pub const FOAM: u32 = 0x9ccfd8;
pub const IRIS: u32 = 0xc4a7e7;
pub const HIGHLIGHT: u32 = 0x403d52;
/// Not in the palette, but callouts need more distinct colors.
pub const BLUE: u32 = 0x6fa8dc;
pub const GREEN: u32 = 0x95c89a;
pub const ORANGE: u32 = 0xeba06a;

/// Colors offered for folders; the names are stored in the vault.
pub const FOLDER_COLORS: [(&str, u32); 6] = [
    ("love", LOVE),
    ("gold", GOLD),
    ("rose", ROSE),
    ("pine", PINE),
    ("foam", FOAM),
    ("iris", IRIS),
];

/// Blue is not offered, it marks tasks without a category.
pub const BLUE_NAME: &str = "#6fa8dc";

pub fn folder_color(name: &str) -> Option<u32> {
    let found = FOLDER_COLORS.iter().find(|(known, _)| *known == name);
    found.map(|(_, value)| *value)
}

/// Radius of the area with a note, in pixels.
pub const CORNER: f32 = 12.;

/// Drawings are on white paper.
pub const PAPER: u32 = 0xffffff;
pub const INK: u32 = 0x1e1e1e;
pub const PAPER_DOTS: u32 = 0xd0cede;
/// Frames and handles on the paper.
pub const PAPER_ACCENT: u32 = 0x7c5cbf;

/// Color from the settings, or the one of the theme.
pub fn chosen(name: &str, default: u32) -> u32 {
    named_color(name).unwrap_or(default)
}

/// Name of a folder color or `#rrggbb`.
pub fn named_color(name: &str) -> Option<u32> {
    let hex = || {
        let digits = name.strip_prefix('#').filter(|digits| digits.len() == 6)?;
        u32::from_str_radix(digits, 16).ok()
    };
    folder_color(name).or_else(hex)
}

pub fn color(value: u32) -> Hsla {
    rgb(value).into()
}

pub fn selection() -> Hsla {
    rgba(0x524f67b0).into()
}

pub fn search_match() -> Hsla {
    rgba(0xf6c17755).into()
}

pub fn syntax(style: &Style) -> Hsla {
    color(match style.token {
        Token::Marker => MUTED,
        Token::Code => ROSE,
        Token::Math => GOLD,
        Token::Link => IRIS,
        Token::Url => PINE,
        Token::Tag => FOAM,
        Token::Quote | Token::Frontmatter | Token::Html | Token::Table => SUBTLE,
        Token::Text if style.strike => MUTED,
        Token::Text => TEXT,
    })
}

/// Color and icon.
pub fn callout(kind: CalloutKind) -> (u32, &'static str) {
    match kind {
        CalloutKind::Note => (BLUE, "pencil"),
        CalloutKind::Abstract => (FOAM, "clipboard-list"),
        CalloutKind::Info => (BLUE, "info"),
        CalloutKind::Todo => (BLUE, "circle-check"),
        CalloutKind::Tip => (FOAM, "flame"),
        CalloutKind::Success => (GREEN, "check"),
        CalloutKind::Question => (ORANGE, "circle-question-mark"),
        CalloutKind::Warning => (ORANGE, "triangle-alert"),
        CalloutKind::Failure => (LOVE, "x"),
        CalloutKind::Danger => (LOVE, "zap"),
        CalloutKind::Bug => (LOVE, "bug"),
        CalloutKind::Example => (IRIS, "list"),
        CalloutKind::Quote => (SUBTLE, "quote"),
    }
}

pub fn code(kind: CodeColor) -> Hsla {
    color(match kind {
        CodeColor::Comment => MUTED,
        CodeColor::String => GOLD,
        CodeColor::Number => ROSE,
        CodeColor::Keyword => BLUE,
        CodeColor::Function => FOAM,
        CodeColor::Type => IRIS,
        CodeColor::Variable => SUBTLE,
    })
}

pub fn with_alpha(value: u32, alpha: f32) -> Hsla {
    color(value).opacity(alpha)
}
