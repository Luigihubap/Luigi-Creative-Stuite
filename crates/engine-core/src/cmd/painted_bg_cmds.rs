//! Painted Background Studio: procedural oil-painted backdrops on an ordinary raster layer.
use labsgraphics_doc::{Layer, LayerContent};
use labsgraphics_geom::Rect;
use labsgraphics_raster::{Surface, from_rgba_into};
use serde_json::{Value, json};
use crate::commands::CommandSpec;
use crate::{EngineError, Result, Session};

pub const APPLY: &str = "layer.paintedBackground";
const PREFIX: &str = "Painted Background";

/// name, palette, stroke length, width (fractions of long side), angle, spread, knife.
pub const STYLES: [(&str, [u32; 4], f32, f32, f32, f32, bool); 10] = [
    ("Expressive Abstract", [0x2f4858, 0xc4552d, 0xe0a526, 0xe8dcc4], 0.20, 0.050, 0.8, 2.6, false),
    ("Classic Portrait", [0x241a12, 0x4a3524, 0x6e5236, 0x9a7b52], 0.12, 0.055, 1.2, 0.9, false),
    ("Modern Teal", [0x0f3b40, 0x1f6f73, 0x57a39c, 0xd9cdb0], 0.16, 0.050, 1.4, 0.6, false),
    ("Earthy Warmth", [0x5a2e1b, 0x9c5a2e, 0xc08a45, 0xd8bd8a], 0.11, 0.045, 0.5, 1.4, false),
    ("Soft Atmospheric", [0x8d9aa6, 0xb9b4b0, 0xd8c9bd, 0xeee6d8], 0.14, 0.080, 0.1, 0.7, false),
    ("Colourful Palette Knife", [0x1d4e89, 0xd1495b, 0xedae49, 0x3c8d67], 0.09, 0.035, 0.9, 2.0, true),
    ("Dark Dramatic", [0x0b0a0c, 0x231a1c, 0x4b1f1a, 0x8a5a32], 0.18, 0.060, 1.0, 1.0, false),
    ("Golden Light", [0x6b4a1f, 0xb8842f, 0xe6b84f, 0xfaeab0], 0.13, 0.048, 0.8, 1.1, false),
    ("Painterly Nature", [0x1e3320, 0x4d6b34, 0x8f9a4a, 0xb7c6c2], 0.07, 0.028, 1.6, 1.2, false),
    ("Contemporary Impasto", [0x263a5e, 0xb4533c, 0xd9a35b, 0xefe7da], 0.10, 0.060, 0.3, 1.8, true),
];

