//! Projection of one source line: what is drawn, hidden or replaced. The text
//! never changes and every piece points back to its source.

use std::ops::Range;

use crate::blocks::Role;
use crate::list;
use crate::table;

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
    Table,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub token: Token,
    /// 0 for normal text.
    pub heading: u8,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub mark: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// Takes no space.
    Hidden,
    Bullet,
    Checkbox(bool),
    Rule,
    Math {
        latex: Range<usize>,
        display: bool,
    },
    Image {
        target: Range<usize>,
        /// Display width in logical pixels.
        width: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub range: Range<usize>,
    pub style: Style,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Wikilink with an optional `#heading`.
    Note(Range<usize>),
    /// Destination of `[text](destination)` or a plain address.
    Url(Range<usize>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Projection {
    pub pieces: Vec<Piece>,
    /// Places that can be followed, with the part that was hidden included.
    pub links: Vec<(Range<usize>, Target)>,
    /// Where the text of a list item starts; wrapped rows align to it.
    pub hang: Option<usize>,
}

/// How a line should be shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct View {
    /// Off shows the highlighted source.
    pub live: bool,
    /// Selection within the line if it reaches it.
    pub selection: Option<Range<usize>>,
    /// The selection is somewhere in the block around the line.
    pub block_revealed: bool,
    /// Inside a callout; its text is not dimmed like in a quote.
    pub callout: bool,
    /// Bytes of `[!tip] ` on the first line of a callout.
    pub header: usize,
}

impl View {
    /// Touching from either side reveals an element, so the cursor can never
    /// be inside something hidden.
    fn reveals(&self, range: &Range<usize>) -> bool {
        !self.live
            || self
                .selection
                .as_ref()
                .is_some_and(|s| s.start <= range.end && range.start <= s.end)
    }

    /// For markers at the start of a line: the cursor right after them is in
    /// the text and leaves them alone.
    fn reveals_marker(&self, range: &Range<usize>) -> bool {
        !self.live
            || self
                .selection
                .as_ref()
                .is_some_and(|s| s.start < range.end && range.start <= s.end)
    }
}

/// Heading level, 0 for other lines.
pub fn heading_level(content: &str) -> u8 {
    let level = content.bytes().take_while(|b| *b == b'#').count();
    let ends = matches!(content.as_bytes().get(level), None | Some(b' ' | b'\t'));
    if (1..=6).contains(&level) && ends {
        level as u8
    } else {
        0
    }
}

pub fn project(line: &str, role: Role, prefix: usize, view: &View) -> Projection {
    let mut painter = Painter {
        line,
        view,
        out: Projection::default(),
    };
    let marker = Style {
        token: Token::Marker,
        ..Style::default()
    };
    let show_block = !view.live || view.block_revealed;
    painter.syntax(0..prefix, marker, show_block);
    let all = prefix..line.len();
    let mut whole = |token| {
        painter.push(
            all.clone(),
            Style {
                token,
                ..Style::default()
            },
            Kind::Text,
        )
    };
    match role {
        Role::Frontmatter => whole(Token::Frontmatter),
        Role::FenceOpen | Role::FenceClose => painter.syntax(all, marker, show_block),
        Role::Code => whole(Token::Code),
        Role::Math => whole(Token::Math),
        Role::Text => painter.text_line(prefix),
    }
    painter.out
}

/// Cells of a table row: the shown part of the source and how it looks.
pub fn project_cells(
    line: &str,
    prefix: usize,
    view: &View,
    is_header: bool,
) -> Vec<(Range<usize>, Projection)> {
    let cells = table::cells(line, prefix).into_iter();
    cells
        .map(|cell| {
            let mut range = cell.content;
            // Spaces that have just been typed at the end.
            if let Some(selected) = view.selection.clone().filter(Range::is_empty) {
                let is_typed = selected.end > range.end
                    && line[range.end..selected.end].trim().is_empty()
                    && !line[..range.end].ends_with(char::is_whitespace);
                if is_typed {
                    range.end = selected.end;
                }
            }
            let mut painter = Painter {
                line,
                view,
                out: Projection::default(),
            };
            let base = Style {
                bold: is_header,
                ..Style::default()
            };
            painter.inline(range.clone(), base);
            (range, painter.out)
        })
        .collect()
}

struct Painter<'a> {
    line: &'a str,
    view: &'a View,
    out: Projection,
}

