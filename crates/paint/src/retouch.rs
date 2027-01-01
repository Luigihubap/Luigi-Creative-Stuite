//! Generic dab-driven stroke machinery for the retouching tools (Clone Stamp, Healing Brush, Spot
//! Healing, Dodge/Burn/Sponge, Blur/Sharpen, Smudge, History Brush).
//!
//! Two stroke shapes cover every retouching tool:
//!
//! * **Accumulate, then composite** ([`stroke_coverage`] + [`apply_coverage`]): the stroke's dabs build
//!   up one coverage map (flow builds up, capped at 1), and a *paint image* computed once from the
//!   pre-stroke state (a cloned source, a healed patch, an earlier history state…) is composited
//!   through it at the stroke's opacity. Pixels painted earlier in the same stroke are never re-sampled.
//! * **Sequential dabs** ([`apply_dab_stroke`]): each dab edits a working copy in place (so dab *n*
//!   sees the result of dab *n − 1*, as Dodge, Blur or Smudge need), and the finished working copy is
//!   mixed back at the stroke's opacity.
//!
//! All pixel data here is the surface's *native* channels as normalised `f32` (any depth, any colour
//! model); colour-space-specific work happens in the callbacks.

use labsgraphics_color::{BlendMode, PixelFormat};
use labsgraphics_geom::Rect;
use labsgraphics_raster::{Surface, from_rgba_into, to_rgba};

use crate::{Dab, Stroke, dab_coverage, dabs};

/// A rectangle of native-channel pixels (`rect.width() × rect.height() × ch` floats, row-major).
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub rect: Rect,
    pub ch: usize,
    pub data: Vec<f32>,
}

impl Region {
    /// A zeroed region.
    pub fn new(rect: Rect, ch: usize) -> Self {
        Self { rect, ch, data: vec![0.0; rect.width() as usize * rect.height() as usize * ch] }
    }
    /// Read `rect` from a surface.
    pub fn read(s: &Surface, rect: Rect) -> Self {
        Self { rect, ch: s.channels(), data: s.read_region(rect) }
    }
    pub fn width(&self) -> usize {
        self.rect.width() as usize
    }
    pub fn height(&self) -> usize {
        self.rect.height() as usize
    }
    /// Pixel index of document coordinate `(x, y)` (must lie inside `rect`).
    #[inline]
    pub fn index(&self, x: i32, y: i32) -> usize {
        (y - self.rect.y0) as usize * self.width() + (x - self.rect.x0) as usize
    }
    #[inline]
    pub fn px(&self, x: i32, y: i32) -> &[f32] {
        let i = self.index(x, y) * self.ch;
        &self.data[i..i + self.ch]
    }
    #[inline]
    pub fn px_mut(&mut self, x: i32, y: i32) -> &mut [f32] {
        let i = self.index(x, y) * self.ch;
        let n = self.ch;
        &mut self.data[i..i + n]
    }
    /// Copy of the sub-rectangle `r` (clipped to this region).
    pub fn crop(&self, r: Rect) -> Region {
        let r = r.intersect(&self.rect);
        let mut out = Region::new(r, self.ch);
        let (w, n) = (r.width() as usize, self.ch);
        for y in r.y0..r.y1 {
            let s = self.index(r.x0, y) * n;
            let d = (y - r.y0) as usize * w * n;
            out.data[d..d + w * n].copy_from_slice(&self.data[s..s + w * n]);
        }
        out
    }
    /// Write this region into a surface.
    pub fn write(&self, s: &mut Surface) {
        s.write_region(self.rect, &self.data);
    }
}

/// One dab's footprint: coverage (hardness falloff × dab alpha) over its bounding rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct Footprint {
    pub dab: Dab,
    /// Position of the dab in the stroke (0 = first).
    pub index: usize,
    pub rect: Rect,
    /// `rect.width() × rect.height()` coverage values in 0..1 (already multiplied by flow/pressure).
    pub cov: Vec<f32>,
}

impl Footprint {
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> f32 {
        self.cov[(y - self.rect.y0) as usize * self.rect.width() as usize + (x - self.rect.x0) as usize]
    }
}

/// Bounding rectangle of a dab (1 px of anti-aliasing slack included).
pub fn dab_rect(d: &Dab) -> Rect {
    crate::render::rect_around(d, d.radius)
}

/// Rasterize one dab's coverage.
pub fn footprint(d: &Dab, index: usize, hardness: f32) -> Footprint {
    // A soft tip paints past its nominal radius.
    let rect = crate::render::rect_around(d, crate::tip_reach(d.radius, hardness).max(d.radius));
    let (cx, cy) = (d.center.x as f32, d.center.y as f32);
    let mut cov = Vec::with_capacity(rect.width() as usize * rect.height() as usize);
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let dist = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            cov.push(dab_coverage(dist, d.radius, hardness) * d.alpha);
        }
    }
    Footprint { dab: *d, index, rect, cov }
}

/// Union of the dabs' rectangles.
pub fn stroke_bounds(ds: &[Dab]) -> Rect {
    ds.iter().fold(Rect::EMPTY, |r, d| r.union(&dab_rect(d)))
}

/// Accumulated coverage of a whole stroke: dabs build up (`c ← c + d·(ceil − c)`, "flow"), capped at
/// each dab's opacity ceiling; stroke-level masks (dual brush, texture) applied. Returns the stroke
/// bounds and `width × height` coverage values. Uses the full brush engine (tips and dynamics).
pub fn stroke_coverage(stroke: &Stroke) -> (Rect, Vec<f32>) {
    let mut r = crate::StrokeRenderer::new(&stroke.brush, None, 1.0);
    r.push(&stroke.points);
    r.finish();
    r.dense_coverage()
}

/// [`stroke_coverage`] that admits the **rendered** extent before it is made dense: `None` when the
/// stroke covers more than `max_pixels`.
///
/// Rendering itself is tiled, so it holds only the tiles the dabs touch. The bounds are read from
/// those tiles, after tips, dynamics and scattering have placed every dab, so this is the stroke's
/// real extent rather than an estimate from the input points. Only then is the `width × height`
/// buffer allocated, which is what callers need bounded.
pub fn stroke_coverage_within(stroke: &Stroke, max_pixels: u64) -> Option<(Rect, Vec<f32>)> {
    let mut r = crate::StrokeRenderer::new(&stroke.brush, None, 1.0);
    r.push(&stroke.points);
    r.finish();
    let b = r.bounds();
    if u64::from(b.width()).saturating_mul(u64::from(b.height())) > max_pixels {
        return None;
    }
    Some(r.dense_coverage())
}

/// Index of the alpha channel, if the format has one.
#[inline]
pub fn alpha_index(fmt: &PixelFormat) -> Option<usize> {
    fmt.alpha.then(|| fmt.mode.color_channels())
}

/// Normal-mode "source over destination" at coverage `k`, in native channels (colour channels are
/// channel-agnostic, so this works for RGB, Gray, CMYK, Lab… at any depth).
#[inline]
pub fn over_native(fmt: &PixelFormat, dst: &mut [f32], src: &[f32], k: f32, lock_transparency: bool) {
    match alpha_index(fmt) {
        Some(a) => {
            let (da, sa) = (dst[a], src[a] * k);
            // Zero-weight source-over must preserve even the native float channel bits.
            if sa <= 0.0 {
                return;
            }
            if lock_transparency {
                // Alpha kept: source atop, the colour moves by the source alpha alone (#5783).
                for c in 0..a {
                    dst[c] += (src[c] - dst[c]) * sa;
                }
                return;
            }
            let oa = sa + da * (1.0 - sa);
            if oa > 0.0 {
                for c in 0..a {
                    dst[c] = (src[c] * sa + dst[c] * da * (1.0 - sa)) / oa;
                }
            }
            dst[a] = oa;
        }
        None => {
            for c in 0..dst.len() {
                dst[c] += (src[c] - dst[c]) * k;
            }
        }
    }
}

/// Composite a paint image through a coverage map onto `target`.
///
/// `paint` must cover `rect`; `cov` has one value per pixel of `rect`. The per-pixel weight is
/// `cov × opacity × selection`. Non-normal blend modes composite in straight RGBA (W3C formula).
#[allow(clippy::too_many_arguments)]
pub fn apply_coverage(
    target: &mut Surface,
    rect: Rect,
    cov: &[f32],
    opacity: f32,
    selection: Option<&Surface>,
    lock_transparency: bool,
    paint: &Region,
    blend: BlendMode,
) -> Rect {
    composite_coverage(target, rect, cov, opacity, selection, lock_transparency, paint, blend, false)
}

/// [`apply_coverage`] for the History Brush (#14701): in Normal mode the paint image *replaces*
/// the pixels at the per-pixel weight (a premultiplied mix, alpha included), so a transparent
/// source pixel clears what is there instead of leaving it under the restored pixels. Other
/// modes, locked transparency and targets without alpha composite as [`apply_coverage`] does.
#[allow(clippy::too_many_arguments)]
pub fn restore_coverage(
    target: &mut Surface,
    rect: Rect,
    cov: &[f32],
    opacity: f32,
    selection: Option<&Surface>,
    lock_transparency: bool,
    paint: &Region,
    blend: BlendMode,
) -> Rect {
    composite_coverage(target, rect, cov, opacity, selection, lock_transparency, paint, blend, true)
}

#[allow(clippy::too_many_arguments)]
fn composite_coverage(
    target: &mut Surface,
    rect: Rect,
    cov: &[f32],
    opacity: f32,
    selection: Option<&Surface>,
    lock_transparency: bool,
    paint: &Region,
    blend: BlendMode,
    replace: bool,
) -> Rect {
    if rect.is_empty() {
        return Rect::EMPTY;
    }
    let fmt = target.format();
    let n = fmt.channels();
    let mut region = target.read_region(rect);
    let w = rect.width() as usize;
    let a = alpha_index(&fmt);
    // The selection row under the current coverage row, read once per row.
    let mut sel_row = vec![1.0f32; if selection.is_some() { w } else { 0 }];
    let mut sel_y = None;
    for (i, c) in cov.iter().enumerate() {
        let x = rect.x0 + (i % w) as i32;
        let y = rect.y0 + (i / w) as i32;
        let sel = match selection {
            Some(s) => {
                if sel_y != Some(y) {
                    s.sample_row_strided(y, rect.x0, 1, 0, &mut sel_row);
                    sel_y = Some(y);
                }
                sel_row.get(i % w).copied().unwrap_or(1.0)
            }
            None => 1.0,
        };
        let k = (c * opacity * sel).min(1.0);
        if k <= 0.0 {
            continue;
        }
        let px = &mut region[i * n..(i + 1) * n];
        if lock_transparency && a.is_some_and(|a| px[a] <= 0.0) {
            continue;
        }
        let src = paint.px(x, y);
        if blend == BlendMode::Normal {
            match a {
                Some(a) if replace && !lock_transparency => mix_premultiplied(px, src, a, k),
                _ => over_native(&fmt, px, src, k, lock_transparency),
            }
        } else {
            // A transparent source cannot paint. Skip it before an RGB round trip changes
            // untouched native CMYK/Lab values; Normal handles zero weight in over_native.
            if a.and_then(|a| src.get(a)).is_some_and(|alpha| *alpha <= 0.0) {
                continue;
            }
            let d = to_rgba(&fmt, px);
            let s = to_rgba(&fmt, src);
            let o =
                if lock_transparency { labsgraphics_color::blend::composite_atop(blend, d, s, k) } else { labsgraphics_color::blend::composite(blend, d, s, k) };
            let mut enc = [0.0f32; 8];
            from_rgba_into(&fmt, o, &mut enc);
            px.copy_from_slice(&enc[..n]);
        }
    }
    target.write_region(rect, &region);
    rect
}

