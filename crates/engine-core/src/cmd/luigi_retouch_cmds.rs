//! Luigi Retouching: on-device portrait retouching. Every step that is turned on becomes its own
//! pixel layer inside a "Luigi Retouching" group above the photo, with its strength as the layer
//! opacity, so each one can be lowered, raised, hidden or painted on. The photo is never changed.

use labsgraphics_algo::faces::{self, Face};
use labsgraphics_algo::matting::box_mean;
use labsgraphics_doc::{Layer, LayerContent};
use labsgraphics_geom::Rect;
use serde_json::{Value, json};

use crate::commands::{CommandSpec, layer_param};
use crate::{EngineError, Result, Session};

const CMD: &str = "layer.luigiRetouch";

/// The steps: parameter name, layer name and Auto Retouch strength in percent.
pub const STEPS: [(&str, &str, f32); 13] = [
    ("heal", "Heal Blemishes", 100.0),
    ("dust", "Dust", 100.0),
    ("fabric", "Fabric", 0.0),
    ("backdrop", "Clean Backdrop", 50.0),
    ("smooth", "Smooth Skin", 85.0),
    ("tone", "Even Skin Tone", 60.0),
    ("dodgeBurn", "Dodge & Burn", 25.0),
    ("volumes", "Portrait Volumes", 0.0),
    ("matte", "Mattify Shine", 55.0),
    ("vessels", "Eye Vessels", 70.0),
    ("eyes", "Eye Brilliance", 55.0),
    ("teeth", "Whiten Teeth", 50.0),
    // Hidden when made, and not part of Auto Retouch: a mask to select or paint with.
    ("skinMask", "Skin Mask", 0.0),
];

type Px = [f32; 4];

fn luma(p: &Px) -> f32 {
    0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]
}

fn chroma(p: &Px) -> (f32, f32) {
    let y = luma(p);
    ((p[2] - y) * 0.564, (p[0] - y) * 0.713)
}