impl Painter<'_> {
    fn push(&mut self, range: Range<usize>, style: Style, kind: Kind) {
        if range.is_empty() {
            return;
        }
        match self.out.pieces.last_mut() {
            Some(last)
                if last.style == style
                    && last.kind == kind
                    && matches!(kind, Kind::Text | Kind::Hidden) =>
            {
                last.range.end = range.end;
            }
            _ => self.out.pieces.push(Piece { range, style, kind }),
        }
    }

    fn token(&mut self, range: Range<usize>, base: Style, token: Token) {
        self.push(range, Style { token, ..base }, Kind::Text);
    }

    fn syntax(&mut self, range: Range<usize>, base: Style, revealed: bool) {
        let style = Style {
            token: Token::Marker,
            ..base
        };
        let kind = if revealed { Kind::Text } else { Kind::Hidden };
        self.push(range, style, kind);
    }

    fn text_line(&mut self, start: usize) {
        let mut at = start;
        let mut base = Style::default();
        let show_block = !self.view.live || self.view.block_revealed;
        if start > 0 && !self.view.callout {
            base.token = Token::Quote;
        }
        if self.view.header > 0 {
            base.token = Token::Text;
            base.bold = true;
            self.syntax(at..at + self.view.header, base, show_block);
            at += self.view.header;
        }
        let end = self.line.len();
        let body = &self.line[at..];
        let level = heading_level(body);
        if body.starts_with('|') {
            // Columns would fall apart with hidden characters.
            let table = Style {
                token: Token::Table,
                ..base
            };
            self.push(at..end, table, Kind::Text);
            return;
        }
        if level > 0 {
            base.heading = level;
            base.token = Token::Text;
            let marker = at..at + (level as usize + 1).min(body.len());
            let revealed = !self.view.live || self.view.selection.is_some();
            at = marker.end;
            // An empty heading would otherwise have nothing to show.
            self.syntax(marker, base, revealed || at == end);
        } else if is_rule(body) {
            let revealed = self.view.reveals(&(at..end));
            let kind = if revealed { Kind::Text } else { Kind::Rule };
            let style = Style {
                token: Token::Marker,
                ..base
            };
            self.push(at..end, style, kind);
            return;
        } else if let Some(len) = list::marker_len(body) {
            at = self.list_marker(at, len, &mut base);
        }
        self.inline(at..end, base);
    }

    fn list_marker(&mut self, at: usize, len: usize, base: &mut Style) -> usize {
        let body = &self.line[at..];
        let indent = len - body[..len].trim_start_matches([' ', '\t']).len();
        let style = Style {
            token: Token::Marker,
            ..*base
        };
        let range = at + indent..at + len;
        let marker = &self.line[range.clone()];
        let done = marker.contains("[x]") || marker.contains("[X]");
        let kind = if marker.contains('[') {
            Kind::Checkbox(done)
        } else if marker.starts_with(|c: char| c.is_ascii_digit()) {
            Kind::Text
        } else {
            Kind::Bullet
        };
        self.push(at..range.start, style, Kind::Text);
        let kind = if self.view.reveals_marker(&range) {
            Kind::Text
        } else {
            kind
        };
        self.push(range.clone(), style, kind);
        if done {
            base.strike = true;
        }
        self.out.hang = Some(range.end);
        range.end
    }

    fn inline(&mut self, range: Range<usize>, base: Style) {
        let mut at = range.start;
        let mut plain = range.start;
        while at < range.end {
            let rest = &self.line[at..range.end];
            match self.element(at, rest, base, plain) {
                Some(len) => {
                    at += len;
                    plain = at;
                }
                None => at += rest.chars().next().map_or(1, char::len_utf8),
            }
        }
        self.push(plain..range.end, base, Kind::Text);
    }

    /// Paints one inline element at `at`, with the plain text before it, and
    /// returns its length.
    fn element(&mut self, at: usize, rest: &str, base: Style, plain: usize) -> Option<usize> {
        let previous = self.line[..at].chars().next_back();
        let after_word = previous.is_some_and(char::is_alphanumeric);
        let bytes = rest.as_bytes();
        match bytes[0] {
            b'\\' if bytes.get(1).is_some_and(u8::is_ascii_punctuation) => {
                self.push(plain..at, base, Kind::Text);
                let revealed = self.view.reveals(&(at..at + 2));
                self.syntax(at..at + 1, base, revealed);
                self.push(at + 1..at + 2, base, Kind::Text);
                Some(2)
            }
            b'`' => {
                let run = rest.bytes().take_while(|b| *b == b'`').count();
                let len = run + closing_run(&rest[run..], b'`', run)? + run;
                self.push(plain..at, base, Kind::Text);
                let revealed = self.view.reveals(&(at..at + len));
                self.syntax(at..at + run, base, revealed);
                self.token(at + run..at + len - run, base, Token::Code);
                self.syntax(at + len - run..at + len, base, revealed);
                Some(len)
            }
            b'$' => {
                let len = math_len(rest)?;
                let run = if rest.starts_with("$$") { 2 } else { 1 };
                self.push(plain..at, base, Kind::Text);
                let whole = at..at + len;
                let style = Style {
                    token: Token::Math,
                    ..base
                };
                let kind = if self.view.reveals(&whole) {
                    Kind::Text
                } else {
                    Kind::Math {
                        latex: at + run..at + len - run,
                        display: run == 2,
                    }
                };
                self.push(whole, style, kind);
                Some(len)
            }
            b'!' | b'[' => {
                let bang = usize::from(bytes[0] == b'!');
                if rest[bang..].starts_with("[[") {
                    self.wikilink(at, rest, bang, base, plain)
                } else {
                    self.link(at, rest, bang, base, plain)
                }
            }
            b'*' | b'_' | b'~' | b'=' => self.emphasis(at, rest, base, plain, after_word),
            b'#' if !after_word && previous != Some('#') => {
                let len = rest[1..]
                    .find(|c: char| !(c.is_alphanumeric() || "_-/".contains(c)))
                    .unwrap_or(rest.len() - 1);
                if !rest[1..1 + len].contains(|c: char| !c.is_numeric()) {
                    return None;
                }
                self.push(plain..at, base, Kind::Text);
                self.token(at..at + 1 + len, base, Token::Tag);
                Some(1 + len)
            }
            b'h' if !after_word
                && (rest.starts_with("https://") || rest.starts_with("http://")) =>
            {
                let len = rest
                    .find(|c: char| c.is_whitespace() || "<>\")".contains(c))
                    .unwrap_or(rest.len());
                let len = rest[..len].trim_end_matches(['.', ',', ';', ':']).len();
                self.push(plain..at, base, Kind::Text);
                self.token(at..at + len, base, Token::Url);
                let range = at..at + len;
                self.out.links.push((range.clone(), Target::Url(range)));
                Some(len)
            }
            b'<' => {
                let named = bytes
                    .get(1)
                    .is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'/' | b'!'));
                let len = rest.find('>').filter(|_| named)? + 1;
                self.push(plain..at, base, Kind::Text);
                self.token(at..at + len, base, Token::Html);
                Some(len)
            }
            _ => None,
        }
    }

    fn wikilink(
        &mut self,
        at: usize,
        rest: &str,
        bang: usize,
        base: Style,
        plain: usize,
    ) -> Option<usize> {
        let open = bang + 2;
        let content_len = rest[open..].find("]]")?;
        let content = &rest[open..open + content_len];
        if content.is_empty() {
            return None;
        }
        let whole = at..at + open + content_len + 2;
        let inner = at + open..whole.end - 2;
        let target_len = content.find('|').unwrap_or(content.len());
        // In tables the pipe has a backslash before it.
        let name = content[..target_len].trim_end_matches('\\');
        let target = inner.start..inner.start + name.len();
        self.push(plain..at, base, Kind::Text);
        let revealed = self.view.reveals(&whole);
        let name = &self.line[target.clone()];
        if bang == 1 && (is_image(name) || is_drawing(name)) && !revealed {
            if is_drawing(name) {
                // A click opens the drawing.
                let link = (whole.clone(), Target::Note(target.clone()));
                self.out.links.push(link);
            }
            let size = content.get(target_len + 1..).unwrap_or_default();
            let width = size.rsplit('|').next().and_then(image_width);
            let style = Style {
                token: Token::Link,
                ..base
            };
            self.push(whole.clone(), style, Kind::Image { target, width });
            return Some(whole.len());
        }
        // Only the text after `|` is shown.
        let shown = if target_len + 1 < content.len() && !revealed {
            inner.start + target_len + 1
        } else {
            inner.start
        };
        self.syntax(at..shown, base, revealed);
        self.token(shown..inner.end, base, Token::Link);
        self.syntax(inner.end..whole.end, base, revealed);
        self.out.links.push((whole.clone(), Target::Note(target)));
        Some(whole.len())
    }

    fn link(
        &mut self,
        at: usize,
        rest: &str,
        bang: usize,
        base: Style,
        plain: usize,
    ) -> Option<usize> {
        let text = rest[bang..].strip_prefix('[')?;
        let text_len = text.find("](")?;
        if text[..text_len].contains(['[', ']']) {
            return None;
        }
        let url = bang + 1 + text_len + 2;
        let end = url + url_len(&rest[url..])?;
        let whole = at..at + end + 1;
        let destination = at + url..at + end;
        self.push(plain..at, base, Kind::Text);
        let revealed = self.view.reveals(&whole);
        let address = &self.line[destination.clone()];
        if bang == 1 && is_image(address) && !address.contains("://") && !revealed {
            let width = text[..text_len].rsplit('|').next().and_then(image_width);
            let style = Style {
                token: Token::Link,
                ..base
            };
            let kind = Kind::Image {
                target: destination,
                width,
            };
            self.push(whole.clone(), style, kind);
            return Some(whole.len());
        }
        let label = at + bang + 1..at + url - 2;
        // A link without a text would disappear.
        let revealed = revealed || label.is_empty();
        self.syntax(at..label.start, base, revealed);
        let style = Style {
            token: Token::Link,
            ..base
        };
        self.inline(label.clone(), style);
        if revealed {
            self.syntax(label.end..destination.start, base, true);
            self.token(destination.clone(), base, Token::Url);
            self.syntax(destination.end..whole.end, base, true);
        } else {
            self.syntax(label.end..whole.end, base, false);
        }
        let target = Target::Url(destination);
        self.out.links.push((whole.clone(), target));
        Some(whole.len())
    }

    fn emphasis(
        &mut self,
        at: usize,
        rest: &str,
        base: Style,
        plain: usize,
        after_word: bool,
    ) -> Option<usize> {
        let marker = rest.as_bytes()[0];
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
            b'=' => style.mark = true,
            _ => {
                style.italic |= run % 2 == 1;
                style.bold |= run >= 2;
            }
        }
        let whole = at..at + 2 * run + len;
        self.push(plain..at, base, Kind::Text);
        let revealed = self.view.reveals(&whole);
        self.syntax(at..at + run, base, revealed);
        self.inline(at + run..at + run + len, style);
        self.syntax(at + run + len..whole.end, base, revealed);
        Some(whole.len())
    }
}

