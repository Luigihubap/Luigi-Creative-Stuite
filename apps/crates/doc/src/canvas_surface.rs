//! Luigi Art's canvas surface: the paper the painting sits on (texture, colour, scale).
//!
//! It lives on the document (like [`crate::PaintLight`]) so it is saved with the project and is its own
//! history step. The compositor draws it under the layers and the brush grain follows the same texture, so
//! strokes and paper agree. Everything here is deterministic: the same texture, scale and position always
//! give the same height, which is what the dialog thumbnails, the canvas and the tests all read.

use serde::{Deserialize, Serialize};

/// The paper surfaces a canvas can have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, craft_ui_macros::PlainData)]
#[serde(rename_all = "camelCase")]
pub enum CanvasTexture {
    Watercolor,
    RoughCanvas,
    ColdPressed,
    HotPressed,
    Handmade,
    Washi,
    SmoothPaper,
    /// No tooth at all (the existing behaviour).
    #[default]
    PlainWhite,
}

impl CanvasTexture {
    pub const ALL: [CanvasTexture; 8] = [
        CanvasTexture::Watercolor,
        CanvasTexture::RoughCanvas,
        CanvasTexture::ColdPressed,
        CanvasTexture::HotPressed,
        CanvasTexture::Handmade,
        CanvasTexture::Washi,
        CanvasTexture::SmoothPaper,
        CanvasTexture::PlainWhite,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CanvasTexture::Watercolor => "Watercolor",
            CanvasTexture::RoughCanvas => "Rough Canvas",
            CanvasTexture::ColdPressed => "Cold Pressed",
            CanvasTexture::HotPressed => "Hot Pressed",
            CanvasTexture::Handmade => "Handmade Paper",
            CanvasTexture::Washi => "Washi",
            CanvasTexture::SmoothPaper => "Smooth Paper",
            CanvasTexture::PlainWhite => "Plain White",
        }
    }

    /// The stable name used by the `paint.setCanvasSurface` command.
    pub fn id(self) -> &'static str {
        match self {
            CanvasTexture::Watercolor => "watercolor",
            CanvasTexture::RoughCanvas => "roughCanvas",
            CanvasTexture::ColdPressed => "coldPressed",
            CanvasTexture::HotPressed => "hotPressed",
            CanvasTexture::Handmade => "handmade",
            CanvasTexture::Washi => "washi",
            CanvasTexture::SmoothPaper => "smoothPaper",
            CanvasTexture::PlainWhite => "plainWhite",
        }
    }

    pub fn from_id(s: &str) -> Option<CanvasTexture> {
        CanvasTexture::ALL.into_iter().find(|t| t.id() == s)
    }

    /// How strongly the tooth shows (0 = flat).
    fn strength(self) -> f32 {
        match self {
            CanvasTexture::PlainWhite => 0.0,
            CanvasTexture::SmoothPaper => 0.12,
            CanvasTexture::HotPressed => 0.22,
            CanvasTexture::ColdPressed => 0.5,
            CanvasTexture::Handmade => 0.6,
            CanvasTexture::Washi => 0.45,
            CanvasTexture::Watercolor => 0.75,
            CanvasTexture::RoughCanvas => 0.8,
        }
    }
}

/// Scale limits in percent (100 = the texture's natural size).
pub const SCALE_MIN: f32 = 10.0;
pub const SCALE_MAX: f32 = 400.0;

/// The canvas texture, colour and scale of a document.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, craft_ui_macros::PlainData)]
pub struct CanvasSurface {
    pub texture: CanvasTexture,
    /// Paper colour (sRGB); `None` is the default (white).
    pub color: Option<[u8; 3]>,
    /// Texture scale in percent, [`SCALE_MIN`]..=[`SCALE_MAX`].
    pub scale: f32,
}

impl Default for CanvasSurface {
    fn default() -> Self {
        CanvasSurface { texture: CanvasTexture::PlainWhite, color: None, scale: 100.0 }
    }
}

impl CanvasSurface {
    pub fn is_default(&self) -> bool {
        *self == CanvasSurface::default()
    }

