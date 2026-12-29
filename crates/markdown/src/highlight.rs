//! Source highlighting: one state per line start, then spans within a line.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LineState {
    #[default]
    Normal,
    Frontmatter,
    /// Inside a code block opened by `len` characters `marker`.
    Fence {
        marker: u8,
        len: usize,
    },
    MathBlock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Token {
    #[default]
    Text,
    /// Syntax characters such as `**` or `#`.
    Marker,
    Code,
    Math,
    Link,
    Url,
    Tag,
    Quote,
    Frontmatter,
    Html,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub token: Token,
    /// 0 for normal text.
    pub heading: u8,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub style: Style,
}

/// State at the start of the line after `line`.
pub fn next_state(line: &str, state: LineState, first: bool) -> LineState {
    match state {
        LineState::Normal if first && line.trim_end() == "---" => LineState::Frontmatter,
        LineState::Normal => match fence(line) {
            Some((marker, len, _)) => LineState::Fence { marker, len },
            None if line.trim() == "$$" => LineState::MathBlock,
            None => {
                let text = line.trim();
                let opens = text.starts_with("$$") && !text[2..].contains("$$");
                if opens {
                    LineState::MathBlock
                } else {
                    LineState::Normal
                }
            }
        },
        LineState::Frontmatter if matches!(line.trim_end(), "---" | "...") => LineState::Normal,
        LineState::Fence { marker, len } if closes(line, marker, len) => LineState::Normal,
        LineState::MathBlock if line.contains("$$") => LineState::Normal,
        inside => inside,
    }
}

/// States at the start of every line.
pub fn line_states<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<LineState> {
    let mut state = LineState::Normal;
    lines
        .enumerate()
        .map(|(ix, line)| {
            let current = state;
            state = next_state(line, current, ix == 0);
            current
        })
        .collect()
}

/// Marker, length and content after an opening fence. Quotes may contain code.
fn fence(line: &str) -> Option<(u8, usize, &str)> {
    let text = line.trim_start_matches([' ', '>']);
    let marker = *text.as_bytes().first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let len = text.bytes().take_while(|b| *b == marker).count();
    let info = &text[len..];
    (len >= 3 && !(marker == b'`' && info.contains('`'))).then_some((marker, len, info))
}

fn closes(line: &str, marker: u8, len: usize) -> bool {
    fence(line).is_some_and(|(m, l, info)| m == marker && l >= len && info.trim().is_empty())
}

/// Heading level of a line in normal state, 0 otherwise.
pub fn heading_level(line: &str) -> u8 {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    let ends = matches!(line.as_bytes().get(level), None | Some(b' ' | b'\t'));
    if (1..=6).contains(&level) && ends {
        level as u8
    } else {
        0
    }
}

/// Splits a line into styled spans that cover it completely.
pub fn highlight(line: &str, state: LineState, first: bool) -> Vec<Span> {
    let whole = |token| {
        vec![Span {
            range: 0..line.len(),
            style: Style {
                token,
                ..Style::default()
            },
        }]
    };
    let next = next_state(line, state, first);
    let mut spans = match state {
        LineState::Frontmatter => whole(Token::Frontmatter),
        LineState::Fence { .. } if next == LineState::Normal => whole(Token::Marker),
        LineState::Fence { .. } => whole(Token::Code),
        LineState::MathBlock => whole(Token::Math),
        LineState::Normal => match next {
            LineState::Frontmatter => whole(Token::Frontmatter),
            LineState::Fence { .. } => whole(Token::Marker),
            LineState::MathBlock => whole(Token::Math),
            LineState::Normal => normal_line(line),
        },
    };
    spans.retain(|span| !span.range.is_empty());
    spans
}

struct Painter<'a> {
    line: &'a str,
    spans: Vec<Span>,
}

