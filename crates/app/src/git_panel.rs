//! Changes since the last commit, their diff and the message for the commit.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    ListAlignment, ListState, MouseButton, Render, ScrollStrategy, SharedString, Task,
    UniformListScrollHandle, Window, div, list, prelude::*, px, uniform_list,
};
use notes_sync::{Changes, Diff, DiffLine, FileState, State, Status};

use crate::assets::icon;
use crate::editor::{Editor, Fonts};
use crate::keymap::*;
use crate::theme::{self, color};
use crate::ui;
use crate::workspace::{Sidebar, Workspace};

/// Saving a few files at once is a single change for git.
const DELAY: Duration = Duration::from_millis(250);
/// Longer lines, usually data, would take long to lay out.
const MAX_LINE: usize = 2000;

pub enum GitEvent {
    /// Commit everything with this message and push it.
    Commit(String),
    /// A diff should be on the screen.
    Shown,
    Closed,
    Open(PathBuf),
}

enum Row {
    Folder(SharedString),
    File {
        path: PathBuf,
        name: SharedString,
        state: FileState,
    },
}

/// The diff on the place of the note.
struct Shown {
    /// From the root of the repository.
    path: PathBuf,
    /// Nothing until it is read.
    diff: Option<Result<Diff, String>>,
    list: ListState,
}

