//! Writing formulas: brackets added in pairs, templates with places to fill
//! in and the menu of commands.

use std::ops::Range;

use gpui::Context;
use markdown::blocks::Role;
use markdown::math;
use notes_core::buffer::{EditKind, Selection};

use super::Editor;
use super::popup::{Action, Item, Popup};
use crate::math_commands::{self, Command, STOP};

/// More would not fit and every item has to be drawn.
const MENU_LIMIT: usize = 24;

/// A place in a template.
#[derive(Debug, Clone)]
struct Stop {
    range: Range<usize>,
    /// Empty `_{}` and `^{}` disappear when the template is left.
    optional: bool,
}

#[derive(Debug, Clone)]
pub struct Template {
    range: Range<usize>,
    stops: Vec<Stop>,
}

/// State of the help; it follows all edits.
#[derive(Default)]
pub struct Input {
    /// From the outermost.
    templates: Vec<Template>,
    /// Closing brackets nobody has written yet; typing them skips them.
    closers: Vec<usize>,
    /// Middle of `$|$` until something is written there.
    draft: Option<usize>,
    /// Selection replaced by the first letter of a command.
    wrapped: Option<String>,
    /// Selected text replaced by a dead key that is not finished yet.
    pub(super) composed: Option<String>,
}

/// Moves a range over an edit. `None` if the edit reaches over its border.
fn shift(range: &Range<usize>, edited: &Range<usize>, inserted: usize) -> Option<Range<usize>> {
    let moved = |offset: usize| offset - edited.len() + inserted;
    if range.start <= edited.start && edited.end <= range.end {
        Some(range.start..moved(range.end))
    } else if edited.end <= range.start {
        Some(moved(range.start)..moved(range.end))
    } else if edited.start >= range.end {
        Some(range.clone())
    } else {
        None
    }
}

impl Input {
    pub fn edited(&mut self, edited: &Range<usize>, inserted: usize) {
        self.draft = None;
        self.templates.retain_mut(|template| {
            let Some(range) = shift(&template.range, edited, inserted) else {
                return false;
            };
            template.range = range;
            template.stops.iter_mut().all(|stop| {
                shift(&stop.range, edited, inserted)
                    .map(|range| stop.range = range)
                    .is_some()
            })
        });
        self.closers.retain_mut(|closer| {
            if edited.end <= *closer {
                *closer = *closer - edited.len() + inserted;
                true
            } else {
                *closer < edited.start
            }
        });
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn forget_wrapped(&mut self) {
        self.wrapped = None;
    }

    pub fn is_idle(&self) -> bool {
        self.templates.is_empty() && self.closers.is_empty()
    }
}

fn closing(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '$' => Some('$'),
        _ => None,
    }
}

/// What a typed character puts around selected text. A closing bracket works
/// like the opening one, marks of formatting only outside of formulas.
fn around(c: char, in_formula: bool) -> Option<(char, char)> {
    match c {
        ')' => Some(('(', ')')),
        ']' => Some(('[', ']')),
        '}' => Some(('{', '}')),
        '*' | '_' | '`' | '~' if !in_formula => Some((c, c)),
        _ => closing(c).map(|close| (c, close)),
    }
}

impl Editor {
    /// Text of the formula before the cursor; `None` outside of formulas.
    fn formula_before(&self, offset: usize) -> Option<&str> {
        let line = self.buffer.line_of(offset);
        let info = self.blocks.lines[line];
        let start = self.buffer.line_range(line).start;
        match info.role {
            Role::Text => {
                let known: Vec<_> = (self.input.closers.iter())
                    .filter(|closer| self.text()[**closer..].starts_with('$'))
                    .filter_map(|closer| closer.checked_sub(start))
                    .collect();
                let line = self.buffer.line(line);
                let from = math::formula_at(line, offset - start, &known)?;
                Some(&line[from..offset - start])
            }
            Role::Math => {
                let first = self.blocks.blocks[info.block?].lines.start;
                let first = self.buffer.line_range(first).start;
                let before = &self.text()[first..offset];
                let (_, content) = before.split_once("$$")?;
                (!content.contains("$$")).then_some(content)
            }
            _ => None,
        }
    }

    fn in_formula(&self, offset: usize) -> bool {
        self.formula_before(offset)
            .is_some_and(|before| !math::in_text(before))
    }

