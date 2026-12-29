//! Rosé Pine (main variant). The only place with colors.

use gpui::{Hsla, rgb, rgba};
use markdown::highlight::{Style, Token};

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

/// Colors offered for folders; the names are stored in the vault.
pub const FOLDER_COLORS: [(&str, u32); 6] = [
    ("love", LOVE),
    ("gold", GOLD),
    ("rose", ROSE),
    ("pine", PINE),
    ("foam", FOAM),
    ("iris", IRIS),
];

pub fn folder_color(name: &str) -> Option<u32> {
    let found = FOLDER_COLORS.iter().find(|(known, _)| *known == name);
    found.map(|(_, value)| *value)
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
        Token::Quote | Token::Frontmatter | Token::Html => SUBTLE,
        Token::Text if style.strike => MUTED,
        Token::Text => TEXT,
    })
}
