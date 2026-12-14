//! The two right-hand columns: Effects & Presets and Properties, then Transform & Keyframes and Layers & Assets.

use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, vec2};

use super::view::{Action, Add, Snapshot};
use super::{FIELD, HEADER, LINE, PANEL, State, TEXT, WEAK, backend, icon, icon_button, kind_color, pill, text, timeline};

fn panel(ui: &egui::Ui, rect: Rect, title: &str) -> Rect {
    let p = ui.painter();
    p.rect_filled(rect, 4.0, PANEL);
    p.rect_stroke(rect, 4.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    text(p, rect.left_top() + vec2(10.0, 15.0), Align2::LEFT_CENTER, title, 13.0, TEXT);
    Rect::from_min_max(rect.min + vec2(0.0, 28.0), rect.max)
}

/// The engine's effects by category. Double-click applies one to the selected layers.
fn effects(ui: &mut egui::Ui, body: Rect, st: &mut State, actions: &mut Vec<Action>) {
    let search = Rect::from_min_size(body.min + vec2(8.0, 0.0), vec2(body.width() - 16.0, 22.0));
    ui.put(search, egui::TextEdit::singleline(&mut st.search).hint_text("Search effects"));
    let list = Rect::from_min_max(body.min + vec2(6.0, 28.0), body.max - vec2(4.0, 4.0));
    let needle = st.search.trim().to_lowercase();
    ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
        ui.set_clip_rect(list.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt("m2d.effects").auto_shrink([false, false]).show(ui, |ui| {
            let all = backend::effects();
            let mut categories: Vec<&str> = all.iter().map(|e| e.0).collect();
            categories.dedup();
            for category in categories {
                let found: Vec<_> = all.iter().filter(|e| e.0 == category && (needle.is_empty() || e.1.to_lowercase().contains(&needle))).collect();
                if found.is_empty() {
                    continue;
                }
                egui::CollapsingHeader::new(category).id_salt(("m2d.category", category)).open((!needle.is_empty()).then_some(true)).show(ui, |ui| {
                    for (_, name, id) in found {
                        if ui.selectable_label(false, *name).on_hover_text("Double-click to apply to the selected layer").double_clicked() {
                            actions.push(Action::Effect(id));
                        }
                    }
                });
            }
        });
    });
}

