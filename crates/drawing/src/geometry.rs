//! Points, rectangles and outlines of shapes.

use std::ops::{Add, Mul, Sub};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

pub fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

impl Add for Point {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        point(self.x + other.x, self.y + other.y)
    }
}

impl Sub for Point {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        point(self.x - other.x, self.y - other.y)
    }
}

impl Mul<f64> for Point {
    type Output = Self;
    fn mul(self, by: f64) -> Self {
        point(self.x * by, self.y * by)
    }
}

impl Point {
    pub fn length(self) -> f64 {
        self.x.hypot(self.y)
    }

    pub fn distance(self, other: Self) -> f64 {
        (self - other).length()
    }

    pub fn cross(self, other: Self) -> f64 {
        self.x * other.y - other.x * self.y
    }

    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y
    }

    /// Zero stays zero.
    pub fn unit(self) -> Self {
        let length = self.length();
        if length > 0. {
            self * (1. / length)
        } else {
            self
        }
    }

    pub fn rotated(self, center: Self, angle: f64) -> Self {
        if angle == 0. {
            return self;
        }
        let (sin, cos) = angle.sin_cos();
        let d = self - center;
        center + point(d.x * cos - d.y * sin, d.x * sin + d.y * cos)
    }

    pub fn lerp(self, other: Self, t: f64) -> Self {
        self + (other - self) * t
    }
}

/// Distance of a point from a line segment.
pub fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let line = b - a;
    let square = line.dot(line);
    let t = if square > 0. {
        ((p - a).dot(line) / square).clamp(0., 1.)
    } else {
        0.
    };
    p.distance(a + line * t)
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    /// From two opposite corners in any order.
    pub fn spanning(a: Point, b: Point) -> Self {
        Self {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            w: (a.x - b.x).abs(),
            h: (a.y - b.y).abs(),
        }
    }

    pub fn around(points: impl IntoIterator<Item = Point>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = points.next()?;
        let (mut min, mut max) = (first, first);
        for p in points {
            min = point(min.x.min(p.x), min.y.min(p.y));
            max = point(max.x.max(p.x), max.y.max(p.y));
        }
        Some(Self::spanning(min, max))
    }

    pub fn center(&self) -> Point {
        point(self.x + self.w / 2., self.y + self.h / 2.)
    }

    pub fn origin(&self) -> Point {
        point(self.x, self.y)
    }

    /// Clockwise from the top left one.
    pub fn corners(&self) -> [Point; 4] {
        [
            point(self.x, self.y),
            point(self.x + self.w, self.y),
            point(self.x + self.w, self.y + self.h),
            point(self.x, self.y + self.h),
        ]
    }

    pub fn contains(&self, p: Point) -> bool {
        (self.x..=self.x + self.w).contains(&p.x) && (self.y..=self.y + self.h).contains(&p.y)
    }

    pub fn contains_rect(&self, other: &Self) -> bool {
        let [a, _, b, _] = other.corners();
        self.contains(a) && self.contains(b)
    }

    pub fn union(&self, other: &Self) -> Self {
        Self::around(self.corners().into_iter().chain(other.corners())).unwrap_or(*self)
    }

    pub fn grown(&self, by: f64) -> Self {
        Self {
            x: self.x - by,
            y: self.y - by,
            w: self.w + 2. * by,
            h: self.h + 2. * by,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Rectangle,
    Ellipse,
    Diamond,
}

/// A closed shape arrows can be attached to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
    pub form: Form,
    pub rect: Rect,
    pub angle: f64,
    /// Radius of the corners of a rectangle.
    pub radius: f64,
}

impl Outline {
    /// Moves a point to the coordinates of the shape without its rotation,
    /// with the center in zero.
    fn local(&self, p: Point) -> Point {
        let center = self.rect.center();
        p.rotated(center, -self.angle) - center
    }

    /// Signed distance from the outline, negative inside. For an ellipse the
    /// value is only zero on the outline of one bigger by `gap`, which is what
    /// Excalidraw does too.
    fn level(&self, p: Point, gap: f64) -> f64 {
        let p = self.local(p);
        let (w, h) = (self.rect.w / 2., self.rect.h / 2.);
        match self.form {
            Form::Rectangle => {
                let r = self.radius.min(w).min(h);
                let q = point(p.x.abs() - w + r, p.y.abs() - h + r);
                let outside = point(q.x.max(0.), q.y.max(0.)).length();
                outside + q.x.max(q.y).min(0.) - r - gap
            }
            Form::Diamond => {
                let q = point(p.x.abs(), p.y.abs());
                let (a, b) = (point(w, 0.), point(0., h));
                let distance = segment_distance(q, a, b);
                let is_inside = q.x * h + q.y * w <= w * h;
                (if is_inside { -distance } else { distance }) - gap
            }
            Form::Ellipse => {
                let (a, b) = ((w + gap).max(1e-9), (h + gap).max(1e-9));
                point(p.x / a, p.y / b).length() - 1.
            }
        }
    }

    pub fn contains(&self, p: Point) -> bool {
        self.level(p, 0.) <= 0.
    }

