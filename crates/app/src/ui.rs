//! Small shared pieces of the interface.

use gpui::{
    AnyView, App, Context, Div, FontWeight, Global, MouseButton, Render, SharedString, Stateful,
    Window, div, prelude::*, px,
};

use crate::assets::icon;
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
        .bg(color(theme::ACCENT))
        .text_color(color(theme::BASE))
        .hover(|style| style.bg(color(theme::FOAM)))
        .cursor_pointer()
        .child(label.into())
}

/// Font of explanations, which are drawn outside of the window's content.
pub struct TipFont(pub SharedString);

impl Global for TipFont {}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let font = cx.try_global::<TipFont>().map(|font| font.0.clone());
        div()
            .when_some(font, |div, font| div.font_family(font))
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(color(theme::HIGHLIGHT))
            .bg(color(theme::OVERLAY))
            .text_color(color(theme::TEXT))
            .text_size(px(12.))
            .child(self.0.clone())
    }
}

/// For `tooltip` of an element.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

/// Only a picture with an explanation. It does not take the keyboard.
pub fn icon_button(name: &'static str, label: impl Into<SharedString>, tint: u32) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(label.clone())
        .flex_none()
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(icon(name, 16., color(tint)))
        .tooltip(tip(label))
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

pub fn checkbox(id: &'static str, label: &'static str, is_checked: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .child(
            div()
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .border_1()
                .border_color(color(theme::MUTED))
                .when(is_checked, |div| {
                    div.bg(color(theme::ACCENT))
                        .child(icon("check", 12., color(theme::BASE)))
                }),
        )
        .child(label)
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
