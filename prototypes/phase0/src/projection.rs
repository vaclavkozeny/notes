//! Pure projection of one markdown line: which source ranges are drawn and how.
//! The buffer is never changed and every piece points back to its source range.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text {
        bold: bool,
    },
    /// Markdown syntax that is currently revealed.
    Marker,
    /// Markdown syntax that takes no space.
    Hidden,
    /// `$...$` drawn as a formula.
    Math,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub source: Range<usize>,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub heading: usize,
    pub pieces: Vec<Piece>,
}

/// `cursor` is relative to `line`, `None` when it is on another line.
/// Offsets touching an element from either side reveal it, so the cursor can
/// never end up inside a hidden range.
pub fn project(line: &str, cursor: Option<usize>) -> Line {
    let mut pieces = Vec::new();
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    let heading = if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        hashes
    } else {
        0
    };
    let mut start = 0;
    if heading > 0 {
        start = heading + 1;
        push(&mut pieces, 0..start, syntax(cursor.is_some()));
    }
    inline(line, start..line.len(), cursor, false, &mut pieces);
    Line { heading, pieces }
}

fn syntax(revealed: bool) -> Kind {
    if revealed { Kind::Marker } else { Kind::Hidden }
}

fn push(pieces: &mut Vec<Piece>, source: Range<usize>, kind: Kind) {
    if !source.is_empty() {
        pieces.push(Piece { source, kind });
    }
}

fn inline(
    line: &str,
    range: Range<usize>,
    cursor: Option<usize>,
    bold: bool,
    pieces: &mut Vec<Piece>,
) {
    let mut plain = range.start;
    let mut at = range.start;
    while at < range.end {
        let rest = &line[at..range.end];
        let delimiter = if !bold && rest.starts_with("**") {
            "**"
        } else if rest.starts_with('$') {
            "$"
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        };
        let inner = at + delimiter.len();
        let Some(len) = closing(&line[inner..range.end], delimiter) else {
            at = inner;
            continue;
        };
        let close = inner + len;
        let end = close + delimiter.len();
        push(pieces, plain..at, Kind::Text { bold });
        let revealed = cursor.is_some_and(|c| (at..=end).contains(&c));
        if delimiter == "$" && !revealed {
            push(pieces, at..end, Kind::Math);
        } else {
            push(pieces, at..inner, syntax(revealed));
            if delimiter == "$" {
                push(pieces, inner..close, Kind::Text { bold });
            } else {
                inline(line, inner..close, cursor, true, pieces);
            }
            push(pieces, close..end, syntax(revealed));
        }
        at = end;
        plain = end;
    }
    push(pieces, plain..range.end, Kind::Text { bold });
}

/// Length of the content before the closing delimiter; the content must be
/// non-empty and must not start or end with whitespace.
fn closing(rest: &str, delimiter: &str) -> Option<usize> {
    let len = rest.find(delimiter)?;
    let content = &rest[..len];
    (!content.is_empty() && content.trim() == content).then_some(len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn shown(line: &str, cursor: Option<usize>) -> String {
        let projected = project(line, cursor);
        let text = projected.pieces.iter().map(|p| match p.kind {
            Kind::Hidden => String::new(),
            Kind::Math => format!("<{}>", &line[p.source.clone()]),
            _ => line[p.source.clone()].to_string(),
        });
        text.collect()
    }

    #[test]
    fn markers_follow_the_cursor() {
        let line = "a **tučné** b $x^2$ c";
        assert_eq!(shown(line, None), "a tučné b <$x^2$> c");
        assert_eq!(shown(line, Some(0)), "a tučné b <$x^2$> c");
        assert_eq!(shown(line, Some(2)), "a **tučné** b <$x^2$> c");
        assert_eq!(
            shown(line, Some(line.find("^2").unwrap())),
            "a tučné b $x^2$ c"
        );
    }

    #[test]
    fn heading_reveals_as_a_block() {
        assert_eq!(shown("## Nadpis", None), "Nadpis");
        assert_eq!(shown("## Nadpis", Some(9)), "## Nadpis");
        assert_eq!(project("#tag", None).heading, 0);
    }

    #[test]
    fn unfinished_syntax_is_plain_text() {
        for line in ["**a", "5 $ a 6 $", "$$", "****", "**", "$ x$"] {
            assert_eq!(shown(line, None), line);
        }
    }

    proptest! {
        #[test]
        fn pieces_tile_the_source(line in "[#a č😀*$^ ]{0,40}", at in 0usize..60) {
            let cursor = (0..=line.len()).filter(|i| line.is_char_boundary(*i)).nth(at);
            let pieces = project(&line, cursor).pieces;
            let mut end = 0;
            for piece in &pieces {
                prop_assert_eq!(piece.source.start, end);
                end = piece.source.end;
                prop_assert!(line.is_char_boundary(end));
                if let (Some(c), Kind::Hidden | Kind::Math) = (cursor, piece.kind) {
                    prop_assert!(c <= piece.source.start || c >= piece.source.end);
                }
            }
            prop_assert_eq!(end, line.len());
        }
    }
}
