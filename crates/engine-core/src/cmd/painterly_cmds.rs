//! Painterly Finish: repaints the active picture as visible oil strokes on a new layer.
//! Works from the picture's own pixels; strokes follow forms, small ones only where there is detail.
use labsgraphics_doc::{Layer, LayerContent, LayerMask};
use labsgraphics_geom::Rect;
use labsgraphics_raster::{Surface, from_rgba_into, to_rgba};
use serde_json::{Value, json};
use crate::commands::CommandSpec;
use crate::{EngineError, Result, Session};

pub const APPLY: &str = "layer.painterlyFinish";

#[derive(Clone, Copy, Debug)]
pub struct Finish { pub size: f32, pub detail: f32, pub bristle: f32, pub colour: f32, pub accents: f32, pub thickness: f32, pub canvas: f32, pub smooth: f32, pub speckle: f32, pub warmth: f32, pub gloss: f32, pub loose: f32, pub depth: f32, pub knife: f32, pub seed: u32 }

/// Named starting points: size, detail, bristle, colour, accents, thickness, canvas, smoothness,
/// speckle, warmth, gloss, loose brushwork, shadow depth, knife.
pub const LOOKS: [(&str, [f32; 14]); 6] = [
    ("Smooth skin", [0.35, 0.9, 0.35, 0.45, 0.1, 0.25, 0.25, 0.9, 0.0, 0.15, 0.25, 0.0, 0.0, 0.0]),
    ("Textured oil", [0.18, 0.95, 0.45, 0.6, 0.15, 0.4, 0.75, 0.55, 0.8, 0.75, 0.7, 0.0, 0.0, 0.0]),
    ("Rough bristle", [0.6, 0.55, 0.85, 0.5, 0.3, 0.6, 0.3, 0.35, 0.15, 0.2, 0.2, 0.0, 0.0, 0.0]),
    ("Multicolour", [0.45, 0.7, 0.6, 0.8, 0.85, 0.4, 0.25, 0.55, 0.3, 0.2, 0.3, 0.0, 0.0, 0.0]),
    ("Classic portrait", [0.6, 0.8, 0.7, 0.3, 0.12, 0.65, 0.7, 0.55, 0.05, 0.25, 0.45, 0.9, 0.55, 0.3]),
    ("Thick knife", [0.7, 0.7, 0.8, 0.7, 0.8, 1.0, 0.15, 0.4, 0.0, 0.15, 0.3, 0.9, 0.3, 1.0]),
];

impl Finish {
    pub fn look(i: usize) -> Self {
        let [size, detail, bristle, colour, accents, thickness, canvas, smooth, speckle, warmth, gloss, loose, depth, knife] = LOOKS[i.min(5)].1;
        Finish { size, detail, bristle, colour, accents, thickness, canvas, smooth, speckle, warmth, gloss, loose, depth, knife, seed: 7 }
    }
    pub fn from_json(p: &Value) -> Self {
        let mut l = Finish::look(p["look"].as_u64().unwrap_or(0) as usize);
        for (k, v) in [("size", &mut l.size), ("detail", &mut l.detail), ("bristle", &mut l.bristle), ("colour", &mut l.colour), ("accents", &mut l.accents), ("thickness", &mut l.thickness), ("canvas", &mut l.canvas), ("smooth", &mut l.smooth), ("speckle", &mut l.speckle), ("warmth", &mut l.warmth), ("gloss", &mut l.gloss), ("loose", &mut l.loose), ("depth", &mut l.depth), ("knife", &mut l.knife)] {
            if let Some(n) = p[k].as_f64() { *v = (n as f32).clamp(0.0, 1.0); }
        }
        l.seed = p["seed"].as_u64().unwrap_or(7) as u32;
        l
    }
    pub fn to_json(&self) -> Value {
        json!({"size": self.size, "detail": self.detail, "bristle": self.bristle, "colour": self.colour, "accents": self.accents, "thickness": self.thickness, "canvas": self.canvas, "smooth": self.smooth, "speckle": self.speckle, "warmth": self.warmth, "gloss": self.gloss, "loose": self.loose, "depth": self.depth, "knife": self.knife, "seed": self.seed})
    }
}

fn unit(a: u64, b: u64) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 31;
    h = h.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    (h >> 40) as f32 / 16_777_216.0
}

