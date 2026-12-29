//! Typed view of elements. The JSON stays the source of truth; this is only
//! what the application understands and draws.

use serde_json::{Map, Number, Value};

use crate::binding::Binding;
use crate::geometry::{Form, Outline, Point, Rect, middle, point, segment_distance, smooth};

pub type Object = Map<String, Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Shape(Form),
    Line,
    Arrow,
    Text,
    /// Drawn, but not edited.
    Freedraw,
    /// Images, frames and whatever comes: only a placeholder.
    Other(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

/// Red, green, blue and alpha from 0 to 255.
pub type Rgba = [u8; 4];

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    /// With line breaks as shown.
    pub shown: String,
    /// As written, for editing.
    pub source: String,
    pub size: f64,
    pub family: i64,
    /// `left`, `center` or `right`.
    pub align: String,
    pub vertical: String,
    pub line_height: f64,
    pub container: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub id: String,
    pub kind: Kind,
    /// Around all points for lines.
    pub rect: Rect,
    pub angle: f64,
    pub stroke: Option<Rgba>,
    pub fill: Option<Rgba>,
    pub stroke_width: f64,
    pub dash: Dash,
    /// 0 to 1.
    pub opacity: f64,
    /// Radius of corners.
    pub radius: f64,
    pub is_round: bool,
    pub is_deleted: bool,
    pub is_locked: bool,
    /// Absolute, without the rotation.
    pub points: Vec<Point>,
    pub start: Option<Binding>,
    pub end: Option<Binding>,
    pub start_head: Option<String>,
    pub end_head: Option<String>,
    pub elbowed: bool,
    pub text: Option<Text>,
    pub groups: Vec<String>,
}

/// The same notation as JavaScript: whole numbers without a decimal point.
pub fn number(value: f64) -> Value {
    let value = if value.is_finite() { value } else { 0. };
    if value.fract() == 0. && value.abs() < 1e15 {
        return Value::from(value as i64);
    }
    Number::from_f64(value).map_or(Value::from(0), Value::Number)
}

pub fn binding_json(binding: &Binding) -> Value {
    let mut map = Object::new();
    map.insert("elementId".into(), binding.element.clone().into());
    map.insert("focus".into(), number(binding.focus));
    map.insert("gap".into(), number(binding.gap));
    map.insert("fixedPoint".into(), Value::Null);
    Value::Object(map)
}

fn parse_binding(value: &Value) -> Option<Binding> {
    Some(Binding {
        element: value["elementId"].as_str()?.to_owned(),
        focus: value["focus"].as_f64().unwrap_or(0.),
        gap: value["gap"].as_f64().unwrap_or(1.),
    })
}

pub fn parse_color(text: &str) -> Option<Rgba> {
    let named = match text {
        "black" => "#000000",
        "white" => "#ffffff",
        "red" => "#ff0000",
        "green" => "#008000",
        "blue" => "#0000ff",
        "yellow" => "#ffff00",
        "orange" => "#ffa500",
        "gray" | "grey" => "#808080",
        other => other,
    };
    let hex = named.strip_prefix('#')?;
    let digits: Vec<u8> = hex
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    let pair = |ix: usize| digits[ix] * 16 + digits[ix + 1];
    match digits.len() {
        3 => Some([digits[0] * 17, digits[1] * 17, digits[2] * 17, 255]),
        6 => Some([pair(0), pair(2), pair(4), 255]),
        8 => Some([pair(0), pair(2), pair(4), pair(6)]),
        _ => None,
    }
}

