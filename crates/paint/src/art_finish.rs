//! Oil Skin Finish: a one-click painterly finish over a flattened picture. Flat areas are smoothed
//! into oil-like patches (edges and fine detail are kept), colour and depth are enriched, highlights
//! get a wet shine and a light canvas tooth is added. Skin is blended buttery smooth, then sculpted
//! with deep warm shadows, glowing highlights, rich colour and soft brush marks along the form, like
//! a finished oil portrait. `detail` sets how much fine detail and brushwork it keeps.
//! Alpha is never changed.

use rayon::prelude::*;

use crate::impasto::hash01;

fn lum(p: [f32; 4]) -> f32 {
    0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]
}

fn smooth(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Box blur of one plane, weighted by `weight` (the alpha), in two running-sum passes.
fn blur(v: &[f32], weight: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let pass = |src: &[f32], len: usize, lines: usize, step: usize, next: usize| {
        let mut out = vec![0.0f32; src.len()];
        for line in 0..lines {
            let at = |i: usize| line * next + i * step;
            let mut sum = 0.0f64;
            for i in 0..r.min(len) {
                sum += f64::from(src[at(i)]);
            }
            for i in 0..len {
                if i + r < len {
                    sum += f64::from(src[at(i + r)]);
                }
                if i > r {
                    sum -= f64::from(src[at(i - r - 1)]);
                }
                out[at(i)] = sum as f32;
            }
        }
        out
    };
    let both = |src: &[f32]| pass(&pass(src, w, h, 1, w), h, w, w, 1);
    let top: Vec<f32> = v.iter().zip(weight).map(|(a, b)| a * b).collect();
    both(&top).iter().zip(both(weight)).map(|(a, b)| if b > 1e-4 { a / b } else { 0.0 }).collect()
}

/// Kuwahara: the mean of whichever of the four squares around the pixel varies least. It flattens
/// areas into paint-like patches without softening the edges between them.
fn oil(px: &[[f32; 4]], w: usize, h: usize, x: usize, y: usize, r: usize) -> [f32; 3] {
    let mut best = (f32::INFINITY, [px[y * w + x][0], px[y * w + x][1], px[y * w + x][2]]);
    for (x0, y0) in [(x.saturating_sub(r), y.saturating_sub(r)), (x, y.saturating_sub(r)), (x.saturating_sub(r), y), (x, y)] {
        let (mut c, mut l, mut l2, mut n) = ([0.0f32; 3], 0.0f32, 0.0f32, 0.0f32);
        for yy in y0..(y0 + r + 1).min(h) {
            for p in &px[yy * w + x0..yy * w + (x0 + r + 1).min(w)] {
                if p[3] > 0.01 {
                    let v = lum(*p);
                    c = [c[0] + p[0], c[1] + p[1], c[2] + p[2]];
                    l += v;
                    l2 += v * v;
                    n += 1.0;
                }
            }
        }
        if n > 0.0 {
            let var = l2 / n - (l / n) * (l / n);
            if var < best.0 {
                best = (var, c.map(|v| v / n));
            }
        }
    }
    best.1
}

/// The `detail` used when the person has not chosen one.
pub const AUTO_DETAIL: f32 = 0.5;

/// The person's choices, each 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub strength: f32,
    pub detail: f32,
    /// How buttery the paint is blended.
    pub smoothness: f32,
    pub vibrance: f32,
    /// 0.5 leaves colour temperature alone; lower is cooler, higher warmer.
    pub warmth: f32,
    pub shine: f32,
    /// Canvas tooth, pores and brush marks. 0 gives a clean surface.
    pub grain: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self { strength: 1.0, detail: 0.6, smoothness: 0.65, vibrance: 0.65, warmth: 0.5, shine: 0.6, grain: 0.0 }
    }
}

/// How much a colour looks like skin, 0..1: red to orange hues of middling saturation, at any depth.
fn skin(p: [f32; 4]) -> f32 {
    let [r, g, b, _] = p;
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if r < max || max - min < 1e-4 {
        return 0.0;
    }
    let hue = 60.0 * (g - b) / (max - min);
    let sat = (max - min) / max;
    smooth(-4.0, 8.0, hue)
        * (1.0 - smooth(36.0, 48.0, hue))
        * smooth(0.12, 0.24, sat)
        * (1.0 - smooth(0.85, 0.95, sat))
        * smooth(0.03, 0.10, lum(p))
        * (1.0 - smooth(0.86, 0.96, lum(p)))
}