/// Run a sequential-dab stroke: `effect(work, footprint)` edits the working copy for each dab in
/// order; the result is mixed back at `stroke.brush.opacity × selection`.
///
/// The working copy covers the stroke bounds grown by `halo` pixels so neighbourhood effects (blur,
/// sharpen) can read around each dab; only the stroke bounds are written back. With
/// `lock_transparency`, alpha is preserved. Returns the damaged rectangle, or [`StrokeTooLarge`]
/// when the working copy would not fit the budget (nothing is painted).
pub fn apply_dab_stroke(
    target: &mut Surface,
    stroke: &Stroke,
    selection: Option<&Surface>,
    lock_transparency: bool,
    halo: i32,
    mut effect: impl FnMut(&mut Region, &Footprint),
) -> Result<Rect, StrokeTooLarge> {
    // Tools that carry pixels from dab to dab need one dab per step, never split bristles.
    let mut whole = stroke.clone();
    whole.brush.mouse_bristles = 0.0;
    let ds = dabs(&whole);
    if ds.is_empty() {
        return Ok(Rect::EMPTY);
    }
    let ctx = crate::BrushContext::new(&stroke.brush);
    let bounds = ds.iter().fold(Rect::EMPTY, |r, d| r.union(&ctx.dab_rect(d, false)));
    let outer = Rect::new(bounds.x0 - halo, bounds.y0 - halo, bounds.x1 + halo, bounds.y1 + halo);
    // The working copy is dense over the whole stroke rectangle, so two distant dabs ask for the
    // area between them. Refuse before reading it.
    if !fits_dab_stroke_budget(outer, target.channels()) {
        return Err(StrokeTooLarge);
    }
    let orig = Region::read(target, outer);
    let mut work = orig.clone();
    for (i, d) in ds.iter().enumerate() {
        effect(&mut work, &ctx.footprint(d, i));
    }
    mix_back(target, &orig, &work, bounds, stroke.brush.opacity, selection, lock_transparency);
    Ok(bounds)
}

/// A sequential-dab stroke whose dense working copy would exceed the memory budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrokeTooLarge;

impl std::fmt::Display for StrokeTooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stroke too large")
    }
}

impl std::error::Error for StrokeTooLarge {}

/// Bytes a sequential-dab stroke's dense buffers may take: the original and working copies over the
/// grown stroke rectangle and the mixed result, `f32` samples.
const MAX_DAB_STROKE_BYTES: u64 = if cfg!(target_pointer_width = "64") { 4 << 30 } else { 1 << 30 };

/// Whether [`apply_dab_stroke`]'s three `channels`-deep planes over `outer` fit [`MAX_DAB_STROKE_BYTES`].
fn fits_dab_stroke_budget(outer: Rect, channels: usize) -> bool {
    (outer.width() as u64)
        .checked_mul(outer.height() as u64)
        .and_then(|px| px.checked_mul(channels as u64)?.checked_mul(3 * size_of::<f32>() as u64))
        .is_some_and(|b| b <= MAX_DAB_STROKE_BYTES)
}

/// Mix a sequential-dab stroke's working pixels `work` back over the original `orig` at
/// `opacity × selection` inside `rect`, and write that area to `target`: the last step of
/// [`apply_dab_stroke`], shared with live previews that run the dabs as they come.
pub fn mix_back(target: &mut Surface, orig: &Region, work: &Region, rect: Rect, opacity: f32, selection: Option<&Surface>, lock_transparency: bool) {
    let fmt = target.format();
    let a = alpha_index(&fmt);
    let mut out = orig.crop(rect);
    let n = out.ch;
    let opacity = opacity.clamp(0.0, 1.0);
    let mut sel_row = vec![1.0f32; if selection.is_some() { rect.width() as usize } else { 0 }];
    for y in rect.y0..rect.y1 {
        if let Some(s) = selection {
            s.sample_row_strided(y, rect.x0, 1, 0, &mut sel_row);
        }
        for x in rect.x0..rect.x1 {
            let sel = if selection.is_some() { sel_row.get((x - rect.x0) as usize).copied().unwrap_or(1.0) } else { 1.0 };
            let k = opacity * sel;
            if k <= 0.0 {
                continue;
            }
            let wv = work.px(x, y);
            let i = out.index(x, y) * n;
            let o = &mut out.data[i..i + n];
            // Untouched by the dabs: keep the pixel exactly (the premultiplied mix can round it).
            if *o == *wv {
                continue;
            }
            match a {
                // Alpha changes: mix premultiplied, so colour under transparent pixels doesn't bleed in.
                Some(a) if !lock_transparency => mix_premultiplied(o, wv, a, k),
                _ => {
                    for c in 0..n {
                        if lock_transparency && Some(c) == a {
                            continue;
                        }
                        o[c] += (wv[c] - o[c]) * k;
                    }
                }
            }
        }
    }
    out.write(target);
}

/// `dst ← lerp(dst, src, k)` in premultiplied space (straight in, straight out; `a` = alpha index).
/// Where the result is fully transparent the colour is mixed straight, so it stays defined.
#[inline]
pub fn mix_premultiplied(dst: &mut [f32], src: &[f32], a: usize, k: f32) {
    let (Some(&da), Some(&sa)) = (dst.get(a), src.get(a)) else { return };
    // Weighted, not `d + (s - d) * k`: at k = 1 the destination drops out exactly, even for
    // large 32-bit values (or a tiny alpha next to 1) where the difference would round away the source.
    let oa = da * (1.0 - k) + sa * k;
    for (c, (d, s)) in dst.iter_mut().zip(src).enumerate() {
        if c == a {
            continue;
        }
        *d = if oa > 0.0 { (*d * da * (1.0 - k) + *s * sa * k) / oa } else { *d * (1.0 - k) + *s * k };
    }
    if let Some(d) = dst.get_mut(a) {
        *d = oa;
    }
}

/// Smudge state: a colour buffer carried from dab to dab (centred on the dab), which is laid down at
/// `strength` and then re-picks-up the pixels under the dab. Use with [`apply_dab_stroke`].
#[derive(Clone, Debug)]
pub struct Smudge {
    /// 0..1: how much carried colour each dab lays down (and keeps).
    pub strength: f32,
    /// Finger painting: start the stroke with this native-channel colour instead of the pixels under
    /// the first dab.
    pub finger: Option<Vec<f32>>,
    radius: i32,
    /// Alpha channel index: when set, the carried colour is premultiplied, so smudging into or out
    /// of transparency never drags in the (meaningless) colour of transparent pixels.
    alpha: Option<usize>,
    /// Carried colour (premultiplied when `alpha` is set).
    carry: Option<Vec<f32>>,
    /// Painting Mode (#12959): how the smudged colour replaces the pixel, see [`Smudge::with_mode`].
    mode: BlendMode,
    /// For a Mode other than Normal: the pixels as they were before the stroke first reached
    /// them, in cells of [`ORIGIN_CELL`]² × (R, G, B, alpha); a NaN red marks a pixel not reached yet.
    origin: std::collections::HashMap<(i32, i32), Vec<f32>>,
    /// 0..1: how streaky the stroke is. Across the stroke the tip is split into thin lanes, each
    /// laying down its own random share of the carried colour, so the paint is dragged in bristle
    /// streaks that follow the stroke direction instead of a soft even blur. 0 = off.
    bristles: f32,
    /// Reused x-thread samples for the canvas tooth; avoids hashing the same column once per row.
    tooth_x: Vec<f32>,
    /// Centre of the last dab that moved the stroke, and the smoothed stroke direction (unit).
    last: Option<(f32, f32)>,
    dir: Option<(f32, f32)>,
    /// The painting brush of the Soft Skin Blend preset: (smoothness, detail protection, oil
    /// surface), each 0..1.
    skin_blend: Option<(f32, f32, f32)>,
    /// Owner edition: the Impasto Mix mode (paint load, pigment mixing, textured tips). `None` = plain smudge.
    impasto: Option<crate::impasto::ImpastoState>,
    /// Stage 2: where the Impasto Mix stroke records paint thickness. `None` keeps Stage 1's look
    /// (the relief baked into the colour); with a store the colour stays the paint's own.
    heights: Option<std::sync::Arc<std::sync::Mutex<crate::impasto::HeightStroke>>>,
}

/// A repeatable random number in 0..1 for bristle lane `i`.
fn lane_noise(i: i32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x9E37_79B1) ^ 0x85EB_CA6B;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Smoothly varying [`lane_noise`] at `t`, so neighbouring bristles blend without hard stripes.
fn soft_noise(t: f32) -> f32 {
    let i = t.floor();
    let f = t - i;
    let a = lane_noise(i as i32);
    a + (lane_noise((i as i32).wrapping_add(1)) - a) * f * f * (3.0 - 2.0 * f)
}

/// Canvas tooth height (0..1) at a canvas position, given the two reusable thread samples.
/// Keeping the x/y noise separate lets a dab calculate each thread only once per column/row.
#[inline]
fn canvas_tooth_with_noise(x_noise: f32, y_noise: f32, x: i32, y: i32) -> f32 {
    let weave = x_noise * 0.5 + y_noise * 0.5;
    let grain = lane_noise(x.wrapping_mul(7919).wrapping_add(y.wrapping_mul(104_729)));
    weave * 0.75 + grain * 0.25
}

#[cfg(test)]
fn canvas_tooth(x: i32, y: i32) -> f32 {
    canvas_tooth_with_noise(soft_noise(x as f32 / 2.6), soft_noise(y as f32 / 2.6 + 71.3), x, y)
}

/// Side of the cells of [`Smudge`]'s pre-stroke pixels (dense cells, as a map lookup per pixel is slow).
const ORIGIN_CELL: i32 = 64;

/// Mix the carried colour `carried` (premultiplied when `alpha` is set) into `px` at `k`.
#[inline]
fn lay_down(px: &mut [f32], carried: &[f32], alpha: Option<usize>, k: f32) {
    match alpha {
        Some(a) => {
            // Back to straight for the mix (premultiplied lerp towards the carried colour).
            let ca = carried[a];
            let mut buf = [0.0f32; 16];
            let m = carried.len().min(buf.len());
            buf[..m].copy_from_slice(&carried[..m]);
            let src = &mut buf[..m];
            if ca > 1e-6 {
                for (c, v) in src.iter_mut().enumerate() {
                    if c != a {
                        *v /= ca;
                    }
                }
            }
            mix_premultiplied(px, src, a, k);
        }
        None => {
            for (p, c) in px.iter_mut().zip(carried) {
                *p += (*c - *p) * k;
            }
        }
    }
}

/// Smoothstep used by the painting brush.
#[inline]
fn skin_smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Sample points of the four quarters of the paint tip: (along the stroke, across it), in radii.
const PAINT_QUARTERS: [(f32, f32); 4] = [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];
const PAINT_STEPS: [f32; 4] = [0.0, 0.3, 0.62, 1.0];

/// One dab's view of the picture for the Soft Skin Blend painting brush.
struct PaintDab {
    /// The pixels as they were before this dab, so painting has no scan-order bias.
    src: Region,
    alpha: Option<usize>,
    /// [`PaintDab::fine_line`] of the pixels looked at so far (NaN = not yet).
    lines: Vec<std::cell::Cell<f32>>,
    dir: (f32, f32),
    /// Half length along the stroke and half width across it of the patch that forms one touch of paint.
    long: f32,
    wide: f32,
    lane_w: f32,
    settings: (f32, f32, f32),
}

