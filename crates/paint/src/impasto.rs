//! Stage 1 of the oil-painting workspace: the **Impasto Mix** mode of the Smudge tool (owner edition).
//!
//! This is the maths half: pigment-style colour mixing, the tip height maps (bristle, knife, dry
//! bristle, soft), the carried paint load and its separate streak channels. The Smudge engine
//! (`retouch::Smudge`) drives it one dab at a time, so the stroke still goes through
//! `apply_dab_stroke` and undo/redo and save/open need nothing new.
//!
//! **Stage 2 (paint thickness):** [`tip_height`] is the per-pixel profile of a dab (0..1). Stage 2
//! turns it into a stored thickness ([`height_target`], [`HeightStroke`]) that lives beside the
//! layer's colour (`Layer::paint_height`) and is lit at composite time ([`light_region`]), so the
//! colour itself is never shaded. Stage 1's baked shading is kept only as the fallback for a stroke
//! with nowhere to store thickness.
//!
//! **Later stages:** wet/dry paint, glazing and scraping can use the same stored thickness.

/// The four looks (presets of the one engine).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImpastoMode {
    Knife,
    Bristle,
    DryBristle,
    SoftBlend,
}

/// Starting option values of a mode, all in percent (0..100).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImpastoPreset {
    pub strength: f32,
    pub load: f32,
    pub texture: f32,
    pub variation: f32,
}

impl ImpastoMode {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "knife" => Self::Knife,
            "bristle" => Self::Bristle,
            "dryBristle" => Self::DryBristle,
            "softBlend" => Self::SoftBlend,
            _ => return None,
        })
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Knife => "knife",
            Self::Bristle => "bristle",
            Self::DryBristle => "dryBristle",
            Self::SoftBlend => "softBlend",
        }
    }

    /// Guesses to tune from the owner's feedback.
    pub fn preset(self) -> ImpastoPreset {
        let (strength, load, texture, variation) = match self {
            Self::Knife => (60.0, 75.0, 85.0, 25.0),
            Self::Bristle => (80.0, 55.0, 80.0, 40.0),
            Self::DryBristle => (40.0, 25.0, 55.0, 20.0),
            Self::SoftBlend => (80.0, 55.0, 12.0, 5.0),
        };
        ImpastoPreset { strength, load, texture, variation }
    }

    /// How much of the canvas colour each dab picks up into the carried paint (0..1).
    fn pickup(self) -> f32 {
        match self {
            Self::Knife => 0.10,
            Self::Bristle => 0.20,
            Self::DryBristle => 0.18,
            Self::SoftBlend => 0.55,
        }
    }

    /// Streaks: separate colour channels per tip (bristle looks only).
    fn channels(self) -> usize {
        match self {
            Self::Bristle | Self::DryBristle => 3,
            _ => 1,
        }
    }
}

/// One stroke's Impasto Mix settings.
#[derive(Clone, Debug, PartialEq)]
pub struct ImpastoParams {
    pub mode: ImpastoMode,
    /// Color Load 0..1: how much paint the tip starts with.
    pub load: f32,
    /// Texture Intensity 0..1: how much of the height map shows.
    pub texture: f32,
    /// Color Variation 0..1.
    pub variation: f32,
    /// Fixed tip angle in radians; `None` follows the stroke direction.
    pub angle: Option<f32>,
    pub seed: u32,
}

// ---------------------------------------------------------------------------------------------
// Pigment-style mixing
// ---------------------------------------------------------------------------------------------

