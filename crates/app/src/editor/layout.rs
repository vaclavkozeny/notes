//! Visual layout of a single source line: wrapping, styles and hit testing.
//! All offsets are relative to the line, so a layout stays valid while other
//! lines change.

use std::borrow::Cow;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Font, FontStyle, FontWeight, Hsla, Pixels, RenderImage, ShapedLine, SharedString,
    StrikethroughStyle, TextRun, UnderlineStyle, Window, font, px,
};
use markdown::blocks::{CalloutKind, Role};
use markdown::math::breaks;
use markdown::preview::{Kind, Piece, Projection, Style, Target, Token, View};
use markdown::table::Align;
use notes_core::config::Config;
use notes_core::links::LinkKind;

use crate::code::LineColors;
use crate::math::Formula;
use crate::media::{Media, PictureState, natural_width};
use crate::theme::{self, color};

pub const LINE_HEIGHT: f32 = 1.55;
const TAB_WIDTH: f32 = 4.;
/// Formulas look small next to a sans-serif font in the same size.
const MATH_SCALE: f32 = 1.15;
const CODE_SCALE: f32 = 0.92;

#[derive(Debug, Clone, PartialEq)]
pub struct Fonts {
    pub text: SharedString,
    pub code: SharedString,
    pub size: f32,
    pub look: Look,
}

/// Colors and sizes that can be chosen; no color is the one of the theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// Size next to the text and color by the level.
    pub headings: [(f32, Option<u32>); 6],
    pub bold: Option<u32>,
    pub italic: Option<u32>,
    pub text: Option<u32>,
    pub background: Option<u32>,
    /// Size of formulas next to the usual one.
    pub math: f32,
}

impl Look {
    pub fn new(config: &Config) -> Self {
        let style = &config.style;
        let percent = |value: u64| value.clamp(50, 400) as f32 / 100.;
        let headings = style.headings();
        Self {
            headings: headings.map(|(size, color)| (percent(size), theme::named_color(color))),
            bold: theme::named_color(&style.bold),
            italic: theme::named_color(&style.italic),
            text: None,
            background: theme::named_color(&style.background),
            math: percent(config.math.scale),
        }
    }
}

impl Default for Look {
    fn default() -> Self {
        Self::new(&Config::default())
    }
}

/// A rendered row of a table.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TableRow {
    pub aligns: Rc<[Align]>,
    /// Without the space around the content.
    pub widths: Rc<[u16]>,
    pub is_header: bool,
}

/// First line of a callout drawn as a box.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Title {
    pub kind: CalloutKind,
    /// Shown when the callout has no title of its own.
    pub name: String,
    pub folded: Option<bool>,
}

/// Everything besides the text that decides how a line looks. All sizes are
/// in logical pixels.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Spec {
    pub role: Role,
    pub prefix: usize,
    pub view: View,
    pub left: u16,
    pub right: u16,
    pub above: u16,
    pub below: u16,
    /// Takes no space at all.
    pub collapsed: bool,
    pub title: Option<Title>,
    /// Display formula drawn instead of the text or below it.
    pub formula: Option<Rc<str>>,
    pub formula_replaces: bool,
    /// Language shown in place of a hidden opening fence.
    pub label: Option<String>,
    pub colors: LineColors,
    pub table: Option<TableRow>,
}

pub enum Content {
    Text(Box<ShapedLine>),
    /// Text that is not in the source, such as a bullet.
    Label(Box<ShapedLine>),
    Tab,
    Checkbox(bool),
    Bullet,
    Rule,
    Image {
        image: Arc<RenderImage>,
        height: Pixels,
    },
}

pub struct Fragment {
    pub source: Range<usize>,
    pub x: Pixels,
    pub width: Pixels,
    /// Space needed above and below the baseline by images.
    ascent: Pixels,
    descent: Pixels,
    pub background: Option<Hsla>,
    pub content: Content,
}

pub struct Row {
    pub source: Range<usize>,
    pub fragments: Vec<Fragment>,
    /// From the top of the line.
    pub top: Pixels,
    pub height: Pixels,
    /// From the top of the row.
    pub baseline: Pixels,
    /// Where an empty row starts.
    left: Pixels,
}

/// Formula shown below the source while it is edited.
pub struct Below {
    pub image: Arc<RenderImage>,
    pub x: Pixels,
    pub top: Pixels,
    pub width: Pixels,
    pub height: Pixels,
}

