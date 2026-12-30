//! Painterly Finish, a section of the Tools panel.
use labsgraphics_engine::painterly_cmds::{APPLY, Finish, LOOKS};
use serde_json::Value;
use crate::LabsGraphicsApp;

pub(crate) fn section(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    egui::CollapsingHeader::new("Painterly Finish").show(ui, |ui| {
        let key = ui.id().with("finish");
        let mut f = Finish::from_json(&ui.data(|d| d.get_temp::<Value>(key)).unwrap_or_default());
        ui.horizontal_wrapped(|ui| {
            for (i, look) in LOOKS.iter().enumerate() {
                if ui.button(look.0).clicked() { f = Finish::look(i); }
            }
        });
        for (label, v) in [("Stroke size", &mut f.size), ("Detail", &mut f.detail), ("Bristle marks", &mut f.bristle), ("Colour strength", &mut f.colour), ("Colour accents", &mut f.accents), ("Paint thickness", &mut f.thickness), ("Canvas grain", &mut f.canvas), ("Smudge smoothness", &mut f.smooth), ("Skin speckle", &mut f.speckle), ("Warmth", &mut f.warmth), ("Glossy highlights", &mut f.gloss), ("Loose background strokes", &mut f.loose), ("Shadow depth", &mut f.depth), ("Knife strokes", &mut f.knife)] {
            ui.add(egui::Slider::new(v, 0.0..=1.0).text(label));
        }
        let mut brush_in = None;
        if ui.button("Paint whole picture").on_hover_text("Paints the selected layer onto a new layer above it.").clicked() { brush_in = Some(false); }
        if ui.button("Brush it in by hand").on_hover_text("Adds the painted layer hidden. Click its mask, then paint with white to reveal it.").clicked() { brush_in = Some(true); }
        ui.data_mut(|d| d.insert_temp(key, f.to_json()));
        if let Some(brush_in) = brush_in {
            let mut p = f.to_json();
            p["brushIn"] = brush_in.into();
            match app.run(APPLY, p) {
                Ok(_) => app.ui.status = if brush_in { "Click the layer's mask, then paint white to reveal the strokes".into() } else { "Painterly Finish added on a new layer".into() },
                Err(e) => app.ui.status = e.to_string(),
            }
        }
    });
}