/// Length of `$…$` or `$$…$$` at the start of `rest`.
pub fn math_len(rest: &str) -> Option<usize> {
    let run = if rest.starts_with("$$") { 2 } else { 1 };
    let inner = &rest[run..];
    let len = closing_dollar(inner, run)?;
    let content = &inner[..len];
    let after = inner[len + run..].chars().next();
    let valid = !content.trim().is_empty()
        && (run == 2 || (content.trim() == content && !after.is_some_and(|c| c.is_ascii_digit())));
    valid.then_some(len + 2 * run)
}

/// Skips `\$` inside a formula.
pub(crate) fn closing_dollar(text: &str, run: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'$' if run == 1 || bytes.get(at + 1) == Some(&b'$') => return Some(at),
            _ => at += 1,
        }
    }
    None
}

/// Length of a link destination, which may contain balanced parentheses.
fn url_len(text: &str) -> Option<usize> {
    let mut depth = 0;
    for (ix, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(ix),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// `400` or `400x300`.
fn image_width(text: &str) -> Option<u32> {
    let width = text.trim().split('x').next()?;
    width.parse().ok().filter(|width| *width > 0)
}

/// `drawing.excalidraw`, also with `.md` and a heading.
pub fn is_drawing(target: &str) -> bool {
    let target = target.split('#').next().unwrap_or_default().trim_end();
    let target = target.strip_suffix(".md").unwrap_or(target);
    target.to_ascii_lowercase().ends_with(".excalidraw")
}

pub fn is_image(target: &str) -> bool {
    let target = target.split(['#', '?']).next().unwrap_or_default();
    let extension = target
        .rsplit_once('.')
        .map_or("", |(_, extension)| extension);
    ["png", "jpg", "jpeg", "webp", "gif", "svg"]
        .iter()
        .any(|known| extension.trim_end().eq_ignore_ascii_case(known))
}

/// Offset of the next run of exactly `len` characters `marker`.
pub(crate) fn closing_run(text: &str, marker: u8, len: usize) -> Option<usize> {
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

    fn live(selection: Option<Range<usize>>) -> View {
        View {
            live: true,
            selection,
            ..View::default()
        }
    }

    /// Text as it appears, replaced pieces in angle brackets.
    fn shown(line: &str, cursor: Option<usize>) -> String {
        let prefix = crate::blocks::quote_prefix(line, usize::MAX).1;
        let view = live(cursor.map(|c| c..c));
        project(line, Role::Text, prefix, &view)
            .pieces
            .iter()
            .map(|piece| match &piece.kind {
                Kind::Text => line[piece.range.clone()].to_owned(),
                Kind::Hidden => String::new(),
                Kind::Bullet => "• ".into(),
                Kind::Checkbox(done) => if *done { "☑ " } else { "☐ " }.into(),
                Kind::Rule => "―".into(),
                Kind::Math { latex, .. } => format!("<{}>", &line[latex.clone()]),
                Kind::Image { target, width } => {
                    format!("<{} {width:?}>", &line[target.clone()])
                }
            })
            .collect()
    }

    fn tokens(line: &str) -> Vec<(&str, Token)> {
        project(line, Role::Text, 0, &View::default())
            .pieces
            .into_iter()
            .map(|piece| (&line[piece.range], piece.style.token))
            .collect()
    }

    #[test]
    fn markers_show_only_at_the_cursor() {
        let line = "a **tučné *a* k** b $x^2$ c";
        assert_eq!(shown(line, None), "a tučné a k b <x^2> c");
        assert_eq!(shown(line, Some(0)), "a tučné a k b <x^2> c");
        assert_eq!(shown(line, Some(2)), "a **tučné a k** b <x^2> c");
        let inner = line.find("a* k").unwrap();
        assert_eq!(shown(line, Some(inner)), "a **tučné *a* k** b <x^2> c");
        let math = line.find("^2").unwrap();
        assert_eq!(shown(line, Some(math)), "a tučné a k b $x^2$ c");
    }

    #[test]
    fn links_and_images() {
        assert_eq!(shown("[[N#H|text]] [[N]]", None), "text N");
        assert_eq!(shown("[a *b*](u(1).md) x", None), "a b x");
        assert_eq!(shown("![[o b.png|400]]", None), "<o b.png Some(400)>");
        assert_eq!(shown("![x|50x20](a/b.JPG)", None), "<a/b.JPG Some(50)>");
        assert_eq!(
            shown("![[Kresba.excalidraw]]", None),
            "<Kresba.excalidraw None>"
        );
        assert_eq!(shown("![[a.png]]", Some(0)), "![[a.png]]");
        let line = "viz [t](http://x.cz/a), https://y.cz.";
        let links = project(line, Role::Text, 0, &live(None)).links;
        let targets: Vec<_> = links
            .iter()
            .map(|(_, target)| match target {
                Target::Url(range) | Target::Note(range) => &line[range.clone()],
            })
            .collect();
        assert_eq!(targets, ["http://x.cz/a", "https://y.cz"]);
    }

    #[test]
    fn line_markers() {
        assert_eq!(shown("## Nadpis", None), "Nadpis");
        assert_eq!(shown("## Nadpis", Some(9)), "## Nadpis");
        assert_eq!(shown("- [x] a", None), "☑ a");
        // At the start of the text the checkbox stays a checkbox.
        assert_eq!(shown("- [ ] a", Some(6)), "☐ a");
        assert_eq!(shown("- [ ] a", Some(5)), "- [ ] a");
        assert_eq!(shown("\t* a", None), "\t• a");
        assert_eq!(shown("1. a", None), "1. a");
        assert_eq!(shown("---", None), "―");
        assert_eq!(shown("---", Some(3)), "---");
        assert_eq!(shown("> > a", None), "a");
        assert_eq!(shown("|a|**b**|", None), "|a|**b**|");
        assert_eq!(shown(r"\*a\*", None), "*a*");
    }

    #[test]
    fn plain_text_stays() {
        for line in [
            "**a",
            "stojí 5$ a 6$",
            "$$",
            "a **** b",
            "snake_case_name #123",
            "$ x$",
            "a * b * c",
            "[ ]",
            "[[]]",
        ] {
            assert_eq!(shown(line, None), line);
        }
        assert_eq!(shown(r"$a \$ b$", None), r"<a \$ b>");
    }

    #[test]
    fn source_highlighting() {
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
        assert_eq!(heading_level("## a"), 2);
        assert_eq!(heading_level("#a"), 0);
        assert_eq!(heading_level("####### a"), 0);
    }

    proptest! {
        #[test]
        fn pieces_tile_and_never_hide_the_cursor(
            line in r"[ #>*_~=`$|\[\]()!<a1č😀\\-]{0,40}|\PC{0,30}|(- \[x\] |> |## )?(\*\*a\*\*|\$x\$|\[\[a\|b\]\]|!\[\[a.png\]\]| ){0,6}",
            at in 0usize..60,
            is_live: bool,
        ) {
            let cursor = (0..=line.len()).filter(|i| line.is_char_boundary(*i)).nth(at);
            let view = View { live: is_live, ..live(cursor.map(|c| c..c)) };
            for role in [Role::Text, Role::Code, Role::Math, Role::Frontmatter] {
                let mut end = 0;
                for piece in project(&line, role, 0, &view).pieces {
                    prop_assert_eq!(piece.range.start, end);
                    prop_assert!(piece.range.end > end);
                    end = piece.range.end;
                    prop_assert!(line.is_char_boundary(end));
                    if let Some(c) = cursor && piece.kind != Kind::Text {
                        prop_assert!(is_live);
                        prop_assert!(c <= piece.range.start || c >= piece.range.end);
                    }
                }
                prop_assert_eq!(end, line.len());
            }
        }
    }
}
