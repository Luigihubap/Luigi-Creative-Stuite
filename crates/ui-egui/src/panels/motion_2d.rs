//! Motion's 2D workspace: the dark 2D Motion interface after the approved reference screenshots, connected to the
//! original EffectCraft engine (`labsgraphics-motion-engine`, native builds only).
//!
//! With no composition the viewer offers New Composition. New Composition opens the Create New 2D Motion Composition
//! dialog (Landscape 16:9 or Portrait 9:16, name, width, height, frame rate, start time, duration, background colour,
//! black by default); Create Comp makes the composition through EffectCraft's `comp.new` command. The viewer then shows
//! the frame `Session::render_rgba8` renders, Layers & Assets lists the compositions and the active one's layers, and
//! the timeline shows its start time, ruler and layer bars. Nothing else is connected yet, so the tools, the effects
//! and the property panels stay disabled. 3D Motion (Stages 9A/9B) is untouched; the 2D | 3D switch changes which one
//! the Motion workspace shows. On the web build there is no engine and New Composition is disabled.

use egui::{Align2, Color32, FontId, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, vec2};

use super::LabsGraphicsApp;
use self::view::{Action, Add, CompView, Kind, Spec};

#[cfg(not(target_arch = "wasm32"))]
#[path = "motion_2d/backend_native.rs"]
mod backend;
#[cfg(target_arch = "wasm32")]
#[path = "motion_2d/backend_stub.rs"]
mod backend;
mod panels;
mod timeline;
mod view;

const FPS_CHOICES: [u32; 5] = [24, 25, 30, 50, 60];
const MAX_SIDE: u32 = 8192;
const MIN_SIDE: u32 = 16;
const MAX_SECONDS: u32 = 3600;

// Flat colours only.
const BG: Color32 = Color32::from_rgb(23, 25, 29);
const PANEL: Color32 = Color32::from_rgb(31, 33, 38);
const HEADER: Color32 = Color32::from_rgb(43, 46, 54);
const FIELD: Color32 = Color32::from_rgb(19, 20, 24);
const LINE: Color32 = Color32::from_rgb(56, 60, 70);
const TEXT: Color32 = Color32::from_rgb(218, 221, 226);
const WEAK: Color32 = Color32::from_rgb(132, 138, 150);
const ACCENT: Color32 = Color32::from_rgb(38, 132, 245);
const VIEWER_BG: Color32 = Color32::from_rgb(27, 29, 34);

/// Which Motion editor the workspace shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    TwoD,
    ThreeD,
}

/// The New Composition dialog's fields.
#[derive(Clone, Debug, PartialEq)]
struct Form {
    portrait: bool,
    name: String,
    width: u32,
    height: u32,
    fps: u32,
    start: String,
    duration: String,
    background: Color32,
}

impl Form {
    fn new(number: usize) -> Self {
        Self {
            portrait: false,
            name: format!("2D_Motion_{number:02}"),
            width: 1920,
            height: 1080,
            fps: 60,
            start: "00:00:00:00".to_owned(),
            duration: "00:00:10:00".to_owned(),
            background: Color32::BLACK,
        }
    }

    fn orient(&mut self, portrait: bool) {
        self.portrait = portrait;
        // The choice sets the standard size of the format.
        let (w, h) = if portrait { (1080, 1920) } else { (1920, 1080) };
        self.width = w;
        self.height = h;
    }

    /// Whether the form is valid, or what is wrong with it.
    fn check(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Enter a composition name.".to_owned());
        }
        if !(MIN_SIDE..=MAX_SIDE).contains(&self.width) || !(MIN_SIDE..=MAX_SIDE).contains(&self.height) {
            return Err(format!("Width and height must be {MIN_SIDE} to {MAX_SIDE} px."));
        }
        parse_timecode(&self.start, self.fps).ok_or("Start time must be hh:mm:ss:ff.")?;
        let duration = parse_timecode(&self.duration, self.fps).ok_or("Duration must be hh:mm:ss:ff.")?;
        if duration == 0 {
            return Err("Duration must be longer than zero.".to_owned());
        }
        if duration > MAX_SECONDS * self.fps {
            return Err(format!("Duration can be at most {MAX_SECONDS} seconds."));
        }
        Ok(())
    }

    /// The composition this form describes, for the engine; `None` while the form is not valid.
    fn spec(&self) -> Option<Spec> {
        self.check().ok()?;
        Some(Spec {
            name: self.name.trim().to_owned(),
            width: self.width,
            height: self.height,
            fps: self.fps,
            start: self.start.trim().to_owned(),
            duration_frames: parse_timecode(&self.duration, self.fps)?,
            background: [self.background.r(), self.background.g(), self.background.b()],
        })
    }
}

/// `hh:mm:ss:ff` to a frame count at `fps`; `None` for anything else (frames must be below `fps`).
pub(crate) fn parse_timecode(text: &str, fps: u32) -> Option<u32> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() != 4 || fps == 0 {
        return None;
    }
    let mut n = [0_u32; 4];
    for (slot, part) in n.iter_mut().zip(&parts) {
        if part.is_empty() || part.len() > 4 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    if n[1] >= 60 || n[2] >= 60 || n[3] >= fps {
        return None;
    }
    n[0].checked_mul(3600)?.checked_add(n[1] * 60 + n[2])?.checked_mul(fps)?.checked_add(n[3])
}

#[derive(Clone, Debug)]
struct State {
    mode: Mode,
    dialog: Option<Form>,
    tool: usize,
    top_tool: usize,
    search: String,
    /// The Layers & Assets list's scroll offset.
    scroll: f32,
    /// Why the engine refused Create Comp, shown in the dialog.
    dialog_error: Option<String>,
    /// Layers whose transform rows are open in the timeline.
    open_layers: Vec<u64>,
    layer_search: String,
    /// Timeline zoom (1 shows the whole composition) and the time at its left edge.
    zoom: f32,
    scroll_time: f64,
    timeline_scroll: f32,
    playing: bool,
    /// Where playback is, kept apart from the engine's frame-snapped time.
    play_time: f64,
    /// Viewer magnification in percent; 0 fits the frame to the viewer.
    view_zoom: u32,
    /// Preview resolution divisor: 1 full, 2 half, 4 quarter.
    resolution: u32,
    pan: egui::Vec2,
    /// Counts pointer presses, so each scrub of a value is its own undo step.
    drag_serial: u64,
}

impl Default for State {
    fn default() -> Self {
        Self { mode: Mode::TwoD, dialog: None, tool: 0, top_tool: 0, search: String::new(), scroll: 0.0, dialog_error: None, open_layers: Vec::new(), layer_search: String::new(), zoom: 1.0, scroll_time: 0.0, timeline_scroll: 0.0, playing: false, play_time: 0.0, view_zoom: 0, resolution: 1, pan: egui::Vec2::ZERO, drag_serial: 0 }
    }
}

