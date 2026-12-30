//! Luigi Art's canvas surface in the compositor: the paper colour and tooth under the paint.
//!
//! Two places read it, both only when `Document::canvas_surface` changes the canvas:
//! * the root backdrop (`multichannel::backdrop_with`) is the paper itself, so a document without an opaque
//!   Background layer shows (and exports) its paper;
//! * the document's Background layer takes the paper where it is still blank (white): the multiply fades out as a
//!   pixel gets darker or more saturated, so paint made directly on the Background keeps its own colour while the
//!   usual white Background shows the paper colour and tooth. Paint on higher layers composites over it as usual,
//!   and a thin or transparent stroke lets the tooth show through.
//!
//! Nothing is written to any layer: changing the surface changes the view and the export, never the pixels.

use super::ctx::Ctx;
use super::{Buffer, Layer, Rect};
use labsgraphics_doc::CanvasSurface;

/// Fill `buf` with the opaque paper.
pub(crate) fn fill_paper(buf: &mut Buffer, s: &CanvasSurface) {
    let w = buf.rect.width() as usize;
    if w == 0 {
        return;
    }
    let (x0, y0) = (buf.rect.x0, buf.rect.y0);
    for (ry, row) in buf.px.chunks_exact_mut(w).enumerate() {
        let y = y0 + ry as i32;
        for (rx, p) in row.iter_mut().enumerate() {
            let c = s.paper_at(x0 + rx as i32, y);
            *p = [c[0], c[1], c[2], 1.0];
        }
    }
}

/// The surface to tint `layer` with: only the document's Background layer, and only when the paper shows.
pub(crate) fn tint_of(layer: &Layer, cx: &Ctx) -> Option<CanvasSurface> {
    let doc = cx.doc?;
    (doc.canvas_surface.affects_canvas() && doc.is_background(layer.id)).then(|| doc.canvas_surface.clamped())
}

/// How much of the paper a Background pixel takes: 1 for blank white, 0 once it is clearly painted (its darkest
/// channel is below 85 %), smooth in between, so paint on the Background keeps its own colour.
fn blank_weight(p: &[f32; 4]) -> f32 {
    let m = p[0].min(p[1]).min(p[2]);
    let t = ((m - 0.85) / 0.15).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Multiply the colour of every blank (white) non-transparent pixel of `row` (straight RGBA starting at `(x0, y)`)
/// by the paper; painted pixels keep their colour.
pub(crate) fn tint_row(s: &CanvasSurface, row: &mut [[f32; 4]], x0: i32, y: i32) {
    for (i, p) in row.iter_mut().enumerate() {
        if p[3] <= 0.0 {
            continue;
        }
        let k = blank_weight(p);
        if k <= 0.0 {
            continue;
        }
        let c = s.paper_at(x0 + i as i32, y);
        for ch in 0..3 {
            p[ch] += (p[ch] * c[ch] - p[ch]) * k;
        }
    }
}

/// [`tint_row`] over a whole `rect` of straight RGBA.
pub(crate) fn tint_rect(s: &CanvasSurface, px: &mut [[f32; 4]], rect: Rect) {
    let w = rect.width() as usize;
    if w == 0 {
        return;
    }
    for (ry, row) in px.chunks_exact_mut(w).enumerate() {
        tint_row(s, row, rect.x0, rect.y0 + ry as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use labsgraphics_doc::{CanvasTexture, Document, Size};
    use labsgraphics_color::{ColorMode, SampleType, Color};

    fn doc(surface: CanvasSurface) -> Document {
        let mut d = Document::with_background("t", Size::new(48, 48), ColorMode::Rgb, SampleType::U8, Color::WHITE);
        d.canvas_surface = surface;
        d
    }

    fn rough() -> CanvasSurface {
        CanvasSurface { texture: CanvasTexture::RoughCanvas, color: Some([240, 225, 190]), scale: 100.0 }
    }

    #[test]
    fn default_surface_leaves_the_render_exactly_as_before() {
        let plain = crate::render(&doc(CanvasSurface::default()), Rect::new(0, 0, 48, 48));
        assert!(plain.px.iter().all(|p| *p == [1.0, 1.0, 1.0, 1.0]));
    }

    #[test]
    fn the_background_layer_shows_the_paper_colour_and_tooth() {
        let b = crate::render(&doc(rough()), Rect::new(0, 0, 48, 48));
        let first = b.px[0];
        assert!(first[0] > first[2], "paper colour is warm: {first:?}");
        let (lo, hi) = b.px.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[0]), h.max(p[0])));
        assert!(hi - lo > 0.02, "the tooth shows on the canvas ({lo}..{hi})");
    }

    #[test]
    fn a_document_without_a_background_layer_shows_the_paper_under_transparent_layers() {
        let mut d = doc(rough());
        d.layers = Default::default();
        let b = crate::render(&d, Rect::new(0, 0, 16, 16));
        assert!(b.px.iter().all(|p| p[3] == 1.0), "the paper is opaque");
        assert!(b.px.iter().any(|p| (p[0] - b.px[0][0]).abs() > 1e-4), "and textured");
    }

    #[test]
    fn paint_stays_over_the_paper_and_the_tooth_shows_through_translucent_paint() {
        let mut d = doc(rough());
        let mut l = labsgraphics_doc::Layer::raster("paint", d.pixel_format());
        l.surface_mut().unwrap().fill_rect(Rect::new(8, 8, 40, 40), &labsgraphics_raster::from_rgba(&d.pixel_format(), [0.1, 0.2, 0.8, 0.5]));
        d.layers.push(l);
        let b = crate::render(&d, Rect::new(0, 0, 48, 48));
        let inside: Vec<_> = (8..40).map(|x| b.get(x, 20)).collect();
        assert!(inside.iter().all(|p| p[2] > p[0]), "the blue paint is over the paper");
        let (lo, hi) = inside.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[0]), h.max(p[0])));
        assert!(hi - lo > 0.005, "paper texture remains visible under the stroke ({lo}..{hi})");
    }

    #[test]
    fn rendering_in_tiles_gives_the_same_paper() {
        let d = doc(rough());
        let whole = crate::render_tiled(&d, Rect::new(0, 0, 48, 48), 1 << 20);
        let tiled = crate::render_tiled(&d, Rect::new(0, 0, 48, 48), 16);
        assert_eq!(whole.px, tiled.px, "the paper depends on the pixel position, not on the tile");
    }

    #[test]
    fn paint_made_on_the_background_keeps_its_colour() {
        let s = rough();
        let mut row = vec![[0.1, 0.2, 0.8, 1.0]; 8];
        tint_row(&s, &mut row, 0, 0);
        assert!(row.iter().all(|p| *p == [0.1, 0.2, 0.8, 1.0]), "painted pixels are not tinted by the paper");
        let mut blank = vec![[1.0, 1.0, 1.0, 1.0]; 8];
        tint_row(&s, &mut blank, 0, 0);
        assert!(blank.iter().all(|p| p[0] > p[2]), "blank pixels take the paper colour");
    }

    #[test]
    fn the_stored_pixels_are_never_changed() {
        let d = doc(rough());
        let before = d.layers[0].surface().unwrap().rgba(3, 3);
        let _ = crate::render(&d, Rect::new(0, 0, 48, 48));
        assert_eq!(d.layers[0].surface().unwrap().rgba(3, 3), before);
    }
}