/// Lines of a table around one of its rows, from the top left of the line.
pub struct Grid {
    pub edges: Vec<Pixels>,
    pub top: Pixels,
    pub bottom: Pixels,
    pub is_header: bool,
}

pub struct LineLayout {
    /// Never empty. A row of a table has a single one, the text is in `cells`.
    pub rows: Vec<Row>,
    pub cells: Vec<Vec<Row>>,
    pub grid: Option<Grid>,
    pub height: Pixels,
    /// Height of a row without images and its part above the baseline.
    pub text_height: Pixels,
    pub text_baseline: Pixels,
    pub links: Vec<(Range<usize>, Target)>,
    pub title: Option<Title>,
    pub below: Option<Below>,
    /// Waits for a picture, so it must not be cached.
    pub pending: bool,
}

impl LineLayout {
    /// Rows of a cell, or of the whole line without cells.
    pub fn rows_in(&self, cell: Option<usize>) -> &[Row] {
        cell.and_then(|ix| self.cells.get(ix)).unwrap_or(&self.rows)
    }

    /// The cell with `offset`; places between cells belong to the next one.
    pub fn cell_of(&self, offset: usize) -> Option<usize> {
        let is_before = |cell: &Vec<Row>| cell.last().is_some_and(|row| offset <= row.source.end);
        let found = self.cells.iter().position(is_before);
        found.or(self.cells.len().checked_sub(1))
    }

    pub fn cell_at(&self, x: Pixels) -> Option<usize> {
        let edges = self.grid.iter().flat_map(|grid| &grid.edges);
        let column = edges.skip(1).filter(|edge| **edge <= x).count();
        Some(column.min(self.cells.len().checked_sub(1)?))
    }

    /// The cell and its row containing `offset`; a wrap position belongs to
    /// the next row.
    pub fn row_of(&self, offset: usize) -> (Option<usize>, usize) {
        let cell = self.cell_of(offset);
        let mut rows = self.rows_in(cell).iter();
        (
            cell,
            rows.rposition(|row| row.source.start <= offset)
                .unwrap_or(0),
        )
    }

    /// Rows of text: of the whole line, or of its cells.
    pub fn parts(&self) -> impl Iterator<Item = &[Row]> {
        let whole = self.cells.is_empty().then_some(self.rows.as_slice());
        whole
            .into_iter()
            .chain(self.cells.iter().map(Vec::as_slice))
    }

    /// The row under a place and whether it is the last one there.
    pub fn row_at(&self, x: Pixels, y: Pixels) -> (&Row, bool) {
        let rows = self.rows_in(self.cell_at(x));
        let ix = rows.iter().position(|row| y < row.top + row.height);
        let ix = ix.unwrap_or(rows.len() - 1);
        (&rows[ix], ix + 1 == rows.len())
    }

    /// Top and height of the cursor in a row, from the top of the line.
    pub fn cursor(&self, row: &Row) -> (Pixels, Pixels) {
        let top = row.top + row.baseline - self.text_baseline;
        (top, self.text_height)
    }
}

impl Fragment {
    pub fn ascent(&self) -> Pixels {
        self.ascent
    }
}

impl Row {
    pub fn left(&self) -> Pixels {
        self.left
    }

    pub fn x_for_offset(&self, offset: usize) -> Pixels {
        let Some(fragment) = self.fragments.iter().rfind(|f| f.source.start <= offset) else {
            return self.fragments.first().map_or(self.left, |f| f.x);
        };
        match &fragment.content {
            Content::Text(line) => {
                fragment.x + line.x_for_index((offset - fragment.source.start).min(line.len()))
            }
            _ if offset == fragment.source.start => fragment.x,
            _ => fragment.x + fragment.width,
        }
    }

    pub fn offset_for_x(&self, x: Pixels) -> usize {
        let Some(last) = self.fragments.last() else {
            return self.source.start;
        };
        let fragment = self
            .fragments
            .iter()
            .find(|f| x < f.x + f.width)
            .unwrap_or(last);
        let inside = x - fragment.x;
        match &fragment.content {
            Content::Text(line) => fragment.source.start + line.closest_index_for_x(inside),
            _ if inside < fragment.width / 2. => fragment.source.start,
            _ => fragment.source.end,
        }
    }

    /// The fragment exactly at `x`.
    pub fn fragment_at(&self, x: Pixels) -> Option<&Fragment> {
        self.fragments
            .iter()
            .find(|f| f.x <= x && x < f.x + f.width)
    }
}

