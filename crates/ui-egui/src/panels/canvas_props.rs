//! Luigi Art's Canvas Properties: Grain, Roughness and the Canvas Texture.
//!
//! Grain and Roughness keep their values in `app.ui` and drive the active brush's texture, so strokes on the canvas
//! show the surface grain: Grain is the texture's depth (0 turns it off), Roughness makes the grain coarser and
//! harder-edged.
//!
//! Canvas Texture opens a dialog on the app's dialog stack to pick the paper (texture, colour, scale). While it is open
//! the choice is shown live on the canvas (like Apply Data Set's Preview: no history state, a clean document stays
//! clean, commands and autosave never see it). OK sends `paint.setCanvasSurface`, which stores the surface on the
//! document (saved with the project, one undo step) and the compositor draws it under the layers; Cancel, Escape and
//! the close box put the canvas back. The brush grain follows the chosen texture and scale, so strokes, the
//! Impasto relief and the paper agree. Plain White with the default colour is the old behaviour, untouched.

use std::sync::Arc;

use craft::ui::contract::Bind;
use craft::ui::dialog::{DialogResult, DialogStack, StackDialog, dialog_id, DialogId};
use craft::ui::patterns::form_dialogs::FormDialog;
use craft::ui::runtime::env::Label;
use labsgraphics_doc::canvas_surface::{SCALE_MAX, SCALE_MIN};
use labsgraphics_doc::{CanvasSurface, CanvasTexture, DocId};
use labsgraphics_engine::paint::{Pattern, PatternStyle};

use super::LabsGraphicsApp;

/// Paper colours offered in the dialog (the default, white, has its own swatch).
const PAPER_COLOURS: [(&str, [u8; 3]); 17] = [
    ("Warm White", [250, 247, 240]),
    ("Cream", [245, 230, 200]),
    ("Ivory", [237, 226, 204]),
    ("Linen", [232, 226, 214]),
    ("Sand", [190, 186, 170]),
    ("Butter", [252, 245, 220]),
    ("Bone", [240, 236, 226]),
    ("Stone", [220, 217, 205]),
    ("Light Grey", [200, 200, 200]),
    ("Mid Grey", [170, 170, 170]),
    ("Dark Grey", [46, 46, 46]),
    ("Black", [0, 0, 0]),
    ("Sky", [174, 224, 255]),
    ("Blush", [255, 228, 246]),
    ("Sage", [200, 214, 190]),
    ("Umber", [58, 48, 44]),
    ("Midnight", [12, 22, 58]),
];

/// The live preview of the dialog's choice: the document it is shown in, the surface the document really has
/// (`original`), the one shown now, and the revision the preview left (so a clean document stays clean).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CanvasTextureDraft {
    doc: DocId,
    original: CanvasSurface,
    shown: CanvasSurface,
    revision: u64,
    was_clean: bool,
}

/// The brush grain pattern a texture uses (`None`: Plain White keeps the existing Canvas grain).
fn grain_pattern(t: CanvasTexture) -> Option<(PatternStyle, u32)> {
    match t {
        CanvasTexture::PlainWhite => None,
        CanvasTexture::Watercolor => Some((PatternStyle::Noise, 3)),
        CanvasTexture::RoughCanvas => Some((PatternStyle::Canvas, 1)),
        CanvasTexture::ColdPressed => Some((PatternStyle::Paper, 1)),
        CanvasTexture::HotPressed => Some((PatternStyle::Paper, 2)),
        CanvasTexture::Handmade => Some((PatternStyle::Paper, 5)),
        CanvasTexture::Washi => Some((PatternStyle::Paper, 7)),
        CanvasTexture::SmoothPaper => Some((PatternStyle::Noise, 9)),
    }
}

fn document_surface(app: &LabsGraphicsApp) -> CanvasSurface {
    app.session.active().map_or_else(CanvasSurface::default, |d| d.doc.canvas_surface)
}

/// Applies Grain (0..100), Roughness (0..10) and the document's canvas texture to the active brush's texture.
fn apply(app: &mut LabsGraphicsApp) {
    let (grain, rough) = (app.ui.canvas_grain.clamp(0.0, 100.0), app.ui.canvas_roughness.clamp(0.0, 10.0));
    let surface = document_surface(app).clamped();
    let (style, seed) = grain_pattern(surface.texture).unwrap_or((PatternStyle::Canvas, 1));
    let tools = &mut app.session.tools;
    let tx = &mut tools.brush.texture;
    tx.enabled = grain > 0.0;
    tx.pattern = Pattern::Procedural { style, size: 128, seed };
    tx.pattern_id = None;
    tx.each_tip = false;
    tx.depth = grain / 100.0;
    tx.scale = ((1.0 - rough * 0.05).clamp(0.5, 1.0) * surface.scale / 100.0).clamp(0.1, 10.0);
    tx.contrast = (rough / 10.0 * 0.6).clamp(0.0, 1.0);
    tools.brush_changed();
}