/// Guided filter of each colour channel, steered by lightness: blends skin into soft, even
/// passages while strong edges (eyes, lips, nostrils, jaw) stay where they are.
fn blend_skin(px: &[[f32; 4]], light: &[f32], alpha: &[f32], w: usize, h: usize, r: usize, eps: f32) -> [Vec<f32>; 3] {
    let mean = blur(light, alpha, w, h, r);
    let square: Vec<f32> = light.iter().map(|v| v * v).collect();
    let square = blur(&square, alpha, w, h, r);
    std::array::from_fn(|n| {
        let channel: Vec<f32> = px.iter().map(|p| p[n]).collect();
        let cross: Vec<f32> = channel.iter().zip(light).map(|(c, l)| c * l).collect();
        let (cross, channel) = (blur(&cross, alpha, w, h, r), blur(&channel, alpha, w, h, r));
        let a: Vec<f32> = (0..w * h).map(|i| (cross[i] - mean[i] * channel[i]) / ((square[i] - mean[i] * mean[i]).max(0.0) + eps)).collect();
        let b: Vec<f32> = (0..w * h).map(|i| channel[i] - a[i] * mean[i]).collect();
        let (a, b) = (blur(&a, alpha, w, h, r), blur(&b, alpha, w, h, r));
        (0..w * h).map(|i| a[i] * light[i] + b[i]).collect()
    })
}

/// Smooth noise in -0.5..0.5.
fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy) = (ease(x - x.floor()), ease(y - y.floor()));
    let row = |j: i32| hash01(ix, j, seed) + (hash01(ix + 1, j, seed) - hash01(ix, j, seed)) * fx;
    row(iy) + (row(iy + 1) - row(iy)) * fy - 0.5
}

/// Apply the finish with the default look. `strength` 0..1; 0 changes nothing.
/// `detail` 0..1 runs from soft to crisp paintwork.
pub fn art_finish(px: &[[f32; 4]], w: usize, h: usize, strength: f32, detail: f32) -> Vec<[f32; 4]> {
    art_finish_with(px, w, h, Look { strength, detail, ..Look::default() })
}

/// Apply the finish to a `w`×`h` straight-alpha RGBA picture.
pub fn art_finish_with(px: &[[f32; 4]], w: usize, h: usize, look: Look) -> Vec<[f32; 4]> {
    art_finish_part(px, w, h, look, w.min(h), (0, 0))
}

/// How far the finish looks around a pixel, in a picture whose shorter side is `short`. A part of a
/// large picture needs this much around it to come out the same as it would in the whole.
pub fn reach(short: usize) -> usize {
    let blend = ((short as f32 / 110.0 * 1.6) as usize).max(2);
    2 * blend + (short / 14).max(6) + 8
}

