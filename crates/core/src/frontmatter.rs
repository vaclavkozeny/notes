//! Edits of single top-level keys in YAML frontmatter. Everything else in the
//! file stays byte for byte as it was, including comments and line endings.
//!
//! This is not a YAML parser. Values it does not understand are reported and
//! never rewritten.

use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("poznámka nemá na začátku vlastnosti mezi ---")]
    Missing,
    #[error("vlastnost „{0}“ je v souboru víckrát")]
    Duplicate(String),
    #[error("vlastnost „{0}“ má složitější zápis, uprav ji přímo v poznámce")]
    Unsupported(String),
}

#[derive(Debug)]
struct Entry {
    key: String,
    /// Whole lines of the entry with the last line ending.
    span: Range<usize>,
    /// Value on the first line without spaces and a comment around it.
    value: Range<usize>,
    /// Something follows on the next lines.
    multiline: bool,
}

#[derive(Debug)]
pub struct Frontmatter<'a> {
    text: &'a str,
    entries: Vec<Entry>,
    /// Start of the closing `---`.
    end: usize,
}

/// Raw YAML text of a value; `None` means a missing key.
pub type Raw = Option<String>;

impl<'a> Frontmatter<'a> {
    pub fn parse(text: &'a str) -> Option<Self> {
        let bom = if text.starts_with('\u{feff}') { 3 } else { 0 };
        let mut lines = text[bom..].split_inclusive('\n');
        let first = lines.next()?;
        if first.trim_end() != "---" || !first.ends_with('\n') {
            return None;
        }
        let mut at = bom + first.len();
        let mut entries: Vec<Entry> = Vec::new();
        // Blank lines and comments belong to an entry only if it continues.
        let mut open = false;
        for line in lines {
            let content = line.trim_end();
            let range = at..at + line.len();
            at = range.end;
            if content == "---" || content == "..." {
                return Some(Self {
                    text,
                    entries,
                    end: range.start,
                });
            }
            if content.is_empty() || content.starts_with('#') {
                continue;
            }
            let continues = content.starts_with([' ', '\t'])
                || content == "-"
                || content.starts_with("- ")
                || content.starts_with([']', '}']);
            if continues {
                if let (true, Some(entry)) = (open, entries.last_mut()) {
                    // An indented comment is not a value.
                    if !content.trim_start().starts_with('#') {
                        entry.multiline = true;
                        entry.span.end = range.end;
                    }
                }
                continue;
            }
            let Some((key, value)) = split_key(content) else {
                open = false;
                continue;
            };
            open = true;
            let start = range.start + value;
            entries.push(Entry {
                key,
                value: value_range(&text[start..range.start + content.len()], start),
                span: range,
                multiline: false,
            });
        }
        None
    }

    fn entry(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.key == key)
    }

    pub fn has(&self, key: &str) -> bool {
        self.entry(key).is_some()
    }

    /// Decoded single value. Empty and `null` are the same as a missing key.
    pub fn scalar(&self, key: &str) -> Option<String> {
        let entry = self.entry(key).filter(|entry| !entry.multiline)?;
        decode(&self.text[entry.value.clone()])
    }

    /// Items of `[a, b]`, of lines with `- ` or a single value.
    pub fn list(&self, key: &str) -> Vec<String> {
        let Some(entry) = self.entry(key) else {
            return Vec::new();
        };
        let value = &self.text[entry.value.clone()];
        if value.starts_with('[') {
            let all = &self.text[entry.value.start..entry.span.end];
            return flow_items(all);
        }
        if !entry.multiline {
            return decode(value).into_iter().collect();
        }
        self.text[entry.value.end..entry.span.end]
            .lines()
            .filter_map(|line| line.trim().strip_prefix("- "))
            .filter_map(|item| decode(&item[value_range(item, 0)]))
            .collect()
    }

    /// Raw value for `edit`. Fails for values that cannot be edited.
    pub fn raw(&self, key: &str) -> Result<Raw, EditError> {
        let mut found = self.entries.iter().filter(|entry| entry.key == key);
        let Some(entry) = found.next() else {
            return Ok(None);
        };
        if found.next().is_some() {
            return Err(EditError::Duplicate(key.into()));
        }
        let value = &self.text[entry.value.clone()];
        if entry.multiline || value.starts_with(['&', '*', '!', '|', '>', '[', '{']) {
            return Err(EditError::Unsupported(key.into()));
        }
        Ok(Some(value.to_owned()))
    }

    /// Replaces values, adds missing keys to the end and removes those with
    /// `None`. Nothing else changes.
    pub fn edit(&self, changes: &[(&str, Raw)]) -> Result<String, EditError> {
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        let mut added = String::new();
        let first = self.text.find('\n').unwrap_or(0);
        let eol = if self.text[..first].ends_with('\r') {
            "\r\n"
        } else {
            "\n"
        };
        for (key, new) in changes {
            let old = self.raw(key)?;
            let entry = self.entry(key);
            match (entry, new) {
                _ if old == *new => {}
                (None, None) => {}
                (None, Some(new)) => added.push_str(&format!("{key}: {new}{eol}")),
                (Some(entry), None) => edits.push((entry.span.clone(), String::new())),
                (Some(entry), Some(new)) => {
                    let glued = self.text[..entry.value.start].ends_with(':');
                    let space = if glued && !new.is_empty() { " " } else { "" };
                    edits.push((entry.value.clone(), format!("{space}{new}")));
                }
            }
        }
        if !added.is_empty() {
            edits.push((self.end..self.end, added));
        }
        edits.sort_by_key(|(range, _)| range.start);
        let mut text = self.text.to_owned();
        for (range, new) in edits.into_iter().rev() {
            text.replace_range(range, &new);
        }
        Ok(text)
    }
}

