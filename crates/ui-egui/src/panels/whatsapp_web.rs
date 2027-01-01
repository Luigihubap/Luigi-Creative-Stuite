//! The official WhatsApp Web in a browser view inside the app window (Windows, WebView2). The app only shows the
//! page: it does not read chats, run scripts in it or send anything. The sign-in is kept in the app's settings folder.

use std::cell::RefCell;

use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{WebContext, WebView, WebViewBuilder};

const ADDRESS: &str = "https://web.whatsapp.com";

struct Browser {
    view: WebView,
    // The view uses the context, so it is kept as long as the view.
    _context: WebContext,
    bounds: [i32; 4],
    visible: bool,
}

thread_local! {
    // A browser view belongs to the thread of its window.
    static BROWSER: RefCell<Option<Result<Browser, String>>> = const { RefCell::new(None) };
}

fn rect([x, y, w, h]: [i32; 4]) -> wry::Rect {
    wry::Rect { position: PhysicalPosition::new(x, y).into(), size: PhysicalSize::new(w.max(1), h.max(1)).into() }
}

fn create(frame: &eframe::Frame, bounds: [i32; 4]) -> Result<Browser, String> {
    let folder = dirs::config_dir().map(|d| d.join("LuigiCreativeStudio").join("whatsapp-web"));
    let mut context = WebContext::new(folder);
    let view =
        WebViewBuilder::new_with_web_context(&mut context).with_url(ADDRESS).with_bounds(rect(bounds)).build_as_child(frame).map_err(|e| e.to_string())?;
    Ok(Browser { view, _context: context, bounds, visible: true })
}

/// Shows the page in `area` (points), creating the view the first time.
pub(super) fn show(ctx: &egui::Context, frame: &eframe::Frame, area: egui::Rect) -> Result<(), String> {
    let scale = ctx.pixels_per_point();
    let px = |v: f32| (v * scale).round() as i32;
    let bounds = [px(area.left()), px(area.top()), px(area.width()), px(area.height())];
    // A click in the app takes the keyboard back from the page, so that shortcuts work again.
    let clicked = ctx.input(|i| i.pointer.any_pressed());
    BROWSER.with_borrow_mut(|slot| {
        let browser = slot.get_or_insert_with(|| create(frame, bounds)).as_mut().map_err(|e| e.clone())?;
        if browser.bounds != bounds {
            browser.view.set_bounds(rect(bounds)).map_err(|e| e.to_string())?;
            browser.bounds = bounds;
        }
        if !browser.visible {
            browser.view.set_visible(true).map_err(|e| e.to_string())?;
            browser.visible = true;
        }
        if clicked {
            let _ = browser.view.focus_parent();
        }
        Ok(())
    })
}

/// Hides the page; it stays signed in and connected.
pub(super) fn hide() {
    BROWSER.with_borrow_mut(|slot| {
        if let Some(Ok(browser)) = slot
            && browser.visible
        {
            let _ = browser.view.set_visible(false);
            browser.visible = false;
        }
    });
}

pub(super) fn reload() {
    BROWSER.with_borrow_mut(|slot| match slot {
        Some(Ok(browser)) => {
            let _ = browser.view.load_url(ADDRESS);
        }
        // Creating it failed: try again.
        _ => *slot = None,
    });
}
