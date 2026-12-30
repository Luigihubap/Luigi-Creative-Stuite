//! Automatic Acrylic Painting: turns a photograph into an acrylic painting, progressively.
//!
//! Analysis and planning only; **every stroke is painted by the shared Mixer engine**
//! ([`crate::mixer::apply_mixer_stroke_h`] with Acrylic enabled), so colour mixing, bristle
//! streaks, canvas tooth, drying and recorded paint thickness are the same as when painting by hand.
//!
//! Method (a coarse-to-fine, error-driven painter after Hertzmann's "Painterly Rendering with
//! Curved Brush Strokes of Multiple Sizes", with our own constants):
//! 1. a block-in underpainting from a heavily blurred copy of the photograph;
//! 2. for each brush size, largest first: blur the photograph in proportion to the brush, find the
//!    grid cells where the canvas still differs from it, start a stroke at the worst pixel of each
//!    and trace it along the isophote (perpendicular to the luminance gradient) so strokes follow
//!    edges and forms; a stroke ends when the canvas there already matches better than the stroke
//!    colour, or at its maximum length;
//! 3. strokes of one size are painted in random order; each carries its own colour (reservoir) and
//!    picks up and drags the canvas colour under it like a hand-painted blend.
//!
//! `progress` (0..1) paints the first part of the whole sequence, so the painting can be watched
//! growing, and `progress = 1` is the finished painting. The result is deterministic for a seed.

use crate::acrylic::AcrylicMode;
use crate::impasto::HeightStroke;
use crate::mixer::{MixerSettings, MixerState, apply_mixer_stroke_h};
use crate::retouch::StrokeTooLarge;
use crate::{BrushSettings, Stroke, StrokePoint};
use labsgraphics_geom::Rect;
use labsgraphics_raster::{Surface, from_rgba_into};
use serde::{Deserialize, Serialize};

/// Largest area (pixels) one automatic painting works on.
pub const MAX_PIXELS: u64 = 25_000_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutoAcrylicSettings {
    /// Largest brush, 0 small .. 1 large (relative to the image).
    pub stroke_size: f32,
    /// Smallest brush, 0 coarse .. 1 fine detail.
    pub detail: f32,
    /// Number of brush sizes (passes), 1..=6.
    pub layers: u32,
    /// Maximum stroke length, 0 short dabs .. 1 long sweeps.
    pub length: f32,
    /// How closely strokes follow edges and forms, 0 loose .. 1 tight.
    pub edge_follow: f32,
    /// How much canvas/photo difference a cell needs before it is painted (0..1).
    pub threshold: f32,
    /// Per-stroke colour variation.
    pub colour_jitter: f32,
    /// Fraction of the whole painting to paint, 0..1.
    pub progress: f32,
    pub seed: u64,
    /// Upper bound on strokes (the planned strokes are thinned evenly beyond it).
    pub max_strokes: usize,
}

impl Default for AutoAcrylicSettings {
    fn default() -> Self {
        Self { stroke_size: 0.5, detail: 0.6, layers: 4, length: 0.5, edge_follow: 0.7, threshold: 0.12, colour_jitter: 0.1, progress: 1.0, seed: 1, max_strokes: 30_000 }
    }
}

/// What a run did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutoReport {
    pub strokes: usize,
    /// Strokes painted per brush size, largest first.
    pub per_layer: Vec<usize>,
    pub radii: Vec<f32>,
    pub damage: Rect,
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / (1u32 << 24) as f32
    }
}

struct Planned {
    color: [f32; 3],
    radius: f32,
    points: Vec<(f32, f32)>,
    /// The photograph's colour at each point (with the stroke's jitter); Smooth paints a stroke as
    /// short linked pieces that follow these, so colour changes gradually along it.
    colors: Vec<[f32; 3]>,
}

type Rgb = [f32; 3];

fn dist(a: Rgb, b: Rgb) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() / 1.732
}