impl PaintDab {
    /// How much the pixel belongs to a fine line (0..1): a chain, a lash, a hair, a parting. A line
    /// differs the same way from the pixels on both of its sides; a patch edge or a soft shadow does
    /// not. The contrast is judged against the brightness there, so dark hair counts too.
    fn fine_line(&self, x: i32, y: i32) -> f32 {
        let wr = self.src.rect;
        let (x, y) = (x.clamp(wr.x0, wr.x1 - 1), y.clamp(wr.y0, wr.y1 - 1));
        let cell = &self.lines[(y - wr.y0) as usize * self.src.width() + (x - wr.x0) as usize];
        if !cell.get().is_nan() {
            return cell.get();
        }
        let light = |x: i32, y: i32| {
            let p = self.src.px(x.clamp(wr.x0, wr.x1 - 1), y.clamp(wr.y0, wr.y1 - 1));
            p[0] * 0.30 + p[1] * 0.59 + p[2] * 0.11
        };
        let here = light(x, y);
        let mut line = 0.0f32;
        for reach in [4, 10] {
            for (ox, oy) in [(1, 0), (0, 1), (1, 1), (1, -1)] {
                // How far this spot stands out from both sides, looking across (ox, oy).
                let stands = |x: i32, y: i32| {
                    let at = light(x, y);
                    let a = at - light(x + ox * reach, y + oy * reach);
                    let b = at - light(x - ox * reach, y - oy * reach);
                    if a * b > 0.0 { a.abs().min(b.abs()).copysign(a) } else { 0.0 }
                };
                let centre = stands(x, y);
                if centre.abs() <= line {
                    continue;
                }
                // A line goes on; a speck of camera grain or a pore does not.
                let sign = 1.0f32.copysign(centre);
                let onward = [-2, 2].map(|t| (stands(x - oy * t, y + ox * t) * sign).max(0.0));
                line = line.max(centre.abs().min(onward[0].max(onward[1])));
            }
        }
        let found = skin_smoothstep(0.12, 0.22, line / (0.12 + here));
        cell.set(found);
        found
    }

    /// The paint colour at (x, y), premultiplied like the carried colour (the working copy is straight), and how strongly it should
    /// be protected (0..1). The patch around the pixel is split into four quarters and the calmest
    /// quarters win, so colours gather into soft patches of paint while edges stay edges. The patch
    /// is long along the stroke, which pulls the paint in the direction the brush moves.
    fn paint(&self, x: i32, y: i32, out: &mut [f32]) -> f32 {
        let (_, detail, surface) = self.settings;
        let n = out.len();
        let here = self.src.px(x, y);
        out.copy_from_slice(&here[..n]);
        let pa = self.alpha.map_or(1.0, |a| here[a]);
        premultiply(out, self.alpha);
        if pa <= 0.01 {
            return 1.0;
        }
        let (dx, dy) = self.dir;
        let wr = self.src.rect;
        let across = x as f32 * -dy + y as f32 * dx;
        let along = x as f32 * dx + y as f32 * dy;
        // Each bristle lane reaches for colour a little to one side, which leaves visible strands.
        let lane = across / self.lane_w + (soft_noise(along / (self.lane_w * 7.0)) - 0.5);
        let shift = (soft_noise(lane) - 0.5) * surface * self.wide * 0.6;
        let (bx, by) = (x as f32 - dy * shift, y as f32 + dx * shift);

        let (mut sum, mut total) = ([0.0f32; 3], 0.0f32);
        for (su, sv) in PAINT_QUARTERS {
            let (mut mean, mut square, mut count) = ([0.0f32; 3], 0.0f32, 0.0f32);
            for a in PAINT_STEPS {
                for c in PAINT_STEPS {
                    // Round tip: leave out the far corners.
                    if a * a + c * c > 1.45 {
                        continue;
                    }
                    let (u, v) = (su * a * self.long, sv * c * self.wide);
                    let sx = ((bx + u * dx - v * dy).round() as i32).clamp(wr.x0, wr.x1 - 1);
                    let sy = ((by + u * dy + v * dx).round() as i32).clamp(wr.y0, wr.y1 - 1);
                    let p = self.src.px(sx, sy);
                    let sa = self.alpha.map_or(1.0, |a| p[a]);
                    if sa <= 0.02 {
                        continue;
                    }
                    for k in 0..3 {
                        let value = p[k];
                        mean[k] += value * sa;
                        square += value * value * sa;
                    }
                    count += sa;
                }
            }
            if count <= 0.0 {
                continue;
            }
            let mut variance = square / count;
            for m in &mut mean {
                *m /= count;
                variance -= *m * *m;
            }
            // Calm quarters count far more than busy ones.
            let w = 1.0 / (0.004 + variance.max(0.0)).powi(2);
            for k in 0..3 {
                sum[k] += mean[k] * w;
            }
            total += w;
        }
        if total <= 0.0 {
            return 1.0;
        }
        let straight = |k: usize| here[k];
        let colour = sum.map(|v| v / total);
        // A pixel far from the paint around it is a feature: an eyelash, a catchlight, a bead.
        let difference = (0..3).map(|k| (straight(k) - colour[k]).abs()).fold(0.0f32, f32::max);
        let strength = 0.4 + 0.6 * detail;
        // A line is guarded together with its soft rim, or repeated strokes would eat into it.
        let mut line = 0.0f32;
        for (ox, oy) in [(0, 0), (-2, 0), (2, 0), (0, -2), (0, 2)] {
            line = line.max(self.fine_line(x + ox, y + oy));
        }
        let protect = (skin_smoothstep(0.07, 0.24, difference) * strength).max(line * (detail * 1.5).min(1.0));
        // Thin ridges of paint, lighter and darker, following the stroke.
        let ridge = (soft_noise(lane * 1.4 + 31.0) - 0.5) * 0.2 * surface * (1.0 - protect);
        for k in 0..3 {
            let v = (colour[k] * (1.0 + ridge)).clamp(0.0, 1.0);
            let v = v + (straight(k) - v) * protect;
            out[k] = if self.alpha.is_some() { v * pa } else { v };
        }
        protect
    }
}

impl Smudge {
    /// Radius of the carried-colour buffer, including pixels outside a pressure-sized dab.
    /// Both the first pickup and every subsequent pickup need this entire neighbourhood.
    pub fn sampling_radius(max_brush_size: f32) -> i32 {
        ((max_brush_size / 2.0).ceil() as i32).saturating_add(2)
    }

    pub fn new(strength: f32, finger: Option<Vec<f32>>, max_brush_size: f32) -> Self {
        Self {
            strength: strength.clamp(0.0, 1.0),
            finger,
            radius: Self::sampling_radius(max_brush_size),
            alpha: None,
            carry: None,
            mode: BlendMode::Normal,
            origin: Default::default(),
            bristles: 0.0,
            tooth_x: Vec::new(),
            last: None,
            dir: None,
            skin_blend: None,
            impasto: None,
            heights: None,
        }
    }

    /// Impasto Mix (owner edition only): the dabs carry paint that starts as `fg` (straight RGB) at
    /// the Color Load, mixes like pigment and leaves a textured mark. Does nothing without
    /// [`crate::SIGNATURE_PAINT`].
    pub fn with_impasto(self, params: crate::impasto::ImpastoParams, fg: [f32; 3]) -> Self {
        self.with_impasto_if(crate::SIGNATURE_PAINT, params, fg)
    }

    fn with_impasto_if(mut self, enabled: bool, params: crate::impasto::ImpastoParams, fg: [f32; 3]) -> Self {
        self.impasto = enabled.then(|| crate::impasto::ImpastoState::new(params, fg));
        self
    }

    /// Impasto Mix records the paint's thickness in `store` instead of shading the colour. Does
    /// nothing unless the Impasto Mix mode is installed ([`Self::with_impasto`]).
    pub fn with_paint_height(mut self, store: std::sync::Arc<std::sync::Mutex<crate::impasto::HeightStroke>>) -> Self {
        self.heights = self.impasto.is_some().then_some(store);
        self
    }

    /// Turn the smudge into the Soft Skin Blend painting brush: the picture's own colours gather
    /// into soft patches of paint that follow the stroke. No fixed colour palette.
    pub fn with_skin_blend(mut self, mix: f32, detail: f32, paint: f32) -> Self {
        self.skin_blend = Some((mix.clamp(0.0, 1.0), detail.clamp(0.0, 1.0), paint.clamp(0.0, 1.0)));
        self
    }

    /// Whether this smudge runs the Impasto Mix mode.
    pub fn is_impasto(&self) -> bool {
        self.impasto.is_some()
    }

    /// Streaky, bristle-like smudging (0..1). 0 keeps the plain soft smudge.
    pub fn with_bristles(mut self, amount: f32) -> Self {
        self.bristles = if crate::SIGNATURE_PAINT { amount.clamp(0.0, 1.0) } else { 0.0 };
        self
    }

    /// Mix in premultiplied space using alpha channel `a` (the format's [`alpha_index`]).
    pub fn with_alpha(mut self, a: Option<usize>) -> Self {
        self.alpha = a;
        self
    }

    /// The options bar's Mode (#12959). The smudged colour (the pixel mixed with the carried colour
    /// at `strength`, as Normal writes it under a full tip) is blended with the pixel as it was
    /// before the stroke, the way a paint colour would be, and laid down through the tip's
    /// coverage: Darken keeps the darker of the two per channel, Hue takes the smudged colour's
    /// hue with the original saturation and luminosity. The next dab picks up what was written.
    /// For working copies whose first three channels are R, G, B; alpha is smudged as in Normal.
    pub fn with_mode(mut self, mode: BlendMode) -> Self {
        self.mode = mode;
        self
    }

