//! Choosing another folder and whether it synchronizes by itself.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, ClickEvent, Context, PathPromptOptions, SharedString, Window, div, prelude::*, px,
};
use notes_core::config::{Change, Config, Folder, Setting};
use notes_core::vault::Vault;

use crate::assets::icon;
use crate::theme::{self, color};
use crate::ui;
use crate::workspace::{Modal, Workspace};

/// Two last parts, because names like `content` say little.
pub(crate) fn short_name(path: &Path) -> String {
    let parts: Vec<_> = path.iter().collect();
    let last: PathBuf = parts[parts.len().saturating_sub(2)..].iter().collect();
    last.to_string_lossy().trim_start_matches('/').to_owned()
}

fn is_in_git(path: &Path) -> bool {
    path.ancestors().any(|dir| dir.join(".git").exists())
}

/// Whether to synchronize, `None` when the user has to be asked first.
pub(crate) fn auto_sync(config: &Config, folder: &Folder, root: &Path) -> Option<bool> {
    let own = config.auto_sync.get(&*root.to_string_lossy());
    let is_known = folder.vault.is_some() && !folder.sync_undecided;
    own.copied().or_else(|| {
        (is_known || !config.sync.enabled || !is_in_git(root)).then_some(config.sync.enabled)
    })
}