fn ramp(v: f32, lo: f32, hi: f32) -> f32 {
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// How much `(x, y)` is inside the ellipse at `c` with radii `rx`, `ry` (soft edge).
fn ellipse(x: usize, y: usize, c: [f32; 2], rx: f32, ry: f32) -> f32 {
    let (dx, dy) = ((x as f32 - c[0]) / rx.max(1.0), (y as f32 - c[1]) / ry.max(1.0));
    ramp(1.0 - (dx * dx + dy * dy).sqrt(), 0.0, 0.35)
}

struct Img {
    w: usize,
    h: usize,
}

impl Img {
    fn blur(&self, v: &[f32], r: usize) -> Vec<f32> {
        box_mean(&box_mean(v, self.w, self.h, r.max(1)), self.w, self.h, r.max(1))
    }

    /// The blur of `v` counting only where `weight` is high; `v` itself where nothing counts.
    fn blur_within(&self, v: &[f32], weight: &[f32], r: usize) -> Vec<f32> {
        let num: Vec<f32> = v.iter().zip(weight).map(|(v, m)| v * m).collect();
        let num = self.blur(&num, r);
        let den = self.blur(weight, r);
        num.iter().zip(&den).zip(v).map(|((n, d), v)| if *d > 1e-4 { n / d } else { *v }).collect()
    }
}

/// Where the skin is: by the colour of the faces found, or by a general skin range without one.
fn skin_mask(img: &Img, px: &[Px], found: &[Face], unit: f32) -> Vec<f32> {
    let (mut cb, mut cr, mut n) = (0.0f64, 0.0f64, 0u32);
    for f in found {
        let [fx, fy, fw, fh] = f.rect;
        for y in (fy + fh * 0.45).max(0.0) as usize..((fy + fh * 0.68) as usize).min(img.h) {
            for x in (fx + fw * 0.2).max(0.0) as usize..((fx + fw * 0.8) as usize).min(img.w) {
                if let Some(p) = px.get(y * img.w + x) {
                    let c = chroma(p);
                    cb += c.0 as f64;
                    cr += c.1 as f64;
                    n += 1;
                }
            }
        }
    }
    let model = (n > 0).then(|| ((cb / n as f64) as f32, (cr / n as f64) as f32));
    let raw: Vec<f32> = px
        .iter()
        .map(|p| {
            let (b, r) = chroma(p);
            let near = match model {
                Some((mb, mr)) => 1.0 - ramp(((b - mb).powi(2) + (r - mr).powi(2)).sqrt(), 0.035, 0.085),
                None => ramp(r, 0.01, 0.035) * (1.0 - ramp(r, 0.17, 0.22)) * ramp(-b, 0.0, 0.025) * ramp(p[0] - p[2], 0.02, 0.07),
            };
            near * ramp(luma(p), 0.07, 0.16) * p[3]
        })
        .collect();
    let soft = img.blur(&raw, (unit / 150.0) as usize + 1);
    let mut mask: Vec<f32> = soft.iter().zip(&raw).map(|(s, r)| ramp(*s, 0.25, 0.75) * ramp(*r + *s, 0.2, 0.8)).collect();
    // Eyes, brows and lips keep their detail.
    for f in found {
        let [right, left, _, m0, m1] = f.landmarks;
        let gap = (left[0] - right[0]).hypot(left[1] - right[1]);
        let mouth = [(m0[0] + m1[0]) / 2.0, (m0[1] + m1[1]) / 2.0];
        let wide = (m1[0] - m0[0]).hypot(m1[1] - m0[1]);
        for y in 0..img.h {
            for x in 0..img.w {
                let keep = ellipse(x, y, right, gap * 0.42, gap * 0.3)
                    .max(ellipse(x, y, left, gap * 0.42, gap * 0.3))
                    .max(ellipse(x, y, mouth, wide * 0.85, wide * 0.5));
                mask[y * img.w + x] *= 1.0 - keep;
            }
        }
    }
    mask
}

/// The plain backdrop: what can be reached from the picture's border without crossing an edge.
fn backdrop_mask(img: &Img, y: &[f32], skin: &[f32]) -> Vec<f32> {
    let soft = img.blur(y, 2);
    let mut mask = vec![0.0f32; y.len()];
    let mut todo: Vec<usize> = (0..y.len()).filter(|i| (i % img.w == 0 || i % img.w == img.w - 1 || *i < img.w) && skin[*i] < 0.2).collect();
    for &i in &todo {
        mask[i] = 1.0;
    }
    while let Some(i) = todo.pop() {
        let (x, row) = (i % img.w, i / img.w);
        let next = [(x > 0).then(|| i - 1), (x + 1 < img.w).then(|| i + 1), (row > 0).then(|| i - img.w), (row + 1 < img.h).then(|| i + img.w)];
        for n in next.into_iter().flatten() {
            if mask[n] == 0.0 && skin[n] < 0.2 && (soft[n] - soft[i]).abs() < 0.012 {
                mask[n] = 1.0;
                todo.push(n);
            }
        }
    }
    mask
}

/// One step's pixels: the new colour, with the alpha saying where it applies.
fn step(key: &str, img: &Img, cur: &[Px], skin: &[f32], found: &[Face], unit: f32) -> Vec<Px> {
    let y: Vec<f32> = cur.iter().map(luma).collect();
    let r = |div: f32| ((unit / div) as usize).max(1);
    let lit = |p: &Px, d: f32, a: f32| [(p[0] + d).clamp(0.0, 1.0), (p[1] + d).clamp(0.0, 1.0), (p[2] + d).clamp(0.0, 1.0), a.clamp(0.0, 1.0)];
    let channel = |c: usize| -> Vec<f32> { cur.iter().map(|p| p[c]).collect() };
    match key {
        "heal" => {
            let near = img.blur_within(&y, skin, r(45.0));
            let red: Vec<f32> = cur.iter().map(|p| chroma(p).1).collect();
            let near_red = img.blur_within(&red, skin, r(45.0));
            let spot: Vec<f32> = (0..cur.len()).map(|i| (ramp(near[i] - y[i], 0.025, 0.065).max(ramp(red[i] - near_red[i], 0.015, 0.04)) * skin[i]).clamp(0.0, 1.0)).collect();
            let grown: Vec<f32> = img.blur(&spot, r(220.0)).iter().map(|v| ramp(*v, 0.08, 0.35)).collect();
            let clean: Vec<f32> = (0..cur.len()).map(|i| skin[i] * (1.0 - grown[i])).collect();
            let [cr, cg, cb] = [0, 1, 2].map(|c| img.blur_within(&channel(c), &clean, r(30.0)));
            (0..cur.len()).map(|i| [cr[i], cg[i], cb[i], grown[i] * skin[i]]).collect()
        }
        // Frequency separation: the band between pore texture and face shading holds bumps, spots and blotches.
        // It is taken out within the skin, strong edges (nostrils, lids, jaw) excepted; pores stay.
        "smooth" => {
            let (fine_r, mid_r) = (r(220.0), r(16.0));
            let fine = [0, 1, 2].map(|c| img.blur_within(&channel(c), skin, fine_r));
            let mid = [0, 1, 2].map(|c| img.blur_within(&channel(c), skin, mid_r));
            let band: Vec<f32> = (0..cur.len()).map(|i| (0..3).map(|c| (fine[c][i] - mid[c][i]).abs()).sum::<f32>() / 3.0).collect();
            let edge = img.blur(&band, r(60.0));
            (0..cur.len())
                .map(|i| {
                    let k = 1.0 - ramp(edge[i], 0.05, 0.11);
                    let mut out = [0.0, 0.0, 0.0, skin[i]];
                    for c in 0..3 {
                        out[c] = (cur[i][c] - (fine[c][i] - mid[c][i]) * k).clamp(0.0, 1.0);
                    }
                    out
                })
                .collect()
        }
        "tone" => {
            let diff = [0, 1, 2].map(|c| {
                let d: Vec<f32> = cur.iter().zip(&y).map(|(p, y)| p[c] - y).collect();
                img.blur_within(&d, skin, r(8.0))
            });
            (0..cur.len()).map(|i| [(y[i] + diff[0][i]).clamp(0.0, 1.0), (y[i] + diff[1][i]).clamp(0.0, 1.0), (y[i] + diff[2][i]).clamp(0.0, 1.0), skin[i]]).collect()
        }
        "dodgeBurn" => {
            let low = img.blur_within(&y, skin, r(35.0));
            let wide = img.blur_within(&y, skin, r(8.0));
            (0..cur.len()).map(|i| lit(&cur[i], (wide[i] - low[i]) * 0.6, skin[i])).collect()
        }
        "matte" => {
            let wide = img.blur_within(&y, skin, r(6.0));
            (0..cur.len()).map(|i| { let over = (y[i] - wide[i] - 0.03).max(0.0); lit(&cur[i], -over * 0.7, skin[i] * ramp(over, 0.0, 0.04)) }).collect()
        }
        "dust" => {
            // Small specks that stand out from a plain surface, away from the skin.
            let near = img.blur(&y, r(90.0));
            let dev: Vec<f32> = y.iter().zip(&near).map(|(a, b)| (a - b).abs()).collect();
            let busy = img.blur(&dev, r(12.0));
            let spot: Vec<f32> = (0..cur.len()).map(|i| ramp(dev[i] - busy[i] * 2.5, 0.025, 0.06) * (1.0 - skin[i])).collect();
            let grown: Vec<f32> = img.blur(&spot, r(300.0)).iter().map(|v| ramp(*v, 0.05, 0.3)).collect();
            let clean: Vec<f32> = grown.iter().map(|v| 1.0 - v).collect();
            let [cr, cg, cb] = [0, 1, 2].map(|c| img.blur_within(&channel(c), &clean, r(45.0)));
            (0..cur.len()).map(|i| [cr[i], cg[i], cb[i], grown[i] * cur[i][3]]).collect()
        }
        "fabric" => {
            // Softens small creases and lint on clothing; strong edges and the weave stay.
            let back = backdrop_mask(img, &y, skin);
            let fine = img.blur(&y, r(250.0));
            let mid = img.blur(&y, r(40.0));
            (0..cur.len())
                .map(|i| {
                    let d = fine[i] - mid[i];
                    let small = 1.0 - ramp(d.abs(), 0.04, 0.1);
                    lit(&cur[i], -d * 0.8 * small, (1.0 - skin[i]) * (1.0 - back[i]) * cur[i][3])
                })
                .collect()
        }
        "backdrop" => {
            let back = backdrop_mask(img, &y, skin);
            let inner: Vec<f32> = img.blur(&back, r(60.0)).iter().zip(&back).map(|(s, b)| ramp(*s, 0.6, 1.0) * b).collect();
            let [cr, cg, cb] = [0, 1, 2].map(|c| img.blur_within(&channel(c), &back, r(14.0)));
            (0..cur.len()).map(|i| [cr[i], cg[i], cb[i], inner[i] * cur[i][3]]).collect()
        }
        "volumes" => {
            // Deepens the face's own light and shade.
            let low = img.blur_within(&y, skin, r(10.0));
            let wide = img.blur_within(&y, skin, r(2.0));
            (0..cur.len()).map(|i| lit(&cur[i], ((low[i] - wide[i]) * 0.5).clamp(-0.08, 0.08), skin[i])).collect()
        }
        "skinMask" => skin.iter().map(|a| [1.0, 1.0, 1.0, *a]).collect(),
        "eyes" | "teeth" | "vessels" => {
            let local = img.blur(&y, r(90.0));
            let mut out: Vec<Px> = cur.iter().map(|p| [p[0], p[1], p[2], 0.0]).collect();
            for f in found {
                let [right, left, _, m0, m1] = f.landmarks;
                let gap = (left[0] - right[0]).hypot(left[1] - right[1]);
                let mouth = [(m0[0] + m1[0]) / 2.0, (m0[1] + m1[1]) / 2.0];
                let wide = (m1[0] - m0[0]).hypot(m1[1] - m0[1]);
                for py in 0..img.h {
                    for px in 0..img.w {
                        let i = py * img.w + px;
                        if key == "eyes" {
                            let a = ellipse(px, py, right, gap * 0.24, gap * 0.15).max(ellipse(px, py, left, gap * 0.24, gap * 0.15));
                            if a > 0.0 {
                                out[i] = lit(&cur[i], (y[i] - local[i]) * 0.55 + 0.035 * y[i], a);
                            }
                        } else if key == "vessels" {
                            let p = &cur[i];
                            let a = ellipse(px, py, right, gap * 0.3, gap * 0.17).max(ellipse(px, py, left, gap * 0.3, gap * 0.17));
                            let red = ramp(p[0] - (p[1] + p[2]) / 2.0, 0.03, 0.12) * ramp(y[i], 0.25, 0.45);
                            if a * red > 0.0 {
                                let calm = [p[0] + (y[i] - p[0]) * 0.75, p[1] + (y[i] - p[1]) * 0.75, p[2] + (y[i] - p[2]) * 0.75, 1.0];
                                out[i] = lit(&calm, 0.0, a * red);
                            }
                        } else {
                            let p = &cur[i];
                            let hi = p[0].max(p[1]).max(p[2]);
                            let sat = if hi > 0.0 { (hi - p[0].min(p[1]).min(p[2])) / hi } else { 0.0 };
                            let a = ellipse(px, py, mouth, wide * 0.55, wide * 0.28) * ramp(y[i], 0.3, 0.45) * (1.0 - ramp(sat, 0.3, 0.45));
                            if a > 0.0 {
                                let white = [p[0] + (y[i] - p[0]) * 0.65, p[1] + (y[i] - p[1]) * 0.65, p[2] + (y[i] - p[2]) * 0.65, 1.0];
                                out[i] = lit(&white, 0.06, a);
                            }
                        }
                    }
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

fn pixel_layer(s: &Session, p: &Value) -> Result<labsgraphics_doc::LayerId> {
    let id = layer_param(s, p)?;
    let doc = &s.active().ok_or(EngineError::NoDocument)?.doc;
    let layer = doc.layer(id).ok_or(EngineError::NoLayer(id))?;
    if !matches!(layer.content, LayerContent::Raster(_)) {
        return Err(EngineError::Other("Select the photo layer first: Luigi Retouching works on a pixel layer".into()));
    }
    Ok(id)
}

fn enabled(s: &Session) -> std::result::Result<(), String> {
    pixel_layer(s, &Value::Null).map(|_| ()).map_err(|e| e.to_string())
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let id = pixel_layer(s, p)?;
    // No strengths given means Auto Retouch.
    // Live preview: every step gets a layer, even at strength 0, so sliders only have to change opacities.
    let live = p.get("live").and_then(Value::as_bool).unwrap_or(false);
    let auto = !live && STEPS.iter().all(|(key, ..)| p.get(*key).is_none());
    let wanted: Vec<(&'static str, &'static str, f32)> = STEPS
        .iter()
        .map(|&(key, name, default)| (key, name, p.get(key).and_then(Value::as_f64).map_or(if auto { default } else { 0.0 }, |v| v as f32)))
        .filter(|(.., strength)| live || *strength > 0.0)
        .collect();
    if wanted.is_empty() {
        return Err(EngineError::Other("turn on at least one retouching step".into()));
    }
    crate::jobs::edit_job(
        s,
        "Luigi Retouching",
        move |doc, _, ctx| {
            ctx.progress(0.05, "Reading photo");
            let surface = doc.layer(id).and_then(Layer::surface).ok_or(EngineError::NoLayer(id))?;
            let area: Rect = surface.content_bounds().intersect(&doc.bounds());
            if area.is_empty() {
                return Err(EngineError::Other("the layer is empty".into()));
            }
            let img = Img { w: area.width() as usize, h: area.height() as usize };
            let mut cur = vec![[0.0f32; 4]; img.w * img.h];
            surface.read_rgba_into(area, &mut cur);
            ctx.progress(0.15, "Finding faces");
            let found = faces::detect(&cur, img.w, img.h, 0.6).unwrap_or_default();
            let unit = found.first().map_or(img.w.min(img.h) as f32 * 0.4, |f| f.rect[2]);
            let skin = skin_mask(&img, &cur, &found, unit);
            let format = doc.pixel_format();
            let channels = format.channels();
            let mut layers = Vec::new();
            let mut skipped = Vec::new();
            for (n, (key, name, strength)) in wanted.iter().enumerate() {
                if ctx.cancelled() {
                    return Err(EngineError::Cancelled);
                }
                ctx.progress(0.2 + 0.75 * n as f32 / wanted.len() as f32, name);
                let out = step(key, &img, &cur, &skin, &found, unit);
                if !out.iter().any(|p| p[3] > 0.004) {
                    skipped.push(*name);
                    continue;
                }
                let mut layer = Layer::raster(*name, format);
                layer.opacity = (strength / 100.0).clamp(0.0, 1.0);
                if let Some(surface) = layer.surface_mut() {
                    let mut data = vec![0.0f32; out.len() * channels];
                    for (px, to) in out.iter().zip(data.chunks_exact_mut(channels)) {
                        if px[3] > 0.004 {
                            labsgraphics_raster::from_rgba_into(&format, *px, to);
                        }
                    }
                    surface.write_region(area, &data);
                }
                if *key == "skinMask" {
                    layer.visible = false;
                    layers.push(layer);
                    continue;
                }
                // The next step works on what is visible after this one.
                // In a preview later steps build on the Auto strengths, whatever the sliders say.
                let built_on = if live { STEPS.iter().find(|s| s.0 == *key).map_or(0.0, |s| s.2 / 100.0) } else { layer.opacity };
                for (c, o) in cur.iter_mut().zip(&out) {
                    let a = o[3] * built_on;
                    for k in 0..3 {
                        c[k] += (o[k] - c[k]) * a;
                    }
                }
                layers.push(layer);
            }
            if layers.is_empty() {
                return Err(EngineError::Other("nothing to retouch: no skin or face was found".into()));
            }
            let names: Vec<String> = layers.iter().map(|l| l.name.clone()).collect();
            doc.insert_above(Some(id), Layer::group("Luigi Retouching", layers));
            Ok((names, skipped, found.len()))
        },
        |(layers, skipped, found)| json!({ "layers": layers, "skipped": skipped, "faces": found }),
    )
}

/// Luigi Retouching command spec (its panel is in the Graphics workspace).
pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: CMD,
        label: "Luigi Retouching",
        menu: &[],
        shortcut: None,
        params: r##"{"layer":id?,"heal":0..100,"dust":0..100,"fabric":0..100,"backdrop":0..100,"smooth":0..100,"tone":0..100,"dodgeBurn":0..100,"volumes":0..100,"matte":0..100,"vessels":0..100,"eyes":0..100,"teeth":0..100,"skinMask":0..100,"live":bool?} → {layers,skipped,faces} (no strengths = Auto Retouch; one layer per step in a group)"##,
        enabled,
        run,
        journal: true,
    }]
}