fn to_lin(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// RGB 0..1 → (hue degrees 0..360, saturation 0..1, value 0..1).
pub fn rgb_to_hsv(c: [f32; 3]) -> [f32; 3] {
    let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let d = mx - mn;
    let h = if d <= 1e-6 {
        0.0
    } else if mx == c[0] {
        60.0 * (((c[1] - c[2]) / d).rem_euclid(6.0))
    } else if mx == c[1] {
        60.0 * ((c[2] - c[0]) / d + 2.0)
    } else {
        60.0 * ((c[0] - c[1]) / d + 4.0)
    };
    [h, if mx <= 1e-6 { 0.0 } else { d / mx }, mx]
}

pub fn hsv_to_rgb(h: [f32; 3]) -> [f32; 3] {
    let (hue, s, v) = (h[0].rem_euclid(360.0), h[1].clamp(0.0, 1.0), h[2].clamp(0.0, 1.0));
    let (c, hp) = (v * s, hue / 60.0);
    let x = c * (1.0 - (hp.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

/// Linear-light offset that keeps the geometric mean of [`mix_pigment`] defined at black.
const MIX_FLOOR: f32 = 0.004;

fn is_warm(h: f32) -> bool {
    !(70.0..=330.0).contains(&h)
}

/// Chroma (largest channel minus smallest) from which both colours mix fully as pigments.
const FULL_PIGMENT_CHROMA: f32 = 0.5;

/// [`mix_pigment`] in proportion to how colourful the weaker of the two colours is. White, black
/// and grey have no chroma, so tints and shades stay a plain average (white keeps its power to
/// lighten); two strong colours mix like paint.
pub fn mix_paint(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    let chroma = |c: [f32; 3]| c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
    let strength = (chroma(a).min(chroma(b)) / FULL_PIGMENT_CHROMA).clamp(0.0, 1.0);
    let pigment = mix_pigment(a, b, t);
    std::array::from_fn(|c| {
        let average = a[c] + (b[c] - a[c]) * t;
        average + (pigment[c] - average) * strength
    })
}

/// Mix `a` towards `b` by `t` like paint, not like light: a weighted geometric mean in linear
/// light (colours subtract, so blue + yellow goes green and everything darkens a little), then the
/// saturation is kept up and a near-neutral result takes the warmer parent's hue, so blue +
/// orange gives a warm brown rather than grey. Inputs and output are sRGB 0..1.
pub fn mix_pigment(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let mut g = [0.0f32; 3];
    for c in 0..3 {
        // A geometric mean needs a positive floor, but clamping to it lifted every dark channel
        // (mixing black with black gave grey 0.05). Offset by the floor and take it off again,
        // so a colour mixed with itself comes back unchanged and black stays black.
        let (la, lb) = (to_lin(a[c]) + MIX_FLOOR, to_lin(b[c]) + MIX_FLOOR);
        g[c] = to_srgb(((la.ln() * (1.0 - t) + lb.ln() * t).exp() - MIX_FLOOR).max(0.0));
    }
    let (ha, hb, hg) = (rgb_to_hsv(a), rgb_to_hsv(b), rgb_to_hsv(g));
    let target_sat = ha[1] * (1.0 - t) + hb[1] * t;
    let mut hue = hg[0];
    if hg[1] < 0.12 {
        // Near neutral: the hue is unstable, so take a parent's (warm one first).
        let (wa, wb) = (ha[1] * (1.0 - t), hb[1] * t);
        hue = match (is_warm(ha[0]) && ha[1] > 0.1, is_warm(hb[0]) && hb[1] > 0.1) {
            (true, false) => ha[0],
            (false, true) => hb[0],
            _ => if wa >= wb { ha[0] } else { hb[0] },
        };
    }
    hsv_to_rgb([hue, hg[1].max(target_sat * 0.85).min(1.0), hg[2]])
}

/// Shift a colour's hue (degrees) and brightness (value, additive) slightly.
pub fn shift_color(c: [f32; 3], hue_deg: f32, value: f32) -> [f32; 3] {
    let h = rgb_to_hsv(c);
    hsv_to_rgb([h[0] + hue_deg, h[1], (h[2] + value).clamp(0.0, 1.0)])
}

// ---------------------------------------------------------------------------------------------
// Deterministic noise and the tip height maps
// ---------------------------------------------------------------------------------------------

/// A repeatable random number in 0..1.
pub fn hash01(a: i32, b: i32, seed: u32) -> f32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA6B) ^ seed.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Smooth value noise at a feature size of `cell` px (canvas grain).
fn grain(x: f32, y: f32, cell: f32, seed: u32) -> f32 {
    let (fx, fy) = (x / cell, y / cell);
    let (ix, iy) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - ix, fy - iy);
    let (tx, ty) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let n = |dx: i32, dy: i32| hash01(ix as i32 + dx, iy as i32 + dy, seed);
    let top = n(0, 0) * (1.0 - tx) + n(1, 0) * tx;
    let bot = n(0, 1) * (1.0 - tx) + n(1, 1) * tx;
    top * (1.0 - ty) + bot * ty
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Bristle lane index for tip coordinate `u` (px across the stroke) on a tip of radius `r`.
pub fn lane_of(u: f32, r: f32) -> i32 {
    (u / lane_width(r)).floor() as i32
}

fn lane_width(r: f32) -> f32 {
    ((2.0 * r) / 14.0).clamp(1.2, 6.0)
}

/// Thickness 0..1 of the tip at tip-local coordinates: `u` across the stroke, `v` along it (px from
/// the dab centre), `r` the tip radius; `(x, y)` canvas pixel for the canvas grain.
pub fn tip_height(mode: ImpastoMode, u: f32, v: f32, r: f32, x: f32, y: f32, seed: u32) -> f32 {
    let r = r.max(1.0);
    match mode {
        ImpastoMode::Bristle | ImpastoMode::DryBristle => {
            let lw = lane_width(r);
            let lane = (u / lw).floor();
            let frac = u / lw - lane;
            let base = hash01(lane as i32, 7, seed);
            let ridge = 1.0 - (2.0 * frac - 1.0).powi(2) * 0.55;
            let along = hash01(lane as i32, (v / (lw * 5.0)).floor() as i32, seed ^ 0x51) * 0.25;
            let mut h = (0.3 + 0.7 * base) * ridge + along * 0.4;
            if mode == ImpastoMode::DryBristle {
                h = h * 0.65 + grain(x, y, 2.5, seed ^ 0x77) * 0.45;
            }
            h.clamp(0.0, 1.0)
        }
        // A flat blade: a level plane with a raised lip along both edges.
        ImpastoMode::Knife => {
            let e = (u.abs() / r).clamp(0.0, 1.2);
            let lip = smoothstep(0.72, 0.98, e) * (1.0 - smoothstep(1.0, 1.2, e));
            (0.5 + 0.5 * lip + (grain(x, y, 6.0, seed) - 0.5) * 0.12).clamp(0.0, 1.0)
        }
        ImpastoMode::SoftBlend => (0.5 + (grain(x, y, 2.0, seed ^ 0x33) - 0.5) * 0.5).clamp(0.0, 1.0),
    }
}

/// How much of the tip's coverage reaches the canvas where the height is `h`.
pub fn tip_density(mode: ImpastoMode, h: f32, texture: f32) -> f32 {
    match mode {
        ImpastoMode::Bristle => 1.0 - 0.35 * texture * (1.0 - h),
        // Broken and gapped: the canvas grain catches the paint only on the high spots.
        ImpastoMode::DryBristle => smoothstep(0.30 + 0.25 * texture, 0.62 + 0.2 * texture, h),
        ImpastoMode::Knife => 1.0,
        ImpastoMode::SoftBlend => 1.0 - 0.1 * texture * (1.0 - h),
    }
}

/// Light and shade of a height step towards the light (up-left): positive lightens, negative darkens.
pub fn height_shade(h: f32, h_toward_light: f32, texture: f32) -> f32 {
    ((h_toward_light - h) * 2.4 + (h - 0.5) * 0.15).clamp(-0.4, 0.4) * texture
}

pub fn apply_shade(c: [f32; 3], s: f32) -> [f32; 3] {
    let f = |v: f32| if s >= 0.0 { v + (1.0 - v) * s } else { v * (1.0 + s) };
    [f(c[0]), f(c[1]), f(c[2])]
}

// ---------------------------------------------------------------------------------------------
// Carried paint
// ---------------------------------------------------------------------------------------------

/// The paint on the tip: up to three colour channels (streaks) and how much paint is left.
#[derive(Clone, Debug)]
pub struct ImpastoState {
    pub params: ImpastoParams,
    pub chan: [[f32; 3]; 3],
    load: f32,
    /// Thickness the knife has shaved off and not yet laid down again (summed over pixels).
    pub ridge: f32,
    pub started: bool,
    pub dab_index: u32,
}

const MIN_LOAD: f32 = 0.12;

impl ImpastoState {
    /// The load starts as the foreground colour at Color Load.
    pub fn new(params: ImpastoParams, fg: [f32; 3]) -> Self {
        let load = params.load.clamp(0.0, 1.0);
        Self { params, chan: [fg; 3], load, ridge: 0.0, started: false, dab_index: 0 }
    }

    pub fn load(&self) -> f32 {
        self.load
    }

    pub fn channels(&self) -> usize {
        self.params.mode.channels()
    }

    /// Paint leaves the tip: `deposit` is the mean share (0..1) laid down this dab.
    pub fn decay(&mut self, deposit: f32) {
        self.load = (self.load * (1.0 - 0.03 * deposit.clamp(0.0, 1.0))).max(MIN_LOAD.min(self.params.load));
    }

    /// Picked-up paint tops the tip up a little (0..1 of the gap to a full tip).
    pub fn refill(&mut self, amount: f32) {
        self.load += (1.0 - self.load) * amount.clamp(0.0, 1.0);
    }

    /// Which channel bristle lane `lane` uses.
    pub fn channel_of(&self, lane: i32) -> usize {
        let n = self.channels();
        if n <= 1 { 0 } else { (hash01(lane, 3, self.params.seed) * n as f32) as usize % n }
    }

    /// First dab: set up the streak channels from the foreground and what is under the tip
    /// (`under` = mean canvas colour of each third of the tip across the stroke, or `None` where empty).
    pub fn start(&mut self, fg: [f32; 3], under: [Option<[f32; 3]>; 3]) {
        for c in 0..self.channels() {
            let src = under[c % 3];
            let base = match src {
                Some(u) if self.channels() > 1 => mix_pigment(fg, u, 0.30),
                _ => fg,
            };
            self.chan[c] = self.varied(base, c as u32, 0.6);
            // A knife below half Color Load starts with what is under it (all of it at 0).
            if self.params.mode == ImpastoMode::Knife
                && let Some(u) = under[1].or(under[0]).or(under[2])
            {
                let blend = ((0.5 - self.params.load) * 2.0).clamp(0.0, 1.0);
                self.chan[c] = std::array::from_fn(|k| self.chan[c][k] + (u[k] - self.chan[c][k]) * blend);
            }
        }
        self.started = true;
    }

    /// Carry on after a dab: each channel picks up the canvas colour it passed over (`sampled`,
    /// `None` where it touched nothing) and gets a small deterministic colour shift.
    pub fn carry(&mut self, sampled: [Option<[f32; 3]>; 3], pickup_scale: f32) {
        let pick = (self.params.mode.pickup() * pickup_scale).clamp(0.0, 1.0);
        for c in 0..self.channels() {
            if let Some(s) = sampled[c] {
                self.chan[c] = mix_pigment(self.chan[c], s, pick);
            }
            self.chan[c] = self.varied(self.chan[c], c as u32 + self.dab_index * 3, 0.25);
        }
        self.dab_index = self.dab_index.wrapping_add(1);
        self.refill(pick * 0.02);
    }

    /// Colour Variation: hue ±14° and brightness ±0.08 at full, deterministic for the seed.
    fn varied(&self, c: [f32; 3], salt: u32, scale: f32) -> [f32; 3] {
        let v = self.params.variation * scale;
        if v <= 0.0 {
            return c;
        }
        let r = |k: i32| hash01(salt as i32, k, self.params.seed) * 2.0 - 1.0;
        shift_color(c, r(1) * 14.0 * v, r(2) * 0.08 * v)
    }
}

// ---------------------------------------------------------------------------------------------
// Stage 2: paint thickness (height map)
// ---------------------------------------------------------------------------------------------

use labsgraphics_color::{ColorMode, PixelFormat, SampleType};
use labsgraphics_geom::Rect;
use labsgraphics_raster::Surface;

/// The height map's pixel format: one 16-bit gray sample (0 = bare canvas, 1 = thickest paint),
/// stored in tiles like any other layer surface, so history shares them and an untouched region
/// costs nothing.
pub fn height_format() -> PixelFormat {
    PixelFormat { mode: ColorMode::Grayscale, sample: SampleType::U16, alpha: false }
}

/// How thick paint is laid down where the tip profile is `h` (0..1), as the thickness `t`
/// (0..1, the Paint Thickness option) and the tip's remaining paint `load` allow, over `cur`
/// (the thickness already there). The result is what the thickness moves towards, by the dab's
/// deposit weight. The modes differ in shape, which is what makes their marks look different:
/// bristles cut grooves between ridges and build on what is there, dry bristles only catch the
/// high spots, the knife lays a level plateau with a raised lip and scrapes what was under it,
/// the soft blend stays low and smooth.
pub fn height_target(mode: ImpastoMode, h: f32, t: f32, load: f32, cur: f32) -> f32 {
    let body = t.clamp(0.0, 1.0) * (0.25 + 0.75 * load.clamp(0.0, 1.0));
    let h = h.clamp(0.0, 1.0);
    let (profile, carry) = match mode {
        ImpastoMode::Bristle => (0.10 + 0.90 * h * h, 0.45),
        ImpastoMode::DryBristle => (0.30 + 0.70 * h, 0.60),
        ImpastoMode::Knife => (0.20 + 0.80 * h * h, 0.0),
        ImpastoMode::SoftBlend => (0.30 * (0.8 + 0.4 * h), 0.80),
    };
    (body * profile + cur.clamp(0.0, 1.0) * carry).clamp(0.0, 1.0)
}

/// The blade's ridges at `u` px across the stroke: -0.5..0.5 of smooth grooves and crests. They
/// depend only on the position across the blade, so they run along the direction of the stroke.
pub fn knife_streak(u: f32, r: f32, seed: u32) -> f32 {
    let cell = (r / 7.0).clamp(1.5, 40.0);
    let at = u / cell;
    let i = at.floor();
    let f = at - i;
    let (a, b) = (hash01(i as i32, 11, seed), hash01(i as i32 + 1, 11, seed));
    a + (b - a) * f * f * (3.0 - 2.0 * f) - 0.5
}

/// The blade's marks at canvas pixel `(x, y)`: mostly flat paint, with a few broad-spaced sharp
/// crests and shallower grooves that swell and fade along the stroke.
pub fn knife_ridges(u: f32, r: f32, x: f32, y: f32, seed: u32) -> f32 {
    // Wider cells than the bristle-like `knife_streak` default, so a big blade isn't combed.
    let n = knife_streak(u, r * 2.2, seed) + 0.5 + (grain(x, y, 6.0, seed ^ 0x6F) - 0.5) * 0.3
        + knife_streak(u * 2.3, r * 2.2, seed ^ 0x9D) * (grain(x, y, 9.0, seed ^ 0x51) * 0.5);
    let crest = ((n - 0.6) / 0.22).clamp(0.0, 1.0);
    let groove = ((0.34 - n) / 0.34).clamp(0.0, 1.0);
    let patch = 0.4 + 1.2 * grain(x, y, (r * 0.45).max(6.0), seed ^ 0x2B);
    (0.55 * crest * crest - 0.3 * groove) * patch
}

/// The blade's coverage from the tip's `soft` coverage: soft paint leaves a feathered edge, thick
/// paint (`body` 0..1, the Paint Thickness) a crisp one.
pub fn knife_edge(soft: f32, body: f32) -> f32 {
    let half = 0.32 - 0.24 * body.clamp(0.0, 1.0);
    ((soft - (0.5 - half)) / (2.0 * half)).clamp(0.0, 1.0)
}

/// The share of the raised paint above the knife's own level that a pass leaves behind.
const KNIFE_KEEP: f32 = 0.5;

/// The knife's target over paint that was `before` thick when the stroke began: it fills what is
/// lower than `lay`, and shaves what stands higher instead of wiping it off. Measuring from before
/// the stroke keeps the many overlapping dabs of one pass from scraping it all away.
pub fn knife_scrape(lay: f32, before: f32) -> f32 {
    lay + (before.clamp(0.0, 1.0) - lay).max(0.0) * KNIFE_KEEP
}

/// Side of the tiles a stroke's thickness working copy is kept in.
const HEIGHT_TILE: i32 = 64;

/// The thickness a stroke is painting: the layer's thickness before the stroke ([`Self::set_base`])
/// and the tiles the dabs have changed, as `f32`. Tiles are copied in the first time a dab touches
/// them, so a stroke on a huge canvas costs memory only where it paints.
#[derive(Debug, Clone)]
pub struct HeightStroke {
    /// Paint Thickness 0..1.
    pub thickness: f32,
    base: Option<Surface>,
    tiles: std::collections::HashMap<(i32, i32), HeightTile>,
}

/// One working tile. The values are shared between clones of a stroke (a live preview clones it
/// on every input batch), and `changed` marks what [`HeightStroke::flush`] has yet to write.
#[derive(Debug, Clone)]
struct HeightTile {
    data: std::sync::Arc<Vec<f32>>,
    /// The values as the tile was before the stroke (shared until the first write).
    before: std::sync::Arc<Vec<f32>>,
    changed: bool,
}

impl HeightStroke {
    pub fn new(thickness: f32) -> Self {
        Self { thickness: thickness.clamp(0.0, 1.0), base: None, tiles: std::collections::HashMap::new() }
    }

    /// The layer's thickness before the stroke (`None`: no paint thickness yet).
    pub fn set_base(&mut self, base: Option<Surface>) {
        self.base = base;
        self.tiles.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    fn tile_rect(tx: i32, ty: i32) -> Rect {
        Rect::new(tx * HEIGHT_TILE, ty * HEIGHT_TILE, (tx + 1) * HEIGHT_TILE, (ty + 1) * HEIGHT_TILE)
    }

    fn tile(&mut self, x: i32, y: i32) -> ((i32, i32), usize) {
        let key = (x.div_euclid(HEIGHT_TILE), y.div_euclid(HEIGHT_TILE));
        let at = (y.rem_euclid(HEIGHT_TILE) * HEIGHT_TILE + x.rem_euclid(HEIGHT_TILE)) as usize;
        if !self.tiles.contains_key(&key) {
            let mut data = Vec::new();
            if let Some(b) = &self.base {
                b.read_region_into(Self::tile_rect(key.0, key.1), &mut data);
            }
            data.resize((HEIGHT_TILE * HEIGHT_TILE) as usize, 0.0);
            let data = std::sync::Arc::new(data);
            self.tiles.insert(key, HeightTile { before: data.clone(), data, changed: true });
        }
        (key, at)
    }

    /// Thickness at a pixel (0..1).
    pub fn get(&mut self, x: i32, y: i32) -> f32 {
        let (k, i) = self.tile(x, y);
        self.tiles.get(&k).and_then(|t| t.data.get(i)).copied().unwrap_or(0.0)
    }

    /// Thickness at a pixel before this stroke.
    pub fn before(&mut self, x: i32, y: i32) -> f32 {
        let (k, i) = self.tile(x, y);
        self.tiles.get(&k).and_then(|t| t.before.get(i)).copied().unwrap_or(0.0)
    }

    pub fn set(&mut self, x: i32, y: i32, v: f32) {
        let (k, i) = self.tile(x, y);
        if let Some(t) = self.tiles.get_mut(&k) {
            if let Some(c) = std::sync::Arc::make_mut(&mut t.data).get_mut(i) {
                *c = v.clamp(0.0, 1.0);
                t.changed = true;
            }
        }
    }

    /// The layer's thickness after the stroke: the changed tiles mixed over the thickness before
    /// the stroke at `opacity × selection`, the same mix the colour gets (`mix_back`), so a half
    /// opacity stroke leaves half the relief and a selection masks it.
    pub fn commit(self, opacity: f32, selection: Option<&Surface>) -> Surface {
        let mut out = self.base.clone().unwrap_or_else(|| Surface::new(height_format()));
        self.mix_into(&mut out, opacity, selection, false);
        out
    }

    /// Live preview: brings `out` (the thickness before the stroke, or what earlier flushes left)
    /// up to date by writing only the tiles changed since the last call, so the cost of an update
    /// doesn't grow with the length of the stroke.
    pub fn flush(&mut self, out: &mut Option<Surface>, selection: Option<&Surface>) {
        if !self.tiles.values().any(|t| t.changed) {
            return;
        }
        let out = out.get_or_insert_with(|| self.base.clone().unwrap_or_else(|| Surface::new(height_format())));
        self.mix_into(out, 1.0, selection, true);
        self.tiles.values_mut().for_each(|t| t.changed = false);
    }

    fn mix_into(&self, out: &mut Surface, opacity: f32, selection: Option<&Surface>, changed_only: bool) {
        let opacity = opacity.clamp(0.0, 1.0);
        let mut sel_row = vec![1.0f32; HEIGHT_TILE as usize];
        let mut before = Vec::new();
        for (&(tx, ty), tile) in &self.tiles {
            if changed_only && !tile.changed {
                continue;
            }
            let tile = &tile.data;
            let r = Self::tile_rect(tx, ty);
            before.clear();
            out.read_region_into(r, &mut before);
            before.resize(tile.len(), 0.0);
            let mut data = tile.to_vec();
            for row in 0..HEIGHT_TILE {
                if let Some(s) = selection {
                    s.sample_row_strided(r.y0 + row, r.x0, 1, 0, &mut sel_row);
                }
                for col in 0..HEIGHT_TILE {
                    let i = (row * HEIGHT_TILE + col) as usize;
                    let k = opacity * if selection.is_some() { sel_row[col as usize] } else { 1.0 };
                    data[i] = before[i] + (tile[i] - before[i]) * k.clamp(0.0, 1.0);
                }
            }
            out.write_region(r, &data);
        }
    }
}

/// Lighting of the paint relief (the document's Paint Lighting).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting {
    /// Where the light comes from, degrees anticlockwise from the right on screen (135 = upper left).
    pub azimuth_deg: f32,
    /// Light height above the canvas, degrees (90 = straight on, so no shading).
    pub elevation_deg: f32,
    /// Relief strength: 1 = the default depth of full-thickness paint, 0 = flat.
    pub relief: f32,
}

impl Default for Lighting {
    fn default() -> Self {
        Self { azimuth_deg: 135.0, elevation_deg: 50.0, relief: 1.0 }
    }
}

/// Height difference, in pixels, between bare canvas and full-thickness paint at relief 1.
pub const RELIEF_PX: f32 = 14.0;

/// The unit vector towards the light (x right, y down on screen, z towards the viewer). Public so the GPU
/// compositor lights the paint with the very same vector the CPU does.
pub fn light_vector(l: &Lighting) -> [f32; 3] {
    let (az, el) = (l.azimuth_deg.to_radians(), l.elevation_deg.clamp(1.0, 90.0).to_radians());
    [az.cos() * el.cos(), -az.sin() * el.cos(), el.sin()]
}

/// Shade (−0.5..0.5, negative darkens) and gloss (0..0.2, lifts to white) of one pixel from the
/// thickness at it and at its four neighbours. A flat surface gives exactly (0, 0), so level paint
/// and bare canvas keep their own colour and only slopes, ridges and pits are lit.
pub fn surface_light(hc: f32, hl: f32, hr: f32, hu: f32, hd: f32, l: &Lighting) -> (f32, f32) {
    let relief = l.relief.clamp(0.0, 4.0);
    if relief <= 0.0 {
        return (0.0, 0.0);
    }
    let k = relief * RELIEF_PX * 0.5;
    let (gx, gy) = ((hr - hl) * k, (hd - hu) * k);
    let inv = 1.0 / (gx * gx + gy * gy + 1.0).sqrt();
    let n = [-gx * inv, -gy * inv, inv];
    let lv = light_vector(l);
    let diffuse = n[0] * lv[0] + n[1] * lv[1] + n[2] * lv[2] - lv[2];
    // Pits catch less light.
    let cavity = ((hl + hr + hu + hd) * 0.25 - hc).max(0.0) * 0.8 * relief.min(2.0);
    // Gloss: a tight highlight where the slope faces halfway between the light and the viewer.
    let hv = [lv[0], lv[1], lv[2] + 1.0];
    let hn = 1.0 / (hv[0] * hv[0] + hv[1] * hv[1] + hv[2] * hv[2]).sqrt();
    let nh = (n[0] * hv[0] + n[1] * hv[1] + n[2] * hv[2]) * hn;
    let flat_nh = hv[2] * hn;
    let gloss = (nh.max(0.0).powi(24) - flat_nh.powi(24)).max(0.0) * 0.5;
    ((diffuse * 0.9 - cavity).clamp(-0.5, 0.5), gloss.clamp(0.0, 0.2))
}

/// Light row `y` (0-based) of a `w`-wide region of straight RGBA `px` from `heights`: the
/// thickness over the same region grown by 1 px on every side, row-major, `w + 2` wide. Fully
/// transparent pixels are left alone.
pub fn light_row(row: &mut [[f32; 4]], y: usize, heights: &[f32], l: &Lighting) {
    let w = row.len();
    let stride = w + 2;
    let at = |dx: usize, dy: usize| heights.get(dy * stride + dx).copied().unwrap_or(0.0);
    for (x, p) in row.iter_mut().enumerate() {
        if p[3] <= 0.0 {
            continue;
        }
        let (hc, hl, hr, hu, hd) = (at(x + 1, y + 1), at(x, y + 1), at(x + 2, y + 1), at(x + 1, y), at(x + 1, y + 2));
        if hc == hl && hc == hr && hc == hu && hc == hd {
            continue;
        }
        let (shade, gloss) = surface_light(hc, hl, hr, hu, hd, l);
        let c = apply_shade([p[0], p[1], p[2]], shade);
        p[0] = c[0] + (1.0 - c[0]) * gloss;
        p[1] = c[1] + (1.0 - c[1]) * gloss;
        p[2] = c[2] + (1.0 - c[2]) * gloss;
    }
}

/// [`light_row`] over a whole `w`-wide region (`px.len() / w` rows).
pub fn light_region(px: &mut [[f32; 4]], w: usize, heights: &[f32], l: &Lighting) {
    if w == 0 {
        return;
    }
    for (y, row) in px.chunks_exact_mut(w).enumerate() {
        light_row(row, y, heights, l);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(mode: ImpastoMode) -> ImpastoParams {
        let pr = mode.preset();
        ImpastoParams { mode, load: pr.load / 100.0, texture: pr.texture / 100.0, variation: pr.variation / 100.0, angle: None, seed: 42 }
    }

    #[test]
    fn pigment_mix_is_not_a_plain_average() {
        let (blue, yellow) = ([0.05, 0.2, 0.9], [0.95, 0.85, 0.05]);
        let m = mix_pigment(blue, yellow, 0.5);
        let avg = [(blue[0] + yellow[0]) / 2.0, (blue[1] + yellow[1]) / 2.0, (blue[2] + yellow[2]) / 2.0];
        let dist: f32 = (0..3).map(|c| (m[c] - avg[c]).abs()).sum();
        assert!(dist > 0.1, "mix {m:?} too close to average {avg:?}");
    }

    #[test]
    fn blue_plus_yellow_is_a_saturated_green() {
        let m = mix_pigment([0.05, 0.2, 0.9], [0.95, 0.85, 0.05], 0.5);
        let h = rgb_to_hsv(m);
        assert!((80.0..170.0).contains(&h[0]), "hue {} not green ({m:?})", h[0]);
        assert!(h[1] > 0.3, "saturation {} too grey", h[1]);
    }

    #[test]
    fn blue_plus_orange_is_a_warm_brown_not_grey() {
        let m = mix_pigment([0.05, 0.2, 0.9], [0.95, 0.5, 0.05], 0.5);
        let h = rgb_to_hsv(m);
        assert!(h[1] > 0.3, "saturation {} too grey ({m:?})", h[1]);
        assert!(is_warm(h[0]) && m[0] > m[2], "not warm: {m:?}");
        assert!(h[2] < 0.7, "brown is dark: {m:?}");
    }

    #[test]
    fn mix_endpoints_are_exact() {
        let (a, b) = ([0.2, 0.4, 0.6], [0.9, 0.1, 0.3]);
        assert_eq!(mix_pigment(a, b, 0.0), a);
        assert_eq!(mix_pigment(a, b, 1.0), b);
    }

    #[test]
    fn load_starts_at_color_load_decays_and_refills() {
        let mut s = ImpastoState::new(p(ImpastoMode::Bristle), [1.0, 0.0, 0.0]);
        let l0 = s.load();
        assert!((l0 - 0.55).abs() < 1e-6);
        for _ in 0..50 {
            s.decay(0.8);
        }
        let l1 = s.load();
        assert!(l1 < l0 && l1 >= MIN_LOAD, "decayed to {l1}");
        s.refill(0.5);
        assert!(s.load() > l1 && s.load() <= 1.0);
    }

    #[test]
    fn carrying_picks_up_canvas_colour_and_is_deterministic_for_a_seed() {
        let run = |seed: u32| {
            let mut pr = p(ImpastoMode::Bristle);
            pr.seed = seed;
            let mut s = ImpastoState::new(pr, [1.0, 0.0, 0.0]);
            s.start([1.0, 0.0, 0.0], [Some([0.0, 0.0, 1.0]); 3]);
            for _ in 0..5 {
                s.carry([Some([0.0, 0.0, 1.0]); 3], 1.0);
            }
            s.chan
        };
        assert_eq!(run(7), run(7));
        assert_ne!(run(7), run(8));
        // It moved from pure red towards the blue it passed over.
        assert!(run(7)[0][2] > 0.1);
    }

    #[test]
    fn zero_variation_gives_a_plain_mix() {
        let mut pr = p(ImpastoMode::SoftBlend);
        pr.variation = 0.0;
        let mut s = ImpastoState::new(pr, [1.0, 0.0, 0.0]);
        s.start([1.0, 0.0, 0.0], [None; 3]);
        assert_eq!(s.chan[0], [1.0, 0.0, 0.0]);
    }

    #[test]
    fn only_bristle_looks_carry_streak_channels() {
        assert_eq!(ImpastoState::new(p(ImpastoMode::Bristle), [0.0; 3]).channels(), 3);
        assert_eq!(ImpastoState::new(p(ImpastoMode::Knife), [0.0; 3]).channels(), 1);
        let s = ImpastoState::new(p(ImpastoMode::Bristle), [0.0; 3]);
        assert!((0..40).map(|l| s.channel_of(l)).collect::<std::collections::HashSet<_>>().len() >= 2);
    }

    #[test]
    fn knife_has_raised_edges_and_a_flat_middle() {
        let mid = tip_height(ImpastoMode::Knife, 0.0, 0.0, 20.0, 0.0, 0.0, 1);
        let edge = tip_height(ImpastoMode::Knife, 19.0, 0.0, 20.0, 0.0, 0.0, 1);
        assert!(edge > mid + 0.2, "edge {edge} mid {mid}");
    }

    #[test]
    fn dry_bristle_leaves_gaps_and_soft_does_not() {
        let cover = |m: ImpastoMode| -> f32 {
            (0..200).map(|i| tip_density(m, tip_height(m, i as f32 * 0.37 - 30.0, 0.0, 20.0, i as f32, 3.0, 5), 0.8)).sum::<f32>() / 200.0
        };
        assert!(cover(ImpastoMode::DryBristle) < 0.7 && cover(ImpastoMode::SoftBlend) > 0.9);
    }

    #[test]
    fn height_maps_are_deterministic_and_in_range() {
        for m in [ImpastoMode::Knife, ImpastoMode::Bristle, ImpastoMode::DryBristle, ImpastoMode::SoftBlend] {
            for i in 0..100 {
                let (u, v) = (i as f32 * 0.9 - 40.0, i as f32 * 0.3);
                let h = tip_height(m, u, v, 24.0, i as f32, 2.0, 9);
                assert!((0.0..=1.0).contains(&h));
                assert_eq!(h, tip_height(m, u, v, 24.0, i as f32, 2.0, 9));
            }
        }
    }

    #[test]
    fn modes_round_trip_their_keys() {
        for m in [ImpastoMode::Knife, ImpastoMode::Bristle, ImpastoMode::DryBristle, ImpastoMode::SoftBlend] {
            assert_eq!(ImpastoMode::parse(m.key()), Some(m));
        }
        assert_eq!(ImpastoMode::parse("nope"), None);
    }

    // ---- colour mixing fix ----

    #[test]
    fn mixing_a_colour_with_itself_returns_it_even_when_dark() {
        for c in [[0.0, 0.0, 0.0], [0.02, 0.02, 0.02], [1.0, 1.0, 1.0], [0.5, 0.5, 0.5], [0.9, 0.1, 0.1], [0.05, 0.2, 0.9]] {
            let m = mix_pigment(c, c, 0.5);
            for k in 0..3 {
                assert!((m[k] - c[k]).abs() < 0.01, "{c:?} mixed with itself gave {m:?}");
            }
        }
    }

    #[test]
    fn dark_pigment_mixes_stay_dark() {
        let m = mix_pigment([0.0, 0.0, 0.0], [0.1, 0.1, 0.1], 0.5);
        assert!(m.iter().all(|v| *v < 0.1), "black + dark grey lifted to {m:?}");
    }

    // ---- Stage 2: thickness ----

    #[test]
    fn thickness_modes_have_distinct_shapes() {
        use ImpastoMode::*;
        // Knife: a level plateau with a raised lip.
        let (plateau, lip) = (height_target(Knife, 0.5, 0.6, 0.75, 0.0), height_target(Knife, 1.0, 0.6, 0.75, 0.0));
        assert!(lip > plateau + 0.2, "lip {lip} plateau {plateau}");
        // Bristle: ridges well above the grooves between them.
        let (groove, ridge) = (height_target(Bristle, 0.2, 0.6, 0.75, 0.0), height_target(Bristle, 0.9, 0.6, 0.75, 0.0));
        assert!(ridge > groove + 0.2, "ridge {ridge} groove {groove}");
        // Soft blend stays low and smooth.
        assert!(height_target(SoftBlend, 1.0, 0.6, 0.75, 0.0) < plateau);
    }

    #[test]
    fn bristles_build_on_existing_paint_and_the_knife_scrapes_it() {
        use ImpastoMode::*;
        assert!(height_target(Bristle, 0.7, 0.6, 0.75, 0.8) > height_target(Bristle, 0.7, 0.6, 0.75, 0.0));
        assert_eq!(height_target(Knife, 0.7, 0.6, 0.75, 0.8), height_target(Knife, 0.7, 0.6, 0.75, 0.0));
    }

    #[test]
    fn zero_thickness_lays_no_paint_and_thickness_scales_the_relief() {
        for m in [ImpastoMode::Knife, ImpastoMode::Bristle, ImpastoMode::DryBristle, ImpastoMode::SoftBlend] {
            assert_eq!(height_target(m, 0.7, 0.0, 0.5, 0.0), 0.0);
            assert!(height_target(m, 0.7, 1.0, 0.5, 0.0) > height_target(m, 0.7, 0.3, 0.5, 0.0), "{m:?}");
        }
    }

    #[test]
    fn height_stroke_reads_the_base_and_commits_only_what_changed() {
        let mut base = Surface::new(height_format());
        base.fill_rect(Rect::new(0, 0, 10, 10), &[0.3]);
        let mut hs = HeightStroke::new(0.6);
        hs.set_base(Some(base));
        assert!((hs.get(2, 2) - 0.3).abs() < 0.001);
        hs.set(2, 2, 0.9);
        let out = hs.commit(1.0, None);
        assert!((out.rgba(2, 2)[0] - 0.9).abs() < 0.001);
        assert!((out.rgba(3, 3)[0] - 0.3).abs() < 0.001, "a neighbour in the same tile kept its thickness");
        assert_eq!(out.rgba(500, 500)[0], 0.0, "far from the stroke is bare canvas");
    }

    #[test]
    fn height_stroke_commit_follows_opacity_and_selection() {
        let mut hs = HeightStroke::new(0.6);
        hs.set_base(None);
        hs.set(5, 5, 0.8);
        let half = hs.commit(0.5, None);
        assert!((half.rgba(5, 5)[0] - 0.4).abs() < 0.01, "half opacity leaves half the relief");
        let mut hs = HeightStroke::new(0.6);
        hs.set_base(None);
        hs.set(5, 5, 0.8);
        let none_selected = Surface::new(PixelFormat::GRAY8);
        assert_eq!(hs.commit(1.0, Some(&none_selected)).rgba(5, 5)[0], 0.0, "outside the selection nothing is raised");
    }

    #[test]
    fn flat_paint_is_not_shaded_but_slopes_follow_the_light() {
        let (s, g) = surface_light(0.5, 0.5, 0.5, 0.5, 0.5, &Lighting::default());
        assert!(s.abs() < 1e-6 && g.abs() < 1e-6, "flat gave {s} {g}");
        let from_left = Lighting { azimuth_deg: 180.0, elevation_deg: 45.0, relief: 1.0 };
        let (facing, _) = surface_light(0.5, 0.4, 0.6, 0.5, 0.5, &from_left);
        let (away, _) = surface_light(0.5, 0.6, 0.4, 0.5, 0.5, &from_left);
        assert!(facing > 0.0 && away < 0.0, "facing {facing} away {away}");
    }

    #[test]
    fn lighting_direction_and_relief_change_the_shading() {
        // A gentle slope, so neither strength is clamped at the shade limit.
        let slope = |l: Lighting| surface_light(0.5, 0.49, 0.51, 0.5, 0.5, &l).0;
        let left = Lighting { azimuth_deg: 180.0, elevation_deg: 45.0, relief: 1.0 };
        let right = Lighting { azimuth_deg: 0.0, ..left };
        assert!(slope(left) > 0.0 && slope(right) < 0.0);
        assert!(slope(Lighting { relief: 2.0, ..left }) > slope(left));
        assert_eq!(slope(Lighting { relief: 0.0, ..left }), 0.0);
    }

    #[test]
    fn lighting_a_region_never_touches_flat_or_transparent_pixels_or_alpha() {
        let w = 3;
        let flat = vec![0.0f32; (w + 2) * 3];
        let mut px = vec![[0.5, 0.5, 0.5, 1.0]; w];
        light_region(&mut px, w, &flat, &Lighting::default());
        assert!(px.iter().all(|p| *p == [0.5, 0.5, 0.5, 1.0]));
        let mut ramp = flat.clone();
        for (i, v) in [0.0, 0.2, 0.4, 0.6, 0.8].iter().enumerate() {
            ramp[(w + 2) + i] = *v;
        }
        let mut lit = vec![[0.5, 0.5, 0.5, 1.0]; w];
        light_region(&mut lit, w, &ramp, &Lighting { azimuth_deg: 180.0, elevation_deg: 45.0, relief: 1.0 });
        assert_ne!(lit[1], [0.5, 0.5, 0.5, 1.0]);
        assert_eq!(lit[1][3], 1.0, "alpha is the paint's own");
        let mut clear = vec![[0.5, 0.5, 0.5, 0.0]; w];
        light_region(&mut clear, w, &ramp, &Lighting::default());
        assert!(clear.iter().all(|p| *p == [0.5, 0.5, 0.5, 0.0]));
    }
}

#[cfg(test)]
mod flush_tests {
    use super::*;

    fn all(s: &Surface) -> Vec<f32> {
        let mut v = Vec::new();
        s.read_region_into(Rect::new(0, 0, 640, 128), &mut v);
        v
    }

    #[test]
    fn incremental_flushes_match_a_full_commit_and_drop_the_speculative_tail() {
        let mut core = HeightStroke::new(0.8);
        let mut preview = None;
        for step in 0..8 {
            core.set(step * 70, 10, 0.5);
            core.flush(&mut preview, None);
            // The tail is painted on a clone and must not reach the next accepted state.
            let (mut tail, mut shown) = (core.clone(), preview.clone());
            tail.set(step * 70 + 3, 90, 0.9);
            tail.flush(&mut shown, None);
            assert_eq!(all(shown.as_ref().unwrap()), all(&tail.clone().commit(1.0, None)));
            assert_eq!(all(preview.as_ref().unwrap()), all(&core.clone().commit(1.0, None)));
        }
    }
}
