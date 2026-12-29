//! Visual layout of a single source line: wrapping, styles and hit testing.
//! All offsets are relative to the line, so a layout stays valid while other
//! lines change.

use std::ops::Range;

use gpui::{
    Font, FontStyle, FontWeight, Pixels, ShapedLine, SharedString, StrikethroughStyle, TextRun,
    UnderlineStyle, Window, font, px,
};
use markdown::highlight::{Span, Style, Token};

use crate::theme;

const LINE_HEIGHT: f32 = 1.55;
const HEADING_SCALE: [f32; 7] = [1., 1.6, 1.4, 1.25, 1.15, 1.1, 1.05];
const TAB_WIDTH: f32 = 4.;

#[derive(Debug, Clone, PartialEq)]
pub struct Fonts {
    pub text: SharedString,
    pub code: SharedString,
    pub size: f32,
}

pub enum Content {
    Text(Box<ShapedLine>),
    Tab,
}

pub struct Fragment {
    pub source: Range<usize>,
    pub x: Pixels,
    pub width: Pixels,
    pub content: Content,
}

pub struct Row {
    pub source: Range<usize>,
    pub fragments: Vec<Fragment>,
}

pub struct LineLayout {
    pub rows: Vec<Row>,
    pub row_height: Pixels,
    /// From the top of a row.
    pub baseline: Pixels,
}

impl LineLayout {
    pub fn height(&self) -> Pixels {
        self.row_height * self.rows.len() as f32
    }

    /// The row containing `offset`; a wrap position belongs to the next row.
    pub fn row_of(&self, offset: usize) -> usize {
        self.rows
            .iter()
            .rposition(|row| row.source.start <= offset)
            .unwrap_or(0)
    }

    pub fn row_at(&self, y: Pixels) -> usize {
        ((y / self.row_height).max(0.) as usize).min(self.rows.len() - 1)
    }
}

impl Row {
    pub fn x_for_offset(&self, offset: usize) -> Pixels {
        let Some(fragment) = self.fragments.iter().rfind(|f| f.source.start <= offset) else {
            return px(0.);
        };
        match &fragment.content {
            Content::Text(line) => {
                fragment.x + line.x_for_index((offset - fragment.source.start).min(line.len()))
            }
            Content::Tab if offset == fragment.source.start => fragment.x,
            Content::Tab => fragment.x + fragment.width,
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
            Content::Tab if inside < fragment.width / 2. => fragment.source.start,
            Content::Tab => fragment.source.end,
        }
    }
}

struct Shaper<'a> {
    text: &'a str,
    fonts: &'a Fonts,
    size: Pixels,
    marked: Option<Range<usize>>,
    window: &'a Window,
}

impl Shaper<'_> {
    fn shape(&self, range: Range<usize>, style: &Style) -> ShapedLine {
        let color = theme::syntax(style);
        let marked = self
            .marked
            .as_ref()
            .is_some_and(|m| m.start < range.end && range.start < m.end);
        let family = match style.token {
            Token::Code | Token::Math | Token::Frontmatter | Token::Html => &self.fonts.code,
            _ => &self.fonts.text,
        };
        let run = TextRun {
            len: range.len(),
            font: Font {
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
            },
            color,
            background_color: None,
            underline: marked.then_some(UnderlineStyle {
                thickness: px(1.),
                color: Some(color),
                wavy: false,
            }),
            strikethrough: style.strike.then_some(StrikethroughStyle {
                thickness: px(1.),
                color: Some(color),
            }),
        };
        let text: SharedString = self.text[range].to_owned().into();
        self.window
            .text_system()
            .shape_line(text, self.size, &[run], None)
    }
}

/// `width` is `None` for a single row without wrapping.
pub fn lay_out(
    text: &str,
    spans: &[Span],
    marked: Option<Range<usize>>,
    width: Option<Pixels>,
    fonts: &Fonts,
    window: &Window,
) -> LineLayout {
    let heading = spans.iter().map(|span| span.style.heading).max();
    let size = px(fonts.size * HEADING_SCALE[heading.unwrap_or(0) as usize]);
    let shaper = Shaper {
        text,
        fonts,
        size,
        marked,
        window,
    };
    let strut = {
        let shaper = Shaper {
            text: "x",
            marked: None,
            ..shaper
        };
        shaper.shape(0..1, &Style::default())
    };
    let row_height = (size * LINE_HEIGHT).round();
    let baseline = ((row_height - strut.ascent - strut.descent) / 2. + strut.ascent).round();

    let mut rows = Vec::new();
    let mut row = Row {
        source: 0..text.len(),
        fragments: Vec::new(),
    };
    let mut x = px(0.);
    for span in spans {
        for word in words(text, span.range.clone(), &shaper.marked) {
            let mut rest = word;
            while !rest.is_empty() {
                let is_tab = text[rest.clone()].starts_with('\t');
                let (content, full, visible) = if is_tab {
                    let tab = strut.width * TAB_WIDTH;
                    let tab = tab - px(f32::from(x) % f32::from(tab));
                    (Content::Tab, tab, px(0.))
                } else {
                    let line = shaper.shape(rest.clone(), &span.style);
                    // Trailing spaces may hang over the edge.
                    let trimmed = text[rest.clone()].trim_end().len();
                    let visible = line.x_for_index(trimmed);
                    let full = line.width;
                    (Content::Text(Box::new(line)), full, visible)
                };
                let max = width.unwrap_or(Pixels::MAX);
                if x > px(0.) && x + visible > max {
                    let keep = break_point(text, &row.fragments, rest.start);
                    let mut moved = row.fragments.split_off(keep);
                    let start = moved.first().map_or(rest.start, |f| f.source.start);
                    let shift = moved.first().map_or(x, |f| f.x);
                    for fragment in &mut moved {
                        fragment.x -= shift;
                    }
                    x -= shift;
                    row.source.end = start;
                    let next = Row {
                        source: start..text.len(),
                        fragments: moved,
                    };
                    rows.push(std::mem::replace(&mut row, next));
                    continue;
                }
                // A word wider than the whole row is cut where it fits.
                if let Content::Text(line) = &content
                    && visible > max
                    && let Some(cut) = cut_index(line, max, &text[rest.clone()])
                {
                    let head = rest.start..rest.start + cut;
                    let line = shaper.shape(head.clone(), &span.style);
                    row.fragments.push(Fragment {
                        source: head.clone(),
                        x,
                        width: line.width,
                        content: Content::Text(Box::new(line)),
                    });
                    row.source.end = head.end;
                    let next = Row {
                        source: head.end..text.len(),
                        fragments: Vec::new(),
                    };
                    rows.push(std::mem::replace(&mut row, next));
                    rest.start = head.end;
                    continue;
                }
                row.fragments.push(Fragment {
                    source: rest.clone(),
                    x,
                    width: full,
                    content,
                });
                x += full;
                break;
            }
        }
    }
    rows.push(row);
    LineLayout {
        rows,
        row_height,
        baseline,
    }
}

/// How many fragments stay when the row is broken before `end`. Words made of
/// several fragments, such as `**bold**`, move as a whole if possible.
fn break_point(text: &str, fragments: &[Fragment], end: usize) -> usize {
    let after_space = |at: usize| text[..at].ends_with([' ', '\t']);
    if after_space(end) || text[end..].starts_with('\t') {
        return fragments.len();
    }
    (1..fragments.len())
        .rfind(|ix| after_space(fragments[*ix].source.start))
        .unwrap_or(fragments.len())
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
