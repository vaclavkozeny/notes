//! Default shortcuts and their overrides from the configuration.

use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, actions};
use notes_core::config::Config;

actions!(
    editor,
    [
        Left,
        Right,
        Up,
        Down,
        WordLeft,
        WordRight,
        LineStart,
        LineEnd,
        PageUp,
        PageDown,
        DocumentStart,
        DocumentEnd,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectLineStart,
        SelectLineEnd,
        SelectPageUp,
        SelectPageDown,
        SelectDocumentStart,
        SelectDocumentEnd,
        SelectAll,
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        NewLine,
        Indent,
        Outdent,
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        Bold,
        Italic,
        InsertLink,
    ]
);

actions!(
    app,
    [
        QuickOpen,
        SearchNotes,
        Find,
        FindNext,
        FindPrevious,
        FindBack,
        TogglePreview,
        ShowFiles,
        ToggleSidebar,
        NewNote,
        Save,
        SyncNow,
        CloseTab,
        NextTab,
        PreviousTab,
        Quit,
        MenuUp,
        MenuDown,
        MenuLeft,
        MenuRight,
        Confirm,
        Cancel,
        Rename,
        Trash,
        ShowCalendar,
        ShowKanban,
        PreviousPeriod,
        NextPeriod,
        Today,
        UndoTask,
        NextField,
        PreviousField,
        ExportPdf,
        NewDrawing,
        Duplicate,
        ToFront,
        ToBack,
        Forward,
        Backward,
        ToolSelect,
        ToolRectangle,
        ToolDiamond,
        ToolEllipse,
        ToolArrow,
        ToolLine,
        ToolText,
        ToggleGrid,
        ZoomIn,
        ZoomOut,
        ZoomFit,
    ]
);

/// (name in the configuration, keystrokes, context, action)
type Entry = (
    &'static str,
    &'static [&'static str],
    &'static str,
    Box<dyn Action>,
);

const EDITOR: &str = "Editor";
const NOTE: &str = "Editor && multiline";
const MENU: &str = "Menu";
const PLANNER: &str = "Planner";
const CANVAS: &str = "Canvas";

