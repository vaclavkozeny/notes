//! An open note or drawing and its relation to the file on disk.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use drawing::scene::{Content as DrawingContent, Scene};
use gpui::{AnyElement, App, Entity, EntityId, FocusHandle, Focusable, IntoElement};
use gpui::{Subscription, Task};
use notes_core::disk::{self, Fingerprint, SaveError};
use notes_core::vault::{FileKind, file_kind};
use notes_sync::WorkTreeLock;

use crate::canvas::Canvas;
use crate::editor::Editor;

/// What shows the document.
pub enum View {
    Note(Entity<Editor>),
    Drawing(Entity<Canvas>),
}

/// Content read from disk, ready to be shown.
pub enum Loaded {
    Note(String),
    Drawing(String, Box<Scene>),
}

/// Reads and parses a file, not on the UI thread.
pub fn load(path: &Path) -> Result<Loaded, String> {
    let text = disk::read_text(path).map_err(|error| error.to_string())?;
    if file_kind(path) != FileKind::Drawing {
        return Ok(Loaded::Note(text));
    }
    let scene = Scene::parse(&text).map_err(|error| error.to_string())?;
    Ok(Loaded::Drawing(text, Box::new(scene)))
}

/// Content of one revision. Drawings are serialized where it is needed.
pub enum Content {
    Text(String),
    Drawing(Box<DrawingContent>),
}

impl Content {
    pub fn into_text(self) -> io::Result<String> {
        match self {
            Self::Text(text) => Ok(text),
            Self::Drawing(content) => content.to_text().map_err(io::Error::other),
        }
    }
}

/// Shared with background writes; the lock keeps them in order.
pub struct DiskState {
    pub work_tree: WorkTreeLock,
    pub path: PathBuf,
    pub fingerprint: Fingerprint,
    /// Buffer revision that matches the file.
    pub revision: u64,
}

/// Content on disk that collides with unsaved changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conflict {
    Changed(String),
    Deleted,
}

pub struct Document {
    pub path: PathBuf,
    pub view: View,
    pub disk: Arc<Mutex<DiskState>>,
    /// Copy of `DiskState::revision` that can be read without waiting.
    pub saved_revision: u64,
    pub conflict: Option<Conflict>,
    pub autosave: Option<Task<()>>,
    /// The tab does not close by accident.
    pub is_pinned: bool,
    pub _subscription: Subscription,
}

impl Document {
    pub fn is_dirty(&self, cx: &App) -> bool {
        self.revision(cx) != self.saved_revision
    }

    pub fn id(&self) -> EntityId {
        match &self.view {
            View::Note(editor) => editor.entity_id(),
            View::Drawing(canvas) => canvas.entity_id(),
        }
    }

    /// The editor of a note, `None` for drawings.
    pub fn editor(&self) -> Option<&Entity<Editor>> {
        match &self.view {
            View::Note(editor) => Some(editor),
            View::Drawing(_) => None,
        }
    }

    pub fn revision(&self, cx: &App) -> u64 {
        match &self.view {
            View::Note(editor) => editor.read(cx).revision(),
            View::Drawing(canvas) => canvas.read(cx).revision(),
        }
    }

    pub fn content(&self, cx: &App) -> Content {
        match &self.view {
            View::Note(editor) => Content::Text(editor.read(cx).text().to_owned()),
            View::Drawing(canvas) => Content::Drawing(Box::new(canvas.read(cx).content())),
        }
    }

    pub fn is_same(&self, text: &str, cx: &App) -> bool {
        match &self.view {
            View::Note(editor) => editor.read(cx).text() == text,
            View::Drawing(_) => self.content(cx).into_text().is_ok_and(|own| own == text),
        }
    }

    /// Takes over a changed file. Fails if it is not a drawing any more.
    pub fn reload(&self, text: &str, cx: &mut App) -> Result<(), String> {
        match &self.view {
            View::Note(editor) => editor.update(cx, |editor, cx| editor.reload(text, cx)),
            View::Drawing(canvas) => canvas
                .update(cx, |canvas, cx| canvas.reload(text, cx))
                .map_err(|error| error.to_string())?,
        }
        Ok(())
    }

    /// Finishes what is only being written, so that it can be saved.
    pub fn settle(&self, cx: &mut App) {
        if let View::Drawing(canvas) = &self.view {
            canvas.update(cx, |canvas, cx| canvas.store_text(cx));
        }
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.view {
            View::Note(editor) => editor.focus_handle(cx),
            View::Drawing(canvas) => canvas.focus_handle(cx),
        }
    }

    pub fn element(&self) -> AnyElement {
        match &self.view {
            View::Note(editor) => editor.clone().into_any_element(),
            View::Drawing(canvas) => canvas.clone().into_any_element(),
        }
    }
}

pub fn lock(state: &Mutex<DiskState>) -> std::sync::MutexGuard<'_, DiskState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes one revision unless a newer one is already on disk.
pub fn write(state: &Mutex<DiskState>, content: Content, revision: u64) -> Result<(), SaveError> {
    let text = content.into_text().map_err(SaveError::Io)?;
    let work_tree = lock(state).work_tree.clone();
    let _guard = work_tree.read().unwrap_or_else(PoisonError::into_inner);
    let mut state = lock(state);
    if revision <= state.revision {
        return Ok(());
    }
    state.fingerprint = disk::save(&state.path, &text, state.fingerprint)?;
    state.revision = revision;
    Ok(())
}

pub enum DiskChange {
    None,
    Changed(String),
    Deleted,
    Unreadable(String),
}

/// Compares the file with what we have last seen.
pub fn check(state: &Mutex<DiskState>) -> DiskChange {
    let work_tree = lock(state).work_tree.clone();
    let _guard = work_tree.read().unwrap_or_else(PoisonError::into_inner);
    let state = lock(state);
    match disk::read_text(&state.path) {
        Ok(text) if Fingerprint::of(text.as_bytes()) == state.fingerprint => DiskChange::None,
        Ok(text) => DiskChange::Changed(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => DiskChange::Deleted,
        Err(error) => DiskChange::Unreadable(error.to_string()),
    }
}
