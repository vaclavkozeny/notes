//! What elements look like: closed and open polylines and lines of text. Used
//! by the canvas, by previews in notes and by the export.

use std::f64::consts::TAU;
use std::fmt::Write;

use crate::element::{Dash, Element, Kind, Rgba};
use crate::geometry::{Form, Point, Rect, point};
use crate::scene::Scene;

#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub points: Vec<Point>,
    pub is_closed: bool,
    pub fill: Option<Rgba>,
    pub color: Option<Rgba>,
    pub width: f64,
    pub dash: Dash,
}

/// Colors of the dark theme of Excalidraw, which inverts the picture and turns
/// hues back.
pub fn dark(color: Rgba) -> Rgba {
    let [r, g, b, a] = color;
    let invert = |c: u8| 0.93 - c as f64 / 255. * 0.86;
    let (r, g, b) = (invert(r), invert(g), invert(b));
    // The CSS filter `hue-rotate(180deg)`.
    let turned = [
        -0.574 * r + 1.430 * g + 0.144 * b,
        0.426 * r + 0.430 * g + 0.144 * b,
        0.426 * r + 1.430 * g - 0.856 * b,
    ];
    let [r, g, b] = turned.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
    [r, g, b, a]
}

fn faded(color: Option<Rgba>, opacity: f64) -> Option<Rgba> {
    let [r, g, b, a] = color?;
    let a = (a as f64 * opacity.clamp(0., 1.)).round() as u8;
    (a > 0).then_some([r, g, b, a])
}

fn arc(center: Point, w: f64, h: f64, from: f64, to: f64, steps: usize) -> Vec<Point> {
    (0..=steps)
        .map(|step| {
            let angle = from + (to - from) * step as f64 / steps as f64;
            center + point(angle.cos() * w, angle.sin() * h)
        })
        .collect()
}

pub fn shape_points(form: Form, rect: Rect, radius: f64) -> Vec<Point> {
    let center = rect.center();
    let (w, h) = (rect.w / 2., rect.h / 2.);
    match form {
        Form::Ellipse => {
            let mut points = arc(center, w, h, 0., TAU, 128);
            points.pop();
            points
        }
        Form::Diamond => vec![
            point(center.x, rect.y),
            point(rect.x + rect.w, center.y),
            point(center.x, rect.y + rect.h),
            point(rect.x, center.y),
        ],
        Form::Rectangle if radius <= 0. => rect.corners().to_vec(),
        Form::Rectangle => {
            let r = radius.min(w).min(h);
            let corner = |x: f64, y: f64, turn: f64| {
                let from = turn * TAU / 4.;
                arc(point(x, y), r, r, from, from + TAU / 4., 12)
            };
            [
                corner(rect.x + rect.w - r, rect.y + rect.h - r, 0.),
                corner(rect.x + r, rect.y + rect.h - r, 1.),
                corner(rect.x + r, rect.y + r, 2.),
                corner(rect.x + rect.w - r, rect.y + r, 3.),
            ]
            .concat()
        }
    }
}

/// Lines to draw, from the bottom one. Texts are not included.
pub fn strokes(element: &Element) -> Vec<Stroke> {
    let color = faded(element.stroke, element.opacity);
    let fill = faded(element.fill, element.opacity);
    let line = |points: Vec<Point>, is_closed: bool| Stroke {
        points,
        is_closed,
        fill: None,
        color,
        width: element.stroke_width,
        dash: element.dash,
    };
    let center = element.rect.center();
    let turned = |points: Vec<Point>| -> Vec<Point> {
        let points = points.into_iter();
        points.map(|p| p.rotated(center, element.angle)).collect()
    };
    match &element.kind {
        Kind::Shape(form) => {
            let points = shape_points(*form, element.rect, element.radius);
            vec![Stroke {
                fill,
                ..line(turned(points), true)
            }]
        }
        Kind::Line | Kind::Arrow => {
            let path = element.path();
            if path.len() < 2 {
                return Vec::new();
            }
            let is_closed = element.kind == Kind::Line
                && element.points.len() > 2
                && element.points.first() == element.points.last();
            let mut strokes = vec![Stroke {
                fill: fill.filter(|_| is_closed),
                ..line(path.clone(), is_closed)
            }];
            let length: f64 = path.windows(2).map(|s| s[0].distance(s[1])).sum();
            let reversed: Vec<Point> = path.iter().rev().copied().collect();
            for (head, path) in [(&element.start_head, &reversed), (&element.end_head, &path)] {
                if let Some(head) = head {
                    strokes.extend(arrowhead(head, path, length, &line));
                }
            }
            strokes
        }
        Kind::Text => Vec::new(),
        Kind::Freedraw => vec![Stroke {
            dash: Dash::Solid,
            ..line(element.path(), false)
        }],
        // A crossed box says that something is there.
        Kind::Other(_) => {
            let [a, b, c, d] = element.rect.corners();
            [vec![a, b, c, d], vec![a, c], vec![b, d]]
                .into_iter()
                .map(|points| Stroke {
                    color: Some([128, 128, 128, 160]),
                    width: 1.,
                    dash: Dash::Dashed,
                    ..line(turned(points.clone()), points.len() == 4)
                })
                .collect()
        }
    }
}

