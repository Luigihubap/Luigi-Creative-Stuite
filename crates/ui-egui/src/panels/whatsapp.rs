//! The WhatsApp panel: shows the official WhatsApp Web beside the canvas (Windows), opens the official WhatsApp apps, brings downloaded pictures in, makes
//! watermarked preview copies and exports the clean final artwork. It never reads chats, never sends
//! anything by itself and shows no connection status, because WhatsApp offers no official way to.

#[cfg(target_arch = "wasm32")]
pub(crate) fn show(_app: &mut crate::LabsGraphicsApp, _ctx: &egui::Context, _area: egui::Rect) {}

#[cfg(target_arch = "wasm32")]
pub(crate) fn side_panel(_app: &mut crate::LabsGraphicsApp, ui: &mut egui::Ui, _frame: &eframe::Frame) -> egui::Rect {
    ui.ctx().content_rect()
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use desktop::{show, side_panel};

#[cfg(windows)]
#[path = "whatsapp_web.rs"]
mod web;

#[cfg(not(target_arch = "wasm32"))]
mod desktop {
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use image::{DynamicImage, RgbImage, RgbaImage, imageops};
    use serde_json::{Value, json};

    use crate::LabsGraphicsApp;

    const GREEN: egui::Color32 = egui::Color32::from_rgb(25, 140, 75);
    const IMAGES: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"];
    const PLACES: [&str; 9] = ["Top left", "Top", "Top right", "Left", "Centre", "Right", "Bottom left", "Bottom", "Bottom right"];

    enum Picked {
        Open(PathBuf),
        Place(PathBuf),
        Source(PathBuf),
        Logo(PathBuf),
        Export(PathBuf),
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Quality {
        Low,
        High,
        Custom,
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        None,
        Text,
        Logo,
    }

    struct Hub {
        open: bool,
        /// Whether the WhatsApp Web side panel shows.
        web: bool,
        /// Whether the browser floats instead of being docked at the right.
        float: bool,
        phone: String,
        message: String,
        watch: bool,
        seen: HashSet<PathBuf>,
        sizes: HashMap<PathBuf, u64>,
        found: Vec<PathBuf>,
        checked: Option<Instant>,
        quality: Quality,
        max_side: u32,
        jpeg: u8,
        mark: Mark,
        text: String,
        logo: Option<PathBuf>,
        opacity: f32,
        size: f32,
        place: usize,
        source: Option<PathBuf>,
        status: String,
        tx: Sender<Picked>,
        rx: Receiver<Picked>,
    }

    impl Hub {
        fn new() -> Self {
            let (tx, rx) = channel();
            Self {
                open: false,
                web: false,
                float: false,
                phone: String::new(),
                message: String::new(),
                watch: false,
                seen: HashSet::new(),
                sizes: HashMap::new(),
                found: Vec::new(),
                checked: None,
                quality: Quality::Low,
                max_side: 1600,
                jpeg: 75,
                mark: Mark::Text,
                text: "PREVIEW".to_owned(),
                logo: None,
                opacity: 40.0,
                size: 50.0,
                place: 4,
                source: None,
                status: String::new(),
                tx,
                rx,
            }
        }

        fn pick(&self, ctx: &egui::Context, dialog: impl FnOnce() -> Option<Picked> + Send + 'static) {
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                if let Some(picked) = dialog() {
                    let _ = tx.send(picked);
                    ctx.request_repaint();
                }
            });
        }
    }

    static HUB: OnceLock<Mutex<Hub>> = OnceLock::new();

    fn downloads() -> Vec<PathBuf> {
        let Some(dir) = dirs::download_dir() else { return Vec::new() };
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| IMAGES.iter().any(|i| x.eq_ignore_ascii_case(i)))).collect()
    }

    /// New pictures in Downloads, once their size has stopped changing.
    fn watch(hub: &mut Hub) {
        if hub.checked.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return;
        }
        hub.checked = Some(Instant::now());
        for path in downloads() {
            if hub.seen.contains(&path) {
                continue;
            }
            let size = std::fs::metadata(&path).map_or(0, |m| m.len());
            if size > 0 && hub.sizes.insert(path.clone(), size) == Some(size) {
                hub.seen.insert(path.clone());
                hub.found.push(path);
                hub.open = true;
            }
        }
    }

    fn run(app: &mut LabsGraphicsApp, ctx: &egui::Context, id: &str, params: Value) -> Result<(), String> {
        crate::menus::invoke(app, ctx, id, params).map(|_| ())
    }

    fn encoded(text: &str) -> String {
        text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
    }

    fn link(target: &str) -> String {
        match open::that_detached(target) {
            Ok(()) => String::new(),
            Err(e) => format!("Could not open it: {e}"),
        }
    }

    fn stamp() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }

    /// The open artwork as it looks, read through a temporary copy. The document is not touched.
    fn artwork(app: &mut LabsGraphicsApp) -> Result<DynamicImage, String> {
        if app.session.active().is_none() {
            return Err("Open an artwork first, or choose another image.".into());
        }
        let temp = std::env::temp_dir().join(format!("luigi-preview-{}.png", stamp()));
        app.session.execute("file.saveACopy", json!({"path": temp.to_string_lossy(), "layers": false})).map_err(|e| e.to_string())?;
        let picture = image::open(&temp).map_err(|e| e.to_string());
        let _ = std::fs::remove_file(&temp);
        picture
    }

    /// `text` in white with a dark offset behind it, drawn by the type engine on its own blank canvas.
    fn text_mark(text: &str) -> Result<RgbaImage, String> {
        let mut s = labsgraphics_engine::Session::new();
        let width = (text.chars().count() as u32 * 150 + 200).min(6000);
        s.execute("file.new", json!({"width": width, "height": 320, "background": "transparent"})).map_err(|e| e.to_string())?;
        for (at, color) in [(106, "#000000"), (100, "#ffffff")] {
            s.execute("type.create", json!({"x": at, "y": at + 130, "text": text, "size": 160, "color": color})).map_err(|e| e.to_string())?;
        }
        let temp = std::env::temp_dir().join(format!("luigi-mark-{}.png", stamp()));
        s.execute("file.saveACopy", json!({"path": temp.to_string_lossy(), "layers": false})).map_err(|e| e.to_string())?;
        let picture = image::open(&temp).map_err(|e| e.to_string());
        let _ = std::fs::remove_file(&temp);
        let picture = picture?.to_rgba8();
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for (x, y, p) in picture.enumerate_pixels() {
            if p.0[3] > 8 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
        if x1 <= x0 || y1 <= y0 {
            return Err("The watermark text came out empty.".into());
        }
        Ok(imageops::crop_imm(&picture, x0, y0, x1 - x0, y1 - y0).to_image())
    }

    fn stamp_mark(picture: &mut RgbaImage, mark: &RgbaImage, size: f32, opacity: f32, place: usize) {
        let (w, h) = picture.dimensions();
        let scale = (w as f32 * size / 100.0 / mark.width() as f32).min(h as f32 * 0.9 / mark.height() as f32);
        let (mw, mh) = (((mark.width() as f32 * scale) as u32).max(1), ((mark.height() as f32 * scale) as u32).max(1));
        let mut mark = imageops::resize(mark, mw, mh, imageops::FilterType::Lanczos3);
        for p in mark.pixels_mut() {
            p.0[3] = (f32::from(p.0[3]) * opacity / 100.0) as u8;
        }
        let margin = (w.min(h) / 40) as i64;
        let along = |free: i64, step: usize| match step {
            0 => margin,
            1 => free / 2,
            _ => free - margin,
        };
        let x = along(i64::from(w) - i64::from(mw), place % 3);
        let y = along(i64::from(h) - i64::from(mh), place / 3);
        imageops::overlay(picture, &mark, x, y);
    }

    /// Makes a smaller, watermarked JPEG copy in Pictures › Luigi Previews.
    fn preview(app: &mut LabsGraphicsApp, hub: &Hub) -> Result<PathBuf, String> {
        let picture = match &hub.source {
            Some(path) => image::open(path).map_err(|e| e.to_string())?,
            None => artwork(app)?,
        };
        let (side, jpeg) = match hub.quality {
            Quality::Low => (900, 55),
            Quality::High => (2400, 90),
            Quality::Custom => (hub.max_side, hub.jpeg),
        };
        let picture = if picture.width().max(picture.height()) > side { picture.resize(side, side, imageops::FilterType::Lanczos3) } else { picture };
        let mut picture = picture.to_rgba8();
        match hub.mark {
            Mark::None => {}
            Mark::Text if !hub.text.trim().is_empty() => stamp_mark(&mut picture, &text_mark(hub.text.trim())?, hub.size, hub.opacity, hub.place),
            Mark::Text => return Err("Type the watermark text.".into()),
            Mark::Logo => {
                let logo = hub.logo.as_ref().ok_or("Choose the logo picture.")?;
                stamp_mark(&mut picture, &image::open(logo).map_err(|e| e.to_string())?.to_rgba8(), hub.size, hub.opacity, hub.place);
            }
        }
        // JPEG has no transparency: show what was see-through on white.
        let flat = RgbImage::from_fn(picture.width(), picture.height(), |x, y| {
            let [r, g, b, a] = picture.get_pixel(x, y).0;
            let over = |c: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255) as u8;
            image::Rgb([over(r), over(g), over(b)])
        });
        let dir = dirs::picture_dir().unwrap_or_else(std::env::temp_dir).join("Luigi Previews");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("preview-{}.jpg", stamp()));
        let file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        let mut out = std::io::BufWriter::new(file);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, jpeg).encode_image(&flat).map_err(|e| e.to_string())?;
        std::io::Write::flush(&mut out).map_err(|e| e.to_string())?;
        Ok(path)
    }

    fn take_picked(app: &mut LabsGraphicsApp, ctx: &egui::Context, hub: &mut Hub) {
        while let Ok(picked) = hub.rx.try_recv() {
            let result = match picked {
                Picked::Open(p) => run(app, ctx, "file.open", json!({"path": p.to_string_lossy()})),
                Picked::Place(p) => run(app, ctx, "file.placeEmbedded", json!({"path": p.to_string_lossy()})),
                Picked::Source(p) => {
                    hub.source = Some(p);
                    Ok(())
                }
                Picked::Logo(p) => {
                    hub.logo = Some(p);
                    Ok(())
                }
                Picked::Export(p) => {
                    let jpeg = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg") || x.eq_ignore_ascii_case("jpeg"));
                    let mut params = json!({"path": p.to_string_lossy(), "layers": false});
                    if jpeg && let Some(map) = params.as_object_mut() {
                        map.insert("quality".to_owned(), json!(12));
                    }
                    run(app, ctx, "file.saveACopy", params).map(|()| {
                        hub.status = format!("Saved {}. In WhatsApp choose Attach, then Document.", p.display());
                    })
                }
            };
            if let Err(e) = result {
                hub.status = e;
            }
        }
    }

    fn file_name(p: &Path) -> String {
        p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn body(app: &mut LabsGraphicsApp, ui: &mut egui::Ui, hub: &mut Hub) {
        let ctx = ui.ctx().clone();
        egui::CollapsingHeader::new("Connect").default_open(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Open WhatsApp app").clicked() {
                    hub.status = link("whatsapp:");
                }
                if ui.button("Open WhatsApp Web").clicked() {
                    hub.status = link("https://web.whatsapp.com");
                }
            });
            ui.label(egui::RichText::new("Link with the QR code there: on your phone, WhatsApp Business › Linked devices.").small().weak());
            ui.add(egui::TextEdit::singleline(&mut hub.phone).hint_text("Customer number with country code, e.g. 233…"));
            if ui.button("Open this chat").clicked() {
                let digits: String = hub.phone.chars().filter(char::is_ascii_digit).collect();
                hub.status = if digits.len() < 8 {
                    "Type the full number with the country code.".to_owned()
                } else {
                    link(&format!("https://wa.me/{digits}?text={}", encoded(&hub.message)))
                };
            }
        });
        egui::CollapsingHeader::new("Bring in pictures").default_open(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Open image…").clicked() {
                    hub.pick(&ctx, || rfd::FileDialog::new().add_filter("Images", IMAGES).pick_file().map(Picked::Open));
                }
                if ui.button("Place on canvas…").clicked() {
                    hub.pick(&ctx, || rfd::FileDialog::new().add_filter("Images", IMAGES).pick_file().map(Picked::Place));
                }
            });
            ui.label(egui::RichText::new("You can also drag a picture onto the window.").small().weak());
            if ui.checkbox(&mut hub.watch, "Watch my Downloads folder").changed() && hub.watch {
                // Only pictures that arrive from now on.
                hub.seen = downloads().into_iter().collect();
                hub.sizes.clear();
                hub.found.clear();
            }
            let mut done = None;
            for (i, path) in hub.found.iter().enumerate() {
                ui.group(|ui| {
                    ui.label(format!("New: {}", file_name(path)));
                    ui.horizontal(|ui| {
                        if ui.button("Open").clicked() {
                            done = Some((i, Some(Picked::Open(path.clone()))));
                        }
                        if ui.button("Place on canvas").clicked() {
                            done = Some((i, Some(Picked::Place(path.clone()))));
                        }
                        if ui.button("Ignore").clicked() {
                            done = Some((i, None));
                        }
                    });
                });
            }
            if let Some((i, action)) = done {
                hub.found.remove(i);
                if let Some(action) = action {
                    let _ = hub.tx.send(action);
                    ctx.request_repaint();
                }
            }
        });
        egui::CollapsingHeader::new("Send preview").default_open(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut hub.quality, Quality::Low, "Low quality");
                ui.selectable_value(&mut hub.quality, Quality::High, "High quality");
                ui.selectable_value(&mut hub.quality, Quality::Custom, "Custom");
            });
            if hub.quality == Quality::Custom {
                ui.add(egui::Slider::new(&mut hub.max_side, 400..=6000).text("Longest side px"));
                ui.add(egui::Slider::new(&mut hub.jpeg, 10..=100).text("JPEG quality"));
            }
            ui.horizontal(|ui| {
                ui.label("Watermark:");
                ui.selectable_value(&mut hub.mark, Mark::None, "None");
                ui.selectable_value(&mut hub.mark, Mark::Text, "Text");
                ui.selectable_value(&mut hub.mark, Mark::Logo, "Logo");
            });
            if hub.mark == Mark::Text {
                ui.add(egui::TextEdit::singleline(&mut hub.text).char_limit(40));
            }
            if hub.mark == Mark::Logo {
                if ui.button("Choose logo…").clicked() {
                    hub.pick(&ctx, || rfd::FileDialog::new().add_filter("Images", IMAGES).pick_file().map(Picked::Logo));
                }
                if let Some(logo) = &hub.logo {
                    ui.label(file_name(logo));
                }
            }
            if hub.mark != Mark::None {
                ui.add(egui::Slider::new(&mut hub.opacity, 5.0..=100.0).fixed_decimals(0).text("Opacity %"));
                ui.add(egui::Slider::new(&mut hub.size, 10.0..=100.0).fixed_decimals(0).text("Size %"));
                egui::Grid::new("luigi-mark-place").show(ui, |ui| {
                    for (i, name) in PLACES.iter().enumerate() {
                        ui.selectable_value(&mut hub.place, i, *name);
                        if i % 3 == 2 {
                            ui.end_row();
                        }
                    }
                });
            }
            ui.horizontal(|ui| {
                if ui.button("Another image…").clicked() {
                    hub.pick(&ctx, || rfd::FileDialog::new().add_filter("Images", IMAGES).pick_file().map(Picked::Source));
                }
                if hub.source.is_some() && ui.button("Use this artwork").clicked() {
                    hub.source = None;
                }
            });
            ui.label(hub.source.as_deref().map_or_else(|| "Preview of: this artwork".to_owned(), |p| format!("Preview of: {}", file_name(p))));
            ui.add(egui::TextEdit::multiline(&mut hub.message).hint_text("Message to the customer (optional)").desired_rows(2));
            let text = egui::RichText::new("Make preview copy").strong().color(egui::Color32::WHITE);
            if ui.add(egui::Button::new(text).fill(GREEN)).clicked() {
                hub.status = match preview(app, hub) {
                    Ok(path) => {
                        if !hub.message.is_empty() {
                            ui.ctx().copy_text(hub.message.clone());
                        }
                        if let Some(dir) = path.parent() {
                            let _ = open::that_detached(dir);
                        }
                        format!("Preview saved as {}. Attach it in WhatsApp; your message is copied.", file_name(&path))
                    }
                    Err(e) => e,
                };
            }
        });
        egui::CollapsingHeader::new("Final artwork (no watermark)").default_open(true).show(ui, |ui| {
            ui.add_enabled_ui(app.session.active().is_some(), |ui| {
                ui.horizontal(|ui| {
                    for (label, ext) in [("PNG…", "png"), ("JPEG…", "jpg"), ("PDF…", "pdf")] {
                        if ui.button(label).clicked() {
                            hub.pick(&ctx, move || {
                                rfd::FileDialog::new().add_filter(ext, &[ext]).set_file_name(format!("artwork.{ext}")).save_file().map(Picked::Export)
                            });
                        }
                    }
                });
            });
        });
        if !hub.status.is_empty() {
            ui.separator();
            ui.label(&hub.status);
        }
    }

    /// Starts watching Downloads, if it is not watched yet. Only pictures that arrive from now on count.
    #[cfg(windows)]
    fn start_watching(hub: &mut Hub) {
        if !hub.watch {
            hub.watch = true;
            hub.seen = downloads().into_iter().collect();
            hub.sizes.clear();
            hub.found.clear();
        }
    }

    /// WhatsApp Web in a panel at the right edge, with the newly downloaded pictures above it. Returns the
    /// room left for floating windows, which must stay off the browser: it draws over everything.
    #[cfg(windows)]
    pub(crate) fn side_panel(app: &mut LabsGraphicsApp, ui: &mut egui::Ui, frame: &eframe::Frame) -> egui::Rect {
        let ctx = ui.ctx().clone();
        let lock = HUB.get_or_init(|| Mutex::new(Hub::new()));
        let mut hub = lock.lock().unwrap_or_else(|e| e.into_inner());
        let area = ctx.content_rect();
        if !hub.web {
            super::web::hide();
            return area;
        }
        if hub.float {
            let mut open = true;
            egui::Window::new("Browser")
                .id(egui::Id::new("luigi-browser"))
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_pos(egui::pos2(area.right() - 500.0, 90.0))
                .default_size([420.0, 560.0])
                .min_width(320.0)
                .min_height(300.0)
                .constrain_to(area)
                .show(&ctx, |ui| browser(app, ui, frame, &mut hub));
            hub.web &= open;
            if !hub.web {
                super::web::hide();
            }
            return area;
        }
        // Docked at the right edge: the workspace is laid out beside it, so it covers nothing.
        let shown = egui::Panel::right("luigi-browser-dock").resizable(true).default_size(400.0).size_range(320.0..=900.0).show(ui, |ui| {
            browser(app, ui, frame, &mut hub);
        });
        if !hub.web {
            super::web::hide();
        }
        let mut left = area;
        left.max.x = shown.response.rect.left();
        left
    }

    /// The browser's contents, the same docked or floating.
    #[cfg(windows)]
    fn browser(app: &mut LabsGraphicsApp, ui: &mut egui::Ui, frame: &eframe::Frame, hub: &mut Hub) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.strong("Browser");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Close").clicked() {
                    hub.web = false;
                }
                if ui.small_button(if hub.float { "Dock right" } else { "Float" }).clicked() {
                    hub.float = !hub.float;
                }
                if ui.small_button("Send tools").clicked() {
                    hub.open = !hub.open;
                }
            });
        });
        let mut page = super::web::toolbar(ui);
        // Downloads and the import button keep their room at the bottom.
        let strip = 52.0 + 64.0 * hub.found.len().min(2) as f32;
        page.max.y = (page.max.y - strip).max(page.min.y + 80.0);
        ui.allocate_rect(page, egui::Sense::hover());
        let covered = app.dialog_open()
            || ctx.memory(|m| {
                let above = ["luigi-music-player", "luigi-music-playlist", "luigi-send-tools"].map(egui::Id::new);
                m.areas()
                    .visible_layer_ids()
                    .iter()
                    .filter(|l| matches!(l.order, egui::Order::Foreground | egui::Order::Tooltip) || above.contains(&l.id))
                    .any(|l| m.area_rect(l.id).is_some_and(|r| r.intersects(page.shrink(1.0))))
            });
        super::web::show(ui, frame, page, covered);
        let mut done = None;
        for (i, path) in hub.found.iter().enumerate().rev().take(2) {
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(egui::RichText::new(file_name(path)).strong()).truncate());
                ui.horizontal(|ui| {
                    if ui.small_button("Import").clicked() {
                        done = Some((i, true));
                    }
                    if ui.small_button("Ignore").clicked() {
                        done = Some((i, false));
                    }
                });
            });
        }
        let has_document = app.session.active().is_some();
        let add = move |path: PathBuf| if has_document { Picked::Place(path) } else { Picked::Open(path) };
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let text = egui::RichText::new("Import to Workspace").strong().color(egui::Color32::WHITE);
            let width = ui.available_width() - 104.0;
            if ui.add_sized([width, 34.0], egui::Button::new(text).fill(egui::Color32::from_rgb(38, 132, 255))).clicked() {
                // The newest download, or one you choose.
                if hub.found.is_empty() {
                    hub.pick(&ctx, move || {
                        let mut dialog = rfd::FileDialog::new().add_filter("Images", IMAGES);
                        if let Some(dir) = dirs::download_dir() {
                            dialog = dialog.set_directory(dir);
                        }
                        dialog.pick_file().map(add)
                    });
                } else {
                    done = Some((hub.found.len() - 1, true));
                }
            }
            if ui.add_sized([96.0, 34.0], egui::Button::new("Downloads")).clicked()
                && let Some(dir) = dirs::download_dir()
            {
                let _ = open::that_detached(dir);
            }
        });
        if !hub.status.is_empty() {
            ui.add(egui::Label::new(&hub.status).truncate());
        }
        if let Some((i, import)) = done {
            let path = hub.found.remove(i);
            if import {
                let _ = hub.tx.send(add(path));
                ctx.request_repaint();
            }
        }
    }

    #[cfg(not(windows))]
    pub(crate) fn side_panel(_app: &mut LabsGraphicsApp, ui: &mut egui::Ui, _frame: &eframe::Frame) -> egui::Rect {
        ui.ctx().content_rect()
    }

    pub(crate) fn show(app: &mut LabsGraphicsApp, ctx: &egui::Context, area: egui::Rect) {
        let lock = HUB.get_or_init(|| Mutex::new(Hub::new()));
        let mut hub = lock.lock().unwrap_or_else(|e| e.into_inner());
        if hub.watch {
            watch(&mut hub);
            ctx.request_repaint_after(Duration::from_secs(2));
        }
        take_picked(app, ctx, &mut hub);

        egui::Area::new(egui::Id::new("luigi-whatsapp-launcher"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(area.right() - ctx.content_rect().right() - 12.0, -2.0))
            .show(ctx, |ui| {
                let label = if hub.found.is_empty() { "Browser".to_owned() } else { format!("Browser ({} new)", hub.found.len()) };
                let text = egui::RichText::new(label).strong().color(egui::Color32::WHITE);
                if ui.add(egui::Button::new(text).fill(GREEN).corner_radius(10.0).min_size(egui::vec2(0.0, 22.0))).clicked() {
                    if cfg!(windows) {
                        hub.web = !hub.web;
                        #[cfg(windows)]
                        if hub.web {
                            start_watching(&mut hub);
                        }
                        ui.ctx().request_repaint();
                    } else {
                        hub.open = !hub.open;
                    }
                }
            });

        let mut open = hub.open;
        // A window: drag its title to move it, its edges to resize it, the arrow to collapse it.
        egui::Window::new("Send tools")
            .id(egui::Id::new("luigi-send-tools"))
            .open(&mut open)
            .resizable(true)
            .collapsible(true)
            .default_width(330.0)
            .default_height(520.0)
            .default_pos(egui::pos2(area.right() - 360.0, 90.0))
            .constrain_to(area)
            .vscroll(true)
            .show(ctx, |ui| body(app, ui, &mut hub));
        hub.open = open;
    }
}
