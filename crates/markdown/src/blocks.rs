//! Block structure of a note: which lines belong to quotes, callouts, code and
//! display math. Computed again after every change, so it stays cheap.

use std::ops::Range;

/// What a line means after its quote prefix is taken away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Role {
    #[default]
    Text,
    Frontmatter,
    FenceOpen,
    Code,
    FenceClose,
    /// Part of a `$$` block spanning more lines.
    Math,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Line {
    pub role: Role,
    /// Bytes of `> ` at the start.
    pub prefix: usize,
    /// Innermost block.
    pub block: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    Quote,
    Callout(Callout),
    Code,
    /// `complete` when it is closed and nothing follows the closing `$$`.
    Math {
        complete: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub lines: Range<usize>,
    pub parent: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CalloutKind {
    Note,
    Abstract,
    Info,
    Todo,
    Tip,
    Success,
    Question,
    Warning,
    Failure,
    Danger,
    Bug,
    Example,
    Quote,
}

impl CalloutKind {
    pub const ALL: [Self; 13] = [
        Self::Note,
        Self::Abstract,
        Self::Info,
        Self::Todo,
        Self::Tip,
        Self::Success,
        Self::Question,
        Self::Warning,
        Self::Failure,
        Self::Danger,
        Self::Bug,
        Self::Example,
        Self::Quote,
    ];

    /// The main name first, then aliases.
    pub fn names(self) -> &'static [&'static str] {
        match self {
            Self::Note => &["note"],
            Self::Abstract => &["abstract", "summary", "tldr"],
            Self::Info => &["info"],
            Self::Todo => &["todo"],
            Self::Tip => &["tip", "hint", "important"],
            Self::Success => &["success", "check", "done"],
            Self::Question => &["question", "help", "faq"],
            Self::Warning => &["warning", "caution", "attention"],
            Self::Failure => &["failure", "fail", "missing"],
            Self::Danger => &["danger", "error"],
            Self::Bug => &["bug"],
            Self::Example => &["example"],
            Self::Quote => &["quote", "cite"],
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.names().iter().any(|n| n.eq_ignore_ascii_case(name)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Callout {
    pub kind: CalloutKind,
    /// Written name, the title of callouts without one.
    pub name: String,
    /// `Some(true)` starts folded, `None` cannot be folded.
    pub folded: Option<bool>,
    /// Bytes of `[!name]- ` after the quote prefix.
    pub header: usize,
}

/// Parses `[!name|metadata]- ` at the start of a quote.
pub fn callout(content: &str) -> Option<Callout> {
    let inner = content.strip_prefix("[!")?;
    let len = inner.find(']')?;
    let name = inner[..len].split('|').next().unwrap_or_default().trim();
    if name.is_empty() {
        return None;
    }
    let mut header = 2 + len + 1;
    let folded = match content.as_bytes().get(header) {
        Some(b'-') => Some(true),
        Some(b'+') => Some(false),
        _ => None,
    };
    header += usize::from(folded.is_some());
    let rest = &content[header..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    header += rest.len() - rest.trim_start().len();
    Some(Callout {
        kind: CalloutKind::from_name(name).unwrap_or(CalloutKind::Note),
        name: name.to_owned(),
        folded,
        header,
    })
}

/// Depth and length of at most `max` quote markers.
pub fn quote_prefix(line: &str, max: usize) -> (usize, usize) {
    let bytes = line.as_bytes();
    let (mut depth, mut len) = (0, 0);
    while depth < max {
        let spaces = bytes[len..].iter().take_while(|b| **b == b' ').count();
        if spaces > 3 || bytes.get(len + spaces) != Some(&b'>') {
            break;
        }
        len += spaces + 1;
        len += usize::from(bytes.get(len) == Some(&b' '));
        depth += 1;
    }
    (depth, len)
}

/// Marker, length and language of an opening fence.
fn fence(content: &str) -> Option<(u8, usize, &str)> {
    let text = content.trim_start_matches([' ', '\t']);
    let marker = *text.as_bytes().first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let len = text.bytes().take_while(|b| *b == marker).count();
    let info = &text[len..];
    (len >= 3 && !(marker == b'`' && info.contains('`'))).then_some((marker, len, info.trim()))
}

/// Language of a code block from its first line without the quote prefix.
pub fn language(content: &str) -> &str {
    fence(content).map_or("", |(_, _, info)| {
        info.split([' ', ',', '{']).next().unwrap_or_default()
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Blocks {
    pub lines: Vec<Line>,
    pub blocks: Vec<Block>,
}

enum Inside {
    Nothing,
    Frontmatter,
    Code { marker: u8, len: usize },
    Math,
}

impl Blocks {
    pub fn parse<'a>(source: impl Iterator<Item = &'a str>) -> Self {
        let mut this = Self::default();
        // Open quotes from the outermost; code and math are always on top.
        let mut quotes: Vec<usize> = Vec::new();
        let mut leaf = 0;
        let mut inside = Inside::Nothing;
        for (ix, line) in source.enumerate() {
            if ix == 0 && line.trim_end() == "---" {
                inside = Inside::Frontmatter;
                this.push(Role::Frontmatter, 0, None);
                continue;
            }
            if let Inside::Frontmatter = inside {
                if matches!(line.trim_end(), "---" | "...") {
                    inside = Inside::Nothing;
                }
                this.push(Role::Frontmatter, 0, None);
                continue;
            }
            if let Inside::Code { .. } | Inside::Math = inside {
                let (depth, prefix) = quote_prefix(line, quotes.len());
                if depth == quotes.len() {
                    let content = &line[prefix..];
                    let role = match inside {
                        Inside::Code { marker, len } => {
                            let closes = fence(content)
                                .is_some_and(|(m, l, i)| m == marker && l >= len && i.is_empty());
                            if closes { Role::FenceClose } else { Role::Code }
                        }
                        _ => Role::Math,
                    };
                    let end = (role == Role::Math)
                        .then(|| content.find("$$"))
                        .flatten()
                        .map(|at| content[at + 2..].trim().is_empty());
                    if let Some(complete) = end {
                        this.blocks[leaf].kind = BlockKind::Math { complete };
                    }
                    if end.is_some() || role == Role::FenceClose {
                        inside = Inside::Nothing;
                    }
                    this.push(role, prefix, Some(leaf));
                    continue;
                }
                // The quote around it ended.
                inside = Inside::Nothing;
            }

            let (depth, prefix) = quote_prefix(line, usize::MAX);
            quotes.truncate(depth);
            while quotes.len() < depth {
                let innermost = quotes.len() + 1 == depth;
                let kind = callout(&line[prefix..])
                    .filter(|_| innermost)
                    .map_or(BlockKind::Quote, BlockKind::Callout);
                let parent = quotes.last().copied();
                quotes.push(this.open(kind, ix, parent));
            }
            let content = &line[prefix..];
            let parent = quotes.last().copied();
            if let Some((marker, len, _)) = fence(content) {
                leaf = this.open(BlockKind::Code, ix, parent);
                inside = Inside::Code { marker, len };
                this.push(Role::FenceOpen, prefix, Some(leaf));
            } else if opens_math(content) {
                leaf = this.open(BlockKind::Math { complete: false }, ix, parent);
                inside = Inside::Math;
                this.push(Role::Math, prefix, Some(leaf));
            } else {
                this.push(Role::Text, prefix, parent);
            }
        }
        this
    }

    fn open(&mut self, kind: BlockKind, line: usize, parent: Option<usize>) -> usize {
        self.blocks.push(Block {
            kind,
            lines: line..line,
            parent,
        });
        self.blocks.len() - 1
    }

    fn push(&mut self, role: Role, prefix: usize, block: Option<usize>) {
        self.lines.push(Line {
            role,
            prefix,
            block,
        });
        for ix in self.chain(block).collect::<Vec<_>>() {
            self.blocks[ix].lines.end = self.lines.len();
        }
    }

    /// The block and everything around it, from the innermost.
    pub fn chain(&self, block: Option<usize>) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(block, |ix| self.blocks[*ix].parent)
    }

    /// The outermost block at a line. It is shown as source as a whole.
    pub fn outermost(&self, line: usize) -> Option<usize> {
        self.chain(self.lines.get(line)?.block).last()
    }
}

fn opens_math(content: &str) -> bool {
    content
        .trim_start()
        .strip_prefix("$$")
        .is_some_and(|rest| !rest.contains("$$"))
}

/// Formula of a math block from its lines without quote prefixes.
pub fn block_latex<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    let text = lines.collect::<Vec<_>>().join("\n");
    let text = text.trim();
    let text = text.strip_prefix("$$").unwrap_or(text);
    let text = text.strip_suffix("$$").unwrap_or(text);
    text.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Blocks {
        Blocks::parse(text.split('\n'))
    }

    #[test]
    fn roles() {
        use Role::*;
        let text = "---\na: 1\n---\n# N\n```rust\n> $$\n```\n$$\nx\n$$\n$$ y $$\nkonec";
        let roles: Vec<_> = parse(text).lines.iter().map(|l| l.role).collect();
        assert_eq!(
            roles,
            [
                Frontmatter,
                Frontmatter,
                Frontmatter,
                Text,
                FenceOpen,
                Code,
                FenceClose,
                Math,
                Math,
                Math,
                Text,
                Text
            ]
        );
        assert_eq!(language("```rust,ignore"), "rust");
    }

    #[test]
    fn nested_callouts_with_content() {
        let text = "> [!TIP]- Rada\n> text\n> > [!neznámý]\n> > $$\n> > a\n> > $$\n> dál\npo";
        let blocks = parse(text);
        let BlockKind::Callout(outer) = &blocks.blocks[0].kind else {
            panic!()
        };
        assert_eq!((outer.kind, outer.folded), (CalloutKind::Tip, Some(true)));
        assert_eq!(blocks.blocks[0].lines, 0..7);
        let BlockKind::Callout(inner) = &blocks.blocks[1].kind else {
            panic!()
        };
        assert_eq!((inner.kind, inner.folded), (CalloutKind::Note, None));
        assert_eq!(inner.name, "neznámý");
        assert_eq!(blocks.blocks[1].lines, 2..6);
        assert_eq!(blocks.blocks[2].kind, BlockKind::Math { complete: true });
        assert_eq!(blocks.lines[4].prefix, 4);
        assert_eq!(blocks.outermost(4), Some(0));
        assert_eq!(blocks.outermost(7), None);
        let content = (3..6).map(|ix| {
            let line = text.split('\n').nth(ix).unwrap();
            &line[blocks.lines[ix].prefix..]
        });
        assert_eq!(block_latex(content), "a");
    }

    #[test]
    fn blocks_end_with_their_quote() {
        let blocks = parse("> ```\n> kód\nven\n$$\nnedokončené");
        assert_eq!(blocks.lines[2].role, Role::Text);
        assert_eq!(blocks.lines[2].block, None);
        assert_eq!(
            blocks.blocks.last().unwrap().kind,
            BlockKind::Math { complete: false }
        );
        // A callout only at the start of a quote.
        let blocks = parse("> text\n> [!tip] ne");
        assert_eq!(blocks.blocks[0].kind, BlockKind::Quote);
        assert_eq!(callout("[!tip]x"), None);
        assert_eq!(callout("[!tip|meta] A").unwrap().header, 12);
    }
}
