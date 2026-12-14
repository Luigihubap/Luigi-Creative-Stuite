//! What the timeline needs: layer and transform-property facts, and edits. Every edit is an EffectCraft command, so it
//! is undoable and goes through the engine's own checks. Times here are composition seconds.

use serde_json::{Value, json};

use super::{ItemId, MotionEngine, MotionError};

/// The transform rows the timeline shows: label and property path.
pub const TRANSFORM_PROPS: [(&str, &str); 4] =
    [("Position", "transform/position"), ("Scale", "transform/scale"), ("Rotation", "transform/rotation"), ("Opacity", "transform/opacity")];

#[derive(Clone, Debug, PartialEq)]
pub struct KeyInfo {
    pub seconds: f64,
    /// Either side is not linear.
    pub eased: bool,
    /// The value holds until the next key.
    pub hold: bool,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropInfo {
    pub label: &'static str,
    pub path: &'static str,
    /// The value at the current time, as the engine reports it: a number or an array.
    pub value: Vec<f64>,
    pub keys: Vec<KeyInfo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayerDetail {
    pub id: u64,
    pub video: bool,
    pub audio: bool,
    pub solo: bool,
    pub locked: bool,
    pub preserve_transparency: bool,
    pub selected: bool,
    pub blend_mode: String,
    pub parent: Option<u64>,
    pub matte: Option<(u64, String)>,
    pub props: Vec<PropInfo>,
}

/// The kinds of layer the screen can add.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerAdd {
    Solid,
    Shape,
    Text,
}

/// Every effect the engine has: `(category, name, id)`, sorted by category then name.
pub fn effect_catalog() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut out: Vec<_> = effectcraft_effects::all().iter().map(|e| (e.category, e.name, e.id)).collect();
    out.sort_unstable();
    out
}

fn numbers(v: &Value) -> Vec<f64> {
    match v {
        Value::Array(a) => a.iter().filter_map(Value::as_f64).collect(),
        other => other.as_f64().into_iter().collect(),
    }
}

