//! Movement and editing in live preview, without a real window.

use gpui::{Entity, TestAppContext, VisualTestContext};
use notes_core::config::Config;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{Config as Cases, TestRunner};

use super::*;

const NOTE: &str = "\
# Nadpis **tučně**
Text **tučný *obojí* ž** a `kód` $x^2$ [[N|odkaz]] [web](http://x.cz) ![[a.png]] \\* konec

$$
\\frac{1}{2}
$$
- [ ] úkol
- [x] hotovo
\t- odrážka
> [!tip]- Sbalený
> skryté 😀
> > [!note]
> > hlouběji

> citace
```rust
fn main() {}
```
---
| a | b |
konec";

fn open<'a>(text: &str, cx: &'a mut TestAppContext) -> (Entity<Editor>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        crate::keymap::bind(&Config::default(), cx);
    });
    let fonts = Fonts {
        text: "Inter".into(),
        code: "JetBrains Mono".into(),
        size: 16.,
    };
    let text = text.to_owned();
    let (editor, cx) = cx.add_window_view(|_, cx| {
        Editor::note(text, "/v/a.md".into(), true, fonts, Rc::default(), cx)
    });
    editor.update_in(cx, |editor, window, cx| {
        editor.focus.clone().focus(window, cx)
    });
    cx.run_until_parked();
    (editor, cx)
}

fn head(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> usize {
    editor.read_with(cx, |editor, _| editor.selection.head)
}

fn place(editor: &Entity<Editor>, offset: usize, cx: &mut VisualTestContext) {
    editor.update(cx, |editor, cx| editor.move_to(offset, false, cx));
    cx.run_until_parked();
}

/// The cursor is on the screen and not in anything hidden or folded.
fn check_visible(editor: &Entity<Editor>, cx: &mut VisualTestContext) {
    editor.read_with(cx, |editor, _| {
        let head = editor.selection.head;
        let line = editor.buffer.line_of(head);
        let visible = editor.visible.iter().find(|visible| visible.line == line);
        let visible = visible.expect("the cursor line is on the screen");
        assert!(visible.layout.height > px(0.), "folded at {head}");
        let inside = head - visible.start;
        for fragment in visible.layout.rows.iter().flat_map(|row| &row.fragments) {
            let covered = fragment.source.start < inside && inside < fragment.source.end;
            assert!(
                !covered || matches!(fragment.content, layout::Content::Text(_)),
                "inside of a drawn element at {head}"
            );
        }
    });
}

#[gpui::test]
fn arrows_visit_every_character(cx: &mut TestAppContext) {
    let (editor, cx) = open(NOTE, cx);
    let mut expected: Vec<_> = {
        use unicode_segmentation::UnicodeSegmentation;
        NOTE.grapheme_indices(true).map(|(ix, _)| ix).collect()
    };
    expected.push(NOTE.len());
    for offset in &expected {
        assert_eq!(head(&editor, cx), *offset);
        check_visible(&editor, cx);
        cx.simulate_keystrokes("right");
    }
    for offset in expected.iter().rev() {
        assert_eq!(head(&editor, cx), *offset);
        check_visible(&editor, cx);
        cx.simulate_keystrokes("left");
    }
}

#[gpui::test]
fn vertical_movement_never_gets_stuck(cx: &mut TestAppContext) {
    let (editor, cx) = open(NOTE, cx);
    for (key, end) in [("down", NOTE.len()), ("up", 0)] {
        let mut steps = 0;
        while head(&editor, cx) != end {
            let before = head(&editor, cx);
            cx.simulate_keystrokes(key);
            let after = head(&editor, cx);
            assert!(
                if end == 0 {
                    after < before
                } else {
                    after > before
                },
                "{key} at {before}"
            );
            check_visible(&editor, cx);
            steps += 1;
            assert!(steps < 100);
        }
        // Folded and rendered blocks open instead of being skipped.
        assert!(steps >= NOTE.lines().count() - 1, "{steps}");
    }
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.text().to_owned()),
        NOTE
    );
}

