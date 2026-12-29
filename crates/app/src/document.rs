//! An open note and its relation to the file on disk.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use gpui::{App, Entity, Subscription, Task};
use notes_core::disk::{self, Fingerprint, SaveError};
use notes_sync::WorkTreeLock;

use crate::editor::Editor;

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
    pub editor: Entity<Editor>,
    pub disk: Arc<Mutex<DiskState>>,
    /// Copy of `DiskState::revision` that can be read without waiting.
    pub saved_revision: u64,
    pub conflict: Option<Conflict>,
    pub autosave: Option<Task<()>>,
    pub _subscription: Subscription,
}

impl Document {
    pub fn is_dirty(&self, cx: &App) -> bool {
        self.editor.read(cx).revision() != self.saved_revision
    }
}

pub fn lock(state: &Mutex<DiskState>) -> std::sync::MutexGuard<'_, DiskState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes one revision unless a newer one is already on disk.
pub fn write(state: &Mutex<DiskState>, text: &str, revision: u64) -> Result<(), SaveError> {
    let work_tree = lock(state).work_tree.clone();
    let _guard = work_tree.read().unwrap_or_else(PoisonError::into_inner);
    let mut state = lock(state);
    if revision <= state.revision {
        return Ok(());
    }
    state.fingerprint = disk::save(&state.path, text, state.fingerprint)?;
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