    /// One Impasto Mix dab: lay the carried paint (per bristle lane its own colour channel) through
    /// the tip's height map, then pick up what was under the tip and carry the mix on.
    fn impasto_dab(&mut self, work: &mut Region, fp: &Footprint) {
        use crate::impasto::{apply_shade, height_shade, height_target, lane_of, tip_density, tip_height, ImpastoMode};
        let alpha = self.alpha.filter(|a| *a < work.ch);
        let strength = self.strength;
        let (dx, dy) = {
            let angle = self.impasto.as_ref().and_then(|s| s.params.angle);
            match angle {
                Some(a) => (a.cos(), a.sin()),
                None => self.dir.unwrap_or((1.0, 0.0)),
            }
        };
        let Some(st) = self.impasto.as_mut() else { return };
        // Stage 2: the thickness store (its lock is held for the dab; a poisoned one still works).
        let mut store = self.heights.as_ref().map(|h| h.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        // The paint's body (Paint Thickness), when this stroke records thickness.
        let body = store.as_ref().map(|hs| hs.thickness);
        let thickness = store.as_ref().map_or(0.0, |h| h.thickness);
        let wr = work.rect;
        let r = fp.dab.radius.max(1.0);
        let (fx, fy) = (fp.dab.center.x as f32, fp.dab.center.y as f32);
        let (mode, tex, seed) = (st.params.mode, st.params.texture, st.params.seed);
        let (x0, x1) = (fp.rect.x0.max(wr.x0), fp.rect.x1.min(wr.x1));
        let (y0, y1) = (fp.rect.y0.max(wr.y0), fp.rect.y1.min(wr.y1));
        let tip = |x: i32, y: i32| {
            let (ox, oy) = (x as f32 + 0.5 - fx, y as f32 + 0.5 - fy);
            (ox * -dy + oy * dx, ox * dx + oy * dy)
        };
        let rgb_at = |work: &Region, x: i32, y: i32| -> Option<[f32; 3]> {
            let px = work.px(x, y);
            let a = alpha.map_or(1.0, |a| px[a]);
            (a > 0.05).then_some([px[0], px[1], px[2]])
        };
        if !st.started {
            let (mut acc, mut ws) = ([[0.0f32; 3]; 3], [0.0f32; 3]);
            for y in y0..y1 {
                for x in x0..x1 {
                    let cov = fp.at(x, y);
                    let (u, _) = tip(x, y);
                    let third = if u < -r / 3.0 { 0 } else if u > r / 3.0 { 2 } else { 1 };
                    if let (true, Some(c)) = (cov > 0.01, rgb_at(work, x, y)) {
                        for k in 0..3 {
                            acc[third][k] += c[k] * cov;
                        }
                        ws[third] += cov;
                    }
                }
            }
            let under = [0, 1, 2].map(|t| (ws[t] > 0.0).then(|| [acc[t][0] / ws[t], acc[t][1] / ws[t], acc[t][2] / ws[t]]));
            let fg = st.chan[0];
            st.start(fg, under);
        }
        // A blade has no side to face until the stroke moves, so it lays nothing until then.
        let blade = mode == ImpastoMode::Knife && body.is_some();
        if blade && st.params.angle.is_none() && self.dir.is_none() {
            return;
        }
        let load = st.load();
        let (mut acc, mut ws) = ([[0.0f32; 3]; 3], [0.0f32; 3]);
        let (mut dep, mut count) = (0.0f32, 0u32);
        // The light comes from the upper left; the step towards it, in tip coordinates.
        let (sx, sy) = (-0.7f32, -0.7f32);
        let (du, dv) = (sx * -dy + sy * dx, sx * dx + sy * dy);
        for y in y0..y1 {
            for x in x0..x1 {
                let cov0 = fp.at(x, y);
                if cov0 <= 0.002 {
                    continue;
                }
                let (u, v) = tip(x, y);
                // The blade is a flat bar across the stroke, so its marks end square.
                let cov0 = if blade { cov0 * ((0.45 * r - v.abs()) / (0.15 * r) + 0.5).clamp(0.0, 1.0) } else { cov0 };
                if cov0 <= 0.002 {
                    continue;
                }
                let (xf, yf) = (x as f32, y as f32);
                let lane = lane_of(u, r);
                let ch = st.channel_of(lane);
                // What is under this lane right now, for the pick-up.
                if let Some(c) = rgb_at(work, x, y) {
                    for k in 0..3 {
                        acc[ch][k] += c[k] * cov0;
                    }
                    ws[ch] += cov0;
                }
                // The blade has a hard edge; the other tips keep the tip's own softness.
                let cov = match (mode, body) {
                    (ImpastoMode::Knife, Some(t)) => crate::impasto::knife_edge(cov0, t),
                    (ImpastoMode::Knife, None) => ((cov0 - 0.3) / 0.4).clamp(0.0, 1.0),
                    _ => cov0,
                };
                // The blade is smooth steel: flat paint, plus its own crests and grooves.
                let mut h = if blade { 0.55 } else { tip_height(mode, u, v, r, xf, yf, seed) };
                if blade && u.abs() > 0.82 * r {
                    h = 0.72;
                }
                if mode == ImpastoMode::Knife
                    && let Some(t) = body
                {
                    // Thick paint holds the blade's ridges; soft paint levels out.
                    h = (h + crate::impasto::knife_ridges(u, r, xf, yf, seed) * 0.7 * t).clamp(0.0, 1.0);
                }
                let w = if blade {
                    // A blade lays solid paint, so even the ends of a mark, which only a few dabs
                    // reach, cover what is under them.
                    (cov * (strength * 1.6).min(1.0) * (0.8 + 0.2 * load)).clamp(0.0, 1.0)
                } else {
                    (cov * strength * tip_density(mode, h, tex) * (0.25 + 0.75 * load)).clamp(0.0, 1.0)
                };
                if w <= 0.0 {
                    continue;
                }
                // The paint's colour is the carried colour, never shaded by its own thickness: the
                // thickness goes to the height store and is lit when the canvas is drawn. Without a
                // store (Stage 1 callers) the relief is baked into the colour as before.
                let paint = match store.as_mut() {
                    Some(hs) => {
                        if thickness > 0.0 {
                            let cur = hs.get(x, y);
                            let mut target = height_target(mode, h, thickness, load, cur);
                            if mode == ImpastoMode::Knife {
                                target = crate::impasto::knife_scrape(target, hs.before(x, y));
                            }
                            let mut laid = cur + (target - cur) * w;
                            if mode == ImpastoMode::Knife {
                                // What the blade shaves off is pushed out to its edges; soft paint
                                // runs off it sooner.
                                st.ridge = (st.ridge + (cur - laid).max(0.0)).min(200.0);
                                if u.abs() > 0.72 * r {
                                    let push = (st.ridge * 0.008).min((1.0 - laid).max(0.0) * 0.08 * thickness);
                                    laid += push;
                                    st.ridge -= push;
                                }
                            }
                            hs.set(x, y, laid);
                        }
                        st.chan[ch]
                    }
                    None => {
                        let h2 = tip_height(mode, u + du, v + dv, r, xf + sx, yf + sy, seed);
                        apply_shade(st.chan[ch], height_shade(h, h2, tex))
                    }
                };
                let px = work.px_mut(x, y);
                let pa = alpha.map_or(1.0, |a| px[a]);
                let out_a = w + pa * (1.0 - w);
                if out_a <= 0.0 {
                    continue;
                }
                let mixed = crate::impasto::mix_pigment([px[0], px[1], px[2]], paint, w / out_a);
                px[..3].copy_from_slice(&mixed);
                if let Some(a) = alpha {
                    px[a] = out_a;
                }
                dep += w;
                count += 1;
            }
        }
        let sampled = [0, 1, 2].map(|c| (ws[c] > 0.0).then(|| [acc[c][0] / ws[c], acc[c][1] / ws[c], acc[c][2] / ws[c]]));
        // A loaded blade holds its paint far longer than bristles do.
        st.decay(dep / count.max(1) as f32 * if blade { 0.2 } else { 1.0 });
        // A knife drags soft paint along far more readily than thick paint.
        let drag = match (mode, body) {
            // Below half Color Load the knife turns into a blender: it takes up what it crosses
            // and drags it along, down to no paint of its own at 0.
            (ImpastoMode::Knife, Some(t)) => 0.04 + 0.4 * (1.0 - t) * (1.0 - t) + 3.0 * ((0.5 - st.params.load) * 2.0).clamp(0.0, 1.0),
            _ => 1.0,
        };
        st.carry(sampled, drag);
    }

    /// Apply one dab to the working copy.
    pub fn dab(&mut self, work: &mut Region, fp: &Footprint) {
        let (r, n) = (self.radius, work.ch);
        if n == 0 {
            return;
        }
        let side = (2 * r + 1) as usize;
        let (cx, cy) = (fp.dab.center.x.floor() as i32, fp.dab.center.y.floor() as i32);
        let wr = work.rect;
        // Stroke direction (smoothed over the last dabs) for the bristle lanes.
        let (fx, fy) = (fp.dab.center.x as f32, fp.dab.center.y as f32);
        match self.last {
            Some((lx, ly)) => {
                let (mx, my) = (fx - lx, fy - ly);
                let len = (mx * mx + my * my).sqrt();
                if len > 0.5 {
                    let raw = (mx / len, my / len);
                    let d = match self.dir {
                        Some((px, py)) => {
                            let (a, b) = (px * 0.7 + raw.0 * 0.3, py * 0.7 + raw.1 * 0.3);
                            let l = (a * a + b * b).sqrt().max(1e-6);
                            (a / l, b / l)
                        }
                        None => raw,
                    };
                    self.dir = Some(d);
                    self.last = Some((fx, fy));
                }
            }
            None => self.last = Some((fx, fy)),
        }
        if self.impasto.is_some() && n >= 3 && self.alpha.is_none_or(|a| a >= 3) {
            self.impasto_dab(work, fp);
            return;
        }
        let bristles = self.bristles;
        let lane_dir = if bristles > 0.0 { self.dir } else { None };
        // Lane width follows the brush size (about 18 lanes across a full tip).
        let lane_w = ((2 * r) as f32 / 18.0).clamp(1.2, 5.0);
        let tooth = (bristles * 4.0).min(1.0) * 0.65;
        let skip_scale = 1.0 / (lane_w * 9.0);
        let (x0, x1, y0, y1) = (fp.rect.x0.max(wr.x0), fp.rect.x1.min(wr.x1), fp.rect.y0.max(wr.y0), fp.rect.y1.min(wr.y1));
        if lane_dir.is_some() {
            self.tooth_x.clear();
            self.tooth_x.extend((x0..x1).map(|x| soft_noise(x as f32 / 2.6)));
        }
        let alpha = self.alpha.filter(|a| *a < n);
        // The painting brush needs the picture as it is before this dab. Its touch of paint grows
        // with the brush and the Smoothness setting.
        let painter = self.skin_blend.filter(|s| s.0 > 0.0 && (3..=16).contains(&n) && alpha.is_none_or(|a| a >= 3)).map(|settings| {
            let tip = fp.dab.radius.max(1.0);
            let wide = (tip * (0.03 + 0.09 * settings.0)).clamp(1.5, 14.0);
            let long = wide * 1.7;
            let pad = (long + wide * 2.0).ceil() as i32 + 1;
            let area = Rect::new((x0 - pad).max(wr.x0), (y0 - pad).max(wr.y0), (x1 + pad).min(wr.x1), (y1 + pad).min(wr.y1));
            let src = work.crop(area);
            let lines = vec![std::cell::Cell::new(f32::NAN); src.width() * src.height()];
            PaintDab { src, lines, alpha, dir: self.dir.unwrap_or((1.0, 0.0)), long, wide, lane_w: (tip / 6.0).clamp(2.5, 11.0), settings }
        }).filter(|_| x0 < x1 && y0 < y1);
        let blend = (self.mode != BlendMode::Normal && (3..=16).contains(&n) && alpha.is_none_or(|a| a >= 3)).then_some(self.mode);
        let mut cell: Option<((i32, i32), &mut Vec<f32>)> = None;
        let carry = self.carry.get_or_insert_with(|| {
            let mut c = vec![0.0f32; side * side * n];
            match &self.finger {
                Some(f) => {
                    let mut f = f.clone();
                    f.resize(n, 1.0);
                    premultiply(&mut f, alpha);
                    for dst in c.chunks_exact_mut(n) {
                        dst.copy_from_slice(&f);
                    }
                }
                None => {
                    // Straight into the buffer: no per-pixel allocation.
                    for (qy, row) in c.chunks_exact_mut(side * n).enumerate() {
                        let y = (cy + qy as i32 - r).clamp(wr.y0, wr.y1 - 1);
                        for (qx, dst) in row.chunks_exact_mut(n).enumerate() {
                            let x = (cx + qx as i32 - r).clamp(wr.x0, wr.x1 - 1);
                            dst.copy_from_slice(work.px(x, y));
                            premultiply(dst, alpha);
                        }
                    }
                }
            }
            c
        });
        // Lay down the carried colour. The horizontal canvas thread is shared by every row;
        // sample the vertical thread once per row instead of hashing both directions per pixel.
        for y in y0..y1 {
            let y_tooth = if lane_dir.is_some() { soft_noise(y as f32 / 2.6 + 71.3) } else { 0.0 };
            for x in x0..x1 {
                let mut cov = fp.at(x, y);
                if let Some((dx, dy)) = lane_dir {
                    // The distance across the stroke from the dab centre picks the lane.
                    let u = (x as f32 + 0.5 - fx) * -dy + (y as f32 + 0.5 - fy) * dx;
                    let v = (x as f32 + 0.5) * dx + (y as f32 + 0.5) * dy;
                    let lane = u / lane_w;
                    // Uneven bristles (broad clumps and fine hairs) that skip slowly along the stroke.
                    let hair = soft_noise(lane) * 0.65 + soft_noise(lane * 0.37 + 19.0) * 0.35;
                    let skip = soft_noise(v * skip_scale + lane.floor() * 5.7);
                    cov *= 1.0 - bristles * (hair * 0.8 + skip * 0.2);
                    // Paint catches on the raised canvas and thins in the valleys.
                    let canvas = canvas_tooth_with_noise(self.tooth_x[(x - x0) as usize], y_tooth, x, y);
                    cov *= 1.0 - tooth * (1.0 - canvas);
                }
                let mut k = cov * self.strength;
                let (qx, qy) = (x - cx + r, y - cy + r);
                if k <= 0.0 || qx < 0 || qy < 0 || qx >= side as i32 || qy >= side as i32 {
                    continue;
                }
                let q = (qy as usize * side + qx as usize) * n;
                let mut painted = [0.0f32; 16];
                let carried = match &painter {
                    Some(p) => {
                        let protect = p.paint(x, y, &mut painted[..n]);
                        // Wet paint dragged from behind the brush, less of it over features.
                        // Only paint of a similar colour is dragged, so features are never smeared.
                        let held = &carry[q..q + n];
                        let apart = painted[..3].iter().zip(held).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
                        let drag = self.strength * 0.7 * (1.0 - protect) * (1.0 - skin_smoothstep(0.04, 0.18, apart));
                        for (out, held) in painted[..n].iter_mut().zip(held) {
                            *out += (*held - *out) * drag;
                        }
                        k = cov * (0.2 + 0.45 * p.settings.0) * (1.0 - 0.6 * protect);
                        &painted[..n]
                    }
                    None => &carry[q..q + n],
                };
                let px = work.px_mut(x, y);
                let Some(mode) = blend else {
                    lay_down(px, carried, alpha, k);
                    continue;
                };
                let key = (x.div_euclid(ORIGIN_CELL), y.div_euclid(ORIGIN_CELL));
                if cell.as_ref().map(|c| c.0) != Some(key) {
                    cell = Some((key, self.origin.entry(key).or_insert_with(|| vec![f32::NAN; (ORIGIN_CELL * ORIGIN_CELL * 4) as usize])));
                }
                let i = ((y.rem_euclid(ORIGIN_CELL) * ORIGIN_CELL + x.rem_euclid(ORIGIN_CELL)) * 4) as usize;
                let Some(first) = cell.as_mut().and_then(|c| c.1.get_mut(i..i + 4)) else { continue };
                if first[0].is_nan() {
                    // First touch: the working pixel is still the one from before the stroke.
                    first.copy_from_slice(&[px[0], px[1], px[2], alpha.map_or(1.0, |a| px[a])]);
                }
                let (backdrop, backdrop_alpha) = ([first[0], first[1], first[2]], first[3]);
                let mut buf = [0.0f32; 16];
                let smudged = &mut buf[..n];
                smudged.copy_from_slice(px);
                lay_down(smudged, carried, alpha, if painter.is_some() { 0.35 + 0.6 * self.strength } else { self.strength });
                // A transparent pixel has no colour to blend with: there the smudged colour stays.
                let out = labsgraphics_color::blend::blend_rgb(mode, backdrop, [smudged[0], smudged[1], smudged[2]]);
                for c in 0..3 {
                    smudged[c] += (out[c] - smudged[c]) * backdrop_alpha;
                }
                match alpha {
                    Some(a) => mix_premultiplied(px, smudged, a, cov),
                    None => {
                        for c in 0..n {
                            px[c] += (smudged[c] - px[c]) * cov;
                        }
                    }
                }
            }
        }
        // Pick up: the carried colour keeps `strength` of itself. Row by row over the part of the
        // square inside the working copy.
        let keep = self.strength;
        let (qx0, qx1) = (wr.x0.saturating_sub(cx - r).clamp(0, side as i32) as usize, wr.x1.saturating_sub(cx - r).clamp(0, side as i32) as usize);
        if qx0 < qx1 {
            for qy in 0..side {
                let y = cy + qy as i32 - r;
                if y < wr.y0 || y >= wr.y1 {
                    continue;
                }
                let src = &work.data[work.index(cx - r + qx0 as i32, y) * n..][..(qx1 - qx0) * n];
                let dst = &mut carry[(qy * side + qx0) * n..(qy * side + qx1) * n];
                for (qx, (px, cv)) in (qx0..).zip(src.chunks_exact(n).zip(dst.chunks_exact_mut(n))) {
                    // Some bristle lanes hold their colour longer, dragging it out in streaks.
                    let keep = match lane_dir {
                        Some((dx, dy)) => {
                            let u = (qx as i32 - r) as f32 * -dy + (qy as i32 - r) as f32 * dx;
                            keep + (1.0 - keep) * bristles * 0.7 * soft_noise(u / lane_w + 43.0)
                        }
                        None => keep,
                    };
                    let pa = alpha.map_or(1.0, |a| px[a]);
                    for c in 0..n {
                        let v = if alpha.is_some_and(|a| a != c) { px[c] * pa } else { px[c] };
                        cv[c] = cv[c] * keep + v * (1.0 - keep);
                    }
                }
            }
        }
    }
}

/// Premultiply a straight pixel in place (no-op without alpha).
fn premultiply(px: &mut [f32], alpha: Option<usize>) {
    let Some(pa) = alpha.and_then(|a| px.get(a).copied()) else { return };
    for (c, v) in px.iter_mut().enumerate() {
        if Some(c) != alpha {
            *v *= pa;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BrushSettings, StrokePoint};
    use labsgraphics_geom::Point;

    fn stroke(points: &[(f64, f64)], size: f32, hardness: f32) -> Stroke {
        Stroke {
            brush: BrushSettings { size, hardness, spacing: 0.25, pressure_size: false, ..Default::default() },
            points: points.iter().map(|&(x, y)| StrokePoint::new(x, y, 1.0)).collect(),
        }
    }

    #[test]
    fn coverage_matches_apply_stroke_bounds() {
        let st = stroke(&[(10.0, 10.0), (40.0, 12.0)], 8.0, 1.0);
        let (r, cov) = stroke_coverage(&st);
        assert!(r.contains(10, 10) && r.contains(40, 12));
        let w = r.width() as usize;
        assert!((cov[(10 - r.y0) as usize * w + (25 - r.x0) as usize] - 1.0).abs() < 1e-6);
        assert!(cov.iter().all(|c| (0.0..=1.0).contains(c)));
    }

    #[test]
    fn coverage_composite_copies_exactly_at_full_hardness() {
        for fmt in [PixelFormat::RGBA8, PixelFormat::RGBA16, PixelFormat::RGBA32F, PixelFormat::CMYKA8, PixelFormat::GRAYA8] {
            let mut s = Surface::new(fmt);
            s.fill_rect(
                Rect::new(0, 0, 64, 64),
                &vec![0.2; fmt.channels()].iter().enumerate().map(|(i, v)| if i + 1 == fmt.channels() { 1.0 } else { *v }).collect::<Vec<_>>(),
            );
            let st = stroke(&[(20.0, 20.0)], 10.0, 1.0);
            let (r, cov) = stroke_coverage(&st);
            let mut paint = Region::new(r, fmt.channels());
            let n = fmt.channels();
            paint.data.iter_mut().enumerate().for_each(|(i, v)| *v = if fmt.alpha && i % n == n - 1 { 1.0 } else { 0.8 });
            apply_coverage(&mut s, r, &cov, 1.0, None, false, &paint, BlendMode::Normal);
            let p = s.pixel(20, 20);
            assert!(p[..n - 1].iter().all(|v| (v - 0.8).abs() < 1e-2) && p[n - 1] == 1.0, "{fmt:?} {p:?}");
            assert!((s.pixel(40, 40)[0] - 0.2).abs() < 1e-2);
        }
    }

    #[test]
    fn coverage_composite_under_lock_blends_source_atop() {
        // Locked half-transparent white, black at coverage 0.5: colour halfway, alpha kept (#5783).
        for fmt in [PixelFormat::RGBA8, PixelFormat::RGBA16, PixelFormat::RGBA32F] {
            for mode in [BlendMode::Normal, BlendMode::Multiply] {
                let mut s = Surface::new(fmt);
                s.fill_rect(Rect::new(0, 0, 4, 4), &[1.0, 1.0, 1.0, 0.5]);
                let r = Rect::new(0, 0, 4, 4);
                let mut paint = Region::new(r, 4);
                paint.data.chunks_mut(4).for_each(|p| p.copy_from_slice(&[0.0, 0.0, 0.0, 1.0]));
                apply_coverage(&mut s, r, &[1.0; 16], 0.5, None, true, &paint, mode);
                let p = s.rgba(1, 1);
                assert!((p[0] - 0.5).abs() < 0.01 && (p[3] - 0.5).abs() < 0.01, "{fmt:?} {mode:?} {p:?}");
            }
        }
    }

    /// Missing source pixels must preserve native ink values even for non-Normal blend modes.
    #[test]
    fn transparent_retouch_source_preserves_native_channels_in_every_blend_mode() {
        use labsgraphics_color::{ColorMode, SampleType};
        for sample in [SampleType::U8, SampleType::U16, SampleType::F32] {
            for mode in [ColorMode::Rgb, ColorMode::Grayscale, ColorMode::Cmyk, ColorMode::Lab] {
                let fmt = PixelFormat::new(mode, sample, true);
                for blend in std::iter::once(BlendMode::PassThrough).chain(BlendMode::layer_modes()) {
                    let mut target = Surface::with_default(fmt, &vec![0.3; fmt.channels()]);
                    let rect = Rect::new(0, 0, 2, 2);
                    let before = target.read_region(rect);
                    let paint = Region::new(rect, fmt.channels());
                    apply_coverage(&mut target, rect, &[1.0; 4], 1.0, None, false, &paint, blend);
                    assert_eq!(target.read_region(rect), before, "{fmt:?}, {blend:?}");
                }
            }
        }
    }

    #[test]
    fn a_dab_stroke_between_distant_points_is_refused_before_reading() {
        assert!(fits_dab_stroke_budget(Rect::new(0, 0, 4096, 4096), 4));
        assert!(!fits_dab_stroke_budget(Rect::new(0, 0, 300_000, 300_000), 1));
        assert!(!fits_dab_stroke_budget(Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX), usize::MAX));
        // Two small dabs 40000 px apart on both axes: a 1.6 Gpx working rectangle.
        let mut s = Surface::new(PixelFormat::GRAY8);
        let st = stroke(&[(0.0, 0.0), (40_000.0, 40_000.0)], 6.0, 1.0);
        let mut called = false;
        assert_eq!(apply_dab_stroke(&mut s, &st, None, false, 2, |_, _| called = true), Err(StrokeTooLarge));
        assert!(!called);
    }

    #[test]
    fn dab_stroke_runs_sequentially_and_respects_selection() {
        let mut s = Surface::new(PixelFormat::GRAY8);
        let mut sel = Surface::new(PixelFormat::GRAY8);
        sel.fill_rect(Rect::new(0, 0, 30, 100), &[1.0]);
        let st = stroke(&[(10.0, 10.0), (50.0, 10.0)], 6.0, 1.0);
        let mut seen = Vec::new();
        apply_dab_stroke(&mut s, &st, Some(&sel), false, 2, |work, fp| {
            seen.push(fp.index);
            for y in fp.rect.y0..fp.rect.y1 {
                for x in fp.rect.x0..fp.rect.x1 {
                    if fp.at(x, y) > 0.5 {
                        work.px_mut(x, y)[0] += 0.1;
                    }
                }
            }
        })
        .unwrap();
        assert!(seen.windows(2).all(|w| w[1] == w[0] + 1));
        assert!(s.pixel(20, 10)[0] > 0.1, "dabs accumulate");
        assert_eq!(s.pixel(40, 10)[0], 0.0, "outside the selection untouched");
    }

    /// A horizontal painting stroke over `base`.
    fn painted(base: impl Fn(i32, i32) -> [f32; 4], detail: f32) -> Surface {
        let fmt = PixelFormat::RGBA32F;
        let mut s = Surface::new(fmt);
        for y in 0..64 {
            for x in 0..96 {
                s.fill_rect(Rect::new(x, y, x + 1, y + 1), &base(x, y));
            }
        }
        let st = stroke(&[(20.0, 32.0), (76.0, 32.0)], 32.0, 0.6);
        let mut sm = Smudge::new(0.6, None, 32.0).with_alpha(alpha_index(&fmt)).with_skin_blend(0.8, detail, 0.0);
        apply_dab_stroke(&mut s, &st, None, false, Smudge::sampling_radius(32.0), |w, fp| sm.dab(w, fp)).unwrap();
        s
    }

    #[test]
    fn painting_brush_gathers_grain_into_even_paint() {
        let grain = |x: i32, y: i32| {
            let g = (lane_noise(x * 131 + y * 7919) - 0.5) * 0.12;
            [0.35 + g, 0.22 + g, 0.16 + g, 1.0]
        };
        let s = painted(grain, 0.7);
        let spread = |v: &[f32]| v.iter().fold((1.0f32, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
        let before: Vec<f32> = (30..60).map(|x| grain(x, 32)[0]).collect();
        let after: Vec<f32> = (30..60).map(|x| s.rgba(x, 32)[0]).collect();
        let (a, b) = (spread(&before), spread(&after));
        assert!(b.1 - b.0 < (a.1 - a.0) * 0.5, "{a:?} {b:?}");
        assert!(after.iter().all(|v| (v - 0.35).abs() < 0.04), "colour kept: {after:?}");
    }

    #[test]
    fn painting_brush_keeps_a_hard_edge_and_alpha() {
        let edge = |_, y: i32| if y < 32 { [0.6, 0.35, 0.25, 0.5] } else { [0.05, 0.04, 0.04, 0.5] };
        // The stroke runs along the boundary, so neither side may bleed into the other.
        let s = painted(edge, 1.0);
        let (above, below) = (s.rgba(48, 29), s.rgba(48, 35));
        assert!(above[0] > 0.52 && below[0] < 0.13, "{above:?} {below:?}");
        assert!((above[3] - 0.5).abs() < 1e-3 && (below[3] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn painting_brush_keeps_a_thin_chain() {
        let chain = |_, y: i32| if (31..34).contains(&y) { [0.85, 0.65, 0.3, 1.0] } else { [0.4, 0.22, 0.15, 1.0] };
        let s = painted(chain, 0.7);
        assert!(s.rgba(48, 32)[0] > 0.7, "{:?}", s.rgba(48, 32));
    }

    #[test]
    fn smudge_drags_colour_along_the_stroke() {
        for fmt in [PixelFormat::RGBA8, PixelFormat::RGBA16, PixelFormat::RGBA32F] {
            let mut s = Surface::new(fmt);
            s.fill_rect(Rect::new(0, 0, 100, 40), &[1.0, 1.0, 1.0, 1.0]);
            s.fill_rect(Rect::new(0, 0, 30, 40), &[1.0, 0.0, 0.0, 1.0]);
            let st = stroke(&[(20.0, 20.0), (70.0, 20.0)], 12.0, 1.0);
            let mut sm = Smudge::new(0.8, None, 12.0);
            apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| sm.dab(w, fp)).unwrap();
            // Red dragged to the right of the edge, fading with distance.
            let g = |x| s.pixel(x, 20)[1];
            assert!(g(35) < 0.5, "{fmt:?} {}", g(35));
            assert!(g(35) < g(60), "{fmt:?}");
            assert_eq!(s.pixel(35, 35)[1], 1.0, "off-stroke untouched");
            // Finger painting starts with the given colour.
            let mut s2 = Surface::new(fmt);
            s2.fill_rect(Rect::new(0, 0, 100, 40), &[1.0, 1.0, 1.0, 1.0]);
            let mut fg = Smudge::new(0.8, Some(vec![0.0, 0.0, 1.0, 1.0]), 12.0);
            apply_dab_stroke(&mut s2, &st, None, false, 0, |w, fp| fg.dab(w, fp)).unwrap();
            assert!(s2.pixel(22, 20)[0] < 0.5);
        }
    }

    #[test]
    fn smudge_into_transparency_leaves_no_dark_fringe() {
        // #207: straight mixing dragged the black of transparent pixels into the colour.
        for fmt in [PixelFormat::RGBA8, PixelFormat::RGBA16, PixelFormat::RGBA32F] {
            let mut s = Surface::new(fmt);
            s.fill_rect(Rect::new(0, 0, 30, 40), &[1.0, 0.8, 0.0, 1.0]);
            let st = stroke(&[(20.0, 20.0), (70.0, 20.0)], 12.0, 0.5);
            let mut sm = Smudge::new(0.8, None, 12.0).with_alpha(Some(3));
            apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| sm.dab(w, fp)).unwrap();
            let mut smudged = 0;
            for x in 30..80 {
                for y in 14..27 {
                    let p = s.rgba(x, y);
                    if p[3] > 0.02 {
                        smudged += 1;
                        assert!(p[0] > 0.97 && (p[1] - 0.8).abs() < 0.03, "{fmt:?} ({x},{y}): {p:?} darkened");
                    }
                }
            }
            assert!(smudged > 50, "{fmt:?}: colour was dragged into the transparent area");
            // And at partial opacity the mix back is premultiplied too.
            let mut s = Surface::new(fmt);
            s.fill_rect(Rect::new(0, 0, 30, 40), &[1.0, 0.8, 0.0, 1.0]);
            let mut st = st.clone();
            st.brush.opacity = 0.5;
            let mut sm = Smudge::new(0.8, None, 12.0).with_alpha(Some(3));
            apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| sm.dab(w, fp)).unwrap();
            let p = s.rgba(34, 20);
            assert!(p[3] > 0.02 && p[0] > 0.97, "{fmt:?}: {p:?}");
        }
    }

    /// Bristles split the drag into lanes across the stroke, so the carried colour reaches some rows
    /// and barely touches others; without them the same stroke is even across the tip.
    #[test]
    fn cached_canvas_tooth_samples_match_the_original_formula() {
        for y in [-97, -1, 0, 1, 83, 2047] {
            for x in [-211, -1, 0, 1, 109, 4095] {
                let cached = canvas_tooth_with_noise(soft_noise(x as f32 / 2.6), soft_noise(y as f32 / 2.6 + 71.3), x, y);
                assert_eq!(cached, canvas_tooth(x, y), "({x}, {y})");
            }
        }
    }

    #[test]
    fn bristles_make_the_drag_streaky_across_the_stroke() {
        if !crate::SIGNATURE_PAINT {
            return;
        }
        let spread = |bristles: f32| {
            let mut s = Surface::new(PixelFormat::RGBA8);
            s.fill_rect(Rect::new(0, 0, 80, 40), &[1.0, 1.0, 1.0, 1.0]);
            s.fill_rect(Rect::new(0, 0, 30, 40), &[1.0, 0.0, 0.0, 1.0]);
            let st = stroke(&[(20.0, 20.0), (60.0, 20.0)], 16.0, 1.0);
            let mut sm = Smudge::new(0.9, None, 16.0).with_alpha(Some(3)).with_bristles(bristles);
            apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| sm.dab(w, fp)).unwrap();
            let g: Vec<f32> = (16..25).map(|y| s.rgba(50, y)[1]).collect();
            g.iter().cloned().fold(f32::MIN, f32::max) - g.iter().cloned().fold(f32::MAX, f32::min)
        };
        assert!(spread(1.0) > spread(0.0) + 0.05, "streaky {} vs even {}", spread(1.0), spread(0.0));
    }

    fn impasto_params(mode: crate::impasto::ImpastoMode, seed: u32) -> crate::impasto::ImpastoParams {
        let p = mode.preset();
        crate::impasto::ImpastoParams { mode, load: p.load / 100.0, texture: p.texture / 100.0, variation: p.variation / 100.0, angle: None, seed }
    }

    fn impasto_run(enabled: bool, mode: crate::impasto::ImpastoMode, seed: u32) -> Surface {
        let mut s = Surface::new(PixelFormat::RGBA8);
        s.fill_rect(Rect::new(0, 0, 90, 50), &[1.0, 1.0, 1.0, 1.0]);
        s.fill_rect(Rect::new(0, 0, 45, 50), &[0.1, 0.2, 0.9, 1.0]);
        let st = stroke(&[(15.0, 25.0), (75.0, 25.0)], 20.0, 0.8);
        let mut sm = Smudge::new(0.8, None, 20.0).with_alpha(Some(3)).with_impasto_if(enabled, impasto_params(mode, seed), [0.95, 0.85, 0.05]);
        apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| sm.dab(w, fp)).unwrap();
        s
    }

    fn pixels(s: &Surface) -> Vec<[f32; 4]> {
        (0..50).flat_map(|y| (0..90).map(move |x| (x, y))).map(|(x, y)| s.rgba(x, y)).collect()
    }

    /// The same stroke and seed paint the same pixels; a different seed does not.
    #[test]
    fn impasto_stroke_is_deterministic_for_a_seed() {
        use crate::impasto::ImpastoMode::*;
        for m in [Knife, Bristle, DryBristle, SoftBlend] {
            assert_eq!(pixels(&impasto_run(true, m, 3)), pixels(&impasto_run(true, m, 3)), "{m:?}");
        }
        assert_ne!(pixels(&impasto_run(true, Bristle, 3)), pixels(&impasto_run(true, Bristle, 4)));
    }

    /// It paints something (not the plain smudge), and only inside the stroke's area.
    #[test]
    fn impasto_paints_foreground_and_stays_in_the_stroke() {
        use crate::impasto::ImpastoMode::*;
        let plain = pixels(&impasto_run(false, Bristle, 3));
        let imp = pixels(&impasto_run(true, Bristle, 3));
        assert_ne!(plain, imp);
        let s = impasto_run(true, Knife, 3);
        // Far from the stroke (top-left corner row 2) is untouched blue; the stroke row is changed.
        let far = s.rgba(2, 2);
        assert!([0.1, 0.2, 0.9, 1.0].iter().zip(far).all(|(a, b)| (a - b).abs() < 0.01), "untouched blue (8-bit): {far:?}");
        assert_ne!(s.rgba(40, 25), [0.1, 0.2, 0.9, 1.0]);
    }

    /// Without the owner edition's flag the Impasto mode is not installed: a plain smudge runs.
    #[test]
    fn impasto_does_nothing_when_signature_paint_is_off() {
        let sm = Smudge::new(0.8, None, 20.0).with_impasto_if(false, impasto_params(crate::impasto::ImpastoMode::Knife, 1), [1.0, 0.0, 0.0]);
        assert!(!sm.is_impasto());
        use crate::impasto::ImpastoMode::Knife;
        assert_eq!(pixels(&impasto_run(false, Knife, 1)), {
            let mut s = Surface::new(PixelFormat::RGBA8);
            s.fill_rect(Rect::new(0, 0, 90, 50), &[1.0, 1.0, 1.0, 1.0]);
            s.fill_rect(Rect::new(0, 0, 45, 50), &[0.1, 0.2, 0.9, 1.0]);
            let st = stroke(&[(15.0, 25.0), (75.0, 25.0)], 20.0, 0.8);
            let mut plain = Smudge::new(0.8, None, 20.0).with_alpha(Some(3));
            apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| plain.dab(w, fp)).unwrap();
            pixels(&s)
        });
    }

