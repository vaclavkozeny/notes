//! Editing of tables: moving between cells and changes of rows and columns.

use std::ops::Range;

use gpui::Context;
use markdown::blocks::{BlockKind, Role};
use markdown::table::{self, Align, Edit};
use notes_core::buffer::{EditKind, Selection};

use super::Editor;

/// The table with the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub lines: Range<usize>,
    /// Line of the table; the second one has dashes.
    pub row: usize,
    pub column: usize,
    pub aligns: Vec<Align>,
}

impl Place {
    pub fn can(&self, edit: Edit) -> bool {
        let (rows, columns) = (self.lines.len(), self.aligns.len());
        table::can_edit(rows, columns, self.row, self.column, edit)
    }
}

impl Editor {
    pub fn table_place(&mut self) -> Option<Place> {
        if !self.multiline {
            return None;
        }
        self.update_blocks();
        let line = self.buffer.line_of(self.selection.head);
        let info = self.blocks.lines.get(line)?;
        let (ix, aligns) =
            self.blocks
                .chain(info.block)
                .find_map(|ix| match &self.blocks.blocks[ix].kind {
                    BlockKind::Table(aligns) => Some((ix, aligns.clone())),
                    _ => None,
                })?;
        let lines = self.blocks.blocks[ix].lines.clone();
        let offset = self.selection.head - self.buffer.line_range(line).start;
        Some(Place {
            row: line - lines.start,
            column: table::column_at(self.buffer.line(line), info.prefix, offset),
            lines,
            aligns,
        })
    }

    pub fn edit_table(&mut self, edit: Edit, cx: &mut Context<Self>) -> bool {
        let Some(place) = self.table_place() else {
            return false;
        };
        let lines: Vec<_> = place
            .lines
            .clone()
            .map(|line| self.row_source(line))
            .collect();
        let Some((new, row, column)) = table::edit(&lines, place.row, place.column, edit) else {
            return false;
        };
        self.replace_table(&place, &new, row, column, cx);
        true
    }

    /// Content of cells of a row that is drawn as a row, not as source.
    fn drawn_cells(&self, line: usize) -> Option<(usize, Vec<Range<usize>>)> {
        let info = self.blocks.lines.get(line).filter(|_| self.live)?;
        let block = &self.blocks.blocks[self.blocks.chain(info.block).last()?];
        let BlockKind::Table(aligns) = &block.kind else {
            return None;
        };
        let start = self.buffer.line_range(line).start;
        let cells = table::cells(self.buffer.line(line), info.prefix);
        let is_row = line != block.lines.start + 1 && cells.len() == aligns.len();
        let place = |cell: table::Cell| start + cell.content.start..start + cell.content.end;
        is_row.then(|| (start, cells.into_iter().map(place).collect()))
    }

    /// The line with dashes of a drawn table.
    pub(super) fn is_hidden_delimiter(&self, line: usize) -> bool {
        let block = self.blocks.lines.get(line).and_then(|info| info.block);
        let Some(ix) = self.blocks.chain(block).last().filter(|_| self.live) else {
            return false;
        };
        let block = &self.blocks.blocks[ix];
        matches!(block.kind, BlockKind::Table(_)) && line == block.lines.start + 1
    }

