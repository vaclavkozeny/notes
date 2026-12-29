//! Images and formulas shared by all editors, with limited memory.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use drawing::figure::{Face, Faces};
use gpui::{Hsla, ImageId, RenderImage, Window};
use image::{Frame, RgbaImage, imageops::FilterType};
use notes_core::links::{LinkIndex, LinkKind};
use notes_core::vault::{FileKind, file_kind};
use resvg::usvg::fontdb;
use resvg::{tiny_skia, usvg};

use crate::math::{self, Formula};

/// Bitmaps not visible right now are dropped above this size.
const BUDGET: usize = 96 << 20;
/// Protects from files that would unpack to gigabytes.
const MAX_SIDE: u32 = 16_384;
const MAX_DECODED: u64 = 512 << 20;
/// Requested widths are rounded up, so resizing a window decodes rarely.
const WIDTH_STEP: u32 = 256;

#[derive(Clone)]
pub struct Picture {
    pub image: Arc<RenderImage>,
    /// Size in the file; vector images use their stated size.
    pub width: f32,
    pub height: f32,
}

#[derive(Clone)]
pub enum PictureState {
    Loading,
    Ready(Picture),
    Failed(Rc<str>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PictureKey {
    pub path: PathBuf,
    /// In device pixels.
    pub width: u32,
    /// Vector images are not wider than their size at this scale (its bits);
    /// `None` when the width was chosen in the note.
    pub scale: Option<u32>,
    /// Fonts of texts and code in drawings.
    pub fonts: Option<(String, String)>,
}

fn is_svg(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
}

#[derive(PartialEq, Eq, Hash, Clone)]
struct FormulaKey {
    latex: String,
    /// Bits of the size, which is never NaN.
    em: u32,
    display: bool,
    color: [u32; 4],
}

/// Link target and its folder.
pub type Targets = Vec<(String, String)>;

struct Texture {
    image: Arc<RenderImage>,
    last_frame: u64,
}

#[derive(Default)]
pub struct Media {
    formulas: RefCell<HashMap<FormulaKey, Result<Formula, Rc<str>>>>,
    pictures: RefCell<HashMap<PictureKey, PictureState>>,
    wanted: RefCell<Vec<PictureKey>>,
    textures: RefCell<HashMap<ImageId, Texture>>,
    frame: Cell<u64>,
    links: RefCell<LinkIndex>,
    /// Link target and folder of notes and of all files.
    targets: RefCell<[Rc<Targets>; 2]>,
    /// How often commands in formulas were confirmed.
    math_usage: RefCell<HashMap<String, u32>>,
    /// Families of texts and code in drawings.
    fonts: RefCell<(String, String)>,
    /// Changes when something already laid out may look different.
    generation: Cell<u64>,
}

impl Media {
    pub fn generation(&self) -> u64 {
        self.generation.get()
    }

    pub fn set_links(&self, links: LinkIndex) {
        self.links.replace(links);
        self.generation.set(self.generation.get() + 1);
    }

    pub fn set_fonts(&self, text: &str, code: &str) {
        let fonts = (text.to_owned(), code.to_owned());
        if self.fonts.replace(fonts.clone()) != fonts {
            self.generation.set(self.generation.get() + 1);
        }
    }

    pub fn math_usage(&self) -> std::cell::Ref<'_, HashMap<String, u32>> {
        self.math_usage.borrow()
    }

    pub fn set_math_usage(&self, usage: HashMap<String, u32>) {
        self.math_usage.replace(usage);
    }

    pub fn count_math(&self, name: &str) {
        *self.math_usage.borrow_mut().entry(name.into()).or_default() += 1;
    }

    /// Targets offered in `[[`: (target, folder).
    pub fn set_link_targets(&self, notes: Targets, files: Targets) {
        self.targets.replace([Rc::new(notes), Rc::new(files)]);
    }

    pub fn link_targets(&self, embeds: bool) -> Rc<Targets> {
        self.targets.borrow()[usize::from(embeds)].clone()
    }

    pub fn resolve(&self, target: &str, kind: LinkKind, source: &Path) -> Option<PathBuf> {
        // Alternative text and fragments do not belong to the path.
        let target = target.split('#').next().unwrap_or_default().trim();
        let links = self.links.borrow();
        links.resolve(target, kind, source).map(Path::to_path_buf)
    }

    /// `em` is in device pixels.
    pub fn formula(
        &self,
        latex: &str,
        em: f32,
        display: bool,
        color: Hsla,
    ) -> Result<Formula, Rc<str>> {
        let key = FormulaKey {
            latex: latex.to_owned(),
            em: em.to_bits(),
            display,
            color: [color.h, color.s, color.l, color.a].map(f32::to_bits),
        };
        if let Some(known) = self.formulas.borrow().get(&key) {
            return known.clone();
        }
        let formula = math::render(latex, em, display, color).map_err(Rc::from);
        let mut formulas = self.formulas.borrow_mut();
        // Every key press makes a new one; the visible ones are kept by layouts.
        if formulas.len() >= 2000 {
            formulas.clear();
        }
        formulas.insert(key, formula.clone());
        formula
    }

    /// `width` in device pixels is the largest one that can be used; with a
    /// `scale` smaller pictures keep their size.
    pub fn picture(&self, path: &Path, width: u32, scale: Option<f32>) -> PictureState {
        let is_drawing = file_kind(path) == FileKind::Drawing;
        let is_vector = is_drawing || is_svg(path);
        let mut width = width.max(1);
        if scale.is_some() && !is_vector {
            width = width.next_multiple_of(WIDTH_STEP);
        }
        let key = PictureKey {
            path: path.to_owned(),
            width,
            scale: scale.filter(|_| is_vector).map(f32::to_bits),
            fonts: is_drawing.then(|| self.fonts.borrow().clone()),
        };
        let mut pictures = self.pictures.borrow_mut();
        let known = pictures.get(&key).cloned();
        if let Some(known @ (PictureState::Ready(_) | PictureState::Failed(_))) = known {
            return known;
        }
        if known.is_none() {
            pictures.insert(key.clone(), PictureState::Loading);
            self.wanted.borrow_mut().push(key);
        }
        // Another size is better than nothing.
        pictures
            .iter()
            .find(|(key, state)| key.path == path && matches!(state, PictureState::Ready(_)))
            .map_or(PictureState::Loading, |(_, state)| state.clone())
    }

    /// Pictures that have to be decoded in the background.
    pub fn take_wanted(&self) -> Vec<PictureKey> {
        self.wanted.take()
    }

    pub fn finish(&self, key: PictureKey, result: Result<Picture, String>) {
        let state = match result {
            Ok(picture) => PictureState::Ready(picture),
            Err(error) => PictureState::Failed(error.into()),
        };
        let mut pictures = self.pictures.borrow_mut();
        // Forgotten in the meantime, because the file has changed.
        if let Some(known) = pictures.get_mut(&key) {
            *known = state;
        }
        self.generation.set(self.generation.get() + 1);
    }

    /// The files changed on disk.
    pub fn forget<'a>(&self, paths: impl IntoIterator<Item = &'a Path>) {
        let paths: HashSet<_> = paths.into_iter().collect();
        self.pictures
            .borrow_mut()
            .retain(|key, _| !paths.contains(key.path.as_path()));
        self.generation.set(self.generation.get() + 1);
    }

