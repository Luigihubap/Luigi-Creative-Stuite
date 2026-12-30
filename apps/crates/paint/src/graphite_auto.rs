//! Automatic Sketch: turns a photograph into a pencil *outline* sketch, and nothing more.
//!
//! It draws lines only. It never shades, tones, colours or completes the portrait: every pixel it
//! writes is a pencil line (or a faint construction mark) on a transparent layer; all tone is left
//! for the artist.
//!
//! This is **not** an edge-detection filter laid over the picture. The analysis only decides *where
//! the hand would draw*; the drawing is done as strokes by the shared Mixer engine with Graphite
//! on ([`crate::mixer::apply_mixer_stroke`]), so every line has the same paper tooth, deposition,
//! pressure response and build-up as a line drawn by hand:
//!
//! 1. luminance of the reference (transparent pixels read as white paper), reduced for analysis;
//! 2. a Gaussian-smoothed gradient whose scale follows *Detail* (low: big contours such as the head,
//!    hair mass and shoulders; high: eyes, lips, nostrils, individual braids);
//! 3. thin ridges (non-maximum suppression) kept by hysteresis thresholds that follow *Edge
//!    sensitivity*; short, weak fragments are dropped, short but strong ones (an eye) are kept;
//! 4. the ridges are traced into chains, smoothed and resampled;
//! 5. each chain is drawn as hand-sized strokes: it is cut into pieces of 50–220 px that start and
//!    end with a lift of the pencil (taper), carry the contour's own strength as pressure, wander a
//!    fraction of a pixel like a hand, overlap their neighbours, and now and then are gone over
//!    again, lighter and slightly off;
//! 6. construction marks: faint straight block-in lines under the longest contours, and light
//!    overshoots where a straight line runs on past its end.
//!
//! The result is deterministic for a seed.

use crate::graphite::{GraphiteSettings, ShadeStyle};
use crate::impasto::hash01;
use crate::mixer::{MixerSettings, MixerState, apply_mixer_stroke};
use crate::{BrushSettings, Stroke, StrokePoint};
use labsgraphics_geom::Rect;
use labsgraphics_raster::{Surface, to_rgba};
use serde::{Deserialize, Serialize};

/// Largest area (pixels) one automatic sketch works on.
pub const MAX_PIXELS: u64 = 25_000_000;
/// Longest side the analysis works at; larger references are reduced for it (lines are still drawn
/// at full resolution).
const ANALYSIS_SIDE: usize = 1800;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutoGraphiteSettings {
    /// How much fine detail is drawn: 0 only the big contours .. 1 eyes, lips, braids.
    pub detail: f32,
    /// How readily weak edges become lines, 0..1.
    pub edge_sensitivity: f32,
    /// How dark the lines are drawn, 0..1.
    pub line_darkness: f32,
    /// Line thickness, 0 fine .. 1 bold.
    pub line_thickness: f32,
    /// Amount of faint construction marks (block-in lines, overshoots), 0..1.
    pub construction: f32,
    pub seed: u64,
    /// Upper bound on strokes.
    pub max_strokes: usize,
}

impl Default for AutoGraphiteSettings {
    fn default() -> Self {
        Self { detail: 0.55, edge_sensitivity: 0.5, line_darkness: 0.65, line_thickness: 0.45, construction: 0.5, seed: 1, max_strokes: 80_000 }
    }
}

/// What a run did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutoReport {
    pub strokes: usize,
    pub chains: usize,
    pub construction: usize,
}

type Pt = (f32, f32);

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / (1u32 << 24) as f32
    }
}

// ---------------------------------------------------------------------------------------------
// Analysis
// ---------------------------------------------------------------------------------------------

fn luminance(source: &Surface, bounds: Rect) -> Vec<f32> {
    let fmt = source.format();
    let n = fmt.channels();
    source
        .read_region(bounds)
        .chunks_exact(n)
        .map(|px| {
            let c = to_rgba(&fmt, px);
            let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            // Transparent pixels are bare paper.
            l * c[3] + (1.0 - c[3])
        })
        .collect()
}

