//! Connects the projection with the editor: what is revealed, folded, colored
//! and what lies under the mouse.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use gpui::{Context, Pixels, Point, Window, px};
use markdown::blocks::{self, Block, BlockKind, Blocks, Callout, Role};
use markdown::preview::{self, Target, View};

use super::layout::{Content, Env, Spec, TableRow, Title, column_widths};
use super::{Editor, VisibleLine};
use crate::code::{self, LineColors};
use crate::media;

const QUOTE_LEFT: u16 = 16;
const BOX_SIDE: u16 = 14;
const BOX_ABOVE: u16 = 8;
/// Room for the icon of a callout.
const ICON: u16 = 24;
const TABLE_ABOVE: u16 = 6;
/// More rows do not decide about widths of columns.
const MEASURED_ROWS: usize = 300;

/// Identifies a callout while the text around it changes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FoldKey {
    header: String,
    /// Among callouts with the same header.
    ordinal: usize,
}

/// Something in the text that reacts to a click.
pub enum Hit {
    /// Offset of the character between the brackets.
    Checkbox(usize),
    Fold(FoldKey, bool),
    /// `revealed` when its source is visible.
    Link {
        target: LinkTarget,
        revealed: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Note(String),
    Url(String),
}

pub enum BoxKind {
    Quote,
    Callout(markdown::blocks::CalloutKind),
    Code,
}

/// Background of a block, relative to the editor.
pub struct BlockBox {
    pub kind: BoxKind,
    pub left: Pixels,
    pub right: Pixels,
    pub top: Pixels,
    pub bottom: Pixels,
}

struct CodeBlock {
    lines: Vec<String>,
    colors: Rc<Vec<LineColors>>,
}

/// Colors of code blocks, computed in the background.
#[derive(Default)]
pub struct CodeCache {
    done: HashMap<u64, Rc<Vec<LineColors>>>,
    running: HashSet<u64>,
    wanted: Vec<(u64, String, String)>,
    /// By the order of blocks, used while a new version is computed.
    previous: HashMap<usize, CodeBlock>,
    /// Hashes valid for the current text.
    hashes: HashMap<usize, u64>,
}

/// Widths of columns.
#[derive(Default)]
pub struct TableCache {
    /// By the block, valid for the current text.
    pub current: HashMap<usize, Rc<[u16]>>,
    /// By the content.
    known: HashMap<u64, Rc<[u16]>>,
}

impl TableCache {
    /// Everything has to be measured again.
    pub fn clear(&mut self) {
        self.current.clear();
        self.known.clear();
    }
}

impl CodeCache {
    pub fn text_changed(&mut self) {
        self.hashes.clear();
        if self.done.len() > 200 {
            self.done.clear();
        }
    }
}

impl Editor {
    /// Selection deciding what is revealed. It does not move while the mouse
    /// button is down, otherwise the text would run away from the pointer.
    fn view_selection(&self) -> Range<usize> {
        self.frozen.unwrap_or(self.selection).range()
    }

    fn view_lines(&self) -> Range<usize> {
        let selection = self.view_selection();
        let end = selection.end.min(self.text().len());
        self.buffer.line_of(selection.start.min(end))..self.buffer.line_of(end) + 1
    }

    fn block_revealed(&self, block: Option<usize>) -> bool {
        let selected = self.view_lines();
        self.blocks.chain(block).last().is_some_and(|ix| {
            let lines = &self.blocks.blocks[ix].lines;
            lines.start < selected.end && selected.start < lines.end
        })
    }

    /// Tables are edited as they are shown. Only a line that is not a whole
    /// row is seen as source, for example while it is being written by hand.
    fn table_line_revealed(&self, line: usize, block: Option<usize>) -> Option<bool> {
        let ix = self.blocks.chain(block).last()?;
        let block = &self.blocks.blocks[ix];
        let BlockKind::Table(aligns) = &block.kind else {
            return None;
        };
        if !self.view_lines().contains(&line) {
            return Some(false);
        }
        let cells = markdown::table::cells(self.buffer.line(line), 0).len();
        Some(line == block.lines.start + 1 || cells != aligns.len())
    }

    pub(super) fn update_blocks(&mut self) {
        let draft = self.drafted_formula();
        let version = Some((self.buffer.revision(), draft));
        if self.blocks_revision == version {
            return;
        }
        self.blocks_revision = version;
        if self.multiline {
            let lines = (0..self.buffer.line_count()).map(|line| match draft {
                Some((drafted, column)) if drafted == line => &self.buffer.line(line)[..column],
                _ => self.buffer.line(line),
            });
            self.blocks = Blocks::parse(lines);
            self.code.text_changed();
            self.tables.current.clear();
        }
    }

