//! Text editor. The buffer always holds the raw source; drawing is only a
//! projection of it.

mod element;
mod layout;
mod math_input;
mod popup;
mod table;
#[cfg(test)]
mod tests;
mod view;

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    App, Bounds, ClipboardEntry, ClipboardItem, Context, EntityInputHandler, EventEmitter,
    ExternalPaths, FocusHandle, Focusable, Image, KeyContext, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, Render, ScrollEvent, SharedString, UTF16Selection, Window,
    anchored, deferred, div, point, prelude::*, px, size,
};
use markdown::blocks::{Blocks, Role};
use markdown::list::{self, Enter};
use markdown::preview::{self, Kind, Piece, Projection};
use markdown::table::Edit;
use notes_core::buffer::{Buffer, EditKind, Selection};
use notes_core::config::Math;
use notes_core::search::Query;
use unicode_segmentation::GraphemeCursor;

use crate::keymap::*;
use crate::media::Media;
use crate::{assets, theme};
use element::EditorElement;
use layout::{Env, LineLayout, Row, Spec};
pub use layout::{Fonts, Look};
use popup::Popup;
pub use table::Place;
pub use view::LinkTarget;
use view::{CodeCache, FoldKey, Hit};

/// Room for the scroll bar.
const TOP: u16 = 28;
const RIGHT_MARGIN: Pixels = px(20.);

