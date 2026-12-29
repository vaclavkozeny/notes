//! Links between notes: finding, resolving and fixing them after a rename.

use std::collections::HashMap;
use std::io;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};

use crate::disk::{self, Fingerprint};
use crate::vault::Vault;

/// Characters that would break the `[text](target)` syntax.
const LINK_ESCAPES: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'(')
    .add(b')')
    .add(b'<')
    .add(b'>')
    .add(b'%')
    .add(b'#');

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Wiki,
    Markdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub kind: LinkKind,
    /// Range of the path only, without `#heading` and `|alias`.
    pub range: Range<usize>,
}

/// Finds links outside of code.
pub fn find_links(text: &str) -> Vec<Link> {
    let mut links = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start_matches([' ', '\t', '>']);
        let marker = trimmed.bytes().next().unwrap_or(0);
        let run = trimmed.bytes().take_while(|b| *b == marker).count();
        let is_fence = matches!(marker, b'`' | b'~') && run >= 3;
        match fence {
            Some((open, len)) => {
                if is_fence && marker == open && run >= len && trimmed[run..].trim().is_empty() {
                    fence = None;
                }
            }
            None if is_fence && !(marker == b'`' && trimmed[run..].contains('`')) => {
                fence = Some((marker, run));
            }
            None => find_in_line(line, offset, &mut links),
        }
        offset += line.len();
    }
    links
}

fn find_in_line(line: &str, offset: usize, links: &mut Vec<Link>) {
    let bytes = line.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &line[at..];
        if rest.starts_with('`') {
            let run = rest.bytes().take_while(|b| *b == b'`').count();
            at += match closing_backticks(&rest[run..], run) {
                Some(len) => run + len + run,
                None => run,
            };
        } else if let Some(inner) = rest.strip_prefix("[[") {
            let Some(len) = inner.find("]]") else {
                at += 2;
                continue;
            };
            let inner = &inner[..len];
            let path = &inner[..inner.find(['#', '|']).unwrap_or(len)];
            // `\|` separates the alias inside tables.
            let path = path.strip_suffix('\\').unwrap_or(path);
            if !path.trim().is_empty() {
                links.push(Link {
                    kind: LinkKind::Wiki,
                    range: trimmed(path, offset + at + 2),
                });
            }
            at += 2 + len + 2;
        } else if rest.starts_with("](") {
            let start = at + 2;
            let inner = &line[start..];
            let (start, len) = if let Some(inner) = inner.strip_prefix('<') {
                (start + 1, inner.find('>'))
            } else {
                (start, markdown_target_len(inner))
            };
            let Some(len) = len else {
                at += 2;
                continue;
            };
            let target = &line[start..start + len];
            let path = &target[..target.find('#').unwrap_or(len)];
            if !path.is_empty() && !is_external(path) {
                links.push(Link {
                    kind: LinkKind::Markdown,
                    range: offset + start..offset + start + path.len(),
                });
            }
            at = start + len;
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
}

fn closing_backticks(text: &str, run: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let len = bytes[at..].iter().take_while(|b| **b == b'`').count();
        if len == run {
            return Some(at);
        }
        at += len.max(1);
    }
    None
}

fn trimmed(text: &str, offset: usize) -> Range<usize> {
    let start = offset + text.len() - text.trim_start().len();
    start..start + text.trim().len()
}

