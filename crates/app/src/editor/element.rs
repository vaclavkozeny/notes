//! Draws the visible part of an editor and forwards mouse and text input.

use std::ops::Range;

use gpui::{
    App, BorderStyle, Bounds, ContentMask, CursorStyle, DispatchPhase, Element, ElementId,
    ElementInputHandler, Entity, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, SharedString,
    Style, TextAlign, TextRun, TransformationMatrix, Window, fill, font, point, px, quad, relative,
    size,
};

use super::Editor;
use super::layout::{Content, Grid, LINE_HEIGHT, LineLayout};
use super::view::{BoxKind, Hit};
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
            px((editor.fonts.size * LINE_HEIGHT).round()).into()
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
        self.0.update(cx, |editor, cx| {
            editor.prepare(bounds, window);
            editor.start_background_work(cx);
        });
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
            self.paint_boxes(bounds, window, cx);
            self.paint_backgrounds(bounds, window, cx);
            self.paint_text(bounds, window, cx);
            if focus.is_focused(window) && window.is_window_active() {
                self.paint_cursor(bounds, window, cx);
            }
            self.paint_scrollbar(bounds, window, cx);
        });
        let media = self.0.read(cx).media.clone();
        media.end_frame(window);
        if let Some(
            Hit::Checkbox(_)
            | Hit::Fold(..)
            | Hit::Link {
                revealed: false, ..
            },
        ) = self.0.read(cx).hit(window.mouse_position())
        {
            window.set_cursor_style(CursorStyle::PointingHand, hitbox);
        }
        self.listen(hitbox, window);
        if let Some(time) = self.0.update(cx, |editor, _| editor.input_time.take()) {
            timing::report("input to painted", time);
        }
    }
}

impl EditorElement {
    fn paint_boxes(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        for block in self.0.read(cx).boxes() {
            let origin = bounds.origin + point(block.left, block.top);
            let area = size(block.right - block.left, block.bottom - block.top);
            let bar = Bounds::new(origin, size(px(3.), area.height));
            match block.kind {
                BoxKind::Quote => {
                    window.paint_quad(fill(bar, theme::color(theme::HIGHLIGHT)));
                }
                BoxKind::Callout(kind) => {
                    let color = theme::callout(kind).0;
                    let background = theme::with_alpha(color, 0.10);
                    let area = Bounds::new(origin, area);
                    window.paint_quad(fill(area, background).corner_radii(px(6.)));
                }
                BoxKind::Code => {
                    let mut background = theme::color(theme::SURFACE);
                    if let Some(chosen) = self.0.read(cx).fonts.look.background {
                        // Visible on any background.
                        background = theme::color(chosen);
                        let step = if background.l > 0.5 { -0.04 } else { 0.04 };
                        background.l += step;
                    }
                    let area = Bounds::new(origin, area);
                    window.paint_quad(fill(area, background).corner_radii(px(6.)));
                }
            }
        }
    }

