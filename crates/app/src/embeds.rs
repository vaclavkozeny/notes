//! Parts of the workspace that notes need: following links, inserting images
//! and searching in the note.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use gpui::{
    ClickEvent, Context, Entity, EntityId, Focusable, Image, ImageFormat, Subscription, Window,
    div, prelude::*, px,
};
use jiff::ZonedDateTime;
use notes_core::attachments;
use notes_core::links::{LinkIndex, LinkKind};
use notes_core::search::{Options as SearchOptions, Query};

use crate::assets;
use crate::editor::{Editor, EditorEvent, LinkTarget};
use crate::keymap::{Confirm, FindBack};
use crate::media::Targets;
use crate::theme::{self, color};
use crate::ui;
use crate::workspace::{Modal, Prompt, Workspace};

pub enum ImageSource {
    Clipboard(Image),
    File(PathBuf),
}

/// Images waiting for their folder to be created.
pub struct PendingImages {
    pub dir: PathBuf,
    images: Vec<ImageSource>,
    editor: EntityId,
}

pub struct FindBar {
    pub(crate) input: Entity<Editor>,
    _subscription: Subscription,
}

fn extension(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Png => Some("png"),
        ImageFormat::Jpeg => Some("jpg"),
        ImageFormat::Webp => Some("webp"),
        ImageFormat::Gif => Some("gif"),
        ImageFormat::Svg => Some("svg"),
        _ => None,
    }
}