fn blur(src: &[Rgb], w: usize, h: usize, sigma: f32) -> Vec<Rgb> {
    if sigma < 0.4 {
        return src.to_vec();
    }
    let rad = (sigma * 2.5).ceil() as i32;
    let kernel: Vec<f32> = (-rad..=rad).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let norm: f32 = kernel.iter().sum();
    let mut tmp = vec![[0.0f32; 3]; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 3];
            for (k, wgt) in kernel.iter().enumerate() {
                let xx = (x as i32 + k as i32 - rad).clamp(0, w as i32 - 1) as usize;
                let p = src[y * w + xx];
                for c in 0..3 {
                    acc[c] += p[c] * wgt;
                }
            }
            tmp[y * w + x] = [acc[0] / norm, acc[1] / norm, acc[2] / norm];
        }
    }
    let mut out = vec![[0.0f32; 3]; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 3];
            for (k, wgt) in kernel.iter().enumerate() {
                let yy = (y as i32 + k as i32 - rad).clamp(0, h as i32 - 1) as usize;
                let p = tmp[yy * w + x];
                for c in 0..3 {
                    acc[c] += p[c] * wgt;
                }
            }
            out[y * w + x] = [acc[0] / norm, acc[1] / norm, acc[2] / norm];
        }
    }
    out
}

fn luma(c: Rgb) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

/// Sobel gradient of the luminance.
fn gradient(img: &[Rgb], w: usize, h: usize) -> Vec<(f32, f32)> {
    let l: Vec<f32> = img.iter().map(|c| luma(*c)).collect();
    let at = |x: i32, y: i32| l[(y.clamp(0, h as i32 - 1) as usize) * w + x.clamp(0, w as i32 - 1) as usize];
    let mut g = vec![(0.0, 0.0); w * h];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let gx = (at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)) - (at(x - 1, y - 1) + 2.0 * at(x - 1, y) + at(x - 1, y + 1));
            let gy = (at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)) - (at(x - 1, y - 1) + 2.0 * at(x, y - 1) + at(x + 1, y - 1));
            g[y as usize * w + x as usize] = (gx / 8.0, gy / 8.0);
        }
    }
    g
}

/// Brush radii, largest first.
pub fn radii(w: usize, h: usize, s: &AutoAcrylicSettings) -> Vec<f32> {
    radii_for(w, h, s, false)
}

/// [`radii`] for a mode. Smooth works with smaller brushes (finer marks, nothing large enough to
/// read as a flat patch); Rough keeps the broad brushes of bold bristle work.
pub fn radii_for(w: usize, h: usize, s: &AutoAcrylicSettings, smooth: bool) -> Vec<f32> {
    let base = w.min(h) as f32;
    let (big, small) = if smooth { (0.55, 0.8) } else { (1.0, 1.0) };
    let layers = s.layers.clamp(1, 6) as usize;
    let c = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 };
    let max_r = (base * (0.012 + 0.05 * c(s.stroke_size)) * big).max(3.0);
    let min_r = (base * (0.007 - 0.0055 * c(s.detail)) * small).max(if smooth { 1.2 } else { 1.5 }).min(max_r);
    if layers == 1 {
        return vec![max_r];
    }
    (0..layers).map(|i| max_r * (min_r / max_r).powf(i as f32 / (layers - 1) as f32)).collect()
}

