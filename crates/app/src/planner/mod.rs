//! Calendar and kanban over tasks. It shows tasks and asks the workspace to
//! change files; until a file is written, the change is shown in advance.

mod form;
mod host;
mod kanban;
mod month;
#[cfg(test)]
mod tests;
mod week;

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Pixels,
    Render, ScrollHandle, SharedString, Stateful, Window, div, prelude::*, px,
};
use jiff::ZonedDateTime;
use jiff::civil::{Date, Time};
use notes_core::calendar;
use notes_core::categories::{Categories, Category, Edit};
use notes_core::tasks::{Applied, DONE, Fields, OPEN, Task, When};

use crate::assets::icon;
use crate::editor::Fonts;
use crate::keymap::{Cancel, NextPeriod, PreviousPeriod, Today, UndoTask};
use crate::theme::{self, color};
use crate::ui;

use form::{CategoryForm, Form};
pub use host::Job;

const HEADER: f32 = 44.;
/// Below this width the list of tasks without a date is hidden.
const NARROW: f32 = 700.;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Month,
    Week,
    Kanban,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Month => "month",
            Self::Week => "week",
            Self::Kanban => "kanban",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Month, Self::Week, Self::Kanban]
            .into_iter()
            .find(|mode| mode.name() == name)
    }
}

#[derive(Clone)]
pub enum PlannerEvent {
    Open(PathBuf),
    Job(Job),
    Create { title: String, fields: Fields },
    Rename { path: PathBuf, title: String },
    Trash(PathBuf),
    Categories(Edit),
}

/// A task under the mouse.
#[derive(Clone)]
struct Dragged {
    path: PathBuf,
    title: SharedString,
    color: u32,
    length: u32,
    /// Distance of the mouse from the top of the task.
    grab: Rc<Cell<Pixels>>,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .max_w(px(200.))
            .rounded_md()
            .border_l_4()
            .border_color(color(self.color))
            .bg(color(theme::HIGHLIGHT))
            .text_color(color(theme::TEXT))
            .text_size(px(12.))
            .truncate()
            .child(self.title.clone())
    }
}

/// Place where the dragged task would land in the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Slot {
    date: Date,
    start: u32,
    length: u32,
}

/// Placement and purpose of a chip.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Chip {
    /// `true` has room for the time.
    Month(bool),
    AllDay,
    Hours,
    Side,
}

pub struct Planner {
    pub mode: Mode,
    /// Any day of the shown month or week.
    date: Date,
    tasks: Vec<Task>,
    categories: Categories,
    /// Changes with every write, so that older scans are recognized.
    epoch: u64,
    pending: usize,
    undo: Vec<Applied>,
    /// Categories turned off in the filter; `None` are tasks without one.
    hidden: HashSet<Option<String>>,
    form: Option<Form>,
    category_form: Option<CategoryForm>,
    show_old: bool,
    slot: Option<Slot>,
    hours: ScrollHandle,
    hours_shown: bool,
    /// Top of midnight on the screen.
    midnight: Rc<Cell<Pixels>>,
    /// Height of all weeks of the month as last drawn.
    weeks_height: Rc<Cell<Pixels>>,
    fonts: Fonts,
    pub focus: FocusHandle,
    pub visible: bool,
}

impl EventEmitter<PlannerEvent> for Planner {}

impl Focusable for Planner {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn today() -> Date {
    ZonedDateTime::now().date()
}

pub fn status_label(status: &str) -> SharedString {
    match status {
        OPEN => "K udělání".into(),
        notes_core::tasks::IN_PROGRESS => "Rozdělané".into(),
        DONE => "Hotové".into(),
        other => other.to_owned().into(),
    }
}

pub fn priority_label(priority: &str) -> SharedString {
    match priority {
        "high" => "vysoká".into(),
        "normal" => "normální".into(),
        "low" => "nízká".into(),
        other => other.to_owned().into(),
    }
}

fn clock(time: Time) -> String {
    format!("{}:{:02}", time.hour(), time.minute())
}

impl Planner {
    pub fn set_fonts(&mut self, fonts: Fonts, cx: &mut Context<Self>) {
        self.fonts = fonts;
        cx.notify();
    }

