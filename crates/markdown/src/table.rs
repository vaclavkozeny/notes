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

/// Changes of a table made by a button or a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Align(Align),
    AddRow { below: bool },
    MoveRow { down: bool },
    RemoveRow,
    AddColumn { right: bool },
    MoveColumn { right: bool },
    RemoveColumn,
}

/// Column where `offset` in a line is.
pub fn column_at(line: &str, start: usize, offset: usize) -> usize {
    let cells = cells(line, start);
    let end = |cell: &Cell| {
        let rest = &line[cell.content.end..];
        cell.content.end + rest.len() - rest.trim_start().len()
    };
    let found = cells.iter().position(|cell| offset <= end(cell));
    found.unwrap_or(cells.len().saturating_sub(1))
}

/// Whether [`edit`] would do anything. Rows are lines of the table.
pub fn can_edit(rows: usize, columns: usize, row: usize, column: usize, edit: Edit) -> bool {
    match edit {
        Edit::Align(_) | Edit::AddColumn { .. } => true,
        // The header has to stay the first line.
        Edit::AddRow { below } => below || row >= 2,
        Edit::MoveRow { down: true } => row >= 2 && row + 1 < rows,
        Edit::MoveRow { down: false } => row > 2,
        Edit::RemoveRow => row >= 2,
        Edit::MoveColumn { right: true } => column + 1 < columns,
        Edit::MoveColumn { right: false } => column > 0,
        Edit::RemoveColumn => columns > 1,
    }
}

fn row_text(cells: &[&str]) -> String {
    let mut out = String::from("|");
    for cell in cells {
        out.push(' ');
        out.push_str(cell);
        out.push_str(" |");
    }
    out
}

fn dashes(align: Align) -> &'static str {
    match align {
        Align::Left => "---",
        Align::Center => ":-:",
        Align::Right => "--:",
    }
}

/// An empty row with the same indentation as `line`.
pub fn empty_row(line: &str, start: usize, columns: usize) -> String {
    let indent = line.len() - line[start..].trim_start().len();
    format!("{}{}", &line[..indent], row_text(&vec![""; columns]))
}

/// New lines of the table and where the cursor belongs (row and column).
/// `lines` have the length of their quote prefix. Lines that do not have to
/// change stay as they are, and cells that do not fit the header are kept.
pub fn edit(
    lines: &[(&str, usize)],
    row: usize,
    column: usize,
    edit: Edit,
) -> Option<(Vec<String>, usize, usize)> {
    let aligns = delimiter(&lines.get(1)?.0[lines[1].1..])?;
    if !can_edit(lines.len(), aligns.len(), row, column, edit) {
        return None;
    }
    let mut out: Vec<String> = lines.iter().map(|(line, _)| (*line).to_owned()).collect();
    let (mut to_row, mut to_column) = (row, column);
    // Changes cells of all lines, `None` leaves the line alone.
    let mut columns = |change: &dyn Fn(&mut Vec<&str>, &'static str) -> bool| {
        for (ix, ((line, start), out)) in lines.iter().zip(&mut out).enumerate() {
            let mut texts: Vec<&str> = cells(line, *start)
                .into_iter()
                .map(|cell| &line[cell.content])
                .collect();
            let empty = if ix == 1 { "---" } else { "" };
            if change(&mut texts, empty) {
                let indent = line.len() - line[*start..].trim_start().len();
                *out = format!("{}{}", &line[..indent], row_text(&texts));
            }
        }
    };
    match edit {
        Edit::Align(align) => {
            let (line, start) = lines[1];
            let mut texts: Vec<&str> = cells(line, start)
                .into_iter()
                .map(|cell| &line[cell.content])
                .collect();
            *texts.get_mut(column)? = dashes(align);
            let indent = line.len() - line[start..].trim_start().len();
            out[1] = format!("{}{}", &line[..indent], row_text(&texts));
        }
        Edit::AddRow { below } => {
            to_row = if below { row.max(1) + 1 } else { row };
            let (line, start) = lines[row];
            out.insert(to_row, empty_row(line, start, aligns.len()));
            to_column = 0;
        }
        Edit::MoveRow { down } => {
            to_row = if down { row + 1 } else { row - 1 };
            out.swap(row, to_row);
        }
        Edit::RemoveRow => {
            out.remove(row);
            to_row = if row < out.len() { row } else { row - 1 };
            // Only the header is left.
            to_row = if to_row == 1 { 0 } else { to_row };
        }
        Edit::AddColumn { right } => {
            to_column = column + usize::from(right);
            columns(&|texts, empty| {
                let is_long = to_column <= texts.len();
                if is_long {
                    texts.insert(to_column, empty);
                }
                is_long
            });
        }
        Edit::MoveColumn { right } => {
            to_column = if right { column + 1 } else { column - 1 };
            let last = column.max(to_column);
            columns(&|texts, empty| {
                let is_long = column.min(to_column) < texts.len();
                if is_long {
                    let len = texts.len().max(last + 1);
                    texts.resize(len, empty);
                    texts.swap(column, to_column);
                }
                is_long
            });
        }
        Edit::RemoveColumn => {
            to_column = column.min(aligns.len() - 2);
            columns(&|texts, _| {
                let is_long = column < texts.len();
                if is_long {
                    texts.remove(column);
                    // A line without cells would end the table.
                    if texts.is_empty() {
                        texts.push("");
                    }
                }
                is_long
            });
        }
    }
    Some((out, to_row, to_column))
}