#[allow(clippy::too_many_arguments)]
fn plan_layer(refimg: &[Rgb], canvas: &[Rgb], alpha: &[f32], w: usize, h: usize, r: f32, s: &AutoAcrylicSettings, smooth: bool, rng: &mut Lcg) -> Vec<Planned> {
    let grad = gradient(refimg, w, h);
    // Smooth plants strokes on a finer grid and for smaller errors: many small corrections instead of
    // a few big patches, which is what keeps facial detail.
    let g = (r * if smooth { 0.8 } else { 1.0 }).max(2.0) as usize;
    let follow = s.edge_follow.clamp(0.0, 1.0);
    let max_len = ((3.0 + s.length.clamp(0.0, 1.0) * 14.0) * if smooth { 0.7 } else { 1.0 }) as usize;
    let step = (r * 0.8).max(1.0);
    let thr = s.threshold.clamp(0.0, 1.0) * if smooth { 0.35 } else { 1.0 };
    // Smooth keeps the per-stroke colour variation small: it is blended paint, not flecked paint.
    let jitter = s.colour_jitter.clamp(0.0, 1.0) * if smooth { 0.4 } else { 1.0 };
    let mut out = Vec::new();
    let mut gy0 = 0;
    while gy0 < h {
        let mut gx0 = 0;
        while gx0 < w {
            let (x1, y1) = ((gx0 + g).min(w), (gy0 + g).min(h));
            let (mut sum, mut cnt, mut worst, mut at) = (0.0f32, 0.0f32, -1.0f32, (gx0, gy0));
            for y in gy0..y1 {
                for x in gx0..x1 {
                    let i = y * w + x;
                    if alpha[i] < 0.5 {
                        continue;
                    }
                    let d = dist(refimg[i], canvas[i]);
                    sum += d;
                    cnt += 1.0;
                    if d > worst {
                        worst = d;
                        at = (x, y);
                    }
                }
            }
            if cnt > 0.0 && sum / cnt > thr {
                // Trace the stroke from the worst pixel along the isophote.
                let base = refimg[at.1 * w + at.0];
                let jf = [1.0 + jitter * (rng.next() - 0.5) * 0.3, 1.0 + jitter * (rng.next() - 0.5) * 0.3, 1.0 + jitter * (rng.next() - 0.5) * 0.3];
                let color = [(base[0] * jf[0]).clamp(0.0, 1.0), (base[1] * jf[1]).clamp(0.0, 1.0), (base[2] * jf[2]).clamp(0.0, 1.0)];
                let (mut x, mut y) = (at.0 as f32 + 0.5, at.1 as f32 + 0.5);
                let mut pts = vec![(x, y)];
                let mut prev = (0.0f32, 0.0f32);
                for i in 0..max_len {
                    let (ix, iy) = ((x as i32).clamp(0, w as i32 - 1) as usize, (y as i32).clamp(0, h as i32 - 1) as usize);
                    let idx = iy * w + ix;
                    if i >= 2 && dist(refimg[idx], canvas[idx]) < dist(refimg[idx], color) {
                        break;
                    }
                    let (gx, gy) = grad[idx];
                    let mag = gx.hypot(gy);
                    let mut d = if mag < 1e-4 {
                        if prev == (0.0, 0.0) {
                            break;
                        }
                        prev
                    } else {
                        (-gy / mag, gx / mag)
                    };
                    if prev != (0.0, 0.0) {
                        if d.0 * prev.0 + d.1 * prev.1 < 0.0 {
                            d = (-d.0, -d.1);
                        }
                        // High edge_follow follows the new direction closely, low keeps the old one.
                        let f = 0.15 + 0.85 * follow;
                        let m = (f * d.0 + (1.0 - f) * prev.0, f * d.1 + (1.0 - f) * prev.1);
                        let l = m.0.hypot(m.1).max(1e-6);
                        d = (m.0 / l, m.1 / l);
                    }
                    x += d.0 * step;
                    y += d.1 * step;
                    if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 {
                        break;
                    }
                    pts.push((x, y));
                    prev = d;
                }
                if pts.len() < 2 {
                    let d = if prev == (0.0, 0.0) { (1.0, 0.0) } else { prev };
                    pts.push((x + d.0 * r * 0.5, y + d.1 * r * 0.5));
                }
                let colors = pts
                    .iter()
                    .map(|&(px, py)| {
                        let c = refimg[(py as i32).clamp(0, h as i32 - 1) as usize * w + (px as i32).clamp(0, w as i32 - 1) as usize];
                        [(c[0] * jf[0]).clamp(0.0, 1.0), (c[1] * jf[1]).clamp(0.0, 1.0), (c[2] * jf[2]).clamp(0.0, 1.0)]
                    })
                    .collect();
                out.push(Planned { color, radius: r, points: pts, colors });
            }
            gx0 += g;
        }
        gy0 += g;
    }
    // Random painting order within a size, as a hand would not scan in rows.
    for i in (1..out.len()).rev() {
        let j = (rng.next() * (i + 1) as f32) as usize;
        out.swap(i, j.min(i));
    }
    out
}

