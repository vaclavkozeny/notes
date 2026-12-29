//! Notes to PDF: markdown is translated to Typst, which sets the pages.
//! Formulas and drawings go in as vector graphics.

mod files;
mod template;
mod world;
mod writer;

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use notes_core::links::LinkKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Paper {
    #[default]
    A4,
    A5,
    Letter,
}

impl Paper {
    pub const ALL: [Self; 3] = [Self::A4, Self::A5, Self::Letter];

    pub fn name(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::A5 => "A5",
            Self::Letter => "Letter",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|paper| paper.name() == name)
    }

    /// Width and height in points.
    fn size(self) -> (f64, f64) {
        const MM: f64 = 72. / 25.4;
        match self {
            Self::A4 => (210. * MM, 297. * MM),
            Self::A5 => (148. * MM, 210. * MM),
            Self::Letter => (612., 792.),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub paper: Paper,
    pub margin_mm: f64,
    /// In points.
    pub font_size: f64,
    pub page_numbers: bool,
    /// The name of the note as the first heading.
    pub title: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            paper: Paper::A4,
            margin_mm: 20.,
            font_size: 11.,
            page_numbers: true,
            title: true,
        }
    }
}

pub struct Note<'a> {
    pub title: &'a str,
    pub text: &'a str,
    pub font: &'a str,
    pub code_font: &'a str,
    /// Fonts of the application, used before the ones in the system.
    pub fonts: &'a [&'static [u8]],
    /// Finds files of images and drawings.
    pub find: &'a dyn Fn(&str, LinkKind) -> Option<PathBuf>,
}

#[derive(Debug)]
pub struct Exported {
    pub pdf: Vec<u8>,
    pub pages: usize,
    /// What could not be shown; the same list is at the end of the document.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Cancelled,
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("zrušeno"),
            Self::Failed(error) => f.write_str(error),
        }
    }
}

/// Takes seconds for long notes, `cancelled` is checked on the way.
pub fn export(note: &Note, options: &Options, cancelled: &AtomicBool) -> Result<Exported, Error> {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let document = writer::write(note, options, cancelled)?;
        world::compile(note, document, cancelled)
    }));
    // Results kept for the next compilation would only take memory.
    comemo::evict(0);
    match result {
        _ if cancelled.load(Ordering::Relaxed) => Err(Error::Cancelled),
        Ok(result) => result,
        Err(_) => Err(Error::Failed("sazba selhala".into())),
    }
}

/// Typst source of a note, for looking what went wrong.
pub fn source(note: &Note, options: &Options) -> Result<String, Error> {
    let document = writer::write(note, options, &AtomicBool::new(false))?;
    Ok(document.source)
}