impl Workspace {
    pub(crate) fn on_editor_event(
        &mut self,
        editor: &Entity<Editor>,
        event: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditorEvent::Changed => {
                if let Some(ix) = self.document_index(editor.entity_id())
                    && self.documents[ix].conflict.is_none()
                {
                    self.schedule_save(ix, cx);
                }
                cx.notify();
            }
            EditorEvent::Follow(target) => self.follow(editor, target.clone(), window, cx),
            EditorEvent::Zoom(delta) => self.zoom_text(*delta, cx),
            EditorEvent::PasteImage(image) => {
                let images = vec![ImageSource::Clipboard(image.clone())];
                self.insert_images(editor.entity_id(), images, window, cx);
            }
            EditorEvent::DropFiles(paths) => {
                let images: Vec<_> = paths
                    .iter()
                    .filter(|path| markdown::preview::is_image(&path.to_string_lossy()))
                    .map(|path| ImageSource::File(path.clone()))
                    .collect();
                if images.len() < paths.len() {
                    self.show("Do poznámky jdou vložit jen obrázky.", cx);
                }
                if !images.is_empty() {
                    self.insert_images(editor.entity_id(), images, window, cx);
                }
            }
        }
    }

    fn follow(
        &mut self,
        editor: &Entity<Editor>,
        target: LinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.document_index(editor.entity_id()) else {
            return;
        };
        let source = self.documents[ix].path.clone();
        let (text, kind) = match &target {
            LinkTarget::Url(url) => {
                let lower = url.to_lowercase();
                let is_web = ["http://", "https://", "mailto:"]
                    .iter()
                    .any(|scheme| lower.starts_with(scheme));
                if is_web {
                    return cx.open_url(url);
                }
                if url.contains("://") {
                    return self.show(format!("Tenhle odkaz neumím otevřít: {url}"), cx);
                }
                (url, LinkKind::Markdown)
            }
            LinkTarget::Note(name) => (name, LinkKind::Wiki),
        };
        let (path, heading) = match text.split_once('#') {
            Some((path, heading)) => (path.trim(), Some(heading.to_owned())),
            None => (text.trim(), None),
        };
        if path.is_empty() {
            if let Some(heading) = heading {
                editor.update(cx, |editor, cx| editor.show_heading(&heading, cx));
            }
            return;
        }
        match self.media.resolve(path, kind, &source) {
            Some(found) => {
                self.pending_heading = heading.map(|heading| (found.clone(), heading));
                self.open(found, window, cx);
            }
            None => {
                let name = path.rsplit('/').next().unwrap_or(path).to_owned();
                let dir = source.parent().unwrap_or(&self.vault.work_root);
                let dir = dir.to_path_buf();
                self.prompt(Prompt::NewNote { dir }, window, cx);
                if let Some(Modal::Prompt { input, .. }) = &self.modal {
                    let end = name.len();
                    input.update(cx, |input, cx| input.set_input(&name, 0..end, cx));
                }
            }
        }
    }

    fn insert_images(
        &mut self,
        editor: EntityId,
        images: Vec<ImageSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.document_index(editor) else {
            return;
        };
        let note = &self.documents[ix].path;
        let dir = match attachments::folder(&self.vault, &self.config.attachments, note) {
            Ok(dir) => dir,
            Err(error) => return self.show(format!("Obrázek nejde uložit: {error}"), cx),
        };
        let pending = PendingImages {
            dir,
            images,
            editor,
        };
        if pending.dir.is_dir() {
            return self.save_images(pending, cx);
        }
        self.modal = Some(Modal::ConfirmFolder(pending));
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn save_images(&mut self, pending: PendingImages, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let files = self.files.clone();
        let work_tree = self.work_tree.clone();
        let editor = pending.editor;
        let stem = ZonedDateTime::now()
            .strftime("Pasted image %Y%m%d%H%M%S")
            .to_string();
        let work = cx.background_executor().spawn(async move {
            let _guard = work_tree.read().unwrap_or_else(PoisonError::into_inner);
            let mut paths = Vec::new();
            for image in pending.images {
                paths.push(save_image(image, &pending.dir, &stem, &vault.work_root)?);
            }
            let all = files.iter().chain(&paths).map(PathBuf::as_path);
            let mut all: Vec<_> = all.collect();
            all.sort();
            all.dedup();
            let index = LinkIndex::new(&vault, all);
            let links = paths.iter().map(|path| index.shortest_target(path));
            let links: Vec<_> = links.map(|target| format!("![[{target}]]")).collect();
            Ok::<_, String>((links.join("\n"), index))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok((links, index)) => {
                    this.media.set_links(index);
                    this.files_changed();
                    let ix = this.document_index(editor);
                    if let Some(editor) = ix.and_then(|ix| this.documents[ix].editor()) {
                        editor.update(cx, |editor, cx| editor.insert_at_cursor(&links, cx));
                    }
                }
                Err(error) => this.show(format!("Obrázek nejde vložit: {error}"), cx),
            });
        })
        .detach();
    }

    // Searching in the note.

    pub(crate) fn show_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active.and_then(|ix| self.documents[ix].editor()) else {
            return;
        };
        let selected = editor.read(cx).selected_text().to_owned();
        if self.find.is_none() {
            let fonts = self.ui_fonts.clone();
            let input = cx.new(|cx| Editor::input("Najít v poznámce…", fonts, cx));
            let subscription = cx.subscribe(&input, |this, _, event, cx| {
                if matches!(event, EditorEvent::Changed) {
                    this.apply_find(true, cx);
                }
            });
            self.find = Some(FindBar {
                input,
                _subscription: subscription,
            });
        }
        if let Some(find) = &self.find {
            let input = find.input.clone();
            input.focus_handle(cx).focus(window, cx);
            input.update(cx, |input, cx| {
                let text = if selected.is_empty() || selected.contains('\n') {
                    input.text().to_owned()
                } else {
                    selected
                };
                input.set_input(&text, 0..text.len(), cx);
            });
        }
        cx.notify();
    }

    /// Highlights matches in the active note and optionally goes to the first.
    pub(crate) fn apply_find(&mut self, jump: bool, cx: &mut Context<Self>) {
        let editor = self.active.and_then(|ix| self.documents[ix].editor());
        let (Some(find), Some(editor)) = (&self.find, editor) else {
            return;
        };
        let text = find.input.read(cx).text().to_owned();
        let query = (!text.is_empty())
            .then(|| Query::new(&text, SearchOptions::default()).ok())
            .flatten();
        editor.update(cx, |editor, cx| {
            editor.set_find(query, cx);
            if jump {
                editor.find_next(None, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let editor = self.active.and_then(|ix| self.documents[ix].editor());
        if let (Some(_), Some(editor)) = (&self.find, editor) {
            editor.update(cx, |editor, cx| editor.find_next(Some(forward), cx));
            cx.notify();
        }
    }

    pub(crate) fn close_find(&mut self, cx: &mut Context<Self>) {
        self.find = None;
        for editor in self.documents.iter().filter_map(|d| d.editor()) {
            editor.update(cx, |editor, cx| editor.set_find(None, cx));
        }
        cx.notify();
    }

    pub(crate) fn render_find(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let find = self.find.as_ref()?;
        let editor = self.documents[self.active?].editor()?.read(cx);
        let (current, count) = editor.find_position();
        let icon = |id: &'static str, name: &'static str| {
            div()
                .id(id)
                .p_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|style| style.bg(color(theme::HIGHLIGHT)))
                .child(assets::icon(name, 15., color(theme::SUBTLE)))
        };
        Some(
            div()
                .key_context("Menu FindBar")
                .flex_none()
                .px_4()
                .py_2()
                .flex()
                .items_center()
                .gap_2()
                .bg(color(theme::SURFACE))
                .on_action(cx.listener(|this, _: &Confirm, _, cx| this.find_step(true, cx)))
                .on_action(cx.listener(|this, _: &FindBack, _, cx| this.find_step(false, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .max_w(px(360.))
                        .child(ui::field().child(find.input.clone())),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(color(theme::MUTED))
                        .child(format!("{current}/{count}")),
                )
                .child(
                    icon("find-previous", "chevron-up").on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.find_step(false, cx)),
                    ),
                )
                .child(
                    icon("find-next", "chevron-down").on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.find_step(true, cx)),
                    ),
                )
                .child(icon("find-close", "x").on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| {
                        this.close_find(cx);
                        this.focus_editor(window, cx);
                    },
                ))),
        )
    }
}