impl Painter<'_> {
    fn push(&mut self, range: Range<usize>, style: Style) {
        if range.is_empty() {
            return;
        }
        match self.spans.last_mut() {
            Some(last) if last.style == style => last.range.end = range.end,
            _ => self.spans.push(Span { range, style }),
        }
    }

    fn token(&mut self, range: Range<usize>, base: Style, token: Token) {
        self.push(range, Style { token, ..base });
    }

    fn inline(&mut self, range: Range<usize>, base: Style) {
        let mut at = range.start;
        let mut plain = range.start;
        while at < range.end {
            let rest = &self.line[at..range.end];
            let previous = self.line[..at].chars().next_back();
            let Some(len) = self.element(at, rest, previous, base, &mut plain) else {
                at += rest.chars().next().map_or(1, char::len_utf8);
                continue;
            };
            at += len;
            plain = at;
        }
        self.push(plain..range.end, base);
    }

    /// Paints one inline element at `at` and returns its length.
    fn element(
        &mut self,
        at: usize,
        rest: &str,
        previous: Option<char>,
        base: Style,
        plain: &mut usize,
    ) -> Option<usize> {
        let after_word = previous.is_some_and(char::is_alphanumeric);
        let bytes = rest.as_bytes();
        match bytes[0] {
            b'\\' if bytes.get(1).is_some_and(u8::is_ascii_punctuation) => {
                self.push(*plain..at, base);
                self.token(at..at + 1, base, Token::Marker);
                self.push(at + 1..at + 2, base);
                Some(2)
            }
            b'`' => {
                let run = rest.bytes().take_while(|b| *b == b'`').count();
                let len = run + closing_run(&rest[run..], b'`', run)? + run;
                self.push(*plain..at, base);
                self.token(at..at + run, base, Token::Marker);
                self.token(at + run..at + len - run, base, Token::Code);
                self.token(at + len - run..at + len, base, Token::Marker);
                Some(len)
            }
            b'$' => {
                let run = if rest.starts_with("$$") { 2 } else { 1 };
                let inner = &rest[run..];
                let len = inner.find(&"$$"[..run])?;
                let content = &inner[..len];
                let after = inner[len + run..].chars().next();
                let valid = !content.trim().is_empty()
                    && (run == 2
                        || (content.trim() == content
                            && !after.is_some_and(|c| c.is_ascii_digit())));
                if !valid {
                    return None;
                }
                let len = len + 2 * run;
                self.push(*plain..at, base);
                self.token(at..at + len, base, Token::Math);
                Some(len)
            }
            b'!' | b'[' => {
                let bang = usize::from(bytes[0] == b'!');
                if rest[bang..].starts_with("[[") {
                    let len = bang + 2 + rest[bang + 2..].find("]]")?;
                    self.push(*plain..at, base);
                    self.token(at..at + bang + 2, base, Token::Marker);
                    self.token(at + bang + 2..at + len, base, Token::Link);
                    self.token(at + len..at + len + 2, base, Token::Marker);
                    return Some(len + 2);
                }
                let text = rest[bang..].strip_prefix('[')?;
                let text_len = text.find("](")?;
                if text[..text_len].contains(['[', ']']) {
                    return None;
                }
                let url = bang + 1 + text_len + 2;
                let end = url + rest[url..].find(')')?;
                self.push(*plain..at, base);
                self.token(at..at + bang + 1, base, Token::Marker);
                self.token(at + bang + 1..at + url - 2, base, Token::Link);
                self.token(at + url - 2..at + url, base, Token::Marker);
                self.token(at + url..at + end, base, Token::Url);
                self.token(at + end..at + end + 1, base, Token::Marker);
                Some(end + 1)
            }
            b'*' | b'_' | b'~' | b'=' => {
                let marker = bytes[0];
                let run = rest.bytes().take_while(|b| *b == marker).count();
                let allowed = match marker {
                    b'~' | b'=' => run == 2,
                    // Underscores inside words are not emphasis.
                    b'_' => run <= 3 && !after_word,
                    _ => run <= 3,
                };
                let inner = &rest[run..];
                if !allowed || inner.starts_with(char::is_whitespace) {
                    return None;
                }
                let len = closing_run(inner, marker, run)?;
                let after = inner[len + run..].chars().next();
                if inner[..len].ends_with(char::is_whitespace)
                    || (marker == b'_' && after.is_some_and(char::is_alphanumeric))
                {
                    return None;
                }
                let mut style = base;
                match marker {
                    b'~' => style.strike = true,
                    b'=' => {}
                    _ => {
                        style.italic |= run % 2 == 1;
                        style.bold |= run >= 2;
                    }
                }
                self.push(*plain..at, base);
                self.token(at..at + run, base, Token::Marker);
                self.inline(at + run..at + run + len, style);
                self.token(at + run + len..at + 2 * run + len, base, Token::Marker);
                Some(2 * run + len)
            }
            b'#' if !after_word && previous != Some('#') => {
                let len = rest[1..]
                    .find(|c: char| !(c.is_alphanumeric() || "_-/".contains(c)))
                    .unwrap_or(rest.len() - 1);
                let tag = &rest[1..1 + len];
                if !tag.contains(|c: char| !c.is_numeric()) {
                    return None;
                }
                self.push(*plain..at, base);
                self.token(at..at + 1 + len, base, Token::Tag);
                Some(1 + len)
            }
            b'h' if !after_word
                && (rest.starts_with("https://") || rest.starts_with("http://")) =>
            {
                let len = rest
                    .find(|c: char| c.is_whitespace() || "<>\")".contains(c))
                    .unwrap_or(rest.len());
                self.push(*plain..at, base);
                self.token(at..at + len, base, Token::Url);
                Some(len)
            }
            b'<' => {
                let named = bytes
                    .get(1)
                    .is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'/' | b'!'));
                let len = rest.find('>').filter(|_| named)? + 1;
                self.push(*plain..at, base);
                self.token(at..at + len, base, Token::Html);
                Some(len)
            }
            _ => None,
        }
    }
}

