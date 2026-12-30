//! The Auto Knife Portrait button and its window: sliders, a live preview, then OK or Cancel.
use std::sync::Arc;

use labsgraphics_paint::knife_portrait::{KnifeLook, knife_portrait};

use crate::LabsGraphicsApp;

/// Longest side of the preview, in pixels.
const PREVIEW_SIDE: usize = 720;

#[derive(Clone)]
struct Dialog {
    look: KnifeLook,
    /// A small copy of the picture, and of the selection if there is one.
    source: Arc<Vec<[f32; 4]>>,
    person: Option<Arc<Vec<f32>>>,
    size: [usize; 2],
    shown: Option<(KnifeLook, bool, egui::TextureHandle)>,
    before: bool,
    zoom: f32,
    center: egui::Vec2,
}

fn open_dialog(app: &LabsGraphicsApp) -> Option<Dialog> {
    let doc = &app.session.active()?.doc;
    let (w, h) = (doc.size.width as usize, doc.size.height as usize);
    if w == 0 || h == 0 || w.saturating_mul(h) > 150_000_000 {
        return None;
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
        let band = labsgraphics_compose::render(doc, labsgraphics_doc::Rect::new(0, top as i32, w as i32, bottom as i32));
        for x in 0..sw {
            // Average the block of source pixels, weighted by alpha.
            let (mut sum, mut n) = ([0.0f32; 4], 0.0f32);
            for yy in y * h / sh..((y + 1) * h / sh).max(y * h / sh + 1) {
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
        look: KnifeLook::default(),
        source: small.into(),
        person: doc.selection.is_some().then(|| mask.into()),
        size: [sw, sh],
        shown: None,
        before: false,
        zoom: 1.0,
        center: egui::Vec2::splat(0.5),
    })
}

fn slider(ui: &mut egui::Ui, value: &mut f32, label: &str, hover: &str) {
    let mut percent = *value * 100.0;
    if ui.add(egui::Slider::new(&mut percent, 0.0..=100.0).suffix("%").fixed_decimals(0).text(label)).on_hover_text(hover).changed() {
        *value = percent / 100.0;
    }
}

pub(super) fn button(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let id = egui::Id::new("auto_knife_portrait_dialog");
    if ui
        .add_enabled(app.session.active().is_some(), egui::Button::new(egui::RichText::new("Auto Knife Portrait…").strong()).min_size(egui::vec2(200.0, 32.0)))
        .on_hover_text("Turns your photo into a thick palette-knife painting on a new layer")
        .clicked()
    {
        match open_dialog(app) {
            Some(open) => {
                ui.data_mut(|d| d.insert_temp(id, open));
            }
            None => app.ui.status = "Auto Knife Portrait handles up to 150 megapixels".into(),
        }
    }
    ui.add_space(6.0);
    let Some(mut open) = ui.data(|d| d.get_temp::<Dialog>(id)) else { return };

    let (mut ok, mut cancel) = (false, false);
    let ctx = ui.ctx().clone();
    let screen = ctx.content_rect().size();
    let modal = egui::Modal::new(id).show(&ctx, |ui| {
        ui.heading("Auto Knife Portrait");
        let stale = open.shown.as_ref().is_none_or(|(look, before, _)| *look != open.look || *before != open.before);
        // Repaint once a slider is let go, not on every step of the drag.
        if stale && (open.shown.is_none() || !ui.input(|i| i.pointer.any_down())) {
            let [w, h] = open.size;
            let done = if open.before {
                open.source.to_vec()
            } else {
                knife_portrait(&open.source, w, h, open.person.as_ref().map(|m| m.as_slice()), open.look)
            };
            let bytes: Vec<u8> = done.iter().flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect();
            let image = egui::ColorImage::from_rgba_unmultiplied(open.size, &bytes);
            let texture = ui.ctx().load_texture("knife_portrait_preview", image, egui::TextureOptions::LINEAR);
            open.shown = Some((open.look, open.before, texture));
        }
        let wide = screen.x > 700.0;
        let room = if wide { egui::vec2(screen.x - 380.0, screen.y - 140.0) } else { egui::vec2(screen.x - 48.0, screen.y * 0.4) };
        let layout = if wide { egui::Layout::left_to_right(egui::Align::Min) } else { egui::Layout::top_down(egui::Align::Min) };
        ui.with_layout(layout, |ui| {
            if let Some((_, _, t)) = &open.shown {
                let s = t.size_vec2();
                let fit = (room.x.min(720.0) / s.x).min(room.y.min(720.0) / s.y).max(0.1);
                super::studio_tools::zoom_view(ui, t.id(), s * fit, &mut open.zoom, &mut open.center);
            }
            ui.vertical(|ui| {
                egui::ScrollArea::vertical().max_height((screen.y - 180.0).max(200.0)).show(ui, |ui| {
                    let look = &mut open.look;
                    slider(ui, &mut look.size, "Stroke size", "Width of the knife strokes");
                    slider(ui, &mut look.colour, "Colour", "0% keeps the photo's colours, 100% is fully multicoloured");
                    slider(ui, &mut look.thickness, "Paint thickness", "How raised the paint looks");
                    slider(ui, &mut look.likeness, "Likeness", "Higher keeps more of the eyes, nose and lips");
                    slider(ui, &mut look.background, "New background", "Pale painted streaks. 0% keeps your background");
                    if ui.button("New variation").clicked() {
                        look.seed = look.seed.wrapping_add(1);
                    }
                    ui.checkbox(&mut open.before, "Show before");
                    if ui.button("Reset").clicked() {
                        open.look = KnifeLook::default();
                    }
                    ui.label("Tip: select the person first for a cleaner background.");
                    ui.separator();
                    ui.horizontal(|ui| {
                        ok = ui.button("OK").clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                });
            });
        });
    });
    if ok {
        let l = open.look;
        let params = serde_json::json!({
            "size": l.size, "colour": l.colour, "thickness": l.thickness, "likeness": l.likeness,
            "background": l.background, "seed": l.seed,
        });
        match app.run("paint.knifePortrait", params) {
            Ok(_) => app.ui.status = "Auto Knife Portrait added as a new layer".into(),
            Err(e) => app.ui.status = e,
        }
    }
    if ok || cancel || modal.should_close() {
        ui.data_mut(|d| d.remove::<Dialog>(id));
    } else {
        ui.data_mut(|d| d.insert_temp(id, open));
    }
}