fn reduce(src: &[f32], w: usize, h: usize, f: usize) -> (Vec<f32>, usize, usize) {
    if f <= 1 {
        return (src.to_vec(), w, h);
    }
    let (nw, nh) = (w.div_ceil(f), h.div_ceil(f));
    let mut out = vec![0.0; nw * nh];
    for y in 0..nh {
        for x in 0..nw {
            let (mut acc, mut cnt) = (0.0, 0.0);
            for yy in y * f..((y + 1) * f).min(h) {
                for xx in x * f..((x + 1) * f).min(w) {
                    acc += src[yy * w + xx];
                    cnt += 1.0;
                }
            }
            out[y * nw + x] = acc / cnt;
        }
    }
    (out, nw, nh)
}

fn blur(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma < 0.3 {
        return src.to_vec();
    }
    let rad = (sigma * 3.0).ceil() as i32;
    let k: Vec<f32> = (-rad..=rad).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let norm: f32 = k.iter().sum();
    let mut tmp = vec![0.0; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut a = 0.0;
            for (i, wt) in k.iter().enumerate() {
                let xx = (x as i32 + i as i32 - rad).clamp(0, w as i32 - 1) as usize;
                a += src[y * w + xx] * wt;
            }
            tmp[y * w + x] = a / norm;
        }
    }
    let mut out = vec![0.0; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut a = 0.0;
            for (i, wt) in k.iter().enumerate() {
                let yy = (y as i32 + i as i32 - rad).clamp(0, h as i32 - 1) as usize;
                a += tmp[yy * w + x] * wt;
            }
            out[y * w + x] = a / norm;
        }
    }
    out
}

/// Thin, connected edge pixels and their strength (gradient magnitude).
struct Edges {
    on: Vec<bool>,
    mag: Vec<f32>,
    hi: f32,
}

fn edges(l: &[f32], w: usize, h: usize, sigma: f32, sensitivity: f32) -> Edges {
    let s = blur(l, w, h, sigma);
    let at = |x: i32, y: i32| s[y.clamp(0, h as i32 - 1) as usize * w + x.clamp(0, w as i32 - 1) as usize];
    let mut mag = vec![0.0f32; w * h];
    let mut gdir = vec![(0.0f32, 0.0f32); w * h];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let gx = (at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)) - (at(x - 1, y - 1) + 2.0 * at(x - 1, y) + at(x - 1, y + 1));
            let gy = (at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)) - (at(x - 1, y - 1) + 2.0 * at(x, y - 1) + at(x + 1, y - 1));
            let m = gx.hypot(gy) / 4.0;
            let i = y as usize * w + x as usize;
            mag[i] = m;
            if m > 1e-6 {
                gdir[i] = (gx / (4.0 * m), gy / (4.0 * m));
            }
        }
    }
    // Non-maximum suppression along the gradient.
    let mut thin = vec![0.0f32; w * h];
    let mut kept = Vec::new();
    for y in 1..h as i32 - 1 {
        for x in 1..w as i32 - 1 {
            let i = y as usize * w + x as usize;
            let m = mag[i];
            if m < 0.012 {
                continue;
            }
            let (dx, dy) = gdir[i];
            let (ox, oy) = (dx.round() as i32, dy.round() as i32);
            let a = mag[((y + oy) as usize) * w + (x + ox) as usize];
            let b = mag[((y - oy) as usize) * w + (x - ox) as usize];
            if m >= a && m >= b {
                thin[i] = m;
                kept.push(m);
            }
        }
    }
    kept.sort_by(|a, b| a.total_cmp(b));
    let q = (0.82 - 0.62 * sensitivity).clamp(0.05, 0.95);
    let hi = kept.get(((kept.len() as f32) * q) as usize).copied().unwrap_or(1.0).max(0.02);
    let lo = hi * 0.5;
    // Hysteresis.
    let mut on = vec![false; w * h];
    let mut stack: Vec<usize> = (0..w * h).filter(|&i| thin[i] >= hi).collect();
    for &i in &stack {
        on[i] = true;
    }
    while let Some(i) = stack.pop() {
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                if !on[j] && thin[j] >= lo {
                    on[j] = true;
                    stack.push(j);
                }
            }
        }
    }
    Edges { on, mag: thin, hi }
}

/// A traced contour in analysis pixels, with its mean strength.
struct Chain {
    pts: Vec<Pt>,
    strength: f32,
}