fn state_id() -> Id {
    Id::new("labsgraphics.motion.2d")
}

fn with_state<R>(ctx: &egui::Context, f: impl FnOnce(&mut State) -> R) -> R {
    ctx.data_mut(|data| f(data.get_temp_mut_or_insert_with(state_id(), State::default)))
}

/// Whether the Motion workspace is current and shows 2D Motion.
pub(crate) fn active(app: &LabsGraphicsApp) -> bool {
    crate::scene3d::active(app) && with_state(app.ctx(), |s| s.mode == Mode::TwoD)
}

/// A small 2D | 3D switch over the 3D viewport's corner, so 2D Motion can be reached from 3D Motion.
pub(crate) fn switch_from_3d(ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let pos = ui.max_rect().right_top() + vec2(-190.0, 8.0);
    egui::Area::new(Id::new("labsgraphics.motion.2d.switch")).fixed_pos(pos).show(&ctx, |ui| {
        ui.horizontal(|ui| {
            if ui.button("2D Motion").clicked() {
                with_state(ui.ctx(), |s| s.mode = Mode::TwoD);
            }
            let _ = ui.selectable_label(true, "3D Motion");
        });
    });
}

fn text(painter: &Painter, at: Pos2, align: Align2, s: &str, size: f32, color: Color32) {
    painter.text(at, align, s, FontId::proportional(size), color);
}

fn poly(p: &Painter, pts: Vec<Pos2>, col: Color32) {
    let _ = p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
}

fn path(p: &Painter, pts: Vec<Pos2>, st: Stroke) {
    let _ = p.add(Shape::line(pts, st));
}

/// Simple line icons drawn with the painter, inside `r`.
fn icon(p: &Painter, name: &str, r: Rect, col: Color32) {
    let c = r.center();
    let u = r.width().min(r.height()) * 0.5 * 0.8;
    let st = Stroke::new(1.4, col);
    let a = |x: f32, y: f32| c + vec2(x * u, y * u);
    let seg = |p: &Painter, x1: f32, y1: f32, x2: f32, y2: f32| {
        let _ = p.line_segment([a(x1, y1), a(x2, y2)], st);
    };
    match name {
        "home" => {
            path(p, vec![a(-1.0, 0.0), a(0.0, -0.9), a(1.0, 0.0)], st);
            path(p, vec![a(-0.7, -0.1), a(-0.7, 0.9), a(0.7, 0.9), a(0.7, -0.1)], st);
        }
        "move" => {
            seg(p, -1.0, 0.0, 1.0, 0.0);
            seg(p, 0.0, -1.0, 0.0, 1.0);
            for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                poly(p, vec![a(dx, dy), a(dx * 0.7 - dy * 0.25, dy * 0.7 + dx * 0.25), a(dx * 0.7 + dy * 0.25, dy * 0.7 - dx * 0.25)], col);
            }
        }
        "pen" => {
            seg(p, -0.9, 0.9, 0.5, -0.5);
            poly(p, vec![a(0.3, -0.7), a(0.7, -0.3), a(0.95, -0.95)], col);
            seg(p, -0.9, 0.9, -0.5, 0.9);
        }
        "textsel" => {
            p.circle_stroke(a(-0.2, -0.2), u * 0.65, st);
            seg(p, 0.3, 0.3, 0.95, 0.95);
        }
        "T" => {
            seg(p, -0.8, -0.8, 0.8, -0.8);
            seg(p, 0.0, -0.8, 0.0, 0.9);
            seg(p, -0.8, -0.8, -0.8, -0.45);
            seg(p, 0.8, -0.8, 0.8, -0.45);
        }
        "hand" => {
            p.rect_stroke(Rect::from_center_size(a(0.0, 0.25), vec2(u * 1.3, u * 1.1)), 3.0, st, egui::StrokeKind::Middle);
            for x in [-0.45, -0.15, 0.15, 0.45] {
                seg(p, x, -0.3, x, -0.9);
            }
        }
        "zoom" | "zoomin" | "zoomout" => {
            p.circle_stroke(a(-0.15, -0.15), u * 0.7, st);
            seg(p, 0.35, 0.35, 0.95, 0.95);
            if name != "zoom" {
                seg(p, -0.45, -0.15, 0.15, -0.15);
            }
            if name == "zoomin" {
                seg(p, -0.15, -0.45, -0.15, 0.15);
            }
        }
        "marquee" => {
            let q = u * 0.85;
            for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                p.line_segment([c + vec2(sx * q, sy * q), c + vec2(sx * q * 0.2, sy * q)], st);
                p.line_segment([c + vec2(sx * q, sy * q), c + vec2(sx * q, sy * q * 0.2)], st);
            }
        }
        "lasso" => {
            p.circle_stroke(a(0.0, -0.2), u * 0.8, st);
            path(p, vec![a(-0.3, 0.55), a(-0.7, 0.9), a(-0.4, 0.95)], st);
        }
        "wand" => {
            seg(p, -0.9, 0.9, 0.3, -0.3);
            seg(p, 0.5, -0.9, 0.5, -0.4);
            seg(p, 0.25, -0.65, 0.75, -0.65);
            seg(p, 0.7, 0.1, 0.95, 0.1);
        }
        "crop" => {
            path(p, vec![a(-0.5, -1.0), a(-0.5, 0.5), a(1.0, 0.5)], st);
            path(p, vec![a(-1.0, -0.5), a(0.5, -0.5), a(0.5, 1.0)], st);
        }
        "dropper" => {
            seg(p, -0.9, 0.9, 0.2, -0.2);
            p.circle_filled(a(0.55, -0.55), u * 0.35, col);
        }
        "slice" => {
            p.add(Shape::closed_line(vec![a(-0.9, 0.3), a(0.3, -0.9), a(0.9, -0.3), a(-0.3, 0.9)], st));
        }
        "brush" => {
            p.line_segment([a(-0.9, 0.9), a(0.8, -0.8)], Stroke::new(2.6, col));
        }
        "stamp" => {
            p.circle_stroke(a(0.0, -0.5), u * 0.35, st);
            seg(p, 0.0, -0.15, 0.0, 0.3);
            seg(p, -0.8, 0.3, 0.8, 0.3);
            p.rect_filled(Rect::from_center_size(a(0.0, 0.7), vec2(u * 1.7, u * 0.4)), 1.0, col);
        }
        "eraser" => {
            p.add(Shape::closed_line(vec![a(-0.9, 0.3), a(0.0, -0.8), a(0.9, 0.0), a(0.0, 0.9)], st));
        }
        "fill" => {
            p.rect_filled(Rect::from_center_size(c, vec2(u * 1.5, u * 1.5)), 1.0, col);
        }
        "drop" => {
            poly(p, vec![a(0.0, -0.95), a(0.6, 0.1), a(-0.6, 0.1)], col);
            p.circle_filled(a(0.0, 0.3), u * 0.6, col);
        }
        "bucket" => {
            p.add(Shape::closed_line(vec![a(-0.8, 0.0), a(0.0, -0.8), a(0.8, 0.0), a(0.0, 0.8)], st));
            seg(p, 0.9, 0.3, 0.9, 0.8);
        }
        "pentip" => {
            poly(p, vec![a(0.0, -0.9), a(0.7, 0.5), a(-0.7, 0.5)], col);
            seg(p, -0.7, 0.9, 0.7, 0.9);
        }
        "rect" => {
            p.rect_stroke(Rect::from_center_size(c, vec2(u * 1.7, u * 1.4)), 1.0, st, egui::StrokeKind::Middle);
        }
        "mask" => {
            p.rect_stroke(Rect::from_center_size(c, vec2(u * 1.8, u * 1.5)), 1.0, st, egui::StrokeKind::Middle);
            p.circle_stroke(c, u * 0.45, st);
        }
        "lock" => {
            p.rect_filled(Rect::from_center_size(a(0.0, 0.3), vec2(u * 1.2, u * 0.9)), 1.0, col);
            path(p, vec![a(-0.4, 0.0), a(-0.4, -0.5), a(0.0, -0.85), a(0.4, -0.5), a(0.4, 0.0)], st);
        }
        "eye" => {
            path(p, vec![a(-1.0, 0.0), a(0.0, -0.7), a(1.0, 0.0), a(0.0, 0.7), a(-1.0, 0.0)], st);
            p.circle_filled(c, u * 0.25, col);
        }
        "search" => {
            p.circle_stroke(a(-0.2, -0.2), u * 0.55, st);
            seg(p, 0.2, 0.2, 0.8, 0.8);
        }
        "diamond" => poly(p, vec![a(0.0, -0.8), a(0.6, 0.0), a(0.0, 0.8), a(-0.6, 0.0)], col),
        "ease_linear" => seg(p, -0.9, 0.8, 0.9, -0.8),
        "ease_in" => path(p, vec![a(-0.9, 0.8), a(0.0, 0.7), a(0.9, -0.8)], st),
        "ease_out" => path(p, vec![a(-0.9, 0.8), a(0.0, -0.7), a(0.9, -0.8)], st),
        "ease_both" => path(p, vec![a(-0.9, 0.8), a(-0.3, 0.6), a(0.3, -0.6), a(0.9, -0.8)], st),
        "ease_hold" => path(p, vec![a(-0.9, 0.8), a(0.0, 0.8), a(0.0, -0.8), a(0.9, -0.8)], st),
        "dup" => {
            p.rect_stroke(Rect::from_center_size(a(-0.2, -0.2), vec2(u * 1.1, u * 1.1)), 1.0, st, egui::StrokeKind::Middle);
            p.rect_stroke(Rect::from_center_size(a(0.3, 0.3), vec2(u * 1.1, u * 1.1)), 1.0, st, egui::StrokeKind::Middle);
        }
        "del" => {
            seg(p, -0.7, -0.7, 0.7, 0.7);
            seg(p, 0.7, -0.7, -0.7, 0.7);
        }
        "folder" => {
            p.rect_filled(Rect::from_center_size(a(0.0, 0.1), vec2(u * 1.7, u * 1.2)), 2.0, col);
            p.rect_filled(Rect::from_min_size(a(-0.85, -0.65), vec2(u * 0.8, u * 0.4)), 1.0, col);
        }
        "tri_right" => poly(p, vec![a(-0.4, -0.7), a(0.5, 0.0), a(-0.4, 0.7)], col),
        "tri_down" => poly(p, vec![a(-0.7, -0.4), a(0.7, -0.4), a(0.0, 0.5)], col),
        "menu" => {
            for y in [-0.6, 0.0, 0.6] {
                seg(p, -0.8, y, 0.8, y);
            }
        }
        "first" => {
            seg(p, -0.7, -0.7, -0.7, 0.7);
            poly(p, vec![a(0.7, -0.7), a(-0.4, 0.0), a(0.7, 0.7)], col);
        }
        "prev" => poly(p, vec![a(0.6, -0.7), a(-0.5, 0.0), a(0.6, 0.7)], col),
        "next" => poly(p, vec![a(-0.6, -0.7), a(0.5, 0.0), a(-0.6, 0.7)], col),
        "last" => {
            seg(p, 0.7, -0.7, 0.7, 0.7);
            poly(p, vec![a(-0.7, -0.7), a(0.4, 0.0), a(-0.7, 0.7)], col);
        }
        _ => {}
    }
}

