//! Markdown to Typst. All text goes in as string literals, so nothing in a
//! note can be taken for a command.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering};

use markdown::blocks::{Blocks, Callout, Role, callout};
use markdown::preview::{is_drawing, is_image};
use notes_core::links::LinkKind;
use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, LinkType, Parser, Tag, TagEnd, TextMergeWithOffset,
};

use crate::files::{self, PX};
use crate::{Error, Note, Options, template};

pub struct Document {
    pub source: String,
    pub files: Vec<(String, Vec<u8>)>,
    pub problems: Vec<String>,
}

/// A Typst string literal.
pub fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A formula that already is among the files.
#[derive(Clone)]
struct Known {
    path: String,
    width: f64,
    height: f64,
    depth: f64,
}

struct Writer<'a> {
    note: &'a Note<'a>,
    /// Width of the text in points.
    width: f64,
    font_size: f64,
    cancelled: &'a AtomicBool,
    out: String,
    files: Vec<(String, Vec<u8>)>,
    formulas: HashMap<(String, bool), Result<Known, String>>,
    pictures: HashMap<String, Result<(String, f64, f64), String>>,
    icons: HashMap<&'static str, String>,
    problems: Vec<String>,
}

type Events<'a> = Vec<(Event<'a>, std::ops::Range<usize>)>;

pub fn write(note: &Note, options: &Options, cancelled: &AtomicBool) -> Result<Document, Error> {
    let margin = options.margin_mm * 72. / 25.4;
    let mut writer = Writer {
        note,
        width: (options.paper.size().0 - 2. * margin).max(50.),
        font_size: options.font_size,
        cancelled,
        out: template::header(note, options),
        files: Vec::new(),
        formulas: HashMap::new(),
        pictures: HashMap::new(),
        icons: HashMap::new(),
        problems: Vec::new(),
    };
    if options.title {
        let title = string(note.title);
        let _ = writeln!(
            writer.out,
            "#heading(level: 1)[#text(size: 1.2em, {title});]"
        );
    }
    writer.markdown(note.text)?;
    writer.list_problems();
    Ok(Document {
        source: writer.out,
        files: writer.files,
        problems: writer.problems,
    })
}

/// Text for the parser: headers of callouts are blank, because they are parsed
/// apart, and formulas have no empty lines. Offsets stay the same.
fn prepare(text: &str) -> (String, HashMap<usize, (Callout, String)>) {
    let mut bytes = text.as_bytes().to_vec();
    let mut callouts = HashMap::new();
    let blocks = Blocks::parse(text.split('\n'));
    let mut start = 0;
    for (ix, line) in text.split('\n').enumerate() {
        let info = &blocks.lines[ix];
        let content = &line[info.prefix.min(line.len())..];
        match info.role {
            Role::Text if info.prefix > 0 => {
                let is_first = info
                    .block
                    .is_some_and(|b| blocks.blocks[b].lines.start == ix);
                if let Some(found) = callout(content).filter(|_| is_first) {
                    let title = content[found.header..].trim().to_owned();
                    let from = start + info.prefix;
                    bytes[from..start + line.trim_end_matches('\r').len()].fill(b' ');
                    callouts.insert(start, (found, title));
                }
            }
            Role::Math if line.trim().is_empty() && start > 0 => bytes[start - 1] = b' ',
            _ => {}
        }
        start += line.len() + 1;
    }
    // Only whole characters were replaced.
    (
        String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned()),
        callouts,
    )
}

fn parser_options() -> pulldown_cmark::Options {
    use pulldown_cmark::Options as O;
    O::ENABLE_TABLES
        | O::ENABLE_STRIKETHROUGH
        | O::ENABLE_TASKLISTS
        | O::ENABLE_MATH
        | O::ENABLE_WIKILINKS
        | O::ENABLE_YAML_STYLE_METADATA_BLOCKS
}