/// Key and the offset behind its colon.
fn split_key(line: &str) -> Option<(String, usize)> {
    let quote = line.chars().next().filter(|c| matches!(c, '"' | '\''));
    let key_end = match quote {
        Some(quote) => line[1..].find(quote)? + 2,
        None => {
            let mut from = 0;
            loop {
                let colon = from + line[from..].find(':')?;
                let after = line[colon + 1..].chars().next();
                if after.is_none_or(char::is_whitespace) {
                    break colon;
                }
                from = colon + 1;
            }
        }
    };
    let rest = line[key_end..].trim_start();
    if !rest.starts_with(':') {
        return None;
    }
    let colon = line.len() - rest.len();
    let key = decode(line[..key_end].trim())?;
    Some((key, colon + 1))
}

/// Finds the value in the rest of a line; `offset` is added to the result.
fn value_range(rest: &str, offset: usize) -> Range<usize> {
    let start = rest.len() - rest.trim_start().len();
    let value = &rest[start..];
    let end = match value.chars().next() {
        Some('#') if start > 0 => 0,
        Some(quote @ ('"' | '\'')) => quoted_len(value, quote).unwrap_or(value.len()),
        _ => value
            .match_indices('#')
            .find(|(ix, _)| value[..*ix].ends_with([' ', '\t']))
            .map_or(value.len(), |(ix, _)| ix),
    };
    let end = value[..end].trim_end().len();
    offset + start..offset + start + end
}

/// Length of a quoted value with both quotes.
fn quoted_len(value: &str, quote: char) -> Option<usize> {
    let mut chars = value.char_indices().skip(1).peekable();
    while let Some((ix, c)) = chars.next() {
        if c == '\\' && quote == '"' {
            chars.next();
        } else if c == quote {
            if quote == '\'' && chars.peek().is_some_and(|(_, next)| *next == '\'') {
                chars.next();
            } else {
                return Some(ix + 1);
            }
        }
    }
    None
}

fn decode(raw: &str) -> Option<String> {
    let inner = |quote: char| {
        let raw = raw.strip_prefix(quote)?;
        raw.strip_suffix(quote)
    };
    if let Some(inner) = inner('\'') {
        return Some(inner.replace("''", "'"));
    }
    if let Some(inner) = inner('"') {
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            let code = |chars: &mut std::str::Chars, len: usize| {
                let digits: String = chars.take(len).collect();
                u32::from_str_radix(&digits, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .unwrap_or('\u{fffd}')
            };
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('x') => out.push(code(&mut chars, 2)),
                Some('u') => out.push(code(&mut chars, 4)),
                Some(other) => out.push(other),
                None => {}
            }
        }
        return Some(out);
    }
    (!matches!(raw, "" | "~" | "null" | "Null" | "NULL")).then(|| raw.to_owned())
}

fn flow_items(all: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut rest = all[1..].trim_start();
    while !rest.is_empty() && !rest.starts_with(']') {
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''));
        let len = quote
            .and_then(|quote| quoted_len(rest, quote))
            .or_else(|| rest.find([',', ']']))
            .unwrap_or(rest.len());
        items.extend(decode(rest[..len].trim()));
        rest = rest[len..]
            .trim_start()
            .trim_start_matches(',')
            .trim_start();
    }
    items
}

