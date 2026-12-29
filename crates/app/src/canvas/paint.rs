//! Painting of the drawing.

use std::sync::Arc;

use drawing::element::{Element, Rgba};
use drawing::figure::{self, Stroke};
use drawing::geometry::{Point, Rect, point};
use gpui::{
    App, Bounds, Context, CursorStyle, Hitbox, HitboxBehavior, Hsla, IntoElement, MouseButton,
    PathBuilder, Pixels, SharedString, Styled, Window, canvas, div, fill, prelude::*, px,
};

use super::{Canvas, Drag, Knob, Tool, font, text_run};
use crate::editor::Fonts;
use crate::theme::{self, color};

/// Letters smaller than this are not readable anyway.
const SMALLEST_TEXT: f64 = 3.;

/// Everything painting needs, taken out of the entity.
struct Picture {
    elements: Vec<Arc<Element>>,
    origin: Point,
    zoom: f64,
    fonts: Fonts,
    /// Text that is being edited is hidden.
    hidden: Option<String>,
    /// Shape or line under the mouse while drawing.
    preview: Option<Element>,
    target: Option<Arc<Element>>,
    frame: Option<(Rect, bool)>,
    /// Frames of the selected elements.
    selected: Vec<Vec<Point>>,
    /// Points of the selected line.
    points: Vec<Point>,
    /// Places where it can be bent.
    middles: Vec<Point>,
    marquee: Option<Rect>,
    grid: Option<f64>,
}

pub(super) fn to_color(c: Rgba) -> Hsla {
    gpui::rgba(u32::from_be_bytes(c)).into()
}

impl Picture {
    fn place(&self, area: Bounds<Pixels>, p: Point) -> gpui::Point<Pixels> {
        let local = (p - self.origin) * self.zoom;
        area.origin + gpui::point(px(local.x as f32), px(local.y as f32))
    }

    fn rect(&self, area: Bounds<Pixels>, rect: Rect) -> Bounds<Pixels> {
        let [a, _, b, _] = rect.corners();
        Bounds::from_corners(self.place(area, a), self.place(area, b))
    }

    fn line(
        &self,
        area: Bounds<Pixels>,
        points: &[Point],
        closed: bool,
        mut path: PathBuilder,
        color: Hsla,
        window: &mut Window,
    ) {
        let points: Vec<_> = points.iter().map(|p| self.place(area, *p)).collect();
        path.add_polygon(&points, closed);
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }

    fn stroke(&self, area: Bounds<Pixels>, stroke: &Stroke, window: &mut Window) {
        if stroke.points.len() < 2 {
            return;
        }
        if let Some(fill) = stroke.fill {
            let path = PathBuilder::fill();
            self.line(area, &stroke.points, true, path, to_color(fill), window);
        }
        let Some(line_color) = stroke.color else {
            return;
        };
        let scaled = |length: f64| px((length * self.zoom) as f32);
        let mut path = PathBuilder::stroke(scaled(stroke.width).max(px(0.75)));
        if let Some(dashes) = figure::dashes(stroke.dash, stroke.width) {
            path = path.dash_array(&dashes.map(scaled));
        }
        let line_color = to_color(line_color);
        self.line(
            area,
            &stroke.points,
            stroke.is_closed,
            path,
            line_color,
            window,
        );
    }