pub struct GitPanel {
    work_root: PathBuf,
    input: Entity<Editor>,
    code_font: SharedString,
    /// Root of the repository.
    root: PathBuf,
    rows: Vec<Row>,
    /// Nothing until the first look.
    files: Option<usize>,
    error: Option<SharedString>,
    shown: Option<Shown>,
    state: State,
    commits: usize,
    /// Message on its way to a commit.
    sent: Option<String>,
    refreshing: Option<Task<()>>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<GitEvent> for GitPanel {}

impl GitPanel {
    pub fn new(work_root: PathBuf, fonts: Fonts, cx: &mut Context<Self>) -> Self {
        Self {
            work_root,
            code_font: fonts.code.clone(),
            input: cx.new(|cx| Editor::input("Zpráva commitu", fonts, cx)),
            root: PathBuf::new(),
            rows: Vec::new(),
            files: None,
            error: None,
            shown: None,
            state: State::Starting,
            commits: 0,
            sent: None,
            refreshing: None,
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn set_fonts(&mut self, fonts: Fonts, cx: &mut Context<Self>) {
        self.code_font = fonts.code.clone();
        self.input
            .update(cx, |input, cx| input.set_fonts(fonts, cx));
    }

    pub fn has_diff(&self) -> bool {
        self.shown.is_some()
    }

    pub fn close_diff(&mut self, cx: &mut Context<Self>) {
        self.shown = None;
        cx.notify();
    }

    pub fn set_status(&mut self, status: &Status, cx: &mut Context<Self>) {
        self.state = status.state.clone();
        let is_committed = status.commits > self.commits;
        self.commits = status.commits;
        if self.state != State::Running {
            // After a failure the message stays for another attempt.
            let sent = self.sent.take().filter(|_| is_committed);
            if sent.is_some_and(|sent| self.input.read(cx).text() == sent) {
                self.input
                    .update(cx, |input, cx| input.set_input("", 0..0, cx));
            }
        }
        cx.notify();
    }

    /// Reads the changes and the shown diff again.
    pub fn refresh(&mut self, is_urgent: bool, cx: &mut Context<Self>) {
        let work_root = self.work_root.clone();
        let path = self.shown.as_ref().map(|shown| shown.path.clone());
        self.refreshing = Some(cx.spawn(async move |this, cx| {
            if !is_urgent {
                cx.background_executor().timer(DELAY).await;
            }
            let read = cx.background_executor().spawn(async move {
                let changes = notes_sync::changes(&work_root);
                let diff = path.map(|path| (notes_sync::diff(&work_root, &path), path));
                (changes, diff)
            });
            let (changes, diff) = read.await;
            let _ = this.update(cx, |this, cx| {
                this.on_changes(changes, cx);
                if let (Some((diff, path)), Some(shown)) = (diff, &mut this.shown)
                    && shown.path == path
                {
                    shown.set_diff(diff);
                }
                cx.notify();
            });
        }));
    }

    fn on_changes(&mut self, changes: Result<Changes, String>, cx: &mut Context<Self>) {
        let changes = match changes {
            Ok(changes) => changes,
            Err(error) => return self.error = Some(error.into()),
        };
        self.error = None;
        self.files = Some(changes.files.len());
        self.rows = rows(&changes, &self.work_root);
        self.root = changes.root;
        let is_gone = |shown: &Shown| changes.files.iter().all(|file| file.path != shown.path);
        if self.shown.as_ref().is_some_and(is_gone) {
            // It has just been committed or returned back.
            self.shown = None;
            cx.emit(GitEvent::Closed);
        }
    }

    /// A second click on the same file closes its diff.
    fn click(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(Row::File { path, .. }) = self.rows.get(ix) else {
            return;
        };
        if self.shown.as_ref().is_some_and(|shown| shown.path == *path) {
            self.shown = None;
            cx.emit(GitEvent::Closed);
            return cx.notify();
        }
        self.select(ix, cx);
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(Row::File { path, .. }) = self.rows.get(ix) {
            self.shown = Some(Shown {
                path: path.clone(),
                diff: None,
                list: ListState::new(0, ListAlignment::Top, px(400.)),
            });
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            self.refresh(true, cx);
            cx.emit(GitEvent::Shown);
            cx.notify();
        }
    }

    fn selected(&self) -> Option<usize> {
        let shown = self.shown.as_ref()?;
        self.rows
            .iter()
            .position(|row| matches!(row, Row::File { path, .. } if *path == shown.path))
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let is_file = |ix: &usize| matches!(self.rows[*ix], Row::File { .. });
        let len = self.rows.len();
        let next = match (self.selected(), forward) {
            (Some(ix), true) => (ix + 1..len).find(is_file),
            (Some(ix), false) => (0..ix).rev().find(is_file),
            (None, _) => (0..len).find(is_file),
        };
        if let Some(ix) = next {
            self.select(ix, cx);
        }
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, State::Running | State::Off | State::Starting) {
            return;
        }
        let message = self.input.read(cx).text().to_owned();
        self.sent = Some(message.clone());
        cx.emit(GitEvent::Commit(message));
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let selected = self.selected();
        let rows = range.filter_map(|ix| Some((ix, self.rows.get(ix)?)));
        rows.map(|(ix, row)| {
            let base = div()
                .id(ix)
                .w_full()
                .h(px(26.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .rounded_md();
            match row {
                Row::Folder(name) => base
                    .text_color(color(theme::MUTED))
                    .child(icon("folder", 14., color(theme::MUTED)))
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .into_any_element(),
                Row::File { name, state, .. } => {
                    let (letter, tint) = letter(*state);
                    base.pl(px(30.))
                        .cursor_pointer()
                        .map(|row| {
                            if selected == Some(ix) {
                                row.bg(color(theme::HIGHLIGHT))
                            } else {
                                row.hover(|style| style.bg(color(theme::OVERLAY)))
                            }
                        })
                        // The cursor stays in the message.
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                        .child(div().flex_none().text_color(color(tint)).child(letter))
                        .on_click(
                            cx.listener(move |this, _: &ClickEvent, _, cx| this.click(ix, cx)),
                        )
                        .into_any_element()
                }
            }
        })
        .collect()
    }

    /// The part on the place of the note.
    pub fn render_diff(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = self.shown.as_ref()?;
        let full = self.root.join(&shown.path);
        let name = full.strip_prefix(&self.work_root).unwrap_or(&shown.path);
        let is_deleted = self.selected().is_some_and(|ix| {
            matches!(
                self.rows[ix],
                Row::File {
                    state: FileState::Deleted,
                    ..
                }
            )
        });
        let note = |text: &str| {
            div()
                .p_4()
                .text_color(color(theme::MUTED))
                .child(text.to_owned())
                .into_any_element()
        };
        let mut counts = None;
        let content = match &shown.diff {
            None => note(""),
            Some(Err(error)) => note(&format!("Změny nejde načíst: {error}")),
            Some(Ok(Diff::Binary)) => note("Binární soubor, změny nejde ukázat."),
            Some(Ok(Diff::TooLarge)) => note("Soubor je na porovnání moc velký."),
            Some(Ok(Diff::Text { lines, .. })) if lines.is_empty() => {
                note("Obsah řádků se nezměnil.")
            }
            Some(Ok(Diff::Text { lines, .. })) => {
                let count = |is: fn(&DiffLine) -> bool| lines.iter().filter(|l| is(l)).count();
                counts = Some((
                    count(|line| matches!(line, DiffLine::Added(..))),
                    count(|line| matches!(line, DiffLine::Removed(..))),
                ));
                list(shown.list.clone(), cx.processor(Self::render_line))
                    .size_full()
                    .into_any_element()
            }
        };
        let header = div()
            .flex_none()
            .h(px(40.))
            .pl_4()
            .pr_2()
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(color(theme::OVERLAY))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::BOLD)
                    .child(name.to_string_lossy().into_owned()),
            )
            .children(counts.map(|(added, removed)| {
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .text_color(color(theme::GREEN))
                            .child(format!("+{added}")),
                    )
                    .child(
                        div()
                            .text_color(color(theme::LOVE))
                            .child(format!("−{removed}")),
                    )
            }))
            .child(div().flex_1())
            .when(!is_deleted, |header| {
                header.child(
                    ui::icon_button("pencil", "Otevřít soubor", theme::SUBTLE)
                        .cursor_pointer()
                        .hover(|style| style.bg(color(theme::OVERLAY)))
                        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                            cx.emit(GitEvent::Open(full.clone()))
                        })),
                )
            })
            .child(
                ui::icon_button("x", "Zavřít změny", theme::SUBTLE)
                    .cursor_pointer()
                    .hover(|style| style.bg(color(theme::OVERLAY)))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.close_diff(cx);
                        cx.emit(GitEvent::Closed);
                    })),
            );
        Some(
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(header)
                .child(div().flex_1().min_h_0().child(content))
                .into_any_element(),
        )
    }

    fn render_line(&mut self, ix: usize, _: &mut Window, _: &mut Context<Self>) -> AnyElement {
        let Some(Shown {
            diff: Some(Ok(Diff::Text { lines, is_cut })),
            ..
        }) = &self.shown
        else {
            return div().into_any_element();
        };
        let plain = |text| {
            div()
                .w_full()
                .px_4()
                .text_color(color(theme::MUTED))
                .child(text)
        };
        let (number, sign, text, tint) = match lines.get(ix) {
            Some(DiffLine::Same(number, text)) => (number, "", text, None),
            Some(DiffLine::Added(number, text)) => (number, "+", text, Some(theme::GREEN)),
            Some(DiffLine::Removed(number, text)) => (number, "−", text, Some(theme::LOVE)),
            Some(DiffLine::Gap) => return plain("⋯").into_any_element(),
            None if *is_cut => return plain("Další řádky vynechány.").into_any_element(),
            None => return div().into_any_element(),
        };
        let fixed = |width: f32, text: String| div().flex_none().w(px(width)).child(text);
        div()
            .w_full()
            .flex()
            .py(px(1.))
            .font_family(self.code_font.clone())
            .when_some(tint, |line, tint| line.bg(color(tint).opacity(0.13)))
            .child(
                fixed(52., number.to_string())
                    .pr_2()
                    .text_right()
                    .text_color(color(theme::MUTED)),
            )
            .child(fixed(16., sign.to_owned()).text_color(color(tint.unwrap_or(theme::MUTED))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pr_4()
                    .text_color(color(tint.map_or(theme::SUBTLE, |_| theme::TEXT)))
                    .child(shortened(text)),
            )
            .into_any_element()
    }
}