/// Writes a value so that every YAML parser reads the same text back. Keeps
/// the quotes of the old value.
pub fn encode(value: &str, old: Option<&str>) -> String {
    let quoted = || {
        let mut out = String::from("\"");
        for c in value.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\t' => out.push_str("\\t"),
                c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out + "\""
    };
    match old.and_then(|old| old.chars().next()) {
        Some('\'') if !value.contains(char::is_control) => {
            return format!("'{}'", value.replace('\'', "''"));
        }
        Some('"') => return quoted(),
        _ => {}
    }
    let word = value.to_ascii_lowercase();
    let reserved = ["true", "false", "yes", "no", "on", "off", "null", "y", "n"];
    let is_plain = value.starts_with(char::is_alphabetic)
        && value.trim() == value
        && !value.contains(": ")
        && !value.contains(" #")
        && !value.ends_with(':')
        && !value.contains(char::is_control)
        && !reserved.contains(&word.as_str());
    // Dates and lengths, which TaskNotes writes without quotes too.
    let is_number = !value.is_empty()
        && value.starts_with(|c: char| c.is_ascii_digit())
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b':' | b'T' | b'+' | b'.' | b'Z'));
    if is_plain || is_number {
        value.to_owned()
    } else {
        quoted()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const TASK: &str = "---\n# moje\nstatus: open # stav\ntitle: \"A: \\\"b\\\"\"\n\
        scheduled: '2026-11-04'\ntags:\n  - task\n  # x\n  - 'škola'\nempty:\nneznámý: {a: 1}\n\
        folded: >-\n  a\n  b\n\nlast: http://x.cz/#a\n---\n\nstatus: tělo\n";

    #[test]
    fn values() {
        let f = Frontmatter::parse(TASK).unwrap();
        assert_eq!(f.scalar("status").unwrap(), "open");
        assert_eq!(f.scalar("title").unwrap(), "A: \"b\"");
        assert_eq!(f.scalar("scheduled").unwrap(), "2026-11-04");
        assert_eq!(f.scalar("last").unwrap(), "http://x.cz/#a");
        assert_eq!(f.scalar("empty"), None);
        assert_eq!(f.scalar("folded"), None);
        assert_eq!(f.list("tags"), ["task", "škola"]);
        let flow = "---\ntags: [task, \"a, b\",\n  c ]\nx: 1\n---\n";
        let f = Frontmatter::parse(flow).unwrap();
        assert_eq!(f.list("tags"), ["task", "a, b", "c"]);
        assert_eq!(f.scalar("x").unwrap(), "1");
        let flat = Frontmatter::parse("---\ntags:\n- task\nx: 2\n---\n").unwrap();
        assert_eq!(flat.list("tags"), ["task"]);
        assert!(Frontmatter::parse("text\n---\na: 1\n---\n").is_none());
        assert!(Frontmatter::parse("---\na: 1\n").is_none());
    }

    #[test]
    fn edits_touch_only_their_keys() {
        let f = Frontmatter::parse(TASK).unwrap();
        let new = f
            .edit(&[
                ("status", Some("done".into())),
                ("scheduled", None),
                ("empty", Some("1".into())),
                ("completedDate", Some("2026-11-05".into())),
            ])
            .unwrap();
        let expected = TASK
            .replace("status: open #", "status: done #")
            .replace("scheduled: '2026-11-04'\n", "")
            .replace("empty:\n", "empty: 1\n")
            .replace("#a\n---\n", "#a\ncompletedDate: 2026-11-05\n---\n");
        assert_eq!(new, expected);
        assert_eq!(f.edit(&[("status", Some("open".into()))]).unwrap(), TASK);
        assert_eq!(f.edit(&[("missing", None)]).unwrap(), TASK);
        for key in ["tags", "folded", "neznámý"] {
            let error = f.edit(&[(key, Some("x".into()))]).unwrap_err();
            assert_eq!(error, EditError::Unsupported(key.into()));
        }
    }

    #[test]
    fn line_endings_and_duplicates() {
        let text = "---\r\nstatus: open\r\n---\r\nx\r\n";
        let new = Frontmatter::parse(text)
            .unwrap()
            .edit(&[("status", Some("done".into())), ("a", Some("1".into()))])
            .unwrap();
        assert_eq!(new, "---\r\nstatus: done\r\na: 1\r\n---\r\nx\r\n");
        let twice = Frontmatter::parse("---\na: 1\na: 2\n---\n").unwrap();
        let error = twice.edit(&[("a", None)]).unwrap_err();
        assert_eq!(error, EditError::Duplicate("a".into()));
    }

    #[test]
    fn quotes_are_kept_and_added_when_needed() {
        assert_eq!(encode("2026-01-01", Some("'2025-01-01'")), "'2026-01-01'");
        assert_eq!(encode("2026-01-01T10:00", None), "2026-01-01T10:00");
        assert_eq!(encode("Úkol z fyziky", None), "Úkol z fyziky");
        assert_eq!(encode("a: b", None), "\"a: b\"");
        assert_eq!(encode("yes", None), "\"yes\"");
        assert_eq!(encode("#abcdef", None), "\"#abcdef\"");
    }

    proptest! {
        #[test]
        fn any_text_survives(value in "[^\r]{1,30}", old in prop::sample::select(vec!["", "'x'", "\"x\""])) {
            let raw = encode(&value, Some(old));
            let text = "---\nb: 1\n---\n";
            let new = Frontmatter::parse(text).unwrap().edit(&[("a", Some(raw))]).unwrap();
            prop_assert_eq!(Frontmatter::parse(&new).unwrap().scalar("a"), Some(value));
        }

        #[test]
        fn never_panics(text in "(---\n)?([-a: #'\"\\[\\]{}\n]{0,40})(---\n)?") {
            if let Some(f) = Frontmatter::parse(&text) {
                f.list("a");
                f.scalar("a");
                let _ = f.edit(&[("a", None), ("b", Some("1".into()))]);
            }
        }
    }
}
