//! Watching the work root for changes made by other programs.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use notify::event::{AccessKind, EventKind};
use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};

/// Changes are reported once the file system has been quiet for this long.
const QUIET: Duration = Duration::from_millis(80);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Paths(BTreeSet<PathBuf>),
    /// Events were lost, everything has to be checked.
    Unknown,
}

/// Stops watching when dropped.
pub struct Watcher {
    _inner: RecommendedWatcher,
}

pub fn watch(
    root: &Path,
    on_change: impl Fn(Change) + Send + 'static,
) -> Result<Watcher, notify::Error> {
    let (sender, receiver) = mpsc::channel::<notify::Result<notify::Event>>();
    let mut inner = notify::recommended_watcher(sender)?;
    inner.watch(root, RecursiveMode::Recursive)?;
    let root = root.to_path_buf();
    std::thread::Builder::new()
        .name("file-watcher".into())
        .spawn(move || {
            while let Ok(first) = receiver.recv() {
                let mut paths = BTreeSet::new();
                let mut lost = false;
                let mut next = Some(first);
                loop {
                    match next.take() {
                        Some(Ok(event)) if event.need_rescan() => lost = true,
                        Some(Ok(event)) if !matches!(event.kind, EventKind::Access(kind) if !matches!(kind, AccessKind::Close(_))) => {
                            paths.extend(event.paths.into_iter().filter(|p| visible(&root, p)));
                        }
                        Some(Ok(_)) | None => {}
                        Some(Err(_)) => lost = true,
                    }
                    match receiver.recv_timeout(QUIET) {
                        Ok(event) => next = Some(event),
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                if lost {
                    on_change(Change::Unknown);
                } else if !paths.is_empty() {
                    on_change(Change::Paths(paths));
                }
            }
        })
        .map_err(notify::Error::io)?;
    Ok(Watcher { _inner: inner })
}

/// Hidden files (`.git`, our temporary files, ...) are never interesting.
fn visible(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|relative| {
        !relative
            .components()
            .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reports_visible_changes_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        let (sender, receiver) = mpsc::channel();
        let _watcher = watch(&root, move |change| {
            let _ = sender.send(change);
        })
        .unwrap();

        fs::write(root.join(".git/index"), "x").unwrap();
        assert!(receiver.recv_timeout(Duration::from_millis(400)).is_err());

        crate::disk::write_atomic(&root.join("a.md"), b"x").unwrap();
        let change = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(change, Change::Paths([root.join("a.md")].into()));
    }
}
