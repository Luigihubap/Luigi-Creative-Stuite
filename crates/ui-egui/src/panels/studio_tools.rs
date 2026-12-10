//! Luigi Art's Tools / Brush preset panel: a dark header with its two tabs, the tool area, then Size and
//! Blend. Size and Blend drive the active brush's size and flow.

use super::LabsGraphicsApp;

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
            ("Mixer", "Mixer Brush Tool", crate::state::Tool::MixerBrush),
            ("Smudge", "Smudge Tool (use Bristles in its options for streaky brush marks)", crate::state::Tool::Smudge),
            ("Blur", "Blur Tool", crate::state::Tool::Blur),
            ("Eraser", "Eraser Tool", crate::state::Tool::Eraser),
            ("Bucket", "Paint Bucket Tool", crate::state::Tool::PaintBucket),
            ("Grad", "Gradient Tool", crate::state::Tool::Gradient),
            ("Dodge", "Dodge Tool", crate::state::Tool::Dodge),
            ("Pen", "Pen Tool", crate::state::Tool::Pen),
        ];
        let current = app.ui.tool;
        let mut picked = None;
        egui::Grid::new(tab_id.with("grid")).spacing([4.0, 4.0]).show(ui, |ui| {
            for (i, (label, hover, tool)) in TOOLS.iter().enumerate() {
                let button = egui::Button::new(egui::RichText::new(*label).size(11.0)).selected(current == *tool);
                if ui.add_sized([40.0, 30.0], button).on_hover_text(*hover).clicked() {
                    picked = Some(*tool);
                }
                if i % 3 == 2 {
                    ui.end_row();
                }
            }
        });
        if let Some(tool) = picked {
            crate::tool_memory::select(app, tool);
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
}
