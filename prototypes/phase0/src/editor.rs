use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    App, Bounds, ClipboardEntry, Context, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, Font, FontWeight, GlobalElementId, Hsla, Image,
    IntoElement, LayoutId, MouseButton, MouseDownEvent, Pixels, Point, Render, ShapedLine,
    SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div,
    fill, font, img, point, prelude::*, px, relative, rgb, size,
};
use unicode_segmentation::GraphemeCursor;

use crate::math::{self, Formula};
use crate::projection::{Kind, project};

actions!(
    phase0,
    [
        Left, Right, Up, Down, Home, End, Backspace, Enter, Paste, Quit
    ]
);

const BASE: u32 = 0x191724;
const TEXT: u32 = 0xe0def4;
const MUTED: u32 = 0x6e6a86;
const LOVE: u32 = 0xeb6f92;
const GOLD: u32 = 0xf6c177;
const FONT_SIZE: f32 = 18.;
/// KaTeX glyphs look small next to a sans-serif font.
const MATH_SCALE: f32 = 1.15;

const SAMPLE: &str = "\
# Nadpis se vzorcem $E = mc^2$
Účaří: Hx $\\mathrm{Hx}$ Hx, zlomek $\\frac{a}{b}$ a suma $\\sum_{i=1}^{n} x_i^2$ v textu.
## Druhá úroveň
Text s **tučným slovem** a **tučné s $\\alpha^2$ uvnitř**, příliš žluťoučký kůň úpěl ďábelské ódy, aby se řádek zalomil.
Chybný vzorec $\\frac{1$ zůstane jako zdroj.

Konec.";

type FormulaKey = (String, u32, u32);

pub struct Editor {
    pub focus: FocusHandle,
    text: String,
    cursor: usize,
    marked: Option<Range<usize>>,
    attachments: PathBuf,
    status: SharedString,
    pasted: Option<Arc<Image>>,
    formulas: HashMap<FormulaKey, Result<Formula, String>>,
    layout: Vec<Row>,
    bounds: Bounds<Pixels>,
}

enum Content {
    Text(Box<ShapedLine>),
    Math(Formula),
}

struct Token {
    source: Range<usize>,
    x: Pixels,
    width: Pixels,
    content: Content,
}

/// One visual row; `y` is the top edge, relative to the element.
struct Row {
    source: Range<usize>,
    y: Pixels,
    ascent: Pixels,
    descent: Pixels,
    tokens: Vec<Token>,
}

impl Row {
    fn height(&self) -> Pixels {
        self.ascent + self.descent
    }

    fn x_for_offset(&self, offset: usize) -> Pixels {
        let Some(token) = self.tokens.iter().rfind(|t| t.source.start <= offset) else {
            return px(0.);
        };
        match &token.content {
            Content::Text(line) => {
                token.x + line.x_for_index((offset - token.source.start).min(line.len()))
            }
            Content::Math(_) if offset == token.source.start => token.x,
            Content::Math(_) => token.x + token.width,
        }
    }

    fn offset_for_x(&self, x: Pixels) -> usize {
        for (ix, token) in self.tokens.iter().enumerate() {
            if x >= token.x + token.width && ix + 1 < self.tokens.len() {
                continue;
            }
            let inside = x - token.x;
            return match &token.content {
                Content::Text(line) => token.source.start + line.closest_index_for_x(inside),
                Content::Math(_) if inside < token.width / 2. => token.source.start,
                Content::Math(_) => token.source.end,
            };
        }
        self.source.start
    }
}

impl Editor {
    pub fn new(attachments: PathBuf, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: SAMPLE.into(),
            cursor: SAMPLE.len(),
            marked: None,
            attachments,
            status: "Šipky, psaní, klik; Ctrl+V vloží obrázek, Ctrl+Q konec".into(),
            pasted: None,
            formulas: HashMap::new(),
            layout: Vec::new(),
            bounds: Bounds::default(),
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.cursor = offset;
        self.marked = None;
        cx.notify();
    }

    fn previous(&self) -> usize {
        GraphemeCursor::new(self.cursor, self.text.len(), true)
            .prev_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    fn next(&self) -> usize {
        GraphemeCursor::new(self.cursor, self.text.len(), true)
            .next_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(self.text.len())
    }

    fn replace(&mut self, range: Range<usize>, new: &str, cx: &mut Context<Self>) {
        self.text.replace_range(range.clone(), new);
        self.move_to(range.start + new.len(), cx);
    }

    fn cursor_row(&self) -> usize {
        self.layout
            .iter()
            .rposition(|row| row.source.start <= self.cursor)
            .unwrap_or(0)
    }

    fn vertical(&mut self, delta: isize, cx: &mut Context<Self>) {
        let row = self.cursor_row();
        let Some(target) = row
            .checked_add_signed(delta)
            .and_then(|ix| self.layout.get(ix))
        else {
            return;
        };
        let offset = target.offset_for_x(self.layout[row].x_for_offset(self.cursor));
        self.move_to(offset, cx);
    }

    fn click(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(offset) = self.offset_at(event.position) {
            self.move_to(offset, cx);
        }
    }

    fn offset_at(&self, position: Point<Pixels>) -> Option<usize> {
        let local = position - self.bounds.origin;
        let row = self
            .layout
            .iter()
            .find(|row| local.y < row.y + row.height())
            .or(self.layout.last())?;
        Some(row.offset_for_x(local.x))
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            self.status = "Schránka je prázdná".into();
            return cx.notify();
        };
        let image = item.entries.iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(image.clone()),
            _ => None,
        });
        let cursor = self.cursor;
        if let Some(image) = image {
            // The real application converts other formats to PNG.
            let extension = image.format.mime_type().rsplit('/').next().unwrap_or("png");
            let name = format!(
                "Pasted image {}.{extension}",
                jiff::Zoned::now().strftime("%Y%m%d%H%M%S")
            );
            match write_atomically(&self.attachments, &name, &image.bytes) {
                Ok(()) => {
                    self.status = format!(
                        "Uloženo: {name} ({}, {} B)",
                        image.format.mime_type(),
                        image.bytes.len()
                    )
                    .into();
                    self.pasted = Some(Arc::new(image));
                    self.replace(cursor..cursor, &format!("![[{name}]]"), cx);
                }
                Err(error) => self.status = format!("Obrázek nejde uložit: {error}").into(),
            }
        } else if let Some(text) = item.text() {
            self.replace(cursor..cursor, &text, cx);
        }
        cx.notify();
    }

    fn formula(&mut self, latex: &str, em: f32, color: u32) -> Result<Formula, String> {
        self.formulas
            .entry((latex.to_string(), em.to_bits(), color))
            .or_insert_with(|| math::render(latex, em, rgb(color)))
            .clone()
    }

    fn lay_out(&mut self, width: Pixels, window: &mut Window) -> Vec<Row> {
        let scale = window.scale_factor();
        let text = self.text.clone();
        let mut rows = Vec::new();
        let mut y = px(0.);
        let mut start = 0;
        for line in text.split('\n') {
            let cursor = (start..=start + line.len())
                .contains(&self.cursor)
                .then(|| self.cursor - start);
            let projected = project(line, cursor);
            let heading = projected.heading;
            let font_size = FONT_SIZE * [1., 1.8, 1.45, 1.25, 1.15, 1.1, 1.05][heading];

            let mut tokens = Vec::new();
            for piece in projected.pieces {
                let source = &line[piece.source.clone()];
                let (color, bold) = match piece.kind {
                    Kind::Hidden => continue,
                    Kind::Marker => (MUTED, heading > 0),
                    Kind::Text { bold } => (TEXT, bold || heading > 0),
                    Kind::Math => {
                        let latex = &source[1..source.len() - 1];
                        let em = font_size * MATH_SCALE * scale;
                        if let Ok(formula) = self.formula(latex, em, TEXT) {
                            tokens.push(Token {
                                source: start + piece.source.start..start + piece.source.end,
                                x: px(0.),
                                width: px(formula.width as f32 / scale),
                                content: Content::Math(formula),
                            });
                            continue;
                        }
                        (LOVE, false)
                    }
                };
                let mut at = start + piece.source.start;
                for word in source.split_inclusive(' ') {
                    let range = at..at + word.len();
                    at = range.end;
                    let shaped = self.shape(word, &range, font_size, color, bold, window);
                    tokens.push(Token {
                        source: range,
                        x: px(0.),
                        width: shaped.width,
                        content: Content::Text(Box::new(shaped)),
                    });
                }
            }

            let strut = self.shape("x", &(0..0), font_size, TEXT, heading > 0, window);
            let leading = px(font_size * 0.2);
            let new_row = |source: Range<usize>| Row {
                source,
                y: px(0.),
                ascent: strut.ascent + leading,
                descent: strut.descent + leading,
                tokens: Vec::new(),
            };
            let mut row = new_row(start..start + line.len());
            let mut x = px(0.);
            for mut token in tokens {
                if x > px(0.) && x + token.width > width {
                    row.source.end = token.source.start;
                    let next = new_row(token.source.start..start + line.len());
                    finish(&mut rows, std::mem::replace(&mut row, next), &mut y, scale);
                    x = px(0.);
                }
                if let Content::Math(formula) = &token.content {
                    row.ascent = row.ascent.max(px(formula.ascent as f32 / scale));
                    row.descent = row.descent.max(px(formula.descent as f32 / scale));
                }
                token.x = x;
                x += token.width;
                row.tokens.push(token);
            }
            finish(&mut rows, row, &mut y, scale);
            start += line.len() + 1;
        }
        rows
    }

    fn shape(
        &self,
        word: &str,
        source: &Range<usize>,
        font_size: f32,
        color: u32,
        bold: bool,
        window: &Window,
    ) -> ShapedLine {
        let marked = self
            .marked
            .as_ref()
            .is_some_and(|m| m.start < source.end && source.start < m.end);
        let color: Hsla = rgb(color).into();
        let base = font("DejaVu Sans");
        let run = TextRun {
            len: word.len(),
            font: Font {
                weight: if bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                },
                ..base
            },
            color,
            background_color: None,
            underline: marked.then_some(UnderlineStyle {
                color: Some(color),
                thickness: px(1.),
                wavy: false,
            }),
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(word.to_string().into(), px(font_size), &[run], None)
    }

    fn to_utf16(&self, offset: usize) -> usize {
        self.text[..offset].encode_utf16().count()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut units = 0;
        for (ix, c) in self.text.char_indices() {
            if units >= offset {
                return ix;
            }
            units += c.len_utf16();
        }
        self.text.len()
    }

    fn input_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|r| self.offset_from_utf16(r.start)..self.offset_from_utf16(r.end))
            .or(self.marked.clone())
            .unwrap_or(self.cursor..self.cursor)
    }
}

