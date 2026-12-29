//! Elements of a drawing and everything that can be done with them.
//!
//! Every change goes through `update`, which touches only given keys of the
//! JSON, so properties nobody here knows survive.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::binding::{self, Binding};
use crate::element::{Element, Kind, Object, binding_json, number};
use crate::format::{DrawingFile, FormatError};
use crate::geometry::{Form, Point, Rect, point};
use crate::order;

/// Width of a line of text at a font size.
pub type Measure<'a> = &'a dyn Fn(&str, f64) -> f64;

/// Space between a shape and the text inside.
const PADDING: f64 = 5.;
const MAX_UNDO: usize = 200;
const LINE_HEIGHT: f64 = 1.25;

#[derive(Clone)]
struct Item {
    json: Arc<Value>,
    view: Arc<Element>,
}

impl Item {
    fn new(json: Value) -> Self {
        Self {
            view: Arc::new(Element::parse(&json)),
            json: Arc::new(json),
        }
    }
}

/// State of all elements; cheap to copy.
#[derive(Clone)]
pub struct Snapshot(Vec<Item>);

#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub stroke: String,
    pub fill: String,
    pub width: f64,
    /// `solid`, `dashed` or `dotted`.
    pub dash: String,
    pub font_size: f64,
    pub is_round: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            stroke: "#1e1e1e".into(),
            fill: "transparent".into(),
            width: 2.,
            dash: "solid".into(),
            font_size: 20.,
            is_round: true,
        }
    }
}

/// One property for the selected elements.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Stroke(String),
    Fill(String),
    Width(f64),
    Dash(String),
    FontSize(f64),
    /// `None` is no arrowhead.
    EndHead(Option<String>),
    StartHead(Option<String>),
    /// Curved lines and round corners.
    Round(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Front,
    Back,
    Forward,
    Backward,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Start,
    End,
}

pub struct Scene {
    file: DrawingFile,
    items: Vec<Item>,
    undo: Vec<Vec<Item>>,
    redo: Vec<Vec<Item>>,
    /// State before the change that is being made.
    before: Option<Vec<Item>>,
    revision: u64,
}

fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

fn new_id(len: usize) -> String {
    const LETTERS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let letter = |_| char::from(LETTERS[(random() % LETTERS.len() as u64) as usize]);
    (0..len).map(letter).collect()
}

/// The plugin links texts by ids of exactly this length.
fn id_for(kind: &Kind) -> String {
    new_id(if *kind == Kind::Text { 8 } else { 21 })
}

fn now() -> i64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, |time| time.as_millis() as i64)
}

fn seed() -> Value {
    Value::from((random() >> 33) as i64)
}

/// Links in `boundElements`; both `null` and `[]` mean none.
fn links(json: &Value) -> impl Iterator<Item = (&str, &str)> {
    let links = json["boundElements"].as_array().into_iter().flatten();
    links.filter_map(|link| Some((link["id"].as_str()?, link["type"].as_str()?)))
}

fn link(map: &mut Object, id: &str, kind: &str) {
    let links = map.entry("boundElements").or_insert(Value::Null);
    if !links.is_array() {
        *links = json!([]);
    }
    if let Some(links) = links.as_array_mut()
        && !links.iter().any(|link| link["id"] == id)
    {
        links.push(json!({ "id": id, "type": kind }));
    }
}

fn unlink(map: &mut Object, is_removed: impl Fn(&str) -> bool) {
    if let Some(links) = map.get_mut("boundElements").and_then(Value::as_array_mut) {
        links.retain(|link| !link["id"].as_str().is_some_and(&is_removed));
    }
}

/// Stores absolute points; the first one is the origin of the element.
fn set_points(map: &mut Object, points: &[Point]) {
    let Some(first) = points.first().copied() else {
        return;
    };
    let around = Rect::around(points.iter().copied()).unwrap_or_default();
    let relative = points.iter().map(|p| {
        let p = *p - first;
        Value::Array(vec![number(p.x), number(p.y)])
    });
    map.insert("points".into(), relative.collect());
    map.insert("x".into(), number(first.x));
    map.insert("y".into(), number(first.y));
    map.insert("width".into(), number(around.w));
    map.insert("height".into(), number(around.h));
}

fn set_rect(map: &mut Object, rect: Rect) {
    map.insert("x".into(), number(rect.x));
    map.insert("y".into(), number(rect.y));
    map.insert("width".into(), number(rect.w));
    map.insert("height".into(), number(rect.h));
}

/// Breaks lines at spaces, and words only if they are too long themselves.
fn wrap(text: &str, width: f64, measure: impl Fn(&str) -> f64) -> String {
    let mut out: Vec<String> = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            let joined = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if measure(&joined) <= width {
                line = joined;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            for c in word.chars() {
                line.push(c);
                if measure(&line) > width && line.chars().count() > 1 {
                    line.pop();
                    out.push(std::mem::replace(&mut line, c.into()));
                }
            }
        }
        out.push(line);
    }
    out.join("\n")
}

