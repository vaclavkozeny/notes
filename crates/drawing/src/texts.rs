//! `## Text Elements`: texts of the drawing repeated in the markdown, each with
//! the id of its element. The plugin reads them back, so they must match.

use std::collections::HashMap;
use std::ops::Range;

const HEADING: &str = "## Text Elements";

/// Texts of the elements before and after a change, by id, in order.
pub fn update(
    markdown: &str,
    old: &HashMap<String, String>,
    new: &[(String, String)],
    eol: &str,
) -> String {
    let is_same = old.len() == new.len() && new.iter().all(|(id, text)| old.get(id) == Some(text));
    if is_same {
        return markdown.to_owned();
    }
    let mut out = markdown.to_owned();
    let Some(section) = section(markdown) else {
        // Before the closing comment, or right at the end.
        let trimmed = markdown.trim_end();
        let at = trimmed.strip_suffix("%%").map_or(markdown.len(), str::len);
        let mut added = format!("{HEADING}{eol}");
        new.iter()
            .for_each(|(id, text)| added.push_str(&entry(id, text, eol)));
        out.insert_str(at, &added);
        return out;
    };
    let entries = entries(markdown, section.clone(), old);
    let end = entries.last().map_or(section.start, |(_, range)| range.end);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (id, range) in &entries {
        match new.iter().find(|(new_id, _)| new_id == id) {
            None => edits.push((range.clone(), String::new())),
            Some((_, text)) if old.get(id) != Some(text) => {
                edits.push((range.clone(), entry(id, text, eol)));
            }
            Some(_) => {}
        }
    }
    let added: String = new
        .iter()
        .filter(|(id, _)| !entries.iter().any(|(known, _)| known == id))
        .map(|(id, text)| entry(id, text, eol))
        .collect();
    edits.push((end..end, added));
    for (range, text) in edits.into_iter().rev() {
        out.replace_range(range, &text);
    }
    out
}

fn entry(id: &str, text: &str, eol: &str) -> String {
    format!("{} ^{id}{eol}{eol}", text.replace('\n', eol))
}

/// Everything behind the heading. Known ids tell texts from other parts.
fn section(markdown: &str) -> Option<Range<usize>> {
    let mut at = 0;
    for line in markdown.split_inclusive('\n') {
        at += line.len();
        if line.trim_end() == HEADING {
            return Some(at..markdown.len());
        }
    }
    None
}

/// Ids and whole places of texts, with the blank line behind them.
fn entries(
    markdown: &str,
    section: Range<usize>,
    known: &HashMap<String, String>,
) -> Vec<(String, Range<usize>)> {
    let mut found: Vec<(String, Range<usize>)> = Vec::new();
    let mut at = section.start;
    let mut start = None;
    for line in markdown[section].split_inclusive('\n') {
        let content = line.trim_end();
        let range = at..at + line.len();
        at = range.end;
        if content.is_empty() && start.is_none() {
            if let Some((_, last)) = found.last_mut() {
                last.end = range.end;
            }
            continue;
        }
        let from = *start.get_or_insert(range.start);
        let id = content.rsplit_once('^').map(|(_, id)| id);
        if let Some(id) = id.filter(|id| known.contains_key(*id)) {
            found.push((id.to_owned(), from..range.end));
            start = None;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_texts_move() {
        let markdown = "# Excalidraw Data\n\n## Text Elements\nPrvní ^aaaaaaaa\n\nDva\n\nřádky ^bbbbbbbb\n\nTřetí ^cccccccc\n\n%%\n";
        let pair = |id: &str, text: &str| (id.to_owned(), text.to_owned());
        let texts = [
            pair("aaaaaaaa", "První"),
            pair("bbbbbbbb", "Dva\n\nřádky"),
            pair("cccccccc", "Třetí"),
        ];
        let old: HashMap<_, _> = texts.iter().cloned().collect();
        assert_eq!(update(markdown, &old, &texts, "\n"), markdown);
        let new = [
            pair("aaaaaaaa", "Jiný"),
            pair("cccccccc", "Třetí"),
            pair("dddddddd", "Nový"),
        ];
        let expected = "# Excalidraw Data\n\n## Text Elements\nJiný ^aaaaaaaa\n\nTřetí ^cccccccc\n\nNový ^dddddddd\n\n%%\n";
        assert_eq!(update(markdown, &old, &new, "\n"), expected);
        let bare = "# Excalidraw Data\n%%\n";
        let none = HashMap::new();
        assert_eq!(
            update(bare, &none, &new[2..], "\n"),
            "# Excalidraw Data\n## Text Elements\nNový ^dddddddd\n\n%%\n"
        );
    }
}
