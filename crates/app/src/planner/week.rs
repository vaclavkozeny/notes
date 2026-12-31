//! Week with an axis of hours.

use std::path::PathBuf;

use gpui::{
    ClickEvent, Context, DragMoveEvent, Empty, FontWeight, Pixels, SharedString, Window, canvas,
    div, point, prelude::*, px,
};
use jiff::ZonedDateTime;
use jiff::civil::Date;
use notes_core::calendar::{self, DAY_MINUTES, STEP, WEEKDAYS, minutes, snap, time_of};
use notes_core::tasks::Task;

use super::{Chip, Dragged, Planner, Slot, clock};
use crate::theme::{self, color};

const HOUR: f32 = 44.;
const GUTTER: f32 = 48.;
/// Shown when the week is opened.
const FIRST_HOUR: f32 = 7.;
/// Shorter tasks would not be readable.
const MIN_HEIGHT: f32 = 20.;

/// The bottom edge of a task.
#[derive(Clone)]
struct Edge {
    path: PathBuf,
    date: Date,
    start: u32,
}

fn height_of(minutes: u32) -> f32 {
    minutes as f32 / 60. * HOUR
}

impl Planner {
    /// Minutes from midnight at a height on the screen.
    fn minutes_at(&self, y: Pixels) -> f32 {
        f32::from(y - self.midnight.get()) / HOUR * 60.
    }

    fn slot_of(&self, date: Date, dragged: &Dragged, y: Pixels) -> Slot {
        Slot {
            date,
            start: snap(self.minutes_at(y - dragged.grab.get())),
            length: dragged.length,
        }
    }

    fn resized(&self, edge: &Edge, y: Pixels) -> Slot {
        let end = (self.minutes_at(y) / STEP as f32).round().max(0.) as u32 * STEP;
        Slot {
            date: edge.date,
            start: edge.start,
            length: end.min(DAY_MINUTES).saturating_sub(edge.start).max(STEP),
        }
    }

    fn set_slot(&mut self, slot: Slot, cx: &mut Context<Self>) {
        if self.slot != Some(slot) {
            self.slot = Some(slot);
            cx.notify();
        }
    }

    pub(super) fn render_week(
        &mut self,
        now: Date,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        if !self.hours_shown {
            self.hours_shown = true;
            self.hours.set_offset(point(px(0.), px(-FIRST_HOUR * HOUR)));
        }
        let monday = calendar::monday(self.date);
        let days: Vec<Date> = (0..7).map(|day| calendar::add_days(monday, day)).collect();
        let names = days.iter().enumerate().map(|(ix, day)| {
            let is_today = *day == now;
            div()
                .flex_1()
                .min_w_0()
                .px_1()
                .truncate()
                .text_color(color(if is_today {
                    theme::ACCENT
                } else {
                    theme::SUBTLE
                }))
                .when(is_today, |div| div.font_weight(FontWeight::BOLD))
                .child(format!("{} {}.", WEEKDAYS[ix], day.day()))
        });
        let names: Vec<_> = names.collect();
        let all_day: Vec<_> = days
            .iter()
            .map(|day| self.render_all_day(*day, now, cx))
            .collect();
        let columns: Vec<_> = days
            .iter()
            .map(|day| self.render_column(*day, now, cx))
            .collect();
        let midnight = self.midnight.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(px(24.))
                    .flex()
                    .child(div().flex_none().w(px(GUTTER)))
                    .children(names),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .border_b_1()
                    .border_color(color(theme::HIGHLIGHT))
                    .child(
                        div()
                            .flex_none()
                            .w(px(GUTTER))
                            .text_size(px(10.))
                            .text_color(color(theme::MUTED))
                            .child("celý den"),
                    )
                    .children(all_day),
            )
            .child(
                div()
                    .id("hours")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.hours)
                    .child(
                        div()
                            .relative()
                            .flex()
                            .h(px(24. * HOUR))
                            .child(
                                canvas(
                                    move |bounds, _, _| midnight.set(bounds.origin.y),
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            .children((0..24).map(|hour| {
                                div()
                                    .absolute()
                                    .top(px(hour as f32 * HOUR))
                                    .left_0()
                                    .right_0()
                                    .border_t_1()
                                    .border_color(color(theme::OVERLAY))
                                    .child(
                                        div()
                                            .pl_1()
                                            .text_size(px(11.))
                                            .text_color(color(theme::MUTED))
                                            .child(format!("{hour}:00")),
                                    )
                            }))
                            .child(div().flex_none().w(px(GUTTER)))
                            .children(columns),
                    ),
            )
    }

