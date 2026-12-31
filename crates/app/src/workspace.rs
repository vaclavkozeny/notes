//! Main window: sidebar, tabs, saving and file operations.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EntityId, FocusHandle, Focusable, MouseButton,
    MouseDownEvent, Pixels, Point, Render, ScrollHandle, SharedString, Subscription, Task, Window,
    anchored, deferred, div, prelude::*, px,
};
use jiff::ZonedDateTime;
use notes_core::appearance::Appearance;
use notes_core::attachments;
use notes_core::categories::Categories;
use notes_core::config::{APP_NAME, Config, ExportChoice, Folder, Session};
use notes_core::disk::{self, Fingerprint, SaveError};
use notes_core::links::{self, LinkIndex, RenamePlan};
use notes_core::tasks::{Fields, Index};
use notes_core::vault::{self, FileKind, Vault, file_kind};
use notes_core::watch::{self, Change, Watcher};
use notes_sync::{Blocked, Engine, Options, State, Status, WorkTreeLock};

use crate::assets::icon;
use crate::canvas::{Canvas, CanvasEvent};
use crate::document::{self, Conflict, DiskChange, DiskState, Document, Loaded, View};
use crate::editor::{Editor, Fonts, Look};
use crate::embeds::{self, FindBar, PendingImages};
use crate::export_view::{self, ExportForm, ExportResult};
use crate::folders;
use crate::git_panel::GitPanel;
use crate::keymap::*;
use crate::math_commands;
use crate::media::Media;
use crate::palette::{Palette, PaletteEvent};
use crate::planner::{Job, Mode, Planner};
use crate::ribbon::RIBBON;
use crate::search_panel::{SearchEvent, SearchPanel};
use crate::settings::{SettingsForm, Zoom};
use crate::status::{self, Counts};
use crate::sync_view;
use crate::theme::{self, color};
use crate::timing;
use crate::tree::{Tree, TreeEvent};
use crate::ui;

/// Below this width the sidebar covers the note instead of squeezing it.
const NARROW: f32 = 640.;
pub(crate) const TOP_BAR: f32 = 40.;
/// Strip beside the note in the color of the bars.
const EDGE: f32 = 8.;
const TAB: f32 = 180.;
const SMALLEST_TAB: f32 = 72.;
const CLOSING_LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sidebar {
    Files,
    Search,
    Git,
}

pub(crate) enum Prompt {
    NewNote { dir: PathBuf },
    NewFolder { dir: PathBuf },
    Rename { path: PathBuf },
}