    pub fn new(fonts: Fonts, cx: &mut Context<Self>) -> Self {
        // The line of the current time and the change of the day.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                let result = this.update(cx, |this, cx| {
                    if this.visible {
                        cx.notify();
                    }
                });
                if result.is_err() {
                    return;
                }
            }
        })
        .detach();
        Self {
            mode: Mode::Month,
            date: today(),
            tasks: Vec::new(),
            categories: Categories::default(),
            epoch: 0,
            pending: 0,
            undo: Vec::new(),
            hidden: HashSet::new(),
            form: None,
            category_form: None,
            show_old: false,
            slot: None,
            hours: ScrollHandle::new(),
            hours_shown: false,
            midnight: Rc::default(),
            weeks_height: Rc::default(),
            fonts,
            focus: cx.focus_handle(),
            visible: false,
        }
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Takes over the state of files unless it is older than our changes.
    pub fn set_tasks(&mut self, tasks: Vec<Task>, epoch: u64, cx: &mut Context<Self>) {
        if epoch != self.epoch || self.pending > 0 {
            return;
        }
        if self.tasks != tasks {
            self.tasks = tasks;
            self.sort();
            cx.notify();
        }
    }

    pub fn set_categories(&mut self, categories: Categories, cx: &mut Context<Self>) {
        if self.categories != categories {
            self.categories = categories;
            cx.notify();
        }
    }

    fn sort(&mut self) {
        self.tasks.sort_by_cached_key(Task::sort_key);
    }

    fn task(&self, path: &Path) -> Option<&Task> {
        self.tasks.iter().find(|task| task.path == path)
    }

    pub fn show(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.close_forms();
        cx.notify();
    }

    pub fn close_forms(&mut self) {
        self.form = None;
        self.category_form = None;
    }

    // Changes.

    fn change(&mut self, path: &Path, fields: Fields, cx: &mut Context<Self>) {
        let Some(task) = self.tasks.iter_mut().find(|task| task.path == path) else {
            return;
        };
        let old = task.clone();
        for (key, value) in &fields {
            task.set(key, value.as_deref());
        }
        // Nothing visible changed, so the file would not either.
        if *task == old {
            return;
        }
        self.sort();
        self.start(Job::Write(path.to_path_buf(), fields), cx);
    }

    fn start(&mut self, job: Job, cx: &mut Context<Self>) {
        self.pending += 1;
        self.epoch += 1;
        cx.emit(PlannerEvent::Job(job));
        cx.notify();
    }

    /// Called by the workspace after every job.
    pub fn finished(&mut self, is_undo: bool, applied: Option<Applied>) {
        self.pending = self.pending.saturating_sub(1);
        self.epoch += 1;
        if let (false, Some(applied)) = (is_undo, applied) {
            self.undo.push(applied);
        }
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(applied) = self.undo.pop() {
            self.start(Job::Undo(applied), cx);
        }
    }

    /// Follows a rename made elsewhere.
    pub fn forget_undo(&mut self, path: &Path) {
        self.undo.retain(|applied| !applied.path.starts_with(path));
    }

    fn move_task(
        &mut self,
        path: &Path,
        date: Date,
        time: impl FnOnce(&Task) -> Option<Time>,
        cx: &mut Context<Self>,
    ) {
        self.slot = None;
        let Some(task) = self.task(path).filter(|task| !task.recurring) else {
            return cx.notify();
        };
        let fields = task.move_to(date, time(task));
        self.change(path, fields, cx);
        cx.notify();
    }

    fn set_status(&mut self, path: &Path, status: &str, cx: &mut Context<Self>) {
        if let Some(task) = self.task(path).filter(|task| !task.recurring) {
            let fields = task.change_status(status, today());
            self.change(path, fields, cx);
        }
    }

    fn step(&mut self, by: i32, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Month => self.date = calendar::add_months(self.date, by),
            Mode::Week => self.date = calendar::add_days(self.date, by * 7),
            Mode::Kanban => return,
        }
        cx.notify();
    }

    // Looks.

    fn category(&self, task: &Task) -> Option<&Category> {
        self.categories.get(task.category.as_deref()?)
    }

    fn color_of(&self, task: &Task) -> u32 {
        let own = task.color.as_deref().and_then(theme::named_color);
        let category = self.category(task);
        own.or_else(|| category.and_then(|category| theme::named_color(&category.color)))
            .unwrap_or(theme::BLUE)
    }

    fn is_shown(&self, task: &Task) -> bool {
        // A deleted category is the same as none.
        let category = self.category(task).map(|category| category.id.clone());
        !self.hidden.contains(&category)
    }

    fn shown(&self) -> impl Iterator<Item = &Task> {
        self.tasks.iter().filter(|task| self.is_shown(task))
    }

    fn dragged(&self, task: &Task) -> Dragged {
        Dragged {
            path: task.path.clone(),
            title: task.title.clone().into(),
            color: self.color_of(task),
            length: task.length(),
            grab: Rc::default(),
        }
    }

    /// Makes a task react to dragging and clicks.
    fn interactive(
        &self,
        element: Stateful<gpui::Div>,
        task: &Task,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let path = task.path.clone();
        element
            .cursor_pointer()
            .when(!task.recurring, |element| {
                element.on_drag(self.dragged(task), |dragged, offset, _, cx| {
                    dragged.grab.set(offset.y);
                    cx.new(|_| dragged.clone())
                })
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                if event.click_count() > 1 {
                    this.close_forms();
                    cx.emit(PlannerEvent::Open(path.clone()));
                } else {
                    this.edit(&path, window, cx);
                }
            }))
    }

    fn render_check(&self, task: &Task, size: f32, cx: &mut Context<Self>) -> AnyElement {
        if task.recurring {
            return icon("repeat", size, color(theme::SUBTLE)).into_any_element();
        }
        let is_done = task.is_done();
        let (name, tint) = if is_done {
            ("circle-check", theme::GREEN)
        } else {
            ("circle", self.color_of(task))
        };
        let path = task.path.clone();
        div()
            .id("check")
            .flex_none()
            .rounded_full()
            .hover(|style| style.bg(color(theme::MUTED)))
            .child(icon(name, size, color(tint)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.set_status(&path, if is_done { OPEN } else { DONE }, cx);
            }))
            .into_any_element()
    }

    fn render_chip(
        &self,
        task: &Task,
        kind: Chip,
        now: Date,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let tint = self.color_of(task);
        let is_done = task.is_done();
        let time = task.scheduled.time().filter(|_| kind != Chip::Side);
        let id = SharedString::from(format!("task-{}", task.path.display()));
        let text = if is_done { theme::MUTED } else { theme::TEXT };
        let chip = div()
            .id(id)
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded_sm()
            .border_l_2()
            .border_color(color(tint))
            .bg(theme::with_alpha(tint, if is_done { 0.08 } else { 0.2 }))
            .hover(|style| style.bg(theme::with_alpha(tint, 0.35)))
            .text_size(px(12.))
            .text_color(color(text))
            .px_1()
            .child(
                div()
                    .h(px(18.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.render_check(task, 12., cx))
                    .children(time.filter(|_| kind == Chip::Month(true)).map(|time| {
                        div()
                            .flex_none()
                            .text_color(color(theme::SUBTLE))
                            .child(clock(time))
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(is_done, |div| div.line_through())
                            .child(task.title.clone()),
                    )
                    .children(
                        task.problem()
                            .map(|_| icon("triangle-alert", 12., color(theme::GOLD))),
                    )
                    .children(task.due.date().filter(|_| !is_done).map(|due| {
                        let tint = if due < now {
                            theme::LOVE
                        } else {
                            theme::SUBTLE
                        };
                        icon("flag", 11., color(tint))
                    })),
            )
            .children(task.problem().filter(|_| kind == Chip::Side).map(|text| {
                div()
                    .pb_1()
                    .text_size(px(11.))
                    .text_color(color(theme::GOLD))
                    .child(text)
            }));
        self.interactive(chip, task, cx)
    }

    /// Deadline of a task on a day where the task itself is not.
    fn render_due(
        &self,
        task: &Task,
        now: Date,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_late = task.due.date().is_some_and(|due| due < now);
        let tint = color(if is_late { theme::LOVE } else { theme::GOLD });
        let path = task.path.clone();
        div()
            .id(SharedString::from(format!("due-{}", task.path.display())))
            .w_full()
            .h(px(18.))
            .px_1()
            .flex()
            .items_center()
            .gap_1()
            .rounded_sm()
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(tint)
            .hover(|style| style.bg(color(theme::OVERLAY)))
            .child(icon("flag", 11., tint))
            .child(div().min_w_0().truncate().child(task.title.clone()))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.edit(&path, window, cx);
            }))
    }

    /// Unfinished tasks whose deadline is on another day than their work.
    fn due_on(&self, date: Date) -> impl Iterator<Item = &Task> {
        self.shown().filter(move |task| {
            task.due.date() == Some(date) && task.scheduled.date() != Some(date) && !task.is_done()
        })
    }

    fn render_header(&self, now: Date, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mode = |label: &'static str, mode: Mode| {
            let is_active = self.mode == mode;
            div()
                .id(label)
                .px_2()
                .h(px(26.))
                .flex()
                .items_center()
                .rounded_md()
                .cursor_pointer()
                .text_color(color(if is_active {
                    theme::TEXT
                } else {
                    theme::SUBTLE
                }))
                .map(|div| {
                    if is_active {
                        div.bg(color(theme::HIGHLIGHT))
                    } else {
                        div.hover(|style| style.bg(color(theme::OVERLAY)))
                    }
                })
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.show(mode, cx)))
        };
        let arrow = |name: &'static str, by: i32| {
            div()
                .id(name)
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .hover(|style| style.bg(color(theme::OVERLAY)))
                .child(icon(name, 15., color(theme::SUBTLE)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.step(by, cx)))
        };
        let title = match self.mode {
            Mode::Month => calendar::month_title(self.date),
            Mode::Week => calendar::week_title(self.date),
            Mode::Kanban => String::new(),
        };
        let filter = |id: Option<String>, name: SharedString, tint: u32| {
            let is_hidden = self.hidden.contains(&id);
            let key = SharedString::from(format!("filter-{}", id.as_deref().unwrap_or("")));
            div()
                .id(key)
                .flex_none()
                .px_2()
                .h(px(24.))
                .flex()
                .items_center()
                .gap_1()
                .rounded_md()
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(color(theme::SUBTLE))
                .when(is_hidden, |div| div.opacity(0.4))
                .hover(|style| style.bg(color(theme::OVERLAY)))
                .child(div().size(px(8.)).rounded_full().bg(color(tint)))
                .child(name)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if !this.hidden.remove(&id) {
                        this.hidden.insert(id.clone());
                    }
                    cx.notify();
                }))
        };
        let mut filters: Vec<AnyElement> = Vec::new();
        if !self.categories.items.is_empty() {
            for category in &self.categories.items {
                let tint = theme::named_color(&category.color).unwrap_or(theme::BLUE);
                let name = category.name.clone().into();
                filters.push(filter(Some(category.id.clone()), name, tint).into_any_element());
            }
            filters.push(filter(None, "Bez kategorie".into(), theme::BLUE).into_any_element());
        }
        div()
            .flex_none()
            .min_h(px(HEADER))
            .px_2()
            .py_1()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(mode("Měsíc", Mode::Month))
            .child(mode("Týden", Mode::Week))
            .child(mode("Kanban", Mode::Kanban))
            .when(self.mode != Mode::Kanban, |div| {
                div.child(gpui::div().w(px(8.)))
                    .child(arrow("chevron-left", -1))
                    .child(ui::button("today", "Dnes").on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.date = now;
                            cx.notify();
                        },
                    )))
                    .child(arrow("chevron-right", 1))
                    .child(
                        gpui::div()
                            .px_2()
                            .font_weight(FontWeight::BOLD)
                            .child(title),
                    )
            })
            .child(div().flex_1())
            .child(ui::primary_button("new-task", "Nový úkol").on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.create(None, window, cx)),
            ))
            .children(filters)
            .child(
                div()
                    .id("categories")
                    .px_2()
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_md()
                    .cursor_pointer()
                    .text_color(color(theme::MUTED))
                    .hover(|style| style.bg(color(theme::OVERLAY)))
                    .child(icon("tag", 13., color(theme::MUTED)))
                    .when(self.categories.items.is_empty(), |div| {
                        div.child("Kategorie")
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.edit_categories(window, cx)
                    })),
            )
    }

    /// Tasks without a date, or with one that cannot be read.
    fn render_side(&self, now: Date, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_listed = |task: &&Task| match task.scheduled {
            When::At { .. } => matches!(task.due, When::Invalid(_)),
            When::None => !task.is_done() || task.problem().is_some(),
            When::Invalid(_) => true,
        };
        let tasks: Vec<Task> = self.shown().filter(is_listed).cloned().collect();
        let chips: Vec<_> = tasks
            .iter()
            .map(|task| self.render_chip(task, Chip::Side, now, cx))
            .collect();
        div()
            .id("unscheduled")
            .flex_none()
            .w(px(210.))
            .h_full()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .border_l_1()
            .border_color(color(theme::OVERLAY))
            .overflow_y_scroll()
            .drag_over::<Dragged>(|style, _, _, _| style.bg(color(theme::OVERLAY)))
            .on_drop(cx.listener(|this, dragged: &Dragged, _, cx| {
                this.slot = None;
                let movable = this.task(&dragged.path).is_some_and(|t| !t.recurring);
                if movable {
                    this.change(&dragged.path, vec![("scheduled", None)], cx);
                }
                cx.notify();
            }))
            .child(
                div()
                    .pb_1()
                    .text_color(color(theme::SUBTLE))
                    .child("Bez termínu"),
            )
            .when(chips.is_empty(), |div| {
                div.child(
                    gpui::div()
                        .text_size(px(12.))
                        .text_color(color(theme::MUTED))
                        .child("Sem přetáhni úkol, který zatím nemá mít den."),
                )
            })
            .children(chips)
    }
}