    /// Has to be called for every image that is painted.
    pub fn painted(&self, image: &Arc<RenderImage>) {
        let last_frame = self.frame.get();
        self.textures
            .borrow_mut()
            .entry(image.id)
            .and_modify(|texture| texture.last_frame = last_frame)
            .or_insert_with(|| Texture {
                image: image.clone(),
                last_frame,
            });
    }

    /// Frees textures that have not been painted for the longest time.
    pub fn end_frame(&self, window: &mut Window) {
        let frame = self.frame.get();
        self.frame.set(frame + 1);
        let mut textures = self.textures.borrow_mut();
        let mut total: usize = textures.values().map(|t| bytes(&t.image)).sum();
        if total <= BUDGET {
            return;
        }
        let mut old: Vec<_> = textures
            .iter()
            .filter(|(_, texture)| texture.last_frame < frame)
            .map(|(id, texture)| (texture.last_frame, *id))
            .collect();
        old.sort_by_key(|(frame, _)| *frame);
        let mut dropped = HashSet::new();
        for (_, id) in old {
            if total <= BUDGET / 2 {
                break;
            }
            if let Some(texture) = textures.remove(&id) {
                total -= bytes(&texture.image);
                // It is painted again from the bitmap if it is still needed.
                let _ = window.drop_image(texture.image);
                dropped.insert(id);
            }
        }
        self.formulas.borrow_mut().retain(
            |_, formula| !matches!(formula, Ok(formula) if dropped.contains(&formula.image.id)),
        );
        self.pictures.borrow_mut().retain(|_, state| {
            !matches!(state, PictureState::Ready(picture) if dropped.contains(&picture.image.id))
        });
    }
}