fn noise(x: f32, y: f32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (a, b) = (x - i, y - j);
    let at = |dx: f32, dy: f32| unit((i + dx) as i64 as u64, (j + dy) as i64 as u64);
    let top = at(0.0, 0.0) + (at(1.0, 0.0) - at(0.0, 0.0)) * a;
    let bot = at(0.0, 1.0) + (at(1.0, 1.0) - at(0.0, 1.0)) * a;
    top + (bot - top) * b
}

struct Source { px: Vec<[u8; 3]>, w: usize, h: usize }
impl Source {
    fn at(&self, x: f32, y: f32) -> [f32; 3] {
        let x = (x.max(0.0) as usize).min(self.w - 1);
        let y = (y.max(0.0) as usize).min(self.h - 1);
        self.px[y * self.w + x].map(|v| f32::from(v) / 255.0)
    }
    fn light(&self, x: f32, y: f32) -> f32 { let c = self.at(x, y); c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11 }
}

struct Stroke { cx: f32, cy: f32, co: f32, s: f32, hl: f32, hb: f32, col: [f32; 3], under: [f32; 3], other: [f32; 3], id: f32 }

fn plan(f: &Finish, src: &Source) -> Vec<Stroke> {
    let long = src.w.max(src.h) as f32;
    let base = long * (0.006 + 0.022 * f.size);
    let mut all = Vec::new();
    // (width factor, smallest local contrast that earns a stroke at this size)
    let passes = [(2.2f32, 0.0f32), (1.0, 0.025), (0.45, 0.11 - 0.08 * f.detail), (0.2, 0.2 - 0.14 * f.detail)];
    for (pass, (factor, need)) in passes.into_iter().enumerate() {
        let b = (base * factor * (1.0 + f.knife * if pass < 2 { 1.1 } else { 0.0 })).max(1.5);
        let step = b * 0.8;
        let mut layer = Vec::new();
        let (nx, ny) = ((src.w as f32 / step).ceil() as u64, (src.h as f32 / step).ceil() as u64);
        for j in 0..ny {
            for i in 0..nx {
                let key = (u64::from(f.seed) << 40) ^ ((pass as u64) << 36) ^ (j << 18) ^ i;
                let r = |n: u64| unit(key, n);
                let cx = (i as f32 + r(1)) * step;
                let cy = (j as f32 + r(2)) * step;
                let gx = src.light(cx + b, cy) - src.light(cx - b, cy);
                let gy = src.light(cx, cy + b) - src.light(cx, cy - b);
                let edge = gx.hypot(gy);
                let wide = b * 3.0;
                let (fx, fy) = (src.light(cx + wide, cy) - src.light(cx - wide, cy), src.light(cx, cy + wide) - src.light(cx, cy - wide));
                if edge < need + f.knife * if pass >= 2 { 0.14 } else { 0.0 } { continue; }
                // Along the form where there is an edge; a loose shared direction elsewhere.
                let angle = if fx.hypot(fy) > 0.05 { fx.atan2(-fy) } else { noise(cx / (long * 0.2), cy / (long * 0.2)) * 3.0 };
                let angle = angle + (r(3) - 0.5) * 0.2;
                let c = src.at(cx, cy);
                let grey = c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11;
                let mut col = c.map(|v| grey + (v - grey) * (1.0 + f.colour * 0.9) + (r(4) - 0.5) * 0.025);
                // Colour accents: warm reds, pinks, ochres and blues laid into mid and shadow tones.
                let region = noise(cx / (base * 6.0) + 31.0, cy / (base * 6.0));
                if (pass == 1 || pass == 2) && r(5) < 0.8 && region < f.accents * 0.45 && grey > 0.08 && grey < 0.75 {
                    const ACCENTS: [[f32; 3]; 4] = [[0.85, 0.12, 0.08], [0.82, 0.2, 0.5], [0.95, 0.52, 0.1], [0.1, 0.35, 0.75]];
                    let a = ACCENTS[(noise(cx / (base * 11.0), cy / (base * 11.0)) * 6.0) as usize % 4];
                    let keep = (grey * 1.6 + 0.15).min(1.0);
                    col = std::array::from_fn(|k| col[k] + (a[k] * keep - col[k]) * f.accents * 0.45);
                }
                let (s, co) = angle.sin_cos();
                let hb = b * (0.4 + r(6) * 0.25) * (1.0 + f.knife * if pass < 2 { 0.9 } else { 0.2 });
                let k = f.knife;
                if pass < 2 && r(10) < f.accents * k { col = hue(col, noise(cx / (base * 7.0), cy / (base * 7.0)) * 0.85 + r(11) * 0.15, 0.55 * k); }
                let other = hue(col, r(12), 0.35 * k);
                let long_side = hb * (2.8 + r(8) * 2.6) * (1.0 - k * 0.4);
                layer.push((unit(key, 7), Stroke { cx, cy, co, s, hl: long_side, hb, col, other, under: c, id: r(9) * 900.0 }));
            }
        }
        layer.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.extend(layer.into_iter().map(|(_, s)| s));
        if pass == 0 && f.loose > 0.0 {
            all.extend(broad(f, src, base));
        }
    }
    all
}

