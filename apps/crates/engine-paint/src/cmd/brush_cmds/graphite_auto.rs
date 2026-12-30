//! `paint.graphiteAuto`: Automatic Pencil Sketch of a reference layer.
//!
//! The planning lives in `labsgraphics_paint::graphite_auto`; every line is drawn by the shared
//! Mixer engine with Graphite on. The sketch is made on a NEW transparent layer above the
//! reference, as one history step; the reference is never modified. Only lines are drawn: no tone.
use super::{EngineError, Rect, Result, Session, Value, bad, damage_json, json, layer_id, mixer_live, resolve_brush};
use labsgraphics_doc::{Layer, LayerContent};
use labsgraphics_engine_core::layer_place::{Place, insert_new};
use labsgraphics_paint::graphite_auto::{AutoGraphiteSettings, auto_graphite};
use labsgraphics_paint::mixer::MixerSettings;
use labsgraphics_paint::retouch::{Region, mix_back};
use labsgraphics_raster::Surface;

const CMD: &str = "paint.graphiteAuto";

/// The settings of a run: defaults, then the command's keys. Out-of-range or non-numeric values are refused.
fn settings(p: &Value) -> Result<AutoGraphiteSettings> {
    let mut merged = serde_json::to_value(AutoGraphiteSettings::default()).map_err(|e| bad(CMD, e.to_string()))?;
    let map = merged.as_object_mut().ok_or_else(|| bad(CMD, "settings"))?;
    for (key, range) in [
        ("detail", (0.0, 1.0)),
        ("edgeSensitivity", (0.0, 1.0)),
        ("lineDarkness", (0.0, 1.0)),
        ("lineThickness", (0.0, 1.0)),
        ("construction", (0.0, 1.0)),
        ("maxStrokes", (1.0, 200_000.0)),
    ] {
        if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
            let n = v.as_f64().filter(|n| n.is_finite() && (range.0..=range.1).contains(n)).ok_or_else(|| bad(CMD, format!("`{key}` must be a number from {} to {}", range.0, range.1)))?;
            if key == "maxStrokes" {
                map.insert(key.into(), json!(n.round() as u64));
            } else {
                map.insert(key.into(), json!(n));
            }
        }
    }
    if let Some(seed) = p.get("seed").filter(|v| !v.is_null()) {
        map.insert("seed".into(), json!(seed.as_u64().ok_or_else(|| bad(CMD, "`seed` must be a non-negative integer"))?));
    }
    serde_json::from_value(merged).map_err(|e| bad(CMD, e.to_string()))
}

pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    mixer_live::mode_refusal(s)?;
    let id = layer_id(s, p)?;
    let auto = settings(p)?;
    let hide = p.get("hideReference").and_then(Value::as_bool).unwrap_or(false);
    let name = match p.get("name").filter(|v| !v.is_null()) {
        None => "Graphite Sketch".to_string(),
        Some(v) => v.as_str().ok_or_else(|| bad(CMD, "`name` must be a string"))?.to_string(),
    };
    let brush = resolve_brush(s, p, CMD)?;
    let mut mixer = MixerSettings::default();
    mixer.graphite = mixer_live::graphite_params(&brush.mixer.graphite, p)?;
    mixer.graphite.enabled = true;

    let st = s.active().ok_or(EngineError::NoDocument)?;
    let doc = st.doc.clone();
    let layer = doc.layer(id).ok_or_else(|| bad(CMD, "no such layer"))?;
    if !matches!(layer.content, LayerContent::Raster(_)) {
        return Err(bad(CMD, "Automatic Pencil Sketch needs a raster (pixel) reference layer"));
    }
    let source = layer.surface().ok_or_else(|| bad(CMD, "the layer has no pixels"))?.clone();
    let mut bounds: Rect = source.content_bounds();
    if let Some(sel) = &doc.selection {
        bounds = bounds.intersect(&sel.content_bounds());
    }
    if bounds.is_empty() {
        return Err(bad(CMD, "nothing to sketch: the layer (or the selection on it) has no pixels"));
    }
    let mut painted = Surface::new(source.format());
    let report = auto_graphite(&source, &mut painted, bounds, &auto, &mixer).map_err(|e| bad(CMD, e))?;

    let empty = Surface::new(source.format());
    let original = Region::read(&empty, bounds);
    let region = Region::read(&painted, bounds);
    let selection = doc.selection.clone();
    let new_id = s.edit("Automatic Pencil Sketch", |doc, active| {
        let mut sketch = Layer::raster(name.clone(), doc.pixel_format());
        if let Some(target) = sketch.surface_mut() {
            mix_back(target, &original, &region, bounds, 1.0, selection.as_ref(), false);
        }
        let new_id = insert_new(doc, Some(id), sketch, Place::Auto);
        if hide && let Some(reference) = doc.layer_mut(id) {
            reference.visible = false;
        }
        *active = Some(new_id);
        Ok(new_id)
    })?;
    let mut result = damage_json(s, bounds);
    result["layer"] = json!(new_id.0);
    result["strokes"] = json!(report.strokes);
    result["chains"] = json!(report.chains);
    result["construction"] = json!(report.construction);
    Ok(result)
}