    fn in_code(&self, offset: usize) -> bool {
        let line = self.buffer.line_of(offset);
        let start = self.buffer.line_range(line).start;
        match self.blocks.lines[line].role {
            Role::Text => self.text()[start..offset].matches('`').count() % 2 == 1,
            Role::Math => false,
            _ => true,
        }
    }

    /// Line where `$|$` was just added. It must not be taken for the start of
    /// a block, that would recolor the rest of the note.
    pub(super) fn drafted_formula(&self) -> Option<(usize, usize)> {
        let head = self.selection.head;
        let line = self.buffer.line_of(head);
        let is_draft = self.input.draft == Some(head);
        is_draft.then(|| (line, head - 1 - self.buffer.line_range(line).start))
    }

    /// Reacts to a typed character. Returns whether it has been dealt with.
    pub(super) fn typed(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let mut chars = text.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return false;
        };
        self.update_blocks();
        let range = self.selection.range();
        let head = range.end;
        let selected = self.text()[range.clone()].to_owned();
        let in_formula = self.in_formula(range.start);
        if in_formula && !selected.is_empty() && (c == '\\' || c.is_ascii_alphabetic()) {
            self.input.wrapped = Some(selected);
            return false;
        }
        if !self.assist.auto_brackets || self.in_code(range.start) {
            return false;
        }
        let before = self.text()[..range.start].chars().next_back();
        let after = self.text()[head..].chars().next();
        let escaped = before == Some('\\');

