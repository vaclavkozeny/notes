//! Dialogs around the export to PDF. The export itself runs in the background.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use export::{Error, Note, Options, Paper};
use gpui::{
    AnyElement, ClickEvent, Context, Div, Entity, Focusable, SharedString, Stateful, Window, div,
    prelude::*, px,
};
use notes_core::config::ExportChoice;
use notes_core::disk;
use notes_core::links::LinkIndex;

use crate::assets::{self, icon};
use crate::editor::Editor;
use crate::keymap::{NextField, PreviousField};
use crate::theme::{self, color};
use crate::ui;
use crate::workspace::{Modal, Workspace, title};

pub struct ExportForm {
    note: PathBuf,
    /// File, margin and font size.
    inputs: [Entity<Editor>; 3],
    paper: Paper,
    page_numbers: bool,
    has_title: bool,
    error: Option<SharedString>,
    /// An existing file that may be replaced by the next confirmation.
    replaced: Option<PathBuf>,
}

pub struct ExportResult {
    path: PathBuf,
    pages: usize,
    problems: Vec<String>,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from)
}

/// `~` is the only thing that is expanded.
fn expand(text: &str) -> PathBuf {
    match text.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => PathBuf::from(text),
    }
}

fn shorten(path: &Path) -> String {
    match path.strip_prefix(home()) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// A number written in the Czech or English way.
fn number(text: &str, min: f64, max: f64) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    (min..=max).contains(&value).then_some(value)
}

fn checkbox(id: &'static str, label: &'static str, is_checked: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .child(
            div()
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .border_1()
                .border_color(color(theme::MUTED))
                .when(is_checked, |div| {
                    div.bg(color(theme::IRIS))
                        .child(icon("check", 12., color(theme::BASE)))
                }),
        )
        .child(label)
}

impl ExportForm {
    /// Checks everything the user has written.
    fn read(&self, cx: &gpui::App) -> Result<(PathBuf, Options), &'static str> {
        let text = |ix: usize| self.inputs[ix].read(cx).text().trim().to_owned();
        let mut path = expand(&text(0));
        if !path.is_absolute() || path.file_name().is_none() || text(0).ends_with('/') {
            return Err("Zadej celou cestu k souboru, třeba ~/Downloads/Poznámka.pdf.");
        }
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            path.as_mut_os_string().push(".pdf");
        }
        if !path.parent().is_some_and(Path::is_dir) {
            return Err("Tahle složka neexistuje.");
        }
        let options = Options {
            paper: self.paper,
            margin_mm: number(&text(1), 0., 60.).ok_or("Okraje můžou být 0 až 60 mm.")?,
            font_size: number(&text(2), 6., 30.).ok_or("Písmo může mít 6 až 30 bodů.")?,
            page_numbers: self.page_numbers,
            title: self.has_title,
        };
        Ok((path, options))
    }
}