    fn render_all_day(
        &self,
        day: Date,
        now: Date,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tasks: Vec<&Task> = self
            .shown()
            .filter(|t| t.scheduled.date() == Some(day) && t.scheduled.time().is_none())
            .collect();
        let due: Vec<_> = self
            .due_on(day)
            .map(|task| self.render_due(task, now, cx))
            .collect();
        let chips: Vec<_> = tasks
            .iter()
            .map(|task| self.render_chip(task, Chip::AllDay, now, cx))
            .collect();
        div()
            .id(SharedString::from(format!("all-day-{day}")))
            .flex_1()
            .min_w_0()
            .min_h(px(30.))
            .max_h(px(130.))
            .overflow_y_scroll()
            .px(px(2.))
            .pb_1()
            .flex()
            .flex_col()
            .gap(px(2.))
            .border_l_1()
            .border_color(color(theme::OVERLAY))
            .drag_over::<Dragged>(|style, _, _, _| style.bg(color(theme::OVERLAY)))
            .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                this.move_task(&dragged.path, day, |_| None, cx);
            }))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.create(Some((day, None)), window, cx)
            }))
            .children(due)
            .children(chips)
    }

    fn render_column(
        &self,
        day: Date,
        now: Date,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tasks: Vec<(&Task, u32, u32)> = self
            .shown()
            .filter(|task| task.scheduled.date() == Some(day))
            .filter_map(|task| {
                let start = minutes(task.scheduled.time()?);
                // A task over midnight is cut at the end of the day.
                Some((task, start, (start + task.length()).min(DAY_MINUTES)))
            })
            .collect();
        // Short tasks take more place than time.
        let shortest = (MIN_HEIGHT / HOUR * 60.) as u32;
        let intervals: Vec<_> = tasks
            .iter()
            .map(|(_, start, end)| (*start, (*end).max(start + shortest)))
            .collect();
        let lanes = calendar::lanes(&intervals);
        let chips: Vec<_> = tasks
            .iter()
            .zip(lanes)
            .map(|((task, start, end), (lane, count))| {
                let edge = Edge {
                    path: task.path.clone(),
                    date: day,
                    start: *start,
                };
                let time = format!("{} – {}", clock(time_of(*start)), clock_end(*end));
                let height = height_of(end - start).max(MIN_HEIGHT);
                div()
                    .absolute()
                    .top(px(height_of(*start)))
                    .left(gpui::relative(lane as f32 / count as f32))
                    .w(gpui::relative(1. / count as f32))
                    .h(px(height))
                    .p(px(1.))
                    .child(
                        self.render_chip(task, Chip::Hours, now, cx)
                            .h_full()
                            .relative()
                            .when(height > 36., |div| {
                                div.child(
                                    gpui::div()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(color(theme::SUBTLE))
                                        .child(time),
                                )
                            })
                            .when(!task.recurring, |div| {
                                div.child(
                                    gpui::div()
                                        .id("edge")
                                        .absolute()
                                        .bottom_0()
                                        .left_0()
                                        .right_0()
                                        .h(px(6.))
                                        .cursor_ns_resize()
                                        .on_drag(edge, |_, _, _, cx| cx.new(|_| Empty)),
                                )
                            }),
                    )
            })
            .collect();
        let slot = self.slot.filter(|slot| slot.date == day).map(|slot| {
            let end = (slot.start + slot.length).min(DAY_MINUTES);
            div()
                .absolute()
                .top(px(height_of(slot.start)))
                .left_0()
                .right_0()
                .h(px(height_of(end - slot.start)))
                .px_1()
                .rounded_sm()
                .border_1()
                .border_color(color(theme::ACCENT))
                .bg(theme::with_alpha(theme::ACCENT, 0.15))
                .text_size(px(11.))
                .child(format!(
                    "{} – {}",
                    clock(time_of(slot.start)),
                    clock_end(end)
                ))
        });
        let current = (day == now).then(|| {
            div()
                .absolute()
                .top(px(height_of(minutes(ZonedDateTime::now().time()))))
                .left_0()
                .right_0()
                .h(px(2.))
                .bg(color(theme::LOVE))
        });
        div()
            .id(SharedString::from(format!("hours-{day}")))
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .border_l_1()
            .border_color(color(theme::OVERLAY))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                // The half hour under the mouse.
                let start = this.minutes_at(event.position().y).max(0.) as u32 / 30 * 30;
                this.create(Some((day, Some(time_of(start)))), window, cx)
            }))
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Dragged>, _, cx| {
                    let mouse = event.event.position;
                    if event.bounds.contains(&mouse) && this.hours.bounds().contains(&mouse) {
                        let slot = this.slot_of(day, event.drag(cx), mouse.y);
                        this.set_slot(slot, cx);
                    } else if this.slot.is_some_and(|slot| slot.date == day) {
                        this.slot = None;
                        cx.notify();
                    }
                }),
            )
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Edge>, _, cx| {
                    let edge = event.drag(cx).clone();
                    if edge.date == day {
                        let slot = this.resized(&edge, event.event.position.y);
                        this.set_slot(slot, cx);
                    }
                }),
            )
            .on_drop(
                cx.listener(move |this, dragged: &Dragged, window: &mut Window, cx| {
                    let slot = this.slot_of(day, dragged, window.mouse_position().y);
                    this.move_task(&dragged.path, day, |_| Some(time_of(slot.start)), cx);
                }),
            )
            .on_drop(
                cx.listener(move |this, edge: &Edge, window: &mut Window, cx| {
                    let slot = this.resized(edge, window.mouse_position().y);
                    this.slot = None;
                    let length = Some(slot.length.to_string());
                    this.change(&edge.path, vec![("timeEstimate", length)], cx);
                    cx.notify();
                }),
            )
            .children(chips)
            .children(slot)
            .children(current)
    }
}

fn clock_end(minutes: u32) -> String {
    if minutes >= DAY_MINUTES {
        "24:00".into()
    } else {
        clock(time_of(minutes))
    }
}