/// Five paintings per family: each has its own name, palette and stroke treatment.
pub const VARIANTS: [[(&str, [u32; 4]); 5]; 10] = [
    [("Ember Drift", [0x2f4858, 0xc4552d, 0xe0a526, 0xe8dcc4]), ("Cobalt Storm", [0x13274f, 0x2c5aa0, 0xc94f3d, 0xe6e1d3]), ("Rose Field", [0x5b2a45, 0xb8506e, 0xe39a7b, 0xf2ddc9]), ("Verdigris", [0x143c38, 0x3f8673, 0xc9a441, 0xe4ead6]), ("Ink and Ochre", [0x1b1b20, 0x6a5a44, 0xcc9433, 0xefe6d0])],
    [("Umber Studio", [0x241a12, 0x4a3524, 0x6e5236, 0x9a7b52]), ("Olive Sitting", [0x1d1f14, 0x3c4028, 0x636342, 0x918a62]), ("Burgundy Drape", [0x210e12, 0x4a1c22, 0x6f302e, 0x9c6650]), ("Slate Gallery", [0x171a1f, 0x323a44, 0x525d66, 0x858a87]), ("Sienna Glow", [0x2b150b, 0x5c2f16, 0x8c4f26, 0xbc8a54])],
    [("Deep Lagoon", [0x0f3b40, 0x1f6f73, 0x57a39c, 0xd9cdb0]), ("Teal and Copper", [0x0d3236, 0x1d6468, 0xa8602f, 0xd8a46a]), ("Sea Glass", [0x2f6664, 0x6ba39a, 0xa9cbbb, 0xe7ecdc]), ("Midnight Teal", [0x06191f, 0x0f3a45, 0x1f6470, 0x6fa3a0]), ("Teal Linen", [0x3a7276, 0x7c9e96, 0xc2b8a0, 0xede4d0])],
    [("Terracotta", [0x5a2e1b, 0x9c5a2e, 0xc08a45, 0xd8bd8a]), ("Clay and Sage", [0x6a3b28, 0xa96e4c, 0x8c9070, 0xd6c9a8]), ("Harvest", [0x4a3313, 0x8a5f1f, 0xc29233, 0xe3c681]), ("Rust Wall", [0x3b1a12, 0x7d3320, 0xb35a2d, 0xd29a66]), ("Sandstone", [0x7a5c40, 0xa88762, 0xc9ab84, 0xe6d3b0])],
    [("Morning Mist", [0x8d9aa6, 0xb9b4b0, 0xd8c9bd, 0xeee6d8]), ("Blush Haze", [0xa98c93, 0xcaa9a6, 0xe3c6b8, 0xf3e7dc]), ("Pale Meadow", [0x8f9c86, 0xb3bda3, 0xd3d5bc, 0xeeebd9]), ("Dove Grey", [0x77797f, 0x9d9da0, 0xc0bdb8, 0xe2ded6]), ("Powder Blue", [0x7890ac, 0xa2b7ca, 0xc6d3da, 0xebebe4])],
    [("Carnival", [0x1d4e89, 0xd1495b, 0xedae49, 0x3c8d67]), ("Citrus Knife", [0xc8452b, 0xee8a2e, 0xf3c63f, 0x6d9a3a]), ("Ultramarine Fire", [0x172a7a, 0x3953b5, 0xd8482f, 0xf0a63a]), ("Orchid Market", [0x4b2472, 0xa83a7d, 0xe2677a, 0xf2b56b]), ("Tropic", [0x086470, 0x15a08a, 0xb8c94a, 0xee7754])],
    [("Black Velvet", [0x0b0a0c, 0x231a1c, 0x4b1f1a, 0x8a5a32]), ("Night Indigo", [0x080a14, 0x121a36, 0x27305a, 0x7a6a52]), ("Crimson Shadow", [0x0e0606, 0x2c0b0d, 0x5e1518, 0xa8442c]), ("Forest Dusk", [0x070c09, 0x122019, 0x253a28, 0x7a6b36]), ("Smoke and Brass", [0x0e0e0e, 0x262523, 0x45403a, 0xa5813c])],
    [("Gilded Hour", [0x6b4a1f, 0xb8842f, 0xe6b84f, 0xfaeab0]), ("Amber Window", [0x4f2a0d, 0x9d5a18, 0xdc942c, 0xf7d37e]), ("Champagne", [0x9a7c4e, 0xc4a772, 0xe1cc9c, 0xf8eed2]), ("Sunset Gold", [0x6e2f24, 0xbb5b2c, 0xe8993a, 0xf9d67a]), ("Honey Olive", [0x4c4a1c, 0x85782a, 0xc2a53c, 0xecdb8c])],
    [("Woodland", [0x1e3320, 0x4d6b34, 0x8f9a4a, 0xb7c6c2]), ("Summer Garden", [0x234a2c, 0x5f8f45, 0xd08a93, 0xe9d9a6]), ("Autumn Grove", [0x3a2a14, 0x8a4a1c, 0xc5842a, 0x9aa060]), ("Lake Reeds", [0x1c3a44, 0x3f6a66, 0x8a9a62, 0xc7d2cf]), ("Lavender Hill", [0x33402f, 0x6b7a4a, 0x8b76a6, 0xd4c8d8])],
    [("Navy and Coral", [0x263a5e, 0xb4533c, 0xd9a35b, 0xefe7da]), ("Plaster White", [0x9b9083, 0xc3b9aa, 0xddd5c6, 0xf4efe4]), ("Cadmium Block", [0x7d1f1c, 0xc73a24, 0xe6842c, 0xf2d9b0]), ("Ocean Slab", [0x123148, 0x1f5f86, 0x5d9bb0, 0xe2e3d6]), ("Charcoal Cream", [0x1f1f22, 0x57524d, 0xa89d8c, 0xeee5d2])],
];
/// Length, width, angle and spread changes for variants 0..5.
const MODS: [(f32, f32, f32, f32); 5] = [(1.0, 1.0, 0.0, 1.0), (1.4, 0.8, 0.7, 0.6), (0.7, 1.2, -0.6, 1.3), (1.2, 1.4, 1.57, 0.4), (0.55, 0.65, -1.1, 1.8)];
pub const COUNT: usize = 50;

#[derive(Clone, Copy, Debug)]
pub struct Look { pub style: usize, pub colors: [u32; 4], pub seed: u32, pub texture: f32, pub intensity: f32, pub brightness: f32, pub saturation: f32, pub blur: f32 }

