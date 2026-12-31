//! Auto Knife Portrait: repaints a flattened picture as a bold palette-knife portrait. The person is
//! laid in with short flat strokes of broken colour that keep the light and shadow of the original,
//! the paint is lit as thick impasto, and the backdrop becomes pale vertical streaks.

use rayon::prelude::*;

/// The kind of paint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintStyle {
    /// Flat, ragged pulls of a palette knife.
    #[default]
    Knife,
    /// Fat, raised, bristly dabs.
    Impasto,
    /// Thin, smooth, soft-edged paint with finer detail and calmer colour.
    Acrylic,
}

/// The paints on the knife. Each stroke keeps the light of the picture and takes its hue from here.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Palette {
    #[default]
    Bright,
    Warm,
    Cool,
    Earth,
    /// Three paints of the person's own choosing.
    Custom([[f32; 3]; 3]),
}

impl Palette {
    /// One paint for this light; `pick` is 0..1.
    fn paint(self, value: f32, pick: f32) -> Rgb {
        let paints: [Rgb; 3] = match self {
            Self::Bright => return paint_for(value, pick),
            Self::Warm => [[0.86, 0.16, 0.10], [0.98, 0.52, 0.06], [0.96, 0.78, 0.18]],
            Self::Cool => [[0.10, 0.24, 0.66], [0.04, 0.55, 0.62], [0.52, 0.28, 0.70]],
            Self::Earth => [[0.45, 0.20, 0.08], [0.72, 0.45, 0.18], [0.36, 0.38, 0.20]],
            Self::Custom(c) => c,
        };
        paints[((pick * 3.0) as usize).min(2)]
    }
}

/// How one kind of paint behaves. Every value but `soft` and `dry` is a multiplier.
#[derive(Clone, Copy)]
struct Medium {
    wide: f32,
    long: f32,
    ragged: f32,
    hair: f32,
    /// Edge softness as a share of the stroke's half width; 0 is a one-pixel clean edge.
    soft: f32,
    dry: bool,
    height: f32,
    relief: f32,
    gloss: f32,
    colour: f32,
    size: f32,
    need: f32,
}

impl PaintStyle {
    fn medium(self) -> Medium {
        let knife = Medium { wide: 1.0, long: 1.0, ragged: 1.0, hair: 0.09, soft: 0.0, dry: true, height: 1.0, relief: 1.0, gloss: 1.0, colour: 1.0, size: 1.0, need: 1.0 };
        match self {
            Self::Knife => knife,
            Self::Impasto => Medium { size: 1.6, wide: 1.3, long: 0.75, ragged: 0.7, hair: 0.17, dry: false, height: 2.2, relief: 2.0, gloss: 1.6, colour: 0.85, ..knife },
            Self::Acrylic => Medium { long: 1.15, ragged: 0.3, hair: 0.035, soft: 0.45, dry: false, height: 0.4, relief: 0.35, gloss: 0.0, colour: 0.4, size: 0.7, need: 0.6, ..knife },
        }
    }
}

/// The person's choices; the numbers are each 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnifeLook {
    pub style: PaintStyle,
    pub palette: Palette,
    /// 0..1: how far the lights and darks are pushed apart.
    pub contrast: f32,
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
        Self { style: PaintStyle::Knife, palette: Palette::Bright, contrast: 0.5, size: 0.6, colour: 0.75, thickness: 0.65, likeness: 0.65, background: 1.0, seed: 7 }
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

/// What goes on the background layer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Backdrop {
    /// Big loose strokes in many colours from the palette.
    #[default]
    Multi,
    /// Pale upright streaks.
    Streaks,
    /// Strokes of one chosen colour.
    Colour([f32; 3]),
    /// The photograph's own background, painted.
    Original,
    /// No background layer.
    None,
}