/// Snaps the baseline to a device pixel, so text and formulas share it exactly.
fn finish(rows: &mut Vec<Row>, mut row: Row, y: &mut Pixels, scale: f32) {
    let snap = |value: Pixels| px((f32::from(value) * scale).ceil() / scale);
    row.ascent = snap(row.ascent);
    row.descent = snap(row.descent);
    row.y = *y;
    *y += row.height();
    rows.push(row);
}

fn write_atomically(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let temporary = dir.join(format!(".{name}.tmp"));
    let mut file = fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&temporary, dir.join(name))
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end);
        adjusted.replace(self.to_utf16(range.start)..self.to_utf16(range.end));
        Some(self.text[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let cursor = self.to_utf16(self.cursor);
        Some(UTF16Selection {
            range: cursor..cursor,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.marked.as_ref()?;
        Some(self.to_utf16(marked.start)..self.to_utf16(marked.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.input_range(range);
        self.replace(range, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.input_range(range);
        let start = range.start;
        self.replace(range, text, cx);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let offset = self.offset_from_utf16(range.start);
        let row = self.layout.iter().rfind(|row| row.source.start <= offset)?;
        let origin = bounds.origin + point(row.x_for_offset(offset), row.y);
        Some(Bounds::new(origin, size(px(1.), row.height())))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.offset_at(position).map(|offset| self.to_utf16(offset))
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BASE))
            .text_color(rgb(TEXT))
            .font_family("DejaVu Sans")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Left, _, cx| this.move_to(this.previous(), cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.move_to(this.next(), cx)))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.vertical(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.vertical(1, cx)))
            .on_action(cx.listener(|this, _: &Home, _, cx| {
                let start = this.text[..this.cursor].rfind('\n').map_or(0, |ix| ix + 1);
                this.move_to(start, cx)
            }))
            .on_action(cx.listener(|this, _: &End, _, cx| {
                let rest = &this.text[this.cursor..];
                let end = this.cursor + rest.find('\n').unwrap_or(rest.len());
                this.move_to(end, cx)
            }))
            .on_action(cx.listener(|this, _: &Backspace, _, cx| {
                this.replace(this.previous()..this.cursor, "", cx)
            }))
            .on_action(cx.listener(|this, _: &Enter, _, cx| {
                this.replace(this.cursor..this.cursor, "\n", cx)
            }))
            .on_action(cx.listener(Self::paste))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::click))
            .child(div().flex_1().p_6().child(EditorElement(cx.entity())))
            .children(
                self.pasted
                    .clone()
                    .map(|image| div().px_6().child(img(image).h(px(120.)))),
            )
            .child(
                div()
                    .px_6()
                    .py_2()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(self.status.clone()),
            )
    }
}

