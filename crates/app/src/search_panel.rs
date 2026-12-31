//! Full-text search panel. Results stream in while the search runs.

use std::collections::HashMap;
use std::ops::{ControlFlow, Range};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle, Render,
    ScrollStrategy, SharedString, StyledText, Subscription, Task, UniformListScrollHandle, Window,
    div, prelude::*, px, uniform_list,
};
use notes_core::search::{self, FileMatches, Options, Query};

use crate::editor::{Editor, Fonts};
use crate::keymap::*;
use crate::theme::{self, color};
use crate::ui;

/// Wait for more typing before touching the disk.
const DELAY: Duration = Duration::from_millis(60);
const MAX_LINES: usize = 5000;
/// Long lines are cut around the first match.
const CONTEXT_BEFORE: usize = 12;
const CONTEXT_AFTER: usize = 200;

pub enum SearchEvent {
    Open {
        path: PathBuf,
        line: usize,
        range: Range<usize>,
    },
    /// The panel needs the current text of open notes before it searches.
    Search,
}

enum Row {
    File {
        name: SharedString,
        dir: SharedString,
        count: usize,
    },
    Line {
        path: Arc<PathBuf>,
        line: usize,
        range: Range<usize>,
        text: SharedString,
        highlights: Vec<Range<usize>>,
    },
}

pub struct SearchPanel {
    root: PathBuf,
    input: Entity<Editor>,
    options: Options,
    rows: Vec<Row>,
    files: usize,
    lines: usize,
    selected: Option<usize>,
    error: Option<SharedString>,
    running: bool,
    cancel: Arc<AtomicBool>,
    task: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _subscription: Subscription,
}

impl EventEmitter<SearchEvent> for SearchPanel {}

impl Drop for SearchPanel {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl SearchPanel {
    pub fn set_fonts(&mut self, fonts: Fonts, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_fonts(fonts, cx));
    }

