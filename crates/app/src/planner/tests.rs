use std::cell::RefCell;

use gpui::{Entity, TestAppContext, VisualTestContext};
use jiff::civil::date;
use notes_core::config::Config;

use super::*;
use crate::keymap;

type Events = Rc<RefCell<Vec<PlannerEvent>>>;

fn task(name: &str, properties: &str) -> Task {
    let text = format!("---\ntags: [task]\n{properties}\n---\n");
    Task::parse(Path::new(&format!("/v/{name}.md")), &text).unwrap()
}

fn open(
    tasks: Vec<Task>,
    cx: &mut TestAppContext,
) -> (Entity<Planner>, Events, &mut VisualTestContext) {
    cx.update(|cx| {
        assert!(keymap::bind(&Config::default(), cx).is_empty());
    });
    let fonts = Fonts {
        text: "Inter".into(),
        code: "JetBrains Mono".into(),
        size: 13.,
        look: Default::default(),
    };
    let (planner, cx) = cx.add_window_view(|_, cx| Planner::new(fonts, cx));
    let events = Events::default();
    let log = events.clone();
    cx.update(|window, cx| {
        cx.subscribe(&planner, move |_, event: &PlannerEvent, _| {
            log.borrow_mut().push(event.clone())
        })
        .detach();
        planner.update(cx, |planner, cx| {
            planner.visible = true;
            planner.set_tasks(tasks, 0, cx);
            planner.focus.focus(window, cx);
        });
    });
    cx.run_until_parked();
    (planner, events, cx)
}

/// Fields of the last requested write.
fn written(events: &Events) -> Vec<(&'static str, Option<String>)> {
    match events.borrow().last() {
        Some(PlannerEvent::Job(Job::Write(_, fields))) => fields.clone(),
        _ => panic!("nothing was written"),
    }
}

#[gpui::test]
fn moves_show_at_once_and_old_scans_are_ignored(cx: &mut TestAppContext) {
    let before = vec![task("a", "scheduled: 2026-11-04T10:00\nstatus: open")];
    let (planner, events, cx) = open(before.clone(), cx);
    let path = Path::new("/v/a.md");
    let new = date(2026, 11, 6);
    planner.update(cx, |planner, cx| {
        planner.move_task(path, new, |task| task.scheduled.time(), cx);
        assert_eq!(planner.tasks[0].scheduled.date(), Some(new));
        // A scan from before the change.
        planner.set_tasks(before.clone(), 0, cx);
        assert_eq!(planner.tasks[0].scheduled.date(), Some(new));
        planner.finished(false, None);
        planner.set_tasks(before.clone(), 1, cx);
        assert_eq!(planner.tasks[0].scheduled.date(), Some(new));
        // The file says something else after all.
        planner.set_tasks(before.clone(), planner.epoch(), cx);
        assert_eq!(planner.tasks, before);
    });
    let expected = vec![("scheduled", Some("2026-11-06T10:00".to_owned()))];
    assert_eq!(written(&events), expected);
}

#[gpui::test]
fn recurring_tasks_stay(cx: &mut TestAppContext) {
    let tasks = vec![task("a", "scheduled: 2026-11-04\nrecurrence: FREQ=DAILY")];
    let (planner, events, cx) = open(tasks.clone(), cx);
    planner.update(cx, |planner, cx| {
        let path = Path::new("/v/a.md");
        planner.move_task(path, date(2026, 11, 6), |_| None, cx);
        planner.set_status(path, DONE, cx);
        assert_eq!(planner.tasks, tasks);
    });
    assert!(events.borrow().is_empty());
}

#[gpui::test]
fn kanban_columns(cx: &mut TestAppContext) {
    let tasks = vec![
        task("bez", "priority: high"),
        task("pozdeji", "scheduled: 2026-12-30"),
        task("nizka", "scheduled: 2026-12-29\npriority: low"),
        task("vysoka", "scheduled: 2026-12-29\npriority: high"),
        task("ceka", "status: čeká"),
        task("nova", "status: done\ncompletedDate: 2026-12-01"),
        task("stara", "status: done\ncompletedDate: 2026-11-01"),
        task("nevim", "status: done"),
    ];
    let (planner, _, cx) = open(tasks, cx);
    planner.update(cx, |planner, _| {
        let now = date(2026, 12, 29);
        assert_eq!(planner.statuses(), ["open", "in-progress", "done", "čeká"]);
        let titles = |planner: &Planner, status: &str| {
            let (tasks, old) = planner.column(status, now);
            (
                tasks.iter().map(|t| t.title.clone()).collect::<Vec<_>>(),
                old,
            )
        };
        let (open, _) = titles(planner, OPEN);
        assert_eq!(open, ["vysoka", "nizka", "pozdeji", "bez"]);
        assert_eq!(titles(planner, DONE), (vec!["nova".to_owned()], 2));
        planner.show_old = true;
        assert_eq!(titles(planner, DONE).0.len(), 3);
        planner.hidden.insert(None);
        assert_eq!(titles(planner, OPEN).0.len(), 0);
    });
}

