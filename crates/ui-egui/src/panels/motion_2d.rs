//! Motion's 2D workspace (Stage 2, UI only): the dark 2D Motion interface after the approved reference screenshots.
//!
//! Opening 2D Motion shows the whole workspace with a blank viewer and an empty timeline; no composition exists until the
//! person makes one. New Composition opens the Create New 2D Motion Composition dialog (Landscape 16:9 or Portrait 9:16,
//! name, width, height, frame rate, start time, duration, background colour). Cancel closes it; Create Comp adds the
//! composition and shows it (viewer sized to its aspect, background colour, timeline ruler from its frame rate and duration).
//!
//! There is no 2D engine yet: no layers, effects, keyframes or playback exist, so those panels show their empty states
//! and their controls are disabled. 3D Motion (Stages 9A/9B) is untouched; the 2D | 3D switch changes which one the Motion
//! workspace shows.

use egui::{Align2, Color32, FontId, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, vec2};

mod project;

use luigi_motion2d::project::{ItemId, Project};

use self::project::{CompSpec, CompView};
use super::LabsGraphicsApp;

const FPS_CHOICES: [u32; 5] = [24, 25, 30, 50, 60];
const MAX_SIDE: u32 = 8192;
const MIN_SIDE: u32 = 16;
const MAX_SECONDS: u32 = 3600;

const BG: Color32 = Color32::from_rgb(27, 27, 27);
const PANEL: Color32 = Color32::from_rgb(36, 36, 36);
const HEADER: Color32 = Color32::from_rgb(44, 44, 44);
const FIELD: Color32 = Color32::from_rgb(26, 26, 26);
const LINE: Color32 = Color32::from_rgb(62, 62, 62);
const TEXT: Color32 = Color32::from_rgb(214, 214, 214);
const WEAK: Color32 = Color32::from_rgb(128, 128, 128);
const ACCENT: Color32 = Color32::from_rgb(30, 150, 205);
const PASTEBOARD: Color32 = Color32::from_rgb(112, 112, 112);

/// 3D Motion is shown as "Coming Soon" in the 2D screen (the reference). The 3D engine code is untouched; set this to
/// `false` to make the pill switch to it again.
const THREE_D_COMING_SOON: bool = true;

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
            background: Color32::from_rgb(255, 255, 255),
        }
    }

    fn orient(&mut self, portrait: bool) {
        self.portrait = portrait;
        // The choice sets the standard size of the format.
        let (w, h) = if portrait { (1080, 1920) } else { (1920, 1080) };
        self.width = w;
        self.height = h;
    }

    /// The composition this form describes, or what is wrong with it.
    fn build(&self) -> Result<CompSpec, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Enter a composition name.".to_owned());
        }
        if !(MIN_SIDE..=MAX_SIDE).contains(&self.width) || !(MIN_SIDE..=MAX_SIDE).contains(&self.height) {
            return Err(format!("Width and height must be {MIN_SIDE} to {MAX_SIDE} px."));
        }
        let start = parse_timecode(&self.start, self.fps).ok_or("Start time must be hh:mm:ss:ff.")?;
        let duration = parse_timecode(&self.duration, self.fps).ok_or("Duration must be hh:mm:ss:ff.")?;
        if duration == 0 {
            return Err("Duration must be longer than zero.".to_owned());
        }
        if duration > MAX_SECONDS * self.fps {
            return Err(format!("Duration can be at most {MAX_SECONDS} seconds."));
        }
        Ok(CompSpec { name: name.to_owned(), width: self.width, height: self.height, fps: self.fps, start_frames: start, duration_frames: duration, background: [self.background.r(), self.background.g(), self.background.b()] })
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
    /// The composition shown, an item of the project (`with_project`).
    current: Option<ItemId>,
    dialog: Option<Form>,
    tool: usize,
    top_tool: usize,
    /// Why the engine refused the last Create Comp, shown in the dialog.
    error: Option<String>,
    search: String,
    tree_open: [bool; 2],
}