        if selected.is_empty() && after == Some(c) && self.input.closers.contains(&head) {
            if c == '$' && self.drafted_formula().is_some() {
                // `$|$` becomes `$$|$$`.
                self.replace(head..head + 1, "$$$", EditKind::Typing, cx);
                self.set_cursor(head + 1);
                self.input.closers.extend([head + 1, head + 2]);
                return true;
            }
            self.input.closers.retain(|closer| *closer != head);
            self.move_to(head + c.len_utf8(), false, cx);
            return true;
        }
        if matches!(c, '_' | '^') && in_formula && !escaped {
            if after == Some('{') && selected.is_empty() {
                return false;
            }
            self.insert_template(range, &format!("{c}{{{STOP}}}"), &selected, cx);
            return true;
        }
        if escaped {
            return false;
        }
        // The text stays selected, so `**` is made by typing `*` twice.
        if let Some((open, close)) = around(c, in_formula).filter(|_| !selected.is_empty()) {
            let mut range = range;
            if closing(open).is_none() {
                // Marks next to a space would not format anything.
                let text = selected.trim_end();
                range.end = range.start + text.len();
                range.start = range.end - text.trim_start().len();
            }
            if range.is_empty() {
                return false;
            }
            let is_backward = self.selection.head < self.selection.anchor;
            let text = format!("{open}{}{close}", &self.text()[range.clone()]);
            self.replace(range.clone(), &text, EditKind::Other, cx);
            let (start, end) = (range.start + 1, range.end + 1);
            let (anchor, head) = if is_backward {
                (end, start)
            } else {
                (start, end)
            };
            self.selection = Selection { anchor, head };
            self.buffer.set_cursor_after_edit(self.selection);
            return true;
        }
        let Some(close) = closing(c) else {
            return false;
        };
        let free = after.is_none_or(|c| c.is_whitespace() || ")]}$,.;:|".contains(c));
        let is_price = c == '$'
            && (self.formula_before(head).is_some()
                || before.is_some_and(|c| c.is_alphanumeric() || c == '$'));
        if !free || is_price {
            return false;
        }
        self.replace(range, &format!("{c}{close}"), EditKind::Typing, cx);
        self.set_cursor(head + 1);
        self.input.closers.push(head + 1);
        self.input.draft = (c == '$').then_some(head + 1);
        true
    }

    fn set_cursor(&mut self, offset: usize) {
        self.selection = Selection::caret(offset);
        self.buffer.set_cursor_after_edit(self.selection);
    }

    /// Replaces `range` with a template as one step of undo. `wrapped` goes to
    /// the first place.
    pub(super) fn insert_template(
        &mut self,
        range: Range<usize>,
        template: &str,
        wrapped: &str,
        cx: &mut Context<Self>,
    ) {
        // Blocks have the environment on several lines.
        let line = self.buffer.line_of(range.start);
        let info = self.blocks.lines[line];
        let mut template = template.to_owned();
        if info.role == Role::Math && template.starts_with("\\begin{") {
            let prefix = &self.buffer.line(line)[..info.prefix];
            let eol = format!("{}{prefix}", self.buffer.eol());
            template = template
                .replacen(STOP, &format!("{eol}{STOP}{eol}"), 1)
                .to_owned();
        }
        // Places without a mark are the remaining empty groups.
        let mut text = String::new();
        let mut stops: Vec<Stop> = Vec::new();
        let start = range.start;
        let mut rest = template.as_str();
        while let Some(c) = rest.chars().next() {
            let is_mark = c == STOP;
            let is_group = !is_mark && (text.ends_with('{') && c == '}');
            if is_mark || is_group {
                let from = start + text.len();
                if stops.is_empty() {
                    text.push_str(wrapped);
                }
                stops.push(Stop {
                    range: from..start + text.len(),
                    optional: text[..from - start].ends_with("_{")
                        || text[..from - start].ends_with("^{"),
                });
            }
            if !is_mark {
                text.push(c);
            }
            rest = &rest[c.len_utf8()..];
            // `{•}` is a single place.
            if is_mark && rest.starts_with('}') {
                text.push('}');
                rest = &rest[1..];
            }
        }
        self.buffer.break_undo();
        self.replace(range, &text, EditKind::Other, cx);
        let cursor = match stops.as_slice() {
            [] => start + text.len(),
            // What was selected is already in its place.
            [_, second, ..] if !wrapped.is_empty() => second.range.start,
            [first] if !wrapped.is_empty() => first.range.end,
            [first, ..] => first.range.start,
        };
        self.set_cursor(cursor);
        if stops.is_empty() {
            return;
        }
        let end = start + text.len();
        for stop in &stops {
            let closer = stop.range.end;
            if self.text()[closer..].starts_with(['}', ']']) {
                self.input.closers.push(closer);
            }
        }
        self.input.templates.push(Template {
            range: start..end,
            stops,
        });
    }

    /// Tab in a template. Returns whether there was one.
    pub(super) fn next_stop(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        self.leave_templates();
        let head = self.selection.head;
        let Some(template) = self.input.templates.last() else {
            return false;
        };
        let current = (template.stops.iter())
            .rposition(|stop| stop.range.start <= head && head <= stop.range.end)
            .or(template
                .stops
                .iter()
                .rposition(|stop| stop.range.end < head));
        let target = match (current, back) {
            (Some(ix), false) => template.stops.get(ix + 1),
            (Some(ix), true) => Some(&template.stops[ix.saturating_sub(1)]),
            (None, _) => template.stops.first(),
        };
        let offset = match target {
            Some(stop) => stop.range.end,
            None => self.finish_template(self.input.templates.len() - 1),
        };
        self.move_to(offset, false, cx);
        true
    }

    /// Removes the template and its empty optional parts. Returns its end.
    fn finish_template(&mut self, ix: usize) -> usize {
        let template = self.input.templates.remove(ix);
        let mut end = template.range.end;
        let mut selection = self.selection;
        for stop in template.stops.iter().rev() {
            if !stop.optional || !stop.range.is_empty() {
                continue;
            }
            // `_{` before and `}` after the place.
            let range = stop.range.start - 2..stop.range.end + 1;
            let text = self.text().get(range.clone());
            if !matches!(text, Some("_{}" | "^{}")) {
                continue;
            }
            for offset in [&mut selection.anchor, &mut selection.head] {
                if *offset >= range.end {
                    *offset -= range.len();
                } else {
                    *offset = (*offset).min(range.start);
                }
            }
            end -= range.len();
            self.buffer
                .edit(range.clone(), "", EditKind::Other, self.selection);
            self.input.edited(&range, 0);
            self.cleaned = true;
        }
        self.selection = selection;
        end
    }

    /// Finishes templates the cursor is no longer in.
    pub(super) fn leave_templates(&mut self) {
        while let Some(ix) = self.input.templates.iter().rposition(|template| {
            let head = self.selection.head;
            head < template.range.start || template.range.end < head
        }) {
            self.finish_template(ix);
        }
    }

    /// Backspace between an empty pair removes both sides.
    pub(super) fn delete_pair(&mut self, cx: &mut Context<Self>) -> bool {
        let head = self.selection.head;
        if !self.selection.is_empty() || !self.assist.auto_brackets {
            return false;
        }
        let (before, after) = self.text().split_at(head);
        let Some(open) = before.chars().next_back() else {
            return false;
        };
        if closing(open).is_none_or(|close| !after.starts_with(close)) {
            return false;
        }
        let mut range = head - 1..head + 1;
        if open == '$' {
            // `$$|$$`
            if before.ends_with("$$") && after.starts_with("$$") {
                range = head - 2..head + 2;
            }
        } else if before.ends_with(&format!("\\{open}")) {
            return false;
        } else if before.ends_with("_{") || before.ends_with("^{") {
            range.start -= 1;
        }
        self.replace(range, "", EditKind::Deleting, cx);
        true
    }

    /// Enter in `$$|$$` makes a block with an empty line inside.
    pub(super) fn split_display(&mut self, cx: &mut Context<Self>) -> bool {
        let head = self.selection.head;
        let (before, after) = self.text().split_at(head);
        if !self.selection.is_empty() || !before.ends_with("$$") || !after.starts_with("$$") {
            return false;
        }
        self.update_blocks();
        let line = self.buffer.line_of(head);
        let prefix = &self.buffer.line(line)[..self.blocks.lines[line].prefix];
        let part = format!("{}{prefix}", self.buffer.eol());
        self.replace(head..head, &format!("{part}{part}"), EditKind::Other, cx);
        self.set_cursor(head + part.len());
        true
    }

    // The menu.

    pub(super) fn math_popup(&mut self) -> Option<Popup> {
        if !self.assist.menu {
            return None;
        }
        let head = self.selection.head;
        let formula = self.formula_before(head).filter(|f| !math::in_text(f))?;
        let letters = formula
            .bytes()
            .rev()
            .take_while(u8::is_ascii_alphabetic)
            .count();
        let (before, word) = formula.split_at(formula.len() - letters);
        let slashes = before.len() - before.trim_end_matches('\\').len();
        let has_slash = slashes % 2 == 1;
        if !has_slash && letters < 2 {
            return None;
        }
        let environment = before.ends_with("\\begin{");
        if before.ends_with("\\end{") {
            return None;
        }
        let word = word.to_owned();
        let own = self.assist.snippets.iter().map(|(name, template)| Command {
            name: name.clone(),
            template: template.clone(),
            sample: template.replace(STOP, "x"),
        });
        let own: Vec<_> = own.collect();
        let commands = own.iter().chain(math_commands::COMMANDS.iter());
        let commands = commands.filter(|c| !environment || c.template.starts_with("\\begin{"));
        let used = self.media.math_usage();
        let found = math_commands::find(&word, commands, &used, MENU_LIMIT);
        let items = found
            .into_iter()
            .map(|command| Item {
                icon: None,
                label: command.name.clone().into(),
                detail: if command.template.contains('[') && !command.name.starts_with("left") {
                    "s odmocnitelem nebo volbou".into()
                } else {
                    "".into()
                },
                formula: Some(command.sample.clone()),
                action: Action::Template {
                    name: command.name.clone(),
                    template: command.template.clone(),
                },
            })
            .collect();
        let extra = if environment {
            "\\begin{".len()
        } else {
            usize::from(has_slash)
        };
        Popup::new(items, head - letters - extra..head)
    }

    pub(super) fn confirm_command(
        &mut self,
        mut range: Range<usize>,
        name: &str,
        template: &str,
        cx: &mut Context<Self>,
    ) {
        self.media.count_math(name);
        // The brace after `\begin{` is already there.
        if self.text()[range.clone()].starts_with("\\begin{")
            && self.text()[range.end..].starts_with('}')
        {
            range.end += 1;
        }
        let wrapped = self.input.wrapped.take().unwrap_or_default();
        let mut template = template.to_owned();
        // `\alpha` must not grow together with the next letter.
        let next = self.text()[range.end..].chars().next();
        if !template.contains(STOP) && next.is_some_and(|c| c.is_ascii_alphabetic()) {
            template.push(' ');
        }
        self.insert_template(range, &template, &wrapped, cx);
    }
}