/// The person cut out on their own, and the background (if any) painted whole behind them, so that
/// each can go on its own layer. `person` is a selection; without one the person is looked for.
pub fn knife_layers(px: &[[f32; 4]], w: usize, h: usize, person: Option<&[f32]>, look: KnifeLook, backdrop: Backdrop) -> (Vec<[f32; 4]>, Option<Vec<[f32; 4]>>) {
    if w == 0 || h == 0 || px.len() != w * h {
        return (px.to_vec(), None);
    }
    let mask: Vec<f32> = match person.filter(|m| m.len() == w * h) {
        Some(m) => m.to_vec(),
        None => {
            let src: Vec<Rgb> = px.iter().map(|p| [0, 1, 2].map(|k| p[k] * p[3] + 1.0 - p[3])).collect();
            find_person(&src, w, h)
        }
    };
    let mut figure = knife_portrait(px, w, h, Some(&mask), KnifeLook { background: 0.0, ..look });
    for (p, m) in figure.iter_mut().zip(&mask) {
        p[3] *= m.clamp(0.0, 1.0);
    }
    let flat = |c: [f32; 3]| vec![[c[0], c[1], c[2], 1.0]; w * h];
    let everywhere = |v: f32| vec![v; w * h];
    let plain = KnifeLook { likeness: 0.0, background: 0.0, ..look };
    let ground = match backdrop {
        Backdrop::None => None,
        Backdrop::Multi => Some(multi_ground(w, h, look)),
        Backdrop::Streaks => Some(knife_portrait(&flat([0.66, 0.86, 0.82]), w, h, Some(&everywhere(0.0)), KnifeLook { background: 1.0, ..look })),
        Backdrop::Colour(c) => Some(knife_portrait(&flat(c), w, h, Some(&everywhere(1.0)), KnifeLook { colour: 0.0, ..plain })),
        Backdrop::Original => {
            // Cover the person with the backdrop's average colour, so no second face hides behind them.
            let (mut sum, mut n) = ([0.0f64; 3], 0.0f64);
            for (p, _) in px.iter().zip(&mask).filter(|(_, m)| **m < 0.5) {
                sum = [0, 1, 2].map(|k| sum[k] + f64::from(p[k]));
                n += 1.0;
            }
            let mean = if n > 0.0 { sum.map(|v| (v / n) as f32) } else { [0.5; 3] };
            let behind: Vec<[f32; 4]> = px.iter().zip(&mask).map(|(p, m)| {
                let c = mix([p[0], p[1], p[2]], mean, *m);
                [c[0], c[1], c[2], 1.0]
            }).collect();
            Some(knife_portrait(&behind, w, h, Some(&everywhere(1.0)), plain))
        }
    };
    (figure, ground)
}

/// A whole canvas of broad knife strokes in the palette's colours.
fn multi_ground(w: usize, h: usize, look: KnifeLook) -> Vec<[f32; 4]> {
    let long = w.max(h) as f32;
    let seed = look.seed ^ 0xB6;
    let paint = |key: i64, k: u32| {
        let value = 0.22 + unit(key, i64::from(k), seed) * 0.56;
        let c = look.palette.paint(value, unit(key, i64::from(k + 1), seed));
        // Softened towards grey so the face stays in front.
        let c = at_light(c, value);
        mix(c, [lum(c); 3], 0.25)
    };
    let mut canvas = Canvas { w, h, colour: vec![paint(0, 20); w * h], height: vec![0.0; w * h] };
    let medium = look.style.medium();
    for (pass, wide) in [long * 0.05, long * 0.028].into_iter().enumerate() {
        let count = ((w * h) as f32 / (wide * wide * if pass == 0 { 1.6 } else { 5.0 })).ceil() as i64;
        for n in 0..count {
            let key = n + pass as i64 * 1_000_003;
            let r = |k: u32| unit(key, i64::from(k), seed);
            let s = Stroke { x: r(1) * w as f32, y: r(2) * h as f32, angle: std::f32::consts::FRAC_PI_2 + (r(3) - 0.5) * 1.3,
                half_long: wide * (1.5 + r(4) * 2.5), half_wide: wide * (0.35 + r(5) * 0.45), colour: paint(key, 6), second: paint(key, 8), id: key };
            canvas.lay(&s, medium, |_| 0.93);
        }
    }
    let step = (long / 900.0).round().max(1.0) as usize;
    (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let slope = (canvas.height[(y + step).min(h - 1) * w + (x + step).min(w - 1)] - canvas.height[y.saturating_sub(step) * w + x.saturating_sub(step)]).clamp(-0.8, 0.8);
            let lit = -slope * look.thickness.clamp(0.0, 1.0) * medium.relief * 0.2;
            let c = canvas.colour[i].map(|v| (v + lit).clamp(0.0, 1.0));
            [c[0], c[1], c[2], 1.0]
        })
        .collect()
}

