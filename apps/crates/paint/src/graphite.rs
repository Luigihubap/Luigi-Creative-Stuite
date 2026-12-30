//! Graphite Pencil: the graphite behaviour of the one Mixer Brush engine.
//!
//! There is no second engine. The Mixer Brush's dab loop still turns pointer input into dabs
//! (pressure, tilt, smoothing, spacing, selection, locks, undo all come from it); when
//! [`GraphiteSettings::enabled`] each dab is handed to [`apply_dab`] here instead of mixing
//! colour. That is the same arrangement as [`crate::acrylic`].
//!
//! # Model (behavioural, our own)
//!
//! Graphite is not paint. A pencil lays down *density* (0 = bare paper, 1 = solid lead), and what
//! it can lay down is decided by three things:
//!
//! * **The paper.** [`Paper`] is a procedural, world-fixed height field: warped, rotated octaves of
//!   gradient noise (no lattice is ever visible, nothing tiles), curved fibre strands and sparse
//!   pits. A pixel is a *peak* (it catches lead at once) or a *valley* (it only fills under pressure
//!   or after repeated passes). The same paper lies under every layer, so a sketch and the shading
//!   on another layer share one grain.
//! * **The pencil.** Each grade ([`PencilGrade`]) has its own softness (how fast it deposits), a
//!   ceiling (an H pencil can never get as dark as an 8B, however hard it is pressed) and a tooth
//!   sensitivity (hard leads skate over the peaks and show the grain; soft leads fill it).
//! * **The hand.** Pressure (and a tilted pen, which lays the side of the lead flat) sets how
//!   far into the valleys the lead reaches; stroke variation wobbles pressure along a stroke and
//!   between strokes; the lead's own micro-ridges leave faint streaks along the stroke.
//!
//! Each dab moves a pixel's density a fraction of the way to the grade's ceiling, scaled by the
//! distance the dab advanced (so spacing does not change the result). Because the valleys fill as
//! density rises, a light pass is grainy and a heavy, repeated one burnishes smooth: graphite
//! *builds up* instead of just getting more opaque.
//!
//! The deposit lands as alpha of a dark grey (graphite tone) on a transparent layer, or moves an
//! opaque paper layer's pixel towards that tone, so the same engine draws the sketch layer and the
//! shading, and the result composites like pencil on paper.

use crate::impasto::hash01;
use crate::mixer::{MixerSettings, MixerState};
use crate::retouch::{Footprint, Region, alpha_index, over_native};
use labsgraphics_color::PixelFormat;
use labsgraphics_raster::{from_rgba_into, to_rgba};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

/// Pencil grades, hardest to softest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, craft_ui_macros::PlainData)]
pub enum PencilGrade {
    H,
    #[serde(rename = "HB")]
    Hb,
    #[default]
    #[serde(rename = "2B")]
    B2,
    #[serde(rename = "4B")]
    B4,
    #[serde(rename = "6B")]
    B6,
    #[serde(rename = "8B")]
    B8,
}

impl PencilGrade {
    pub const ALL: [PencilGrade; 6] = [Self::H, Self::Hb, Self::B2, Self::B4, Self::B6, Self::B8];

    pub fn label(self) -> &'static str {
        match self {
            Self::H => "H",
            Self::Hb => "HB",
            Self::B2 => "2B",
            Self::B4 => "4B",
            Self::B6 => "6B",
            Self::B8 => "8B",
        }
    }

    /// (ceiling density, deposit per full pass, tooth sensitivity, lead tone).
    fn lead(self) -> (f32, f32, f32, [f32; 3]) {
        match self {
            Self::H => (0.36, 0.30, 1.15, [0.20, 0.21, 0.23]),
            Self::Hb => (0.55, 0.45, 1.00, [0.16, 0.165, 0.18]),
            Self::B2 => (0.72, 0.62, 0.88, [0.12, 0.125, 0.135]),
            Self::B4 => (0.86, 0.90, 0.74, [0.10, 0.10, 0.11]),
            Self::B6 => (0.94, 1.10, 0.62, [0.085, 0.085, 0.09]),
            Self::B8 => (0.985, 1.30, 0.52, [0.07, 0.07, 0.075]),
        }
    }
}

/// How the paper's surface looks: how deep and how coarse the tooth is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, craft_ui_macros::PlainData)]
#[serde(rename_all = "camelCase")]
pub enum PaperTexture {
    /// Hot-pressed, plate-like: fine, shallow tooth, few fibres.
    Smooth,
    /// Ordinary drawing paper.
    #[default]
    Natural,
    /// Cold-pressed, toothy paper: coarse, deep tooth.
    Rough,
}

/// What kind of mark the pencil makes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, craft_ui_macros::PlainData)]
#[serde(rename_all = "camelCase")]
pub enum ShadeStyle {
    /// Sharp point: sketch lines, contours, details.
    #[default]
    Line,
    /// Broad, airy graphite for smooth transitions; builds slowly.
    Soft,
    /// Heavy, packed graphite that fills the paper's tooth.
    Dense,
    /// Parallel hatching lines.
    Hatch,
    /// Hatching that grows a crossing set of lines as the graphite builds up.
    CrossHatch,
    /// Blending stump: smooths and spreads the graphite already on the paper, filling the tooth.
    Blend,
}

