//! File access that never loses data: atomic writes and conflict detection.

use std::fs::{self, File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Hash of file content as last seen on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint(u64);

impl Fingerprint {
    pub fn of(content: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        content.hash(&mut hasher);
        Self(hasher.finish())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// Somebody else changed the file; nothing was written.
    #[error("soubor mezitím změnil jiný program")]
    Changed,
    #[error("soubor mezitím někdo smazal")]
    Deleted,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Reads a note. Files that are not valid UTF-8 are refused, because editing
/// them as text would damage them.
pub fn read_text(path: &Path) -> io::Result<String> {
    String::from_utf8(fs::read(path)?)
        .map_err(|_| io::Error::new(ErrorKind::InvalidData, "soubor není v kódování UTF-8"))
}

/// Saves only if the file on disk is still the one the caller has seen.
pub fn save(path: &Path, content: &str, expected: Fingerprint) -> Result<Fingerprint, SaveError> {
    let on_disk = match fs::read(path) {
        Ok(bytes) => Fingerprint::of(&bytes),
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(SaveError::Deleted),
        Err(error) => return Err(error.into()),
    };
    let new = Fingerprint::of(content.as_bytes());
    if on_disk != expected {
        return Err(SaveError::Changed);
    }
    if on_disk != new {
        write_atomic(path, content.as_bytes())?;
    }
    Ok(new)
}

/// Temporary file in the same directory, fsync, rename. Keeps permissions and
/// writes through symbolic links instead of replacing them.
pub fn write_atomic(path: &Path, content: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let target = match fs::canonicalize(path) {
        Ok(target) => target,
        Err(error) if error.kind() == ErrorKind::NotFound => path.to_path_buf(),
        Err(error) => return Err(error),
    };
    let dir = parent(&target)?;
    let temporary = dir.join(format!(
        ".notes-{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        if let Ok(metadata) = fs::metadata(&target) {
            file.set_permissions(metadata.permissions())?;
        }
        file.write_all(content)?;
        file.sync_all()?;
        fs::rename(&temporary, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
        return result;
    }
    // Make the rename itself durable; the content is already safe.
    let _ = File::open(dir).and_then(|dir| dir.sync_all());
    Ok(())
}

fn parent(path: &Path) -> io::Result<PathBuf> {
    path.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "chybí nadřazená složka"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn save_detects_foreign_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, "one").unwrap();
        let seen = Fingerprint::of(b"one");
        let seen = save(&path, "two", seen).unwrap();
        fs::write(&path, "foreign").unwrap();
        assert!(matches!(save(&path, "x", seen), Err(SaveError::Changed)));
        assert_eq!(fs::read_to_string(&path).unwrap(), "foreign");
        fs::remove_file(&path).unwrap();
        assert!(matches!(save(&path, "x", seen), Err(SaveError::Deleted)));
        assert!(!path.exists());
    }

    #[test]
    fn unchanged_content_is_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, "same").unwrap();
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        save(&path, "same", Fingerprint::of(b"same")).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    }

    #[test]
    fn write_keeps_permissions_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.md");
        let link = dir.path().join("link.md");
        fs::write(&real, "one").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&real, &link).unwrap();
        write_atomic(&link, b"two").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"two");
        let mode = fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