/// The person, 0..1, found by flooding a plain backdrop inwards from the top and upper sides.
/// A flood that reaches into the middle of the picture has leaked into the person (dark skin on a
/// dark backdrop), so it is retried more strictly; failing that, everything counts as the person.
fn find_person(src: &[Rgb], w: usize, h: usize) -> Vec<f32> {
    for (near, far) in [(0.09, 0.34), (0.05, 0.18)] {
        let back = flood_backdrop(src, w, h, near, far);
        let share = back.iter().filter(|b| **b).count() as f32 / (w * h) as f32;
        let (mut middle, mut leaked) = (0u32, 0u32);
        for y in h / 5..h * 7 / 10 {
            for x in w * 3 / 10..w * 7 / 10 {
                middle += 1;
                leaked += u32::from(back[y * w + x]);
            }
        }
        // A dark backdrop cannot be told from dark hair or skin by colour, so it is left to a selection.
        let dark = src.iter().zip(&back).filter(|(_, b)| **b).map(|(c, _)| lum(*c)).sum::<f32>() / back.iter().filter(|b| **b).count().max(1) as f32;
        if dark > 0.22 && (0.08..=0.88).contains(&share) && leaked as f32 <= middle as f32 * 0.12 {
            let mask: Vec<f32> = back.iter().map(|b| if *b { 0.0 } else { 1.0 }).collect();
            return box_blur(&mask, w, h, (w.min(h) / 300).max(1));
        }
    }
    vec![1.0; w * h]
}