/// Graphite Pencil options. Part of [`crate::mixer::MixerSettings`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, craft_ui_macros::PlainData)]
#[serde(default, rename_all = "camelCase")]
pub struct GraphiteSettings {
    /// Graphite behaviour on. Off keeps the plain Mixer Brush (and Acrylic) exactly as they were.
    pub enabled: bool,
    pub grade: PencilGrade,
    /// How hard the pencil is pressed (light .. dark line). 0..1.
    pub darkness: f32,
    /// The most graphite the pencil may leave, as a share of the grade's ceiling. 0..1.
    pub opacity: f32,
    /// How deep the paper's tooth is (0 = smooth film, 1 = deep tooth). 0..1.
    pub grain: f32,
    /// Size of the paper tooth (0 fine .. 1 coarse). 0..1.
    pub grain_size: f32,
    pub texture: PaperTexture,
    /// Stroke variation: pressure wobble along a stroke, difference between strokes. 0..1.
    pub variation: f32,
    /// Streaks the lead leaves along a stroke (0 none .. 1 pronounced). 0..1.
    pub streaks: f32,
    /// How fast repeated strokes darken. 0..1.
    pub buildup: f32,
    pub shading: ShadeStyle,
    /// Hatching angle in degrees (0..180) when the lines are not following the stroke.
    pub hatch_angle: f32,
    /// Distance between hatch lines (0 tight .. 1 wide). 0..1.
    pub hatch_spacing: f32,
    /// Hatch lines run along the stroke (as drawn by hand) instead of at a fixed angle.
    pub follow_stroke: bool,
}

impl Default for GraphiteSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            grade: PencilGrade::B2,
            darkness: 0.62,
            opacity: 1.0,
            grain: 0.6,
            grain_size: 0.4,
            texture: PaperTexture::Natural,
            variation: 0.35,
            streaks: 0.5,
            buildup: 0.5,
            shading: ShadeStyle::Line,
            hatch_angle: 45.0,
            hatch_spacing: 0.35,
            follow_stroke: true,
        }
    }
}

/// The settings resolved for the per-pixel loop.
#[derive(Clone, Copy, Debug)]
pub struct Shaping {
    /// The most density the pencil reaches.
    pub cap: f32,
    /// Deposit per full pass at full push.
    pub rate: f32,
    /// How much the tooth matters (valley depth), already with Grain and the paper texture.
    pub depth: f32,
    /// How much of the tooth fills as density rises, 0..1.
    pub fill: f32,
    /// Push of the pencil before pressure, from Darkness.
    pub push_gain: f32,
    /// Lead streaks across the stroke.
    pub streak: f32,
    pub variation: f32,
    pub edge_pow: f32,
    pub tone: [f32; 3],
    pub tone_lum: f32,
    pub paper: Paper,
    pub style: ShadeStyle,
    pub hatch_angle: f32,
    pub hatch_spacing: f32,
    pub follow: bool,
}

fn c01(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

impl GraphiteSettings {
    pub fn shaping(&self) -> Shaping {
        let (dmax, rate, bite, tone) = self.grade.lead();
        let (cell, tex_depth, fibre, streak) = match self.texture {
            PaperTexture::Smooth => (1.25, 0.55, 0.25, 0.55),
            PaperTexture::Natural => (1.7, 0.85, 0.6, 1.0),
            PaperTexture::Rough => (2.6, 1.2, 1.0, 1.3),
        };
        let grain = c01(self.grain);
        let (style_rate, style_depth, style_fill, edge_pow) = match self.shading {
            ShadeStyle::Line => (1.2, 1.0, 0.55, 0.8),
            ShadeStyle::Soft => (0.85, 1.1, 0.35, 1.5),
            ShadeStyle::Dense => (0.9, 0.8, 0.95, 0.7),
            ShadeStyle::Hatch | ShadeStyle::CrossHatch => (1.0, 1.0, 0.5, 0.8),
            ShadeStyle::Blend => (1.0, 1.0, 0.5, 1.2),
        };
        let spacing = 1.6 + c01(self.hatch_spacing) * 9.0;
        Shaping {
            cap: dmax * c01(self.opacity),
            rate: rate * (0.55 + 1.1 * c01(self.buildup)) * (0.3 + 1.1 * c01(self.darkness)) * style_rate,
            depth: 1.5 * tex_depth * (0.12 + 1.1 * grain) * bite * style_depth,
            fill: style_fill,
            push_gain: 0.40 + 0.75 * c01(self.darkness),
            streak: streak * (0.25 + 0.75 * grain) * 2.0 * c01(self.streaks),
            variation: c01(self.variation),
            edge_pow,
            tone,
            tone_lum: 0.2126 * tone[0] + 0.7152 * tone[1] + 0.0722 * tone[2],
            paper: Paper { cell: cell * (0.6 + 1.6 * c01(self.grain_size)), fibre, seed: 0x6A_91_7E },
            style: self.shading,
            hatch_angle: if self.hatch_angle.is_finite() { self.hatch_angle.rem_euclid(180.0).to_radians() } else { 0.0 },
            hatch_spacing: spacing,
            follow: self.follow_stroke,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Noise
// ---------------------------------------------------------------------------------------------

fn hash_u32(a: i32, b: i32, seed: u32) -> u32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA6B) ^ seed.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h
}

fn grad_table() -> &'static [[f32; 2]; 64] {
    static T: OnceLock<[[f32; 2]; 64]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = [[0.0; 2]; 64];
        for (i, g) in t.iter_mut().enumerate() {
            // Evenly spread directions, but visited in a scrambled order so neighbours differ.
            let a = ((i * 37) % 64) as f32 / 64.0 * std::f32::consts::TAU + 0.11;
            *g = [a.cos(), a.sin()];
        }
        t
    })
}