/// Paint `source` (within `bounds`) as an acrylic painting. Returns the painting on a new surface
/// of the source's format and a report. `heights` receives the paint thickness the strokes leave
/// (when `mixer.acrylic.thickness > 0`). The mixer's acrylic settings are used with Acrylic forced on.
pub fn auto_acrylic(
    source: &Surface,
    bounds: Rect,
    s: &AutoAcrylicSettings,
    mixer: &MixerSettings,
    brush: &BrushSettings,
    mut heights: Option<&mut HeightStroke>,
) -> Result<(Surface, AutoReport), String> {
    let (w, h) = (bounds.width().max(0) as usize, bounds.height().max(0) as usize);
    if w == 0 || h == 0 {
        return Err("nothing to paint: the area is empty".into());
    }
    if (w as u64) * (h as u64) > MAX_PIXELS {
        return Err(format!("the image is too large for Automatic Acrylic Painting ({w}×{h}; at most {MAX_PIXELS} pixels): crop or reduce it first"));
    }
    let fmt = source.format();
    let mut raw = vec![[0.0f32; 4]; w * h];
    source.read_rgba_into(bounds, &mut raw);
    let alpha: Vec<f32> = raw.iter().map(|p| p[3]).collect();
    // Colour is straight (non-premultiplied); transparent pixels carry no colour of their own.
    let photo: Vec<Rgb> = raw.iter().map(|p| [p[0], p[1], p[2]]).collect();

    let smooth = mixer.acrylic.mode == AcrylicMode::Smooth;
    let rs = radii_for(w, h, s, smooth);
    let mut rng = Lcg(s.seed ^ 0x9E37_79B9_7F4A_7C15);
    let mut canvas = Surface::new(fmt);
    let mut cbuf = vec![[0.0f32; 4]; w * h];

    // Block-in: the photograph blurred at the size of the biggest brush.
    // Smooth keeps the block-in close to the photograph so no pale halo or lost structure is left for
    // the strokes to fix; Rough starts from a loose, heavily blurred ground.
    let ground = blur(&photo, w, h, rs[0] * if smooth { 0.8 } else { 1.5 });
    let mut data = vec![0.0f32; w * h * fmt.channels()];
    for (px, (g, a)) in data.chunks_exact_mut(fmt.channels()).zip(ground.iter().zip(&alpha)) {
        from_rgba_into(&fmt, [g[0], g[1], g[2], *a], px);
    }
    canvas.write_region(bounds, &data);

    let mut m = mixer.clone();
    m.acrylic.enabled = true;
    m.load = 1.0;
    m.flow = 1.0;
    m.clean_after_stroke = false;
    m.load_after_stroke = false;
    m.sample_all_layers = false;
    let progress = if s.progress.is_finite() { s.progress.clamp(0.0, 1.0) } else { 1.0 };
    let layers_done = progress * rs.len() as f32;
    let mut report = AutoReport { radii: rs.clone(), ..Default::default() };
    let cap = s.max_strokes.max(1);
    let mut budget = cap;

    for (li, &r) in rs.iter().enumerate() {
        let frac = (layers_done - li as f32).clamp(0.0, 1.0);
        if frac <= 0.0 {
            report.per_layer.push(0);
            continue;
        }
        canvas.read_rgba_into(bounds, &mut cbuf);
        let cur: Vec<Rgb> = cbuf.iter().map(|p| [p[0], p[1], p[2]]).collect();
        // Smooth's finest passes read the photograph almost unblurred so eyes, lips and edges survive.
        let detail_pass = li as f32 / (rs.len().max(2) - 1) as f32;
        let refimg = blur(&photo, w, h, r * if smooth { 0.5 - 0.12 * detail_pass } else { 0.5 });
        let mut plan = plan_layer(&refimg, &cur, &alpha, w, h, r, s, smooth, &mut rng);
        // Thin evenly if the whole job would exceed the stroke budget.
        let remaining_layers = (rs.len() - li) as f32;
        let layer_cap = ((budget as f32) / remaining_layers).ceil() as usize;
        if plan.len() > layer_cap {
            let keep = layer_cap.max(1);
            let stride = plan.len() as f32 / keep as f32;
            plan = (0..keep).map(|i| (i as f32 * stride) as usize).filter_map(|i| (i < plan.len()).then_some(i)).collect::<Vec<_>>().into_iter().map(|i| Planned { color: plan[i].color, radius: plan[i].radius, points: plan[i].points.clone(), colors: plan[i].colors.clone() }).collect();
        }
        let count = ((plan.len() as f32) * frac).ceil() as usize;
        let mut painted = 0;
        for p in plan.into_iter().take(count) {
            let mut stroke = Stroke { brush: brush.clone(), points: Vec::with_capacity(p.points.len()) };
            stroke.brush.size = (p.radius * 2.0).max(1.0);
            // Smooth: a soft-edged tip so a stroke feathers into its neighbours; Rough: firmer edge.
            stroke.brush.hardness = if smooth { 0.3 } else { 0.75 };
            stroke.brush.spacing = if smooth { 0.12 } else { 0.1 };
            stroke.brush.opacity = 1.0;
            stroke.brush.flow = 1.0;
            stroke.brush.pressure_size = false;
            stroke.brush.pressure_opacity = false;
            stroke.brush.mouse_pressure = 0.0;
            stroke.brush.color = [p.color[0], p.color[1], p.color[2], 1.0];
            stroke.brush.seed = rng.next().to_bits() as u64;
            // Larger sizes are mostly wet blending, the last detail passes lay down crisp paint.
            let detail = li as f32 / (rs.len().max(2) - 1) as f32;
            let mut ms = m.clone();
            ms.wet = (mixer.wet * (1.0 - 0.5 * detail)).clamp(0.0, 1.0);
            ms.mix = (mixer.mix * (1.0 - 0.4 * detail)).clamp(0.0, 1.0);
            if smooth {
                // Paint goes on as a glaze that builds up, and picks the canvas up generously except
                // in the finest passes, which must keep detail.
                ms.flow = 0.55;
                ms.wet = (0.35 + 0.5 * (1.0 - detail)).max(mixer.wet * (1.0 - 0.5 * detail)).clamp(0.0, 1.0);
            }
            let to_point = |&(x, y): &(f32, f32)| StrokePoint::new(bounds.x0 as f64 + x as f64, bounds.y0 as f64 + y as f64, 1.0);
            if smooth && p.points.len() > 2 {
                // One stroke painted as short linked pieces: each is loaded with the photograph's colour
                // where it starts, while the pickup well carries over, so the colour changes
                // gradually along the stroke and blends with what is already on the canvas.
                let mut st = MixerState::default();
                let mut i = 0;
                while i + 1 < p.points.len() {
                    let end = (i + 3).min(p.points.len() - 1);
                    let c = p.colors[i];
                    let color = [c[0], c[1], c[2], 1.0];
                    st.load(color);
                    st.color = Some(color);
                    let mut piece = stroke.clone();
                    piece.brush.color = color;
                    piece.points = p.points[i..=end].iter().map(to_point).collect();
                    let dmg = apply_mixer_stroke_h(&mut canvas, None, &piece, &ms, &mut st, None, false, heights.as_deref_mut()).map_err(|StrokeTooLarge| "a brush stroke was too large for the working budget".to_string())?;
                    report.damage = report.damage.union(&dmg);
                    i = end;
                }
            } else {
                for pt in &p.points {
                    stroke.points.push(to_point(pt));
                }
                let mut st = MixerState::default();
                let color = stroke.brush.color;
                st.load(color);
                st.color = Some(color);
                let dmg = apply_mixer_stroke_h(&mut canvas, None, &stroke, &ms, &mut st, None, false, heights.as_deref_mut()).map_err(|StrokeTooLarge| "a brush stroke was too large for the working budget".to_string())?;
                report.damage = report.damage.union(&dmg);
            }
            painted += 1;
        }
        budget = budget.saturating_sub(painted);
        report.strokes += painted;
        report.per_layer.push(painted);
    }
    Ok((canvas, report))
}