#[gpui::test]
fn form_writes_only_changes(cx: &mut TestAppContext) {
    let tasks = vec![
        task("a", "scheduled: brzy\nstatus: čeká\npriority: high"),
        task(
            "b",
            "title: Dlouhý název\nscheduled: 2026-11-04T10:00:00\ntimeEstimate: 30",
        ),
    ];
    let (planner, events, cx) = open(tasks, cx);
    let edit = |path: &str, cx: &mut VisualTestContext| {
        planner.update_in(cx, |planner, window, cx| {
            planner.edit(Path::new(path), window, cx)
        });
        cx.run_until_parked();
    };
    // Nothing changed: the unreadable date stays and nothing is written.
    edit("/v/a.md", cx);
    cx.simulate_keystrokes("enter");
    assert!(events.borrow().is_empty());

    edit("/v/b.md", cx);
    cx.simulate_input("Jiný");
    cx.simulate_keystrokes("tab ctrl-a");
    cx.simulate_input("24. 12. 2026");
    cx.simulate_keystrokes("enter");
    let expected = vec![
        ("title", Some("Jiný".to_owned())),
        ("scheduled", Some("2026-12-24T10:00:00".to_owned())),
    ];
    assert_eq!(written(&events), expected);

    // A mistake keeps the form open.
    edit("/v/b.md", cx);
    cx.simulate_keystrokes("tab ctrl-a");
    cx.simulate_input("někdy");
    cx.simulate_keystrokes("enter");
    assert!(planner.read_with(cx, |planner, _| planner.form.is_some()));
    cx.simulate_keystrokes("escape");
    assert!(planner.read_with(cx, |planner, _| planner.form.is_none()));
    assert_eq!(events.borrow().len(), 1);

    // The title of the first task is its file name.
    edit("/v/a.md", cx);
    cx.simulate_input("Nový");
    cx.simulate_keystrokes("enter");
    let events = events.borrow();
    let Some(PlannerEvent::Rename { title, .. }) = events.last() else {
        panic!("the file was not renamed");
    };
    assert_eq!(title, "Nový");
}

#[gpui::test]
fn new_task_from_the_calendar(cx: &mut TestAppContext) {
    let (planner, events, cx) = open(Vec::new(), cx);
    planner.update_in(cx, |planner, window, cx| {
        let at = (date(2026, 12, 30), Some(Time::constant(9, 30, 0, 0)));
        planner.create(Some(at), window, cx)
    });
    cx.run_until_parked();
    cx.simulate_input("test");
    cx.simulate_keystrokes("enter");
    let events = events.borrow();
    let Some(PlannerEvent::Create { title, fields }) = events.last() else {
        panic!("no task was created");
    };
    assert_eq!(title, "test");
    let expected: Fields = vec![
        ("status", Some("open".into())),
        ("priority", Some("normal".into())),
        ("scheduled", Some("2026-12-30T09:30".into())),
    ];
    assert_eq!(*fields, expected);
}

#[gpui::test]
fn letters_in_a_form_are_not_shortcuts(cx: &mut TestAppContext) {
    let (planner, _, cx) = open(Vec::new(), cx);
    let shown = |cx: &mut VisualTestContext| planner.read_with(cx, |planner, _| planner.date);
    let start = shown(cx);
    cx.simulate_keystrokes("right");
    assert_ne!(shown(cx), start);
    cx.simulate_keystrokes("t");
    assert_eq!(shown(cx), start);
    planner.update_in(cx, |planner, window, cx| planner.create(None, window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("right left");
    cx.simulate_input("t");
    planner.read_with(cx, |planner, _| assert!(planner.form.is_some()));
    assert_eq!(shown(cx), start);
}
