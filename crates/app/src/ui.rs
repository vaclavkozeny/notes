//! Small shared pieces of the interface.

use gpui::{Div, FontWeight, SharedString, Stateful, div, prelude::*, px};

use crate::theme::{self, color};

pub fn button(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .bg(color(theme::OVERLAY))
        .hover(|style| style.bg(color(theme::HIGHLIGHT)))
        .cursor_pointer()
        .child(label.into())
}

/// The button that Enter activates.
pub fn primary_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .bg(color(theme::IRIS))
        .text_color(color(theme::BASE))
        .hover(|style| style.bg(color(theme::FOAM)))
        .cursor_pointer()
        .child(label.into())
}

pub fn dialog(title: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .max_w(px(520.))
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
        .rounded_lg()
        .border_1()
        .border_color(color(theme::HIGHLIGHT))
        .bg(color(theme::SURFACE))
        .occlude()
        .child(div().font_weight(FontWeight::BOLD).child(title.into()))
}

pub fn field() -> Div {
    div()
        .w_full()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(color(theme::HIGHLIGHT))
        .bg(color(theme::BASE))
}

/// Czech plural: 1 soubor, 2 soubory, 5 souborů.
pub fn plural(count: usize, one: &str, few: &str, many: &str) -> String {
    let word = match count {
        1 => one,
        2..=4 => few,
        _ => many,
    };
    format!("{count} {word}")
}
