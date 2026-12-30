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
|---|--:|
| **x** | $a \\| b$ [[N\\|odkaz]] |
| dlouhá buňka |

konec";

fn open<'a>(text: &str, cx: &'a mut TestAppContext) -> (Entity<Editor>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        crate::keymap::bind(&Config::default(), cx);
    });
    let fonts = Fonts {
        text: "Inter".into(),
        code: "JetBrains Mono".into(),
        size: 16.,
        look: Default::default(),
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
        for fragment in visible
            .layout
            .parts()
            .flatten()
            .flat_map(|row| &row.fragments)
        {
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
    // Pipes and dashes of the table are not seen; its last line is not whole.
    let table = NOTE.find("| a |").unwrap()..NOTE.find("| dlouhá").unwrap();
    let row = NOTE.find("| **x**").unwrap();
    let cells = |line: usize, text: &str| {
        let cells = markdown::table::cells(text, 0).into_iter();
        cells.map(move |cell| line + cell.content.start..=line + cell.content.end)
    };
    let seen: Vec<_> = cells(table.start, "| a | b |")
        .chain(cells(row, NOTE[row..].lines().next().unwrap()))
        .collect();
    expected.retain(|at| !table.contains(at) || seen.iter().any(|cell| cell.contains(at)));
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
        assert!(steps >= NOTE.lines().count() - 2, "{steps}");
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
fn tables_have_aligned_columns(cx: &mut TestAppContext) {
    let text = "úvod\n| a | číslo |\n|:-:|--:|\n| **tučně** | 1 |\n| x |\nkonec";
    let text = text.replace("\nkonec", "\n\nkonec");
    let (editor, cx) = open(&text, cx);
    editor.read_with(cx, |editor, _| {
        let layouts: Vec<_> = editor.visible.iter().map(|line| &line.layout).collect();
        let edges = |ix: usize| layouts[ix].grid.as_ref().unwrap().edges.clone();
        assert_eq!(edges(1).len(), 3);
        assert!(edges(1) == edges(3) && edges(1) == edges(4));
        assert_eq!(layouts[2].height, px(0.));
        // Numbers end at the same place as their header.
        let end = |ix: usize| {
            let cell = layouts[ix].cells[1][0].fragments.last().unwrap();
            f32::from(cell.x + cell.width)
        };
        assert!((end(1) - end(3)).abs() < 0.01);
        // A missing cell is empty.
        assert!(layouts[4].cells[1][0].fragments.is_empty());
        // A click between the pipes gets into the cell.
        let line = &editor.visible[3];
        let middle = gpui::point((edges(3)[1] + edges(3)[2]) / 2., line.y + px(12.));
        let offset = editor.offset_at(editor.bounds.origin + middle).unwrap();
        assert!(["1", " "].contains(&&editor.text()[offset..offset + 1]));
    });
    // Whole rows stay drawn with the cursor in them, others show the source.
    let is_drawn = |line: usize, cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| editor.visible[line].layout.grid.is_some())
    };
    place(&editor, text.find("číslo").unwrap(), cx);
    assert!(is_drawn(1, cx) && is_drawn(4, cx));
    place(&editor, text.find("x |").unwrap(), cx);
    assert!(is_drawn(1, cx) && !is_drawn(4, cx));
}

#[gpui::test]
fn wide_tables_and_formulas_fit(cx: &mut TestAppContext) {
    let words = "dlouhý text ".repeat(60);
    let sum = (0..60).map(|ix| format!("x_{{{ix}}}")).collect::<Vec<_>>();
    let sum = sum.join(" + ");
    let text = format!("\n| a | b |\n|--|--|\n| {words} | ${sum}$ |\n\nsoučet ${sum}$, konec");
    let (editor, cx) = open(&text, cx);
    editor.read_with(cx, |editor, _| {
        let right = editor.bounds.size.width - RIGHT_MARGIN;
        for line in &editor.visible {
            for row in line.layout.parts().flatten() {
                let end = row.fragments.last().map_or(px(0.), |f| f.x + f.width);
                assert!(end <= right + px(6.), "line {}: {end:?}", line.line);
            }
        }
        // The formula goes on in more rows instead of being tiny.
        assert!(editor.visible[5].layout.rows.len() > 1);
    });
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
    assert_eq!(text(cx), "> [!ca]");
    // Without a confirmation nothing changes.
    cx.simulate_input("u");
    cx.simulate_keystrokes("escape end enter");
    assert_eq!(text(cx), "> [!cau]\n> ");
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

// Writing formulas. `|` in the expected text marks the cursor.

fn state(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| {
        let mut text = editor.text().to_owned();
        text.insert(editor.selection.head, '|');
        text
    })
}

