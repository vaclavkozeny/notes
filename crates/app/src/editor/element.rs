//! Draws the visible part of an editor and forwards mouse and text input.

use std::ops::Range;

use gpui::{
    App, Bounds, ContentMask, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, SharedString, Style, TextAlign, TextRun,
    Window, fill, font, point, px, relative, size,
};

use super::Editor;
use super::layout::Content;
use crate::{theme, timing};

const SCROLLBAR: Pixels = px(8.);

pub struct EditorElement(pub Entity<Editor>);

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let editor = self.0.read(cx);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = if editor.multiline {
            relative(1.).into()
        } else {
            px((editor.fonts.size * 1.55).round()).into()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        self.0
            .update(cx, |editor, _| editor.prepare(bounds, window));
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.paint_backgrounds(bounds, window, cx);
            self.paint_text(bounds, window, cx);
            if focus.is_focused(window) && window.is_window_active() {
                self.paint_cursor(bounds, window, cx);
            }
            self.paint_scrollbar(bounds, window, cx);
        });
        self.listen(hitbox, window);
        if let Some(time) = self.0.update(cx, |editor, _| editor.input_time.take()) {
            timing::report("input to painted", time);
        }
    }
}

impl EditorElement {
    fn paint_backgrounds(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let editor = self.0.read(cx);
        for range in &editor.matches {
            paint_range(editor, range, theme::search_match(), bounds, window);
        }
        if !editor.selection.is_empty() {
            let range = editor.selection.range();
            paint_range(editor, &range, theme::selection(), bounds, window);
        }
    }

    fn paint_text(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let editor = self.0.read(cx);
        if editor.text().is_empty() && !editor.placeholder.is_empty() {
            let text = editor.placeholder.clone();
            let (family, size) = (editor.fonts.text.clone(), px(editor.fonts.size));
            return paint_placeholder(text, family, size, bounds, window, cx);
        }
        let origin = bounds.origin - point(editor.scroll_x, px(0.));
        let lines: Vec<_> = editor
            .visible
            .iter()
            .map(|line| (line.y, line.layout.clone()))
            .collect();
        for (y, layout) in lines {
            for (ix, row) in layout.rows.iter().enumerate() {
                let baseline = origin.y + y + layout.row_height * ix as f32 + layout.baseline;
                for fragment in &row.fragments {
                    let Content::Text(text) = &fragment.content else {
                        continue;
                    };
                    let position = point(origin.x + fragment.x, baseline - text.ascent);
                    let height = text.ascent + text.descent;
                    // Fails only when a glyph cannot be rasterized.
                    let _ = text.paint(position, height, TextAlign::Left, None, window, cx);
                }
            }
        }
    }

    fn paint_cursor(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let editor = self.0.read(cx);
        let head = editor.selection.head;
        let line = editor.buffer.line_of(head);
        let Some(line) = editor.visible.iter().find(|visible| visible.line == line) else {
            return;
        };
        let layout = &line.layout;
        let row = layout.row_of(head - line.start);
        let x = layout.rows[row].x_for_offset(head - line.start) - editor.scroll_x;
        let y = line.y + layout.row_height * row as f32;
        window.paint_quad(fill(
            Bounds::new(bounds.origin + point(x, y), size(px(2.), layout.row_height)),
            theme::color(theme::GOLD),
        ));
    }

    fn paint_scrollbar(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let editor = self.0.read(cx);
        let total = editor.buffer.line_count();
        if !editor.multiline || editor.visible.len() >= total {
            return;
        }
        let height = bounds.size.height;
        let thumb = (height * (editor.visible.len() as f32 / total as f32)).max(px(24.));
        let top = (height - thumb) * (editor.scroll.line as f32 / (total - 1) as f32);
        window.paint_quad(fill(
            Bounds::new(
                point(bounds.right() - SCROLLBAR, bounds.top() + top),
                size(SCROLLBAR - px(2.), thumb),
            ),
            theme::color(theme::HIGHLIGHT),
        ));
    }

    fn listen(&self, hitbox: &Hitbox, window: &mut Window) {
        let editor = self.0.clone();
        let hovered = hitbox.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            let wanted = matches!(event.button, MouseButton::Left | MouseButton::Middle);
            if phase != DispatchPhase::Bubble || !wanted || !hovered.is_hovered(window) {
                return;
            }
            editor.update(cx, |editor, cx| {
                let on_scrollbar = editor.multiline
                    && editor.visible.len() < editor.buffer.line_count()
                    && event.position.x >= hovered.bounds.right() - SCROLLBAR;
                if on_scrollbar {
                    editor.dragging_scrollbar = true;
                    editor.drag_scrollbar(event.position.y, cx);
                } else {
                    editor.mouse_down(event, window, cx);
                }
            });
            cx.stop_propagation();
        });
        let editor = self.0.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && event.pressed_button == Some(MouseButton::Left) {
                editor.update(cx, |editor, cx| {
                    if editor.dragging_scrollbar {
                        editor.drag_scrollbar(event.position.y, cx);
                    } else {
                        editor.mouse_drag(event, cx);
                    }
                });
            }
        });
        let editor = self.0.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                editor.update(cx, |editor, cx| {
                    editor.dragging_scrollbar = false;
                    editor.mouse_up(cx);
                });
            }
        });
    }
}

fn paint_range(
    editor: &Editor,
    range: &Range<usize>,
    color: Hsla,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    for line in &editor.visible {
        let layout = &line.layout;
        for (ix, row) in layout.rows.iter().enumerate() {
            let start = line.start + row.source.start;
            let end = line.start + row.source.end;
            let last = ix + 1 == layout.rows.len();
            if range.end <= start || range.start > end || (range.start == end && !last) {
                continue;
            }
            let from = row.x_for_offset(range.start.max(start) - line.start);
            let mut to = row.x_for_offset(range.end.min(end) - line.start);
            if last && range.end > end {
                // Show that the line break is selected too.
                to += px(6.);
            }
            let origin = bounds.origin
                + point(
                    from - editor.scroll_x,
                    line.y + layout.row_height * ix as f32,
                );
            window.paint_quad(fill(
                Bounds::new(origin, size(to - from, layout.row_height)),
                color,
            ));
        }
    }
}

fn paint_placeholder(
    text: SharedString,
    family: SharedString,
    font_size: Pixels,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let run = TextRun {
        len: text.len(),
        font: font(family),
        color: theme::color(theme::MUTED),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text, font_size, &[run], None);
    let _ = line.paint(
        bounds.origin,
        bounds.size.height,
        TextAlign::Left,
        None,
        window,
        cx,
    );
}
