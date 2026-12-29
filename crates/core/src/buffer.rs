//! Raw text with a line index and undo history. The text is always exactly
//! what would be written to disk, including the original line endings.

use std::ops::Range;
use std::time::{Duration, Instant};

/// Pause after which typing starts a new undo step.
const UNDO_PAUSE: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }

    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    /// Consecutive typing is undone as one step.
    Typing,
    /// Consecutive deleting is undone as one step.
    Deleting,
    /// Always a separate step.
    Other,
}

#[derive(Debug, Clone)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
}

#[derive(Debug, Clone)]
struct Step {
    edits: Vec<Edit>,
    kind: EditKind,
    before: Selection,
    after: Selection,
}

#[derive(Debug, Clone)]
pub struct Buffer {
    text: String,
    line_starts: Vec<usize>,
    eol: &'static str,
    undo: Vec<Step>,
    redo: Vec<Step>,
    last_edit: Option<Instant>,
    revision: u64,
}

impl Buffer {
    pub fn new(text: String) -> Self {
        let eol = match text.find('\n') {
            Some(ix) if text[..ix].ends_with('\r') => "\r\n",
            _ => "\n",
        };
        Self {
            line_starts: line_starts(&text),
            text,
            eol,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            revision: 0,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Changes with every modification, including undo and redo.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn eol(&self) -> &'static str {
        self.eol
    }

    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// Range of a line without its line ending.
    pub fn line_range(&self, line: usize) -> Range<usize> {
        let start = self.line_starts[line];
        let Some(next) = self.line_starts.get(line + 1) else {
            return start..self.text.len();
        };
        let end = next - 1;
        let crlf = end > start && self.text.as_bytes()[end - 1] == b'\r';
        start..end - usize::from(crlf)
    }

    pub fn line(&self, line: usize) -> &str {
        &self.text[self.line_range(line)]
    }

    pub fn line_of(&self, offset: usize) -> usize {
        self.line_starts.partition_point(|start| *start <= offset) - 1
    }

    /// Replaces `range`. Line endings in `new` are converted to those of the file.
    /// Returns the offset after the inserted text.
    pub fn edit(
        &mut self,
        range: Range<usize>,
        new: &str,
        kind: EditKind,
        before: Selection,
    ) -> usize {
        let new = normalize_eol(new, self.eol);
        let end = range.start + new.len();
        if self.text[range.clone()] == *new {
            return end;
        }
        let edit = Edit {
            at: range.start,
            removed: self.text[range].to_owned(),
            inserted: new,
        };
        self.splice(edit.at, edit.removed.len(), &edit.inserted);
        self.redo.clear();

        let now = Instant::now();
        let recent = self
            .last_edit
            .is_some_and(|last| now.duration_since(last) < UNDO_PAUSE);
        self.last_edit = Some(now);
        let after = Selection::caret(end);
        match self.undo.last_mut() {
            Some(step) if recent && step.kind == kind && continues(step, &edit) => {
                step.edits.push(edit);
                step.after = after;
            }
            _ => self.undo.push(Step {
                edits: vec![edit],
                kind,
                before,
                after,
            }),
        }
        end
    }

    /// Replaces the whole text as one undoable step, touching only the part
    /// that differs. Returns the changed range and its new length.
    pub fn replace_all(&mut self, new: &str, before: Selection) -> (Range<usize>, usize) {
        let old = &self.text;
        let mut start = old
            .bytes()
            .zip(new.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
            start -= 1;
        }
        let limit = old.len().min(new.len()) - start;
        let mut tail = old
            .bytes()
            .rev()
            .zip(new.bytes().rev())
            .take(limit)
            .take_while(|(a, b)| a == b)
            .count();
        while !old.is_char_boundary(old.len() - tail) || !new.is_char_boundary(new.len() - tail) {
            tail -= 1;
        }
        let range = start..old.len() - tail;
        let edit = Edit {
            at: start,
            removed: old[range.clone()].to_owned(),
            inserted: new[start..new.len() - tail].to_owned(),
        };
        let inserted = edit.inserted.len();
        if edit.removed != edit.inserted {
            self.splice(start, range.len(), &edit.inserted);
            self.redo.clear();
            self.last_edit = None;
            self.undo.push(Step {
                edits: vec![edit],
                kind: EditKind::Other,
                before,
                after: Selection::caret(start + inserted),
            });
        }
        (range, inserted)
    }

    /// Where the cursor belongs after the last edit, for redo.
    pub fn set_cursor_after_edit(&mut self, selection: Selection) {
        if let Some(step) = self.undo.last_mut() {
            step.after = selection;
        }
    }

    /// The next edit starts a new undo step (after moving the cursor etc.).
    pub fn break_undo(&mut self) {
        self.last_edit = None;
    }

    pub fn undo(&mut self) -> Option<Selection> {
        let step = self.undo.pop()?;
        for edit in step.edits.iter().rev() {
            self.splice(edit.at, edit.inserted.len(), &edit.removed);
        }
        self.last_edit = None;
        let selection = step.before;
        self.redo.push(step);
        Some(selection)
    }

    pub fn redo(&mut self) -> Option<Selection> {
        let step = self.redo.pop()?;
        for edit in &step.edits {
            self.splice(edit.at, edit.removed.len(), &edit.inserted);
        }
        self.last_edit = None;
        let selection = step.after;
        self.undo.push(step);
        Some(selection)
    }

    fn splice(&mut self, at: usize, removed: usize, inserted: &str) {
        self.text.replace_range(at..at + removed, inserted);
        self.revision += 1;
        // Line starts in (at, at + removed] belonged to removed newlines.
        let first = self.line_starts.partition_point(|start| *start <= at);
        let last = self
            .line_starts
            .partition_point(|start| *start <= at + removed);
        for start in &mut self.line_starts[last..] {
            *start = *start - removed + inserted.len();
        }
        let new = inserted.match_indices('\n').map(|(ix, _)| at + ix + 1);
        self.line_starts.splice(first..last, new);
    }
}

fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(ix, _)| ix + 1))
        .collect()
}

