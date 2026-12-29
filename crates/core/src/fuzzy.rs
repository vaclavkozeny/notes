//! Fuzzy matching for quick open.

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

/// Indices into `items`, best match first. An empty query keeps the order.
pub fn rank<S: AsRef<str>>(query: &str, items: &[S], limit: usize) -> Vec<usize> {
    if query.trim().is_empty() {
        return (0..items.len().min(limit)).collect();
    }
    let pattern = Pattern::new(
        query,
        CaseMatching::Ignore,
        Normalization::Smart,
        AtomKind::Fuzzy,
    );
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let mut buffer = Vec::new();
    let mut scored: Vec<(u32, usize, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(ix, item)| {
            let item = item.as_ref();
            let score = pattern.score(Utf32Str::new(item, &mut buffer), &mut matcher)?;
            Some((score, item.len(), ix))
        })
        .collect();
    scored.sort_by_key(|(score, len, ix)| (std::cmp::Reverse(*score), *len, *ix));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, ix)| ix)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_diacritics_and_prefers_better_matches() {
        let items = ["Home/Úkoly na leden.md", "TUL/Matika.md", "Úkol.md"];
        assert_eq!(rank("ukol", &items, 10), [2, 0]);
        assert_eq!(rank("tul mat", &items, 10), [1]);
        assert_eq!(rank("", &items, 2), [0, 1]);
    }
}