/// Automatic smudge: blends each pixel along the form, taking only colours close to it, so
/// skin and cloth turn smooth while edges stay sharp.
fn smudged(f: &Finish, src: &Source, x: f32, y: f32) -> [f32; 3] {
    let c = src.at(x, y);
    if f.smooth <= 0.0 {
        return c;
    }
    let long = src.w.max(src.h) as f32;
    let step = (long * 0.0022 * (0.4 + f.smooth)).max(1.0);
    // Direction from a wide neighbourhood, held over small cells so the drag reads as one stroke.
    let (cx, cy, wide) = (x, y, step * 5.0);
    let gx = src.light(cx + wide, cy) - src.light(cx - wide, cy);
    let gy = src.light(cx, cy + wide) - src.light(cx, cy - wide);
    let angle = if gx.hypot(gy) > 0.03 { gx.atan2(-gy) } else { noise(x / (long * 0.08), y / (long * 0.08)) * 4.0 };
    let (s, co) = angle.sin_cos();
    let mut sum = c;
    let mut total = 1.0f32;
    for i in 1..=6 {
        let along = i as f32 * step;
        for (dx, dy) in [(co * along, s * along), (-co * along, -s * along), (-s * along * 0.45, co * along * 0.45), (s * along * 0.45, -co * along * 0.45)] {
            let q = src.at(x + dx, y + dy);
            let far = (q[0] - c[0]).abs() + (q[1] - c[1]).abs() + (q[2] - c[2]).abs();
            let weight = (1.0 - far / 0.36).max(0.0);
            for k in 0..3 { sum[k] += q[k] * weight; }
            total += weight;
        }
    }
    sum.map(|v| v / total)
}

/// The finishing touches of a textured oil portrait: flecks of broken colour, warm mid tones and
/// wet-looking highlights. `calm` (0..1) holds the flecks back on fine detail such as eyes.
fn glaze(f: &Finish, long: f32, x: f32, y: f32, mut c: [f32; 3], calm: f32) -> [f32; 3] {
    let lum = c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11;
    let mid = (lum * (1.0 - lum) * 4.0).clamp(0.0, 1.0);
    // Warmth reaches into the shadows too, turning cool skin tones toward sienna and orange.
    let warm = f.warmth * (lum * 4.0).min(1.0) * (1.0 - lum * lum);
    c = [c[0] * (1.0 + 0.75 * warm) + 0.05 * warm, c[1] * (1.0 + 0.1 * warm), c[2] * (1.0 - 0.45 * warm)];
    // Flecks belong on warm paint (skin, earth), much less on blues, purples and greens.
    let flesh = ((c[0] - c[2]) * 7.0).clamp(0.15, 1.0) * ((c[0] - c[1]) * 9.0).clamp(0.3, 1.0);
    if f.speckle > 0.0 {
        // Pink light, orange, deep red, olive: each a change to the colour underneath.
        const FLECKS: [[f32; 3]; 4] = [[1.45, 1.28, 1.2], [1.35, 1.0, 0.65], [0.95, 0.6, 0.55], [0.95, 1.08, 0.7]];
        for (scale, salt) in [(0.011f32, 11u64), (0.0065, 23), (0.0035, 37)] {
            let cell = (long * scale).max(2.0);
            // A little wobble so the flecks are torn dabs, not round dots.
            let (wx, wy) = (x / cell + noise(x / cell * 2.3, y / cell * 2.3) * 0.7, y / cell + noise(y / cell * 2.3, x / cell * 2.3) * 0.7);
            let (i, j) = (wx.floor(), wy.floor());
            let key = ((i as i64 as u64) << 24) ^ (j as i64 as u64) ^ (salt << 48) ^ u64::from(f.seed);
            if unit(key, 1) > 0.55 {
                continue;
            }
            let d = (wx - i - 0.3 - 0.4 * unit(key, 2)).hypot(wy - j - 0.3 - 0.4 * unit(key, 3));
            let cover = ((0.55 - d) * 2.2).clamp(0.0, 1.0) * f.speckle * (0.35 + 0.65 * mid) * (1.0 - calm) * flesh * 0.45;
            let tint = FLECKS[(unit(key, 4) * 3.99) as usize];
            for k in 0..3 { c[k] += (c[k] * tint[k] - c[k]) * cover; }
        }
    }
    if f.depth > 0.0 {
        let shade = (1.0 - lum / 0.65).max(0.0);
        let k = 1.0 - f.depth * 0.45 * shade;
        c = c.map(|v| v * k);
    }
    let shine = ((lum - 0.42) * 2.6).clamp(0.0, 1.0);
    let glint = noise(x / (long * 0.004).max(1.5), y / (long * 0.004).max(1.5));
    let lift = f.gloss * shine * shine * (0.08 + 0.3 * (glint - 0.55).max(0.0) * 2.0);
    c.map(|v| v + (1.0 - v).max(0.0) * lift)
}

