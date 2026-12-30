//! The dialog with settings. Changes go to `config.toml` and work at once.

use std::collections::BTreeMap;
use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, Focusable, KeystrokeEvent,
    MouseButton, Pixels, SharedString, Subscription, Task, Window, div, prelude::*, px,
};
use notes_core::attachments;
use notes_core::config::{Change, Config, Setting};

use crate::assets::icon;
use crate::document::View;
use crate::editor::Editor;
use crate::keymap::{self, NextField, NextTab, PreviousField, PreviousTab, Shortcut};
use crate::theme::{self, color};
use crate::ui;
use crate::workspace::{Modal, Workspace, fonts};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Look,
    Style,
    Files,
    Formulas,
    Sync,
    Keys,
}

const SECTIONS: [(Section, &str); 6] = [
    (Section::Look, "Vzhled"),
    (Section::Style, "Styl"),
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
    Color,
}

/// Offered in the section with colors; the second row is for backgrounds.
const PALETTE: [&[u32]; 2] = [
    &[
        theme::LOVE,
        theme::ORANGE,
        theme::GOLD,
        theme::GREEN,
        theme::FOAM,
        theme::PINE,
        theme::BLUE,
        theme::IRIS,
        theme::ROSE,
        theme::TEXT,
    ],
    &[
        theme::BASE,
        theme::SURFACE,
        theme::OVERLAY,
        0x000000,
        0x111111,
        0x1e1e1e,
        0x282828,
        0x1e1e2e,
        0x0f1a20,
        0x1a1f16,
    ],
];
const DEFAULT: &str = "výchozí";

const SMALLEST_TEXT: f32 = 8.;
const LARGEST_TEXT: f32 = 48.;
/// How far the wheel turns for one step of the text size.
const ZOOM_STEP: f32 = 40.;