/// A clickable icon cell; returns whether it was clicked (never when `enabled` is false).
fn icon_button(ui: &mut egui::Ui, rect: Rect, id: &str, name: &str, tip: &str, selected: bool, enabled: bool) -> bool {
    let response = ui.interact(rect, ui.auto_id_with(("m2d.icon", id)), if enabled { Sense::click() } else { Sense::hover() }).on_hover_text(tip);
    let p = ui.painter().clone();
    if selected {
        p.rect_filled(rect, 3.0, Color32::from_rgb(52, 56, 60));
        p.rect_stroke(rect, 3.0, Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
    } else if response.hovered() && enabled {
        p.rect_filled(rect, 3.0, Color32::from_rgb(54, 54, 54));
    }
    icon(&p, name, rect.shrink(rect.width() * 0.18), if enabled { TEXT } else { WEAK });
    enabled && response.clicked()
}

/// A rounded text button.
fn pill(ui: &mut egui::Ui, rect: Rect, id: &str, label: &str, fill: Color32, enabled: bool) -> bool {
    let response = ui.interact(rect, ui.auto_id_with(("m2d.pill", id)), if enabled { Sense::click() } else { Sense::hover() });
    let fill = if response.hovered() && enabled { fill.gamma_multiply(1.15) } else { fill };
    ui.painter().rect_filled(rect, rect.height() / 2.0, if enabled { fill } else { fill.gamma_multiply(0.6) });
    text(ui.painter(), rect.center(), Align2::CENTER_CENTER, label, 13.0, if enabled { Color32::WHITE } else { WEAK });
    enabled && response.clicked()
}

/// The colour of a layer's swatch and timeline bar.
fn kind_color(kind: Kind) -> Color32 {
    match kind {
        Kind::Shape => Color32::from_rgb(234, 160, 178),
        Kind::Solid => Color32::from_rgb(104, 132, 196),
        Kind::Text => Color32::from_rgb(132, 128, 232),
        Kind::Footage => Color32::from_rgb(170, 120, 80),
        Kind::Comp => Color32::from_rgb(100, 170, 110),
        Kind::Null => Color32::from_rgb(150, 150, 150),
        Kind::Other => Color32::from_rgb(120, 120, 120),
    }
}

/// The whole 2D Motion workspace in `ui`'s room (the window body).
pub(crate) fn show(_app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let full = ui.max_rect();
    ui.allocate_rect(full, Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(full, 0.0, BG);
    let mut st = with_state(&ctx, |s| s.clone());
    let open = st.dialog.is_some();
    let mut actions: Vec<Action> = Vec::new();
    if ctx.input(|i| i.pointer.any_pressed()) {
        st.drag_serial += 1;
    }
    let snap = backend::snapshot();
    let comp = snap.active.as_ref();

    // Playback moves the engine's playhead; frames come from the background renderer as they finish.
    if let Some(c) = comp.filter(|_| st.playing) {
        st.play_time = (st.play_time + f64::from(ctx.input(|i| i.stable_dt).min(0.1))) % c.duration_seconds.max(0.001);
        actions.push(Action::SetTime((st.play_time * c.fps).floor() / c.fps.max(1.0)));
        ctx.request_repaint();
    }
    if !open && !ctx.egui_wants_keyboard_input() && comp.is_some() {
        shortcuts(&ctx, comp, &mut st, &mut actions);
    }

    // ---- layout
    let top = Rect::from_min_size(full.min, vec2(full.width(), 46.0));
    let tools = Rect::from_min_max(top.left_bottom(), Pos2::new(full.left() + 46.0, full.bottom()));
    let tl_height = (full.height() * 0.36).clamp(220.0, 420.0);
    let tl = Rect::from_min_max(Pos2::new(tools.right() + 4.0, full.bottom() - tl_height), full.max - vec2(4.0, 2.0));
    let col_b = Rect::from_min_max(Pos2::new(full.right() - 248.0, top.bottom() + 6.0), Pos2::new(full.right() - 6.0, tl.top() - 6.0));
    let col_a = Rect::from_min_max(Pos2::new(col_b.left() - 238.0, col_b.top()), Pos2::new(col_b.left() - 8.0, col_b.bottom()));
    let centre = Rect::from_min_max(Pos2::new(tools.right() + 8.0, top.bottom() + 6.0), Pos2::new(col_a.left() - 8.0, tl.top() - 6.0));

    // ---- top toolbar: brand, the connected tools, 2D | 3D, composition
    p.line_segment([top.left_bottom(), top.right_bottom()], Stroke::new(1.0, LINE));
    let brand = Rect::from_min_size(top.min + vec2(8.0, 8.0), vec2(32.0, 30.0));
    p.rect_filled(brand, 4.0, HEADER);
    text(&p, brand.center(), Align2::CENTER_CENTER, "LM", 13.0, TEXT);
    let mut x = brand.right() + 16.0;
    let ready = comp.is_some() && !open;
    for (ic, label, tip, w) in [("move", "Select", "Select and move layers", 70.0), ("T", "Text", "Add a text layer", 58.0), ("rect", "Shape", "Add a shape layer", 70.0), ("fill", "Solid", "Add a solid layer", 62.0), ("hand", "", "Pan the viewer", 30.0), ("zoomout", "", "Zoom the viewer out", 30.0), ("zoomin", "", "Zoom the viewer in", 30.0)] {
        let r = Rect::from_min_size(Pos2::new(x, top.top() + 9.0), vec2(w, 28.0));
        let selected = (ic == "move" && st.top_tool == 0) || (ic == "hand" && st.top_tool == 1);
        if icon_button(ui, r, tip, "", tip, selected, ready) {
            match ic {
                "move" => st.top_tool = 0,
                "hand" => st.top_tool = 1,
                "T" => actions.push(Action::Add(Add::Text)),
                "rect" => actions.push(Action::Add(Add::Shape)),
                "fill" => actions.push(Action::Add(Add::Solid)),
                "zoomin" => st.view_zoom = if st.view_zoom == 0 { 100 } else { (st.view_zoom * 2).min(800) },
                "zoomout" => st.view_zoom = if st.view_zoom == 0 { 25 } else { (st.view_zoom / 2).max(12) },
                _ => {}
            }
        }
        let col = if ready { TEXT } else { WEAK };
        let at = if label.is_empty() { r.center() } else { r.left_center() + vec2(13.0, 0.0) };
        icon(&p, ic, Rect::from_center_size(at, vec2(18.0, 18.0)), col);
        if !label.is_empty() {
            text(&p, at + vec2(12.0, 0.0), Align2::LEFT_CENTER, label, 12.5, col);
        }
        x += w + 4.0;
    }
    x += 12.0;
    let sw = Rect::from_min_size(Pos2::new(x, top.top() + 7.0), vec2(182.0, 32.0));
    p.rect_filled(sw, 16.0, FIELD);
    let two = Rect::from_min_size(sw.min + vec2(2.0, 2.0), vec2(104.0, 28.0));
    p.rect_filled(two, 14.0, ACCENT);
    text(&p, two.center(), Align2::CENTER_CENTER, "2D Motion", 13.0, Color32::WHITE);
    let three = Rect::from_min_size(sw.min + vec2(108.0, 2.0), vec2(72.0, 28.0));
    if pill(ui, three, "three", "3D", FIELD, !open) {
        st.mode = Mode::ThreeD;
        st.playing = false;
    }
    x = sw.right() + 14.0;
    let nb = Rect::from_min_size(Pos2::new(x, top.top() + 7.0), vec2(134.0, 32.0));
    if pill(ui, nb, "new_comp", "New composition", HEADER, !open && backend::available()) {
        st.dialog = Some(Form::new(snap.comps.len() + 1));
        with_state(&ctx, |s| s.dialog_error = None);
    }
    x = nb.right() + 8.0;
    for (label, action) in [("Undo", Action::Undo), ("Redo", Action::Redo)] {
        let r = Rect::from_min_size(Pos2::new(x, top.top() + 9.0), vec2(48.0, 28.0));
        if pill(ui, r, label, label, HEADER, ready) {
            actions.push(action);
        }
        x += 52.0;
    }
    if let Some(c) = comp {
        let info = format!("{}  {}\u{d7}{}  {}", c.name, c.width, c.height, c.fps_text());
        text(&p.with_clip_rect(top), Pos2::new(x + 8.0, top.center().y), Align2::LEFT_CENTER, &info, 11.5, WEAK);
    }

    // ---- tool strip (the tools the 2D engine screen cannot use yet stay disabled)
    let names = ["move", "marquee", "lasso", "wand", "crop", "dropper", "slice", "brush", "stamp", "eraser", "fill", "drop", "bucket", "pentip", "T", "rect", "hand", "zoom"];
    let tips = ["Select", "Marquee", "Lasso", "Magic Wand", "Crop", "Eyedropper", "Slice", "Brush", "Stamp", "Eraser", "Solid", "Blur", "Fill", "Pen", "Text", "Shape", "Hand", "Fit to viewer"];
    let room = ((tools.height() - 16.0) / names.len() as f32).clamp(17.0, 30.0);
    for (i, name) in names.iter().enumerate() {
        let r = Rect::from_min_size(tools.min + vec2(9.0, 8.0 + i as f32 * room), vec2(28.0, room.min(28.0)));
        let connected = matches!(*name, "move" | "fill" | "T" | "rect" | "hand" | "zoom");
        let selected = (*name == "move" && st.top_tool == 0) || (*name == "hand" && st.top_tool == 1);
        let tip = if connected { tips[i].to_owned() } else { format!("{} (not connected yet)", tips[i]) };
        if icon_button(ui, r, &format!("tool{i}"), name, &tip, selected, connected && ready) {
            match *name {
                "move" => st.top_tool = 0,
                "hand" => st.top_tool = 1,
                "T" => actions.push(Action::Add(Add::Text)),
                "rect" => actions.push(Action::Add(Add::Shape)),
                "fill" => actions.push(Action::Add(Add::Solid)),
                _ => {
                    st.view_zoom = 0;
                    st.pan = egui::Vec2::ZERO;
                }
            }
        }
    }

    // ---- viewer: the rendered frame with its control bar, or the 2D / 3D cards
    p.rect_filled(centre, 3.0, VIEWER_BG);
    p.rect_stroke(centre, 3.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    if let Some(c) = comp {
        viewer(ui, centre, c, &mut st, &mut actions);
    } else {
        let side = ((centre.width() - 70.0) / 2.0).clamp(60.0, 232.0);
        let card = vec2(side, (side * 1.0).min(centre.height() - 24.0));
        for (i, (title, hint)) in [("2D Motion", "Create a 2D composition"), ("3D Workspace", "Open 3D Motion")].iter().enumerate() {
            let enabled = !open && (i == 1 || backend::available());
            let r = Rect::from_center_size(centre.center() + vec2((i as f32 - 0.5) * (card.x + 30.0), 0.0), card);
            let response = ui.interact(r, ui.auto_id_with(("m2d.card", i)), if enabled { Sense::click() } else { Sense::hover() });
            p.rect_filled(r, 10.0, if response.hovered() && enabled { HEADER } else { PANEL });
            p.rect_stroke(r, 10.0, Stroke::new(1.2, if i == 0 { ACCENT } else { LINE }), egui::StrokeKind::Inside);
            let ic = r.center() - vec2(0.0, card.y * 0.2);
            icon(&p, if i == 0 { "rect" } else { "slice" }, Rect::from_center_size(ic, vec2(card.x * 0.32, card.x * 0.32)), if enabled { TEXT } else { WEAK });
            let label = Rect::from_center_size(r.center() + vec2(0.0, card.y * 0.14), vec2(card.x * 0.6, 30.0));
            p.rect_filled(label, 15.0, if i == 0 { ACCENT } else { HEADER });
            text(&p, label.center(), Align2::CENTER_CENTER, title, 13.0, Color32::WHITE);
            text(&p, label.center() + vec2(0.0, 34.0), Align2::CENTER_CENTER, hint, 11.5, WEAK);
            if enabled && response.clicked() {
                if i == 0 {
                    st.dialog = Some(Form::new(snap.comps.len() + 1));
                    with_state(&ctx, |s| s.dialog_error = None);
                } else {
                    st.mode = Mode::ThreeD;
                }
            }
        }
    }

    panels::show(ui, col_a, col_b, &snap, &mut st, &mut actions);

    let render_text = match backend::status().render_ms {
        Some(ms) => format!("Frame Render Time: {ms:.0}ms"),
        None => "Frame Render Time: \u{2014}".to_owned(),
    };
    timeline::show(ui, tl, comp, &mut st, &render_text, &mut actions);
    if let Some(err) = backend::status().error {
        text(&p, Pos2::new(centre.left() + 10.0, centre.top() + 12.0), Align2::LEFT_CENTER, &err, 11.5, Color32::from_rgb(232, 130, 110));
    }

    if !actions.is_empty() && !open {
        // A newly added layer opens in the timeline.
        let adding = actions.iter().any(|a| matches!(a, Action::Add(_)));
        for action in &actions {
            backend::apply(action);
        }
        if adding && let Some(c) = backend::snapshot().active {
            st.open_layers.extend(c.layers.iter().filter(|l| l.selected).map(|l| l.id));
        }
        // Only an edit needs another pass; playback asks for its own.
        ctx.request_repaint();
    }
    with_state(&ctx, |s| *s = st);
    dialog(&ctx);
}

/// Space plays, Page Up/Down and Home/End move the playhead, Delete removes, F9 eases, Ctrl+Z / Ctrl+Shift+Z undo.
fn shortcuts(ctx: &egui::Context, comp: Option<&CompView>, st: &mut State, actions: &mut Vec<Action>) {
    let Some(c) = comp else { return };
    use egui::{Key, Modifiers};
    let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
    let frame = 1.0 / c.fps.max(1.0);
    if pressed(Modifiers::NONE, Key::Space) {
        st.playing = !st.playing;
        st.play_time = c.time_seconds;
    }
    for (key, to) in [(Key::PageUp, c.time_seconds - frame), (Key::PageDown, c.time_seconds + frame), (Key::Home, 0.0), (Key::End, c.duration_seconds - frame)] {
        if pressed(Modifiers::NONE, key) {
            st.playing = false;
            actions.push(Action::SetTime(to));
        }
    }
    if pressed(Modifiers::NONE, Key::Delete) {
        actions.push(Action::Delete);
    }
    if pressed(Modifiers::NONE, Key::F9) {
        actions.push(Action::Ease("both"));
    }
    // The longer chord first: Ctrl+Z also matches while Shift is held.
    if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) {
        actions.push(Action::Redo);
    } else if pressed(Modifiers::COMMAND, Key::Z) {
        actions.push(Action::Undo);
    }
}

/// The frame of the active composition and the bar under it: magnification, resolution, transport and time.
fn viewer(ui: &mut egui::Ui, centre: Rect, c: &CompView, st: &mut State, actions: &mut Vec<Action>) {
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();
    let bar = Rect::from_min_max(Pos2::new(centre.left(), centre.bottom() - 32.0), centre.max);
    let area = Rect::from_min_max(centre.min + vec2(1.0, 1.0), Pos2::new(centre.right() - 1.0, bar.top()));
    let avail = area.shrink(18.0);
    if avail.width() > 8.0 && avail.height() > 8.0 && c.width > 0 && c.height > 0 {
        let fit = (avail.width() / c.width as f32).min(avail.height() / c.height as f32);
        let scale = if st.view_zoom == 0 { fit } else { st.view_zoom as f32 / 100.0 / ctx.pixels_per_point() };
        let size = vec2(c.width as f32 * scale, c.height as f32 * scale);
        let response = ui.interact(area, ui.auto_id_with("m2d.viewer"), Sense::click_and_drag());
        if st.top_tool == 1 && response.dragged() {
            st.pan += response.drag_delta();
        }
        if st.view_zoom == 0 {
            st.pan = egui::Vec2::ZERO;
        }
        let frame_rect = Rect::from_center_size(area.center() + st.pan, size);
        // Rendered at the size it is shown (rounded up, so a small resize does not render again).
        let shown = size.x.max(size.y) * ctx.pixels_per_point() / st.resolution.max(1) as f32;
        let max_side = ((shown / 128.0).ceil() * 128.0).clamp(128.0, 2048.0) as u32;
        let vp = p.with_clip_rect(area);
        vp.rect_filled(frame_rect, 0.0, Color32::BLACK);
        if let Some((tex, _)) = backend::frame(&ctx, c.id, max_side) {
            vp.image(tex, frame_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
    }
    p.line_segment([bar.left_top(), bar.right_top()], Stroke::new(1.0, LINE));
    let mut x = bar.left() + 8.0;
    let combo = |ui: &mut egui::Ui, x: f32, id: &str, value: &mut u32, choices: &[(u32, &str)]| {
        let selected = choices.iter().find(|c| c.0 == *value).map_or_else(|| format!("{value}%"), |c| c.1.to_owned());
        ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(x, bar.top() + 6.0), vec2(76.0, 22.0))), |ui| {
            egui::ComboBox::from_id_salt(id).width(68.0).selected_text(selected).show_ui(ui, |ui| {
                for (v, label) in choices {
                    ui.selectable_value(value, *v, *label);
                }
            });
        });
    };
    combo(ui, x, "m2d.viewzoom", &mut st.view_zoom, &[(0, "Fit"), (25, "25%"), (50, "50%"), (100, "100%"), (200, "200%")]);
    x += 82.0;
    combo(ui, x, "m2d.resolution", &mut st.resolution, &[(1, "Full"), (2, "Half"), (4, "Quarter")]);
    x += 90.0;
    let frame = 1.0 / c.fps.max(1.0);
    let last = (c.duration_seconds - frame).max(0.0);
    for (ic, tip, to) in [("first", "First frame", Some(0.0)), ("prev", "Previous frame", Some(c.time_seconds - frame)), ("play", "Play / pause (Space)", None), ("next", "Next frame", Some(c.time_seconds + frame)), ("last", "Last frame", Some(last))] {
        let r = Rect::from_min_size(Pos2::new(x, bar.top() + 4.0), vec2(24.0, 24.0));
        let name = match (ic, st.playing) {
            ("play", true) => "",
            ("play", false) => "tri_right",
            _ => ic,
        };
        if icon_button(ui, r, ic, name, tip, false, true) {
            match to {
                Some(to) => {
                    st.playing = false;
                    actions.push(Action::SetTime(to));
                }
                None => {
                    st.playing = !st.playing;
                    st.play_time = c.time_seconds;
                }
            }
        }
        if ic == "play" && st.playing {
            for dx in [-3.0, 3.0] {
                p.line_segment([r.center() + vec2(dx, -5.0), r.center() + vec2(dx, 5.0)], Stroke::new(2.5, TEXT));
            }
        }
        x += 26.0;
    }
    if x + 90.0 < bar.right() {
        let code = Rect::from_min_size(Pos2::new(x + 8.0, bar.top() + 5.0), vec2(88.0, 22.0));
        p.rect_filled(code, 3.0, FIELD);
        text(&p, code.center(), Align2::CENTER_CENTER, &timeline::timecode(c.time_seconds, c.fps), 11.5, TEXT);
    }
}

/// The Create New 2D Motion Composition dialog, while it is open.
fn dialog(ctx: &egui::Context) {
    let Some(mut form) = with_state(ctx, |s| s.dialog.clone()) else { return };
    let before = form.clone();
    let mut done: Option<bool> = None;
    let problem = form.check().err();
    let engine_error = with_state(ctx, |s| s.dialog_error.clone());
    let frame = egui::Frame::NONE.fill(Color32::from_rgb(44, 44, 44)).corner_radius(6.0).stroke(Stroke::new(1.0, Color32::from_rgb(70, 70, 70)));
    egui::Window::new("Create New 2D Motion Composition")
        .id(Id::new("labsgraphics.motion.2d.dialog"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(frame)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(450.0, 452.0), Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(Rect::from_min_size(rect.min, vec2(rect.width(), 34.0)), 6.0, Color32::from_rgb(38, 38, 38));
            text(&p, rect.min + vec2(rect.width() / 2.0, 17.0), Align2::CENTER_CENTER, "Create New 2D Motion Composition", 15.0, TEXT);
            // orientation tiles
            for (i, label) in ["16:9 Landscape", "9:16 Portrait"].iter().enumerate() {
                let portrait = i == 1;
                let t = Rect::from_min_size(rect.min + vec2(37.0 + i as f32 * 198.0, 44.0), vec2(178.0, 150.0));
                let selected = form.portrait == portrait;
                let r = ui.interact(t, ui.auto_id_with(("m2d.tile", i)), Sense::click());
                p.rect_filled(t, 4.0, if selected { Color32::from_rgb(40, 66, 82) } else if r.hovered() { Color32::from_rgb(44, 44, 44) } else { Color32::from_rgb(38, 38, 38) });
                if selected {
                    p.rect_stroke(t, 4.0, Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
                }
                let col = if selected { Color32::from_rgb(220, 226, 230) } else { Color32::from_rgb(190, 190, 190) };
                let st = Stroke::new(3.0, col);
                let c = t.center() - vec2(0.0, 14.0);
                if portrait {
                    let ph = Rect::from_center_size(c, vec2(46.0, 78.0));
                    p.rect_stroke(ph, 6.0, st, egui::StrokeKind::Middle);
                    p.circle_filled(ph.center_bottom() - vec2(0.0, 8.0), 3.0, col);
                } else {
                    let m = Rect::from_center_size(c - vec2(0.0, 6.0), vec2(96.0, 62.0));
                    p.rect_stroke(m, 5.0, st, egui::StrokeKind::Middle);
                    p.line_segment([m.center_bottom() + vec2(0.0, 2.0), m.center_bottom() + vec2(0.0, 12.0)], st);
                    p.line_segment([m.center_bottom() + vec2(-14.0, 12.0), m.center_bottom() + vec2(14.0, 12.0)], st);
                    p.rect_filled(Rect::from_min_size(m.right_bottom() - vec2(26.0, 22.0), vec2(20.0, 16.0)), 2.0, col);
                }
                text(&p, t.center_bottom() - vec2(0.0, 18.0), Align2::CENTER_CENTER, label, 14.0, TEXT);
                if r.clicked() {
                    form.orient(portrait);
                }
            }
            p.line_segment([rect.min + vec2(0.0, 206.0), rect.min + vec2(rect.width(), 206.0)], Stroke::new(1.0, Color32::from_rgb(70, 70, 70)));
            text(&p, rect.min + vec2(16.0, 228.0), Align2::LEFT_CENTER, "Composition Settings", 15.0, TEXT);
            let lx = rect.left() + 150.0;
            let fx = rect.left() + 160.0;
            let mut y = rect.top() + 252.0;
            let row = |p: &Painter, y: f32, label: &str| text(p, Pos2::new(lx, y + 11.0), Align2::RIGHT_CENTER, label, 12.5, WEAK);
            row(&p, y, "Composition Name");
            ui.put(Rect::from_min_size(Pos2::new(fx, y), vec2(272.0, 22.0)), egui::TextEdit::singleline(&mut form.name));
            y += 32.0;
            row(&p, y, "Width");
            ui.put(Rect::from_min_size(Pos2::new(fx, y), vec2(82.0, 22.0)), egui::DragValue::new(&mut form.width).range(MIN_SIDE..=MAX_SIDE));
            text(&p, Pos2::new(fx + 94.0, y + 11.0), Align2::CENTER_CENTER, "x", 12.5, WEAK);
            text(&p, Pos2::new(fx + 112.0, y + 11.0), Align2::LEFT_CENTER, "Height", 12.5, WEAK);
            ui.put(Rect::from_min_size(Pos2::new(fx + 164.0, y), vec2(82.0, 22.0)), egui::DragValue::new(&mut form.height).range(MIN_SIDE..=MAX_SIDE));
            y += 32.0;
            row(&p, y, "Frame Rate (fps)");
            ui.put(Rect::from_min_size(Pos2::new(fx, y), vec2(82.0, 22.0)), |ui: &mut egui::Ui| {
                egui::ComboBox::from_id_salt("labsgraphics.motion.2d.fps")
                    .width(70.0)
                    .selected_text(form.fps.to_string())
                    .show_ui(ui, |ui| {
                        for fps in FPS_CHOICES {
                            ui.selectable_value(&mut form.fps, fps, fps.to_string());
                        }
                    })
                    .response
            });
            text(&p, Pos2::new(fx + 94.0, y + 11.0), Align2::LEFT_CENTER, "Dimensions (px)", 12.5, WEAK);
            y += 32.0;
            row(&p, y, "Start Time");
            ui.put(Rect::from_min_size(Pos2::new(fx, y), vec2(110.0, 22.0)), egui::TextEdit::singleline(&mut form.start));
            y += 32.0;
            row(&p, y, "Duration (seconds)");
            ui.put(Rect::from_min_size(Pos2::new(fx, y), vec2(110.0, 22.0)), egui::TextEdit::singleline(&mut form.duration));
            text(&p, Pos2::new(fx + 122.0, y + 11.0), Align2::LEFT_CENTER, "(hh:mm:ss:ff", 12.5, WEAK);
            y += 32.0;
            row(&p, y, "Background Color");
            ui.put(Rect::from_min_size(Pos2::new(fx, y), vec2(60.0, 22.0)), |ui: &mut egui::Ui| egui::color_picker::color_edit_button_srgba(ui, &mut form.background, egui::color_picker::Alpha::Opaque));
            let web = (!backend::available()).then(|| "2D Motion's engine is not part of the web build.".to_owned());
            if let Some(msg) = problem.as_ref().or(engine_error.as_ref()).or(web.as_ref()) {
                text(&p, Pos2::new(rect.left() + 16.0, rect.bottom() - 52.0), Align2::LEFT_CENTER, msg, 11.5, Color32::from_rgb(232, 130, 110));
            }
            p.line_segment([rect.left_bottom() + vec2(0.0, -44.0), rect.right_bottom() + vec2(0.0, -44.0)], Stroke::new(1.0, Color32::from_rgb(70, 70, 70)));
            let cancel = Rect::from_min_size(rect.right_bottom() - vec2(266.0, 36.0), vec2(96.0, 28.0));
            let create = Rect::from_min_size(rect.right_bottom() - vec2(158.0, 36.0), vec2(142.0, 28.0));
            if pill(ui, cancel, "cancel", "Cancel", Color32::from_rgb(92, 92, 92), true) {
                done = Some(false);
            }
            if pill(ui, create, "create", "Create Comp", ACCENT, problem.is_none() && backend::available()) {
                done = Some(true);
            }
        });
    match done {
        Some(true) => match form.spec().ok_or_else(|| "Check the composition settings.".to_owned()).and_then(|spec| backend::create(&spec)) {
            Ok(()) => with_state(ctx, |s| {
                s.dialog = None;
                s.dialog_error = None;
                s.scroll = 0.0;
            }),
            Err(message) => with_state(ctx, |s| {
                s.dialog = Some(form.clone());
                s.dialog_error = Some(message);
            }),
        },
        Some(false) => with_state(ctx, |s| {
            s.dialog = None;
            s.dialog_error = None;
        }),
        None => {
            if form != before {
                with_state(ctx, |s| {
                    s.dialog = Some(form.clone());
                    s.dialog_error = None;
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timecode_round_trips() {
        assert_eq!(parse_timecode("00:00:10:00", 60), Some(600));
        assert_eq!(parse_timecode("00:01:00:30", 60), Some(3630));
        assert_eq!(parse_timecode("00:00:00:60", 60), None);
        assert_eq!(parse_timecode("0:0:10", 60), None);
        assert_eq!(parse_timecode("aa:00:00:00", 60), None);
        assert_eq!(parse_timecode("00:60:00:00", 30), None);
    }

    #[test]
    fn form_defaults_match_the_reference() {
        let form = Form::new(1);
        assert!(form.check().is_ok());
        assert_eq!((form.name.as_str(), form.width, form.height, form.fps, form.start.as_str(), form.duration.as_str()), ("2D_Motion_01", 1920, 1080, 60, "00:00:00:00", "00:00:10:00"));
        assert_eq!(form.background, Color32::BLACK, "new compositions default to a black background");
    }

    #[test]
    fn orientation_sets_standard_sizes() {
        let mut form = Form::new(1);
        form.orient(true);
        assert_eq!((form.width, form.height), (1080, 1920));
        form.orient(false);
        assert_eq!((form.width, form.height), (1920, 1080));
    }

    #[test]
    fn bad_forms_are_refused() {
        let mut form = Form::new(1);
        form.name = "  ".to_owned();
        assert!(form.check().is_err());
        let mut form = Form::new(1);
        form.duration = "00:00:00:00".to_owned();
        assert!(form.check().is_err());
        let mut form = Form::new(1);
        form.width = 4;
        assert!(form.check().is_err());
        let mut form = Form::new(1);
        form.duration = "99:00:00:00".to_owned();
        assert!(form.check().is_err());
    }

    #[test]
    fn the_shell_starts_empty() {
        let state = State::default();
        assert!(state.dialog.is_none() && state.mode == Mode::TwoD);
    }

    #[test]
    fn a_valid_form_becomes_an_engine_spec() {
        let mut form = Form::new(3);
        form.name = "  Promo  ".to_owned();
        form.fps = 25;
        form.start = "00:00:01:05".to_owned();
        form.duration = "00:00:04:00".to_owned();
        form.background = Color32::from_rgb(10, 20, 30);
        let spec = form.spec().expect("valid");
        assert_eq!((spec.name.as_str(), spec.width, spec.height, spec.fps, spec.start.as_str()), ("Promo", 1920, 1080, 25, "00:00:01:05"));
        assert_eq!((spec.duration_frames, spec.background), (100, [10, 20, 30]));
        form.duration = "00:00:00:00".to_owned();
        assert!(form.spec().is_none(), "an invalid form makes no spec");
    }

    #[test]
    fn a_composition_shows_its_frame_rate_plainly() {
        let comp = |fps| CompView { id: 1, name: "C".to_owned(), width: 4, height: 4, fps, start_code: String::new(), duration_code: String::new(), duration_seconds: 1.0, time_seconds: 0.0, layers: Vec::new() };
        assert_eq!(comp(30.0).fps_text(), "30 fps");
        assert_eq!(comp(29.97).fps_text(), "29.97 fps");
    }

    #[cfg(not(target_arch = "wasm32"))]
    mod engine {
        use super::*;

        fn spec(name: &str) -> Spec {
            Spec { name: name.to_owned(), width: 160, height: 90, fps: 30, start: "00:00:00:00".to_owned(), duration_frames: 60, background: [0, 0, 0] }
        }

        #[test]
        fn create_comp_makes_a_real_composition_with_the_dialogs_settings() {
            assert!(backend::snapshot().active.is_none() && backend::snapshot().comps.is_empty());
            backend::create(&Spec { start: "00:00:01:00".to_owned(), background: [255, 0, 0], ..spec("Promo") }).expect("create");
            let snap = backend::snapshot();
            let c = snap.active.expect("active");
            assert_eq!((c.name.as_str(), c.width, c.height, c.start_code.as_str(), c.duration_code.as_str()), ("Promo", 160, 90, "00:00:01:00", "00:00:02:00"));
            assert_eq!(c.fps_text(), "30 fps");
            assert!(c.layers.is_empty(), "a new composition has no layers: the panel shows its empty state");
            assert_eq!(snap.comps.len(), 1);
        }

        #[test]
        fn a_refused_composition_is_an_error_message_and_creates_nothing() {
            let err = backend::create(&Spec { width: 2, ..spec("Bad") }).expect_err("too small");
            assert!(err.contains("px"), "{err}");
            assert!(backend::create(&Spec { name: " ".to_owned(), ..spec("x") }).is_err());
            assert!(backend::snapshot().comps.is_empty());
        }

        #[test]
        fn the_frame_is_the_engines_render_and_is_uploaded_only_when_it_changes() {
            let ctx = egui::Context::default();
            backend::create(&Spec { background: [255, 255, 255], ..spec("A") }).expect("create");
            let id = backend::snapshot().active.expect("active").id;
            assert!(backend::frame(&ctx, id, 160).is_none(), "the first call starts the render and does not wait for it");
            let (tex, size) = backend::frame_settled(&ctx, id, 160).expect("frame");
            assert_eq!(size, [160, 90]);
            assert_eq!(backend::uploads(), 1);
            // Asked again with nothing changed: the same texture, no new upload.
            assert_eq!(backend::frame(&ctx, id, 160).map(|f| f.0), Some(tex));
            assert_eq!(backend::uploads(), 1);
            // A different size, or an edit, uploads again.
            backend::frame_settled(&ctx, id, 80).expect("smaller");
            assert_eq!(backend::uploads(), 2);
            backend::engine_mut(|e| e.add_solid("Red", "#ff0000")).expect("engine").expect("solid");
            backend::frame_settled(&ctx, id, 80).expect("edited");
            assert_eq!(backend::uploads(), 3);
            assert_eq!(backend::snapshot().active.expect("active").layers.len(), 1, "the layer shows in Layers & Assets");
            assert!(backend::status().render_ms.is_some());
        }

        #[test]
        fn while_a_new_frame_renders_the_screen_keeps_showing_the_previous_one() {
            let ctx = egui::Context::default();
            backend::create(&spec("A")).expect("create");
            let id = backend::snapshot().active.expect("active").id;
            let (tex, _) = backend::frame_settled(&ctx, id, 160).expect("frame");
            assert_eq!(backend::uploads(), 1);
            // An edit starts a background render. The call returns at once with the picture already on screen.
            backend::engine_mut(|e| e.add_solid("Red", "#ff0000")).expect("engine").expect("solid");
            assert_eq!(backend::frame(&ctx, id, 160).map(|f| f.0), Some(tex), "the previous frame, not a blank one");
            assert_eq!(backend::uploads(), 1, "nothing was uploaded for it");
            // When the render is done the new picture replaces it.
            assert!(backend::frame_settled(&ctx, id, 160).is_some());
            assert_eq!(backend::uploads(), 2);
        }

        #[test]
        fn a_render_error_is_reported_without_a_panic_and_not_retried() {
            let ctx = egui::Context::default();
            backend::create(&spec("A")).expect("create");
            assert!(backend::frame(&ctx, 9999, 160).is_none(), "no such composition");
            assert!(backend::status().error.is_some());
            assert!(backend::frame(&ctx, 9999, 160).is_none(), "the failed render is not retried every frame");
        }

        #[test]
        fn selecting_a_composition_makes_it_active_and_a_bad_id_is_an_error() {
            backend::create(&spec("A")).expect("a");
            backend::create(&spec("B")).expect("b");
            let snap = backend::snapshot();
            let (a, b) = (snap.comps[0].0, snap.comps[1].0);
            assert_eq!(snap.active.map(|c| c.id), Some(b));
            backend::select(a);
            assert_eq!(backend::snapshot().active.map(|c| c.id), Some(a));
            backend::select(424_242);
            assert!(backend::status().error.is_some());
            assert_eq!(backend::snapshot().active.map(|c| c.id), Some(a), "a refused selection changes nothing");
        }
    }
}
