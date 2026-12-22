//! Skin Tone Lab's own popup. Only the interface: the controls come from the plug-in's manifest,
//! the preview runs the plug-in on a reduced copy of the layer, and OK runs `plugin.run` as before.
use labsgraphics_geom::Rect;
use labsgraphics_plugins::{manifest::ParamSpec, registry};
use labsgraphics_raster::Surface;
use serde_json::{Map, Value, json};

use crate::LabsGraphicsApp;

/// Test hooks: whether the popup is open without an error, and setting one control.
#[doc(hidden)]
pub fn healthy(app: &LabsGraphicsApp) -> Option<bool> {
    app.skin_lab.as_ref().map(|lab| lab.error.is_none() && lab.texture.is_some())
}

#[doc(hidden)]
pub fn set(app: &mut LabsGraphicsApp, key: &str, value: Value) {
    if let Some(lab) = app.skin_lab.as_mut() {
        lab.values.insert(key.to_owned(), value);
    }
}

pub const ID: &str = "org.luigi.skin-tone-lab";
const PROXY: i32 = 700;
const SECTIONS: [(&str, &[&str]); 5] = [
    ("Skin Selection", &["skinOnly", "skinRange", "skinHue", "hueRange", "darkLimit", "brightLimit", "vividLimit", "edgeSoftness"]),
    ("Skin Tone", &["toneFamily", "toneAmount", "lightness", "saturation", "hueShift"]),
    ("Colour", &["warmth", "redness", "golden"]),
    ("Lighting", &["shadowDepth", "shadowWarmth", "highlights", "contrast", "glow"]),
    ("Oil Finish and Detail", &["oilSheen", "oilBlend", "brushTexture", "brushScale", "brushAngle", "canvasGrain", "detailKeep", "detailRadius"]),
];

pub(crate) struct SkinLab {
    params: Vec<(String, ParamSpec)>,
    values: Map<String, Value>,
    /// Document and layer the popup was opened on; OK refuses any other.
    target: Value,
    source: Surface,
    selection: Option<Surface>,
    canvas: Rect,
    factor: i32,
    rendered: Option<Map<String, Value>>,
    texture: Option<egui::TextureHandle>,
    error: Option<String>,
    original: bool,
}

/// Box-averaged copy of `area`, one output row at a time.
fn reduce(src: &Surface, area: Rect, k: i32) -> Surface {
    let n = src.format().channels();
    let (w, h) = (((area.x1 - area.x0) / k).max(1), ((area.y1 - area.y0) / k).max(1));
    let mut out = Surface::new(src.format());
    for y in 0..h {
        let top = area.y0 + y * k;
        let strip = src.read_region(Rect::new(area.x0, top, area.x0 + w * k, top + k));
        let row_len = (w * k) as usize * n;
        let mut row = vec![0.0f32; w as usize * n];
        for line in strip.chunks(row_len) {
            for (i, px) in line.chunks(n).enumerate() {
                // Colour is weighted by alpha so clear pixels do not darken edges.
                let a = if src.format().alpha { px[n - 1] } else { 1.0 };
                for c in 0..n {
                    let v = if src.format().alpha && c == n - 1 { px[c] } else { px[c] * a };
                    row[i / k as usize * n + c] += v / (k * k) as f32;
                }
            }
        }
        if src.format().alpha {
            for px in row.chunks_mut(n) {
                let a = px[n - 1];
                if a > 0.0 {
                    px[..n - 1].iter_mut().for_each(|v| *v /= a);
                }
            }
        }
        out.write_region(Rect::new(0, y, w, y + 1), &row);
    }
    out
}

fn default_of(spec: &ParamSpec) -> Value {
    match spec {
        ParamSpec::Number { default, .. } => json!(default),
        ParamSpec::Int { default, .. } => json!(default),
        ParamSpec::Bool { default } => json!(default),
        ParamSpec::Choice { options, default } => json!(default.clone().or_else(|| options.first().cloned())),
    }
}