/// Changes of the text size with the wheel.
#[derive(Default)]
pub(crate) struct Zoom {
    turned: f32,
    /// Not written to the configuration yet.
    unsaved: Option<Task<()>>,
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

const PERCENT: Kind = Kind::Whole { min: 50, max: 400 };

const FIELDS: [Field; 28] = {
    use Section::{Files, Formulas, Look, Style, Sync};
    [
        field(Style, "style", "background", "Pozadí", Kind::Color),
        field(Style, "style", "sidebar", "Strom souborů", Kind::Color),
        field(Style, "style", "bold", "Tučné písmo", Kind::Color),
        field(Style, "style", "italic", "Kurzíva", Kind::Color),
        field(Style, "style", "h1_size", "Nadpis 1 (%)", PERCENT),
        field(Style, "style", "h1_color", "Nadpis 1", Kind::Color),
        field(Style, "style", "h2_size", "Nadpis 2 (%)", PERCENT),
        field(Style, "style", "h2_color", "Nadpis 2", Kind::Color),
        field(Style, "style", "h3_size", "Nadpis 3 (%)", PERCENT),
        field(Style, "style", "h3_color", "Nadpis 3", Kind::Color),
        field(Style, "style", "h4_size", "Nadpis 4 (%)", PERCENT),
        field(Style, "style", "h4_color", "Nadpis 4", Kind::Color),
        field(Style, "style", "h5_size", "Nadpis 5 (%)", PERCENT),
        field(Style, "style", "h5_color", "Nadpis 5", Kind::Color),
        field(Style, "style", "h6_size", "Nadpis 6 (%)", PERCENT),
        field(Style, "style", "h6_color", "Nadpis 6", Kind::Color),
        field(Formulas, "math", "scale", "Velikost (%)", PERCENT),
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
    let style = &config.style;
    [
        style.background.clone(),
        style.sidebar.clone(),
        style.bold.clone(),
        style.italic.clone(),
        style.h1_size.to_string(),
        style.h1_color.clone(),
        style.h2_size.to_string(),
        style.h2_color.clone(),
        style.h3_size.to_string(),
        style.h3_color.clone(),
        style.h4_size.to_string(),
        style.h4_color.clone(),
        style.h5_size.to_string(),
        style.h5_color.clone(),
        style.h6_size.to_string(),
        style.h6_color.clone(),
        config.math.scale.to_string(),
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
        "auto_sync",
        // Replaced by the open folder.
        "",
        "Tuhle složku synchronizovat automaticky",
    ),
];

fn flags(config: &Config, auto_sync: bool) -> [bool; FLAGS.len()] {
    [config.math.menu, config.math.auto_brackets, auto_sync]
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

fn text_size(size: f32) -> Change {
    Change {
        table: "",
        key: "font_size".into(),
        value: Some(Setting::Number(size.into())),
    }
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
        Kind::Program | Kind::Color if text.is_empty() => return Ok(None),
        Kind::Color if theme::named_color(text).is_none() => {
            return Err("zadej barvu jako #rrggbb".into());
        }
        Kind::Folder | Kind::Program | Kind::Color => Setting::Text(text.into()),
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
        for ((flag, old), new) in FLAGS
            .iter()
            .zip(flags(config, workspace.auto_sync))
            .zip(self.flags)
        {
            if old != new {
                let key = match flag.2 {
                    "" => workspace.vault.work_root.to_string_lossy().into_owned(),
                    key => key.into(),
                };
                changes.push(Change {
                    table: flag.1,
                    key,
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
        self.store_zoom();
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
                    Kind::Color => DEFAULT,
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
            flags: flags(&self.config, self.auto_sync),
            keys: self.config.keys.clone(),
            filter,
            recording: None,
            error: None,
            focus: cx.focus_handle(),
            _subscriptions: [keystrokes, typing],
        }));
        self.open_section(Section::Look, window, cx);
    }

    /// Makes the text of notes bigger or smaller with the wheel.
    pub(crate) fn zoom_text(&mut self, turned: Pixels, cx: &mut Context<Self>) {
        self.zoom.turned += f32::from(turned);
        let steps = (self.zoom.turned / ZOOM_STEP).trunc();
        if steps == 0. {
            return;
        }
        self.zoom.turned -= steps * ZOOM_STEP;
        // A fast wheel must not jump over readable sizes.
        let size = self.config.font_size + steps.signum();
        let size = size.clamp(SMALLEST_TEXT, LARGEST_TEXT);
        if size == self.config.font_size {
            return;
        }
        self.config.font_size = size;
        self.update_fonts(cx);
        let shown = size.to_string().replace('.', ",");
        self.show(format!("Velikost písma {shown}"), cx);
        self.zoom.unsaved = Some(cx.spawn(async move |this, cx| {
            let timer = cx.background_executor().timer(Duration::from_secs(1));
            timer.await;
            let write = cx.background_spawn(async move { Config::change(&[text_size(size)]) });
            let result = write.await;
            let _ = this.update(cx, |this, cx| {
                this.zoom.unsaved = None;
                if let Err(error) = result {
                    this.show(error, cx);
                }
            });
        }));
    }

    /// Writes the size right now, nothing would do it later.
    pub(crate) fn store_zoom(&mut self) {
        if self.zoom.unsaved.take().is_some() {
            // The size is not worth stopping the end of the application.
            let _ = Config::change(&[text_size(self.config.font_size)]);
        }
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

    pub(crate) fn apply_config(&mut self, config: Config, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.config, config);
        self.update_fonts(cx);
        if let Some(problem) = keymap::bind(&self.config, cx).into_iter().next() {
            self.show(problem, cx);
        }
        let own = |config: &Config| {
            let key = self.vault.work_root.to_string_lossy();
            config.auto_sync.get(&*key).copied()
        };
        let chosen = own(&self.config);
        self.sync_undecided &= chosen.is_none();
        let auto_sync = chosen.unwrap_or(self.auto_sync);
        if old.sync != self.config.sync || auto_sync != self.auto_sync {
            self.auto_sync = auto_sync;
            // The old one finishes what it is doing and ends.
            self.sync = None;
            self.sync_status = None;
            self.start_sync(cx);
        }
    }

    fn update_fonts(&mut self, cx: &mut Context<Self>) {
        (self.fonts, self.ui_fonts) = fonts(&self.config);
        self.media.set_fonts(&self.fonts.text, &self.fonts.code);
        cx.set_global(ui::TipFont(self.ui_fonts.text.clone()));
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
        self.git
            .update(cx, |git, cx| git.set_fonts(fonts.clone(), cx));
        self.planner
            .update(cx, |planner, cx| planner.set_fonts(fonts.clone(), cx));
        if let Some(find) = &self.find {
            find.input
                .update(cx, |input, cx| input.set_fonts(fonts, cx));
        }
        cx.notify();
    }

    /// Puts a color into the field where the cursor is.
    fn pick_color(&mut self, value: Option<u32>, window: &Window, cx: &mut Context<Self>) {
        let Some(form) = self.settings() else { return };
        let mut fields = FIELDS.iter().zip(&form.inputs);
        let focused = fields.find(|(field, input)| {
            field.kind == Kind::Color && input.focus_handle(cx).is_focused(window)
        });
        match focused.map(|(_, input)| input.clone()) {
            Some(input) => {
                let text = value.map_or(String::new(), |value| format!("#{value:06x}"));
                input.update(cx, |input, cx| {
                    input.set_input(&text, text.len()..text.len(), cx)
                });
            }
            None => form.error = Some("Nejdřív klikni do pole s barvou.".into()),
        }
        cx.notify();
    }

    fn render_palette(&self, cx: &mut Context<Self>) -> Div {
        let dot = |id: usize, value: Option<u32>, cx: &mut Context<Self>| {
            div()
                .id(("palette", id))
                .size(px(20.))
                .rounded_full()
                .border_1()
                .border_color(color(theme::MUTED))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .map(|dot| match value {
                    Some(value) => dot.bg(color(value)),
                    None => dot.child(icon("x", 12., color(theme::MUTED))),
                })
                // The cursor stays in the field.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.pick_color(value, window, cx)
                }))
        };
        let mut id = 0;
        let rows = PALETTE.map(|row| {
            let dots: Vec<_> = row
                .iter()
                .map(|value| Some(*value))
                .chain([None])
                .map(|value| {
                    id += 1;
                    dot(id, value, cx)
                })
                .collect();
            div().flex().flex_wrap().gap_2().children(dots)
        });
        div().flex().flex_col().gap_2().children(rows)
    }

