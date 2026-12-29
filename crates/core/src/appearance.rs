//! Colors and icons of tree items, kept in the work root so they synchronize.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::disk;

const FILE: &str = ".notes/appearance.toml";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appearance {
    /// Keys are paths relative to the work root.
    #[serde(default)]
    items: BTreeMap<PathBuf, Item>,
}

impl Appearance {
    pub fn load(root: &Path) -> io::Result<Self> {
        match fs::read_to_string(root.join(FILE)) {
            Ok(text) => toml::from_str(&text)
                .map_err(|error| io::Error::new(ErrorKind::InvalidData, error.to_string())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    /// Applies a change to the current content of the file. An unreadable file
    /// is an error and stays untouched.
    pub fn update(root: &Path, change: impl FnOnce(&mut Self)) -> io::Result<Self> {
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let old = Self::load(root)?;
        let mut new = old.clone();
        change(&mut new);
        if new != old {
            let path = root.join(FILE);
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            let text = toml::to_string(&new).map_err(io::Error::other)?;
            disk::write_atomic(&path, text.as_bytes())?;
        }
        Ok(new)
    }

    pub fn get(&self, relative: &Path) -> Option<&Item> {
        self.items.get(relative)
    }

    /// Changes one item; an item without any setting disappears.
    pub fn set(&mut self, relative: &Path, change: impl FnOnce(&mut Item)) {
        let mut item = self.items.remove(relative).unwrap_or_default();
        change(&mut item);
        if item != Item::default() {
            self.items.insert(relative.to_path_buf(), item);
        }
    }

    /// Follows a rename of a file or of a folder with everything in it.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        self.items = std::mem::take(&mut self.items)
            .into_iter()
            .map(|(path, item)| {
                let path = match path.strip_prefix(from) {
                    Ok(rest) if rest.as_os_str().is_empty() => to.to_path_buf(),
                    Ok(rest) => to.join(rest),
                    Err(_) => path,
                };
                (path, item)
            })
            .collect();
    }

    pub fn removed(&mut self, path: &Path) {
        self.items.retain(|item, _| !item.starts_with(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_renames_and_survives_reload() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        Appearance::update(root, |_| {}).unwrap();
        assert!(!root.join(".notes").exists());

        Appearance::update(root, |a| {
            a.set(Path::new("TUL/4 á"), |item| {
                item.color = Some("love".into())
            });
            a.set(Path::new("TUL/4 á/x.md"), |item| {
                item.icon = Some("book".into())
            });
            a.set(Path::new("TUL/4"), |item| item.icon = Some("code".into()));
        })
        .unwrap();
        Appearance::update(root, |a| a.moved(Path::new("TUL/4 á"), Path::new("Home/5"))).unwrap();

        let loaded = Appearance::load(root).unwrap();
        let color = |path| loaded.get(Path::new(path)).and_then(|i| i.color.clone());
        assert_eq!(color("Home/5"), Some("love".into()));
        assert!(loaded.get(Path::new("Home/5/x.md")).is_some());
        assert!(loaded.get(Path::new("TUL/4 á")).is_none());
        assert!(loaded.get(Path::new("TUL/4")).is_some());

        let left = Appearance::update(root, |a| a.removed(Path::new("Home/5"))).unwrap();
        assert_eq!(left.items.len(), 1);
    }

    #[test]
    fn damaged_file_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "<<<<<<< conflict").unwrap();
        assert!(
            Appearance::update(dir.path(), |a| a
                .set(Path::new("a"), |i| { i.icon = Some("book".into()) }))
            .is_err()
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "<<<<<<< conflict");
    }
}