    fn paint_backgrounds(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let editor = self.0.read(cx);
        for range in editor.matches.iter().chain(&editor.found) {
            paint_range(editor, range, theme::search_match(), bounds, window);
        }
        if !editor.selection.is_empty() {
            let range = editor.selection.range();
            let color = match editor.fonts.look.text {
                // Dark text on a light background.
                Some(_) => theme::with_alpha(theme::IRIS, 0.5),
                None => theme::selection(),
            };
            paint_range(editor, &range, color, bounds, window);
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
        let media = editor.media.clone();
        let right = bounds.right() - super::RIGHT_MARGIN;
        for (y, layout) in lines {
            let top = origin.y + y;
            if let Some(grid) = &layout.grid {
                paint_grid(grid, point(origin.x, top), window);
            }
            for row in layout.parts().flatten() {
                let baseline = top + row.top + row.baseline;
                for fragment in &row.fragments {
                    let x = origin.x + fragment.x;
                    if let Some(background) = fragment.background {
                        let text_top = baseline - layout.text_baseline + px(3.);
                        let area = size(fragment.width, layout.text_height - px(6.));
                        window.paint_quad(fill(Bounds::new(point(x, text_top), area), background));
                    }
                    match &fragment.content {
                        Content::Text(text) | Content::Label(text) => {
                            let position = point(x, baseline - text.ascent);
                            let height = text.ascent + text.descent;
                            // Fails only when a glyph cannot be rasterized.
                            let _ = text.paint(position, height, TextAlign::Left, None, window, cx);
                        }
                        Content::Tab => {}
                        Content::Bullet => {
                            let side = snap(point(layout.text_height * 0.22, px(0.)), window).x;
                            // In the middle of small letters.
                            let middle = baseline - layout.text_height * 0.18;
                            let place = snap(point(x, middle - side / 2.), window);
                            let circle = Bounds::new(place, size(side, side));
                            let color = theme::color(theme::SUBTLE);
                            window.paint_quad(fill(circle, color).corner_radii(side / 2.));
                        }
                        Content::Rule => {
                            let middle = top + row.top + row.height / 2.;
                            let line = Bounds::new(point(x, middle), size(fragment.width, px(1.)));
                            window.paint_quad(fill(line, theme::color(theme::HIGHLIGHT)));
                        }
                        Content::Checkbox(done) => {
                            let side = (layout.text_height * 0.62).round();
                            let middle = baseline - layout.text_baseline + layout.text_height / 2.;
                            let place = snap(point(x, middle - side / 2.), window);
                            paint_checkbox(Bounds::new(place, size(side, side)), *done, window, cx);
                        }
                        Content::Image { image, height } => {
                            // The bottom of a picture lies on the baseline.
                            let place = point(x, baseline - fragment.ascent());
                            let place = snap(place, window);
                            let area = Bounds::new(place, size(fragment.width, *height));
                            media.painted(image);
                            let _ = window.paint_image(
                                area,
                                area,
                                Default::default(),
                                image.clone(),
                                0,
                                false,
                            );
                        }
                    }
                }
            }
            if let Some(below) = &layout.below {
                let place = snap(point(origin.x + below.x, top + below.top), window);
                let area = Bounds::new(place, size(below.width, below.height));
                media.painted(&below.image);
                let image = below.image.clone();
                let _ = window.paint_image(area, area, Default::default(), image, 0, false);
            }
            paint_title(&layout, point(origin.x, top), right, window, cx);
        }
    }

    fn paint_cursor(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let editor = self.0.read(cx);
        let head = editor.selection.head;
        let line = editor.buffer.line_of(head);
        if !editor.visible.iter().any(|visible| visible.line == line) {
            return;
        }
        if let Some(cursor) = editor.cursor_bounds(head) {
            let area = Bounds::new(bounds.origin + cursor.origin, cursor.size);
            window.paint_quad(fill(area, theme::color(theme::GOLD)));
        }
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
        let hovered = hitbox.clone();
        let was_link = self.0.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && event.pressed_button.is_none() {
                // The pointer changes only when something is painted.
                was_link.update(cx, |editor, cx| {
                    let over = hovered.is_hovered(window) && editor.hit(event.position).is_some();
                    if std::mem::replace(&mut editor.hovering, over) != over {
                        cx.notify();
                    }
                });
            }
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

fn paint_grid(grid: &Grid, origin: gpui::Point<Pixels>, window: &mut Window) {
    let (Some(left), Some(right)) = (grid.edges.first(), grid.edges.last()) else {
        return;
    };
    let line = theme::color(theme::HIGHLIGHT);
    let place = |x: Pixels, y: Pixels, window: &Window| snap(origin + point(x, y), window);
    let start = place(*left, grid.top, window);
    let end = place(*right, grid.bottom, window);
    if grid.is_header {
        let area = Bounds::from_corners(start, end);
        window.paint_quad(fill(area, theme::with_alpha(theme::HIGHLIGHT, 0.35)));
        let area = size(end.x - start.x, px(1.));
        window.paint_quad(fill(Bounds::new(start, area), line));
    }
    let bottom = point(start.x, end.y - px(1.));
    let area = size(end.x - start.x + px(1.), px(1.));
    window.paint_quad(fill(Bounds::new(bottom, area), line));
    for edge in &grid.edges {
        let top = place(*edge, grid.top, window);
        let area = size(px(1.), end.y - start.y);
        window.paint_quad(fill(Bounds::new(top, area), line));
    }
}

/// Moves to a whole device pixel, so that bitmaps stay sharp.
fn snap(place: gpui::Point<Pixels>, window: &Window) -> gpui::Point<Pixels> {
    let scale = window.scale_factor();
    let snap = |value: Pixels| px((f32::from(value) * scale).round() / scale);
    point(snap(place.x), snap(place.y))
}

fn paint_icon(
    name: &'static str,
    area: Bounds<Pixels>,
    color: Hsla,
    window: &mut Window,
    cx: &App,
) {
    let unit = TransformationMatrix::unit();
    let _ = window.paint_svg(area, name.into(), None, unit, color, cx);
}

fn paint_checkbox(area: Bounds<Pixels>, done: bool, window: &mut Window, cx: &App) {
    let (background, border) = if done {
        (theme::color(theme::IRIS), theme::IRIS)
    } else {
        (gpui::transparent_black(), theme::MUTED)
    };
    window.paint_quad(quad(
        area,
        px(4.),
        background,
        px(1.5),
        theme::color(border),
        BorderStyle::Solid,
    ));
    if done {
        paint_icon("check", area, theme::color(theme::BASE), window, cx);
    }
}

/// Icon of a callout and the arrow for folding.
fn paint_title(
    layout: &LineLayout,
    origin: gpui::Point<Pixels>,
    right: Pixels,
    window: &mut Window,
    cx: &App,
) {
    let (Some(title), Some(row)) = (&layout.title, layout.rows.first()) else {
        return;
    };
    let (color, icon) = theme::callout(title.kind);
    let side = px(16.);
    let middle = origin.y + row.top + row.baseline - layout.text_baseline + layout.text_height / 2.;
    let left = origin.x + row.left() - px(24.);
    let area = |x| Bounds::new(point(x, middle - side / 2.), size(side, side));
    paint_icon(icon, area(left), theme::color(color), window, cx);
    if let Some(folded) = title.folded {
        let arrow = if folded {
            "chevron-right"
        } else {
            "chevron-down"
        };
        paint_icon(
            arrow,
            area(right - px(28.)),
            theme::color(color),
            window,
            cx,
        );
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
        let rows = layout.parts().flat_map(|rows| {
            let count = rows.len();
            let rows = rows.iter().enumerate();
            rows.map(move |(ix, row)| (row, ix + 1 == count))
        });
        for (row, last) in rows {
            let start = line.start + row.source.start;
            let end = line.start + row.source.end;
            if range.end <= start || range.start > end || (range.start == end && !last) {
                continue;
            }
            if row.height == px(0.) {
                continue;
            }
            let from = row.x_for_offset(range.start.max(start) - line.start);
            let mut to = row.x_for_offset(range.end.min(end) - line.start);
            if last && range.end > end && layout.grid.is_none() {
                // Show that the line break is selected too.
                to += px(6.);
            }
            let origin = bounds.origin + point(from - editor.scroll_x, line.y + row.top);
            window.paint_quad(fill(
                Bounds::new(origin, size(to - from, row.height)),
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