/// Place for text inside of a shape.
fn text_space(kind: &Kind, rect: Rect) -> (f64, f64) {
    let ratio = match kind {
        Kind::Shape(Form::Ellipse) => std::f64::consts::FRAC_1_SQRT_2,
        Kind::Shape(Form::Diamond) => 0.5,
        _ => 1.,
    };
    let side = |length: f64| (length * ratio - 2. * PADDING).max(1.);
    (side(rect.w), side(rect.h))
}

impl Scene {
    pub fn parse(raw: &str) -> Result<Self, FormatError> {
        let file = DrawingFile::parse(raw)?;
        let elements = file.scene["elements"].as_array();
        let items = elements.into_iter().flatten().cloned().map(Item::new);
        Ok(Self {
            items: items.collect(),
            file,
            undo: Vec::new(),
            redo: Vec::new(),
            before: None,
            revision: 0,
        })
    }

    /// The whole file. Without changes it is the original one.
    pub fn to_text(&self) -> Result<String, FormatError> {
        self.content().to_text()
    }

    /// Everything needed to write the file elsewhere than on the UI thread.
    pub fn content(&self) -> Content {
        Content {
            file: self.file.clone(),
            items: self.items.clone(),
        }
    }

    /// Takes over a file changed by another program. Can be undone.
    pub fn reload(&mut self, raw: &str) -> Result<(), FormatError> {
        let new = Self::parse(raw)?;
        self.begin();
        self.file = new.file;
        self.items = new.items;
        self.commit();
        Ok(())
    }

    /// Grows with every change.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// From the bottom layer, with deleted ones left out.
    pub fn elements(&self) -> impl DoubleEndedIterator<Item = &Element> {
        self.items
            .iter()
            .map(|item| &*item.view)
            .filter(|element| !element.is_deleted)
    }

    /// The same, to be kept for painting.
    pub fn views(&self) -> Vec<Arc<Element>> {
        let views = self.items.iter().map(|item| item.view.clone());
        views.filter(|element| !element.is_deleted).collect()
    }

    pub fn get(&self, id: &str) -> Option<&Element> {
        self.elements().find(|element| element.id == id)
    }

    pub fn bounds(&self) -> Option<Rect> {
        self.elements()
            .map(Element::bounds)
            .reduce(|a, b| a.union(&b))
    }

    pub fn grid(&self) -> f64 {
        let size = self.file.scene["appState"]["gridSize"].as_f64();
        size.filter(|size| *size > 0.).unwrap_or(20.)
    }

    // Undo.

    pub fn snapshot(&self) -> Snapshot {
        Snapshot(self.items.clone())
    }

    /// Goes back to a snapshot in the middle of one change, for dragging.
    pub fn restore(&mut self, snapshot: &Snapshot) {
        self.items.clone_from(&snapshot.0);
        self.revision += 1;
    }

    /// Everything until `commit` is one step of undo.
    pub fn begin(&mut self) {
        if self.before.is_none() {
            self.before = Some(self.items.clone());
        }
    }

    pub fn commit(&mut self) {
        let Some(before) = self.before.take() else {
            return;
        };
        let is_same = before.len() == self.items.len()
            && before
                .iter()
                .zip(&self.items)
                .all(|(a, b)| Arc::ptr_eq(&a.json, &b.json) || a.json == b.json);
        if is_same {
            return;
        }
        self.undo.push(before);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.revision += 1;
    }

