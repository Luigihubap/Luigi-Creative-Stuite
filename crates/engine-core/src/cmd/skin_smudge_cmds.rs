//! One-Click Smudge: a soft pastel finish for portraits, mostly for skin, on a new layer.
//! All sizes follow the picture's long side, so a 12x16 and a 30x30 look the same.
//! The analysis runs on a small working copy and is applied to the full-size pixels
//! (a "fast guided filter"), so large prints stay quick and edges stay sharp.
use labsgraphics_doc::{Layer, LayerContent};
use labsgraphics_geom::Rect;
use labsgraphics_raster::{Surface, from_rgba_into};
use rayon::prelude::*;
use serde_json::{Value, json};
use crate::commands::CommandSpec;
use crate::{EngineError, Result, Session};

pub const APPLY: &str = "layer.skinSmudge";
/// Layers this command made. A new run reads the picture without them, so clicks do not pile up.
const NAME: &str = "Auto Smudge";
/// Longest side of the working copy.
const WORK: usize = 1400;
const BAND: usize = 256;

type Rgb = [f32; 3];

fn luma(c: Rgb) -> f32 { c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11 }

fn smooth_step(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much a colour looks like skin, from light to very deep tones.
fn skin(c: Rgb) -> f32 {
    let [r, _, b] = c;
    let y = luma(c);
    let cr = (r - y) * 0.713;
    let cb = (b - y) * 0.564;
    smooth_step(0.015, 0.045, cr) * (1.0 - smooth_step(0.20, 0.27, cr))
        * smooth_step(-0.20, -0.14, cb) * (1.0 - smooth_step(-0.005, 0.03, cb))
        * smooth_step(0.04, 0.12, y)
}

/// Mean over a square of `2r+1`, by running sums, so the cost does not grow with `r`.
fn blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let line = |get: &dyn Fn(usize) -> f32, n: usize, out: &mut [f32]| {
        let at = |i: isize| get(i.clamp(0, n as isize - 1) as usize);
        let r = r as isize;
        let mut sum: f64 = (-r..=r).map(|i| f64::from(at(i))).sum();
        for (i, o) in out.iter_mut().enumerate() {
            *o = (sum / (2 * r + 1) as f64) as f32;
            sum += f64::from(at(i as isize + r + 1) - at(i as isize - r));
        }
    };
    let mut across = vec![0.0f32; w * h];
    across.par_chunks_mut(w).enumerate().for_each(|(y, out)| line(&|x| src[y * w + x], w, out));
    let columns: Vec<Vec<f32>> = (0..w).into_par_iter().map(|x| {
        let mut out = vec![0.0; h];
        line(&|y| across[y * w + x], h, &mut out);
        out
    }).collect();
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| for (x, v) in row.iter_mut().enumerate() { *v = columns[x][y]; });
    out
}

/// Bilinear read of a working-size plane at working coordinates.
fn read<const N: usize>(p: &[[f32; N]], w: usize, h: usize, x: f32, y: f32) -> [f32; N] {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (i, j) = (x as usize, y as usize);
    let (k, l) = ((i + 1).min(w - 1), (j + 1).min(h - 1));
    let (a, b) = (x - i as f32, y - j as f32);
    std::array::from_fn(|c| {
        let top = p[j * w + i][c] + (p[j * w + k][c] - p[j * w + i][c]) * a;
        let bot = p[l * w + i][c] + (p[l * w + k][c] - p[l * w + i][c]) * a;
        top + (bot - top) * b
    })
}

fn unit(x: usize, y: usize) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 31;
    h = h.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    (h >> 40) as f32 / 16_777_216.0
}

#[derive(Clone, Copy)]
struct Settings { strength: f32, bristle: bool, oil: bool, glow: f32 }

/// Everything worked out on the small copy.
struct Plan {
    w: usize,
    h: usize,
    /// Guided filter: smoothed = a * brightness + b.
    a: Vec<Rgb>,
    b: Vec<Rgb>,
    /// What dragging the smudge along the forms changes.
    drag: Vec<Rgb>,
    /// Lightly blurred picture, to bring back eyes, lips and hair.
    soft: Vec<Rgb>,
    /// Widely blurred brightness: what the light on a form is measured against.
    broad: Vec<[f32; 1]>,
    /// Skin amount, edge amount, bristle streak.
    masks: Vec<[f32; 3]>,
}