/// Alternates typed text and keys in angle brackets: `$x_<tab>`.
fn write(cx: &mut VisualTestContext, input: &str) {
    let mut rest = input;
    while !rest.is_empty() {
        if let Some((key, after)) = rest.strip_prefix('<').and_then(|r| r.split_once('>')) {
            cx.simulate_keystrokes(key);
            rest = after;
        } else {
            let len = rest[1..].find('<').map_or(rest.len(), |ix| ix + 1);
            cx.simulate_input(&rest[..len]);
            rest = &rest[len..];
        }
    }
}

#[track_caller]
fn check(cx: &mut TestAppContext, start: &str, input: &str, expected: &str) {
    let cursor = start.find('|').unwrap_or(start.len());
    let (editor, cx) = open(&start.replacen('|', "", 1), cx);
    place(&editor, cursor, cx);
    write(cx, input);
    assert_eq!(state(&editor, cx), expected, "{start:?} + {input:?}");
}

#[gpui::test]
fn brackets_come_in_pairs(cx: &mut TestAppContext) {
    check(cx, "", "$", "$|$");
    check(cx, "", "$x$", "$x$|");
    check(cx, "", "$$", "$$|$$");
    check(cx, "", "$$x$$", "$$x$$|");
    check(cx, "", "$$<enter>x", "$$\nx|\n$$");
    check(cx, "> ", "$$<enter>x", "> $$\n> x|\n> $$");
    check(cx, "", "$<backspace>", "|");
    check(cx, "", "$$<backspace>", "|");
    check(cx, "", "(a [b]) ", "(a [b]) |");
    check(cx, "|slovo", "(", "(|slovo");
    check(cx, "stojí 5", "$ a", "stojí 5$ a|");
    check(cx, "`|`", "($", "`($|`");
    check(cx, "```\n|\n```", "{", "```\n{|\n```");
    check(cx, "", "[[a]] ", "[[a]] |");
    // Only brackets added by the editor are skipped.
    check(cx, "(a|)", ")", "(a)|)");
    check(cx, "ab|", "<shift-home>(", "(|ab)");
    check(
        cx,
        "$x$|",
        "<shift-left><shift-left><shift-left>$",
        "$|$x$$",
    );
}

#[gpui::test]
fn templates_and_their_places(cx: &mut TestAppContext) {
    check(cx, "", "$x_", "$x_{|}$");
    check(cx, "", "$x_i<tab>+1", "$x_{i}+1|$");
    check(cx, "", "$x_i}+1$", "$x_{i}+1$|");
    check(cx, "", "$x_<backspace>", "$x|$");
    check(cx, "", "$x_<tab>", "$x|$");
    check(cx, "", "$x_<right><right>", "$x$|");
    check(cx, "", "x_i^2", "x_i^2|");
    check(cx, "", "$fra<tab>a<tab>b<tab>+", "$\\frac{a}{b}+|$");
    check(
        cx,
        "",
        "$frac<enter>a<tab>b<shift-tab>c",
        "$\\frac{ac|}{b}$",
    );
    // Required places stay.
    check(cx, "", "$frac<enter><tab><tab>", "$\\frac{}{}|$");
    check(cx, "", "$sum<enter>i=1<tab>n<tab>x", "$\\sum_{i=1}^{n}x|$");
    check(cx, "", "$sum<enter>i<tab><tab>x", "$\\sum_{i}x|$");
    check(cx, "", "$sum<enter><tab><tab>x", "$\\sumx|$");
    // Nested templates.
    check(
        cx,
        "",
        "$frac<enter>x_1<tab><tab>sqrt<enter>y<tab><tab>=",
        "$\\frac{x_{1}}{\\sqrt{y}}=|$",
    );
    // The cursor in `{}` of an empty pair.
    check(cx, "", "$sqrt<enter><backspace>", "$\\sqrt|$");
    check(
        cx,
        "$$\n|\n$$",
        "pma<enter>a",
        "$$\n\\begin{pmatrix}\na|\n\\end{pmatrix}\n$$",
    );
    check(
        cx,
        "",
        "$pma<enter>a<tab>",
        "$\\begin{pmatrix}a\\end{pmatrix}|$",
    );
}

