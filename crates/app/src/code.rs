//! Colors for code blocks. Slow, so it runs in the background.

use std::ops::Range;
use std::sync::LazyLock;

use syntect::parsing::{ParseState, ScopeStack, SyntaxSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CodeColor {
    Comment,
    String,
    Number,
    Keyword,
    Function,
    Type,
    Variable,
}

pub type LineColors = Vec<(Range<usize>, CodeColor)>;

/// Longer blocks stay in one color.
const MAX_LEN: usize = 200_000;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// The most specific rule wins, so the order matters.
const RULES: &[(&str, CodeColor)] = &[
    ("comment", CodeColor::Comment),
    ("string", CodeColor::String),
    ("constant", CodeColor::Number),
    ("entity.name.function", CodeColor::Function),
    ("support.function", CodeColor::Function),
    ("variable.function", CodeColor::Function),
    ("entity.name", CodeColor::Type),
    ("support.type", CodeColor::Type),
    ("support.class", CodeColor::Type),
    ("storage.type", CodeColor::Type),
    ("storage", CodeColor::Keyword),
    ("keyword.operator", CodeColor::Variable),
    ("keyword", CodeColor::Keyword),
    ("variable.parameter", CodeColor::Variable),
];

fn color_of(stack: &ScopeStack) -> Option<CodeColor> {
    stack.as_slice().iter().rev().find_map(|scope| {
        let name = scope.build_string();
        RULES
            .iter()
            .find(|(prefix, _)| {
                name.strip_prefix(prefix)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            })
            .map(|(_, color)| *color)
    })
}

/// One entry for every line of `text`. Unknown languages have no colors.
pub fn highlight(language: &str, text: &str) -> Vec<LineColors> {
    let syntax = match language {
        "" => None,
        _ => SYNTAXES.find_syntax_by_token(language),
    };
    let lines = text.split('\n');
    let Some(syntax) = syntax.filter(|_| text.len() <= MAX_LEN) else {
        return lines.map(|_| Vec::new()).collect();
    };
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut failed = false;
    lines
        .map(|line| {
            let mut colors = LineColors::new();
            if failed {
                return colors;
            }
            let Ok(ops) = state.parse_line(&format!("{line}\n"), &SYNTAXES) else {
                failed = true;
                return colors;
            };
            let mut push = |range: Range<usize>, stack: &ScopeStack| {
                let range = range.start..range.end.min(line.len());
                if let Some(color) = color_of(stack)
                    && !range.is_empty()
                {
                    match colors.last_mut() {
                        Some((last, same)) if *same == color && last.end == range.start => {
                            last.end = range.end;
                        }
                        _ => colors.push((range, color)),
                    }
                }
            };
            let mut at = 0;
            for (offset, op) in ops {
                if offset > at {
                    push(at..offset, &stack);
                    at = offset;
                }
                failed |= stack.apply(&op).is_err();
            }
            push(at..line.len().max(at), &stack);
            colors
        })
        .collect()
}

/// Colors of a line while its new version is being processed.
pub fn adapt(old: &str, colors: &LineColors, new: &str) -> LineColors {
    if old == new {
        return colors.clone();
    }
    let same = |a: char, b: char| (a == b).then_some(a.len_utf8());
    let prefix: usize = (old.chars().zip(new.chars()))
        .map_while(|(a, b)| same(a, b))
        .sum();
    let suffix: usize = (old[prefix..].chars().rev())
        .zip(new[prefix..].chars().rev())
        .map_while(|(a, b)| same(a, b))
        .sum();
    let (old_end, new_end) = (old.len() - suffix, new.len() - suffix);
    let shift = |offset: usize| {
        if offset <= prefix {
            offset
        } else if offset >= old_end {
            offset - old_end + new_end
        } else {
            prefix
        }
    };
    colors
        .iter()
        .map(|(range, color)| (shift(range.start)..shift(range.end), *color))
        .filter(|(range, _)| !range.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_languages() {
        let line = "let x = \"č\"; // ok";
        let colors = &highlight("rust", line)[0];
        let find = |wanted| {
            let found = colors.iter().find(|(_, color)| *color == wanted);
            found.map(|(range, _)| &line[range.clone()])
        };
        assert_eq!(find(CodeColor::String), Some("\"č\""));
        assert_eq!(find(CodeColor::Comment), Some("// ok"));
        for language in [
            "python", "c", "cpp", "java", "js", "ts", "toml", "nix", "bash", "sql",
        ] {
            assert!(
                SYNTAXES.find_syntax_by_token(language).is_some(),
                "{language}"
            );
        }
        assert_eq!(highlight("dataview", "a\nb"), [vec![], vec![]]);
    }

    #[test]
    fn state_continues_between_lines() {
        let colors = highlight("c", "/* a\nb */ int x;");
        assert_eq!(colors[1][0], (0..4, CodeColor::Comment));
    }

    #[test]
    fn old_colors_follow_the_edit() {
        let old = vec![(0..3, CodeColor::Keyword), (6..9, CodeColor::String)];
        assert_eq!(
            adapt("let = abc", &old, "let čx = abc"),
            [(0..3, CodeColor::Keyword), (10..13, CodeColor::String)]
        );
        assert_eq!(adapt("let", &old[..1].to_vec(), ""), []);
    }
}
