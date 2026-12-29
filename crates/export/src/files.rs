//! Images, drawings and formulas turned into files that Typst can include.
//! Everything is checked here, one bad image must not stop the export.

use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use drawing::figure::{Face, Faces, svg};
use drawing::scene::Scene;
use image::{ImageDecoder, ImageFormat, ImageReader};
use notes_core::vault::{FileKind, file_kind};
use ratex_layout::{LayoutOptions, layout, to_display_list};
use ratex_types::math_style::MathStyle;
use resvg::usvg;

/// The same proportion to the text as in the editor.
const MATH_SCALE: f64 = 1.15;
/// CSS pixels to points.
pub const PX: f64 = 0.75;
const MAX_SIDE: u32 = 16_384;

pub struct Picture {
    pub data: Vec<u8>,
    pub extension: &'static str,
    /// In CSS pixels.
    pub width: f64,
    pub height: f64,
}

pub fn picture(path: &Path, font: &str, code_font: &str) -> Result<Picture, String> {
    let data = std::fs::read(path).map_err(|error| error.to_string())?;
    let is_svg = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"));
    if file_kind(path) == FileKind::Drawing {
        let text = String::from_utf8(data).map_err(|error| error.to_string())?;
        let scene = Scene::parse(&text).map_err(|error| error.to_string())?;
        // Metrics of the fonts that come with the application.
        let face = |family: &str, ascent, descent| Face {
            family: family.into(),
            ascent,
            descent,
        };
        let faces = Faces {
            text: face(font, 0.969, 0.242),
            code: face(code_font, 1.02, 0.3),
        };
        return vector(svg(&scene, false, &faces).into_bytes());
    }
    if is_svg { vector(data) } else { bitmap(data) }
}

fn vector(data: Vec<u8>) -> Result<Picture, String> {
    let tree = usvg::Tree::from_data(&data, &usvg::Options::default());
    let size = tree.map_err(|error| error.to_string())?.size();
    Ok(Picture {
        data,
        extension: "svg",
        width: size.width().into(),
        height: size.height().into(),
    })
}

fn bitmap(data: Vec<u8>) -> Result<Picture, String> {
    let text = |_: image::ImageError| "poškozený nebo nepodporovaný obrázek".to_owned();
    let mut reader = ImageReader::new(Cursor::new(&data))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let extension = match reader.format() {
        Some(ImageFormat::Png) => "png",
        Some(ImageFormat::Jpeg) => "jpg",
        Some(ImageFormat::WebP) => "webp",
        Some(ImageFormat::Gif) => "gif",
        _ => return Err("neznámý formát obrázku".into()),
    };
    let mut decoder = reader.into_decoder().map_err(text)?;
    let orientation = decoder.orientation().map_err(text)?;
    // Damaged data show only when everything is decoded.
    let mut decoded = image::DynamicImage::from_decoder(decoder).map_err(text)?;
    decoded.apply_orientation(orientation);
    let (width, height) = (decoded.width().into(), decoded.height().into());
    Ok(Picture {
        data,
        extension,
        width,
        height,
    })
}

/// Sizes are multiples of the font size around.
pub struct Formula {
    pub svg: String,
    pub width: f64,
    /// Of the whole picture.
    pub height: f64,
    /// How far it reaches under the baseline.
    pub depth: f64,
}

pub fn formula(latex: &str, display: bool) -> Result<Formula, String> {
    catch_unwind(AssertUnwindSafe(|| formula_inner(latex, display)))
        .unwrap_or_else(|_| Err("vzorec nejde vysázet".into()))
}

fn formula_inner(latex: &str, display: bool) -> Result<Formula, String> {
    const EM: f64 = 40.;
    // Letters may reach a bit out of their boxes.
    const PAD: f64 = 2.;
    let nodes = ratex_parser::parse(latex).map_err(|error| czech(&error.to_string()))?;
    let style = if display {
        MathStyle::Display
    } else {
        MathStyle::Text
    };
    let list = to_display_list(&layout(
        &nodes,
        &LayoutOptions {
            style,
            ..Default::default()
        },
    ));
    let svg = ratex_svg::render_to_svg(
        &list,
        &ratex_svg::SvgOptions {
            font_size: EM,
            padding: PAD,
            stroke_width: EM * 0.04,
            embed_glyphs: true,
            ..Default::default()
        },
    );
    usvg::Tree::from_str(&svg, &usvg::Options::default()).map_err(|error| error.to_string())?;
    let em = |length: f64| (length + PAD / EM) * MATH_SCALE;
    Ok(Formula {
        svg,
        width: em(list.width + PAD / EM),
        height: em(list.height + list.depth + PAD / EM),
        depth: em(list.depth),
    })
}

/// The usual mistakes, the rest stays as the parser says it.
fn czech(error: &str) -> String {
    match error.split_once("Undefined control sequence: ") {
        Some((_, name)) => format!("neznámý příkaz {name}"),
        None => format!("chyba v zápisu ({error})"),
    }
}