    fn fold_key(&self, ix: usize) -> FoldKey {
        let header = |block: &Block| {
            let line = block.lines.start;
            self.buffer.line(line)[self.blocks.lines[line].prefix..].to_owned()
        };
        let own = header(&self.blocks.blocks[ix]);
        let ordinal = self.blocks.blocks[..ix]
            .iter()
            .filter(|block| matches!(block.kind, BlockKind::Callout(_)) && header(block) == own)
            .count();
        FoldKey {
            header: own,
            ordinal,
        }
    }

    /// `None` when it cannot be folded.
    fn folded(&self, ix: usize, callout: &Callout) -> Option<bool> {
        let default = callout.folded?;
        if self.folds.is_empty() {
            return Some(default);
        }
        Some(*self.folds.get(&self.fold_key(ix)).unwrap_or(&default))
    }

    pub(super) fn spec(&mut self, line: usize) -> Spec {
        let info = self.blocks.lines[line];
        let range = self.buffer.line_range(line);
        let selection = self.view_selection();
        let inside = selection.start <= range.end && range.start <= selection.end;
        let revealed = match self.table_line_revealed(line, info.block) {
            Some(revealed) => revealed,
            None => self.block_revealed(info.block),
        };
        let mut spec = Spec {
            role: info.role,
            prefix: info.prefix,
            view: View {
                live: self.live,
                selection: inside.then(|| {
                    selection.start.max(range.start) - range.start
                        ..selection.end.min(range.end) - range.start
                }),
                block_revealed: revealed,
                callout: false,
                header: 0,
            },
            ..Spec::default()
        };
        if line == 0 {
            spec.above = self.top;
        }
        if info.role == Role::Code {
            spec.colors = self.code_colors(info.block, line);
        }
        let rendered = self.live && !revealed;
        let chain: Vec<_> = self.blocks.chain(info.block).collect();
        for ix in chain {
            let block = &self.blocks.blocks[ix];
            let (first, last) = (block.lines.start == line, block.lines.end == line + 1);
            match &block.kind {
                BlockKind::Quote if rendered => spec.left += QUOTE_LEFT,
                BlockKind::Callout(callout) => {
                    spec.view.callout = true;
                    if first {
                        spec.view.header = callout.header;
                    }
                    if !rendered {
                        continue;
                    }
                    let folded = self.folded(ix, callout);
                    spec.left += BOX_SIDE;
                    spec.right += BOX_SIDE;
                    if first {
                        spec.above += BOX_ABOVE;
                        spec.left += ICON;
                        spec.title = Some(Title {
                            kind: callout.kind,
                            name: callout.name.clone(),
                            folded,
                        });
                        if folded.is_some() {
                            spec.right += ICON;
                        }
                    } else if folded == Some(true) {
                        spec.collapsed = true;
                    }
                    if last || (first && folded == Some(true)) {
                        spec.below += BOX_ABOVE;
                    }
                }
                // Stays in place when the source is revealed.
                BlockKind::Code if self.live => {
                    spec.left += BOX_SIDE;
                    spec.right += BOX_SIDE;
                    if first {
                        let content = &self.buffer.line(line)[info.prefix..];
                        spec.label = Some(blocks::language(content).to_owned());
                    }
                }
                BlockKind::Table(aligns) if rendered => {
                    if first {
                        spec.above += TABLE_ABOVE;
                    }
                    if last {
                        spec.below += TABLE_ABOVE;
                    }
                    // The line with dashes.
                    if line == block.lines.start + 1 {
                        spec.collapsed = true;
                    } else {
                        spec.table = Some(TableRow {
                            aligns: aligns.as_slice().into(),
                            widths: Rc::default(),
                            is_header: first,
                        });
                    }
                }
                BlockKind::Math { complete: true } if self.live => {
                    if rendered && !first {
                        spec.collapsed = true;
                    } else if rendered || last {
                        let lines = block
                            .lines
                            .clone()
                            .map(|line| &self.buffer.line(line)[self.blocks.lines[line].prefix..]);
                        spec.formula = Some(blocks::block_latex(lines).into());
                        spec.formula_replaces = rendered;
                    }
                }
                _ => {}
            }
        }
        spec
    }

