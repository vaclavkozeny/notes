//! Kanban: columns by status.

use gpui::{AnyElement, ClickEvent, Context, SharedString, div, prelude::*, px};
use jiff::civil::Date;
use notes_core::calendar::{add_days, short_date};
use notes_core::tasks::{DONE, IN_PROGRESS, OPEN, Task};

use super::{Dragged, Planner, clock, priority_label, status_label};
use crate::theme::{self, color};
use crate::ui;

/// Older finished tasks are shown on demand.
const RECENT_DAYS: i32 = 30;

impl Planner {
    /// Known statuses and then all others found in tasks.
    pub(super) fn statuses(&self) -> Vec<String> {
        let mut statuses: Vec<String> = [OPEN, IN_PROGRESS, DONE].map(str::to_owned).into();
        let mut other: Vec<_> = (self.tasks.iter().map(|task| task.status.clone()))
            .filter(|status| !statuses.contains(status))
            .collect();
        other.sort();
        other.dedup();
        statuses.extend(other);
        statuses
    }

    /// Tasks of a column and the number of old ones that were left out.
    pub(super) fn column(&self, status: &str, now: Date) -> (Vec<&Task>, usize) {
        let limit = add_days(now, -RECENT_DAYS);
        let (shown, old): (Vec<_>, Vec<_>) = self
            .shown()
            .filter(|task| task.status == status)
            .partition(|task| {
                !task.is_done() || self.show_old || task.completed.is_some_and(|day| day >= limit)
            });
        (shown, old.len())
    }

    pub(super) fn render_kanban(
        &self,
        now: Date,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let columns: Vec<_> = self
            .statuses()
            .into_iter()
            .map(|status| self.render_status_column(status, now, cx))
            .collect();
        div()
            .id("kanban")
            .size_full()
            .p_2()
            .flex()
            .gap_2()
            .overflow_x_scroll()
            .children(columns)
    }

    fn render_status_column(
        &self,
        status: String,
        now: Date,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (tasks, old) = self.column(&status, now);
        let count = tasks.len();
        let cards: Vec<_> = tasks
            .into_iter()
            .map(|task| self.render_card(task, now, cx))
            .collect();
        let is_done = status == DONE;
        let old_button: Option<AnyElement> = if is_done && old > 0 {
            Some(
                ui::button("old", format!("Zobrazit starší ({old})"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.show_old = true;
                        cx.notify();
                    }))
                    .into_any_element(),
            )
        } else if is_done && self.show_old {
            Some(
                ui::button("old", "Skrýt starší")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.show_old = false;
                        cx.notify();
                    }))
                    .into_any_element(),
            )
        } else {
            None
        };
        div()
            .id(SharedString::from(format!("status-{status}")))
            .flex_1()
            .min_w(px(220.))
            .max_w(px(420.))
            .h_full()
            .flex()
            .flex_col()
            .rounded_lg()
            .bg(color(theme::SURFACE))
            .drag_over::<Dragged>(|style, _, _, _| style.bg(color(theme::OVERLAY)))
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .flex()
                    .gap_2()
                    .child(status_label(&status))
                    .child(
                        div()
                            .text_color(color(theme::MUTED))
                            .child(count.to_string()),
                    ),
            )
            .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                this.set_status(&dragged.path, &status, cx);
                cx.notify();
            }))
            .child(
                div()
                    .id("cards")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .overflow_y_scroll()
                    .children(cards)
                    .children(old_button),
            )
    }

    fn render_card(
        &self,
        task: &Task,
        now: Date,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tint = self.color_of(task);
        let is_late = task.is_late(now);
        let is_done = task.is_done();
        let date = task.scheduled.date().map(|date| {
            let time = task
                .scheduled
                .time()
                .map(|time| format!(" {}", clock(time)));
            short_date(date, now) + &time.unwrap_or_default()
        });
        let due = task.due.date().filter(|_| !is_done);
        let due = due.map(|due| format!("do {}", short_date(due, now)));
        let small = |text: SharedString, tint: u32| {
            div()
                .flex_none()
                .text_size(px(11.))
                .text_color(color(tint))
                .child(text)
        };
        let muted = if is_late { theme::LOVE } else { theme::SUBTLE };
        let priority = task
            .priority
            .as_deref()
            .filter(|p| *p != "none")
            .map(|priority| {
                let tint = if priority == "high" {
                    theme::GOLD
                } else {
                    theme::MUTED
                };
                small(priority_label(priority), tint)
            });
        let card = div()
            .id(SharedString::from(format!("task-{}", task.path.display())))
            .flex_none()
            .w_full()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .rounded_md()
            .border_l_4()
            .border_color(color(tint))
            .bg(if is_late {
                theme::with_alpha(theme::LOVE, 0.12)
            } else {
                color(theme::BASE)
            })
            .hover(|style| style.bg(color(theme::HIGHLIGHT)))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(div().pt(px(2.)).child(self.render_check(task, 14., cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(is_done, |div| {
                                div.line_through().text_color(color(theme::MUTED))
                            })
                            .child(task.title.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x_2()
                    .children(date.map(|date| small(date.into(), muted)))
                    .children(due.map(|due| small(due.into(), muted)))
                    .children(
                        self.category(task)
                            .map(|category| small(category.name.clone().into(), tint)),
                    )
                    .children(priority)
                    .children(
                        task.problem()
                            .map(|text| small(text.into(), theme::GOLD).flex_shrink(1.).min_w_0()),
                    ),
            );
        self.interactive(card, task, cx)
    }
}