impl Shown {
    fn set_diff(&mut self, diff: Result<Diff, String>) {
        if self.diff.as_ref() == Some(&diff) {
            return;
        }
        let count = match &diff {
            Ok(Diff::Text { lines, is_cut }) => lines.len() + usize::from(*is_cut),
            _ => 0,
        };
        // Stays where it was when the note is being changed.
        let top = self.list.logical_scroll_top();
        self.list.reset(count);
        if top.item_ix > 0 && top.item_ix < count {
            self.list.scroll_to(top);
        }
        self.diff = Some(diff);
    }
}

fn letter(state: FileState) -> (&'static str, u32) {
    match state {
        FileState::Added => ("A", theme::GREEN),
        FileState::Modified => ("M", theme::GOLD),
        FileState::Deleted => ("D", theme::LOVE),
    }
}

/// Text elements do not accept tabs.
fn shortened(line: &str) -> String {
    let end = line
        .char_indices()
        .nth(MAX_LINE)
        .map_or(line.len(), |(ix, _)| ix);
    let mut text = line[..end].replace('\t', "    ");
    if end < line.len() {
        text.push('…');
    }
    text
}

/// Files below their folders, those outside of any folder first.
fn rows(changes: &Changes, work_root: &Path) -> Vec<Row> {
    let mut files: Vec<_> = (changes.files.iter())
        .map(|file| {
            let full = changes.root.join(&file.path);
            let shown = full.strip_prefix(work_root).unwrap_or(&file.path);
            let dir = shown.parent().unwrap_or(Path::new("")).to_path_buf();
            let name = shown.file_name().unwrap_or_default().to_string_lossy();
            let name = name.strip_suffix(".md").unwrap_or(&name).to_owned();
            (dir, name, file)
        })
        .collect();
    files.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    let mut rows = Vec::new();
    let mut last = PathBuf::new();
    for (dir, name, file) in files {
        if dir != last {
            rows.push(Row::Folder(dir.to_string_lossy().into_owned().into()));
            last = dir;
        }
        rows.push(Row::File {
            path: file.path.clone(),
            name: name.into(),
            state: file.state,
        });
    }
    rows
}