    /// Whether the paper changes anything on screen (texture or colour). A bare scale change on plain
    /// white does not, so such a document stays on the fast path.
    pub fn affects_canvas(&self) -> bool {
        self.texture != CanvasTexture::PlainWhite || self.color.is_some_and(|c| c != [255, 255, 255])
    }

    /// The same surface with every value in range (a damaged or scripted value can't reach the compositor).
    pub fn clamped(self) -> CanvasSurface {
        let scale = if self.scale.is_finite() { self.scale.clamp(SCALE_MIN, SCALE_MAX) } else { 100.0 };
        CanvasSurface { scale, ..self }
    }

    /// How strongly the texture's tooth shows (0 = flat, 1 = deepest).
    pub fn texture_strength(&self) -> f32 {
        self.texture.strength()
    }

    /// The paper colour as 0..1 RGB.
    pub fn rgb(&self) -> [f32; 3] {
        let c = self.color.unwrap_or([255, 255, 255]);
        [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0]
    }

    /// Paper height at pixel `(x, y)`, 0..1, 0.5 for a flat texture.
    pub fn height(&self, x: i32, y: i32) -> f32 {
        height(self.texture, x as f32, y as f32, self.clamped().scale / 100.0)
    }

    /// The factor the paper's tooth gives the colour at `(x, y)` (about 1; light from the upper left): the
    /// slope of the surface lights it, and the pits take a little more pigment than the peaks.
    pub fn shade(&self, x: i32, y: i32) -> f32 {
        let s = self.texture.strength();
        if s <= 0.0 {
            return 1.0;
        }
        let slope = self.height(x - 1, y - 1) - self.height(x + 1, y + 1);
        let tone = self.height(x, y) - 0.5;
        (1.0 + slope * 0.5 * s + tone * 0.12 * s).clamp(0.6, 1.25)
    }

    /// The paper colour with its tooth at `(x, y)`.
    pub fn paper_at(&self, x: i32, y: i32) -> [f32; 3] {
        let (c, k) = (self.rgb(), self.shade(x, y));
        [(c[0] * k).clamp(0.0, 1.0), (c[1] * k).clamp(0.0, 1.0), (c[2] * k).clamp(0.0, 1.0)]
    }
}

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 65535.0
}

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (x - xi, y - yi);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (xi, yi) = (xi as i32, yi as i32);
    let a = hash(xi, yi, seed) * (1.0 - sx) + hash(xi + 1, yi, seed) * sx;
    let b = hash(xi, yi + 1, seed) * (1.0 - sx) + hash(xi + 1, yi + 1, seed) * sx;
    a * (1.0 - sy) + b * sy
}

/// Fractal noise 0..1 at `freq` cells per pixel.
fn fbm(x: f32, y: f32, freq: f32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut norm, mut f) = (0.0, 1.0, 0.0, freq);
    for o in 0..octaves {
        sum += value_noise(x * f, y * f, seed.wrapping_add(o * 101)) * amp;
        norm += amp;
        amp *= 0.5;
        f *= 2.0;
    }
    sum / norm
}