#[gpui::test]
fn folding_and_math_take_space_only_when_shown(cx: &mut TestAppContext) {
    let (editor, cx) = open(NOTE, cx);
    let heights = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| {
            let lines = editor.visible.iter();
            lines
                .map(|line| line.layout.height > px(0.))
                .collect::<Vec<_>>()
        })
    };
    let shown = heights(cx);
    assert_eq!(shown[3..6], [true, false, false]);
    assert_eq!(shown[9..13], [true, false, false, false]);
    place(&editor, NOTE.find("frac").unwrap(), cx);
    assert_eq!(heights(cx)[3..6], [true, true, true]);
    place(&editor, NOTE.find("skryté").unwrap(), cx);
    let shown = heights(cx);
    assert_eq!(shown[3..6], [true, false, false]);
    assert_eq!(shown[9..13], [true, true, true, true]);
}

#[gpui::test]
fn formatting_can_be_undone(cx: &mut TestAppContext) {
    let (editor, cx) = open("jedno slovo", cx);
    let text = |cx: &mut VisualTestContext| editor.read_with(cx, |e, _| e.text().to_owned());
    cx.simulate_keystrokes("end ctrl-b");
    assert_eq!(text(cx), "jedno **slovo**");
    cx.simulate_keystrokes("ctrl-i");
    assert_eq!(text(cx), "jedno ***slovo***");
    cx.simulate_keystrokes("ctrl-b");
    assert_eq!(text(cx), "jedno *slovo*");
    cx.simulate_keystrokes("ctrl-i");
    assert_eq!(text(cx), "jedno slovo");
    assert_eq!(head(&editor, cx), "jedno slovo".len());
    cx.simulate_keystrokes("shift-home ctrl-k");
    assert_eq!(text(cx), "[jedno slovo]()");
    cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z ctrl-z ctrl-z");
    assert_eq!(text(cx), "jedno slovo");
}

#[gpui::test]
fn callout_names_are_offered(cx: &mut TestAppContext) {
    let (editor, cx) = open("", cx);
    let text = |cx: &mut VisualTestContext| editor.read_with(cx, |e, _| e.text().to_owned());
    cx.simulate_input("> [!ca");
    cx.simulate_keystrokes("down enter");
    assert_eq!(text(cx), "> [!caution] ");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(cx), "> [!ca");
    // Without a confirmation nothing changes.
    cx.simulate_input("u");
    cx.simulate_keystrokes("escape enter");
    assert_eq!(text(cx), "> [!cau\n> ");
}

#[gpui::test]
fn random_editing_keeps_undo_and_cursor(cx: &mut TestAppContext) {
    let (editor, cx) = open(NOTE, cx);
    let step = prop_oneof![
        prop::sample::select(vec![
            "left",
            "right",
            "up",
            "down",
            "end",
            "home",
            "enter",
            "backspace",
            "delete",
            "tab",
            "ctrl-b",
            "ctrl-k",
            "shift-down",
            "shift-left",
            "ctrl-right",
            "pagedown",
        ])
        .prop_map(|key| (key.to_owned(), true)),
        prop::sample::select(vec!["$", "**", "[[", "> ", "```", "č", "{", "}", "_", "x "])
            .prop_map(|text| (text.to_owned(), false)),
    ];
    let mut runner = TestRunner::new_with_rng(
        Cases::with_cases(24),
        proptest::test_runner::TestRng::deterministic_rng(
            proptest::test_runner::RngAlgorithm::ChaCha,
        ),
    );
    let steps = prop::collection::vec(step, 1..40);
    let cases: Vec<_> = (0..24)
        .map(|_| steps.new_tree(&mut runner).unwrap().current())
        .collect();
    for steps in cases {
        for (step, is_key) in &steps {
            if *is_key {
                cx.simulate_keystrokes(step);
            } else {
                cx.simulate_input(step);
            }
            check_visible(&editor, cx);
        }
        editor.update(cx, |editor, cx| {
            while let Some(selection) = editor.buffer.undo() {
                editor.history(Some(selection), cx);
            }
            assert_eq!(editor.text(), NOTE);
        });
        cx.run_until_parked();
    }
}