#[gpui::test]
fn selection_is_wrapped(cx: &mut TestAppContext) {
    let start = "$ab|$";
    check(cx, start, "<shift-left>_", "$a_{b|}$");
    check(
        cx,
        start,
        "<shift-left><shift-left>fra<enter>",
        "$\\frac{ab}{|}$",
    );
    check(cx, start, "<shift-left><shift-left>{", "${|ab}$");
    check(cx, start, "<shift-left><shift-left>)", "$(|ab)$");
    check(cx, start, "<shift-left>*", "$a*|$");
}

#[gpui::test]
fn selected_text_is_formatted(cx: &mut TestAppContext) {
    let start = "jedno slovo| tady";
    for (input, expected) in [
        ("*", "jedno *|slovo* tady"),
        ("**", "jedno **|slovo** tady"),
        ("_", "jedno _|slovo_ tady"),
        ("`", "jedno `|slovo` tady"),
        ("~~", "jedno ~~|slovo~~ tady"),
        ("=", "jedno =| tady"),
        ("(", "jedno (|slovo) tady"),
        (")", "jedno (|slovo) tady"),
        ("]]", "jedno [[|slovo]] tady"),
        ("}", "jedno {|slovo} tady"),
        ("x", "jedno x| tady"),
        ("*<ctrl-z>", "jedno |slovo tady"),
    ] {
        check(cx, start, &format!("<ctrl-shift-left>{input}"), expected);
    }
    // Spaces at the ends stay outside.
    check(
        cx,
        "a |bc d",
        "<shift-right><shift-right><shift-right>**",
        "a **bc|** d",
    );
    // Without a selection it is a common character.
    check(cx, "a|", "*b*)", "a*b*)|");
}

/// Marks that are dead keys, like on the Czech keyboard.
#[gpui::test]
fn dead_keys_keep_the_selection(cx: &mut TestAppContext) {
    let (editor, cx) = open("slovo", cx);
    write(cx, "<end><ctrl-shift-left>");
    for (typed, expected) in [("`", "`slovo|`"), ("á", "`á|`")] {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.replace_and_mark_text_in_range(None, "´", None, window, cx);
                editor.replace_text_in_range(None, typed, window, cx);
            })
        });
        assert_eq!(state(&editor, cx), expected);
    }
}

#[gpui::test]
fn menu_of_commands(cx: &mut TestAppContext) {
    check(cx, "", "$del<enter>", "$\\delta|$");
    check(cx, "", "$del<down><enter>", "$\\Delta|$");
    check(cx, "", "$\\del<tab>", "$\\delta|$");
    check(cx, "", "$\\<enter>", "$\\frac{|}{}$");
    // Without a confirmation the text stays.
    check(cx, "", "$del<escape><right>", "$del$|");
    check(cx, "", "$del $", "$del $|");
    // Not in text, in code or in `\text{}`.
    check(cx, "", "del<enter>", "del\n|");
    check(cx, "`$|$`", "del<right>", "`$del$|`");
    check(cx, "$\\text{|}$", "del<right>", "$\\text{del}|$");
    check(
        cx,
        "$$\n\\begin{|}\n$$",
        "pma<enter>",
        "$$\n\\begin{pmatrix}\n|\n\\end{pmatrix}\n$$",
    );
    check(cx, "$|x$", "alp<enter>", "$\\alpha |x$");
}

