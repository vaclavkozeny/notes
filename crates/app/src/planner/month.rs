//! Month: weeks from Monday, tasks as short lines.

use gpui::{ClickEvent, Context, FontWeight, Pixels, SharedString, canvas, div, prelude::*, px};
use jiff::civil::Date;
use notes_core::calendar::{self, WEEKDAYS};
use notes_core::tasks::Task;

use super::{Chip, Dragged, Mode, Planner};
use crate::theme::{self, color};

const NAMES: f32 = 24.;
const DAY_NUMBER: f32 = 24.;
const LINE: f32 = 20.;
/// In narrower windows a time would leave no place for the title.
const WIDE: f32 = 1300.;

impl Planner {
    pub(super) fn render_month(
        &self,
        now: Date,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let days = calendar::month_days(self.date);
        let weeks = days.len() / 7;
        let cell = f32::from(self.weeks_height.get()) / weeks as f32;
        let fits = (((cell - DAY_NUMBER) / LINE) as usize).max(1);
        let height = self.weeks_height.clone();
        let has_time = f32::from(width) > WIDE;
        let rows: Vec<_> = days
            .chunks(7)
            .map(|week| {
                div().flex_1().min_h_0().flex().children(
                    week.iter()
                        .map(|day| self.render_day(*day, (fits, has_time), now, cx)),
                )
            })
            .collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(px(NAMES))
                    .flex()
                    .text_color(color(theme::MUTED))
                    .children(WEEKDAYS.map(|name| div().flex_1().min_w_0().px_2().child(name))),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                if height.replace(bounds.size.height) != bounds.size.height {
                                    window.on_next_frame(|window, _| window.refresh());
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .children(rows),
            )
    }

    fn render_day(
        &self,
        day: Date,
        (fits, has_time): (usize, bool),
        now: Date,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tasks: Vec<&Task> = self
            .shown()
            .filter(|task| task.scheduled.date() == Some(day))
            .collect();
        let due: Vec<&Task> = self.due_on(day).collect();
        let count = tasks.len() + due.len();
        // The last line says how many are hidden.
        let shown = if count > fits { fits - 1 } else { count };
        let mut lines: Vec<_> = Vec::new();
        for task in due.iter().take(shown) {
            lines.push(self.render_due(task, now, cx).into_any_element());
        }
        for task in tasks.iter().take(shown.saturating_sub(due.len())) {
            let chip = self.render_chip(task, Chip::Month(has_time), now, cx);
            lines.push(chip.into_any_element());
        }
        let is_other = day.month() != self.date.month();
        let is_today = day == now;
        div()
            .id(SharedString::from(format!("day-{day}")))
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .px_1()
            .flex()
            .flex_col()
            .gap(px(2.))
            .border_t_1()
            .border_r_1()
            .border_color(color(theme::OVERLAY))
            .when(is_other, |div| div.opacity(0.5))
            .drag_over::<Dragged>(|style, _, _, _| style.bg(color(theme::OVERLAY)))
            .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                this.move_task(&dragged.path, day, |task| task.scheduled.time(), cx);
            }))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.create(Some((day, None)), window, cx)
            }))
            .child(
                div()
                    .flex_none()
                    .h(px(DAY_NUMBER - 2.))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .min_w(px(20.))
                            .h(px(20.))
                            .px_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .text_size(px(12.))
                            .text_color(color(theme::SUBTLE))
                            .when(is_today, |div| {
                                div.bg(color(theme::ACCENT))
                                    .text_color(color(theme::BASE))
                                    .font_weight(FontWeight::BOLD)
                            })
                            .child(day.day().to_string()),
                    ),
            )
            .children(lines)
            .when(count > shown, |div| {
                div.child(
                    gpui::div()
                        .id("more")
                        .px_1()
                        .h(px(18.))
                        .rounded_sm()
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(color(theme::SUBTLE))
                        .hover(|style| style.bg(color(theme::OVERLAY)))
                        .child(format!("+{} další", count - shown))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.date = day;
                            this.show(Mode::Week, cx);
                        })),
                )
            })
    }
}