fn normalize_eol(text: &str, eol: &str) -> String {
    if !text.contains(['\n', '\r']) {
        return text.to_owned();
    }
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', eol)
}

fn continues(step: &Step, edit: &Edit) -> bool {
    let Some(last) = step.edits.last() else {
        return false;
    };
    match step.kind {
        EditKind::Typing => {
            // A new word after a space starts a new step.
            let new_word = last.inserted.ends_with(char::is_whitespace)
                && !edit.inserted.starts_with(char::is_whitespace);
            edit.removed.is_empty() && edit.at == last.at + last.inserted.len() && !new_word
        }
        EditKind::Deleting => {
            edit.inserted.is_empty()
                && (edit.at + edit.removed.len() == last.at || edit.at == last.at)
        }
        EditKind::Other => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn type_text(buffer: &mut Buffer, mut at: usize, text: &str) {
        for c in text.chars() {
            let before = Selection::caret(at);
            at = buffer.edit(at..at, &c.to_string(), EditKind::Typing, before);
        }
    }

    #[test]
    fn typing_is_undone_by_words() {
        let mut buffer = Buffer::new(String::new());
        type_text(&mut buffer, 0, "dobrý den");
        assert_eq!(buffer.undo(), Some(Selection::caret("dobrý ".len())));
        assert_eq!(buffer.text(), "dobrý ");
        buffer.undo();
        assert_eq!(buffer.text(), "");
        assert_eq!(buffer.undo(), None);
        buffer.redo();
        assert_eq!(buffer.redo(), Some(Selection::caret("dobrý den".len())));
        assert_eq!(buffer.text(), "dobrý den");
    }

    #[test]
    fn crlf_files_keep_their_line_endings() {
        let mut buffer = Buffer::new("a\r\nb".into());
        assert_eq!(buffer.line(0), "a");
        buffer.edit(1..1, "\nx\n", EditKind::Other, Selection::default());
        assert_eq!(buffer.text(), "a\r\nx\r\n\r\nb");
    }

    #[test]
    fn replace_all_changes_only_the_difference() {
        let mut buffer = Buffer::new("aé konec".into());
        // é and è share their first byte.
        let (range, inserted) = buffer.replace_all("aè konec", Selection::default());
        assert_eq!((range, inserted), (1..3, 2));
        assert_eq!(buffer.text(), "aè konec");
        buffer.undo();
        assert_eq!(buffer.text(), "aé konec");
    }

    fn boundary(text: &str, at: usize) -> usize {
        let mut at = at % (text.len() + 1);
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    proptest! {
        #[test]
        fn undo_restores_the_original(
            text in "[a-cčř😀 \n]{0,30}|([a-c]{0,3}\r\n){0,5}",
            edits in prop::collection::vec(
                (any::<usize>(), any::<usize>(), "[xž\n]{0,4}", 0..3u8, any::<bool>()), 0..20),
        ) {
            let mut buffer = Buffer::new(text.clone());
            for (a, b, new, kind, pause) in edits {
                let (a, b) = (boundary(buffer.text(), a), boundary(buffer.text(), b));
                let kind = [EditKind::Typing, EditKind::Deleting, EditKind::Other][kind as usize];
                if pause {
                    buffer.break_undo();
                }
                buffer.edit(a.min(b)..a.max(b), &new, kind, Selection::caret(a));
                prop_assert_eq!(&buffer.line_starts, &line_starts(buffer.text()));
            }
            let last = buffer.text().to_owned();
            while buffer.undo().is_some() {}
            prop_assert_eq!(buffer.text(), &text);
            prop_assert_eq!(&buffer.line_starts, &line_starts(&text));
            while buffer.redo().is_some() {}
            prop_assert_eq!(buffer.text(), &last);
        }

        #[test]
        fn replace_all_is_exact(a in "[aéè\n]{0,12}", b in "[aéè\n]{0,12}") {
            let mut buffer = Buffer::new(a.clone());
            buffer.replace_all(&b, Selection::default());
            prop_assert_eq!(buffer.text(), &b);
            buffer.undo();
            prop_assert_eq!(buffer.text(), &a);
        }
    }
}
