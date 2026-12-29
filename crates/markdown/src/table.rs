//! Rows of tables. Pipes split cells unless there is a backslash before them.

use std::ops::Range;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// Without spaces around. An empty cell has a place for the cursor here.
    pub content: Range<usize>,
}

/// Cells of a line that starts at `start`, behind the prefix of a quote.
pub fn cells(line: &str, start: usize) -> Vec<Cell> {
    let body = &line[start..];
    let indent = body.len() - body.trim_start().len();
    let mut from = start + indent;
    if line[from..].starts_with('|') {
        from += 1;
    }
    let mut out = Vec::new();
    let mut is_escaped = false;
    let mut push = |space: Range<usize>| {
        let text = &line[space.clone()];
        let left = text.len() - text.trim_start().len();
        let content = if left == text.len() {
            let first = text.chars().next().map_or(0, char::len_utf8);
            space.start + first..space.start + first
        } else {
            space.start + left..space.start + text.trim_end().len()
        };
        out.push(Cell { content });
    };
    let first = from;
    for (at, c) in line.char_indices().filter(|(at, _)| *at >= first) {
        if c == '|' && !is_escaped {
            push(from..at);
            from = at + 1;
        }
        is_escaped = c == '\\' && !is_escaped;
    }
    if !line[from..].trim().is_empty() {
        push(from..line.len());
    }
    out
}

/// Alignment from a line such as `|:--|--:|`.
pub fn delimiter(content: &str) -> Option<Vec<Align>> {
    if !content.contains('|') || !content.contains('-') {
        return None;
    }
    let align = |cell: &Cell| {
        let text = &content[cell.content.clone()];
        let (left, right) = (text.starts_with(':'), text.ends_with(':'));
        let dashes = text.strip_prefix(':').unwrap_or(text);
        let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
        let is_valid = !dashes.is_empty() && dashes.bytes().all(|b| b == b'-');
        is_valid.then_some(match (left, right) {
            (true, true) => Align::Center,
            (false, true) => Align::Right,
            _ => Align::Left,
        })
    };
    let cells = cells(content, 0);
    let aligns: Option<Vec<_>> = cells.iter().map(align).collect();
    aligns.filter(|aligns| !aligns.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(line: &str) -> Vec<&str> {
        let cells = cells(line, 0).into_iter();
        cells.map(|cell| &line[cell.content]).collect()
    }

    #[test]
    fn splitting() {
        assert_eq!(texts("| a | b c |  |"), ["a", "b c", ""]);
        assert_eq!(texts("a | č"), ["a", "č"]);
        assert_eq!(texts(r"| [[N\|x]] | \\| c"), [r"[[N\|x]]", r"\\", "c"]);
        assert_eq!(texts("|"), [""; 0]);
        assert_eq!(texts("||"), [""]);
        assert_eq!(cells("> |  | b |", 2)[0].content, 4..4);
    }

    #[test]
    fn delimiters() {
        use Align::*;
        assert_eq!(
            delimiter("| --- |:-:|--:| :- |"),
            Some(vec![Left, Center, Right, Left])
        );
        for wrong in ["---", "|", "| a |", "|--|x|", "|:|", "| - - |"] {
            assert_eq!(delimiter(wrong), None, "{wrong}");
        }
    }
}