impl Workspace {
    pub(crate) fn show_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active.map(|ix| &self.documents[ix]) else {
            return;
        };
        if document.editor().is_none() {
            return self.show("Do PDF jde exportovat poznámka, kresbu do ní vlož.", cx);
        }
        let note = document.path.clone();
        let choice = self.export.clone();
        // Next to notes only if there is nothing better, git would commit it.
        let dir = [choice.dir.clone(), home().join("Downloads"), home()]
            .into_iter()
            .find(|dir| !dir.as_os_str().is_empty() && dir.is_dir())
            .unwrap_or_default();
        let path = shorten(&dir.join(format!("{}.pdf", title(&note))));
        let values = [
            path,
            choice.margin_mm.to_string().replace('.', ","),
            choice.font_size.to_string().replace('.', ","),
        ];
        let fonts = self.ui_fonts.clone();
        let inputs = values.map(|value| {
            cx.new(|cx| {
                let mut input = Editor::input("", fonts.clone(), cx);
                input.set_input(&value, value.len()..value.len(), cx);
                input
            })
        });
        inputs[0].focus_handle(cx).focus(window, cx);
        self.modal = Some(Modal::Export(ExportForm {
            note,
            inputs,
            paper: Paper::from_name(&choice.paper).unwrap_or_default(),
            page_numbers: choice.page_numbers,
            has_title: choice.title,
            error: None,
            replaced: None,
        }));
        cx.notify();
    }

    pub(crate) fn confirm_export(
        &mut self,
        mut form: ExportForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (path, options) = match form.read(cx) {
            Ok(read) => read,
            Err(error) => {
                form.error = Some(error.into());
                form.replaced = None;
                self.modal = Some(Modal::Export(form));
                return;
            }
        };
        if path.exists() && form.replaced.as_ref() != Some(&path) {
            form.error = Some("Soubor už existuje. Dalším potvrzením ho přepíšeš.".into());
            form.replaced = Some(path);
            self.modal = Some(Modal::Export(form));
            return;
        }
        self.export = ExportChoice {
            dir: path.parent().map(Path::to_path_buf).unwrap_or_default(),
            paper: options.paper.name().into(),
            margin_mm: options.margin_mm,
            font_size: options.font_size,
            page_numbers: options.page_numbers,
            title: options.title,
        };
        self.start_export(form.note, path, options, window, cx);
    }

    fn start_export(
        &mut self,
        note: PathBuf,
        path: PathBuf,
        options: Options,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.documents.iter().find(|d| d.path == note);
        let Some(editor) = document.and_then(|document| document.editor()) else {
            return;
        };
        let text = editor.read(cx).text().to_owned();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.modal = Some(Modal::Exporting(cancelled.clone()));
        self.modal_focus.focus(window, cx);
        let vault = self.vault.clone();
        let files = self.files.clone();
        let (font, code_font) = (
            self.config.font_family.clone(),
            self.config.code_font_family.clone(),
        );
        let flag = cancelled.clone();
        let work = cx.background_executor().spawn(async move {
            let index = LinkIndex::new(&vault, files.iter().map(PathBuf::as_path));
            let find = |target: &str, kind| index.resolve(target, kind, &note).map(Path::to_owned);
            let exported = export::export(
                &Note {
                    title: &title(&note),
                    text: &text,
                    font: &font,
                    code_font: &code_font,
                    fonts: &assets::font_files(),
                    find: &find,
                },
                &options,
                &flag,
            )?;
            disk::write_atomic(&path, &exported.pdf)
                .map_err(|error| Error::Failed(error.to_string()))?;
            Ok::<_, Error>(ExportResult {
                path,
                pages: exported.pages,
                problems: exported.problems,
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Cancelled, or something else is open by now.
                let is_waiting = matches!(&this.modal, Some(Modal::Exporting(flag))
                    if Arc::ptr_eq(flag, &cancelled));
                if !is_waiting {
                    return;
                }
                this.modal = None;
                match result {
                    Ok(result) => {
                        this.modal = Some(Modal::Exported(result));
                        this.modal_focus.focus(window, cx);
                    }
                    Err(error) => {
                        this.focus_editor(window, cx);
                        this.show(format!("PDF se nepodařilo vytvořit: {error}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Enter in the last dialog opens the file.
    pub(crate) fn open_exported(&mut self, result: &ExportResult, cx: &mut Context<Self>) {
        cx.open_with_system(&result.path);
    }

    fn form(&mut self) -> Option<&mut ExportForm> {
        match &mut self.modal {
            Some(Modal::Export(form)) => Some(form),
            _ => None,
        }
    }

    fn step_export_field(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form() else { return };
        let inputs = form.inputs.clone();
        let focused = inputs
            .iter()
            .position(|input| input.focus_handle(cx).is_focused(window));
        let next = focused.map_or(0, |ix| (ix + if forward { 1 } else { 2 }) % 3);
        inputs[next].focus_handle(cx).focus(window, cx);
        inputs[next].update(cx, |input, cx| input.select_all(true, cx));
    }

    pub(crate) fn render_export(
        &self,
        form: &ExportForm,
        buttons: Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = |text: &'static str, content: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w_0()
                .child(div().text_color(color(theme::SUBTLE)).child(text))
                .child(content)
        };
        let input = |ix: usize| {
            ui::field()
                .child(form.inputs[ix].clone())
                .into_any_element()
        };
        let papers = Paper::ALL.map(|paper| {
            let button = if form.paper == paper {
                ui::primary_button(paper.name(), paper.name())
            } else {
                ui::button(paper.name(), paper.name())
            };
            button.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(form) = this.form() {
                    form.paper = paper;
                }
                cx.notify();
            }))
        });
        let papers = div().flex().gap_1().children(papers).into_any_element();
        ui::dialog("Export do PDF")
            .key_context("TaskForm")
            .on_action(cx.listener(|this, _: &NextField, window, cx| {
                this.step_export_field(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousField, window, cx| {
                this.step_export_field(false, window, cx)
            }))
            .child(label("Soubor", input(0)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(label("Formát", papers))
                    .child(label("Okraje (mm)", input(1)).w(px(100.)))
                    .child(label("Písmo (body)", input(2)).w(px(100.))),
            )
            .child(
                checkbox("page-numbers", "Číslovat stránky", form.page_numbers).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(form) = this.form() {
                            form.page_numbers = !form.page_numbers;
                        }
                        cx.notify();
                    }),
                ),
            )
            .child(
                checkbox("title", "Název poznámky jako nadpis", form.has_title).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(form) = this.form() {
                            form.has_title = !form.has_title;
                        }
                        cx.notify();
                    }),
                ),
            )
            .children(
                form.error
                    .clone()
                    .map(|error| div().text_color(color(theme::GOLD)).child(error)),
            )
            .child(buttons)
            .into_any_element()
    }

    pub(crate) fn render_exported(
        &self,
        result: &ExportResult,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pages = ui::plural(result.pages, "stránka", "stránky", "stránek");
        let problems = result.problems.iter().take(6).map(|problem| {
            div()
                .text_color(color(theme::GOLD))
                .child(format!("• {problem}"))
        });
        let more = result.problems.len().saturating_sub(6);
        ui::dialog("PDF je hotové")
            .child(format!("{} ({pages})", shorten(&result.path)))
            .when(!result.problems.is_empty(), |dialog| {
                dialog
                    .child("Tohle se nepodařilo zobrazit:")
                    .children(problems)
            })
            .when(more > 0, |dialog| {
                dialog.child(format!("a dalších {more}, úplný seznam je na konci PDF"))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::button("close", "Zavřít").on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.cancel(window, cx)),
                    ))
                    .child(ui::primary_button("open", "Otevřít").on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.confirm(window, cx)),
                    )),
            )
            .into_any_element()
    }
}

/// The work stops at the next check and writes nothing.
pub fn cancel(flag: &AtomicBool) {
    flag.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_paths() {
        assert_eq!(number(" 12,5 ", 6., 30.), Some(12.5));
        assert_eq!(number("12.5", 6., 30.), Some(12.5));
        for wrong in ["", "a", "5", "31", "NaN", "inf"] {
            assert_eq!(number(wrong, 6., 30.), None, "{wrong}");
        }
        assert_eq!(expand("/a/b.pdf"), PathBuf::from("/a/b.pdf"));
        assert_eq!(expand("~/a.pdf"), home().join("a.pdf"));
        assert_eq!(shorten(&home().join("a/b.pdf")), "~/a/b.pdf");
    }
}