fn plan(set: Settings, small: &[Rgb], w: usize, h: usize) -> Plan {
    let n = w * h;
    let long = w.max(h) as f32;
    let y: Vec<f32> = small.iter().map(|c| luma(*c)).collect();
    let r = ((long * 0.008) as usize).max(2);
    let eps = (0.03 + 0.05 * set.strength).powi(2);
    let mean_y = blur(&y, w, h, r);
    let yy: Vec<f32> = y.iter().map(|v| v * v).collect();
    let var: Vec<f32> = blur(&yy, w, h, r).iter().zip(&mean_y).map(|(s, m)| (s - m * m).max(0.0)).collect();
    let mut a = vec![[0.0f32; 3]; n];
    let mut b = vec![[0.0f32; 3]; n];
    for c in 0..3 {
        let p: Vec<f32> = small.iter().map(|v| v[c]).collect();
        let yp: Vec<f32> = p.iter().zip(&y).map(|(p, y)| p * y).collect();
        let (mean_p, mean_yp) = (blur(&p, w, h, r), blur(&yp, w, h, r));
        let ak: Vec<f32> = (0..n).map(|i| (mean_yp[i] - mean_y[i] * mean_p[i]) / (var[i] + eps)).collect();
        let bk: Vec<f32> = (0..n).map(|i| mean_p[i] - ak[i] * mean_y[i]).collect();
        let (ak, bk) = (blur(&ak, w, h, r), blur(&bk, w, h, r));
        for i in 0..n { a[i][c] = ak[i]; b[i][c] = bk[i]; }
    }
    let flat: Vec<Rgb> = (0..n).map(|i| std::array::from_fn(|c| a[i][c] * y[i] + b[i][c])).collect();

    // Direction of the forms (structure tensor), used for the drag and the bristles.
    let at = |x: isize, yy: isize| mean_y[yy.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize];
    let mut tensor = [vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]];
    for j in 0..h {
        for i in 0..w {
            let (x, yy) = (i as isize, j as isize);
            let gx = at(x + 2, yy) - at(x - 2, yy);
            let gy = at(x, yy + 2) - at(x, yy - 2);
            let k = j * w + i;
            tensor[0][k] = gx * gx;
            tensor[1][k] = gy * gy;
            tensor[2][k] = gx * gy;
        }
    }
    let wide = ((long * 0.02) as usize).max(3);
    let [xx, yy2, xy] = tensor.map(|t| blur(&t, w, h, wide));
    let along: Vec<[f32; 2]> = (0..n).map(|i| {
        let angle = 0.5 * (2.0 * xy[i]).atan2(xx[i] - yy2[i]) + std::f32::consts::FRAC_PI_2;
        let (s, c) = angle.sin_cos();
        [c, s]
    }).collect();

    let grain: Vec<[f32; 1]> = (0..n).map(|i| [unit((i % w) / 2, i / w / 2) - 0.5]).collect();
    let flat_ref = &flat;
    let step = (long * 0.0016 * (0.5 + set.strength)).max(1.0);
    let dragged: Vec<(Rgb, f32)> = (0..n).into_par_iter().map(|k| {
        let (x, yy) = ((k % w) as f32, (k / w) as f32);
        let c = flat_ref[k];
        let [dx, dy] = along[k];
        let (mut sum, mut total) = (c, 1.0f32);
        for i in 1..=8 {
            for side in [-1.0f32, 1.0] {
                let d = side * i as f32 * step;
                let q = read(flat_ref, w, h, x + dx * d, yy + dy * d);
                let far = (q[0] - c[0]).abs() + (q[1] - c[1]).abs() + (q[2] - c[2]).abs();
                let weight = (1.0 - far / 0.30).max(0.0) * (1.0 - i as f32 / 10.0);
                for m in 0..3 { sum[m] += q[m] * weight; }
                total += weight;
            }
        }
        let change = std::array::from_fn(|m| sum[m] / total - c[m]);
        let streak = if set.bristle {
            let len = (long * 0.0011).max(1.0);
            (-9..=9).map(|i| read(&grain, w, h, x + dx * i as f32 * len, yy + dy * i as f32 * len)[0]).sum::<f32>() / 19.0 * 4.0
        } else {
            0.0
        };
        (change, streak)
    }).collect();

    let skin_raw: Vec<f32> = small.iter().map(|c| skin(*c)).collect();
    let skin_soft = blur(&skin_raw, w, h, r);
    let edge_raw: Vec<f32> = var.iter().map(|v| smooth_step(0.045, 0.14, v.sqrt())).collect();
    let edge = blur(&edge_raw, w, h, (r / 2).max(1));
    let fine = ((long * 0.0022) as usize).max(1);
    let mut soft = vec![[0.0f32; 3]; n];
    for c in 0..3 {
        let p: Vec<f32> = small.iter().map(|v| v[c]).collect();
        for (o, v) in soft.iter_mut().zip(blur(&p, w, h, fine)) { o[c] = v; }
    }
    let broad = blur(&y, w, h, ((long * 0.035) as usize).max(3)).into_iter().map(|v| [v]).collect();
    let masks = (0..n).map(|i| [skin_soft[i], edge[i], dragged[i].1]).collect();
    Plan { w, h, a, b, drag: dragged.into_iter().map(|d| d.0).collect(), soft, broad, masks }
}

