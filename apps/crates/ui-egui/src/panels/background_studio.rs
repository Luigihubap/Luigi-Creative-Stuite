//! Painted Background Studio, a section of the Tools panel.
use labsgraphics_engine::painted_bg_cmds::{APPLY, COUNT, Look, STYLES, name, render};
use serde_json::Value;
use crate::LabsGraphicsApp;

fn file() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(|h| std::path::Path::new(&h).join(".labsgraphics-backgrounds.json"))
}

pub(crate) fn section(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    egui::CollapsingHeader::new("Painted Background Studio").show(ui, |ui| {
        let key = ui.id().with("look");
        let mut look = Look::from_json(&ui.data(|d| d.get_temp::<Value>(key)).unwrap_or_default());
        let mut apply = false;
        let fam_key = ui.id().with("family");
        let mut family = ui.data(|d| d.get_temp::<usize>(fam_key)).unwrap_or(look.style / 5);
        egui::ComboBox::from_id_salt("pbg_family").selected_text(STYLES[family].0).show_ui(ui, |ui| {
            for (i, f) in STYLES.iter().enumerate() { ui.selectable_value(&mut family, i, f.0); }
        });
        ui.data_mut(|d| d.insert_temp(fam_key, family));
        egui::Grid::new("pbg_thumbs").num_columns(2).show(ui, |ui| {
            for (n, i) in (family * 5..(family * 5 + 5).min(COUNT)).enumerate() {
                let tex = texture(ui, egui::Id::new(("pbg_thumb", i)), &Look::new(i), 192, 144);
                let img = egui::Image::new(&tex).fit_to_exact_size(egui::vec2(96.0, 72.0));
                if ui.add(egui::Button::image(img).selected(look.style == i)).on_hover_text(name(i)).clicked() { look = Look::new(i); }
                if n % 2 == 1 { ui.end_row(); }
            }
        });
        ui.label(name(look.style));
        // Preview in the document's proportions; nothing touches the document until Apply.
        let (dw, dh) = app.session.active().map_or((4, 3), |d| { let b = d.doc.bounds(); ((b.x1 - b.x0).max(1) as usize, (b.y1 - b.y0).max(1) as usize) });
        let long = dw.max(dh);
        let (pw, ph) = ((dw * 240 / long).max(1), (dh * 240 / long).max(1));
        let slot = ui.id().with("preview");
        ui.horizontal(|ui| {
            for c in &mut look.colors {
                let mut v = [(*c >> 16) as u8, (*c >> 8) as u8, *c as u8];
                if ui.color_edit_button_srgb(&mut v).changed() { *c = u32::from_be_bytes([0, v[0], v[1], v[2]]); }
            }
            if ui.button("New strokes").clicked() { look.seed = look.seed.wrapping_add(1); }
        });
        for (name, v, lo, hi) in [("Texture", &mut look.texture, 0.0, 1.0), ("Brushstrokes", &mut look.intensity, 0.0, 1.0), ("Brightness", &mut look.brightness, -0.5, 0.5), ("Saturation", &mut look.saturation, 0.0, 2.0), ("Blur", &mut look.blur, 0.0, 1.0)] {
            ui.add(egui::Slider::new(v, lo..=hi).text(name));
        }
        ui.horizontal(|ui| {
            apply |= ui.button("Apply as new layer").on_hover_text("Older studio backgrounds are hidden, not changed. Undo removes the new layer.").clicked();
            if ui.button("Save preset").clicked() && let Some(path) = file() {
                let mut all: Vec<Value> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
                all.push(look.to_json());
                if let Ok(b) = serde_json::to_vec(&all) && std::fs::write(&path, b).is_ok() { ui.data_mut(|d| d.remove::<Vec<Value>>(egui::Id::new("pbg_presets"))); }
            }
        });
        let pid = egui::Id::new("pbg_presets");
        let presets = ui.data(|d| d.get_temp::<Vec<Value>>(pid)).unwrap_or_else(|| {
            let all: Vec<Value> = file().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            ui.data_mut(|d| d.insert_temp(pid, all.clone()));
            all
        });
        for (n, p) in presets.iter().enumerate() {
            let l = Look::from_json(p);
            if ui.button(format!("Preset {}: {}", n + 1, name(l.style))).clicked() { look = l; }
        }
        ui.data_mut(|d| d.insert_temp(key, look.to_json()));
        let tex = texture(ui, slot, &look, pw, ph);
        ui.add(egui::Image::new(&tex).max_width(ui.available_width().min(240.0)));
        if apply && let Err(e) = app.run(APPLY, look.to_json()) { ui.colored_label(ui.visuals().error_fg_color, e.to_string()); }
    });
}

/// A rendered look, cached until the look or the size changes.
fn texture(ui: &egui::Ui, id: egui::Id, look: &Look, w: usize, h: usize) -> egui::TextureHandle {
    let stamp = format!("{look:?}{w}x{h}");
    if let Some((old, t)) = ui.data(|d| d.get_temp::<(String, egui::TextureHandle)>(id)) && old == stamp { return t; }
    let bytes: Vec<u8> = render(look, w, h).iter().flat_map(|c| c.map(|v| (v * 255.0) as u8)).collect();
    let t = ui.ctx().load_texture("pbg", egui::ColorImage::from_rgb([w, h], &bytes), Default::default());
    ui.data_mut(|d| d.insert_temp(id, (stamp, t.clone())));
    t
}