/// What a layout needs from its surroundings.
pub struct Env<'a> {
    pub fonts: &'a Fonts,
    pub media: &'a Media,
    /// The note, links are relative to it.
    pub source: &'a Path,
    /// `None` for a single row without wrapping.
    pub width: Option<Pixels>,
    pub window: &'a Window,
}

struct Builder<'a> {
    env: &'a Env<'a>,
    text: &'a str,
    spec: &'a Spec,
    size: Pixels,
    marked: Option<Range<usize>>,
    /// Where the laid out part of the text ends.
    end: usize,
    space: Pixels,
    /// Part of the default row above and below the baseline.
    above: Pixels,
    below: Pixels,
    max: Pixels,
    rows: Vec<Row>,
    row: Row,
    x: Pixels,
    /// Start of the following rows.
    indent: Pixels,
    y: Pixels,
    pending: bool,
}

pub fn lay_out(
    text: &str,
    projection: Projection,
    spec: &Spec,
    marked: Option<Range<usize>>,
    env: &Env,
) -> LineLayout {
    let heading = projection.pieces.iter().map(|piece| piece.style.heading);
    let heading = heading.max().unwrap_or(0) as usize;
    let headings = &env.fonts.look.headings;
    let scale = heading.checked_sub(1).map_or(1., |ix| headings[ix].0);
    let left = px(spec.left as f32);
    let max = env.width.map_or(Pixels::MAX, |w| w - px(spec.right as f32));
    let size = px(env.fonts.size * scale);
    let mut builder = Builder::new(text, spec, env, 0..text.len(), left..max, size);
    builder.marked = marked;
    let height = builder.above + builder.below;

    let fence = matches!(spec.role, Role::FenceOpen | Role::FenceClose);
    let mut below = None;
    if spec.collapsed {
        builder.fixed_row(px(0.));
        builder.y = px(0.);
    } else if fence && spec.view.live && !spec.view.block_revealed {
        builder.hidden_fence();
    } else if let Some(latex) = spec.formula.as_ref().filter(|_| spec.formula_replaces) {
        builder.display_formula(latex, &projection.pieces);
    } else {
        for piece in &projection.pieces {
            if projection.hang == Some(piece.range.start) {
                builder.hang();
            }
            builder.piece(piece);
        }
        builder.title_name();
        builder.finish_row();
        if let Some(latex) = &spec.formula {
            below = builder.formula_below(latex);
        }
    }
    if !spec.collapsed {
        builder.y += px(spec.below as f32);
    }
    LineLayout {
        height: builder.y,
        text_height: height,
        text_baseline: builder.above,
        links: projection.links,
        title: spec.title.clone().filter(|_| !spec.collapsed),
        below,
        pending: builder.pending,
        rows: builder.rows,
        cells: Vec::new(),
        grid: None,
    }
}

/// Space around the content of a cell.
pub const CELL_SIDE: f32 = 10.;
const CELL_ABOVE: f32 = 4.;

/// Cells as `markdown::preview::project_cells` returns them.
type Cells = Vec<(Range<usize>, Projection)>;

pub fn lay_out_table(
    text: &str,
    cells: Cells,
    spec: &Spec,
    table: &TableRow,
    env: &Env,
) -> LineLayout {
    let size = px(env.fonts.size);
    let top = px(spec.above as f32);
    let mut edges = vec![px(spec.left as f32)];
    let mut rows = Vec::new();
    let mut links = Vec::new();
    let (mut bottom, mut pending) = (top, false);
    let mut cells = cells.into_iter();
    for (width, align) in table.widths.iter().zip(&*table.aligns) {
        let end = || (text.len()..text.len(), Projection::default());
        let (range, projection) = cells.next().unwrap_or_else(end);
        let left = edges[edges.len() - 1] + px(CELL_SIDE);
        let right = left + px(*width as f32);
        let mut builder = Builder::new(text, spec, env, range, left..right, size);
        builder.y = top + px(CELL_ABOVE);
        builder.cell(&projection.pieces);
        bottom = bottom.max(builder.y + px(CELL_ABOVE));
        pending |= builder.pending;
        for row in &mut builder.rows {
            let used = row.fragments.last().map_or(left, |f| f.x + f.width);
            let free = (right - used).max(px(0.));
            let shift = match align {
                Align::Left => px(0.),
                Align::Center => free / 2.,
                Align::Right => free,
            };
            row.left += shift;
            row.fragments.iter_mut().for_each(|f| f.x += shift);
        }
        rows.push(builder.rows);
        links.extend(projection.links);
        edges.push(right + px(CELL_SIDE));
    }
    let strut = Builder::new(text, spec, env, 0..0, px(0.)..px(1.), size);
    LineLayout {
        rows: vec![Row {
            source: 0..text.len(),
            fragments: Vec::new(),
            top,
            height: bottom - top,
            baseline: px(CELL_ABOVE) + strut.above,
            left: edges[0],
        }],
        cells: rows,
        height: bottom + px(spec.below as f32),
        text_height: strut.above + strut.below,
        text_baseline: strut.above,
        grid: Some(Grid {
            edges,
            top,
            bottom,
            is_header: table.is_header,
        }),
        links,
        title: None,
        below: None,
        pending,
    }
}

