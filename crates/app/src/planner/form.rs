//! Quick edit of a task and the dialog with categories.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, Focusable, MouseDownEvent, SharedString,
    Stateful, Window, div, prelude::*, px,
};
use jiff::civil::{Date, Time};
use notes_core::calendar::{parse_date, parse_time};
use notes_core::categories::{Category, Edit};
use notes_core::tasks::{DONE, Fields, IN_PROGRESS, OPEN, Task};

use super::{Planner, PlannerEvent, clock, priority_label, status_label, today};
use crate::assets::icon;
use crate::editor::Editor;
use crate::keymap::{Confirm, NextField, PreviousField};
use crate::theme::{self, color};
use crate::ui;

/// The second click of a double click lands on the form of the first one.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

const TITLE: usize = 0;
const DATE: usize = 1;
const TIME: usize = 2;
const LENGTH: usize = 3;
const DUE: usize = 4;

pub(super) struct Form {
    /// `None` creates a new task.
    task: Option<Task>,
    inputs: [Entity<Editor>; 5],
    /// Texts of the inputs at the beginning.
    original: [String; 5],
    pub(super) status: String,
    pub(super) priority: Option<String>,
    pub(super) category: Option<String>,
    color: Option<String>,
    error: Option<SharedString>,
    opened: Instant,
}

pub(super) struct CategoryRow {
    /// `None` is a new one.
    category: Option<Category>,
    name: Entity<Editor>,
    color: String,
}

pub(super) struct CategoryForm {
    rows: Vec<CategoryRow>,
    removed: Vec<String>,
}

impl Planner {
    pub(super) fn edit(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.task(path).cloned() else {
            return;
        };
        let length = task.estimate.map(|minutes| minutes.to_string());
        let date = |date: Option<Date>| date.map(|date| date.to_string()).unwrap_or_default();
        let texts = [
            task.title.clone(),
            date(task.scheduled.date()),
            task.scheduled.time().map(clock).unwrap_or_default(),
            length.unwrap_or_default(),
            date(task.due.date()),
        ];
        self.open_form(Some(task), texts, window, cx);
    }