impl Render for Planner {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = today();
        if !cx.has_active_drag() {
            self.slot = None;
        }
        let size = window.viewport_size();
        let content = match self.mode {
            Mode::Month => self.render_month(now, size.width, cx).into_any_element(),
            Mode::Week => self.render_week(now, cx).into_any_element(),
            Mode::Kanban => self.render_kanban(now, cx).into_any_element(),
        };
        let has_side = self.mode != Mode::Kanban && size.width >= px(NARROW);
        div()
            // Letters belong to an open form.
            .key_context(if self.form.is_some() || self.category_form.is_some() {
                "PlannerForm"
            } else {
                "Planner"
            })
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &UndoTask, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &PreviousPeriod, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &NextPeriod, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Today, _, cx| {
                this.date = today();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Cancel, window, cx| {
                if cx.has_active_drag() {
                    cx.stop_active_drag(window);
                    this.slot = None;
                } else if this.form.is_some() || this.category_form.is_some() {
                    this.close_forms();
                    this.focus.focus(window, cx);
                } else {
                    cx.propagate();
                }
                cx.notify();
            }))
            .child(self.render_header(now, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(div().flex_1().min_w_0().h_full().child(content))
                    .when(has_side, |div| div.child(self.render_side(now, cx))),
            )
            .children(self.render_forms(cx))
    }
}