impl Look {
    pub fn new(style: usize) -> Self {
        let style = style.min(COUNT - 1);
        Look { style, colors: VARIANTS[style / 5][style % 5].1, seed: 7, texture: 0.6, intensity: 0.6, brightness: 0.0, saturation: 1.0, blur: 0.0 }
    }
    pub fn from_json(p: &Value) -> Self {
        let mut l = Look::new(p["style"].as_u64().unwrap_or(0) as usize);
        for (i, c) in l.colors.iter_mut().enumerate() { if let Some(v) = p["colors"][i].as_u64() { *c = v as u32 & 0xff_ffff; } }
        let f = |k: &str, d: f32, lo: f32, hi: f32| p[k].as_f64().map_or(d, |v| v as f32).clamp(lo, hi);
        l.seed = p["seed"].as_u64().unwrap_or(7) as u32;
        l.texture = f("texture", l.texture, 0.0, 1.0);
        l.intensity = f("intensity", l.intensity, 0.0, 1.0);
        l.brightness = f("brightness", 0.0, -0.5, 0.5);
        l.saturation = f("saturation", 1.0, 0.0, 2.0);
        l.blur = f("blur", 0.0, 0.0, 1.0);
        l
    }
    pub fn to_json(&self) -> Value {
        json!({"style": self.style, "colors": self.colors, "seed": self.seed, "texture": self.texture, "intensity": self.intensity, "brightness": self.brightness, "saturation": self.saturation, "blur": self.blur})
    }
}

struct Rng(u64);
impl Rng { fn f(&mut self) -> f32 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0 >> 40) as f32 / 16_777_216.0 } }
fn hash(x: i32, y: i32) -> f32 { let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263); h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177); (h >> 16) as f32 / 65535.0 }
fn noise(x: f32, y: f32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (a, b) = (x - xi, y - yi);
    let (i, j) = (xi as i32, yi as i32);
    let top = hash(i, j) + (hash(i + 1, j) - hash(i, j)) * a;
    let bot = hash(i, j + 1) + (hash(i + 1, j + 1) - hash(i, j + 1)) * a;
    top + (bot - top) * b
}
fn rgb(c: u32) -> [f32; 3] { [16, 8, 0].map(|s| ((c >> s) & 255) as f32 / 255.0) }

pub fn name(style: usize) -> &'static str { VARIANTS[style / 5][style % 5].0 }

struct Stroke { cx: f32, cy: f32, co: f32, s: f32, hl: f32, hb: f32, bend: f32, reach: f32, col: [f32; 3], other: [f32; 3], id: i32, pass: usize }

/// Renders a `w`×`h` opaque backdrop. All sizes scale with the image, so thumbnails match.
pub fn render(look: &Look, w: usize, h: usize) -> Vec<[f32; 3]> {
    render_rows(look, &plan(look, w, h), w, h, 0, h)
}