impl Default for State {
    fn default() -> Self {
        Self { mode: Mode::TwoD, current: None, dialog: None, tool: 0, top_tool: 0, error: None, search: String::new(), tree_open: [true, true] }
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

fn project_id() -> Id {
    Id::new("labsgraphics.motion.2d.project")
}

/// The 2D Motion project: the real `motion2d` project model, empty until Create Comp adds a composition. Kept in the
/// window's memory for now; saving and opening come with a later stage.
fn with_project<R>(ctx: &egui::Context, f: impl FnOnce(&mut Project) -> R) -> R {
    ctx.data_mut(|data| f(data.get_temp_mut_or_insert_with(project_id(), Project::default)))
}

/// The composition the workspace shows, read from the project.
fn current_view(ctx: &egui::Context, current: Option<ItemId>) -> Option<CompView> {
    let id = current?;
    with_project(ctx, |project| project::read(project, id))
}

/// The id of the composition the workspace shows, if one was created.
#[allow(dead_code)]
pub(crate) fn current_comp(ctx: &egui::Context) -> Option<ItemId> {
    with_state(ctx, |s| s.current)
}

fn next_form(ctx: &egui::Context) -> Form {
    Form::new(with_project(ctx, |project| project::comp_count(project)) + 1)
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

fn panel(ui: &egui::Ui, rect: Rect, title: &str, focused: bool) -> Rect {
    let p = ui.painter();
    p.rect_filled(rect, 3.0, PANEL);
    p.rect_stroke(rect, 3.0, Stroke::new(1.0, if focused { ACCENT } else { LINE }), egui::StrokeKind::Inside);
    text(p, rect.left_top() + vec2(10.0, 17.0), Align2::LEFT_CENTER, title, 15.0, TEXT);
    icon(p, "menu", Rect::from_center_size(rect.right_top() + vec2(-14.0, 17.0), vec2(14.0, 14.0)), WEAK);
    Rect::from_min_max(rect.min + vec2(0.0, 34.0), rect.max)
}

fn field(p: &Painter, rect: Rect, label: &str) {
    text(p, rect.left_center() - vec2(label_w(label), 0.0), Align2::LEFT_CENTER, label, 12.0, WEAK);
    p.rect_filled(rect, 2.0, FIELD);
}

fn label_w(label: &str) -> f32 {
    if label.len() > 1 { 18.0 } else { 16.0 }
}

/// The whole 2D Motion workspace in `ui`'s room (the window body).
pub(crate) fn show(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let full = ui.max_rect();
    ui.allocate_rect(full, Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(full, 0.0, BG);
    let mut st = with_state(&ctx, |s| s.clone());
    let open = st.dialog.is_some();

    // ---- layout
    let top = Rect::from_min_size(full.min, vec2(full.width(), 46.0));
    let tools = Rect::from_min_max(top.left_bottom(), Pos2::new(full.left() + 56.0, full.bottom()));
    let tl = Rect::from_min_max(Pos2::new(tools.right() + 4.0, full.bottom() - 214.0), full.max - vec2(4.0, 2.0));
    let col_b = Rect::from_min_max(Pos2::new(full.right() - 262.0, top.bottom() + 8.0), Pos2::new(full.right() - 8.0, tl.top() - 8.0));
    let col_a = Rect::from_min_max(Pos2::new(col_b.left() - 234.0, col_b.top()), Pos2::new(col_b.left() - 10.0, col_b.bottom()));
    let viewer = Rect::from_min_max(Pos2::new(tools.right() + 18.0, top.bottom() + 16.0), Pos2::new(col_a.left() - 18.0, tl.top() - 14.0));

    // ---- top toolbar
    p.line_segment([top.left_bottom(), top.right_bottom()], Stroke::new(1.0, LINE));
    let mut x = top.left() + 18.0;
    let cell = |x: f32| Rect::from_min_size(Pos2::new(x, top.top() + 9.0), vec2(30.0, 28.0));
    let _ = icon_button(ui, cell(x), "home", "home", "Home", false, true);
    x += 36.0;
    let vbox = Rect::from_min_size(Pos2::new(x, top.top() + 7.0), vec2(36.0, 32.0));
    p.rect_filled(vbox, 3.0, Color32::from_rgb(20, 20, 20));
    text(&p, vbox.center(), Align2::CENTER_CENTER, "V", 17.0, TEXT);
    x += 50.0;
    let items: [(&str, &str, &str, f32); 6] = [("move", "Select", "Select", 78.0), ("pen", "Pen", "Pen", 64.0), ("textsel", "Text", "Text", 64.0), ("T", "", "Type", 36.0), ("hand", "", "Hand", 36.0), ("zoomin", "", "Zoom In", 36.0)];
    for (i, (ic, label, tip, w)) in items.iter().enumerate() {
        let r = Rect::from_min_size(Pos2::new(x, top.top() + 9.0), vec2(*w, 28.0));
        let hit = Rect::from_min_size(r.min, vec2(26.0, 28.0));
        let enabled = i < 5;
        if icon_button(ui, hit, &format!("top{i}"), ic, tip, st.top_tool == i, enabled) {
            st.top_tool = i;
        }
        if !label.is_empty() {
            text(&p, Pos2::new(hit.right() + 4.0, r.center().y), Align2::LEFT_CENTER, label, 14.0, TEXT);
        }
        x += *w + 4.0;
    }
    let _ = icon_button(ui, Rect::from_min_size(Pos2::new(x, top.top() + 9.0), vec2(28.0, 28.0)), "zout", "zoomout", "Zoom Out (needs the 2D engine)", false, false);
    x += 56.0;
    // 2D Motion (active) | 3D Coming Soon
    let sw = Rect::from_min_size(Pos2::new(x, top.top() + 7.0), vec2(244.0, 32.0));
    p.rect_filled(sw, 16.0, Color32::from_rgb(40, 40, 40));
    let two = Rect::from_min_size(sw.min + vec2(2.0, 2.0), vec2(112.0, 28.0));
    p.rect_filled(two, 14.0, ACCENT);
    text(&p, two.center(), Align2::CENTER_CENTER, "2D Motion", 14.0, Color32::WHITE);
    let three = Rect::from_min_size(sw.min + vec2(118.0, 2.0), vec2(124.0, 28.0));
    let r3 = ui.interact(three, ui.auto_id_with("m2d.three"), if THREE_D_COMING_SOON { Sense::hover() } else { Sense::click() });
    text(&p, three.center(), Align2::CENTER_CENTER, "3D \u{2022} Coming Soon", 13.0, if THREE_D_COMING_SOON { WEAK } else { TEXT });
    if !THREE_D_COMING_SOON && r3.clicked() {
        st.mode = Mode::ThreeD;
    }
    x = sw.right() + 14.0;
    let nb = Rect::from_min_size(Pos2::new(x, top.top() + 7.0), vec2(142.0, 32.0));
    if pill(ui, nb, "new_comp", "New composition", Color32::from_rgb(14, 14, 14), !open) {
        st.dialog = Some(next_form(&ctx));
        st.error = None;
    }
    let comp = current_view(&ctx, st.current);
    if let Some(c) = &comp {
        text(&p, Pos2::new(nb.right() + 14.0, top.center().y), Align2::LEFT_CENTER, &format!("[Comp: {}]  {}\u{d7}{}  {} fps", c.name, c.width, c.height, c.fps_text()), 12.0, WEAK);
    }

    // ---- tool strip
    let names = ["move", "marquee", "lasso", "wand", "crop", "dropper", "slice", "brush", "stamp", "eraser", "fill", "drop", "bucket", "pentip", "T", "rect", "hand", "zoom"];
    let tips = ["Move", "Marquee", "Lasso", "Magic Wand", "Crop", "Eyedropper", "Slice", "Brush", "Stamp", "Eraser", "Gradient", "Blur", "Fill", "Pen", "Type", "Shape", "Hand", "Zoom"];
    let room = ((tools.height() - 110.0) / 18.0).clamp(18.0, 27.0);
    for (i, name) in names.iter().enumerate() {
        let r = Rect::from_min_size(tools.min + vec2(14.0, 12.0 + i as f32 * room), vec2(28.0, room.min(26.0)));
        if icon_button(ui, r, &format!("tool{i}"), name, tips[i], st.tool == i, true) {
            st.tool = i;
        }
    }
    let sw0 = Pos2::new(tools.left() + 18.0, tools.bottom() - 74.0);
    p.rect_stroke(Rect::from_min_size(sw0 + vec2(10.0, 10.0), vec2(18.0, 18.0)), 1.0, Stroke::new(1.0, TEXT), egui::StrokeKind::Middle);
    p.rect_filled(Rect::from_min_size(sw0, vec2(18.0, 18.0)), 1.0, Color32::from_rgb(20, 20, 20));
    p.rect_stroke(Rect::from_min_size(sw0, vec2(18.0, 18.0)), 1.0, Stroke::new(1.0, TEXT), egui::StrokeKind::Middle);
    icon(&p, "mask", Rect::from_center_size(Pos2::new(tools.center().x, tools.bottom() - 22.0), vec2(22.0, 22.0)), WEAK);

    // ---- viewer: a blank pasteboard until a composition exists
    p.rect_filled(viewer, 0.0, PASTEBOARD);
    if let Some(c) = &comp {
        let area = viewer.shrink(22.0);
        let aspect = c.width as f32 / c.height as f32;
        let size = if area.width() / area.height() > aspect { vec2(area.height() * aspect, area.height()) } else { vec2(area.width(), area.width() / aspect) };
        let r = Rect::from_center_size(area.center(), size);
        p.rect_filled(r, 0.0, c.background);
    }

    // ---- right column A: Effects & Presets, Properties
    let ha = (col_a.height() * 0.54).round();
    let eff = Rect::from_min_size(col_a.min, vec2(col_a.width(), ha));
    let props = Rect::from_min_max(Pos2::new(col_a.left(), eff.bottom() + 10.0), col_a.max);
    let body = panel(ui, eff, "Effects & Presets", true);
    let sb = Rect::from_min_size(body.min + vec2(8.0, 2.0), vec2(body.width() - 24.0, 22.0));
    p.rect_filled(sb, 2.0, FIELD);
    icon(&p, "search", Rect::from_center_size(sb.left_center() + vec2(12.0, 0.0), vec2(14.0, 14.0)), WEAK);
    let edit = Rect::from_min_max(sb.min + vec2(24.0, 0.0), sb.max);
    ui.put(edit, egui::TextEdit::singleline(&mut st.search).hint_text("Search presets"));
    let needle = st.search.trim().to_lowercase();
    let mut row = body.min + vec2(0.0, 36.0);
    let line = 18.0;
    let tree: [(&str, usize); 8] = [("Animation Presets", 0), ("Text", 1), ("3D Text", 2), ("Animate In", 2), ("Animate Out", 2), ("Blurs", 2), ("Clears", 2), ("Headlines", 2)];
    for (i, (name, depth)) in tree.iter().enumerate() {
        let hide = (i >= 1 && !st.tree_open[0]) || (i >= 2 && !st.tree_open[1]);
        let leaf = *depth == 2;
        if hide || (!needle.is_empty() && (!leaf || !name.to_lowercase().contains(&needle))) {
            continue;
        }
        if row.y + line > eff.bottom() - 4.0 {
            break;
        }
        let rr = Rect::from_min_size(Pos2::new(body.left() + 6.0, row.y - line / 2.0), vec2(body.width() - 22.0, line));
        let ix = body.left() + 14.0 + *depth as f32 * 14.0;
        if *depth < 2 && needle.is_empty() {
            let open_now = st.tree_open[*depth];
            if ui.interact(rr, ui.auto_id_with(("m2d.tree", i)), Sense::click()).clicked() {
                st.tree_open[*depth] = !open_now;
            }
            icon(&p, if open_now { "tri_down" } else { "tri_right" }, Rect::from_center_size(Pos2::new(ix, row.y), vec2(10.0, 10.0)), TEXT);
        } else if leaf {
            icon(&p, "tri_right", Rect::from_center_size(Pos2::new(ix, row.y), vec2(10.0, 10.0)), WEAK);
        }
        let fx = ix + 14.0;
        if *depth > 0 {
            icon(&p, "folder", Rect::from_center_size(Pos2::new(fx, row.y), vec2(14.0, 14.0)), Color32::from_rgb(150, 150, 150));
        }
        text(&p, Pos2::new(fx + if *depth > 0 { 12.0 } else { -4.0 }, row.y), Align2::LEFT_CENTER, name, 12.0, if *depth == 0 { TEXT } else { Color32::from_rgb(190, 190, 190) });
        row.y += line;
    }
    let body = panel(ui, props, "Properties: None", false);
    text(&p, body.center(), Align2::CENTER_CENTER, "Select a layer", 12.0, WEAK);

    // ---- right column B: Transform & Keyframes, Layers & Assets
    let hb = 178.0_f32.min(col_b.height() * 0.5);
    let tr = Rect::from_min_size(col_b.min, vec2(col_b.width(), hb));
    let ly = Rect::from_min_max(Pos2::new(col_b.left(), tr.bottom() + 10.0), col_b.max);
    let body = panel(ui, tr, "Transform & Keyframes", false);
    let fw = (body.width() - 20.0) / 2.0 - 30.0;
    let rows: [(&str, &str); 4] = [("X:", "Y:"), ("Z:", "W:"), ("X", "Y"), ("Z", "")];
    for (i, (l, r)) in rows.iter().enumerate() {
        let y = body.top() + 6.0 + i as f32 * 25.0;
        let f1 = Rect::from_min_size(Pos2::new(body.left() + 38.0, y), vec2(fw, 20.0));
        field(&p, f1, l);
        let f2 = Rect::from_min_size(Pos2::new(body.left() + 38.0 + fw + 36.0, y), vec2(fw, 20.0));
        if r.is_empty() {
            p.rect_filled(f2, 2.0, FIELD);
            icon(&p, "eye", Rect::from_center_size(f2.left_center() - vec2(14.0, 0.0), vec2(14.0, 14.0)), WEAK);
        } else {
            field(&p, f2, r);
        }
    }
    let ey = body.top() + 6.0 + 4.0 * 25.0 + 8.0;
    text(&p, Pos2::new(body.left() + 10.0, ey + 10.0), Align2::LEFT_CENTER, "Ease", 12.0, WEAK);
    for (i, n) in ["ease_linear", "ease_in", "ease_out", "ease_both", "ease_hold"].iter().enumerate() {
        icon(&p, n, Rect::from_center_size(Pos2::new(body.left() + 70.0 + i as f32 * 30.0, ey + 10.0), vec2(18.0, 18.0)), WEAK);
    }
    text(&p, Pos2::new(body.left() + 10.0, ey + 34.0), Align2::LEFT_CENTER, "Keyframes", 12.0, WEAK);
    for i in 0..4 {
        icon(&p, "diamond", Rect::from_center_size(Pos2::new(body.left() + 96.0 + i as f32 * 30.0, ey + 34.0), vec2(14.0, 14.0)), Color32::from_rgb(78, 78, 78));
    }
    let body = panel(ui, ly, "Layers & Assets", false);
    let th = Rect::from_min_size(body.min + vec2(10.0, 4.0), vec2(56.0, 28.0));
    for cx in 0..14 {
        for cy in 0..4 {
            let shade = if (cx + cy) % 2 == 0 { 70 } else { 52 };
            p.rect_filled(Rect::from_min_size(th.min + vec2(cx as f32 * 4.0, cy as f32 * 7.0), vec2(4.0, 7.0)), 0.0, Color32::from_gray(shade));
        }
    }
    icon(&p, "lock", Rect::from_center_size(th.right_center() + vec2(18.0, 0.0), vec2(16.0, 16.0)), WEAK);
    icon(&p, "lock", Rect::from_center_size(th.right_center() + vec2(42.0, 0.0), vec2(16.0, 16.0)), WEAK);
    let rb = body.top() + 44.0;
    for i in 0..2 {
        let b = Rect::from_min_size(Pos2::new(body.left() + 10.0 + i as f32 * 32.0, rb), vec2(26.0, 20.0));
        p.rect_filled(b, 2.0, if i == 0 { Color32::BLACK } else { Color32::from_rgb(54, 54, 54) });
    }
    text(&p, Pos2::new(body.left() + 84.0, rb + 10.0), Align2::LEFT_CENTER, "Opacity", 12.0, WEAK);
    icon(&p, "tri_down", Rect::from_center_size(Pos2::new(body.left() + 138.0, rb + 10.0), vec2(9.0, 9.0)), WEAK);
    p.circle_stroke(Pos2::new(body.right() - 34.0, rb + 10.0), 5.0, Stroke::new(1.0, WEAK));
    text(&p, Pos2::new(body.center().x, body.top() + 90.0 + (body.height() - 90.0) / 2.0 - 10.0), Align2::CENTER_CENTER, if comp.is_some() { "No layers" } else { "No composition" }, 12.0, WEAK);

    // ---- timeline
    p.rect_filled(tl, 2.0, PANEL);
    p.rect_stroke(tl, 2.0, Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
    let status = Rect::from_min_max(Pos2::new(tl.left(), tl.bottom() - 20.0), tl.max);
    let (code, fps, dur, start) = comp.as_ref().map_or(("00:00:00:00".to_owned(), 60_u32, 0_u32, 0_u32), |c| {
        (c.timecode(c.start_frames), c.timecode_base(), u32::try_from(c.duration_frames).unwrap_or(u32::MAX), u32::try_from(c.start_frames).unwrap_or(0))
    });
    text(&p, tl.left_top() + vec2(10.0, 16.0), Align2::LEFT_CENTER, &code, 12.0, TEXT);
    let split = tl.left() + (tl.width() * 0.37).clamp(300.0, 520.0);
    let mid = Pos2::new((tl.left() + tl.right()) / 2.0 - 80.0, tl.top() + 16.0);
    for (i, n) in ["first", "prev"].iter().enumerate() {
        icon(&p, n, Rect::from_center_size(mid + vec2(i as f32 * 22.0, 0.0), vec2(14.0, 14.0)), WEAK);
    }
    text(&p, mid + vec2(58.0, 0.0), Align2::CENTER_CENTER, "Play", 13.0, WEAK);
    for (i, n) in ["next", "last"].iter().enumerate() {
        icon(&p, n, Rect::from_center_size(mid + vec2(94.0 + i as f32 * 22.0, 0.0), vec2(14.0, 14.0)), WEAK);
    }
    let tab = Rect::from_min_size(Pos2::new(split + 14.0, tl.top() + 4.0), vec2(110.0, 24.0));
    p.rect_filled(tab, 3.0, HEADER);
    text(&p, tab.center(), Align2::CENTER_CENTER, "Graph Editor", 12.0, WEAK);
    text(&p, tl.left_top() + vec2(10.0, 40.0), Align2::LEFT_CENTER, &code, 12.0, ACCENT);
    let sb = Rect::from_min_size(tl.left_top() + vec2(88.0, 31.0), vec2(split - tl.left() - 150.0, 18.0));
    p.rect_filled(sb, 2.0, FIELD);
    icon(&p, "search", Rect::from_center_size(sb.left_center() + vec2(10.0, 0.0), vec2(12.0, 12.0)), WEAK);
    text(&p, sb.left_center() + vec2(22.0, 0.0), Align2::LEFT_CENTER, "Search", 11.0, WEAK);
    let head = tl.top() + 56.0;
    p.rect_filled(Rect::from_min_max(Pos2::new(tl.left() + 4.0, head), Pos2::new(split, head + 16.0)), 0.0, HEADER);
    for (label, dx) in [("Layer Name", 28.0), ("Mode", 190.0), ("Track Matte", 262.0), ("Parent & Link", 350.0)] {
        if tl.left() + dx + 30.0 < split {
            text(&p, Pos2::new(tl.left() + dx, head + 8.0), Align2::LEFT_CENTER, label, 10.0, WEAK);
        }
    }
    p.line_segment([Pos2::new(split, tl.top() + 30.0), Pos2::new(split, status.top())], Stroke::new(1.0, LINE));
    // right side: ruler and tracks (empty), the playhead only once there is a composition
    let tracks = Rect::from_min_max(Pos2::new(split + 8.0, tl.top() + 32.0), Pos2::new(tl.right() - 14.0, status.top() - 2.0));
    p.rect_filled(Rect::from_min_size(tracks.min + vec2(0.0, 22.0), vec2(tracks.width(), 7.0)), 3.0, Color32::from_rgb(58, 58, 58));
    if dur > 0 && tracks.width() > 80.0 {
        let per = (tracks.width() - 10.0) / dur as f32;
        let step = [1_u32, 5, 10, 15, 30, 60, 120, 300, 600, 1200, 3600].into_iter().find(|s| *s as f32 * per >= 56.0).unwrap_or(7200);
        let mut f = 0_u32;
        while f <= dur {
            let tx = tracks.left() + 4.0 + f as f32 * per;
            p.line_segment([Pos2::new(tx, tracks.top() + 12.0), Pos2::new(tx, tracks.top() + 20.0)], Stroke::new(1.0, WEAK));
            let label = if f < fps { format!("{f:02}F") } else { format!("{:02}.{:02}F", f / fps, f % fps) };
            text(&p, Pos2::new(tx + 3.0, tracks.top() + 8.0), Align2::LEFT_CENTER, &label, 10.0, WEAK);
            f = match f.checked_add(step) { Some(n) => n, None => break };
        }
        let _ = start;
        let px = tracks.left() + 4.0;
        p.line_segment([Pos2::new(px, tracks.top()), Pos2::new(px, tracks.bottom())], Stroke::new(1.0, ACCENT));
        poly(&p, vec![Pos2::new(px - 5.0, tracks.top()), Pos2::new(px + 5.0, tracks.top()), Pos2::new(px, tracks.top() + 8.0)], ACCENT);
    }
    // status line
    p.line_segment([status.left_top(), status.right_top()], Stroke::new(1.0, LINE));
    text(&p, status.left_center() + vec2(70.0, 0.0), Align2::LEFT_CENTER, "Frame Render Time: \u{2014}", 10.0, WEAK);
    let zx = tl.right() - 120.0;
    p.line_segment([Pos2::new(zx, status.center().y), Pos2::new(zx + 90.0, status.center().y)], Stroke::new(1.0, WEAK));
    p.circle_filled(Pos2::new(zx + 30.0, status.center().y), 4.0, WEAK);

    with_state(&ctx, |s| {
        s.mode = st.mode;
        s.tool = st.tool;
        s.top_tool = st.top_tool;
        s.search = st.search.clone();
        s.tree_open = st.tree_open;
        s.dialog = st.dialog.clone();
    });
    let _ = app;
    dialog(&ctx);
}

/// The Create New 2D Motion Composition dialog, while it is open.
fn dialog(ctx: &egui::Context) {
    let Some(mut form) = with_state(ctx, |s| s.dialog.clone()) else { return };
    let before = form.clone();
    let mut done: Option<bool> = None;
    let problem = form.build().err();
    let engine_error = with_state(ctx, |s| s.error.clone());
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
            if let Some(msg) = problem.as_ref().or(engine_error.as_ref()) {
                text(&p, Pos2::new(rect.left() + 16.0, rect.bottom() - 52.0), Align2::LEFT_CENTER, msg, 11.5, Color32::from_rgb(232, 130, 110));
            }
            p.line_segment([rect.left_bottom() + vec2(0.0, -44.0), rect.right_bottom() + vec2(0.0, -44.0)], Stroke::new(1.0, Color32::from_rgb(70, 70, 70)));
            let cancel = Rect::from_min_size(rect.right_bottom() - vec2(266.0, 36.0), vec2(96.0, 28.0));
            let create = Rect::from_min_size(rect.right_bottom() - vec2(158.0, 36.0), vec2(142.0, 28.0));
            if pill(ui, cancel, "cancel", "Cancel", Color32::from_rgb(92, 92, 92), true) {
                done = Some(false);
            }
            if pill(ui, create, "create", "Create Comp", ACCENT, problem.is_none()) {
                done = Some(true);
            }
        });
    match done {
        Some(false) => with_state(ctx, |s| {
            s.dialog = None;
            s.error = None;
        }),
        Some(true) => {
            if let Ok(spec) = form.build() {
                // The composition is made by the engine's project; the screen then shows what the project holds.
                match with_project(ctx, |project| project::create(project, &spec)) {
                    Ok(id) => with_state(ctx, |s| {
                        s.current = Some(id);
                        s.dialog = None;
                        s.error = None;
                    }),
                    Err(message) => with_state(ctx, |s| {
                        s.dialog = Some(form.clone());
                        s.error = Some(message);
                    }),
                }
            }
        }
        None => {
            if form != before {
                with_state(ctx, |s| {
                    s.dialog = Some(form.clone());
                    s.error = None;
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
        let spec = Form::new(1).build().unwrap();
        assert_eq!((spec.name.as_str(), spec.width, spec.height, spec.fps, spec.start_frames, spec.duration_frames), ("2D_Motion_01", 1920, 1080, 60, 0, 600));
        assert_eq!(spec.background, [255, 255, 255]);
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
        assert!(form.build().is_err());
        let mut form = Form::new(1);
        form.duration = "00:00:00:00".to_owned();
        assert!(form.build().is_err());
        let mut form = Form::new(1);
        form.width = 4;
        assert!(form.build().is_err());
        let mut form = Form::new(1);
        form.duration = "99:00:00:00".to_owned();
        assert!(form.build().is_err());
    }

    #[test]
    fn nothing_is_created_until_create_comp() {
        let state = State::default();
        assert!(state.current.is_none() && state.dialog.is_none() && state.mode == Mode::TwoD);
    }

    #[test]
    fn the_project_starts_empty() {
        assert_eq!(project::comp_count(&Project::default()), 0);
    }
}
