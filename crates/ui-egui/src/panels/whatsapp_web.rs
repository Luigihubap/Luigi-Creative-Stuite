//! Creative Search: up to five WebView2 tabs in a movable, resizable window (Windows). Pages are only shown;
//! the app does not read them. Sign-ins are kept in the app's settings folder.

use std::cell::RefCell;
use std::net::{TcpStream, ToSocketAddrs};
use std::rc::Rc;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder};

const HOME: &str = "about:home";
const SEARCH: &str = "https://duckduckgo.com/?q=";
const START: &str = r#"<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Creative Search</title>
<style>
body{margin:0;min-height:100vh;box-sizing:border-box;padding:12px;display:flex;flex-direction:column;background:#1e1f22;color:#eee;font:13px Segoe UI,sans-serif;text-align:center}
main{margin:auto 0;padding:16px 0}h1{font-size:22px;margin:0 0 18px}
input{width:100%;box-sizing:border-box;padding:10px 12px;border-radius:6px;border:1px solid #4a4c52;background:#2b2d31;color:#eee}
a{color:#eee;text-decoration:none}.row{display:grid;grid-template-columns:repeat(3,1fr);gap:8px;margin-top:18px}
.row a{min-width:0;padding:10px 2px;border:1px solid #3c3e44;border-radius:8px;background:#2b2d31;overflow:hidden}.row a:hover,section a:hover{background:#383a40}
i{display:block;width:40px;height:40px;margin:0 auto 8px;border-radius:12px;font:bold 20px/40px Segoe UI,sans-serif}
small{display:block;color:#999;font-size:10px;margin-top:3px}
section{border:1px solid #3c3e44;border-radius:8px;padding:10px;text-align:left}section div{display:grid;grid-template-columns:1fr 1fr;gap:6px;margin-top:8px;text-align:center}section a{padding:8px 2px;border-radius:6px}
</style>
<main><h1>&#128269; Creative Search</h1>
<form action="https://duckduckgo.com/"><input name="q" autofocus placeholder="Search pictures, tutorials, resources..."></form>
<div class="row">
<a href="https://web.whatsapp.com/"><i style="background:#25d366">W</i>WhatsApp Web<small>web.whatsapp.com</small></a>
<a href="https://www.pinterest.com/"><i style="background:#e60023">P</i>Pinterest<small>pinterest.com</small></a>
<a href="https://www.magnific.com/"><i style="background:#3b5bdb">M</i>Magnific<small>magnific.com</small></a>
</div></main>
<section><b>Quick Tools</b><div>
<a href="https://duckduckgo.com/?q=digital+painting+tutorials">Browse Tutorials</a>
<a href="https://duckduckgo.com/?q=reference+photos+for+painting&iax=images&ia=images">Image Resources</a>
</div></section>"#;
const TABS: usize = 5;
/// "Chat only" for WhatsApp Web: hides what stands before the open chat (icon strip and chat list).
/// It only hides parts of the real page; if WhatsApp changes its layout, turn it off.
const CHAT_ONLY: &str = r#"
if (!window.__luigiTimer) {
  const apply = () => {
    document.querySelectorAll('[data-luigi-hide],[data-luigi-fill]').forEach(e => {
      e.removeAttribute('data-luigi-hide'); e.removeAttribute('data-luigi-fill');
    });
    const main = document.querySelector('#main'), side = document.querySelector('#side');
    if (!window.__luigiChatOnly || !main || !side) return;
    if (!document.getElementById('luigi-chat-only')) {
      const style = document.createElement('style');
      style.id = 'luigi-chat-only';
      style.textContent = '[data-luigi-hide]{display:none!important}[data-luigi-fill]{flex:1 1 100%!important;width:100%!important;max-width:100%!important;min-width:0!important}';
      document.head.appendChild(style);
    }
    for (let e = main; e && e !== document.body; e = e.parentElement) {
      e.setAttribute('data-luigi-fill', '');
      for (let p = e.previousElementSibling; p; p = p.previousElementSibling) {
        if (p.contains(side) || p.tagName === 'HEADER') p.setAttribute('data-luigi-hide', '');
      }
    }
  };
  window.__luigiApply = apply;
  window.__luigiTimer = setInterval(apply, 1000);
}
window.__luigiApply();
"#;
/// Sent by tabs in mobile mode, so sites serve their phone layouts.
const MOBILE_AGENT: &str = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36";

/// WhatsApp Web turns phones away, so it always gets the desktop page.
fn needs_desktop(address: &str) -> bool {
    address.starts_with("https://web.whatsapp.com")
}
const TIPS: [&str; 4] = [
    "Downloaded pictures appear below, ready to import into your workspace.",
    "Use Auto Knife Portrait for a quick painterly start.",
    "Music keeps playing while you paint. Find it beside Color Wheel.",
    "Import to Workspace brings a downloaded picture into your work.",
];

struct Tab {
    address: String,
    title: Rc<RefCell<String>>,
    view: Option<WebView>,
    bounds: [i32; 4],
    /// The person asked for the desktop page in this tab.
    desktop: bool,
    /// The mode the current view was made with.
    mobile: bool,
    chat_only: bool,
    /// Zoom of WhatsApp Web; other pages stay at 100%.
    zoom: f64,
    /// When the zoom and "Chat only" were last given to the page.
    sent: Option<std::time::Instant>,
    /// An address the view must be remade for, in the other mode.
    remake: Rc<RefCell<Option<String>>>,
}

impl Tab {
    fn new(address: &str) -> Self {
        Self { address: address.to_owned(), title: Rc::default(), view: None, bounds: [0; 4], desktop: false, mobile: true, chat_only: false, zoom: 0.67, sent: None, remake: Rc::default() }
    }

    fn go(&mut self, address: String) {
        if self.mobile && needs_desktop(&address) {
            self.view = None;
        }
        if let Some(view) = &self.view {
            let _ = view.load_url(&address);
        }
        self.address = address;
    }
}

#[derive(Default)]
struct Browser {
    // Dropped after the tabs that use it (fields drop in order).
    tabs: Vec<Tab>,
    context: Option<WebContext>,
    active: usize,
    typed: String,
    editing: bool,
    error: String,
}

thread_local! {
    static BROWSER: RefCell<Browser> = RefCell::default();
    static WANTED: Rc<RefCell<Vec<String>>> = Rc::default();
}

static ONLINE: AtomicBool = AtomicBool::new(true);
static SHOWING: AtomicBool = AtomicBool::new(false);

/// Checks the connection off the UI thread while the browser is open.
fn watch_network(ctx: &egui::Context) {
    static START: Once = Once::new();
    let ctx = ctx.clone();
    START.call_once(move || {
        std::thread::spawn(move || {
            loop {
                if SHOWING.load(Ordering::Relaxed) {
                    let online = ["www.msftconnecttest.com:80", "www.google.com:443"].iter().any(|host| {
                        host.to_socket_addrs().ok().is_some_and(|mut all| all.any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(2)).is_ok()))
                    });
                    if ONLINE.swap(online, Ordering::Relaxed) != online {
                        ctx.request_repaint();
                    }
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    });
}

fn address_of(typed: &str) -> String {
    let t = typed.trim();
    if t.starts_with("http://") || t.starts_with("https://") {
        t.to_owned()
    } else if t.contains('.') && !t.contains(' ') {
        format!("https://{t}")
    } else {
        let q: String = t.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
        format!("{SEARCH}{q}")
    }
}

/// A drawn back (0), forward (1) or refresh (2) button, so no font symbol is needed.
fn nav(ui: &mut egui::Ui, kind: u8, tip: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
    let p = ui.painter();
    if response.hovered() {
        p.rect_filled(rect, 4.0, egui::Color32::from_white_alpha(18));
    }
    let line = egui::Stroke::new(1.5, ui.visuals().text_color());
    let at = |x: f32, y: f32| rect.center() + egui::vec2(x, y);
    if kind == 3 || kind == 4 {
        // A phone (3) or a screen (4): the mode the tab is in.
        let (w, h) = if kind == 3 { (4.0, 7.0) } else { (7.0, 5.0) };
        p.line(vec![at(-w, -h), at(w, -h), at(w, h), at(-w, h), at(-w, -h)], line);
        p.line_segment([at(-2.0, h + 2.0), at(2.0, h + 2.0)], line);
    } else if kind == 2 {
        let arc: Vec<_> = (1..=10).map(|i| i as f32 * 0.55).map(|a| at(6.0 * a.cos(), 6.0 * a.sin())).collect();
        p.add(egui::Shape::line(arc, line));
        p.line_segment([at(6.0, 0.0), at(6.0, -6.0)], line);
    } else {
        let d = if kind == 0 { -1.0 } else { 1.0 };
        p.line_segment([at(-6.0, 0.0), at(6.0, 0.0)], line);
        p.line_segment([at(6.0 * d, 0.0), at(d, -5.0)], line);
        p.line_segment([at(6.0 * d, 0.0), at(d, 5.0)], line);
    }
    response.on_hover_text(tip).clicked()
}

/// Tabs and the address bar; returns the room left for the page.
pub(super) fn toolbar(ui: &mut egui::Ui) -> egui::Rect {
    BROWSER.with_borrow_mut(|b| {
        if b.tabs.is_empty() {
            b.tabs.push(Tab::new(HOME));
        }
        for url in WANTED.with(|w| w.take()) {
            if b.tabs.len() < TABS {
                b.tabs.push(Tab::new(&url));
                b.active = b.tabs.len() - 1;
            } else {
                b.tabs[b.active].go(url);
            }
        }
        let mut close = None;
        ui.horizontal_wrapped(|ui| {
            for (i, tab) in b.tabs.iter().enumerate() {
                let title = tab.title.borrow();
                let short: String = if title.is_empty() { "New tab".into() } else { title.chars().take(14).collect() };
                if ui.selectable_label(i == b.active, short).clicked() {
                    b.active = i;
                    b.editing = false;
                }
                if ui.add(egui::Button::new("×").frame(false)).on_hover_text("Close tab").clicked() {
                    close = Some(i);
                }
            }
            if ui.add_enabled(b.tabs.len() < TABS, egui::Button::new("+").frame(false)).on_hover_text("New tab").clicked() {
                b.tabs.push(Tab::new(HOME));
                b.active = b.tabs.len() - 1;
            }
        });
        if let Some(i) = close {
            b.tabs.remove(i);
            if b.tabs.is_empty() {
                b.tabs.push(Tab::new(HOME));
            }
            if i < b.active {
                b.active -= 1;
            }
            b.active = b.active.min(b.tabs.len() - 1);
        }
        let tab = &mut b.tabs[b.active];
        ui.horizontal(|ui| {
            let script = |s: &str| {
                if let Some(view) = &tab.view {
                    let _ = view.evaluate_script(s);
                }
            };
            if nav(ui, 0, "Back") {
                script("history.back()");
            }
            if nav(ui, 1, "Forward") {
                script("history.forward()");
            }
            if nav(ui, 2, "Reload") {
                script("location.reload()");
            }
            let (kind, tip) = if tab.desktop { (4, "Desktop site. Click for mobile") } else { (3, "Mobile site. Click for desktop") };
            if nav(ui, kind, tip) {
                tab.desktop = !tab.desktop;
                if let Some(view) = tab.view.take() {
                    if let Ok(url) = view.url()
                        && url.starts_with("http")
                    {
                        tab.address = url;
                    }
                }
            }
            if !b.editing {
                b.typed = tab.view.as_ref().and_then(|v| v.url().ok()).unwrap_or_else(|| tab.address.clone());
                // The start page has no address to show.
                if !b.typed.starts_with("http") {
                    b.typed.clear();
                }
            }
            let field = ui.add(egui::TextEdit::singleline(&mut b.typed).hint_text("Search or type an address").desired_width(ui.available_width()));
            if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !b.typed.trim().is_empty() {
                tab.go(address_of(&b.typed));
            }
            b.editing = field.has_focus();
        });
        let here = tab.view.as_ref().and_then(|v| v.url().ok()).unwrap_or_else(|| tab.address.clone());
        if needs_desktop(&here) {
            ui.horizontal(|ui| {
                if ui.selectable_label(tab.chat_only, "Chat only").on_hover_text("Hide the chat list. Click again to show it").clicked() {
                    tab.chat_only = !tab.chat_only;
                    tab.sent = None;
                }
                if ui.button("−").on_hover_text("Zoom out").clicked() {
                    tab.zoom = (tab.zoom - 0.08).max(0.5);
                    tab.sent = None;
                }
                ui.label(format!("{:.0}%", tab.zoom * 100.0));
                if ui.button("+").on_hover_text("Zoom in").clicked() {
                    tab.zoom = (tab.zoom + 0.08).min(1.0);
                    tab.sent = None;
                }
            });
        }
        if !b.error.is_empty() {
            ui.label(&b.error);
        }
    });
    ui.available_rect_before_wrap()
}

fn offline(ui: &egui::Ui, area: egui::Rect) {
    let t = ui.input(|i| i.time) as f32;
    let p = ui.painter_at(area);
    let c = area.center() - egui::vec2(0.0, 40.0);
    let blue = egui::Color32::from_rgb(38, 132, 255);
    for i in 0..10 {
        let a = t * 1.5 + i as f32 * 0.628;
        p.circle_filled(c + 38.0 * egui::vec2(a.cos(), a.sin()), 2.0 + i as f32 * 0.35, blue.gamma_multiply(0.15 + i as f32 * 0.085));
    }
    let text = |y: f32, s: &str, size: f32, color: egui::Color32| {
        let galley = p.layout(s.to_owned(), egui::FontId::proportional(size), color, (area.width() - 32.0).max(80.0));
        p.galley(egui::pos2(area.center().x - galley.size().x / 2.0, c.y + y), galley, color);
    };
    text(62.0, "Creative Search", 19.0, ui.visuals().strong_text_color());
    text(92.0, "You’re offline. Browsing returns by itself.", 13.0, ui.visuals().text_color());
    text(122.0, TIPS[(t / 6.0) as usize % TIPS.len()], 12.0, ui.visuals().weak_text_color());
    ui.ctx().request_repaint_after(Duration::from_millis(50));
}

/// Shows the active tab in `area` (points). `covered` hides it while something of the app lies over it.
pub(super) fn show(ui: &egui::Ui, frame: &eframe::Frame, area: egui::Rect, covered: bool) {
    let ctx = ui.ctx().clone();
    SHOWING.store(true, Ordering::Relaxed);
    watch_network(&ctx);
    let online = ONLINE.load(Ordering::Relaxed);
    if !online {
        offline(ui, area);
    }
    let scale = ctx.pixels_per_point();
    let px = |v: f32| (v * scale).round() as i32;
    let bounds = [px(area.left()), px(area.top()), px(area.width()).max(1), px(area.height()).max(1)];
    let rect = wry::Rect { position: PhysicalPosition::new(bounds[0], bounds[1]).into(), size: PhysicalSize::new(bounds[2], bounds[3]).into() };
    BROWSER.with_borrow_mut(|b| {
        let folder = dirs::config_dir().map(|d| d.join("LuigiCreativeStudio").join("whatsapp-web"));
        let context = b.context.get_or_insert_with(|| WebContext::new(folder));
        for (i, tab) in b.tabs.iter_mut().enumerate() {
            let visible = i == b.active && online && !covered;
            // Remake the view when the page it is on needs the other mode.
            let asked = tab.remake.borrow_mut().take();
            let now = asked.or_else(|| tab.view.as_ref().and_then(|v| v.url().ok())).filter(|u| u.starts_with("http"));
            let mobile = !tab.desktop && !needs_desktop(now.as_deref().unwrap_or(&tab.address));
            if tab.view.is_some() && tab.mobile != mobile {
                if let Some(url) = now {
                    tab.address = url;
                }
                tab.view = None;
            }
            if visible && tab.view.is_none() && b.error.is_empty() {
                let title = tab.title.clone();
                let wanted = WANTED.with(Rc::clone);
                let builder = WebViewBuilder::new_with_web_context(context);
                let builder = if tab.address == HOME { builder.with_html(START) } else { builder.with_url(&tab.address) };
                let builder = if mobile { builder.with_user_agent(MOBILE_AGENT) } else { builder };
                let remake = tab.remake.clone();
                let repaint = ctx.clone();
                let builder = builder.with_navigation_handler(move |url| {
                    // Stop a phone visit to WhatsApp Web before it is turned away.
                    let turn_away = mobile && needs_desktop(&url);
                    if turn_away {
                        *remake.borrow_mut() = Some(url);
                        repaint.request_repaint();
                    }
                    !turn_away
                });
                let made = builder
                    .with_bounds(rect)
                    .with_document_title_changed_handler(move |t| *title.borrow_mut() = t)
                    .with_new_window_req_handler(move |url, _| {
                        wanted.borrow_mut().push(url);
                        NewWindowResponse::Deny
                    })
                    .build_as_child(frame);
                match made {
                    Ok(view) => {
                        tab.view = Some(view);
                        tab.mobile = mobile;
                        tab.bounds = bounds;
                        tab.sent = None;
                    }
                    Err(e) => b.error = format!("The browser could not start: {e}"),
                }
            }
            if let Some(view) = &tab.view {
                if visible && tab.bounds != bounds && view.set_bounds(rect).is_ok() {
                    tab.bounds = bounds;
                }
                let _ = view.set_visible(visible);
                // Repeated each second, so it also takes hold after the page reloads.
                if visible && tab.sent.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                    let whatsapp = view.url().is_ok_and(|u| needs_desktop(&u));
                    let _ = view.zoom(if whatsapp { tab.zoom } else { 1.0 });
                    if whatsapp {
                        let _ = view.evaluate_script(&format!("window.__luigiChatOnly={};{CHAT_ONLY}", tab.chat_only));
                    }
                    tab.sent = Some(std::time::Instant::now());
                    ctx.request_repaint_after(Duration::from_secs(1));
                }
                // A click in the app takes the keyboard back from the page.
                if ctx.input(|i| i.pointer.any_pressed()) {
                    let _ = view.focus_parent();
                }
            }
        }
    });
}

pub(super) fn hide() {
    SHOWING.store(false, Ordering::Relaxed);
    BROWSER.with_borrow(|b| {
        for view in b.tabs.iter().filter_map(|t| t.view.as_ref()) {
            let _ = view.set_visible(false);
        }
    });
}