fn save_image(
    image: ImageSource,
    dir: &Path,
    stem: &str,
    work_root: &Path,
) -> Result<PathBuf, String> {
    let text = |error: std::io::Error| error.to_string();
    match image {
        ImageSource::Clipboard(image) => {
            let extension = extension(image.format).ok_or("neznámý formát ze schránky")?;
            attachments::save(dir, stem, extension, &image.bytes).map_err(text)
        }
        // Files from the vault are only linked.
        ImageSource::File(path) if path.starts_with(work_root) => Ok(path),
        ImageSource::File(path) => {
            let content = std::fs::read(&path).map_err(text)?;
            let part = |part: Option<&std::ffi::OsStr>| {
                part.unwrap_or_default().to_string_lossy().into_owned()
            };
            // Characters that would end the link.
            let stem = part(path.file_stem()).replace(['[', ']', '|', '#', '^'], "-");
            attachments::save(dir, &stem, &part(path.extension()), &content).map_err(text)
        }
    }
}

/// Targets for the `[[` menu: names of notes and of all files with folders.
pub fn link_targets(index: &LinkIndex, files: &[PathBuf], root: &Path) -> [Targets; 2] {
    let target = |path: &PathBuf| {
        let target = index.shortest_target(path);
        let target = target.strip_suffix(".md").unwrap_or(&target).to_owned();
        let folder = path.parent().and_then(|dir| dir.strip_prefix(root).ok());
        let folder = folder.unwrap_or(Path::new("")).to_string_lossy();
        (target, folder.into_owned())
    };
    let is_note = |path: &&PathBuf| path.extension().is_some_and(|e| e == "md");
    [
        files.iter().filter(is_note).map(target).collect(),
        files.iter().map(target).collect(),
    ]
}
