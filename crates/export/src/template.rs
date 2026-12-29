//! Look of the page: everything that is the same for all notes.

use std::fmt::Write;

use markdown::blocks::CalloutKind;

use crate::writer::string;
use crate::{Note, Options};

const FUNCTIONS: &str = r##"
#show link: set text(fill: rgb("#1a5fb4"))
#show heading: set block(above: 1.5em, below: 0.75em)
#show heading.where(level: 1): set text(size: 1.25em)
#show heading.where(level: 2): set text(size: 1.15em)
#show raw: set text(size: 1.1em)
#show raw.where(block: false): it => highlight(
  fill: luma(238), extent: 1.5pt, radius: 2pt, top-edge: "ascender", bottom-edge: "descender", it,
)
#show raw.where(block: true): it => block(
  width: 100%, fill: luma(246), stroke: 0.5pt + luma(220), radius: 3pt, inset: 8pt, it,
)
#set table(stroke: 0.5pt + luma(190), inset: 6pt, fill: (_, y) => if y == 0 { luma(240) })
#show table.cell.where(y: 0): strong

// Makes things smaller, never bigger, so that they fit on the page.
#let fitting(w, h, body) = layout(space => {
  let w = measure(line(length: w)).width
  let h = measure(line(length: h)).width
  let ratio = calc.min(1, space.width / w, space.height * 0.96 / h)
  block(breakable: false, body(w * ratio, h * ratio, ratio * 100%))
})
#let picture(path, w, h) = fitting(w, h, (w, h, _) => image(path, width: w, height: h))
#let formula(path, w, h, alt) = align(center, fitting(w, h, (w, h, _) => {
  image(path, width: w, height: h, alt: alt)
}))
#let inline-formula(path, w, h, d, alt) = box(
  width: w, height: h, baseline: d, image(path, width: w, height: h, alt: alt),
)
#let missing(body) = box(
  stroke: 0.7pt + rgb("#c01c28"), radius: 2pt, inset: (x: 4pt), outset: (y: 3pt),
  text(fill: rgb("#c01c28"), body),
)
#let tick(done) = box(
  width: 0.8em, height: 0.8em, baseline: 0.08em, radius: 1.5pt, stroke: 0.7pt + luma(90),
  if done {
    place(line(start: (0.15em, 0.42em), end: (0.34em, 0.6em), stroke: 1pt))
    place(line(start: (0.34em, 0.6em), end: (0.66em, 0.2em), stroke: 1pt))
  },
)
#let tasks(tight, ..items) = {
  let gap = if tight { 0.65em } else { 1.2em }
  block(above: gap, stack(
    spacing: gap, ..items.pos().map(((mark, body)) => list(marker: mark, body)),
  ))
}
#let quoted(body) = block(
  width: 100%, inset: (left: 10pt, y: 2pt), stroke: (left: 2pt + luma(190)),
  text(fill: luma(70), body),
)
#let callout(color, icon, title, body) = block(
  width: 100%, fill: color.lighten(90%), stroke: (left: 2.5pt + color), radius: 3pt,
  inset: (x: 10pt, y: 8pt),
  {
    block(sticky: true, below: 0.8em, text(fill: color, weight: "bold", {
      box(baseline: 0.15em, image(icon, height: 1em))
      h(0.45em)
      title
    }))
    body
  },
)
#let rule = line(length: 100%, stroke: 0.6pt + luma(170))
"##;

/// Color on white paper and the icon.
pub fn callout(kind: CalloutKind) -> (&'static str, &'static str) {
    macro_rules! icon {
        ($name:literal) => {
            include_str!(concat!("../../app/assets/icons/", $name, ".svg"))
        };
    }
    match kind {
        CalloutKind::Note => ("#1c71d8", icon!("pencil")),
        CalloutKind::Abstract => ("#148a8a", icon!("clipboard-list")),
        CalloutKind::Info => ("#1c71d8", icon!("info")),
        CalloutKind::Todo => ("#1c71d8", icon!("circle-check")),
        CalloutKind::Tip => ("#148a8a", icon!("flame")),
        CalloutKind::Success => ("#26853f", icon!("check")),
        CalloutKind::Question => ("#c4620a", icon!("circle-question-mark")),
        CalloutKind::Warning => ("#c4620a", icon!("triangle-alert")),
        CalloutKind::Failure => ("#c01c28", icon!("x")),
        CalloutKind::Danger => ("#c01c28", icon!("zap")),
        CalloutKind::Bug => ("#c01c28", icon!("bug")),
        CalloutKind::Example => ("#7a3fb0", icon!("list")),
        CalloutKind::Quote => ("#6a6a6a", icon!("quote")),
    }
}

pub fn header(note: &Note, options: &Options) -> String {
    let (width, height) = options.paper.size();
    let numbering = if options.page_numbers {
        "\"1\""
    } else {
        "none"
    };
    let mut out = String::new();
    let _ = writeln!(
        out,
        "#set document(title: {title})\n\
         #set page(width: {width:.3}pt, height: {height:.3}pt, margin: {margin}mm, numbering: {numbering})\n\
         #set text(font: {font}, size: {size}pt, lang: \"cs\")\n\
         #set par(leading: 0.7em, spacing: 1.1em)\n\
         #show raw: set text(font: {code})",
        title = string(note.title),
        margin = options.margin_mm,
        font = string(note.font),
        size = options.font_size,
        code = string(note.code_font),
    );
    out + FUNCTIONS
}