struct EditorElement(Entity<Editor>);

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.update(cx, |editor, _| {
            editor.layout = editor.lay_out(bounds.size.width, window);
            editor.bounds = bounds;
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let scale = window.scale_factor();
        let rows = self
            .0
            .update(cx, |editor, _| std::mem::take(&mut editor.layout));
        for row in &rows {
            let baseline = bounds.origin.y + row.y + row.ascent;
            for token in &row.tokens {
                let x = bounds.origin.x + token.x;
                let result = match &token.content {
                    Content::Text(line) => line.paint(
                        point(x, baseline - line.ascent),
                        line.ascent + line.descent,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    ),
                    Content::Math(formula) => {
                        let snapped = px((f32::from(x) * scale).round() / scale);
                        let logical = |pixels: u32| px(pixels as f32 / scale);
                        let origin = point(snapped, baseline - logical(formula.ascent));
                        let area = Bounds::new(
                            origin,
                            size(
                                logical(formula.width),
                                logical(formula.ascent + formula.descent),
                            ),
                        );
                        window.paint_image(
                            area,
                            area,
                            Default::default(),
                            formula.image.clone(),
                            0,
                            false,
                        )
                    }
                };
                if let Err(error) = result {
                    eprintln!("paint failed: {error:#}");
                }
            }
        }
        self.0.update(cx, |editor, _| editor.layout = rows);

        let editor = self.0.read(cx);
        if focus.is_focused(window)
            && let Some(row) = editor.layout.get(editor.cursor_row())
        {
            let origin = bounds.origin + point(row.x_for_offset(editor.cursor), row.y);
            window.paint_quad(fill(
                Bounds::new(origin, size(px(2.), row.height())),
                rgb(GOLD),
            ));
        }
    }
}