/// Length of a target up to a space or the closing parenthesis; parentheses may nest.
fn markdown_target_len(text: &str) -> Option<usize> {
    let mut depth = 0;
    for (ix, c) in text.char_indices() {
        match c {
            ' ' | '\n' if depth == 0 => return Some(ix),
            '\n' => return None,
            '(' => depth += 1,
            ')' if depth == 0 => return Some(ix),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn is_external(target: &str) -> bool {
    target.starts_with('/')
        || target.split_once(':').is_some_and(|(scheme, _)| {
            scheme.len() > 1
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        })
}

/// Resolves link targets the way Obsidian does.
#[derive(Debug, Default)]
pub struct LinkIndex {
    vault_root: PathBuf,
    /// Lower-case file name -> files with that name.
    by_name: HashMap<String, Vec<PathBuf>>,
}

impl LinkIndex {
    pub fn new<'a>(vault: &Vault, files: impl IntoIterator<Item = &'a Path>) -> Self {
        let mut by_name: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for file in files {
            let files = by_name.entry(name_key(file)).or_default();
            files.push(file.to_path_buf());
        }
        Self {
            vault_root: vault.vault_root.clone(),
            by_name,
        }
    }

    pub fn resolve(&self, target: &str, kind: LinkKind, source: &Path) -> Option<&Path> {
        let decoded;
        let target = match kind {
            LinkKind::Wiki => target,
            LinkKind::Markdown => {
                decoded = percent_decode_str(target).decode_utf8().ok()?;
                &decoded
            }
        };
        // A note may itself contain a dot, so `.md` is always tried first.
        self.find(&format!("{target}.md"), source)
            .or_else(|| self.find(target, source))
    }

    fn find(&self, target: &str, source: &Path) -> Option<&Path> {
        let target = Path::new(target);
        let candidates = self.by_name.get(&name_key(target))?;
        let source_dir = source.parent()?;
        let exact = |path: PathBuf| {
            candidates
                .iter()
                .map(PathBuf::as_path)
                .find(|file| lower(file) == lower(&path))
        };
        if target
            .components()
            .any(|c| matches!(c, Component::CurDir | Component::ParentDir))
        {
            return exact(normalize(&source_dir.join(target)));
        }
        if target.components().count() > 1
            && let Some(found) =
                exact(self.vault_root.join(target)).or_else(|| exact(source_dir.join(target)))
        {
            return Some(found);
        }
        let suffix = format!("/{}", lower(target));
        candidates
            .iter()
            .map(PathBuf::as_path)
            .filter(|file| lower(file).ends_with(&suffix))
            .min_by_key(|file| {
                (
                    file.parent() != Some(source_dir),
                    file.components().count(),
                    file.to_path_buf(),
                )
            })
    }

    /// Shortest unambiguous wiki link target; paths are relative to the vault root.
    pub fn shortest_target(&self, file: &Path) -> String {
        let unique = self
            .by_name
            .get(&name_key(file))
            .is_none_or(|files| files.len() == 1);
        let path = if unique {
            Path::new(file.file_name().unwrap_or_default())
        } else {
            file.strip_prefix(&self.vault_root).unwrap_or(file)
        };
        path.to_string_lossy().into_owned()
    }
}

fn name_key(path: &Path) -> String {
    lower(Path::new(path.file_name().unwrap_or_default()))
}

fn lower(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// Path after the rename.
    pub path: PathBuf,
    pub new_text: String,
    pub original: Fingerprint,
    pub links: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamePlan {
    pub from: PathBuf,
    pub to: PathBuf,
    pub changes: Vec<FileChange>,
}

/// Computes which links have to change so that every link keeps pointing to
/// the same file after `from` (a file or a directory) becomes `to`.
pub fn plan_rename(
    vault: &Vault,
    files: &[PathBuf],
    from: &Path,
    to: &Path,
) -> io::Result<RenamePlan> {
    let moved = |path: &Path| match path.strip_prefix(from) {
        Ok(rest) if rest.as_os_str().is_empty() => to.to_path_buf(),
        Ok(rest) => to.join(rest),
        Err(_) => path.to_path_buf(),
    };
    let new_files: Vec<PathBuf> = files.iter().map(|file| moved(file)).collect();
    let old_index = LinkIndex::new(vault, files.iter().map(PathBuf::as_path));
    let new_index = LinkIndex::new(vault, new_files.iter().map(PathBuf::as_path));

    let mut changes = Vec::new();
    for (file, new_file) in files.iter().zip(&new_files) {
        if !lower(file).ends_with(".md") {
            continue;
        }
        let text = match disk::read_text(file) {
            Ok(text) => text,
            // Not a text note, so it cannot contain links we understand.
            Err(error) if error.kind() == io::ErrorKind::InvalidData => continue,
            Err(error) => return Err(error),
        };
        let mut new_text = String::new();
        let mut copied = 0;
        let mut links = 0;
        for link in find_links(&text) {
            let target = &text[link.range.clone()];
            let Some(old) = old_index.resolve(target, link.kind, file) else {
                continue;
            };
            let expected = moved(old);
            if new_index.resolve(target, link.kind, new_file) == Some(&expected) {
                continue;
            }
            new_text.push_str(&text[copied..link.range.start]);
            new_text.push_str(&rewrite(&new_index, target, link.kind, new_file, &expected));
            copied = link.range.end;
            links += 1;
        }
        if links > 0 {
            new_text.push_str(&text[copied..]);
            changes.push(FileChange {
                path: new_file.clone(),
                new_text,
                original: Fingerprint::of(text.as_bytes()),
                links,
            });
        }
    }
    Ok(RenamePlan {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
        changes,
    })
}

fn rewrite(
    index: &LinkIndex,
    old_target: &str,
    kind: LinkKind,
    source: &Path,
    file: &Path,
) -> String {
    let keep_extension = old_target.to_lowercase().ends_with(".md");
    let strip = |target: String| {
        if keep_extension {
            target
        } else {
            target
                .strip_suffix(".md")
                .map(str::to_owned)
                .unwrap_or(target)
        }
    };
    match kind {
        LinkKind::Wiki => strip(index.shortest_target(file)),
        LinkKind::Markdown => {
            let decoded = percent_decode_str(old_target).decode_utf8_lossy();
            let from_root = decoded.contains('/')
                && !decoded.starts_with('.')
                && file.starts_with(&index.vault_root)
                && !source.parent().is_some_and(|dir| file.starts_with(dir));
            let path = if from_root {
                let path = file.strip_prefix(&index.vault_root).unwrap_or(file);
                path.to_path_buf()
            } else {
                relative(source.parent().unwrap_or(source), file)
            };
            let path = strip(path.to_string_lossy().into_owned());
            encode(&path)
        }
    }
}

/// Escapes only what breaks the syntax; Czech names stay readable.
fn encode(path: &str) -> String {
    let escape = |c: char| {
        if c.is_ascii() {
            utf8_percent_encode(c.encode_utf8(&mut [0; 4]), LINK_ESCAPES).to_string()
        } else {
            c.to_string()
        }
    };
    path.chars().map(escape).collect()
}

fn relative(dir: &Path, file: &Path) -> PathBuf {
    let common = dir
        .components()
        .zip(file.components())
        .take_while(|(a, b)| a == b)
        .count();
    let up = dir.components().count() - common;
    std::iter::repeat_n(Component::ParentDir, up)
        .chain(file.components().skip(common))
        .collect()
}

/// Renames and then fixes links. Files changed since the plan was made are
/// left alone and reported.
pub fn apply_rename(vault: &Vault, plan: &RenamePlan) -> io::Result<Vec<String>> {
    vault.check_rename(&plan.from, &plan.to)?;
    std::fs::rename(&plan.from, &plan.to)?;
    let mut problems = Vec::new();
    for change in &plan.changes {
        if let Err(error) = disk::save(&change.path, &change.new_text, change.original) {
            problems.push(format!("{}: {error}", change.path.display()));
        }
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn targets(text: &str) -> Vec<&str> {
        find_links(text)
            .into_iter()
            .map(|link| &text[link.range])
            .collect()
    }

    #[test]
    fn finds_all_kinds_of_links() {
        assert_eq!(
            targets("[[A]] ![[b c.png|400]] [[git/D#H|x]] [t](e%20f.md#h) [u](<g h.md>) [[ I ]]"),
            ["A", "b c.png", "git/D", "e%20f.md", "g h.md", "I"]
        );
        assert_eq!(targets("| [[A\\|b]] | [z](a(1).md) |"), ["A", "a(1).md"]);
        assert_eq!(
            targets("[w](https://x.cz) [m](mailto:a@b) [[#tady]]"),
            [""; 0]
        );
        assert_eq!(targets("`[[A]]` ``[[B]] ` `` [[C]]"), ["C"]);
        assert_eq!(targets("```\n[[A]]\n```\n[[B]]\n~~~\n[[C]]"), ["B"]);
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        vault: Vault,
    }

    /// `obsidian/.obsidian` + `obsidian/git`, like the real layout.
    fn fixture(files: &[(&str, &str)]) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("obsidian/git");
        fs::create_dir_all(dir.path().join("obsidian/.obsidian")).unwrap();
        for (name, text) in files {
            let path = work.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let vault = Vault::open(&work).unwrap();
        Fixture { _dir: dir, vault }
    }

    impl Fixture {
        fn rename(&self, from: &str, to: &str) -> usize {
            let files = crate::vault::files(&self.vault.scan());
            let root = &self.vault.work_root;
            let plan = plan_rename(&self.vault, &files, &root.join(from), &root.join(to)).unwrap();
            let count = plan.changes.len();
            assert_eq!(apply_rename(&self.vault, &plan).unwrap(), [""; 0]);
            count
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.vault.work_root.join(name)).unwrap()
        }
    }

    #[test]
    fn rename_fixes_every_link_form() {
        let f = fixture(&[
            ("TUL/Stará 1.0.md", "self [[Stará 1.0#H]]"),
            (
                "Home/a.md",
                "[[Stará 1.0]] [[stará 1.0|t]] [[git/TUL/Stará 1.0#H|x]] [[Stará 1.0.md]]\r\n\
                 [m](../TUL/Star%C3%A1%201.0.md#h) `[[Stará 1.0]]` [[Jiná]]",
            ),
            ("Home/b.md", "nothing"),
        ]);
        assert_eq!(f.rename("TUL/Stará 1.0.md", "TUL/Nová (2).md"), 2);
        assert_eq!(f.read("TUL/Nová (2).md"), "self [[Nová (2)#H]]");
        assert_eq!(
            f.read("Home/a.md"),
            "[[Nová (2)]] [[Nová (2)|t]] [[Nová (2)#H|x]] [[Nová (2).md]]\r\n\
             [m](../TUL/Nová%20%282%29.md#h) `[[Stará 1.0]]` [[Jiná]]"
        );
    }

    #[test]
    fn moving_leaves_links_that_still_work() {
        let f = fixture(&[
            ("a.md", "[[b]] [[git/x/b]] ![[obr.png]]"),
            ("x/b.md", "[r](../a.md) [[a]]"),
            ("obr.png", ""),
        ]);
        assert_eq!(f.rename("x/b.md", "x/y z.md"), 1);
        assert_eq!(f.read("a.md"), "[[y z]] [[y z]] ![[obr.png]]");
        fs::create_dir(f.vault.work_root.join("d")).unwrap();
        assert_eq!(f.rename("x", "d/x"), 1);
        assert_eq!(f.read("a.md"), "[[y z]] [[y z]] ![[obr.png]]");
        assert_eq!(f.read("d/x/y z.md"), "[r](../../a.md) [[a]]");
    }

    #[test]
    fn ambiguous_names_get_a_path_from_the_vault_root() {
        let f = fixture(&[("x/a.md", ""), ("y/b.md", ""), ("z.md", "[[a]] [[b]]")]);
        assert_eq!(f.rename("x/a.md", "x/b.md"), 1);
        // The untouched link to `y/b` would otherwise start pointing to `x/b`.
        assert_eq!(f.read("z.md"), "[[git/x/b]] [[git/y/b]]");
    }

    #[test]
    fn drawings_resolve_without_the_md_extension() {
        let f = fixture(&[
            ("g/Kresba 1.2.excalidraw.md", ""),
            ("a.md", "![[Kresba 1.2.excalidraw]]"),
        ]);
        f.rename("g/Kresba 1.2.excalidraw.md", "g/Schéma.excalidraw.md");
        assert_eq!(f.read("a.md"), "![[Schéma.excalidraw]]");
    }

    #[test]
    fn file_changed_after_planning_is_not_overwritten() {
        let f = fixture(&[("a.md", "[[b]]"), ("b.md", "")]);
        let root = &f.vault.work_root;
        let files = crate::vault::files(&f.vault.scan());
        let plan = plan_rename(&f.vault, &files, &root.join("b.md"), &root.join("c.md")).unwrap();
        fs::write(root.join("a.md"), "[[b]] new").unwrap();
        assert_eq!(apply_rename(&f.vault, &plan).unwrap().len(), 1);
        assert_eq!(f.read("a.md"), "[[b]] new");
    }
}