/// Pixels joined to the top or upper sides by small steps (`near`) that stay close to where they began (`far`).
fn flood_backdrop(src: &[Rgb], w: usize, h: usize, near: f32, far: f32) -> Vec<bool> {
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
        let next = [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)];
        for j in next.into_iter().flatten() {
            if !back[j] && dist(src[j], src[i]) < near && dist(src[j], start) < far {
                back[j] = true;
                stack.push((j, start));
            }
        }
    }
    back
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
    fn lay(&mut self, s: &Stroke, m: Medium, keep: impl Fn(usize) -> f32) {
        let (sin, cos) = s.angle.sin_cos();
        let reach = s.half_long + s.half_wide;
        let range = |c: f32, max: usize| (c - reach).max(0.0) as usize..((c + reach).max(0.0) as usize + 1).min(max);
        let seed = s.id as u32;
        for y in range(s.y, self.h) {
            for x in range(s.x, self.w) {
                let (dx, dy) = (x as f32 - s.x, y as f32 - s.y);
                let u = (dx * cos + dy * sin) / s.half_long;
                let v = (dy * cos - dx * sin) / s.half_wide;
                if u.abs() > 1.3 || v.abs() > 1.3 {
                    continue;
                }
                let ragged = noise(v * 4.0, u * 2.0, seed) - 0.5;
                // Distance inside the ragged edge, in pixels, gives a clean anti-aliased rim.
                let end = (0.92 + ragged * 0.4 * m.ragged - u.abs()) * s.half_long;
                let side = (0.88 + (noise(u * 6.0, v, seed ^ 9) - 0.5) * 0.3 * m.ragged - v.abs()) * s.half_wide;
                let cover = (end.min(side) / (s.half_wide * m.soft).max(1.0) + 0.5).clamp(0.0, 1.0);
                if cover <= 0.0 {
                    continue;
                }
                let hair = noise(v * 6.0 + 11.0, u * 0.8, seed ^ 5) - 0.5;
                // The knife runs dry towards the end of the pull.
                if m.dry && u > 0.45 && hair + 0.5 < (u - 0.45) * 0.9 {
                    continue;
                }
                let i = y * self.w + x;
                let alpha = keep(i) * cover;
                if alpha <= 0.02 {
                    continue;
                }
                let second = ((v + hair * 1.4 - 0.25) * 2.5).clamp(0.0, 1.0);
                let c = mix(s.colour, s.second, second).map(|c| (c + hair * m.hair).clamp(0.0, 1.0));
                self.colour[i] = mix(self.colour[i], c, alpha);
                let ridge = (0.55 + hair * 0.5 + (v.clamp(0.0, 1.0)).powi(4) * 0.9 + (u.clamp(0.0, 1.0)).powi(6) * 0.6) * m.height;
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
    let KnifeLook { style, palette, contrast, size, colour, thickness, likeness, background, seed } = look;
    let medium = style.medium();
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
    let push = contrast.clamp(0.0, 1.0);
    let tone = |l: f32| {
        let t = ((l - lo) / span).clamp(0.0, 1.0);
        mix([t; 3], [t * t * (3.0 - 2.0 * t); 3], push)[0] * 0.9 + 0.04
    };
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
            canvas.lay(&s, medium, |i| (1.0 - person[i]) * background * 0.82);
        }
    }

    // The figure: broad pulls first, then smaller ones, the smallest only where there is detail.
    let base = long * (0.008 + 0.022 * size) * medium.size;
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
                if detail < need * medium.need {
                    continue;
                }
                let far = b * 2.0;
                let gx = form[at(x + far, y)] - form[at(x - far, y)];
                let gy = form[at(x, y + far)] - form[at(x, y - far)];
                // Along the contour where there is one; otherwise a slowly turning hand.
                let angle = if gx.hypot(gy) > 0.04 { gx.atan2(-gy) } else { noise(x / (long * 0.12), y / (long * 0.12), seed ^ 3) * 3.6 - 0.6 };
                let own = src[here];
                let mut value = tone(light[here]);
                if pass < 2 {
                    // Broad strokes sit in a few clear planes of light, as a knife lays them.
                    value += ((value * 6.0).round() / 6.0 - value) * 0.7;
                }
                // Neighbouring strokes share a paint in loose patches, with strays among them.
                let patch = noise(x / (base * 4.5), y / (base * 4.5), seed ^ 21);
                let pick = if r(3) < 0.3 { r(4) } else { ((patch - 0.2) * 1.7).clamp(0.0, 0.999) };
                let paint = at_light(palette.paint(value, pick), (value + (r(5) - 0.5) * 0.14).clamp(0.02, 0.97));
                let grey = lum(own);
                let true_colour = at_light(own.map(|v| (grey + (v - grey) * 1.45).clamp(0.0, 1.0)), value);
                // Small strokes over eyes and lips stay closer to the picture.
                let amount = colour * medium.colour * if pass >= 2 { 1.0 - likeness * 0.55 } else { 1.0 };
                let c = mix(true_colour, paint, amount);
                let second = mix(true_colour, at_light(palette.paint(value, r(6)), value), amount);
                strokes.push((r(7), Stroke { x, y, angle: angle + (r(8) - 0.5) * 0.35, half_long: b * (1.0 + r(9) * if pass < 2 { 2.0 } else { 1.0 }) * medium.long, half_wide: b * (0.42 + r(10) * 0.3) * medium.wide, colour: c, second, id: key }));
            }
        }
        strokes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut under = Canvas { w, h, colour: std::mem::take(&mut canvas.colour), height: std::mem::take(&mut canvas.height) };
        for (_, s) in &strokes {
            // Strokes may spill a little past the figure, so its outline is painted, not cut out.
            under.lay(s, medium, |i| 0.18 + 0.82 * person[i]);
        }
        canvas = under;
    }

    // Give back the drawing of the face, then light the paint from the upper left.
    let fine = box_blur(&light, w, h, (long / 160.0) as usize + 1);
    let weave = (long / 650.0).max(2.0);
    // Where the picture has sharp drawing (eyes, teeth, lips) it is laid back over the strokes.
    let near = box_blur(&light, w, h, (long / 90.0) as usize + 1);
    let busy: Vec<f32> = light.iter().zip(&near).map(|(a, b)| (a - b).abs()).collect();
    let busy = box_blur(&busy, w, h, (long / 120.0) as usize + 1);
    let step = (long / 900.0).round().max(1.0) as usize;
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let m = person[i];
            let edge = (light[i] - fine[i]) * likeness * 1.25 * m;
            let dark_line = (-(light[i] - fine[i]) - 0.04).max(0.0) * likeness * 2.0 * m;
            let mut c = canvas.colour[i].map(|v| (v + edge) * (1.0 - dark_line.min(0.6)));
            let clear = ((busy[i] - 0.055) * 11.0).clamp(0.0, 1.0) * likeness * 0.8 * m;
            if clear > 0.0 {
                let grey = lum(src[i]);
                let drawn = at_light(src[i].map(|v| (grey + (v - grey) * 1.3).clamp(0.0, 1.0)), tone(light[i]));
                c = mix(c, drawn, clear);
            }
            let from = y.saturating_sub(step) * w + x.saturating_sub(step);
            let to = (y + step).min(h - 1) * w + (x + step).min(w - 1);
            let slope = (canvas.height[to] - canvas.height[from]).clamp(-0.8, 0.8);
            let cloth = noise(x as f32 / weave, y as f32 / weave, 99) - 0.5;
            let lit = -slope * thickness * medium.relief * (0.12 + 0.12 * m) + cloth * 0.045;
            let gloss = (-slope - 0.15).max(0.0) * thickness * medium.gloss * 0.35 * m;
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
    fn a_dark_person_on_a_dark_backdrop_is_not_taken_for_backdrop() {
        // Skin barely brighter than the backdrop, fading into it, as in a low-light photograph.
        let src: Vec<Rgb> = (0..96 * 96)
            .map(|i| {
                let (x, y) = ((i % 96) as f32 - 48.0, (i / 96) as f32 - 48.0);
                let t = ((34.0 - x.hypot(y)) / 20.0).clamp(0.0, 1.0);
                mix([0.08, 0.07, 0.07], [0.22, 0.12, 0.09], t)
            })
            .collect();
        assert!(find_person(&src, 96, 96)[48 * 96 + 48] > 0.99);
    }

    #[test]
    fn each_style_paints_differently() {
        let px = portrait();
        let [a, b, c] = [PaintStyle::Knife, PaintStyle::Impasto, PaintStyle::Acrylic].map(|style| knife_portrait(&px, 96, 96, None, KnifeLook { style, ..KnifeLook::default() }));
        assert!(a != b && b != c && a != c);
    }

    #[test]
    fn layers_separate_the_person_from_the_background() {
        let px = portrait();
        let mask: Vec<f32> = (0..96 * 96).map(|i| f32::from(u8::from(i % 96 < 48))).collect();
        for backdrop in [Backdrop::Multi, Backdrop::Streaks, Backdrop::Colour([0.1, 0.2, 0.8]), Backdrop::Original] {
            let (figure, ground) = knife_layers(&px, 96, 96, Some(&mask), KnifeLook::default(), backdrop);
            assert!(figure[10].get(3).is_some_and(|a| *a > 0.99) && figure[90][3] == 0.0);
            assert!(ground.is_some_and(|g| g.iter().all(|p| p[3] > 0.99)));
        }
        assert!(knife_layers(&px, 96, 96, Some(&mask), KnifeLook::default(), Backdrop::None).1.is_none());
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
