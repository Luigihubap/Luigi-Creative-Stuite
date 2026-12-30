//! Auto Knife Portrait: repaints a flattened picture as a bold palette-knife portrait. The person is
//! laid in with short flat strokes of broken colour that keep the light and shadow of the original,
//! the paint is lit as thick impasto, and the backdrop becomes pale vertical streaks.

use rayon::prelude::*;

/// The person's choices, each 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnifeLook {
    /// Width of the knife strokes.
    pub size: f32,
    /// 0 keeps the picture's own colours, 1 is fully multicoloured.
    pub colour: f32,
    /// How raised the paint looks.
    pub thickness: f32,
    /// How much of the face's fine detail stays.
    pub likeness: f32,
    /// How much the backdrop is replaced by painted streaks. 0 keeps it.
    pub background: f32,
    /// Another value gives another arrangement of strokes and colours.
    pub seed: u32,
}

impl Default for KnifeLook {
    fn default() -> Self {
        Self { size: 0.45, colour: 0.75, thickness: 0.65, likeness: 0.65, background: 1.0, seed: 7 }
    }
}

type Rgb = [f32; 3];

fn lum(c: Rgb) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

fn unit(a: i64, b: i64, seed: u32) -> f32 {
    let mut h = (a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ u64::from(seed).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 31;
    h = h.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    (h >> 40) as f32 / 16_777_216.0
}

fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (i, j) = (x.floor() as i64, y.floor() as i64);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (a, b) = (ease(x - x.floor()), ease(y - y.floor()));
    let row = |j: i64| unit(i, j, seed) + (unit(i + 1, j, seed) - unit(i, j, seed)) * a;
    row(j) + (row(j + 1) - row(j)) * b
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

fn box_blur(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let pass = |src: &[f32], len: usize, lines: usize, step: usize, next: usize| {
        let mut out = vec![0.0f32; src.len()];
        for line in 0..lines {
            let at = |i: usize| line * next + i * step;
            let (mut sum, mut n) = (0.0f64, 0u32);
            for i in 0..r.min(len) {
                sum += f64::from(src[at(i)]);
                n += 1;
            }
            for i in 0..len {
                if i + r < len {
                    sum += f64::from(src[at(i + r)]);
                    n += 1;
                }
                if i > r {
                    sum -= f64::from(src[at(i - r - 1)]);
                    n -= 1;
                }
                out[at(i)] = (sum / f64::from(n.max(1))) as f32;
            }
        }
        out
    };
    pass(&pass(v, w, h, 1, w), h, w, w, 1)
}

/// The person, 0..1, found by flooding a plain backdrop inwards from the top and upper sides.
/// A busy backdrop floods too little (or too much); then everything counts as the person.
fn find_person(src: &[Rgb], w: usize, h: usize) -> Vec<f32> {
    let side = h * 2 / 3;
    let mut seeds: Vec<usize> = (0..w).collect();
    seeds.extend((0..side).flat_map(|y| [y * w, y * w + w - 1]));
    let dist = |a: Rgb, b: Rgb| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs();
    let mut back = vec![false; w * h];
    let mut stack: Vec<(usize, Rgb)> = seeds.iter().map(|&i| (i, src[i])).collect();
    for &i in &seeds {
        back[i] = true;
    }
    while let Some((i, start)) = stack.pop() {
        let (x, y) = (i % w, i / w);
        let near = [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)];
        for j in near.into_iter().flatten() {
            if !back[j] && dist(src[j], src[i]) < 0.09 && dist(src[j], start) < 0.34 {
                back[j] = true;
                stack.push((j, start));
            }
        }
    }
    let share = back.iter().filter(|b| **b).count() as f32 / (w * h) as f32;
    if !(0.08..=0.88).contains(&share) {
        return vec![1.0; w * h];
    }
    let mask: Vec<f32> = back.iter().map(|b| if *b { 0.0 } else { 1.0 }).collect();
    box_blur(&mask, w, h, (w.min(h) / 300).max(1))
}

