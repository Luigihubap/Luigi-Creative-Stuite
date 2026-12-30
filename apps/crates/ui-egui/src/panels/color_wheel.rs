//! Luigi Art's colour wheel: a hue ring with a saturation/value triangle inside it. Dragging the ring sets the
//! hue, dragging inside the triangle sets saturation and value; both drive the foreground colour.

use super::LabsGraphicsApp;
use egui::{Color32, Pos2, Sense, Shape, Stroke, epaint::Mesh, pos2, vec2};
use std::f32::consts::TAU;

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = (h.rem_euclid(1.0)) * 6.0;
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match i as i32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

fn rgb_to_hsv(c: [f32; 3]) -> (f32, f32, f32) {
    let (r, g, b) = (c[0], c[1], c[2]);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, if max <= 1e-6 { 0.0 } else { d / max }, max)
}

fn color32(c: [f32; 3]) -> Color32 {
    Color32::from_rgb((c[0].clamp(0.0, 1.0) * 255.0).round() as u8, (c[1].clamp(0.0, 1.0) * 255.0).round() as u8, (c[2].clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The triangle's corners for hue angle `h` (0..1): pure hue, white, black.
fn corners(center: Pos2, r: f32, h: f32) -> [Pos2; 3] {
    let a = h * TAU;
    let at = |k: f32| center + vec2((a + k).cos(), -(a + k).sin()) * r;
    [at(0.0), at(TAU / 3.0), at(2.0 * TAU / 3.0)]
}

pub(crate) fn panel(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let id = ui.id().with("luigi_color_wheel");
    let fg = app.session.tools.foreground;
    let (fh, fs, fv) = rgb_to_hsv([fg[0], fg[1], fg[2]]);
    // Keep the hue the person dragged to while the colour is grey (hue is undefined there).
    let mut hue: f32 = ui.data_mut(|d| d.get_temp(id.with("hue"))).unwrap_or(fh);
    if fs > 0.02 && fv > 0.02 && (hue - fh).abs() > 0.004 && (hue - fh).abs() < 0.996 {
        hue = fh;
    }
    let (mut sat, mut val) = (fs, fv);

    let side = ui.available_width().min(ui.available_height()).clamp(110.0, 180.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), side), Sense::click_and_drag());
    let center = rect.center();
    let outer = side * 0.5 - 2.0;
    let inner = outer * 0.80;
    let painter = ui.painter_at(rect);

    // Hue ring as a mesh of wedges.
    let steps = 72;
    let mut ring = Mesh::default();
    for i in 0..steps {
        let (a0, a1) = (i as f32 / steps as f32, (i + 1) as f32 / steps as f32);
        let c0 = color32(hsv_to_rgb(a0, 1.0, 1.0));
        let c1 = color32(hsv_to_rgb(a1, 1.0, 1.0));
        let dir = |a: f32| vec2((a * TAU).cos(), -(a * TAU).sin());
        let base = ring.vertices.len() as u32;
        ring.colored_vertex(center + dir(a0) * outer, c0);
        ring.colored_vertex(center + dir(a0) * inner, c0);
        ring.colored_vertex(center + dir(a1) * outer, c1);
        ring.colored_vertex(center + dir(a1) * inner, c1);
        ring.add_triangle(base, base + 1, base + 2);
        ring.add_triangle(base + 1, base + 3, base + 2);
    }
    painter.add(Shape::mesh(ring));

    // Saturation / value triangle.
    let tri_r = inner - 4.0;
    let [pure, white, black] = corners(center, tri_r, hue);
    let mut tri = Mesh::default();
    tri.colored_vertex(pure, color32(hsv_to_rgb(hue, 1.0, 1.0)));
    tri.colored_vertex(white, Color32::WHITE);
    tri.colored_vertex(black, Color32::BLACK);
    tri.add_triangle(0, 1, 2);
    painter.add(Shape::mesh(tri));

    // Input.
    #[derive(PartialEq, Clone, Copy)]
    enum Drag {
        Ring,
        Triangle,
    }
    let drag_id = id.with("drag");
    let mut drag: Option<Drag> = ui.data_mut(|d| d.get_temp(drag_id)).flatten();
    if resp.drag_started() || resp.clicked() {
        drag = resp.interact_pointer_pos().and_then(|p| {
            let dist = (p - center).length();
            if dist >= inner - 2.0 && dist <= outer + 4.0 {
                Some(Drag::Ring)
            } else if dist < inner - 2.0 {
                Some(Drag::Triangle)
            } else {
                None
            }
        });
    }
    if !resp.dragged() && !resp.clicked() {
        drag = None;
    }
    let mut changed = false;
    if let (Some(mode), Some(p)) = (drag, resp.interact_pointer_pos()) {
        match mode {
            Drag::Ring => {
                let v = p - center;
                hue = ((-v.y).atan2(v.x) / TAU).rem_euclid(1.0);
                changed = true;
            }
            Drag::Triangle => {
                let [pure, white, black] = corners(center, tri_r, hue);
                // Barycentric coordinates of the pointer, clamped into the triangle.
                let (v0, v1, v2) = (white - pure, black - pure, p - pure);
                let d = v0.x * v1.y - v1.x * v0.y;
                if d.abs() > 1e-6 {
                    let mut w = (v2.x * v1.y - v1.x * v2.y) / d; // weight of white
                    let mut k = (v0.x * v2.y - v2.x * v0.y) / d; // weight of black
                    w = w.max(0.0);
                    k = k.max(0.0);
                    let sum = w + k;
                    if sum > 1.0 {
                        w /= sum;
                        k /= sum;
                    }
                    let pw = 1.0 - w - k; // weight of the pure hue
                    val = (pw + w).clamp(0.0, 1.0);
                    sat = if val > 1e-4 { (pw / val).clamp(0.0, 1.0) } else { 0.0 };
                    changed = true;
                }
            }
        }
    }
    ui.data_mut(|d| {
        d.insert_temp(id.with("hue"), hue);
        d.insert_temp(drag_id, drag);
    });

    // Markers.
    let ring_mid = (outer + inner) * 0.5;
    let hp = center + vec2((hue * TAU).cos(), -(hue * TAU).sin()) * ring_mid;
    painter.circle_stroke(hp, 5.0, Stroke::new(2.0, Color32::WHITE));
    painter.circle_stroke(hp, 6.5, Stroke::new(1.0, Color32::BLACK));
    let [pure, white, black] = corners(center, tri_r, hue);
    let pw = sat * val;
    let (ww, kw) = (val - pw, 1.0 - val);
    let sp = pos2(pure.x * pw + white.x * ww + black.x * kw, pure.y * pw + white.y * ww + black.y * kw);
    painter.circle_stroke(sp, 4.5, Stroke::new(2.0, Color32::WHITE));
    painter.circle_stroke(sp, 6.0, Stroke::new(1.0, Color32::BLACK));

    if changed {
        let c = color32(hsv_to_rgb(hue, sat, val));
        // Skip a pick that lands on the colour already set: no work for the rest of the app.
        let now = color32([fg[0], fg[1], fg[2]]);
        if c != now {
            let hex = format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
            // One history step for the whole drag: every pick of a drag shares a key.
            let serial_id = id.with("serial");
            let mut serial: u64 = ui.data_mut(|d| d.get_temp(serial_id)).unwrap_or(0);
            if resp.drag_started() || resp.clicked() {
                serial += 1;
                ui.data_mut(|d| d.insert_temp(serial_id, serial));
            }
            let _ = app.run("tools.setColors", serde_json::json!({ "foreground": hex, "coalesce": format!("color-wheel-{serial}") }));
        }
    }
}
