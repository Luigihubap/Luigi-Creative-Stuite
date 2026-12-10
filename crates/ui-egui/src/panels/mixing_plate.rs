//! Luigi Art's mixing plate: a clean surface (an empty `app.ui.mixing_plate`) the active brush colour paints
//! onto and mixes on. Alt-click, right-click or the Eyedropper toggle picks a mixed colour back as the foreground;
//! Clear wipes the plate.

use super::LabsGraphicsApp;

const W: usize = 256;
const H: usize = 160;
const FILL: [u8; 3] = [0xd9, 0xd2, 0xc4];
const RADIUS: f32 = 9.0;

fn blank() -> Vec<u8> {
    FILL.iter().copied().chain([255]).cycle().take(W * H * 4).collect()
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn at(px: &[u8], x: usize, y: usize) -> [f32; 3] {
    let i = (y * W + x) * 4;
    [px[i] as f32, px[i + 1] as f32, px[i + 2] as f32]
}

/// One soft dab: the stroke's carried paint picks up what is under the tip and a little of the brush colour, then
/// is pushed into the plate, so a stroke through two colours blends them.
fn dab(px: &mut [u8], carried: &mut [f32; 3], brush: [f32; 3], first: bool, cx: f32, cy: f32) {
    if first {
        *carried = brush;
    }
    let under = at(px, (cx as usize).min(W - 1), (cy as usize).min(H - 1));
    *carried = mix(mix(*carried, under, 0.15), brush, 0.08);
    let (x0, x1) = ((cx - RADIUS).floor().max(0.0) as usize, ((cx + RADIUS).ceil() as usize).min(W - 1));
    let (y0, y1) = ((cy - RADIUS).floor().max(0.0) as usize, ((cy + RADIUS).ceil() as usize).min(H - 1));
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / RADIUS;
            if d < 1.0 {
                let m = mix(at(px, x, y), *carried, 0.45 * (1.0 - d * d));
                let i = (y * W + x) * 4;
                px[i] = m[0].round() as u8;
                px[i + 1] = m[1].round() as u8;
                px[i + 2] = m[2].round() as u8;
            }
        }
    }
}

/// A cheap stamp of the plate's pixels (the same sampling the panel's version uses) that tells the cached texture
/// when to rebuild.
fn stamp(plate: &Option<([usize; 2], Vec<u8>)>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    match plate {
        None => 0_u8.hash(&mut h),
        Some((_, rgba)) => {
            rgba.len().hash(&mut h);
            for chunk in rgba.chunks(16) {
                chunk[0].hash(&mut h);
                chunk.last().copied().unwrap_or(0).hash(&mut h);
                chunk[chunk.len() / 2].hash(&mut h);
            }
        }
    }
    h.finish()
}

pub(crate) fn panel(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let id = ui.id().with("luigi_mixing_plate");
    let eye_id = id.with("eyedropper");
    let carried_id = id.with("carried");
    let mut eyedropper: bool = ui.data_mut(|d| d.get_temp(eye_id)).unwrap_or(false);
    ui.horizontal(|ui| {
        if ui.small_button("Clear").clicked() {
            app.ui.mixing_plate = None;
        }
        ui.toggle_value(&mut eyedropper, "Eyedropper").on_hover_text("Or Alt-click / right-click the plate to pick a mixed colour");
    });
    ui.data_mut(|d| d.insert_temp(eye_id, eyedropper));

    let size = egui::vec2(ui.available_width(), ui.available_height().max(120.0));
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let plate_rect = rect.shrink(6.0);
    let alt = ui.input(|i| i.modifiers.alt);
    let to_px = |pos: egui::Pos2| {
        let n = ((pos - plate_rect.min) / plate_rect.size()).clamp(egui::Vec2::ZERO, egui::Vec2::splat(0.999));
        (n.x * W as f32, n.y * H as f32)
    };
    let brush = {
        let c = app.session.tools.foreground;
        [c[0].clamp(0.0, 1.0) * 255.0, c[1].clamp(0.0, 1.0) * 255.0, c[2].clamp(0.0, 1.0) * 255.0]
    };

    let mut picked: Option<[u8; 3]> = None;
    if let Some(pos) = resp.interact_pointer_pos().filter(|p| plate_rect.contains(*p)) {
        let (x, y) = to_px(pos);
        let sampling = resp.secondary_clicked() || (resp.clicked() && (alt || eyedropper));
        let painting = !sampling && !alt && !eyedropper && (resp.dragged_by(egui::PointerButton::Primary) || resp.clicked());
        if sampling {
            if let Some((_, px)) = app.ui.mixing_plate.as_ref() {
                let c = at(px, x as usize, y as usize);
                picked = Some([c[0] as u8, c[1] as u8, c[2] as u8]);
            } else {
                picked = Some(FILL);
            }
        } else if painting {
            let first = resp.drag_started() || resp.clicked();
            let mut carried: [f32; 3] = ui.data_mut(|d| d.get_temp(carried_id)).unwrap_or(brush);
            let (_, px) = app.ui.mixing_plate.get_or_insert_with(|| ([W, H], blank()));
            dab(px, &mut carried, brush, first, x, y);
            ui.data_mut(|d| d.insert_temp(carried_id, carried));
        }
    }

    // Draw: rebuild the texture only when the plate changed.
    let now = stamp(&app.ui.mixing_plate);
    let cached: Option<(egui::TextureHandle, u64)> = ui.data_mut(|d| d.get_temp(id));
    let tex = match cached {
        Some((tex, seen)) if seen == now => tex,
        _ => {
            let bytes = app.ui.mixing_plate.as_ref().map_or_else(blank, |(_, px)| px.clone());
            let img = egui::ColorImage::from_rgba_unmultiplied([W, H], &bytes);
            let tex = ui.ctx().load_texture("luigi_mixing_plate", img, egui::TextureOptions::LINEAR);
            ui.data_mut(|d| d.insert_temp(id, (tex.clone(), now)));
            tex
        }
    };
    ui.painter().image(tex.id(), plate_rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);

    if let Some(c) = picked {
        let hex = format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
        let _ = app.run("tools.setColors", serde_json::json!({ "foreground": hex }));
    }
}