    /// Moves a place that is not seen in a drawn table to the next cell.
    pub(super) fn over_cells(&mut self, offset: usize, forward: bool, extend: bool) -> usize {
        if extend || !self.multiline {
            return offset;
        }
        self.update_blocks();
        let line = self.buffer.line_of(offset);
        if self.is_hidden_delimiter(line) {
            return if !forward {
                let end = self.buffer.line_range(line - 1).end;
                self.over_cells(end, false, false)
            } else if line + 1 < self.buffer.line_count() {
                let start = self.buffer.line_range(line + 1).start;
                self.over_cells(start, true, false)
            } else {
                // Nothing follows, stay in the header.
                self.selection.head
            };
        }
        let Some((_, cells)) = self.drawn_cells(line) else {
            return offset;
        };
        if cells
            .iter()
            .any(|cell| cell.start <= offset && offset <= cell.end)
        {
            return offset;
        }
        if forward {
            if let Some(cell) = cells.iter().find(|cell| cell.start > offset) {
                return cell.start;
            }
            if line + 1 < self.buffer.line_count() {
                let start = self.buffer.line_range(line + 1).start;
                return self.over_cells(start, true, false);
            }
            return cells.last().map_or(offset, |cell| cell.end);
        }
        if let Some(cell) = cells.iter().rfind(|cell| cell.end < offset) {
            return cell.end;
        }
        if line > 0 {
            let end = self.buffer.line_range(line - 1).end;
            return self.over_cells(end, false, false);
        }
        cells.first().map_or(offset, |cell| cell.start)
    }

    /// Deleting stops at the edge of a cell.
    pub(super) fn inside_cell(&mut self, target: usize) -> usize {
        self.update_blocks();
        let head = self.selection.head;
        let line = self.buffer.line_of(head);
        let Some((start, cells)) = self.drawn_cells(line) else {
            return target;
        };
        let prefix = self.blocks.lines[line].prefix;
        let ix = table::column_at(self.buffer.line(line), prefix, head - start);
        let Some(cell) = cells.get(ix) else {
            return target;
        };
        if target < head {
            target.max(cell.start.min(head))
        } else {
            target.min(cell.end.max(head))
        }
    }

    fn row_source(&self, line: usize) -> (&str, usize) {
        (self.buffer.line(line), self.blocks.lines[line].prefix)
    }

    fn replace_table(
        &mut self,
        place: &Place,
        new: &[String],
        row: usize,
        column: usize,
        cx: &mut Context<Self>,
    ) {
        let start = self.buffer.line_range(place.lines.start).start;
        let end = self.buffer.line_range(place.lines.end - 1).end;
        self.buffer.break_undo();
        self.replace(start..end, &new.join("\n"), EditKind::Other, cx);
        self.go_to_cell(place.lines.start + row, column);
        self.buffer.set_cursor_after_edit(self.selection);
        self.buffer.break_undo();
    }

    /// Puts the cursor behind the text of a cell.
    fn go_to_cell(&mut self, line: usize, column: usize) {
        self.update_blocks();
        let (text, prefix) = self.row_source(line);
        let cells = table::cells(text, prefix);
        let cell = cells.get(column).or(cells.last());
        let offset = cell.map_or(text.len(), |cell| cell.content.end);
        self.selection = Selection::caret(self.buffer.line_range(line).start + offset);
    }

    /// Tab: the next or previous cell, behind the last one a new row.
    pub(super) fn step_cell(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        let Some(place) = self.cell_with_cursor() else {
            return false;
        };
        let columns = place.aligns.len();
        // The line with dashes is skipped.
        let row = if place.row == 1 { 0 } else { place.row };
        let (row, column) = match (back, place.column) {
            (false, column) if column + 1 < columns => (row, column + 1),
            (false, _) => (row.max(1) + 1, 0),
            (true, 0) if row == 0 => return true,
            (true, 0) => (if row == 2 { 0 } else { row - 1 }, columns - 1),
            (true, column) => (row, column - 1),
        };
        self.enter_cell(&place, row, column, cx);
        // Typing replaces what is there, as in other programs with tables.
        let head = self.selection.head;
        let line = self.buffer.line_of(head);
        let (text, prefix) = self.row_source(line);
        let start = self.buffer.line_range(line).start;
        if let Some(cell) = table::cells(text, prefix).get(column) {
            self.selection.anchor = start + cell.content.start;
        }
        true
    }

