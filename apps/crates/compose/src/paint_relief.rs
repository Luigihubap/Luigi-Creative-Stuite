//! Stage 2 (paint thickness): lights a raster layer's paint relief when the canvas is drawn.
//!
//! The layer's colour is read as it is stored and only then shaded from its thickness
//! (`Layer::paint_height`) with the document's [`labsgraphics_doc::PaintLight`], so the stored
//! colour is never altered and changing the light or the relief changes nothing but the view.

use super::ctx::Ctx;
use super::{Layer, LayerContent, Rect};
use labsgraphics_paint::impasto::{Lighting, light_region, light_row};

/// What the GPU compositor needs to light paint thickness exactly as [`Relief`] does: the unit vector towards the
/// light and the relief strength (already clamped, 1 = full-thickness paint). `None` for a flat light, where the CPU
/// compositor lights nothing either.
pub struct ReliefParams {
    pub light_vector: [f32; 3],
    pub relief: f32,
}

/// The relief lighting of `doc` (see [`ReliefParams`]).
pub fn relief_params(doc: &labsgraphics_doc::Document) -> Option<ReliefParams> {
    let light = doc.paint_light.clamped();
    let light = Lighting { azimuth_deg: light.azimuth, elevation_deg: light.elevation, relief: light.relief / 100.0 };
    (light.relief > 0.0).then(|| ReliefParams { light_vector: labsgraphics_paint::impasto::light_vector(&light), relief: light.relief.clamp(0.0, 4.0) })
}

/// The thickness over one render rectangle, read once and lit row by row.
pub(crate) struct Relief {
    /// The thickness over the rectangle grown by 1 px on every side (the slope needs neighbours).
    heights: Vec<f32>,
    light: Lighting,
}

impl Relief {
    /// The relief of `layer` over `rect`: `None` for a layer without thickness there (the common
    /// case, which costs a field check), for a flat light, or when no thickness lies in `rect`.
    pub(crate) fn of(layer: &Layer, rect: Rect, cx: &Ctx) -> Option<Relief> {
        let height = layer.paint_height.as_ref()?;
        if !matches!(layer.content, LayerContent::Raster(_)) || rect.is_empty() {
            return None;
        }
        let light = cx.doc.map_or_else(labsgraphics_doc::PaintLight::default, |d| d.paint_light.clamped());
        let light = Lighting { azimuth_deg: light.azimuth, elevation_deg: light.elevation, relief: light.relief / 100.0 };
        let grown = rect.inflate(1);
        if light.relief <= 0.0 || !height.has_tiles_in(grown) {
            return None;
        }
        let mut heights = Vec::new();
        height.read_region_into(grown, &mut heights);
        // Luigi Art: the paper's tooth lifts and sinks the paint where there is paint, so Impasto relief follows the
        // paper as well as the paint's own thickness. A flat paper (Plain White) changes nothing.
        if let Some(doc) = cx.doc {
            let paper = doc.canvas_surface.clamped();
            let strength = paper.texture_strength();
            if strength > 0.0 {
                let gw = (grown.width() as usize).max(1);
                for (i, h) in heights.iter_mut().enumerate() {
                    if *h > 0.0 {
                        let (x, y) = (grown.x0 + (i % gw) as i32, grown.y0 + (i / gw) as i32);
                        *h = (*h + (paper.height(x, y) - 0.5) * 0.15 * strength * h.min(1.0)).max(0.0);
                    }
                }
            }
        }
        Some(Relief { heights, light })
    }

    /// Light every row of `px` (the layer's straight RGBA over the rectangle, `w` wide).
    pub(crate) fn light_rows(&self, px: &mut [[f32; 4]], w: usize) {
        light_region(px, w, &self.heights, &self.light);
    }

    /// Light row `y` (0-based from the rectangle's top) of the layer's straight RGBA.
    pub(crate) fn light_row(&self, row: &mut [[f32; 4]], y: usize) {
        light_row(row, y, &self.heights, &self.light);
    }
}
