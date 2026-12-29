//! Suggestions shown at the cursor. Nothing changes until one is confirmed.

use std::ops::Range;

use gpui::{Context, ScrollHandle, SharedString};
use markdown::blocks::{CalloutKind, Role};
use notes_core::buffer::{EditKind, Selection};
use notes_core::fuzzy;

use super::Editor;
use crate::theme;

const LIMIT: usize = 50;

pub struct Item {
    pub icon: Option<(&'static str, u32)>,
    pub label: SharedString,
    pub detail: SharedString,
    /// Drawn instead of an icon.
    pub formula: Option<String>,
    pub action: Action,
}

/// What happens to `Popup::range`.
pub enum Action {
    Insert(String),
    Template { name: String, template: String },
}

pub struct Popup {
    pub items: Vec<Item>,
    pub selected: usize,
    /// What the user has written so far.
    pub range: Range<usize>,
    pub scroll: ScrollHandle,
}

impl Popup {
    pub(super) fn new(items: Vec<Item>, range: Range<usize>) -> Option<Self> {
        (!items.is_empty()).then(|| Self {
            items,
            selected: 0,
            range,
            scroll: ScrollHandle::new(),
        })
    }
}

impl Editor {
    /// Called after every change of the text by typing.
    pub(super) fn update_popup(&mut self) {
        self.popup = None;
        if !self.multiline || !self.selection.is_empty() || self.marked.is_some() {
            return;
        }
        self.update_blocks();
        self.popup = self.math_popup();
        if self.popup.is_some() {
            return;
        }
        let head = self.selection.head;
        let line = self.buffer.line_of(head);
        let start = self.buffer.line_range(line).start;
        let info = self.blocks.lines[line];
        if info.role != Role::Text {
            return;
        }
        let before = &self.text()[start..head];
        self.popup = self
            .callout_popup(before, info.prefix, head)
            .or_else(|| self.link_popup(before, head));
    }

    fn callout_popup(&self, before: &str, prefix: usize, head: usize) -> Option<Popup> {
        if prefix == 0 {
            return None;
        }
        let name = before.get(prefix..)?.strip_prefix("[!")?;
        if name.contains([']', ' ']) {
            return None;
        }
        let query = name.to_lowercase();
        let items = CalloutKind::ALL
            .into_iter()
            .flat_map(|kind| kind.names().iter().map(move |name| (kind, *name)))
            .filter(|(kind, name)| {
                // Without a query only the main names are offered.
                name.starts_with(&query) && (!query.is_empty() || *name == kind.names()[0])
            })
            .map(|(kind, name)| {
                let (color, icon) = theme::callout(kind);
                Item {
                    icon: Some((icon, color)),
                    label: name.into(),
                    detail: if name == kind.names()[0] {
                        "".into()
                    } else {
                        kind.names()[0].into()
                    },
                    formula: None,
                    action: Action::Insert(format!("{name}] ")),
                }
            })
            .collect();
        Popup::new(items, head - name.len()..head)
    }

    fn link_popup(&self, before: &str, head: usize) -> Option<Popup> {
        let open = before.rfind("[[")?;
        let query = &before[open + 2..];
        if query.contains(['[', ']', '|', '#', '`']) {
            return None;
        }
        // Not inside of code.
        if before[..open].matches('`').count() % 2 == 1 {
            return None;
        }
        let targets = self.media.link_targets(before[..open].ends_with('!'));
        let names: Vec<_> = targets.iter().map(|(target, _)| target).collect();
        let items = fuzzy::rank(query, &names, LIMIT)
            .into_iter()
            .map(|ix| {
                let (target, folder) = &targets[ix];
                Item {
                    icon: None,
                    label: target.clone().into(),
                    detail: folder.clone().into(),
                    formula: None,
                    action: Action::Insert(format!("{target}]]")),
                }
            })
            .collect();
        Popup::new(items, head - query.len()..head)
    }

    /// Returns whether there was a popup to move in.
    pub(super) fn move_in_popup(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let Some(popup) = &mut self.popup else {
            return false;
        };
        let count = popup.items.len();
        popup.selected = (popup.selected + if down { 1 } else { count - 1 }) % count;
        popup.scroll.scroll_to_item(popup.selected);
        cx.notify();
        true
    }

    pub(super) fn confirm_popup(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(popup) = self.popup.take() else {
            return false;
        };
        let mut range = popup.range.clone();
        let insert = match &popup.items[popup.selected].action {
            Action::Insert(insert) => insert,
            Action::Template { name, template } => {
                self.confirm_command(range, name, template, cx);
                return true;
            }
        };
        // Brackets that are already there are not repeated.
        let after = &self.text()[range.end..];
        let closing = if insert.ends_with("]]") { "]]" } else { "]" };
        if after.starts_with(closing) {
            range.end += closing.len();
            if closing == "]" && self.text()[range.end..].starts_with(' ') {
                range.end += 1;
            }
        }
        self.buffer.break_undo();
        self.replace(range, insert, EditKind::Other, cx);
        true
    }

    // Formatting.

    /// Bold or italic; without a selection for the word at the cursor.
    pub(super) fn toggle_marker(&mut self, marker: &str, cx: &mut Context<Self>) {
        let len = marker.len();
        let head = self.selection.head;
        let mut range = self.selection.range();
        if range.is_empty() {
            let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
            let after = is_word(self.text()[head..].chars().next());
            let before = is_word(self.text()[..head].chars().next_back());
            // At the end of a word there may already be other markers.
            let word = self.word_at(if after { head } else { self.previous(head) });
            let is_word = after || before;
            if is_word {
                range = word;
            }
        }
        let text = self.text();
        // Exactly this marker: `*` must not match a part of `**`.
        let run_before = |at: usize| text[..at].len() - text[..at].trim_end_matches('*').len();
        let run_after = |at: usize| text[at..].len() - text[at..].trim_start_matches('*').len();
        let has = |run: usize| run == len || run == 3;
        let (anchor, new_head) = (self.selection.anchor, head);
        if has(run_before(range.start)) && has(run_after(range.end)) {
            let inner = text[range.clone()].to_owned();
            self.replace(
                range.start - len..range.end + len,
                &inner,
                EditKind::Other,
                cx,
            );
            self.selection = Selection {
                anchor: anchor - len,
                head: new_head - len,
            };
        } else {
            let new = format!("{marker}{}{marker}", &text[range.clone()]);
            self.replace(range, &new, EditKind::Other, cx);
            self.selection = Selection {
                anchor: anchor + len,
                head: new_head + len,
            };
        }
    }

    pub(super) fn insert_link(&mut self, cx: &mut Context<Self>) {
        let range = self.selection.range();
        let selected = self.text()[range.clone()].to_owned();
        let is_url = selected.starts_with("http://") || selected.starts_with("https://");
        let (new, cursor) = if is_url {
            (format!("[]({selected})"), 1)
        } else {
            let cursor = if selected.is_empty() {
                1
            } else {
                selected.len() + 3
            };
            (format!("[{selected}]()"), cursor)
        };
        self.replace(range.clone(), &new, EditKind::Other, cx);
        self.selection = Selection::caret(range.start + cursor);
    }

    /// Checks or unchecks a task without moving the cursor.
    pub(super) fn toggle_checkbox(&mut self, offset: usize, cx: &mut Context<Self>) {
        let selection = self.selection;
        let new = if self.text()[offset..].starts_with(' ') {
            "x"
        } else {
            " "
        };
        self.buffer.break_undo();
        self.replace(offset..offset + 1, new, EditKind::Other, cx);
        self.selection = selection;
        self.reveal = None;
    }
}