impl Element {
    pub fn parse(value: &Value) -> Self {
        let float = |key: &str, default: f64| value[key].as_f64().unwrap_or(default);
        let string = |key: &str| value[key].as_str().map(str::to_owned);
        let kind = match value["type"].as_str().unwrap_or("") {
            "rectangle" => Kind::Shape(Form::Rectangle),
            "ellipse" => Kind::Shape(Form::Ellipse),
            "diamond" => Kind::Shape(Form::Diamond),
            "line" => Kind::Line,
            "arrow" => Kind::Arrow,
            "text" => Kind::Text,
            "freedraw" => Kind::Freedraw,
            other => Kind::Other(other.to_owned()),
        };
        let mut rect = Rect {
            x: float("x", 0.),
            y: float("y", 0.),
            w: float("width", 0.),
            h: float("height", 0.),
        };
        let origin = rect.origin();
        let points: Vec<Point> = value["points"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some(origin + point(p[0].as_f64()?, p[1].as_f64()?)))
            .collect();
        if let Some(around) = Rect::around(points.iter().copied()) {
            rect = around;
        }
        let smaller = rect.w.min(rect.h);
        let radius = match value["roundness"]["type"].as_i64() {
            Some(3) => {
                let fixed = value["roundness"]["value"].as_f64().unwrap_or(32.);
                (smaller * 0.25).min(fixed)
            }
            Some(_) => smaller * 0.25,
            None => 0.,
        };
        let text = (kind == Kind::Text).then(|| {
            let shown = string("text").unwrap_or_default();
            Text {
                source: string("rawText")
                    .or(string("originalText"))
                    .unwrap_or_else(|| shown.clone()),
                shown,
                size: float("fontSize", 20.),
                family: value["fontFamily"].as_i64().unwrap_or(5),
                align: string("textAlign").unwrap_or_else(|| "left".into()),
                vertical: string("verticalAlign").unwrap_or_else(|| "top".into()),
                line_height: float("lineHeight", 1.25),
                container: string("containerId"),
            }
        });
        let color = |key: &str| value[key].as_str().and_then(parse_color);
        let groups = value["groupIds"].as_array().into_iter().flatten();
        Self {
            id: string("id").unwrap_or_default(),
            rect,
            angle: float("angle", 0.),
            stroke: color("strokeColor"),
            fill: color("backgroundColor"),
            stroke_width: float("strokeWidth", 2.),
            dash: match value["strokeStyle"].as_str() {
                Some("dashed") => Dash::Dashed,
                Some("dotted") => Dash::Dotted,
                _ => Dash::Solid,
            },
            opacity: float("opacity", 100.) / 100.,
            radius,
            is_round: !value["roundness"].is_null(),
            is_deleted: value["isDeleted"] == true,
            is_locked: value["locked"] == true,
            points,
            start: parse_binding(&value["startBinding"]),
            end: parse_binding(&value["endBinding"]),
            start_head: string("startArrowhead"),
            end_head: string("endArrowhead"),
            elbowed: value["elbowed"] == true,
            text,
            groups: groups
                .filter_map(|g| g.as_str().map(str::to_owned))
                .collect(),
            kind,
        }
    }

    pub fn outline(&self) -> Option<Outline> {
        let Kind::Shape(form) = self.kind else {
            return None;
        };
        Some(Outline {
            form,
            rect: self.rect,
            angle: self.angle,
            radius: if form == Form::Rectangle {
                self.radius
            } else {
                0.
            },
        })
    }

    pub fn is_linear(&self) -> bool {
        matches!(self.kind, Kind::Line | Kind::Arrow) && self.points.len() > 1
    }

    /// The application can select and change it.
    pub fn is_editable(&self) -> bool {
        let is_known = !matches!(self.kind, Kind::Freedraw | Kind::Other(_));
        is_known && !self.is_locked && !self.is_deleted
    }

    /// Line as drawn, with its curves and rotation.
    pub fn path(&self) -> Vec<Point> {
        let center = self.rect.center();
        let points = if self.is_round && !self.elbowed && self.kind != Kind::Freedraw {
            smooth(&self.points)
        } else {
            self.points.clone()
        };
        let turned = points.into_iter().map(|p| p.rotated(center, self.angle));
        turned.collect()
    }

    /// Bounds with the rotation.
    pub fn bounds(&self) -> Rect {
        let center = self.rect.center();
        let corners = self.rect.corners().map(|p| p.rotated(center, self.angle));
        Rect::around(corners).unwrap_or(self.rect)
    }

    /// Whether a click hits the element.
    pub fn is_hit(&self, at: Point, tolerance: f64) -> bool {
        if self.is_linear() || self.kind == Kind::Freedraw {
            let path = self.path();
            return path
                .windows(2)
                .any(|s| segment_distance(at, s[0], s[1]) <= tolerance + self.stroke_width / 2.);
        }
        match self.outline() {
            // Empty shapes are hit by their outline, like in Excalidraw.
            Some(outline) => {
                outline.distance(at) <= tolerance + self.stroke_width / 2.
                    || self.fill.is_some_and(|fill| fill[3] > 0) && outline.contains(at)
            }
            None => self
                .rect
                .grown(tolerance)
                .contains(at.rotated(self.rect.center(), -self.angle)),
        }
    }

    /// Places where a line can be bent: its points without the ends and
    /// middles of what is between the points.
    pub fn bends(&self) -> (Vec<Point>, Vec<Point>) {
        let path = self.path();
        let count = self.points.len().saturating_sub(1);
        if count == 0 {
            return Default::default();
        }
        // Curves have the same number of steps between all points.
        let steps = (path.len() - 1) / count;
        let inner = (1..count).map(|ix| path[ix * steps]);
        let middles = (0..count).map(|ix| middle(&path[ix * steps..=(ix + 1) * steps]));
        (inner.collect(), middles.collect())
    }

    /// Middle of a line, where its label belongs.
    pub fn label_point(&self) -> Point {
        middle(&self.path())
    }
}