/// Keeps the brush grain in step with the document's surface when it changes from anywhere (undo, redo, a project
/// opened, a script). It runs every frame from the app (not only while this panel is drawn), so a reopened project
/// matches the brush at once. A document that never had a texture leaves the brush as it was.
pub(crate) fn follow_document(app: &mut LabsGraphicsApp) {
    let cur = document_surface(app);
    match app.ui.canvas_applied {
        Some(prev) if prev == cur => {}
        None if cur.is_default() => app.ui.canvas_applied = Some(cur),
        _ => {
            app.ui.canvas_applied = Some(cur);
            apply(app);
        }
    }
}

fn hex(c: Option<[u8; 3]>) -> serde_json::Value {
    c.map_or_else(|| serde_json::json!("default"), |c| serde_json::json!(format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])))
}

/// A cached swatch texture: rebuilt only when what it shows (`key`) changes.
fn swatch(ctx: &egui::Context, slot: &str, surface: CanvasSurface, size: [usize; 2], stroke: bool) -> egui::TextureHandle {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (surface.texture, surface.color, surface.scale.to_bits(), size, stroke).hash(&mut h);
    let key = h.finish();
    let id = egui::Id::new(("luigi_canvas_swatch", slot));
    if let Some((tex, seen)) = ctx.data_mut(|d| d.get_temp::<(egui::TextureHandle, u64)>(id))
        && seen == key
    {
        return tex;
    }
    let [w, hgt] = size;
    let mut bytes = Vec::with_capacity(w * hgt * 4);
    for y in 0..hgt {
        for x in 0..w {
            let mut c = surface.paper_at(x as i32, y as i32);
            if stroke && (hgt * 3 / 10..hgt * 6 / 10).contains(&y) && x > w / 10 && x < w * 9 / 10 {
                // A sample translucent stroke over the paper: the pigment sits deeper in the pits.
                let hh = surface.height(x as i32, y as i32);
                let a = (0.62 - (hh - 0.5) * 0.5 * surface.texture_strength()).clamp(0.2, 0.9);
                let paint = [0.12, 0.25, 0.75];
                c = [c[0] + (paint[0] - c[0]) * a, c[1] + (paint[1] - c[1]) * a, c[2] + (paint[2] - c[2]) * a];
            }
            bytes.extend_from_slice(&[(c[0] * 255.0).round() as u8, (c[1] * 255.0).round() as u8, (c[2] * 255.0).round() as u8, 255]);
        }
    }
    let tex = ctx.load_texture(format!("luigi_canvas_swatch_{slot}"), egui::ColorImage::from_rgba_unmultiplied(size, &bytes), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, (tex.clone(), key)));
    tex
}

fn full_uv() -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0))
}

fn colour_swatch(ui: &mut egui::Ui, rgb: [u8; 3], selected: bool, tip: &str, label: Option<&str>) -> bool {
    let t = crate::theme::Tokens::get(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(52.0, 36.0), egui::Sense::click());
    ui.painter().rect_filled(rect, 2.0, egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
    if let Some(l) = label {
        let ink = if rgb.iter().map(|v| u32::from(*v)).sum::<u32>() > 380 { egui::Color32::BLACK } else { egui::Color32::WHITE };
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, l, egui::FontId::proportional(10.0), ink);
    }
    let stroke = if selected { egui::Stroke::new(2.0, t.accent) } else { egui::Stroke::new(1.0, t.text.gamma_multiply(0.35)) };
    ui.painter().rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
    resp.on_hover_text(tip).clicked()
}

fn label(text: &str) -> Label {
    Label::from(text.to_string())
}