#[inline]
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Gradient (Perlin) noise, roughly -1..1.
fn perlin(x: f32, y: f32, seed: u32) -> f32 {
    let g = grad_table();
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (ix, iy) = (x0 as i32, y0 as i32);
    let dot = |cx: i32, cy: i32, dx: f32, dy: f32| {
        let v = g[(hash_u32(cx, cy, seed) & 63) as usize];
        v[0] * dx + v[1] * dy
    };
    let n00 = dot(ix, iy, fx, fy);
    let n10 = dot(ix + 1, iy, fx - 1.0, fy);
    let n01 = dot(ix, iy + 1, fx, fy - 1.0);
    let n11 = dot(ix + 1, iy + 1, fx - 1.0, fy - 1.0);
    let (u, v) = (fade(fx), fade(fy));
    let top = n00 + (n10 - n00) * u;
    let bot = n01 + (n11 - n01) * u;
    (top + (bot - top) * v) * 1.4
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---------------------------------------------------------------------------------------------
// Paper
// ---------------------------------------------------------------------------------------------

/// The paper's tooth: a height field over document pixels, 0 = deepest valley, 1 = highest peak.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paper {
    /// Feature size of the finest tooth, px.
    pub cell: f32,
    /// Strength of the fibre strands, 0..1.
    pub fibre: f32,
    pub seed: u32,
}

#[inline]
fn rot(u: f32, v: f32, a: f32) -> (f32, f32) {
    let (s, c) = a.sin_cos();
    (u * c - v * s, u * s + v * c)
}

impl Paper {
    fn key(&self) -> u64 {
        (u64::from(self.cell.to_bits()) << 32) ^ (u64::from(self.fibre.to_bits()) << 11) ^ u64::from(self.seed)
    }

    /// The height at document pixel (`x`, `y`), 0..1.
    pub fn height(&self, x: f32, y: f32) -> f32 {
        let inv = 1.0 / self.cell.max(0.2);
        let (px, py) = (x * inv, y * inv);
        let s = self.seed;
        // Domain warp: bends the whole texture so no regular lattice survives anywhere.
        let w1 = perlin(px * 0.19 + 17.3, py * 0.19 - 4.1, s ^ 0x11);
        let w2 = perlin(px * 0.19 - 9.7, py * 0.19 + 31.2, s ^ 0x22);
        let (u, v) = (px + 1.8 * w1, py + 1.8 * w2);
        // Tooth: three octaves of gradient noise, each on its own rotated lattice, so the grain is
        // isotropic speckle rather than blobs; the finest is about one pixel.
        let (a1, b1) = rot(u, v, 0.61);
        let (a2, b2) = rot(u, v, 1.93);
        let (a3, b3) = rot(u, v, 3.37);
        let n1 = perlin(a1 * 0.55, b1 * 0.55, s ^ 0x33);
        let n2 = perlin(a2 * 0.95 + 5.5, b2 * 0.95 - 2.3, s ^ 0x44);
        let n3 = perlin(a3 * 1.55 - 8.1, b3 * 1.55 + 1.7, s ^ 0x55);
        let mottle = perlin(px * 0.035 + 2.0, py * 0.035 + 9.0, s ^ 0x99);
        let mut h = 0.5 + 0.9 * (0.30 * n1 + 0.40 * n2 + 0.30 * n3) + 0.06 * mottle;
        // Fibres: short curved strands lying in the surface, some raised, some pressed in.
        if self.fibre > 0.0 {
            h += self.fibre * 0.11 * strands(px + 0.5 * w1, py + 0.5 * w2, s);
        }
        // Sparse pits that stay white until the pencil is pushed hard.
        let pit = perlin(u * 1.9 + 40.0, v * 1.9 - 12.0, s ^ 0x88);
        h -= 0.40 * smoothstep(0.38, 0.62, -pit);
        h.clamp(0.0, 1.0)
    }
}

/// Fibre strands over a 3 x 3 neighbourhood of 11-cell squares, -1 (pressed-in) .. 1 (raised).
fn strands(u: f32, v: f32, seed: u32) -> f32 {
    const CS: f32 = 11.0;
    let (gx, gy) = ((u / CS).floor() as i32, (v / CS).floor() as i32);
    let mut acc = 0.0;
    for j in -1..=1 {
        for i in -1..=1 {
            let (cx, cy) = (gx + i, gy + j);
            let h1 = hash_u32(cx, cy, seed ^ 0x91);
            if h1 & 3 == 0 {
                continue;
            }
            let h2 = hash_u32(cx, cy, seed ^ 0xA3);
            let f = |h: u32, sh: u32| ((h >> sh) & 0xFF) as f32 / 255.0;
            let (ox, oy) = ((cx as f32 + f(h1, 8)) * CS, (cy as f32 + f(h1, 16)) * CS);
            let ang = f(h1, 24) * std::f32::consts::PI;
            let half = 2.5 + 7.0 * f(h2, 0);
            let (ax, ay) = (ang.cos(), ang.sin());
            let (rx, ry) = (u - ox, v - oy);
            let t = (rx * ax + ry * ay).clamp(-half, half);
            let (qx, qy) = (rx - t * ax, ry - t * ay);
            let d = (qx * qx + qy * qy).sqrt();
            let w = 0.5 + 0.35 * f(h2, 8);
            let end = 1.0 - smoothstep(half * 0.6, half, t.abs());
            let amp = (0.55 + 0.45 * f(h2, 16)) * if h2 & 0x0100_0000 != 0 { 1.0 } else { -0.8 };
            acc += amp * smoothstep(w, w * 0.25, d) * end;
        }
    }
    acc.clamp(-1.0, 1.0)
}

const TILE: i32 = 64;
const MAX_TILES: usize = 6000;

type TileKey = (i32, i32, u64);