/// One finished pixel. `x`,`y` are in working-copy coordinates.
fn finish(set: Settings, p: &Plan, c: Rgb, x: f32, y: f32) -> Rgb {
    let (w, h) = (p.w, p.h);
    let [skin, edge, streak] = read(&p.masks, w, h, x, y);
    let a = read(&p.a, w, h, x, y);
    let b = read(&p.b, w, h, x, y);
    let drag = read(&p.drag, w, h, x, y);
    let soft = read(&p.soft, w, h, x, y);
    let l = luma(c);
    // Skin gets the full smudge; cloth and background a lighter one; eyes, lips and hair stay.
    let amount = (set.strength * 1.35).min(1.0) * (0.55 + 0.45 * skin) * (1.0 - 0.75 * edge);
    let mut out: Rgb = std::array::from_fn(|k| {
        let smooth = a[k] * l + b[k] + drag[k] * set.strength;
        c[k] + (smooth - c[k]) * amount + (c[k] - soft[k]) * edge * 0.35
    });
    if set.bristle {
        let k = streak.clamp(-1.0, 1.0) * 0.055 * (1.0 - 0.6 * edge) * (0.6 + 0.4 * skin);
        out = out.map(|v| v * (1.0 + k));
    }
    if set.oil {
        let light = luma(std::array::from_fn(|k| a[k] * l + b[k]));
        let around = read(&p.broad, w, h, x, y)[0];
        return oil(set.glow, out, c, soft, light - around, skin * (1.0 - 0.7 * edge), x, y);
    }
    // Rich warm mid tones and a soft shine on the lit skin, as in a pastel portrait.
    let lum = luma(out).clamp(0.0, 1.0);
    let rich = 1.0 + set.glow * 0.22 * skin;
    out = out.map(|v| lum + (v - lum) * rich);
    let warm = set.glow * 0.035 * skin * (lum * (1.0 - lum) * 4.0).max(0.0);
    out = [out[0] + warm, out[1] + warm * 0.15, out[2] - warm * 0.7];
    let shine = smooth_step(0.40, 0.85, lum) * set.glow * 0.16 * skin;
    out.map(|v| (v + (1.0 - v).max(0.0) * shine).clamp(0.0, 1.0))
}