/// The mode the automatic painter starts with: rough sweeps read as acrylic on canvas.
pub fn default_mixer() -> MixerSettings {
    let mut m = MixerSettings { wet: 0.6, load: 1.0, mix: 0.5, flow: 1.0, ..Default::default() };
    m.acrylic.enabled = true;
    m.acrylic.mode = AcrylicMode::Rough;
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use labsgraphics_color::PixelFormat;

    /// Left red, right blue, a bright diagonal bar across it.
    fn photo(n: i32) -> Surface {
        let mut s = Surface::new(PixelFormat::RGBA8);
        for y in 0..n {
            for x in 0..n {
                let mut c = if x < n / 2 { [0.85, 0.15, 0.1, 1.0] } else { [0.1, 0.25, 0.85, 1.0] };
                if (x - y).abs() < 4 {
                    c = [0.95, 0.9, 0.3, 1.0];
                }
                s.fill_rect(Rect::new(x, y, x + 1, y + 1), &c);
            }
        }
        s
    }

    fn error(a: &Surface, b: &Surface, n: i32) -> f32 {
        let mut e = 0.0;
        for y in 0..n {
            for x in 0..n {
                let (p, q) = (a.rgba(x, y), b.rgba(x, y));
                e += ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
            }
        }
        e / (n * n) as f32
    }

    fn run(n: i32, progress: f32, seed: u64) -> (Surface, AutoReport) {
        let src = photo(n);
        let s = AutoAcrylicSettings { progress, seed, layers: 3, ..Default::default() };
        auto_acrylic(&src, Rect::new(0, 0, n, n), &s, &default_mixer(), &BrushSettings::default(), None).unwrap()
    }

    #[test]
    fn painting_approaches_the_photograph_progressively() {
        let n = 64;
        let src = photo(n);
        let e0 = error(&run(n, 0.0, 1).0, &src, n);
        let e1 = error(&run(n, 0.5, 1).0, &src, n);
        let e2 = error(&run(n, 1.0, 1).0, &src, n);
        assert!(e1 < e0, "half painted should be closer than the block-in: {e0} {e1}");
        assert!(e2 < e1 + 0.01, "finished should not be worse than half: {e1} {e2}");
        assert!(e2 < 0.2, "final error {e2}");
    }

    #[test]
    fn same_seed_repeats_and_other_seed_differs() {
        let (a, ra) = run(48, 1.0, 5);
        let (b, rb) = run(48, 1.0, 5);
        let (c, _) = run(48, 1.0, 6);
        assert_eq!(ra, rb);
        assert_eq!(error(&a, &b, 48), 0.0);
        assert!(error(&a, &c, 48) > 0.0);
    }

    #[test]
    fn progress_zero_paints_no_strokes_and_full_paints_every_size() {
        let (_, r0) = run(48, 0.0, 1);
        assert_eq!(r0.strokes, 0);
        let (_, r1) = run(48, 1.0, 1);
        assert!(r1.strokes > 0 && r1.per_layer.len() == 3);
        assert!(r1.radii[0] > r1.radii[2]);
    }

    #[test]
    fn strokes_leave_paint_thickness() {
        let src = photo(48);
        let mut hs = HeightStroke::new(0.8);
        let mut m = default_mixer();
        m.acrylic.thickness = 0.8;
        auto_acrylic(&src, Rect::new(0, 0, 48, 48), &AutoAcrylicSettings { layers: 2, ..Default::default() }, &m, &BrushSettings::default(), Some(&mut hs)).unwrap();
        assert!(!hs.is_empty());
        let mut any = 0.0f32;
        for y in 0..48 {
            for x in 0..48 {
                any = any.max(hs.get(x, y));
            }
        }
        assert!(any > 0.1, "{any}");
    }

    #[test]
    fn refuses_empty_and_oversized_areas() {
        let src = Surface::new(PixelFormat::RGBA8);
        let r = auto_acrylic(&src, Rect::new(0, 0, 0, 0), &Default::default(), &default_mixer(), &BrushSettings::default(), None);
        assert!(r.is_err());
        let r = auto_acrylic(&src, Rect::new(0, 0, 6000, 5000), &Default::default(), &default_mixer(), &BrushSettings::default(), None);
        assert!(r.unwrap_err().contains("too large"));
    }

    #[test]
    fn radii_are_descending_and_bounded() {
        let r = radii(1000, 800, &AutoAcrylicSettings::default());
        assert_eq!(r.len(), 4);
        assert!(r.windows(2).all(|p| p[0] > p[1]));
        assert!(r[3] >= 1.5);
    }

    fn run_mode(mode: AcrylicMode, n: i32) -> (Surface, AutoReport) {
        let src = photo(n);
        let mut m = default_mixer();
        m.acrylic.mode = mode;
        let s = AutoAcrylicSettings { layers: 3, ..Default::default() };
        auto_acrylic(&src, Rect::new(0, 0, n, n), &s, &m, &BrushSettings::default(), None).unwrap()
    }

    #[test]
    fn smooth_uses_finer_brushes_and_stays_closer_to_the_photograph_than_rough() {
        let s = AutoAcrylicSettings::default();
        let (rs, rr) = (radii_for(800, 800, &s, true), radii_for(800, 800, &s, false));
        assert!(rs[0] < rr[0] * 0.7 && rs[3] < rr[3], "{rs:?} {rr:?}");
        assert_eq!(rr, radii(800, 800, &s), "Rough keeps the existing brush sizes");
        let n = 64;
        let src = photo(n);
        let (sm, _) = run_mode(AcrylicMode::Smooth, n);
        let (ro, _) = run_mode(AcrylicMode::Rough, n);
        let (es, er) = (error(&sm, &src, n), error(&ro, &src, n));
        assert!(es < er, "smooth {es} should hold the photograph better than rough {er}");
        // And the two modes really render different pixels.
        assert!(error(&sm, &ro, n) > 0.01);
    }

    #[test]
    fn smooth_auto_painting_is_deterministic() {
        let (a, ra) = run_mode(AcrylicMode::Smooth, 48);
        let (b, rb) = run_mode(AcrylicMode::Smooth, 48);
        assert_eq!(ra, rb);
        assert_eq!(error(&a, &b, 48), 0.0);
    }
}