/// Widths of columns for the given rows. Wide ones are narrowed so that the
/// table fits, but words stay whole as long as possible.
pub fn column_widths<'a>(
    rows: impl Iterator<Item = (&'a str, Cells)>,
    count: usize,
    available: Pixels,
    env: &Env,
) -> Vec<u16> {
    let spec = Spec::default();
    let mut widths = vec![(16_f32, 16_f32); count];
    let room = (f32::from(available) - 2. * CELL_SIDE * count as f32).max(count as f32 * 16.);
    for (text, cells) in rows {
        for ((range, projection), (widest, word)) in cells.into_iter().zip(&mut widths) {
            let size = px(env.fonts.size);
            let mut builder = Builder::new(text, &spec, env, range, px(0.)..px(room), size);
            builder.cell(&projection.pieces);
            for row in &builder.rows {
                for fragment in &row.fragments {
                    *word = word.max(fragment.width.into());
                    *widest = widest.max((fragment.x + fragment.width).into());
                }
            }
        }
    }
    let wanted = |(widest, _): &(f32, f32)| widest.ceil() + 1.;
    let total: f32 = widths.iter().map(wanted).sum();
    if total <= room {
        return widths.iter().map(|w| wanted(w) as u16).collect();
    }
    // A single long word does not push the others away.
    let limit = (room / count as f32).max(room / 3.);
    let least = |(_, word): &(f32, f32)| (word.ceil() + 1.).min(limit);
    let smallest: f32 = widths.iter().map(least).sum();
    let share = |width: &(f32, f32)| {
        if smallest >= room {
            least(width) * room / smallest
        } else {
            let rest = (room - smallest) / (total - smallest);
            least(width) + (wanted(width) - least(width)) * rest
        }
    };
    widths.iter().map(|w| share(w) as u16).collect()
}

impl<'a> Builder<'a> {
    /// Text goes from the start of `room` to its end.
    fn new(
        text: &'a str,
        spec: &'a Spec,
        env: &'a Env<'a>,
        source: Range<usize>,
        room: Range<Pixels>,
        size: Pixels,
    ) -> Self {
        let mut builder = Self {
            env,
            text,
            spec,
            size,
            marked: None,
            end: source.end,
            space: px(0.),
            above: px(0.),
            below: px(0.),
            max: room.end,
            rows: Vec::new(),
            row: Row {
                source,
                fragments: Vec::new(),
                top: px(0.),
                height: px(0.),
                baseline: px(0.),
                left: room.start,
            },
            x: room.start,
            indent: room.start,
            y: px(spec.above as f32),
            pending: false,
        };
        let strut = builder.shape_text("x", &Style::default(), None);
        let height = builder.snap(size * LINE_HEIGHT);
        builder.above = ((height - strut.ascent - strut.descent) / 2. + strut.ascent).round();
        builder.below = height - builder.above;
        builder.space = strut.width;
        builder
    }

    fn cell(&mut self, pieces: &[Piece]) {
        for piece in pieces {
            self.piece(piece);
        }
        self.finish_row();
    }

    fn scale(&self) -> f32 {
        self.env.window.scale_factor()
    }

    /// Rounds up to whole device pixels.
    fn snap(&self, value: Pixels) -> Pixels {
        let scale = self.scale();
        px((f32::from(value) * scale).ceil() / scale)
    }

    fn shape_text(&self, text: &str, style: &Style, color: Option<Hsla>) -> ShapedLine {
        let color = color.unwrap_or_else(|| self.color(style));
        self.shape(text, &[(text.len(), color)], style, false)
    }