#[gpui::test]
fn completion_is_one_step_of_undo(cx: &mut TestAppContext) {
    let (editor, cx) = open("", cx);
    write(cx, "$del<enter>");
    assert_eq!(state(&editor, cx), "$\\delta|$");
    write(cx, "<ctrl-z>");
    assert_eq!(state(&editor, cx), "$del|$");
    write(cx, "<ctrl-shift-z>");
    assert_eq!(state(&editor, cx), "$\\delta|$");
    write(cx, "+sum<enter><ctrl-z>");
    assert_eq!(state(&editor, cx), "$\\delta+sum|$");
    write(cx, "<ctrl-shift-z>");
    assert_eq!(state(&editor, cx), "$\\delta+\\sum_{|}^{}$");
    while editor
        .update(cx, |editor, _| editor.buffer.undo())
        .is_some()
    {}
    assert_eq!(editor.read_with(cx, |e, _| e.text().to_owned()), "");
}

#[gpui::test]
fn dead_keys(cx: &mut TestAppContext) {
    let (editor, cx) = open("$x$", cx);
    place(&editor, 2, cx);
    // `^` composed first and then confirmed, as on the Czech keyboard.
    editor.update_in(cx, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, "^", None, window, cx);
        editor.replace_text_in_range(None, "^", window, cx);
    });
    assert_eq!(state(&editor, cx), "$x^{|}$");
    editor.update_in(cx, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, "ˇ", None, window, cx);
        editor.replace_text_in_range(None, "ď", window, cx);
    });
    assert_eq!(state(&editor, cx), "$x^{ď|}$");
}

#[gpui::test]
fn draft_of_a_formula_does_not_recolor_the_note(cx: &mut TestAppContext) {
    let (editor, cx) = open("|\ntext", cx);
    write(cx, "<ctrl-a><backspace><enter>text<up>$");
    assert_eq!(state(&editor, cx), "$|$\ntext");
    let roles =
        |cx: &mut VisualTestContext| editor.read_with(cx, |editor, _| editor.blocks.lines[1].role);
    assert_eq!(roles(cx), Role::Text);
    // Two dollars left alone really start a block.
    write(cx, "<right>");
    editor.update(cx, |editor, _| editor.update_blocks());
    assert_eq!(roles(cx), Role::Math);
}

#[gpui::test]
fn help_can_be_turned_off(cx: &mut TestAppContext) {
    let (editor, cx) = open("$$", cx);
    editor.update(cx, |editor, _| {
        editor.set_assist(Math {
            menu: false,
            auto_brackets: false,
            snippets: Default::default(),
            ..Math::default()
        });
    });
    write(cx, "<end><left>x_i<right><enter>");
    assert_eq!(state(&editor, cx), "$x_i$\n|");
}

const TABLE: &str = "| a | b |\n|---|---|\n| 1 | 2 |";

/// Like [`check`], but `^` marks the cursor.
#[track_caller]
fn check_table(cx: &mut TestAppContext, start: &str, input: &str, expected: &str) {
    let cursor = start.find('^').unwrap_or(start.len());
    let (editor, cx) = open(&start.replacen('^', "", 1), cx);
    place(&editor, cursor, cx);
    write(cx, input);
    assert_eq!(table_state(&editor, cx), expected, "{start:?} + {input:?}");
}

