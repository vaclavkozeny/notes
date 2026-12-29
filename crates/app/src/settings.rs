//! The dialog with settings. Changes go to `config.toml` and work at once.

use std::collections::BTreeMap;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, Focusable, KeystrokeEvent,
    SharedString, Subscription, Window, div, prelude::*, px,
};
use notes_core::attachments;
use notes_core::config::{Change, Config, Setting};

use crate::document::View;
use crate::editor::Editor;
use crate::keymap::{self, NextField, NextTab, PreviousField, PreviousTab, Shortcut};
use crate::theme::{self, color};
use crate::ui;
use crate::workspace::{Modal, Workspace, fonts};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Look,
    Files,
    Formulas,
    Sync,
    Keys,
}

const SECTIONS: [(Section, &str); 5] = [
    (Section::Look, "Vzhled"),
    (Section::Files, "Soubory"),
    (Section::Formulas, "Vzorce"),
    (Section::Sync, "Git"),
    (Section::Keys, "Zkratky"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Font,
    Folder,
    Program,
    Size,
    Whole { min: u64, max: u64 },
}

struct Field {
    section: Section,
    table: &'static str,
    key: &'static str,
    label: &'static str,
    kind: Kind,
}

const fn field(
    section: Section,
    table: &'static str,
    key: &'static str,
    label: &'static str,
    kind: Kind,
) -> Field {
    Field {
        section,
        table,
        key,
        label,
        kind,
    }
}

const FIELDS: [Field; 11] = {
    use Section::{Files, Look, Sync};
    [
        field(Look, "", "font_family", "Písmo poznámek", Kind::Font),
        field(Look, "", "ui_font_family", "Písmo rozhraní", Kind::Font),
        field(Look, "", "code_font_family", "Písmo kódu", Kind::Font),
        field(Look, "", "font_size", "Velikost písma", Kind::Size),
        field(Files, "", "attachments", "Vložené obrázky", Kind::Folder),
        field(Files, "", "tasks", "Nové úkoly", Kind::Folder),
        field(Files, "", "drawings", "Nové kresby", Kind::Folder),
        field(
            Files,
            "",
            "autosave_ms",
            "Uložit po (ms)",
            Kind::Whole {
                min: 100,
                max: 60_000,
            },
        ),
        field(Files, "", "terminal", "Terminál", Kind::Program),
        field(
            Sync,
            "sync",
            "delay_s",
            "Commit po změně (s)",
            Kind::Whole { min: 5, max: 3600 },
        ),
        field(
            Sync,
            "sync",
            "max_delay_s",
            "Nejdéle po (s)",
            Kind::Whole {
                min: 5,
                max: 86_400,
            },
        ),
    ]
};

fn values(config: &Config) -> [String; FIELDS.len()] {
    [
        config.font_family.clone(),
        config.ui_font_family.clone(),
        config.code_font_family.clone(),
        config.font_size.to_string().replace('.', ","),
        config.attachments.clone(),
        config.tasks.clone(),
        config.drawings.clone(),
        config.autosave_ms.to_string(),
        config.terminal.clone().unwrap_or_default(),
        config.sync.delay_s.to_string(),
        config.sync.max_delay_s.to_string(),
    ]
}

const FLAGS: [(Section, &str, &str, &str); 3] = [
    (
        Section::Formulas,
        "math",
        "menu",
        "Nabízet příkazy při psaní",
    ),
    (
        Section::Formulas,
        "math",
        "auto_brackets",
        "Doplňovat závorky",
    ),
    (
        Section::Sync,
        "sync",
        "enabled",
        "Změny samy commitovat a odesílat",
    ),
];

fn flags(config: &Config) -> [bool; FLAGS.len()] {
    [
        config.math.menu,
        config.math.auto_brackets,
        config.sync.enabled,
    ]
}

pub struct SettingsForm {
    section: Section,
    inputs: Vec<Entity<Editor>>,
    flags: [bool; FLAGS.len()],
    keys: BTreeMap<String, String>,
    filter: Entity<Editor>,
    /// The next pressed key belongs to this action.
    recording: Option<&'static str>,
    error: Option<SharedString>,
    /// For sections without text fields.
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

fn read(kind: Kind, text: &str, cx: &App) -> Result<Option<Setting>, String> {
    let whole = |min: u64, max: u64| {
        let number = text.parse().ok().filter(|n| (min..=max).contains(n));
        number.ok_or_else(|| format!("zadej číslo od {min} do {max}"))
    };
    Ok(Some(match kind {
        Kind::Font => {
            let names = cx.text_system().all_font_names();
            if !names.iter().any(|name| name == text) {
                return Err(format!("písmo „{text}“ není nainstalované"));
            }
            Setting::Text(text.into())
        }
        Kind::Folder if text.is_empty() => return Err("chybí složka".into()),
        Kind::Program if text.is_empty() => return Ok(None),
        Kind::Folder | Kind::Program => Setting::Text(text.into()),
        Kind::Size => {
            let size = text.replace(',', ".").parse().ok();
            let size = size.filter(|size| (8. ..=48.).contains(size));
            Setting::Number(size.ok_or("zadej číslo od 8 do 48")?)
        }
        Kind::Whole { min, max } => Setting::Whole(whole(min, max)?),
    }))
}

impl SettingsForm {
    /// What differs from the current configuration, or the wrong section and why.
    fn changes(&self, workspace: &Workspace, cx: &App) -> Result<Vec<Change>, (Section, String)> {
        let config = &workspace.config;
        let mut changes = Vec::new();
        for ((field, old), input) in FIELDS.iter().zip(values(config)).zip(&self.inputs) {
            let text = input.read(cx).text().trim().to_owned();
            if text == old {
                continue;
            }
            let fail = |error| (field.section, format!("{}: {error}.", field.label));
            if field.kind == Kind::Folder {
                let root = &workspace.vault.work_root;
                attachments::folder(&workspace.vault, &text, root)
                    .map_err(|error| fail(error.to_string()))?;
            }
            changes.push(Change {
                table: field.table,
                key: field.key.into(),
                value: read(field.kind, &text, cx).map_err(fail)?,
            });
        }
        for ((flag, old), new) in FLAGS.iter().zip(flags(config)).zip(self.flags) {
            if old != new {
                changes.push(Change {
                    table: flag.1,
                    key: flag.2.into(),
                    value: Some(Setting::Flag(new)),
                });
            }
        }
        let names = config.keys.keys().chain(self.keys.keys());
        let mut names: Vec<&String> = names.collect();
        names.sort();
        names.dedup();
        for name in names {
            let new = self.keys.get(name);
            if config.keys.get(name) != new {
                changes.push(Change {
                    table: "keys",
                    key: name.clone(),
                    value: new.cloned().map(Setting::Text),
                });
            }
        }
        Ok(changes)
    }

    /// Text fields of the open section.
    fn shown(&self) -> Vec<Entity<Editor>> {
        if self.section == Section::Keys {
            return vec![self.filter.clone()];
        }
        let fields = FIELDS.iter().zip(&self.inputs);
        fields
            .filter(|(field, _)| field.section == self.section)
            .map(|(_, input)| input.clone())
            .collect()
    }
}

impl Workspace {
    pub(crate) fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A dialog in the middle of something is not replaced.
        if self.modal.is_some() {
            return;
        }
        let input = |hint: &'static str, value: String, cx: &mut Context<Self>| {
            let fonts = self.ui_fonts.clone();
            cx.new(|cx| {
                let mut input = Editor::input(hint, fonts, cx);
                input.set_input(&value, value.len()..value.len(), cx);
                input
            })
        };
        let inputs = values(&self.config)
            .into_iter()
            .zip(&FIELDS)
            .map(|(value, field)| {
                let hint = match field.kind {
                    Kind::Program => "podle $TERMINAL",
                    _ => "",
                };
                input(hint, value, cx)
            })
            .collect();
        let filter = input("Najít akci…", String::new(), cx);
        let workspace = cx.weak_entity();
        let keystrokes = cx.intercept_keystrokes(move |event, _, cx| {
            let is_used = workspace.update(cx, |this, cx| this.record(event, cx));
            if is_used.unwrap_or(false) {
                cx.stop_propagation();
            }
        });
        let typing = cx.observe(&filter, |_, _, cx| cx.notify());
        self.modal = Some(Modal::Settings(SettingsForm {
            section: Section::Look,
            inputs,
            flags: flags(&self.config),
            keys: self.config.keys.clone(),
            filter,
            recording: None,
            error: None,
            focus: cx.focus_handle(),
            _subscriptions: [keystrokes, typing],
        }));
        self.open_section(Section::Look, window, cx);
    }

    fn settings(&mut self) -> Option<&mut SettingsForm> {
        match &mut self.modal {
            Some(Modal::Settings(form)) => Some(form),
            _ => None,
        }
    }

    fn open_section(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.settings() else { return };
        form.section = section;
        form.recording = None;
        form.error = None;
        match form.shown().first() {
            Some(input) => {
                input.focus_handle(cx).focus(window, cx);
                input.update(cx, |input, cx| input.select_all(true, cx));
            }
            None => form.focus.clone().focus(window, cx),
        }
        cx.notify();
    }

    fn step_section(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.settings() else { return };
        let ix = SECTIONS.iter().position(|(s, _)| *s == form.section);
        let next = (ix.unwrap_or(0) + step) % SECTIONS.len();
        self.open_section(SECTIONS[next].0, window, cx);
    }

    fn step_setting(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.settings() else { return };
        let inputs = form.shown();
        let is_focused = |input: &Entity<Editor>| input.focus_handle(cx).is_focused(window);
        let step = if forward { 1 } else { inputs.len().max(1) - 1 };
        let next = match inputs.iter().position(is_focused) {
            Some(ix) => (ix + step) % inputs.len(),
            None => 0,
        };
        if let Some(input) = inputs.get(next) {
            input.focus_handle(cx).focus(window, cx);
            input.update(cx, |input, cx| input.select_all(true, cx));
        }
    }

    /// Takes the key for the chosen action, before it does anything else.
    fn record(&mut self, event: &KeystrokeEvent, cx: &mut Context<Self>) -> bool {
        let Some(form) = self.settings() else {
            return false;
        };
        let Some(name) = form.recording else {
            return false;
        };
        let keystroke = &event.keystroke;
        if keystroke.is_modifier_key() {
            return true;
        }
        form.error = None;
        if keystroke.key == "escape" && !keystroke.modifiers.modified() {
            form.recording = None;
        } else {
            let shortcuts = keymap::shortcuts(&form.keys);
            match keymap::problem(name, keystroke, &shortcuts) {
                Some(problem) => form.error = Some(problem.into()),
                None => {
                    form.keys.insert(name.into(), keymap::written(keystroke));
                    form.recording = None;
                }
            }
        }
        cx.notify();
        true
    }

    pub(crate) fn save_settings(
        &mut self,
        mut form: SettingsForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = form
            .changes(self, cx)
            .and_then(|changes| Config::change(&changes).map_err(|error| (form.section, error)));
        match result {
            Ok(config) => {
                self.apply_config(config, cx);
                self.focus_editor(window, cx);
            }
            Err((section, error)) => {
                let is_elsewhere = section != form.section;
                form.section = section;
                form.error = Some(error.into());
                let input = form.shown().into_iter().next().filter(|_| is_elsewhere);
                self.modal = Some(Modal::Settings(form));
                if let Some(input) = input {
                    input.focus_handle(cx).focus(window, cx);
                }
            }
        }
        cx.notify();
    }

    fn apply_config(&mut self, config: Config, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.config, config);
        (self.fonts, self.ui_fonts) = fonts(&self.config);
        for document in &self.documents {
            let fonts = self.fonts.clone();
            match &document.view {
                View::Note(editor) => {
                    let math = self.config.math.clone();
                    editor.update(cx, |editor, cx| {
                        editor.set_fonts(fonts, cx);
                        editor.set_assist(math);
                    });
                }
                View::Drawing(canvas) => {
                    canvas.update(cx, |canvas, cx| canvas.set_fonts(fonts, cx));
                }
            }
        }
        let fonts = self.ui_fonts.clone();
        self.search
            .update(cx, |search, cx| search.set_fonts(fonts.clone(), cx));
        self.planner
            .update(cx, |planner, cx| planner.set_fonts(fonts.clone(), cx));
        if let Some(find) = &self.find {
            find.input
                .update(cx, |input, cx| input.set_fonts(fonts, cx));
        }
        if let Some(problem) = keymap::bind(&self.config, cx).into_iter().next() {
            self.show(problem, cx);
        }
        if old.sync != self.config.sync {
            // The old one finishes what it is doing and ends.
            self.sync = None;
            self.sync_status = None;
            self.start_sync(cx);
        }
    }

    pub(crate) fn render_settings(
        &self,
        form: &SettingsForm,
        buttons: Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let keys = (form.section == Section::Keys).then(|| self.render_keys(form, cx));
        let tabs = SECTIONS.map(|(section, name)| {
            let button = if form.section == section {
                ui::primary_button(name, name)
            } else {
                ui::button(name, name)
            };
            button.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_section(section, window, cx)
            }))
        });
        let fields = FIELDS.iter().zip(&form.inputs);
        let fields = fields
            .filter(|(field, _)| field.section == form.section)
            .map(|(field, input)| {
                let label = div().w(px(160.)).flex_none().child(field.label);
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(label.text_color(color(theme::SUBTLE)))
                    .child(ui::field().w(px(280.)).max_w_full().child(input.clone()))
            });
        let flags = FLAGS
            .iter()
            .enumerate()
            .filter(|(_, flag)| flag.0 == form.section)
            .map(|(ix, flag)| {
                ui::checkbox(flag.2, flag.3, form.flags[ix]).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        if let Some(form) = this.settings() {
                            form.flags[ix] = !form.flags[ix];
                        }
                        cx.notify();
                    },
                ))
            });
        let note = match form.section {
            Section::Files => "Složky jsou uvnitř poznámek, ./název je vedle otevřené poznámky.",
            Section::Sync => "Platí jen pro složku v git repozitáři.",
            Section::Keys if form.recording.is_some() => "Stiskni novou zkratku, Esc ji nemění.",
            Section::Keys => "Klikni na zkratku, kterou chceš změnit.",
            Section::Look | Section::Formulas => "",
        };
        ui::dialog("Nastavení")
            .max_w(px(600.))
            .max_h_full()
            .key_context("TaskForm")
            .track_focus(&form.focus)
            .on_action(
                cx.listener(|this, _: &NextField, window, cx| this.step_setting(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &PreviousField, window, cx| {
                this.step_setting(false, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &NextTab, window, cx| this.step_section(1, window, cx)),
            )
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                this.step_section(SECTIONS.len() - 1, window, cx)
            }))
            .child(div().flex().flex_wrap().gap_1().children(tabs))
            .children(flags)
            .children(fields)
            .when(!note.is_empty(), |dialog| {
                dialog.child(div().text_color(color(theme::MUTED)).child(note))
            })
            .children(keys)
            .children(
                form.error
                    .clone()
                    .map(|error| div().text_color(color(theme::GOLD)).child(error)),
            )
            .child(buttons)
            .into_any_element()
    }

    fn render_keys(&self, form: &SettingsForm, cx: &mut Context<Self>) -> Div {
        let wanted = form.filter.read(cx).text().to_lowercase();
        let is_wanted = |shortcut: &Shortcut| {
            let keys = shortcut.keys.iter().map(|keys| keymap::shown(keys));
            std::iter::once(format!("{} {}", shortcut.label, shortcut.place))
                .chain(keys)
                .any(|text| text.to_lowercase().contains(wanted.trim()))
        };
        let rows = keymap::shortcuts(&form.keys)
            .into_iter()
            .filter(is_wanted)
            .map(|shortcut| {
                let name = shortcut.name;
                let is_recording = form.recording == Some(name);
                let keys: Vec<String> = shortcut.keys.iter().map(|k| keymap::shown(k)).collect();
                let text = match is_recording {
                    true => "…".into(),
                    false => keys.join(", "),
                };
                let button = match is_recording {
                    true => ui::primary_button(name, text),
                    false => ui::button(name, text),
                };
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(shortcut.label))
                    .child(div().text_color(color(theme::MUTED)).child(shortcut.place))
                    .when(shortcut.is_changed, |row| {
                        let id = SharedString::from(format!("reset-{name}"));
                        row.child(ui::button(id, "Výchozí").on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                if let Some(form) = this.settings() {
                                    form.keys.remove(name);
                                    form.recording = None;
                                    form.error = None;
                                }
                                cx.notify();
                            },
                        )))
                    })
                    .child(
                        button.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(form) = this.settings() {
                                form.recording = Some(name);
                                form.error = None;
                            }
                            cx.notify();
                        })),
                    )
            });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .min_h_0()
            .child(ui::field().child(form.filter.clone()))
            .child(
                div()
                    .id("keys")
                    .h(px(320.))
                    .flex_shrink(1.)
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(rows.map(|row| row.flex_none())),
            )
    }
}