    pub(crate) fn create(
        &mut self,
        at: Option<(Date, Option<Time>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (date, time) = at.unzip();
        let texts = [
            String::new(),
            date.map(|date| date.to_string()).unwrap_or_default(),
            time.flatten().map(clock).unwrap_or_default(),
            String::new(),
            String::new(),
        ];
        self.open_form(None, texts, window, cx);
    }

    fn open_form(
        &mut self,
        task: Option<Task>,
        original: [String; 5],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hints = ["Název", "den", "celý den", "60", "bez termínu"];
        let inputs = std::array::from_fn(|ix| {
            let fonts = self.fonts.clone();
            let text = &original[ix];
            cx.new(|cx| {
                let mut input = Editor::input(hints[ix], fonts, cx);
                input.set_input(
                    text,
                    if ix == TITLE { 0 } else { text.len() }..text.len(),
                    cx,
                );
                input
            })
        });
        inputs[TITLE].focus_handle(cx).focus(window, cx);
        self.form = Some(Form {
            status: task.as_ref().map_or(OPEN.into(), |t| t.status.clone()),
            priority: match &task {
                Some(task) => task.priority.clone(),
                None => Some("normal".into()),
            },
            category: task.as_ref().and_then(|task| task.category.clone()),
            color: task.as_ref().and_then(|task| task.color.clone()),
            task,
            inputs,
            original,
            error: None,
            opened: Instant::now(),
        });
        cx.notify();
    }

    fn save_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut form) = self.form.take() else {
            return;
        };
        match form.fields(cx) {
            Err(error) => {
                form.error = Some(error);
                self.form = Some(form);
            }
            Ok((title, fields)) => {
                self.focus.focus(window, cx);
                match &form.task {
                    None => cx.emit(PlannerEvent::Create { title, fields }),
                    Some(task) => {
                        self.change(&task.path, fields, cx);
                        // The name of the file is the title of most tasks.
                        if !task.has_title && title != task.title {
                            let path = task.path.clone();
                            cx.emit(PlannerEvent::Rename { path, title });
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    fn step_field(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let inputs: Vec<_> = match (&self.form, &self.category_form) {
            (Some(form), _) => form.inputs.to_vec(),
            (None, Some(form)) => form.rows.iter().map(|row| row.name.clone()).collect(),
            _ => return,
        };
        if inputs.is_empty() {
            return;
        }
        let is_focused = |input: &Entity<Editor>| input.focus_handle(cx).is_focused(window);
        let current = inputs.iter().position(is_focused);
        let next = match (current, forward) {
            (None, _) => 0,
            (Some(ix), true) => (ix + 1) % inputs.len(),
            (Some(ix), false) => (ix + inputs.len() - 1) % inputs.len(),
        };
        if let Some(current) = current {
            inputs[current].update(cx, |input, cx| input.select_all(false, cx));
        }
        inputs[next].update(cx, |input, cx| input.select_all(true, cx));
        inputs[next].focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn edit_categories(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let categories = self.categories.items.clone();
        let mut rows: Vec<_> = categories
            .into_iter()
            .map(|category| self.category_row(Some(category), theme::BLUE_NAME, cx))
            .collect();
        if rows.is_empty() {
            rows.push(self.category_row(None, "iris", cx));
        }
        rows[0].name.focus_handle(cx).focus(window, cx);
        self.form = None;
        self.category_form = Some(CategoryForm {
            rows,
            removed: Vec::new(),
        });
        cx.notify();
    }

    fn category_row(
        &self,
        category: Option<Category>,
        color: &str,
        cx: &mut Context<Self>,
    ) -> CategoryRow {
        let fonts = self.fonts.clone();
        let text = category.as_ref().map_or("", |category| &category.name);
        let name = cx.new(|cx| {
            let mut input = Editor::input("Název kategorie", fonts, cx);
            input.set_input(text, text.len()..text.len(), cx);
            input
        });
        CategoryRow {
            name,
            color: category.as_ref().map_or(color, |c| &c.color).to_owned(),
            category,
        }
    }

    fn save_categories(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.category_form.take() else {
            return;
        };
        let mut edit = Edit {
            removed: form.removed,
            ..Edit::default()
        };
        for row in form.rows {
            let name = row.name.read(cx).text().trim().to_owned();
            match row.category {
                Some(old) if !name.is_empty() => {
                    let new = Category {
                        id: old.id.clone(),
                        name,
                        color: row.color,
                    };
                    if new != old {
                        edit.changed.push(new);
                    }
                }
                None if !name.is_empty() => edit.added.push((name, row.color)),
                // An empty name would leave a category nobody can recognize.
                _ => {}
            }
        }
        self.focus.focus(window, cx);
        if edit != Edit::default() {
            cx.emit(PlannerEvent::Categories(edit));
        }
        cx.notify();
    }

    pub(super) fn render_forms(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (content, clicked) = match (&self.form, &self.category_form) {
            (Some(form), _) => {
                let path = form.task.as_ref().map(|task| task.path.clone());
                let clicked = path.map(|path| (path, form.opened));
                (self.render_form(form, cx), clicked)
            }
            (None, Some(form)) => (self.render_category_form(form, cx), None),
            _ => return None,
        };
        let overlay = div()
            .absolute()
            .inset_0()
            .p_4()
            .pt(px(48.))
            .flex()
            .justify_center()
            .items_start()
            .bg(gpui::rgba(0x00000055))
            .occlude()
            .key_context("Menu TaskForm")
            .capture_any_mouse_down(second_click(clicked.clone(), cx))
            .on_action(cx.listener(|this, _: &Confirm, window, cx| {
                this.save_form(window, cx);
                this.save_categories(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &NextField, window, cx| this.step_field(true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PreviousField, window, cx| {
                    this.step_field(false, window, cx)
                }),
            )
            // The dialog hides the mouse from what is under it.
            .child(content.capture_any_mouse_down(second_click(clicked, cx)));
        Some(overlay.into_any_element())
    }

    fn cancel_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        ui::button("cancel", "Zrušit").on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            this.close_forms();
            this.focus.focus(window, cx);
            cx.notify();
        }))
    }

    fn render_form(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let is_recurring = form.task.as_ref().is_some_and(|task| task.recurring);
        let label = |text: &'static str| {
            div()
                .flex_none()
                .w(px(76.))
                .text_color(color(theme::SUBTLE))
                .child(text)
        };
        let row = |text: &'static str| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(label(text))
        };
        let field = |ix: usize, width: f32| {
            ui::field()
                .w(px(width))
                .flex_none()
                .child(form.inputs[ix].clone())
        };
        let option = |id: String, name: SharedString, is_active: bool, tint: Option<u32>| {
            div()
                .id(SharedString::from(id))
                .px_2()
                .py(px(2.))
                .flex()
                .items_center()
                .gap_1()
                .rounded_md()
                .cursor_pointer()
                .border_1()
                .border_color(color(if is_active {
                    theme::ACCENT
                } else {
                    theme::HIGHLIGHT
                }))
                .when(is_active, |div| div.bg(color(theme::HIGHLIGHT)))
                .hover(|style| style.bg(color(theme::OVERLAY)))
                .children(tint.map(|tint| div().size(px(8.)).rounded_full().bg(color(tint))))
                .child(name)
        };

        let mut statuses: Vec<String> = [OPEN, IN_PROGRESS, DONE].map(str::to_owned).into();
        if !statuses.contains(&form.status) {
            statuses.push(form.status.clone());
        }
        let statuses: Vec<_> = statuses
            .into_iter()
            .map(|status| {
                let is_active = form.status == status;
                option(
                    format!("s-{status}"),
                    status_label(&status),
                    is_active,
                    None,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(form) = &mut this.form {
                        form.status.clone_from(&status);
                    }
                    cx.notify();
                }))
            })
            .collect();
        let mut priorities = vec!["low".to_owned(), "normal".into(), "high".into()];
        priorities.extend(form.priority.clone().filter(|p| !priorities.contains(p)));
        let priorities: Vec<_> = priorities
            .into_iter()
            .map(|priority| {
                let is_active = form.priority.as_ref() == Some(&priority);
                let name = priority_label(&priority);
                option(format!("p-{priority}"), name, is_active, None).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        if let Some(form) = &mut this.form {
                            form.priority = Some(priority.clone());
                        }
                        cx.notify();
                    },
                ))
            })
            .collect();
        let known = form
            .category
            .as_deref()
            .and_then(|id| self.categories.get(id));
        let none = (None, SharedString::from("žádná"), None);
        let categories = self.categories.items.iter().map(|category| {
            let tint = theme::named_color(&category.color);
            (
                Some(category.id.clone()),
                category.name.clone().into(),
                tint,
            )
        });
        let categories: Vec<_> = std::iter::once(none)
            .chain(categories)
            .map(|(id, name, tint)| {
                let is_active = known.map(|category| &category.id) == id.as_ref();
                let key = format!("c-{}", id.as_deref().unwrap_or(""));
                option(key, name, is_active, tint).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        if let Some(form) = &mut this.form {
                            form.category.clone_from(&id);
                        }
                        cx.notify();
                    },
                ))
            })
            .collect();
        let colors = std::iter::once(None).chain(theme::FOLDER_COLORS.iter().map(Some));
        let colors: Vec<_> = colors
            .map(|choice| {
                let name = choice.map(|(name, _)| *name);
                let is_active = form.color.as_deref() == name;
                swatch(
                    name.unwrap_or("podle"),
                    choice.map(|(_, value)| *value),
                    is_active,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(form) = &mut this.form {
                        form.color = name.map(str::to_owned);
                    }
                    cx.notify();
                }))
            })
            .collect();
        let problem = form.task.as_ref().and_then(Task::problem);
        let path: Option<PathBuf> = form.task.as_ref().map(|task| task.path.clone());
        let heading = if path.is_some() {
            "Úkol"
        } else {
            "Nový úkol"
        };
        ui::dialog(heading)
            .child(ui::field().child(form.inputs[TITLE].clone()))
            .children(problem.map(|text| div().text_color(color(theme::GOLD)).child(text)))
            .map(|dialog| {
                if is_recurring {
                    return dialog.child(div().text_color(color(theme::SUBTLE)).child(
                        "Opakovaný úkol. Datum a dokončení se tu nemění, uprav je v poznámce.",
                    ));
                }
                dialog
                    .child(
                        row("Kdy")
                            .child(field(DATE, 120.))
                            .child(field(TIME, 90.))
                            .child(field(LENGTH, 60.))
                            .child("minut"),
                    )
                    .child(row("Odevzdat").child(field(DUE, 120.)))
                    .child(row("Stav").children(statuses))
            })
            .child(row("Priorita").children(priorities))
            .child(row("Kategorie").children(categories))
            .child(row("Barva").children(colors))
            .children(
                form.error
                    .clone()
                    .map(|error| div().text_color(color(theme::LOVE)).child(error)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(path.map(|path| {
                        let trash = path.clone();
                        div()
                            .flex()
                            .gap_2()
                            .child(ui::button("open-note", "Otevřít poznámku").on_click(
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.close_forms();
                                    cx.emit(PlannerEvent::Open(path.clone()));
                                }),
                            ))
                            .child(ui::button("trash", "Smazat").on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.close_forms();
                                    cx.emit(PlannerEvent::Trash(trash.clone()));
                                    cx.notify();
                                },
                            )))
                    }))
                    .child(div().flex_1())
                    .child(self.cancel_button(cx))
                    .child(ui::primary_button("save", "Uložit").on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.save_form(window, cx)),
                    )),
            )
    }

    fn render_category_form(&self, form: &CategoryForm, cx: &mut Context<Self>) -> Div {
        let rows: Vec<_> = form
            .rows
            .iter()
            .enumerate()
            .map(|(ix, row)| {
                let colors: Vec<_> = theme::FOLDER_COLORS
                    .iter()
                    .map(|(name, value)| {
                        swatch(name, Some(*value), row.color == *name).on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                if let Some(form) = &mut this.category_form {
                                    form.rows[ix].color = (*name).into();
                                }
                                cx.notify();
                            },
                        ))
                    })
                    .collect();
                div()
                    .id(ix)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(ui::field().w(px(220.)).child(row.name.clone()))
                    .children(colors)
                    .child(
                        div()
                            .id("remove")
                            .p_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|style| style.bg(color(theme::OVERLAY)))
                            .child(icon("trash-2", 14., color(theme::SUBTLE)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if let Some(form) = &mut this.category_form {
                                    let row = form.rows.remove(ix);
                                    form.removed.extend(row.category.map(|c| c.id));
                                }
                                cx.notify();
                            })),
                    )
            })
            .collect();
        ui::dialog("Kategorie")
            .children(rows)
            .children((!form.removed.is_empty()).then(|| {
                div()
                    .text_color(color(theme::SUBTLE))
                    .child("Úkoly smazané kategorie zůstanou, jen budou bez kategorie.")
            }))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(ui::button("add", "Přidat").on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            let row = this.category_row(None, "iris", cx);
                            row.name.focus_handle(cx).focus(window, cx);
                            if let Some(form) = &mut this.category_form {
                                form.rows.push(row);
                            }
                            cx.notify();
                        },
                    )))
                    .child(div().flex_1())
                    .child(self.cancel_button(cx))
                    .child(ui::primary_button("save", "Uložit").on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.save_categories(window, cx),
                    ))),
            )
    }
}

