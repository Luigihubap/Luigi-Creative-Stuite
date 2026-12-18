//! Luigi Art's Tools / Brush preset panel: a dark header with its two tabs, the tool area, then Size and
//! Blend. Size and Blend drive the active brush's size and flow.

use super::LabsGraphicsApp;
use labsgraphics_paint as paint;

pub(crate) fn panel(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    // Scrolls when the dock gives it less room than it needs, so the tools and sliders are always reachable.
    egui::ScrollArea::vertical().id_salt("luigi_tools_scroll").auto_shrink([false, false]).show(ui, |ui| body(app, ui));
}

fn body(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let tab_id = ui.id().with("luigi_tools_tab");
    let mut tab: usize = ui.data_mut(|d| d.get_temp(tab_id)).unwrap_or(0);
    egui::Frame::new().fill(egui::Color32::from_gray(0x2b)).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut tab, 0, "Tools");
            ui.selectable_value(&mut tab, 1, "Brush preset");
        });
    });
    ui.data_mut(|d| d.insert_temp(tab_id, tab));
    ui.add_space(6.0);
    if tab == 0 {
        // Each button picks the real tool (the same choice as the tool strip); the active tool shows selected.
        const TOOLS: [(&str, &str, crate::state::Tool); 10] = [
            ("Pencil", "Pencil Tool", crate::state::Tool::Pencil),
            ("Brush", "Brush Tool", crate::state::Tool::Brush),
            ("Acrylic", "Acrylic Blend Brush — paints while picking up and mixing colours from the canvas, with bristle streaks, canvas tooth, drying and paint thickness (Mixer Brush engine, Acrylic on). Options and Automatic Acrylic Painting are below.", crate::state::Tool::MixerBrush),
            ("Smudge", "Smudge Tool (use Bristles in its options for streaky brush marks)", crate::state::Tool::Smudge),
            ("Blur", "Blur Tool", crate::state::Tool::Blur),
            ("Eraser", "Eraser Tool", crate::state::Tool::Eraser),
            ("Bucket", "Paint Bucket Tool", crate::state::Tool::PaintBucket),
            ("Grad", "Gradient Tool", crate::state::Tool::Gradient),
            ("Dodge", "Dodge Tool", crate::state::Tool::Dodge),
            ("Pen", "Pen Tool", crate::state::Tool::Pen),
        ];
        let current = app.ui.tool;
        let acrylic_on = app.session.tools.brush.mixer.acrylic.enabled;
        let mut picked: Option<(&str, crate::state::Tool)> = None;
        egui::Grid::new(tab_id.with("grid")).spacing([4.0, 4.0]).show(ui, |ui| {
            for (i, (label, hover, tool)) in TOOLS.iter().enumerate() {
                // Acrylic is the Mixer Brush engine with its Acrylic options on, so only it shows selected then.
                let on = match *label {
                    "Acrylic" => current == *tool && acrylic_on,
                    _ => current == *tool,
                };
                let button = egui::Button::new(egui::RichText::new(*label).size(11.0)).selected(on);
                if ui.add_sized([40.0, 30.0], button).on_hover_text(*hover).clicked() {
                    picked = Some((*label, *tool));
                }
                if i % 3 == 2 {
                    ui.end_row();
                }
            }
        });
        if let Some((label, tool)) = picked {
            crate::tool_memory::select(app, tool);
            if label == "Acrylic" && !app.session.tools.brush.mixer.acrylic.enabled {
                app.session.tools.brush.mixer.acrylic.enabled = true;
                app.session.tools.brush_changed();
            }
        }
    } else {
        // The brush library: pick a preset to paint with it (the same choice as the Brushes panel).
        let current = app.session.tools.current_preset.clone();
        let count = app.session.tools.presets.len();
        let mut picked: Option<String> = None;
        egui::ScrollArea::vertical().id_salt("luigi_preset_list").max_height(130.0).auto_shrink([false, true]).show_rows(ui, 20.0, count, |ui, range| {
            for i in range {
                let name = &app.session.tools.presets[i].name;
                if ui.selectable_label(current.as_deref() == Some(name.as_str()), name.as_str()).clicked() {
                    picked = Some(name.clone());
                }
            }
        });
        if let Some(name) = picked {
            super::brush_panel::run_or_status(app, "tools.setBrush", serde_json::json!({ "preset": name }));
        }
    }
    ui.add_space(8.0);

    let mut size = app.session.tools.brush.size;
    let mut blend = app.session.tools.brush.flow * 100.0;
    let size_changed = ui.add(egui::Slider::new(&mut size, 1.0..=500.0).suffix("px").text("Size")).changed();
    let blend_changed = ui.add(egui::Slider::new(&mut blend, 0.0..=100.0).suffix("%").text("Blend")).changed();
    if size_changed || blend_changed {
        let tools = &mut app.session.tools;
        tools.brush.size = size;
        tools.brush.flow = (blend / 100.0).clamp(0.0, 1.0);
        tools.brush_changed();
    }
    acrylic_section(app, ui);
}

/// Session settings of the Automatic Acrylic Painting button (they are not part of the brush).
#[derive(Clone)]
struct AutoUi {
    stroke_size: f32,
    detail: f32,
    layers: u32,
    length: f32,
    edge_follow: f32,
    threshold: f32,
    colour_jitter: f32,
    progress: f32,
    seed: u64,
}

