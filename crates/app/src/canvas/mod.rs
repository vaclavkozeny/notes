//! Editor of drawings.

mod mouse;
mod paint;
#[cfg(test)]
mod tests;
mod toolbar;

use std::collections::HashSet;

use drawing::format::FormatError;
use drawing::geometry::{Form, Point, Rect, point};
use drawing::scene::{Change, Content, End, Layer, Scene, Snapshot, Style};
use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, Font,
    Pixels, Render, TextRun, Window, WindowTextSystem, div, prelude::*, px,
};

use crate::editor::{Editor, Fonts, Look};
use crate::keymap::*;
use crate::theme::{self, color};

const MIN_ZOOM: f64 = 0.1;
const MAX_ZOOM: f64 = 8.;

pub enum CanvasEvent {
    Changed,
    Message(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Select,
    Shape(Form),
    Line,
    Arrow,
    Text,
}

/// Part of the selection frame that is dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Handle {
    /// -1 is left, 0 is not moved, 1 is right.
    x: i8,
    y: i8,
}

/// Part of a line that is dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Knob {
    End(End),
    /// Inner point by its order among all points.
    Point(usize),
    /// Between this point and the next one, dragging makes a new point.
    Middle(usize),
}

pub(super) enum Drag {
    Pan {
        last: gpui::Point<Pixels>,
    },
    /// Selecting everything inside of a rectangle.
    Frame {
        from: Point,
        to: Point,
        /// Selected before, with Shift.
        kept: HashSet<String>,
    },
    Move {
        from: Point,
        start: Snapshot,
        /// Corner that lands on the grid.
        corner: Point,
        has_moved: bool,
    },
    Resize {
        handle: Handle,
        start: Snapshot,
        rect: Rect,
    },
    Knob {
        id: String,
        knob: Knob,
        start: Snapshot,
        has_moved: bool,
    },
    /// A new element is stretched.
    Create {
        from: Point,
        to: Point,
    },
}

struct TextEdit {
    id: Option<String>,
    container: Option<String>,
    at: Point,
    input: Entity<Editor>,
}

pub struct Canvas {
    scene: Scene,
    focus: FocusHandle,
    fonts: Fonts,
    tool: Tool,
    style: Style,
    selected: HashSet<String>,
    /// Point of the drawing in the top left corner.
    origin: Point,
    zoom: f64,
    /// The view was not moved yet, so it shows the whole drawing.
    is_fitted: bool,
    drag: Option<Drag>,
    /// Shape an arrow would be attached to.
    target: Option<String>,
    text: Option<TextEdit>,
    has_grid: bool,
    is_space_down: bool,
    bounds: Bounds<Pixels>,
    /// Shown now, to repaint only when it changes.
    last_cursor: Option<gpui::CursorStyle>,
}

impl EventEmitter<CanvasEvent> for Canvas {}

impl Focusable for Canvas {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.text {
            Some(edit) => edit.input.focus_handle(cx),
            None => self.focus.clone(),
        }
    }
}

/// Fonts of Excalidraw with letters of the same width are for code.
fn font(fonts: &Fonts, family: i64) -> Font {
    gpui::font(if drawing::figure::is_code(family) {
        fonts.code.clone()
    } else {
        fonts.text.clone()
    })
}

