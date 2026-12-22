//! Skin Tone Lab: a skin-treatment filter plug-in for Labs Graphics / LAS2 (plug-in ABI v1).
//!
//! It is *not* a brush or a painting engine. You paint or smudge with the existing tools, then run
//! this filter (Filter > Plug-ins > Skin Tone Lab...) on a duplicated layer to treat the skin.
//!
//! Pipeline (per band, all float, in the document's own RGB values):
//!  1. a soft skin mask from colour (hue / chroma / brightness), optional;
//!  2. a mask-weighted "base" (normalised box blur, so hair/clothes never bleed into skin) and the
//!     "detail" (original - base): every tone and colour change is made on the base, the brushwork
//!     detail is added back, so the painted texture is preserved;
//!  3. tone family, tone curve (lightness / shadows / highlights / contrast), colour (warmth,
//!     redness, golden undertone, warm umber shadows, subsurface glow, saturation, hue);
//!  4. oil finish (paint blending, satin sheen, directional brush texture, canvas grain);
//!  5. blend by treatment strength and soft mask. The host blends by the user's selection on top.
//!
//! No imports, no WASI, no allocation limits beyond the host's: it runs in the host sandbox.

use std::f32::consts::TAU;

const MANIFEST: &str = include_str!("../manifest.json");

// ---------------------------------------------------------------------------------------------
// ABI v1 exports
// ---------------------------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn pc_abi_version() -> u32 {
    1
}

/// `len << 32 | ptr` of the UTF-8 manifest JSON.
#[unsafe(no_mangle)]
pub extern "C" fn pc_manifest() -> u64 {
    ((MANIFEST.len() as u64) << 32) | MANIFEST.as_ptr() as u64
}

/// A block of `size` bytes (4-aligned) the host may write. Never freed: each band is a fresh instance.
#[unsafe(no_mangle)]
pub extern "C" fn pc_alloc(size: u32) -> u32 {
    let words = (size as usize).div_ceil(4).max(1);
    let mut v: Vec<f32> = Vec::new();
    if v.try_reserve_exact(words).is_err() {
        return 0;
    }
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p as u32
}

/// Filters `width x height` pixels in place. Error codes: 1 bad buffer, 2 unsupported colour mode
/// (RGB only), 3 bad parameters, 4 out of memory.
///
/// # Safety
/// The host guarantees `buf..buf+len` and `params..params+params_len` are blocks it got from `pc_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pc_filter(buf: *mut f32, len: u32, width: u32, height: u32, channels: u32, format: u32, params: *const u8, params_len: u32) -> i32 {
    let (w, h, ch) = (width as usize, height as usize, channels as usize);
    let n = w.saturating_mul(h);
    if !(3..=4).contains(&ch) || n == 0 || len as usize != n * ch * 4 {
        return 1;
    }
    let mode = (format >> 16) & 0xff;
    if mode != 3 && mode != 2 {
        return 2;
    }
    let alpha = (format & 0x100) != 0 && ch == 4;
    let depth = format & 0xff;
    // SAFETY: see the function's contract.
    let px = unsafe { std::slice::from_raw_parts_mut(buf, n * ch) };
    let pj = unsafe { std::slice::from_raw_parts(params, params_len as usize) };
    let Ok(json) = std::str::from_utf8(pj) else { return 3 };
    process(px, w, h, ch, alpha, depth, json)
}

// ---------------------------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------------------------

fn raw_value<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{key}\":");
    let i = s.find(&pat)?;
    let rest = s[i + pat.len()..].trim_start();
    if let Some(r) = rest.strip_prefix('"') {
        let j = r.find('"')?;
        Some(&r[..j])
    } else {
        let j = rest.find([',', '}']).unwrap_or(rest.len());
        Some(rest[..j].trim())
    }
}

fn num(s: &str, key: &str, default: f32) -> f32 {
    raw_value(s, key).and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(default)
}