/// Opens the note when the form was opened by the first click of two.
fn second_click(
    clicked: Option<(PathBuf, Instant)>,
    cx: &Context<Planner>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static + use<> {
    let planner = cx.weak_entity();
    move |event, _, cx| {
        if let Some((path, opened)) = &clicked
            && event.click_count == 2
            && opened.elapsed() < DOUBLE_CLICK
        {
            cx.stop_propagation();
            let _ = planner.update(cx, |planner, cx| {
                planner.close_forms();
                cx.emit(PlannerEvent::Open(path.clone()));
            });
        }
    }
}

/// A round button with a color; `None` is the color of the category.
fn swatch(id: &'static str, tint: Option<u32>, is_active: bool) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(20.))
        .rounded_full()
        .border_2()
        .border_color(color(if is_active {
            theme::TEXT
        } else {
            theme::SURFACE
        }))
        .cursor_pointer()
        .map(|div| match tint {
            Some(tint) => div.bg(color(tint)),
            None => div.flex().items_center().justify_center().child(icon(
                "x",
                12.,
                color(theme::SUBTLE),
            )),
        })
}

impl Form {
    /// Title and changed properties, for a new task all of them.
    fn fields(&self, cx: &App) -> Result<(String, Fields), SharedString> {
        let texts: [String; 5] =
            std::array::from_fn(|ix| self.inputs[ix].read(cx).text().trim().to_owned());
        let is_changed = |ix: usize| texts[ix] != self.original[ix].trim();
        let title = texts[TITLE].clone();
        if title.is_empty() {
            return Err("Úkol potřebuje název.".into());
        }
        let date = |ix: usize| match texts[ix].as_str() {
            "" => Ok(None),
            text => parse_date(text, today())
                .map(Some)
                .ok_or_else(|| format!("Datu „{text}“ nerozumím, napiš třeba 24. 12.")),
        };
        let mut fields = Fields::new();
        let old = self.task.clone().unwrap_or_default();
        if old.has_title && is_changed(TITLE) {
            fields.push(("title", Some(title.clone())));
        }
        let is_recurring = old.recurring;
        if !is_recurring {
            if self.task.is_none() {
                fields.push(("status", Some(self.status.clone())));
                if self.status == DONE {
                    fields.push(("completedDate", Some(today().to_string())));
                }
            } else {
                fields.extend(old.change_status(&self.status, today()));
            }
        }
        if self.priority != old.priority {
            fields.push(("priority", self.priority.clone()));
        }
        // Untouched dates stay as they are, even those we cannot read.
        if !is_recurring && (self.task.is_none() || is_changed(DATE) || is_changed(TIME)) {
            let time = match texts[TIME].as_str() {
                "" => None,
                text => Some(
                    parse_time(text)
                        .ok_or_else(|| format!("Času „{text}“ nerozumím, napiš třeba 14:30."))?,
                ),
            };
            match date(DATE)? {
                Some(date) => fields.extend(old.move_to(date, time)),
                None if time.is_some() => return Err("K času chybí den.".into()),
                None => fields.push(("scheduled", None)),
            }
        }
        if !is_recurring && is_changed(DUE) {
            let due = date(DUE)?;
            let due = due.map(|due| old.due.moved_to(due, old.due.time()));
            fields.push(("due", due));
        }
        if !is_recurring && is_changed(LENGTH) {
            let length = match texts[LENGTH].as_str() {
                "" => None,
                text => match text.parse::<u32>() {
                    Ok(minutes) if (1..100_000).contains(&minutes) => Some(minutes.to_string()),
                    _ => return Err("Délka je počet minut.".into()),
                },
            };
            fields.push(("timeEstimate", length));
        }
        if self.category != old.category {
            fields.push(("category", self.category.clone()));
        }
        if self.color != old.color {
            fields.push(("color", self.color.clone()));
        }
        Ok((title, fields))
    }
}
