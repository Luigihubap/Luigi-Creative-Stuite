//! Luigi Art's Tools / Brush preset panel: a dark header with its two tabs, the tool area, then Size and
//! Blend. Size and Blend drive the active brush's size and flow.

use super::LabsGraphicsApp;
use labsgraphics_paint as paint;
use labsgraphics_paint::art_finish::{Look, art_finish_with};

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
        if paint::SIGNATURE_PAINT {
            super::skin_smudge::section(app, ui);
            super::knife_portrait::button(app, ui);
            quick_paint(app, ui);
            super::background_studio::section(app, ui);
            super::painterly::section(app, ui);
        }
        // Each button picks the real tool (the same choice as the tool strip); the active tool shows selected.
        const TOOLS: [(&str, &str, crate::state::Tool); 11] = [
            ("Pencil", "Pencil Tool", crate::state::Tool::Pencil),
            ("Brush", "Brush Tool", crate::state::Tool::Brush),
            (
                "Acrylic",
                "Acrylic Blend Brush — paints while picking up and mixing colours from the canvas, with bristle streaks, canvas tooth, drying and paint thickness (Mixer Brush engine, Acrylic on). Options and Automatic Acrylic Painting are below.",
                crate::state::Tool::MixerBrush,
            ),
            (
                "Graphite",
                "Graphite Pencil — real graphite on paper: H to 8B grades, organic paper tooth, pressure and tilt, build-up, hatching. Manual Sketch, Automatic Sketch from a photograph and manual shading controls are below (Mixer Brush engine, Graphite on).",
                crate::state::Tool::MixerBrush,
            ),
            ("Smudge", "Smudge Tool (use Bristles in its options for streaky brush marks)", crate::state::Tool::Smudge),
            ("Blur", "Blur Tool", crate::state::Tool::Blur),
            ("Eraser", "Eraser Tool", crate::state::Tool::Eraser),
            ("Bucket", "Paint Bucket Tool", crate::state::Tool::PaintBucket),
            ("Grad", "Gradient Tool", crate::state::Tool::Gradient),
            ("Dodge", "Dodge Tool", crate::state::Tool::Dodge),
            ("Pen", "Pen Tool", crate::state::Tool::Pen),
        ];
        let current = app.ui.tool;
        let graphite_on = app.session.tools.brush.mixer.graphite.enabled;
        let acrylic_on = app.session.tools.brush.mixer.acrylic.enabled && !graphite_on;
        let mut picked: Option<(&str, crate::state::Tool)> = None;
        egui::Grid::new(tab_id.with("grid")).spacing([4.0, 4.0]).show(ui, |ui| {
            for (i, (label, hover, tool)) in TOOLS.iter().enumerate() {
                // Acrylic is the Mixer Brush engine with its Acrylic options on, so only it shows selected then.
                let on = match *label {
                    "Acrylic" => current == *tool && acrylic_on,
                    "Graphite" => current == *tool && graphite_on,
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
            // Swap in this tool's own brush now, so the next frame can't overwrite what is set below.
            crate::paint_mouse::sync_tool_brush(app);
            if label == "Graphite" {
                use_graphite(app, ui);
            } else if label == "Acrylic" {
                leave_graphite(app, ui);
                if !app.session.tools.brush.mixer.acrylic.enabled {
                    app.session.tools.brush.mixer.acrylic.enabled = true;
                    app.session.tools.brush_changed();
                }
            } else if app.session.tools.brush.mixer.graphite.enabled && tool == crate::state::Tool::MixerBrush {
                leave_graphite(app, ui);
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
    if app.session.tools.brush.mixer.graphite.enabled {
        graphite_section(app, ui);
    } else {
        acrylic_section(app, ui);
    }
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

/// A one-click painting setup: a built-in preset plus the tool and settings that go with it.
struct QuickBrush {
    label: &'static str,
    preset: &'static str,
    hover: &'static str,
    size: f32,
    /// Stroke smoothing, 0..1: steadies a mouse.
    smoothing: f32,
    /// `Some((strength, bristles))` in percent makes this a Smudge brush.
    smudge: Option<(f32, f32)>,
    /// Loads the foreground colour on the Impasto Mix knife, which lays real paint thickness.
    knife: bool,
}

const fn quick(label: &'static str, preset: &'static str, hover: &'static str, size: f32, smoothing: f32, smudge: Option<(f32, f32)>) -> QuickBrush {
    QuickBrush { label, preset, hover, size, smoothing, smudge, knife: false }
}

/// The Painter's Shelf: six painting brushes, then three paint smudges.
const QUICK_BRUSHES: [QuickBrush; 9] = [
    quick("Block-in", "Oil Flat Bristle", "Big shapes and first colours", 60.0, 0.15, None),
    quick("Oil Blend", "Soft Oil Blend", "Thin, soft layers between colours", 90.0, 0.15, None),
    quick("Dry Brush", "Dry Scumble", "Broken, textured colour", 80.0, 0.1, None),
    QuickBrush {
        label: "Palette Knife",
        preset: "Palette Knife",
        hover: "Spreads, scrapes and raises thick paint. Paint Settings sets the thickness, soft to thick",
        size: 55.0,
        smoothing: 0.15,
        smudge: None,
        knife: true,
    },
    quick("Detail", "Oil Filbert", "Eyes, lips and small shapes", 12.0, 0.35, None),
    quick("Highlight", "Thick Paint", "Small raised-looking marks", 16.0, 0.25, None),
    quick("Soft Skin Blend", "Smudge: Skin Blend", "Gentle blend with a few brush marks", 60.0, 0.15, Some((45.0, 22.0))),
    quick("Bristle Drag", "Smudge: Hair Flow", "Streaky drag for hair and fur", 45.0, 0.2, Some((72.0, 70.0))),
    quick("Knife Drag", "Smudge: Knife Drag", "Long, firm-edged pull of wet colour", 80.0, 0.2, Some((88.0, 28.0))),
];

/// A large shelf button: a little painted mark that shows the brush's character, over its name.
fn shelf_button(ui: &mut egui::Ui, q: &QuickBrush, index: usize, width: f32, on: bool) -> egui::Response {
    const PAINT: [[u8; 3]; 9] =
        [[196, 98, 62], [78, 132, 168], [190, 152, 82], [128, 146, 104], [164, 92, 128], [238, 224, 178], [208, 148, 122], [150, 112, 82], [104, 140, 150]];
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 52.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), on, q.label));
    let visuals = ui.style().interact_selectable(&response, on);
    let painter = ui.painter_at(rect);
    painter.rect(rect, 6.0, visuals.weak_bg_fill, visuals.bg_stroke, egui::StrokeKind::Inside);
    let [red, green, blue] = PAINT[index % PAINT.len()];
    let color = egui::Color32::from_rgb(red, green, blue);
    let (left, span, mid) = (rect.left() + 9.0, rect.width() - 18.0, rect.top() + 17.0);
    // Line count, spacing, width and raggedness of the swatch, by brush.
    let (lines, gap, thick, ragged) = match index {
        0 => (5, 3.0, 3.0, 5.0),
        1 => (3, 4.0, 6.0, 1.0),
        2 => (6, 2.8, 1.0, 12.0),
        3 => (1, 0.0, 12.0, 0.0),
        4 => (1, 0.0, 2.0, 0.0),
        5 => (1, 0.0, 6.0, 0.0),
        6 => (4, 3.2, 4.0, 2.0),
        7 => (7, 2.2, 1.0, 10.0),
        _ => (3, 4.2, 3.6, 3.0),
    };
    for line in 0..lines {
        let y = mid + (line as f32 - (lines - 1) as f32 / 2.0) * gap;
        let start = left + ragged * ((line * 3) % 4) as f32 / 3.0;
        let end = left + span - ragged * ((line * 5 + 1) % 4) as f32 / 3.0;
        let bend = if index == 3 || index == 8 { 0.0 } else { 2.0 };
        painter.line_segment([egui::pos2(start, y + bend), egui::pos2(end, y - bend)], egui::Stroke::new(thick, color));
    }
    painter.text(
        egui::pos2(rect.center().x, rect.bottom() - 11.0),
        egui::Align2::CENTER_CENTER,
        q.label,
        egui::FontId::proportional(11.5),
        visuals.text_color(),
    );
    response
}

/// Longest side of the Oil Skin Finish preview, in pixels.
const PREVIEW_SIDE: usize = 720;

/// The open Oil Skin Finish window.
#[derive(Clone)]
struct FinishDialog {
    look: Look,
    /// A small copy of the picture for the preview.
    source: std::sync::Arc<Vec<[f32; 4]>>,
    size: [usize; 2],
    /// The preview, and the settings it was made with.
    shown: Option<(Look, bool, egui::TextureHandle)>,
    before: bool,
    /// Preview zoom (1 is the whole picture) and the point at the middle of the view, 0..1.
    zoom: f32,
    center: egui::Vec2,
}

/// The visible picture (the selected area, if any), scaled down for the preview.
fn preview_source(app: &LabsGraphicsApp) -> Option<(Vec<[f32; 4]>, [usize; 2])> {
    let doc = &app.session.active()?.doc;
    let mut bounds = labsgraphics_doc::Rect::new(0, 0, doc.size.width as i32, doc.size.height as i32);
    if let Some(sel) = &doc.selection {
        bounds = bounds.intersect(&sel.content_bounds());
    }
    let (w, h) = (bounds.width() as usize, bounds.height() as usize);
    if bounds.is_empty() || w.saturating_mul(h) > 150_000_000 {
        return None;
    }
    let scale = (PREVIEW_SIDE as f32 / w.max(h) as f32).min(1.0);
    let [sw, sh] = [w, h].map(|v| ((v as f32 * scale) as usize).max(1));
    let mut small = Vec::with_capacity(sw * sh);
    for y in 0..sh {
        // Only the source rows this preview row needs, so a large canvas is never held whole.
        let top = y * h / sh;
        let bottom = ((y + 1) * h / sh).max(top + 1);
        let band = labsgraphics_compose::render(doc, labsgraphics_doc::Rect::new(bounds.x0, bounds.y0 + top as i32, bounds.x1, bounds.y0 + bottom as i32));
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
        }
    }
    Some((small, [sw, sh]))
}

/// The preview picture: the wheel zooms about the pointer and a right (or left) drag pans. The wheel is
/// used up here, so nothing behind the window moves.
pub(super) fn zoom_view(ui: &mut egui::Ui, texture: egui::TextureId, size: egui::Vec2, zoom: &mut f32, center: &mut egui::Vec2) {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    if let Some(pointer) = resp.hover_pos() {
        let factor = ui.input_mut(|i| {
            let factor = (i.smooth_scroll_delta.y * 0.005).exp() * i.zoom_delta();
            i.smooth_scroll_delta = egui::Vec2::ZERO;
            factor
        });
        let next = (*zoom * factor).clamp(1.0, 16.0);
        let at = (pointer - rect.min) / rect.size() - egui::Vec2::splat(0.5);
        *center += at / *zoom - at / next;
        *zoom = next;
    }
    if resp.dragged() {
        *center -= resp.drag_delta() / rect.size() / *zoom;
    }
    let half = 0.5 / *zoom;
    *center = center.clamp(egui::Vec2::splat(half), egui::Vec2::splat(1.0 - half));
    let uv = egui::Rect::from_center_size(center.to_pos2(), egui::Vec2::splat(half * 2.0));
    ui.painter().image(texture, rect, uv, egui::Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::Grab);
}

/// The Oil Skin Finish button and its window: sliders, a live preview, then OK or Cancel.
fn finish_button(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let id = egui::Id::new("oil_skin_finish_dialog");
    if ui
        .add_enabled(app.session.active().is_some(), egui::Button::new("Oil Skin Finish…"))
        .on_hover_text("Opens the oil finish settings with a preview. Nothing changes until you press OK.")
        .clicked()
    {
        match preview_source(app) {
            Some((source, size)) => {
                let open = FinishDialog { look: Look::default(), source: source.into(), size, shown: None, before: false, zoom: 1.0, center: egui::Vec2::splat(0.5) };
                ui.data_mut(|d| d.insert_temp(id, open));
            }
            None => app.ui.status = "Oil Skin Finish handles up to 150 megapixels; select a smaller area".into(),
        }
    }
    ui.add_space(6.0);
    let Some(mut open) = ui.data(|d| d.get_temp::<FinishDialog>(id)) else { return };

    let (mut ok, mut cancel) = (false, false);
    let ctx = ui.ctx().clone();
    let screen = ctx.content_rect().size();
    let modal = egui::Modal::new(id).show(&ctx, |ui| {
        ui.heading("Oil Skin Finish");
        let stale = open.shown.as_ref().is_none_or(|(look, before, _)| *look != open.look || *before != open.before);
        // Repaint once a slider is let go, not on every step of the drag, so the window stays responsive.
        if stale && (open.shown.is_none() || !ui.input(|i| i.pointer.any_down())) {
            let [w, h] = open.size;
            let done = if open.before { open.source.to_vec() } else { art_finish_with(&open.source, w, h, open.look) };
            let bytes: Vec<u8> = done.iter().flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect();
            let image = egui::ColorImage::from_rgba_unmultiplied(open.size, &bytes);
            let texture = ui.ctx().load_texture("oil_finish_preview", image, egui::TextureOptions::LINEAR);
            open.shown = Some((open.look, open.before, texture));
        }
        // Side by side on a wide screen, stacked on a narrow one.
        let wide = screen.x > 700.0;
        let room = if wide { egui::vec2(screen.x - 380.0, screen.y - 140.0) } else { egui::vec2(screen.x - 48.0, screen.y * 0.4) };
        let layout = if wide { egui::Layout::left_to_right(egui::Align::Min) } else { egui::Layout::top_down(egui::Align::Min) };
        ui.with_layout(layout, |ui| {
            if let Some((_, _, t)) = &open.shown {
                let s = t.size_vec2();
                let fit = (room.x.min(640.0) / s.x).min(room.y.min(640.0) / s.y).max(0.1);
                zoom_view(ui, t.id(), s * fit, &mut open.zoom, &mut open.center);
            }
            ui.vertical(|ui| {
                egui::ScrollArea::vertical().max_height((screen.y - 180.0).max(200.0)).show(ui, |ui| {
                    let look = &mut open.look;
                    percent(ui, &mut look.strength, "Finish Strength", "How strong the whole finish is");
                    percent(ui, &mut look.detail, "Details", "Higher brings out eyes, lashes, lips and jewellery");
                    percent(ui, &mut look.smoothness, "Smoothness", "Higher blends the paint more softly");
                    percent(ui, &mut look.vibrance, "Vibrance", "How rich the colours are");
                    percent(ui, &mut look.warmth, "Warmth", "50% is unchanged. Lower is cooler, higher is warmer");
                    percent(ui, &mut look.shine, "Shine", "Glossy highlights");
                    percent(ui, &mut look.grain, "Grain", "Canvas and brush texture. 0% is clean");
                    ui.checkbox(&mut open.before, "Show before");
                    if ui.button("Reset").clicked() {
                        open.look = Look::default();
                    }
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
            "strength": l.strength, "detail": l.detail, "smoothness": l.smoothness, "vibrance": l.vibrance,
            "warmth": l.warmth, "shine": l.shine, "grain": l.grain,
        });
        match app.run("paint.artFinish", params) {
            Ok(_) => app.ui.status = "Oil Skin Finish added as a new layer".into(),
            Err(e) => app.ui.status = e,
        }
    }
    if ok || cancel || modal.should_close() {
        ui.data_mut(|d| d.remove::<FinishDialog>(id));
    } else {
        ui.data_mut(|d| d.insert_temp(id, open));
    }
}

/// Steadying for the current tool's brush: how far it trails the pointer, and curved mouse strokes.
fn stabilizer(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let smoothing = &app.session.tools.brush.smoothing;
    let mut amount = if smoothing.enabled { smoothing.amount } else { 0.0 };
    let mut curve = smoothing.mouse_curve;
    let before = (amount, curve);
    percent(ui, &mut amount, "Stabilizer", "Steadies a shaky hand. Higher is smoother but trails further behind the pointer");
    ui.checkbox(&mut curve, "Curved mouse strokes")
        .on_hover_text("Rounds the corners of a mouse stroke (needs Stabilizer above 0). Pen strokes are not curved");
    ui.add_space(6.0);
    if (amount, curve) == before {
        return;
    }
    let smoothing = &mut app.session.tools.brush.smoothing;
    smoothing.enabled = true;
    smoothing.amount = amount;
    smoothing.mouse_curve = curve;
    smoothing.catch_up_on_end = true;
    app.session.tools.brush_changed();
}

/// The Painter's Shelf. Mouse strokes use each preset's Mouse Pressure; a pen's own
/// pressure takes over as soon as one is connected.
fn quick_paint(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    ui.label(egui::RichText::new("Painter's Shelf").strong().size(15.0));
    let mut picked: Option<&QuickBrush> = None;
    let width = ((ui.available_width() - 4.0) / 2.0).clamp(96.0, 150.0);
    for (section, (start, count, columns)) in [(0, 6, 2), (6, 3, 2)].into_iter().enumerate() {
        if section == 1 {
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Paint smudges").size(11.0).weak());
        }
        egui::Grid::new(ui.id().with(("quick_paint", section))).spacing([4.0, 4.0]).show(ui, |ui| {
            for (i, q) in QUICK_BRUSHES.iter().enumerate().skip(start).take(count) {
                let tool = if q.smudge.is_some() || q.knife { crate::state::Tool::Smudge } else { crate::state::Tool::Brush };
                let on = app.ui.tool == tool && app.session.tools.current_preset.as_deref() == Some(q.preset);
                if shelf_button(ui, q, i, width, on).on_hover_text(q.hover).clicked() {
                    picked = Some(q);
                }
                if (i - start) % columns == columns - 1 {
                    ui.end_row();
                }
            }
        });
    }
    ui.add_space(6.0);
    stabilizer(app, ui);
    finish_button(app, ui);
    if let Some(q) = picked {
        use_quick(app, ui, q);
    }
}

fn use_quick(app: &mut LabsGraphicsApp, ui: &mut egui::Ui, q: &QuickBrush) {
    leave_graphite(app, ui);
    let tool = if q.smudge.is_some() || q.knife { crate::state::Tool::Smudge } else { crate::state::Tool::Brush };
    crate::tool_memory::select(app, tool);
    // Swap in this tool's own brush now, so the next frame can't overwrite what is set below.
    crate::paint_mouse::sync_tool_brush(app);
    super::brush_panel::run_or_status(app, "tools.setBrush", serde_json::json!({ "preset": q.preset }));
    let brush = &mut app.session.tools.brush;
    brush.size = q.size;
    brush.smoothing.enabled = true;
    brush.smoothing.amount = q.smoothing;
    brush.smoothing.mouse_curve = true;
    brush.smoothing.catch_up_on_end = true;
    app.session.tools.brush_changed();
    if let Some((strength, bristles)) = q.smudge {
        app.ui.tool_options.strength = strength;
        app.ui.tool_options.bristles = bristles;
        // Impasto Mix would replace the paint smudge's streaks with its own marks.
        app.ui.tool_options.impasto_mode = "off".into();
    }
    if q.knife {
        let o = &mut app.ui.tool_options;
        o.impasto_mode = "knife".into();
        o.strength = 80.0;
        o.bristles = 0.0;
        o.impasto_load = 75.0;
        o.impasto_texture = 85.0;
        o.impasto_variation = 10.0;
        o.impasto_follow = true;
    }
}

/// The Soft Skin Blend Settings button and pop-up. OK selects the brush with these values; Cancel changes nothing.
pub(super) fn skin_blend_settings(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let id = egui::Id::new("soft_skin_blend_settings");
    if ui.button("Soft Skin Blend Settings…").clicked() {
        // Size, strength, softness, brush marks.
        let q = &QUICK_BRUSHES[6];
        let (strength, bristles) = q.smudge.unwrap_or((45.0, 22.0));
        let mut v = [q.size, strength, 30.0, bristles, 65.0, 70.0, 55.0];
        if app.session.tools.current_preset.as_deref() == Some(q.preset) {
            let b = &app.session.tools.brush;
            let o = &app.ui.tool_options;
            v = [b.size, o.strength, (1.0 - b.hardness) * 100.0, o.bristles, o.skin_blend_mix, o.skin_blend_detail, o.skin_blend_paint];
        }
        ui.data_mut(|d| d.insert_temp(id, v));
    }
    let Some(mut v) = ui.data(|d| d.get_temp::<[f32; 7]>(id)) else { return };
    let (mut ok, mut cancel) = (false, false);
    let modal = egui::Modal::new(id).show(ui.ctx(), |ui| {
        ui.heading("Soft Skin Blend Settings");
        ui.add(egui::Slider::new(&mut v[0], 1.0..=300.0).text("Size"));
        ui.add(egui::Slider::new(&mut v[1], 0.0..=100.0).suffix("%").text("Strength"));
        ui.add(egui::Slider::new(&mut v[2], 0.0..=100.0).suffix("%").text("Softness"));
        ui.add(egui::Slider::new(&mut v[3], 0.0..=100.0).suffix("%").text("Brush marks"));
        ui.separator();
        ui.label(egui::RichText::new("Painting").strong());
        ui.add(egui::Slider::new(&mut v[4], 0.0..=100.0).suffix("%").text("Smoothness"))
            .on_hover_text("How large and even the patches of paint are. Your picture's own colours are used. 0 gives the plain smudge.");
        ui.add(egui::Slider::new(&mut v[5], 0.0..=100.0).suffix("%").text("Detail protection"))
            .on_hover_text("Keeps eyelashes, catchlights, beads and other small features sharp.");
        ui.add(egui::Slider::new(&mut v[6], 0.0..=100.0).suffix("%").text("Oil surface"))
            .on_hover_text("Strands and ridges of paint that follow your stroke.");
        ui.separator();
        ui.horizontal(|ui| {
            ok = ui.button("OK").clicked();
            cancel = ui.button("Cancel").clicked();
        });
    });
    cancel |= !ok && modal.should_close();
    if !ok && !cancel {
        ui.data_mut(|d| d.insert_temp(id, v));
        return;
    }
    ui.data_mut(|d| d.remove::<[f32; 7]>(id));
    if ok {
        use_quick(app, ui, &QUICK_BRUSHES[6]);
        app.session.tools.brush.size = v[0];
        app.session.tools.brush.hardness = 1.0 - v[2] / 100.0;
        app.session.tools.brush_changed();
        app.ui.tool_options.strength = v[1];
        app.ui.tool_options.bristles = v[3];
        app.ui.tool_options.skin_blend_mix = v[4];
        app.ui.tool_options.skin_blend_detail = v[5];
        app.ui.tool_options.skin_blend_paint = v[6];
    }
}

/// Pencil-like starting values for the brush when Graphite is picked, so the pencil responds to
/// pressure and tilt (and, with a mouse, to simulated pressure) out of the box. The brush it
/// replaces is remembered and comes back with Acrylic or the plain Mixer Brush.
fn use_graphite(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let id = egui::Id::new("graphite_previous_brush");
    let b = &mut app.session.tools.brush;
    if !b.mixer.graphite.enabled {
        ui.data_mut(|d| d.insert_temp(id, b.clone()));
        b.mixer.graphite.enabled = true;
        b.mixer.acrylic.enabled = false;
        b.size = 6.0;
        b.hardness = 0.5;
        b.spacing = 0.08;
        b.flow = 0.9;
        b.pressure_size = true;
        b.pressure_opacity = true;
        b.mouse_pressure = 0.6;
        b.smoothing.amount = 0.2;
        // A tilted pen lays the side of the lead flat.
        b.shape_dynamics.enabled = true;
        b.shape_dynamics.brush_projection = true;
        app.session.tools.brush_changed();
    }
}

/// Switch Graphite off and give the brush back the way it was before Graphite was picked.
fn leave_graphite(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let id = egui::Id::new("graphite_previous_brush");
    let cur = app.session.tools.brush.clone();
    if !cur.mixer.graphite.enabled {
        return;
    }
    let mut next = ui.data_mut(|d| d.get_temp(id)).unwrap_or_else(|| cur.clone());
    next.color = cur.color;
    next.background = cur.background;
    next.erase = cur.erase;
    next.seed = cur.seed;
    next.mixer.graphite = cur.mixer.graphite.clone();
    next.mixer.graphite.enabled = false;
    app.session.tools.brush = next;
    app.session.tools.brush_changed();
}

/// Session settings of the Automatic Sketch button (they are not part of the brush).
#[derive(Clone)]
struct SketchUi {
    detail: f32,
    sensitivity: f32,
    darkness: f32,
    thickness: f32,
    construction: f32,
    seed: u64,
    hide_reference: bool,
    reference: Option<u64>,
}

impl Default for SketchUi {
    fn default() -> Self {
        let d = paint::graphite_auto::AutoGraphiteSettings::default();
        Self {
            detail: d.detail,
            sensitivity: d.edge_sensitivity,
            darkness: d.line_darkness,
            thickness: d.line_thickness,
            construction: d.construction,
            seed: d.seed,
            hide_reference: false,
            reference: None,
        }
    }
}

/// The Graphite Pencil options: Manual Sketch (with the manual shading controls) or Automatic Sketch.
fn graphite_section(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    use paint::graphite::{PaperTexture, PencilGrade, ShadeStyle};
    ui.add_space(8.0);
    ui.separator();
    ui.label(egui::RichText::new("Graphite Pencil").strong());
    let mode_id = ui.id().with("graphite_mode");
    let mut auto_mode: bool = ui.data_mut(|d| d.get_temp(mode_id)).unwrap_or(false);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut auto_mode, false, "Manual Sketch").on_hover_text("Draw and shade with the mouse or a graphics tablet");
        ui.selectable_value(&mut auto_mode, true, "Automatic Sketch")
            .on_hover_text("Generate a pencil outline from a photograph on a new layer. Outlines only: all shading stays yours");
    });
    ui.data_mut(|d| d.insert_temp(mode_id, auto_mode));

    if !auto_mode {
        let before = app.session.tools.brush.mixer.graphite.clone();
        let mut g = before.clone();
        ui.label("Pencil grade");
        ui.horizontal_wrapped(|ui| {
            for grade in PencilGrade::ALL {
                ui.selectable_value(&mut g.grade, grade, grade.label())
                    .on_hover_text("Harder grades are lighter and show the paper; softer grades are darker and fill it");
            }
        });
        ui.horizontal(|ui| {
            ui.label("Line");
            for (label, v) in [("Light", 0.3), ("Medium", 0.62), ("Dark", 0.92)] {
                if ui.selectable_label((g.darkness - v).abs() < 0.04, label).clicked() {
                    g.darkness = v;
                }
            }
        });
        percent(ui, &mut g.darkness, "Darkness", "How hard the pencil is pressed");
        percent(ui, &mut g.opacity, "Opacity", "The most graphite the pencil may leave, as a share of its grade's darkest");
        percent(ui, &mut g.grain, "Grain", "How deeply the paper's tooth shows through the graphite");
        percent(ui, &mut g.grain_size, "Grain size", "Size of the paper's tooth (raise it for high-resolution pages)");
        percent(ui, &mut g.variation, "Stroke variation", "Pressure wobble along a stroke and difference between strokes");
        percent(ui, &mut g.streaks, "Lead streaks", "Fine streaks the lead leaves along a stroke. Lower for smooth, blended shading");
        ui.horizontal(|ui| {
            ui.label("Texture");
            ui.selectable_value(&mut g.texture, PaperTexture::Smooth, "Smooth").on_hover_text("Fine, shallow tooth");
            ui.selectable_value(&mut g.texture, PaperTexture::Natural, "Natural").on_hover_text("Ordinary drawing paper");
            ui.selectable_value(&mut g.texture, PaperTexture::Rough, "Rough").on_hover_text("Coarse, deep tooth");
        });
        ui.add_space(4.0);
        ui.label(egui::RichText::new("Manual Shading").strong());
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut g.shading, ShadeStyle::Line, "Sketch").on_hover_text("Sharp point for lines and details");
            ui.selectable_value(&mut g.shading, ShadeStyle::Soft, "Soft").on_hover_text("Broad, airy graphite for smooth transitions");
            ui.selectable_value(&mut g.shading, ShadeStyle::Dense, "Dense").on_hover_text("Heavy graphite that fills the paper's tooth");
            ui.selectable_value(&mut g.shading, ShadeStyle::Hatch, "Hatch").on_hover_text("Parallel pencil lines");
            ui.selectable_value(&mut g.shading, ShadeStyle::CrossHatch, "Cross-hatch").on_hover_text("Two crossing sets of pencil lines");
            ui.selectable_value(&mut g.shading, ShadeStyle::Blend, "Blend")
                .on_hover_text("Blending stump: smooths and spreads the graphite already drawn, softening grain and streaks");
        });
        percent(ui, &mut g.buildup, "Build-up", "How fast repeated strokes darken the graphite");
        if matches!(g.shading, ShadeStyle::Hatch | ShadeStyle::CrossHatch) {
            ui.checkbox(&mut g.follow_stroke, "Hatch along the stroke")
                .on_hover_text("On: lines follow the way you draw. Off: lines run at the fixed angle below");
            if !g.follow_stroke {
                ui.add(egui::Slider::new(&mut g.hatch_angle, 0.0..=180.0).suffix("°").text("Hatch angle"));
            }
            percent(ui, &mut g.hatch_spacing, "Line spacing", "Distance between hatch lines");
        }
        let mut mouse = app.session.tools.brush.mouse_pressure;
        let mouse_before = mouse;
        percent(ui, &mut mouse, "Mouse pressure", "With a mouse: how strongly drawing slowly counts as pressing harder. 0 = constant pressure");
        if mouse != mouse_before {
            app.session.tools.brush.mouse_pressure = mouse;
            app.session.tools.brush_changed();
        }
        if g != before {
            app.session.tools.brush.mixer.graphite = g;
            app.session.tools.brush_changed();
        }
        ui.label(
            egui::RichText::new("Size and Blend are above. A graphics pen's pressure and tilt are used; with a mouse, pressure is simulated.")
                .size(10.0)
                .weak(),
        );
    } else {
        let id = ui.id().with("graphite_auto_ui");
        let mut s: SketchUi = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
        ui.label(
            egui::RichText::new("Draws outlines only, on a new transparent layer above the active (reference) layer. Nothing is shaded or coloured.")
                .size(10.0)
                .weak(),
        );
        percent(ui, &mut s.detail, "Detail", "Low: only the big contours. High: eyes, lips, braids");
        percent(ui, &mut s.sensitivity, "Edge sensitivity", "How readily weak edges become lines");
        percent(ui, &mut s.darkness, "Line darkness", "How dark the pencil lines are");
        percent(ui, &mut s.thickness, "Line thickness", "Fine to bold lines");
        percent(ui, &mut s.construction, "Construction marks", "Faint block-in lines and overshoots, like a prepared sketch");
        let mut seed = s.seed as f32;
        ui.add(egui::DragValue::new(&mut seed).range(0.0..=99999.0).prefix("Seed "));
        s.seed = seed as u64;
        ui.checkbox(&mut s.hide_reference, "Hide the reference when done");
        let enabled = app.session.active().is_some();
        if ui
            .add_enabled(enabled, egui::Button::new("Generate pencil sketch"))
            .on_hover_text("Sketches the active layer's photograph on a new layer, inside the selection if there is one. One Undo step. The lines can be erased, corrected and redrawn with the Graphite pencil and the Eraser.")
            .clicked()
        {
            let reference = app.session.active().and_then(|d| d.active_layer).map(|l| l.0 as u64);
            let g = &app.session.tools.brush.mixer.graphite;
            let params = serde_json::json!({
                "detail": s.detail, "edgeSensitivity": s.sensitivity, "lineDarkness": s.darkness, "lineThickness": s.thickness,
                "construction": s.construction, "seed": s.seed, "hideReference": s.hide_reference,
                "graphite": { "grade": g.grade, "texture": g.texture, "grain": g.grain, "grainSize": g.grain_size, "variation": g.variation },
            });
            match app.run("paint.graphiteAuto", params) {
                Ok(r) => {
                    s.reference = reference;
                    app.ui.status = format!("Pencil sketch: {} strokes on a new layer", r.get("strokes").and_then(|v| v.as_u64()).unwrap_or(0));
                }
                Err(e) => app.ui.status = e,
            }
        }
        // Show or hide the photograph the sketch was made from.
        if let Some(reference) = s.reference {
            let shown = app.session.active().and_then(|d| d.doc.layer(labsgraphics_doc::LayerId(reference as _)).map(|l| l.visible));
            if let Some(shown) = shown {
                let label = if shown { "Hide reference photo" } else { "Show reference photo" };
                if ui.button(label).clicked() {
                    let cmd = if shown { "layer.hideLayers" } else { "layer.showLayers" };
                    if let Err(e) = app.run(cmd, serde_json::json!({ "layer": reference })) {
                        app.ui.status = e;
                    }
                }
            }
        }
        ui.data_mut(|d| d.insert_temp(id, s));
    }
}
