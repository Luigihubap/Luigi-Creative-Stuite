//! The start-up splash: the app's window opens as a small borderless picture, then becomes the
//! main window. A click ends it early.
use std::time::{Duration, Instant};

use egui::ViewportCommand as Cmd;

const PNG: &[u8] = include_bytes!("splash.png");
const SIZE: egui::Vec2 = egui::vec2(900.0, 518.0);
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
    if let Some(left) = left
        && !clicked
    {
        ctx.request_repaint_after(left);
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