/// The dialog's content: the textures, colour, scale and a small preview, editing `draft`.
fn content(ui: &mut egui::Ui, draft: &mut CanvasSurface) {
    let t = crate::theme::Tokens::get(ui.ctx());
    ui.horizontal_top(|ui| {
        // Left: the textures, each drawn with the same surface the canvas will get.
        ui.vertical(|ui| {
            ui.label("Canvas Texture");
            egui::Grid::new("luigi_canvas_texture_grid").spacing(egui::vec2(6.0, 6.0)).show(ui, |ui| {
                for (i, tex) in CanvasTexture::ALL.into_iter().enumerate() {
                    let shown = CanvasSurface { texture: tex, ..*draft };
                    let handle = swatch(ui.ctx(), tex.id(), shown, [88, 88], false);
                    ui.vertical(|ui| {
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(88.0, 88.0), egui::Sense::click());
                        ui.painter().image(handle.id(), rect, full_uv(), egui::Color32::WHITE);
                        let sel = draft.texture == tex;
                        let stroke = if sel { egui::Stroke::new(2.0, t.accent) } else { egui::Stroke::new(1.0, t.text.gamma_multiply(0.35)) };
                        ui.painter().rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Inside);
                        if resp.on_hover_text(tex.label()).clicked() {
                            draft.texture = tex;
                        }
                        ui.label(egui::RichText::new(tex.label()).size(11.0));
                    });
                    if i % 4 == 3 {
                        ui.end_row();
                    }
                }
            });
        });
        ui.separator();
        // Right: colour, scale and the preview.
        ui.vertical(|ui| {
            ui.label("Canvas Colour");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                if colour_swatch(ui, [255, 255, 255], draft.color.is_none(), "Default colour (white)", Some("Default")) {
                    draft.color = None;
                }
                for (name, rgb) in PAPER_COLOURS {
                    if colour_swatch(ui, rgb, draft.color == Some(rgb), name, None) {
                        draft.color = Some(rgb);
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Custom");
                let mut c = draft.color.unwrap_or([255, 255, 255]);
                if ui.color_edit_button_srgb(&mut c).changed() {
                    draft.color = Some(c);
                }
            });
            ui.add_space(6.0);
            let mut scale = draft.scale;
            if ui.add(egui::Slider::new(&mut scale, SCALE_MIN..=SCALE_MAX).suffix("%").text("Texture Scale")).changed() {
                draft.scale = scale;
            }
            ui.add_space(6.0);
            ui.label("Preview");
            let handle = swatch(ui.ctx(), "preview", *draft, [300, 150], true);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(300.0, 150.0), egui::Sense::hover());
            ui.painter().image(handle.id(), rect, full_uv(), egui::Color32::WHITE);
            ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, t.text.gamma_multiply(0.35)), egui::StrokeKind::Inside);
        });
    });
}

/// The Canvas Texture dialog on the app's dialog stack. Its choice is shown live on the canvas by [`take`].
pub struct CanvasTextureDialog {
    surface: CanvasSurface,
}

impl StackDialog for CanvasTextureDialog {
    type Result = CanvasSurface;

    fn id(&self) -> DialogId {
        dialog_id("labsgraphics.canvasTexture")
    }

    fn show(&mut self, ui: &mut egui::Ui, _stack: &DialogStack) -> Option<DialogResult<CanvasSurface>> {
        let shown = FormDialog::new(label("Canvas Texture"), Bind::bound(&mut self.surface)).ok_label(label("OK")).show(ui, |ui, _form, draft| {
            content(ui, draft);
            true
        });
        match (shown.accepted, shown.closed) {
            (Some(picked), _) => Some(DialogResult::Ok(picked)),
            (None, Some(_)) => Some(DialogResult::Cancel),
            (None, None) => None,
        }
    }

    fn confirm(&mut self, _ctx: &egui::Context) -> Option<CanvasSurface> {
        Some(self.surface)
    }
}

/// Put the document's own surface back after the preview (whether or not its document is still active).
fn revert(app: &mut LabsGraphicsApp) {
    let Some(p) = app.ui.canvas_texture_draft.take() else { return };
    if let Some(st) = app.session.document_mut(p.doc) {
        let untouched = st.revision == p.revision;
        Arc::make_mut(st.doc_mut()).canvas_surface = p.original;
        st.revision += 1;
        if untouched && p.was_clean {
            st.saved_revision = st.revision;
        }
        st.last_damage = None;
    }
}

