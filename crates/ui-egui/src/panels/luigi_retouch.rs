//! The Luigi Retouching panel of the Graphics workspace: pick the steps and their strengths,
//! drag while watching the photo, then OK keeps the steps as layers and Cancel removes them.

use labsgraphics_doc::Layer;
use serde_json::{Value, json};

use crate::LabsGraphicsApp;
use labsgraphics_engine::luigi_retouch_cmds::STEPS;

const CMD: &str = "layer.luigiRetouch";
const BLUE: egui::Color32 = egui::Color32::from_rgb(20, 115, 230);

#[derive(Clone)]
struct Panel {
    open: bool,
    on: [bool; STEPS.len()],
    strength: [f32; STEPS.len()],
    /// The preview has been asked for and is being made.
    asked: bool,
    /// The retouching groups that were there before it was asked for.
    before: Vec<u64>,
    preview: Option<Preview>,
}

/// The preview's layers: its group, and each step's layer with the step's index.
#[derive(Clone)]
struct Preview {
    group: u64,
    layers: Vec<(usize, u64)>,
}

impl Default for Panel {
    fn default() -> Self {
        let mut strength = [0.0; STEPS.len()];
        for (to, step) in strength.iter_mut().zip(STEPS) {
            *to = step.2;
        }
        Self { open: false, on: [true; STEPS.len()], strength, asked: false, before: Vec::new(), preview: None }
    }
}

impl Panel {
    fn opacity(&self, i: usize) -> f32 {
        match (self.on.get(i), self.strength.get(i)) {
            (Some(true), Some(s)) => s / 100.0,
            _ => 0.0,
        }
    }
}

/// Every "Luigi Retouching" group of the document, outermost first.
fn groups<'a>(layers: &'a [Layer], found: &mut Vec<&'a Layer>) {
    for layer in layers {
        if let Some(children) = layer.children() {
            if layer.name == "Luigi Retouching" {
                found.push(layer);
            }
            groups(children, found);
        }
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

fn run(app: &mut LabsGraphicsApp, ctx: &egui::Context, command: &str, params: Value) {
    if let Err(error) = crate::menus::invoke(app, ctx, command, params) {
        app.ui.status = error;
        app.ui.status_error = true;
    }
}

/// Changes on every run, so the tab is never replayed with old settings.
static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn version() -> u64 {
    REVISION.load(std::sync::atomic::Ordering::Relaxed)
}

/// The Luigi Retouching tab beside Layers.
pub(crate) fn dock(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let ctx = &ui.ctx().clone();
    REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if app.session.active().is_none() {
        ui.weak("Open a photo to retouch it.");
        return;
    }
    let id = egui::Id::new("luigi-retouching");
    let mut panel: Panel = ctx.data(|d| d.get_temp(id)).unwrap_or_default();

    // Find the preview's layers once they are made, and forget them if they are gone.
    let mut found = Vec::new();
    if let Some(document) = app.session.active() {
        groups(&document.doc.layers, &mut found);
    }
    if panel.asked {
        // The newest group holds a layer for every step that found something to do.
        if let Some(group) = found.iter().max_by_key(|g| g.id.0)
            && let Some(children) = group.children()
            && !panel.before.contains(&group.id.0)
        {
            let layers = children.iter().filter_map(|l| STEPS.iter().position(|s| s.1 == l.name).map(|i| (i, l.id.0))).collect();
            panel.preview = Some(Preview { group: group.id.0, layers });
            panel.asked = false;
        }
    } else if panel.preview.as_ref().is_some_and(|p| !found.iter().any(|g| g.id.0 == p.group)) {
        panel.preview = None;
        panel.open = false;
    }
    let existing: Vec<u64> = found.iter().map(|g| g.id.0).collect();

    // Opening the panel makes the preview; nothing shows on the photo until a slider or Auto asks for it.
    let ready = crate::menus::is_enabled(app, CMD);
    if panel.open && ready && panel.preview.is_none() && !panel.asked {
        let mut params: serde_json::Map<String, Value> = STEPS.iter().enumerate().map(|(i, s)| (s.0.to_owned(), json!(panel.opacity(i) * 100.0))).collect();
        params.insert("live".into(), json!(true));
        panel.before = existing;
        panel.asked = true;
        run(app, ctx, CMD, Value::Object(params));
    }

    if !panel.open && big_button(ui, "Start retouching", BLUE) {
        panel.open = true;
        ctx.request_repaint();
    }
    let mut changed = Vec::new();
    let mut finish = None;
    if panel.open {
        if panel.preview.is_none() {
            ui.label(if panel.asked { "Preparing your photo…" } else { "Select the photo layer to retouch it." });
        }
        ui.add_enabled_ui(panel.preview.is_some(), |ui| {
            if big_button(ui, "Auto Retouch", egui::Color32::from_rgb(110, 70, 200)) {
                for (i, step) in STEPS.iter().enumerate() {
                    if let (Some(on), Some(strength)) = (panel.on.get_mut(i), panel.strength.get_mut(i)) {
                        (*on, *strength) = (true, step.2);
                        changed.push(i);
                    }
                }
            }
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Drag to see the change on your photo").weak());
            egui::ScrollArea::vertical().max_height((ui.available_height() - 48.0).max(120.0)).show(ui, |ui| {
                for (i, (_, name, _)) in STEPS.iter().enumerate() {
                    let (Some(on), Some(strength)) = (panel.on.get_mut(i), panel.strength.get_mut(i)) else { continue };
                    ui.group(|ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let was = *on;
                            toggle(ui, on, name);
                            if was != *on {
                                changed.push(i);
                            }
                            ui.label(*name);
                        });
                        if *on && ui.add(egui::Slider::new(strength, 0.0..=100.0).fixed_decimals(0).suffix("%")).changed() {
                            changed.push(i);
                        }
                    });
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let half = ((ui.available_width() - 8.0) / 2.0).max(60.0);
                if ui.add_sized([half, 32.0], egui::Button::new(egui::RichText::new("OK").strong().color(egui::Color32::WHITE)).fill(BLUE)).clicked() {
                    finish = Some(true);
                }
                if ui.add_sized([half, 32.0], egui::Button::new("Cancel")).clicked() {
                    finish = Some(false);
                }
            });
        });
    }
    if let Some(preview) = panel.preview.clone() {
        for (i, layer) in &preview.layers {
            if changed.contains(i) {
                run(app, ctx, "layer.setProps", json!({"layer": layer, "opacity": panel.opacity(*i)}));
            }
        }
        match finish {
            Some(true) => {
                // Only the steps in use stay as layers.
                let unused: Vec<u64> = preview.layers.iter().filter(|(i, _)| panel.opacity(*i) <= 0.0).map(|l| l.1).collect();
                if unused.len() == preview.layers.len() {
                    run(app, ctx, "layer.delete", json!({"layer": preview.group}));
                } else {
                    for layer in unused {
                        run(app, ctx, "layer.delete", json!({"layer": layer}));
                    }
                }
            }
            Some(false) => run(app, ctx, "layer.delete", json!({"layer": preview.group})),
            None => {}
        }
    }
    // Closing while the preview is still being made keeps the panel, so that the preview can be removed.
    panel.open = panel.open && (finish.is_none() || panel.asked);
    if finish.is_some() && !panel.asked {
        panel = Panel::default();
    }
    ctx.data_mut(|d| d.insert_temp(id, panel));
}
