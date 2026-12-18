//! Acrylic Blend Brush: the acrylic behaviour of the one Mixer Brush engine.
//!
//! There is no second engine. [`crate::mixer::apply_mixer_dab_region`] still samples the canvas,
//! carries the reservoir and pickup well and deposits paint; when [`AcrylicSettings::enabled`] it
//! additionally shapes each dab with the functions here:
//!
//! * **bristle streaks** – the tip is a bundle of bristles; each lane carries its own amount of
//!   paint, so the stroke leaves parallel streaks along its direction ([`dab_pixel`]);
//! * **canvas tooth / dry brush** – world-fixed grain that a drying brush skips, giving broken,
//!   ragged coverage that the next stroke sees in the same places;
//! * **streak drag** – bristles that carry little paint drag the canvas colour along (colour
//!   picked up per pixel rather than as one average), which is what blends acrylic;
//! * **body** – acrylic is opaque; the coverage curve is steeper than the plain mixer's;
//! * **drying** – the paint dries along the stroke ([`AcrylicSettings::dry_rate`]);
//! * **variation** – small per-stroke hue/value drift, as from mixing on the palette;
//! * **thickness** – the bristle profile is recorded in the layer's paint-height map through the
//!   existing Impasto [`crate::impasto::HeightStroke`].
//!
//! The Automatic mode ([`crate::acrylic_auto`]) plans strokes and runs them through this same path.

use crate::impasto::{ImpastoMode, hash01, height_target};
use serde::{Deserialize, Serialize};

/// Smooth blends with soft, short streaks; Rough leaves full bristle and canvas-tooth texture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, craft_ui_macros::PlainData)]
#[serde(rename_all = "camelCase")]
pub enum AcrylicMode {
    #[default]
    Smooth,
    Rough,
}

/// Acrylic Blend options (all 0..1). Part of [`crate::mixer::MixerSettings`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, craft_ui_macros::PlainData)]
#[serde(default, rename_all = "camelCase")]
pub struct AcrylicSettings {
    /// Acrylic behaviour on. Off keeps the plain Mixer Brush exactly as it was.
    pub enabled: bool,
    pub mode: AcrylicMode,
    /// How strongly the bristle lanes differ in paint load (streaks along the stroke).
    pub bristles: f32,
    /// How much the canvas tooth breaks up coverage once the brush runs dry.
    pub roughness: f32,
    /// Opacity/covering power of the paint.
    pub body: f32,
    /// How much canvas colour the lightly loaded bristles drag along.
    pub streak: f32,
    /// How fast the paint dries along the stroke.
    pub dry_rate: f32,
    /// Per-stroke hue/value drift.
    pub variation: f32,
    /// Paint thickness recorded in the layer's height map (0 = none).
    pub thickness: f32,
    /// Size of the canvas tooth (0 fine .. 1 coarse).
    pub grain: f32,
}

impl Default for AcrylicSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: AcrylicMode::Smooth,
            bristles: 0.55,
            roughness: 0.35,
            body: 0.7,
            streak: 0.5,
            dry_rate: 0.4,
            variation: 0.12,
            thickness: 0.5,
            grain: 0.4,
        }
    }
}

/// The settings after the mode is applied, clamped, ready for the per-pixel loop.
#[derive(Clone, Copy, Debug)]
pub struct Shaping {
    pub bristles: f32,
    pub roughness: f32,
    pub body: f32,
    pub streak: f32,
    pub dry_rate: f32,
    pub variation: f32,
    pub thickness: f32,
    /// Canvas tooth cell size in px.
    pub tooth_cell: f32,
    pub rough: bool,
}

impl AcrylicSettings {
    pub fn shaping(&self) -> Shaping {
        let c = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        let rough = self.mode == AcrylicMode::Rough;
        // Smooth mode keeps the bristle/tooth marks soft and drags paint further; Rough shows them.
        let (b, r, s) = if rough { (1.0, 1.0, 1.0) } else { (0.3, 0.15, 0.75) };
        Shaping {
            bristles: c(self.bristles) * b,
            roughness: c(self.roughness) * r,
            body: c(self.body),
            streak: c(self.streak) * s,
            dry_rate: c(self.dry_rate),
            variation: c(self.variation),
            thickness: c(self.thickness),
            tooth_cell: 1.5 + c(self.grain) * 4.5,
            rough,
        }
    }
}

/// Per-dab values worked out once: the stroke direction, seed and dryness.
#[derive(Clone, Copy, Debug)]
pub struct DabFrame {
    pub dir: (f32, f32),
    pub seed: u32,
    /// 0 fresh .. 1 dry.
    pub dryness: f32,
    /// Distance along the stroke at the dab's centre.
    pub along: f32,
    /// Width of one bristle lane, px.
    pub lane: f32,
}