    fn render_field(field: &Field, input: &Entity<Editor>, cx: &App) -> Div {
        let width = match field.kind {
            Kind::Color => 110.,
            _ if field.section == Section::Style => 60.,
            _ => 280.,
        };
        let swatch = (field.kind == Kind::Color).then(|| {
            let value = theme::named_color(input.read(cx).text().trim());
            div()
                .flex_none()
                .size(px(20.))
                .rounded_md()
                .border_1()
                .border_color(color(theme::MUTED))
                .when_some(value, |swatch, value| swatch.bg(color(value)))
        });
        let input = ui::field().w(px(width)).max_w_full().child(input.clone());
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(input)
            .children(swatch)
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
        let mut fields = fields
            .filter(|(field, _)| field.section == form.section)
            .peekable();
        let mut rows = Vec::new();
        while let Some((field, input)) = fields.next() {
            let label = div().w(px(160.)).flex_none().child(field.label);
            let mut row = div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(label.text_color(color(theme::SUBTLE)))
                .child(Self::render_field(field, input, cx));
            // Size and color of a heading belong together.
            if field.key.ends_with("_size")
                && let Some((color, input)) = fields.next_if(|(next, _)| next.kind == Kind::Color)
            {
                row = row.child(Self::render_field(color, input, cx).ml_2());
            }
            rows.push(row);
        }
        let fields = (!rows.is_empty()).then(|| {
            let list = div().id("fields").min_h_0().flex_shrink(1.);
            let list = list.overflow_y_scroll().flex().flex_col();
            let is_long = form.section == Section::Style;
            list.map(|list| if is_long { list.gap_1() } else { list.gap_3() })
                .children(rows)
        });
        let palette = (form.section == Section::Style).then(|| self.render_palette(cx));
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
            Section::Look => "Velikost písma mění i Ctrl a kolečko myši nad poznámkou.",
            Section::Style => "Barva z nabídky se vloží do pole s kurzorem, × vrátí výchozí.",
            Section::Formulas => "",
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
            .children(palette)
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