fn plan(look: &Look, w: usize, h: usize) -> Vec<Stroke> {
    let (_, _, len, wid, angle, spread, knife) = STYLES[look.style / 5];
    let (lm, wm, am, sm) = MODS[look.style % 5];
    let (len, wid, angle, spread) = (len * lm, wid * wm, angle + am, spread * sm);
    let long = w.max(h) as f32;
    let pal = look.colors.map(rgb);
    let mut strokes = Vec::new();
    let mut r = Rng((u64::from(look.seed) + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ look.style as u64);
    // Three passes: broad block-in, body strokes, small accents.
    for (pass, (scale, cover)) in [(1.8f32, 2.6f32), (1.0, 1.8), (0.45, 0.35)].into_iter().enumerate() {
        let (l, b) = (len * long * scale, (wid * long * scale).max(1.5));
        let n = (cover * (w * h) as f32 / (l.max(1.0) * b)).ceil() as usize;
        for _ in 0..n {
            let (cx, cy) = (r.f() * w as f32, r.f() * h as f32);
            // Neighbouring strokes share a colour region, as when a painter blocks in masses.
            let t = noise(cx / long * 4.0 + look.seed as f32, cy / long * 4.0) * 3.0 + (r.f() - 0.5) * (0.8 + pass as f32 * 0.8);
            let i = t.clamp(0.0, 2.999) as usize;
            let m = t.clamp(0.0, 2.999) - i as f32;
            let shade = (r.f() - 0.5) * 0.14;
            let col: [f32; 3] = std::array::from_fn(|c| pal[i][c] + (pal[i + 1][c] - pal[i][c]) * m + shade);
            let other = pal[(r.f() * 3.99) as usize];
            let a = angle + (r.f() - 0.5) * spread;
            let (s, co) = a.sin_cos();
            let bend = (r.f() - 0.5) * b * 0.8;
            let (hl, hb) = (l * (0.5 + r.f()) * 0.5, b * (0.6 + r.f() * 0.8) * 0.5);
            let reach = hl + hb + bend.abs();
            let id = (r.f() * 9000.0) as i32;
            strokes.push(Stroke { cx, cy, co, s, hl, hb, bend, reach, col, other, id, pass });
        }
    }
    strokes
}

/// Paints rows `y0..y1` only, so memory follows the band size and not the canvas size.
fn render_rows(look: &Look, strokes: &[Stroke], w: usize, h: usize, y0: usize, y1: usize) -> Vec<[f32; 3]> {
    let knife = STYLES[look.style / 5].6;
    let long = w.max(h) as f32;
    let radius = (look.blur * long * 0.015).round() as usize;
    // Extra rows feed the blur and the relief lighting, so bands join without seams.
    let pad = 2 * radius + 1;
    let (top, bottom) = (y0.saturating_sub(pad), (y1 + pad).min(h));
    let rows = bottom - top;
    let mut img = vec![rgb(look.colors[1]); w * rows];
    let mut height = vec![0.0f32; w * rows];
    for &Stroke { cx, cy, co, s, hl, hb, bend, reach, col, other, id, pass } in strokes {
        if cy + reach < top as f32 || cy - reach >= bottom as f32 { continue; }
            for y in ((cy - reach).max(0.0) as usize).max(top)..((cy + reach).max(0.0) as usize + 1).min(bottom) {
                for x in (cx - reach).max(0.0) as usize..((cx + reach).max(0.0) as usize + 1).min(w) {
                    let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                    let u = (dx * co + dy * s) / hl;
                    if u.abs() > 1.0 { continue; }
                    let v = (dy * co - dx * s - bend * (1.0 - u * u)) / hb;
                    let ragged = 0.75 + 0.25 * noise(u * 5.0 + id as f32, v * 3.0);
                    let end = if knife { 0.92 } else { 1.0 - 0.3 * v * v };
                    if v.abs() > ragged || u.abs() > end * ragged.max(0.85) { continue; }
                    let bristle = noise(v * if knife { 3.0 } else { 14.0 } + id as f32, u * 1.5) - 0.5;
                    // Dry brush: the tail of a stroke breaks up and shows paint underneath.
                    if !knife && u > 0.35 && bristle + 0.5 < (u - 0.35) * look.intensity { continue; }
                    let streak = noise(v * 6.0 + id as f32 * 3.0, u * 0.7);
                    let alpha = if pass == 2 { 0.75 } else { 0.93 };
                    let k = (y - top) * w + x;
                    for c in 0..3 {
                        let mix = col[c] + (other[c] - col[c]) * ((streak - 0.55).max(0.0) * 0.9);
                        let paint = mix + bristle * look.intensity * 0.22;
                        img[k][c] += (paint - img[k][c]) * alpha;
                    }
                    let ridge = if knife { v.abs().powi(6) * 0.9 } else { v.abs().powi(3) * 0.35 };
                    height[k] = height[k] * 0.35 + 0.4 + bristle * 0.7 + ridge;
                }
            }
        }
    if radius > 0 {
        for _ in 0..2 {
            for (step, count, lane) in [(1, w, rows), (w, rows, w)] {
                for j in 0..lane {
                    let start = if step == 1 { j * w } else { j };
                    let line: Vec<[f32; 3]> = (0..count).map(|i| img[start + i * step]).collect();
                    let at = |i: isize| line[i.clamp(0, count as isize - 1) as usize];
                    let rad = radius as isize;
                    let mut sum = [0.0f32; 3];
                    for i in -rad..=rad { for c in 0..3 { sum[c] += at(i)[c]; } }
                    for i in 0..count as isize {
                        img[start + i as usize * step] = sum.map(|s| s / (2 * rad + 1) as f32);
                        for c in 0..3 { sum[c] += at(i + rad + 1)[c] - at(i - rad)[c]; }
                    }
                }
            }
        }
    }
    let weave = (long / 520.0).max(2.0);
    let relief = look.texture * (1.0 - look.blur * 0.7);
    ((y0 - top) * w..(y1 - top) * w).map(|k| {
        let (x, y) = (k % w, k / w + top);
        let slope = height[k] - height[if k >= w && x > 0 { k - w - 1 } else { k }];
        let (fx, fy) = (x as f32 / weave, y as f32 / weave);
        let cloth = (fx * std::f32::consts::PI).sin() * (fy * std::f32::consts::PI).sin() * 0.5 + noise(fx * 1.7, fy * 1.7) - 0.5;
        let light = slope.clamp(-0.8, 0.8) * relief * 0.16 + cloth * look.texture * 0.09;
        let c = img[k];
        let grey = c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11;
        c.map(|v| (grey + (v - grey) * look.saturation + light + look.brightness).clamp(0.0, 1.0))
    }).collect()
}

/// Fills the background layer (made if missing) under the painting, as one undo step.
fn apply(s: &mut Session, p: &Value) -> Result<Value> {
    let look = Look::from_json(p);
    let id = s.edit("Painted Background", |doc, active| {
        let b = doc.bounds();
        let (w, h) = ((b.x1 - b.x0) as usize, (b.y1 - b.y0) as usize);
        if w.saturating_mul(h) > 150_000_000 { return Err(EngineError::Other("Painted Background supports up to 150 megapixels".into())); }
        let format = doc.pixel_format();
        let mut surf = Surface::new(format);
        let strokes = plan(&look, w, h);
        let band = 512;
        let mut data = Vec::new();
        for y0 in (0..h).step_by(band) {
            let y1 = (y0 + band).min(h);
            data.clear();
            for c in render_rows(&look, &strokes, w, h, y0, y1) {
                let mut px = [0.0f32; 64];
                let n = from_rgba_into(&format, [c[0], c[1], c[2], 1.0], &mut px);
                data.extend_from_slice(&px[..n]);
            }
            surf.write_region(Rect { x0: b.x0, y0: b.y0 + y0 as i32, x1: b.x1, y1: b.y0 + y1 as i32 }, &data);
        }
        // Never overwrite: older backgrounds are hidden with their pixels intact.
        let mut i = usize::from(doc.background().is_some());
        for (n, l) in doc.layers.iter_mut().enumerate() {
            if l.name.starts_with(PREFIX) { l.visible = false; i = n + 1; }
        }
        doc.layers.insert(i, Layer::new(format!("{PREFIX} - {}", name(look.style)), LayerContent::Raster(surf)));
        let id = doc.layers[i].id;
        *active = Some(id);
        Ok(id)
    })?;
    Ok(json!({"layer": id.0}))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec { id: APPLY, label: "Painted Background", menu: &[], shortcut: None,
        params: r#"{"style":0..49,"colors":[rgb,rgb,rgb,rgb]?,"seed":int?,"texture":0..1?,"intensity":0..1?,"brightness":-0.5..0.5?,"saturation":0..2?,"blur":0..1?}"#,
        enabled: |s| s.active().map(|_| ()).ok_or_else(|| "no document open".into()), run: apply, journal: true }]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_fifty_render_and_differ() {
        let all: Vec<_> = (0..COUNT).map(|i| render(&Look::new(i), 160, 120)).collect();
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate().skip(i + 1) {
                let diff: f32 = a.iter().zip(b).map(|(p, q)| (0..3).map(|c| (p[c] - q[c]).abs()).sum::<f32>()).sum::<f32>() / (a.len() * 3) as f32;
                assert!(diff > 0.02, "{} and {} look alike: {diff}", name(i), name(j));
            }
        }
        if let Ok(path) = std::env::var("PBG_SHEET") {
            let big: Vec<_> = (0..COUNT).map(|i| render(&Look::new(i), 320, 240)).collect();
            let mut out = b"P6 1600 2400 255\n".to_vec();
            for y in 0..2400 { for x in 0..1600 { out.extend(big[y / 240 * 5 + x / 320][y % 240 * 320 + x % 320].map(|v| (v * 255.0) as u8)); } }
            std::fs::write(path, out).unwrap();
        }
    }
    #[test]
    fn bands_join_without_seams() {
        let mut look = Look::new(26);
        look.blur = 0.5;
        let strokes = plan(&look, 300, 260);
        let joined: Vec<_> = [(0, 97), (97, 200), (200, 260)].iter().flat_map(|&(a, b)| render_rows(&look, &strokes, 300, 260, a, b)).collect();
        for (a, b) in joined.iter().zip(render(&look, 300, 260)) { for c in 0..3 { assert!((a[c] - b[c]).abs() < 0.004); } }
    }
}