thread_local! {
    static TILES: RefCell<HashMap<TileKey, Rc<Vec<u8>>>> = RefCell::new(HashMap::new());
}

/// The paper over one 64 px tile, quantised to 8 bits. Pure per pixel, so the tile edges are
/// invisible; cached because heavy strokes cross the same pixels many times.
fn paper_tile(p: &Paper, tx: i32, ty: i32) -> Rc<Vec<u8>> {
    let key = (tx, ty, p.key());
    TILES.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(v) = t.get(&key) {
            return v.clone();
        }
        if t.len() >= MAX_TILES {
            t.clear();
        }
        let mut data = Vec::with_capacity((TILE * TILE) as usize);
        for j in 0..TILE {
            for i in 0..TILE {
                let (x, y) = ((tx * TILE + i) as f32 + 0.5, (ty * TILE + j) as f32 + 0.5);
                data.push((p.height(x, y) * 255.0 + 0.5) as u8);
            }
        }
        let rc = Rc::new(data);
        t.insert(key, rc.clone());
        rc
    })
}

struct PaperReader<'a> {
    paper: &'a Paper,
    tx: i32,
    ty: i32,
    tile: Option<Rc<Vec<u8>>>,
}

impl<'a> PaperReader<'a> {
    fn new(paper: &'a Paper) -> Self {
        Self { paper, tx: i32::MIN, ty: i32::MIN, tile: None }
    }

    #[inline]
    fn at(&mut self, x: i32, y: i32) -> f32 {
        let (tx, ty) = (x.div_euclid(TILE), y.div_euclid(TILE));
        if self.tile.is_none() || tx != self.tx || ty != self.ty {
            self.tile = Some(paper_tile(self.paper, tx, ty));
            (self.tx, self.ty) = (tx, ty);
        }
        let (i, j) = (x.rem_euclid(TILE), y.rem_euclid(TILE));
        self.tile.as_ref().map_or(0.5, |t| f32::from(t[(j * TILE + i) as usize]) / 255.0)
    }
}

/// The paper height a pencil with these settings meets at document pixel (`x`, `y`).
pub fn paper_height(g: &GraphiteSettings, x: i32, y: i32) -> f32 {
    PaperReader::new(&g.shaping().paper).at(x, y)
}

// ---------------------------------------------------------------------------------------------
// Hatching
// ---------------------------------------------------------------------------------------------

/// One set of parallel hatch lines through (`px`, `py`) relative to the dab, running along `dir`.
/// `along` is the position along the lines (px) used to break them up. 0..1.
fn hatch_lines(sp: f32, dir: (f32, f32), px: f32, py: f32, along: f32, seed: u32, density: f32) -> f32 {
    let across = px * -dir.1 + py * dir.0;
    // Hand-drawn lines drift: the whole set bends gently instead of running ruler-straight.
    let drift = sp * 0.45 * perlin(along / (sp * 15.0 + 20.0), across / (sp * 11.0), seed ^ 0x5E);
    let fr = (across + drift) / sp;
    let k = fr.round();
    let dd = (fr - k).abs() * 2.0;
    let width = 0.34 + 0.34 * density;
    let line = smoothstep(width, width * 0.35, dd);
    if line <= 0.0 {
        return 0.0;
    }
    // Each line has its own strength and breaks up along its length, like a hand-drawn one.
    let ki = k as i32;
    let strength = 0.55 + 0.45 * hash01(ki, 7, seed);
    let gate = smoothstep(-0.42, -0.08, perlin(along / (sp * 8.0 + 6.0), k * 3.71, seed ^ 0x4C));
    line * strength * gate
}

// ---------------------------------------------------------------------------------------------
// The dab
// ---------------------------------------------------------------------------------------------