fn text_run(font: Font, len: usize, color: gpui::Hsla) -> TextRun {
    TextRun {
        len,
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// Measures lines of text for the drawing.
fn measure(fonts: &Fonts, cx: &App) -> impl Fn(&str, f64) -> f64 + use<> {
    let font = font(fonts, 0);
    let system = WindowTextSystem::new(cx.text_system().clone());
    move |line, size| {
        // Measured bigger, so that rounding does not matter.
        let run = text_run(font.clone(), line.len(), gpui::black());
        let layout = system.layout_line(line, px(100.), &[run], None);
        f32::from(layout.width) as f64 * size / 100.
    }
}

impl Canvas {
    pub fn set_fonts(&mut self, fonts: Fonts, cx: &mut Context<Self>) {
        self.fonts = fonts;
        cx.notify();
    }

    pub fn new(scene: Scene, fonts: Fonts, cx: &mut Context<Self>) -> Self {
        Self {
            scene,
            focus: cx.focus_handle(),
            fonts,
            tool: Tool::Select,
            style: Style::default(),
            selected: HashSet::new(),
            origin: Point::default(),
            zoom: 1.,
            is_fitted: true,
            drag: None,
            target: None,
            text: None,
            has_grid: false,
            is_space_down: false,
            bounds: Bounds::default(),
            last_cursor: None,
        }
    }

    pub fn revision(&self) -> u64 {
        self.scene.revision()
    }

    pub fn content(&self) -> Content {
        self.scene.content()
    }

    pub fn reload(&mut self, raw: &str, cx: &mut Context<Self>) -> Result<(), FormatError> {
        self.drag = None;
        self.text = None;
        self.scene.reload(raw)?;
        self.prune();
        cx.notify();
        Ok(())
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(CanvasEvent::Changed);
        cx.notify();
    }

    /// Runs a change as one step of undo.
    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Self)) {
        self.is_fitted = false;
        self.scene.begin();
        change(self);
        self.scene.commit();
        self.changed(cx);
    }

    /// Forgets selected elements that do not exist any more.
    fn prune(&mut self) {
        let scene = &self.scene;
        self.selected.retain(|id| scene.get(id).is_some());
    }

    // Coordinates.

    fn to_scene(&self, position: gpui::Point<Pixels>) -> Point {
        let local = position - self.bounds.origin;
        let place = point(f32::from(local.x) as f64, f32::from(local.y) as f64);
        self.origin + place * (1. / self.zoom)
    }

    fn to_screen(&self, p: Point) -> gpui::Point<Pixels> {
        let local = (p - self.origin) * self.zoom;
        self.bounds.origin + gpui::point(px(local.x as f32), px(local.y as f32))
    }

    fn zoom_at(&mut self, position: gpui::Point<Pixels>, by: f64, cx: &mut Context<Self>) {
        let fixed = self.to_scene(position);
        self.is_fitted = false;
        self.zoom = (self.zoom * by).clamp(MIN_ZOOM, MAX_ZOOM);
        self.origin = self.origin + fixed - self.to_scene(position);
        cx.notify();
    }

    fn fit(&mut self) {
        let size = self.bounds.size;
        let (w, h) = (f32::from(size.width) as f64, f32::from(size.height) as f64);
        let Some(rect) = self.scene.bounds() else {
            self.zoom = 1.;
            self.origin = point(-w / 2., -h / 2.);
            return;
        };
        let margin = 40.;
        let fits = ((w - margin) / rect.w.max(1.)).min((h - margin) / rect.h.max(1.));
        self.zoom = fits.clamp(MIN_ZOOM, 1.5);
        self.origin = rect.center() - point(w, h) * (0.5 / self.zoom);
    }

    fn center(&self) -> Point {
        self.to_scene(self.bounds.center())
    }

    fn on_grid(&self, p: Point) -> Point {
        if !self.has_grid {
            return p;
        }
        let grid = self.scene.grid();
        point((p.x / grid).round() * grid, (p.y / grid).round() * grid)
    }

    // Commands.

    fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.tool = tool;
        if tool != Tool::Select {
            self.selected.clear();
        }
        cx.notify();
    }

    /// Changes the selected elements and what will be drawn next.
    fn set_style(&mut self, change: Change, cx: &mut Context<Self>) {
        match &change {
            Change::Stroke(value) => self.style.stroke.clone_from(value),
            Change::Fill(value) => self.style.fill.clone_from(value),
            Change::Width(value) => self.style.width = *value,
            Change::Dash(value) => self.style.dash.clone_from(value),
            Change::FontSize(value) => self.style.font_size = *value,
            Change::Round(value) => self.style.is_round = *value,
            Change::EndHead(_) | Change::StartHead(_) => {}
        }
        if self.selected.is_empty() {
            return cx.notify();
        }
        let measure = measure(&self.fonts, cx);
        self.change(cx, |this| {
            this.scene.style(&this.selected, &change, &measure)
        });
    }

    fn reorder(&mut self, layer: Layer, cx: &mut Context<Self>) {
        self.change(cx, |this| this.scene.reorder(&this.selected, layer));
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        self.change(cx, |this| this.scene.delete(&this.selected));
        self.prune();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            let text = self.scene.copy(&self.selected);
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return cx.emit(CanvasEvent::Message(
                "Do kresby jde vložit text nebo zkopírované prvky.",
            ));
        };
        let at = self.to_scene(window.mouse_position());
        let is_over = self.bounds.contains(&window.mouse_position());
        let at = self.on_grid(if is_over { at } else { self.center() });
        let measure = measure(&self.fonts, cx);
        self.change(cx, |this| {
            if let Some(pasted) = this.scene.paste(&text, Some(at)) {
                this.selected = this.scene.expand(&pasted);
                return;
            }
            let id = this
                .scene
                .write_text(None, None, at, text.trim_end(), &this.style, &measure);
            this.selected = id.into_iter().collect();
        });
    }

    fn duplicate(&mut self, cx: &mut Context<Self>) {
        let copied = self.scene.copy(&self.selected);
        self.change(cx, |this| {
            if let Some(pasted) = this.scene.paste(&copied, None) {
                this.selected = this.scene.expand(&pasted);
            }
        });
    }

    fn nudge(&mut self, x: f64, y: f64, cx: &mut Context<Self>) {
        let step = if self.has_grid { self.scene.grid() } else { 1. };
        self.change(cx, |this| {
            this.scene.move_by(&this.selected, point(x, y) * step)
        });
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        self.drag = None;
        let done = if back {
            self.scene.undo()
        } else {
            self.scene.redo()
        };
        if done {
            self.prune();
            self.changed(cx);
        }
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.is_some() {
            self.finish_text(window, cx);
        } else if self.drag.is_some() {
            self.cancel_drag();
        } else if self.tool != Tool::Select {
            self.tool = Tool::Select;
        } else if !self.selected.is_empty() {
            self.selected.clear();
        } else {
            cx.propagate();
        }
        cx.notify();
    }

    // Text.

    fn edit_text(
        &mut self,
        id: Option<String>,
        container: Option<String>,
        at: Point,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_text(window, cx);
        let element = id.as_deref().and_then(|id| self.scene.get(id));
        let text = element.and_then(|element| element.text.as_ref());
        let source = text.map(|text| text.source.clone()).unwrap_or_default();
        let size = text.map_or(self.style.font_size, |text| text.size);
        let fonts = Fonts {
            size: ((size * self.zoom) as f32).clamp(11., 48.),
            look: Look {
                text: Some(theme::INK),
                ..Look::default()
            },
            ..self.fonts.clone()
        };
        let input = cx.new(|cx| {
            let mut input = Editor::plain(source, fonts, cx);
            input.select_all(true, cx);
            input
        });
        input.focus_handle(cx).focus(window, cx);
        self.selected.clear();
        self.tool = Tool::Select;
        self.text = Some(TextEdit {
            id,
            container,
            at,
            input,
        });
        cx.notify();
    }

    /// Puts the text being written into the drawing and lets it be written on.
    pub fn store_text(&mut self, cx: &mut Context<Self>) {
        let Some(mut edit) = self.text.take() else {
            return;
        };
        let text = edit.input.read(cx).text().trim_end().to_owned();
        let old = edit.id.as_deref().and_then(|id| self.scene.get(id));
        let old = old.and_then(|element| Some(element.text.as_ref()?.source.clone()));
        if old.unwrap_or_default() != text {
            let measure = measure(&self.fonts, cx);
            self.change(cx, |this| {
                edit.id = this.scene.write_text(
                    edit.id.as_deref(),
                    edit.container.as_deref(),
                    edit.at,
                    &text,
                    &this.style,
                    &measure,
                );
            });
        }
        self.text = Some(edit);
    }

    fn finish_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.store_text(cx);
        if self.text.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// Place of the open text field: around the text or its shape.
    fn text_place(&self, edit: &TextEdit) -> Bounds<Pixels> {
        let element = edit.id.as_deref().and_then(|id| self.scene.get(id));
        let container = edit.container.as_deref().and_then(|id| self.scene.get(id));
        let rect = match (container, element) {
            (Some(line), _) if line.is_linear() => {
                let middle = line.label_point();
                Rect {
                    x: middle.x - 80.,
                    y: middle.y - 15.,
                    w: 160.,
                    h: 30.,
                }
            }
            (Some(shape), _) => shape.rect,
            (None, Some(text)) => text.rect,
            (None, None) => Rect {
                x: edit.at.x,
                y: edit.at.y,
                ..Rect::default()
            },
        };
        let from = self.to_screen(rect.origin());
        let to = self.to_screen(rect.origin() + point(rect.w, rect.h));
        let width = (to.x - from.x).max(px(180.));
        let height = (to.y - from.y).max(px(44.));
        // Stays inside of the window.
        let area = self.bounds;
        let left = from.x.min(area.right() - width).max(area.left());
        let top = from.y.min(area.bottom() - height).max(area.top());
        Bounds::new(gpui::point(left, top), gpui::size(width, height))
    }
}