    /// Distance from the outline from both sides.
    pub fn distance(&self, p: Point) -> f64 {
        if self.form != Form::Ellipse {
            return self.level(p, 0.).abs();
        }
        let p = self.local(p);
        let p = point(p.x.abs(), p.y.abs());
        let (a, b) = (self.rect.w / 2., self.rect.h / 2.);
        let at = |t: f64| point(a * t.cos(), b * t.sin()).distance(p);
        // The nearest point is in the same quarter, first roughly.
        let quarter = std::f64::consts::FRAC_PI_2;
        let steps = 32;
        let best = (0..=steps)
            .map(|step| quarter * step as f64 / steps as f64)
            .min_by(|s, t| at(*s).total_cmp(&at(*t)))
            .unwrap_or(0.);
        let width = quarter / steps as f64;
        minimum((best - width).max(0.), (best + width).min(quarter), at).1
    }

    /// Where a segment crosses the outline moved outwards by `gap`, from `a`.
    pub fn crossings(&self, a: Point, b: Point, gap: f64) -> Vec<Point> {
        let level = |t: f64| self.level(a.lerp(b, t), gap);
        // Shapes are convex, so the level has a single minimum on a line.
        let (lowest, value) = minimum(0., 1., level);
        if value > 0. {
            return Vec::new();
        }
        let root = |mut outside: f64, mut inside: f64| {
            for _ in 0..80 {
                let middle = (outside + inside) / 2.;
                if level(middle) > 0. {
                    outside = middle;
                } else {
                    inside = middle;
                }
            }
            a.lerp(b, (outside + inside) / 2.)
        };
        let mut found = Vec::new();
        for end in [0., 1.] {
            if level(end) > 0. {
                found.push(root(end, lowest));
            }
        }
        found
    }
}

/// Minimum of a function with a single valley: its position and value.
fn minimum(mut from: f64, mut to: f64, f: impl Fn(f64) -> f64) -> (f64, f64) {
    for _ in 0..100 {
        let third = (to - from) / 3.;
        let (a, b) = (from + third, to - third);
        if f(a) < f(b) {
            to = b;
        } else {
            from = a;
        }
    }
    let middle = (from + to) / 2.;
    (middle, f(middle))
}

/// Intersection of two segments.
pub fn intersection(a: (Point, Point), b: (Point, Point)) -> Option<Point> {
    let (r, s) = (a.1 - a.0, b.1 - b.0);
    let cross = r.cross(s);
    if cross.abs() < 1e-12 {
        return None;
    }
    let t = (b.0 - a.0).cross(s) / cross;
    let u = (b.0 - a.0).cross(r) / cross;
    ((0. ..=1.).contains(&t) && (0. ..=1.).contains(&u)).then(|| a.0 + r * t)
}

/// Smooth curve through all points, as Excalidraw draws rounded lines.
pub fn smooth(points: &[Point]) -> Vec<Point> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let at = |ix: isize| points[ix.clamp(0, points.len() as isize - 1) as usize];
    let mut out = vec![points[0]];
    for ix in 0..points.len() as isize - 1 {
        let (p0, p1, p2, p3) = (at(ix - 1), at(ix), at(ix + 1), at(ix + 2));
        for step in 1..=16 {
            let t = step as f64 / 16.;
            let (t2, t3) = (t * t, t * t * t);
            out.push(
                (p1 * 2.
                    + (p2 - p0) * t
                    + (p0 * 2. - p1 * 5. + p2 * 4. - p3) * t2
                    + (p1 * 3. - p0 - p2 * 3. + p3) * t3)
                    * 0.5,
            );
        }
    }
    out
}

/// The point in the middle of a line by its length.
pub fn middle(points: &[Point]) -> Point {
    let total: f64 = points.windows(2).map(|s| s[0].distance(s[1])).sum();
    let mut rest = total / 2.;
    for segment in points.windows(2) {
        let length = segment[0].distance(segment[1]);
        if length >= rest && length > 0. {
            return segment[0].lerp(segment[1], rest / length);
        }
        rest -= length;
    }
    points.first().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(form: Form, angle: f64) -> Outline {
        Outline {
            form,
            rect: Rect {
                x: 10.,
                y: 20.,
                w: 100.,
                h: 60.,
            },
            angle,
            radius: 0.,
        }
    }

    #[test]
    fn distances() {
        for form in [Form::Rectangle, Form::Ellipse, Form::Diamond] {
            let shape = outline(form, 0.);
            assert!((shape.distance(point(130., 50.)) - 20.).abs() < 1e-6);
            assert!(
                (shape.distance(point(60., 50.)) - 30.).abs() < 6.,
                "{form:?}"
            );
            assert!(shape.contains(point(60., 50.)));
            assert!(!shape.contains(point(10.5, 20.5)) || form == Form::Rectangle);
        }
        let turned = outline(Form::Rectangle, std::f64::consts::FRAC_PI_2);
        assert!((turned.distance(point(60., 110.)) - 10.).abs() < 1e-6);
    }

    #[test]
    fn crossings_are_on_the_moved_outline() {
        for form in [Form::Rectangle, Form::Ellipse, Form::Diamond] {
            for angle in [0., 0.7] {
                let shape = outline(form, angle);
                let found = shape.crossings(point(-200., 40.), point(300., 55.), 3.);
                assert_eq!(found.len(), 2);
                for p in &found {
                    let distance = shape.distance(*p);
                    assert!((2.5..3.2).contains(&distance), "{form:?} {distance}");
                }
                assert!(found[0].x < found[1].x);
                let inside = shape.crossings(shape.rect.center(), point(300., 55.), 3.);
                assert_eq!(inside.len(), 1);
                assert!(
                    shape
                        .crossings(point(-9., -9.), point(-9., 0.), 1.)
                        .is_empty()
                );
            }
        }
    }
}
