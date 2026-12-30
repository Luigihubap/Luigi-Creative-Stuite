//! `paint.knifePortrait`: Auto Knife Portrait of the visible picture, on a NEW layer above everything, as
//! one history step. The layers below are never modified. A selection, if there is one, marks the person.
use super::{EngineError, Rect, Result, Session, Value, bad, damage_json, json};
use labsgraphics_doc::Layer;
use labsgraphics_engine_core::layer_place::{Place, insert_new};
use labsgraphics_paint::knife_portrait::{KnifeLook, knife_portrait};
use labsgraphics_raster::from_rgba_into;

const CMD: &str = "paint.knifePortrait";

pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let mut look = KnifeLook::default();
    for (name, slot) in [
        ("size", &mut look.size),
        ("colour", &mut look.colour),
        ("thickness", &mut look.thickness),
        ("likeness", &mut look.likeness),
        ("background", &mut look.background),
    ] {
        if let Some(v) = p.get(name).filter(|v| !v.is_null()) {
            let n = v.as_f64().filter(|n| (0.0..=1.0).contains(n));
            *slot = n.ok_or_else(|| bad(CMD, &format!("`{name}` must be a number from 0 to 1")))? as f32;
        }
    }
    if let Some(seed) = p.get("seed").and_then(Value::as_u64) {
        look.seed = seed as u32;
    }
    let doc = s.active().ok_or(EngineError::NoDocument)?.doc.clone();
    let fmt = doc.pixel_format();
    let bounds = Rect::new(0, 0, doc.size.width as i32, doc.size.height as i32);
    if bounds.is_empty() {
        return Err(bad(CMD, "nothing to paint"));
    }
    let (w, h) = (bounds.width() as usize, bounds.height() as usize);
    if w.saturating_mul(h) > 150_000_000 {
        return Err(bad(CMD, "Auto Knife Portrait handles up to 150 megapixels"));
    }
    // Strokes scale with the picture, so above 25 megapixels it is painted smaller and enlarged.
    let k = ((w * h) as f64 / 25_000_000.0).sqrt().ceil().max(1.0) as usize;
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
    let person = doc.selection.as_ref().map(|selection| {
        let mut mask = Vec::with_capacity(sw * sh);
        let mut row = vec![0.0f32; w];
        for y in (0..h).step_by(k) {
            selection.sample_row_strided(y as i32, 0, 1, 0, &mut row);
            mask.extend(row.iter().step_by(k));
        }
        mask
    });
    let done = knife_portrait(&small, sw, sh, person.as_deref(), look);
    // One full-size row, blended from the four nearest painted pixels.
    let full_row = |y: usize, out: &mut Vec<[f32; 4]>| {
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
        let mut layer = Layer::raster("Auto Knife Portrait".to_string(), fmt);
        if let Some(target) = layer.surface_mut() {
            // A band at a time, so the encoded copy stays small on large canvases.
            let mut data = Vec::new();
            let mut row = Vec::with_capacity(w);
            let mut enc = [0.0f32; 8];
            for y0 in (0..h).step_by(256) {
                let y1 = (y0 + 256).min(h);
                data.clear();
                for y in y0..y1 {
                    full_row(y, &mut row);
                    for px in &row {
                        from_rgba_into(&fmt, *px, &mut enc);
                        data.extend_from_slice(&enc[..n]);
                    }
                }
                target.write_region(Rect::new(0, y0 as i32, w as i32, y1 as i32), &data);
            }
        }
        let new_id = insert_new(doc, None, layer, Place::Auto);
        *active = Some(new_id);
        Ok(new_id)
    })?;
    let mut result = damage_json(s, bounds);
    result["layer"] = json!(new_id.0);
    Ok(result)
}