fn entries() -> Vec<Entry> {
    fn e(
        name: &'static str,
        keys: &'static [&'static str],
        context: &'static str,
        action: impl Action,
    ) -> Entry {
        (name, keys, context, Box::new(action))
    }
    vec![
        e("left", &["left"], EDITOR, Left),
        e("right", &["right"], EDITOR, Right),
        e("up", &["up"], NOTE, Up),
        e("down", &["down"], NOTE, Down),
        e("word_left", &["ctrl-left"], EDITOR, WordLeft),
        e("word_right", &["ctrl-right"], EDITOR, WordRight),
        e("line_start", &["home"], EDITOR, LineStart),
        e("line_end", &["end"], EDITOR, LineEnd),
        e("page_up", &["pageup"], NOTE, PageUp),
        e("page_down", &["pagedown"], NOTE, PageDown),
        e("document_start", &["ctrl-home"], EDITOR, DocumentStart),
        e("document_end", &["ctrl-end"], EDITOR, DocumentEnd),
        e("select_left", &["shift-left"], EDITOR, SelectLeft),
        e("select_right", &["shift-right"], EDITOR, SelectRight),
        e("select_up", &["shift-up"], NOTE, SelectUp),
        e("select_down", &["shift-down"], NOTE, SelectDown),
        e(
            "select_word_left",
            &["ctrl-shift-left"],
            EDITOR,
            SelectWordLeft,
        ),
        e(
            "select_word_right",
            &["ctrl-shift-right"],
            EDITOR,
            SelectWordRight,
        ),
        e(
            "select_line_start",
            &["shift-home"],
            EDITOR,
            SelectLineStart,
        ),
        e("select_line_end", &["shift-end"], EDITOR, SelectLineEnd),
        e("select_page_up", &["shift-pageup"], NOTE, SelectPageUp),
        e(
            "select_page_down",
            &["shift-pagedown"],
            NOTE,
            SelectPageDown,
        ),
        e(
            "select_document_start",
            &["ctrl-shift-home"],
            EDITOR,
            SelectDocumentStart,
        ),
        e(
            "select_document_end",
            &["ctrl-shift-end"],
            EDITOR,
            SelectDocumentEnd,
        ),
        e("select_all", &["ctrl-a"], EDITOR, SelectAll),
        e(
            "backspace",
            &["backspace", "shift-backspace"],
            EDITOR,
            Backspace,
        ),
        e("delete", &["delete"], EDITOR, Delete),
        e(
            "delete_word_left",
            &["ctrl-backspace"],
            EDITOR,
            DeleteWordLeft,
        ),
        e(
            "delete_word_right",
            &["ctrl-delete"],
            EDITOR,
            DeleteWordRight,
        ),
        e("new_line", &["enter", "shift-enter"], NOTE, NewLine),
        e("indent", &["tab"], NOTE, Indent),
        e("outdent", &["shift-tab"], NOTE, Outdent),
        e("undo", &["ctrl-z"], EDITOR, Undo),
        e("redo", &["ctrl-shift-z", "ctrl-y"], EDITOR, Redo),
        e("cut", &["ctrl-x", "shift-delete"], EDITOR, Cut),
        e("copy", &["ctrl-c", "ctrl-insert"], EDITOR, Copy),
        e("paste", &["ctrl-v", "shift-insert"], EDITOR, Paste),
        e("bold", &["ctrl-b"], NOTE, Bold),
        e("italic", &["ctrl-i"], NOTE, Italic),
        e("insert_link", &["ctrl-k"], NOTE, InsertLink),
        e("toggle_preview", &["ctrl-e"], "", TogglePreview),
        e("find", &["ctrl-f"], "", Find),
        e("find_next", &["f3"], "", FindNext),
        e("find_previous", &["shift-f3"], "", FindPrevious),
        e("find_back", &["shift-enter"], "FindBar", FindBack),
        e("quick_open", &["ctrl-p"], "", QuickOpen),
        e("search_notes", &["ctrl-shift-f"], "", SearchNotes),
        e("show_files", &["ctrl-shift-t"], "", ShowFiles),
        e("toggle_sidebar", &["ctrl-shift-l"], "", ToggleSidebar),
        e("new_note", &["ctrl-n"], "", NewNote),
        e("save", &["ctrl-s"], "", Save),
        e("sync_now", &["ctrl-shift-s"], "", SyncNow),
        e("close_tab", &["ctrl-w"], "", CloseTab),
        e("next_tab", &["ctrl-tab", "ctrl-pagedown"], "", NextTab),
        e(
            "previous_tab",
            &["ctrl-shift-tab", "ctrl-pageup"],
            "",
            PreviousTab,
        ),
        e("quit", &["ctrl-q"], "", Quit),
        e("menu_up", &["up"], MENU, MenuUp),
        e("menu_down", &["down"], MENU, MenuDown),
        e("tree_collapse", &["left"], "Tree", MenuLeft),
        e("tree_expand", &["right"], "Tree", MenuRight),
        e("confirm", &["enter"], MENU, Confirm),
        e("cancel", &["escape"], "", Cancel),
        e("rename", &["f2"], "Tree", Rename),
        e("trash", &["delete"], "Tree", Trash),
        e("show_calendar", &["ctrl-shift-c"], "", ShowCalendar),
        e("show_kanban", &["ctrl-shift-k"], "", ShowKanban),
        e("previous_period", &["left"], PLANNER, PreviousPeriod),
        e("next_period", &["right"], PLANNER, NextPeriod),
        e("today", &["t", "home"], PLANNER, Today),
        e("undo_task", &["ctrl-z"], PLANNER, UndoTask),
        e("next_field", &["tab"], "TaskForm", NextField),
        e("previous_field", &["shift-tab"], "TaskForm", PreviousField),
        e("export_pdf", &["ctrl-shift-e"], "", ExportPdf),
        e("new_drawing", &["ctrl-shift-n"], "", NewDrawing),
        e("drawing_undo", &["ctrl-z"], CANVAS, Undo),
        e("drawing_redo", &["ctrl-shift-z", "ctrl-y"], CANVAS, Redo),
        e("drawing_copy", &["ctrl-c", "ctrl-insert"], CANVAS, Copy),
        e("drawing_cut", &["ctrl-x", "shift-delete"], CANVAS, Cut),
        e("drawing_paste", &["ctrl-v", "shift-insert"], CANVAS, Paste),
        e("drawing_delete", &["delete", "backspace"], CANVAS, Delete),
        e("drawing_select_all", &["ctrl-a"], CANVAS, SelectAll),
        e("duplicate", &["ctrl-d"], CANVAS, Duplicate),
        e("nudge_left", &["left"], CANVAS, Left),
        e("nudge_right", &["right"], CANVAS, Right),
        e("nudge_up", &["up"], CANVAS, Up),
        e("nudge_down", &["down"], CANVAS, Down),
        e("to_front", &["ctrl-shift-up"], CANVAS, ToFront),
        e("to_back", &["ctrl-shift-down"], CANVAS, ToBack),
        e("forward", &["ctrl-up"], CANVAS, Forward),
        e("backward", &["ctrl-down"], CANVAS, Backward),
        e("tool_select", &["v"], CANVAS, ToolSelect),
        e("tool_rectangle", &["r"], CANVAS, ToolRectangle),
        e("tool_diamond", &["d"], CANVAS, ToolDiamond),
        e("tool_ellipse", &["o"], CANVAS, ToolEllipse),
        e("tool_arrow", &["a"], CANVAS, ToolArrow),
        e("tool_line", &["l"], CANVAS, ToolLine),
        e("tool_text", &["t"], CANVAS, ToolText),
        e("toggle_grid", &["g"], CANVAS, ToggleGrid),
        e("zoom_in", &["+", "="], CANVAS, ZoomIn),
        e("zoom_out", &["-"], CANVAS, ZoomOut),
        e("zoom_fit", &["f", "home"], CANVAS, ZoomFit),
    ]
}

/// Binds everything and returns problems found in the user's configuration.
pub fn bind(config: &Config, cx: &mut App) -> Vec<String> {
    let mut problems = Vec::new();
    let entries = entries();
    for name in config.keys.keys() {
        if !entries.iter().any(|entry| entry.0 == name) {
            problems.push(format!("[keys]: neznámá akce „{name}“"));
        }
    }
    let mut bindings = Vec::new();
    for (name, defaults, context, action) in entries {
        let predicate = (!context.is_empty()).then(|| {
            KeyBindingContextPredicate::parse(context)
                .expect("built-in contexts are valid")
                .into()
        });
        let load = |keys: &str| {
            KeyBinding::load(
                keys,
                action.boxed_clone(),
                predicate.clone(),
                false,
                None,
                cx,
            )
        };
        if let Some(keys) = config.keys.get(name) {
            match load(keys) {
                Ok(binding) => {
                    bindings.push(binding);
                    continue;
                }
                Err(_) => problems.push(format!("[keys] {name}: neplatná zkratka „{keys}“")),
            }
        }
        bindings.extend(
            defaults
                .iter()
                .map(|keys| load(keys).expect("built-in shortcuts are valid")),
        );
    }
    cx.bind_keys(bindings);
    problems
}
