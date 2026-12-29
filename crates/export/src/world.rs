//! What Typst sees: one source, files of the note and fonts.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use typst::diag::{FileError, FileResult, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_kit::fonts::FontStore;
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;

use crate::writer::Document;
use crate::{Error, Exported, Note};

struct NoteWorld<'a> {
    library: LazyHash<Library>,
    fonts: FontStore,
    source: Source,
    files: HashMap<FileId, Bytes>,
    cancelled: &'a AtomicBool,
}

impl World for NoteWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        self.fonts.book()
    }

    fn main(&self) -> FileId {
        self.source.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.source.id() {
            Ok(self.source.clone())
        } else {
            Err(FileError::NotSource)
        }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(FileError::AccessDenied);
        }
        self.files.get(&id).cloned().ok_or(FileError::AccessDenied)
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.font(index)
    }

    /// Nothing in the document depends on the date.
    fn today(&self, _: Option<Duration>) -> Option<Datetime> {
        None
    }
}

fn file_id(path: &str) -> Result<FileId, Error> {
    let path = VirtualPath::new(path).map_err(|error| Error::Failed(format!("{error:?}")))?;
    Ok(RootedPath::new(VirtualRoot::Project, path).intern())
}

fn failed(errors: impl IntoIterator<Item = SourceDiagnostic>) -> Error {
    let first = errors.into_iter().next();
    let message = first.map_or_else(String::new, |error| error.message.to_string());
    Error::Failed(format!("sazba selhala: {message}"))
}

pub fn compile(note: &Note, document: Document, cancelled: &AtomicBool) -> Result<Exported, Error> {
    let mut fonts = FontStore::new();
    for data in note.fonts {
        fonts.extend(Font::iter(Bytes::new(*data)).map(|font| {
            let info = font.info().clone();
            (font, info)
        }));
    }
    // For other fonts from the settings and for characters missing in ours.
    fonts.extend(typst_kit::fonts::system());
    let mut files = HashMap::new();
    for (path, data) in document.files {
        files.insert(file_id(&path)?, Bytes::new(data));
    }
    let world = NoteWorld {
        library: LazyHash::new(Library::default()),
        fonts,
        source: Source::new(file_id("/note.typ")?, document.source),
        files,
        cancelled,
    };
    let is_cancelled = || cancelled.load(Ordering::Relaxed);
    if is_cancelled() {
        return Err(Error::Cancelled);
    }
    let pages = typst::compile::<PagedDocument>(&world)
        .output
        .map_err(failed)?;
    if is_cancelled() {
        return Err(Error::Cancelled);
    }
    let pdf = typst_pdf::pdf(&pages, &PdfOptions::default()).map_err(failed)?;
    Ok(Exported {
        pdf,
        pages: pages.pages().len(),
        problems: document.problems,
    })
}