impl Focusable for GitPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for GitPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let files = self.files.unwrap_or_default();
        let is_running = self.state == State::Running;
        let label = match (&self.state, files) {
            (State::Running, _) => "Pracuji…",
            (State::LocalOnly, _) => "Commit",
            (_, 0) => "Synchronizovat",
            _ => "Commit a push",
        };
        let error = match &self.state {
            State::Error(error) => Some(error.clone().into()),
            _ => self.error.clone(),
        };
        let summary = match self.files {
            None => String::new(),
            Some(0) => "Žádné změny".into(),
            Some(files) => ui::plural(
                files,
                "změněný soubor",
                "změněné soubory",
                "změněných souborů",
            ),
        };
        div()
            .key_context("Menu")
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &MenuUp, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| this.commit(cx)))
            .child(
                div()
                    .flex_none()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(ui::field().child(self.input.clone()))
                    .child(
                        ui::primary_button("commit", label)
                            .text_center()
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .when(is_running, |button| button.opacity(0.5))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.commit(cx))),
                    )
                    .children(error.map(|error: SharedString| {
                        div()
                            .id("git-error")
                            .max_h(px(120.))
                            .overflow_y_scroll()
                            .text_xs()
                            .text_color(color(theme::LOVE))
                            .child(error)
                    }))
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(theme::MUTED))
                            .child(summary),
                    ),
            )
            .child(
                uniform_list("changes", self.rows.len(), cx.processor(Self::render_rows))
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .mx_2(),
            )
    }
}

impl Workspace {
    pub(crate) fn on_git_event(
        &mut self,
        _: &Entity<GitPanel>,
        event: &GitEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GitEvent::Commit(message) => self.sync_now(message, cx),
            GitEvent::Open(path) => self.open(path.clone(), window, cx),
            GitEvent::Shown => {
                self.hide_planner(cx);
                if self.narrow {
                    self.sidebar_visible = false;
                    self.focus_editor(window, cx);
                }
            }
            GitEvent::Closed => {
                if !self.git_visible() {
                    self.focus_editor(window, cx);
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn git_visible(&self) -> bool {
        self.sidebar_visible && self.sidebar == Sidebar::Git
    }

    /// Something on the disk or in the repository may have changed.
    pub(crate) fn refresh_git(&self, cx: &mut Context<Self>) {
        if self.git_visible() || self.git.read(cx).has_diff() {
            self.git.update(cx, |git, cx| git.refresh(false, cx));
        }
    }

    pub(crate) fn has_repository(&self) -> bool {
        let state = self.sync_status.as_ref().map(|status| &status.state);
        state.is_some_and(|state| !matches!(state, State::Off | State::Starting))
    }

    /// By hand there is a chance to write the message first.
    pub(crate) fn request_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auto_sync || !self.has_repository() {
            return self.sync_now("", cx);
        }
        self.modal = None;
        self.show_sidebar(Sidebar::Git, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notes_sync::FileChange;

    #[test]
    fn files_are_below_their_folders() {
        let files = ["v/b/c/x.md", "v/b/y.png", "v/z.md", "v/b/a.md"];
        let changes = Changes {
            root: "/r".into(),
            files: files
                .map(|path| FileChange {
                    path: path.into(),
                    state: FileState::Added,
                })
                .into(),
        };
        let rows = rows(&changes, Path::new("/r/v"));
        let names: Vec<_> = rows
            .iter()
            .map(|row| match row {
                Row::Folder(name) => format!("{name}/"),
                Row::File { name, .. } => name.to_string(),
            })
            .collect();
        assert_eq!(names, ["z", "b/", "a", "y.png", "b/c/", "x"]);
        assert_eq!(shortened("\ta"), "    a");
        assert_eq!(shortened(&"ž".repeat(3000)).chars().count(), 2001);
    }
}