#[derive(Debug, Clone)]
pub enum EditorEvent {
    Changed,
    Follow(LinkTarget),
    PasteImage(Image),
    /// Ctrl and the wheel: the text should be bigger or smaller.
    Zoom(Pixels),
    DropFiles(Vec<PathBuf>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reveal {
    /// Scroll as little as possible.
    Nearest,
    Center,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct LayoutKey {
    text: String,
    spec: Spec,
}

/// First visible line and how much of it is scrolled away.
#[derive(Debug, Clone, Copy, Default)]
struct ScrollPosition {
    line: usize,
    offset: Pixels,
}

struct VisibleLine {
    line: usize,
    start: usize,
    /// Relative to the top of the editor.
    y: Pixels,
    layout: Rc<LineLayout>,
}

pub struct Editor {
    focus: FocusHandle,
    buffer: Buffer,
    selection: Selection,
    /// Unfinished input of an IME or a dead key.
    marked: Option<Range<usize>>,
    /// Horizontal position kept while moving vertically.
    goal_x: Option<Pixels>,
    /// Whole words or lines selected by a double or triple click.
    drag_origin: Option<(Range<usize>, usize)>,
    dragging_scrollbar: bool,
    matches: Vec<Range<usize>>,

    multiline: bool,
    placeholder: SharedString,
    fonts: Fonts,
    /// Empty space above the first line, it scrolls away.
    top: u16,

    /// Path of the note, links are relative to it.
    path: PathBuf,
    media: Rc<Media>,
    media_generation: u64,
    /// Live preview, otherwise highlighted source.
    live: bool,
    blocks: Blocks,
    /// Revision and the line with `$|$`.
    blocks_revision: Option<(u64, Option<(usize, usize)>)>,
    code: CodeCache,
    tables: view::TableCache,
    folds: HashMap<FoldKey, bool>,
    /// Selection from before the mouse button was pressed.
    frozen: Option<Selection>,
    pressed_link: Option<LinkTarget>,
    popup: Option<Popup>,
    input: math_input::Input,
    assist: Math,
    /// Something was removed while leaving a template.
    cleaned: bool,
    /// The mouse is over something that can be clicked.
    hovering: bool,
    find: Option<Query>,
    found: Vec<Range<usize>>,
    found_revision: Option<u64>,
    /// Keeps a line at this height although lines above it change.
    anchor: Option<(usize, Pixels)>,
    scroll: ScrollPosition,
    scroll_x: Pixels,
    reveal: Option<Reveal>,
    /// Time of the last input that has not been painted yet.
    input_time: Option<Instant>,
    bounds: Bounds<Pixels>,
    visible: Vec<VisibleLine>,
    /// Layouts used in this and the previous frame.
    cache: HashMap<LayoutKey, Rc<LineLayout>>,
    old_cache: HashMap<LayoutKey, Rc<LineLayout>>,
    cache_width: Option<Pixels>,
}

impl EventEmitter<EditorEvent> for Editor {}

impl Editor {
    pub fn note(
        text: String,
        path: PathBuf,
        live: bool,
        fonts: Fonts,
        media: Rc<Media>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::new(text, true, "".into(), fonts, cx);
        this.path = path;
        this.media = media;
        this.live = live;
        this.top = TOP;
        this
    }

    /// Several lines of text without any help.
    pub fn plain(text: String, fonts: Fonts, cx: &mut Context<Self>) -> Self {
        let mut this = Self::new(text, true, "".into(), fonts, cx);
        this.assist = Math {
            menu: false,
            auto_brackets: false,
            ..Math::default()
        };
        this
    }

    pub fn input(placeholder: &'static str, fonts: Fonts, cx: &mut Context<Self>) -> Self {
        Self::new(String::new(), false, placeholder.into(), fonts, cx)
    }

    fn new(
        text: String,
        multiline: bool,
        placeholder: SharedString,
        fonts: Fonts,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            focus: cx.focus_handle(),
            buffer: Buffer::new(text),
            selection: Selection::default(),
            marked: None,
            goal_x: None,
            drag_origin: None,
            dragging_scrollbar: false,
            matches: Vec::new(),
            multiline,
            placeholder,
            fonts,
            top: 0,
            path: PathBuf::new(),
            media: Rc::default(),
            media_generation: 0,
            live: false,
            blocks: Blocks::default(),
            blocks_revision: None,
            code: CodeCache::default(),
            tables: Default::default(),
            folds: HashMap::new(),
            frozen: None,
            pressed_link: None,
            popup: None,
            input: Default::default(),
            assist: Math::default(),
            cleaned: false,
            hovering: false,
            find: None,
            found: Vec::new(),
            found_revision: None,
            anchor: None,
            scroll: ScrollPosition::default(),
            scroll_x: px(0.),
            reveal: None,
            input_time: None,
            bounds: Bounds::default(),
            visible: Vec::new(),
            cache: HashMap::new(),
            old_cache: HashMap::new(),
            cache_width: None,
        }
    }

    pub fn set_fonts(&mut self, fonts: Fonts, cx: &mut Context<Self>) {
        self.fonts = fonts;
        // Nothing laid out so far has the right size.
        self.cache.clear();
        self.tables.clear();
        self.cache_width = None;
        cx.notify();
    }

    pub fn text(&self) -> &str {
        self.buffer.text()
    }

    pub fn revision(&self) -> u64 {
        self.buffer.revision()
    }

    pub fn set_assist(&mut self, assist: Math) {
        self.assist = assist;
    }

    pub fn set_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.path = path;
        self.cache.clear();
        cx.notify();
    }

    /// Highlights all matches, `None` removes them.
    pub fn set_find(&mut self, query: Option<Query>, cx: &mut Context<Self>) {
        self.find = query;
        self.found_revision = None;
        self.update_found();
        cx.notify();
    }

    fn update_found(&mut self) {
        if self.found_revision == Some(self.buffer.revision()) {
            return;
        }
        self.found_revision = Some(self.buffer.revision());
        self.found = match &self.find {
            None => Vec::new(),
            Some(query) => query
                .search_text(self.buffer.text())
                .into_iter()
                .flat_map(|found| {
                    let start = self.buffer.line_range(found.line).start;
                    let ranges = found.ranges.into_iter();
                    ranges.map(move |range| start + range.start..start + range.end)
                })
                .collect(),
        };
    }

    /// Number of the selected match from 1 and their count.
    pub fn find_position(&self) -> (usize, usize) {
        let selected = self.selection.range();
        let current = self.found.iter().position(|range| *range == selected);
        (current.map_or(0, |ix| ix + 1), self.found.len())
    }

    /// Selects a match; `None` stays at the cursor if there is one.
    pub fn find_next(&mut self, forward: Option<bool>, cx: &mut Context<Self>) {
        self.update_found();
        let selected = self.selection.range();
        let next = match forward {
            Some(false) => {
                (self.found.iter().rfind(|range| range.end <= selected.start)).or(self.found.last())
            }
            _ => {
                let from = if forward.is_some() {
                    selected.end
                } else {
                    selected.start
                };
                (self.found.iter().find(|range| range.start >= from)).or(self.found.first())
            }
        };
        if let Some(range) = next.cloned() {
            self.move_to(range.start, false, cx);
            self.move_to(range.end, true, cx);
            self.reveal = Some(Reveal::Center);
        }
    }

    /// Selects everything, or puts the cursor to the end.
    pub fn select_all(&mut self, selected: bool, cx: &mut Context<Self>) {
        let end = self.text().len();
        self.move_to(if selected { 0 } else { end }, false, cx);
        self.move_to(end, selected, cx);
    }

    pub fn selected_text(&self) -> &str {
        &self.text()[self.selection.range()]
    }

    /// Inserts at the cursor as one step of undo.
    pub fn insert_at_cursor(&mut self, text: &str, cx: &mut Context<Self>) {
        self.buffer.break_undo();
        self.insert(text, EditKind::Other, cx);
    }

    /// Line and column for the status bar, both from 1.
    pub fn position(&self) -> (usize, usize) {
        let line = self.buffer.line_of(self.selection.head);
        let start = self.buffer.line_range(line).start;
        let column = self.buffer.text()[start..self.selection.head]
            .chars()
            .count();
        (line + 1, column + 1)
    }

    /// Replaces the text of an input field and selects `selected` in it.
    pub fn set_input(&mut self, text: &str, selected: Range<usize>, cx: &mut Context<Self>) {
        self.buffer.replace_all(text, self.selection);
        self.selection = Selection {
            anchor: selected.start,
            head: selected.end,
        };
        self.changed(cx);
    }

    /// Takes over content changed on disk, keeping the cursor in place.
    pub fn reload(&mut self, text: &str, cx: &mut Context<Self>) {
        let (range, inserted) = self.buffer.replace_all(text, self.selection);
        let shift = |offset: usize| {
            if offset <= range.start {
                offset
            } else if offset >= range.end {
                offset - range.len() + inserted
            } else {
                range.start
            }
        };
        self.selection = Selection {
            anchor: shift(self.selection.anchor),
            head: shift(self.selection.head),
        };
        self.marked = None;
        self.frozen = None;
        self.popup = None;
        self.input.clear();
        self.matches.clear();
        cx.notify();
    }

    /// Selects `range` (bytes within `line`), highlights it and scrolls to it.
    pub fn show_match(&mut self, line: usize, range: Range<usize>, cx: &mut Context<Self>) {
        let bounds = self
            .buffer
            .line_range(line.min(self.buffer.line_count() - 1));
        let clamp = |offset: usize| {
            let mut offset = (bounds.start + offset).min(bounds.end);
            while !self.buffer.text().is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        };
        let range = clamp(range.start)..clamp(range.end);
        self.selection = Selection {
            anchor: range.start,
            head: range.end,
        };
        self.matches = vec![range];
        self.reveal = Some(Reveal::Center);
        self.goal_x = None;
        self.buffer.break_undo();
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.popup = None;
        self.frozen = None;
        self.matches.clear();
        self.reveal = Some(Reveal::Nearest);
        cx.emit(EditorEvent::Changed);
        cx.notify();
    }

    fn replace(&mut self, range: Range<usize>, new: &str, kind: EditKind, cx: &mut Context<Self>) {
        self.input_time.get_or_insert_with(Instant::now);
        let revision = self.buffer.revision();
        let edited = range.clone();
        let end = self.buffer.edit(range, new, kind, self.selection);
        if !self.input.is_idle() {
            self.input.edited(&edited, end - edited.start);
        }
        self.selection = Selection::caret(end);
        self.marked = None;
        if self.buffer.revision() == revision {
            self.reveal = Some(Reveal::Nearest);
            return cx.notify();
        }
        self.changed(cx);
    }

    fn insert(&mut self, new: &str, kind: EditKind, cx: &mut Context<Self>) {
        self.replace(self.selection.range(), new, kind, cx);
    }

    fn move_to(&mut self, offset: usize, extend: bool, cx: &mut Context<Self>) {
        self.input_time.get_or_insert_with(Instant::now);
        self.selection.head = offset;
        if !extend {
            self.selection.anchor = offset;
        }
        self.goal_x = None;
        self.marked = None;
        self.matches.clear();
        self.popup = None;
        self.reveal = Some(Reveal::Nearest);
        self.buffer.break_undo();
        if self.frozen.is_none() {
            self.settle_input(cx);
        }
        self.keep_cursor_in_place();
        cx.notify();
    }

    /// The cursor may have left a template.
    fn settle_input(&mut self, cx: &mut Context<Self>) {
        self.input.forget_wrapped();
        self.leave_templates();
        if std::mem::take(&mut self.cleaned) {
            cx.emit(EditorEvent::Changed);
        }
    }

    fn keep_cursor_in_place(&mut self) {
        let line = self.buffer.line_of(self.selection.head);
        let visible = self.visible.iter().find(|visible| visible.line == line);
        self.anchor = visible.map(|visible| (line, visible.y));
    }

    // Positions in the text.

    fn previous(&self, offset: usize) -> usize {
        GraphemeCursor::new(offset, self.text().len(), true)
            .prev_boundary(self.text(), 0)
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    fn next(&self, offset: usize) -> usize {
        GraphemeCursor::new(offset, self.text().len(), true)
            .next_boundary(self.text(), 0)
            .ok()
            .flatten()
            .unwrap_or(self.text().len())
    }

    fn word_left(&self, offset: usize) -> usize {
        let before = &self.text()[..offset];
        let trimmed = before.trim_end();
        let Some(last) = trimmed.chars().next_back() else {
            return 0;
        };
        trimmed
            .trim_end_matches(|c| char_class(c) == char_class(last))
            .len()
    }

    fn word_right(&self, offset: usize) -> usize {
        let after = &self.text()[offset..];
        let trimmed = after.trim_start();
        let Some(first) = trimmed.chars().next() else {
            return self.text().len();
        };
        let rest = trimmed.trim_start_matches(|c| char_class(c) == char_class(first));
        self.text().len() - rest.len()
    }

    fn word_at(&self, offset: usize) -> Range<usize> {
        let line = self.buffer.line_range(self.buffer.line_of(offset));
        let text = self.text();
        let class = text[offset..line.end]
            .chars()
            .next()
            .or(text[line.start..offset].chars().next_back())
            .map(char_class);
        let Some(class) = class else {
            return offset..offset;
        };
        let same = |c: char| char_class(c) == class;
        let start = line.start + text[line.start..offset].trim_end_matches(same).len();
        let end = line.end - text[offset..line.end].trim_start_matches(same).len();
        start..end
    }

    fn visual_line_edge(&mut self, end: bool, window: &Window) -> usize {
        let line = self.buffer.line_of(self.selection.head);
        let range = self.buffer.line_range(line);
        let layout = self.line_layout(line, window);
        let relative = self.selection.head.min(range.end) - range.start;
        let (cell, ix) = layout.row_of(relative);
        let rows = layout.rows_in(cell);
        let row = &rows[ix];
        if !end {
            // First non-blank character, then the very start.
            let start = range.start + row.source.start;
            let text = &self.text()[start..range.start + row.source.end];
            let indent = text.len() - text.trim_start().len();
            return if self.selection.head == start + indent {
                start
            } else {
                start + indent
            };
        }
        let end = range.start + row.source.end;
        if ix + 1 < rows.len() {
            // The wrap position itself is already drawn on the next row.
            self.previous(end)
        } else {
            end
        }
    }

    /// Moves by visual rows and keeps the horizontal position.
    fn move_vertically(
        &mut self,
        rows: isize,
        extend: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let mut line = self.buffer.line_of(self.selection.head);
        let start = self.buffer.line_range(line).start;
        let mut layout = self.line_layout(line, window);
        let (mut cell, mut row) = layout.row_of(self.selection.head - start);
        let x = self
            .goal_x
            .unwrap_or_else(|| layout.rows_in(cell)[row].x_for_offset(self.selection.head - start));
        for _ in 0..rows.unsigned_abs() {
            if rows < 0 {
                if row > 0 {
                    row -= 1;
                } else if line > 0 {
                    line -= 1;
                    if self.is_hidden_delimiter(line) {
                        line -= 1;
                    }
                    layout = self.line_layout(line, window);
                    cell = layout.cell_at(x);
                    row = layout.rows_in(cell).len() - 1;
                } else {
                    return self.move_to(0, extend, cx);
                }
            } else if row + 1 < layout.rows_in(cell).len() {
                row += 1;
            } else if line + 1 < self.buffer.line_count() {
                line += 1;
                if self.is_hidden_delimiter(line) && line + 1 < self.buffer.line_count() {
                    line += 1;
                }
                layout = self.line_layout(line, window);
                cell = layout.cell_at(x);
                row = 0;
            } else {
                return self.move_to(self.text().len(), extend, cx);
            }
        }
        let rows = layout.rows_in(cell);
        let offset = self.offset_in_row(line, &rows[row], row + 1 == rows.len(), x);
        self.move_to(offset, extend, cx);
        self.goal_x = Some(x);
    }

    fn offset_in_row(&self, line: usize, row: &Row, is_last: bool, x: Pixels) -> usize {
        let start = self.buffer.line_range(line).start;
        let offset = start + row.offset_for_x(x);
        if !is_last && offset == start + row.source.end {
            self.previous(offset)
        } else {
            offset
        }
    }

    /// Place of the cursor at `offset`, relative to the editor.
    fn cursor_bounds(&self, offset: usize) -> Option<Bounds<Pixels>> {
        let line = self.visible.iter().rfind(|line| line.start <= offset)?;
        let relative = offset - line.start;
        let (cell, row) = line.layout.row_of(relative);
        let row = &line.layout.rows_in(cell)[row];
        let (top, height) = line.layout.cursor(row);
        let x = row.x_for_offset(relative) - self.scroll_x;
        Some(Bounds::new(point(x, line.y + top), size(px(2.), height)))
    }

    fn page_rows(&self) -> isize {
        let row = px(self.fonts.size * 1.55);
        ((self.bounds.size.height / row) as isize - 2).max(1)
    }

    fn offset_at(&self, position: Point<Pixels>) -> Option<usize> {
        let local = position - self.bounds.origin;
        let line = self
            .visible
            .iter()
            .find(|line| local.y < line.y + line.layout.height)
            .or(self.visible.last())?;
        let x = local.x + self.scroll_x;
        let (row, is_last) = line.layout.row_at(x, local.y - line.y);
        Some(self.offset_in_row(line.line, row, is_last, x))
    }

    // Layout and scrolling.

    fn line_layout(&mut self, line: usize, window: &Window) -> Rc<LineLayout> {
        self.update_blocks();
        let mut spec = if self.multiline {
            self.spec(line)
        } else {
            Spec::default()
        };
        if spec.table.is_some() {
            let widths = self.table_widths(line, &spec, window);
            spec.table
                .iter_mut()
                .for_each(|t| t.widths = widths.clone());
        }
        let range = self.buffer.line_range(line);
        let text = &self.buffer.text()[range.clone()];
        let marked = self
            .marked
            .as_ref()
            .filter(|m| m.start >= range.start && m.end <= range.end)
            .map(|m| m.start - range.start..m.end - range.start);
        let key = LayoutKey {
            text: text.to_owned(),
            spec,
        };
        if marked.is_none() {
            if let Some(layout) = self.cache.get(&key) {
                return layout.clone();
            }
            if let Some(layout) = self.old_cache.remove(&key) {
                self.cache.insert(key, layout.clone());
                return layout;
            }
        }
        let spec = &key.spec;
        let projection = if self.multiline {
            preview::project(text, spec.role, spec.prefix, &spec.view)
        } else {
            plain(text)
        };
        let width = self
            .multiline
            .then_some((self.bounds.size.width - RIGHT_MARGIN).max(px(60.)));
        let env = Env {
            fonts: &self.fonts,
            media: &self.media,
            source: &self.path,
            width,
            window,
        };
        let cacheable = marked.is_none();
        let layout = Rc::new(match &spec.table {
            Some(table) => {
                let header = table.is_header;
                let cells = preview::project_cells(text, spec.prefix, &spec.view, header);
                layout::lay_out_table(text, cells, spec, table, &env)
            }
            None => layout::lay_out(text, projection, spec, marked, &env),
        });
        if cacheable && !layout.pending {
            self.cache.insert(key, layout.clone());
        }
        layout
    }

    /// Called once per frame: fixes the scroll position and lays out what is visible.
    fn prepare(&mut self, bounds: Bounds<Pixels>, window: &Window) {
        self.bounds = bounds;
        self.old_cache = std::mem::take(&mut self.cache);
        if self.cache_width != Some(bounds.size.width) {
            self.cache_width = Some(bounds.size.width);
            self.old_cache.clear();
            self.tables.clear();
        }
        if self.media_generation != self.media.generation() {
            self.media_generation = self.media.generation();
            self.old_cache.clear();
            self.tables.clear();
        }
        if !self.multiline {
            return self.prepare_input(window);
        }
        self.update_found();
        let last = self.buffer.line_count() - 1;
        self.scroll.line = self.scroll.line.min(last);
        if let Some((line, y)) = self.anchor.take()
            && line <= last
        {
            self.scroll = ScrollPosition { line, offset: -y };
            self.normalize_scroll(window);
        }
        if let Some(reveal) = self.reveal.take() {
            self.reveal_cursor(reveal, window);
        }
        self.normalize_scroll(window);

        self.visible.clear();
        let mut y = -self.scroll.offset;
        for line in self.scroll.line..self.buffer.line_count() {
            if y >= bounds.size.height {
                break;
            }
            let layout = self.line_layout(line, window);
            let height = layout.height;
            self.visible.push(VisibleLine {
                line,
                start: self.buffer.line_range(line).start,
                y,
                layout,
            });
            y += height;
        }
    }

    fn prepare_input(&mut self, window: &Window) {
        let layout = self.line_layout(0, window);
        let x = layout.rows[0].x_for_offset(self.selection.head);
        let width = self.bounds.size.width - px(2.);
        self.scroll_x = self.scroll_x.min(x).max(x - width).max(px(0.));
        self.visible = vec![VisibleLine {
            line: 0,
            start: 0,
            y: px(0.),
            layout,
        }];
    }

    fn normalize_scroll(&mut self, window: &Window) {
        while self.scroll.offset < px(0.) && self.scroll.line > 0 {
            self.scroll.line -= 1;
            let height = self.line_layout(self.scroll.line, window).height;
            self.scroll.offset += height;
        }
        self.scroll.offset = self.scroll.offset.max(px(0.));
        loop {
            let layout = self.line_layout(self.scroll.line, window);
            if self.scroll.offset < layout.height {
                break;
            }
            if self.scroll.line + 1 == self.buffer.line_count() {
                // The last row always stays visible.
                let last = layout.rows.last().map_or(px(0.), |row| row.height);
                self.scroll.offset = (layout.height - last).max(px(0.));
                // Folded lines have no rows to show.
                while self.scroll.line > 0
                    && self.line_layout(self.scroll.line, window).height == px(0.)
                {
                    self.scroll.line -= 1;
                }
                break;
            }
            self.scroll.offset -= layout.height;
            self.scroll.line += 1;
        }
    }

    fn reveal_cursor(&mut self, reveal: Reveal, window: &Window) {
        let line = self.buffer.line_of(self.selection.head);
        let layout = self.line_layout(line, window);
        let start = self.buffer.line_range(line).start;
        let (cell, row) = layout.row_of(self.selection.head.saturating_sub(start));
        let (top, height) = layout.cursor(&layout.rows_in(cell)[row]);
        let viewport = self.bounds.size.height;
        let space_above = match reveal {
            Reveal::Center => (viewport - height) / 2.,
            Reveal::Nearest => {
                if (line, top) < (self.scroll.line, self.scroll.offset) {
                    self.scroll = ScrollPosition { line, offset: top };
                    return;
                }
                let mut y = top - self.scroll.offset;
                for above in self.scroll.line..line {
                    if y > viewport {
                        break;
                    }
                    y += self.line_layout(above, window).height;
                }
                if y + height <= viewport {
                    return;
                }
                viewport - height
            }
        };
        self.scroll = ScrollPosition {
            line,
            offset: top - space_above.max(px(0.)),
        };
    }

    fn scroll_by(&mut self, delta: Pixels, cx: &mut Context<Self>) {
        self.scroll.offset += delta;
        cx.notify();
    }

    fn drag_scrollbar(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let fraction = (y - self.bounds.top()) / self.bounds.size.height;
        let line = (fraction.clamp(0., 1.) * self.buffer.line_count() as f32) as usize;
        self.scroll = ScrollPosition {
            line: line.min(self.buffer.line_count() - 1),
            offset: px(0.),
        };
        cx.notify();
    }

    // Mouse.

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.clone().focus(window, cx);
        let Some(offset) = self.offset_at(event.position) else {
            return;
        };
        if event.button == MouseButton::Middle {
            if let Some(text) = cx.read_from_primary().and_then(|item| item.text()) {
                self.move_to(offset, false, cx);
                self.insert_text(&text, cx);
            }
            return;
        }
        self.pressed_link = None;
        if event.click_count == 1 && !event.modifiers.shift {
            match self.hit(event.position) {
                Some(Hit::Checkbox(offset)) => return self.toggle_checkbox(offset, cx),
                Some(Hit::Fold(key, folded)) => {
                    self.folds.insert(key, !folded);
                    return cx.notify();
                }
                Some(Hit::Link { target, revealed }) if !revealed || event.modifiers.control => {
                    self.pressed_link = Some(target);
                }
                _ => {}
            }
        }
        // Until the button is released, so that the text stays in place.
        self.frozen.get_or_insert(self.selection);
        let range = match event.click_count {
            2 => self.word_at(offset),
            3.. => {
                let line = self.buffer.line_of(offset);
                let end = if line + 1 < self.buffer.line_count() {
                    self.buffer.line_range(line + 1).start
                } else {
                    self.text().len()
                };
                self.buffer.line_range(line).start..end
            }
            _ => offset..offset,
        };
        if event.modifiers.shift && event.click_count == 1 {
            let anchor = self.selection.anchor;
            self.drag_origin = Some((anchor..anchor, 1));
            return self.move_to(offset, true, cx);
        }
        self.drag_origin = Some((range.clone(), event.click_count));
        self.move_to(range.start, false, cx);
        self.move_to(range.end, true, cx);
        // The clicked place is visible already.
        self.reveal = None;
        self.anchor = None;
    }

    fn mouse_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((origin, clicks)) = self.drag_origin.clone() else {
            return;
        };
        let Some(offset) = self.offset_at(event.position) else {
            return;
        };
        let target = match clicks {
            2 => self.word_at(offset),
            3.. => self.buffer.line_range(self.buffer.line_of(offset)),
            _ => offset..offset,
        };
        let selection = if target.start < origin.start {
            Selection {
                anchor: origin.end,
                head: target.start,
            }
        } else {
            Selection {
                anchor: origin.start,
                head: target.end.max(origin.end),
            }
        };
        if selection != self.selection {
            self.selection = selection;
            self.matches.clear();
            cx.notify();
        }
        let above = self.bounds.top() - event.position.y;
        let below = event.position.y - self.bounds.bottom();
        if self.multiline && (above > px(0.) || below > px(0.)) {
            self.scroll_by(if above > px(0.) { -above } else { below }, cx);
        }
    }