    fn color(&self, style: &Style) -> Hsla {
        match &self.spec.title {
            Some(title) if style.token == Token::Text => color(theme::callout(title.kind).0),
            _ if self.spec.role == Role::Code => color(theme::TEXT),
            _ if style.token == Token::Text && !style.strike => {
                let look = &self.env.fonts.look;
                let level = (style.heading as usize).checked_sub(1);
                let heading = level.and_then(|ix| look.headings[ix].1);
                let bold = look.bold.filter(|_| style.bold);
                let italic = look.italic.filter(|_| style.italic);
                let chosen = heading.or(bold).or(italic).or(look.text);
                color(chosen.unwrap_or(theme::TEXT))
            }
            _ => theme::syntax(style),
        }
    }

    fn shape(
        &self,
        text: &str,
        colors: &[(usize, Hsla)],
        style: &Style,
        marked: bool,
    ) -> ShapedLine {
        let fonts = self.env.fonts;
        let is_code = matches!(
            style.token,
            Token::Code | Token::Math | Token::Frontmatter | Token::Html | Token::Table
        );
        let family = if is_code { &fonts.code } else { &fonts.text };
        let size = if is_code {
            self.size * CODE_SCALE
        } else {
            self.size
        };
        let font = Font {
            weight: if style.bold || style.heading > 0 {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            style: if style.italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            ..font(family.clone())
        };
        let runs: Vec<_> = colors
            .iter()
            .map(|(len, color)| TextRun {
                len: *len,
                font: font.clone(),
                color: *color,
                background_color: None,
                underline: marked.then_some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(*color),
                    wavy: false,
                }),
                strikethrough: style.strike.then_some(StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(*color),
                }),
            })
            .collect();
        self.env
            .window
            .text_system()
            .shape_line(text.to_owned().into(), size, &runs, None)
    }

    /// Shapes a part of the source, in code with more colors.
    fn shape_source(&self, range: Range<usize>, style: &Style, color: Option<Hsla>) -> ShapedLine {
        let base = color.unwrap_or_else(|| self.color(style));
        let mut colors = Vec::new();
        let mut at = range.start;
        if self.spec.role == Role::Code {
            for (span, kind) in &self.spec.colors {
                let start = (span.start + self.spec.prefix).clamp(at, range.end);
                let end = (span.end + self.spec.prefix).clamp(start, range.end);
                let whole = self.text.is_char_boundary(start) && self.text.is_char_boundary(end);
                if start < end && whole {
                    colors.push((start - at, base));
                    colors.push((end - start, theme::code(*kind)));
                    at = end;
                }
            }
        }
        colors.push((range.end - at, base));
        colors.retain(|(len, _)| *len > 0);
        let marked = self
            .marked
            .as_ref()
            .is_some_and(|m| m.start < range.end && range.start < m.end);
        self.shape(&self.text[range], &colors, style, marked)
    }

    fn piece(&mut self, piece: &Piece) {
        let source = piece.range.clone();
        match &piece.kind {
            Kind::Text => self.words(source, &piece.style, None),
            Kind::Hidden => {}
            Kind::Bullet => {
                let width = self.space * 2.;
                self.replaced(source, width, Content::Bullet);
            }
            Kind::Checkbox(done) => {
                let width = self.size * 1.5;
                self.replaced(source, width, Content::Checkbox(*done));
            }
            Kind::Rule => {
                let width = (self.max - self.x).max(px(1.));
                self.replaced(source, width, Content::Rule);
            }
            Kind::Math { latex, display } => {
                if !display && self.long_formula(&source, latex.clone()) {
                    return;
                }
                let latex = self.latex(latex.clone());
                match self.formula(&latex, *display) {
                    Some(formula) => {
                        let alone = (self.row.fragments.is_empty() && self.rows.is_empty())
                            && self.text[source.end..].trim().is_empty();
                        if *display && alone {
                            self.x += ((self.max - self.x - self.logical(formula.width)) / 2.)
                                .max(px(0.));
                        }
                        self.image(source, &formula);
                    }
                    None => self.words(source, &piece.style, Some(color(theme::LOVE))),
                }
            }
            Kind::Image { target, width } => self.picture(source, target.clone(), *width),
        }
    }

    fn logical(&self, device: u32) -> Pixels {
        px(device as f32 / self.scale())
    }

    /// Pipes in tables are written with a backslash.
    fn latex(&self, range: Range<usize>) -> Cow<'a, str> {
        let latex = &self.text[range];
        match &self.spec.table {
            Some(_) => latex.replace("\\|", "|").into(),
            None => latex.into(),
        }
    }

    fn full_formula(&self, latex: &str, display: bool) -> Option<(Formula, f32, Hsla)> {
        let em = f32::from(self.size) * MATH_SCALE * self.env.fonts.look.math * self.scale();
        let color = match &self.spec.title {
            Some(_) => self.color(&Style::default()),
            None => color(theme::TEXT),
        };
        let formula = self.env.media.formula(latex, em, display, color).ok()?;
        Some((formula, em, color))
    }

    /// Divides a formula wider than a whole row after its signs, so that it
    /// stays as big as the others.
    fn long_formula(&mut self, source: &Range<usize>, range: Range<usize>) -> bool {
        let latex = &self.text[range.clone()];
        let room = self.max - self.indent;
        let whole = self.full_formula(&self.latex(range.clone()), false);
        if whole.is_none_or(|(formula, ..)| self.logical(formula.width) <= room) {
            return false;
        }
        let ends = breaks(latex);
        if ends.is_empty() {
            return false;
        }
        let mut parts = Vec::new();
        let (mut from, mut at) = (range.start, source.start);
        for end in ends.iter().map(|end| range.start + end) {
            // The empty group keeps the space behind the sign.
            let latex = format!("{}{{}}", self.latex(from..end));
            parts.push((at..end, self.formula(&latex, false)));
            (from, at) = (end, end);
        }
        let last = self.formula(&self.latex(from..range.end), false);
        parts.push((at..source.end, last));
        if parts.iter().any(|(_, formula)| formula.is_none()) {
            return false;
        }
        for (ix, (source, formula)) in parts.into_iter().enumerate() {
            let Some(formula) = formula else { continue };
            let is_over = self.x + self.logical(formula.width) > self.max;
            if ix > 0 && is_over && self.x > self.indent {
                self.break_row(source.start);
            }
            self.image(source, &formula);
        }
        true
    }

    /// Too wide formulas are made smaller.
    fn formula(&self, latex: &str, display: bool) -> Option<Formula> {
        let (formula, em, color) = self.full_formula(latex, display)?;
        let available = f32::from(self.max - self.indent) * self.scale();
        let ratio = available / formula.width as f32;
        if ratio >= 1. {
            return Some(formula);
        }
        let em = em * (ratio * 0.98).max(0.4);
        self.env.media.formula(latex, em, display, color).ok()
    }

    fn image(&mut self, source: Range<usize>, formula: &Formula) {
        let (ascent, descent) = (self.logical(formula.ascent), self.logical(formula.descent));
        let width = self.logical(formula.width);
        let content = Content::Image {
            image: formula.image.clone(),
            height: ascent + descent,
        };
        self.place(
            Fragment {
                source,
                x: px(0.),
                width,
                ascent,
                descent,
                background: None,
                content,
            },
            width,
        );
    }

    fn picture(&mut self, source: Range<usize>, target: Range<usize>, width: Option<u32>) {
        let target = &self.text[target];
        let kind = if self.text[source.clone()].starts_with("![[") {
            LinkKind::Wiki
        } else {
            LinkKind::Markdown
        };
        let available = (self.max - self.indent).max(px(20.));
        let wanted = width.map_or(available, |w| px(w as f32).min(available));
        let device = (f32::from(wanted) * self.scale()).floor().max(1.) as u32;
        let natural = width.is_none().then(|| self.scale());
        let media = self.env.media;
        let state = match media.resolve(target, kind, self.env.source) {
            Some(path) => media.picture(&path, device, natural),
            None => PictureState::Failed("soubor nenalezen".into()),
        };
        let (label, label_color) = match state {
            PictureState::Ready(picture) => {
                // Pixels of the picture and of the screen should be the same.
                let device = match natural {
                    Some(scale) => natural_width(picture.width, scale).min(device),
                    None => device,
                };
                let width = self.logical(device);
                let size = picture.image.size(0);
                let height = if size.width.0 as u32 == device {
                    self.logical(size.height.0 as u32)
                } else {
                    self.snap(width * (picture.height / picture.width))
                };
                let content = Content::Image {
                    image: picture.image,
                    height,
                };
                return self.place(
                    Fragment {
                        source,
                        x: px(0.),
                        width,
                        ascent: height,
                        descent: px(4.),
                        background: None,
                        content,
                    },
                    width,
                );
            }
            PictureState::Loading => {
                self.pending = true;
                ("Načítám obrázek…".to_owned(), theme::MUTED)
            }
            PictureState::Failed(error) => (format!("Obrázek {target}: {error}"), theme::LOVE),
        };
        let line = self.shape_text(&label, &Style::default(), Some(color(label_color)));
        self.replaced(source, line.width, Content::Label(Box::new(line)));
    }

    /// A fragment standing for the whole `source`.
    fn replaced(&mut self, source: Range<usize>, width: Pixels, content: Content) {
        self.place(
            Fragment {
                source,
                x: px(0.),
                width,
                ascent: px(0.),
                descent: px(0.),
                background: None,
                content,
            },
            width,
        );
    }

    fn hang(&mut self) {
        if self.rows.is_empty() && self.x < self.max / 2. {
            self.indent = self.x;
        }
    }

    fn words(&mut self, source: Range<usize>, style: &Style, color: Option<Hsla>) {
        let background = if style.mark {
            Some(theme::with_alpha(theme::GOLD, 0.25))
        } else if style.token == Token::Code && self.spec.role == Role::Text {
            Some(theme::color(theme::OVERLAY))
        } else {
            None
        };
        for word in words(self.text, source, &self.marked) {
            let mut rest = word;
            while !rest.is_empty() {
                if self.text[rest.clone()].starts_with('\t') {
                    let tab = self.space * TAB_WIDTH;
                    let inside = f32::from(self.x - px(self.spec.left as f32));
                    let width = tab - px(inside % f32::from(tab));
                    let fragment = Fragment {
                        source: rest.clone(),
                        x: px(0.),
                        width,
                        ascent: px(0.),
                        descent: px(0.),
                        background,
                        content: Content::Tab,
                    };
                    self.place(fragment, px(0.));
                    break;
                }
                let line = self.shape_source(rest.clone(), style, color);
                // Trailing spaces may hang over the edge.
                let visible = line.x_for_index(self.text[rest.clone()].trim_end().len());
                let fragment = |source, line: ShapedLine| Fragment {
                    source,
                    x: px(0.),
                    width: line.width,
                    ascent: px(0.),
                    descent: px(0.),
                    background,
                    content: Content::Text(Box::new(line)),
                };
                // A word wider than a whole row is cut where it fits.
                if visible > self.max - self.indent {
                    if self.x > self.indent && self.can_break() {
                        self.break_row(rest.start);
                    }
                    let room = self.max - self.x;
                    if let Some(cut) = cut_index(&line, room, &self.text[rest.clone()]) {
                        let head = rest.start..rest.start + cut;
                        let line = self.shape_source(head.clone(), style, color);
                        self.push(fragment(head.clone(), line));
                        self.break_row(head.end);
                        rest.start = head.end;
                        continue;
                    }
                }
                self.place(fragment(rest.clone(), line), visible);
                break;
            }
        }
    }

    /// Whether the row may end after its last fragment.
    fn can_break(&self) -> bool {
        self.row
            .fragments
            .last()
            .is_none_or(|last| self.text[last.source.clone()].ends_with([' ', '\t']))
    }

    /// Puts a fragment into the row or starts a new one with the whole word.
    fn place(&mut self, fragment: Fragment, visible: Pixels) {
        if self.x > self.indent && self.x + visible > self.max {
            let keep = if self.can_break() || matches!(fragment.content, Content::Tab) {
                self.row.fragments.len()
            } else {
                let fragments = &self.row.fragments;
                (1..fragments.len())
                    .rfind(|ix| self.text[fragments[ix - 1].source.clone()].ends_with([' ', '\t']))
                    .unwrap_or(fragments.len())
            };
            let moved = self.row.fragments.split_off(keep);
            let start = moved
                .first()
                .map_or(fragment.source.start, |f| f.source.start);
            self.break_row(start);
            for fragment in moved {
                self.push(fragment);
            }
        }
        self.push(fragment);
    }

    fn push(&mut self, mut fragment: Fragment) {
        fragment.x = self.x;
        self.x += fragment.width;
        self.row.fragments.push(fragment);
    }

    fn break_row(&mut self, at: usize) {
        self.row.source.end = at;
        self.finish_row();
        self.row.source = at..self.end;
        self.x = self.indent;
        self.row.left = self.indent;
    }

    fn finish_row(&mut self) {
        let gap = px(3.);
        let (mut above, mut below) = (self.above, self.below);
        for fragment in &self.row.fragments {
            if matches!(fragment.content, Content::Image { .. }) {
                above = above.max(fragment.ascent + gap);
                below = below.max(fragment.descent + gap);
            }
        }
        let above = self.snap(above);
        let height = above + self.snap(below);
        self.push_row(height, above);
    }

    fn push_row(&mut self, height: Pixels, baseline: Pixels) {
        let next = Row {
            source: self.end..self.end,
            fragments: Vec::new(),
            top: px(0.),
            height: px(0.),
            baseline: px(0.),
            left: self.indent,
        };
        let mut row = std::mem::replace(&mut self.row, next);
        row.top = self.y;
        row.height = height;
        row.baseline = baseline;
        self.y += height;
        self.rows.push(row);
    }

    /// The only row, with a height that does not depend on text.
    fn fixed_row(&mut self, height: Pixels) {
        self.push_row(height, self.above.min(height));
    }

    fn hidden_fence(&mut self) {
        let Some(label) = self.spec.label.as_ref().filter(|label| !label.is_empty()) else {
            return self.fixed_row(px(8.));
        };
        let style = Style {
            token: Token::Code,
            ..Style::default()
        };
        self.size *= 0.85;
        let line = self.shape_text(label, &style, Some(color(theme::MUTED)));
        let width = line.width;
        self.x = (self.max - width).max(self.x);
        self.replaced(0..self.text.len(), width, Content::Label(Box::new(line)));
        self.push_row(px(22.), px(16.));
    }

    fn display_formula(&mut self, latex: &str, pieces: &[Piece]) {
        match self.formula(latex, true) {
            Some(formula) => {
                self.x += ((self.max - self.x - self.logical(formula.width)) / 2.).max(px(0.));
                self.image(0..self.text.len(), &formula);
                self.finish_row();
            }
            // Other lines are hidden, so the whole source has to be here.
            None => {
                let label = format!("$${}$$", latex.replace('\n', " "));
                let style = Style {
                    token: Token::Math,
                    ..Style::default()
                };
                let mut line = self.shape_text(&label, &style, Some(color(theme::LOVE)));
                let room = self.max - self.x;
                if line.width > room
                    && let Some(cut) = cut_index(&line, room - self.space * 2., &label)
                {
                    let label = format!("{}…", &label[..cut]);
                    line = self.shape_text(&label, &style, Some(color(theme::LOVE)));
                }
                debug_assert!(!pieces.is_empty());
                let width = line.width;
                self.replaced(0..self.text.len(), width, Content::Label(Box::new(line)));
                self.finish_row();
            }
        }
    }

    fn formula_below(&mut self, latex: &str) -> Option<Below> {
        let formula = self.formula(latex, true)?;
        let width = self.logical(formula.width);
        let height = self.logical(formula.ascent + formula.descent);
        let top = self.y + px(6.);
        self.y = self.snap(top + height + px(6.));
        Some(Below {
            image: formula.image,
            x: self.indent + ((self.max - self.indent - width) / 2.).max(px(0.)),
            top,
            width,
            height,
        })
    }

    /// Callouts without a title show the name of their type.
    fn title_name(&mut self) {
        let Some(title) = self.spec.title.clone() else {
            return;
        };
        if !self.row.fragments.is_empty() || !self.rows.is_empty() {
            return;
        }
        let mut letters = title.name.chars();
        let name: String = letters
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .chain(letters)
            .collect();
        let style = Style {
            bold: true,
            ..Style::default()
        };
        let line = self.shape_text(&name, &style, None);
        let width = line.width;
        let end = self.text.len();
        self.replaced(end..end, width, Content::Label(Box::new(line)));
    }
}