impl Workspace {
    pub(crate) fn show_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.folders.iter().filter_map(|f| f.vault.clone());
        self.modal = Some(Modal::Folders(paths.filter(|p| p.is_dir()).collect()));
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_editor(window, cx);
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Otevřít složku s poznámkami".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        this.switch_folder(path, window, cx);
                    }
                }
                Ok(Err(error)) => this.show(format!("Složku nejde vybrat: {error}"), cx),
                // Cancelled.
                Ok(Ok(None)) | Err(_) => {}
            });
        })
        .detach();
    }

    pub(crate) fn switch_folder(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closing {
            return;
        }
        self.modal = None;
        match Vault::open(path) {
            Ok(vault) if vault == *self.vault => self.focus_editor(window, cx),
            Ok(vault) => {
                if self.try_quit(window, cx) {
                    self.next = Some(vault);
                    self.leave(window, cx);
                } else {
                    // Continues once everything is saved.
                    self.next = Some(vault);
                }
            }
            Err(error) => self.show(format!("{}: {error}", path.display()), cx),
        }
        cx.notify();
    }

    /// Everything is saved: opens the next folder or ends.
    pub(crate) fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(vault) = self.next.take() else {
            return cx.quit();
        };
        let config = self.config.clone();
        let session = self.session(cx);
        window.defer(cx, move |window, cx| {
            window.replace_root(cx, |window, cx| {
                Self::new(vault, config, session, Vec::new(), window, cx)
            });
        });
    }

    /// Remembers the choice for this folder.
    pub(crate) fn set_auto_sync(&mut self, is_on: bool, cx: &mut Context<Self>) {
        let key = self.vault.work_root.to_string_lossy().into_owned();
        let change = Change {
            table: "auto_sync",
            key: key.clone(),
            value: Some(Setting::Flag(is_on)),
        };
        self.message = None;
        let config = Config::change(&[change]).unwrap_or_else(|error| {
            // It has to work at least until the end.
            self.show(format!("Volbu syncu nejde uložit: {error}"), cx);
            let mut config = self.config.clone();
            config.auto_sync.insert(key, is_on);
            config
        });
        self.apply_config(config, cx);
        self.save_session(cx);
        cx.notify();
    }

    pub(crate) fn answer_sync(&mut self, is_on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = None;
        self.set_auto_sync(is_on, cx);
        self.focus_editor(window, cx);
    }

    pub(crate) fn render_ask_sync(&self, cx: &mut Context<Self>) -> AnyElement {
        ui::dialog("Synchronizovat tuhle složku automaticky?")
            .child(
                div()
                    .text_color(color(theme::SUBTLE))
                    .child(self.vault.work_root.to_string_lossy().into_owned()),
            )
            .child(
                "Složka je v gitu. Automatický sync by změny sám commitoval a odesílal na remote, \
                 u webu tím může pokaždé spustit nasazení. Ručně odešleš změny, až budeš chtít. \
                 Volbu jde kdykoli změnit ve spodní liště.",
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::button("auto", "Automaticky").on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.answer_sync(true, window, cx),
                    )))
                    .child(
                        ui::primary_button("manual", "Jen ručně").on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| this.answer_sync(false, window, cx),
                        )),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_folders(&self, paths: &[PathBuf], cx: &mut Context<Self>) -> AnyElement {
        let row = |ix: usize, path: &PathBuf| {
            let is_current = *path == self.vault.work_root;
            let target = path.clone();
            div()
                .id(("folder", ix))
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|style| style.bg(color(theme::HIGHLIGHT)))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().flex_1().min_w_0().truncate().child(short_name(path)))
                        .when(is_current, |row| {
                            row.child(icon("check", 14., color(theme::ACCENT)))
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .truncate()
                        .text_color(color(theme::MUTED))
                        .child(path.to_string_lossy().into_owned()),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.switch_folder(&target, window, cx)
                }))
        };
        let current = &self.vault.work_root;
        let all = std::iter::once(current).chain(paths.iter().filter(|path| *path != current));
        ui::dialog("Otevřít složku")
            .child(
                div()
                    .id("folders")
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(all.enumerate().map(|(ix, path)| row(ix, path))),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::button("cancel", "Zrušit").on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.cancel(window, cx)),
                    ))
                    .child(ui::primary_button("confirm", "Vybrat jinou…").on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.confirm(window, cx)),
                    )),
            )
            .into_any_element()
    }

    /// Name of the folder at the bottom of the sidebar.
    pub(crate) fn render_folder(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .id("switch-folder")
            .flex_none()
            .mx_2()
            .my_1()
            .px_2()
            .h(px(28.))
            .flex()
            .items_center()
            .gap_2()
            .rounded_md()
            .cursor_pointer()
            .text_color(color(theme::SUBTLE))
            .hover(|style| style.bg(color(theme::OVERLAY)))
            .child(icon("book", 15., color(theme::SUBTLE)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(short_name(&self.vault.work_root))),
            )
            .child(icon("chevrons-up-down", 14., color(theme::MUTED)))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.show_folders(window, cx)))
    }

    /// The switch in the bottom bar and sending by hand.
    pub(crate) fn render_sync_switch(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_on = self.auto_sync;
        let button = |id: &'static str| {
            div()
                .id(id)
                .flex_none()
                .p(px(3.))
                .rounded_md()
                .cursor_pointer()
                .hover(|style| style.bg(color(theme::OVERLAY)))
        };
        let (name, tint) = if is_on {
            ("refresh-cw", theme::FOAM)
        } else {
            ("refresh-cw-off", theme::MUTED)
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            // The switch does not move, a second click must not send anything.
            .when(!is_on, |bar| {
                bar.child(
                    button("send")
                        .child(icon("cloud-upload", 15., color(theme::SUBTLE)))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.request_sync(window, cx)
                        })),
                )
            })
            .child(
                button("auto-sync")
                    .child(icon(name, 15., color(tint)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_auto_sync(!is_on, cx);
                        if this.message.is_none() {
                            this.show(
                                if is_on {
                                    "Automatický sync je vypnutý, odesíláš ručně."
                                } else {
                                    "Automatický sync je zapnutý."
                                },
                                cx,
                            );
                        }
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_repository_is_never_synchronized_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("web/content");
        std::fs::create_dir_all(&root).unwrap();
        let mut config = Config::default();
        let mut folder = Folder::default();
        assert_eq!(auto_sync(&config, &folder, &root), Some(true));
        std::fs::create_dir(dir.path().join("web/.git")).unwrap();
        assert_eq!(auto_sync(&config, &folder, &root), None);
        // Closed before the answer.
        folder.vault = Some(root.clone());
        folder.sync_undecided = true;
        assert_eq!(auto_sync(&config, &folder, &root), None);
        let key = root.to_string_lossy().into_owned();
        config.auto_sync.insert(key, false);
        assert_eq!(auto_sync(&config, &folder, &root), Some(false));
        config.auto_sync.clear();
        config.sync.enabled = false;
        assert_eq!(auto_sync(&config, &folder, &root), Some(false));
    }

    #[test]
    fn names() {
        assert_eq!(short_name(Path::new("/home/a/web/content")), "web/content");
        assert_eq!(short_name(Path::new("/a")), "a");
    }
}
