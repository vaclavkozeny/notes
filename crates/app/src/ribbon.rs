//! The bar with icons beside the file tree and buttons for tables.

use gpui::{AnyElement, ClickEvent, Context, Window, div, prelude::*, px};
use markdown::table::{Align, Edit};

use crate::editor::Place;
use crate::planner::Mode;
use crate::theme::{self, color};
use crate::ui;
use crate::workspace::{TOP_BAR, Workspace};

pub(crate) const RIBBON: f32 = 40.;

type Button = (&'static str, &'static str, Edit);

const TABLE: [(&str, &[Button]); 3] = [
    (
        "Zarovnat",
        &[
            (
                "text-align-start",
                "Zarovnat sloupec vlevo",
                Edit::Align(Align::Left),
            ),
            (
                "text-align-center",
                "Zarovnat sloupec na střed",
                Edit::Align(Align::Center),
            ),
            (
                "text-align-end",
                "Zarovnat sloupec vpravo",
                Edit::Align(Align::Right),
            ),
        ],
    ),
    (
        "Řádek",
        &[
            (
                "row-above",
                "Přidat řádek nad",
                Edit::AddRow { below: false },
            ),
            (
                "row-below",
                "Přidat řádek pod",
                Edit::AddRow { below: true },
            ),
            (
                "arrow-up",
                "Posunout řádek nahoru",
                Edit::MoveRow { down: false },
            ),
            (
                "arrow-down",
                "Posunout řádek dolů",
                Edit::MoveRow { down: true },
            ),
            ("trash-2", "Smazat řádek", Edit::RemoveRow),
        ],
    ),
    (
        "Sloupec",
        &[
            (
                "column-left",
                "Přidat sloupec vlevo",
                Edit::AddColumn { right: false },
            ),
            (
                "column-right",
                "Přidat sloupec vpravo",
                Edit::AddColumn { right: true },
            ),
            (
                "arrow-left",
                "Posunout sloupec doleva",
                Edit::MoveColumn { right: false },
            ),
            (
                "arrow-right",
                "Posunout sloupec doprava",
                Edit::MoveColumn { right: true },
            ),
            ("trash-2", "Smazat sloupec", Edit::RemoveColumn),
        ],
    ),
];

impl Workspace {
    fn toggle_planner(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let planner = self.planner.read(cx);
        let is_kanban = planner.mode == Mode::Kanban;
        if planner.visible && is_kanban == (mode == Mode::Kanban) {
            self.hide_planner(cx);
            return self.focus_editor(window, cx);
        }
        // The calendar remembers whether it was a month or a week.
        let mode = if mode != Mode::Kanban && !is_kanban {
            None
        } else {
            Some(mode)
        };
        self.show_planner(mode, window, cx);
    }

    pub(crate) fn new_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_planner(None, window, cx);
        self.planner
            .update(cx, |planner, cx| planner.create(None, window, cx));
    }

    pub(crate) fn insert_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self
            .note_shown(cx)
            .and_then(|ix| self.documents[ix].editor());
        let Some(editor) = editor.cloned() else {
            return self.show("Tabulka jde vložit jen do otevřené poznámky.", cx);
        };
        editor.update(cx, |editor, cx| editor.insert_table(cx));
        self.focus_editor(window, cx);
    }

    pub(crate) fn render_ribbon(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let planner = self.planner.read(cx);
        let is_kanban = planner.visible && planner.mode == Mode::Kanban;
        let is_calendar = planner.visible && !is_kanban;
        let button = |name, label, is_active: bool| {
            let tint = if is_active {
                theme::TEXT
            } else {
                theme::SUBTLE
            };
            let button = ui::icon_button(name, label, tint).cursor_pointer();
            if is_active {
                button.bg(color(theme::HIGHLIGHT))
            } else {
                button.hover(|style| style.bg(color(theme::OVERLAY)))
            }
        };
        div()
            .flex_none()
            .w(px(RIBBON))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_none()
                    .h(px(TOP_BAR))
                    .flex()
                    .items_center()
                    .child(
                        button("panel-left", "Postranní panel", false).on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.sidebar_visible = !this.sidebar_visible;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(button("pen-tool", "Nová kresba", false).on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.new_drawing(window, cx)),
            ))
            .child(
                button("calendar-days", "Kalendář", is_calendar).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| this.toggle_planner(Mode::Month, window, cx),
                )),
            )
            .child(
                button("square-kanban", "Kanban", is_kanban).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| {
                        this.toggle_planner(Mode::Kanban, window, cx)
                    },
                )),
            )
            .child(button("square-check-big", "Nový úkol", false).on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.new_task(window, cx)),
            ))
            .child(button("table", "Vložit tabulku", false).on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.insert_table(window, cx)),
            ))
    }

    /// The table with the cursor in the shown note.
    pub(crate) fn table_place(&self, cx: &mut Context<Self>) -> Option<Place> {
        let editor = self.documents[self.note_shown(cx)?].editor()?.clone();
        editor.update(cx, |editor, _| editor.table_place())
    }

    /// Below the file tree, or in a strip under the note without it.
    pub(crate) fn render_table_tools(
        &self,
        place: &Place,
        is_strip: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let align = place.aligns.get(place.column).copied();
        let groups = TABLE.iter().map(|(label, buttons)| {
            let buttons = buttons.iter().map(|&(name, label, edit)| {
                let is_active = matches!(edit, Edit::Align(own) if Some(own) == align);
                let can = place.can(edit);
                let tint = match (can, is_active) {
                    (false, _) => theme::HIGHLIGHT,
                    (true, true) => theme::ACCENT,
                    (true, false) => theme::SUBTLE,
                };
                ui::icon_button(name, label, tint).when(can, |button| {
                    button
                        .cursor_pointer()
                        .hover(|style| style.bg(color(theme::OVERLAY)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            let ix = this.note_shown(cx);
                            let editor = ix.and_then(|ix| this.documents[ix].editor()).cloned();
                            if let Some(editor) = editor {
                                editor.update(cx, |editor, cx| editor.edit_table(edit, cx));
                                this.focus_editor(window, cx);
                            }
                        }))
                })
            });
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .when(!is_strip, |label| label.w(px(72.)))
                        .mr_1()
                        .text_color(color(theme::MUTED))
                        .child(*label),
                )
                .children(buttons)
        });
        let tools = div().id("table-tools").flex_none().flex();
        if is_strip {
            tools.flex_wrap().gap_x_4().px_4().pt_1().children(groups)
        } else {
            tools
                .flex_col()
                .gap_1()
                .mx_2()
                .px_2()
                .py_2()
                .border_t_1()
                .border_color(color(theme::OVERLAY))
                .children(groups)
        }
        .into_any_element()
    }
}
