//! Drawing, moving and stretching with the mouse.

use std::collections::HashSet;

use drawing::element::Kind;
use drawing::geometry::{Point, Rect, point, segment_distance};
use drawing::scene::{End, Scene};
use gpui::{
    Context, CursorStyle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    ScrollEvent, Window, px,
};

use super::{Canvas, CanvasEvent, Drag, Handle, Knob, Tool, measure};

/// Reach of the mouse in pixels of the screen.
const TOLERANCE: f64 = 6.;
/// Shorter drags are only shaky clicks.
const SHORTEST: f64 = 4.;
const SMALLEST: f64 = 8.;
/// Shorter parts of a line have no place for a knob between the points.
const BENDABLE: f64 = 36.;

/// Angle steps while Shift is held.
fn straight(from: Point, to: Point) -> Point {
    let step = std::f64::consts::PI / 12.;
    let d = to - from;
    let angle = (d.y.atan2(d.x) / step).round() * step;
    from + point(angle.cos(), angle.sin()) * d.length()
}

/// The nearest place with a right angle or straight above or beside one of the
/// neighbors, while Shift is held.
fn aligned(to: Point, neighbors: [Point; 2]) -> Point {
    let nearest = |value: f64, [a, b]: [f64; 2]| {
        if (a - value).abs() <= (b - value).abs() {
            a
        } else {
            b
        }
    };
    let x = nearest(to.x, neighbors.map(|p| p.x));
    let y = nearest(to.y, neighbors.map(|p| p.y));
    let corner = point(x, y);
    // Between two points in one row there is no corner.
    if neighbors.iter().any(|p| p.distance(corner) < 1.) {
        return if (to.x - x).abs() < (to.y - y).abs() {
            point(x, to.y)
        } else {
            point(to.x, y)
        };
    }
    corner
}

/// The same sides while Shift is held.
fn square(from: Point, to: Point) -> Point {
    let d = to - from;
    let side = d.x.abs().max(d.y.abs());
    from + point(side.copysign(d.x), side.copysign(d.y))
}

impl Handle {
    pub(super) const ALL: [Self; 8] = [
        Self { x: -1, y: -1 },
        Self { x: 0, y: -1 },
        Self { x: 1, y: -1 },
        Self { x: 1, y: 0 },
        Self { x: 1, y: 1 },
        Self { x: 0, y: 1 },
        Self { x: -1, y: 1 },
        Self { x: -1, y: 0 },
    ];

    pub(super) fn place(self, rect: Rect) -> Point {
        let side = |start: f64, length: f64, side: i8| start + length * (side + 1) as f64 / 2.;
        point(side(rect.x, rect.w, self.x), side(rect.y, rect.h, self.y))
    }

    fn cursor(self) -> CursorStyle {
        match (self.x, self.y) {
            (0, _) => CursorStyle::ResizeUpDown,
            (_, 0) => CursorStyle::ResizeLeftRight,
            (x, y) if x == y => CursorStyle::ResizeUpLeftDownRight,
            _ => CursorStyle::ResizeUpRightDownLeft,
        }
    }

    /// The frame with this handle moved, never turned inside out.
    fn stretched(self, rect: Rect, to: Point, keep_ratio: bool) -> Rect {
        let side = |start: f64, length: f64, side: i8, to: f64| match side {
            -1 => {
                let start_new = to.min(start + length - SMALLEST);
                (start_new, start + length - start_new)
            }
            1 => (start, (to - start).max(SMALLEST)),
            _ => (start, length),
        };
        let (mut x, mut w) = side(rect.x, rect.w, self.x, to.x);
        let (mut y, mut h) = side(rect.y, rect.h, self.y, to.y);
        if keep_ratio && self.x != 0 && self.y != 0 && rect.w > 0. && rect.h > 0. {
            let ratio = (w / rect.w).max(h / rect.h);
            (w, h) = (rect.w * ratio, rect.h * ratio);
            if self.x < 0 {
                x = rect.x + rect.w - w;
            }
            if self.y < 0 {
                y = rect.y + rect.h - h;
            }
        }
        Rect { x, y, w, h }
    }
}

