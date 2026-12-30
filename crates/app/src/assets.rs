//! Fonts and Lucide icons compiled into the program.

use std::borrow::Cow;

use gpui::{App, AssetSource, Hsla, Result, SharedString, Styled, Svg, px, svg};

pub struct Assets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] =
            &[$(($name, include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*];
    };
}

icons![
    "folder",
    "folder-open",
    "file",
    "file-text",
    "pen-tool",
    "table",
    "image",
    "x",
    "search",
    "chevron-right",
    "chevron-down",
    "book",
    "graduation-cap",
    "code",
    "cpu",
    "calculator",
    "sigma",
    "flask-conical",
    "pencil",
    "star",
    "heart",
    "house",
    "briefcase",
    "calendar",
    "archive",
    "lightbulb",
    "headphones",
    "globe",
    "terminal",
    "database",
    "brain",
    "list-checks",
    "clipboard-list",
    "info",
    "circle-check",
    "flame",
    "check",
    "circle-question-mark",
    "triangle-alert",
    "zap",
    "bug",
    "list",
    "quote",
    "link",
    "plus",
    "chevron-up",
    "chevron-left",
    "calendar-days",
    "repeat",
    "flag",
    "circle",
    "tag",
    "trash-2",
    "mouse-pointer-2",
    "square",
    "diamond",
    "move-up-right",
    "minus",
    "pin",
    "panel-left",
    "git-branch",
    "text-align-start",
    "text-align-center",
    "text-align-end",
    "arrow-up",
    "arrow-down",
    "arrow-left",
    "arrow-right",
    "square-kanban",
    "square-check-big",
    "row-above",
    "row-below",
    "column-left",
    "column-right",
    "refresh-cw",
    "refresh-cw-off",
    "chevrons-up-down",
    "cloud-upload",
    "spline",
    "type",
    "arrow-up-to-line",
    "arrow-down-to-line",
    "grid-3x3",
    "settings",
];

/// Icons offered for files and folders.
pub const CHOICES: &[&str] = &[
    "book",
    "graduation-cap",
    "code",
    "cpu",
    "calculator",
    "sigma",
    "flask-conical",
    "pencil",
    "star",
    "heart",
    "house",
    "briefcase",
    "calendar",
    "archive",
    "lightbulb",
    "headphones",
    "globe",
    "terminal",
    "database",
    "brain",
    "list-checks",
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, data)| Cow::Borrowed(*data)))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| (*name).into()).collect())
    }
}

pub fn icon(name: &'static str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(name)
        .flex_none()
        .size(px(size))
        .text_color(color)
}

/// Fonts compiled into the program.
pub fn font_files() -> [&'static [u8]; 8] {
    macro_rules! font {
        ($name:literal) => {
            include_bytes!(concat!("../assets/fonts/", $name, ".ttf"))
        };
    }
    [
        font!("Inter-Regular"),
        font!("Inter-Bold"),
        font!("Inter-Italic"),
        font!("Inter-BoldItalic"),
        font!("JetBrainsMono-Regular"),
        font!("JetBrainsMono-Bold"),
        font!("JetBrainsMono-Italic"),
        font!("JetBrainsMono-BoldItalic"),
    ]
}

pub fn load_fonts(cx: &App) -> Result<()> {
    let fonts = font_files().map(Cow::Borrowed);
    cx.text_system().add_fonts(fonts.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_has_an_icon() {
        for choice in CHOICES {
            assert!(Assets.load(choice).unwrap().is_some(), "{choice}");
        }
    }
}
