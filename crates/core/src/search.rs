//! Full-text search over notes, built on the ripgrep libraries.

use std::collections::HashMap;
use std::ops::{ControlFlow, Range};
use std::path::{Path, PathBuf};

use grep_matcher::{LineTerminator, Matcher};
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{Searcher, SearcherBuilder, sinks};
use ignore::WalkBuilder;
use regex_syntax::hir::{Class, ClassUnicode, ClassUnicodeRange, Hir, HirKind, Repetition};
use unicode_normalization::UnicodeNormalization;

use crate::vault::{FileKind, file_kind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Off means smart case: upper case in the query makes it sensitive.
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
    pub ignore_diacritics: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            match_case: false,
            whole_word: false,
            regex: false,
            ignore_diacritics: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMatch {
    /// Zero-based.
    pub line: usize,
    /// The line without its line ending.
    pub text: String,
    /// Byte ranges in `text`.
    pub ranges: Vec<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatches {
    pub path: PathBuf,
    pub lines: Vec<LineMatch>,
}

#[derive(Debug, Clone)]
pub struct Query {
    matcher: RegexMatcher,
}

impl Query {
    pub fn new(query: &str, options: Options) -> Result<Self, String> {
        let pattern = if options.regex {
            query.to_owned()
        } else {
            regex_syntax::escape(query)
        };
        let sensitive = options.match_case || query.chars().any(char::is_uppercase);
        let pattern = if options.ignore_diacritics {
            let hir = regex_syntax::parse(&pattern).map_err(|error| error.to_string())?;
            fold_diacritics(&hir).to_string()
        } else {
            pattern
        };
        let matcher = RegexMatcherBuilder::new()
            .case_insensitive(!sensitive)
            .word(options.whole_word)
            .crlf(true)
            .build(&pattern)
            .map_err(|error| error.to_string())?;
        Ok(Self { matcher })
    }

    pub fn search_text(&self, text: &str) -> Vec<LineMatch> {
        self.search_with(&mut searcher(), text)
    }

    fn search_with(&self, searcher: &mut Searcher, text: &str) -> Vec<LineMatch> {
        let mut lines = Vec::new();
        let sink = sinks::UTF8(|number, line| {
            let text = line.trim_end_matches(['\n', '\r']);
            let mut ranges = Vec::new();
            self.matcher.find_iter(text.as_bytes(), |m| {
                if !m.is_empty() {
                    ranges.push(m.start()..m.end());
                }
                true
            })?;
            if !ranges.is_empty() {
                lines.push(LineMatch {
                    line: number as usize - 1,
                    text: text.to_owned(),
                    ranges,
                });
            }
            Ok(true)
        });
        searcher
            .search_slice(&self.matcher, text.as_bytes(), sink)
            .expect("searching UTF-8 text in memory cannot fail");
        lines
    }
}

fn searcher() -> Searcher {
    SearcherBuilder::new()
        .line_number(true)
        // Must agree with the matcher, otherwise every search fails.
        .line_terminator(LineTerminator::crlf())
        .build()
}

/// Searches every note under `root` in a stable order. `open` holds the
/// current text of open notes, which wins over the file on disk. `on_file` is
/// called for each file with a match and may stop the search.
pub fn search(
    root: &Path,
    query: &Query,
    open: &HashMap<PathBuf, String>,
    mut on_file: impl FnMut(Option<FileMatches>) -> ControlFlow<()>,
) {
    let walk = WalkBuilder::new(root)
        // Ignore files above the work root must not be read.
        .parents(false)
        .git_global(false)
        .require_git(false)
        .sort_by_file_name(|a, b| a.cmp(b))
        .build();
    let mut searcher = searcher();
    for entry in walk.flatten() {
        let path = entry.path();
        let kind = file_kind(path);
        let is_file = entry.file_type().is_some_and(|kind| kind.is_file());
        if !is_file || !matches!(kind, FileKind::Note | FileKind::Drawing) {
            continue;
        }
        let from_disk;
        let text = match open.get(path) {
            Some(text) => text,
            None => match crate::disk::read_text(path) {
                Ok(text) => {
                    from_disk = text;
                    &from_disk
                }
                Err(_) => continue,
            },
        };
        let lines = if kind == FileKind::Drawing {
            let (text, first_line) = drawing_texts(text);
            let mut lines = query.search_with(&mut searcher, text);
            for line in &mut lines {
                line.line += first_line;
            }
            lines
        } else {
            query.search_with(&mut searcher, text)
        };
        let found = (!lines.is_empty()).then(|| FileMatches {
            path: path.to_path_buf(),
            lines,
        });
        if on_file(found).is_break() {
            return;
        }
    }
}

/// The `## Text Elements` section of a drawing and its first line number.
fn drawing_texts(text: &str) -> (&str, usize) {
    let mut start = None;
    let mut offset = 0;
    for (number, line) in text.split_inclusive('\n').enumerate() {
        match (start, line.trim_end()) {
            (None, "## Text Elements" | "# Text Elements") => {
                start = Some((offset + line.len(), number + 1));
            }
            (Some((from, first)), "%%" | "## Drawing" | "# Drawing" | "## Embedded Files") => {
                return (&text[from..offset], first);
            }
            _ => {}
        }
        offset += line.len();
    }
    start.map_or(("", 0), |(from, first)| (&text[from..], first))
}

/// Replaces every letter with a class of the same letter with any diacritics,
/// optionally followed by combining marks.
fn fold_diacritics(hir: &Hir) -> Hir {
    match hir.kind() {
        HirKind::Literal(literal) => match std::str::from_utf8(&literal.0) {
            Ok(text) => Hir::concat(text.nfc().map(fold_char).collect()),
            Err(_) => hir.clone(),
        },
        HirKind::Repetition(repetition) => Hir::repetition(Repetition {
            sub: Box::new(fold_diacritics(&repetition.sub)),
            ..repetition.clone()
        }),
        HirKind::Capture(capture) => fold_diacritics(&capture.sub),
        HirKind::Concat(parts) => Hir::concat(parts.iter().map(fold_diacritics).collect()),
        HirKind::Alternation(parts) => {
            Hir::alternation(parts.iter().map(fold_diacritics).collect())
        }
        HirKind::Empty | HirKind::Class(_) | HirKind::Look(_) => hir.clone(),
    }
}

fn fold_char(c: char) -> Hir {
    let Some(base) = base_letter(c) else {
        return Hir::literal(c.to_string().into_bytes());
    };
    let class = |ranges: Vec<(char, char)>| {
        let ranges = ranges
            .into_iter()
            .map(|(a, b)| ClassUnicodeRange::new(a, b));
        Hir::class(Class::Unicode(ClassUnicode::new(ranges)))
    };
    let variants = ('\u{c0}'..='\u{24f}')
        .chain('\u{1e00}'..='\u{1eff}')
        .filter(|other| base_letter(*other) == Some(base))
        .chain([base])
        .map(|c| (c, c))
        .collect();
    let marks = Hir::repetition(Repetition {
        min: 0,
        max: None,
        greedy: true,
        sub: Box::new(class(vec![('\u{300}', '\u{36f}')])),
    });
    Hir::concat(vec![class(variants), marks])
}

fn base_letter(c: char) -> Option<char> {
    c.nfd().next().filter(char::is_ascii_alphabetic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn found(query: &str, options: Options, text: &str) -> Vec<String> {
        let query = Query::new(query, options).unwrap();
        query
            .search_text(text)
            .into_iter()
            .flat_map(|line| {
                let text = line.text;
                line.ranges
                    .into_iter()
                    .map(move |range| text[range].to_owned())
            })
            .collect()
    }

    #[test]
    fn diacritics() {
        let on = Options::default();
        let off = Options {
            ignore_diacritics: false,
            ..on
        };
        let text = "úkol Ukol u\u{301}kol UKOL";
        assert_eq!(found("ukol", on, text).len(), 4);
        assert_eq!(found("úkol", on, text).len(), 4);
        assert_eq!(found("ukol", off, text), ["Ukol", "UKOL"]);
        assert_eq!(found("Ukol", on, text), ["Ukol"], "smart case");
        let regex = Options { regex: true, ..on };
        assert_eq!(
            found("(prilis|kun)+\\b", regex, "příliš kůň koník"),
            ["příliš", "kůň"]
        );
    }

    #[test]
    fn options() {
        let base = Options::default();
        let case = Options {
            match_case: true,
            ..base
        };
        assert_eq!(found("a", case, "A a"), ["a"]);
        let word = Options {
            whole_word: true,
            ..base
        };
        assert_eq!(found("rok", word, "roky rok, pokrok"), ["rok"]);
        assert_eq!(found("a.b(", base, "axb( a.b("), ["a.b("]);
        let regex = Options {
            regex: true,
            ..base
        };
        assert!(Query::new("(", regex).is_err());
        assert_eq!(found("x*", regex, "abc"), [""; 0], "empty matches");
    }

    #[test]
    fn lines_and_crlf() {
        let query = Query::new(
            "b$",
            Options {
                regex: true,
                ..Default::default()
            },
        )
        .unwrap();
        let lines = query.search_text("a\r\nž b\r\n");
        assert_eq!(lines[0].text, "ž b");
        let query = Query::new("b", Options::default()).unwrap();
        let line = &query.search_text("a\r\nž b\r\n")[0];
        assert_eq!((line.line, line.text.as_str()), (1, "ž b"));
        assert_eq!(&line.text[line.ranges[0].clone()], "b");
    }

    #[test]
    fn walks_only_searchable_content() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("a.md", "slon");
        write("open.md", "old");
        write("skip/b.md", "slon");
        write(".hidden/c.md", "slon");
        write("d.txt", "slon");
        write(".gitignore", "skip/\n");
        write(
            "k.excalidraw.md",
            "slon\n## Text Elements\nx ^1\nslon ^2\n%%\n## Drawing\n```json\nslon\n```\n%%",
        );
        let open = HashMap::from([(dir.path().join("open.md"), "nový slon".to_owned())]);
        let query = Query::new("slon", Options::default()).unwrap();
        let mut results = Vec::new();
        search(dir.path(), &query, &open, |file| {
            results.extend(file);
            ControlFlow::Continue(())
        });
        let found: Vec<_> = results
            .iter()
            .map(|file| {
                let name = file.path.file_name().unwrap().to_str().unwrap();
                (name, file.lines.iter().map(|l| l.line).collect::<Vec<_>>())
            })
            .collect();
        assert_eq!(
            found,
            [
                ("a.md", vec![0]),
                ("k.excalidraw.md", vec![3]),
                ("open.md", vec![0])
            ]
        );
    }
}
