//! Ends of arrows attached to shapes, by the rules of Excalidraw 0.18.
//!
//! `focus` says how far from the center of the shape the arrow points, `gap`
//! is the distance of its end from the outline. Both stay when a shape moves
//! and the ends are computed from them again.

use crate::geometry::{Form, Outline, Point, Rect, intersection, point};

#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub element: String,
    pub focus: f64,
    pub gap: f64,
}

fn corners(shape: &Outline) -> [Point; 4] {
    let Rect { x, y, w, h } = shape.rect;
    match shape.form {
        Form::Diamond => [
            point(x, y + h / 2.),
            point(x + w / 2., y),
            point(x + w, y + h / 2.),
            point(x + w / 2., y + h),
        ],
        _ => shape.rect.corners(),
    }
}

/// `determineFocusDistance`: side shift of the line from `from` to `end`.
pub fn focus(shape: &Outline, from: Point, end: Point) -> f64 {
    if from.distance(end) < 1e-4 {
        return 0.;
    }
    let Rect { x, y, w, h } = shape.rect;
    let center = shape.rect.center();
    let a = from.rotated(center, -shape.angle);
    let b = end.rotated(center, -shape.angle);
    let sign = -(b - a).cross(b - center).signum();
    let far = b + (b - a).unit() * (w * 2.).max(h * 2.);
    let (lines, half) = match shape.form {
        Form::Diamond => (
            [
                (point(x + w / 2., y - h), point(x + w / 2., y + h * 2.)),
                (point(x - w, y + h / 2.), point(x + w * 2., y + h / 2.)),
            ],
            [h / 2., w / 2.],
        ),
        _ => (
            [
                (point(x - w, y - h), point(x + w * 2., y + h * 2.)),
                (point(x + w * 2., y - h), point(x - w, y + h * 2.)),
            ],
            [w.hypot(h) / 2.; 2],
        ),
    };
    let mut found: Vec<Point> = lines
        .iter()
        .filter_map(|line| intersection((b, far), *line))
        .collect();
    found.sort_by(|p, q| p.distance(b).total_cmp(&q.distance(b)));
    let ratios = found.iter().zip(half);
    ratios
        .map(|(p, half)| sign * center.distance(*p) / half)
        .min_by(|p, q| p.abs().total_cmp(&q.abs()))
        .unwrap_or(0.)
}

/// `determineFocusPoint`: where an arrow coming from `from` points.
fn focus_point(shape: &Outline, focus: f64, from: Point) -> Point {
    let center = shape.rect.center();
    if focus == 0. {
        return center;
    }
    let c = corners(shape)
        .map(|corner| (center + (corner - center) * focus.abs()).rotated(center, shape.angle));
    let side = |ix: usize| (from - c[ix % 4]).cross(c[(ix + 1) % 4] - c[ix % 4]);
    let is_selected = |ix: usize| {
        let neighbor = if focus > 0. { ix + 1 } else { ix + 3 };
        side(ix) > 0. && side(neighbor) < 0.
    };
    let selected = (0..3).find(|ix| is_selected(*ix)).unwrap_or(3);
    c[if focus > 0. { selected + 1 } else { selected } % 4]
}

/// New end of an arrow that comes from `from`. An arrow that would miss the
/// shape is turned towards its center until it hits.
pub fn end_point(shape: &Outline, binding: &Binding, from: Point) -> Point {
    let mut turned = binding.clone();
    for _ in 0..40 {
        if let Some(end) = straight_end(shape, &turned, from) {
            return end;
        }
        turned.focus *= 0.9;
    }
    shape.rect.center()
}

fn straight_end(shape: &Outline, binding: &Binding, from: Point) -> Option<Point> {
    let target = focus_point(shape, binding.focus, from);
    if binding.gap == 0. {
        return Some(target);
    }
    let size = shape.rect.w.max(shape.rect.h) * 2.;
    let length = from.distance(target) + from.distance(shape.rect.center()) + size;
    let far = from + (target - from).unit() * length;
    match shape.crossings(from, far, binding.gap).as_slice() {
        [] => None,
        // The arrow starts inside of the shape.
        [_] => Some(target),
        [first, ..] => Some(*first),
    }
}

/// Attaches an arrow to a shape so that it keeps its direction.
pub fn attach(id: &str, shape: &Outline, from: Point, end: Point) -> Binding {
    let mut binding = Binding {
        element: id.into(),
        focus: focus(shape, from, end).clamp(-1., 1.),
        gap: 1.,
    };
    // Stored is the direction that really hits.
    for _ in 0..40 {
        if straight_end(shape, &binding, from).is_some() {
            return binding;
        }
        binding.focus *= 0.9;
    }
    binding.focus = 0.;
    binding
}

/// How far from a shape the end of an arrow gets attached.
pub fn reach(shape: &Outline, zoom: f64) -> f64 {
    let ratio = if shape.form == Form::Diamond {
        std::f64::consts::FRAC_1_SQRT_2
    } else {
        1.
    };
    let smaller = ratio * shape.rect.w.min(shape.rect.h);
    (0.25 * smaller)
        .clamp(16., 32.)
        .max(10. / zoom.min(1.) + 4.)
}