fn trace(e: &Edges, w: usize, h: usize) -> Vec<Chain> {
    let nb = |i: usize| -> Vec<usize> {
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        let mut v = Vec::with_capacity(8);
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < w as i32 && ny < h as i32 && e.on[ny as usize * w + nx as usize] {
                    v.push(ny as usize * w + nx as usize);
                }
            }
        }
        v
    };
    let mut visited = vec![false; w * h];
    let mut starts: Vec<usize> = (0..w * h).filter(|&i| e.on[i] && nb(i).len() == 1).collect();
    starts.extend((0..w * h).filter(|&i| e.on[i] && nb(i).len() != 1));
    let mut chains = Vec::new();
    for s in starts {
        if visited[s] {
            continue;
        }
        let mut path = vec![s];
        visited[s] = true;
        let mut cur = s;
        let mut dir: Option<(f32, f32)> = None;
        loop {
            let cands: Vec<usize> = nb(cur).into_iter().filter(|&j| !visited[j]).collect();
            if cands.is_empty() {
                break;
            }
            let (cx, cy) = ((cur % w) as f32, (cur / w) as f32);
            let next = *cands
                .iter()
                .max_by(|&&a, &&b| {
                    let score = |j: usize| {
                        let (dx, dy) = ((j % w) as f32 - cx, (j / w) as f32 - cy);
                        let l = dx.hypot(dy);
                        let straight = dir.map_or(0.0, |d| (dx * d.0 + dy * d.1) / l);
                        // Prefer going on straight; among equals prefer the stronger pixel and 4-neighbours.
                        straight + e.mag[j] * 0.5 / e.hi.max(1e-3) * 0.1 - (l - 1.0) * 0.05
                    };
                    score(a).total_cmp(&score(b))
                })
                .unwrap_or(&cands[0]);
            let (nx, ny) = ((next % w) as f32, (next / w) as f32);
            let (dx, dy) = (nx - cx, ny - cy);
            let l = dx.hypot(dy);
            let nd = (dx / l, dy / l);
            dir = Some(dir.map_or(nd, |d| {
                let m = (d.0 * 0.6 + nd.0 * 0.4, d.1 * 0.6 + nd.1 * 0.4);
                let ml = m.0.hypot(m.1).max(1e-6);
                (m.0 / ml, m.1 / ml)
            }));
            visited[next] = true;
            path.push(next);
            cur = next;
        }
        if path.len() >= 4 {
            let strength = path.iter().map(|&i| e.mag[i]).sum::<f32>() / path.len() as f32;
            chains.push(Chain { pts: path.iter().map(|&i| ((i % w) as f32, (i / w) as f32)).collect(), strength });
        }
    }
    chains
}


/// Join chains whose ends nearly meet and point the same way, so a broken eyelid or lip line
/// becomes one continuous contour. `gap` is in analysis pixels.
fn link_chains(mut chains: Vec<Chain>, gap: f32) -> Vec<Chain> {
    if chains.len() > 4000 {
        return chains;
    }
    let tangent = |p: &[Pt], end: bool| -> Pt {
        let n = p.len();
        let k = 6.min(n - 1);
        let (a, b) = if end { (p[n - 1 - k], p[n - 1]) } else { (p[k], p[0]) };
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = dx.hypot(dy).max(1e-6);
        (dx / l, dy / l)
    };
    loop {
        let mut best: Option<(f32, usize, bool, usize, bool)> = None;
        for i in 0..chains.len() {
            for (ei, ie) in [(true, chains[i].pts.len() - 1), (false, 0)] {
                let (pi, ti) = (chains[i].pts[ie], tangent(&chains[i].pts, ei));
                for j in 0..chains.len() {
                    if j == i {
                        continue;
                    }
                    for (ej, je) in [(true, chains[j].pts.len() - 1), (false, 0)] {
                        let pj = chains[j].pts[je];
                        let (dx, dy) = (pj.0 - pi.0, pj.1 - pi.1);
                        let d = dx.hypot(dy);
                        if d > gap {
                            continue;
                        }
                        let tj = tangent(&chains[j].pts, ej);
                        // Leaving i towards j, and arriving in j's direction of travel.
                        let toward = if d < 1e-3 { 1.0 } else { (dx * ti.0 + dy * ti.1) / d };
                        let flow = -(ti.0 * tj.0 + ti.1 * tj.1);
                        if toward < 0.35 || flow < 0.0 {
                            continue;
                        }
                        let score = d - 3.0 * flow;
                        if best.is_none_or(|b| score < b.0) {
                            best = Some((score, i, ei, j, ej));
                        }
                    }
                }
            }
        }
        let Some((_, i, ei, j, ej)) = best else { break };
        let (a, b) = if i < j { (i, j) } else { (j, i) };
        let cb = chains.remove(b);
        let ca = chains.remove(a);
        let (ci, cj) = if i < j { (ca, cb) } else { (cb, ca) };
        let mut first = ci.pts;
        if !ei {
            first.reverse();
        }
        let mut second = cj.pts;
        if ej {
            second.reverse();
        }
        let (n1, n2) = (first.len() as f32, second.len() as f32);
        let strength = (ci.strength * n1 + cj.strength * n2) / (n1 + n2);
        first.extend(second);
        chains.push(Chain { pts: first, strength });
    }
    chains
}