fn bytes(image: &RenderImage) -> usize {
    let size = image.size(0);
    size.width.0.max(0) as usize * size.height.0.max(0) as usize * 4
}

/// Whole device pixels, the picture is drawn exactly as wide.
pub fn natural_width(width: f32, scale: f32) -> u32 {
    (width * scale).round().max(1.) as u32
}

/// Reads and decodes a picture not wider than `key.width`.
pub fn load(key: &PictureKey) -> Result<Picture, String> {
    let data = std::fs::read(&key.path).map_err(|error| error.to_string())?;
    let scale = key.scale.map(f32::from_bits);
    if file_kind(&key.path) == FileKind::Drawing {
        let text = String::from_utf8(data).map_err(|error| error.to_string())?;
        let scene = drawing::scene::Scene::parse(&text).map_err(|error| error.to_string())?;
        let (text, code) = key.fonts.clone().unwrap_or_default();
        let faces = Faces {
            text: face(&text),
            code: face(&code),
        };
        let svg = drawing::figure::svg(&scene, true, &faces);
        load_svg(svg.as_bytes(), key.width, scale)
    } else if is_svg(&key.path) {
        load_svg(&data, key.width, scale)
    } else {
        load_bitmap(&data, key.width)
    }
}

fn load_bitmap(data: &[u8], max_width: u32) -> Result<Picture, String> {
    use image::ImageDecoder;
    let text = |error: image::ImageError| error.to_string();
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODED);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(text)?;
    let orientation = decoder.orientation().map_err(text)?;
    // Only the first frame of an animation.
    let mut decoded = image::DynamicImage::from_decoder(decoder).map_err(text)?;
    decoded.apply_orientation(orientation);
    let (width, height) = (decoded.width(), decoded.height());
    if width == 0 || height == 0 {
        return Err("prázdný obrázek".into());
    }
    let mut pixels = decoded.into_rgba8();
    if width > max_width {
        let height = (height as u64 * max_width as u64 / width as u64).max(1) as u32;
        pixels = image::imageops::resize(&pixels, max_width, height, FilterType::Triangle);
    }
    // gpui expects BGRA.
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Picture {
        image: Arc::new(RenderImage::new(vec![Frame::new(pixels)])),
        width: width as f32,
        height: height as f32,
    })
}

/// Fonts of the application and of the system. Only names are kept in memory.
static FONTS: LazyLock<Arc<fontdb::Database>> = LazyLock::new(|| {
    let mut fonts = fontdb::Database::new();
    for data in crate::assets::font_files() {
        fonts.load_font_data(data.to_vec());
    }
    fonts.load_system_fonts();
    fonts.set_sans_serif_family("Inter");
    fonts.set_serif_family("Inter");
    fonts.set_monospace_family("JetBrains Mono");
    Arc::new(fonts)
});

/// Metrics of a font, those of Inter when it is not installed.
fn face(family: &str) -> Face {
    let query = fontdb::Query {
        families: &[fontdb::Family::Name(family)],
        ..Default::default()
    };
    let metrics = FONTS.query(&query).and_then(|id| {
        FONTS.with_face_data(id, |data, index| {
            let face = ttf_parser::Face::parse(data, index).ok()?;
            let unit = f64::from(face.units_per_em());
            let (above, below) = (face.ascender(), face.descender());
            Some((f64::from(above) / unit, -f64::from(below) / unit))
        })?
    });
    let (ascent, descent) = metrics.unwrap_or((0.969, 0.242));
    Face {
        family: family.into(),
        ascent,
        descent,
    }
}

/// Emoji are taken from a font with colors, other fonts have only outlines.
fn fallback(c: char, used: &[fontdb::ID], fonts: &mut Arc<fontdb::Database>) -> Option<fontdb::ID> {
    let emoji = fonts.faces().filter(|face| {
        let mut names = face.families.iter();
        names.any(|(name, _)| name.contains("Emoji")) && !used.contains(&face.id)
    });
    let emoji = emoji.map(|face| face.id).find(|id| has_char(fonts, *id, c));
    let is_symbol = !c.is_alphanumeric() && !c.is_ascii();
    emoji
        .filter(|_| is_symbol)
        .or_else(|| usvg::FontResolver::default_fallback_selector()(c, used, fonts))
}