impl DabFrame {
    pub fn new(s: &Shaping, dir: (f32, f32), seed: u32, radius: f32, travelled: f32, supply_dry: f32) -> Self {
        // Acrylic dries within a stroke length of ~60 tips at full Dry rate.
        let dry = s.dry_rate * (travelled / (radius.max(1.0) * 60.0)).min(1.0);
        Self { dir, seed, dryness: dry.max(supply_dry).clamp(0.0, 1.0), along: travelled, lane: (radius / (4.0 + s.bristles * 10.0)).max(1.0) }
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth world-fixed value noise (canvas tooth), 0..1.
fn tooth(x: f32, y: f32, cell: f32, seed: u32) -> f32 {
    let (fx, fy) = (x / cell, y / cell);
    let (ix, iy) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - ix, fy - iy);
    let (tx, ty) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let n = |dx: i32, dy: i32| hash01(ix as i32 + dx, iy as i32 + dy, seed);
    let top = n(0, 0) * (1.0 - tx) + n(1, 0) * tx;
    let bot = n(0, 1) * (1.0 - tx) + n(1, 1) * tx;
    top * (1.0 - ty) + bot * ty
}

/// What the acrylic shaping decides for one pixel of a dab.
#[derive(Clone, Copy, Debug)]
pub struct PixelShape {
    /// Multiplier of the deposit at this pixel (bristle load × tooth skipping), 0..1.
    pub cover: f32,
    /// How much canvas colour this pixel drags into the paint, 0..1.
    pub drag: f32,
    /// Paint-height profile of the tip here, 0..1.
    pub profile: f32,
}

/// Shape one pixel at world position (`x`, `y`) of a dab centred at (`cx`, `cy`).
pub fn dab_pixel(s: &Shaping, f: &DabFrame, cx: f32, cy: f32, x: f32, y: f32) -> PixelShape {
    let (dx, dy) = (x - cx, y - cy);
    // Across the stroke: which bristle lane this pixel sits in. The lane is fixed relative to the
    // stroke path, so a lane keeps its load from dab to dab and the streaks run along the stroke.
    let across = dx * -f.dir.1 + dy * f.dir.0;
    let lane = (across / f.lane).floor() as i32;
    let lane_load = hash01(lane, 17, f.seed);
    // Lanes break up slowly along the stroke so streaks start and stop.
    let seg = (f.along / (f.lane * 14.0)).floor() as i32;
    let lane_break = hash01(lane, seg, f.seed ^ 0x51ED);
    let bristle = (1.0 - s.bristles * (0.15 + 0.85 * lane_load * (0.55 + 0.45 * lane_break)).powf(1.4)).clamp(0.0, 1.0);

    let t = tooth(x, y, s.tooth_cell, 0xAC81_1C);
    // A drying brush only catches the high tooth; a fresh brush covers it. Rough mode (and a
    // high Roughness) lets it start earlier.
    let threshold = s.roughness * (0.15 + 0.85 * f.dryness);
    let catch = if threshold <= 0.0 { 1.0 } else { smoothstep(threshold - 0.12, threshold + 0.12, t) };

    // Lightly loaded bristles pick canvas colour up and drag it along the stroke.
    let drag = (s.streak * (1.0 - bristle) * (0.6 + 0.4 * f.dryness)).clamp(0.0, 1.0);
    let profile = (0.25 + 0.55 * bristle + 0.20 * t).clamp(0.0, 1.0);
    // The bristle load thins the paint but never fully empties a lane (it drags instead).
    let cover = (0.35 + 0.65 * bristle) * catch;
    PixelShape { cover, drag, profile }
}

/// The acrylic coverage curve: opaque paint covers faster than the plain mixer's linear mix.
pub fn body_curve(k: f32, body: f32) -> f32 {
    if k <= 0.0 {
        return 0.0;
    }
    1.0 - (1.0 - k.clamp(0.0, 1.0)).powf(1.0 + 2.0 * body)
}

/// Per-stroke colour drift of paint carried along the stroke (straight RGB), smooth in `along`.
pub fn drift(rgb: [f32; 3], s: &Shaping, f: &DabFrame, radius: f32) -> [f32; 3] {
    if s.variation <= 0.0 {
        return rgb;
    }
    let cell = radius.max(1.0) * 4.0;
    let (u, i) = ((f.along / cell).fract(), (f.along / cell).floor() as i32);
    let n = |k: i32, salt: u32| hash01(k, 3, f.seed ^ salt) - 0.5;
    let smooth = |salt: u32| {
        let t = u * u * (3.0 - 2.0 * u);
        n(i, salt) * (1.0 - t) + n(i + 1, salt) * t
    };
    crate::impasto::shift_color(rgb, smooth(0x11) * 2.0 * 10.0 * s.variation, smooth(0x22) * 2.0 * 0.12 * s.variation)
}

/// Thickness the dab leaves at a pixel, moving `cur` towards the impasto target by `weight`.
pub fn thickness_after(s: &Shaping, shape: &PixelShape, load: f32, cur: f32, weight: f32) -> f32 {
    if s.thickness <= 0.0 {
        return cur;
    }
    let mode = if s.rough { ImpastoMode::Bristle } else { ImpastoMode::SoftBlend };
    let target = height_target(mode, shape.profile * shape.cover.max(0.2), s.thickness, load, cur);
    (cur + (target - cur) * weight.clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_scales_texture_not_body() {
        let a = AcrylicSettings { mode: AcrylicMode::Smooth, ..Default::default() }.shaping();
        let b = AcrylicSettings { mode: AcrylicMode::Rough, ..Default::default() }.shaping();
        assert!(b.bristles > a.bristles * 2.0 && b.roughness > a.roughness * 2.0);
        assert_eq!(a.body, b.body);
    }

    #[test]
    fn lanes_are_stable_along_the_stroke_and_differ_across_it() {
        let s = AcrylicSettings { mode: AcrylicMode::Rough, bristles: 1.0, ..Default::default() }.shaping();
        let f = DabFrame::new(&s, (1.0, 0.0), 7, 20.0, 0.0, 0.0);
        // Same lane (same y), different x → same bristle load.
        let p1 = dab_pixel(&s, &f, 100.0, 100.0, 95.0, 103.0).cover;
        let p2 = dab_pixel(&s, &f, 100.0, 100.0, 108.0, 103.0).cover;
        assert!((p1 - p2).abs() < 0.35, "{p1} {p2}");
        let covers: Vec<f32> = (-15..15).map(|dy| dab_pixel(&s, &f, 100.0, 100.0, 100.0, 100.0 + dy as f32 * 1.5).cover).collect();
        let (lo, hi) = covers.iter().fold((1.0f32, 0.0f32), |(l, h), c| (l.min(*c), h.max(*c)));
        assert!(hi - lo > 0.2, "streaks should vary across the stroke: {lo}..{hi}");
    }

    #[test]
    fn dry_brush_skips_more_tooth_than_a_fresh_one() {
        let s = AcrylicSettings { mode: AcrylicMode::Rough, roughness: 1.0, bristles: 0.0, ..Default::default() }.shaping();
        let mean = |dry: f32| {
            let f = DabFrame { dir: (1.0, 0.0), seed: 3, dryness: dry, along: 0.0, lane: 4.0 };
            let mut sum = 0.0;
            for y in 0..40 {
                for x in 0..40 {
                    sum += dab_pixel(&s, &f, 20.0, 20.0, x as f32, y as f32).cover;
                }
            }
            sum / 1600.0
        };
        assert!(mean(1.0) < mean(0.0) - 0.1, "{} vs {}", mean(1.0), mean(0.0));
    }

    #[test]
    fn plain_settings_do_nothing_to_coverage() {
        let s = AcrylicSettings { bristles: 0.0, roughness: 0.0, streak: 0.0, ..Default::default() }.shaping();
        let f = DabFrame::new(&s, (1.0, 0.0), 1, 10.0, 50.0, 0.0);
        let p = dab_pixel(&s, &f, 10.0, 10.0, 12.0, 9.0);
        assert!((p.cover - 1.0).abs() < 1e-6 && p.drag == 0.0);
    }

    #[test]
    fn body_curve_is_monotonic_and_more_opaque_with_body() {
        assert_eq!(body_curve(0.0, 1.0), 0.0);
        assert!(body_curve(0.3, 1.0) > body_curve(0.3, 0.0));
        assert!((body_curve(1.0, 0.5) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn thickness_builds_and_is_bounded() {
        let s = AcrylicSettings { thickness: 1.0, mode: AcrylicMode::Rough, ..Default::default() }.shaping();
        let shape = PixelShape { cover: 1.0, drag: 0.0, profile: 1.0 };
        let mut h = 0.0;
        for _ in 0..6 {
            h = thickness_after(&s, &shape, 1.0, h, 1.0);
        }
        assert!(h > 0.3 && h <= 1.0);
        let none = AcrylicSettings { thickness: 0.0, ..Default::default() }.shaping();
        assert_eq!(thickness_after(&none, &shape, 1.0, 0.2, 1.0), 0.2);
    }
}