fn arrowhead(
    head: &str,
    path: &[Point],
    length: f64,
    line: &impl Fn(Vec<Point>, bool) -> Stroke,
) -> Vec<Stroke> {
    let tip = path[path.len() - 1];
    let (size, angle) = match head {
        "arrow" => (25_f64, 20_f64),
        "bar" => (15., 90.),
        "diamond" | "diamond_outline" => (12., 25.),
        _ => (15., 25.),
    };
    let size = size.min(length / 2.);
    // Direction of the line near its end, also for curves.
    let mut from = path[0];
    for p in path.iter().rev().skip(1) {
        from = *p;
        if p.distance(tip) >= size {
            break;
        }
    }
    let back = tip + (from - tip).unit() * size;
    let angle = angle.to_radians();
    let (left, right) = (back.rotated(tip, angle), back.rotated(tip, -angle));
    let solid = |stroke: Stroke, is_filled: bool| Stroke {
        fill: stroke.color.filter(|_| is_filled),
        dash: Dash::Solid,
        ..stroke
    };
    let is_filled = !head.ends_with("_outline");
    match head {
        "triangle" | "triangle_outline" => {
            vec![solid(line(vec![tip, left, right], true), is_filled)]
        }
        "diamond" | "diamond_outline" => {
            let far = tip + (from - tip).unit() * size * 2. * angle.cos();
            vec![solid(line(vec![tip, left, far, right], true), is_filled)]
        }
        "dot" | "circle" | "circle_outline" => {
            let r = size / 2.;
            let center = tip + (from - tip).unit() * r;
            let points = shape_points(
                Form::Ellipse,
                Rect {
                    x: center.x - r,
                    y: center.y - r,
                    w: size,
                    h: size,
                },
                0.,
            );
            vec![solid(line(points, true), is_filled)]
        }
        "bar" => {
            let half = (left - tip) * 0.5;
            vec![solid(line(vec![tip + half, tip - half], false), false)]
        }
        _ => vec![solid(line(vec![left, tip, right], false), false)],
    }
}

/// Lengths of dashes and spaces.
pub fn dashes(dash: Dash, width: f64) -> Option<[f64; 2]> {
    match dash {
        Dash::Solid => None,
        Dash::Dashed => Some([8., 8. + width]),
        Dash::Dotted => Some([1.5, 6. + width]),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The whole drawing as SVG with a transparent background. Texts stay texts.
pub fn svg(scene: &Scene, is_dark: bool, font: &str) -> String {
    let margin = 10.;
    let around = scene.bounds().unwrap_or(Rect {
        x: 0.,
        y: 0.,
        w: 100.,
        h: 40.,
    });
    let Rect { x, y, w, h } = around.grown(margin);
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.2}" height="{h:.2}" viewBox="{x:.2} {y:.2} {w:.2} {h:.2}">"#
    );
    let paint = |name: &str, color: Option<Rgba>| match color {
        None => format!(r#" {name}="none""#),
        Some(color) => {
            let [r, g, b, a] = if is_dark { dark(color) } else { color };
            let alpha = a as f64 / 255.;
            format!(r##" {name}="#{r:02x}{g:02x}{b:02x}" {name}-opacity="{alpha:.3}""##)
        }
    };
    for element in scene.elements() {
        for stroke in strokes(element) {
            out.push_str(r#"<path d=""#);
            for (ix, p) in stroke.points.iter().enumerate() {
                let command = if ix == 0 { 'M' } else { 'L' };
                let _ = write!(out, "{command}{:.2} {:.2}", p.x, p.y);
            }
            out.push_str(if stroke.is_closed { "Z\"" } else { "\"" });
            out.push_str(&paint("fill", stroke.fill));
            out.push_str(&paint("stroke", stroke.color));
            let _ = write!(
                out,
                r#" stroke-width="{}" stroke-linejoin="round""#,
                stroke.width
            );
            out.push_str(r#" stroke-linecap="round""#);
            if let Some([on, off]) = dashes(stroke.dash, stroke.width) {
                let _ = write!(out, r#" stroke-dasharray="{on} {off}""#);
            }
            out.push_str("/>");
        }
        let Some(text) = &element.text else { continue };
        let rect = element.rect;
        let (x, anchor) = match text.align.as_str() {
            "center" => (rect.x + rect.w / 2., "middle"),
            "right" => (rect.x + rect.w, "end"),
            _ => (rect.x, "start"),
        };
        let height = text.size * text.line_height;
        // Ascent and descent of Inter.
        let baseline = (height - 1.21 * text.size) / 2. + 0.969 * text.size;
        let fill = paint("fill", faded(element.stroke, element.opacity));
        let _ = write!(
            out,
            r#"<g font-family="{font}" font-size="{}" text-anchor="{anchor}"{fill}"#,
            text.size
        );
        if element.angle != 0. {
            let center = rect.center();
            let angle = element.angle.to_degrees();
            let _ = write!(
                out,
                r#" transform="rotate({angle:.3} {:.2} {:.2})""#,
                center.x, center.y
            );
        }
        out.push('>');
        for (ix, line) in text.shown.lines().enumerate() {
            let y = rect.y + ix as f64 * height + baseline;
            let _ = write!(
                out,
                r#"<text x="{x:.2}" y="{y:.2}" xml:space="preserve">{}</text>"#,
                escape(line)
            );
        }
        out.push_str("</g>");
    }
    out + "</svg>"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_colors_like_excalidraw() {
        // Black ink becomes light, the light background dark.
        let ink = dark([0x1e, 0x1e, 0x1e, 255]);
        assert!(ink[0] > 200 && ink[0] == ink[1] && ink[1] == ink[2]);
        assert!(dark([255, 255, 255, 255])[0] < 30);
        let red = dark([0xe0, 0x31, 0x31, 255]);
        assert!(red[0] > red[1] && red[0] > red[2]);
    }
}