    fn mouse_up(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.pressed_link.take()
            && self.selection.is_empty()
        {
            // Following a link does not move the cursor to it.
            self.selection = self.frozen.take().unwrap_or(self.selection);
            self.drag_origin = None;
            cx.emit(EditorEvent::Follow(target));
            return cx.notify();
        }
        if self.frozen.take().is_some() {
            self.settle_input(cx);
            self.keep_cursor_in_place();
            self.reveal = Some(Reveal::Nearest);
            cx.notify();
        }
        if self.drag_origin.take().is_some() && !self.selection.is_empty() {
            let text = self.text()[self.selection.range()].to_owned();
            cx.write_to_primary(ClipboardItem::new_string(text));
        }
    }

    // Editing.

    fn insert_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.multiline {
            self.insert(text, EditKind::Other, cx);
        } else {
            let line = text.lines().collect::<Vec<_>>().join(" ");
            self.insert(&line, EditKind::Other, cx);
        }
    }

    fn delete_to(&mut self, target: usize, cx: &mut Context<Self>) {
        let head = self.selection.head;
        let range = if self.selection.is_empty() {
            let target = self.inside_cell(target);
            if target == head {
                return;
            }
            head.min(target)..head.max(target)
        } else {
            self.selection.range()
        };
        self.replace(range, "", EditKind::Deleting, cx);
    }

    fn new_line(&mut self, cx: &mut Context<Self>) {
        if self.split_display(cx) {
            return;
        }
        let line = self.buffer.line_of(self.selection.range().start);
        let range = self.buffer.line_range(line);
        self.update_blocks();
        let column = self.selection.range().start.min(range.end) - range.start;
        let text = self.buffer.line(line);
        let action = match self.blocks.lines[line].role {
            Role::Text => list::on_enter(text),
            _ => Enter::Continue(leading_space(text).to_owned()),
        };
        match action {
            Enter::Finish if self.selection.is_empty() && column == text.len() => {
                self.replace(range, "", EditKind::Other, cx)
            }
            Enter::Finish => self.insert("\n", EditKind::Other, cx),
            // Before the marker there is nothing to continue.
            Enter::Continue(prefix) if column < prefix.len().min(text.len()) => {
                self.insert("\n", EditKind::Other, cx)
            }
            Enter::Continue(prefix) => self.insert(&format!("\n{prefix}"), EditKind::Other, cx),
        }
    }

    /// Indents list items and selected lines; elsewhere inserts a tab.
    fn indent(&mut self, outdent: bool, cx: &mut Context<Self>) {
        let selected = self.selection.range();
        let first = self.buffer.line_of(selected.start);
        let mut last = self.buffer.line_of(selected.end);
        if last > first && self.buffer.line_range(last).start == selected.end {
            last -= 1;
        }
        let is_list = list::marker_len(self.buffer.line(first)).is_some();
        if !outdent && first == last && !is_list {
            return self.insert("\t", EditKind::Other, cx);
        }
        let start = self.buffer.line_range(first).start;
        let end = self.buffer.line_range(last).end;
        let mut new = String::new();
        let (mut anchor, mut head) = (self.selection.anchor, self.selection.head);
        for line in first..=last {
            let range = self.buffer.line_range(line);
            let text = self.buffer.line(line);
            let removed = if !outdent {
                0
            } else if text.starts_with('\t') {
                1
            } else {
                text.bytes().take(4).take_while(|b| *b == b' ').count()
            };
            let added = usize::from(!outdent && !text.is_empty());
            for (old, new) in [
                (self.selection.anchor, &mut anchor),
                (self.selection.head, &mut head),
            ] {
                if old >= range.start {
                    *new = *new + added - removed.min(old - range.start);
                }
            }
            if added > 0 {
                new.push('\t');
            }
            new.push_str(&text[removed..]);
            if line < last {
                new.push('\n');
            }
        }
        self.replace(start..end, &new, EditKind::Other, cx);
        self.selection = Selection { anchor, head };
    }

    fn move_in_table(&mut self, edit: Edit, cx: &mut Context<Self>) {
        if !self.edit_table(edit, cx) {
            cx.propagate();
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        if self.selection.is_empty() {
            return false;
        }
        let text = self.text()[self.selection.range()].to_owned();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    fn history(&mut self, selection: Option<Selection>, cx: &mut Context<Self>) {
        if let Some(selection) = selection {
            self.selection = selection;
            self.marked = None;
            self.input.clear();
            self.changed(cx);
        }
    }

    // Offsets for input methods are in UTF-16.

    fn to_utf16(&self, offset: usize) -> usize {
        self.text()[..offset].encode_utf16().count()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut units = 0;
        for (ix, c) in self.text().char_indices() {
            if units >= offset {
                return ix;
            }
            units += c.len_utf16();
        }
        self.text().len()
    }

    fn input_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|r| self.offset_from_utf16(r.start)..self.offset_from_utf16(r.end))
            .or(self.marked.clone())
            .unwrap_or(self.selection.range())
    }
}