/// A new table with names of columns to be overwritten.
pub fn template(prefix: &str) -> String {
    let rows = [
        row_text(&["Sloupec 1", "Sloupec 2", "Sloupec 3"]),
        row_text(&["---"; 3]),
        row_text(&[""; 3]),
        row_text(&[""; 3]),
    ];
    rows.map(|row| format!("{prefix}{row}")).join("\n")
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

    #[track_caller]
    fn check(table: &str, at: (usize, usize), change: Edit, expected: &str, to: (usize, usize)) {
        let lines: Vec<_> = table.lines().map(|l| (l, 0)).collect();
        let (lines, row, column) = edit(&lines, at.0, at.1, change).unwrap();
        assert_eq!((lines.join("\n").as_str(), (row, column)), (expected, to));
    }

    #[test]
    fn editing() {
        let table = "|a|b|\n|-|:-:|\n| x \\| y | 2 |\n|3|";
        let same = "|a|b|\n|-|:-:|\n";
        check(
            table,
            (2, 0),
            Edit::MoveRow { down: true },
            &format!("{same}|3|\n| x \\| y | 2 |"),
            (3, 0),
        );
        check(
            table,
            (0, 1),
            Edit::AddRow { below: true },
            &format!("{same}|  |  |\n| x \\| y | 2 |\n|3|"),
            (2, 0),
        );
        check(
            table,
            (3, 0),
            Edit::RemoveRow,
            &format!("{same}| x \\| y | 2 |"),
            (2, 0),
        );
        check(
            table,
            (2, 0),
            Edit::MoveColumn { right: true },
            "| b | a |\n| :-: | - |\n| 2 | x \\| y |\n|  | 3 |",
            (2, 1),
        );
        check(
            table,
            (2, 1),
            Edit::AddColumn { right: true },
            "| a | b |  |\n| - | :-: | --- |\n| x \\| y | 2 |  |\n|3|",
            (2, 2),
        );
        check(
            table,
            (2, 0),
            Edit::RemoveColumn,
            "| b |\n| :-: |\n| 2 |\n|  |",
            (2, 0),
        );
        let aligned = "|a|b|\n| --: | :-: |\n| x \\| y | 2 |\n|3|";
        check(table, (2, 0), Edit::Align(Align::Right), aligned, (2, 0));
        let lines: Vec<_> = table.lines().map(|l| (l, 0)).collect();
        for (row, change) in [
            (0, Edit::RemoveRow),
            (0, Edit::MoveRow { down: true }),
            (2, Edit::MoveRow { down: false }),
            (3, Edit::MoveRow { down: true }),
            (0, Edit::AddRow { below: false }),
        ] {
            assert_eq!(edit(&lines, row, 0, change), None, "{row} {change:?}");
        }
        let quoted = [("> |a|", 2), ("> |-|", 2)];
        let (lines, ..) = edit(&quoted, 0, 0, Edit::AddRow { below: true }).unwrap();
        assert_eq!(lines[2], "> |  |");
    }

    #[test]
    fn columns() {
        let line = "| ab |  | c |";
        let found: Vec<_> = (0..=line.len()).map(|at| column_at(line, 0, at)).collect();
        assert_eq!(found, [0, 0, 0, 0, 0, 0, 1, 1, 1, 2, 2, 2, 2, 2]);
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