    /// Enter: the cell below. An empty last row ends the table.
    pub(super) fn next_row(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(place) = self.cell_with_cursor() else {
            return false;
        };
        let line = place.lines.start + place.row;
        let (text, prefix) = self.row_source(line);
        let is_last = place.row + 1 == place.lines.len();
        let is_empty = table::cells(text, prefix)
            .iter()
            .all(|cell| text[cell.content.clone()].trim().is_empty());
        if is_last && place.row >= 2 && is_empty {
            let quote = text[..prefix].to_owned();
            self.buffer.break_undo();
            self.replace(self.buffer.line_range(line), &quote, EditKind::Other, cx);
            return true;
        }
        // Behind a line with dashes written by hand comes the first cell.
        let column = if place.row == 1 { 0 } else { place.column };
        self.enter_cell(&place, place.row.max(1) + 1, column, cx);
        true
    }

    fn cell_with_cursor(&mut self) -> Option<Place> {
        let range = self.selection.range();
        let is_one_line = self.buffer.line_of(range.start) == self.buffer.line_of(range.end);
        self.table_place().filter(|_| is_one_line)
    }

    /// Adds the row or the missing cells when they are not there yet.
    fn enter_cell(&mut self, place: &Place, row: usize, column: usize, cx: &mut Context<Self>) {
        let columns = place.aligns.len();
        let line = place.lines.start + row;
        if row == place.lines.len() {
            let (text, prefix) = self.row_source(line - 1);
            let new = format!("\n{}", table::empty_row(text, prefix, columns));
            let end = self.buffer.line_range(line - 1).end;
            self.buffer.break_undo();
            self.replace(end..end, &new, EditKind::Other, cx);
        } else {
            let (text, prefix) = self.row_source(line);
            let known = table::cells(text, prefix).len();
            if known <= column {
                let is_open = !text.trim_end().ends_with('|') || known == 0;
                let mut new = String::from(if is_open && known > 0 { " |" } else { "" });
                new.push_str(&"  |".repeat(columns - known));
                let end = self.buffer.line_range(line).end;
                self.buffer.break_undo();
                self.replace(end..end, &new, EditKind::Other, cx);
            }
        }
        self.go_to_cell(line, column);
        self.buffer.set_cursor_after_edit(self.selection);
        let offset = self.selection.head;
        self.move_to(offset, false, cx);
    }

    /// Inserts a new table at the cursor or below its line.
    pub fn insert_table(&mut self, cx: &mut Context<Self>) {
        if !self.multiline {
            return;
        }
        let mut line = self.buffer.line_of(self.selection.head);
        if let Some(place) = self.table_place() {
            line = place.lines.end - 1;
        }
        self.update_blocks();
        let info = self.blocks.lines[line];
        if info.role != Role::Text {
            return;
        }
        let is_empty = |line: usize| {
            self.row_source(line).0[self.row_source(line).1..]
                .trim()
                .is_empty()
        };
        let prefix = self.buffer.line(line)[..info.prefix].to_owned();
        let gap = format!("\n{}\n", prefix.trim_end());
        let range = self.buffer.line_range(line);
        let (range, before) = if !is_empty(line) {
            (range.end..range.end, gap.as_str())
        } else if line > 0 && !is_empty(line - 1) {
            (range, &gap[1..])
        } else {
            (range, "")
        };
        // Text right below would become a row; at the end there has to be
        // a place to go on.
        let is_followed = line + 1 < self.buffer.line_count() && is_empty(line + 1);
        let after = if is_followed {
            ""
        } else {
            &gap[..gap.len() - 1]
        };
        let start = range.start + before.len();
        let new = format!("{before}{}{after}", table::template(&prefix));
        self.buffer.break_undo();
        self.replace(range, &new, EditKind::Other, cx);
        // The name of the first column is overwritten by typing.
        let name = start + prefix.len() + "| ".len();
        self.selection = Selection {
            anchor: name,
            head: name + "Sloupec 1".len(),
        };
        self.buffer.set_cursor_after_edit(self.selection);
        self.buffer.break_undo();
    }
}