/// A knife colour for this lightness. `pick` chooses among the paints of that value.
fn paint_for(light: f32, pick: f32) -> Rgb {
    const DEEP: [Rgb; 6] = [[0.05, 0.08, 0.30], [0.22, 0.04, 0.24], [0.36, 0.05, 0.08], [0.02, 0.20, 0.18], [0.06, 0.04, 0.10], [0.09, 0.16, 0.48]];
    const MID: [Rgb; 7] = [[0.78, 0.12, 0.10], [0.82, 0.14, 0.47], [0.90, 0.42, 0.06], [0.12, 0.55, 0.22], [0.10, 0.36, 0.72], [0.52, 0.22, 0.62], [0.62, 0.48, 0.08]];
    const PALE: [Rgb; 6] = [[0.98, 0.82, 0.14], [0.97, 0.56, 0.62], [0.68, 0.84, 0.30], [0.62, 0.78, 0.94], [0.98, 0.64, 0.28], [0.95, 0.93, 0.86]];
    let set: &[Rgb] = if light < 0.27 { &DEEP } else if light < 0.58 { &MID } else { &PALE };
    set[((pick * set.len() as f32) as usize).min(set.len() - 1)]
}

/// Move a paint toward a wanted lightness without greying it, so the form still reads.
fn at_light(c: Rgb, light: f32) -> Rgb {
    let now = lum(c).max(0.02);
    if light <= now {
        c.map(|v| v * light / now)
    } else {
        mix(c, [1.0; 3], ((light - now) / (1.0 - now).max(0.05)).clamp(0.0, 1.0))
    }
}

struct Canvas {
    w: usize,
    h: usize,
    colour: Vec<Rgb>,
    height: Vec<f32>,
}

struct Stroke {
    x: f32,
    y: f32,
    angle: f32,
    half_long: f32,
    half_wide: f32,
    colour: Rgb,
    second: Rgb,
    id: i64,
}

impl Canvas {
    /// One flat pull of the knife: hard ragged edges, a second colour along one side, and a ridge
    /// of paint left at that side and at the end of the pull. `keep` limits it to part of the picture.
    fn lay(&mut self, s: &Stroke, keep: impl Fn(usize) -> f32) {
        let (sin, cos) = s.angle.sin_cos();
        let reach = s.half_long + s.half_wide;
        let range = |c: f32, max: usize| (c - reach).max(0.0) as usize..((c + reach).max(0.0) as usize + 1).min(max);
        let seed = s.id as u32;
        for y in range(s.y, self.h) {
            for x in range(s.x, self.w) {
                let (dx, dy) = (x as f32 - s.x, y as f32 - s.y);
                let u = (dx * cos + dy * sin) / s.half_long;
                let v = (dy * cos - dx * sin) / s.half_wide;
                if u.abs() > 1.15 || v.abs() > 1.15 {
                    continue;
                }
                let ragged = noise(v * 4.0, u * 2.0, seed) - 0.5;
                if u.abs() > 0.92 + ragged * 0.4 || v.abs() > 0.88 + (noise(u * 6.0, v, seed ^ 9) - 0.5) * 0.3 {
                    continue;
                }
                let hair = noise(v * 6.0 + 11.0, u * 0.8, seed ^ 5) - 0.5;
                // The knife runs dry towards the end of the pull.
                if u > 0.45 && hair + 0.5 < (u - 0.45) * 0.9 {
                    continue;
                }
                let i = y * self.w + x;
                let alpha = keep(i);
                if alpha <= 0.02 {
                    continue;
                }
                let second = ((v + hair * 1.4 - 0.25) * 2.5).clamp(0.0, 1.0);
                let c = mix(s.colour, s.second, second).map(|c| (c + hair * 0.09).clamp(0.0, 1.0));
                self.colour[i] = mix(self.colour[i], c, alpha);
                let ridge = 0.55 + hair * 0.5 + (v.max(0.0)).powi(4) * 0.9 + (u.max(0.0)).powi(6) * 0.6;
                self.height[i] += (ridge - self.height[i]) * alpha;
            }
        }
    }
}