    fn text(&self, area: Bounds<Pixels>, element: &Element, window: &mut Window, cx: &mut App) {
        let Some(text) = &element.text else { return };
        let size = text.size * self.zoom;
        if size < SMALLEST_TEXT || self.hidden.as_ref() == Some(&element.id) {
            return;
        }
        let bounds = self.rect(area, element.rect);
        let line_height = px((size * text.line_height) as f32);
        let mut color = to_color(element.stroke.unwrap_or([30, 30, 30, 255]));
        color.a *= element.opacity as f32;
        for (ix, line) in text.shown.lines().enumerate() {
            let line = SharedString::from(line.to_owned());
            let run = text_run(font(&self.fonts, text.family), line.len(), color);
            let system = window.text_system().clone();
            let line = system.shape_line(line, px(size as f32), &[run], None);
            let x = match text.align.as_str() {
                "center" => bounds.center().x - line.width() / 2.,
                "right" => bounds.right() - line.width(),
                _ => bounds.left(),
            };
            let origin = gpui::point(x, bounds.top() + line_height * ix as f32);
            let align = gpui::TextAlign::Left;
            let _ = line.paint(origin, line_height, align, None, window, cx);
        }
    }

    fn element(&self, area: Bounds<Pixels>, element: &Element, window: &mut Window, cx: &mut App) {
        for stroke in figure::strokes(element) {
            self.stroke(area, &stroke, window);
        }
        self.text(area, element, window, cx);
    }

    fn dots(&self, area: Bounds<Pixels>, step: f64, window: &mut Window) {
        // Fewer dots from far away.
        let mut step = step;
        while step * self.zoom < 14. {
            step *= 2.;
        }
        let size = |length: Pixels| f32::from(length) as f64 / self.zoom;
        let (w, h) = (size(area.size.width), size(area.size.height));
        let mut y = (self.origin.y / step).ceil() * step;
        while y < self.origin.y + h {
            let mut x = (self.origin.x / step).ceil() * step;
            while x < self.origin.x + w {
                let place = self.place(area, point(x, y));
                let dot = Bounds::centered_at(place, gpui::size(px(1.5), px(1.5)));
                window.paint_quad(fill(dot, color(theme::PAPER_DOTS)));
                x += step;
            }
            y += step;
        }
    }

    fn paint(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if let Some(step) = self.grid {
            self.dots(area, step, window);
        }
        let accent = color(theme::PAPER_ACCENT);
        for element in &self.elements {
            let around = self.rect(area, element.bounds().grown(30.));
            if around.intersects(&area) {
                self.element(area, element, window, cx);
            }
        }
        if let Some(target) = &self.target {
            for mut stroke in figure::strokes(target) {
                stroke.fill = None;
                let path = PathBuilder::stroke(px(6.));
                let glow = theme::with_alpha(theme::PAPER_ACCENT, 0.35);
                self.line(area, &stroke.points, true, path, glow, window);
            }
        }
        if let Some(preview) = &self.preview {
            self.element(area, preview, window, cx);
        }
        for outline in &self.selected {
            let thin = PathBuilder::stroke(px(1.));
            self.line(
                area,
                outline,
                true,
                thin,
                theme::with_alpha(theme::PAPER_ACCENT, 0.7),
                window,
            );
        }
        let knob = |p: Point, window: &mut Window| {
            let square = Bounds::centered_at(self.place(area, p), gpui::size(px(9.), px(9.)));
            window.paint_quad(fill(square, accent).corner_radii(px(2.)));
            let inner = square.inset(px(1.5));
            window.paint_quad(fill(inner, color(theme::PAPER)).corner_radii(px(1.)));
        };
        if let Some((rect, true)) = self.frame {
            let rect = rect.grown(4. / self.zoom);
            for handle in super::Handle::ALL {
                knob(handle.place(rect), window);
            }
        }
        for middle in &self.middles {
            let place = self.place(area, *middle);
            let circle = Bounds::centered_at(place, gpui::size(px(8.), px(8.)));
            window.paint_quad(fill(circle, color(theme::PAPER)).corner_radii(px(4.)));
            let light = theme::with_alpha(theme::PAPER_ACCENT, 0.55);
            window.paint_quad(fill(circle, light).corner_radii(px(4.)));
        }
        for p in &self.points {
            knob(*p, window);
        }
        if let Some(marquee) = self.marquee {
            let bounds = self.rect(area, marquee);
            window.paint_quad(fill(bounds, theme::with_alpha(theme::PAPER_ACCENT, 0.12)));
        }
    }
}

