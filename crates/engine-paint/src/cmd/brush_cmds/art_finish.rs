//! `paint.artFinish`: Oil Skin Finish of the visible picture, on a NEW layer above everything, as one
//! history step. The layers below are never modified; only the selection is finished if there is one.
use super::{EngineError, Rect, Result, Session, Value, bad, damage_json, json};
use labsgraphics_doc::Layer;
use labsgraphics_engine_core::layer_place::{Place, insert_new};
use labsgraphics_paint::art_finish::{Look, art_finish_with};
use labsgraphics_paint::retouch::{Region, mix_back};
use labsgraphics_raster::{Surface, from_rgba_into};

const CMD: &str = "paint.artFinish";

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
    if w.saturating_mul(h) > 25_000_000 {
        return Err(bad(CMD, "Oil Skin Finish handles up to 25 megapixels; select a smaller area"));
    }
    let picture = labsgraphics_compose::render(&doc, bounds);
    let done = art_finish_with(&picture.px, w, h, look);

    let n = fmt.channels();
    let mut region = Region::new(bounds, n);
    let mut enc = [0.0f32; 8];
    for (i, px) in done.iter().enumerate() {
        from_rgba_into(&fmt, *px, &mut enc);
        region.data[i * n..(i + 1) * n].copy_from_slice(&enc[..n]);
    }
    let original = Region::read(&Surface::new(fmt), bounds);
    let selection = doc.selection.clone();
    let new_id = s.edit("Oil Skin Finish", |doc, active| {
        let mut layer = Layer::raster("Oil Skin Finish".to_string(), fmt);
        if let Some(target) = layer.surface_mut() {
            mix_back(target, &original, &region, bounds, 1.0, selection.as_ref(), false);
        }
        let new_id = insert_new(doc, None, layer, Place::Auto);
        *active = Some(new_id);
        Ok(new_id)
    })?;
    let mut result = damage_json(s, bounds);
    result["layer"] = json!(new_id.0);
    Ok(result)
}
