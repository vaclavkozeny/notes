//! Work root, vault root and the file tree.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use unicode_normalization::UnicodeNormalization;

/// Everything the application reads and writes is inside `work_root`.
/// `vault_root` only gives meaning to paths in links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vault {
    pub work_root: PathBuf,
    pub vault_root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub path: PathBuf,
    pub name: String,
    /// `None` for files.
    pub children: Option<Vec<Node>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Note,
    Drawing,
    /// `.base` files are shown but never opened or changed.
    Base,
    Other,
}

impl Vault {
    pub fn open(path: &Path) -> io::Result<Self> {
        let work_root = fs::canonicalize(path)?;
        if !work_root.is_dir() {
            return Err(io::Error::new(ErrorKind::NotADirectory, "není to složka"));
        }
        let vault_root = work_root
            .ancestors()
            .find(|dir| dir.join(".obsidian").is_dir())
            .unwrap_or(&work_root)
            .to_path_buf();
        Ok(Self {
            work_root,
            vault_root,
        })
    }

    /// Directories first, hidden entries skipped. Unreadable directories are
    /// shown empty rather than failing the whole tree.
    pub fn scan(&self) -> Vec<Node> {
        scan_dir(&self.work_root)
    }

    pub fn create_note(&self, dir: &Path, name: &str) -> io::Result<PathBuf> {
        let name = valid_name(name)?;
        let file_name = if name.to_lowercase().ends_with(".md") {
            name.to_owned()
        } else {
            format!("{name}.md")
        };
        let path = self.inside(&dir.join(file_name))?;
        fs::File::create_new(&path).map_err(explain_exists)?;
        Ok(path)
    }

    pub fn create_dir(&self, dir: &Path, name: &str) -> io::Result<PathBuf> {
        let path = self.inside(&dir.join(valid_name(name)?))?;
        fs::create_dir(&path).map_err(explain_exists)?;
        Ok(path)
    }

    /// Checks a rename or move without doing it.
    pub fn check_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.inside(from)?;
        self.inside(to)?;
        if to.starts_with(from) && to != from {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "složku nejde přesunout do sebe samé",
            ));
        }
        if fs::symlink_metadata(to).is_ok() {
            return Err(already_exists());
        }
        Ok(())
    }

    pub fn trash(&self, path: &Path) -> io::Result<()> {
        trash::delete(self.inside(path)?).map_err(io::Error::other)
    }

    fn inside(&self, path: &Path) -> io::Result<PathBuf> {
        let valid = path != self.work_root
            && path.starts_with(&self.work_root)
            && !path.components().any(|c| c.as_os_str() == "..");
        if valid {
            Ok(path.to_path_buf())
        } else {
            Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "cesta je mimo otevřenou složku",
            ))
        }
    }
}

/// Validates a file or folder name typed by the user.
pub fn valid_name(name: &str) -> io::Result<&str> {
    let name = name.trim();
    let problem = if name.is_empty() {
        "název je prázdný"
    } else if name.starts_with('.') {
        "název nesmí začínat tečkou"
    } else if name.contains(['/', '\\', ':', '\0', '\n']) {
        "název nesmí obsahovat / \\ ani :"
    } else if name.contains(['[', ']', '#', '^', '|']) {
        "název nesmí obsahovat [ ] # ^ |, odkazy by nefungovaly"
    } else {
        return Ok(name);
    };
    Err(io::Error::new(ErrorKind::InvalidInput, problem))
}

pub fn file_kind(path: &Path) -> FileKind {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.ends_with(".excalidraw.md") || name.ends_with(".excalidraw") {
        FileKind::Drawing
    } else if name.ends_with(".md") {
        FileKind::Note
    } else if name.ends_with(".base") {
        FileKind::Base
    } else {
        FileKind::Other
    }
}

/// All files of the tree in display order.
pub fn files(nodes: &[Node]) -> Vec<PathBuf> {
    fn visit(nodes: &[Node], out: &mut Vec<PathBuf>) {
        for node in nodes {
            match &node.children {
                Some(children) => visit(children, out),
                None => out.push(node.path.clone()),
            }
        }
    }
    let mut out = Vec::new();
    visit(nodes, &mut out);
    out
}

fn scan_dir(dir: &Path) -> Vec<Node> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut nodes: Vec<Node> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            // Linked directories may point outside or form a cycle.
            let kind = entry.file_type().ok()?;
            if kind.is_symlink() && entry.path().is_dir() {
                return None;
            }
            let path = entry.path();
            let children = kind.is_dir().then(|| scan_dir(&path));
            Some(Node {
                path,
                name,
                children,
            })
        })
        .collect();
    nodes.sort_by_cached_key(|node| (node.children.is_none(), fold(&node.name), node.name.clone()));
    nodes
}

/// Lower case without diacritics, for sorting.
fn fold(name: &str) -> String {
    name.nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

fn already_exists() -> io::Error {
    io::Error::new(ErrorKind::AlreadyExists, "takový název už existuje")
}

fn explain_exists(error: io::Error) -> io::Error {
    if error.kind() == ErrorKind::AlreadyExists {
        already_exists()
    } else {
        error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_both_roots() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let work = root.join("obsidian/git");
        fs::create_dir_all(&work).unwrap();
        assert_eq!(Vault::open(&work).unwrap().vault_root, work);
        fs::create_dir(root.join("obsidian/.obsidian")).unwrap();
        let vault = Vault::open(&work).unwrap();
        assert_eq!(vault.vault_root, root.join("obsidian"));
        assert_eq!(vault.work_root, work);
    }

    #[test]
    fn tree_is_sorted_and_skips_hidden() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b.md", "Článek 1.2.md", "a.md", "Cesta.md", ".hidden.md"] {
            fs::write(dir.path().join(name), "").unwrap();
        }
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        fs::create_dir_all(dir.path().join("z")).unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let names: Vec<_> = vault.scan().into_iter().map(|n| n.name).collect();
        assert_eq!(names, ["z", "a.md", "b.md", "Cesta.md", "Článek 1.2.md"]);
    }

    #[test]
    fn creating_never_overwrites_or_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let root = vault.work_root.clone();
        let path = vault.create_note(&root, "Verze 1.2").unwrap();
        assert!(path.ends_with("Verze 1.2.md"));
        fs::write(&path, "text").unwrap();
        assert!(vault.create_note(&root, "Verze 1.2").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"text");
        assert!(vault.create_note(&root, "../x").is_err());
        assert!(vault.create_note(&root.join(".."), "x").is_err());
        assert!(vault.check_rename(&root, &root.join("x")).is_err());
        let sub = vault.create_dir(&root, "sub").unwrap();
        assert!(vault.check_rename(&sub, &sub.join("inner")).is_err());
        assert!(vault.check_rename(&sub, &path).is_err());
    }
}