/// Show `wanted` in the active document without a history state; a clean document stays clean.
fn sync(app: &mut LabsGraphicsApp, wanted: CanvasSurface) {
    let active = app.session.active().map(|st| st.doc.id);
    if app.ui.canvas_texture_draft.as_ref().is_some_and(|p| Some(p.doc) != active) {
        revert(app);
    }
    if app.ui.canvas_texture_draft.as_ref().is_some_and(|p| p.shown == wanted) {
        return;
    }
    let previous = app.ui.canvas_texture_draft.take();
    let Some(st) = app.session.active_mut() else { return };
    let (original, was_clean) = match previous {
        Some(p) => (p.original, p.was_clean),
        None => (st.doc.canvas_surface, !st.is_dirty()),
    };
    Arc::make_mut(st.doc_mut()).canvas_surface = wanted;
    st.revision += 1;
    if was_clean {
        st.saved_revision = st.revision;
    }
    st.last_damage = None;
    app.ui.canvas_texture_draft = Some(CanvasTextureDraft { doc: st.doc.id, original, shown: wanted, revision: st.revision, was_clean });
}

/// Before any command runs or the document is saved: the document goes back to itself, so nothing works on or writes
/// the preview. The dialog, still open, shows it again on the next frame.
pub(crate) fn end_preview(app: &mut LabsGraphicsApp) {
    revert(app);
}

/// Whether the canvas is showing the dialog's preview (autosave waits for it to end).
pub(crate) fn previewing(app: &LabsGraphicsApp) -> bool {
    app.ui.canvas_texture_draft.is_some()
}

/// The dialog's result pump (a `TAKERS` row). While the dialog is open it keeps the canvas in step with the choice;
/// OK puts the document back and applies the surface once (one undo step); Cancel, Escape and the close box put it back.
pub(crate) fn take(app: &mut LabsGraphicsApp, _ctx: &egui::Context) {
    match app.framework.dialogs.take::<CanvasTextureDialog>() {
        Some(DialogResult::Ok(picked)) => {
            revert(app);
            let s = picked.clamped();
            let r = app.run("paint.setCanvasSurface", serde_json::json!({"texture": s.texture.id(), "color": hex(s.color), "scale": s.scale}));
            match r {
                Ok(_) => {
                    app.ui.canvas_applied = Some(document_surface(app));
                    apply(app);
                }
                Err(error) => {
                    app.ui.status = error;
                    app.ui.status_error = true;
                }
            }
        }
        Some(_) => revert(app),
        None => match app.framework.dialogs.get::<CanvasTextureDialog>().map(|d| d.surface.clamped()).or_else(|| popup_surface(_ctx)) {
            Some(wanted) => sync(app, wanted),
            None => revert(app),
        },
    }
}

/// The open Canvas Properties pop-up: the choice being edited, and what Cancel puts back.
#[derive(Clone)]
struct Popup {
    /// The Paint Settings pop-up, rather than the Canvas Properties one.
    paint: bool,
    surface: CanvasSurface,
    grain: f32,
    rough: f32,
    load: f32,
    texture: f32,
    variation: f32,
    follow: bool,
    angle: f32,
    thickness: f32,
    light: Option<(f32, f32, f32)>,
    seen: u64,
}

fn popup_id() -> egui::Id {
    egui::Id::new("luigi_canvas_properties_popup")
}

/// The pop-up's paper choice while it is on screen, for the live preview.
fn popup_surface(ctx: &egui::Context) -> Option<CanvasSurface> {
    let now = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<Popup>(popup_id())).filter(|p| now.saturating_sub(p.seen) <= 1).map(|p| p.surface.clamped())
}

fn open_popup(app: &LabsGraphicsApp, ctx: &egui::Context, paint: bool) {
    let o = &app.ui.tool_options;
    let open = Popup {
        paint,
        surface: document_surface(app),
        grain: app.ui.canvas_grain,
        rough: app.ui.canvas_roughness,
        load: o.impasto_load,
        texture: o.impasto_texture,
        variation: o.impasto_variation,
        follow: o.impasto_follow,
        angle: o.impasto_angle,
        thickness: o.paint_thickness,
        light: app.session.active().map(|d| (d.doc.paint_light.azimuth, d.doc.paint_light.elevation, d.doc.paint_light.relief)),
        seen: ctx.cumulative_pass_nr(),
    };
    ctx.data_mut(|d| d.insert_temp(popup_id(), open));
}