impl Canvas {
    /// The only selected line, whose ends can be dragged.
    pub(super) fn single_line(&self) -> Option<&drawing::element::Element> {
        let mut ids = self.selected.iter();
        let (Some(id), None) = (ids.next(), ids.next()) else {
            return None;
        };
        self.scene.get(id).filter(|element| element.is_linear())
    }

    /// Frame with handles. Turned elements cannot be stretched here.
    pub(super) fn frame(&self) -> Option<(Rect, bool)> {
        if self.single_line().is_some() {
            return None;
        }
        let rect = self.scene.bounds_of(&self.selected)?;
        let selected = self.selected.iter().filter_map(|id| self.scene.get(id));
        let is_straight = selected.clone().all(|element| element.angle == 0.);
        Some((rect, is_straight))
    }

    fn handle_at(&self, at: Point) -> Option<Handle> {
        let (rect, true) = self.frame()? else {
            return None;
        };
        let rect = rect.grown(4. / self.zoom);
        let reach = (TOLERANCE + 2.) / self.zoom;
        Handle::ALL
            .into_iter()
            .find(|handle| handle.place(rect).distance(at) <= reach)
    }

    /// What can be dragged on the selected line, the most important first.
    pub(super) fn knobs(&self) -> Vec<(Knob, Point)> {
        let Some(line) = self.single_line().filter(|line| line.is_editable()) else {
            return Vec::new();
        };
        let path = line.path();
        let (inner, middles) = line.bends();
        let mut knobs = vec![
            (Knob::End(End::End), path[path.len() - 1]),
            (Knob::End(End::Start), path[0]),
        ];
        let mut ends = vec![path[0]];
        ends.extend(&inner);
        ends.push(path[path.len() - 1]);
        knobs.extend((1..).zip(inner).map(|(ix, p)| (Knob::Point(ix), p)));
        let middles = middles.into_iter().enumerate();
        let middles =
            middles.filter(|(ix, _)| ends[*ix].distance(ends[ix + 1]) * self.zoom >= BENDABLE);
        knobs.extend(middles.map(|(ix, p)| (Knob::Middle(ix), p)));
        knobs
    }

    fn knob_at(&self, at: Point) -> Option<(String, Knob)> {
        let reach = (TOLERANCE + 3.) / self.zoom;
        let mut knobs = self.knobs().into_iter();
        let (knob, _) = knobs.find(|(_, place)| place.distance(at) <= reach)?;
        Some((self.single_line()?.id.clone(), knob))
    }

    /// Points before and after the dragged one.
    fn neighbors(&self, id: &str, knob: Knob) -> Option<[Point; 2]> {
        let points = &self.scene.get(id)?.points;
        let (before, after) = match knob {
            Knob::End(_) => return None,
            Knob::Point(ix) => (ix.checked_sub(1)?, ix + 1),
            Knob::Middle(ix) => (ix, ix + 1),
        };
        Some([*points.get(before)?, *points.get(after)?])
    }

    /// A point dragged onto the line between its neighbors is not needed.
    fn straighten(&mut self, id: &str, knob: Knob) {
        let ix = match knob {
            Knob::End(_) => return,
            Knob::Point(ix) => ix,
            Knob::Middle(ix) => ix + 1,
        };
        let place = self.scene.get(id).and_then(|line| line.points.get(ix));
        if let Some(place) = place.copied()
            && let Some([a, b]) = self.neighbors(id, Knob::Point(ix))
            && segment_distance(place, a, b) * self.zoom < SHORTEST
        {
            self.scene.remove_point(id, ix);
        }
    }

