//! Tools and properties above the drawing.

use drawing::element::parse_color;
use drawing::geometry::Form;
use drawing::scene::{Change, Layer};
use gpui::{
    AnyElement, ClickEvent, Context, Div, SharedString, Stateful, Window, div, prelude::*, px,
};

use super::paint::to_color;
use super::{Canvas, Tool};
use crate::assets::icon;
use crate::theme::{self, color};

/// The same palettes as in Excalidraw.
const STROKES: [&str; 5] = ["#1e1e1e", "#e03131", "#2f9e44", "#1971c2", "#f08c00"];
const FILLS: [&str; 5] = ["transparent", "#ffc9c9", "#b2f2bb", "#a5d8ff", "#ffec99"];
const WIDTHS: [(f64, &str); 3] = [(1., "tenká"), (2., "střední"), (4., "silná")];
const DASHES: [(&str, &str); 3] = [
    ("solid", "plná"),
    ("dashed", "čárkovaná"),
    ("dotted", "tečkovaná"),
];
const SIZES: [(f64, &str); 4] = [(16., "S"), (20., "M"), (28., "L"), (36., "XL")];

fn button(id: impl Into<SharedString>, is_active: bool) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex_none()
        .min_w(px(23.))
        .h(px(26.))
        .px(px(3.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(color(theme::SUBTLE))
        .map(|div| {
            if is_active {
                div.bg(color(theme::HIGHLIGHT))
            } else {
                div.hover(|style| style.bg(color(theme::OVERLAY)))
            }
        })
}

fn separator() -> Div {
    div()
        .w(px(1.))
        .h(px(18.))
        .mx(px(2.))
        .bg(color(theme::OVERLAY))
}

impl Canvas {
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tools = [
            ("mouse-pointer-2", Tool::Select),
            ("square", Tool::Shape(Form::Rectangle)),
            ("diamond", Tool::Shape(Form::Diamond)),
            ("circle", Tool::Shape(Form::Ellipse)),
            ("move-up-right", Tool::Arrow),
            ("minus", Tool::Line),
            ("type", Tool::Text),
        ];
        let mut items: Vec<AnyElement> = Vec::new();
        for (name, tool) in tools {
            let is_active = self.tool == tool;
            let tint = if is_active {
                theme::TEXT
            } else {
                theme::SUBTLE
            };
            items.push(
                button(name, is_active)
                    .child(icon(name, 15., color(tint)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.finish_text(window, cx);
                        this.set_tool(tool, cx);
                    }))
                    .into_any_element(),
            );
        }
        items.push(separator().into_any_element());

        // Properties of the selection, or of what will be drawn.
        let selected = self.selected.iter().filter_map(|id| self.scene.get(id));
        let first = selected.clone().min_by(|a, b| a.id.cmp(&b.id));
        let stroke = first.map_or(parse_color(&self.style.stroke), |e| e.stroke);
        let fill = first.map_or(parse_color(&self.style.fill), |e| e.fill);
        let width = first.map_or(self.style.width, |e| e.stroke_width);
        let text = first.and_then(|e| match &e.text {
            Some(text) => Some(text.size),
            None => Some(self.scene.text_of(&e.id)?.text.as_ref()?.size),
        });
        let size = text.unwrap_or(self.style.font_size);
        let dash = first.map_or(self.style.dash.as_str(), |e| match e.dash {
            drawing::element::Dash::Solid => "solid",
            drawing::element::Dash::Dashed => "dashed",
            drawing::element::Dash::Dotted => "dotted",
        });
        let apply = |button: Stateful<Div>, change: Change, cx: &mut Context<Self>| {
            button
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, _: &mut Window, cx| {
                        this.set_style(change.clone(), cx)
                    }),
                )
                .into_any_element()
        };
        for value in STROKES {
            let parsed = parse_color(value);
            let dot = div()
                .size(px(14.))
                .rounded_full()
                // Dark ink would not be visible on the toolbar.
                .border_1()
                .border_color(color(theme::SUBTLE))
                .bg(parsed.map_or(color(theme::MUTED), to_color));
            let button = button(format!("stroke-{value}"), parsed == stroke).child(dot);
            items.push(apply(button, Change::Stroke(value.into()), cx));
        }
        items.push(separator().into_any_element());
        for value in FILLS {
            let parsed = parse_color(value);
            let square = div().size(px(14.)).rounded_sm().map(|div| match parsed {
                Some(fill) => div.bg(to_color(fill)),
                None => div.child(icon("x", 14., color(theme::MUTED))),
            });
            let button = button(format!("fill-{value}"), parsed == fill).child(square);
            items.push(apply(button, Change::Fill(value.into()), cx));
        }
        items.push(separator().into_any_element());
        for (value, name) in WIDTHS {
            let line = div()
                .w(px(16.))
                .h(px(value as f32 + 0.5))
                .bg(color(theme::SUBTLE));
            let button = button(name, width == value).child(line);
            items.push(apply(button, Change::Width(value), cx));
        }
        for (value, name) in DASHES {
            let count = match value {
                "solid" => 1,
                "dashed" => 3,
                _ => 5,
            };
            let part = 18. / (count as f32 * 2. - 1.);
            let line =
                div().w(px(18.)).flex().justify_between().children(
                    (0..count).map(|_| div().w(px(part)).h(px(2.)).bg(color(theme::SUBTLE))),
                );
            let button = button(name, dash == value).child(line);
            items.push(apply(button, Change::Dash(value.into()), cx));
        }
        let is_round = first.map_or(self.style.is_round, |e| e.is_round && !e.elbowed);
        let tint = if is_round { theme::TEXT } else { theme::SUBTLE };
        let round = button("round", is_round).child(icon("spline", 15., color(tint)));
        items.push(apply(round, Change::Round(!is_round), cx));
        items.push(separator().into_any_element());
        for (value, name) in SIZES {
            let button = button(name, size == value).child(name);
            items.push(apply(button, Change::FontSize(value), cx));
        }
        items.push(separator().into_any_element());
        // Always there, so that the drawing does not jump with a selection.
        let tint = color(if self.selected.is_empty() {
            theme::HIGHLIGHT
        } else {
            theme::SUBTLE
        });
        for (name, layer) in [
            ("arrow-up-to-line", Layer::Front),
            ("arrow-down-to-line", Layer::Back),
        ] {
            items.push(
                button(name, false)
                    .child(icon(name, 15., tint))
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.reorder(layer, cx)),
                    )
                    .into_any_element(),
            );
        }
        items.push(
            button("delete", false)
                .child(icon("trash-2", 15., tint))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.delete(cx)))
                .into_any_element(),
        );
        items.push(separator().into_any_element());
        items.push(
            button("grid", self.has_grid)
                .child(icon("grid-3x3", 15., color(theme::SUBTLE)))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.has_grid = !this.has_grid;
                    cx.notify();
                }))
                .into_any_element(),
        );
        items.push(
            button("fit", false)
                .child(format!("{:.0} %", self.zoom * 100.))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.is_fitted = true;
                    cx.notify();
                }))
                .into_any_element(),
        );
        div()
            .flex_none()
            .px_2()
            .py_1()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(1.))
            .border_b_1()
            .border_color(color(theme::OVERLAY))
            .children(items)
    }
}