fn has_char(fonts: &fontdb::Database, id: fontdb::ID, c: char) -> bool {
    let found = fonts.with_face_data(id, |data, index| {
        let face = ttf_parser::Face::parse(data, index).ok()?;
        face.glyph_index(c)
    });
    found.flatten().is_some()
}

fn load_svg(data: &[u8], max_width: u32, scale: Option<f32>) -> Result<Picture, String> {
    let options = usvg::Options {
        font_family: "Inter".into(),
        // Nothing outside of the file is read.
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        fontdb: FONTS.clone(),
        font_resolver: usvg::FontResolver {
            select_fallback: Box::new(fallback),
            ..Default::default()
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(data, &options).map_err(|error| error.to_string())?;
    let size = tree.size();
    let natural = scale.map(|scale| natural_width(size.width(), scale));
    let max_width = natural.map_or(max_width, |width| width.min(max_width));
    let scale = max_width as f32 / size.width();
    let height = (size.height() * scale).ceil() as u32;
    if height > MAX_SIDE {
        return Err("obrázek je moc vysoký".into());
    }
    let mut pixmap = tiny_skia::Pixmap::new(max_width, height.max(1)).ok_or("prázdný obrázek")?;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let mut bgra = Vec::with_capacity(pixmap.data().len());
    for pixel in pixmap.pixels() {
        let c = pixel.demultiply();
        bgra.extend([c.blue(), c.green(), c.red(), c.alpha()]);
    }
    let pixels = RgbaImage::from_raw(max_width, height.max(1), bgra).ok_or("prázdný obrázek")?;
    Ok(Picture {
        image: Arc::new(RenderImage::new(vec![Frame::new(pixels)])),
        width: size.width(),
        height: size.height(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawings_are_on_white_paper() {
        let empty = drawing::format::empty_file();
        let picture = load_file("a.excalidraw.md", empty.as_bytes(), 64).unwrap();
        assert_eq!(picture.image.as_bytes(0).unwrap()[..4], [255; 4]);
    }

    fn load_file(name: &str, data: &[u8], width: u32) -> Result<Picture, String> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        load(&PictureKey {
            path,
            width,
            scale: None,
            fonts: None,
        })
    }

    #[test]
    fn every_format() {
        let red = RgbaImage::from_pixel(40, 20, image::Rgba([255, 0, 0, 255]));
        let red = image::DynamicImage::from(red);
        for (name, format) in [
            ("a.png", image::ImageFormat::Png),
            ("a.jpg", image::ImageFormat::Jpeg),
            ("a.webp", image::ImageFormat::WebP),
            ("a.gif", image::ImageFormat::Gif),
        ] {
            let mut data = std::io::Cursor::new(Vec::new());
            let source = match format {
                image::ImageFormat::Jpeg => red.to_rgb8().into(),
                _ => red.clone(),
            };
            source.write_to(&mut data, format).unwrap();
            let picture = load_file(name, data.get_ref(), 10).unwrap();
            assert_eq!((picture.width, picture.height), (40., 20.), "{name}");
            assert_eq!(picture.image.size(0).width.0, 10);
            let pixel = &picture.image.as_bytes(0).unwrap()[..4];
            assert!(pixel[2] > 240 && pixel[0] < 20, "{name}: {pixel:?}");
        }
    }

    #[test]
    fn svg_is_sharp_and_bad_files_are_errors() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="#f00"/></svg>"##;
        let picture = load_file("a.svg", svg.as_bytes(), 512).unwrap();
        assert_eq!(picture.image.size(0).width.0, 512);
        assert_eq!((picture.width, picture.height), (20., 10.));
        // Without a chosen width the picture has as many pixels as it needs.
        let picture = load_svg(svg.as_bytes(), 512, Some(1.5)).unwrap();
        assert_eq!(picture.image.size(0).width.0, 30);
        assert!(load_file("a.png", b"nic", 10).is_err());
        assert!(load_file("a.svg", b"<svg", 10).is_err());
    }
}