/// Drop chains that run alongside a longer one already kept (the streaky bundles that eyelids and
/// highlights produce): a hand draws that contour once.
fn drop_parallel(chains: Vec<Chain>, w: usize, h: usize, radius: i32) -> Vec<Chain> {
    let mut mask = vec![false; w * h];
    let mut kept = Vec::new();
    for c in chains {
        let inside = c
            .pts
            .iter()
            .filter(|p| {
                let (x, y) = (p.0 as i32, p.1 as i32);
                x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && mask[y as usize * w + x as usize]
            })
            .count();
        if inside as f32 > 0.5 * c.pts.len() as f32 {
            continue;
        }
        for p in &c.pts {
            let (x, y) = (p.0 as i32, p.1 as i32);
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h && dx * dx + dy * dy <= radius * radius {
                        mask[ny as usize * w + nx as usize] = true;
                    }
                }
            }
        }
        kept.push(c);
    }
    kept
}

fn path_len(p: &[Pt]) -> f32 {
    p.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum()
}

/// Moving-average smoothing with the ends held, then resampling at `step` spacing.
fn smooth_resample(p: &[Pt], step: f32) -> Vec<Pt> {
    let mut v = p.to_vec();
    for _ in 0..3 {
        let src = v.clone();
        for i in 1..src.len().saturating_sub(1) {
            let lo = i.saturating_sub(3);
            let hi = (i + 3).min(src.len() - 1);
            let n = (hi - lo + 1) as f32;
            v[i] = (src[lo..=hi].iter().map(|q| q.0).sum::<f32>() / n, src[lo..=hi].iter().map(|q| q.1).sum::<f32>() / n);
        }
    }
    let mut out = vec![v[0]];
    let mut acc = 0.0;
    for w in v.windows(2) {
        let seg = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
        let mut t = step - acc;
        while t <= seg {
            let f = t / seg.max(1e-6);
            out.push((w[0].0 + (w[1].0 - w[0].0) * f, w[0].1 + (w[1].1 - w[0].1) * f));
            t += step;
        }
        acc = seg - (t - step);
    }
    if let Some(l) = v.last()
        && out.last() != Some(l)
    {
        out.push(*l);
    }
    out
}

/// Douglas–Peucker.
fn simplify(p: &[Pt], tol: f32) -> Vec<Pt> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let (a, b) = (p[0], p[p.len() - 1]);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = dx.hypot(dy).max(1e-6);
    let (mut best, mut idx) = (0.0, 0);
    for (i, q) in p.iter().enumerate().take(p.len() - 1).skip(1) {
        let d = ((q.0 - a.0) * dy - (q.1 - a.1) * dx).abs() / l;
        if d > best {
            (best, idx) = (d, i);
        }
    }
    if best > tol {
        let mut left = simplify(&p[..=idx], tol);
        left.pop();
        left.extend(simplify(&p[idx..], tol));
        left
    } else {
        vec![a, b]
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// The pencil the sketch is drawn with: a fine, slightly soft round tip that responds to pressure
/// in size and in graphite, exactly as a pen would feed it.
pub fn sketch_brush(s: &AutoGraphiteSettings, scale: f32, seed: u64) -> BrushSettings {
    BrushSettings {
        size: ((1.7 + 5.5 * s.line_thickness.clamp(0.0, 1.0)) * scale).max(1.2),
        hardness: 0.6,
        spacing: 0.07,
        flow: 1.0,
        opacity: 1.0,
        pressure_size: true,
        pressure_opacity: true,
        mouse_pressure: 0.0,
        mouse_bristles: 0.0,
        seed,
        smoothing: crate::brush::Smoothing { amount: 0.0, ..Default::default() },
        ..Default::default()
    }
}

/// The mixer options of the sketch: Graphite on, Line style, the pencil grade and grain of `base`.
pub fn sketch_mixer(base: &MixerSettings, s: &AutoGraphiteSettings) -> MixerSettings {
    let mut m = base.clone();
    m.graphite = GraphiteSettings { enabled: true, shading: ShadeStyle::Line, darkness: 0.3 + 0.7 * s.line_darkness.clamp(0.0, 1.0), ..base.graphite.clone() };
    m
}

struct Painter<'a> {
    target: &'a mut Surface,
    mixer: MixerSettings,
    base: BrushSettings,
    strokes: usize,
    max: usize,
}

