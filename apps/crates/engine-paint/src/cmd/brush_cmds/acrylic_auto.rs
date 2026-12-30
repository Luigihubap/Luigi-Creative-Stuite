//! `paint.acrylicAuto`: Automatic Acrylic Painting of the target layer.
//!
//! The planning lives in `labsgraphics_paint::acrylic_auto`; every stroke is painted by the shared
//! Mixer engine with Acrylic on. The result replaces the layer's pixels (inside the selection, when
//! there is one) as ONE history step, and the paint thickness goes into the layer's height map.
use super::{EngineError, Rect, Result, Session, Value, bad, damage_json, json, layer_id, mixer_live, resolve_brush};
use labsgraphics_paint::acrylic_auto::{AutoAcrylicSettings, auto_acrylic, default_mixer};
use labsgraphics_paint::impasto::HeightStroke;
use labsgraphics_paint::retouch::{Region, mix_back};

const CMD: &str = "paint.acrylicAuto";

/// The settings of a run: defaults, then the command's keys. Out-of-range or non-numeric values are refused.
fn settings(p: &Value) -> Result<AutoAcrylicSettings> {
    let mut merged = serde_json::to_value(AutoAcrylicSettings::default()).map_err(|e| bad(CMD, e.to_string()))?;
    let map = merged.as_object_mut().ok_or_else(|| bad(CMD, "settings"))?;
    for (key, range) in [
        ("strokeSize", (0.0, 1.0)),
        ("detail", (0.0, 1.0)),
        ("layers", (1.0, 6.0)),
        ("length", (0.0, 1.0)),
        ("edgeFollow", (0.0, 1.0)),
        ("threshold", (0.0, 1.0)),
        ("colourJitter", (0.0, 1.0)),
        ("progress", (0.0, 1.0)),
        ("maxStrokes", (1.0, 200_000.0)),
    ] {
        if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
            let n = v.as_f64().filter(|n| n.is_finite() && (range.0..=range.1).contains(n)).ok_or_else(|| bad(CMD, format!("`{key}` must be a number from {} to {}", range.0, range.1)))?;
            // `layers` and `maxStrokes` are whole numbers in the settings struct.
            if matches!(key, "layers" | "maxStrokes") {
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
    let brush = resolve_brush(s, p, CMD)?;
    // The brush's Mixer options (wet, mix) and Acrylic options, with Acrylic forced on; the
    // command's `acrylic` object overrides them like it does for the Mixer Brush.
    let mut mixer = default_mixer();
    mixer.wet = brush.mixer.wet;
    mixer.mix = brush.mixer.mix;
    mixer.acrylic = mixer_live::acrylic_params(&brush.mixer.acrylic, p)?;
    mixer.acrylic.enabled = true;

    let st = s.active().ok_or(EngineError::NoDocument)?;
    let doc = st.doc.clone();
    let layer = doc.layer(id).ok_or_else(|| bad(CMD, "no such layer"))?;
    if !matches!(layer.content, labsgraphics_doc::LayerContent::Raster(_)) {
        return Err(bad(CMD, "Automatic Acrylic Painting needs a raster (pixel) layer"));
    }
    let source = layer.surface().ok_or_else(|| bad(CMD, "the layer has no pixels"))?.clone();
    let mut bounds: Rect = source.content_bounds();
    if let Some(sel) = &doc.selection {
        bounds = bounds.intersect(&sel.content_bounds());
    }
    if bounds.is_empty() {
        return Err(bad(CMD, "nothing to paint: the layer (or the selection on it) has no pixels"));
    }
    let thickness = mixer.acrylic.thickness;
    let mut heights = (thickness > 0.0).then(|| {
        let mut hs = HeightStroke::new(thickness);
        hs.set_base(layer.paint_height.clone());
        hs
    });
    let (painted, report) = auto_acrylic(&source, bounds, &auto, &mixer, &brush, heights.as_mut()).map_err(|e| bad(CMD, e))?;

    let original = Region::read(&source, bounds);
    let region = Region::read(&painted, bounds);
    let selection = doc.selection.clone();
    s.edit("Automatic Acrylic Painting", |doc, _| {
        let (target, lock) = crate::channel_cmds::target_surface(doc, Some(id), p)?;
        mix_back(target, &original, &region, bounds, 1.0, selection.as_ref(), lock);
        if let Some(hs) = heights.take().filter(|h| !h.is_empty())
            && let Some(layer) = doc.layer_mut(id)
        {
            layer.paint_height = Some(hs.commit(1.0, selection.as_ref()));
        }
        Ok(())
    })?;
    let mut result = damage_json(s, bounds);
    result["strokes"] = json!(report.strokes);
    result["perLayer"] = json!(report.per_layer);
    result["radii"] = json!(report.radii);
    Ok(result)
}