/// Add one graphite dab to `work`. Called by the Mixer dab loop when graphite is on.
pub fn apply_dab(work: &mut Region, fp: &Footprint, fmt: PixelFormat, m: &MixerSettings, state: &mut MixerState, lock_transparency: bool) {
    let s = m.graphite.shaping();
    let (cx, cy) = (fp.dab.center.x, fp.dab.center.y);
    let r = fp.dab.radius.max(0.5);

    // --- stroke frame: start of a stroke, distance advanced, smoothed direction -----------------
    let new_stroke = state.last_dab.is_none_or(|(i, ..)| fp.index <= i);
    if new_stroke {
        state.seed = (hash01(cx as i32, cy as i32, 0x6A41) * 16_777_215.0) as u32;
        state.dir = (0.0, 0.0);
        state.travelled = 0.0;
    }
    let mut step = 0.0f32;
    if !new_stroke && let Some((_, lx, ly)) = state.last_dab {
        let (dx, dy) = ((cx - lx) as f32, (cy - ly) as f32);
        step = dx.hypot(dy);
        if !step.is_finite() {
            step = 0.0;
        }
        if step > 1e-3 {
            let nd = (dx / step, dy / step);
            let d = if state.dir == (0.0, 0.0) { nd } else { (state.dir.0 * 0.7 + nd.0 * 0.3, state.dir.1 * 0.7 + nd.1 * 0.3) };
            let l = d.0.hypot(d.1).max(1e-6);
            state.dir = (d.0 / l, d.1 / l);
        }
    }
    let after = state.travelled + step;
    let dir = if state.dir == (0.0, 0.0) { (fp.dab.angle.cos(), fp.dab.angle.sin()) } else { state.dir };
    let seed = state.seed;

    // How much of a full pass this dab is: the distance it advanced over the tip's diameter.
    let exponent = if new_stroke { 0.06 } else { (step / (2.0 * r)).clamp(0.0, 1.0) };

    if s.style == ShadeStyle::Blend {
        blend_dab(work, fp, &fmt, &s, state, new_stroke, step, r, cx, cy, after);
        return;
    }

    // --- hand: pressure, variation, tilt ------------------------------------------------------
    let alpha = fp.dab.alpha.clamp(0.0, 1.0);
    if alpha > 1e-4 {
        let var = s.variation;
        let stroke_gain = 1.0 + var * 0.7 * (hash01(11, 3, seed) - 0.5);
        let wobble = 1.0 + var * 0.5 * perlin(after / (r * 6.0 + 10.0), 0.37, seed);
        let jitter = 1.0 + var * 0.10 * (hash01(fp.index as i32, 5, seed) - 0.5);
        let tilt = (1.0 - fp.dab.proj_scale).clamp(0.0, 0.9);
        // The side of a tilted lead lays down lighter graphite that rides the tooth.
        let pressure = alpha * fp.dab.opacity.clamp(0.0, 1.0);
        let push = pressure.powf(0.8) * s.push_gain * stroke_gain * wobble * jitter * (1.0 - 0.35 * tilt);
        let depth = s.depth * (1.0 + 0.6 * tilt);
        let tooth_gain = (depth / 1.1).clamp(0.0, 0.75);

        let bounds = fp.rect.intersect(&work.rect);
        let a_idx = alpha_index(&fmt);
        let mut tone = vec![0.0f32; fmt.channels()];
        from_rgba_into(&fmt, [s.tone[0], s.tone[1], s.tone[2], 1.0], &mut tone);
        if let Some(ai) = a_idx {
            tone[ai] = 1.0;
        }
        let mut paper = PaperReader::new(&s.paper);
        let cross = s.style == ShadeStyle::CrossHatch;
        let hatching = matches!(s.style, ShadeStyle::Hatch | ShadeStyle::CrossHatch);
        let fixed_dir = (s.hatch_angle.cos(), s.hatch_angle.sin());
        // Cross set: 62 degrees off the first, as a hand turns the paper.
        let (cs, cc) = 1.08f32.sin_cos();
        let rot_dir = |d: (f32, f32)| (d.0 * cc - d.1 * cs, d.0 * cs + d.1 * cc);
        let lane_scale = (0.9 + 0.03 * r).min(1.5);

        for y in bounds.y0..bounds.y1 {
            for x in bounds.x0..bounds.x1 {
                let cov = fp.at(x, y);
                if cov <= 1e-4 {
                    continue;
                }
                let prof = (cov / alpha).clamp(0.0, 1.0);
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let (dx, dy) = (fx - cx as f32, fy - cy as f32);
                let along_px = after + dx * dir.0 + dy * dir.1;

                // The lead's micro-ridges leave faint streaks along the stroke.
                let lane = if s.streak > 0.0 {
                    let across = dx * -dir.1 + dy * dir.0;
                    1.0 + 0.32 * s.streak * (0.4 + 0.6 * var) * perlin(across / lane_scale, along_px / (lane_scale * 13.0), seed ^ 0x2B)
                } else {
                    1.0
                };

                let px = work.px(x, y);
                let a_px = a_idx.map_or(1.0, |i| px[i]);
                let rgba = to_rgba(&fmt, px);
                let lum = 0.2126 * rgba[0] + 0.7152 * rgba[1] + 0.0722 * rgba[2];
                let dark = ((1.0 - lum) / (1.0 - s.tone_lum).max(1e-3)).clamp(0.0, 1.0);
                let transparent = a_px < 0.999;
                let d_cur = if transparent { a_px } else { dark };
                if d_cur >= s.cap {
                    continue;
                }

                let mut line = 1.0;
                if hatching {
                    let ramp = if cross { 0.75 } else { 0.0 };
                    let (d1, o1, d2, o2) = if s.follow {
                        (dir, (dx, dy), rot_dir(dir), (dx, dy))
                    } else {
                        (fixed_dir, (fx, fy), rot_dir(fixed_dir), (fx, fy))
                    };
                    let al1 = if s.follow { along_px } else { fx * d1.0 + fy * d1.1 };
                    let al2 = if s.follow { along_px } else { fx * d2.0 + fy * d2.1 };
                    let l1 = hatch_lines(s.hatch_spacing, d1, o1.0, o1.1, al1, seed, d_cur);
                    let l2 = if ramp > 0.0 { ramp * hatch_lines(s.hatch_spacing, d2, o2.0, o2.1, al2, seed ^ 0x9D, d_cur) } else { 0.0 };
                    line = l1.max(l2);
                }

                let reach = push * prof.powf(s.edge_pow) * lane * (0.07 + 1.45 * line);
                if reach <= 0.01 {
                    continue;
                }
                // Graphite fills the paper's valleys as it builds up.
                let fill = s.fill * d_cur.powf(1.5);
                let paper_h = paper.at(x, y);
                let need = (1.0 - paper_h) * depth * (1.0 - fill).max(0.04);
                let catch = smoothstep(need - 0.18, need + 0.18, reach);
                if catch <= 0.0 {
                    continue;
                }
                // Peaks hold more lead than the slopes beside them, even where both are reached.
                let tooth = 1.0 - tooth_gain * (1.0 - paper_h);
                let amount = (catch * tooth * s.rate * (0.08 + 0.92 * reach.min(1.0).powf(1.3))).min(0.97);
                let per_dab = 1.0 - (1.0 - amount).powf(exponent);
                let d_new = d_cur + (s.cap - d_cur) * per_dab;
                let k = if transparent { (d_new - a_px) / (1.0 - a_px).max(1e-4) } else { (d_new - d_cur) / (1.0 - d_cur).max(1e-4) };
                if k > 0.0 {
                    over_native(&fmt, work.px_mut(x, y), &tone, k.min(1.0), lock_transparency);
                }
            }
        }
    }
    state.travelled = after;
    state.last_dab = Some((fp.index, cx, cy));
}