impl Canvas {
    fn picture(&self) -> Picture {
        let elements = self.scene.views();
        let by_id = |id: &String| elements.iter().find(|element| element.id == *id).cloned();
        let (mut preview, mut marquee) = (None, None);
        match &self.drag {
            Some(Drag::Create { from, to }) => preview = self.preview(*from, *to),
            Some(Drag::Frame { from, to, .. }) => marquee = Some(Rect::spanning(*from, *to)),
            _ => {}
        }
        let is_line = self.single_line().is_some();
        let selected = self.selected.iter().filter_map(by_id).filter(|_| !is_line);
        let selected = selected.map(|element| {
            let center = element.rect.center();
            let corners = element.rect.corners();
            corners.map(|p| p.rotated(center, element.angle)).to_vec()
        });
        let (mut points, mut middles) = (Vec::new(), Vec::new());
        for (knob, place) in self.knobs() {
            match knob {
                Knob::Middle(_) => middles.push(place),
                _ => points.push(place),
            }
        }
        Picture {
            origin: self.origin,
            zoom: self.zoom,
            fonts: self.fonts.clone(),
            hidden: self.text.as_ref().and_then(|edit| edit.id.clone()),
            preview,
            target: self.target.as_ref().and_then(by_id),
            frame: self.frame(),
            selected: selected.collect(),
            points,
            middles,
            marquee,
            grid: self.has_grid.then(|| self.scene.grid()),
            elements,
        }
    }

    /// The element that is being stretched, not in the scene yet.
    fn preview(&self, from: Point, to: Point) -> Option<Element> {
        let mut scene = drawing::scene::Scene::parse(&drawing::format::empty_file()).ok()?;
        let id = match self.tool {
            Tool::Shape(form) => scene.add_shape(form, Rect::spanning(from, to), &self.style),
            Tool::Line | Tool::Arrow => {
                scene.add_line(self.tool == Tool::Arrow, from, to, &self.style)
            }
            _ => return None,
        };
        scene.get(&id).cloned()
    }

    pub(super) fn render_area(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let view = this.clone();
        let paint =
            move |area: Bounds<Pixels>, hitbox: Hitbox, window: &mut Window, cx: &mut App| {
                let (picture, cursor) = {
                    let canvas = view.read(cx);
                    (canvas.picture(), canvas.cursor(window.mouse_position()))
                };
                window.set_cursor_style(cursor, &hitbox);
                picture.paint(area, window, cx);
            };
        let prepaint = move |area: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            this.update(cx, |canvas, cx| {
                let is_new = canvas.bounds != area;
                // The drawing does not jump when something appears around it.
                let moved = area.origin - canvas.bounds.origin;
                let moved = point(f32::from(moved.x) as f64, f32::from(moved.y) as f64);
                canvas.origin = canvas.origin + moved * (1. / canvas.zoom);
                canvas.bounds = area;
                if canvas.is_fitted {
                    canvas.fit();
                }
                // The open text field is placed by the bounds.
                if is_new && canvas.text.is_some() {
                    cx.notify();
                }
            });
            window.insert_hitbox(area, HitboxBehavior::Normal)
        };
        div()
            .id("drawing")
            .size_full()
            .cursor(CursorStyle::Arrow)
            .on_any_mouse_down(cx.listener(Self::mouse_down))
            .on_mouse_move(
                cx.listener(|canvas, event: &gpui::MouseMoveEvent, window, cx| {
                    if canvas.drag.is_some() {
                        canvas.mouse_move(event, window, cx);
                    } else {
                        // The shape of the cursor depends on what is under it.
                        let cursor = canvas.cursor(event.position);
                        if canvas.last_cursor.replace(cursor) != Some(cursor) {
                            cx.notify();
                        }
                    }
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::wheel))
            .child(canvas(prepaint, paint).size_full())
    }
}