/// Opens the popup when the active layer has pixels in an RGB or greyscale document.
/// `false` leaves the caller to use the generated dialog (smart objects, other modes).
pub(crate) fn open(app: &mut LabsGraphicsApp) -> bool {
    let Some(plugin) = registry::get(ID) else { return false };
    let Some(st) = app.session.active() else { return false };
    let Some(layer) = st.active_layer else { return false };
    let Some(surface) = st.doc.layer(layer).and_then(|l| l.surface()) else { return false };
    if !matches!(surface.format().channels() - usize::from(surface.format().alpha), 1 | 3) {
        return false;
    }
    let canvas = st.doc.bounds();
    let long = (canvas.x1 - canvas.x0).max(canvas.y1 - canvas.y0);
    let factor = ((long + PROXY - 1) / PROXY).max(1);
    let params = plugin.manifest().params.clone();
    app.skin_lab = Some(Box::new(SkinLab {
        values: params.iter().map(|(k, s)| (k.clone(), default_of(s))).collect(),
        target: json!([st.doc.id, layer]),
        source: reduce(surface, canvas, factor),
        selection: st.doc.selection.as_ref().map(|s| reduce(s, canvas, factor)),
        canvas: Rect::new(0, 0, ((canvas.x1 - canvas.x0) / factor).max(1), ((canvas.y1 - canvas.y0) / factor).max(1)),
        factor,
        params,
        rendered: None,
        texture: None,
        error: None,
        original: false,
    }));
    true
}