impl Painter<'_> {
    fn draw(&mut self, pts: &[(f64, f64, f32)], seed: u64) -> bool {
        if pts.len() < 2 || self.strokes >= self.max {
            return false;
        }
        let stroke = Stroke {
            brush: BrushSettings { seed, ..self.base.clone() },
            points: pts.iter().map(|&(x, y, p)| StrokePoint::new(x, y, p.clamp(0.04, 1.0))).collect(),
        };
        if apply_mixer_stroke(self.target, None, &stroke, &self.mixer, &mut MixerState::default(), None, false).is_ok() {
            self.strokes += 1;
            true
        } else {
            false
        }
    }
}

/// Smooth 1-D noise, -1..1 (value noise with a smoothstep).
fn noise1(x: f32, seed: u32) -> f32 {
    let (i, f) = (x.floor(), x - x.floor());
    let t = f * f * (3.0 - 2.0 * f);
    let a = hash01(i as i32, 3, seed) * 2.0 - 1.0;
    let b = hash01(i as i32 + 1, 3, seed) * 2.0 - 1.0;
    a + (b - a) * t
}

/// Draw the sketch of `source` (inside `bounds`) onto `target`, a transparent surface. Only lines
/// are drawn.
pub fn auto_graphite(
    source: &Surface,
    target: &mut Surface,
    bounds: Rect,
    s: &AutoGraphiteSettings,
    mixer: &MixerSettings,
) -> Result<AutoReport, String> {
    let (w, h) = (bounds.width().max(0) as usize, bounds.height().max(0) as usize);
    if w < 8 || h < 8 {
        return Err("the area to sketch is too small".into());
    }
    if (w as u64) * (h as u64) > MAX_PIXELS {
        return Err(format!("the area to sketch is larger than {} megapixels", MAX_PIXELS / 1_000_000));
    }
    let c01 = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    let (detail, sens) = (c01(s.detail), c01(s.edge_sensitivity));
    let lum = luminance(source, bounds);
    let f = w.max(h).div_ceil(ANALYSIS_SIDE).max(1);
    let (mut small, aw, ah) = reduce(&lum, w, h, f);
    // Relative contrast: a step between two dark tones counts as much as the same step between two
    // light ones, so the features of a dark-skinned face are found as readily as a pale one's.
    for v in &mut small {
        *v = (*v + 0.04).ln() * 0.25;
    }
    let fa = f as f32;
    // Analysis pixels per "design pixel" (1000 px image side): sizes below are in design pixels.
    let design = (aw.max(ah) as f32 / 1000.0).max(0.2);
    let sigma = (3.0 - 2.1 * detail) * design.max(0.5);
    let e = edges(&small, aw, ah, sigma, sens);
    let raw = link_chains(trace(&e, aw, ah), 7.0 * design.max(0.6));

    // Keep what a hand would draw: long contours, and short ones only when strong.
    let min_len = (60.0 - 50.0 * detail) * design;
    let mut chains: Vec<Chain> = raw
        .into_iter()
        .filter(|c| {
            let rel = (c.strength / e.hi).clamp(0.3, 3.0);
            path_len(&c.pts) * (0.55 + 0.45 * rel) >= min_len
        })
        .collect();
    // Longest first, so the big contours are drawn before the details.
    chains.sort_by(|a, b| path_len(&b.pts).total_cmp(&path_len(&a.pts)));
    let chains = drop_parallel(chains, aw, ah, (2.5 * design.max(0.6)).round().max(2.0) as i32);

    // Document pixels per design pixel.
    let scale = (w.max(h) as f32 / 1000.0).max(0.6);
    let brush = sketch_brush(s, scale, s.seed);
    let mixer = sketch_mixer(mixer, s);
    let mut painter = Painter { target, mixer, base: brush, strokes: 0, max: s.max_strokes.max(1) };
    let mut rng = Rng(s.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5);
    let to_doc = |p: Pt| -> (f64, f64) { (f64::from(bounds.x0) + f64::from((p.0 + 0.5) * fa), f64::from(bounds.y0) + f64::from((p.1 + 0.5) * fa)) };
    let construction = c01(s.construction);
    let seed32 = (s.seed & 0xFFFF_FFFF) as u32;
    let mut report = AutoReport { chains: chains.len(), ..Default::default() };

    // --- construction: faint straight block-in lines under the biggest contours ------------------
    if construction > 0.0 {
        let n = 4 + (10.0 * construction) as usize;
        for (ci, c) in chains.iter().take(n).enumerate() {
            let poly = simplify(&smooth_resample(&c.pts, 3.0 * design), 7.0 * design);
            for (k, seg) in poly.windows(2).enumerate() {
                let len = ((seg[1].0 - seg[0].0).hypot(seg[1].1 - seg[0].1)) * fa;
                if len < 30.0 * scale || rng.next() > 0.45 + 0.4 * construction {
                    continue;
                }
                let (a, b) = (to_doc(seg[0]), to_doc(seg[1]));
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let ext = 0.07 + 0.08 * f64::from(rng.next());
                // The line runs on past both ends and sits a little off the contour, as a block-in does.
                let off = f64::from(rng.next() - 0.5) * 3.0 * f64::from(scale);
                let (nx, ny) = (-dy / len as f64 * off, dx / len as f64 * off);
                let pts: Vec<(f64, f64, f32)> = (0..=14)
                    .map(|i| {
                        let t = f64::from(i) / 14.0;
                        let tt = -ext + t * (1.0 + 2.0 * ext);
                        let p = (t as f32 * std::f32::consts::PI).sin().powf(0.5);
                        (a.0 + dx * tt + nx, a.1 + dy * tt + ny, 0.16 + 0.12 * p)
                    })
                    .collect();
                if painter.draw(&pts, hash_seed(s.seed, 0xC0 + ci as u64, k as u64)) {
                    report.construction += 1;
                }
            }
        }
    }

    // --- the contours ----------------------------------------------------------------------------
    for (ci, c) in chains.iter().enumerate() {
        let pts = smooth_resample(&c.pts, 1.6 * design.max(0.6));
        if pts.len() < 3 {
            continue;
        }
        let strength = (c.strength / e.hi / 1.8).clamp(0.0, 1.0);
        let base = 0.62 + 0.38 * strength;
        // Cut into hand-sized pieces.
        let mut i = 0usize;
        let mut piece = 0u64;
        while i + 2 < pts.len() {
            let want = (50.0 + 170.0 * rng.next()) * scale / fa;
            let n = ((want / (1.6 * design.max(0.6))).round() as usize).max(8);
            let j = (i + n).min(pts.len() - 1);
            let seg = &pts[i..=j];
            let seed = hash_seed(s.seed, ci as u64, piece);
            let sd = (seed & 0xFFFF_FFFF) as u32 ^ seed32;
            let m = seg.len();
            let mk = |offset: f32, press: f32, extra: f32| -> Vec<(f64, f64, f32)> {
                seg.iter()
                    .enumerate()
                    .map(|(k, &q)| {
                        let t = k as f32 / (m - 1).max(1) as f32;
                        // Normal of the path here.
                        let (p0, p1) = (seg[k.saturating_sub(1)], seg[(k + 1).min(m - 1)]);
                        let (tx, ty) = (p1.0 - p0.0, p1.1 - p0.1);
                        let tl = tx.hypot(ty).max(1e-6);
                        let (nx, ny) = (-ty / tl, tx / tl);
                        // Hand drift: slow wander of a fraction of a design pixel.
                        let drift = (noise1(k as f32 / 14.0, sd) * 0.45 + noise1(k as f32 / 5.0, sd ^ 0x77) * 0.15 + offset * 0.5) * scale / fa;
                        let tap = (t * std::f32::consts::PI).sin().powf(0.55);
                        let wob = 1.0 + 0.16 * noise1(k as f32 / 9.0, sd ^ 0x31);
                        let p = (extra + (base * press) * (0.35 + 0.65 * tap)) * wob;
                        let d = to_doc((q.0 + nx * drift, q.1 + ny * drift));
                        (d.0, d.1, p)
                    })
                    .collect()
            };
            painter.draw(&mk(0.0, 1.0, 0.0), seed);
            // Now and then the hand goes over a strong line again, lighter and a touch off.
            if strength > 0.5 && rng.next() < 0.18 + 0.2 * construction && m > 12 {
                let o = (rng.next() - 0.5) * 3.0;
                painter.draw(&mk(o, 0.5, 0.0), seed ^ 0xD00D);
            }
            // Overshoot where a straight run carries on past its end.
            if construction > 0.0 && m > 14 && rng.next() < 0.3 * construction {
                let (a, b) = (seg[m - 8], seg[m - 1]);
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let l = dx.hypot(dy).max(1e-6);
                let straight = {
                    let mid = seg[m - 4];
                    ((mid.0 - a.0) * dy - (mid.1 - a.1) * dx).abs() / l < 0.35 * design.max(0.6)
                };
                if straight {
                    let run = (6.0 + 12.0 * rng.next()) * scale / fa;
                    let ov: Vec<(f64, f64, f32)> = (0..=6)
                        .map(|k| {
                            let t = k as f32 / 6.0;
                            let d = to_doc((b.0 + dx / l * run * t, b.1 + dy / l * run * t));
                            (d.0, d.1, 0.34 * (1.0 - t * t) + 0.05)
                        })
                        .collect();
                    if painter.draw(&ov, seed ^ 0x0EE5) {
                        report.construction += 1;
                    }
                }
            }
            piece += 1;
            // Pieces overlap a little, as a hand re-starts a line.
            i = j.saturating_sub(2).max(i + 1);
            if j == pts.len() - 1 {
                break;
            }
        }
    }
    report.strokes = painter.strokes;
    Ok(report)
}

