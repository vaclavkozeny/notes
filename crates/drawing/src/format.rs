//! Reader and writer for `*.excalidraw.md` files of the Obsidian Excalidraw plugin.
//!
//! The file is kept as raw text and only the scene payload is ever replaced, so
//! the front matter, the warning, `## Text Elements` and the `%%` separators are
//! preserved byte for byte. The scene stays a generic JSON value: elements and
//! properties we do not understand cannot get lost.

use std::ops::Range;

use serde::Serialize;
use serde_json::Value;

use crate::texts;

/// The plugin splits base64 into chunks of this length, separated by a blank line.
const BASE64_CHUNK: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Json,
    CompressedJson,
}

#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("the file has no `json` or `compressed-json` drawing block")]
    MissingDrawing,
    #[error("the drawing block is not terminated")]
    UnterminatedDrawing,
    #[error("the compressed drawing data is corrupted")]
    CorruptedCompression,
    #[error("the drawing data is not valid JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),
}

#[derive(Debug, Clone)]
pub struct DrawingFile {
    raw: String,
    payload: Range<usize>,
    encoding: Encoding,
    /// Whether the scene JSON was indented (the plugin uses tabs).
    pretty: bool,
    original: Value,
    pub scene: Value,
}

impl DrawingFile {
    pub fn parse(raw: &str) -> Result<Self, FormatError> {
        let (encoding, payload) = find_payload(raw)?;
        let json = match encoding {
            Encoding::Json => raw[payload.clone()].to_owned(),
            Encoding::CompressedJson => decompress(&raw[payload.clone()])?,
        };
        let scene: Value = serde_json::from_str(&json)?;
        Ok(Self {
            raw: raw.to_owned(),
            payload,
            encoding,
            pretty: json.trim().contains('\n'),
            original: scene.clone(),
            scene,
        })
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Returns the original bytes when the scene did not change.
    pub fn to_text(&self) -> Result<String, FormatError> {
        if self.scene == self.original {
            return Ok(self.raw.clone());
        }
        let eol = if self.raw[..self.payload.start].ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let json = to_json(&self.scene, self.pretty)?;
        let new: Vec<_> = texts_of(&self.scene).collect();
        let old = texts_of(&self.original).collect();
        // Everything up to the heading of the drawing.
        let head = &self.raw[..self.payload.start];
        let heading = head.rfind("# Drawing").unwrap_or(head.len());
        let heading = head[..heading].rfind('\n').map_or(0, |ix| ix + 1);
        let markdown = texts::update(&head[..heading], &old, &new, eol);
        let payload = match self.encoding {
            Encoding::Json => json.replace('\n', eol),
            Encoding::CompressedJson => compress(&json, eol),
        };
        Ok(format!(
            "{markdown}{}{payload}{eol}{}",
            &head[heading..],
            &self.raw[self.payload.end..]
        ))
    }
}

/// Ids and texts of all text elements.
fn texts_of(scene: &Value) -> impl Iterator<Item = (String, String)> {
    let elements = scene["elements"].as_array().into_iter().flatten();
    elements
        .filter(|element| element["type"] == "text" && element["isDeleted"] != true)
        .filter_map(|element| {
            let text = element["rawText"]
                .as_str()
                .or(element["originalText"].as_str())
                .or(element["text"].as_str())?;
            Some((element["id"].as_str()?.to_owned(), text.to_owned()))
        })
}

/// A drawing without any elements.
pub fn empty_file() -> String {
    let scene = r##"{
	"type": "excalidraw",
	"version": 2,
	"source": "https://github.com/zsviczian/obsidian-excalidraw-plugin",
	"elements": [],
	"appState": {
		"gridSize": 20,
		"viewBackgroundColor": "#ffffff"
	},
	"files": {}
}"##;
    let warning = "==⚠  Switch to EXCALIDRAW VIEW in the MORE OPTIONS menu of this document. ⚠== \
        You can decompress Drawing data with the command palette: 'Decompress current Excalidraw \
        file'. For more info check in plugin settings under 'Saving'";
    format!(
        "---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n\n---\n{warning}\n\n\n\
         # Excalidraw Data\n\n## Text Elements\n%%\n## Drawing\n```json\n{scene}\n```\n%%"
    )
}

/// Finds the fenced block after the last `## Drawing` heading. The range starts
/// after the opening fence line and ends at the start of the closing fence.
fn find_payload(raw: &str) -> Result<(Encoding, Range<usize>), FormatError> {
    let mut lines = Vec::new();
    let mut offset = 0;
    for line in raw.split_inclusive('\n') {
        lines.push((offset, line));
        offset += line.len();
    }
    let heading = lines
        .iter()
        .rposition(|(_, line)| matches!(line.trim_end(), "## Drawing" | "# Drawing"))
        .ok_or(FormatError::MissingDrawing)?;
    let (open, encoding) = lines[heading + 1..]
        .iter()
        .enumerate()
        .find_map(|(ix, (_, line))| {
            let encoding = match line.trim_end() {
                "```json" => Encoding::Json,
                "```compressed-json" => Encoding::CompressedJson,
                _ => return None,
            };
            Some((heading + 1 + ix, encoding))
        })
        .ok_or(FormatError::MissingDrawing)?;
    let start = lines[open].0 + lines[open].1.len();
    let end = lines[open + 1..]
        .iter()
        .find(|(_, line)| line.trim_end() == "```")
        .map(|(offset, _)| *offset)
        .ok_or(FormatError::UnterminatedDrawing)?;
    Ok((encoding, start..end))
}

fn decompress(payload: &str) -> Result<String, FormatError> {
    let base64: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
    let utf16 = lz_str::decompress_from_base64(&base64).ok_or(FormatError::CorruptedCompression)?;
    String::from_utf16(&utf16).map_err(|_| FormatError::CorruptedCompression)
}

fn compress(json: &str, eol: &str) -> String {
    let mut base64 = lz_str::compress_to_base64(json);
    // lz-str 0.2.1 sometimes writes one `=` too many; pad like the JavaScript
    // implementation, to a multiple of four.
    base64.truncate(base64.trim_end_matches('=').len());
    while !base64.len().is_multiple_of(4) {
        base64.push('=');
    }
    let mut out = String::with_capacity(base64.len() + base64.len() / BASE64_CHUNK * 2);
    let mut rest = base64.as_str();
    while !rest.is_empty() {
        let (chunk, tail) = rest.split_at(rest.len().min(BASE64_CHUNK));
        if !out.is_empty() {
            out.push_str(eol);
            out.push_str(eol);
        }
        out.push_str(chunk);
        rest = tail;
    }
    out
}

/// Matches `JSON.stringify(scene, null, "\t")` (or without indentation).
fn to_json(scene: &Value, pretty: bool) -> Result<String, FormatError> {
    if !pretty {
        return Ok(serde_json::to_string(scene)?);
    }
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"\t");
    scene.serialize(&mut serde_json::Serializer::with_formatter(
        &mut out, formatter,
    ))?;
    Ok(String::from_utf8(out).expect("serde_json always writes UTF-8"))
}