/// The height of `texture` at `(x, y)` for a scale factor (1 = natural size), 0..1.
fn height(texture: CanvasTexture, x: f32, y: f32, scale: f32) -> f32 {
    let (u, v) = (x / scale, y / scale);
    match texture {
        CanvasTexture::PlainWhite => 0.5,
        CanvasTexture::SmoothPaper => fbm(u, v, 0.6, 2, 11),
        CanvasTexture::HotPressed => fbm(u, v, 0.35, 3, 23),
        CanvasTexture::ColdPressed => fbm(u, v, 0.18, 4, 37),
        CanvasTexture::Watercolor => fbm(u, v, 0.09, 4, 53),
        CanvasTexture::Handmade => {
            let fibres = fbm(u * 0.6 + v * 0.2, v * 0.6 - u * 0.2, 0.35, 2, 71);
            0.6 * fbm(u, v, 0.12, 4, 67) + 0.4 * fibres
        }
        CanvasTexture::Washi => {
            // Long fibres: noise stretched along one direction.
            let (a, b) = (u * 0.9 + v * 0.45, v * 0.9 - u * 0.45);
            0.65 * fbm(a * 0.12, b, 0.5, 3, 89) + 0.35 * fbm(u, v, 0.2, 2, 97)
        }
        CanvasTexture::RoughCanvas => {
            // Woven threads (a thread every ~6 px) over a little noise.
            let period = 6.0;
            let warp = (u * std::f32::consts::TAU / period).sin();
            let weft = (v * std::f32::consts::TAU / period).sin();
            let weave = 0.5 + 0.25 * warp * weft + 0.12 * (warp + weft);
            0.75 * weave + 0.25 * fbm(u, v, 0.3, 3, 113)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surface(t: CanvasTexture) -> CanvasSurface {
        CanvasSurface { texture: t, color: None, scale: 100.0 }
    }

    #[test]
    fn default_is_plain_white_and_changes_nothing() {
        let d = CanvasSurface::default();
        assert!(d.is_default() && !d.affects_canvas());
        assert_eq!(d.shade(5, 9), 1.0);
        assert_eq!(d.paper_at(5, 9), [1.0, 1.0, 1.0]);
        assert!(!CanvasSurface { scale: 250.0, ..d }.affects_canvas(), "a bare scale on plain white changes nothing");
    }

    #[test]
    fn every_textured_surface_varies_and_stays_in_range() {
        for t in CanvasTexture::ALL.into_iter().filter(|t| *t != CanvasTexture::PlainWhite) {
            let s = surface(t);
            assert!(s.affects_canvas(), "{t:?}");
            let vals: Vec<f32> = (0..64).flat_map(|y| (0..64).map(move |x| (x, y))).map(|(x, y)| s.shade(x, y)).collect();
            let (lo, hi) = vals.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
            assert!(hi - lo > 0.01, "{t:?} is flat ({lo}..{hi})");
            assert!(lo >= 0.6 && hi <= 1.25, "{t:?} out of range ({lo}..{hi})");
            assert!((0..64).all(|i| (0.0..=1.0).contains(&s.height(i, 63 - i))), "{t:?} height out of 0..1");
        }
    }

    #[test]
    fn it_is_deterministic_and_the_textures_differ() {
        let a: Vec<f32> = (0..200).map(|i| surface(CanvasTexture::Watercolor).height(i, i * 3)).collect();
        let b: Vec<f32> = (0..200).map(|i| surface(CanvasTexture::Watercolor).height(i, i * 3)).collect();
        assert_eq!(a, b);
        let c: Vec<f32> = (0..200).map(|i| surface(CanvasTexture::RoughCanvas).height(i, i * 3)).collect();
        assert_ne!(a, c);
    }

    #[test]
    fn scale_stretches_the_texture() {
        // At 400 % neighbouring pixels differ less than at 25 %.
        let rough = |scale: f32| {
            let s = CanvasSurface { texture: CanvasTexture::ColdPressed, color: None, scale };
            (0..400).map(|i| (s.height(i, 7) - s.height(i + 1, 7)).abs()).sum::<f32>()
        };
        assert!(rough(400.0) < rough(25.0));
    }

    #[test]
    fn colour_tints_the_paper() {
        let s = CanvasSurface { texture: CanvasTexture::PlainWhite, color: Some([245, 230, 200]), scale: 100.0 };
        assert!(s.affects_canvas());
        let p = s.paper_at(3, 3);
        assert!(p[0] > p[1] && p[1] > p[2], "{p:?}");
        assert!(!CanvasSurface { color: Some([255, 255, 255]), ..CanvasSurface::default() }.affects_canvas());
    }

    #[test]
    fn clamped_brings_values_into_range() {
        assert_eq!(CanvasSurface { scale: 9999.0, ..Default::default() }.clamped().scale, SCALE_MAX);
        assert_eq!(CanvasSurface { scale: 0.0, ..Default::default() }.clamped().scale, SCALE_MIN);
        assert_eq!(CanvasSurface { scale: f32::NAN, ..Default::default() }.clamped().scale, 100.0);
    }

    #[test]
    fn ids_round_trip() {
        for t in CanvasTexture::ALL {
            assert_eq!(CanvasTexture::from_id(t.id()), Some(t));
        }
        assert_eq!(CanvasTexture::from_id("nope"), None);
    }
}