/// Large flat-brush strokes where the picture is quiet, each a shade lighter or darker, so a plain
/// background becomes visibly painted. Busy areas are left to the finer passes.
fn broad(f: &Finish, src: &Source, base: f32) -> Vec<Stroke> {
    let b = base * (1.5 + f.loose * 2.0);
    let step = b * 0.7;
    let mut out = Vec::new();
    for j in 0..(src.h as f32 / step).ceil() as u64 {
        for i in 0..(src.w as f32 / step).ceil() as u64 {
            let key = (u64::from(f.seed) << 40) ^ (9 << 36) ^ (j << 18) ^ i;
            let r = |n: u64| unit(key, n);
            let (cx, cy) = ((i as f32 + r(1)) * step, (j as f32 + r(2)) * step);
            let c = src.at(cx, cy);
            let under = src.light(cx, cy);
            let busy = [(-b, 0.0), (b, 0.0), (0.0, -b), (0.0, b)].iter().map(|&(dx, dy)| (src.light(cx + dx, cy + dy) - under).abs()).fold(0.0f32, f32::max);
            if busy > 0.09 { continue; }
            let shade = 1.0 + (r(4) - 0.5) * 0.45 * f.loose * (1.0 - f.knife * 0.5);
            let tilt = (r(5) - 0.5) * 0.16 * f.loose;
            let mut col = [c[0] * shade + tilt, c[1] * shade, c[2] * shade - tilt];
            if f.knife > 0.0 { col = hue(col, noise(cx / (base * 14.0), cy / (base * 14.0)) * 0.8 + r(11) * 0.2, 0.3 * f.knife * f.accents); }
            // Knife backgrounds stay muted and cool, so the figure comes forward.
            if f.knife > 0.0 {
                let grey = col[0] * 0.3 + col[1] * 0.59 + col[2] * 0.11;
                let cool = [grey * 0.96, grey * 0.96, grey * 1.12];
                col = std::array::from_fn(|k| col[k] + (cool[k] - col[k]) * f.knife * 0.45);
            }
            let other = hue(col, r(12), 0.3 * f.knife);
            let angle: f32 = if r(3) < 0.6 { 0.9 } else { -0.6 } + (r(6) - 0.5) * 0.8;
            let (s, co) = angle.sin_cos();
            let hb = b * (0.3 + r(7) * 0.3);
            out.push((r(8), Stroke { cx, cy, co, s, hl: hb * (2.0 + r(9) * 2.0), hb, col, other, under: c, id: r(10) * 900.0 }));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.into_iter().map(|(_, s)| s).collect()
}

/// Another hue at the same lightness, so colour can run wild while the form still reads.
fn hue(c: [f32; 3], pick: f32, amount: f32) -> [f32; 3] {
    const LIGHT: [[f32; 3]; 3] = [[0.86, 0.62, 0.14], [0.92, 0.45, 0.2], [0.66, 0.55, 0.75]];
    const MIDDLE: [[f32; 3]; 3] = [[0.82, 0.2, 0.1], [0.9, 0.48, 0.1], [0.55, 0.3, 0.68]];
    const SHADE: [[f32; 3]; 3] = [[0.45, 0.2, 0.55], [0.1, 0.3, 0.7], [0.55, 0.12, 0.16]];
    let value = |q: [f32; 3]| q[0] * 0.3 + q[1] * 0.59 + q[2] * 0.11;
    let light = value(c);
    let set = if light > 0.55 { LIGHT } else if light > 0.24 { MIDDLE } else { SHADE };
    let p = set[((pick * 2.99) as usize).min(2)];
    let rich = c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
    let amount = amount * (1.0 - rich * 1.6).clamp(0.15, 1.0);
    let gain = (light * 1.15 + 0.04) / value(p);
    std::array::from_fn(|k| c[k] + ((p[k] * gain).min(1.0) - c[k]) * amount)
}

/// Paints rows `y0..y1`, so memory follows the band and not the canvas.
fn rows(f: &Finish, src: &Source, strokes: &[Stroke], y0: usize, y1: usize) -> Vec<[f32; 3]> {
    let w = src.w;
    let (top, bottom) = (y0.saturating_sub(1), y1);
    let base: Vec<[f32; 3]> = (top * w..bottom * w).map(|k| smudged(f, src, (k % w) as f32, (k / w) as f32)).collect();
    let boost = 1.0 + f.colour * 0.5;
    let mut img: Vec<[f32; 3]> = base.iter().map(|c| {
        let grey = c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11;
        c.map(|v| grey + (v - grey) * boost)
    }).collect();
    let mut height = vec![0.0f32; img.len()];
    for st in strokes {
        let reach = st.hl + st.hb;
        if st.cy + reach < top as f32 || st.cy - reach >= bottom as f32 { continue; }
        for y in ((st.cy - reach).max(0.0) as usize).max(top)..((st.cy + reach).max(0.0) as usize + 1).min(bottom) {
            for x in (st.cx - reach).max(0.0) as usize..((st.cx + reach).max(0.0) as usize + 1).min(w) {
                let (dx, dy) = (x as f32 - st.cx, y as f32 - st.cy);
                let u = (dx * st.co + dy * st.s) / st.hl;
                if u.abs() > 1.0 { continue; }
                let v = (dy * st.co - dx * st.s) / st.hb;
                let ragged = 0.72 + 0.28 * noise(u * 5.0 + st.id, v * 3.0);
                if v.abs() > ragged || u.abs() > (1.0 - 0.25 * v * v) * ragged.max(0.85) { continue; }
                let hair = noise(v * 7.0 + st.id, u * 1.3) - 0.5;
                if u > 0.4 && hair + 0.5 < (u - 0.4) * f.bristle * (1.0 - f.smooth) { continue; }
                let k = (y - top) * w + x;
                // A stroke stays on its own side of an edge, and fades at its rim when smoothing.
                let far: f32 = (0..3).map(|c| (base[k][c] - st.under[c]).abs()).sum();
                let fits = (1.0 - (far - 0.12 - f.knife * 0.22) * 4.0).clamp(0.0, 1.0);
                if fits <= 0.0 { continue; }
                let soft = 1.0 - f.smooth * (1.0 - f.knife) * (v * v).min(1.0) * 0.85;
                let alpha = (0.9 - f.smooth * 0.35 * (1.0 - f.knife)) * fits * soft;
                // The second colour on the knife shows along one side, dragged into the first.
                let second = ((v + hair * 1.2) * 2.0).clamp(0.0, 1.0) * f.knife;
                for c in 0..3 { img[k][c] += (st.col[c] + (st.other[c] - st.col[c]) * second + hair * f.bristle * 0.13 - img[k][c]) * alpha; }
                height[k] += (0.45 + hair * 0.8 + v.abs().powi(3) * 0.3 + f.knife * v.max(0.0).powi(4) * 2.0 - height[k]) * alpha;
            }
        }
    }
    let weave = (src.w.max(src.h) as f32 / 700.0).max(2.0);
    ((y0 - top) * w..(y1 - top) * w).map(|k| {
        let (x, y) = (k % w, k / w + top);
        let slope = height[k] - height[if k >= w && x > 0 { k - w - 1 } else { k }];
        let (fx, fy) = (x as f32 / weave, y as f32 / weave);
        let cloth = (fx * std::f32::consts::PI).sin() * (fy * std::f32::consts::PI).sin() * 0.5 + noise(fx * 1.7, fy * 1.7) - 0.5;
        let lit = slope.clamp(-0.9, 0.9) * f.thickness * 0.17 * (1.0 + f.knife * 0.6) + cloth * f.canvas * 0.09;
        let sharp = src.at(x as f32, y as f32);
        let local = base[(y - top) * w + x];
        let far: f32 = (0..3).map(|c| (sharp[c] - local[c]).abs()).sum();
        let keep = ((far - 0.07) * 5.0).clamp(0.0, 1.0) * f.detail * 0.85 * (1.0 - f.knife * 0.55);
        let painted = std::array::from_fn(|c| img[k][c] + (sharp[c] - img[k][c]) * keep);
        glaze(f, src.w.max(src.h) as f32, x as f32, y as f32, painted, keep).map(|v| (v + lit).clamp(0.0, 1.0))
    }).collect()
}

fn apply(s: &mut Session, p: &Value) -> Result<Value> {
    let f = Finish::from_json(p);
    let brush_in = p["brushIn"].as_bool().unwrap_or(false);
    let id = s.edit("Painterly Finish", |doc, active| {
        let b = doc.bounds();
        let (w, h) = ((b.x1 - b.x0) as usize, (b.y1 - b.y0) as usize);
        if w.saturating_mul(h) > 100_000_000 { return Err(EngineError::Other("Painterly Finish supports up to 100 megapixels".into())); }
        let format = doc.pixel_format();
        let index = doc.layers.iter().position(|l| Some(l.id) == *active);
        let Some((index, LayerContent::Raster(surface))) = index.map(|i| (i, &doc.layers[i].content)) else {
            return Err(EngineError::Other("Select a picture layer first".into()));
        };
        let n = surface.read_region(Rect { x0: b.x0, y0: b.y0, x1: b.x0 + 1, y1: b.y0 + 1 }).len();
        let mut px = Vec::with_capacity(w * h);
        let mut seen = false;
        for y in 0..h as i32 {
            let row = surface.read_region(Rect { x0: b.x0, y0: b.y0 + y, x1: b.x1, y1: b.y0 + y + 1 });
            for c in row.chunks_exact(n) {
                let c = to_rgba(&format, c);
                seen |= c[3] > 0.0;
                // Transparent parts are painted as white canvas.
                px.push([0, 1, 2].map(|k| ((c[k] * c[3] + 1.0 - c[3]).clamp(0.0, 1.0) * 255.0).round() as u8));
            }
        }
        if !seen { return Err(EngineError::Other("The selected layer is empty".into())); }
        let src = Source { px, w, h };
        let strokes = plan(&f, &src);
        let mut surf = Surface::new(format);
        let mut data = Vec::new();
        for y0 in (0..h).step_by(512) {
            let y1 = (y0 + 512).min(h);
            data.clear();
            for c in rows(&f, &src, &strokes, y0, y1) {
                let mut out = [0.0f32; 64];
                let n = from_rgba_into(&format, [c[0], c[1], c[2], 1.0], &mut out);
                data.extend_from_slice(&out[..n]);
            }
            surf.write_region(Rect { x0: b.x0, y0: b.y0 + y0 as i32, x1: b.x1, y1: b.y0 + y1 as i32 }, &data);
        }
        let mut layer = Layer::new("Painterly Finish", LayerContent::Raster(surf));
        if brush_in { layer.mask = Some(LayerMask::hide_all()); }
        let id = layer.id;
        doc.layers.insert(index + 1, layer);
        *active = Some(id);
        Ok(id)
    })?;
    Ok(json!({"layer": id.0}))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec { id: APPLY, label: "Painterly Finish", menu: &[], shortcut: None,
        params: r#"{"look":0..5,"size":0..1?,"detail":0..1?,"bristle":0..1?,"colour":0..1?,"accents":0..1?,"thickness":0..1?,"canvas":0..1?,"smooth":0..1?,"speckle":0..1?,"warmth":0..1?,"gloss":0..1?,"loose":0..1?,"depth":0..1?,"knife":0..1?,"seed":int?,"brushIn":bool=false (hide behind a mask to paint in by hand)}"#,
        enabled: |s| s.active().map(|_| ()).ok_or_else(|| "no document open".into()), run: apply, journal: true }]
}
