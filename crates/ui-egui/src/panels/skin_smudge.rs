//! The One-Click Smudge button and its window: before and after preview, sliders, then OK or Cancel.
use std::sync::Arc;

use labsgraphics_engine::skin_smudge_cmds::{APPLY, preview};
use serde_json::{Value, json};

use crate::LabsGraphicsApp;

/// Longest side of the preview, in pixels.
const PREVIEW_SIDE: usize = 1000;

#[derive(Clone, Copy, PartialEq)]
struct Look {
    style: u8,
    strength: f32,
    glow: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look { style: 2, strength: 65.0, glow: 45.0 }
    }
}

impl Look {
    fn params(self) -> Value {
        json!({"strength": self.strength / 100.0, "bristle": self.style == 1, "oil": self.style == 2, "glow": self.glow / 100.0})
    }
}

#[derive(Clone)]
struct Dialog {
    look: Look,
    /// A small copy of the picture, and of the selection if there is one.
    source: Arc<Vec<[f32; 4]>>,
    selected: Option<Arc<Vec<f32>>>,
    size: [usize; 2],
    before: Option<egui::TextureHandle>,
    after: Option<(Look, egui::TextureHandle)>,
    zoom: f32,
    center: egui::Vec2,
}

fn open_dialog(app: &LabsGraphicsApp, look: Look) -> Option<Dialog> {
    let doc = &app.session.active()?.doc;
    let (w, h) = (doc.size.width as usize, doc.size.height as usize);
    if w == 0 || h == 0 || w.saturating_mul(h) > 100_000_000 {
        return None;
    }
    // Earlier smudge layers are left out, as they are when OK is pressed.
    let mut view = doc.as_ref().clone();
    for layer in view.layers.iter_mut() {
        if layer.name.starts_with("Auto Smudge") {
            layer.visible = false;
        }
    }
    let scale = (PREVIEW_SIDE as f32 / w.max(h) as f32).min(1.0);
    let [sw, sh] = [w, h].map(|v| ((v as f32 * scale) as usize).max(1));
    let mut small = Vec::with_capacity(sw * sh);
    let mut mask = Vec::with_capacity(sw * sh);
    let mut row = vec![0.0f32; w];
    for y in 0..sh {
        if let Some(selection) = &doc.selection {
            selection.sample_row_strided((y * h / sh) as i32, 0, 1, 0, &mut row);
        }
        let top = y * h / sh;
        let bottom = ((y + 1) * h / sh).max(top + 1);
        let band = labsgraphics_compose::render(&view, labsgraphics_doc::Rect::new(0, top as i32, w as i32, bottom as i32));
        for x in 0..sw {
            let (mut sum, mut n) = ([0.0f32; 4], 0.0f32);
            for yy in top..bottom {
                for xx in x * w / sw..((x + 1) * w / sw).max(x * w / sw + 1) {
                    let p = band.px.get((yy - top) * w + xx).copied().unwrap_or_default();
                    sum = [sum[0] + p[0] * p[3], sum[1] + p[1] * p[3], sum[2] + p[2] * p[3], sum[3] + p[3]];
                    n += 1.0;
                }
            }
            let a = sum[3].max(1e-6);
            small.push([sum[0] / a, sum[1] / a, sum[2] / a, sum[3] / n]);
            mask.push(row.get(x * w / sw).copied().unwrap_or(0.0));
        }
    }
    Some(Dialog {
        look,
        source: small.into(),
        selected: doc.selection.is_some().then(|| mask.into()),
        size: [sw, sh],
        before: None,
        after: None,
        zoom: 1.0,
        center: egui::Vec2::splat(0.5),
    })
}

fn texture(ctx: &egui::Context, name: &str, size: [usize; 2], pixels: &[[f32; 4]]) -> egui::TextureHandle {
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect();
    ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied(size, &bytes), egui::TextureOptions::LINEAR)
}

