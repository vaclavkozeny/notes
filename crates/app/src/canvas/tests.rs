use std::cell::Cell;
use std::rc::Rc;

use drawing::format::empty_file;
use gpui::{Modifiers, MouseButton, MouseDownEvent, TestAppContext, VisualTestContext};
use notes_core::config::Config;

use super::*;
use crate::keymap;

fn open<'a>(raw: &str, cx: &'a mut TestAppContext) -> (Entity<Canvas>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        assert!(keymap::bind(&Config::default(), cx).is_empty());
    });
    let fonts = Fonts {
        text: "Inter".into(),
        code: "JetBrains Mono".into(),
        size: 13.,
        look: Default::default(),
    };
    let scene = Scene::parse(raw).unwrap();
    let (canvas, cx) = cx.add_window_view(|_, cx| Canvas::new(scene, fonts, cx));
    cx.update(|window, cx| canvas.focus_handle(cx).focus(window, cx));
    cx.run_until_parked();
    (canvas, cx)
}

fn drag(cx: &mut VisualTestContext, from: (f32, f32), to: (f32, f32), modifiers: Modifiers) {
    let place = |(x, y): (f32, f32)| gpui::point(px(x), px(y));
    cx.simulate_mouse_down(place(from), MouseButton::Left, modifiers);
    let middle = ((from.0 + to.0) / 2., (from.1 + to.1) / 2.);
    for p in [middle, to] {
        cx.simulate_mouse_move(place(p), MouseButton::Left, modifiers);
    }
    cx.simulate_mouse_up(place(to), MouseButton::Left, modifiers);
}

