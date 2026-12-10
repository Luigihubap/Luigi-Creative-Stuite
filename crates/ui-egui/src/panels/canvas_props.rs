//! Luigi Art's Canvas Properties: Grain and Roughness. They keep their values in `app.ui` and drive the active
//! brush's texture, so strokes on the canvas show the surface grain: Grain is the texture's depth (0 turns it off),
//! Roughness makes the grain coarser and harder-edged.

use labsgraphics_engine::paint::{Pattern, PatternStyle};

use super::LabsGraphicsApp;

/// Applies Grain (0..100) and Roughness (0..10) to the active brush's texture.
fn apply(app: &mut LabsGraphicsApp) {
    let (grain, rough) = (app.ui.canvas_grain.clamp(0.0, 100.0), app.ui.canvas_roughness.clamp(0.0, 10.0));
    let tools = &mut app.session.tools;
    let tx = &mut tools.brush.texture;
    tx.enabled = grain > 0.0;
    tx.pattern = Pattern::Procedural { style: PatternStyle::Canvas, size: 128, seed: 1 };
    tx.pattern_id = None;
    tx.each_tip = false;
    tx.depth = grain / 100.0;
    tx.scale = (1.0 - rough * 0.05).clamp(0.5, 1.0);
    tx.contrast = (rough / 10.0 * 0.6).clamp(0.0, 1.0);
    tools.brush_changed();
}

pub(crate) fn panel(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let mut grain = app.ui.canvas_grain;
    let mut rough = app.ui.canvas_roughness;
    let g = ui.add(egui::Slider::new(&mut grain, 0.0..=100.0).suffix("%").text("Grain")).changed();
    let r = ui.add(egui::Slider::new(&mut rough, 0.0..=10.0).text("Roughness")).changed();
    if g || r {
        app.ui.canvas_grain = grain;
        app.ui.canvas_roughness = rough;
        apply(app);
    }
}