pub(crate) enum Modal {
    Palette(Entity<Palette>, #[allow(dead_code)] Subscription),
    Prompt {
        prompt: Prompt,
        input: Entity<Editor>,
        error: Option<SharedString>,
    },
    ConfirmTrash(PathBuf),
    ConfirmRename(RenamePlan),
    /// Closing would lose changes that collide with the file on disk.
    ConfirmDiscard(Option<EntityId>),
    /// Images go to a folder that does not exist yet.
    ConfirmFolder(PendingImages),
    /// The same for a new task.
    ConfirmTaskFolder {
        dir: PathBuf,
        title: String,
        fields: Fields,
    },
    /// The same for a new drawing.
    ConfirmDrawingFolder(PathBuf),
    Settings(SettingsForm),
    Export(ExportForm),
    /// Set the flag to stop it.
    Exporting(Arc<AtomicBool>),
    Exported(ExportResult),
    SyncLog,
    /// Recently opened ones.
    Folders(Vec<PathBuf>),
    /// A repository opened for the first time.
    AskSync,
    /// The last commit and push are running.
    Closing,
}

pub struct Workspace {
    pub(crate) vault: Arc<Vault>,
    pub(crate) config: Config,
    pub(crate) fonts: Fonts,
    /// For text fields and everything around the notes.
    pub(crate) ui_fonts: Fonts,
    tab_scroll: ScrollHandle,
    pub(crate) files: Vec<PathBuf>,
    pub(crate) documents: Vec<Document>,
    pub(crate) active: Option<usize>,
    /// Most recently used first.
    recent: Vec<PathBuf>,
    tree: Entity<Tree>,
    pub(crate) search: Entity<SearchPanel>,
    pub(crate) git: Entity<GitPanel>,
    pub(crate) sidebar: Sidebar,
    pub(crate) sidebar_visible: bool,
    pub(crate) narrow: bool,
    pub(crate) modal: Option<Modal>,
    pub(crate) zoom: Zoom,
    pub(crate) counts: Counts,
    /// Tab with an open menu and its place.
    tab_menu: Option<(EntityId, Point<Pixels>)>,
    pub(crate) message: Option<SharedString>,
    /// Focused when there is no open note.
    focus: FocusHandle,
    /// Focused while a dialog without an input is open.
    pub(crate) modal_focus: FocusHandle,
    pub(crate) sync: Option<Engine>,
    pub(crate) sync_status: Option<Status>,
    /// Ends with the engine, so an old one cannot report any more.
    sync_updates: Option<Task<()>>,
    /// Whether this folder is committed and pushed by itself.
    pub(crate) auto_sync: bool,
    pub(crate) sync_undecided: bool,
    /// Other folders known from before.
    pub(crate) folders: Vec<Folder>,
    /// Opens instead of the end of the application.
    pub(crate) next: Option<Vault>,
    pub(crate) work_tree: WorkTreeLock,
    pub(crate) closing: bool,
    _watcher: Option<Watcher>,
    _subscriptions: Vec<Subscription>,
    pub(crate) media: Rc<Media>,
    /// Markers hidden away from the cursor.
    live: bool,
    pub(crate) find: Option<FindBar>,
    /// Heading to show once this note is open.
    pub(crate) pending_heading: Option<(PathBuf, String)>,
    pub(crate) planner: Entity<Planner>,
    pub(crate) task_jobs: mpsc::UnboundedSender<Job>,
    task_index: Arc<Mutex<Index>>,
    /// Last used options for PDF.
    pub(crate) export: ExportChoice,
    /// The newest scan of the vault; results of older ones are ignored.
    scan: u64,
}

impl Workspace {
    pub fn new(
        vault: Vault,
        config: Config,
        mut session: Session,
        problems: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let vault = Arc::new(vault);
        let root = vault.work_root.clone();
        let (fonts, ui_fonts) = fonts(&config);
        session.enter(&root);
        let auto_sync = folders::auto_sync(&config, &session.current, &root);
        let expanded: HashSet<PathBuf> = session.current.expanded.iter().cloned().collect();
        let tree = cx.new(|cx| Tree::new(root.clone(), expanded, cx));
        let search = cx.new(|cx| SearchPanel::new(root.clone(), ui_fonts.clone(), cx));
        let git = cx.new(|cx| GitPanel::new(root.clone(), ui_fonts.clone(), cx));
        let planner = cx.new(|cx| Planner::new(ui_fonts.clone(), cx));
        let (task_jobs, jobs) = mpsc::unbounded();
        Self::start_task_jobs(jobs, cx);
        let subscriptions = vec![
            cx.subscribe_in(&planner, window, Self::on_planner_event),
            cx.subscribe_in(&tree, window, Self::on_tree_event),
            cx.subscribe_in(&search, window, Self::on_search_event),
            cx.subscribe_in(&git, window, Self::on_git_event),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    // The watcher may have missed something.
                    this.check_documents(None, cx);
                } else {
                    this.save_all(cx);
                }
            }),
        ];
        let workspace = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            workspace
                .update(cx, |this, cx| this.try_quit(window, cx))
                .unwrap_or(true)
        });

        let mut this = Self {
            vault,
            config,
            fonts,
            ui_fonts,
            tab_scroll: ScrollHandle::new(),
            files: Vec::new(),
            documents: Vec::new(),
            active: None,
            recent: Vec::new(),
            tree,
            search,
            git,
            sidebar: Sidebar::Files,
            sidebar_visible: true,
            narrow: false,
            modal: None,
            zoom: Zoom::default(),
            counts: Counts::default(),
            tab_menu: None,
            message: problems.first().cloned().map(SharedString::from),
            focus: cx.focus_handle(),
            modal_focus: cx.focus_handle(),
            sync: None,
            sync_status: None,
            sync_updates: None,
            auto_sync: auto_sync == Some(true),
            sync_undecided: auto_sync.is_none(),
            folders: std::mem::take(&mut session.folders),
            next: None,
            work_tree: WorkTreeLock::default(),
            closing: false,
            _watcher: None,
            media: Rc::default(),
            live: true,
            find: None,
            pending_heading: None,
            planner,
            task_jobs,
            task_index: Arc::default(),
            export: session.export.clone(),
            scan: 0,
            _subscriptions: subscriptions,
        };
        this.focus.focus(window, cx);
        // A click on an empty place must not take the keyboard from the note.
        let subscription = cx.on_focus(&this.focus.clone(), window, |this, window, cx| {
            let is_open = this.active.is_some() || this.planner.read(cx).visible;
            if is_open && this.modal.is_none() {
                this.focus_editor(window, cx);
            }
        });
        this._subscriptions.push(subscription);
        this.media
            .set_math_usage(session.math_usage.clone().into_iter().collect());
        // The first formula should not wait for the list of commands.
        cx.background_executor()
            .spawn(async { math_commands::COMMANDS.len() })
            .detach();
        this.media.set_fonts(&this.fonts.text, &this.fonts.code);
        cx.set_global(ui::TipFont(this.ui_fonts.text.clone()));
        this.start_clock(cx);
        this.start_sync(cx);
        this.watch(cx);
        this.rescan(cx);
        let mode = Mode::from_name(&session.current.planner);
        if session.current.planner_open {
            this.show_planner(mode, window, cx);
        } else if let Some(mode) = mode {
            this.planner
                .update(cx, |planner, cx| planner.show(mode, cx));
        }
        this.restore(session.current, window, cx);
        if this.sync_undecided {
            this.modal = Some(Modal::AskSync);
            this.modal_focus.focus(window, cx);
        }
        this
    }

    pub(crate) fn show(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.message = Some(message.into());
        cx.notify();
    }

    pub(crate) fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.vault.work_root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    }

    // Synchronization.

    pub(crate) fn start_sync(&mut self, cx: &mut Context<Self>) {
        let config = &self.config.sync;
        let options = Options {
            automatic: self.auto_sync,
            delay: Duration::from_secs(config.delay_s),
            max_delay: Duration::from_secs(config.max_delay_s),
            ..Options::default()
        };
        let (sender, mut receiver) = mpsc::unbounded();
        let engine = Engine::start(
            self.vault.work_root.clone(),
            options,
            self.work_tree.clone(),
            move |status| {
                let _ = sender.unbounded_send(status);
            },
        );
        match engine {
            Ok(engine) => self.sync = Some(engine),
            Err(error) => return self.show(format!("Synchronizace neběží: {error}"), cx),
        }
        self.sync_updates = Some(cx.spawn(async move |this, cx| {
            while let Some(status) = receiver.next().await {
                let result = this.update(cx, |this, cx| {
                    this.git.update(cx, |git, cx| git.set_status(&status, cx));
                    if status.state != State::Running {
                        this.refresh_git(cx);
                    }
                    this.sync_status = Some(status);
                    cx.notify();
                });
                if result.is_err() {
                    return;
                }
            }
        }));
    }

    pub(crate) fn files_changed(&self) {
        if let Some(sync) = &self.sync {
            sync.changed();
        }
    }

    pub(crate) fn sync_now(&mut self, message: &str, cx: &mut Context<Self>) {
        self.flush_all(cx);
        // The end waits for it even if it has not started yet.
        if let Some(status) = &mut self.sync_status
            && status.state != State::Off
        {
            status.state = State::Running;
            cx.notify();
        }
        if let Some(sync) = &self.sync {
            sync.sync_now(message);
        }
    }

    fn open_terminal(&mut self, cx: &mut Context<Self>) {
        let root = self.sync_status.as_ref().and_then(|s| s.root.clone());
        let root = root.unwrap_or_else(|| self.vault.work_root.clone());
        if let Err(error) = sync_view::open_terminal(self.config.terminal.as_deref(), &root) {
            self.show(error, cx);
        }
    }

    // Tree and changes on disk.

    fn watch(&mut self, cx: &mut Context<Self>) {
        let (sender, mut receiver) = mpsc::unbounded();
        let root = self.vault.work_root.clone();
        // Registering thousands of folders takes a while.
        let start = cx.background_executor().spawn(async move {
            watch::watch(&root, move |change| {
                let _ = sender.unbounded_send(change);
            })
        });
        cx.spawn(async move |this, cx| {
            let watcher = start.await;
            let started = this.update(cx, |this, cx| match watcher {
                Ok(watcher) => this._watcher = Some(watcher),
                Err(error) => this.show(format!("Změny na disku nejde sledovat: {error}"), cx),
            });
            if started.is_err() {
                return;
            }
            while let Some(change) = receiver.next().await {
                let result = this.update(cx, |this, cx| {
                    this.files_changed();
                    this.refresh_git(cx);
                    this.rescan(cx);
                    match change {
                        Change::Paths(paths) => {
                            this.media.forget(paths.iter().map(PathBuf::as_path));
                            this.redraw_active(cx);
                            this.check_documents(Some(paths), cx);
                        }
                        Change::Unknown => this.check_documents(None, cx),
                    }
                });
                if result.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn redraw_active(&self, cx: &mut Context<Self>) {
        if let Some(editor) = self.active.and_then(|ix| self.documents[ix].editor()) {
            editor.update(cx, |_, cx| cx.notify());
        }
    }

    pub(crate) fn rescan(&mut self, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let tasks = self.task_index.clone();
        let epoch = self.planner.read(cx).epoch();
        self.scan += 1;
        let scan_id = self.scan;
        let scan = cx.background_executor().spawn(async move {
            let nodes = vault.scan();
            let files = vault::files(&nodes);
            let index = LinkIndex::new(&vault, files.iter().map(PathBuf::as_path));
            let targets = embeds::link_targets(&index, &files, &vault.work_root);
            let appearance = Appearance::load(&vault.work_root);
            (nodes, files, index, targets, appearance)
        });
        cx.spawn(async move |this, cx| {
            let (nodes, files, index, [notes, all], appearance) = scan.await;
            let listed = files.clone();
            let Ok(Some(root)) = this.update(cx, |this, cx| {
                if scan_id != this.scan {
                    return None;
                }
                // Saving a note does not change where links lead.
                if this.files != files {
                    this.files = files;
                    this.media.set_links(index);
                    this.media.set_link_targets(notes, all);
                    this.redraw_active(cx);
                }
                timing::report("tree loaded", timing::start());
                this.tree.update(cx, |tree, cx| tree.set_nodes(nodes, cx));
                this.on_appearance(appearance, cx);
                Some(this.vault.work_root.clone())
            }) else {
                return;
            };
            // Tasks need the content of all notes, the tree does not wait for it.
            let read = cx.background_executor().spawn(async move {
                let mut index = tasks.lock().unwrap_or_else(PoisonError::into_inner);
                (index.update(&listed), Categories::load(&root))
            });
            let (tasks, categories) = read.await;
            let _ = this.update(cx, |this, cx| {
                if scan_id != this.scan {
                    return;
                }
                this.planner
                    .update(cx, |planner, cx| planner.set_tasks(tasks, epoch, cx));
                this.on_categories(categories, cx);
            });
        })
        .detach();
    }

    fn on_appearance(&mut self, result: std::io::Result<Appearance>, cx: &mut Context<Self>) {
        match result {
            Ok(appearance) => self
                .tree
                .update(cx, |tree, cx| tree.set_appearance(appearance, cx)),
            Err(error) => self.show(format!("Barvy a ikony nejde načíst: {error}"), cx),
        }
    }

    fn update_appearance(
        &mut self,
        change: impl FnOnce(&mut Appearance) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let root = self.vault.work_root.clone();
        let update = cx
            .background_executor()
            .spawn(async move { Appearance::update(&root, change) });
        cx.spawn(async move |this, cx| {
            let result = update.await;
            let _ = this.update(cx, |this, cx| {
                // The watcher does not report hidden folders.
                this.files_changed();
                this.on_appearance(result, cx);
            });
        })
        .detach();
    }

    /// Looks whether other programs changed open notes. `None` checks all.
    pub(crate) fn check_documents(
        &mut self,
        paths: Option<BTreeSet<PathBuf>>,
        cx: &mut Context<Self>,
    ) {
        for document in &self.documents {
            // A change of a parent folder concerns everything inside it.
            let concerned = paths.as_ref().is_none_or(|paths| {
                document
                    .path
                    .ancestors()
                    .any(|ancestor| paths.contains(ancestor))
            });
            if !concerned {
                continue;
            }
            let id = document.id();
            let state = document.disk.clone();
            let check = cx
                .background_executor()
                .spawn(async move { document::check(&state) });
            cx.spawn(async move |this, cx| {
                let change = check.await;
                let _ = this.update(cx, |this, cx| this.on_disk_change(id, change, cx));
            })
            .detach();
        }
    }

    pub(crate) fn document_index(&self, id: EntityId) -> Option<usize> {
        self.documents
            .iter()
            .position(|document| document.id() == id)
    }

    fn on_disk_change(&mut self, id: EntityId, change: DiskChange, cx: &mut Context<Self>) {
        let Some(ix) = self.document_index(id) else {
            return;
        };
        let document = &mut self.documents[ix];
        match change {
            DiskChange::None => {
                // The other program put back what we knew.
                document.conflict = None;
                if document.is_dirty(cx) {
                    self.schedule_save(ix, cx);
                }
            }
            DiskChange::Changed(text) if document.is_same(&text, cx) => {
                accept(document, &text, cx);
            }
            DiskChange::Changed(text) if document.is_dirty(cx) => {
                document.conflict = Some(Conflict::Changed(text));
                document.autosave = None;
            }
            DiskChange::Changed(text) => match document.reload(&text, cx) {
                Ok(()) => accept(document, &text, cx),
                // Nothing may be written over a file that we do not understand.
                Err(_) => document.conflict = Some(Conflict::Changed(text)),
            },
            DiskChange::Deleted => {
                document.conflict = Some(Conflict::Deleted);
                document.autosave = None;
            }
            DiskChange::Unreadable(error) => {
                let message = format!("{}: {error}", self.relative(&self.documents[ix].path));
                self.show(message, cx);
            }
        }
        cx.notify();
    }

    fn resolve_conflict(
        &mut self,
        ix: usize,
        keep_mine: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = &mut self.documents[ix];
        match (document.conflict.take(), keep_mine) {
            (Some(Conflict::Changed(text)), true) => {
                let mut state = document::lock(&document.disk);
                state.fingerprint = Fingerprint::of(text.as_bytes());
                drop(state);
                self.save(ix, cx);
            }
            (Some(Conflict::Changed(text)), false) => match document.reload(&text, cx) {
                Ok(()) => accept(document, &text, cx),
                Err(error) => {
                    document.conflict = Some(Conflict::Changed(text));
                    self.show(format!("Soubor z disku nejde načíst: {error}"), cx);
                }
            },
            (Some(Conflict::Deleted), true) => {
                let dir = document.path.parent();
                let result = dir.map_or(Ok(()), std::fs::create_dir_all).and_then(|()| {
                    let text = document.content(cx).into_text()?;
                    disk::write_atomic(&document.path, text.as_bytes())?;
                    Ok(text)
                });
                match result {
                    Ok(text) => accept(document, &text, cx),
                    Err(error) => {
                        document.conflict = Some(Conflict::Deleted);
                        self.show(format!("Soubor nejde uložit: {error}"), cx);
                    }
                }
            }
            (Some(Conflict::Deleted), false) => self.remove_tab(ix, window, cx),
            (None, _) => {}
        }
        cx.notify();
    }

    // Saving.

    pub(crate) fn schedule_save(&mut self, ix: usize, cx: &mut Context<Self>) {
        let id = self.documents[ix].id();
        let delay = Duration::from_millis(self.config.autosave_ms);
        self.documents[ix].autosave = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(ix) = this.document_index(id) {
                    this.save(ix, cx);
                }
            });
        }));
    }

    fn save(&mut self, ix: usize, cx: &mut Context<Self>) {
        let document = &mut self.documents[ix];
        if document.conflict.is_some() || !document.is_dirty(cx) {
            return;
        }
        let id = document.id();
        let (content, revision) = (document.content(cx), document.revision(cx));
        let state = document.disk.clone();
        let write = cx
            .background_executor()
            .spawn(async move { document::write(&state, content, revision) });
        cx.spawn(async move |this, cx| {
            let result = write.await;
            let _ = this.update(cx, |this, cx| this.on_saved(id, revision, result, cx));
        })
        .detach();
    }

    fn on_saved(
        &mut self,
        id: EntityId,
        revision: u64,
        result: Result<(), SaveError>,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.document_index(id) else {
            return;
        };
        match result {
            Ok(()) => {
                let document = &mut self.documents[ix];
                document.saved_revision = document.saved_revision.max(revision);
            }
            Err(SaveError::Changed | SaveError::Deleted) => {
                let paths = [self.documents[ix].path.clone()].into();
                self.check_documents(Some(paths), cx);
            }
            Err(SaveError::Io(error)) => {
                let path = self.relative(&self.documents[ix].path);
                self.show(format!("{path} nejde uložit: {error}"), cx);
                // Do not give up, the disk may be only temporarily full.
                self.schedule_save(ix, cx);
            }
        }
        cx.notify();
    }

    fn save_all(&mut self, cx: &mut Context<Self>) {
        for ix in 0..self.documents.len() {
            self.save(ix, cx);
        }
    }

    /// Saves without returning to the event loop. Used before closing and
    /// before operations that work with files on disk.
    pub(crate) fn flush(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        self.documents[ix].settle(cx);
        let document = &mut self.documents[ix];
        if document.conflict.is_some() {
            return false;
        }
        if !document.is_dirty(cx) {
            return true;
        }
        let revision = document.revision(cx);
        let result = document::write(&document.disk, document.content(cx), revision);
        let ok = result.is_ok();
        let id = document.id();
        self.on_saved(id, revision, result, cx);
        ok
    }

    fn flush_all(&mut self, cx: &mut Context<Self>) -> bool {
        let mut all = true;
        for ix in 0..self.documents.len() {
            all &= self.flush(ix, cx);
        }
        all
    }

    // Drawings.

    fn on_canvas_event(
        &mut self,
        canvas: Entity<Canvas>,
        event: &CanvasEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            CanvasEvent::Changed => {
                if let Some(ix) = self.document_index(canvas.entity_id())
                    && self.documents[ix].conflict.is_none()
                {
                    self.schedule_save(ix, cx);
                }
                cx.notify();
            }
            CanvasEvent::Message(message) => self.show(*message, cx),
        }
    }

    pub(crate) fn new_drawing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.vault.work_root.join("-");
        match attachments::folder(&self.vault, &self.config.drawings, &root) {
            Ok(dir) if dir.is_dir() => self.create_drawing(dir, window, cx),
            Ok(dir) => {
                self.modal = Some(Modal::ConfirmDrawingFolder(dir));
                self.modal_focus.focus(window, cx);
                cx.notify();
            }
            Err(error) => self.show(format!("Kresbu nejde vytvořit: {error}"), cx),
        }
    }

    fn create_drawing(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let work_tree = self.work_tree.clone();
        let stem = ZonedDateTime::now()
            .strftime("Drawing %Y-%m-%d %H.%M.%S")
            .to_string();
        let create = cx.background_executor().spawn(async move {
            let _guard = work_tree.read().unwrap_or_else(PoisonError::into_inner);
            std::fs::create_dir_all(&dir)?;
            let content = drawing::format::empty_file();
            attachments::save(&dir, &stem, "excalidraw.md", content.as_bytes())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = create.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(path) => {
                    this.files_changed();
                    this.rescan(cx);
                    this.open(path, window, cx);
                }
                Err(error) => this.show(format!("Kresbu nejde vytvořit: {error}"), cx),
            });
        })
        .detach();
    }

    // Tabs.

    pub(crate) fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_at(path, None, window, cx);
    }

    fn open_at(
        &mut self,
        path: PathBuf,
        target: Option<(usize, std::ops::Range<usize>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match file_kind(&path) {
            FileKind::Note | FileKind::Drawing => {}
            FileKind::Base => {
                let text =
                    "Soubory .base nahrazuje kalendář (Ctrl+Shift+C) a kanban (Ctrl+Shift+K).";
                return self.show(text, cx);
            }
            FileKind::Other => return self.show("Tento typ souboru neumím otevřít.", cx),
        }
        if self.narrow {
            self.sidebar_visible = false;
        }
        if let Some(ix) = self.documents.iter().position(|d| d.path == path) {
            return self.activate(ix, target, window, cx);
        }
        let read = cx.background_executor().spawn({
            let path = path.clone();
            async move { document::load(&path) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let loaded = read.await;
            let _ = this.update_in(cx, |this, window, cx| match loaded {
                Ok(loaded) => {
                    let ix = match this.documents.iter().position(|d| d.path == path) {
                        Some(ix) => ix,
                        None => this.add_document(path, loaded, window, cx),
                    };
                    this.activate(ix, target, window, cx);
                }
                Err(error) => {
                    let message = format!("{} nejde otevřít: {error}", this.relative(&path));
                    this.show(message, cx);
                }
            });
        })
        .detach();
    }

    fn add_document(
        &mut self,
        path: PathBuf,
        loaded: Loaded,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let (Loaded::Note(text) | Loaded::Drawing(text, _)) = &loaded;
        let fingerprint = Fingerprint::of(text.as_bytes());
        let fonts = self.fonts.clone();
        let (view, subscription) = match loaded {
            Loaded::Note(text) => {
                let math = self.config.math.clone();
                let (media, live) = (self.media.clone(), self.live);
                let editor = cx.new(|cx| {
                    let mut editor = Editor::note(text, path.clone(), live, fonts, media, cx);
                    editor.set_assist(math);
                    editor
                });
                let subscription = cx.subscribe_in(&editor, window, Self::on_editor_event);
                (View::Note(editor), subscription)
            }
            Loaded::Drawing(_, scene) => {
                let canvas = cx.new(|cx| Canvas::new(*scene, fonts, cx));
                let subscription = cx.subscribe(&canvas, Self::on_canvas_event);
                (View::Drawing(canvas), subscription)
            }
        };
        self.documents.push(Document {
            path: path.clone(),
            disk: Arc::new(Mutex::new(DiskState {
                work_tree: self.work_tree.clone(),
                path,
                fingerprint,
                revision: 0,
            })),
            saved_revision: 0,
            conflict: None,
            autosave: None,
            is_pinned: false,
            view,
            _subscription: subscription,
        });
        self.documents.len() - 1
    }

    fn activate(
        &mut self,
        ix: usize,
        target: Option<(usize, std::ops::Range<usize>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hide_planner(cx);
        self.git.update(cx, |git, cx| git.close_diff(cx));
        self.active = Some(ix);
        self.tab_scroll.scroll_to_item(ix);
        self.message = None;
        let document = &self.documents[ix];
        let path = document.path.clone();
        let heading = self
            .pending_heading
            .take_if(|(wanted, _)| *wanted == path)
            .map(|(_, heading)| heading);
        let live = self.live;
        if let Some(editor) = document.editor() {
            editor.update(cx, |editor, cx| {
                if let Some((line, range)) = target {
                    editor.show_match(line, range, cx);
                }
                if editor.is_live() != live {
                    editor.set_live(live, cx);
                }
                if let Some(heading) = heading {
                    editor.show_heading(&heading, cx);
                }
            });
        }
        self.apply_find(false, cx);
        self.recent.retain(|recent| recent != &path);
        self.recent.insert(0, path.clone());
        self.tree.update(cx, |tree, cx| tree.reveal(&path, cx));
        window.set_window_title(&format!("{} – {APP_NAME}", title(&path)));
        self.focus_editor(window, cx);
        cx.notify();
    }

    pub(crate) fn focus_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.planner.read(cx).visible {
            return self.planner.focus_handle(cx).focus(window, cx);
        }
        match self.note_shown(cx) {
            Some(ix) => self.documents[ix].focus_handle(cx).focus(window, cx),
            None => self.focus.focus(window, cx),
        }
    }

    fn toggle_pin(&mut self, ix: usize, cx: &mut Context<Self>) {
        let document = &mut self.documents[ix];
        document.is_pinned = !document.is_pinned;
        self.tab_menu = None;
        self.save_session(cx);
        cx.notify();
    }

    fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_menu = None;
        if self.documents[ix].is_pinned {
            return self.show("Záložka je připnutá, nejdřív ji odepni.", cx);
        }
        if self.flush(ix, cx) {
            self.remove_tab(ix, window, cx);
        } else {
            let id = self.documents[ix].id();
            self.modal = Some(Modal::ConfirmDiscard(Some(id)));
            self.modal_focus.focus(window, cx);
            cx.notify();
        }
    }

    fn remove_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.documents.remove(ix);
        let next = match self.active {
            Some(active) if active > ix => Some(active - 1),
            Some(active) if active == ix => {
                (!self.documents.is_empty()).then(|| ix.min(self.documents.len() - 1))
            }
            other => other,
        };
        match next {
            Some(next) => self.activate(next, None, window, cx),
            None => {
                self.active = None;
                window.set_window_title(APP_NAME);
                self.focus.focus(window, cx);
                cx.notify();
            }
        }
    }

    fn switch_tab(&mut self, delta: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(active) = self.active {
            let ix = (active + delta) % self.documents.len();
            self.activate(ix, None, window, cx);
        }
    }

    // Session and quitting.

    fn restore(&mut self, session: Folder, window: &mut Window, cx: &mut Context<Self>) {
        let read = cx.background_executor().spawn(async move {
            let texts: Vec<_> = session
                .tabs
                .into_iter()
                .filter(|path| is_document(path))
                .filter_map(|path| Some((document::load(&path).ok()?, path)))
                .collect();
            (texts, session.active, session.pinned)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (texts, active, pinned) = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                for (text, path) in texts {
                    if path.starts_with(&this.vault.work_root)
                        && !this.documents.iter().any(|d| d.path == path)
                    {
                        let is_pinned = pinned.contains(&path);
                        let ix = this.add_document(path, text, window, cx);
                        this.documents[ix].is_pinned = is_pinned;
                    }
                }
                if this.active.is_none() && !this.documents.is_empty() {
                    let ix = this
                        .documents
                        .iter()
                        .position(|d| Some(&d.path) == active.as_ref())
                        .unwrap_or(0);
                    let show_planner = this.planner.read(cx).visible;
                    this.activate(ix, None, window, cx);
                    if show_planner {
                        this.show_planner(None, window, cx);
                    }
                    if this.modal.is_some() {
                        this.modal_focus.focus(window, cx);
                    }
                }
                this.save_session(cx);
            });
        })
        .detach();
    }

    pub(crate) fn session(&self, cx: &App) -> Session {
        let mut expanded: Vec<_> = self.tree.read(cx).expanded.iter().cloned().collect();
        expanded.sort();
        let current = Folder {
            vault: Some(self.vault.work_root.clone()),
            tabs: self.documents.iter().map(|d| d.path.clone()).collect(),
            pinned: (self.documents.iter())
                .filter(|document| document.is_pinned)
                .map(|document| document.path.clone())
                .collect(),
            active: self.active.map(|ix| self.documents[ix].path.clone()),
            expanded,
            planner_open: self.planner.read(cx).visible,
            planner: self.planner.read(cx).mode.name().into(),
            sync_undecided: self.sync_undecided,
        };
        Session {
            current,
            folders: self.folders.clone(),
            math_usage: self.media.math_usage().clone().into_iter().collect(),
            export: self.export.clone(),
        }
    }

    pub(crate) fn save_session(&self, cx: &App) {
        if let Err(error) = self.session(cx).save() {
            eprintln!("session was not saved: {error}");
        }
    }

    /// Returns whether the window may close.
    pub(crate) fn try_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing {
            // The second request does not want to wait.
            return true;
        }
        self.next = None;
        if !self.flush_all(cx) {
            self.modal = Some(Modal::ConfirmDiscard(None));
            self.modal_focus.focus(window, cx);
            cx.notify();
            return false;
        }
        self.finish(window, cx)
    }

    /// Lets the last commit and push run before the end.
    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.save_session(cx);
        self.store_zoom();
        let is_repository = self
            .sync_status
            .as_ref()
            .is_none_or(|status| status.state != State::Off);
        let is_running = (self.sync_status.as_ref()).is_some_and(|s| s.state == State::Running);
        let is_needed = is_repository && (self.auto_sync || is_running);
        let Some(sync) = self.sync.as_ref().filter(|_| is_needed) else {
            return true;
        };
        self.closing = true;
        let done = sync.close(CLOSING_LIMIT);
        let wait = cx.background_executor().spawn(async move {
            // The commit itself is not limited, but something could get stuck.
            let _ = done.recv_timeout(CLOSING_LIMIT * 4);
        });
        cx.spawn_in(window, async move |this, cx| {
            wait.await;
            let _ = this.update_in(cx, |this, window, cx| this.leave(window, cx));
        })
        .detach();
        self.modal = Some(Modal::Closing);
        self.modal_focus.focus(window, cx);
        cx.notify();
        false
    }

    // Search and quick open.

    fn on_search_event(
        &mut self,
        panel: &Entity<SearchPanel>,
        event: &SearchEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SearchEvent::Open { path, line, range } => {
                let target = Some((*line, range.clone()));
                self.open_at(path.clone(), target, window, cx);
            }
            SearchEvent::Search => {
                let open: HashMap<_, _> = self
                    .documents
                    .iter()
                    .filter(|d| d.editor().is_some() || d.is_dirty(cx))
                    .filter_map(|d| Some((d.path.clone(), d.content(cx).into_text().ok()?)))
                    .collect();
                panel.update(cx, |panel, cx| panel.search(open, cx));
            }
        }
    }

    fn quick_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.active.map(|ix| self.documents[ix].path.clone());
        let known: HashSet<&PathBuf> = self.files.iter().collect();
        let mut files: Vec<PathBuf> = self
            .recent
            .iter()
            .filter(|path| known.contains(path) && Some(*path) != current.as_ref())
            .cloned()
            .collect();
        let recent: HashSet<PathBuf> = files.iter().cloned().collect();
        files.extend(
            self.files
                .iter()
                .filter(|path| is_document(path) && !recent.contains(*path))
                .cloned(),
        );
        let fonts = self.ui_fonts.clone();
        let root = self.vault.work_root.clone();
        let palette = cx.new(|cx| Palette::new(&root, files, fonts, cx));
        let subscription =
            cx.subscribe_in(&palette, window, |this, _, event, window, cx| match event {
                PaletteEvent::Open(path) => {
                    this.modal = None;
                    this.open(path.clone(), window, cx);
                }
                PaletteEvent::Close => this.cancel(window, cx),
            });
        palette.focus_handle(cx).focus(window, cx);
        self.modal = Some(Modal::Palette(palette, subscription));
        cx.notify();
    }

    pub(crate) fn show_sidebar(
        &mut self,
        sidebar: Sidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar = sidebar;
        self.sidebar_visible = true;
        match sidebar {
            Sidebar::Files => self.tree.focus_handle(cx).focus(window, cx),
            Sidebar::Search => self.search.focus_handle(cx).focus(window, cx),
            Sidebar::Git => {
                self.save_all(cx);
                self.git.update(cx, |git, cx| git.refresh(true, cx));
                self.git.focus_handle(cx).focus(window, cx);
            }
        }
        cx.notify();
    }

    // File operations.

    fn on_tree_event(
        &mut self,
        _: &Entity<Tree>,
        event: &TreeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            TreeEvent::Open(path) => self.open(path, window, cx),
            TreeEvent::NewNote(dir) => self.prompt(Prompt::NewNote { dir }, window, cx),
            TreeEvent::NewDrawing => self.new_drawing(window, cx),
            TreeEvent::NewFolder(dir) => self.prompt(Prompt::NewFolder { dir }, window, cx),
            TreeEvent::Rename(path) => self.prompt(Prompt::Rename { path }, window, cx),
            TreeEvent::Trash(path) => {
                self.modal = Some(Modal::ConfirmTrash(path));
                self.modal_focus.focus(window, cx);
                cx.notify();
            }
            TreeEvent::SetColor(path, color) => {
                let path = PathBuf::from(self.relative(&path));
                let color = color.map(str::to_owned);
                self.update_appearance(move |a| a.set(&path, |item| item.color = color), cx);
            }
            TreeEvent::SetIcon(path, icon) => {
                let path = PathBuf::from(self.relative(&path));
                let icon = icon.map(str::to_owned);
                self.update_appearance(move |a| a.set(&path, |item| item.icon = icon), cx);
            }
            TreeEvent::Move { from, to_dir } => {
                if let Some(name) = from.file_name() {
                    let to = to_dir.join(name);
                    self.plan_rename(from, to, window, cx);
                }
            }
        }
    }

    pub(crate) fn prompt(&mut self, prompt: Prompt, window: &mut Window, cx: &mut Context<Self>) {
        let fonts = self.ui_fonts.clone();
        let input = cx.new(|cx| Editor::input("Název", fonts, cx));
        if let Prompt::Rename { path } = &prompt {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let stem = if path.is_dir() {
                name.len()
            } else {
                name.strip_suffix(".excalidraw.md")
                    .or(name.rsplit_once('.').map(|(stem, _)| stem))
                    .map_or(name.len(), str::len)
            };
            input.update(cx, |input, cx| input.set_input(&name, 0..stem, cx));
        }
        input.focus_handle(cx).focus(window, cx);
        self.modal = Some(Modal::Prompt {
            prompt,
            input,
            error: None,
        });
        cx.notify();
    }

    pub(crate) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.modal.take() {
            Some(Modal::Prompt {
                prompt,
                input,
                error: _,
            }) => {
                let name = input.read(cx).text().to_owned();
                if let Err(error) = self.confirm_prompt(&prompt, &name, window, cx) {
                    self.modal = Some(Modal::Prompt {
                        prompt,
                        input,
                        error: Some(error.to_string().into()),
                    });
                }
            }
            Some(Modal::ConfirmTrash(path)) => self.trash(path, window, cx),
            Some(Modal::ConfirmRename(plan)) => self.apply_rename(plan, window, cx),
            Some(Modal::ConfirmDiscard(Some(id))) => {
                if let Some(ix) = self.document_index(id) {
                    self.remove_tab(ix, window, cx);
                }
            }
            Some(Modal::ConfirmDiscard(None)) => {
                if self.finish(window, cx) {
                    self.leave(window, cx);
                }
            }
            Some(Modal::Closing) => self.leave(window, cx),
            Some(Modal::Folders(_)) => self.pick_folder(window, cx),
            Some(Modal::AskSync) => self.answer_sync(false, window, cx),
            Some(Modal::ConfirmFolder(pending)) => {
                self.focus_editor(window, cx);
                match std::fs::create_dir_all(&pending.dir) {
                    Ok(()) => self.save_images(pending, cx),
                    Err(error) => self.show(format!("Složku nejde vytvořit: {error}"), cx),
                }
            }
            Some(Modal::ConfirmTaskFolder { dir, title, fields }) => {
                self.focus_editor(window, cx);
                self.create_task(dir, title, fields, cx);
            }
            Some(Modal::ConfirmDrawingFolder(dir)) => {
                self.focus_editor(window, cx);
                self.create_drawing(dir, window, cx);
            }
            Some(Modal::Settings(form)) => self.save_settings(form, window, cx),
            Some(Modal::Export(form)) => self.confirm_export(form, window, cx),
            Some(Modal::Exported(result)) => {
                self.focus_editor(window, cx);
                self.open_exported(&result, cx);
            }
            Some(Modal::SyncLog) => self.focus_editor(window, cx),
            // The palette confirms by itself.
            other => self.modal = other,
        }
        cx.notify();
    }

    fn confirm_prompt(
        &mut self,
        prompt: &Prompt,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> std::io::Result<()> {
        match prompt {
            Prompt::NewNote { dir } => {
                let path = self.vault.create_note(dir, name)?;
                self.open(path, window, cx);
            }
            Prompt::NewFolder { dir } => {
                let path = self.vault.create_dir(dir, name)?;
                self.tree.update(cx, |tree, cx| tree.reveal(&path, cx));
                self.focus_editor(window, cx);
            }
            Prompt::Rename { path } => {
                let name = vault::valid_name(name)?;
                let to = path.with_file_name(name);
                if &to == path {
                    self.focus_editor(window, cx);
                    return Ok(());
                }
                self.vault.check_rename(path, &to)?;
                self.plan_rename(path.clone(), to, window, cx);
            }
        }
        self.rescan(cx);
        Ok(())
    }

    pub(crate) fn plan_rename(
        &mut self,
        from: PathBuf,
        to: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.vault.check_rename(&from, &to) {
            return self.show(format!("Nejde přesunout: {error}"), cx);
        }
        // The plan works with files, so they must contain the latest text.
        if !self.flush_all(cx) {
            return self.show("Nejdřív vyřeš neuložené změny v otevřených poznámkách.", cx);
        }
        let vault = self.vault.clone();
        let plan = cx.background_executor().spawn(async move {
            let files = vault::files(&vault.scan());
            links::plan_rename(&vault, &files, &from, &to)
        });
        cx.spawn_in(window, async move |this, cx| {
            let plan = plan.await;
            let _ = this.update_in(cx, |this, window, cx| match plan {
                Ok(plan) if plan.changes.is_empty() => this.apply_rename(plan, window, cx),
                Ok(plan) => {
                    this.modal = Some(Modal::ConfirmRename(plan));
                    this.modal_focus.focus(window, cx);
                    cx.notify();
                }
                Err(error) => this.show(format!("Nejde přejmenovat: {error}"), cx),
            });
        })
        .detach();
    }

    fn apply_rename(&mut self, plan: RenamePlan, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_editor(window, cx);
        // Something may have been typed since the plan was made.
        if !self.flush_all(cx) {
            return self.show("Přejmenování zrušeno kvůli neuloženým změnám.", cx);
        }
        let vault = self.vault.clone();
        let (from, to) = (plan.from.clone(), plan.to.clone());
        let work_tree = self.work_tree.clone();
        let apply = cx.background_executor().spawn(async move {
            let _guard = work_tree.read().unwrap_or_else(PoisonError::into_inner);
            links::apply_rename(&vault, &plan)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = apply.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(problems) => {
                        this.moved(&from, &to, cx);
                        let old = PathBuf::from(this.relative(&from));
                        let new = PathBuf::from(this.relative(&to));
                        this.update_appearance(move |a| a.moved(&old, &new), cx);
                        if let Some(problem) = problems.first() {
                            this.show(format!("Některé odkazy nejde opravit: {problem}"), cx);
                        }
                        if let Some(ix) = this.active
                            && this.documents[ix].path.starts_with(&to)
                        {
                            this.activate(ix, None, window, cx);
                        }
                    }
                    Err(error) => this.show(format!("Nejde přejmenovat: {error}"), cx),
                }
                this.rescan(cx);
                this.check_documents(None, cx);
            });
        })
        .detach();
    }

    fn moved(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let update = |path: &mut PathBuf| {
            if let Ok(rest) = path.strip_prefix(from) {
                *path = if rest.as_os_str().is_empty() {
                    to.to_path_buf()
                } else {
                    to.join(rest)
                };
            }
        };
        for document in &mut self.documents {
            update(&mut document.path);
            let path = document.path.clone();
            document::lock(&document.disk).path = path.clone();
            if let Some(editor) = document.editor() {
                editor.update(cx, |editor, cx| editor.set_path(path, cx));
            }
        }
        self.recent.iter_mut().for_each(update);
        self.planner
            .update(cx, |planner, _| planner.forget_undo(from));
    }

    fn trash(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // The trash should contain the latest text.
        if !self.flush_all(cx) {
            return self.show("Nejdřív vyřeš neuložené změny v otevřených poznámkách.", cx);
        }
        self.focus_editor(window, cx);
        let vault = self.vault.clone();
        let work_tree = self.work_tree.clone();
        let trash = cx.background_executor().spawn({
            let path = path.clone();
            async move {
                let _guard = work_tree.read().unwrap_or_else(PoisonError::into_inner);
                vault.trash(&path)
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = trash.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        while let Some(ix) = this
                            .documents
                            .iter()
                            .position(|d| d.path.starts_with(&path) && !d.is_dirty(cx))
                        {
                            this.remove_tab(ix, window, cx);
                        }
                        let removed = PathBuf::from(this.relative(&path));
                        this.update_appearance(move |a| a.removed(&removed), cx);
                        this.show(format!("Přesunuto do koše: {}", this.relative(&path)), cx);
                    }
                    Err(error) => this.show(format!("Nejde přesunout do koše: {error}"), cx),
                }
                this.rescan(cx);
            });
        })
        .detach();
    }

    pub(crate) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        if matches!(self.modal, Some(Modal::AskSync)) {
            return self.answer_sync(false, window, cx);
        }
        self.next = None;
        if self.modal.is_none() && self.find.is_some() {
            self.close_find(cx);
        }
        if let Some(Modal::Exporting(flag)) = &self.modal {
            export_view::cancel(flag);
        }
        if self.modal.is_none() {
            self.git.update(cx, |git, cx| git.close_diff(cx));
        }
        self.modal = None;
        self.message = None;
        self.tab_menu = None;
        self.tree.update(cx, |tree, cx| tree.close_menu(cx));
        self.focus_editor(window, cx);
        cx.notify();
    }

    // Rendering.

    /// The note on the screen; the calendar or a diff may be there instead.
    pub(crate) fn note_shown(&self, cx: &App) -> Option<usize> {
        let is_covered = self.planner.read(cx).visible || self.git.read(cx).has_diff();
        self.active.filter(|_| !is_covered)
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .id("tabs")
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .h(px(TOP_BAR))
            .px_2()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll)
            .bg(color(theme::chosen(
                &self.config.style.sidebar,
                theme::SURFACE,
            )))
            // Wide windows have a bar with icons for this.
            .when(self.narrow, |tabs| {
                tabs.child(
                    ui::icon_button("panel-left", "Postranní panel", theme::SUBTLE)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.sidebar_visible = true;
                            cx.notify();
                        })),
                )
            })
            .children(self.documents.iter().enumerate().map(|(ix, document)| {
                let is_active = self.note_shown(cx) == Some(ix);
                let marker = if document.conflict.is_some() {
                    Some(theme::LOVE)
                } else {
                    document.is_dirty(cx).then_some(theme::GOLD)
                };
                let group = SharedString::from(format!("tab-{ix}"));
                let id = document.id();
                let is_pinned = document.is_pinned;
                div()
                    .id(("tab", ix))
                    .group(group.clone())
                    // Tabs get narrower when there are too many of them.
                    .flex_shrink(1.)
                    .w(px(TAB))
                    .min_w(px(SMALLEST_TAB))
                    .h(px(28.))
                    .pl_3()
                    .pr_1()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_md()
                    .cursor_pointer()
                    .text_color(color(if is_active {
                        theme::TEXT
                    } else {
                        theme::SUBTLE
                    }))
                    .map(|div| {
                        if is_active {
                            div.bg(color(theme::HIGHLIGHT))
                        } else {
                            div.hover(|style| style.bg(color(theme::OVERLAY)))
                        }
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(title(&document.path)),
                    )
                    .child(
                        div()
                            .id(("close", ix))
                            .size(px(18.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .hover(|style| style.bg(color(theme::MUTED)))
                            .child(match marker {
                                _ if is_pinned => {
                                    icon("pin", 13., color(marker.unwrap_or(theme::ACCENT)))
                                        .into_any_element()
                                }
                                Some(marker) => div()
                                    .size(px(8.))
                                    .rounded_full()
                                    .bg(color(marker))
                                    .into_any_element(),
                                None => icon("x", 13., color(theme::SUBTLE))
                                    .when(!is_active, |icon| {
                                        icon.invisible().group_hover(group, |style| style.visible())
                                    })
                                    .into_any_element(),
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                if is_pinned {
                                    this.toggle_pin(ix, cx)
                                } else {
                                    this.close_tab(ix, window, cx)
                                }
                            })),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.activate(ix, None, window, cx)
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| this.close_tab(ix, window, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.tab_menu = Some((id, event.position));
                            cx.notify();
                        }),
                    )
            }))
    }

    fn render_tab_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (id, position) = self.tab_menu?;
        let ix = self.document_index(id)?;
        let item = |name: &'static str, label: &'static str| {
            div()
                .id(name)
                .px_3()
                .py_1()
                .cursor_pointer()
                .hover(|style| style.bg(color(theme::HIGHLIGHT)))
                .child(label)
        };
        let is_pinned = self.documents[ix].is_pinned;
        let pin = if is_pinned { "Odepnout" } else { "Připnout" };
        let menu =
            div()
                .id("tab-menu")
                .occlude()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(color(theme::HIGHLIGHT))
                .bg(color(theme::SURFACE))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.tab_menu = None;
                    cx.notify();
                }))
                .child(item("pin", pin).on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_pin(ix, cx)),
                ))
                .when(!is_pinned, |menu| {
                    menu.child(item("close", "Zavřít").on_click(cx.listener(
                        move |this, _: &ClickEvent, window, cx| this.close_tab(ix, window, cx),
                    )))
                });
        Some(deferred(
            anchored().position(position).snap_to_window().child(menu),
        ))
    }

    fn render_conflict(
        &self,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let (text, load, keep) = match self.documents[ix].conflict.as_ref()? {
            Conflict::Changed(_) => (
                "Soubor změnil jiný program a máš v něm neuložené změny.",
                "Načíst z disku",
                "Nechat moje",
            ),
            Conflict::Deleted => ("Soubor na disku už neexistuje.", "Zavřít", "Uložit znovu"),
        };
        Some(
            div()
                .flex_none()
                .px_4()
                .py_2()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .bg(color(theme::OVERLAY))
                .border_b_1()
                .border_color(color(theme::LOVE))
                .child(div().flex_1().min_w(px(200.)).child(text))
                .child(
                    ui::button("load", load)
                        .bg(color(theme::HIGHLIGHT))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.resolve_conflict(ix, false, window, cx)
                        })),
                )
                .child(
                    ui::button("keep", keep)
                        .bg(color(theme::HIGHLIGHT))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.resolve_conflict(ix, true, window, cx)
                        })),
                ),
        )
    }

    /// Stays until the user deals with the repository.
    fn render_blocked(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let State::Blocked(blocked) = &self.sync_status.as_ref()?.state else {
            return None;
        };
        let text = match blocked {
            Blocked::Diverged => {
                "Synchronizace stojí: stejné místo se změnilo tady i na remote. Nic se neztratilo, \
                 změny se dál commitují lokálně. Slouč je v terminálu (git pull --rebase) a zkus to znovu."
                    .to_owned()
            }
            Blocked::InProgress(what) => format!(
                "Synchronizace stojí: v repozitáři je rozdělaná operace ({what}). Dokonči ji nebo zruš."
            ),
            Blocked::DetachedHead => {
                "Synchronizace stojí: repozitář není na žádné větvi.".to_owned()
            }
        };
        Some(
            div()
                .flex_none()
                .px_4()
                .py_2()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .bg(color(theme::OVERLAY))
                .border_b_1()
                .border_color(color(theme::GOLD))
                .child(div().flex_1().min_w(px(200.)).child(text))
                .child(
                    ui::button("terminal", "Otevřít terminál ve vaultu")
                        .bg(color(theme::HIGHLIGHT))
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.open_terminal(cx)),
                        ),
                )
                .child(
                    ui::button("sync-again", "Zkusit znovu")
                        .bg(color(theme::HIGHLIGHT))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.request_sync(window, cx)
                        })),
                ),
        )
    }

    fn render_status(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.note_shown(cx);
        let position = shown.and_then(|ix| {
            let (line, column) = self.documents[ix].editor()?.read(cx).position();
            Some(format!("{line}:{column}"))
        });
        let state = shown.map(|ix| {
            let document = &self.documents[ix];
            if document.conflict.is_some() {
                "konflikt"
            } else if document.is_dirty(cx) {
                "neuloženo"
            } else {
                "uloženo"
            }
        });
        let counts = shown.filter(|_| !self.narrow);
        let counts = counts.and_then(|ix| self.counts(ix, cx));
        let counts = counts.map(|(words, characters)| {
            let words = ui::plural(words, "slovo", "slova", "slov");
            let characters = ui::plural(characters, "znak", "znaky", "znaků");
            [words, characters].map(|text| div().flex_none().child(text))
        });
        let path = shown
            .map(|ix| self.relative(&self.documents[ix].path))
            .unwrap_or_default();
        div()
            .flex_none()
            .h(px(32.))
            .px_4()
            .flex()
            .items_center()
            .gap_4()
            .bg(color(theme::chosen(
                &self.config.style.sidebar,
                theme::SURFACE,
            )))
            .text_color(color(theme::MUTED))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .map(|div| match self.message.clone() {
                        Some(message) => div.text_color(color(theme::GOLD)).child(message),
                        None => div.child(path),
                    }),
            )
            .children(counts.into_iter().flatten())
            .children(position)
            .children(state)
            .children(self.sync_status.as_ref().and_then(|status| {
                let (text, text_color) = sync_view::summary(status, self.auto_sync)?;
                Some(
                    div()
                        .id("sync")
                        .cursor_pointer()
                        .text_color(color(text_color))
                        .hover(|style| style.text_color(color(theme::TEXT)))
                        .child(text)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.modal = Some(Modal::SyncLog);
                            this.modal_focus.focus(window, cx);
                            cx.notify();
                        })),
                )
            }))
            // Behind the text, so that it stays in place when the text changes.
            .children(
                (self.sync_status.as_ref())
                    .filter(|status| !matches!(status.state, State::Off | State::Starting))
                    .map(|_| self.render_sync_switch(cx)),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(color(theme::SUBTLE))
                    .child(status::time()),
            )
            .child(
                div()
                    .id("settings")
                    .p(px(3.))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|style| style.bg(color(theme::OVERLAY)))
                    .child(icon("settings", 16., color(theme::MUTED)))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.show_settings(window, cx)
                    })),
            )
    }

    fn render_sidebar(
        &self,
        tools: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tab = |label: &'static str, name: &'static str, sidebar: Sidebar| {
            let active = self.sidebar == sidebar;
            let text = color(if active { theme::TEXT } else { theme::MUTED });
            div()
                .id(label)
                .px_2()
                .h(px(28.))
                .flex()
                .items_center()
                .gap_2()
                .rounded_md()
                .cursor_pointer()
                .text_color(text)
                .map(|div| {
                    if active {
                        div.bg(color(theme::OVERLAY))
                    } else {
                        div.hover(|style| style.bg(color(theme::OVERLAY)))
                    }
                })
                .child(icon(name, 15., text))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.show_sidebar(sidebar, window, cx)
                }))
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .h_full()
            .w(px(280.))
            .min_w_0()
            .max_w_full()
            .bg(color(theme::chosen(
                &self.config.style.sidebar,
                theme::SURFACE,
            )))
            .child(
                div()
                    .flex_none()
                    .h(px(TOP_BAR))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(tab("Soubory", "folder", Sidebar::Files))
                    .child(tab("Hledat", "search", Sidebar::Search))
                    .when(
                        self.has_repository() || self.sidebar == Sidebar::Git,
                        |tabs| tabs.child(tab("Git", "git-branch", Sidebar::Git)),
                    ),
            )
            .child(div().flex_1().min_h_0().child(match self.sidebar {
                Sidebar::Files => self.tree.clone().into_any_element(),
                Sidebar::Search => self.search.clone().into_any_element(),
                Sidebar::Git => self.git.clone().into_any_element(),
            }))
            .children(tools)
            .child(self.render_folder(cx))
    }

    fn render_modal(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let buttons = |confirm: &'static str, cx: &mut Context<Self>| {
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(ui::button("cancel", "Zrušit").on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.cancel(window, cx)),
                ))
                .child(ui::primary_button("confirm", confirm).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.confirm(window, cx)),
                ))
        };
        let content = match self.modal.as_ref()? {
            Modal::Palette(palette, _) => palette.clone().into_any_element(),
            Modal::Prompt {
                prompt,
                input,
                error,
            } => {
                let title = match prompt {
                    Prompt::NewNote { dir } => format!("Nová poznámka v {}", self.dir_name(dir)),
                    Prompt::NewFolder { dir } => format!("Nová složka v {}", self.dir_name(dir)),
                    Prompt::Rename { path } => format!("Přejmenovat {}", self.relative(path)),
                };
                let action = match prompt {
                    Prompt::Rename { .. } => "Přejmenovat",
                    _ => "Vytvořit",
                };
                ui::dialog(title)
                    .child(ui::field().child(input.clone()))
                    .children(
                        error
                            .clone()
                            .map(|error| div().text_color(color(theme::LOVE)).child(error)),
                    )
                    .child(buttons(action, cx))
                    .into_any_element()
            }
            Modal::ConfirmTrash(path) => ui::dialog("Přesunout do koše?")
                .child(self.relative(path))
                .child(buttons("Přesunout do koše", cx))
                .into_any_element(),
            Modal::ConfirmRename(plan) => {
                let links = plan.changes.iter().map(|change| change.links).sum();
                let files = plan.changes.len();
                ui::dialog("Opravit odkazy?")
                    .child(format!(
                        "{} → {}",
                        self.relative(&plan.from),
                        self.relative(&plan.to)
                    ))
                    .child(format!(
                        "Upraví se {} ({}).",
                        ui::plural(files, "soubor", "soubory", "souborů"),
                        ui::plural(links, "odkaz", "odkazy", "odkazů")
                    ))
                    .child(buttons("Přejmenovat a opravit", cx))
                    .into_any_element()
            }
            Modal::ConfirmFolder(pending) => ui::dialog("Vytvořit složku pro obrázky?")
                .child(format!(
                    "Složka {} zatím neexistuje. Jinou můžeš nastavit v nastavení.",
                    self.relative(&pending.dir)
                ))
                .child(buttons("Vytvořit a vložit", cx))
                .into_any_element(),
            Modal::ConfirmTaskFolder { dir, .. } => ui::dialog("Vytvořit složku pro úkoly?")
                .child(format!(
                    "Složka {} zatím neexistuje. Jinou můžeš nastavit v nastavení.",
                    self.relative(dir)
                ))
                .child(buttons("Vytvořit", cx))
                .into_any_element(),
            Modal::ConfirmDrawingFolder(dir) => ui::dialog("Vytvořit složku pro kresby?")
                .child(format!(
                    "Složka {} zatím neexistuje. Jinou můžeš nastavit v nastavení.",
                    self.relative(dir)
                ))
                .child(buttons("Vytvořit", cx))
                .into_any_element(),
            Modal::Settings(form) => {
                let buttons = buttons("Uložit", cx);
                self.render_settings(form, buttons, cx)
            }
            Modal::Export(form) => {
                let buttons = buttons("Exportovat", cx);
                self.render_export(form, buttons, cx)
            }
            Modal::Exporting(_) => ui::dialog("Exportuji do PDF…")
                .child(div().flex().justify_end().child(
                    ui::button("cancel", "Zrušit").on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.cancel(window, cx)),
                    ),
                ))
                .into_any_element(),
            Modal::Exported(result) => self.render_exported(result, cx),
            Modal::Folders(paths) => self.render_folders(paths, cx),
            Modal::AskSync => self.render_ask_sync(cx),
            Modal::SyncLog => {
                let status = self.sync_status.as_ref()?;
                ui::dialog("Synchronizace")
                    .max_w(px(760.))
                    .child(sync_view::log(status))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(ui::button("sync-now", "Synchronizovat teď").on_click(
                                cx.listener(|this, _: &ClickEvent, window, cx| this.request_sync(window, cx)),
                            ))
                            .child(ui::primary_button("confirm", "Zavřít").on_click(
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.confirm(window, cx)
                                }),
                            )),
                    )
                    .into_any_element()
            }
            Modal::Closing => ui::dialog("Ukládám do gitu…")
                .child("Dokončí se to samo, nejpozději za pár sekund. Co se nestihne odeslat, odejde příště.")
                .child(div().flex().justify_end().child(
                    ui::button("quit-now", "Nečekat")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.leave(window, cx))),
                ))
                .into_any_element(),
            Modal::ConfirmDiscard(_) => ui::dialog("Zahodit neuložené změny?")
                .child(
                    "Některé změny nejde uložit, protože soubor na disku se mezitím změnil, \
                     zmizel nebo do něj nejde zapisovat.",
                )
                .child(buttons("Zahodit změny", cx))
                .into_any_element(),
        };
        Some(
            div()
                // Buttons may have the same names as those behind the dialog.
                .id("modal")
                .absolute()
                .inset_0()
                .p_4()
                .pt(px(60.))
                .flex()
                .justify_center()
                .items_start()
                .bg(gpui::rgba(0x00000066))
                .occlude()
                .key_context("Menu")
                .track_focus(&self.modal_focus)
                .child(content),
        )
    }

    fn dir_name(&self, dir: &Path) -> String {
        let relative = self.relative(dir);
        if relative.is_empty() {
            "kořenové složce".into()
        } else {
            relative
        }
    }
}