fn hash_seed(seed: u64, a: u64, b: u64) -> u64 {
    let mut h = seed ^ a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^ (h >> 32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use labsgraphics_color::PixelFormat;
    use labsgraphics_raster::from_rgba;

    /// A grey "portrait": a dark disc on a light ground with a darker bar inside it, and a smooth
    /// shaded gradient across the ground so the test can tell lines from tone.
    fn photo() -> (Surface, Rect) {
        let fmt = PixelFormat::RGBA8;
        let (w, h) = (240i32, 240i32);
        let mut data = vec![0.0f32; (w * h) as usize * 4];
        for y in 0..h {
            for x in 0..w {
                let d = (((x - 120) * (x - 120) + (y - 120) * (y - 120)) as f32).sqrt();
                let mut v = 0.85 - 0.0008 * x as f32;
                if d < 70.0 {
                    v = 0.45;
                }
                if d < 60.0 && (y - 110).abs() < 5 && (x - 120).abs() < 30 {
                    v = 0.1;
                }
                let px = from_rgba(&fmt, [v, v, v, 1.0]);
                data[((y * w + x) as usize) * 4..][..4].copy_from_slice(&px);
            }
        }
        let b = Rect::new(0, 0, w, h);
        let mut s = Surface::new(fmt);
        s.write_region(b, &data);
        (s, b)
    }

    fn sketch(seed: u64, s: &AutoGraphiteSettings) -> (Surface, AutoReport) {
        let (src, b) = photo();
        let mut target = Surface::new(PixelFormat::RGBA8);
        let mut gm = MixerSettings::default();
        gm.graphite.enabled = true;
        let r = auto_graphite(&src, &mut target, b, &AutoGraphiteSettings { seed, ..s.clone() }, &gm).unwrap();
        (target, r)
    }

    fn alpha(t: &Surface) -> Vec<f32> {
        (0..240).flat_map(|y| (0..240).map(move |x| (x, y))).map(|(x, y)| t.rgba(x, y)[3]).collect()
    }

    #[test]
    fn draws_the_outline_and_leaves_the_flat_areas_bare() {
        let (t, r) = sketch(1, &AutoGraphiteSettings::default());
        assert!(r.strokes > 5 && r.chains >= 2, "{r:?}");
        // The disc's rim (radius 70) has graphite near it; the flat interior and the far ground do not.
        let near_rim = (0..360).filter(|a| {
            let (x, y) = (120.0 + 70.0 * (*a as f32).to_radians().cos(), 120.0 + 70.0 * (*a as f32).to_radians().sin());
            (-3..=3).any(|d| (-3..=3).any(|e| t.rgba(x as i32 + d, y as i32 + e)[3] > 0.1))
        });
        assert!(near_rim.count() > 250, "outline missing");
        assert!(t.rgba(120, 150)[3] < 0.02 && t.rgba(120, 85)[3] < 0.02, "tone was added to a flat area");
        assert!(t.rgba(10, 10)[3] < 0.02);
    }

    #[test]
    fn it_only_draws_lines_never_tone() {
        let (t, _) = sketch(1, &AutoGraphiteSettings::default());
        let a = alpha(&t);
        let covered = a.iter().filter(|v| **v > 0.05).count() as f32 / a.len() as f32;
        assert!(covered < 0.12, "{covered} of the picture is covered: that is shading, not a sketch");
    }

    #[test]
    fn it_never_touches_the_reference() {
        let (src, b) = photo();
        let before = src.read_region(b);
        let mut target = Surface::new(PixelFormat::RGBA8);
        let mut gm = MixerSettings::default();
        gm.graphite.enabled = true;
        auto_graphite(&src, &mut target, b, &AutoGraphiteSettings::default(), &gm).unwrap();
        assert_eq!(before, src.read_region(b));
    }

    #[test]
    fn is_deterministic_and_varies_with_the_seed() {
        let s = AutoGraphiteSettings::default();
        assert_eq!(alpha(&sketch(3, &s).0), alpha(&sketch(3, &s).0));
        assert_ne!(alpha(&sketch(3, &s).0), alpha(&sketch(4, &s).0));
    }

    #[test]
    fn detail_and_darkness_and_thickness_do_what_they_say() {
        let base = AutoGraphiteSettings { construction: 0.0, ..Default::default() };
        let ink = |s: &AutoGraphiteSettings| alpha(&sketch(1, s).0).iter().sum::<f32>();
        let light = ink(&AutoGraphiteSettings { line_darkness: 0.1, ..base.clone() });
        let dark = ink(&AutoGraphiteSettings { line_darkness: 1.0, ..base.clone() });
        assert!(dark > light * 1.3, "{light} {dark}");
        let thin = ink(&AutoGraphiteSettings { line_thickness: 0.0, ..base.clone() });
        let bold = ink(&AutoGraphiteSettings { line_thickness: 1.0, ..base.clone() });
        assert!(bold > thin * 1.5, "{thin} {bold}");
        let low = sketch(1, &AutoGraphiteSettings { detail: 0.0, ..base.clone() }).1.chains;
        let high = sketch(1, &AutoGraphiteSettings { detail: 1.0, ..base.clone() }).1.chains;
        assert!(high >= low, "{low} {high}");
    }

    #[test]
    fn construction_marks_are_optional_and_faint() {
        let none = sketch(1, &AutoGraphiteSettings { construction: 0.0, ..Default::default() });
        let some = sketch(1, &AutoGraphiteSettings { construction: 1.0, ..Default::default() });
        assert_eq!(none.1.construction, 0);
        assert!(some.1.construction > 0);
    }

    #[test]
    fn a_blank_sheet_gives_a_blank_sketch() {
        let fmt = PixelFormat::RGBA8;
        let mut src = Surface::new(fmt);
        let b = Rect::new(0, 0, 120, 120);
        src.fill_rect(b, &from_rgba(&fmt, [0.9, 0.9, 0.9, 1.0]));
        let mut t = Surface::new(fmt);
        let mut gm = MixerSettings::default();
        gm.graphite.enabled = true;
        let r = auto_graphite(&src, &mut t, b, &AutoGraphiteSettings::default(), &gm).unwrap();
        assert_eq!(r.strokes, 0);
    }
}