    /// Widths of columns of the table that `line` belongs to.
    pub(super) fn table_widths(&mut self, line: usize, spec: &Spec, window: &Window) -> Rc<[u16]> {
        let Some(ix) = self.blocks.lines[line].block else {
            return Rc::default();
        };
        if let Some(widths) = self.tables.current.get(&ix) {
            return widths.clone();
        }
        let block = &self.blocks.blocks[ix];
        let BlockKind::Table(aligns) = &block.kind else {
            return Rc::default();
        };
        let sides = px((spec.left + spec.right) as f32) + super::RIGHT_MARGIN;
        let available = self.bounds.size.width - sides;
        let rows = block
            .lines
            .clone()
            .filter(|line| *line != block.lines.start + 1);
        let rows = rows.take(MEASURED_ROWS);
        let mut hasher = DefaultHasher::new();
        (f32::from(available).to_bits(), aligns).hash(&mut hasher);
        for line in rows.clone() {
            (self.blocks.lines[line].prefix, self.buffer.line(line)).hash(&mut hasher);
        }
        let hash = hasher.finish();
        let known = self.tables.known.get(&hash).cloned();
        let widths = known.unwrap_or_else(|| {
            let view = View {
                live: true,
                ..View::default()
            };
            let cells = rows.map(|line| {
                let (text, prefix) = (self.buffer.line(line), self.blocks.lines[line].prefix);
                let is_header = line == block.lines.start;
                (text, preview::project_cells(text, prefix, &view, is_header))
            });
            let env = Env {
                fonts: &self.fonts,
                media: &self.media,
                source: &self.path,
                width: None,
                window,
            };
            column_widths(cells, aligns.len(), available, &env).into()
        });
        if self.tables.known.len() > 100 {
            self.tables.known.clear();
        }
        self.tables.known.insert(hash, widths.clone());
        self.tables.current.insert(ix, widths.clone());
        widths
    }

    // Code blocks.

    fn code_colors(&mut self, block: Option<usize>, line: usize) -> LineColors {
        let Some(ix) = block else {
            return Vec::new();
        };
        let range = self.blocks.blocks[ix].lines.clone();
        let content = |line: usize| &self.buffer.line(line)[self.blocks.lines[line].prefix..];
        let language = blocks::language(content(range.start));
        if language.is_empty() {
            return Vec::new();
        }
        let code = range
            .clone()
            .filter(|line| self.blocks.lines[*line].role == Role::Code);
        let hash = *self.code.hashes.entry(ix).or_insert_with(|| {
            let mut hasher = DefaultHasher::new();
            language.hash(&mut hasher);
            code.clone()
                .for_each(|line| content(line).hash(&mut hasher));
            hasher.finish()
        });
        let index = line - range.start - 1;
        if let Some(colors) = self.code.done.get(&hash) {
            return colors.get(index).cloned().unwrap_or_default();
        }
        if self.code.running.insert(hash) {
            let text = code.clone().map(content).collect::<Vec<_>>().join("\n");
            self.code.wanted.push((hash, language.to_owned(), text));
        }
        let Some(previous) = self.code.previous.get(&ix) else {
            return Vec::new();
        };
        let text = content(line);
        // Lines may have been added or removed above this one.
        let from_end = (previous.lines.len() + index).checked_sub(code.count());
        let same = [Some(index), from_end]
            .into_iter()
            .flatten()
            .find(|ix| previous.lines.get(*ix).is_some_and(|old| old == text));
        let at = same.unwrap_or(index);
        match (previous.lines.get(at), previous.colors.get(at)) {
            (Some(old), Some(colors)) => code::adapt(old, colors, text),
            _ => Vec::new(),
        }
    }