/// The graphite density of a pixel (alpha on a transparent layer, darkness on paper).
fn density(fmt: &PixelFormat, px: &[f32], a_idx: Option<usize>, tone_lum: f32) -> (f32, bool) {
    let a = a_idx.map_or(1.0, |i| px[i]);
    if a < 0.999 {
        return (a, true);
    }
    let c = to_rgba(fmt, px);
    let lum = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    (((1.0 - lum) / (1.0 - tone_lum).max(1e-3)).clamp(0.0, 1.0), false)
}

/// Blending stump: pulls each pixel under the tip towards the average of its neighbourhood, which
/// spreads graphite into the paper's valleys and softens grain and streaks into smooth tone. It
/// moves graphite around (and thins it a little at the rim); it never adds any.
#[allow(clippy::too_many_arguments)]
fn blend_dab(work: &mut Region, fp: &Footprint, fmt: &PixelFormat, s: &Shaping, state: &mut MixerState, new_stroke: bool, step: f32, r: f32, cx: f64, cy: f64, after: f32) {
    let bounds = fp.rect.intersect(&work.rect);
    let (w, h) = (bounds.width().max(0) as usize, bounds.height().max(0) as usize);
    if w > 0 && h > 0 {
        let a_idx = alpha_index(fmt);
        let mut d = vec![0.0f32; w * h];
        let mut transparent = true;
        for y in 0..h {
            for x in 0..w {
                let (v, t) = density(fmt, work.px(bounds.x0 + x as i32, bounds.y0 + y as i32), a_idx, s.tone_lum);
                d[y * w + x] = v;
                transparent = t;
            }
        }
        // Box blur, radius a third of the tip.
        let rad = ((r * 0.35).round() as i32).clamp(1, 24);
        let blur = |src: &[f32], horizontal: bool| -> Vec<f32> {
            let mut out = vec![0.0f32; src.len()];
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    let (mut acc, mut n) = (0.0, 0.0);
                    for k in -rad..=rad {
                        let (xx, yy) = if horizontal { (x + k, y) } else { (x, y + k) };
                        if xx >= 0 && yy >= 0 && xx < w as i32 && yy < h as i32 {
                            acc += src[yy as usize * w + xx as usize];
                            n += 1.0;
                        }
                    }
                    out[y as usize * w + x as usize] = acc / n;
                }
            }
            out
        };
        let mean = blur(&blur(&d, true), false);
        let exponent = if new_stroke { 0.06 } else { (step / (2.0 * r)).clamp(0.0, 1.0) };
        let strength = (0.35 + 0.65 * fp.dab.opacity.clamp(0.0, 1.0)) * (0.5 + 0.5 * s.push_gain.min(1.0));
        let mut tone = vec![0.0f32; fmt.channels()];
        from_rgba_into(fmt, [s.tone[0], s.tone[1], s.tone[2], 1.0], &mut tone);
        let alpha = fp.dab.alpha.max(1e-4);
        for y in 0..h {
            for x in 0..w {
                let (px, py) = (bounds.x0 + x as i32, bounds.y0 + y as i32);
                let cov = (fp.at(px, py) / alpha).clamp(0.0, 1.0) * fp.dab.alpha.clamp(0.0, 1.0);
                if cov <= 1e-3 {
                    continue;
                }
                let cur = d[y * w + x];
                let amt = 1.0 - (1.0 - (cov * strength).clamp(0.0, 0.95)).powf(exponent.max(0.02));
                let new = cur + (mean[y * w + x] - cur) * amt;
                if (new - cur).abs() < 1e-5 {
                    continue;
                }
                let out = work.px_mut(px, py);
                if transparent {
                    out.copy_from_slice(&tone);
                    if let Some(ai) = a_idx {
                        out[ai] = new.clamp(0.0, 1.0);
                    }
                } else {
                    let g = 1.0 - (1.0 - s.tone_lum) * new.clamp(0.0, 1.0);
                    let mut c = vec![0.0f32; fmt.channels()];
                    from_rgba_into(fmt, [g, g, g, 1.0], &mut c);
                    if let Some(ai) = a_idx {
                        c[ai] = 1.0;
                    }
                    out.copy_from_slice(&c);
                }
            }
        }
    }
    let _ = (cx, cy);
    state.travelled = after;
    state.last_dab = Some((fp.index, fp.dab.center.x, fp.dab.center.y));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::apply_mixer_stroke;
    use crate::{BrushSettings, Stroke, StrokePoint};
    use labsgraphics_geom::Rect;
    use labsgraphics_raster::Surface;

    fn settings(grade: PencilGrade, darkness: f32) -> MixerSettings {
        MixerSettings { graphite: GraphiteSettings { enabled: true, grade, darkness, variation: 0.0, ..Default::default() }, ..Default::default() }
    }

    fn line(size: f32, y: f64, x0: f64, x1: f64) -> Stroke {
        Stroke {
            brush: BrushSettings { size, hardness: 0.5, spacing: 0.1, pressure_size: false, flow: 0.9, ..Default::default() },
            points: vec![StrokePoint::new(x0, y, 1.0), StrokePoint::new(x1, y, 1.0)],
        }
    }

    /// Paint `passes` identical strokes onto a transparent layer and return the alpha samples
    /// along the middle of the line.
    fn paint(m: &MixerSettings, passes: usize, size: f32) -> Vec<f32> {
        let mut s = Surface::new(PixelFormat::RGBA8);
        for _ in 0..passes {
            let mut st = MixerState::default();
            apply_mixer_stroke(&mut s, None, &line(size, 40.0, 20.0, 180.0), m, &mut st, None, false).unwrap();
        }
        (40..160).map(|x| s.rgba(x, 40)[3]).collect()
    }

    fn mean(v: &[f32]) -> f32 {
        v.iter().sum::<f32>() / v.len() as f32
    }

    fn cv(v: &[f32]) -> f32 {
        let m = mean(v);
        (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt() / m.max(1e-6)
    }

    #[test]
    fn repeated_strokes_build_up_and_stop_at_the_grades_ceiling() {
        let m = settings(PencilGrade::B4, 0.6);
        let (one, three, many) = (mean(&paint(&m, 1, 12.0)), mean(&paint(&m, 3, 12.0)), mean(&paint(&m, 14, 12.0)));
        assert!(three > one * 1.25, "{one} → {three}");
        assert!(many > three, "{three} → {many}");
        assert!(many <= PencilGrade::B4.lead().0 + 0.02, "{many}");
    }

    #[test]
    fn softer_grades_go_darker_than_harder_ones() {
        let dark = |g| mean(&paint(&settings(g, 0.8), 8, 12.0));
        let (h, hb, b2, b8) = (dark(PencilGrade::H), dark(PencilGrade::Hb), dark(PencilGrade::B2), dark(PencilGrade::B8));
        assert!(h < hb && hb < b2 && b2 < b8, "{h} {hb} {b2} {b8}");
    }

    #[test]
    fn a_light_pass_shows_the_paper_and_a_heavy_one_fills_it() {
        let m = settings(PencilGrade::B2, 0.5);
        let light = paint(&m, 1, 14.0);
        let heavy = paint(&m, 12, 14.0);
        assert!(cv(&light) > cv(&heavy) * 1.8, "light {} heavy {}", cv(&light), cv(&heavy));
        assert!(cv(&light) > 0.12, "{}", cv(&light));
    }

    #[test]
    fn more_grain_means_more_texture() {
        let mut smooth = settings(PencilGrade::Hb, 0.5);
        smooth.graphite.grain = 0.0;
        let mut toothy = smooth.clone();
        toothy.graphite.grain = 1.0;
        assert!(cv(&paint(&toothy, 1, 12.0)) > cv(&paint(&smooth, 1, 12.0)) * 1.5);
    }

    #[test]
    fn pressure_makes_a_darker_line() {
        let m = settings(PencilGrade::B2, 0.6);
        let at = |flow: f32| {
            let mut st = line(12.0, 40.0, 20.0, 180.0);
            st.brush.flow = flow;
            let mut s = Surface::new(PixelFormat::RGBA8);
            apply_mixer_stroke(&mut s, None, &st, &m, &mut MixerState::default(), None, false).unwrap();
            mean(&(40..160).map(|x| s.rgba(x, 40)[3]).collect::<Vec<_>>())
        };
        assert!(at(1.0) > at(0.4) * 1.3);
    }

    #[test]
    fn strokes_are_deterministic() {
        let m = settings(PencilGrade::B2, 0.6);
        assert_eq!(paint(&m, 2, 10.0), paint(&m, 2, 10.0));
    }

    #[test]
    fn paper_is_organic_not_a_repeating_pattern() {
        let g = GraphiteSettings::default();
        let patch = |ox: i32, oy: i32| -> Vec<f32> { (0..48).flat_map(|y| (0..48).map(move |x| (x, y))).map(|(x, y)| paper_height(&g, ox + x, oy + y)).collect() };
        let base = patch(0, 0);
        // Not equal to itself shifted by any usual tile size, in either direction.
        for shift in [16, 32, 48, 64, 96, 128, 256, 512] {
            for (ox, oy) in [(shift, 0), (0, shift), (shift, shift)] {
                let other = patch(ox, oy);
                let diff = base.iter().zip(&other).map(|(a, b)| (a - b).abs()).sum::<f32>() / base.len() as f32;
                assert!(diff > 0.08, "paper repeats at {shift}: {diff}");
            }
        }
        // And it uses the whole range instead of sitting grey.
        let (lo, hi) = base.iter().fold((1.0f32, 0.0f32), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!(hi - lo > 0.6, "{lo}..{hi}");
        assert!(mean(&base) > 0.3 && mean(&base) < 0.7, "{}", mean(&base));
    }

    #[test]
    fn paper_has_no_row_or_column_structure() {
        // A square or tiled pattern shows up as strong correlation between pixels far apart in
        // one row or column; organic paper does not.
        let g = GraphiteSettings::default();
        let n = 200;
        let h: Vec<f32> = (0..n * n).map(|i| paper_height(&g, i % n, i / n)).collect();
        let m = mean(&h);
        let corr = |dx: i32, dy: i32| {
            let (mut num, mut a, mut b) = (0.0, 0.0, 0.0);
            for y in 0..n - dy {
                for x in 0..n - dx {
                    let (p, q) = (h[(y * n + x) as usize] - m, h[((y + dy) * n + x + dx) as usize] - m);
                    num += p * q;
                    a += p * p;
                    b += q * q;
                }
            }
            num / (a * b).sqrt()
        };
        for d in [24, 32, 48, 64, 96] {
            assert!(corr(d, 0).abs() < 0.3 && corr(0, d).abs() < 0.3, "periodic at {d}: {} {}", corr(d, 0), corr(0, d));
        }
    }

    #[test]
    fn it_paints_only_inside_the_dab_and_never_lightens() {
        let m = settings(PencilGrade::B6, 0.9);
        let mut s = Surface::new(PixelFormat::RGBA8);
        let mut st = MixerState::default();
        apply_mixer_stroke(&mut s, None, &line(8.0, 30.0, 40.0, 100.0), &m, &mut st, None, false).unwrap();
        let before = s.rgba(70, 30)[3];
        assert!(before > 0.1);
        assert_eq!(s.rgba(70, 60)[3], 0.0);
        let soft = settings(PencilGrade::H, 0.3);
        apply_mixer_stroke(&mut s, None, &line(8.0, 30.0, 40.0, 100.0), &soft, &mut MixerState::default(), None, false).unwrap();
        assert!(s.rgba(70, 30)[3] >= before - 1e-3);
    }

    #[test]
    fn works_on_an_opaque_paper_layer() {
        let m = settings(PencilGrade::B4, 0.8);
        let mut s = Surface::new(PixelFormat::RGBA8);
        s.fill_rect(Rect::new(0, 0, 200, 80), &labsgraphics_raster::from_rgba(&PixelFormat::RGBA8, [1.0, 1.0, 1.0, 1.0]));
        for _ in 0..6 {
            apply_mixer_stroke(&mut s, None, &line(12.0, 40.0, 20.0, 180.0), &m, &mut MixerState::default(), None, false).unwrap();
        }
        let p = s.rgba(100, 40);
        assert!(p[0] < 0.5 && p[3] > 0.99, "{p:?}");
        assert!((s.rgba(100, 5)[0] - 1.0).abs() < 1e-3);
    }

    #[test]
    fn hatching_leaves_gaps_between_lines() {
        let mut h = settings(PencilGrade::B2, 0.8);
        h.graphite.shading = ShadeStyle::Hatch;
        h.graphite.follow_stroke = false;
        h.graphite.hatch_spacing = 0.4;
        let mut s = Surface::new(PixelFormat::RGBA8);
        for i in 0..6 {
            apply_mixer_stroke(&mut s, None, &line(30.0, 50.0 + f64::from(i) * 3.0, 20.0, 180.0), &h, &mut MixerState::default(), None, false).unwrap();
        }
        let col: Vec<f32> = (30..70).map(|y| s.rgba(100, y)[3]).collect();
        let (lo, hi) = col.iter().fold((1.0f32, 0.0f32), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!(hi > 0.2 && lo < hi * 0.4, "no line structure: {lo}..{hi}");
    }

    #[test]
    fn cross_hatching_adds_a_second_direction_as_it_builds() {
        let run = |style, passes: usize| {
            let mut m = settings(PencilGrade::B4, 0.9);
            m.graphite.shading = style;
            m.graphite.follow_stroke = false;
            let mut s = Surface::new(PixelFormat::RGBA8);
            for i in 0..passes {
                apply_mixer_stroke(&mut s, None, &line(40.0, 60.0 + (i % 3) as f64, 20.0, 180.0), &m, &mut MixerState::default(), None, false).unwrap();
            }
            let mut covered = 0usize;
            for y in 45..75 {
                for x in 60..140 {
                    if s.rgba(x, y)[3] > 0.15 {
                        covered += 1;
                    }
                }
            }
            covered
        };
        assert!(run(ShadeStyle::CrossHatch, 9) > run(ShadeStyle::Hatch, 9));
    }

    #[test]
    fn graphite_off_leaves_the_mixer_brush_alone() {
        let on = settings(PencilGrade::B2, 0.6);
        let mut off = on.clone();
        off.graphite.enabled = false;
        let mut a = Surface::new(PixelFormat::RGBA8);
        let mut b = Surface::new(PixelFormat::RGBA8);
        let mut sa = MixerState::default();
        sa.load([1.0, 0.0, 0.0, 1.0]);
        let mut sb = sa.clone();
        apply_mixer_stroke(&mut a, None, &line(10.0, 30.0, 20.0, 120.0), &off, &mut sa, None, false).unwrap();
        let plain = MixerSettings { graphite: GraphiteSettings::default(), ..off.clone() };
        apply_mixer_stroke(&mut b, None, &line(10.0, 30.0, 20.0, 120.0), &plain, &mut sb, None, false).unwrap();
        assert_eq!(a.rgba(60, 30), b.rgba(60, 30));
        assert!(a.rgba(60, 30)[0] > 0.9, "mixer should still paint red");
    }

    #[test]
    fn blending_smooths_grain_without_adding_graphite() {
        let m = settings(PencilGrade::B2, 0.5);
        let mut s = Surface::new(PixelFormat::RGBA8);
        for _ in 0..2 {
            apply_mixer_stroke(&mut s, None, &line(30.0, 40.0, 20.0, 180.0), &m, &mut MixerState::default(), None, false).unwrap();
        }
        let sample = |s: &Surface| (60..140).map(|x| s.rgba(x, 40)[3]).collect::<Vec<_>>();
        let before = sample(&s);
        let mut b = m.clone();
        b.graphite.shading = ShadeStyle::Blend;
        for _ in 0..3 {
            apply_mixer_stroke(&mut s, None, &line(30.0, 40.0, 40.0, 160.0), &b, &mut MixerState::default(), None, false).unwrap();
        }
        let after = sample(&s);
        assert!(cv(&after) < cv(&before) * 0.8, "{} -> {}", cv(&before), cv(&after));
        assert!(mean(&after) <= mean(&before) * 1.05, "{} -> {}", mean(&before), mean(&after));
        assert_eq!(s.rgba(100, 5)[3], 0.0, "blending paints nothing on bare paper");
    }
}