impl Render for Canvas {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = self.text.as_ref().map(|edit| {
            let place = self.text_place(edit);
            let local = place.origin - self.bounds.origin;
            div()
                .key_context("CanvasText")
                .absolute()
                .left(local.x)
                .top(local.y)
                .w(place.size.width)
                .h(place.size.height)
                .p_1()
                .rounded_md()
                .border_1()
                .border_color(color(theme::PAPER_ACCENT))
                .bg(color(theme::PAPER))
                .occlude()
                .child(edit.input.clone())
        });
        // Letters are tools, but not while writing.
        let context = if self.text.is_some() {
            "CanvasForm"
        } else {
            "Canvas"
        };
        div()
            .key_context(context)
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.cancel(window, cx)))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| {
                this.copy(cx);
                this.delete(cx);
            }))
            .on_action(cx.listener(|this, _: &Paste, window, cx| this.paste(window, cx)))
            .on_action(cx.listener(|this, _: &Delete, _, cx| this.delete(cx)))
            .on_action(cx.listener(|this, _: &Duplicate, _, cx| this.duplicate(cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                let editable = this.scene.elements().filter(|e| e.is_editable());
                let ids: HashSet<_> = editable.map(|element| element.id.clone()).collect();
                this.selected = this.scene.expand(&ids);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Left, _, cx| this.nudge(-1., 0., cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.nudge(1., 0., cx)))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.nudge(0., -1., cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.nudge(0., 1., cx)))
            .on_action(cx.listener(|this, _: &ToFront, _, cx| this.reorder(Layer::Front, cx)))
            .on_action(cx.listener(|this, _: &ToBack, _, cx| this.reorder(Layer::Back, cx)))
            .on_action(cx.listener(|this, _: &Forward, _, cx| this.reorder(Layer::Forward, cx)))
            .on_action(cx.listener(|this, _: &Backward, _, cx| this.reorder(Layer::Backward, cx)))
            .on_action(cx.listener(|this, _: &ToolSelect, _, cx| this.set_tool(Tool::Select, cx)))
            .on_action(cx.listener(|this, _: &ToolRectangle, _, cx| {
                this.set_tool(Tool::Shape(Form::Rectangle), cx)
            }))
            .on_action(cx.listener(|this, _: &ToolDiamond, _, cx| {
                this.set_tool(Tool::Shape(Form::Diamond), cx)
            }))
            .on_action(cx.listener(|this, _: &ToolEllipse, _, cx| {
                this.set_tool(Tool::Shape(Form::Ellipse), cx)
            }))
            .on_action(cx.listener(|this, _: &ToolLine, _, cx| this.set_tool(Tool::Line, cx)))
            .on_action(cx.listener(|this, _: &ToolArrow, _, cx| this.set_tool(Tool::Arrow, cx)))
            .on_action(cx.listener(|this, _: &ToolText, _, cx| this.set_tool(Tool::Text, cx)))
            .on_action(cx.listener(|this, _: &ToggleGrid, _, cx| {
                this.has_grid = !this.has_grid;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomFit, _, cx| {
                this.is_fitted = true;
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_at(this.bounds.center(), 1.25, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_at(this.bounds.center(), 0.8, cx)),
            )
            .child(self.render_toolbar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .bg(color(theme::PAPER))
                    // Inside of the rounded border of the note.
                    .rounded_b(px(theme::CORNER - 1.))
                    .child(self.render_area(cx))
                    .children(text),
            )
    }
}
