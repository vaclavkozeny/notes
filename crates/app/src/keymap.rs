//! Default shortcuts and their overrides from the configuration.

use std::collections::BTreeMap;

use gpui::{
    Action, App, InvalidKeystrokeError, KeyBinding, KeyBindingContextPredicate, Keystroke,
    OperatingSystem, actions,
};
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
        InsertTable,
        MoveRowUp,
        MoveRowDown,
        MoveColumnLeft,
        MoveColumnRight,
    ]
);

actions!(
    app,
    [
        QuickOpen,
        OpenFolder,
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
        ShowGit,
        CloseTab,
        PinTab,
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
        NewTask,
        PreviousPeriod,
        NextPeriod,
        Today,
        UndoTask,
        NextField,
        PreviousField,
        ExportPdf,
        ShowSettings,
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
        e("insert_table", &["ctrl-t"], NOTE, InsertTable),
        e("move_row_up", &["alt-up"], NOTE, MoveRowUp),
        e("move_row_down", &["alt-down"], NOTE, MoveRowDown),
        e("move_column_left", &["alt-left"], NOTE, MoveColumnLeft),
        e("move_column_right", &["alt-right"], NOTE, MoveColumnRight),
        e("toggle_preview", &["ctrl-e"], "", TogglePreview),
        e("find", &["ctrl-f"], "", Find),
        e("find_next", &["f3"], "", FindNext),
        e("find_previous", &["shift-f3"], "", FindPrevious),
        e("find_back", &["shift-enter"], "FindBar", FindBack),
        e("quick_open", &["ctrl-p"], "", QuickOpen),
        e("open_folder", &["ctrl-shift-o"], "", OpenFolder),
        e("search_notes", &["ctrl-shift-f"], "", SearchNotes),
        e("show_files", &["ctrl-shift-t"], "", ShowFiles),
        e("toggle_sidebar", &["ctrl-shift-l"], "", ToggleSidebar),
        e("new_note", &["ctrl-n"], "", NewNote),
        e("save", &["ctrl-s"], "", Save),
        e("show_git", &["ctrl-shift-g"], "", ShowGit),
        e("sync_now", &["ctrl-shift-s"], "", SyncNow),
        e("close_tab", &["ctrl-w"], "", CloseTab),
        e("pin_tab", &["ctrl-shift-p"], "", PinTab),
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
        e("new_task", &["ctrl-shift-a"], "", NewTask),
        e("previous_period", &["left"], PLANNER, PreviousPeriod),
        e("next_period", &["right"], PLANNER, NextPeriod),
        e("today", &["t", "home"], PLANNER, Today),
        e("undo_task", &["ctrl-z"], PLANNER, UndoTask),
        e("next_field", &["tab"], "TaskForm", NextField),
        e("previous_field", &["shift-tab"], "TaskForm", PreviousField),
        e("show_settings", &["ctrl-,"], "", ShowSettings),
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
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
    problems
}

/// One row in the settings.
pub struct Shortcut {
    pub name: &'static str,
    pub label: &'static str,
    /// Where it works, empty everywhere.
    pub place: &'static str,
    pub keys: Vec<String>,
    pub is_changed: bool,
    context: &'static str,
}

pub fn shortcuts(changed: &BTreeMap<String, String>) -> Vec<Shortcut> {
    entries()
        .into_iter()
        .map(|(name, defaults, context, _)| Shortcut {
            name,
            label: label(name),
            place: match context {
                EDITOR | NOTE => "text",
                MENU => "seznam",
                PLANNER => "kalendář",
                CANVAS => "kresba",
                "Tree" => "soubory",
                "TaskForm" => "formulář",
                "FindBar" => "hledání",
                _ => "",
            },
            keys: match changed.get(name) {
                Some(keys) => vec![keys.clone()],
                None => defaults.iter().map(|keys| (*keys).into()).collect(),
            },
            is_changed: changed.contains_key(name),
            context,
        })
        .collect()
}

fn parse(keys: &str) -> Result<Keystroke, InvalidKeystrokeError> {
    Keystroke::parse_with_os(keys, OperatingSystem::Linux)
}

/// The way it is written in the configuration.
pub fn written(keystroke: &Keystroke) -> String {
    let modifiers = &keystroke.modifiers;
    let mut text = String::new();
    for (is_held, name) in [
        (modifiers.control, "ctrl-"),
        (modifiers.alt, "alt-"),
        (modifiers.platform, "super-"),
        (modifiers.shift, "shift-"),
    ] {
        if is_held {
            text.push_str(name);
        }
    }
    text + &keystroke.key
}

/// The way people write it.
pub fn shown(keys: &str) -> String {
    let Ok(keystroke) = parse(keys) else {
        return keys.into();
    };
    let modifiers = &keystroke.modifiers;
    let mut text = String::new();
    for (is_held, name) in [
        (modifiers.control, "Ctrl+"),
        (modifiers.alt, "Alt+"),
        (modifiers.platform, "Super+"),
        (modifiers.shift, "Shift+"),
    ] {
        if is_held {
            text.push_str(name);
        }
    }
    text + &match keystroke.key.as_str() {
        "left" => "←".into(),
        "right" => "→".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "escape" => "Esc".into(),
        "pageup" => "PgUp".into(),
        "pagedown" => "PgDn".into(),
        key => {
            let mut letters = key.chars();
            letters
                .next()
                .into_iter()
                .flat_map(char::to_uppercase)
                .chain(letters)
                .collect::<String>()
        }
    }
}

/// Why this cannot be the shortcut of `name`.
pub fn problem(name: &str, keystroke: &Keystroke, shortcuts: &[Shortcut]) -> Option<String> {
    let modifiers = &keystroke.modifiers;
    let has_modifier = modifiers.control || modifiers.alt || modifiers.platform;
    let is_character = keystroke.key.chars().count() == 1 || keystroke.key == "space";
    let is_digit = keystroke.key.starts_with(|c: char| c.is_ascii_digit());
    if is_digit && (modifiers.control || modifiers.alt) {
        return Some("Alt a Ctrl s číslicí patří správci oken.".into());
    }
    let own = shortcuts.iter().find(|shortcut| shortcut.name == name)?;
    let is_typing = !matches!(own.context, CANVAS | PLANNER | "Tree");
    if is_character && !has_modifier && is_typing {
        return Some("Tahle klávesa píše text, přidej Ctrl nebo Alt.".into());
    }
    let keys = Some(keystroke_parts(keystroke));
    let is_same = |other: &str| parse(other).ok().as_ref().map(keystroke_parts) == keys;
    shortcuts
        .iter()
        .filter(|other| other.name != name && overlap(own.context, other.context))
        .find(|other| other.keys.iter().any(|keys| is_same(keys)))
        .map(|other| format!("{} už má „{}“.", shown(&written(keystroke)), other.label))
}

fn keystroke_parts(keystroke: &Keystroke) -> (gpui::Modifiers, String) {
    (keystroke.modifiers, keystroke.key.clone())
}

/// Both can be active at once.
fn overlap(a: &str, b: &str) -> bool {
    let is_text = |context: &str| matches!(context, EDITOR | NOTE);
    a == b || a.is_empty() || b.is_empty() || (is_text(a) && is_text(b))
}

fn label(name: &str) -> &'static str {
    match name {
        "left" => "Doleva",
        "right" => "Doprava",
        "up" => "Nahoru",
        "down" => "Dolů",
        "word_left" => "O slovo doleva",
        "word_right" => "O slovo doprava",
        "line_start" => "Začátek řádku",
        "line_end" => "Konec řádku",
        "page_up" => "O stránku nahoru",
        "page_down" => "O stránku dolů",
        "document_start" => "Začátek poznámky",
        "document_end" => "Konec poznámky",
        "select_left" => "Vybrat doleva",
        "select_right" => "Vybrat doprava",
        "select_up" => "Vybrat nahoru",
        "select_down" => "Vybrat dolů",
        "select_word_left" => "Vybrat slovo doleva",
        "select_word_right" => "Vybrat slovo doprava",
        "select_line_start" => "Vybrat k začátku řádku",
        "select_line_end" => "Vybrat ke konci řádku",
        "select_page_up" => "Vybrat stránku nahoru",
        "select_page_down" => "Vybrat stránku dolů",
        "select_document_start" => "Vybrat k začátku poznámky",
        "select_document_end" => "Vybrat ke konci poznámky",
        "select_all" => "Vybrat vše",
        "backspace" => "Smazat znak vlevo",
        "delete" => "Smazat znak vpravo",
        "delete_word_left" => "Smazat slovo vlevo",
        "delete_word_right" => "Smazat slovo vpravo",
        "new_line" => "Nový řádek",
        "indent" => "Odsadit",
        "outdent" => "Zmenšit odsazení",
        "undo" => "Zpět",
        "redo" => "Znovu",
        "cut" => "Vyjmout",
        "copy" => "Kopírovat",
        "paste" => "Vložit",
        "bold" => "Tučné",
        "italic" => "Kurzíva",
        "insert_link" => "Vložit odkaz",
        "insert_table" => "Vložit tabulku",
        "move_row_up" => "Posunout řádek tabulky nahoru",
        "move_row_down" => "Posunout řádek tabulky dolů",
        "move_column_left" => "Posunout sloupec tabulky doleva",
        "move_column_right" => "Posunout sloupec tabulky doprava",
        "toggle_preview" => "Zdrojový text a náhled",
        "find" => "Najít v poznámce",
        "find_next" => "Další výskyt",
        "find_previous" => "Předchozí výskyt",
        "find_back" => "Předchozí výskyt z pole hledání",
        "quick_open" => "Otevřít poznámku",
        "open_folder" => "Otevřít jinou složku",
        "search_notes" => "Hledat ve všech poznámkách",
        "show_files" => "Přejít na soubory",
        "toggle_sidebar" => "Postranní panel",
        "new_note" => "Nová poznámka",
        "save" => "Uložit",
        "show_git" => "Změny v gitu",
        "sync_now" => "Synchronizovat",
        "close_tab" => "Zavřít záložku",
        "pin_tab" => "Připnout nebo odepnout záložku",
        "next_tab" => "Další záložka",
        "previous_tab" => "Předchozí záložka",
        "quit" => "Konec",
        "menu_up" => "Předchozí položka",
        "menu_down" => "Další položka",
        "tree_collapse" => "Sbalit složku",
        "tree_expand" => "Rozbalit složku",
        "confirm" => "Potvrdit",
        "cancel" => "Zrušit",
        "rename" => "Přejmenovat",
        "trash" => "Přesunout do koše",
        "show_calendar" => "Kalendář",
        "new_task" => "Nový úkol",
        "show_kanban" => "Kanban",
        "previous_period" => "Předchozí období",
        "next_period" => "Další období",
        "today" => "Dnes",
        "undo_task" => "Vrátit změnu úkolu",
        "next_field" => "Další pole",
        "previous_field" => "Předchozí pole",
        "show_settings" => "Nastavení",
        "export_pdf" => "Export do PDF",
        "new_drawing" => "Nová kresba",
        "drawing_undo" => "Zpět",
        "drawing_redo" => "Znovu",
        "drawing_copy" => "Kopírovat",
        "drawing_cut" => "Vyjmout",
        "drawing_paste" => "Vložit",
        "drawing_delete" => "Smazat",
        "drawing_select_all" => "Vybrat vše",
        "duplicate" => "Duplikovat",
        "nudge_left" => "Posunout doleva",
        "nudge_right" => "Posunout doprava",
        "nudge_up" => "Posunout nahoru",
        "nudge_down" => "Posunout dolů",
        "to_front" => "Úplně dopředu",
        "to_back" => "Úplně dozadu",
        "forward" => "O vrstvu dopředu",
        "backward" => "O vrstvu dozadu",
        "tool_select" => "Výběr",
        "tool_rectangle" => "Obdélník",
        "tool_diamond" => "Kosočtverec",
        "tool_ellipse" => "Elipsa",
        "tool_arrow" => "Šipka",
        "tool_line" => "Čára",
        "tool_text" => "Text",
        "toggle_grid" => "Mřížka",
        "zoom_in" => "Přiblížit",
        "zoom_out" => "Oddálit",
        "zoom_fit" => "Zobrazit vše",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_a_label_and_its_own_keys() {
        let shortcuts = shortcuts(&BTreeMap::new());
        for shortcut in &shortcuts {
            assert!(!shortcut.label.is_empty(), "{}", shortcut.name);
            for keys in &shortcut.keys {
                let keystroke = parse(keys).unwrap();
                assert_eq!(&written(&keystroke), keys);
                let is_typed = keys.chars().count() == 1;
                let problem = problem(shortcut.name, &keystroke, &shortcuts);
                assert_eq!(problem, None, "{} {is_typed}", shortcut.name);
            }
        }
    }

    #[test]
    fn unusable_shortcuts() {
        let shortcuts = shortcuts(&BTreeMap::from([("bold".into(), "ctrl-g".into())]));
        let problem =
            |name, keys: &str| problem(name, &parse(keys).unwrap(), &shortcuts).unwrap_or_default();
        assert!(problem("italic", "alt-1").contains("správci oken"));
        assert!(problem("italic", "x").contains("píše text"));
        assert!(problem("italic", "shift-x").contains("píše text"));
        assert!(problem("italic", "ctrl-g").contains("Tučné"));
        assert!(problem("save", "ctrl-g").contains("Tučné"));
        assert_eq!(problem("tool_text", "ctrl-g"), "");
        assert_eq!(problem("italic", "ctrl-b"), "");
        assert_eq!(problem("italic", "f5"), "");
        assert_eq!(shown("ctrl-shift-e"), "Ctrl+Shift+E");
        assert_eq!(shown("ctrl-,"), "Ctrl+,");
        assert_eq!(shown("alt-left"), "Alt+←");
    }
}
