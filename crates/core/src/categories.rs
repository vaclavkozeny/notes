//! Categories of tasks, kept in the work root so they synchronize.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::disk;

const FILE: &str = ".notes/categories.toml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    /// Written to tasks; never changes.
    pub id: String,
    pub name: String,
    /// Name of a palette color or `#rrggbb`.
    pub color: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Categories {
    #[serde(default, rename = "category")]
    pub items: Vec<Category>,
}

/// Changes made in the dialog. Categories it does not mention stay, because
/// they could have come from another computer meanwhile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edit {
    pub removed: Vec<String>,
    pub changed: Vec<Category>,
    /// Names and colors.
    pub added: Vec<(String, String)>,
}

impl Categories {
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
            path.parent().map_or(Ok(()), fs::create_dir_all)?;
            let text = toml::to_string(&new).map_err(io::Error::other)?;
            disk::write_atomic(&path, text.as_bytes())?;
        }
        Ok(new)
    }

    pub fn apply(&mut self, edit: &Edit) {
        self.items.retain(|item| !edit.removed.contains(&item.id));
        for changed in &edit.changed {
            if let Some(item) = self.items.iter_mut().find(|item| item.id == changed.id) {
                item.clone_from(changed);
            }
        }
        for (name, color) in &edit.added {
            self.add(name, color);
        }
    }

    pub fn get(&self, id: &str) -> Option<&Category> {
        self.items.iter().find(|category| category.id == id)
    }

    /// Adds a category with an id made of its name.
    pub fn add(&mut self, name: &str, color: &str) {
        let plain: String = name
            .nfd()
            .filter(|c| !is_combining_mark(*c))
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let words: Vec<_> = plain.split('-').filter(|word| !word.is_empty()).collect();
        let base = if words.is_empty() {
            "kategorie".to_owned()
        } else {
            words.join("-")
        };
        let id = (1..)
            .map(|n| {
                if n == 1 {
                    base.clone()
                } else {
                    format!("{base}-{n}")
                }
            })
            .find(|id| self.get(id).is_none())
            .unwrap_or(base.clone());
        self.items.push(Category {
            id,
            name: name.into(),
            color: color.into(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_survive_reload() {
        let dir = tempfile::tempdir().unwrap();
        Categories::update(dir.path(), |c| {
            c.add("Škola – úkoly", "iris");
            c.add("škola úkoly", "#ff0000");
            c.add("?", "gold");
        })
        .unwrap();
        let loaded = Categories::load(dir.path()).unwrap();
        let ids: Vec<_> = loaded.items.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["skola-ukoly", "skola-ukoly-2", "kategorie"]);
        fs::write(dir.path().join(FILE), "nesmysl").unwrap();
        assert!(Categories::update(dir.path(), |c| c.items.clear()).is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join(FILE)).unwrap(),
            "nesmysl"
        );
    }
}
