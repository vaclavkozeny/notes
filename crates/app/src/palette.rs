//! Quick open: fuzzy search in file names.

use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::{
    App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, Render, ScrollStrategy,
    SharedString, Subscription, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};
use notes_core::fuzzy;

use crate::editor::{Editor, Fonts};
use crate::keymap::*;
use crate::theme::{self, color};
use crate::ui;

const LIMIT: usize = 200;

pub enum PaletteEvent {
    Open(PathBuf),
    Close,
}

pub struct Palette {
    input: Entity<Editor>,
    files: Vec<PathBuf>,
    labels: Vec<SharedString>,
    found: Vec<usize>,
    selected: usize,
    scroll: UniformListScrollHandle,
    _subscription: Subscription,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Palette {
    /// `files` are offered in the given order until something is typed.
    pub fn new(root: &Path, files: Vec<PathBuf>, fonts: Fonts, cx: &mut Context<Self>) -> Self {
        let labels = files
            .iter()
            .map(|file| {
                let label = file.strip_prefix(root).unwrap_or(file).to_string_lossy();
                label
                    .strip_suffix(".md")
                    .unwrap_or(&label)
                    .to_owned()
                    .into()
            })
            .collect();
        let input = cx.new(|cx| Editor::input("Otevřít poznámku…", fonts, cx));
        let subscription = cx.subscribe(&input, |this: &mut Self, _, _, cx| this.update(cx));
        let mut this = Self {
            input,
            files,
            labels,
            found: Vec::new(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            _subscription: subscription,
        };
        this.update(cx);
        this
    }

    fn update(&mut self, cx: &mut Context<Self>) {
        self.found = fuzzy::rank(self.input.read(cx).text(), &self.labels, LIMIT);
        self.select(0, cx);
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix.min(self.found.len().saturating_sub(1));
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(file) = self.found.get(ix) {
            cx.emit(PaletteEvent::Open(self.files[*file].clone()));
        }
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<impl IntoElement + use<>> {
        range
            .filter_map(|ix| Some((ix, self.labels[*self.found.get(ix)?].clone())))
            .map(|(ix, label)| {
                let (dir, name) = label.rsplit_once('/').unwrap_or(("", &label));
                div()
                    .id(ix)
                    .w_full()
                    .h(px(28.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_md()
                    .cursor_pointer()
                    .when(ix == self.selected, |div| div.bg(color(theme::HIGHLIGHT)))
                    .hover(|style| style.bg(color(theme::OVERLAY)))
                    .child(
                        div()
                            .flex_none()
                            .max_w_full()
                            .truncate()
                            .child(name.to_owned()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(color(theme::MUTED))
                            .child(dir.to_owned()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open(ix, cx)))
            })
            .collect()
    }
}

impl Focusable for Palette {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.found.len();
        div()
            .key_context("Menu")
            .w_full()
            .max_w(px(640.))
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(color(theme::HIGHLIGHT))
            .bg(color(theme::SURFACE))
            .occlude()
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Close)))
            .on_action(cx.listener(|this, _: &MenuUp, _, cx| {
                this.select(this.selected.saturating_sub(1), cx)
            }))
            .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.select(this.selected + 1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| this.open(this.selected, cx)))
            .child(ui::field().child(self.input.clone()))
            .child(if rows == 0 {
                div()
                    .px_2()
                    .text_color(color(theme::MUTED))
                    .child("Nic nenalezeno")
                    .into_any_element()
            } else {
                uniform_list("files", rows, cx.processor(Self::render_rows))
                    .track_scroll(&self.scroll)
                    .h(px(28. * rows.min(12) as f32))
                    .into_any_element()
            })
    }
}