/// Paint a `w`×`h` straight-alpha RGBA picture. `person` (0..1 per pixel) says where the figure is,
/// for example from a selection; without it a plain backdrop is found automatically. Alpha is kept.
pub fn knife_portrait(px: &[[f32; 4]], w: usize, h: usize, person: Option<&[f32]>, look: KnifeLook) -> Vec<[f32; 4]> {
    if w == 0 || h == 0 || px.len() != w * h {
        return px.to_vec();
    }
    let KnifeLook { size, colour, thickness, likeness, background, seed } = look;
    let [size, colour, thickness, likeness, background] = [size, colour, thickness, likeness, background].map(|v| v.clamp(0.0, 1.0));
    let src: Vec<Rgb> = px.iter().map(|p| [0, 1, 2].map(|k| p[k] * p[3] + 1.0 - p[3])).collect();
    let person: Vec<f32> = match person.filter(|m| m.len() == w * h) {
        Some(m) => m.to_vec(),
        None => find_person(&src, w, h),
    };
    let long = w.max(h) as f32;

    // Light of the picture, stretched so dim photographs still have deep shadows and bright planes.
    let light: Vec<f32> = src.iter().map(|c| lum(*c)).collect();
    let mut bins = [0usize; 256];
    for (l, m) in light.iter().zip(&person) {
        if *m > 0.5 {
            bins[(l.clamp(0.0, 1.0) * 255.0) as usize] += 1;
        }
    }
    let total: usize = bins.iter().sum();
    let level = |share: f32| {
        let mut seen = 0;
        for (i, n) in bins.iter().enumerate() {
            seen += n;
            if seen as f32 >= total as f32 * share {
                return i as f32 / 255.0;
            }
        }
        1.0
    };
    let (lo, hi) = (level(0.02), level(0.98));
    let span = (hi - lo).max(0.25);
    let tone = |l: f32| ((l - lo) / span).clamp(0.0, 1.0) * 0.86 + 0.06;
    let soft = box_blur(&light, w, h, (long / 250.0) as usize + 1);
    let form = box_blur(&light, w, h, (long / 70.0) as usize + 2);

    let mut canvas = Canvas { w, h, colour: src.clone(), height: vec![0.0; w * h] };

    // The backdrop: pale turquoise laid down in long upright pulls.
    if background > 0.0 {
        const SKY: [Rgb; 6] = [[0.66, 0.86, 0.82], [0.87, 0.93, 0.88], [0.45, 0.74, 0.74], [0.72, 0.87, 0.64], [0.95, 0.96, 0.92], [0.60, 0.82, 0.86]];
        for i in 0..w * h {
            canvas.colour[i] = mix(canvas.colour[i], SKY[0], (1.0 - person[i]) * background);
        }
        let wide = long * 0.012;
        for n in 0..((w * h) as f32 / (wide * wide * 5.0)) as i64 {
            let r = |k: u32| unit(n, i64::from(k), seed ^ 0x51);
            let pick = |v: f32| SKY[((v * 6.0) as usize).min(5)];
            let s = Stroke { x: r(1) * w as f32, y: r(2) * h as f32, angle: std::f32::consts::FRAC_PI_2 + (r(3) - 0.5) * 0.06,
                half_long: wide * (3.0 + r(4) * 7.0), half_wide: wide * (0.35 + r(5)), colour: pick(r(6)), second: pick(r(7)), id: n };
            canvas.lay(&s, |i| (1.0 - person[i]) * background * 0.82);
        }
    }

    // The figure: broad pulls first, then smaller ones, the smallest only where there is detail.
    let base = long * (0.008 + 0.022 * size);
    let passes: [(f32, f32); 4] = [(1.7, 0.0), (1.0, 0.0), (0.55, 0.035), (0.28, 0.085)];
    for (pass, (factor, need)) in passes.into_iter().enumerate() {
        let b = (base * factor).max(1.2);
        let step = b * if pass == 0 { 0.95 } else { 0.85 };
        let mut strokes: Vec<(f32, Stroke)> = Vec::new();
        for j in 0..(h as f32 / step).ceil() as i64 {
            for i in 0..(w as f32 / step).ceil() as i64 {
                let key = j * 100_003 + i;
                let r = |k: u32| unit(key, i64::from(k), seed ^ (pass as u32 * 977));
                let (x, y) = ((i as f32 + r(1)) * step, (j as f32 + r(2)) * step);
                let at = |x: f32, y: f32| (y.max(0.0) as usize).min(h - 1) * w + (x.max(0.0) as usize).min(w - 1);
                let here = at(x, y);
                if person[here] < 0.5 {
                    continue;
                }
                let detail = [(-b, 0.0), (b, 0.0), (0.0, -b), (0.0, b)].iter().map(|&(dx, dy)| (soft[at(x + dx, y + dy)] - soft[here]).abs()).fold(0.0f32, f32::max);
                if detail < need {
                    continue;
                }
                let far = b * 2.0;
                let gx = form[at(x + far, y)] - form[at(x - far, y)];
                let gy = form[at(x, y + far)] - form[at(x, y - far)];
                // Along the contour where there is one; otherwise a slowly turning hand.
                let angle = if gx.hypot(gy) > 0.04 { gx.atan2(-gy) } else { noise(x / (long * 0.12), y / (long * 0.12), seed ^ 3) * 3.6 - 0.6 };
                let own = src[here];
                let value = tone(light[here]);
                // Neighbouring strokes share a paint in loose patches, with strays among them.
                let patch = noise(x / (base * 4.5), y / (base * 4.5), seed ^ 21);
                let pick = if r(3) < 0.3 { r(4) } else { ((patch - 0.2) * 1.7).clamp(0.0, 0.999) };
                let paint = at_light(paint_for(value, pick), (value + (r(5) - 0.5) * 0.14).clamp(0.02, 0.97));
                let grey = lum(own);
                let true_colour = at_light(own.map(|v| (grey + (v - grey) * 1.45).clamp(0.0, 1.0)), value);
                // Small strokes over eyes and lips stay closer to the picture.
                let amount = colour * if pass >= 2 { 1.0 - likeness * 0.55 } else { 1.0 };
                let c = mix(true_colour, paint, amount);
                let second = mix(true_colour, at_light(paint_for(value, r(6)), value), amount);
                strokes.push((r(7), Stroke { x, y, angle: angle + (r(8) - 0.5) * 0.35, half_long: b * (1.0 + r(9) * 1.1), half_wide: b * (0.42 + r(10) * 0.3), colour: c, second, id: key }));
            }
        }
        strokes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut under = Canvas { w, h, colour: std::mem::take(&mut canvas.colour), height: std::mem::take(&mut canvas.height) };
        for (_, s) in &strokes {
            // Strokes may spill a little past the figure, so its outline is painted, not cut out.
            under.lay(s, |i| 0.18 + 0.82 * person[i]);
        }
        canvas = under;
    }

    // Give back the drawing of the face, then light the paint from the upper left.
    let fine = box_blur(&light, w, h, (long / 160.0) as usize + 1);
    let weave = (long / 650.0).max(2.0);
    let step = (long / 900.0).round().max(1.0) as usize;
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let m = person[i];
            let edge = (light[i] - fine[i]) * likeness * 1.25 * m;
            let dark_line = (-(light[i] - fine[i]) - 0.04).max(0.0) * likeness * 2.0 * m;
            let mut c = canvas.colour[i].map(|v| (v + edge) * (1.0 - dark_line.min(0.6)));
            let from = y.saturating_sub(step) * w + x.saturating_sub(step);
            let to = (y + step).min(h - 1) * w + (x + step).min(w - 1);
            let slope = (canvas.height[to] - canvas.height[from]).clamp(-0.8, 0.8);
            let cloth = noise(x as f32 / weave, y as f32 / weave, 99) - 0.5;
            let lit = -slope * thickness * (0.12 + 0.12 * m) + cloth * 0.045;
            let gloss = (-slope - 0.15).max(0.0) * thickness * 0.35 * m;
            c = c.map(|v| (v + lit).clamp(0.0, 1.0));
            c = c.map(|v| v + (1.0 - v) * gloss);
            [c[0], c[1], c[2], px[i][3]]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A warm disc on a plain grey backdrop.
    fn portrait() -> Vec<[f32; 4]> {
        (0..96 * 96)
            .map(|i| {
                let (x, y) = ((i % 96) as f32 - 48.0, (i / 96) as f32 - 48.0);
                if x.hypot(y) < 28.0 { [0.5, 0.3, 0.2, 1.0] } else { [0.6, 0.6, 0.6, 1.0] }
            })
            .collect()
    }

    #[test]
    fn repeats_for_a_seed_keeps_alpha_and_repaints_figure_and_backdrop() {
        let px = portrait();
        let out = knife_portrait(&px, 96, 96, None, KnifeLook::default());
        assert_eq!(out, knife_portrait(&px, 96, 96, None, KnifeLook::default()));
        assert!(out.iter().zip(&px).all(|(a, b)| a[3] == b[3]));
        assert!((out[2 * 96 + 2][1] - 0.6).abs() > 0.05, "the backdrop is painted");
        assert!((out[48 * 96 + 48][0] - 0.5).abs() + (out[48 * 96 + 48][2] - 0.2).abs() > 0.01);
    }
}