fn flag(s: &str, key: &str, default: bool) -> bool {
    match raw_value(s, key) {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

fn text<'a>(s: &'a str, key: &str, default: &'a str) -> &'a str {
    raw_value(s, key).unwrap_or(default)
}

/// The look: every value is "1.0 = full slider". Presets give the base, sliders add to it.
#[derive(Clone, Copy, Default, Debug)]
struct Look {
    lightness: f32,
    saturation: f32,
    hue: f32,
    warmth: f32,
    redness: f32,
    golden: f32,
    shadow_depth: f32,
    shadow_warm: f32,
    highlights: f32,
    contrast: f32,
    glow: f32,
    sheen: f32,
    blend: f32,
    texture: f32,
    grain: f32,
}

fn preset(name: &str) -> Look {
    match name {
        "Natural Oil" => Look { saturation: 0.05, warmth: 0.10, redness: 0.06, golden: 0.05, shadow_warm: 0.25, shadow_depth: 0.05, highlights: 0.10, contrast: 0.10, glow: 0.25, sheen: 0.25, blend: 0.30, texture: 0.20, grain: 0.10, ..Look::default() },
        "Warm Portrait" => Look { lightness: 0.03, saturation: 0.12, warmth: 0.35, redness: 0.15, golden: 0.25, shadow_warm: 0.40, highlights: 0.15, contrast: 0.05, glow: 0.35, sheen: 0.30, blend: 0.35, texture: 0.15, grain: 0.08, ..Look::default() },
        "Rich Deep Skin" => Look { lightness: 0.12, saturation: 0.15, warmth: 0.12, redness: 0.14, golden: 0.10, shadow_warm: 0.45, shadow_depth: -0.30, highlights: 0.30, contrast: 0.18, glow: 0.45, sheen: 0.45, blend: 0.30, texture: 0.18, grain: 0.10, ..Look::default() },
        "Classic Oil" => Look { saturation: -0.05, warmth: 0.18, golden: 0.30, shadow_warm: 0.50, shadow_depth: 0.15, highlights: 0.05, contrast: 0.22, glow: 0.20, sheen: 0.35, blend: 0.55, texture: 0.35, grain: 0.25, ..Look::default() },
        _ => Look::default(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Result,
    Before,
    Split,
    Mask,
}

struct Cfg {
    look: Look,
    strength: f32,
    view: View,
    split: f32,
    skin_only: bool,
    skin_hue: f32,
    hue_range: f32,
    dark: f32,
    bright: f32,
    vivid: f32,
    edge_soft: f32,
    tone: usize,
    tone_amount: f32,
    brush_scale: f32,
    brush_angle: f32,
    detail_keep: f32,
    detail_radius: usize,
    // band geometry
    gx: f32,
    gy: f32,
    canvas_w: f32,
}

impl Cfg {
    fn parse(s: &str) -> Cfg {
        let name = text(s, "preset", "Custom");
        let base = preset(name);
        let add = |b: f32, key: &str, lo: f32| (b + num(s, key, 0.0).clamp(-100.0, 100.0) / 100.0).clamp(lo, 1.5);
        let look = Look {
            lightness: add(base.lightness, "lightness", -1.5),
            saturation: add(base.saturation, "saturation", -1.5),
            hue: add(base.hue, "hueShift", -1.5),
            warmth: add(base.warmth, "warmth", -1.5),
            redness: add(base.redness, "redness", -1.5),
            golden: add(base.golden, "golden", -1.5),
            shadow_depth: add(base.shadow_depth, "shadowDepth", -1.5),
            shadow_warm: add(base.shadow_warm, "shadowWarmth", -1.5),
            highlights: add(base.highlights, "highlights", -1.5),
            contrast: add(base.contrast, "contrast", -1.5),
            glow: add(base.glow, "glow", 0.0),
            sheen: add(base.sheen, "oilSheen", 0.0),
            blend: add(base.blend, "oilBlend", 0.0),
            texture: add(base.texture, "brushTexture", 0.0),
            grain: add(base.grain, "canvasGrain", 0.0),
        };
        let view = match text(s, "view", "Result") {
            "Before only" => View::Before,
            "Before and after split" => View::Split,
            "Skin mask preview" => View::Mask,
            _ => View::Result,
        };
        let tone = ["Keep", "Rosy", "Peach", "Golden", "Olive", "Caramel", "Chestnut", "Mahogany"].iter().position(|t| *t == text(s, "toneFamily", "Keep")).unwrap_or(0);
        // The skin-tone range narrows the brightness window the detector accepts.
        let (range_dark, range_bright) = match text(s, "skinRange", "Any skin tone") {
            "Deep skin" => (0.0, 0.74),
            "Medium skin" => (0.22, 0.88),
            "Light skin" => (0.42, 1.0),
            _ => (0.0, 1.0),
        };
        // Band geometry comes from the `_image` object the host appends.
        let img = s.find("\"_image\"").map(|i| &s[i..]).unwrap_or("");
        Cfg {
            look,
            strength: (num(s, "strength", 100.0) / 100.0).clamp(0.0, 1.0),
            view,
            split: (num(s, "splitPosition", 50.0) / 100.0).clamp(0.0, 1.0),
            skin_only: flag(s, "skinOnly", true),
            skin_hue: num(s, "skinHue", 20.0).clamp(0.0, 60.0),
            hue_range: num(s, "hueRange", 30.0).clamp(5.0, 60.0),
            dark: (num(s, "darkLimit", 10.0) / 100.0).clamp(0.0, 0.6).max(range_dark),
            bright: (num(s, "brightLimit", 92.0) / 100.0).clamp(0.4, 1.0).min(range_bright),
            vivid: (num(s, "vividLimit", 55.0) / 100.0).clamp(0.1, 1.0),
            edge_soft: (num(s, "edgeSoftness", 50.0) / 100.0).clamp(0.0, 1.0),
            tone,
            tone_amount: (num(s, "toneAmount", 60.0) / 100.0).clamp(0.0, 1.0),
            brush_scale: num(s, "brushScale", 8.0).clamp(1.0, 40.0),
            brush_angle: num(s, "brushAngle", 35.0).to_radians(),
            detail_keep: (num(s, "detailKeep", 100.0) / 100.0).clamp(0.0, 1.5),
            detail_radius: (num(s, "detailRadius", 5.0).round() as usize).clamp(1, 10),
            gx: num(img, "x", 0.0),
            gy: num(img, "y", 0.0),
            canvas_w: num(img, "canvasWidth", 1.0).max(1.0),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Small maths helpers
// ---------------------------------------------------------------------------------------------

#[inline]
fn sstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn hsv_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let c = v * s;
    let hp = (h / 60.0) % 6.0;
    let x = c * (1.0 - ((hp % 2.0) - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

fn hash2(ix: i32, iy: i32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(374_761_393).wrapping_add((iy as u32).wrapping_mul(668_265_263));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 32767.5 - 1.0
}

/// Smooth value noise in -1..1.
fn vnoise(x: f32, y: f32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = (x - fx, y - fy);
    let (ix, iy) = (fx as i32, fy as i32);
    let (u, v) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let a = lerp(hash2(ix, iy), hash2(ix + 1, iy), u);
    let b = lerp(hash2(ix, iy + 1), hash2(ix + 1, iy + 1), u);
    lerp(a, b, v)
}

// ---------------------------------------------------------------------------------------------
// Box blur (clamped edges), two passes = a triangle kernel
// ---------------------------------------------------------------------------------------------

fn box_h(src: &[f32], dst: &mut [f32], w: usize, h: usize, k: usize) {
    let inv = 1.0 / (2 * k + 1) as f32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let out = &mut dst[y * w..(y + 1) * w];
        let mut s = row[0] * k as f32;
        for i in 0..=k {
            s += row[i.min(w - 1)];
        }
        for x in 0..w {
            out[x] = s * inv;
            s += row[(x + k + 1).min(w - 1)] - row[x.saturating_sub(k)];
        }
    }
}

fn box_v(src: &[f32], dst: &mut [f32], w: usize, h: usize, k: usize, acc: &mut [f32]) {
    let inv = 1.0 / (2 * k + 1) as f32;
    for x in 0..w {
        acc[x] = src[x] * k as f32;
    }
    for i in 0..=k {
        let row = &src[i.min(h - 1) * w..i.min(h - 1) * w + w];
        for x in 0..w {
            acc[x] += row[x];
        }
    }
    for y in 0..h {
        let out = &mut dst[y * w..(y + 1) * w];
        for x in 0..w {
            out[x] = acc[x] * inv;
        }
        let add = &src[(y + k + 1).min(h - 1) * w..(y + k + 1).min(h - 1) * w + w];
        let sub = &src[y.saturating_sub(k) * w..y.saturating_sub(k) * w + w];
        for x in 0..w {
            acc[x] += add[x] - sub[x];
        }
    }
}

/// Blurs `src` into `dst` (two box passes each way). `tmp` and `acc` are scratch.
fn blur(src: &[f32], dst: &mut [f32], tmp: &mut [f32], acc: &mut [f32], w: usize, h: usize, k: usize) {
    box_h(src, tmp, w, h, k);
    box_v(tmp, dst, w, h, k, acc);
    box_h(dst, tmp, w, h, k);
    box_v(tmp, dst, w, h, k, acc);
}

// ---------------------------------------------------------------------------------------------
// Skin detection
// ---------------------------------------------------------------------------------------------

struct MaskCfg {
    hue: f32,
    range: f32,
    dark: f32,
    bright: f32,
    vivid: f32,
}

#[inline]
fn skin_mask(r: f32, g: f32, b: f32, k: &MaskCfg) -> f32 {
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let c = mx - mn;
    if c < 0.04 || mx < 0.03 {
        return 0.0;
    }
    let h = if mx == r {
        let t = (g - b) / c;
        60.0 * if t < 0.0 { t + 6.0 } else { t }
    } else if mx == g {
        60.0 * ((b - r) / c + 2.0)
    } else {
        60.0 * ((r - g) / c + 4.0)
    };
    let mut dh = (h - k.hue).abs();
    if dh > 180.0 {
        dh = 360.0 - dh;
    }
    let wh = 1.0 - sstep(k.range * 0.7, k.range * 1.25, dh);
    if wh <= 0.0 {
        return 0.0;
    }
    let ws = 1.0 - sstep(0.82, 0.95, c / mx);
    let wc = ws * sstep(0.07, 0.13, c) * (1.0 - sstep(k.vivid * 0.85, k.vivid * 1.15, c));
    let wv = sstep(k.dark * 0.7, k.dark * 1.3 + 0.01, mx) * (1.0 - sstep(k.bright, k.bright + 0.08, mx));
    wh * wc * wv
}

// ---------------------------------------------------------------------------------------------
// Look-up tables
// ---------------------------------------------------------------------------------------------

const CURVE_N: usize = 1024;

/// Tone curve factor (curve(L) / L) for lightness, shadows, highlights, contrast.
fn curve_lut(l: &Look) -> Vec<f32> {
    (0..CURVE_N)
        .map(|i| {
            let l0 = i as f32 / (CURVE_N - 1) as f32;
            if l0 < 0.004 {
                return 1.0;
            }
            let mut x = l0;
            x = x.powf((-l.lightness * 0.9).exp2());
            let sw = 1.0 - sstep(0.0, 0.5, x);
            x *= 1.0 - 0.4 * l.shadow_depth * sw;
            let hw = sstep(0.28, 0.9, x);
            x += l.highlights * 0.10 * hw * (1.0 - x * 0.5);
            let s = x.clamp(0.0, 1.0);
            let s = s * s * (3.0 - 2.0 * s);
            x += l.contrast * 0.6 * (s - x);
            (x.clamp(0.0, 1.2) / l0).clamp(0.35, 3.0)
        })
        .collect()
}

/// Per-brightness colour ratio (luma-normalised) of a tone family.
fn tone_lut(tone: usize) -> Vec<[f32; 3]> {
    // (hue, saturation at shadow / mid / light)
    let (hue, s) = match tone {
        1 => (6.0, [0.62, 0.42, 0.30]),
        2 => (18.0, [0.60, 0.40, 0.28]),
        3 => (30.0, [0.66, 0.48, 0.34]),
        4 => (38.0, [0.50, 0.34, 0.22]),
        5 => (24.0, [0.78, 0.58, 0.40]),
        6 => (16.0, [0.82, 0.62, 0.42]),
        7 => (8.0, [0.85, 0.66, 0.46]),
        _ => (20.0, [0.0, 0.0, 0.0]),
    };
    let stops: Vec<[f32; 3]> = s
        .iter()
        .map(|&sat| {
            let c = hsv_rgb(hue, sat, 1.0);
            let l = luma(c).max(0.05);
            [c[0] / l, c[1] / l, c[2] / l]
        })
        .collect();
    (0..256)
        .map(|i| {
            let l = i as f32 / 255.0;
            let (a, b, t) = if l < 0.42 { (0, 1, sstep(0.12, 0.42, l)) } else { (1, 2, sstep(0.42, 0.80, l)) };
            let t = if l < 0.12 { 0.0 } else { t };
            let (a, b) = if l < 0.12 { (0, 0) } else { (a, b) };
            [lerp(stops[a][0], stops[b][0], t), lerp(stops[a][1], stops[b][1], t), lerp(stops[a][2], stops[b][2], t)]
        })
        .collect()
}

/// Per-brightness weights (shadow, highlight, mid, glow bell, sheen shape), 256 entries.
fn weight_lut() -> Vec<[f32; 5]> {
    (0..256)
        .map(|i| {
            let l = i as f32 / 255.0;
            let sw = 1.0 - sstep(0.10, 0.45, l);
            let hw = sstep(0.32, 0.85, l);
            let d = (l - 0.34) / 0.17;
            let sh = sstep(0.28, 0.75, l);
            [sw, hw, (1.0 - sw - hw).max(0.0), (-d * d).exp(), sh * sh.sqrt()]
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The filter
// ---------------------------------------------------------------------------------------------

pub fn process(px: &mut [f32], w: usize, h: usize, ch: usize, alpha: bool, depth: u32, json: &str) -> i32 {
    let cfg = Cfg::parse(json);
    if cfg.view == View::Before || (cfg.strength <= 0.0 && cfg.view == View::Result) {
        return 0;
    }
    let n = w * h;
    let look = cfg.look;
    let mk = MaskCfg { hue: cfg.skin_hue, range: cfg.hue_range, dark: cfg.dark, bright: cfg.bright, vivid: cfg.vivid };
    let hi = if depth >= 32 { 16.0 } else { 1.0 };

    // --- 1. skin weight and weighted colour planes
    let mut planes: Vec<Vec<f32>> = Vec::new();
    for _ in 0..4 {
        let mut v: Vec<f32> = Vec::new();
        if v.try_reserve_exact(n).is_err() {
            return 4;
        }
        v.resize(n, 0.0);
        planes.push(v);
    }
    for i in 0..n {
        let o = i * ch;
        let a = if alpha { px[o + 3].clamp(0.0, 1.0) } else { 1.0 };
        let (r, g, b) = (px[o].clamp(0.0, 1.0), px[o + 1].clamp(0.0, 1.0), px[o + 2].clamp(0.0, 1.0));
        let m = if cfg.skin_only { skin_mask(r, g, b, &mk) * a } else { a };
        planes[0][i] = r * m;
        planes[1][i] = g * m;
        planes[2][i] = b * m;
        planes[3][i] = m;
    }

    let r1 = cfg.detail_radius;
    let big = look.blend > 0.005 || (cfg.skin_only && cfg.edge_soft > 0.005);
    let mut tmp = vec![0.0f32; n];
    let mut acc = vec![0.0f32; w];
    let mut near: Vec<Vec<f32>> = Vec::new();
    let mut far: Vec<Vec<f32>> = Vec::new();
    for p in &planes {
        let mut d = vec![0.0f32; n];
        blur(p, &mut d, &mut tmp, &mut acc, w, h, r1);
        near.push(d);
        if big {
            let mut d2 = vec![0.0f32; n];
            blur(p, &mut d2, &mut tmp, &mut acc, w, h, r1 * 2);
            far.push(d2);
        }
    }

    // --- 2. tables
    let curve = curve_lut(&look);
    let wl = weight_lut();
    let tone_map = if cfg.tone > 0 { Some(tone_lut(cfg.tone)) } else { None };
    let ang = look.hue * 12.0_f32.to_radians();
    let (hs, hc) = (ang.sin(), ang.cos());
    let hm = [
        [0.213 + hc * 0.787 - hs * 0.213, 0.715 - hc * 0.715 - hs * 0.715, 0.072 - hc * 0.072 + hs * 0.928],
        [0.213 - hc * 0.213 + hs * 0.143, 0.715 + hc * 0.285 + hs * 0.140, 0.072 - hc * 0.072 - hs * 0.283],
        [0.213 - hc * 0.213 - hs * 0.787, 0.715 - hc * 0.715 + hs * 0.715, 0.072 + hc * 0.928 + hs * 0.072],
    ];
    let do_hue = look.hue.abs() > 0.001;
    let use_tex = look.texture > 0.005;
    let use_grain = look.grain > 0.005;
    let (sa, ca) = cfg.brush_angle.sin_cos();
    let s_b = cfg.brush_scale;
    let grain_p = (s_b * 0.4).max(2.0);
    let col_sin: Vec<f32> = if use_grain { (0..w).map(|x| (TAU * (cfg.gx + x as f32) / grain_p).sin()).collect() } else { Vec::new() };
    let split_x = cfg.split * cfg.canvas_w;

    // --- 3. per pixel
    for iy in 0..h {
        let row_sin = if use_grain { (TAU * (cfg.gy + iy as f32) / grain_p).sin() } else { 0.0 };
        for ix in 0..w {
            let i = iy * w + ix;
            let o = i * ch;
            let a = if alpha { px[o + 3] } else { 1.0 };
            if a <= 0.0 {
                continue;
            }
            let c0 = [px[o], px[o + 1], px[o + 2]];
            let c0c = [c0[0].clamp(0.0, 1.0), c0[1].clamp(0.0, 1.0), c0[2].clamp(0.0, 1.0)];

            // soft skin mask
            let m_raw = planes[3][i];
            let m_soft = if cfg.skin_only {
                let dens = if big { far[3][i] } else { near[3][i] };
                let d = sstep(0.12, 0.9, dens);
                (m_raw + (d - m_raw) * cfg.edge_soft * 0.8).clamp(0.0, 1.0)
            } else {
                1.0
            };

            let mut out = c0;
            if m_soft > 0.001 || cfg.view == View::Mask {
                // base (mask-weighted) and detail
                let wn = near[3][i];
                let base = if wn > 1e-4 { [near[0][i] / wn, near[1][i] / wn, near[2][i] / wn] } else { c0c };
                let detail = [c0c[0] - base[0], c0c[1] - base[1], c0c[2] - base[2]];
                let mut c = base;
                if look.blend > 0.005 {
                    let wf = far[3][i];
                    if wf > 1e-4 {
                        let fb = [far[0][i] / wf, far[1][i] / wf, far[2][i] / wf];
                        let t = (look.blend * 0.9).min(1.0);
                        c = [lerp(c[0], fb[0], t), lerp(c[1], fb[1], t), lerp(c[2], fb[2], t)];
                    }
                }
                let l0 = luma(c).clamp(0.0, 1.0);

                // tone family
                if let Some(tm) = &tone_map {
                    let r = tm[(l0 * 255.0) as usize];
                    let t = cfg.tone_amount;
                    c = [lerp(c[0], r[0] * l0, t), lerp(c[1], r[1] * l0, t), lerp(c[2], r[2] * l0, t)];
                }

                // tone curve
                let f = curve[(l0 * (CURVE_N - 1) as f32) as usize];
                c = [c[0] * f, c[1] * f, c[2] * f];
                let l1 = luma(c).clamp(0.0, 1.0);
                let [sw, hw, mw, gbell, sheen_shape] = wl[(l1 * 255.0) as usize];

                // colour: warmth, redness, golden undertone, warm shadows (luma-preserving)
                let (mut mr, mut mg, mut mb) = (1.0f32, 1.0f32, 1.0f32);
                let wv = look.warmth;
                mr *= 1.0 + 0.11 * wv;
                mg *= 1.0 + 0.015 * wv;
                mb *= 1.0 - 0.17 * wv;
                let wr = (0.35 + 0.45 * mw + 0.25 * sw) * look.redness;
                mr *= 1.0 + 0.16 * wr;
                mg *= 1.0 - 0.11 * wr;
                mb *= 1.0 - 0.05 * wr;
                let wg = (0.25 + 0.45 * mw + 0.55 * hw) * look.golden;
                mr *= 1.0 + 0.06 * wg;
                mg *= 1.0 + 0.07 * wg;
                mb *= 1.0 - 0.22 * wg;
                let ws = sw * look.shadow_warm;
                mr *= 1.0 + 0.20 * ws;
                mg *= 1.0 + 0.01 * ws;
                mb *= 1.0 - 0.22 * ws;
                c = [c[0] * mr.max(0.2), c[1] * mg.max(0.2), c[2] * mb.max(0.2)];
                let l2 = luma(c);
                if l2 > 1e-4 {
                    let k = l1 / l2;
                    c = [c[0] * k, c[1] * k, c[2] * k];
                }

                // subsurface glow: warm red light in the transition between light and shadow
                if look.glow > 0.005 {
                    let gb = gbell * look.glow;
                    c = [c[0] * (1.0 + 0.22 * gb), c[1] * (1.0 + 0.03 * gb), c[2] * (1.0 - 0.08 * gb)];
                }

                // saturation, then hue
                if look.saturation.abs() > 0.001 {
                    let l = luma(c);
                    let s = (1.0 + 0.7 * look.saturation * (1.0 - 0.3 * hw)).max(0.0);
                    c = [l + (c[0] - l) * s, l + (c[1] - l) * s, l + (c[2] - l) * s];
                }
                if do_hue {
                    c = [
                        hm[0][0] * c[0] + hm[0][1] * c[1] + hm[0][2] * c[2],
                        hm[1][0] * c[0] + hm[1][1] * c[1] + hm[1][2] * c[2],
                        hm[2][0] * c[0] + hm[2][1] * c[1] + hm[2][2] * c[2],
                    ];
                }

                // oil finish: satin sheen on the lights
                if look.sheen > 0.005 {
                    let lift = (0.22 * look.sheen * sheen_shape).min(0.5);
                    c = [lerp(c[0], 1.0, lift), lerp(c[1], 0.93, lift), lerp(c[2], 0.82, lift)];
                }

                // oil finish: directional brush texture and canvas grain
                let mut tf = 1.0f32;
                if use_tex || use_grain {
                    let gxp = cfg.gx + ix as f32;
                    let gyp = cfg.gy + iy as f32;
                    if use_tex {
                        let u = gxp * ca + gyp * sa;
                        let v = -gxp * sa + gyp * ca;
                        let n1 = vnoise(u / (s_b * 3.0), v / s_b);
                        let n2 = vnoise(u / (s_b * 1.4) + 17.3, v / (s_b * 0.45) + 9.1);
                        tf += 0.17 * look.texture * (0.65 * n1 + 0.35 * n2) * (0.55 + 0.45 * (1.0 - sw * 0.5));
                    }
                    if use_grain {
                        let (sx, sy) = (col_sin[ix], row_sin);
                        tf += 0.06 * look.grain * (0.4 * (sx + sy) + 0.2 * sx * sy);
                    }
                }
                let df = f.clamp(0.6, 1.6) * cfg.detail_keep;
                c = [c[0] * tf + detail[0] * df, c[1] * tf + detail[1] * df, c[2] * tf + detail[2] * df];
                let res = [c[0].clamp(0.0, hi), c[1].clamp(0.0, hi), c[2].clamp(0.0, hi)];

                let wgt = m_soft * cfg.strength;
                out = match cfg.view {
                    View::Mask => {
                        let k = 0.7 * m_soft;
                        [c0c[0] * (1.0 - k), c0c[1] * (1.0 - k) + k, c0c[2] * (1.0 - k) + 0.35 * k]
                    }
                    View::Split => {
                        let dx = cfg.gx + ix as f32 - split_x;
                        if dx.abs() < 1.5 {
                            [1.0, 1.0, 1.0]
                        } else if dx < 0.0 {
                            c0
                        } else {
                            [lerp(c0[0], res[0], wgt), lerp(c0[1], res[1], wgt), lerp(c0[2], res[2], wgt)]
                        }
                    }
                    _ => [lerp(c0[0], res[0], wgt), lerp(c0[1], res[1], wgt), lerp(c0[2], res[2], wgt)],
                };
            } else if cfg.view == View::Split {
                let dx = cfg.gx + ix as f32 - split_x;
                if dx.abs() < 1.5 {
                    out = [1.0, 1.0, 1.0];
                }
            }
            px[o] = out[0];
            px[o + 1] = out[1];
            px[o + 2] = out[2];
        }
    }
    0
}

#[cfg(test)]
mod tests;
