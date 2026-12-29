//! File tree panel.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::{
    App, ClickEvent, Context, EventEmitter, FocusHandle, Focusable, FontWeight, MouseButton,
    MouseDownEvent, Pixels, Point, Render, ScrollStrategy, SharedString, UniformListScrollHandle,
    Window, anchored, deferred, div, prelude::*, px, uniform_list,
};
use notes_core::appearance::Appearance;
use notes_core::vault::{FileKind, Node, file_kind};

use crate::assets::{self, icon};
use crate::keymap::*;
use crate::theme::{self, color};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeEvent {
    Open(PathBuf),
    NewNote(PathBuf),
    NewFolder(PathBuf),
    /// Into the folder from the configuration.
    NewDrawing,
    Rename(PathBuf),
    Trash(PathBuf),
    SetColor(PathBuf, Option<&'static str>),
    SetIcon(PathBuf, Option<&'static str>),
    Move {
        from: PathBuf,
        to_dir: PathBuf,
    },
}

/// Space before the first level.
const START: f32 = 12.;
const INDENT: f32 = 16.;

struct TreeRow {
    path: PathBuf,
    name: SharedString,
    depth: usize,
    is_dir: bool,
}

/// Dragged file or folder.
#[derive(Clone)]
struct Dragged {
    path: PathBuf,
    name: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .rounded_md()
            .bg(color(theme::HIGHLIGHT))
            .text_color(color(theme::TEXT))
            .child(self.name.clone())
    }
}

pub struct Tree {
    root: PathBuf,
    nodes: Vec<Node>,
    rows: Vec<TreeRow>,
    appearance: Appearance,
    pub expanded: HashSet<PathBuf>,
    selected: Option<PathBuf>,
    menu: Option<(Point<Pixels>, PathBuf)>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<TreeEvent> for Tree {}

impl Tree {
    pub fn new(root: PathBuf, expanded: HashSet<PathBuf>, cx: &mut Context<Self>) -> Self {
        Self {
            root,
            nodes: Vec::new(),
            rows: Vec::new(),
            appearance: Appearance::default(),
            expanded,
            selected: None,
            menu: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn set_nodes(&mut self, nodes: Vec<Node>, cx: &mut Context<Self>) {
        self.nodes = nodes;
        self.refresh(cx);
    }

    pub fn set_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        self.appearance = appearance;
        cx.notify();
    }

    /// Selects a file and unfolds the folders above it.
    pub fn reveal(&mut self, path: &Path, cx: &mut Context<Self>) {
        for dir in path.ancestors().skip(1) {
            if dir == self.root || !dir.starts_with(&self.root) {
                break;
            }
            self.expanded.insert(dir.to_path_buf());
        }
        self.selected = Some(path.to_path_buf());
        self.menu = None;
        self.refresh(cx);
        self.scroll_to_selected();
    }

    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
    }

    /// Folder for new items: the selected one or the one around the selected file.
    pub fn target_dir(&self) -> PathBuf {
        let row = self.selected_row().map(|ix| &self.rows[ix]);
        match row {
            Some(row) if row.is_dir => row.path.clone(),
            Some(row) => row.path.parent().unwrap_or(&self.root).to_path_buf(),
            None => self.root.clone(),
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        fn visit(
            nodes: &[Node],
            depth: usize,
            expanded: &HashSet<PathBuf>,
            rows: &mut Vec<TreeRow>,
        ) {
            for node in nodes {
                rows.push(TreeRow {
                    path: node.path.clone(),
                    name: node.name.clone().into(),
                    depth,
                    is_dir: node.children.is_some(),
                });
                if let Some(children) = &node.children
                    && expanded.contains(&node.path)
                {
                    visit(children, depth + 1, expanded, rows);
                }
            }
        }
        self.rows.clear();
        visit(&self.nodes, 0, &self.expanded, &mut self.rows);
        cx.notify();
    }

    fn selected_row(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.rows.iter().position(|row| &row.path == selected)
    }

    fn scroll_to_selected(&self) {
        if let Some(ix) = self.selected_row() {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(ix) {
            self.selected = Some(row.path.clone());
            self.scroll_to_selected();
            cx.notify();
        }
    }

    fn activate(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        let path = row.path.clone();
        self.selected = Some(path.clone());
        if row.is_dir {
            if !self.expanded.remove(&path) {
                self.expanded.insert(path);
            }
            self.refresh(cx);
        } else {
            cx.emit(TreeEvent::Open(path));
            cx.notify();
        }
    }

    fn fold(&mut self, unfold: bool, cx: &mut Context<Self>) {
        let Some(ix) = self.selected_row() else {
            return;
        };
        let row = &self.rows[ix];
        let is_open = self.expanded.contains(&row.path);
        if unfold {
            if row.is_dir && !is_open {
                self.activate(ix, cx);
            }
        } else if row.is_dir && is_open {
            self.activate(ix, cx);
        } else if let Some(parent) = row.path.parent()
            && let Some(ix) = self.rows.iter().position(|other| other.path == parent)
        {
            self.select(ix, cx);
        }
    }

    fn emit_selected(&mut self, event: fn(PathBuf) -> TreeEvent, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected_row() {
            cx.emit(event(self.rows[ix].path.clone()));
        }
    }

    fn open_menu(&mut self, position: Point<Pixels>, path: PathBuf, cx: &mut Context<Self>) {
        if path != self.root {
            self.selected = Some(path.clone());
        }
        self.menu = Some((position, path));
        cx.notify();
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
                let kind = file_kind(&row.path);
                let is_open = self.expanded.contains(&row.path);
                let is_selected = self.selected.as_ref() == Some(&row.path);
                let relative = row.path.strip_prefix(&self.root).unwrap_or(&row.path);
                let item = self.appearance.get(relative);
                let fill = item
                    .and_then(|item| item.color.as_deref())
                    .and_then(theme::folder_color)
                    .filter(|_| row.is_dir);
                let chosen = item
                    .and_then(|item| item.icon.as_deref())
                    .and_then(|name| assets::CHOICES.iter().find(|choice| **choice == name));
                let icon_name = match (chosen, row.is_dir) {
                    (Some(name), _) => name,
                    (None, true) if is_open => "folder-open",
                    (None, true) => "folder",
                    (None, false) => default_icon(&row.path, kind),
                };
                let text = color(match kind {
                    _ if fill.is_some() => theme::BASE,
                    _ if row.is_dir || is_selected => theme::TEXT,
                    FileKind::Note => theme::SUBTLE,
                    _ => theme::MUTED,
                });
                let chevron = if is_open {
                    "chevron-down"
                } else {
                    "chevron-right"
                };
                let name = match kind {
                    FileKind::Note if !row.is_dir => {
                        let name = row.name.as_ref();
                        name[..name.len() - ".md".len()].to_owned().into()
                    }
                    _ => row.name.clone(),
                };
                let dragged = Dragged {
                    path: row.path.clone(),
                    name: name.clone(),
                };
                let target = if row.is_dir {
                    row.path.clone()
                } else {
                    row.path.parent().unwrap_or(&self.root).to_path_buf()
                };
                let menu_path = row.path.clone();
                div()
                    .id(ix)
                    .w_full()
                    .h(px(28.))
                    .px_2()
                    .relative()
                    .text_color(text)
                    .cursor_pointer()
                    .child(
                        div().size_full().py(px(1.)).child(
                            div()
                                .size_full()
                                .pl(px(START + INDENT * row.depth as f32))
                                .pr_2()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .rounded_md()
                                .map(|div| match fill {
                                    Some(fill) => div
                                        .bg(color(fill))
                                        .font_weight(FontWeight::BOLD)
                                        .hover(|style| style.opacity(0.85)),
                                    None => div
                                        .when(is_selected, |div| div.bg(color(theme::HIGHLIGHT)))
                                        .hover(|style| style.bg(color(theme::OVERLAY))),
                                })
                                .child(
                                    div().size(px(14.)).flex_none().when(row.is_dir, |div| {
                                        div.child(icon(chevron, 14., text))
                                    }),
                                )
                                .child(icon(icon_name, 16., text))
                                .child(div().flex_1().min_w_0().truncate().child(name)),
                        ),
                    )
                    // Lines under the arrows of the parent folders.
                    .children((0..row.depth).filter(|_| fill.is_none()).map(|depth| {
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(8. + START + 7. + INDENT * depth as f32))
                            .w(px(1.))
                            .bg(color(theme::HIGHLIGHT))
                    }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.focus.clone().focus(window, cx);
                        this.activate(ix, cx)
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.open_menu(event.position, menu_path.clone(), cx);
                            cx.stop_propagation();
                        }),
                    )
                    .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                    .drag_over::<Dragged>(|style, _, _, _| style.bg(color(theme::MUTED)))
                    .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                        this.dropped(dragged, target.clone(), cx);
                        cx.stop_propagation();
                    }))
            })
            .collect()
    }

    fn dropped(&mut self, dragged: &Dragged, to_dir: PathBuf, cx: &mut Context<Self>) {
        if dragged.path.parent() != Some(&to_dir) && !to_dir.starts_with(&dragged.path) {
            cx.emit(TreeEvent::Move {
                from: dragged.path.clone(),
                to_dir,
            });
        }
    }

    /// Colors (folders only) and icons at the end of the context menu.
    fn render_choices(
        &self,
        path: PathBuf,
        is_dir: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let cell = |id: (&'static str, usize), event: TreeEvent| {
            div()
                .id(id)
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .hover(|style| style.bg(color(theme::HIGHLIGHT)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.menu = None;
                    cx.emit(event.clone());
                    cx.notify();
                }))
        };
        let clear = || icon("x", 14., color(theme::MUTED));
        let section = |label: &'static str| {
            div()
                .mt_1()
                .px_3()
                .pt_2()
                .border_t_1()
                .border_color(color(theme::OVERLAY))
                .text_color(color(theme::MUTED))
                .child(label)
        };
        let colors = is_dir.then(|| {
            div()
                .px_2()
                .flex()
                .child(cell(("color", 0), TreeEvent::SetColor(path.clone(), None)).child(clear()))
                .children(
                    theme::FOLDER_COLORS
                        .iter()
                        .enumerate()
                        .map(|(ix, (name, value))| {
                            cell(
                                ("color", ix + 1),
                                TreeEvent::SetColor(path.clone(), Some(name)),
                            )
                            .child(div().size(px(16.)).rounded_full().bg(color(*value)))
                        }),
                )
        });
        let icons = div()
            .px_2()
            .w(px(26. * 7. + 18.))
            .flex()
            .flex_wrap()
            .child(cell(("icon", 0), TreeEvent::SetIcon(path.clone(), None)).child(clear()))
            .children(assets::CHOICES.iter().enumerate().map(|(ix, name)| {
                cell(
                    ("icon", ix + 1),
                    TreeEvent::SetIcon(path.clone(), Some(name)),
                )
                .child(icon(name, 16., color(theme::SUBTLE)))
            }));
        div()
            .when_some(colors, |div, colors| {
                div.child(section("Barva")).child(colors)
            })
            .child(section("Ikona"))
            .child(icons)
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (position, path) = self.menu.clone()?;
        let is_dir = path == self.root || path.is_dir();
        let dir = if is_dir {
            path.clone()
        } else {
            path.parent().unwrap_or(&self.root).to_path_buf()
        };
        let mut items = vec![
            ("Nová poznámka", TreeEvent::NewNote(dir.clone())),
            ("Nová složka", TreeEvent::NewFolder(dir)),
            ("Nová kresba", TreeEvent::NewDrawing),
        ];
        if path != self.root {
            items.push(("Přejmenovat", TreeEvent::Rename(path.clone())));
            items.push(("Přesunout do koše", TreeEvent::Trash(path.clone())));
        }
        let menu = div()
            .occlude()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(color(theme::HIGHLIGHT))
            .bg(color(theme::SURFACE))
            .text_color(color(theme::TEXT))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }))
            .children(items.into_iter().enumerate().map(|(ix, (label, event))| {
                div()
                    .id(("menu", ix))
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .hover(|style| style.bg(color(theme::HIGHLIGHT)))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.menu = None;
                        cx.emit(event.clone());
                        cx.notify();
                    }))
            }))
            .when(path != self.root, |div| {
                div.child(self.render_choices(path, is_dir, cx))
            });
        Some(deferred(
            anchored().position(position).snap_to_window().child(menu),
        ))
    }
}

