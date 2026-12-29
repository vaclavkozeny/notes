//! Saving images next to notes.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

use crate::disk;
use crate::vault::{Vault, valid_name};

/// Folder for images of `note`. A `setting` starting with `./` is a subfolder
/// next to the note, others are relative to the work root.
pub fn folder(vault: &Vault, setting: &str, note: &Path) -> io::Result<PathBuf> {
    let (base, rest) = match setting.strip_prefix("./") {
        Some(rest) => (note.parent().unwrap_or(&vault.work_root), rest),
        None if setting == "." => (note.parent().unwrap_or(&vault.work_root), ""),
        None => (vault.work_root.as_path(), setting),
    };
    let rest = Path::new(rest);
    let is_inside = rest.components().all(|c| matches!(c, Component::Normal(_)));
    if !is_inside {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "složka příloh musí být uvnitř vaultu",
        ));
    }
    Ok(base.join(rest))
}

/// Never overwrites: a taken name gets `-2`, `-3`…
pub fn save(dir: &Path, stem: &str, extension: &str, content: &[u8]) -> io::Result<PathBuf> {
    for number in 1.. {
        let name = match number {
            1 => format!("{stem}.{extension}"),
            _ => format!("{stem}-{number}.{extension}"),
        };
        let path = dir.join(valid_name(&name)?);
        // Reserves the name, the content follows atomically.
        match File::create_new(&path) {
            Ok(_) => {
                if let Err(error) = disk::write_atomic(&path, content) {
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    unreachable!("there is always a free number")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders() {
        let vault = Vault {
            work_root: "/v/git".into(),
            vault_root: "/v".into(),
        };
        let note = Path::new("/v/git/TUL/a.md");
        let find = |setting| folder(&vault, setting, note);
        assert_eq!(find("_g/A").unwrap(), Path::new("/v/git/_g/A"));
        assert_eq!(find("./img").unwrap(), Path::new("/v/git/TUL/img"));
        assert_eq!(find(".").unwrap(), Path::new("/v/git/TUL"));
        assert!(find("../ven").is_err() && find("/etc").is_err() && find("./../..").is_err());
    }

    #[test]
    fn names_are_never_reused() {
        let dir = tempfile::tempdir().unwrap();
        let first = save(dir.path(), "Pasted image 1", "png", b"a").unwrap();
        let second = save(dir.path(), "Pasted image 1", "png", b"b").unwrap();
        assert!(second.ends_with("Pasted image 1-2.png"));
        assert_eq!(fs::read(first).unwrap(), b"a");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        assert!(save(&dir.path().join("není"), "a", "png", b"").is_err());
    }
}