/// End of the web address at the start of a text.
fn address_len(text: &str) -> Option<usize> {
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))?;
    let scheme = text.len() - rest.len();
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`'))
        .unwrap_or(rest.len());
    let mut address = &rest[..end];
    loop {
        let has_open = address.matches('(').count() >= address.matches(')').count();
        let last = address.chars().last()?;
        let is_part = match last {
            ')' => has_open,
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '_' => false,
            _ => true,
        };
        if is_part {
            return Some(scheme + address.len());
        }
        address = &address[..address.len() - last.len_utf8()];
    }
}

fn tag_len(text: &str) -> Option<usize> {
    let rest = text.strip_prefix('#')?;
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '/');
    let len = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
    let has_letter = rest[..len].chars().any(|c| !c.is_numeric());
    (len > 0 && has_letter).then_some(len + 1)
}

fn is_web(url: &str) -> bool {
    let url = url.to_ascii_lowercase();
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
}

/// Index behind the end that belongs to the start at `at`.
fn skip(events: &Events, at: usize) -> usize {
    let mut depth = 0;
    for (ix, (event, _)) in events.iter().enumerate().skip(at) {
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        if depth <= 0 {
            return ix + 1;
        }
    }
    events.len()
}

impl Writer<'_> {
    fn markdown(&mut self, text: &str) -> Result<(), Error> {
        let (prepared, callouts) = prepare(text);
        let parser = Parser::new_ext(&prepared, parser_options());
        let events: Events = TextMergeWithOffset::new(parser.into_offset_iter()).collect();
        self.nodes(&events, 0, events.len(), &prepared, &callouts, false)
    }

    /// A single line, such as a title of a callout.
    fn line(&mut self, text: &str) -> Result<(), Error> {
        let parser = Parser::new_ext(text, parser_options());
        let events: Events = TextMergeWithOffset::new(parser.into_offset_iter()).collect();
        let none = HashMap::new();
        // A title may look like a list or a heading, but it is only a text.
        let is_paragraph = matches!(events.first(), Some((Event::Start(Tag::Paragraph), _)));
        if is_paragraph && skip(&events, 0) == events.len() {
            self.nodes(&events, 1, events.len() - 1, text, &none, false)
        } else {
            self.text(text, false);
            Ok(())
        }
    }

    fn nodes(
        &mut self,
        events: &Events,
        mut at: usize,
        end: usize,
        source: &str,
        callouts: &HashMap<usize, (Callout, String)>,
        in_link: bool,
    ) -> Result<(), Error> {
        while at < end {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let (event, range) = &events[at];
            let next = skip(events, at);
            let inner = |this: &mut Self, in_link: bool| {
                this.nodes(events, at + 1, next - 1, source, callouts, in_link)
            };
            // A formula or picture on its own line.
            let is_alone = || {
                let is_edge = |event: Option<&(Event, _)>| {
                    use Event::{End, HardBreak, SoftBreak, Start};
                    matches!(
                        event,
                        None | Some((
                            SoftBreak
                                | HardBreak
                                | Start(Tag::Paragraph | Tag::Item)
                                | End(TagEnd::Paragraph | TagEnd::Item),
                            _
                        ))
                    )
                };
                is_edge(at.checked_sub(1).and_then(|ix| events.get(ix)))
                    && is_edge(events.get(next))
            };
            match event {
                Event::Start(tag) => match tag {
                    Tag::MetadataBlock(_) => {}
                    Tag::Paragraph => {
                        inner(self, in_link)?;
                        self.out.push_str("#parbreak();");
                    }
                    Tag::Heading { level, .. } => {
                        let _ = write!(self.out, "#heading(level: {})[", *level as u8);
                        inner(self, in_link)?;
                        self.out.push_str("];\n");
                    }
                    Tag::BlockQuote(_) => {
                        let line = source[..range.start].rfind('\n').map_or(0, |ix| ix + 1);
                        // Only the innermost quote of a line can be a callout.
                        let rest = source[range.start..].trim_start_matches(' ');
                        let rest = rest.strip_prefix('>').unwrap_or(rest);
                        let is_innermost = !rest.trim_start_matches(' ').starts_with('>');
                        match callouts.get(&line).filter(|_| is_innermost) {
                            Some((callout, title)) => self.callout_header(callout, title)?,
                            None => self.out.push_str("#quoted["),
                        }
                        inner(self, in_link)?;
                        self.out.push_str("];\n");
                    }
                    Tag::CodeBlock(kind) => {
                        let mut code = String::new();
                        for (event, _) in &events[at + 1..next - 1] {
                            if let Event::Text(text) = event {
                                code.push_str(text);
                            }
                        }
                        let language = match kind {
                            CodeBlockKind::Fenced(info) => {
                                info.split([' ', ',', '{']).next().unwrap_or_default()
                            }
                            CodeBlockKind::Indented => "",
                        };
                        let code = string(code.trim_end_matches('\n'));
                        let language = match language {
                            "" => "none".to_owned(),
                            language => string(&language.to_lowercase()),
                        };
                        let _ = writeln!(self.out, "#raw(block: true, lang: {language}, {code});");
                    }
                    Tag::List(first) => {
                        self.list(events, at, next, source, callouts, *first)?;
                    }
                    Tag::Table(alignments) => {
                        self.table(events, at, next, source, callouts, alignments)?;
                    }
                    Tag::Emphasis | Tag::Strong | Tag::Strikethrough => {
                        self.out.push_str(match tag {
                            Tag::Emphasis => "#emph[",
                            Tag::Strong => "#strong[",
                            _ => "#strike[",
                        });
                        inner(self, in_link)?;
                        self.out.push_str("];");
                    }
                    Tag::Link { dest_url, .. } if is_web(dest_url) && !in_link => {
                        let _ = write!(self.out, "#link({})[", string(dest_url));
                        inner(self, true)?;
                        self.out.push_str("];");
                    }
                    Tag::Image {
                        link_type,
                        dest_url,
                        ..
                    } => {
                        let label: String = events[at + 1..next - 1]
                            .iter()
                            .filter_map(|(event, _)| match event {
                                Event::Text(text) | Event::Code(text) => Some(&**text),
                                _ => None,
                            })
                            .collect();
                        let kind = match link_type {
                            LinkType::WikiLink { .. } => LinkKind::Wiki,
                            _ => LinkKind::Markdown,
                        };
                        self.image(dest_url, kind, &label, is_alone());
                    }
                    _ => inner(self, in_link)?,
                },
                Event::Text(text) => self.text(text, in_link),
                Event::Code(code) => {
                    let _ = write!(self.out, "#raw({});", string(code));
                }
                Event::InlineMath(latex) => self.formula(latex, false),
                Event::DisplayMath(latex) => self.formula(latex, true),
                Event::SoftBreak | Event::HardBreak => {
                    // Blocks already begin on a new line.
                    let is_block = |ix: Option<usize>| {
                        use Event::{DisplayMath, End, Start};
                        matches!(
                            ix.and_then(|ix| events.get(ix)),
                            Some((
                                DisplayMath(_) | Start(Tag::Image { .. }) | End(TagEnd::Image),
                                _
                            ))
                        )
                    };
                    if !is_block(at.checked_sub(1)) && !is_block(Some(at + 1)) {
                        self.out.push_str("#linebreak();");
                    }
                }
                Event::Rule => self.out.push_str("#rule;\n"),
                Event::Html(html) | Event::InlineHtml(html) => {
                    let tag = html.trim().to_lowercase();
                    if matches!(tag.as_str(), "<br>" | "<br/>" | "<br />") {
                        self.out.push_str("#linebreak();");
                    } else if !tag.starts_with("<!--") {
                        self.text(html, true);
                    }
                }
                _ => {}
            }
            at = next;
        }
        Ok(())
    }

    /// Plain text; web addresses become links and tags get a color.
    fn text(&mut self, text: &str, is_plain: bool) {
        let mut plain = 0;
        let mut at = 0;
        let mut before = ' ';
        while let Some(c) = text[at..].chars().next() {
            let rest = &text[at..];
            let starts = !is_plain && !before.is_alphanumeric();
            let address = starts.then(|| address_len(rest)).flatten();
            let is_free = before.is_whitespace();
            let tag = (starts && is_free).then(|| tag_len(rest)).flatten();
            if let Some(len) = address.or(tag) {
                if plain < at {
                    let _ = write!(self.out, "#{};", string(&text[plain..at]));
                }
                let shown = string(&rest[..len]);
                let _ = match address {
                    Some(_) => write!(self.out, "#link({shown}, {shown});"),
                    None => write!(self.out, "#text(fill: rgb(\"#5e5c96\"), {shown});"),
                };
                at += len;
                plain = at;
                before = 'x';
                continue;
            }
            before = c;
            at += c.len_utf8();
        }
        if plain < text.len() {
            let _ = write!(self.out, "#{};", string(&text[plain..]));
        }
    }

    fn missing(&mut self, shown: &str, problem: String) {
        let _ = write!(self.out, "#missing({});", string(shown));
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }

    fn add_file(&mut self, extension: &str, data: Vec<u8>) -> String {
        let path = format!("/{}.{extension}", self.files.len());
        self.files.push((path.clone(), data));
        path
    }

    fn formula(&mut self, latex: &str, display: bool) {
        let latex = latex.trim();
        let key = (latex.to_owned(), display);
        if !self.formulas.contains_key(&key) {
            let result = files::formula(latex, display).map(|formula| Known {
                path: self.add_file("svg", formula.svg.into_bytes()),
                width: formula.width,
                height: formula.height,
                depth: formula.depth,
            });
            self.formulas.insert(key.clone(), result);
        }
        let known = match &self.formulas[&key] {
            Ok(known) => known.clone(),
            Err(error) => {
                let problem = format!("Vzorec {latex}: {error}");
                return self.missing(latex, problem);
            }
        };
        let Known {
            path,
            width,
            height,
            depth,
        } = known;
        let (path, alt) = (string(&path), string(latex));
        if display {
            let _ = write!(
                self.out,
                "#formula({path}, {width:.4}em, {height:.4}em, {alt});"
            );
            return;
        }
        // A formula in the text cannot be broken, only made smaller.
        let ratio = (self.width / (width * self.font_size)).min(1.);
        let [w, h, d] = [width, height, depth].map(|length| length * ratio);
        let _ = write!(
            self.out,
            "#inline-formula({path}, {w:.4}em, {h:.4}em, {d:.4}em, {alt});"
        );
    }

    fn image(&mut self, target: &str, kind: LinkKind, label: &str, is_alone: bool) {
        let name = target.split('#').next().unwrap_or_default().trim();
        if target.contains("://") {
            let problem = format!("Obrázek z webu se nestahuje: {target}");
            return self.missing(&format!("obrázek {target}"), problem);
        }
        if !is_image(name) && !is_drawing(name) {
            // An embedded note is shown like in the editor.
            let shown = if label.is_empty() { target } else { label };
            return self.text(shown, true);
        }
        let key = format!("{}{name}", if kind == LinkKind::Wiki { "w" } else { "m" });
        if !self.pictures.contains_key(&key) {
            let result = (self.note.find)(name, kind)
                .ok_or_else(|| "soubor nenalezen".to_owned())
                .and_then(|path| files::picture(&path, self.note.font, self.note.code_font))
                .map(|picture| {
                    let path = self.add_file(picture.extension, picture.data);
                    (path, picture.width, picture.height)
                });
            self.pictures.insert(key.clone(), result);
        }
        let (path, width, height) = match &self.pictures[&key] {
            Ok(known) => known.clone(),
            Err(error) => {
                let problem = format!("Obrázek {name}: {error}");
                return self.missing(&format!("obrázek {name}"), problem);
            }
        };
        let size = label.rsplit('|').next().unwrap_or_default().trim();
        let wanted = size.split('x').next().and_then(|w| w.parse::<u32>().ok());
        let wanted = wanted.filter(|w| *w > 0).map_or(width, f64::from);
        let (mut w, mut h) = (wanted * PX, height * wanted / width * PX);
        let path = string(&path);
        if is_alone {
            let _ = write!(self.out, "#picture({path}, {w:.2}pt, {h:.2}pt);");
            return;
        }
        let ratio = (self.width / w).min(1.);
        (w, h) = (w * ratio, h * ratio);
        let _ = write!(
            self.out,
            "#box(image({path}, width: {w:.2}pt, height: {h:.2}pt));"
        );
    }

    fn callout_header(&mut self, callout: &Callout, title: &str) -> Result<(), Error> {
        let (color, icon) = template::callout(callout.kind);
        let path = match self.icons.get(icon) {
            Some(path) => path.clone(),
            None => {
                let data = icon.replace("currentColor", color).into_bytes();
                let path = self.add_file("svg", data);
                self.icons.insert(icon, path.clone());
                path
            }
        };
        let _ = write!(self.out, "#callout(rgb(\"{color}\"), {})[", string(&path));
        if title.is_empty() {
            let mut letters = callout.name.chars();
            let first = letters.next().map(char::to_uppercase);
            let name: String = first.into_iter().flatten().chain(letters).collect();
            self.text(&name, true);
        } else {
            self.line(title)?;
        }
        self.out.push_str("][");
        Ok(())
    }

    fn list(
        &mut self,
        events: &Events,
        at: usize,
        end: usize,
        source: &str,
        callouts: &HashMap<usize, (Callout, String)>,
        first: Option<u64>,
    ) -> Result<(), Error> {
        let mut items = Vec::new();
        let mut ix = at + 1;
        while ix < end - 1 {
            let next = skip(events, ix);
            items.push((ix + 1, next - 1));
            ix = next;
        }
        let is_loose =
            |(from, _): &(usize, usize)| matches!(events[*from].0, Event::Start(Tag::Paragraph));
        let tight = !items.iter().any(is_loose);
        // The marker is inside of the first paragraph in loose lists.
        let task = |(from, to): &(usize, usize)| {
            let near = events[*from..(*from + 2).min(*to)].iter();
            let mut marks = near.filter_map(|(event, _)| match event {
                Event::TaskListMarker(done) => Some(*done),
                _ => None,
            });
            marks.next()
        };
        let has_tasks = items.iter().any(|item| task(item).is_some());
        match first {
            _ if has_tasks => {
                let _ = write!(self.out, "#tasks({tight}");
            }
            Some(first) => {
                let _ = write!(self.out, "#enum(tight: {tight}, start: {first}");
            }
            None => {
                let _ = write!(self.out, "#list(tight: {tight}");
            }
        }
        for (number, item) in items.iter().enumerate() {
            match task(item) {
                Some(done) => {
                    let _ = write!(self.out, ", (tick({done}), [");
                }
                None if has_tasks => {
                    let mark = first.map_or("•".into(), |f| format!("{}.", f + number as u64));
                    let _ = write!(self.out, ", ([{mark}], [");
                }
                None => self.out.push_str(", ["),
            }
            self.nodes(events, item.0, item.1, source, callouts, false)?;
            self.out.push_str(if has_tasks { "])" } else { "]" });
        }
        self.out.push_str(");\n");
        Ok(())
    }

    fn table(
        &mut self,
        events: &Events,
        at: usize,
        end: usize,
        source: &str,
        callouts: &HashMap<usize, (Callout, String)>,
        alignments: &[Alignment],
    ) -> Result<(), Error> {
        let _ = write!(self.out, "#table(columns: {}, align: (", alignments.len());
        for alignment in alignments {
            self.out.push_str(match alignment {
                Alignment::Center => "center + horizon, ",
                Alignment::Right => "right + horizon, ",
                _ => "left + horizon, ",
            });
        }
        self.out.push(')');
        let mut row = at + 1;
        while row < end - 1 {
            let next = skip(events, row);
            let is_head = matches!(events[row].0, Event::Start(Tag::TableHead));
            if is_head {
                self.out.push_str(", table.header(");
            }
            let mut cell = row + 1;
            while cell < next - 1 {
                let after = skip(events, cell);
                self.out.push_str(if is_head { "[" } else { ", [" });
                self.nodes(events, cell + 1, after - 1, source, callouts, false)?;
                self.out.push_str(if is_head { "], " } else { "]" });
                cell = after;
            }
            if is_head {
                self.out.push(')');
            }
            row = next;
        }
        self.out.push_str(");\n");
        Ok(())
    }

    fn list_problems(&mut self) {
        if self.problems.is_empty() {
            return;
        }
        self.out.push_str(
            "\n#v(1.5em)\n#rule\n#block(sticky: true, strong(\"Co se nepodařilo zobrazit\"))\n#list(",
        );
        for problem in &self.problems {
            let _ = write!(self.out, "[#{};], ", string(problem));
        }
        self.out.push_str(")\n");
    }
}