fn default_icon(path: &Path, kind: FileKind) -> &'static str {
    match kind {
        FileKind::Note => "file-text",
        FileKind::Drawing => "pen-tool",
        FileKind::Base => "table",
        FileKind::Other => {
            let extension = path.extension().unwrap_or_default().to_string_lossy();
            match extension.to_lowercase().as_str() {
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" => "image",
                _ => "file",
            }
        }
    }
}

impl Focusable for Tree {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Tree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self.root.clone();
        let menu_root = root.clone();
        div()
            .id("tree")
            .key_context("Tree Menu")
            .track_focus(&self.focus)
            .size_full()
            .on_action(cx.listener(|this, _: &MenuUp, _, cx| {
                let ix = this.selected_row().unwrap_or(1).saturating_sub(1);
                this.select(ix, cx)
            }))
            .on_action(cx.listener(|this, _: &MenuDown, _, cx| {
                let ix = this.selected_row().map_or(0, |ix| ix + 1);
                this.select(ix, cx)
            }))
            .on_action(cx.listener(|this, _: &MenuLeft, _, cx| this.fold(false, cx)))
            .on_action(cx.listener(|this, _: &MenuRight, _, cx| this.fold(true, cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| {
                if let Some(ix) = this.selected_row() {
                    this.activate(ix, cx)
                }
            }))
            .on_action(
                cx.listener(|this, _: &Rename, _, cx| this.emit_selected(TreeEvent::Rename, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Trash, _, cx| this.emit_selected(TreeEvent::Trash, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.open_menu(event.position, menu_root.clone(), cx)
                }),
            )
            .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                this.dropped(dragged, root.clone(), cx)
            }))
            .child(
                uniform_list(
                    "tree-rows",
                    self.rows.len(),
                    cx.processor(Self::render_rows),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            )
            .children(self.render_menu(cx))
    }
}