    /// Starts everything the last layout was missing.
    pub(super) fn start_background_work(&mut self, cx: &mut Context<Self>) {
        for (hash, language, text) in std::mem::take(&mut self.code.wanted) {
            let work = cx.background_executor().spawn(async move {
                let colors = code::highlight(&language, &text);
                (colors, text)
            });
            cx.spawn(async move |this, cx| {
                let (colors, text) = work.await;
                let _ = this.update(cx, |this, cx| {
                    this.code.running.remove(&hash);
                    let colors = Rc::new(colors);
                    this.code.done.insert(hash, colors.clone());
                    let block = this.code.hashes.iter().find(|(_, known)| **known == hash);
                    if let Some((ix, _)) = block {
                        let lines = text.split('\n').map(str::to_owned).collect();
                        let previous = CodeBlock { lines, colors };
                        this.code.previous.insert(*ix, previous);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        for key in self.media.take_wanted() {
            let media = self.media.clone();
            let work = cx.background_executor().spawn(async move {
                let result = media::load(&key);
                (key, result)
            });
            cx.spawn(async move |this, cx| {
                let (key, result) = work.await;
                media.finish(key, result);
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    // Boxes and places reacting to the mouse.

    pub(super) fn boxes(&self) -> Vec<BlockBox> {
        let mut boxes: Vec<(usize, BlockBox)> = Vec::new();
        if !self.multiline || !self.live {
            return Vec::new();
        }
        let width = self.bounds.size.width - super::RIGHT_MARGIN;
        for visible in &self.visible {
            if visible.layout.height == px(0.) {
                continue;
            }
            let block = self.blocks.lines[visible.line].block;
            let revealed = self.block_revealed(block);
            let mut chain: Vec<_> = self.blocks.chain(block).collect();
            chain.reverse();
            let (mut left, mut right) = (px(0.), px(0.));
            let mut bottom = visible.y + visible.layout.height;
            for ix in chain {
                let block = &self.blocks.blocks[ix];
                let kind = match &block.kind {
                    BlockKind::Quote if !revealed => BoxKind::Quote,
                    BlockKind::Callout(callout) if !revealed => BoxKind::Callout(callout.kind),
                    BlockKind::Code => BoxKind::Code,
                    _ => continue,
                };
                let (side, other) = match kind {
                    BoxKind::Quote => (QUOTE_LEFT, 0),
                    _ => (BOX_SIDE, BOX_SIDE),
                };
                match boxes.iter_mut().find(|(known, _)| *known == ix) {
                    Some((_, known)) => known.bottom = bottom,
                    None => {
                        let above = if block.lines.start < visible.line {
                            px(20.)
                        } else {
                            px(0.)
                        };
                        let empty = if visible.line == 0 { self.top } else { 0 };
                        let above = above - px(empty as f32);
                        let block_box = BlockBox {
                            left,
                            right: width - right,
                            top: visible.y - above,
                            bottom,
                            kind,
                        };
                        boxes.push((ix, block_box));
                    }
                }
                left += px(side as f32);
                right += px(other as f32);
                if block.lines.end == visible.line + 1
                    && matches!(block.kind, BlockKind::Callout(_))
                {
                    bottom -= px(BOX_ABOVE as f32);
                }
            }
        }
        boxes.into_iter().map(|(_, block_box)| block_box).collect()
    }

    fn visible_at(&self, y: Pixels) -> Option<&VisibleLine> {
        self.visible
            .iter()
            .find(|line| line.y <= y && y < line.y + line.layout.height)
    }

    pub(super) fn hit(&self, position: Point<Pixels>) -> Option<Hit> {
        if !self.multiline || !self.bounds.contains(&position) {
            return None;
        }
        let local = position - self.bounds.origin;
        let line = self.visible_at(local.y)?;
        if let Some(Title {
            folded: Some(folded),
            ..
        }) = &line.layout.title
        {
            let block = self.blocks.lines[line.line].block?;
            return Some(Hit::Fold(self.fold_key(block), *folded));
        }
        let (row, _) = line.layout.row_at(local.x, local.y - line.y);
        let fragment = row.fragment_at(local.x)?;
        let text = self.buffer.line(line.line);
        if let Content::Checkbox(_) = fragment.content {
            let bracket = text[fragment.source.clone()].find('[')?;
            let offset = line.start + fragment.source.start + bracket + 1;
            return Some(Hit::Checkbox(offset));
        }
        let (range, target) = line.layout.links.iter().find(|(range, _)| {
            range.start <= fragment.source.start && fragment.source.end <= range.end
        })?;
        let selection = self.view_selection();
        let revealed = !self.live
            || (selection.start <= line.start + range.end
                && line.start + range.start <= selection.end);
        let target = match target {
            Target::Note(range) => LinkTarget::Note(text[range.clone()].to_owned()),
            Target::Url(range) => LinkTarget::Url(text[range.clone()].to_owned()),
        };
        Some(Hit::Link { target, revealed })
    }

    pub fn is_live(&self) -> bool {
        self.live
    }

    pub fn set_live(&mut self, live: bool, cx: &mut Context<Self>) {
        self.live = live;
        self.keep_cursor_in_place();
        cx.notify();
    }

    /// Offset of the first line with this heading, compared like Obsidian does.
    pub fn show_heading(&mut self, heading: &str, cx: &mut Context<Self>) {
        self.update_blocks();
        let plain = |text: &str| -> String {
            let letters = text.chars().filter(|c| c.is_alphanumeric());
            letters.flat_map(char::to_lowercase).collect()
        };
        let wanted = plain(heading.rsplit('#').next().unwrap_or_default());
        let found = (0..self.buffer.line_count()).find(|line| {
            let text = self.buffer.line(*line);
            self.blocks.lines[*line].role == Role::Text
                && markdown::preview::heading_level(text) > 0
                && plain(text) == wanted
        });
        if let Some(line) = found {
            let len = self.buffer.line(line).len();
            self.show_match(line, len..len, cx);
        }
    }
}
