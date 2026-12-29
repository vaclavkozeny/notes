//! Formulas: LaTeX -> RaTeX display list -> SVG outlines -> bitmap in device
//! pixels, so they are sharp at any scale.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use gpui::{Hsla, RenderImage, Rgba};
use image::{Frame, RgbaImage};
use ratex_layout::{LayoutOptions, layout, to_display_list};
use ratex_types::{color::Color, math_style::MathStyle};
use resvg::{tiny_skia, usvg};

/// Transparent border so antialiased edges are not cut off, in device pixels.
const PAD: u32 = 2;

/// All sizes are whole device pixels, so the bitmap is never resampled.
#[derive(Clone)]
pub struct Formula {
    pub image: Arc<RenderImage>,
    pub width: u32,
    /// Distance from the top edge of the bitmap to the baseline.
    pub ascent: u32,
    pub descent: u32,
}

/// `em` is the font size in device pixels.
pub fn render(latex: &str, em: f32, display: bool, color: Hsla) -> Result<Formula, String> {
    catch_unwind(AssertUnwindSafe(|| {
        render_inner(latex, em, display, color.into())
    }))
    .unwrap_or_else(|_| Err("RaTeX panicked".into()))
}

fn render_inner(latex: &str, em: f32, display: bool, color: Rgba) -> Result<Formula, String> {
    let nodes = ratex_parser::parse(latex).map_err(|e| e.to_string())?;
    let options = LayoutOptions {
        style: if display {
            MathStyle::Display
        } else {
            MathStyle::Text
        },
        color: Color::rgb(color.r, color.g, color.b),
        ..Default::default()
    };
    let list = to_display_list(&layout(&nodes, &options));
    let svg = ratex_svg::render_to_svg(
        &list,
        &ratex_svg::SvgOptions {
            font_size: em as f64,
            padding: PAD as f64,
            stroke_width: em as f64 * 0.04,
            embed_glyphs: true,
            ..Default::default()
        },
    );
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).map_err(|e| e.to_string())?;

    // Shift the drawing down so the baseline lands exactly on a pixel edge.
    let height = list.height as f32 * em;
    let ascent = height.ceil() as u32 + PAD;
    let descent = (list.depth as f32 * em).ceil() as u32 + PAD;
    let width = (list.width as f32 * em).ceil() as u32 + 2 * PAD;
    let mut pixmap = tiny_skia::Pixmap::new(width, ascent + descent).ok_or("formula too large")?;
    // The SVG states its size in `pt`, which usvg converts to px; undo that.
    let unscale = (list.width as f32 * em + 2. * PAD as f32) / tree.size().width();
    let shift = tiny_skia::Transform::from_scale(unscale, unscale)
        .post_translate(0., height.ceil() - height);
    resvg::render(&tree, shift, &mut pixmap.as_mut());

    // gpui expects straight-alpha BGRA.
    let mut bgra = Vec::with_capacity(pixmap.data().len());
    for pixel in pixmap.pixels() {
        let c = pixel.demultiply();
        bgra.extend([c.blue(), c.green(), c.red(), c.alpha()]);
    }
    let buffer = RgbaImage::from_raw(width, ascent + descent, bgra).ok_or("bad bitmap size")?;
    Ok(Formula {
        image: Arc::new(RenderImage::new(vec![Frame::new(buffer)])),
        width,
        ascent,
        descent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink_rows(latex: &str) -> (Formula, usize, usize) {
        let formula = render(latex, 40., false, gpui::white()).unwrap();
        let rows: Vec<usize> = formula
            .image
            .as_bytes(0)
            .unwrap()
            .chunks(formula.width as usize * 4)
            .enumerate()
            .filter(|(_, row)| row.iter().skip(3).step_by(4).any(|a| *a > 128))
            .map(|(y, _)| y)
            .collect();
        let (first, last) = (rows[0], rows[rows.len() - 1]);
        (formula, first, last)
    }

    /// A flat-bottomed letter must end exactly on the reported baseline.
    #[test]
    fn baseline_is_exact() {
        for latex in ["\\mathrm{H}", "\\mathrm{H}^2", "\\mathrm{x}"] {
            let (formula, _, last) = ink_rows(latex);
            assert_eq!(last as u32 + 1, formula.ascent, "{latex}");
        }
        let (formula, _, last) = ink_rows("\\frac{1}{2}");
        assert!(last as u32 > formula.ascent, "a fraction reaches below");
    }

    #[test]
    fn invalid_latex_is_an_error() {
        assert!(render("\\frac{1", 16., false, gpui::black()).is_err());
        assert!(render("\\nonexistent", 16., false, gpui::black()).is_err());
    }

    /// Formulas are drawn on the UI thread, so that they never blink.
    #[test]
    fn typical_formulas_are_fast() {
        let formulas = [
            r"x_1^2",
            r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
            r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}",
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            r"\sum_{n=1}^{\infty} \frac{1}{n^2} = \frac{\pi^2}{6}",
        ];
        render("x", 20., false, gpui::white()).unwrap();
        let start = std::time::Instant::now();
        for latex in formulas {
            render(latex, 20., true, gpui::white()).unwrap();
        }
        let average = start.elapsed() / formulas.len() as u32;
        eprintln!("average formula: {average:?}");
        assert!(average.as_millis() < 50);
    }
}