    /// Stage 2: with a thickness store the stroke records thickness and leaves the colour unshaded.
    #[test]
    fn impasto_records_thickness_and_keeps_the_colour_independent() {
        use crate::impasto::{HeightStroke, ImpastoMode::*};
        use std::sync::{Arc, Mutex};
        let run = |thickness: f32| {
            let store = Arc::new(Mutex::new(HeightStroke::new(thickness)));
            let mut s = Surface::new(PixelFormat::RGBA8);
            s.fill_rect(Rect::new(0, 0, 90, 50), &[1.0, 1.0, 1.0, 1.0]);
            let st = stroke(&[(15.0, 25.0), (75.0, 25.0)], 20.0, 0.8);
            let mut sm = Smudge::new(0.8, None, 20.0).with_alpha(Some(3)).with_impasto_if(true, impasto_params(Bristle, 3), [0.95, 0.85, 0.05]).with_paint_height(store.clone());
            apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| sm.dab(w, fp)).unwrap();
            drop(sm);
            let hs = Arc::try_unwrap(store).ok().unwrap().into_inner().unwrap();
            (pixels(&s), hs.commit(1.0, None))
        };
        let (thin_px, thin_h) = run(0.1);
        let (thick_px, thick_h) = run(1.0);
        assert_eq!(thin_px, thick_px, "thickness does not change the colour");
        let total = |h: &Surface| (0..50).flat_map(|y| (10..80).map(move |x| (x, y))).map(|(x, y)| h.rgba(x, y)[0]).sum::<f32>();
        assert!(total(&thick_h) > total(&thin_h) * 3.0, "thick {} thin {}", total(&thick_h), total(&thin_h));
        assert_eq!(thick_h.rgba(2, 2)[0], 0.0, "no thickness away from the stroke");
    }

    /// Bristle and knife strokes leave different surface relief, from the same colour and path.
    #[test]
    fn bristle_and_knife_leave_different_thickness_textures() {
        use crate::impasto::{HeightStroke, ImpastoMode::*};
        use std::sync::{Arc, Mutex};
        let col_profile = |mode| {
            let store = Arc::new(Mutex::new(HeightStroke::new(0.8)));
            let mut s = Surface::new(PixelFormat::RGBA8);
            s.fill_rect(Rect::new(0, 0, 90, 50), &[1.0, 1.0, 1.0, 1.0]);
            let st = stroke(&[(15.0, 25.0), (75.0, 25.0)], 20.0, 0.8);
            let mut sm = Smudge::new(0.8, None, 20.0).with_alpha(Some(3)).with_impasto_if(true, impasto_params(mode, 3), [0.95, 0.85, 0.05]).with_paint_height(store.clone());
            apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| sm.dab(w, fp)).unwrap();
            drop(sm);
            let h = Arc::try_unwrap(store).ok().unwrap().into_inner().unwrap().commit(1.0, None);
            (18..33).map(|y| h.rgba(45, y)[0]).collect::<Vec<f32>>()
        };
        let spread = |v: &[f32]| v.iter().cloned().fold(0.0f32, f32::max) - v.iter().cloned().fold(1.0f32, f32::min);
        let (bristle, knife) = (col_profile(Bristle), col_profile(Knife));
        assert_ne!(bristle, knife);
        assert!(spread(&bristle) > 0.0 && spread(&knife) > 0.0, "both raise paint");
    }

    /// A light knife pass shaves thick paint without wiping it off, and bare canvas is as before.
    #[test]
    fn a_knife_pass_keeps_part_of_the_paint_under_it() {
        use crate::impasto::{HeightStroke, ImpastoMode::Knife};
        use std::sync::{Arc, Mutex};
        let run = |base: Option<Surface>| {
            let mut hs = HeightStroke::new(0.2);
            hs.set_base(base);
            let store = Arc::new(Mutex::new(hs));
            let mut s = Surface::new(PixelFormat::RGBA8);
            s.fill_rect(Rect::new(0, 0, 90, 50), &[1.0, 1.0, 1.0, 1.0]);
            let st = stroke(&[(15.0, 25.0), (75.0, 25.0)], 20.0, 0.8);
            let mut sm = Smudge::new(0.8, None, 20.0).with_alpha(Some(3)).with_impasto_if(true, impasto_params(Knife, 3), [0.95, 0.85, 0.05]).with_paint_height(store.clone());
            apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| sm.dab(w, fp)).unwrap();
            drop(sm);
            Arc::try_unwrap(store).ok().unwrap().into_inner().unwrap().commit(1.0, None)
        };
        let mut thick = Surface::new(crate::impasto::height_format());
        thick.fill_rect(Rect::new(0, 0, 90, 50), &[0.8]);
        let (over, bare) = (run(Some(thick)).rgba(45, 25)[0], run(None).rgba(45, 25)[0]);
        assert!(over < 0.75, "the blade shaves the paint: {over}");
        assert!(over > bare + 0.2, "the paint under it survives: {over}, bare {bare}");
    }

    /// One long knife stroke over white, and its thickness.
    fn knife_long(thickness: f32) -> (Surface, Surface) {
        use crate::impasto::{HeightStroke, ImpastoMode::Knife};
        use std::sync::{Arc, Mutex};
        let store = Arc::new(Mutex::new(HeightStroke::new(thickness)));
        let mut s = Surface::new(PixelFormat::RGBA8);
        s.fill_rect(Rect::new(0, 0, 400, 50), &[1.0, 1.0, 1.0, 1.0]);
        let st = stroke(&[(15.0, 25.0), (385.0, 25.0)], 20.0, 0.8);
        let mut sm = Smudge::new(0.8, None, 20.0).with_alpha(Some(3)).with_impasto_if(true, impasto_params(Knife, 3), [0.8, 0.1, 0.1]).with_paint_height(store.clone());
        apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| sm.dab(w, fp)).unwrap();
        drop(sm);
        (s, Arc::try_unwrap(store).ok().unwrap().into_inner().unwrap().commit(1.0, None))
    }

    #[test]
    fn a_thick_knife_stroke_keeps_its_colour_to_the_end() {
        let c = knife_long(0.9).0.rgba(360, 25);
        assert!(c[0] - c[1] > 0.35, "still red, not washed into the white: {c:?}");
    }

    #[test]
    fn thick_paint_holds_deeper_knife_ridges_than_soft() {
        let relief = |t: f32| {
            let h = knife_long(t).1;
            // The step between neighbours across the blade, in the middle of the stroke.
            (100..300).flat_map(|x| (19..31).map(move |y| (x, y))).map(|(x, y)| (h.rgba(x, y + 1)[0] - h.rgba(x, y)[0]).abs()).sum::<f32>()
        };
        let (soft, thick) = (relief(0.15), relief(0.9));
        assert!(soft > 0.0 && thick > soft * 3.0, "soft {soft} thick {thick}");
    }

    /// With no Color Load the knife lays none of its own colour; it drags one paint into the next.
    #[test]
    fn a_knife_with_no_color_load_blends_what_it_crosses() {
        use crate::impasto::{HeightStroke, ImpastoMode::Knife};
        use std::sync::{Arc, Mutex};
        let store = Arc::new(Mutex::new(HeightStroke::new(0.6)));
        let mut s = Surface::new(PixelFormat::RGBA8);
        s.fill_rect(Rect::new(0, 0, 90, 50), &[0.0, 0.0, 1.0, 1.0]);
        s.fill_rect(Rect::new(90, 0, 200, 50), &[1.0, 1.0, 0.0, 1.0]);
        let st = stroke(&[(20.0, 25.0), (180.0, 25.0)], 20.0, 0.8);
        let mut params = impasto_params(Knife, 3);
        params.load = 0.0;
        let mut sm = Smudge::new(0.8, None, 20.0).with_alpha(Some(3)).with_impasto_if(true, params, [1.0, 0.0, 0.0]).with_paint_height(store);
        apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| sm.dab(w, fp)).unwrap();
        let c = s.rgba(96, 25);
        assert!(c[2] > 0.15, "blue is dragged into the yellow: {c:?}");
        assert!(s.rgba(40, 25)[0] < 0.1, "none of the knife's own red: {:?}", s.rgba(40, 25));
    }

    /// Stage 1 behaviour is unchanged when no thickness store is attached.
    #[test]
    fn impasto_without_a_store_still_bakes_the_relief_as_in_stage_1() {
        use crate::impasto::ImpastoMode::Bristle;
        assert!(impasto_run(true, Bristle, 3).rgba(40, 25) != [0.1, 0.2, 0.9, 1.0]);
    }

    /// A region without channels is left alone: the carry buffers would be chunked by zero.
    #[test]
    fn smudge_leaves_a_zero_channel_region_alone() {
        let mut s = Surface::new(PixelFormat::RGBA8);
        s.fill_rect(Rect::new(0, 0, 60, 40), &[1.0, 1.0, 1.0, 1.0]);
        let st = stroke(&[(20.0, 20.0), (40.0, 20.0)], 12.0, 1.0);
        let mut sm = Smudge::new(0.8, None, 12.0);
        let mut calls = 0;
        apply_dab_stroke(&mut s, &st, None, false, 0, |w, fp| {
            let mut empty = Region::new(w.rect, 0);
            sm.dab(&mut empty, fp);
            assert!(empty.data.is_empty() && sm.carry.is_none(), "no carry is built for zero channels");
            calls += 1;
        })
        .unwrap();
        assert!(calls > 0);
    }

    /// The pre-optimisation `Smudge::dab` (one `Vec` per carry pixel, per-pixel pick-up), kept as an oracle.
    fn reference_dab(sm: &mut Smudge, work: &mut Region, fp: &Footprint) {
        let (r, n) = (sm.radius, work.ch);
        let side = (2 * r + 1) as usize;
        let (cx, cy) = (fp.dab.center.x.floor() as i32, fp.dab.center.y.floor() as i32);
        let wr = work.rect;
        let alpha = sm.alpha.filter(|a| *a < n);
        let clamp_px = |work: &Region, x: i32, y: i32| -> Vec<f32> {
            let mut v = work.px(x.clamp(wr.x0, wr.x1 - 1), y.clamp(wr.y0, wr.y1 - 1)).to_vec();
            premultiply(&mut v, alpha);
            v
        };
        let carry = sm.carry.get_or_insert_with(|| {
            let mut c = vec![0.0f32; side * side * n];
            for qy in 0..side {
                for qx in 0..side {
                    let v = match &sm.finger {
                        Some(f) => {
                            let mut f = f.clone();
                            f.resize(n, 1.0);
                            premultiply(&mut f, alpha);
                            f
                        }
                        None => clamp_px(work, cx + qx as i32 - r, cy + qy as i32 - r),
                    };
                    c[(qy * side + qx) * n..(qy * side + qx + 1) * n].copy_from_slice(&v[..n]);
                }
            }
            c
        });
        for y in fp.rect.y0.max(wr.y0)..fp.rect.y1.min(wr.y1) {
            for x in fp.rect.x0.max(wr.x0)..fp.rect.x1.min(wr.x1) {
                let k = fp.at(x, y) * sm.strength;
                let (qx, qy) = (x - cx + r, y - cy + r);
                if k <= 0.0 || qx < 0 || qy < 0 || qx >= side as i32 || qy >= side as i32 {
                    continue;
                }
                let q = (qy as usize * side + qx as usize) * n;
                let px = work.px_mut(x, y);
                match alpha {
                    Some(a) => {
                        let ca = carry[q + a];
                        let mut buf = [0.0f32; 16];
                        let m = n.min(buf.len());
                        buf[..m].copy_from_slice(&carry[q..q + m]);
                        let src = &mut buf[..m];
                        if ca > 1e-6 {
                            for (c, v) in src.iter_mut().enumerate() {
                                if c != a {
                                    *v /= ca;
                                }
                            }
                        }
                        mix_premultiplied(px, src, a, k);
                    }
                    None => {
                        for c in 0..n {
                            px[c] += (carry[q + c] - px[c]) * k;
                        }
                    }
                }
            }
        }
        let keep = sm.strength;
        for qy in 0..side {
            for qx in 0..side {
                let (x, y) = (cx + qx as i32 - r, cy + qy as i32 - r);
                if !wr.contains(x, y) {
                    continue;
                }
                let q = (qy * side + qx) * n;
                let px = work.px(x, y);
                let pa = alpha.map_or(1.0, |a| px[a]);
                for c in 0..n {
                    let v = if alpha.is_some_and(|a| a != c) { px[c] * pa } else { px[c] };
                    carry[q + c] = carry[q + c] * keep + v * (1.0 - keep);
                }
            }
        }
    }

    /// A busy test image: gradients plus a hole, so alpha and colour both vary.
    fn busy(fmt: PixelFormat) -> Surface {
        let mut s = Surface::new(fmt);
        let n = fmt.channels();
        for y in 0..60 {
            for x in 0..90 {
                let mut v = vec![(x as f32 / 90.0).min(1.0); n];
                v[0] = (y as f32 / 60.0).min(1.0);
                if n > 1 {
                    v[1] = ((x * 7 + y * 3) % 17) as f32 / 17.0;
                }
                if fmt.alpha {
                    v[n - 1] = if (30..45).contains(&x) && (20..40).contains(&y) { 0.0 } else { 0.25 + 0.75 * (((x + y) % 5) as f32 / 4.0) };
                }
                s.fill_rect(Rect::new(x, y, x + 1, y + 1), &v);
            }
        }
        s
    }

    #[test]
    fn smudge_matches_the_per_pixel_reference_bit_for_bit() {
        // Strokes that start and end at the page edge exercise the clamped start-up and the clipped pick-up.
        let paths: [&[(f64, f64)]; 3] = [&[(2.0, 3.0), (45.0, 30.0), (88.0, 58.0)], &[(0.0, 0.0), (89.0, 0.0)], &[(40.0, 30.0), (50.0, 31.0)]];
        for fmt in [PixelFormat::RGBA8, PixelFormat::RGBA32F, PixelFormat::GRAYA8, PixelFormat::GRAY8, PixelFormat::CMYKA8] {
            let alpha = alpha_index(&fmt);
            let n = fmt.channels();
            for finger in [None, Some(vec![0.3; n])] {
                for path in paths {
                    let st = stroke(path, 14.0, 0.6);
                    let mut a = busy(fmt);
                    let mut b = a.clone();
                    let mut sm_a = Smudge::new(0.7, finger.clone(), 14.0).with_alpha(alpha);
                    let mut sm_b = sm_a.clone();
                    apply_dab_stroke(&mut a, &st, None, false, 0, |w, fp| sm_a.dab(w, fp)).unwrap();
                    apply_dab_stroke(&mut b, &st, None, false, 0, |w, fp| reference_dab(&mut sm_b, w, fp)).unwrap();
                    let rect = Rect::new(-20, -20, 120, 90);
                    assert_eq!(a.read_region(rect), b.read_region(rect), "{fmt:?} finger {} {path:?}", finger.is_some());
                    assert_eq!(sm_a.carry, sm_b.carry, "{fmt:?} carry");
                }
            }
        }
    }

    /// A selection that varies per pixel and has a gap, so a wrong row or column shows.
    fn patterned_selection() -> Surface {
        let mut sel = Surface::new(PixelFormat::GRAY8);
        for y in 0..60 {
            for x in 0..90 {
                if (x + 2 * y) % 11 != 0 {
                    sel.fill_rect(Rect::new(x, y, x + 1, y + 1), &[((x * 5 + y * 13) % 256) as f32 / 255.0]);
                }
            }
        }
        sel
    }

    #[test]
    fn selection_rows_match_per_pixel_sampling() {
        let sel = patterned_selection();
        for fmt in [PixelFormat::RGBA8, PixelFormat::RGBA32F, PixelFormat::GRAY8] {
            // Mix back: the selection weights each pixel of the stroke.
            let st = stroke(&[(10.0, 10.0), (70.0, 40.0)], 16.0, 1.0);
            let mut got = busy(fmt);
            let mut want = got.clone();
            let effect = |w: &mut Region, fp: &Footprint| {
                for y in fp.rect.y0.max(w.rect.y0)..fp.rect.y1.min(w.rect.y1) {
                    for x in fp.rect.x0.max(w.rect.x0)..fp.rect.x1.min(w.rect.x1) {
                        w.px_mut(x, y).iter_mut().for_each(|v| *v = (*v * 0.5 + 0.1).min(1.0));
                    }
                }
            };
            let bounds = apply_dab_stroke(&mut got, &st, Some(&sel), false, 0, effect).unwrap();
            let orig = Region::read(&want, bounds);
            let mut work = orig.clone();
            let ctx = crate::BrushContext::new(&st.brush);
            for (i, d) in dabs(&st).iter().enumerate() {
                effect(&mut work, &ctx.footprint(d, i));
            }
            let a = alpha_index(&fmt);
            let mut out = orig.clone();
            for y in bounds.y0..bounds.y1 {
                for x in bounds.x0..bounds.x1 {
                    let k = st.brush.opacity.clamp(0.0, 1.0) * sel.sample_channel(x, y, 0);
                    if k <= 0.0 {
                        continue;
                    }
                    let wv = work.px(x, y).to_vec();
                    let i = out.index(x, y) * out.ch;
                    let o = &mut out.data[i..i + wv.len()];
                    if *o == wv[..] {
                        continue;
                    }
                    match a {
                        Some(a) => mix_premultiplied(o, &wv, a, k),
                        None => (0..wv.len()).for_each(|c| o[c] += (wv[c] - o[c]) * k),
                    }
                }
            }
            out.write(&mut want);
            let rect = Rect::new(-20, -20, 120, 90);
            assert_eq!(got.read_region(rect), want.read_region(rect), "mix_back {fmt:?}");

            // Coverage composite with the same selection.
            let r = Rect::new(-5, 3, 60, 50);
            let w = r.width() as usize;
            let cov: Vec<f32> = (0..w * r.height() as usize).map(|i| ((i * 7) % 10) as f32 / 9.0).collect();
            let mut paint = Region::new(r, fmt.channels());
            paint.data.iter_mut().enumerate().for_each(|(i, v)| *v = ((i * 3) % 7) as f32 / 6.0);
            let mut got = busy(fmt);
            let mut want = got.clone();
            apply_coverage(&mut got, r, &cov, 0.8, Some(&sel), false, &paint, BlendMode::Normal);
            let mut region = want.read_region(r);
            let n = fmt.channels();
            for (i, c) in cov.iter().enumerate() {
                let (x, y) = (r.x0 + (i % w) as i32, r.y0 + (i / w) as i32);
                let k = (c * 0.8 * sel.sample_channel(x, y, 0)).min(1.0);
                if k > 0.0 {
                    over_native(&fmt, &mut region[i * n..(i + 1) * n], paint.px(x, y), k, false);
                }
            }
            want.write_region(r, &region);
            assert_eq!(got.read_region(rect), want.read_region(rect), "apply_coverage {fmt:?}");
        }
    }

    #[test]
    fn premultiplied_mix_ignores_colour_of_transparent_pixels() {
        let mut d = [0.0, 0.0, 0.0, 0.0];
        mix_premultiplied(&mut d, &[1.0, 0.5, 0.0, 1.0], 3, 0.25);
        assert_eq!(d, [1.0, 0.5, 0.0, 0.25]);
        let mut d = [0.2, 0.2, 0.2, 1.0];
        mix_premultiplied(&mut d, &[0.0, 0.0, 0.0, 0.0], 3, 1.0);
        assert_eq!(d[3], 0.0);
        // Out-of-range alpha index: untouched, no panic.
        let mut d = [0.5, 0.5];
        mix_premultiplied(&mut d, &[1.0, 1.0], 7, 0.5);
        assert_eq!(d, [0.5, 0.5]);
    }

    #[test]
    fn premultiplied_mix_at_full_weight_keeps_the_source_exactly() {
        let mut d = [67_108_864.0, 0.0, 0.0, 1.0];
        mix_premultiplied(&mut d, &[1.0, 0.0, 0.0, 1.0], 3, 1.0);
        assert_eq!(d, [1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn premultiplied_mix_keeps_colour_at_tiny_alpha() {
        // Half of a barely-there 32-bit red over transparent black is still that red, not half of it.
        let mut d = [0.0, 0.0, 0.0, 0.0];
        mix_premultiplied(&mut d, &[1.0e6, 0.0, 0.0, 5.0e-7], 3, 0.5);
        assert_eq!(d, [1.0e6, 0.0, 0.0, 2.5e-7]);
    }

    #[test]
    fn premultiplied_mix_at_full_weight_keeps_a_tiny_source_alpha() {
        let mut d = [0.0, 0.0, 0.0, 1.0];
        mix_premultiplied(&mut d, &[1.0, 0.0, 0.0, 1.0e-8], 3, 1.0);
        assert_eq!(d, [1.0, 0.0, 0.0, 1.0e-8]);
    }

    #[test]
    fn footprint_stays_inside_the_tips_reach() {
        let radius = 10.5f32;
        for hardness in [1.0, 0.5, 0.0] {
            let dab = Dab::round(Point::new(32.0, 32.0), radius, 1.0);
            let fp = footprint(&dab, 0, hardness);
            let mut painted = 0usize;
            let mut farthest = 0.0f64;
            for y in fp.rect.y0..fp.rect.y1 {
                for x in fp.rect.x0..fp.rect.x1 {
                    let dist = ((x as f64 + 0.5 - dab.center.x).powi(2) + (y as f64 + 0.5 - dab.center.y).powi(2)).sqrt();
                    if fp.at(x, y) <= 0.0 {
                        continue;
                    }
                    painted += 1;
                    farthest = farthest.max(dist);
                    let reach = f64::from(crate::tip_reach(radius, hardness));
                    assert!(
                        dist < reach.max(radius as f64) + 0.5,
                        "hardness {hardness}: pixel ({x}, {y}) at {dist} px from \
                         the centre is painted past the Full Size ring of \
                         {radius} px"
                    );
                }
            }
            assert!(painted > 0, "hardness {hardness}: nothing painted");
            if hardness == 1.0 {
                assert!(
                    farthest > radius as f64,
                    "a hard tip painted only {farthest} px out, so the Full \
                     Size ring at {radius} px is never reached"
                );
            }
        }
    }
}