fn table_state(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> String {
    let mut text = editor.read_with(cx, |editor, _| editor.text().to_owned());
    text.insert(head(editor, cx), '^');
    text
}

#[gpui::test]
fn moving_in_a_table(cx: &mut TestAppContext) {
    let start = "| a^ | b |\n|---|---|\n| 1 | 2 |";
    check_table(cx, start, "<tab>", "| a | b^ |\n|---|---|\n| 1 | 2 |");
    check_table(cx, start, "<tab><tab>", "| a | b |\n|---|---|\n| 1^ | 2 |");
    check_table(cx, start, "<enter>x", "| a | b |\n|---|---|\n| 1x^ | 2 |");
    check_table(cx, start, "<shift-tab>", start);
    check_table(cx, start, "<tab>x", "| a | x^ |\n|---|---|\n| 1 | 2 |");
    let end = "| a | b |\n|---|---|\n| 1 | 2^ |";
    check_table(cx, end, "<tab>x", &format!("{TABLE}\n| x^ |  |"));
    check_table(cx, end, "<enter>x", &format!("{TABLE}\n|  | x^ |"));
    check_table(cx, end, "<enter><enter>x", &format!("{TABLE}\nx^"));
    let back = "| a | b^ |\n|---|---|\n| 1 | 2 |";
    check_table(cx, end, "<shift-tab><shift-tab>", back);
    // Missing cells are added on the way.
    let short = "| a | b |\n|---|---|\n| 1^ |";
    check_table(cx, short, "<tab>x", "| a | b |\n|---|---|\n| 1 | x^ |");
    // Deleting stops at the edge of a cell.
    check_table(
        cx,
        back,
        "<backspace><backspace><ctrl-backspace>",
        "| a | ^ |\n|---|---|\n| 1 | 2 |",
    );
    check_table(cx, start, "<delete><ctrl-delete>", start);
    check_table(cx, start, " <backspace>", start);
    check_table(cx, start, "<down>x", "| a | b |\n|---|---|\n| 1x^ | 2 |");
    check_table(cx, end, "<up><home>x", "| a | x^b |\n|---|---|\n| 1 | 2 |");
    check_table(
        cx,
        end,
        "<home>x<end>y",
        "| a | b |\n|---|---|\n| 1 | x2y^ |",
    );
    // The cursor goes over the hidden pipes.
    check_table(
        cx,
        start,
        "<right>x",
        "| a | xb |\n|---|---|\n| 1 | 2 |"
            .replace("xb", "x^b")
            .as_str(),
    );
}

#[gpui::test]
fn tables_written_by_hand(cx: &mut TestAppContext) {
    let input = "| a | b |<enter>|---|---|<enter>x<tab>y";
    check_table(cx, "", input, "| a | b |\n|---|---|\n| x | y^ |");
}

#[gpui::test]
fn changes_of_a_table_are_one_step_of_undo(cx: &mut TestAppContext) {
    let (editor, cx) = open(TABLE, cx);
    place(&editor, TABLE.len() - 2, cx);
    for (keys, expected) in [
        ("alt-left", "| b | a |\n| --- | --- |\n| 2^ | 1 |"),
        ("ctrl-z", "| a | b |\n|---|---|\n| 1 | 2^ |"),
        ("alt-up", "| a | b |\n|---|---|\n| 1 | 2^ |"),
        ("ctrl-y", "| b | a |\n| --- | --- |\n| 2^ | 1 |"),
    ] {
        cx.simulate_keystrokes(keys);
        assert_eq!(table_state(&editor, cx), expected, "{keys}");
    }
}

#[gpui::test]
fn new_tables(cx: &mut TestAppContext) {
    let table = |first: &str| {
        let empty = "|  |  |  |";
        format!("| {first} | Sloupec 2 | Sloupec 3 |\n| --- | --- | --- |\n{empty}\n{empty}")
    };
    check(cx, "", "<ctrl-t>x", &format!("{}\n", table("x|")));
    check(
        cx,
        "a|b\n\nc",
        "<ctrl-t>x",
        &format!("ab\n\n{}\n\nc", table("x|")),
    );
    check(
        cx,
        "a|\nc",
        "<ctrl-t>x",
        &format!("a\n\n{}\n\nc", table("x|")),
    );
    check(cx, "```\n|\n```", "<ctrl-t>", "```\n|\n```");
    let quoted = table("x|").replace('\n', "\n> ");
    check(cx, "> a|", "<ctrl-t>x", &format!("> a\n>\n> {quoted}\n>"));
}
