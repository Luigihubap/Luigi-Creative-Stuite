//! `paint.artFinish`: Oil Skin Finish of the visible picture, on a NEW layer above everything, as one
//! history step. The layers below are never modified; only the selection is finished if there is one.
use super::{EngineError, Rect, Result, Session, Value, bad, damage_json, json};
use labsgraphics_doc::Layer;
use labsgraphics_engine_core::layer_place::{Place, insert_new};
use labsgraphics_paint::art_finish::{Look, art_finish_part, reach};
use labsgraphics_paint::retouch::{Region, mix_back};
use labsgraphics_raster::{Surface, from_rgba_into};

const CMD: &str = "paint.artFinish";
const MAX_PIXELS: usize = 150_000_000;

pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let mut look = Look::default();
    for (name, slot) in [
        ("strength", &mut look.strength),
        ("detail", &mut look.detail),
        ("smoothness", &mut look.smoothness),
        ("vibrance", &mut look.vibrance),
        ("warmth", &mut look.warmth),
        ("shine", &mut look.shine),
        ("grain", &mut look.grain),
    ] {
        if let Some(v) = p.get(name).filter(|v| !v.is_null()) {
            let n = v.as_f64().filter(|n| (0.0..=1.0).contains(n));
            *slot = n.ok_or_else(|| bad(CMD, &format!("`{name}` must be a number from 0 to 1")))? as f32;
        }
    }
    let doc = s.active().ok_or(EngineError::NoDocument)?.doc.clone();
    let fmt = doc.pixel_format();
    let mut bounds = Rect::new(0, 0, doc.size.width as i32, doc.size.height as i32);
    if let Some(sel) = &doc.selection {
        bounds = bounds.intersect(&sel.content_bounds());
    }
    if bounds.is_empty() {
        return Err(bad(CMD, "nothing to finish"));
    }
    let (w, h) = (bounds.width() as usize, bounds.height() as usize);
    if w.saturating_mul(h) > MAX_PIXELS {
        return Err(bad(CMD, "Oil Skin Finish handles up to 150 megapixels; select a smaller area"));
    }
    // A section at a time, each with enough of its surroundings that no seams show, so memory
    // follows the section and not the canvas.
    let short = w.min(h);
    let around = reach(short) as i32;
    let side = (around * 3).max(2048);
    let n = fmt.channels();
    let selection = doc.selection.clone();
    let mut layer = Layer::raster("Oil Skin Finish".to_string(), fmt);
    if let Some(target) = layer.surface_mut() {
        for y in (bounds.y0..bounds.y1).step_by(side as usize) {
            for x in (bounds.x0..bounds.x1).step_by(side as usize) {
                let rect = Rect::new(x, y, (x + side).min(bounds.x1), (y + side).min(bounds.y1));
                let wide = Rect::new((x - around).max(bounds.x0), (y - around).max(bounds.y0), (rect.x1 + around).min(bounds.x1), (rect.y1 + around).min(bounds.y1));
                let picture = labsgraphics_compose::render(&doc, wide);
                let (pw, ph) = (wide.width() as usize, wide.height() as usize);
                let origin = ((wide.x0 - bounds.x0) as usize, (wide.y0 - bounds.y0) as usize);
                let done = art_finish_part(&picture.px, pw, ph, look, short, origin);
                let mut region = Region::new(rect, n);
                let mut enc = [0.0f32; 8];
                let mut i = 0;
                for yy in rect.y0..rect.y1 {
                    for xx in rect.x0..rect.x1 {
                        from_rgba_into(&fmt, done[(yy - wide.y0) as usize * pw + (xx - wide.x0) as usize], &mut enc);
                        region.data[i..i + n].copy_from_slice(&enc[..n]);
                        i += n;
                    }
                }
                let original = Region::read(&Surface::new(fmt), rect);
                mix_back(target, &original, &region, rect, 1.0, selection.as_ref(), false);
            }
        }
    }
    let new_id = s.edit("Oil Skin Finish", move |doc, active| {
        let new_id = insert_new(doc, None, layer, Place::Auto);
        *active = Some(new_id);
        Ok(new_id)
    })?;
    let mut result = damage_json(s, bounds);
    result["layer"] = json!(new_id.0);
    Ok(result)
}
