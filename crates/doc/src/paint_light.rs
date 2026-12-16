//! Stage 2 (paint thickness): the document's lighting of paint relief.
//!
//! The thickness itself lives beside each layer's colour (`Layer::paint_height`, a 16-bit gray
//! surface); this is only how the compositor lights it. Changing it never touches pixels.

use labsgraphics_color::{ColorMode, PixelFormat, SampleType};
use serde::{Deserialize, Serialize};

/// The format of a layer's paint thickness: one gray 16-bit sample per pixel. Must match
/// `labsgraphics_paint::impasto::height_format` (a test in engine-paint checks they agree).
pub fn paint_height_format() -> PixelFormat {
    PixelFormat { mode: ColorMode::Grayscale, sample: SampleType::U16, alpha: false }
}

/// Where the light on the paint comes from and how deep the relief looks.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, craft_ui_macros::PlainData)]
pub struct PaintLight {
    /// Degrees anticlockwise from the right on screen (135 = upper left).
    pub azimuth: f32,
    /// Light height above the canvas in degrees (90 = straight on: no shading).
    pub elevation: f32,
    /// Relief strength in percent (100 = default depth, 0 = flat).
    pub relief: f32,
}

impl Default for PaintLight {
    fn default() -> Self {
        PaintLight { azimuth: 135.0, elevation: 50.0, relief: 100.0 }
    }
}

impl PaintLight {
    pub fn is_default(&self) -> bool {
        *self == PaintLight::default()
    }

    /// The same light with every value brought into its range (a damaged or scripted value
    /// can't reach the compositor).
    pub fn clamped(self) -> PaintLight {
        let fin = |v: f32, d: f32| if v.is_finite() { v } else { d };
        PaintLight {
            azimuth: fin(self.azimuth, 135.0).rem_euclid(360.0),
            elevation: fin(self.elevation, 50.0).clamp(5.0, 90.0),
            relief: fin(self.relief, 100.0).clamp(0.0, 400.0),
        }
    }
}