fn double_click(cx: &mut VisualTestContext, x: f32, y: f32) {
    let position = gpui::point(px(x), px(y));
    cx.simulate_event(MouseDownEvent {
        position,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::none());
}

#[gpui::test]
fn draw_connect_write_and_undo(cx: &mut TestAppContext) {
    let (canvas, cx) = open(&empty_file(), cx);
    let changes = Rc::new(Cell::new(0));
    let count = changes.clone();
    cx.update(|_, cx| {
        cx.subscribe(&canvas, move |_, event: &CanvasEvent, _| {
            if matches!(event, CanvasEvent::Changed) {
                count.set(count.get() + 1);
            }
        })
        .detach();
    });
    let none = Modifiers::none();
    cx.simulate_keystrokes("r");
    drag(cx, (100., 200.), (200., 260.), none);
    cx.simulate_keystrokes("o");
    drag(cx, (400., 200.), (500., 260.), none);
    cx.simulate_keystrokes("a");
    drag(cx, (205., 230.), (395., 230.), none);
    assert_eq!(changes.get(), 3);
    let line = |canvas: &Entity<Canvas>, cx: &mut VisualTestContext| {
        canvas.read_with(cx, |c, _| {
            c.scene.elements().find(|e| e.is_linear()).unwrap().clone()
        })
    };
    let arrow = line(&canvas, cx);
    assert!(arrow.start.is_some() && arrow.end.is_some());

    // The arrow follows its shape and the view stays where it was.
    let origin = canvas.read_with(cx, |c, _| c.origin);
    drag(cx, (100., 230.), (100., 330.), none);
    let moved = line(&canvas, cx);
    assert!(moved.points[0].y > arrow.points[0].y + 50.);
    assert_eq!(moved.start, arrow.start);
    assert_eq!(canvas.read_with(cx, |c, _| c.origin), origin);

    // Writing goes to the text and letters do not switch tools.
    double_click(cx, 150., 330.);
    cx.simulate_input("ahoj");
    cx.simulate_keystrokes("escape");
    canvas.read_with(cx, |c, _| {
        let text = c.scene.elements().find_map(|e| e.text.clone()).unwrap();
        assert_eq!(text.source, "ahoj");
        assert!(text.container.is_some());
        assert!(c.tool == Tool::Select && c.text.is_none());
    });

    // Text, move, arrow, ellipse, rectangle.
    let count =
        |cx: &mut VisualTestContext| canvas.read_with(cx, |c, _| c.scene.elements().count());
    assert_eq!(count(cx), 4);
    for left in [3, 3, 2, 1, 0] {
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(count(cx), left);
    }
    cx.simulate_keystrokes("ctrl-y ctrl-y");
    assert_eq!(count(cx), 2);
}

#[gpui::test]
fn lines_bend_by_their_middles(cx: &mut TestAppContext) {
    let (canvas, cx) = open(&empty_file(), cx);
    let none = Modifiers::none();
    canvas.update(cx, |c, cx| c.set_style(Change::Round(false), cx));
    cx.simulate_keystrokes("a");
    drag(cx, (100., 200.), (400., 200.), none);
    let points = |cx: &mut VisualTestContext| {
        canvas.read_with(cx, |c, _| {
            let line = c.scene.elements().next().unwrap();
            let from = line.points[0];
            let points = line.points.iter().map(|p| *p - from);
            points
                .map(|p| (p.x.round(), p.y.round()))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(points(cx), [(0., 0.), (300., 0.)]);
    drag(cx, (250., 200.), (250., 300.), none);
    assert_eq!(points(cx), [(0., 0.), (150., 100.), (300., 0.)]);
    // Shift makes a right angle.
    drag(cx, (250., 300.), (390., 290.), Modifiers::shift());
    assert_eq!(points(cx).len(), 3);
    cx.simulate_keystrokes("ctrl-z");
    drag(cx, (175., 250.), (110., 300.), Modifiers::shift());
    assert_eq!(points(cx), [(0., 0.), (0., 100.), (150., 100.), (300., 0.)]);
    // A click does not change anything, a double click removes the point.
    drag(cx, (250., 300.), (250., 300.), none);
    assert_eq!(points(cx).len(), 4);
    double_click(cx, 250., 300.);
    assert_eq!(points(cx), [(0., 0.), (0., 100.), (300., 0.)]);
    // Straightened by hand.
    drag(cx, (100., 300.), (200., 201.), none);
    assert_eq!(points(cx), [(0., 0.), (300., 0.)]);
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(points(cx).len(), 4);
    // Curves are bent by places on the curve.
    canvas.update(cx, |c, cx| c.set_style(Change::Round(true), cx));
    let knobs = canvas.read_with(cx, |c, _| {
        let knobs = c.knobs().into_iter();
        knobs
            .map(|(knob, p)| (knob, c.to_screen(p)))
            .collect::<Vec<_>>()
    });
    let (_, middle) = knobs.iter().find(|(k, _)| *k == Knob::Middle(2)).unwrap();
    let from = (f32::from(middle.x), f32::from(middle.y));
    drag(cx, from, (from.0 + 40., from.1 + 60.), none);
    assert_eq!(points(cx).len(), 5);
}

#[gpui::test]
fn control_does_not_attach_and_escape_cancels(cx: &mut TestAppContext) {
    let (canvas, cx) = open(&empty_file(), cx);
    cx.simulate_keystrokes("r");
    drag(cx, (100., 200.), (200., 260.), Modifiers::none());
    cx.simulate_keystrokes("l");
    drag(cx, (205., 230.), (395., 230.), Modifiers::control());
    let content = |cx: &mut VisualTestContext| {
        canvas.read_with(cx, |c, _| {
            assert!(c.scene.elements().all(|e| e.start.is_none()));
            c.content().to_text().unwrap()
        })
    };
    let before = content(cx);
    let place = |x: f32| gpui::point(px(x), px(230.));
    let none = Modifiers::none();
    cx.simulate_mouse_down(place(100.), MouseButton::Left, none);
    cx.simulate_mouse_move(place(300.), MouseButton::Left, none);
    assert_ne!(content(cx), before);
    cx.simulate_keystrokes("escape");
    assert_eq!(content(cx), before);
}