fn popup(app: &mut LabsGraphicsApp, ctx: &egui::Context) {
    let Some(mut open) = ctx.data(|d| d.get_temp::<Popup>(popup_id())) else { return };
    open.seen = ctx.cumulative_pass_nr();
    let screen = ctx.content_rect().size();
    let (mut ok, mut cancel) = (false, false);
    let modal = egui::Modal::new(popup_id()).show(ctx, |ui| {
        ui.heading(if open.paint { "Paint Settings" } else { "Canvas Properties" });
        egui::ScrollArea::both().max_width(screen.x - 48.0).max_height((screen.y - 160.0).max(200.0)).show(ui, |ui| {
            if open.paint {
                if app.ui.tool_options.impasto_mode == "off" {
                    ui.label("Choose an Impasto Mix in the top bar to use these.");
                } else {
                    crate::tools::retouch_ui::bar::paint_settings(ui, app);
                }
            } else {
                let g = ui.add(egui::Slider::new(&mut app.ui.canvas_grain, 0.0..=100.0).suffix("%").text("Grain")).changed();
                let r = ui.add(egui::Slider::new(&mut app.ui.canvas_roughness, 0.0..=10.0).text("Roughness")).changed();
                if g || r {
                    apply(app);
                }
                ui.separator();
                content(ui, &mut open.surface);
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ok = ui.button("OK").clicked();
            cancel = ui.button("Cancel").clicked();
        });
    });
    cancel |= !ok && modal.should_close();
    if !ok && !cancel {
        ctx.data_mut(|d| d.insert_temp(popup_id(), open));
        return;
    }
    ctx.data_mut(|d| d.remove::<Popup>(popup_id()));
    revert(app);
    if ok {
        let s = open.surface.clamped();
        if app.session.active().is_some() && s != document_surface(app) {
            if let Err(error) = app.run("paint.setCanvasSurface", serde_json::json!({"texture": s.texture.id(), "color": hex(s.color), "scale": s.scale})) {
                app.ui.status = error;
                app.ui.status_error = true;
            }
        }
    } else {
        app.ui.canvas_grain = open.grain;
        app.ui.canvas_roughness = open.rough;
        let o = &mut app.ui.tool_options;
        (o.impasto_load, o.impasto_texture, o.impasto_variation) = (open.load, open.texture, open.variation);
        (o.impasto_follow, o.impasto_angle, o.paint_thickness) = (open.follow, open.angle, open.thickness);
        let now = app.session.active().map(|d| (d.doc.paint_light.azimuth, d.doc.paint_light.elevation, d.doc.paint_light.relief));
        if let Some((a, e, r)) = open.light
            && now != open.light
        {
            (o.light_azimuth, o.light_elevation, o.light_relief) = (a, e, r);
            let _ = app.run("paint.setPaintLighting", serde_json::json!({"azimuth": a, "elevation": e, "relief": r}));
        }
    }
    app.ui.canvas_applied = Some(document_surface(app));
    apply(app);
}

pub(crate) fn panel(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    follow_document(app);
    let ctx = ui.ctx().clone();
    ui.horizontal_wrapped(|ui| {
        if ui.button("Canvas Properties…").on_hover_text("Grain, roughness and canvas texture").clicked() {
            open_popup(app, &ctx, false);
        }
        if ui.button("Paint Settings…").on_hover_text("How the paint is laid and lit").clicked() {
            open_popup(app, &ctx, true);
        }
        super::studio_tools::skin_blend_settings(app, ui);
    });
    popup(app, &ctx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_textured_surface_gives_the_brush_its_own_grain_and_plain_white_keeps_the_old_one() {
        assert_eq!(grain_pattern(CanvasTexture::PlainWhite), None, "Plain White leaves the existing Canvas grain alone");
        let seen: Vec<_> = CanvasTexture::ALL.into_iter().filter_map(grain_pattern).collect();
        assert_eq!(seen.len(), 7);
        for (i, a) in seen.iter().enumerate() {
            assert!(seen.iter().skip(i + 1).all(|b| a != b), "two textures share a grain: {a:?}");
        }
    }

    #[test]
    fn the_dialog_offers_the_eight_textures_and_unique_paper_colours() {
        assert_eq!(CanvasTexture::ALL.len(), 8);
        for (i, (_, a)) in PAPER_COLOURS.iter().enumerate() {
            assert!(PAPER_COLOURS.iter().skip(i + 1).all(|(_, b)| a != b));
        }
    }

    #[test]
    fn the_colour_is_sent_as_hex_or_default() {
        assert_eq!(hex(None), serde_json::json!("default"));
        assert_eq!(hex(Some([245, 230, 200])), serde_json::json!("#f5e6c8"));
    }
}