/// Finish one part of a picture: `short` is the shorter side of the whole picture, `origin` is where
/// this part starts in it.
pub fn art_finish_part(px: &[[f32; 4]], w: usize, h: usize, look: Look, short: usize, origin: (usize, usize)) -> Vec<[f32; 4]> {
    let Look { strength, detail, smoothness, vibrance, warmth, shine: gleam, grain } = look;
    let (m, vib, gleam, grain) = (smoothness.clamp(0.0, 1.0), vibrance.clamp(0.0, 1.0) * 2.0, gleam.clamp(0.0, 1.0) * 2.0, grain.clamp(0.0, 1.0));
    let temp = (warmth.clamp(0.0, 1.0) - 0.5) * 0.1;
    let k = strength.clamp(0.0, 1.0);
    if k <= 0.0 || w == 0 || h == 0 || px.len() != w * h {
        return px.to_vec();
    }
    let d = detail.clamp(0.0, 1.0);
    let alpha: Vec<f32> = px.iter().map(|p| p[3]).collect();
    let light: Vec<f32> = px.iter().map(|p| lum(*p)).collect();
    let near = blur(&light, &alpha, w, h, 2);
    let wide = blur(&light, &alpha, w, h, (short / 50).max(4));
    let shine: Vec<f32> = light.iter().map(|&v| smooth(0.55, 0.92, v)).collect();
    let bloom = blur(&shine, &alpha, w, h, (short / 90).max(3));
    let radius = (short / 300).clamp(2, 5);
    let flesh: Vec<f32> = px.iter().map(|p| skin(*p)).collect();
    let flesh = blur(&flesh, &alpha, w, h, (short / 200).max(2));
    // The form: brush marks run along its contours, at right angles to the slope of the light.
    let form = blur(&light, &alpha, w, h, (short / 60).max(3));
    let size = (short as f32 / 450.0).clamp(1.0, 6.0);
    let soft = blend_skin(px, &light, &alpha, w, h, ((short as f32 / 110.0 * (0.4 + 1.2 * m)) as usize).max(2), 0.0004 + 0.0064 * m * m);
    let soft_light: Vec<f32> = (0..w * h).map(|i| 0.299 * soft[0][i] + 0.587 * soft[1][i] + 0.114 * soft[2][i]).collect();
    // The big planes of the face, for sculpting light and shadow.
    let planes = blur(&soft_light, &alpha, w, h, (short / 14).max(6));
    let mut out = px.to_vec();
    // Rows are finished side by side on every processor core.
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let i = y * w + x;
            if px[i][3] <= 0.0 {
                continue;
            }
            // Eyes, lashes, lips and outlines differ sharply from their surroundings: keep them.
            let edge = (light[i] - near[i]).abs();
            let flat = 1.0 - smooth(0.05, 0.16, edge);
            let paint = oil(px, w, h, x, y, radius);
            let mut c: [f32; 3] =
                std::array::from_fn(|n| px[i][n] + (paint[n] - px[i][n]) * ((0.3 + 0.7 * flat) * (1.15 - 0.55 * d) * (0.4 + 1.2 * m)).min(1.0));
            let s = flesh[i];
            // Depth: push each area away from its wider surroundings; then a gentle S-curve.
            let lift = (light[i] - wide[i]) * 0.3 * (1.0 - 0.6 * s);
            c = c.map(|v| {
                let v = (v + lift).clamp(0.0, 1.0);
                v + (v * v * (3.0 - 2.0 * v) - v) * 0.35 * (1.0 - 0.75 * s)
            });
            // Richer, slightly warmer colour; muted colours gain the most.
            let l = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
            let sat = c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
            c = c.map(|v| l + (v - l) * (1.0 + 0.28 * vib * (1.0 - sat) * (1.0 - s) - 0.09 * s + (vib - 1.0) * 0.2));
            let mid = (1.0 - (2.0 * l - 1.0).abs()) * (1.0 - s);
            c = [c[0] + 0.018 * mid, c[1] + 0.004 * mid, c[2] - 0.01 * mid];
            // Oily shine on what is already lit, with a soft glow around it.
            let gloss = (shine[i] * 0.16 + bloom[i] * 0.1) * (1.0 - 0.7 * s) * gleam;
            c = c.map(|v| v.clamp(0.0, 1.0)).map(|v| v + (1.0 - v) * gloss);
            // Detail: bring back and sharpen the small forms, limited so edges do not ring.
            let crisp = ((light[i] - near[i]) * 1.4 + (near[i] - form[i]) * 0.5).clamp(-0.09, 0.09) * d * 1.5;
            // Raw paint on skin: short strokes along the form, pores, and patches of warmer and cooler paint.
            let gx = form[y * w + (x + 2).min(w - 1)] - form[y * w + x.saturating_sub(2)];
            let gy = form[(y + 2).min(h - 1) * w + x] - form[y.saturating_sub(2) * w + x];
            let steep = (gx * gx + gy * gy).sqrt();
            let lean = smooth(0.004, 0.03, steep);
            let (fx, fy) = ((x + origin.0) as f32 / size, (y + origin.1) as f32 / size);
            // Strokes in four fixed directions, blended by slope, so the marks never swirl or smear.
            let (mut stroke, mut total) = (0.0, 0.0);
            for (n, (dx, dy)) in [(1.0, 0.0), (0.707, 0.707), (0.0, 1.0), (-0.707, 0.707)].into_iter().enumerate() {
                let across = if steep > 1e-6 { (gx * dx + gy * dy) / steep } else { 0.0 };
                let weight = (1.0 - across * across).powi(4) * lean + 1e-3;
                stroke += weight * noise((fx * dx + fy * dy) / 4.5, (fy * dx - fx * dy) / 2.0, 0x60 + n as u32);
                total += weight;
            }
            let pores = noise(fx / 1.3, fy / 1.3, 0x71);
            // Flat skin has no form to follow: it gets round dabs instead.
            let dab = noise(fx / 3.0, fy / 3.0, 0x65);
            let mark = dab + (stroke / total - dab) * lean;
            c = c.map(|v| v + crisp);
            // Canvas tooth, lit from the upper left.
            let tooth = |x: usize, y: usize| {
                let weave = if (x / 3 + y / 3) % 2 == 0 { 0.35 } else { 0.0 };
                hash01((x / 2) as i32, (y / 2) as i32, 0x51) + weave
            };
            let (ax, ay) = (x + origin.0, y + origin.1);
            let relief = (tooth(ax, ay) - tooth(ax + 1, ay + 1)) * 0.035 * grain;
            c = c.map(|v| v + relief * (1.0 - s));
            if s > 0.0 {
                // Buttery base, with only some of the fine detail returned (pores and noise stay out).
                let fine = light[i] - soft_light[i];
                let keep = 0.15 + 0.5 * d + 0.35 * smooth(0.06, 0.18, fine.abs());
                let mut skin_c: [f32; 3] = std::array::from_fn(|n| soft[n][i] + fine * keep + crisp * 0.6 * (1.0 - flat));
                // Sculpt: lit planes come forward, shadows turn deeper.
                let form_l = soft_light[i];
                let relative = form_l - planes[i];
                let lift = relative * 0.45;
                skin_c = skin_c.map(|v| {
                    let v = (v + lift).clamp(0.0, 1.0);
                    v + (v * v * (3.0 - 2.0 * v) - v) * 0.12
                });
                let l = 0.299 * skin_c[0] + 0.587 * skin_c[1] + 0.114 * skin_c[2];
                // Rich colour, with warm red-brown shadows.
                skin_c = skin_c.map(|v| l + (v - l) * (1.0 + 0.16 * vib + (vib - 1.0) * 0.15));
                let shadow = 1.0 - smooth(0.12, 0.45, l);
                skin_c = [skin_c[0] + 0.022 * shadow, skin_c[1] - 0.002 * shadow, skin_c[2] - 0.01 * shadow];
                // Glowing golden highlights where light already falls, at any skin depth.
                let glow = smooth(0.015, 0.17, relative) * smooth(0.14, 0.5, form_l);
                // Lift the mid-tones a little so deep skin stays luminous, not muddy.
                skin_c = skin_c.map(|v| v + 0.12 * v * (1.0 - v));
                skin_c = [skin_c[0] + 0.15 * glow * gleam, skin_c[1] + 0.11 * glow * gleam, skin_c[2] + 0.065 * glow * gleam];
                // Soft brushwork along the form: visible as paint, never as grain.
                let brush = 1.0 + (mark * 0.075 + pores * 0.012) * (0.2 + 1.6 * d) * grain;
                let patch = noise(fx / 14.0, fy / 14.0, 0x83) * 0.035 * grain;
                skin_c = [skin_c[0] * brush * (1.0 + patch), skin_c[1] * brush, skin_c[2] * brush * (1.0 - patch)];
                for n in 0..3 {
                    c[n] += (skin_c[n] - c[n]) * s;
                }
            }
            for n in 0..3 {
                let v = (c[n] + temp * [1.0, 0.15, -1.0][n]).clamp(0.0, 1.0);
                row[x][n] = px[i][n] + (v - px[i][n]) * k;
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_alpha_and_edges_and_does_nothing_at_zero() {
        let px: Vec<[f32; 4]> = (0..400)
            .map(|i| {
                if i % 20 < 10 {
                    [0.1, 0.1, 0.1, 1.0]
                } else if i < 200 {
                    [0.8, 0.5, 0.4, 0.5]
                } else {
                    [0.0; 4]
                }
            })
            .collect();
        assert_eq!(art_finish(&px, 20, 20, 0.0, AUTO_DETAIL), px);
        let out = art_finish(&px, 20, 20, 1.0, AUTO_DETAIL);
        assert!(out.iter().zip(&px).all(|(a, b)| a[3] == b[3]));
        assert!(out[5 * 20 + 11][0] - out[5 * 20 + 8][0] > 0.6, "the edge stays crisp");
        assert_eq!(out[399], [0.0; 4]);
    }

    #[test]
    fn a_part_with_enough_around_it_matches_the_whole() {
        let (w, h) = (240usize, 200usize);
        let px: Vec<[f32; 4]> = (0..w * h).map(|i| [0.3 + hash01((i % w / 7) as i32, (i / w / 7) as i32, 1) * 0.5, 0.35, 0.25, 1.0]).collect();
        let look = Look { grain: 1.0, ..Look::default() };
        let whole = art_finish_with(&px, w, h, look);
        let m = reach(h);
        let (x0, y0) = (150 - m, 120 - m);
        let (pw, ph) = (w - x0, h - y0);
        let part: Vec<[f32; 4]> = (0..pw * ph).map(|i| px[(y0 + i / pw) * w + x0 + i % pw]).collect();
        let done = art_finish_part(&part, pw, ph, look, h, (x0, y0));
        for y in 120..h {
            for x in 150..w {
                let (a, b) = (whole[y * w + x], done[(y - y0) * pw + x - x0]);
                assert!((0..3).all(|n| (a[n] - b[n]).abs() < 0.004), "seam at {x},{y}: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn skin_is_clean_until_grain_is_asked_for() {
        let px = vec![[0.55, 0.36, 0.27, 1.0]; 64 * 64];
        let spread = |grain: f32| {
            let out = art_finish_with(&px, 64, 64, Look { grain, ..Look::default() });
            let mean = out.iter().map(|p| p[1]).sum::<f32>() / out.len() as f32;
            out.iter().map(|p| (p[1] - mean).powi(2)).sum::<f32>()
        };
        assert!(spread(0.0) < 1e-3);
        assert!(spread(1.0) > spread(0.0) + 0.01);
    }
}