/// Input fields show their text as it is.
fn plain(text: &str) -> Projection {
    let whole = Piece {
        range: 0..text.len(),
        style: Default::default(),
        kind: Kind::Text,
    };
    Projection {
        pieces: Vec::from_iter((!text.is_empty()).then_some(whole)),
        ..Projection::default()
    }
}

fn leading_space(text: &str) -> &str {
    &text[..text.len() - text.trim_start_matches([' ', '\t']).len()]
}

fn char_class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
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
        Some(self.text()[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let range = self.selection.range();
        Some(UTF16Selection {
            range: self.to_utf16(range.start)..self.to_utf16(range.end),
            reversed: self.selection.head < self.selection.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.marked.as_ref()?;
        Some(self.to_utf16(marked.start)..self.to_utf16(marked.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        self.input.composed = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.multiline && text.contains('\n') {
            return;
        }
        let range = self.input_range(range);
        if self.multiline {
            if self.marked.take().is_some() {
                // A dead key is replaced by the character it makes.
                let selected = self.input.composed.take().unwrap_or_default();
                let start = range.start;
                self.replace(range, &selected, EditKind::Typing, cx);
                self.selection = Selection {
                    anchor: start,
                    head: start + selected.len(),
                };
            } else if range != self.selection.range() {
                self.selection = Selection {
                    anchor: range.start,
                    head: range.end,
                };
            }
            if !self.typed(text, cx) {
                self.insert(text, EditKind::Typing, cx);
            }
            return self.update_popup();
        }
        self.replace(range, text, EditKind::Typing, cx);
        self.update_popup();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.input_range(range);
        let start = range.start;
        if self.multiline && self.marked.is_none() && !range.is_empty() {
            self.input.composed = Some(self.text()[range.clone()].to_owned());
        }
        self.replace(range, text, EditKind::Typing, cx);
        if text.is_empty() {
            return;
        }
        self.marked = Some(start..start + text.len());
        if let Some(selected) = selected {
            let base = self.to_utf16(start);
            let at = self.offset_from_utf16(base + selected.end);
            self.selection = Selection::caret(at.min(start + text.len()));
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let offset = self.offset_from_utf16(range.start);
        let cursor = self.cursor_bounds(offset)?;
        Some(Bounds::new(bounds.origin + cursor.origin, cursor.size))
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

impl Editor {
    /// A formula in the menu, always in a box of the same size.
    fn render_symbol(&self, latex: &str, window: &Window) -> impl IntoElement + use<> {
        let scale = window.scale_factor();
        let color = theme::color(theme::GOLD);
        let formula = self.media.formula(latex, 17. * scale, false, color).ok();
        let picture = formula.map(|formula| {
            self.media.painted(&formula.image);
            let width = formula.width as f32 / scale;
            let height = (formula.ascent + formula.descent) as f32 / scale;
            let fit = (80. / width).min(26. / height).min(1.);
            gpui::img(formula.image)
                .w(px(width * fit))
                .h(px(height * fit))
        });
        div()
            .flex_none()
            .w(px(84.))
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .children(picture)
    }

    fn render_popup(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let popup = self.popup.as_ref()?;
        let place = self.cursor_bounds(popup.range.start)?;
        let position = self.bounds.origin + place.bottom_left() + point(px(0.), px(4.));
        let items = popup.items.iter().enumerate().map(|(ix, item)| {
            div()
                .id(ix)
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .when(ix == popup.selected, |div| {
                    div.bg(theme::color(theme::HIGHLIGHT))
                })
                .children(
                    item.formula
                        .as_ref()
                        .map(|latex| self.render_symbol(latex, window)),
                )
                .children(
                    item.icon
                        .map(|(name, color)| assets::icon(name, 15., theme::color(color))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(item.label.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(theme::color(theme::MUTED))
                        .child(item.detail.clone()),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(popup) = &mut this.popup {
                            popup.selected = ix;
                        }
                        this.confirm_popup(cx);
                    }),
                )
        });
        let list = div()
            .id("popup")
            .occlude()
            .w(px(340.))
            .max_h(px(264.))
            .overflow_y_scroll()
            .track_scroll(&popup.scroll)
            .p_1()
            .flex()
            .flex_col()
            .rounded_lg()
            .bg(theme::color(theme::OVERLAY))
            .border_1()
            .border_color(theme::color(theme::HIGHLIGHT))
            .shadow_lg()
            .children(items);
        Some(deferred(
            anchored().position(position).snap_to_window().child(list),
        ))
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Registers movement actions as pairs: plain and extending the selection.
macro_rules! movements {
    ($div:expr, $cx:expr, $(($move:ident, $select:ident, $target:expr)),* $(,)?) => {
        $div$(
            .on_action($cx.listener(|this: &mut Editor, _: &$move, window, cx| {
                let target: fn(&mut Editor, bool, &mut Window) -> usize = $target;
                let offset = target(this, false, window);
                this.move_to(offset, false, cx)
            }))
            .on_action($cx.listener(|this: &mut Editor, _: &$select, window, cx| {
                let target: fn(&mut Editor, bool, &mut Window) -> usize = $target;
                let offset = target(this, true, window);
                this.move_to(offset, true, cx)
            }))
        )*
    };
}

macro_rules! vertical {
    ($div:expr, $cx:expr, $(($move:ident, $select:ident, $rows:expr)),* $(,)?) => {
        $div$(
            .on_action($cx.listener(|this: &mut Editor, _: &$move, window, cx| {
                let rows: fn(&Editor) -> isize = $rows;
                let rows = rows(this);
                if !this.move_in_popup(rows > 0, cx) {
                    this.move_vertically(rows, false, window, cx)
                }
            }))
            .on_action($cx.listener(|this: &mut Editor, _: &$select, window, cx| {
                let rows: fn(&Editor) -> isize = $rows;
                this.move_vertically(rows(this), true, window, cx)
            }))
        )*
    };
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut context = KeyContext::default();
        context.add("Editor");
        if self.multiline {
            context.add("multiline");
        }
        let element = div().key_context(context).track_focus(&self.focus);
        let element = movements!(
            element,
            cx,
            (Left, SelectLeft, |this, extend, _| {
                if extend || this.selection.is_empty() {
                    let offset = this.previous(this.selection.head);
                    this.over_cells(offset, false, extend)
                } else {
                    this.selection.range().start
                }
            }),
            (Right, SelectRight, |this, extend, _| {
                if extend || this.selection.is_empty() {
                    let offset = this.next(this.selection.head);
                    this.over_cells(offset, true, extend)
                } else {
                    this.selection.range().end
                }
            }),
            (WordLeft, SelectWordLeft, |this, extend, _| {
                let offset = this.word_left(this.selection.head);
                this.over_cells(offset, false, extend)
            }),
            (WordRight, SelectWordRight, |this, extend, _| {
                let offset = this.word_right(this.selection.head);
                this.over_cells(offset, true, extend)
            }),
            (LineStart, SelectLineStart, |this, _, window| {
                this.visual_line_edge(false, window)
            }),
            (LineEnd, SelectLineEnd, |this, _, window| {
                this.visual_line_edge(true, window)
            }),
            (DocumentStart, SelectDocumentStart, |_, _, _| 0),
            (DocumentEnd, SelectDocumentEnd, |this, _, _| this
                .text()
                .len()),
        );
        let element = vertical!(
            element,
            cx,
            (Up, SelectUp, |_| -1),
            (Down, SelectDown, |_| 1),
            (PageUp, SelectPageUp, |this| -this.page_rows()),
            (PageDown, SelectPageDown, |this| this.page_rows()),
        );
        element
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.move_to(0, false, cx);
                this.move_to(this.text().len(), true, cx);
                this.reveal = None;
            }))
            .on_action(cx.listener(|this, _: &Backspace, _, cx| {
                let had_popup = this.popup.is_some();
                if !this.delete_pair(cx) {
                    this.delete_to(this.previous(this.selection.head), cx);
                }
                if had_popup {
                    this.update_popup();
                }
            }))
            .on_action(cx.listener(|this, _: &Cancel, _, cx| {
                if this.popup.take().is_some() {
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &Bold, _, cx| {
                if this.multiline {
                    this.toggle_marker("**", cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Italic, _, cx| {
                if this.multiline {
                    this.toggle_marker("*", cx)
                }
            }))
            .on_action(cx.listener(|this, _: &InsertLink, _, cx| {
                if this.multiline {
                    this.insert_link(cx)
                }
            }))
            .on_action(cx.listener(|this, _: &InsertTable, _, cx| this.insert_table(cx)))
            .on_action(cx.listener(|this, _: &MoveRowUp, _, cx| {
                this.move_in_table(Edit::MoveRow { down: false }, cx)
            }))
            .on_action(cx.listener(|this, _: &MoveRowDown, _, cx| {
                this.move_in_table(Edit::MoveRow { down: true }, cx)
            }))
            .on_action(cx.listener(|this, _: &MoveColumnLeft, _, cx| {
                this.move_in_table(Edit::MoveColumn { right: false }, cx)
            }))
            .on_action(cx.listener(|this, _: &MoveColumnRight, _, cx| {
                this.move_in_table(Edit::MoveColumn { right: true }, cx)
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if !this.multiline {
                    return;
                }
                if let Some(offset) = this.offset_at(window.mouse_position()) {
                    this.move_to(offset, false, cx);
                }
                cx.emit(EditorEvent::DropFiles(paths.paths().to_vec()));
            }))
            .on_action(cx.listener(|this, _: &Delete, _, cx| {
                this.delete_to(this.next(this.selection.head), cx)
            }))
            .on_action(cx.listener(|this, _: &DeleteWordLeft, _, cx| {
                this.delete_to(this.word_left(this.selection.head), cx)
            }))
            .on_action(cx.listener(|this, _: &DeleteWordRight, _, cx| {
                this.delete_to(this.word_right(this.selection.head), cx)
            }))
            .on_action(cx.listener(|this, _: &NewLine, _, cx| {
                if !this.confirm_popup(cx) && !this.next_row(cx) {
                    this.new_line(cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Indent, _, cx| {
                if !this.confirm_popup(cx)
                    && !this.next_stop(false, cx)
                    && !this.step_cell(false, cx)
                {
                    this.indent(false, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Outdent, _, cx| {
                if !this.next_stop(true, cx) && !this.step_cell(true, cx) {
                    this.indent(true, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Undo, _, cx| {
                let selection = this.buffer.undo();
                this.history(selection, cx)
            }))
            .on_action(cx.listener(|this, _: &Redo, _, cx| {
                let selection = this.buffer.redo();
                this.history(selection, cx)
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                this.copy(cx);
            }))
            .on_action(cx.listener(|this, _: &Cut, _, cx| {
                if this.copy(cx) {
                    this.insert("", EditKind::Other, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| {
                let Some(item) = cx.read_from_clipboard() else {
                    return;
                };
                if let Some(text) = item.text() {
                    return this.insert_text(&text, cx);
                }
                let image = item.into_entries().find_map(|entry| match entry {
                    ClipboardEntry::Image(image) => Some(image),
                    _ => None,
                });
                if let Some(image) = image.filter(|_| this.multiline) {
                    cx.emit(EditorEvent::PasteImage(image));
                }
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                if this.multiline {
                    let line = px(this.fonts.size * 1.55 * 3.);
                    let delta = event.delta.pixel_delta(line);
                    if event.modifiers.control {
                        return cx.emit(EditorEvent::Zoom(delta.y));
                    }
                    this.scroll_by(-delta.y, cx)
                }
            }))
            .cursor_text()
            .w_full()
            .when(self.multiline, |div| div.h_full())
            .child(EditorElement(cx.entity()))
            .children(self.render_popup(window, cx))
    }
}