pub(super) fn show(ui: &mut egui::Ui, col_a: Rect, col_b: Rect, snap: &Snapshot, st: &mut State, actions: &mut Vec<Action>) {
    let p = ui.painter().clone();
    let layer = snap.active.as_ref().and_then(|c| c.layers.iter().find(|l| l.selected));

    // ---- Effects & Presets, Properties
    let ha = (col_a.height() * 0.6).round();
    let top = Rect::from_min_size(col_a.min, vec2(col_a.width(), ha));
    let body = panel(ui, top, "Effects & Presets");
    effects(ui, body, st, actions);
    let title = layer.map_or_else(|| "Properties: None".to_owned(), |l| format!("Properties: {}", l.name));
    let body = panel(ui, Rect::from_min_max(Pos2::new(col_a.left(), top.bottom() + 6.0), col_a.max), &title);
    match layer {
        Some(l) => {
            for (i, prop) in l.props.iter().enumerate() {
                let y = body.top() + i as f32 * 22.0;
                if y + 20.0 > body.bottom() {
                    break;
                }
                timeline::stopwatch(ui, Rect::from_min_size(Pos2::new(body.left() + 8.0, y), vec2(16.0, 20.0)), l.id, prop, !l.locked, actions);
                text(&p, Pos2::new(body.left() + 30.0, y + 10.0), Align2::LEFT_CENTER, prop.label, 11.5, TEXT);
                text(&p, Pos2::new(body.left() + 110.0, y + 10.0), Align2::LEFT_CENTER, &timeline::value_text(prop.path, &prop.value), 11.5, super::ACCENT);
            }
        }
        None => text(&p, body.center(), Align2::CENTER_CENTER, "No object selected", 11.5, WEAK),
    }

    // ---- Transform & Keyframes
    let hb = 184.0_f32.min(col_b.height() * 0.55);
    let tr = Rect::from_min_size(col_b.min, vec2(col_b.width(), hb));
    let body = panel(ui, tr, "Transform & Keyframes");
    if let Some(l) = layer {
        for (i, prop) in l.props.iter().enumerate() {
            let y = body.top() + i as f32 * 22.0;
            text(&p, Pos2::new(body.left() + 10.0, y + 10.0), Align2::LEFT_CENTER, prop.label, 11.0, WEAK);
            let fields = Rect::from_min_size(Pos2::new(body.left() + 70.0, y + 1.0), vec2(body.width() - 80.0, 18.0));
            p.rect_filled(fields, 2.0, FIELD);
            // Its own id space: the timeline shows the same property.
            ui.push_id("m2d.transform", |ui| timeline::value_fields(ui, fields, l.id, prop, st.drag_serial, actions));
        }
    } else {
        text(&p, body.left_top() + vec2(10.0, 20.0), Align2::LEFT_CENTER, "Select a layer", 11.5, WEAK);
    }
    let ey = body.top() + 92.0;
    let has_keys = snap.active.as_ref().is_some_and(|c| c.layers.iter().any(|l| l.props.iter().any(|p| p.keys.iter().any(|k| k.selected))));
    text(&p, Pos2::new(body.left() + 10.0, ey + 12.0), Align2::LEFT_CENTER, "Ease", 11.0, WEAK);
    let eases = [("ease_linear", "linear", "Linear"), ("ease_in", "in", "Easy Ease In"), ("ease_out", "out", "Easy Ease Out"), ("ease_both", "both", "Easy Ease (F9)"), ("ease_hold", "hold", "Hold")];
    for (i, (ic, which, tip)) in eases.iter().enumerate() {
        let r = Rect::from_min_size(Pos2::new(body.left() + 58.0 + i as f32 * 32.0, ey), vec2(26.0, 24.0));
        if icon_button(ui, r, ic, ic, tip, false, has_keys) {
            actions.push(Action::Ease(which));
        }
    }
    text(&p, Pos2::new(body.left() + 10.0, ey + 40.0), Align2::LEFT_CENTER, "Select keyframes to ease them", 10.0, WEAK);

    // ---- Layers & Assets
    let body = panel(ui, Rect::from_min_max(Pos2::new(col_b.left(), tr.bottom() + 6.0), col_b.max), "Layers & Assets");
    let ready = snap.active.is_some();
    let w = (body.width() - 28.0) / 4.0;
    for (i, (label, action)) in [("+ Solid", Action::Add(Add::Solid)), ("+ Shape", Action::Add(Add::Shape)), ("+ Text", Action::Add(Add::Text)), ("Delete", Action::Delete)].into_iter().enumerate() {
        let r = Rect::from_min_size(body.min + vec2(8.0 + i as f32 * (w + 4.0), 2.0), vec2(w, 22.0));
        if pill(ui, r, label, label, HEADER, ready) {
            actions.push(action);
        }
    }
    let list = Rect::from_min_max(body.min + vec2(0.0, 30.0), body.max - vec2(0.0, 4.0));
    if snap.comps.is_empty() {
        text(&p, list.center(), Align2::CENTER_CENTER, "No composition", 11.5, WEAK);
        return;
    }
    // Every composition, and under the active one its layers (top of the stack first).
    let lp = p.with_clip_rect(list);
    if ui.rect_contains_pointer(list) {
        st.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    let count: usize = snap.comps.len() + snap.active.as_ref().map_or(0, |c| c.layers.len());
    st.scroll = st.scroll.clamp(0.0, (count as f32 * 22.0 - list.height()).max(0.0));
    let mut y = list.top() - st.scroll;
    for (id, name) in &snap.comps {
        let active = snap.active.as_ref().filter(|c| c.id == *id);
        let r = Rect::from_min_size(Pos2::new(list.left() + 6.0, y), vec2(list.width() - 12.0, 20.0));
        if list.intersects(r) {
            let response = ui.interact(r.intersect(list), ui.auto_id_with(("m2d.comp", *id)), Sense::click());
            if active.is_some() || response.hovered() {
                lp.rect_filled(r, 2.0, HEADER);
            }
            if response.clicked() && active.is_none() {
                st.playing = false;
                backend::select(*id);
                ui.ctx().request_repaint();
            }
            icon(&lp, "dup", Rect::from_center_size(Pos2::new(r.left() + 13.0, r.center().y), vec2(14.0, 14.0)), if active.is_some() { super::ACCENT } else { WEAK });
            text(&lp, Pos2::new(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, name, 11.5, TEXT);
        }
        y += 22.0;
        for l in active.map(|c| c.layers.as_slice()).unwrap_or_default() {
            let r = Rect::from_min_size(Pos2::new(list.left() + 22.0, y), vec2(list.width() - 28.0, 20.0));
            if list.intersects(r) {
                let response = ui.interact(r.intersect(list), ui.auto_id_with(("m2d.asset", l.id)), Sense::click());
                if l.selected || response.hovered() {
                    lp.rect_filled(r, 2.0, if l.selected { Color32::from_rgb(34, 66, 108) } else { HEADER });
                }
                if response.clicked() {
                    actions.push(Action::Select { layer: l.id, toggle: false });
                }
                lp.rect_filled(Rect::from_center_size(Pos2::new(r.left() + 10.0, r.center().y), vec2(10.0, 10.0)), 1.0, kind_color(l.kind));
                text(&lp, Pos2::new(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, &l.name, 11.5, TEXT);
            }
            y += 22.0;
        }
    }
}