/// Oil-painted skin: rounder forms, deep warm shadows, rich mid tones and a wet shine.
/// `form` is how much lighter this spot is than its surroundings.
#[allow(clippy::too_many_arguments)]
fn oil(glow: f32, mut out: Rgb, sharp: Rgb, soft: Rgb, form: f32, skin: f32, x: f32, y: f32) -> Rgb {
    let lum = luma(out).clamp(0.0, 1.0);
    // Sculpt the form, then deepen the shadows.
    let curve = lum * lum * (3.0 - 2.0 * lum);
    let target = ((lum + (curve - lum) * 0.35 + form.clamp(-0.2, 0.2) * 0.4) * (1.0 - 0.14 * (1.0 - lum))).clamp(0.0, 1.0);
    let gain = 1.0 + ((target + 0.004) / (lum + 0.004) - 1.0) * skin;
    out = out.map(|v| v * gain);
    let lum = luma(out).clamp(0.0, 1.0);
    let mid = (lum * (1.0 - lum) * 4.0).max(0.0);
    let rich = 1.0 + (glow * 0.12 - 0.03) * skin * mid;
    out = out.map(|v| lum + (v - lum) * rich);
    let warm = (0.005 + glow * 0.02) * skin * mid;
    out = [out[0] + warm, out[1] - warm * 0.4, out[2] - warm * 0.6];
    // Gloss only where the light already falls, so the shine follows the face.
    let shine = smooth_step(0.015, 0.13, form) * smooth_step(0.28, 0.65, lum) * skin * (0.06 + glow * 0.2);
    out = [out[0] + (1.0 - out[0]).max(0.0) * shine, out[1] + (0.93 - out[1]).max(0.0) * shine, out[2] + (0.88 - out[2]).max(0.0) * shine];
    // A little of the real pores in the light, and a faint canvas tooth.
    let pores = (luma(sharp) - luma(soft)) * 0.3 * skin * smooth_step(0.3, 0.7, lum);
    let tooth = (unit((x * 1.3).max(0.0) as usize, (y * 1.3).max(0.0) as usize) - 0.5) * 0.018 * skin;
    out.map(|v| (v + pores + tooth).clamp(0.0, 1.0))
}

/// The same finish on a small straight-alpha copy, for the window's live preview.
/// `selected` limits it as the selection does on the real picture.
pub fn preview(pixels: &[[f32; 4]], w: usize, h: usize, selected: Option<&[f32]>, params: &Value) -> Vec<[f32; 4]> {
    if w == 0 || h == 0 || pixels.len() != w * h {
        return pixels.to_vec();
    }
    let set = settings(params);
    let small: Vec<Rgb> = pixels.iter().map(|c| std::array::from_fn(|m| c[m] * c[3] + 1.0 - c[3])).collect();
    let plan = plan(set, &small, w, h);
    pixels.par_iter().enumerate().map(|(k, c)| {
        let weight = selected.and_then(|s| s.get(k)).copied().unwrap_or(1.0);
        let out = finish(set, &plan, [c[0], c[1], c[2]], (k % w) as f32, (k / w) as f32);
        [c[0] + (out[0] - c[0]) * weight, c[1] + (out[1] - c[1]) * weight, c[2] + (out[2] - c[2]) * weight, c[3]]
    }).collect()
}

fn settings(p: &Value) -> Settings {
    let number = |key: &str, or: f32| p[key].as_f64().map_or(or, |v| (v as f32).clamp(0.0, 1.0));
    Settings { strength: number("strength", 0.65), bristle: p["bristle"].as_bool().unwrap_or(false), oil: p["oil"].as_bool().unwrap_or(false), glow: number("glow", 0.45) }
}

