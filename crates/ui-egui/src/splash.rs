//! The start-up splash: the app's window opens as a small borderless picture, then becomes the
//! main window. A click ends it early.
use std::time::{Duration, Instant};

use egui::ViewportCommand as Cmd;

const PNG: &[u8] = include_bytes!("splash.png");
const SIZE: egui::Vec2 = egui::vec2(720.0, 405.0);
const SHOWN_FOR: Duration = Duration::from_secs(4);

/// The window options for the splash, made from the main window's.
pub fn window(main: egui::ViewportBuilder) -> egui::ViewportBuilder {
    let mut b = main.with_inner_size(SIZE).with_min_inner_size(SIZE).with_decorations(false).with_resizable(false).with_maximized(false);
    b.position = None;
    b
}

pub(crate) struct Splash {
    /// The main window, to return to.
    pub(crate) main: egui::ViewportBuilder,
    pub(crate) since: Option<Instant>,
    pub(crate) texture: Option<egui::TextureHandle>,
    pub(crate) centred: bool,
}

/// Draws the track and its blue fill. The numbers are pixels of the 960 x 540 picture.
fn draw_bar(ui: &egui::Ui, area: egui::Rect, progress: f32) {
    let scale = egui::vec2(area.width() / 960.0, area.height() / 540.0);
    let min = area.min + egui::vec2(72.0, 397.5) * scale;
    let size = egui::vec2(341.0, 15.0) * scale;
    let radius = size.y / 2.0;
    ui.painter().rect_filled(egui::Rect::from_min_size(min, size), radius, egui::Color32::from_rgb(41, 42, 48));
    // Never narrower than its round ends.
    let width = (size.x * progress).max(size.y);
    ui.painter().rect_filled(egui::Rect::from_min_size(min, egui::vec2(width, size.y)), radius, egui::Color32::from_rgb(20, 137, 255));
}

/// Draws the splash in place of the app. `false` once it is over and the app should draw.
pub(crate) fn show(app: &mut crate::LabsGraphicsApp, ui: &mut egui::Ui) -> bool {
    let Some(mut splash) = app.splash.take() else { return false };
    let ctx = ui.ctx().clone();
    if splash.texture.is_none()
        && let Ok(icon) = eframe::icon_data::from_png_bytes(PNG)
    {
        let image = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
        splash.texture = Some(ctx.load_texture("splash", image, egui::TextureOptions::LINEAR));
    }
    // A restored window size can override the builder's, leaving bars beside the picture.
    let size = ctx.content_rect().size();
    if (size - SIZE).length() > 1.0 {
        ctx.send_viewport_cmd(Cmd::MinInnerSize(SIZE));
        ctx.send_viewport_cmd(Cmd::Maximized(false));
        ctx.send_viewport_cmd(Cmd::InnerSize(SIZE));
        splash.centred = false;
    }
    let monitor = ctx.input(|i| i.viewport().monitor_size);
    if !splash.centred
        && let Some(monitor) = monitor
    {
        ctx.send_viewport_cmd(Cmd::OuterPosition(((monitor - SIZE) / 2.0).to_pos2()));
        splash.centred = true;
    }
    let since = *splash.since.get_or_insert_with(Instant::now);
    let left = SHOWN_FOR.checked_sub(since.elapsed());
    let mut clicked = false;
    if let Some(texture) = &splash.texture {
        let area = ctx.content_rect();
        clicked = ui.put(area, egui::Image::new(texture).fit_to_exact_size(area.size()).sense(egui::Sense::click())).clicked();
    }
    // The loading bar, drawn over the picture: it fills while the splash is shown.
    let progress = (since.elapsed().as_secs_f32() / SHOWN_FOR.as_secs_f32()).clamp(0.0, 1.0);
    draw_bar(ui, ctx.content_rect(), progress);
    if left.is_some() && !clicked {
        ctx.request_repaint();
        app.splash = Some(splash);
        return true;
    }
    // Back to the main window, where it was last left.
    let main = splash.main;
    let size = main.inner_size.unwrap_or(egui::vec2(1440.0, 900.0));
    ctx.send_viewport_cmd(Cmd::MinInnerSize(main.min_inner_size.unwrap_or(egui::Vec2::ZERO)));
    ctx.send_viewport_cmd(Cmd::Decorations(main.decorations.unwrap_or(true)));
    ctx.send_viewport_cmd(Cmd::Resizable(main.resizable.unwrap_or(true)));
    ctx.send_viewport_cmd(Cmd::InnerSize(size));
    if let Some(at) = main.position.or_else(|| monitor.map(|m| ((m - size) / 2.0).max(egui::Vec2::ZERO).to_pos2())) {
        ctx.send_viewport_cmd(Cmd::OuterPosition(at));
    }
    if main.maximized == Some(true) {
        ctx.send_viewport_cmd(Cmd::Maximized(true));
    }
    ctx.request_repaint();
    false
}
