//! `paint.knifePortrait`: Auto Knife Portrait of the visible picture, on a NEW layer above everything, as
//! one history step: the person on one layer and the background on another. The layers below are never modified. A selection, if there is one, marks the person.
use super::{EngineError, Rect, Result, Session, Value, bad, damage_json, json};
use labsgraphics_doc::Layer;
use labsgraphics_engine_core::layer_place::{Place, insert_new};
use labsgraphics_paint::knife_portrait::{Backdrop, KnifeLook, PaintStyle, Palette, knife_layers};
use labsgraphics_raster::from_rgba_into;

const CMD: &str = "paint.knifePortrait";
/// The largest print size: 40 inches at 150 pixels per inch.
const MAX_PRINT_SIDE: u64 = 6000;

pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let mut look = KnifeLook::default();
    for (name, slot) in [
        ("size", &mut look.size),
        ("colour", &mut look.colour),
        ("thickness", &mut look.thickness),
        ("likeness", &mut look.likeness),
        ("background", &mut look.background),
        ("contrast", &mut look.contrast),
    ] {
        if let Some(v) = p.get(name).filter(|v| !v.is_null()) {
            let n = v.as_f64().filter(|n| (0.0..=1.0).contains(n));
            *slot = n.ok_or_else(|| bad(CMD, &format!("`{name}` must be a number from 0 to 1")))? as f32;
        }
    }
    if let Some(seed) = p.get("seed").and_then(Value::as_u64) {
        look.seed = seed as u32;
    }
    look.style = match p.get("style").filter(|v| !v.is_null()).map(Value::as_str) {
        None | Some(Some("knife")) => PaintStyle::Knife,
        Some(Some("impasto")) => PaintStyle::Impasto,
        Some(Some("acrylic")) => PaintStyle::Acrylic,
        _ => return Err(bad(CMD, "`style` must be \"knife\", \"impasto\" or \"acrylic\"")),
    };
    let rgb = |v: &Value| -> Option<[f32; 3]> {
        let c: Option<Vec<f64>> = v.as_array().filter(|a| a.len() == 3)?.iter().map(|n| n.as_f64().filter(|n| (0.0..=1.0).contains(n))).collect();
        c.map(|c| [c[0] as f32, c[1] as f32, c[2] as f32])
    };
    look.palette = match p.get("palette").filter(|v| !v.is_null()).map(Value::as_str) {
        None | Some(Some("bright")) => Palette::Bright,
        Some(Some("warm")) => Palette::Warm,
        Some(Some("cool")) => Palette::Cool,
        Some(Some("earth")) => Palette::Earth,
        Some(Some("custom")) => {
            let own: Option<Vec<[f32; 3]>> = p.get("paletteColours").and_then(Value::as_array).filter(|a| a.len() == 3).and_then(|a| a.iter().map(rgb).collect());
            let own = own.ok_or_else(|| bad(CMD, "`paletteColours` must be three [r, g, b] colours"))?;
            Palette::Custom([own[0], own[1], own[2]])
        }
        _ => return Err(bad(CMD, "`palette` must be \"bright\", \"warm\", \"cool\", \"earth\" or \"custom\"")),
    };
    let colour = match p.get("backdropColour").filter(|v| !v.is_null()) {
        None => [0.12, 0.3, 0.32],
        Some(v) => {
            let c: Option<Vec<f64>> = v.as_array().filter(|a| a.len() == 3).and_then(|a| a.iter().map(|n| n.as_f64().filter(|n| (0.0..=1.0).contains(n))).collect());
            let c = c.ok_or_else(|| bad(CMD, "`backdropColour` must be three numbers from 0 to 1"))?;
            [c[0] as f32, c[1] as f32, c[2] as f32]
        }
    };
    let backdrop = match p.get("backdrop").filter(|v| !v.is_null()).map(Value::as_str) {
        // `background: 0` has always meant "keep my background".
        None if look.background == 0.0 => Backdrop::Original,
        None | Some(Some("multi")) => Backdrop::Multi,
        Some(Some("streaks")) => Backdrop::Streaks,
        Some(Some("colour")) => Backdrop::Colour(colour),
        Some(Some("original")) => Backdrop::Original,
        Some(Some("none")) => Backdrop::None,
        _ => return Err(bad(CMD, "`backdrop` must be \"multi\", \"streaks\", \"colour\", \"original\" or \"none\"")),
    };
    let print_side = match p.get("printSide").filter(|v| !v.is_null()) {
        None => 0,
        Some(v) => v.as_u64().filter(|n| *n <= MAX_PRINT_SIDE).ok_or_else(|| bad(CMD, "`printSide` must be a whole number up to 6000"))? as u32,
    };
    let mut doc = s.active().ok_or(EngineError::NoDocument)?.doc.clone();
    // Enlarging drops the selection, so keep the one the person made on the original.
    let selection = doc.selection.clone();
    let (ow, oh) = (doc.size.width as usize, doc.size.height as usize);
    let long = doc.size.width.max(doc.size.height);
    if long > 0 && long < print_side {
        let side = if doc.size.width >= doc.size.height { "width" } else { "height" };
        let mut size = json!({ "resample": "bicubic", "resolution": 150 });
        size[side] = json!(print_side);
        s.execute("image.imageSize", size)?;
        doc = s.active().ok_or(EngineError::NoDocument)?.doc.clone();
    }
    let fmt = doc.pixel_format();
    let bounds = Rect::new(0, 0, doc.size.width as i32, doc.size.height as i32);
    if bounds.is_empty() {
        return Err(bad(CMD, "nothing to paint"));
    }
    let (w, h) = (bounds.width() as usize, bounds.height() as usize);
    if w.saturating_mul(h) > 150_000_000 {
        return Err(bad(CMD, "Auto Knife Portrait handles up to 150 megapixels"));
    }
    // Strokes scale with the picture, so above 36 megapixels (6000 x 6000) it is painted smaller and enlarged.
    let k = ((w * h) as f64 / 36_000_000.0).sqrt().ceil().max(1.0) as usize;
    let (sw, sh) = (w.div_ceil(k), h.div_ceil(k));
    let mut small = Vec::with_capacity(sw * sh);
    for y0 in (0..h).step_by(k * 128) {
        let y1 = (y0 + k * 128).min(h);
        let band = labsgraphics_compose::render(&doc, Rect::new(0, y0 as i32, w as i32, y1 as i32));
        for by in (0..y1 - y0).step_by(k) {
            for bx in (0..w).step_by(k) {
                let (mut sum, mut n) = ([0.0f32; 4], 0.0f32);
                for yy in by..(by + k).min(y1 - y0) {
                    for p in &band.px[yy * w + bx..yy * w + (bx + k).min(w)] {
                        sum = [sum[0] + p[0] * p[3], sum[1] + p[1] * p[3], sum[2] + p[2] * p[3], sum[3] + p[3]];
                        n += 1.0;
                    }
                }
                let a = sum[3].max(1e-6);
                small.push([sum[0] / a, sum[1] / a, sum[2] / a, sum[3] / n]);
            }
        }
    }
    let person = selection.as_ref().map(|selection| {
        let mut mask = Vec::with_capacity(sw * sh);
        let mut row = vec![0.0f32; ow];
        for y in (0..h).step_by(k) {
            selection.sample_row_strided((y * oh / h) as i32, 0, 1, 0, &mut row);
            mask.extend((0..w).step_by(k).map(|x| row[x * ow / w]));
        }
        mask
    });
    let (figure, ground) = knife_layers(&small, sw, sh, person.as_deref(), look, backdrop);
    drop(small);
    // One full-size row, blended from the four nearest painted pixels.
    let full_row = |done: &[[f32; 4]], y: usize, out: &mut Vec<[f32; 4]>| {
        let at = |v: usize, max: usize| {
            let f = ((v as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, (max - 1) as f32);
            (f as usize, (f as usize + 1).min(max - 1), f.fract())
        };
        let (ya, yb, fy) = at(y, sh);
        out.clear();
        out.extend((0..w).map(|x| {
            let (xa, xb, fx) = at(x, sw);
            std::array::from_fn(|c| {
                let top = done[ya * sw + xa][c] + (done[ya * sw + xb][c] - done[ya * sw + xa][c]) * fx;
                let bottom = done[yb * sw + xa][c] + (done[yb * sw + xb][c] - done[yb * sw + xa][c]) * fx;
                top + (bottom - top) * fy
            })
        }));
    };

    let n = fmt.channels();
    let new_id = s.edit("Auto Knife Portrait", |doc, active| {
        // The background goes in first, so that the person sits above it.
        let mut new_id = None;
        for (name, done) in ground.iter().map(|g| ("Knife Background", g)).chain([("Auto Knife Portrait", &figure)]) {
            let mut layer = Layer::raster(name.to_string(), fmt);
            if let Some(target) = layer.surface_mut() {
                // A band at a time, so the encoded copy stays small on large canvases.
                let mut data = Vec::new();
                let mut row = Vec::with_capacity(w);
                let mut enc = [0.0f32; 8];
                for y0 in (0..h).step_by(256) {
                    let y1 = (y0 + 256).min(h);
                    data.clear();
                    for y in y0..y1 {
                        full_row(done, y, &mut row);
                        for px in &row {
                            from_rgba_into(&fmt, *px, &mut enc);
                            data.extend_from_slice(&enc[..n]);
                        }
                    }
                    target.write_region(Rect::new(0, y0 as i32, w as i32, y1 as i32), &data);
                }
            }
            new_id = Some(insert_new(doc, None, layer, Place::Auto));
            *active = new_id;
        }
        new_id.ok_or_else(|| bad(CMD, "nothing to paint"))
    })?;
    let mut result = damage_json(s, bounds);
    result["layer"] = json!(new_id.0);
    Ok(result)
}