    pub(super) fn cursor(&self, position: gpui::Point<Pixels>) -> CursorStyle {
        if matches!(self.drag, Some(Drag::Pan { .. })) {
            return CursorStyle::ClosedHand;
        }
        if self.is_space_down {
            return CursorStyle::OpenHand;
        }
        match self.tool {
            Tool::Text => return CursorStyle::IBeam,
            Tool::Select => {}
            _ => return CursorStyle::Crosshair,
        }
        if let Some(Drag::Resize { handle, .. }) = &self.drag {
            return handle.cursor();
        }
        let at = self.to_scene(position);
        if self.knob_at(at).is_some() {
            return CursorStyle::PointingHand;
        }
        if let Some(handle) = self.handle_at(at) {
            return handle.cursor();
        }
        let is_over = self.scene.hit(at, TOLERANCE / self.zoom).is_some();
        if is_over || self.is_in_frame(at) {
            CursorStyle::OpenHand
        } else {
            CursorStyle::Arrow
        }
    }

    /// Several selected elements can be moved by any place between them.
    fn is_in_frame(&self, at: Point) -> bool {
        self.frame().is_some_and(|(rect, _)| rect.contains(at))
    }

    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_text(window, cx);
        self.focus.focus(window, cx);
        // Otherwise the click would take the focus from a new text field.
        window.prevent_default();
        self.cancel_drag();
        // From now on the view stays where it is.
        self.is_fitted = false;
        if event.button == MouseButton::Middle || self.is_space_down {
            self.drag = Some(Drag::Pan {
                last: event.position,
            });
            return cx.notify();
        }
        if event.button != MouseButton::Left {
            return;
        }
        let at = self.to_scene(event.position);
        if event.click_count == 2 && self.tool == Tool::Select {
            return self.double_click(at, window, cx);
        }
        match self.tool {
            Tool::Text => {
                let container = self.scene.shape_at(at).map(|shape| shape.id.clone());
                self.open_text(container, at, window, cx);
            }
            Tool::Select => self.press(at, event.modifiers.shift),
            _ => {
                let from = self.on_grid(at);
                self.drag = Some(Drag::Create { from, to: from });
                self.scene.begin();
            }
        }
        cx.notify();
    }

    fn press(&mut self, at: Point, is_adding: bool) {
        if let Some((id, knob)) = self.knob_at(at) {
            self.scene.begin();
            let start = self.scene.snapshot();
            self.drag = Some(Drag::Knob {
                id,
                knob,
                start,
                has_moved: false,
            });
            return;
        }
        if let Some(handle) = self.handle_at(at)
            && let Some((rect, _)) = self.frame()
        {
            self.scene.begin();
            let start = self.scene.snapshot();
            self.drag = Some(Drag::Resize {
                handle,
                start,
                rect,
            });
            return;
        }
        let hit = self.scene.hit(at, TOLERANCE / self.zoom);
        let hit = hit.map(|element| self.scene.expand(&HashSet::from([element.id.clone()])));
        match hit {
            Some(ids) if is_adding => {
                if ids.is_subset(&self.selected) {
                    self.selected.retain(|id| !ids.contains(id));
                    return;
                }
                self.selected.extend(ids);
            }
            Some(ids) if !ids.is_subset(&self.selected) => self.selected = ids,
            Some(_) => {}
            None if !is_adding && self.is_in_frame(at) => {}
            None => {
                if !is_adding {
                    self.selected.clear();
                }
                self.drag = Some(Drag::Frame {
                    from: at,
                    to: at,
                    kept: self.selected.clone(),
                });
                return;
            }
        }
        let corner = self.scene.bounds_of(&self.selected).unwrap_or_default();
        self.scene.begin();
        self.drag = Some(Drag::Move {
            from: at,
            start: self.scene.snapshot(),
            corner: corner.origin(),
            has_moved: false,
        });
    }

    fn double_click(&mut self, at: Point, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, Knob::Point(ix))) = self.knob_at(at) {
            return self.change(cx, |this| this.scene.remove_point(&id, ix));
        }
        let hit = self.scene.hit(at, TOLERANCE / self.zoom).cloned();
        match hit {
            Some(element) if element.kind == Kind::Text => {
                let container = element.text.and_then(|text| text.container);
                self.edit_text(Some(element.id), container, at, window, cx);
            }
            Some(element) if element.kind == Kind::Arrow => {
                self.open_text(Some(element.id), at, window, cx)
            }
            _ => {
                let shape = self.scene.shape_at(at).map(|shape| shape.id.clone());
                self.open_text(shape, at, window, cx);
            }
        }
    }

    /// Text of a shape, or a new one.
    fn open_text(
        &mut self,
        container: Option<String>,
        at: Point,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = container.as_deref().and_then(|c| self.scene.text_of(c));
        let id = text.map(|text| text.id.clone());
        self.edit_text(id, container, self.on_grid(at), window, cx);
    }

    pub(super) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        if event.pressed_button.is_none() {
            // The button was released outside of the window.
            self.drag = Some(drag);
            return self.finish_drag(event.modifiers.control, cx);
        }
        let at = self.to_scene(event.position);
        let shift = event.modifiers.shift;
        let is_free = event.modifiers.control;
        match &mut drag {
            Drag::Pan { last } => {
                let d = event.position - *last;
                *last = event.position;
                self.pan(d);
            }
            Drag::Frame { from, to, kept } => {
                *to = at;
                let inside = self.scene.inside(Rect::spanning(*from, at));
                self.selected = self.scene.expand(&inside);
                self.selected.extend(kept.iter().cloned());
            }
            Drag::Move {
                from,
                start,
                corner,
                has_moved,
            } => {
                let mut by = at - *from;
                *has_moved |= by.length() * self.zoom >= SHORTEST;
                if *has_moved {
                    if shift {
                        by = only_longer(by);
                    }
                    if self.has_grid {
                        by = self.on_grid(*corner + by) - *corner;
                    }
                    self.scene.restore(start);
                    self.scene.move_by(&self.selected, by);
                }
            }
            Drag::Resize {
                handle,
                start,
                rect,
            } => {
                let to = handle.stretched(*rect, self.on_grid(at), shift);
                let measure = measure(&self.fonts, cx);
                self.scene.restore(start);
                self.scene.resize(&self.selected, *rect, to, &measure);
            }
            Drag::Knob {
                id,
                knob,
                start,
                has_moved,
            } => {
                self.scene.restore(start);
                let neighbors = self.neighbors(id, *knob);
                let place = self.on_grid(at);
                let place = match neighbors {
                    Some(neighbors) if shift => aligned(place, neighbors),
                    _ => place,
                };
                *has_moved = true;
                match *knob {
                    Knob::End(end) => {
                        let to = self.line_end(id, end, at, shift);
                        self.target = self.target_at(to, is_free);
                        self.scene.set_end(id, end, to, self.target.as_deref());
                    }
                    Knob::Point(ix) => self.scene.move_point(id, ix, place),
                    Knob::Middle(ix) => self.scene.insert_point(id, ix, place),
                }
            }
            Drag::Create { from, to } => {
                *to = self.created(*from, at, shift);
                self.target = self
                    .is_drawing_line()
                    .then(|| self.target_at(*to, is_free))
                    .flatten();
            }
        }
        self.drag = Some(drag);
        cx.notify();
    }

    fn is_drawing_line(&self) -> bool {
        matches!(self.tool, Tool::Line | Tool::Arrow)
    }

    /// Where a new element ends.
    fn created(&self, from: Point, at: Point, shift: bool) -> Point {
        let at = self.on_grid(at);
        match (shift, self.is_drawing_line()) {
            (false, _) => at,
            (true, true) => straight(from, at),
            (true, false) => square(from, at),
        }
    }

    fn line_end(&self, id: &str, end: End, at: Point, shift: bool) -> Point {
        let at = self.on_grid(at);
        let points = self.scene.get(id).map(|line| &line.points);
        let neighbor = points.and_then(|points| match end {
            End::Start => points.get(1),
            End::End => points.get(points.len().checked_sub(2)?),
        });
        match neighbor {
            Some(neighbor) if shift => straight(*neighbor, at),
            _ => at,
        }
    }

    fn target_at(&self, at: Point, is_free: bool) -> Option<String> {
        if is_free {
            return None;
        }
        self.scene
            .bind_target(at, self.zoom)
            .map(|shape| shape.id.clone())
    }

    pub(super) fn mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_drag(event.modifiers.control, cx);
    }

    fn finish_drag(&mut self, is_free: bool, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        self.target = None;
        match drag {
            Drag::Pan { .. } | Drag::Frame { .. } => {}
            Drag::Create { from, to } => {
                let is_long = from.distance(to) * self.zoom >= SHORTEST;
                if is_long {
                    let id = self.create(from, to, is_free);
                    self.selected = HashSet::from([id]);
                } else {
                    cx.emit(CanvasEvent::Message("Tvar nakreslíš tažením myši."));
                }
                self.tool = Tool::Select;
                self.scene.commit();
                if is_long {
                    self.changed(cx);
                }
            }
            Drag::Move { has_moved, .. } => {
                self.scene.commit();
                if has_moved {
                    self.changed(cx);
                }
            }
            Drag::Resize { .. } => {
                self.scene.commit();
                self.changed(cx);
            }
            Drag::Knob {
                id,
                knob,
                has_moved,
                ..
            } => {
                if has_moved {
                    self.straighten(&id, knob);
                }
                self.scene.commit();
                if has_moved {
                    self.changed(cx);
                }
            }
        }
        cx.notify();
    }

    fn create(&mut self, from: Point, to: Point, is_free: bool) -> String {
        if let Tool::Shape(form) = self.tool {
            return self
                .scene
                .add_shape(form, Rect::spanning(from, to), &self.style);
        }
        let is_arrow = self.tool == Tool::Arrow;
        let id = self.scene.add_line(is_arrow, from, to, &self.style);
        attach_ends(
            &mut self.scene,
            &id,
            [from, to],
            (!is_free).then_some(self.zoom),
        );
        id
    }

    /// Puts everything back as it was before the drag.
    pub(super) fn cancel_drag(&mut self) {
        self.target = None;
        match self.drag.take() {
            Some(
                Drag::Move { start, .. } | Drag::Resize { start, .. } | Drag::Knob { start, .. },
            ) => {
                self.scene.restore(&start);
                self.scene.commit();
            }
            Some(Drag::Create { .. }) => self.scene.commit(),
            Some(Drag::Frame { kept, .. }) => self.selected = kept,
            _ => {}
        }
    }

    fn pan(&mut self, by: gpui::Point<Pixels>) {
        self.is_fitted = false;
        let by = point(f32::from(by.x) as f64, f32::from(by.y) as f64);
        self.origin = self.origin - by * (1. / self.zoom);
    }

    pub(super) fn wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mut by = event.delta.pixel_delta(px(20.));
        if event.modifiers.control {
            let by = (f32::from(by.y) as f64 / 240.).exp();
            return self.zoom_at(event.position, by, cx);
        }
        if event.modifiers.shift && by.x == px(0.) {
            by = gpui::point(by.y, px(0.));
        }
        self.pan(by);
        cx.notify();
    }
}

fn only_longer(by: Point) -> Point {
    if by.x.abs() > by.y.abs() {
        point(by.x, 0.)
    } else {
        point(0., by.y)
    }
}

/// `zoom` of `None` leaves both ends free.
fn attach_ends(scene: &mut Scene, id: &str, points: [Point; 2], zoom: Option<f64>) {
    let Some(zoom) = zoom else { return };
    let targets = points.map(|p| scene.bind_target(p, zoom).map(|shape| shape.id.clone()));
    let [start, end] = targets;
    if start.is_some() && start == end {
        return;
    }
    if let Some(shape) = start {
        scene.set_end(id, End::Start, points[0], Some(&shape));
    }
    if let Some(shape) = end {
        scene.set_end(id, End::End, points[1], Some(&shape));
    }
}