fn apply(s: &mut Session, p: &Value) -> Result<Value> {
    let set = settings(p);
    let id = s.edit("One-Click Smudge", |doc, active| {
        let bounds = doc.bounds();
        let (w, h) = ((bounds.x1 - bounds.x0) as usize, (bounds.y1 - bounds.y0) as usize);
        if w == 0 || h == 0 || w.saturating_mul(h) > 100_000_000 {
            return Err(EngineError::Other("One-Click Smudge supports up to 100 megapixels".into()));
        }
        let mut view = doc.clone();
        for layer in view.layers.iter_mut() {
            if layer.name.starts_with(NAME) { layer.visible = false; }
        }
        let band = |y0: usize, y1: usize| {
            std::mem::take(&mut labsgraphics_compose::render(&view, Rect { x0: bounds.x0, y0: bounds.y0 + y0 as i32, x1: bounds.x1, y1: bounds.y0 + y1 as i32 }).px)
        };
        // Pass 1: the small working copy (area average, weighted by coverage).
        let scale = (WORK as f32 / w.max(h) as f32).min(1.0);
        let (sw, sh) = (((w as f32 * scale) as usize).max(1), ((h as f32 * scale) as usize).max(1));
        let mut sum = vec![[0.0f32; 4]; sw * sh];
        let mut count = vec![0.0f32; sw * sh];
        for y0 in (0..h).step_by(BAND) {
            let px = band(y0, (y0 + BAND).min(h));
            for (row, line) in px.chunks_exact(w).enumerate() {
                let j = ((y0 + row) * sh / h).min(sh - 1);
                for (x, c) in line.iter().enumerate() {
                    let k = j * sw + (x * sw / w).min(sw - 1);
                    for m in 0..3 { sum[k][m] += c[m] * c[3]; }
                    sum[k][3] += c[3];
                    count[k] += 1.0;
                }
            }
        }
        if sum.iter().all(|v| v[3] <= 0.0) {
            return Err(EngineError::Other("Insert a picture first".into()));
        }
        // Empty canvas reads as white, so it does not darken the picture's rim.
        let small: Vec<Rgb> = sum.iter().zip(&count).map(|(v, n)| {
            let cover = v[3] / n.max(1.0);
            std::array::from_fn(|m| if v[3] > 0.0 { v[m] / v[3] * cover + 1.0 - cover } else { 1.0 })
        }).collect();
        let plan = plan(set, &small, sw, sh);
        // Pass 2: the full-size pixels.
        let format = doc.pixel_format();
        let mut surface = Surface::new(format);
        let mut selected = vec![0.0f32; w];
        for y0 in (0..h).step_by(BAND) {
            let y1 = (y0 + BAND).min(h);
            let mut px = band(y0, y1);
            let weights: Option<Vec<f32>> = doc.selection.as_ref().map(|selection| {
                let mut all = Vec::with_capacity(px.len());
                for y in y0..y1 {
                    selection.sample_row_strided(bounds.y0 + y as i32, bounds.x0, 1, 0, &mut selected);
                    all.extend_from_slice(&selected);
                }
                all
            });
            px.par_chunks_mut(w).enumerate().for_each(|(row, line)| {
                let sy = ((y0 + row) as f32 + 0.5) * sh as f32 / h as f32 - 0.5;
                for (x, c) in line.iter_mut().enumerate() {
                    let cover = c[3] * weights.as_ref().map_or(1.0, |s| s[row * w + x]);
                    if cover > 0.0 {
                        let sx = (x as f32 + 0.5) * sw as f32 / w as f32 - 0.5;
                        let out = finish(set, &plan, [c[0], c[1], c[2]], sx, sy);
                        *c = [out[0], out[1], out[2], cover];
                    } else {
                        *c = [0.0; 4];
                    }
                }
            });
            let mut data = Vec::new();
            for c in px {
                let mut out = [0.0f32; 64];
                let n = from_rgba_into(&format, c, &mut out);
                data.extend_from_slice(&out[..n]);
            }
            surface.write_region(Rect { x0: bounds.x0, y0: bounds.y0 + y0 as i32, x1: bounds.x1, y1: bounds.y0 + y1 as i32 }, &data);
        }
        let layer = Layer::new(if set.oil { "Auto Smudge (Oil Skin)" } else if set.bristle { "Auto Smudge (Bristle + Smooth)" } else { "Auto Smudge (Smooth)" }, LayerContent::Raster(surface));
        let id = layer.id;
        doc.layers.push(layer);
        *active = Some(id);
        Ok(id)
    })?;
    Ok(json!({"layer": id.0}))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec { id: APPLY, label: "One-Click Smudge", menu: &[], shortcut: None,
        params: r#"{"strength":0..1=0.65,"bristle":bool=false,"oil":bool=false,"glow":0..1=0.45} → {"layer":id} (soft portrait smudge of the visible picture on a new layer, inside the selection if any)"#,
        enabled: |s| s.active().map(|_| ()).ok_or_else(|| "no document open".into()), run: apply, journal: true }]
}