    pub fn new(root: PathBuf, fonts: Fonts, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| Editor::input("Hledat v poznámkách…", fonts, cx));
        let subscription = cx.subscribe(&input, |_, _, _, cx| cx.emit(SearchEvent::Search));
        Self {
            root,
            input,
            options: Options::default(),
            rows: Vec::new(),
            files: 0,
            lines: 0,
            selected: None,
            error: None,
            running: false,
            cancel: Arc::default(),
            task: None,
            scroll: UniformListScrollHandle::new(),
            _subscription: subscription,
        }
    }

    /// Cancels the previous search and starts a new one.
    pub fn search(&mut self, open: HashMap<PathBuf, String>, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::default();
        self.task = None;
        self.error = None;
        let text = self.input.read(cx).text().to_owned();
        if text.is_empty() {
            self.clear();
            self.running = false;
            return cx.notify();
        }
        let query = match Query::new(&text, self.options) {
            Ok(query) => query,
            Err(_) => {
                self.clear();
                self.running = false;
                self.error = Some("Neplatný regulární výraz".into());
                return cx.notify();
            }
        };
        self.running = true;
        let root = self.root.clone();
        let cancel = self.cancel.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DELAY).await;
            let (sender, receiver) = mpsc::unbounded();
            let search = cx.background_executor().spawn(async move {
                search::search(&root, &query, &open, |file| {
                    let stop = cancel.load(Ordering::Relaxed)
                        || file.is_some_and(|file| sender.unbounded_send(file).is_err());
                    if stop {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                });
            });
            // Old results stay visible until the first new ones arrive.
            let mut first = true;
            let mut batches = receiver.ready_chunks(64);
            while let Some(batch) = batches.next().await {
                let result = this.update(cx, |this, cx| {
                    if std::mem::take(&mut first) {
                        this.clear();
                    }
                    for file in batch {
                        this.push(file);
                    }
                    if this.lines >= MAX_LINES {
                        this.cancel.store(true, Ordering::Relaxed);
                    }
                    cx.notify();
                });
                if result.is_err() {
                    return;
                }
            }
            search.await;
            let _ = this.update(cx, |this, cx| {
                if first {
                    this.clear();
                }
                this.running = false;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn clear(&mut self) {
        self.rows.clear();
        self.files = 0;
        self.lines = 0;
        self.selected = None;
    }

    fn push(&mut self, file: FileMatches) {
        let relative = file.path.strip_prefix(&self.root).unwrap_or(&file.path);
        let name = relative.file_name().unwrap_or_default().to_string_lossy();
        let dir = relative.parent().unwrap_or(relative).to_string_lossy();
        self.files += 1;
        self.lines += file.lines.len();
        self.rows.push(Row::File {
            name: name.strip_suffix(".md").unwrap_or(&name).to_owned().into(),
            dir: dir.into_owned().into(),
            count: file.lines.len(),
        });
        let path = Arc::new(file.path);
        for line in file.lines {
            let first = line.ranges[0].clone();
            let (text, highlights) = excerpt(&line.text, &line.ranges);
            self.rows.push(Row::Line {
                path: path.clone(),
                line: line.line,
                range: first,
                text: text.into(),
                highlights,
            });
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let mut ix = self.selected.map_or(-1, |ix| ix as isize);
        if self.selected.is_none() && delta < 0 {
            return;
        }
        loop {
            ix += delta;
            match usize::try_from(ix).ok().and_then(|ix| self.rows.get(ix)) {
                Some(Row::Line { .. }) => break,
                Some(Row::File { .. }) => {}
                None => return,
            }
        }
        self.selected = Some(ix as usize);
        self.scroll
            .scroll_to_item(ix as usize, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(Row::Line {
            path, line, range, ..
        }) = self.rows.get(ix)
        {
            cx.emit(SearchEvent::Open {
                path: path.to_path_buf(),
                line: *line,
                range: range.clone(),
            });
            self.selected = Some(ix);
            cx.notify();
        }
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<impl IntoElement + use<>> {
        range
            .filter_map(|ix| Some((ix, self.rows.get(ix)?)))
            .map(|(ix, row)| {
                let base = div()
                    .id(ix)
                    .w_full()
                    .h(px(24.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2();
                match row {
                    Row::File { name, dir, count } => base
                        .child(
                            div()
                                .flex_none()
                                .max_w_full()
                                .truncate()
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(color(theme::MUTED))
                                .child(dir.clone()),
                        )
                        .child(
                            div()
                                .text_color(color(theme::MUTED))
                                .child(count.to_string()),
                        ),
                    Row::Line {
                        text, highlights, ..
                    } => {
                        let style = HighlightStyle {
                            color: Some(color(theme::GOLD)),
                            ..Default::default()
                        };
                        let highlights = highlights.iter().map(|range| (range.clone(), style));
                        base.pl_4()
                            .cursor_pointer()
                            .text_color(color(theme::SUBTLE))
                            .when(self.selected == Some(ix), |div| {
                                div.bg(color(theme::HIGHLIGHT))
                            })
                            .hover(|style| style.bg(color(theme::OVERLAY)))
                            .child(
                                div().flex_1().min_w_0().truncate().child(
                                    StyledText::new(text.clone()).with_highlights(highlights),
                                ),
                            )
                            .on_click(
                                cx.listener(move |this, _: &ClickEvent, _, cx| this.open(ix, cx)),
                            )
                    }
                }
            })
            .collect()
    }

    fn toggle(
        &self,
        label: &'static str,
        name: &'static str,
        option: fn(&mut Options) -> &mut bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let on = *option(&mut self.options.clone());
        div()
            .id(name)
            .px_2()
            .rounded_md()
            .cursor_pointer()
            .text_color(color(if on { theme::BASE } else { theme::SUBTLE }))
            .bg(color(if on { theme::ACCENT } else { theme::OVERLAY }))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let value = option(&mut this.options);
                *value = !*value;
                cx.emit(SearchEvent::Search);
            }))
    }

    fn summary(&self) -> SharedString {
        if let Some(error) = &self.error {
            return error.clone();
        }
        let mut text = if self.lines == 0 {
            if self.running {
                "Hledám…".into()
            } else {
                "Nic nenalezeno".into()
            }
        } else {
            format!(
                "{} ({})",
                ui::plural(self.lines, "řádek", "řádky", "řádků"),
                ui::plural(self.files, "soubor", "soubory", "souborů")
            )
        };
        if self.lines >= MAX_LINES {
            text.push_str(", další výsledky vynechány");
        }
        text.into()
    }
}

/// Shortens a line so that its first match is visible in a narrow panel.
fn excerpt(line: &str, ranges: &[Range<usize>]) -> (String, Vec<Range<usize>>) {
    let first = ranges[0].start;
    let floor = |mut at: usize| {
        while !line.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let indent = line.len() - line.trim_start().len();
    let start = if first.saturating_sub(indent) > CONTEXT_BEFORE {
        floor(first - CONTEXT_BEFORE)
    } else {
        indent.min(first)
    };
    let end = floor((ranges[0].end + CONTEXT_AFTER).min(line.len()));
    let prefix = if start > indent { "…" } else { "" };
    let shift = |at: usize| at - start + prefix.len();
    let highlights = ranges
        .iter()
        .filter(|range| range.end <= end)
        .map(|range| shift(range.start)..shift(range.end))
        .collect();
    // The text element does not accept tabs, one space keeps the offsets.
    let text = format!("{prefix}{}", line[start..end].replace('\t', " "));
    (text, highlights)
}

impl Focusable for SearchPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_empty = self.input.read(cx).text().is_empty();
        div()
            .key_context("Menu")
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &MenuUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| {
                if this.selected.is_none() {
                    this.step(1, cx);
                }
                if let Some(ix) = this.selected {
                    this.open(ix, cx)
                }
            }))
            .child(
                div()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(ui::field().child(self.input.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .text_xs()
                            .child(self.toggle("Aa", "case", |o| &mut o.match_case, cx))
                            .child(self.toggle("slovo", "word", |o| &mut o.whole_word, cx))
                            .child(self.toggle("regex", "regex", |o| &mut o.regex, cx))
                            .child(self.toggle(
                                "bez diakritiky",
                                "diacritics",
                                |o| &mut o.ignore_diacritics,
                                cx,
                            )),
                    )
                    .when(!is_empty, |div| {
                        div.child(
                            gpui::div()
                                .text_xs()
                                .text_color(color(if self.error.is_some() {
                                    theme::LOVE
                                } else {
                                    theme::MUTED
                                }))
                                .child(self.summary()),
                        )
                    }),
            )
            .child(
                uniform_list("results", self.rows.len(), cx.processor(Self::render_rows))
                    .track_scroll(&self.scroll)
                    .flex_1(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::slice::from_ref;

    #[test]
    fn excerpt_keeps_the_match_visible() {
        let (text, ranges) = excerpt("  krátký řádek", from_ref(&(10..16)));
        assert_eq!(&text[ranges[0].clone()], &"  krátký řádek"[10..16]);
        let long = format!("{}slon{}", "ž".repeat(500), "š".repeat(500));
        let (text, ranges) = excerpt(&long, from_ref(&(1000..1004)));
        assert_eq!(&text[ranges[0].clone()], "slon");
        assert!(text.starts_with('…') && text.len() < 300);
    }
}