/// The largest cut that fits, at least one character.
fn cut_index(line: &ShapedLine, max: Pixels, text: &str) -> Option<usize> {
    let mut cut = line.index_for_x(max)?;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    if cut == 0 {
        cut = text.chars().next()?.len_utf8();
    }
    (cut < text.len()).then_some(cut)
}

/// Splits a span after spaces, around tabs and at the edges of composed text.
fn words(text: &str, span: Range<usize>, marked: &Option<Range<usize>>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = span.start;
    let mut previous = '\0';
    for (ix, c) in text[span.clone()].char_indices() {
        let at = span.start + ix;
        let edge = marked
            .as_ref()
            .is_some_and(|m| m.start == at || m.end == at);
        if at > start && ((previous == ' ' && c != ' ') || previous == '\t' || c == '\t' || edge) {
            out.push(start..at);
            start = at;
        }
        previous = c;
    }
    if start < span.end {
        out.push(start..span.end);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_cover_the_span() {
        let text = "a  b\t\tčau c";
        // "č" is bytes 6..8, as if it was being composed.
        let parts: Vec<_> = words(text, 0..text.len(), &Some(6..8))
            .into_iter()
            .map(|range| &text[range])
            .collect();
        assert_eq!(parts, ["a  ", "b", "\t", "\t", "č", "au ", "c"]);
    }
}