impl Default for AutoUi {
    fn default() -> Self {
        let d = paint::acrylic_auto::AutoAcrylicSettings::default();
        Self {
            stroke_size: d.stroke_size,
            detail: d.detail,
            layers: d.layers,
            length: d.length,
            edge_follow: d.edge_follow,
            threshold: d.threshold,
            colour_jitter: d.colour_jitter,
            progress: d.progress,
            seed: d.seed,
        }
    }
}

fn percent(ui: &mut egui::Ui, value: &mut f32, label: &str, hover: &str) {
    let mut x = *value * 100.0;
    if ui.add(egui::Slider::new(&mut x, 0.0..=100.0).suffix("%").text(label)).on_hover_text(hover).changed() {
        *value = (x / 100.0).clamp(0.0, 1.0);
    }
}

/// The Acrylic Blend Brush options (Artistic mode) and the Automatic Acrylic Painting controls.
fn acrylic_section(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    use paint::acrylic::AcrylicMode;
    ui.add_space(8.0);
    ui.separator();
    ui.label(egui::RichText::new("Acrylic Blend").strong());
    let before = app.session.tools.brush.mixer.acrylic.clone();
    let mut a = before.clone();
    ui.checkbox(&mut a.enabled, "Acrylic mode").on_hover_text("On: the Mixer Brush paints as acrylic. Off: the plain Mixer Brush.");
    ui.horizontal(|ui| {
        ui.selectable_value(&mut a.mode, AcrylicMode::Smooth, "Smooth").on_hover_text("Soft blends, faint bristle and canvas marks");
        ui.selectable_value(&mut a.mode, AcrylicMode::Rough, "Rough").on_hover_text("Full bristle streaks and broken dry-brush coverage");
    });
    percent(ui, &mut a.bristles, "Bristles", "How strongly the bristle lanes differ in paint load (streaks along the stroke)");
    percent(ui, &mut a.roughness, "Roughness", "How much the canvas tooth breaks up coverage once the brush runs dry");
    percent(ui, &mut a.body, "Body", "Opacity and covering power of the paint");
    percent(ui, &mut a.streak, "Streak", "How much canvas colour lightly loaded bristles drag along");
    percent(ui, &mut a.dry_rate, "Dry rate", "How fast the paint dries along the stroke");
    percent(ui, &mut a.variation, "Variation", "Per-stroke hue and value drift");
    percent(ui, &mut a.thickness, "Thickness", "Paint thickness recorded in the layer's height map (lit by Canvas Properties)");
    percent(ui, &mut a.grain, "Grain", "Size of the canvas tooth");
    if a != before {
        app.session.tools.brush.mixer.acrylic = a;
        app.session.tools.brush_changed();
    }
    ui.label(egui::RichText::new("Wet, Load, Mix and Flow are in the Mixer Brush options bar.").size(10.0).weak());

    ui.add_space(8.0);
    ui.label(egui::RichText::new("Automatic Acrylic Painting").strong());
    let id = ui.id().with("acrylic_auto_ui");
    let mut s: AutoUi = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    let mut layers = s.layers as f32;
    percent(ui, &mut s.stroke_size, "Largest brush", "Size of the biggest strokes, relative to the image");
    percent(ui, &mut s.detail, "Detail", "How fine the smallest strokes get");
    ui.add(egui::Slider::new(&mut layers, 1.0..=6.0).step_by(1.0).text("Brush sizes")).on_hover_text("Number of passes, largest brush first");
    s.layers = layers as u32;
    percent(ui, &mut s.length, "Stroke length", "Short dabs to long sweeps");
    percent(ui, &mut s.edge_follow, "Follow edges", "How closely strokes follow edges and forms");
    percent(ui, &mut s.threshold, "Threshold", "How different the canvas must be from the photo before a spot is painted");
    percent(ui, &mut s.colour_jitter, "Colour jitter", "Per-stroke colour variation");
    percent(ui, &mut s.progress, "Progress", "How much of the whole painting to paint; 100% is finished");
    let mut seed = s.seed as f32;
    ui.add(egui::DragValue::new(&mut seed).range(0.0..=99999.0).prefix("Seed "));
    s.seed = seed as u64;
    ui.data_mut(|d| d.insert_temp(id, s.clone()));
    let enabled = app.session.active().is_some();
    if ui
        .add_enabled(enabled, egui::Button::new("Auto Paint active layer"))
        .on_hover_text("Paints the active layer's photo as an acrylic painting (inside the selection if there is one). One Undo step; Undo and run again with another Progress or Seed.")
        .clicked()
    {
        let params = serde_json::json!({
            "strokeSize": s.stroke_size, "detail": s.detail, "layers": s.layers, "length": s.length,
            "edgeFollow": s.edge_follow, "threshold": s.threshold, "colourJitter": s.colour_jitter,
            "progress": s.progress, "seed": s.seed,
        });
        match app.run("paint.acrylicAuto", params) {
            Ok(r) => app.ui.status = format!("Acrylic painting: {} strokes", r.get("strokes").and_then(|v| v.as_u64()).unwrap_or(0)),
            Err(e) => app.ui.status = e,
        }
    }
}