    pub fn undo(&mut self) -> bool {
        self.commit();
        let Some(items) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.items, items));
        self.revision += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(items) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.items, items));
        self.revision += 1;
        true
    }

    // Looking around.

    /// The topmost element under a point.
    pub fn hit(&self, at: Point, tolerance: f64) -> Option<&Element> {
        let mut elements = self.elements().rev().filter(|e| e.is_editable());
        elements.find(|element| element.is_hit(at, tolerance))
    }

    /// Elements that are completely inside.
    pub fn inside(&self, rect: Rect) -> HashSet<String> {
        self.elements()
            .filter(|e| e.is_editable() && rect.contains_rect(&e.bounds()))
            .map(|element| element.id.clone())
            .collect()
    }

    /// Shape for a double click, also an empty one.
    pub fn shape_at(&self, at: Point) -> Option<&Element> {
        self.elements()
            .filter(|e| e.is_editable() && e.outline().is_some_and(|o| o.contains(at)))
            .min_by(|a, b| (a.rect.w * a.rect.h).total_cmp(&(b.rect.w * b.rect.h)))
    }

    /// Shape to which the end of an arrow at this point would be attached.
    pub fn bind_target(&self, at: Point, zoom: f64) -> Option<&Element> {
        let near = self.elements().filter_map(|element| {
            let outline = element.outline().filter(|_| element.is_editable())?;
            let distance = outline.distance(at);
            let is_inside = outline.contains(at);
            let is_near = is_inside || distance <= binding::reach(&outline, zoom);
            is_near.then_some((element, if is_inside { 0. } else { distance }))
        });
        near.min_by(|(a, d), (b, e)| {
            let area = |element: &Element| element.rect.w * element.rect.h;
            d.total_cmp(e).then(area(a).total_cmp(&area(b)))
        })
        .map(|(element, _)| element)
    }

    pub fn text_of(&self, container: &str) -> Option<&Element> {
        self.elements().find(|element| {
            let text = element.text.as_ref();
            text.is_some_and(|text| text.container.as_deref() == Some(container))
        })
    }

    /// Adds members of the same groups and replaces texts by their shapes.
    pub fn expand(&self, ids: &HashSet<String>) -> HashSet<String> {
        let mut all: HashSet<String> = ids
            .iter()
            .map(|id| {
                let text = self.get(id).and_then(|element| element.text.as_ref());
                let container = text.and_then(|text| text.container.clone());
                container
                    .filter(|container| self.get(container).is_some())
                    .unwrap_or_else(|| id.clone())
            })
            .collect();
        let selected = self.elements().filter(|element| all.contains(&element.id));
        // The last group is the outermost one.
        let groups: HashSet<String> = selected.filter_map(|e| e.groups.last().cloned()).collect();
        for element in self.elements().filter(|element| element.is_editable()) {
            if element.groups.iter().any(|group| groups.contains(group)) {
                all.insert(element.id.clone());
            }
        }
        all
    }

    /// With texts inside of the given elements.
    fn with_texts(&self, ids: &HashSet<String>) -> HashSet<String> {
        let mut all = ids.clone();
        for element in self.elements() {
            let container = element
                .text
                .as_ref()
                .and_then(|text| text.container.as_ref());
            if container.is_some_and(|container| ids.contains(container)) {
                all.insert(element.id.clone());
            }
        }
        all
    }

    pub fn bounds_of(&self, ids: &HashSet<String>) -> Option<Rect> {
        self.elements()
            .filter(|element| ids.contains(&element.id))
            .map(Element::bounds)
            .reduce(|a, b| a.union(&b))
    }

    // Changes.

    /// Changes keys of one element. The version grows like in Excalidraw, but
    /// only if something is really different.
    fn update(&mut self, id: &str, change: impl FnOnce(&mut Object)) {
        let found = self.items.iter_mut().find(|item| item.view.id == id);
        let Some(item) = found else { return };
        let mut json = (*item.json).clone();
        let Some(map) = json.as_object_mut() else {
            return;
        };
        change(map);
        if json == *item.json {
            return;
        }
        if let Some(map) = json.as_object_mut() {
            let version = map.get("version").and_then(Value::as_i64).unwrap_or(0);
            map.insert("version".into(), Value::from(version + 1));
            map.insert("versionNonce".into(), seed());
            map.insert("updated".into(), Value::from(now()));
        }
        *item = Item::new(json);
        self.revision += 1;
    }

    /// Adds an element behind the last one or at a position.
    fn insert(&mut self, at: usize, mut json: Value) {
        let key = |item: Option<&Item>| {
            let key = item.and_then(|item| item.json["index"].as_str());
            key.map(str::to_owned)
        };
        let before = key(at.checked_sub(1).and_then(|ix| self.items.get(ix)));
        let after = key(self.items.get(at));
        json["index"] = order::between(before.as_deref(), after.as_deref()).into();
        self.items.insert(at, Item::new(json));
        self.revision += 1;
    }

    fn base(&self, kind: &Kind, name: &str, rect: Rect, style: &Style) -> Value {
        let roundness = roundness(kind, style.is_round);
        json!({
            "id": id_for(kind),
            "type": name,
            "x": number(rect.x),
            "y": number(rect.y),
            "width": number(rect.w),
            "height": number(rect.h),
            "angle": 0,
            "strokeColor": style.stroke,
            "backgroundColor": style.fill,
            "fillStyle": "solid",
            "strokeWidth": number(style.width),
            "strokeStyle": style.dash,
            "roughness": 1,
            "opacity": 100,
            "groupIds": [],
            "frameId": null,
            "index": null,
            "roundness": roundness,
            "seed": seed(),
            "version": 1,
            "versionNonce": seed(),
            "isDeleted": false,
            "boundElements": [],
            "updated": now(),
            "link": null,
            "locked": false,
        })
    }

    fn push(&mut self, json: Value) -> String {
        let id = json["id"].as_str().unwrap_or_default().to_owned();
        self.insert(self.items.len(), json);
        id
    }

    pub fn add_shape(&mut self, form: Form, rect: Rect, style: &Style) -> String {
        let name = match form {
            Form::Rectangle => "rectangle",
            Form::Ellipse => "ellipse",
            Form::Diamond => "diamond",
        };
        let json = self.base(&Kind::Shape(form), name, rect, style);
        self.push(json)
    }

    pub fn add_line(&mut self, is_arrow: bool, from: Point, to: Point, style: &Style) -> String {
        let (kind, name) = if is_arrow {
            (Kind::Arrow, "arrow")
        } else {
            (Kind::Line, "line")
        };
        let mut json = self.base(&kind, name, Rect::default(), style);
        if let Some(map) = json.as_object_mut() {
            set_points(map, &[from, to]);
            map.insert("lastCommittedPoint".into(), Value::Null);
            map.insert("startBinding".into(), Value::Null);
            map.insert("endBinding".into(), Value::Null);
            map.insert("startArrowhead".into(), Value::Null);
            let head = if is_arrow {
                "arrow".into()
            } else {
                Value::Null
            };
            map.insert("endArrowhead".into(), head);
            if is_arrow {
                map.insert("elbowed".into(), false.into());
            }
        }
        self.push(json)
    }

    /// Writes a text. `id` is an existing text; otherwise a new one is made at
    /// `at` or inside of a container. An empty text is deleted.
    pub fn write_text(
        &mut self,
        id: Option<&str>,
        container: Option<&str>,
        at: Point,
        text: &str,
        style: &Style,
        measure: Measure,
    ) -> Option<String> {
        let id = match id {
            Some(id) => id.to_owned(),
            None if text.trim().is_empty() => return None,
            None => {
                let mut json = self.base(&Kind::Text, "text", Rect::default(), style);
                let family = &self.file.scene["appState"]["currentItemFontFamily"];
                let family = family.as_i64().unwrap_or(5);
                let is_inside = container.is_some();
                if let Some(map) = json.as_object_mut() {
                    map.insert("x".into(), number(at.x));
                    map.insert("y".into(), number(at.y));
                    map.insert("backgroundColor".into(), "transparent".into());
                    map.insert("strokeStyle".into(), "solid".into());
                    for key in ["text", "rawText"] {
                        map.insert(key.into(), "".into());
                    }
                    map.insert("fontSize".into(), number(style.font_size));
                    map.insert("fontFamily".into(), family.into());
                    let align = if is_inside { "center" } else { "left" };
                    map.insert("textAlign".into(), align.into());
                    let vertical = if is_inside { "middle" } else { "top" };
                    map.insert("verticalAlign".into(), vertical.into());
                    map.insert("containerId".into(), container.into());
                    map.insert("originalText".into(), "".into());
                    map.insert("autoResize".into(), true.into());
                    map.insert("lineHeight".into(), number(LINE_HEIGHT));
                }
                let id = json["id"].as_str().unwrap_or_default().to_owned();
                // Right above its shape.
                let position = container
                    .and_then(|c| self.items.iter().position(|item| item.view.id == c))
                    .map_or(self.items.len(), |ix| ix + 1);
                self.insert(position, json);
                if let Some(container) = container {
                    self.update(container, |map| link(map, &id, "text"));
                }
                id
            }
        };
        if text.trim().is_empty() {
            self.delete(&HashSet::from([id]));
            return None;
        }
        self.update(&id, |map| {
            map.insert("rawText".into(), text.into());
            map.insert("originalText".into(), text.into());
            map.insert("text".into(), text.into());
        });
        self.layout_text(&id, measure);
        Some(id)
    }

    /// Computes lines, size and position of a text after a change.
    fn layout_text(&mut self, id: &str, measure: Measure) {
        let Some(element) = self.get(id).cloned() else {
            return;
        };
        let Some(text) = element.text else { return };
        let json = self.items.iter().find(|item| item.view.id == id);
        let has_fixed_width = json.is_some_and(|item| item.json["autoResize"] == false);
        let container = text.container.as_deref().and_then(|c| self.get(c)).cloned();
        let measure_line = |line: &str| measure(line, text.size);
        let limit = match &container {
            Some(shape) if !shape.is_linear() => Some(text_space(&shape.kind, shape.rect).0),
            _ if has_fixed_width => Some(element.rect.w),
            _ => None,
        };
        let shown = match limit {
            Some(limit) => wrap(&text.source, limit, measure_line),
            None => text.source.clone(),
        };
        let lines = shown.split('\n');
        let widest = lines.clone().map(measure_line).fold(0., f64::max);
        let height = lines.count() as f64 * text.size * text.line_height;
        let width = if has_fixed_width && container.is_none() {
            element.rect.w
        } else {
            widest
        };
        let mut rect = Rect {
            w: width,
            h: height,
            ..element.rect
        };
        match &container {
            Some(line) if line.is_linear() => {
                let middle = line.label_point();
                rect.x = middle.x - width / 2.;
                rect.y = middle.y - height / 2.;
            }
            Some(shape) => {
                let mut outer = shape.rect;
                let space = text_space(&shape.kind, outer).1;
                if height > space {
                    // The shape grows so that the text fits.
                    let ratio = outer.h / (space + 2. * PADDING);
                    outer.h = (height + 2. * PADDING) * ratio;
                    self.update(&shape.id, |map| set_rect(map, outer));
                }
                let (w, h) = text_space(&shape.kind, outer);
                let center = outer.center();
                rect.x = match text.align.as_str() {
                    "left" => center.x - w / 2.,
                    "right" => center.x + w / 2. - width,
                    _ => center.x - width / 2.,
                };
                rect.y = match text.vertical.as_str() {
                    "top" => center.y - h / 2.,
                    "bottom" => center.y + h / 2. - height,
                    _ => center.y - height / 2.,
                };
            }
            // Text without a shape grows from its aligned side.
            None if element.rect.w > 0. => match text.align.as_str() {
                "center" => rect.x += (element.rect.w - width) / 2.,
                "right" => rect.x += element.rect.w - width,
                _ => {}
            },
            None => {}
        }
        self.update(id, |map| {
            map.insert("text".into(), shown.into());
            set_rect(map, rect);
        });
        if let Some(shape) = container.filter(|shape| !shape.is_linear()) {
            self.follow(&HashSet::from([shape.id]));
        }
    }

    /// Moves elements with everything that belongs to them.
    pub fn move_by(&mut self, ids: &HashSet<String>, by: Point) {
        let ids = self.with_texts(ids);
        self.release_ends(&ids);
        for id in &ids {
            self.translate(id, by);
        }
        self.follow(&ids);
    }

    fn translate(&mut self, id: &str, by: Point) {
        self.update(id, |map| {
            for (key, by) in [("x", by.x), ("y", by.y)] {
                let old = map.get(key).and_then(Value::as_f64).unwrap_or(0.);
                if by != 0. {
                    map.insert(key.into(), number(old + by));
                }
            }
        });
    }

    /// Selected arrows that leave their shape behind are no longer attached.
    fn release_ends(&mut self, ids: &HashSet<String>) {
        let lines: Vec<Element> = self
            .elements()
            .filter(|element| element.is_linear() && ids.contains(&element.id))
            .cloned()
            .collect();
        for line in lines {
            for (end, binding) in [(End::Start, &line.start), (End::End, &line.end)] {
                if binding.as_ref().is_some_and(|b| !ids.contains(&b.element)) {
                    self.bind(&line.id, end, None);
                }
            }
        }
    }

    /// Arrows follow shapes that have changed.
    fn follow(&mut self, changed: &HashSet<String>) {
        let lines: Vec<Element> = self
            .elements()
            .filter(|element| {
                let is_bound = |binding: &Option<Binding>| {
                    binding
                        .as_ref()
                        .is_some_and(|b| changed.contains(&b.element))
                };
                element.is_linear()
                    && !changed.contains(&element.id)
                    && (is_bound(&element.start) || is_bound(&element.end))
            })
            .cloned()
            .collect();
        for line in lines {
            self.reattach(&line);
        }
        for line in self.elements().cloned().collect::<Vec<_>>() {
            if line.is_linear()
                && let Some(label) = self.text_of(&line.id)
            {
                let (id, by) = (label.id.clone(), line.label_point() - label.rect.center());
                // Rounding must not move labels of arrows that did not change.
                if by.length() > 0.5 && !changed.contains(&id) {
                    self.translate(&id, by);
                }
            }
        }
    }

    /// Computes both ends of a line from its bindings.
    fn reattach(&mut self, line: &Element) {
        let shape = |binding: &Option<Binding>| {
            let binding = binding.clone()?;
            let outline = self.get(&binding.element)?.outline()?;
            Some((binding, outline))
        };
        let (start, end) = (shape(&line.start), shape(&line.end));
        let center = line.rect.center();
        let turned = line.points.iter().map(|p| p.rotated(center, line.angle));
        let mut points: Vec<Point> = turned.collect();
        let last = points.len() - 1;
        if points.len() == 2
            && let (Some((_, a)), Some((_, b))) = (&start, &end)
        {
            // Both ends depend on each other, start from a neutral direction.
            points = vec![a.rect.center(), b.rect.center()];
        }
        for _ in 0..200 {
            let old = points.clone();
            if let Some((binding, outline)) = &start {
                points[0] = binding::end_point(outline, binding, points[1]);
            }
            if let Some((binding, outline)) = &end {
                points[last] = binding::end_point(outline, binding, points[last - 1]);
            }
            let moved = old.iter().zip(&points).map(|(a, b)| a.distance(*b));
            if moved.fold(0., f64::max) < 1e-7 {
                break;
            }
        }
        if line.elbowed {
            points = elbow(points[0], points[last]);
        }
        self.update(&line.id, |map| {
            if line.angle != 0. {
                map.insert("angle".into(), 0.into());
            }
            set_points(map, &points);
        });
    }

    /// Changes one side of a binding together with the other one.
    fn bind(&mut self, line: &str, end: End, binding: Option<Binding>) {
        let Some(old) = self.get(line).cloned() else {
            return;
        };
        let (key, old_binding, other) = match end {
            End::Start => ("startBinding", old.start, old.end),
            End::End => ("endBinding", old.end, old.start),
        };
        let new_shape = binding.as_ref().map(|b| b.element.clone());
        if let Some(old) = old_binding.map(|b| b.element)
            && Some(&old) != new_shape.as_ref()
            && other.is_none_or(|b| b.element != old)
        {
            self.update(&old, |map| unlink(map, |id| id == line));
        }
        if let Some(shape) = &new_shape {
            self.update(shape, |map| link(map, line, "arrow"));
        }
        self.update(line, |map| {
            let value = binding.as_ref().map_or(Value::Null, binding_json);
            map.insert(key.into(), value);
        });
    }

    /// Moves one end of a line, optionally to a shape.
    pub fn set_end(&mut self, line: &str, end: End, to: Point, shape: Option<&str>) {
        let Some(element) = self.get(line).filter(|e| e.is_linear()).cloned() else {
            return;
        };
        let mut points = element.points.clone();
        let last = points.len() - 1;
        let (ix, neighbor) = match end {
            End::Start => (0, 1),
            End::End => (last, last - 1),
        };
        points[ix] = to;
        self.update(line, |map| set_points(map, &points));
        let other = match end {
            End::Start => element.end,
            End::End => element.start,
        };
        // Both ends on the same shape would not know where to point.
        let shape = shape.filter(|shape| other.is_none_or(|other| other.element != *shape));
        let outline = shape.and_then(|shape| self.get(shape)?.outline());
        let binding = match (shape, outline) {
            (Some(shape), Some(outline)) => {
                Some(binding::attach(shape, &outline, points[neighbor], to))
            }
            _ => None,
        };
        self.bind(line, end, binding);
        if let Some(line) = self.get(line).cloned() {
            self.reattach(&line);
        }
        self.follow(&HashSet::new());
    }

    /// Makes a line one that can be bent anywhere: without a rotation and
    /// without the right angles that Excalidraw would compute again.
    fn loosen(&mut self, line: &str) -> Option<Element> {
        let element = self.get(line).filter(|e| e.is_linear())?.clone();
        if element.angle != 0. {
            let center = element.rect.center();
            let points = element.points.iter();
            let points: Vec<_> = points.map(|p| p.rotated(center, element.angle)).collect();
            self.update(line, |map| {
                map.insert("angle".into(), 0.into());
                set_points(map, &points);
            });
        }
        if element.elbowed {
            self.update(line, |map| {
                map.insert("elbowed".into(), false.into());
                for key in ["fixedSegments", "startIsSpecial", "endIsSpecial"] {
                    if map.contains_key(key) {
                        map.insert(key.into(), Value::Null);
                    }
                }
            });
            // Ends of such arrows are attached in another way.
            let points = self.get(line)?.points.clone();
            let last = points.len() - 1;
            for (end, binding, tip, from) in [
                (End::Start, &element.start, points[0], points[1]),
                (End::End, &element.end, points[last], points[last - 1]),
            ] {
                let Some(shape) = binding.as_ref().map(|b| b.element.clone()) else {
                    continue;
                };
                if let Some(outline) = self.get(&shape).and_then(Element::outline) {
                    let binding = binding::attach(&shape, &outline, from, tip);
                    self.bind(line, end, Some(binding));
                }
            }
        }
        self.get(line).cloned()
    }

    fn bend(&mut self, line: &str, change: impl FnOnce(&mut Vec<Point>)) {
        let Some(element) = self.loosen(line) else {
            return;
        };
        let mut points = element.points;
        change(&mut points);
        self.update(line, |map| set_points(map, &points));
        if let Some(element) = self.get(line).cloned() {
            self.reattach(&element);
        }
        self.follow(&HashSet::new());
    }

    /// Bends a line in a new point behind the point `after`.
    pub fn insert_point(&mut self, line: &str, after: usize, at: Point) {
        self.bend(line, |points| {
            if after + 1 < points.len() {
                points.insert(after + 1, at);
            }
        });
    }

    /// Moves a point that is not at the end.
    pub fn move_point(&mut self, line: &str, ix: usize, to: Point) {
        self.bend(line, |points| {
            if (1..points.len().saturating_sub(1)).contains(&ix) {
                points[ix] = to;
            }
        });
    }

    /// Removes a point that is not at the end.
    pub fn remove_point(&mut self, line: &str, ix: usize) {
        self.bend(line, |points| {
            if (1..points.len().saturating_sub(1)).contains(&ix) {
                points.remove(ix);
            }
        });
    }

    /// Stretches elements as their common bounds change.
    pub fn resize(&mut self, ids: &HashSet<String>, from: Rect, to: Rect, measure: Measure) {
        let scale = |from: f64, to: f64| if from > 0. { to / from } else { 1. };
        let (sx, sy) = (scale(from.w, to.w), scale(from.h, to.h));
        let place = |p: Point| point(to.x + (p.x - from.x) * sx, to.y + (p.y - from.y) * sy);
        self.release_ends(ids);
        for id in ids {
            let Some(element) = self.get(id).cloned() else {
                continue;
            };
            if element.is_linear() {
                let points: Vec<_> = element.points.iter().map(|p| place(*p)).collect();
                self.update(id, |map| set_points(map, &points));
                continue;
            }
            let [a, _, b, _] = element.rect.corners();
            let rect = Rect::spanning(place(a), place(b));
            match element.text {
                Some(text) if text.container.is_none() => {
                    // Letters keep their proportions.
                    let size = (text.size * sy).max(4.);
                    self.update(id, |map| {
                        map.insert("fontSize".into(), number(size));
                        let ratio = size / text.size;
                        set_rect(
                            map,
                            Rect {
                                w: element.rect.w * ratio,
                                h: element.rect.h * ratio,
                                ..rect
                            },
                        );
                    });
                }
                Some(_) => {}
                None => self.update(id, |map| set_rect(map, rect)),
            }
        }
        for id in ids {
            if let Some(text) = self.text_of(id).map(|text| text.id.clone()) {
                self.layout_text(&text, measure);
            }
        }
        self.follow(ids);
    }

    /// Deletes elements with their texts; arrows between shapes stay.
    pub fn delete(&mut self, ids: &HashSet<String>) {
        let ids = self.with_texts(ids);
        for element in self.elements().cloned().collect::<Vec<_>>() {
            for (end, binding) in [(End::Start, &element.start), (End::End, &element.end)] {
                let is_released = binding.as_ref().is_some_and(|b| ids.contains(&b.element));
                if is_released && !ids.contains(&element.id) {
                    self.bind(&element.id, end, None);
                }
            }
        }
        let linked: Vec<String> = (self.items.iter())
            .filter(|item| links(&item.json).any(|(id, _)| ids.contains(id)))
            .map(|item| item.view.id.clone())
            .collect();
        for id in linked {
            self.update(&id, |map| unlink(map, |id| ids.contains(id)));
        }
        let count = self.items.len();
        self.items.retain(|item| !ids.contains(&item.view.id));
        if self.items.len() != count {
            self.revision += 1;
        }
    }

    pub fn style(&mut self, ids: &HashSet<String>, change: &Change, measure: Measure) {
        let all = self.with_texts(ids);
        for id in &all {
            let Some(element) = self.get(id).cloned() else {
                continue;
            };
            let is_text = element.kind == Kind::Text;
            let is_label = is_text && !ids.contains(id);
            let (key, value) = match change {
                Change::Stroke(color) => ("strokeColor", color.as_str().into()),
                Change::Fill(color) if !is_text => ("backgroundColor", color.as_str().into()),
                Change::Width(width) if !is_text => ("strokeWidth", number(*width)),
                Change::Dash(dash) if !is_text => ("strokeStyle", dash.as_str().into()),
                Change::FontSize(size) if is_text => ("fontSize", number(*size)),
                // Right-angled arrows have no curves.
                Change::Round(value)
                    if !is_text && !element.elbowed && element.is_round != *value =>
                {
                    ("roundness", roundness(&element.kind, *value))
                }
                Change::EndHead(head) if element.kind == Kind::Arrow => {
                    ("endArrowhead", head.as_deref().into())
                }
                Change::StartHead(head) if element.kind == Kind::Arrow => {
                    ("startArrowhead", head.as_deref().into())
                }
                _ => continue,
            };
            // The color of a shape is not the color of its text.
            if is_label && key == "strokeColor" {
                continue;
            }
            self.update(id, |map| {
                map.insert(key.into(), value);
            });
            if key == "fontSize" {
                self.layout_text(id, measure);
            }
        }
    }

    /// Changes the order of layers and indices of what has moved.
    pub fn reorder(&mut self, ids: &HashSet<String>, layer: Layer) {
        let ids = self.with_texts(ids);
        let is_moved = |item: &Item| ids.contains(&item.view.id);
        let old: Vec<String> = self.items.iter().map(|item| item.view.id.clone()).collect();
        match layer {
            Layer::Front => self.items.sort_by_key(is_moved),
            Layer::Back => self.items.sort_by_key(|item| !is_moved(item)),
            Layer::Forward => {
                for ix in (0..self.items.len().saturating_sub(1)).rev() {
                    if is_moved(&self.items[ix]) && !is_moved(&self.items[ix + 1]) {
                        self.items.swap(ix, ix + 1);
                    }
                }
            }
            Layer::Backward => {
                for ix in 1..self.items.len() {
                    if is_moved(&self.items[ix]) && !is_moved(&self.items[ix - 1]) {
                        self.items.swap(ix, ix - 1);
                    }
                }
            }
        }
        if self.items.iter().map(|item| &item.view.id).eq(&old) {
            return;
        }
        self.revision += 1;
        let key = |item: &Item| item.json["index"].as_str().map(str::to_owned);
        for ix in 0..self.items.len() {
            if !is_moved(&self.items[ix]) {
                continue;
            }
            let before = ix.checked_sub(1).and_then(|ix| key(&self.items[ix]));
            let next = self.items[ix + 1..].iter().find(|item| !is_moved(item));
            let index = order::between(before.as_deref(), next.and_then(key).as_deref());
            let id = self.items[ix].view.id.clone();
            self.update(&id, |map| {
                map.insert("index".into(), index.into());
            });
        }
    }

    // Copying.

    /// Text for the clipboard that Excalidraw understands.
    pub fn copy(&self, ids: &HashSet<String>) -> String {
        let ids = self.with_texts(ids);
        let copied = self.items.iter().filter(|item| ids.contains(&item.view.id));
        let elements: Vec<&Value> = copied.map(|item| &*item.json).collect();
        json!({ "type": "excalidraw/clipboard", "elements": elements, "files": {} }).to_string()
    }

    /// Inserts copied elements with new ids. `center` is where they should be;
    /// `None` puts them a little beside the original. Returns the new ones.
    pub fn paste(&mut self, clipboard: &str, center: Option<Point>) -> Option<HashSet<String>> {
        let clipboard: Value = serde_json::from_str(clipboard).ok()?;
        let kind = clipboard["type"].as_str()?;
        if !matches!(kind, "excalidraw/clipboard" | "excalidraw") {
            return None;
        }
        let elements: Vec<&Value> = clipboard["elements"]
            .as_array()?
            .iter()
            // Images would need their files.
            .filter(|json| Element::parse(json).is_editable())
            .collect();
        let views: Vec<Element> = elements.iter().map(|json| Element::parse(json)).collect();
        let around = views
            .iter()
            .map(Element::bounds)
            .reduce(|a, b| a.union(&b))?;
        let by = center.map_or(point(20., 20.), |center| center - around.center());
        let mut ids: HashMap<String, String> = HashMap::new();
        for view in &views {
            ids.insert(view.id.clone(), id_for(&view.kind));
            for group in &view.groups {
                ids.entry(group.clone()).or_insert_with(|| new_id(21));
            }
        }
        let new = |id: &Value| id.as_str().and_then(|id| ids.get(id)).cloned();
        let mut pasted = HashSet::new();
        for (json, view) in elements.into_iter().zip(&views) {
            let mut json = json.clone();
            let id = ids[&view.id].clone();
            json["id"] = id.clone().into();
            json["x"] = number(json["x"].as_f64().unwrap_or(0.) + by.x);
            json["y"] = number(json["y"].as_f64().unwrap_or(0.) + by.y);
            json["frameId"] = Value::Null;
            json["seed"] = seed();
            json["versionNonce"] = seed();
            json["updated"] = now().into();
            if let Some(groups) = json["groupIds"].as_array_mut() {
                groups.iter_mut().for_each(|g| *g = new(g).into());
            }
            if let Some(links) = json["boundElements"].as_array_mut() {
                links.retain_mut(|link| {
                    let id = new(&link["id"]);
                    link["id"] = id.clone().into();
                    id.is_some()
                });
            }
            for key in ["startBinding", "endBinding"] {
                if json[key].is_object() {
                    match new(&json[key]["elementId"]) {
                        Some(id) => json[key]["elementId"] = id.into(),
                        None => json[key] = Value::Null,
                    }
                }
            }
            if json["containerId"].is_string() {
                json["containerId"] = new(&json["containerId"]).into();
            }
            self.insert(self.items.len(), json);
            pasted.insert(id);
        }
        Some(pasted)
    }
}

/// A right-angled line between two points.
fn elbow(from: Point, to: Point) -> Vec<Point> {
    let d = to - from;
    if d.x.abs() < 1. || d.y.abs() < 1. {
        return vec![from, to];
    }
    if d.x.abs() >= d.y.abs() {
        let x = from.x + d.x / 2.;
        vec![from, point(x, from.y), point(x, to.y), to]
    } else {
        let y = from.y + d.y / 2.;
        vec![from, point(from.x, y), point(to.x, y), to]
    }
}

fn roundness(kind: &Kind, is_round: bool) -> Value {
    match kind {
        _ if !is_round => Value::Null,
        Kind::Shape(Form::Rectangle) => json!({ "type": 3 }),
        Kind::Text => Value::Null,
        _ => json!({ "type": 2 }),
    }
}

/// See `Scene::content`.
pub struct Content {
    file: DrawingFile,
    items: Vec<Item>,
}

impl Content {
    pub fn to_text(mut self) -> Result<String, FormatError> {
        let elements = self.items.iter().map(|item| (*item.json).clone());
        self.file.scene["elements"] = elements.collect();
        self.file.to_text()
    }
}
