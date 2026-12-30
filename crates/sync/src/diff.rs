//! What differs from the last commit, for showing it. Nothing is changed.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::command::Interrupt;
use crate::repository::{Error, Repository};

/// Larger files are not compared.
const MAX_SIZE: u64 = 2 * 1024 * 1024;
const MAX_LINES: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// From the root of the repository.
    pub path: PathBuf,
    pub state: FileState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub root: PathBuf,
    pub files: Vec<FileChange>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffLine {
    /// Unchanged lines are left out here.
    Gap,
    /// Its number in the current file.
    Same(usize, String),
    Added(usize, String),
    /// Its number in the last commit.
    Removed(usize, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Diff {
    Text {
        lines: Vec<DiffLine>,
        /// The rest was left out.
        is_cut: bool,
    },
    Binary,
    TooLarge,
}

/// Files in `work_root` that the next commit would contain.
pub fn changes(work_root: &Path) -> Result<Changes, String> {
    let read = || {
        let repository = Repository::open(work_root, Interrupt::default())?;
        let files = repository.changed_files()?;
        Ok(Changes {
            root: repository.root,
            files,
        })
    };
    match read() {
        Err(Error::NotRepository) => Ok(Changes::default()),
        other => other.map_err(text),
    }
}

/// `path` is from the root of the repository.
pub fn diff(work_root: &Path, path: &Path) -> Result<Diff, String> {
    let read = || {
        let repository = Repository::open(work_root, Interrupt::default())?;
        let full = repository.root.join(path);
        let on_disk = fs::symlink_metadata(&full).ok();
        if on_disk.as_ref().is_some_and(|meta| meta.len() > MAX_SIZE) {
            return Ok(Diff::TooLarge);
        }
        if let Some(text) = repository.diff(path)? {
            return Ok(parse(&text));
        }
        // Git does not compare files it does not know.
        let mut bytes = Vec::new();
        if on_disk.is_some_and(|meta| meta.is_file()) {
            File::open(&full)
                .and_then(|file| file.take(MAX_SIZE).read_to_end(&mut bytes))
                .map_err(|error| Error::Other(error.to_string()))?;
        }
        Ok(added(&bytes))
    };
    read().map_err(text)
}

fn text(error: Error) -> String {
    match error {
        Error::NotRepository => "složka není v gitu".into(),
        Error::Offline(text) | Error::Other(text) => text,
        Error::Blocked(_) | Error::Rejected => "repozitář je zaneprázdněný".into(),
    }
}

fn added(bytes: &[u8]) -> Diff {
    if bytes.contains(&0) {
        return Diff::Binary;
    }
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines().enumerate();
    let shown = lines.by_ref().take(MAX_LINES);
    Diff::Text {
        lines: shown
            .map(|(ix, line)| DiffLine::Added(ix + 1, line.to_owned()))
            .collect(),
        is_cut: lines.next().is_some(),
    }
}

/// Parses `git diff` of a single file.
fn parse(text: &str) -> Diff {
    let mut lines = Vec::new();
    let (mut old, mut new) = (0, 0);
    let mut is_cut = false;
    let mut in_hunk = false;
    for line in text.split_terminator('\n') {
        if let Some(header) = line.strip_prefix("@@ ") {
            let mut numbers = header.split(' ').map(|part| {
                let start = part[1..].split(',').next();
                start.and_then(|start| start.parse().ok()).unwrap_or(1)
            });
            (old, new) = (numbers.next().unwrap_or(1), numbers.next().unwrap_or(1));
            if !lines.is_empty() || new > 1 {
                lines.push(DiffLine::Gap);
            }
            in_hunk = true;
            continue;
        }
        if !in_hunk {
            if line.starts_with("Binary files ") {
                return Diff::Binary;
            }
            continue;
        }
        if lines.len() >= MAX_LINES {
            is_cut = true;
            break;
        }
        let content = line.get(1..).unwrap_or_default();
        let content = content.strip_suffix('\r').unwrap_or(content).to_owned();
        match line.as_bytes().first() {
            Some(b'+') => {
                lines.push(DiffLine::Added(new, content));
                new += 1;
            }
            Some(b'-') => {
                lines.push(DiffLine::Removed(old, content));
                old += 1;
            }
            // `\ No newline at end of file`
            Some(b'\\') => {}
            _ => {
                lines.push(DiffLine::Same(new, content));
                (old, new) = (old + 1, new + 1);
            }
        }
    }
    Diff::Text { lines, is_cut }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_have_their_numbers() {
        let text = "diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n\
                    @@ -1,2 +1,3 @@\n úvod\n--- pomlčky\n+++ plusy\r\n+konec\n\
                    @@ -10 +11 @@ nadpis\n-a\n\\ No newline at end of file\n+b\n";
        let expected = vec![
            DiffLine::Same(1, "úvod".into()),
            DiffLine::Removed(2, "-- pomlčky".into()),
            DiffLine::Added(2, "++ plusy".into()),
            DiffLine::Added(3, "konec".into()),
            DiffLine::Gap,
            DiffLine::Removed(10, "a".into()),
            DiffLine::Added(11, "b".into()),
        ];
        assert_eq!(
            parse(text),
            Diff::Text {
                lines: expected,
                is_cut: false
            }
        );
        assert_eq!(
            parse("index 1..2\nBinary files a/x and b/x differ\n"),
            Diff::Binary
        );
    }
}