/// Offset of the next run of exactly `len` characters `marker`.
fn closing_run(text: &str, marker: u8, len: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let run = bytes[at..].iter().take_while(|b| **b == marker).count();
        if run == len && at > 0 {
            return Some(at);
        }
        at += run.max(1);
    }
    None
}

fn normal_line(line: &str) -> Vec<Span> {
    let mut painter = Painter {
        line,
        spans: Vec::new(),
    };
    let mut base = Style::default();
    let mut at = 0;

    let quote = line
        .bytes()
        .take_while(|b| matches!(b, b' ' | b'>'))
        .count();
    if line[..quote].contains('>') {
        painter.token(0..quote, base, Token::Marker);
        base.token = Token::Quote;
        at = quote;
    }
    let body = &line[at..];
    let level = heading_level(body);
    if level > 0 {
        base.heading = level;
        let marker = (level as usize + 1).min(body.len());
        painter.token(at..at + marker, base, Token::Marker);
        at += marker;
    } else if is_rule(body) {
        painter.token(at..line.len(), base, Token::Marker);
        at = line.len();
    } else if let Some(len) = crate::list::marker_len(body) {
        painter.token(at..at + len, base, Token::Marker);
        at += len;
    }
    painter.inline(at..line.len(), base);
    painter.spans
}

fn is_rule(text: &str) -> bool {
    let text = text.trim();
    ["-", "*", "_"].iter().any(|marker| {
        let rest = text.replace(marker, "");
        rest.trim().is_empty() && text.matches(marker).count() >= 3
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn tokens(line: &str) -> Vec<(&str, Token)> {
        highlight(line, LineState::Normal, false)
            .into_iter()
            .map(|span| (&line[span.range], span.style.token))
            .collect()
    }

    #[test]
    fn inline_elements() {
        use Token::*;
        assert_eq!(
            tokens("a `x*y*` $x_1$ [[N|t]] #tag/ž"),
            [
                ("a ", Text),
                ("`", Marker),
                ("x*y*", Code),
                ("`", Marker),
                (" ", Text),
                ("$x_1$", Math),
                (" ", Text),
                ("[[", Marker),
                ("N|t", Link),
                ("]]", Marker),
                (" ", Text),
                ("#tag/ž", Tag),
            ]
        );
        assert_eq!(tokens("stojí 5$ a 6$"), [("stojí 5$ a 6$", Text)]);
        assert_eq!(
            tokens("snake_case_name #123"),
            [("snake_case_name #123", Text)]
        );
        assert_eq!(
            tokens("[t](http://x)"),
            [
                ("[", Marker),
                ("t", Link),
                ("](", Marker),
                ("http://x", Url),
                (")", Marker)
            ]
        );
    }

    #[test]
    fn nested_emphasis() {
        let line = "**a *b* c**";
        let spans = highlight(line, LineState::Normal, false);
        let both = spans
            .iter()
            .find(|s| &line[s.range.clone()] == "b")
            .unwrap();
        assert!(both.style.bold && both.style.italic);
        let last = spans
            .iter()
            .find(|s| &line[s.range.clone()] == " c")
            .unwrap();
        assert!(last.style.bold && !last.style.italic);
    }

    #[test]
    fn blocks() {
        let text = "---\nstatus: open\n---\n# N\n```rust\n# no\n```\n$$\nx\n$$\n$$ y $$\nend";
        let fence = LineState::Fence {
            marker: b'`',
            len: 3,
        };
        use LineState::*;
        assert_eq!(
            line_states(text.lines()),
            [
                Normal,
                Frontmatter,
                Frontmatter,
                Normal,
                Normal,
                fence,
                fence,
                Normal,
                MathBlock,
                MathBlock,
                Normal,
                Normal
            ]
        );
        assert_eq!(heading_level("## a"), 2);
        assert_eq!(heading_level("#a"), 0);
        assert_eq!(heading_level("####### a"), 0);
    }

    proptest! {
        #[test]
        fn spans_tile_the_line(line in r"[ #>*_~=`$\[\]()!<a1č😀\\-]{0,40}|\PC{0,30}") {
            for state in [LineState::Normal, LineState::MathBlock, LineState::Frontmatter] {
                let mut end = 0;
                for span in highlight(&line, state, false) {
                    prop_assert_eq!(span.range.start, end);
                    prop_assert!(span.range.end > end);
                    end = span.range.end;
                    prop_assert!(line.is_char_boundary(end));
                }
                prop_assert_eq!(end, line.len());
            }
        }
    }
}