impl SkinLab {
    fn render(&mut self, ctx: &egui::Context) {
        let mut wanted = self.values.clone();
        if self.original {
            wanted.insert("view".into(), json!("Before only"));
        }
        // A preview can take a while, so a slider being dragged updates it on release.
        let dragging = self.texture.is_some() && ctx.input(|i| i.pointer.any_down());
        if dragging || self.rendered.as_ref() == Some(&wanted) {
            return;
        }
        let Some(plugin) = registry::get(ID) else { return };
        let mut run = wanted.clone();
        // Pixel lengths shrink with the proxy, as LAS2's own previews do.
        for (key, spec) in &self.params {
            if let ParamSpec::Number { min, unit: labsgraphics_plugins::manifest::Unit::Px, .. } = spec
                && let Some(v) = run.get(key).and_then(Value::as_f64)
            {
                run.insert(key.clone(), json!((v / f64::from(self.factor)).max(*min)));
            }
        }
        match plugin.apply(&self.source, self.canvas, self.selection.as_ref(), &Value::Object(run)) {
            Ok(out) => {
                let format = out.format();
                let n = format.channels();
                let rgba: Vec<u8> = out
                    .read_region(self.canvas)
                    .chunks(n)
                    .flat_map(|p| {
                        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                        let grey = n - usize::from(format.alpha) == 1;
                        let (g, b) = if grey { (0, 0) } else { (1, 2) };
                        [byte(p[0]), byte(p[g]), byte(p[b]), if format.alpha { byte(p[n - 1]) } else { 255 }]
                    })
                    .collect();
                let size = [self.canvas.x1 as usize, self.canvas.y1 as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                self.texture = Some(ctx.load_texture("skin-tone-lab", image, egui::TextureOptions::LINEAR));
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        self.rendered = Some(wanted);
    }

    fn control(&mut self, ui: &mut egui::Ui, key: &str) {
        let Some((_, spec)) = self.params.iter().find(|(k, _)| k == key) else { return };
        // "shadowDepth" reads as "Shadow depth".
        let mut label = String::new();
        for (i, c) in key.chars().enumerate() {
            if i == 0 {
                label.extend(c.to_uppercase());
            } else if c.is_uppercase() {
                label.push(' ');
                label.extend(c.to_lowercase());
            } else {
                label.push(c);
            }
        }
        let Some(value) = self.values.get_mut(key) else { return };
        ui.label(label);
        match spec {
            ParamSpec::Number { min, max, .. } => {
                let mut v = value.as_f64().unwrap_or(*min);
                if ui.add(egui::Slider::new(&mut v, *min..=*max).max_decimals(0)).changed() {
                    *value = json!(v);
                }
            }
            ParamSpec::Int { min, max, .. } => {
                let mut v = value.as_i64().unwrap_or(*min);
                if ui.add(egui::Slider::new(&mut v, *min..=*max)).changed() {
                    *value = json!(v);
                }
            }
            ParamSpec::Bool { .. } => {
                let mut v = value.as_bool().unwrap_or_default();
                if ui.checkbox(&mut v, "").changed() {
                    *value = json!(v);
                }
            }
            ParamSpec::Choice { options, .. } => {
                let mut v = value.as_str().unwrap_or_default().to_owned();
                egui::ComboBox::from_id_salt(key).selected_text(&v).show_ui(ui, |ui| {
                    for o in options {
                        ui.selectable_value(&mut v, o.clone(), o);
                    }
                });
                *value = json!(v);
            }
        }
        ui.end_row();
    }
}

enum Action {
    Keep,
    Cancel,
    Apply,
}

pub(crate) fn show(app: &mut LabsGraphicsApp, ctx: &egui::Context) {
    let Some(mut lab) = app.skin_lab.take() else { return };
    lab.render(ctx);
    let mut action = Action::Keep;
    let screen = ctx.content_rect().size();
    let size = egui::vec2((screen.x - 48.0).min(940.0), (screen.y - 48.0).min(620.0));
    egui::Modal::new(egui::Id::unique("skin-tone-lab-popup")).show(ctx, |ui| {
        ui.set_width(size.x);
        ui.horizontal(|ui| {
            ui.heading("Skin Tone Lab");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("×").clicked() {
                    action = Action::Cancel;
                }
            });
        });
        ui.separator();
        ui.horizontal(|ui| {
            let mut view = lab.values.get("view").and_then(Value::as_str).unwrap_or("Result").to_owned();
            for name in ["Result", "Before only", "Before and after split", "Skin mask preview"] {
                ui.selectable_value(&mut view, name.to_owned(), name);
            }
            let split = view == "Before and after split";
            lab.values.insert("view".into(), json!(view));
            ui.separator();
            ui.add_enabled_ui(split, |ui| {
                ui.label("Split position");
                let mut v = lab.values.get("splitPosition").and_then(Value::as_f64).unwrap_or(50.0);
                if ui.add(egui::Slider::new(&mut v, 5.0..=95.0).max_decimals(0)).changed() {
                    lab.values.insert("splitPosition".into(), json!(v));
                }
            });
            ui.toggle_value(&mut lab.original, "Original");
        });
        ui.separator();
        let body = (size.y - 130.0).max(200.0);
        let right = 330.0_f32.min(size.x * 0.45);
        ui.horizontal_top(|ui| {
            let (area, _) = ui.allocate_exact_size(egui::vec2(size.x - right - 12.0, body), egui::Sense::hover());
            ui.painter().rect_filled(area, 4.0, ui.visuals().extreme_bg_color);
            if let Some(t) = &lab.texture {
                let s = t.size_vec2();
                let fit = (area.width() / s.x).min(area.height() / s.y);
                let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
                ui.painter().image(t.id(), egui::Rect::from_center_size(area.center(), s * fit), uv, egui::Color32::WHITE);
            }
            ui.allocate_ui_with_layout(egui::vec2(right, body), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(right);
                egui::ScrollArea::vertical().max_height(body).auto_shrink([false, false]).show(ui, |ui| {
                    egui::Grid::new("skin-lab-top").num_columns(2).show(ui, |ui| {
                        lab.control(ui, "preset");
                        lab.control(ui, "strength");
                    });
                    for (title, keys) in SECTIONS {
                        egui::CollapsingHeader::new(title).default_open(true).show(ui, |ui| {
                            egui::Grid::new(title).num_columns(2).show(ui, |ui| keys.iter().for_each(|k| lab.control(ui, k)));
                        });
                    }
                });
            });
        });
        ui.separator();
        ui.horizontal(|ui| {
            match &lab.error {
                Some(e) => ui.colored_label(ui.visuals().error_fg_color, e),
                None => ui.weak("Preview is temporary. Click OK to apply the changes."),
            };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(lab.error.is_none(), egui::Button::new("OK").min_size(egui::vec2(80.0, 0.0)).fill(ui.visuals().selection.bg_fill)).clicked() {
                    action = Action::Apply;
                }
                if ui.button("Cancel").clicked() {
                    action = Action::Cancel;
                }
                if ui.button("Reset").clicked() {
                    lab.values = lab.params.iter().map(|(k, s)| (k.clone(), default_of(s))).collect();
                    lab.original = false;
                }
            });
        });
    });
    if crate::window_keys::take_escape(ctx) {
        action = Action::Cancel;
    }
    match action {
        Action::Keep => app.skin_lab = Some(lab),
        Action::Cancel => {}
        Action::Apply => {
            let now = app.session.active().map(|st| json!([st.doc.id, st.active_layer]));
            if now.as_ref() != Some(&lab.target) {
                crate::notices::error(app, "Skin Tone Lab: the active layer changed, so nothing was applied.".to_owned());
                return;
            }
            let mut params = lab.values;
            // The comparison views are for looking only; the layer gets the finished result.
            params.insert("view".into(), json!("Result"));
            params.insert("id".into(), json!(ID));
            if let Err(e) = app.run("plugin.run", Value::Object(params)) {
                crate::notices::error(app, e);
            }
        }
    }
}
