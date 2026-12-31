//! The Luigi Retouching panel of the Graphics workspace: pick the steps and their strengths and
//! press Retouch, or press Auto Retouch. Each step comes back as its own layer.

use serde_json::{Map, Value, json};

use crate::LabsGraphicsApp;
use labsgraphics_engine::luigi_retouch_cmds::STEPS;

const CMD: &str = "layer.luigiRetouch";
const BLUE: egui::Color32 = egui::Color32::from_rgb(20, 115, 230);

#[derive(Clone, Copy)]
struct Panel {
    open: bool,
    on: [bool; STEPS.len()],
    strength: [f32; STEPS.len()],
}

impl Default for Panel {
    fn default() -> Self {
        let mut strength = [0.0; STEPS.len()];
        for (to, step) in strength.iter_mut().zip(STEPS) {
            *to = if step.2 > 0.0 { step.2 } else { 100.0 };
        }
        Self { open: false, on: STEPS.map(|step| step.2 > 0.0), strength }
    }
}

fn toggle(ui: &mut egui::Ui, on: &mut bool, name: &str) {
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(34.0, 18.0), egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, name));
    let fill = if *on { BLUE } else { egui::Color32::from_gray(90) };
    ui.painter().rect_filled(rect, 9.0, fill);
    let x = if *on { rect.right() - 9.0 } else { rect.left() + 9.0 };
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 7.0, egui::Color32::WHITE);
}

fn big_button(ui: &mut egui::Ui, text: &str, fill: egui::Color32) -> bool {
    let text = egui::RichText::new(text).strong().color(egui::Color32::WHITE);
    ui.add_sized([ui.available_width(), 32.0], egui::Button::new(text).fill(fill).corner_radius(16.0)).clicked()
}

fn retouch(app: &mut LabsGraphicsApp, ctx: &egui::Context, params: Value) {
    if let Err(error) = crate::menus::invoke(app, ctx, CMD, params) {
        app.ui.status = error;
        app.ui.status_error = true;
    }
}

pub(crate) fn show(app: &mut LabsGraphicsApp, ctx: &egui::Context) {
    // The Graphics workspace keeps the stored id "essentials".
    if app.workspaces.set.current != "essentials" || app.session.active().is_none() {
        return;
    }
    let id = egui::Id::new("luigi-retouching");
    let mut panel: Panel = ctx.data(|d| d.get_temp(id)).unwrap_or_default();

    egui::Area::new(id.with("launcher")).anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(64.0, -44.0)).show(ctx, |ui| {
        let text = egui::RichText::new("✨ Luigi Retouching").strong().color(egui::Color32::WHITE);
        if ui.add(egui::Button::new(text).fill(BLUE).corner_radius(16.0).min_size(egui::vec2(0.0, 32.0))).clicked() {
            panel.open = !panel.open;
        }
    });

    let mut open = panel.open;
    let ready = crate::menus::is_enabled(app, CMD);
    let mut request = None;
    egui::Window::new("Luigi Retouching").id(id).open(&mut open).resizable(false).collapsible(true).default_pos(egui::pos2(90.0, 120.0)).show(ctx, |ui| {
        ui.set_width(280.0);
        if !ready {
            ui.label("Select the photo layer to retouch it.");
        }
        ui.add_enabled_ui(ready, |ui| {
            if big_button(ui, "Auto Retouch", egui::Color32::from_rgb(110, 70, 200)) {
                request = Some(json!({}));
            }
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Manual").weak());
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for (i, (_, name, _)) in STEPS.iter().enumerate() {
                    let (Some(on), Some(strength)) = (panel.on.get_mut(i), panel.strength.get_mut(i)) else { continue };
                    ui.group(|ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            toggle(ui, on, name);
                            ui.label(*name);
                        });
                        if *on {
                            ui.add(egui::Slider::new(strength, 1.0..=100.0).fixed_decimals(0).suffix("%"));
                        }
                    });
                }
            });
            ui.add_space(8.0);
            if big_button(ui, "Retouch", BLUE) {
                let mut params = Map::new();
                for ((key, ..), (on, strength)) in STEPS.iter().zip(panel.on.iter().zip(panel.strength)) {
                    params.insert((*key).to_owned(), json!(if *on { strength } else { 0.0 }));
                }
                request = Some(Value::Object(params));
            }
        });
        ui.add_space(4.0);
        ui.label(egui::RichText::new("Runs on this computer. Each step is a new layer: change its opacity in Layers.").weak().small());
    });
    panel.open = open;
    ctx.data_mut(|d| d.insert_temp(id, panel));
    if let Some(params) = request {
        retouch(app, ctx, params);
    }
}