/// Fonts of notes and of the interface.
pub(crate) fn fonts(config: &Config) -> (Fonts, Fonts) {
    let notes = Fonts {
        text: config.font_family.clone().into(),
        code: config.code_font_family.clone().into(),
        size: config.font_size,
        look: Look::new(config),
    };
    let interface = Fonts {
        text: config.ui_font_family.clone().into(),
        size: 13.,
        look: Look::default(),
        ..notes.clone()
    };
    (notes, interface)
}

/// The editor now contains exactly what is on disk.
fn accept(document: &mut Document, text: &str, cx: &App) {
    let revision = document.revision(cx);
    let mut state = document::lock(&document.disk);
    state.fingerprint = Fingerprint::of(text.as_bytes());
    state.revision = revision;
    drop(state);
    document.saved_revision = revision;
    document.conflict = None;
    document.autosave = None;
}

/// Files that open in a tab.
fn is_document(path: &Path) -> bool {
    matches!(file_kind(path), FileKind::Note | FileKind::Drawing)
}

pub(crate) fn title(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.strip_suffix(".md").unwrap_or(&name);
    name.strip_suffix(".excalidraw").unwrap_or(name).to_owned()
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = window.viewport_size().width < px(NARROW);
        if narrow != self.narrow {
            self.narrow = narrow;
            self.sidebar_visible = !narrow;
        }
        let has_modal = self.modal.is_some();
        let shown = self.note_shown(cx);
        let has_planner = self.planner.read(cx).visible;
        let diff = self.git.update(cx, |git, cx| git.render_diff(cx));
        let table = self.table_place(cx);
        let has_tools = self.sidebar_visible && !narrow;
        let tools = table.map(|place| self.render_table_tools(&place, !has_tools, cx));
        let (side_tools, strip) = if has_tools {
            (tools, None)
        } else {
            (None, tools)
        };
        let sidebar = self
            .sidebar_visible
            .then(|| self.render_sidebar(side_tools, cx).into_any_element());
        let ribbon = (self.sidebar_visible || !narrow).then(|| self.render_ribbon(cx));
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(self.render_tabs(cx))
            .children(self.render_blocked(cx))
            .children(shown.and_then(|ix| self.render_conflict(ix, cx)))
            .children(shown.and_then(|_| self.render_find(cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .mr(px(EDGE))
                    .when(narrow, |div| div.ml(px(EDGE)))
                    .overflow_hidden()
                    .rounded(px(theme::CORNER))
                    .border_1()
                    .border_color(color(theme::OVERLAY))
                    .bg(color(theme::chosen(
                        &self.config.style.background,
                        theme::BASE,
                    )))
                    .map(|area| match shown {
                        Some(ix) => area
                            .when(self.documents[ix].editor().is_some(), |area| {
                                area.pl(px(if narrow { 20. } else { 56. }))
                            })
                            .child(self.documents[ix].element()),
                        None if diff.is_some() => area.children(diff),
                        None if has_planner => area.child(self.planner.clone()),
                        None => area
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(color(theme::MUTED))
                            .child("Ctrl+P otevře poznámku, Ctrl+N vytvoří novou"),
                    }),
            )
            .children(strip);
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(color(theme::chosen(
                &self.config.style.sidebar,
                theme::SURFACE,
            )))
            .text_color(color(theme::TEXT))
            .text_size(px(13.))
            .font_family(self.ui_fonts.text.clone())
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.cancel(window, cx)))
            .on_action(cx.listener(|this, _: &Confirm, window, cx| this.confirm(window, cx)))
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                if this.try_quit(window, cx) {
                    cx.quit();
                }
            }))
            // Shortcuts must not change anything behind an open dialog.
            .when(!has_modal, |div| {
                div.on_action(
                    cx.listener(|this, _: &QuickOpen, window, cx| this.quick_open(window, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &OpenFolder, window, cx| this.show_folders(window, cx)),
                )
                .on_action(cx.listener(|this, _: &SearchNotes, window, cx| {
                    this.show_sidebar(Sidebar::Search, window, cx)
                }))
                .on_action(cx.listener(|this, _: &ShowFiles, window, cx| {
                    this.show_sidebar(Sidebar::Files, window, cx)
                }))
                .on_action(cx.listener(|this, _: &ShowGit, window, cx| {
                    this.show_sidebar(Sidebar::Git, window, cx)
                }))
                .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                    this.sidebar_visible = !this.sidebar_visible;
                    this.focus_editor(window, cx);
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &NewNote, window, cx| {
                    let dir = this.tree.read(cx).target_dir();
                    this.prompt(Prompt::NewNote { dir }, window, cx)
                }))
                .on_action(
                    cx.listener(|this, _: &ShowSettings, window, cx| {
                        this.show_settings(window, cx)
                    }),
                )
                .on_action(
                    cx.listener(|this, _: &ExportPdf, window, cx| this.show_export(window, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &NewDrawing, window, cx| this.new_drawing(window, cx)),
                )
                .when(shown.is_some(), |div| {
                    div.on_action(
                        cx.listener(|this, _: &Find, window, cx| this.show_find(window, cx)),
                    )
                    .on_action(cx.listener(|this, _: &FindNext, _, cx| this.find_step(true, cx)))
                    .on_action(
                        cx.listener(|this, _: &FindPrevious, _, cx| this.find_step(false, cx)),
                    )
                })
                .on_action(cx.listener(|this, _: &ShowCalendar, window, cx| {
                    let mode = this.planner.read(cx).mode;
                    let mode = if mode == Mode::Kanban {
                        Mode::Month
                    } else {
                        mode
                    };
                    this.show_planner(Some(mode), window, cx)
                }))
                .on_action(cx.listener(|this, _: &NewTask, window, cx| this.new_task(window, cx)))
                .on_action(cx.listener(|this, _: &ShowKanban, window, cx| {
                    this.show_planner(Some(Mode::Kanban), window, cx)
                }))
                .on_action(cx.listener(|this, _: &TogglePreview, _, cx| {
                    this.live = !this.live;
                    let live = this.live;
                    if let Some(editor) = this.active.and_then(|ix| this.documents[ix].editor()) {
                        editor.update(cx, |editor, cx| editor.set_live(live, cx));
                    }
                }))
                .on_action(cx.listener(|this, _: &Save, _, cx| this.save_all(cx)))
                .on_action(
                    cx.listener(|this, _: &SyncNow, window, cx| this.request_sync(window, cx)),
                )
                .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                    if this.planner.read(cx).visible {
                        this.hide_planner(cx);
                        this.focus_editor(window, cx);
                    } else if this.git.read(cx).has_diff() {
                        this.git.update(cx, |git, cx| git.close_diff(cx));
                        this.focus_editor(window, cx);
                    } else if let Some(ix) = this.active {
                        this.close_tab(ix, window, cx)
                    }
                }))
                .on_action(cx.listener(|this, _: &PinTab, _, cx| {
                    if let Some(ix) = this.note_shown(cx) {
                        this.toggle_pin(ix, cx)
                    }
                }))
                .on_action(
                    cx.listener(|this, _: &NextTab, window, cx| this.switch_tab(1, window, cx)),
                )
                .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                    let back = this.documents.len().saturating_sub(1);
                    this.switch_tab(back, window, cx)
                }))
            })
            .child(div().flex_1().min_h_0().relative().flex().map(|div| {
                if narrow {
                    div.child(main).children(sidebar.map(|sidebar| {
                        gpui::div()
                            .absolute()
                            .inset_0()
                            .occlude()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.sidebar_visible = false;
                                    this.focus_editor(window, cx);
                                    cx.notify();
                                }),
                            )
                            .child(
                                gpui::div()
                                    .h_full()
                                    .w(px(280. + RIBBON))
                                    .max_w_full()
                                    .flex()
                                    .bg(color(theme::chosen(
                                        &self.config.style.sidebar,
                                        theme::SURFACE,
                                    )))
                                    .occlude()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .children(ribbon)
                                    .child(sidebar),
                            )
                    }))
                } else {
                    div.children(ribbon).children(sidebar).child(main)
                }
            }))
            .child(self.render_status(cx))
            .children(self.render_tab_menu(cx))
            .children(self.render_modal(cx))
    }
}
