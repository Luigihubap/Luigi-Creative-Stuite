use craft::ui::contract::Show as _;
use craft::ui::shell::{Title, TitleBar};

use super::{LabsGraphicsApp, brand};

// ----------------------------------------------------------------------------- title bar

/// The app's top bar, in the shell's title slot: brand mark, menus, the document title and, at the far end, the
/// workspace pill (Luigi Art, Graphics, Motion). Command search and appearance mode live in Edit › Search and
/// Window › Appearance (#13577).
/// The framework `TitleBar` follows the window's frame: with the app's own frame (Windows and Linux) it is also the
/// window's title bar and the caption buttons take its ends; with the system's frame it shows the content and no title.
pub fn title_bar(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let title = title_text(app);
    let out = TitleBar::new().show_titled(
        ui,
        Title::new(title),
        |ui, _| {
            // Luigi Art shows its own logo and name while its workspace is active.
            if app.workspaces.set.current == brand::LUIGI_WORKSPACE_ID {
                // Mark and name share one vertically centred row, level with the menus.
                ui.horizontal_centered(|ui| {
                    brand::luigi_mark().show(ui);
                    ui.label(egui::RichText::new("Luigi Art").strong());
                });
            } else {
                brand::mark().show(ui);
            }
            // With the macOS menu bar the menus are at the top of the screen instead.
            if app.services.native_menu.is_none() {
                crate::menus::menu_bar(app, ui);
            }
        },
        // The workspace pill is at the right end of the options bar (`options_bar::right_end`), as in the reference layout.
        |_ui, _| {},
    );
    // The bar never closes the window: File › Exit asks about unsaved work first.
    if out.close_requested {
        let _ = crate::menus::invoke(app, ui.ctx(), "file.exit", serde_json::json!({}));
    }
}

/// The workspace pill's tabs as (workspace id, name): Luigi Art, Graphics and Motion.
const PILL_TABS: [(&str, &str); 3] = [("pixelArt", "Luigi Art"), ("essentials", "Graphics"), ("motion", "Motion")];

/// The pill at the bar's far end: one flat rounded strip with a tab per built-in workspace; the current one is filled
/// blue. Returns the id of the workspace whose tab was clicked. Drawn as one fixed-size strip, so it looks the same in
/// whichever direction the slot lays out.
pub(crate) fn workspace_pill(ui: &mut egui::Ui, current: &str, owner: bool) -> Option<&'static str> {
    use egui::{Align2, Color32, FontId, Sense, vec2};
    const HEIGHT: f32 = 26.0;
    const PAD: f32 = 16.0;
    let font = FontId::proportional(13.0);
    let tabs: Vec<(&'static str, &'static str)> = PILL_TABS.iter().copied().filter(|(id, _)| *id != "pixelArt" || owner).collect();
    let widths: Vec<f32> = tabs.iter().map(|(_, name)| ui.painter().layout_no_wrap((*name).to_owned(), font.clone(), Color32::WHITE).size().x + 2.0 * PAD).collect();
    let total = widths.iter().sum::<f32>() + 4.0;
    let (outer, _) = ui.allocate_exact_size(vec2(total, HEIGHT), Sense::hover());
    // Flat charcoal strip and a flat blue current tab: no gradients, no shadows.
    ui.painter().rect_filled(outer, HEIGHT / 2.0, Color32::from_rgb(52, 52, 52));
    let mut picked = None;
    let mut x = outer.left() + 2.0;
    for ((id, name), width) in tabs.iter().zip(&widths) {
        let tab = egui::Rect::from_min_size(egui::pos2(x, outer.top() + 2.0), vec2(*width, HEIGHT - 4.0));
        x += width;
        let response = ui.interact(tab, ui.auto_id_with(("workspace_pill", *id)), Sense::click());
        let selected = *id == current;
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, format!("Workspace {name}")));
        if selected {
            ui.painter().rect_filled(tab, (HEIGHT - 4.0) / 2.0, Color32::from_rgb(79, 155, 208));
        } else if response.hovered() {
            ui.painter().rect_filled(tab, (HEIGHT - 4.0) / 2.0, Color32::from_rgb(66, 66, 66));
        }
        let text = if selected { Color32::WHITE } else { Color32::from_rgb(205, 205, 205) };
        ui.painter().text(tab.center(), Align2::CENTER_CENTER, *name, font.clone(), text);
        if response.clicked() && !selected {
            picked = Some(*id);
        }
    }
    picked
}

/// The title the bar shows: the active document's name with a dot when it has unsaved changes, or the app name with
/// no document open. With Preferences › Interface › Show File Name In Title off, the file name drops out and the app
/// name (and the dot) remains, since the tabs already name the file (#5037).
pub(crate) fn title_text(app: &LabsGraphicsApp) -> String {
    title_text_for(app, crate::os_window::identity())
}

fn title_text_for(app: &LabsGraphicsApp, identity: crate::os_window::LaunchIdentity) -> String {
    if app.workspaces.set.current == "motion" {
        let project = crate::scene3d::project::info(app.ctx());
        let name = if project.dirty { format!("{} •", project.name) } else { project.name };
        return format!("{} — {}{}", crate::os_window::name_for(identity), name, if identity == crate::os_window::LaunchIdentity::NightlyV1 { " (Nightly)" } else { "" });
    }
    let document = app.session.active().map(|d| (d.doc.name.as_str(), d.is_dirty()));
    crate::channel_titles::drawn_title(
        crate::os_window::name_for(identity),
        document,
        app.session.prefs().interface.show_file_name_in_title,
        identity == crate::os_window::LaunchIdentity::NightlyV1,
    )
}

/// The OS window title retains its channel through document/dirty/preference changes.
/// Stable formatting is unchanged; Nightly never falls back to the stable brand name.
pub fn window_title(app: &LabsGraphicsApp) -> String {
    window_title_for(app, crate::os_window::identity())
}

fn window_title_for(app: &LabsGraphicsApp, identity: crate::os_window::LaunchIdentity) -> String {
    if app.workspaces.set.current == "motion" {
        let project = crate::scene3d::project::info(app.ctx());
        let name = if project.dirty { format!("{} •", project.name) } else { project.name };
        return format!("{} — {}", crate::os_window::name_for(identity), name);
    }
    let document = app.session.active().map(|d| (d.doc.name.as_str(), d.is_dirty()));
    crate::channel_titles::os_title(crate::os_window::name_for(identity), document, app.session.prefs().interface.show_file_name_in_title)
}

#[cfg(test)]
mod tests;