impl MotionEngine {
    /// The layers of `comp`, top of the stack first, with their transform properties at the current time.
    pub fn layer_details(&mut self, comp: ItemId) -> Vec<LayerDetail> {
        let Some(c) = self.session.project.comp(comp) else { return Vec::new() };
        let rows: Vec<_> = c
            .layers
            .iter()
            .map(|l| LayerDetail {
                id: l.id.0,
                video: l.switches.video,
                audio: l.switches.audio,
                solo: l.switches.solo,
                locked: l.switches.locked,
                preserve_transparency: l.preserve_transparency,
                selected: self.session.state.selected_layers.contains(&l.id),
                blend_mode: l.blend_mode.label().to_owned(),
                parent: l.parent.map(|p| p.0),
                matte: l.track_matte.map(|m| (m.layer.0, m.kind.label().to_owned())),
                props: Vec::new(),
            })
            .collect();
        let selected_keys = self.session.state.selected_keys.clone();
        let mut out = rows;
        for row in &mut out {
            for (label, path) in TRANSFORM_PROPS {
                // A query: it does not move the revision, so no frame is invalidated.
                let Ok(v) = self.execute("prop.get", json!({ "comp": comp.0, "layer": row.id, "path": path })) else { continue };
                let uid = v.get("uid").and_then(Value::as_u64);
                let keys = v
                    .get("keys")
                    .and_then(Value::as_array)
                    .map(|keys| {
                        keys.iter()
                            .map(|k| {
                                let seconds = k.get("compTime").and_then(Value::as_f64).unwrap_or(0.0);
                                let interp = |side: &str| k.get(side).and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
                                let (i, o) = (interp("in"), interp("out"));
                                let layer_seconds = k.get("layerTime").and_then(Value::as_f64).unwrap_or(0.0);
                                KeyInfo {
                                    seconds,
                                    eased: i.contains("bez") || o.contains("bez"),
                                    hold: o.contains("hold"),
                                    selected: selected_keys.iter().any(|s| s.layer.0 == row.id && Some(s.prop) == uid && (s.time.seconds() - layer_seconds).abs() < 1e-6),
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let value = v.get("evaluated").or_else(|| v.get("value")).map(numbers).unwrap_or_default();
                row.props.push(PropInfo { label, path, value, keys });
            }
        }
        out
    }

    /// Adds a layer to the active composition and selects it.
    pub fn add_layer(&mut self, kind: LayerAdd) -> Result<(), MotionError> {
        let (command, params) = match kind {
            LayerAdd::Solid => ("layer.newSolid", json!({ "color": "#2684f5" })),
            LayerAdd::Shape => ("layer.newShape", json!({ "kind": "rect", "fill": "#2684f5" })),
            LayerAdd::Text => ("layer.newText", json!({ "text": "Luigi" })),
        };
        let answer = self.execute(command, params)?;
        if let Some(id) = answer.get("layer").and_then(Value::as_u64) {
            self.execute("layer.select", json!({ "layers": [id] }))?;
        }
        Ok(())
    }

    pub fn select_layer(&mut self, layer: u64, toggle: bool) -> Result<(), MotionError> {
        self.execute("layer.select", json!({ "layers": [layer], "toggle": toggle })).map(|_| ())
    }

    /// `name` is one of `layer.setSwitch`'s switches: video, audio, solo, lock, preserveTransparency.
    pub fn set_switch(&mut self, layer: u64, name: &str, on: bool) -> Result<(), MotionError> {
        self.execute("layer.setSwitch", json!({ "layers": [layer], "switch": name, "value": on })).map(|_| ())
    }

    pub fn set_blend_mode(&mut self, layer: u64, mode: &str) -> Result<(), MotionError> {
        self.execute("layer.setBlendMode", json!({ "layers": [layer], "mode": mode })).map(|_| ())
    }

    pub fn set_parent(&mut self, layer: u64, parent: Option<u64>) -> Result<(), MotionError> {
        self.execute("layer.setParent", json!({ "layers": [layer], "parent": parent })).map(|_| ())
    }

    /// `matte` is `(layer, kind)` with kind alpha, alphaInverted, luma or lumaInverted.
    pub fn set_matte(&mut self, layer: u64, matte: Option<(u64, &str)>) -> Result<(), MotionError> {
        let params = match matte {
            Some((m, kind)) => json!({ "layer": layer, "matte": m, "kind": kind }),
            None => json!({ "layer": layer, "matte": Value::Null }),
        };
        self.execute("layer.setTrackMatte", params).map(|_| ())
    }

    /// Sets a property at the current time (adding a key there if it is animated). Edits with the same `merge` are one
    /// undo step.
    pub fn set_property(&mut self, layer: u64, path: &str, value: &[f64], merge: &str) -> Result<(), MotionError> {
        let value = match value {
            [one] => json!(one),
            many => json!(many),
        };
        self.execute("prop.set", json!({ "layer": layer, "path": path, "value": value, "merge": merge })).map(|_| ())
    }

    pub fn toggle_stopwatch(&mut self, layer: u64, path: &str) -> Result<(), MotionError> {
        self.execute("prop.toggleAnimation", json!({ "layer": layer, "path": path })).map(|_| ())
    }

    pub fn toggle_key(&mut self, layer: u64, path: &str) -> Result<(), MotionError> {
        self.execute("prop.toggleKey", json!({ "layer": layer, "path": path })).map(|_| ())
    }

    pub fn select_key(&mut self, layer: u64, path: &str, seconds: f64, toggle: bool) -> Result<(), MotionError> {
        self.execute("keys.select", json!({ "keys": [{ "layer": layer, "path": path, "time": seconds }], "timeBase": "comp", "toggle": toggle })).map(|_| ())
    }

    pub fn move_key(&mut self, layer: u64, path: &str, from: f64, to: f64) -> Result<(), MotionError> {
        self.execute("keys.set", json!({ "layer": layer, "path": path, "time": from, "newTime": to, "timeBase": "comp" })).map(|_| ())
    }

    pub fn has_selected_keys(&self) -> bool {
        !self.session.state.selected_keys.is_empty()
    }

    /// Deletes the selected keyframes, or else the selected layers.
    pub fn delete_selection(&mut self) -> Result<(), MotionError> {
        if self.has_selected_keys() {
            self.execute("keys.delete", json!({})).map(|_| ())
        } else if self.session.state.selected_layers.is_empty() {
            Ok(())
        } else {
            self.execute("edit.clear", json!({})).map(|_| ())
        }
    }

    pub fn ease_selected(&mut self, which: &str) -> Result<(), MotionError> {
        match which {
            "linear" => self.execute("keys.interpolation", json!({ "interpolation": "linear" })),
            "hold" => self.execute("keys.interpolation", json!({ "interpolation": "hold" })),
            "in" => self.execute("keys.easyEaseIn", json!({})),
            "out" => self.execute("keys.easyEaseOut", json!({})),
            _ => self.execute("keys.easyEase", json!({})),
        }
        .map(|_| ())
    }

    pub fn undo(&mut self) -> Result<(), MotionError> {
        self.execute("edit.undo", json!({})).map(|_| ())
    }

    pub fn redo(&mut self) -> Result<(), MotionError> {
        self.execute("edit.redo", json!({})).map(|_| ())
    }

    /// Applies the effect `id` (from [`effect_catalog`]) to the selected layers.
    pub fn apply_effect(&mut self, id: &str) -> Result<(), MotionError> {
        let layers: Vec<u64> = self.session.state.selected_layers.iter().map(|l| l.0).collect();
        if layers.is_empty() {
            return Err(MotionError::Settings("Select a layer first.".to_owned()));
        }
        self.execute("effect.apply", json!({ "effect": id, "layers": layers })).map(|_| ())
    }
}