pub(crate) fn section(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let id = egui::Id::new("one_click_smudge_dialog");
    let last = egui::Id::new("one_click_smudge_look");
    if ui
        .add_enabled(app.session.active().is_some(), egui::Button::new(egui::RichText::new("One-Click Smudge…").strong()).min_size(egui::vec2(200.0, 32.0)))
        .on_hover_text("Preview the smudge and change it before it goes on your picture")
        .clicked()
    {
        let look = ui.data(|d| d.get_temp::<Look>(last)).unwrap_or_default();
        match open_dialog(app, look) {
            Some(open) => {
                ui.data_mut(|d| d.insert_temp(id, open));
            }
            None => app.ui.status = "One-Click Smudge handles up to 100 megapixels".into(),
        }
    }
    ui.add_space(6.0);
    let Some(mut open) = ui.data(|d| d.get_temp::<Dialog>(id)) else { return };

    let (mut ok, mut cancel) = (false, false);
    let ctx = ui.ctx().clone();
    let screen = ctx.content_rect().size();
    let modal = egui::Modal::new(id).show(&ctx, |ui| {
        ui.heading("One-Click Smudge");
        let [w, h] = open.size;
        if open.before.is_none() {
            open.before = Some(texture(ui.ctx(), "smudge_before", open.size, &open.source));
        }
        let stale = open.after.as_ref().is_none_or(|(look, _)| *look != open.look);
        // Repaint once a slider is let go, not on every step of the drag.
        if stale && (open.after.is_none() || !ui.input(|i| i.pointer.any_down())) {
            let done = preview(&open.source, w, h, open.selected.as_ref().map(|m| m.as_slice()), &open.look.params());
            open.after = Some((open.look, texture(ui.ctx(), "smudge_after", open.size, &done)));
        }
        let wide = screen.x > 800.0;
        let room = if wide { egui::vec2((screen.x - 360.0) / 2.0, screen.y - 180.0) } else { egui::vec2((screen.x - 64.0) / 2.0, screen.y * 0.35) };
        let layout = if wide { egui::Layout::left_to_right(egui::Align::Min) } else { egui::Layout::top_down(egui::Align::Min) };
        ui.with_layout(layout, |ui| {
            ui.horizontal_top(|ui| {
                for (title, image) in [("Before", open.before.as_ref()), ("After", open.after.as_ref().map(|a| &a.1))] {
                    let Some(t) = image else { continue };
                    ui.vertical(|ui| {
                        ui.label(title);
                        let s = t.size_vec2();
                        let fit = (room.x.min(560.0) / s.x).min(room.y.min(720.0) / s.y).max(0.1);
                        super::studio_tools::zoom_view(ui, t.id(), s * fit, &mut open.zoom, &mut open.center);
                    });
                }
            });
            ui.vertical(|ui| {
                egui::ScrollArea::vertical().max_height((screen.y - 180.0).max(200.0)).show(ui, |ui| {
                    ui.label("Style");
                    let look = &mut open.look;
                    ui.selectable_value(&mut look.style, 2, "Oil Skin").on_hover_text("Painted oil look: rich skin, deep shadows, glossy light");
                    ui.selectable_value(&mut look.style, 0, "Smooth").on_hover_text("Soft, clean skin");
                    ui.selectable_value(&mut look.style, 1, "Bristle + Smooth").on_hover_text("Smooth skin with fine brush hairs");
                    ui.add(egui::Slider::new(&mut look.strength, 20.0..=100.0).suffix("%").fixed_decimals(0).text("Smudge strength"));
                    ui.add(egui::Slider::new(&mut look.glow, 0.0..=100.0).suffix("%").fixed_decimals(0).text("Skin colour + shine"));
                    ui.horizontal(|ui| {
                        if ui.button("Fit").clicked() {
                            open.zoom = 1.0;
                            open.center = egui::Vec2::splat(0.5);
                        }
                        if ui.button("Zoom in").clicked() {
                            open.zoom = 2.5;
                        }
                        if ui.button("Reset").clicked() {
                            open.look = Look::default();
                        }
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        cancel = ui.button("Cancel").clicked();
                        ok = ui.button("OK").clicked();
                    });
                });
            });
        });
    });
    if ok {
        match app.run(APPLY, open.look.params()) {
            Ok(_) => app.ui.status = "Smudge added on a new layer. Finish by hand on top.".into(),
            Err(e) => app.ui.status = e.to_string(),
        }
    }
    if ok || cancel || modal.should_close() {
        ui.data_mut(|d| {
            d.insert_temp(last, open.look);
            d.remove::<Dialog>(id);
        });
    } else {
        ui.data_mut(|d| d.insert_temp(id, open));
    }
}
