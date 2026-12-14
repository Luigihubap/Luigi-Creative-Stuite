//! The timeline: transport header, layer columns, expandable transform rows with stopwatches, keyframe navigators and
//! diamonds, the time ruler, layer bars and the playhead. It only reads the snapshot and returns [`Action`]s.

use egui::{Align2, Color32, CursorIcon, Painter, Pos2, Rect, Sense, Stroke, vec2};

use super::view::{Action, CompView, Kind, LayerView, PropView};
use super::{ACCENT, FIELD, HEADER, LINE, PANEL, State, TEXT, WEAK, icon, kind_color, poly, text};

pub(super) const ROW: f32 = 18.0;
const BLUE_VALUE: Color32 = Color32::from_rgb(74, 160, 255);
const PLAY_GREEN: Color32 = Color32::from_rgb(56, 142, 90);
pub(super) const BLEND_MODES: [&str; 9] = ["Normal", "Darken", "Multiply", "Add", "Lighten", "Screen", "Overlay", "Soft Light", "Difference"];
const MATTES: [(&str, &str); 4] =
    [("alpha", "Alpha Matte"), ("alphaInverted", "Alpha Inverted"), ("luma", "Luma Matte"), ("lumaInverted", "Luma Inverted")];

/// `0:00:00:00` (hours:minutes:seconds:frames), as the reference shows it.
pub(super) fn timecode(seconds: f64, fps: f64) -> String {
    let base = fps.round().max(1.0) as u64;
    let frames = (seconds.max(0.0) * fps).round() as u64;
    let s = frames / base;
    format!("{}:{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60, frames % base)
}

/// A ruler label for a frame number: `00f`, `05f`, `01:00f`.
pub(super) fn ruler_label(frame: u64, fps: f64) -> String {
    let base = fps.round().max(1.0) as u64;
    if frame >= base && frame % base == 0 { format!("{:02}:00f", frame / base) } else { format!("{:02}f", frame % base) }
}

/// The ruler's step in frames, so labels are at least `room` points apart.
fn ruler_step(points_per_frame: f32, fps: f64, room: f32) -> u64 {
    let base = fps.round().max(1.0) as u64;
    [1, 2, 5, 10, base, base * 2, base * 5, base * 10, base * 30, base * 60, base * 300]
        .into_iter()
        .filter(|s| *s > 0)
        .find(|s| *s as f32 * points_per_frame >= room)
        .unwrap_or(base * 600)
}

/// A value as its row shows it: `960.0, 540.0`, `100.0, 100.0%`, `0.0°`, `100%`.
pub(super) fn value_text(path: &str, value: &[f64]) -> String {
    let at = |i: usize| value.get(i).copied().unwrap_or(0.0);
    match path {
        "transform/position" => format!("{:.1}, {:.1}", at(0), at(1)),
        "transform/scale" => format!("{:.1}, {:.1}%", at(0), at(1)),
        "transform/rotation" => format!("{:.1}\u{b0}", at(0)),
        _ => format!("{:.0}%", at(0)),
    }
}

/// Drag-to-scrub fields for a property's components; a change becomes one `Set` action.
pub(super) fn value_fields(ui: &mut egui::Ui, rect: Rect, layer: u64, p: &PropView, serial: u64, actions: &mut Vec<Action>) {
    let parts = if matches!(p.path, "transform/position" | "transform/scale") { 2 } else { 1 };
    let w = rect.width() / parts as f32;
    let mut value = p.value.clone();
    for i in 0..parts.min(value.len()) {
        let r = Rect::from_min_size(rect.min + vec2(i as f32 * w, 0.0), vec2(w - 2.0, rect.height()));
        let mut n = value[i];
        let mut drag = egui::DragValue::new(&mut n).max_decimals(1).min_decimals(1).speed(0.5).update_while_editing(false);
        if p.path == "transform/opacity" {
            drag = drag.range(0.0..=100.0).suffix("%");
        } else if p.path == "transform/scale" {
            drag = drag.suffix("%");
        } else if p.path == "transform/rotation" {
            drag = drag.suffix("\u{b0}");
        }
        let changed = ui
            .push_id(("m2d.value", layer, p.path, i), |ui| {
                ui.visuals_mut().override_text_color = Some(BLUE_VALUE);
                ui.put(r, drag).changed()
            })
            .inner;
        if changed {
            value[i] = n;
            actions.push(Action::Set { layer, path: p.path, value: value.clone(), merge: format!("m2d-{serial}-{layer}-{}", p.path) });
        }
    }
}

pub(super) fn stopwatch(ui: &mut egui::Ui, rect: Rect, layer: u64, p: &PropView, enabled: bool, actions: &mut Vec<Action>) {
    let r = ui.interact(rect, ui.auto_id_with(("m2d.watch", layer, p.path, rect.top() as i32)), Sense::click()).on_hover_text("Stopwatch: animate this property");
    let on = !p.keys.is_empty();
    let col = if on { BLUE_VALUE } else if r.hovered() { TEXT } else { WEAK };
    let c = rect.center() + vec2(0.0, 1.0);
    let painter = ui.painter();
    painter.circle_stroke(c, 4.5, Stroke::new(1.2, col));
    painter.line_segment([c, c + vec2(2.0, -2.0)], Stroke::new(1.2, col));
    painter.line_segment([c + vec2(-2.0, -6.5), c + vec2(2.0, -6.5)], Stroke::new(1.2, col));
    if enabled && r.clicked() {
        actions.push(Action::Stopwatch { layer, path: p.path });
    }
}

fn draw_key(p: &Painter, c: Pos2, eased: bool, hold: bool, selected: bool) {
    let col = if selected { BLUE_VALUE } else { Color32::from_rgb(178, 184, 194) };
    if hold {
        p.rect_filled(Rect::from_center_size(c, vec2(7.0, 7.0)), 0.0, col);
    } else if eased {
        poly(p, vec![c + vec2(-4.0, -5.0), c + vec2(4.0, -5.0), c], col);
        poly(p, vec![c, c + vec2(4.0, 5.0), c + vec2(-4.0, 5.0)], col);
    } else {
        poly(p, vec![c + vec2(0.0, -5.0), c + vec2(5.0, 0.0), c + vec2(0.0, 5.0), c + vec2(-5.0, 0.0)], col);
    }
}

/// A cell that opens a menu.
fn menu_cell(ui: &mut egui::Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.push_id(id, |ui| {
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            ui.spacing_mut().interact_size.y = rect.height();
            ui.spacing_mut().button_padding = vec2(4.0, 0.0);
            let button = egui::Button::new(egui::RichText::new(format!("{label}  \u{23f7}")).size(10.5).color(TEXT))
                .fill(FIELD)
                .truncate()
                .min_size(rect.size());
            egui::containers::menu::MenuButton::from_button(button).ui(ui, add);
        });
    });
}

/// The columns, as x offsets from the panel's left edge.
struct Columns {
    name: f32,
    mode: f32,
    t: f32,
    matte: Option<f32>,
    parent: Option<f32>,
}

fn columns(split: f32) -> Columns {
    let wide = split >= 470.0;
    let parent = wide.then_some(split - 96.0);
    let matte = wide.then_some(split - 182.0);
    let t = if wide { split - 196.0 } else { split - 18.0 };
    Columns { name: 108.0, mode: t - 70.0, t, matte, parent }
}

pub(super) fn show(ui: &mut egui::Ui, tl: Rect, comp: Option<&CompView>, st: &mut State, render_text: &str, actions: &mut Vec<Action>) {
    let p = ui.painter().clone();
    p.rect_filled(tl, 2.0, PANEL);
    p.rect_stroke(tl, 2.0, Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
    let status = Rect::from_min_max(Pos2::new(tl.left(), tl.bottom() - 20.0), tl.max);
    let split_w = (tl.width() * 0.42).clamp(340.0, 560.0).min(tl.width() - 200.0);
    let split = tl.left() + split_w;
    let cols = columns(split_w);
    let (fps, duration, now) = comp.map_or((30.0, 10.0, 0.0), |c| (c.fps.max(1.0), c.duration_seconds.max(0.001), c.time_seconds));

    // ---- header: timecode, frame number, search
    text(&p, tl.left_top() + vec2(10.0, 14.0), Align2::LEFT_CENTER, &timecode(now, fps), 15.0, BLUE_VALUE);
    text(&p, tl.left_top() + vec2(10.0, 30.0), Align2::LEFT_CENTER, &format!("{:05} ({fps:.2} fps)", (now * fps).round() as u64), 9.5, WEAK);
    let sb = Rect::from_min_size(tl.left_top() + vec2(128.0, 12.0), vec2((split_w - 140.0).max(60.0), 20.0));
    p.rect_filled(sb, 3.0, FIELD);
    icon(&p, "search", Rect::from_center_size(sb.left_center() + vec2(10.0, 0.0), vec2(12.0, 12.0)), WEAK);
    ui.put(
        Rect::from_min_max(sb.min + vec2(20.0, 1.0), sb.max - vec2(2.0, 1.0)),
        egui::TextEdit::singleline(&mut st.layer_search).hint_text("Search layers").frame(egui::Frame::NONE),
    );

    let head = tl.top() + 40.0;
    p.rect_filled(Rect::from_min_max(Pos2::new(tl.left() + 2.0, head), Pos2::new(split, head + ROW)), 0.0, HEADER);
    let mid = head + ROW / 2.0;
    for (name, x) in [("eye", 12.0), ("audio", 25.0), ("solo", 37.0), ("lock", 49.0)] {
        switch_icon(&p, name, Pos2::new(tl.left() + x, mid), WEAK);
    }
    let labels = [Some(("#", 84.0)), Some(("Layer Name", cols.name)), Some(("Mode", cols.mode)), Some(("T", cols.t + 3.0)), cols.matte.map(|x| ("Track Matte", x)), cols.parent.map(|x| ("Parent & Link", x))];
    for (label, x) in labels.into_iter().flatten() {
        text(&p, Pos2::new(tl.left() + x, mid), Align2::LEFT_CENTER, label, 10.0, WEAK);
    }

    // ---- the visible stretch of time
    let tracks = Rect::from_min_max(Pos2::new(split + 8.0, tl.top() + 2.0), Pos2::new(tl.right() - 12.0, status.top()));
    let zoom = st.zoom.max(1.0);
    let visible = duration / f64::from(zoom);
    st.scroll_time = st.scroll_time.clamp(0.0, duration - visible);
    let pps = tracks.width() / visible as f32;
    let start = st.scroll_time;
    let x_of = |s: f64| tracks.left() + ((s - start) as f32) * pps;
    let time_at = |x: f32| ((start + f64::from((x - tracks.left()) / pps)) * fps).round().clamp(0.0, (duration * fps - 1.0).max(0.0)) / fps;

    // navigator: the whole composition, with the visible part
    let nav = Rect::from_min_size(Pos2::new(tracks.left(), tl.top() + 6.0), vec2(tracks.width(), 8.0));
    p.rect_filled(nav, 3.0, FIELD);
    let k = f64::from(nav.width()) / duration;
    let thumb = Rect::from_min_max(Pos2::new(nav.left() + (start * k) as f32, nav.top()), Pos2::new(nav.left() + ((start + visible) * k) as f32, nav.bottom()));
    p.rect_filled(thumb, 3.0, Color32::from_rgb(92, 98, 110));
    let nr = ui.interact(nav, ui.auto_id_with("m2d.nav"), Sense::click_and_drag());
    if let Some(at) = nr.interact_pointer_pos() {
        st.scroll_time = (f64::from(at.x - nav.left()) / k - visible / 2.0).clamp(0.0, duration - visible);
    }

    // ruler
    let ruler = Rect::from_min_max(Pos2::new(tracks.left(), tl.top() + 17.0), Pos2::new(tracks.right(), head + ROW));
    let tp = p.with_clip_rect(Rect::from_min_max(Pos2::new(tracks.left() - 6.0, tl.top()), Pos2::new(tracks.right() + 6.0, status.top())));
    if comp.is_some() {
        let step = ruler_step(pps / fps as f32, fps, 44.0);
        let mut f = ((start * fps) as u64 / step) * step;
        while f as f64 / fps <= start + visible {
            let x = x_of(f as f64 / fps);
            tp.line_segment([Pos2::new(x, ruler.bottom() - 7.0), Pos2::new(x, ruler.bottom())], Stroke::new(1.0, LINE));
            text(&tp, Pos2::new(x + 2.0, ruler.top() + 10.0), Align2::LEFT_CENTER, &ruler_label(f, fps), 10.0, WEAK);
            f += step;
        }
        let rr = ui.interact(ruler, ui.auto_id_with("m2d.ruler"), Sense::click_and_drag());
        if let Some(at) = rr.interact_pointer_pos() {
            st.playing = false;
            actions.push(Action::SetTime(time_at(at.x)));
        }
        p.rect_filled(Rect::from_min_max(Pos2::new(tracks.left(), head + ROW), Pos2::new(tracks.right(), head + ROW + 3.0)), 0.0, PLAY_GREEN);
    }

    // ---- rows
    let body = Rect::from_min_max(Pos2::new(tl.left() + 2.0, head + ROW + 4.0), Pos2::new(tl.right() - 2.0, status.top()));
    let needle = st.layer_search.trim().to_lowercase();
    let mut y = body.top() - st.timeline_scroll;
    let mut content = 0.0;
    if let Some(c) = comp {
        let names = p.with_clip_rect(Rect::from_min_max(body.min, Pos2::new(split - 2.0, body.bottom())));
        let lanes = p.with_clip_rect(Rect::from_min_max(Pos2::new(split, body.top()), Pos2::new(tracks.right() + 6.0, body.bottom())));
        if c.layers.is_empty() {
            text(&names, Pos2::new(tl.left() + 12.0, y + 12.0), Align2::LEFT_CENTER, "No layers yet. Add one with + Solid, + Shape or + Text.", 11.0, WEAK);
        }
        for (i, l) in c.layers.iter().enumerate() {
            if !needle.is_empty() && !l.name.to_lowercase().contains(&needle) {
                continue;
            }
            let open = st.open_layers.contains(&l.id);
            let rows = if open { 1 + l.props.len() } else { 1 };
            if y >= body.top() - 0.5 && y + ROW <= body.bottom() + 0.5 {
                layer_row(ui, &names, tl, split, &cols, c, i, l, y, open, st, actions);
                let x0 = x_of(l.in_seconds);
                let x1 = x_of(l.out_seconds).max(x0 + 1.0);
                let col = kind_color(l.kind);
                let bar = Rect::from_min_max(Pos2::new(x0, y + 1.0), Pos2::new(x1, y + ROW - 1.0));
                lanes.rect_filled(bar, 1.0, col.gamma_multiply(if l.selected { 0.9 } else { 0.6 }));
                if l.selected {
                    lanes.rect_stroke(bar, 1.0, Stroke::new(1.0, TEXT), egui::StrokeKind::Inside);
                }
                p.line_segment([Pos2::new(body.left(), y + ROW), Pos2::new(tracks.right(), y + ROW)], Stroke::new(1.0, LINE.gamma_multiply(0.5)));
            }
            y += ROW;
            content += rows as f32 * ROW;
            if open {
                for prop in &l.props {
                    if y >= body.top() - 0.5 && y + ROW <= body.bottom() + 0.5 {
                        prop_row(ui, &names, tl, split, l, prop, y, now, fps, st, actions);
                        for (ki, key) in prop.keys.iter().enumerate() {
                            let at = Pos2::new(x_of(key.seconds), y + ROW / 2.0);
                            if at.x < tracks.left() - 4.0 || at.x > tracks.right() + 4.0 {
                                continue;
                            }
                            let id = ui.auto_id_with(("m2d.key", l.id, prop.path, ki));
                            let r = ui.interact(Rect::from_center_size(at, vec2(11.0, ROW)), id, Sense::click_and_drag());
                            let toggle = ui.input(|i| i.modifiers.shift);
                            if r.clicked() || (r.drag_started() && !key.selected) {
                                actions.push(Action::SelectKey { layer: l.id, path: prop.path, seconds: key.seconds, toggle });
                            }
                            let mut shown = at;
                            if let Some(pointer) = r.interact_pointer_pos().filter(|_| r.dragged() || r.drag_stopped()) {
                                let to = time_at(pointer.x);
                                shown.x = x_of(to);
                                if r.drag_stopped() && (to - key.seconds).abs() > 0.5 / fps {
                                    actions.push(Action::MoveKey { layer: l.id, path: prop.path, from: key.seconds, to });
                                }
                            }
                            draw_key(&lanes, shown, key.eased, key.hold, key.selected);
                        }
                    }
                    y += ROW;
                }
            }
        }
    }
    let max_scroll = (content - body.height()).max(0.0);
    if ui.rect_contains_pointer(body) {
        let (scroll, zoom_by) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
        st.timeline_scroll -= scroll.y;
        st.scroll_time -= f64::from(scroll.x / pps);
        st.zoom = (zoom * zoom_by).clamp(1.0, 64.0);
    }
    st.timeline_scroll = st.timeline_scroll.clamp(0.0, max_scroll);

    // ---- playhead over everything in the track area
    if comp.is_some() {
        let x = x_of(now);
        tp.line_segment([Pos2::new(x, ruler.top()), Pos2::new(x, status.top())], Stroke::new(1.0, ACCENT));
        poly(&tp, vec![Pos2::new(x - 5.0, ruler.top()), Pos2::new(x + 5.0, ruler.top()), Pos2::new(x + 5.0, ruler.top() + 6.0), Pos2::new(x, ruler.top() + 12.0), Pos2::new(x - 5.0, ruler.top() + 6.0)], ACCENT);
    }
    p.line_segment([Pos2::new(split, tl.top() + 36.0), Pos2::new(split, status.top())], Stroke::new(1.0, LINE));

    // ---- status line: render time and time zoom
    p.line_segment([status.left_top(), status.right_top()], Stroke::new(1.0, LINE));
    text(&p, status.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, render_text, 10.0, WEAK);
    let slider = Rect::from_min_size(Pos2::new(split - 130.0, status.top() + 1.0), vec2(120.0, status.height() - 2.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(slider), |ui| {
        ui.spacing_mut().slider_width = 110.0;
        ui.add(egui::Slider::new(&mut st.zoom, 1.0..=64.0).logarithmic(true).show_value(false)).on_hover_text("Zoom the timeline");
    });
}

fn switch_icon(p: &Painter, name: &str, c: Pos2, col: Color32) {
    match name {
        "eye" => icon(p, "eye", Rect::from_center_size(c, vec2(12.0, 12.0)), col),
        "lock" => icon(p, "lock", Rect::from_center_size(c, vec2(12.0, 12.0)), col),
        "audio" => {
            poly(p, vec![c + vec2(-4.0, -1.5), c + vec2(0.0, -4.5), c + vec2(0.0, 4.5), c + vec2(-4.0, 1.5)], col);
            p.line_segment([c + vec2(3.0, -3.0), c + vec2(3.0, 3.0)], Stroke::new(1.2, col));
        }
        _ => {
            p.circle_filled(c, 3.0, col);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn layer_row(ui: &mut egui::Ui, p: &Painter, tl: Rect, split: f32, cols: &Columns, c: &CompView, i: usize, l: &LayerView, y: f32, open: bool, st: &mut State, actions: &mut Vec<Action>) {
    let mid = y + ROW / 2.0;
    let x = |dx: f32| tl.left() + dx;
    if l.selected {
        p.rect_filled(Rect::from_min_max(Pos2::new(x(2.0), y), Pos2::new(split, y + ROW)), 0.0, HEADER);
    }
    // name area first, so the cells drawn over it win the click
    let name_end = x(cols.mode) - 4.0;
    let name_rect = Rect::from_min_max(Pos2::new(x(70.0), y), Pos2::new(name_end, y + ROW));
    let r = ui.interact(name_rect, ui.auto_id_with(("m2d.layer", l.id)), Sense::click());
    if r.clicked() {
        let toggle = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        actions.push(Action::Select { layer: l.id, toggle });
    }
    for (name, dx, on) in [("eye", 12.0, l.video), ("audio", 25.0, l.audio), ("solo", 37.0, l.solo), ("lock", 49.0, l.locked)] {
        let cell = Rect::from_center_size(Pos2::new(x(dx), mid), vec2(12.0, ROW - 2.0));
        let switch = if name == "eye" { "video" } else { name };
        if ui.interact(cell, ui.auto_id_with(("m2d.switch", l.id, name)), Sense::click()).on_hover_text(switch).clicked() {
            actions.push(Action::Switch { layer: l.id, name: switch, on: !on });
        }
        p.rect_filled(cell.shrink2(vec2(0.5, 1.0)), 1.0, FIELD);
        if on {
            switch_icon(p, name, cell.center(), TEXT);
        }
    }
    let twirl = Rect::from_center_size(Pos2::new(x(62.0), mid), vec2(14.0, ROW));
    if ui.interact(twirl, ui.auto_id_with(("m2d.twirl", l.id)), Sense::click()).clicked() {
        if open {
            st.open_layers.retain(|id| *id != l.id);
        } else {
            st.open_layers.push(l.id);
        }
    }
    icon(p, if open { "tri_down" } else { "tri_right" }, Rect::from_center_size(twirl.center(), vec2(9.0, 9.0)), TEXT);
    p.rect_filled(Rect::from_center_size(Pos2::new(x(76.0), mid), vec2(9.0, 11.0)), 1.0, kind_color(l.kind));
    text(p, Pos2::new(x(88.0), mid), Align2::CENTER_CENTER, &(i + 1).to_string(), 10.0, WEAK);
    let glyph = match l.kind {
        Kind::Text => "T",
        Kind::Shape => "\u{2605}",
        _ => "\u{25a0}",
    };
    text(p, Pos2::new(x(100.0), mid), Align2::CENTER_CENTER, glyph, 10.0, TEXT);
    text(&p.with_clip_rect(name_rect.intersect(p.clip_rect())), Pos2::new(x(cols.name), mid), Align2::LEFT_CENTER, &l.name, 11.0, TEXT);

    let cell = |from: f32, width: f32| Rect::from_min_size(Pos2::new(x(from), y + 1.0), vec2(width, ROW - 2.0));
    menu_cell(ui, cell(cols.mode, 66.0), ("mode", l.id), &l.blend_mode, |ui| {
        for mode in BLEND_MODES {
            if ui.button(mode).clicked() {
                actions.push(Action::Blend { layer: l.id, mode });
                ui.close();
            }
        }
    });
    let t = cell(cols.t, 12.0);
    if ui.interact(t, ui.auto_id_with(("m2d.t", l.id)), Sense::click()).on_hover_text("Preserve underlying transparency").clicked() {
        actions.push(Action::Switch { layer: l.id, name: "preserveTransparency", on: !l.preserve_transparency });
    }
    p.rect_filled(t.shrink2(vec2(1.0, 3.0)), 1.0, if l.preserve_transparency { ACCENT } else { FIELD });
    let others = || c.layers.iter().enumerate().filter(|(_, o)| o.id != l.id);
    let named = |id: u64| c.layers.iter().position(|o| o.id == id).map_or_else(|| "None".to_owned(), |n| format!("{}. {}", n + 1, c.layers[n].name));
    if let Some(at) = cols.matte {
        let label = l.matte.as_ref().map_or_else(|| "No Matte".to_owned(), |(id, _)| named(*id));
        menu_cell(ui, cell(at, 82.0), ("matte", l.id), &label, |ui| {
            if ui.button("No Matte").clicked() {
                actions.push(Action::Matte { layer: l.id, matte: None });
                ui.close();
            }
            for (n, other) in others() {
                for (kind, title) in MATTES {
                    if ui.button(format!("{}. {} ({title})", n + 1, other.name)).clicked() {
                        actions.push(Action::Matte { layer: l.id, matte: Some((other.id, kind)) });
                        ui.close();
                    }
                }
            }
        });
    }
    if let Some(at) = cols.parent {
        let label = l.parent.map_or_else(|| "None".to_owned(), named);
        menu_cell(ui, cell(at, 92.0), ("parent", l.id), &label, |ui| {
            if ui.button("None").clicked() {
                actions.push(Action::Parent { layer: l.id, parent: None });
                ui.close();
            }
            for (n, other) in others() {
                if ui.button(format!("{}. {}", n + 1, other.name)).clicked() {
                    actions.push(Action::Parent { layer: l.id, parent: Some(other.id) });
                    ui.close();
                }
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn prop_row(ui: &mut egui::Ui, p: &Painter, tl: Rect, split: f32, l: &LayerView, prop: &PropView, y: f32, now: f64, fps: f64, st: &State, actions: &mut Vec<Action>) {
    let mid = y + ROW / 2.0;
    let x = |dx: f32| tl.left() + dx;
    let half = 0.5 / fps;
    let here = prop.keys.iter().any(|k| (k.seconds - now).abs() < half);
    let previous = prop.keys.iter().rev().find(|k| k.seconds < now - half).map(|k| k.seconds);
    let next = prop.keys.iter().find(|k| k.seconds > now + half).map(|k| k.seconds);
    // keyframe navigator: previous, add or remove, next
    for (which, dx, to) in [("prev", 14.0, previous), ("next", 42.0, next)] {
        let r = Rect::from_center_size(Pos2::new(x(dx), mid), vec2(12.0, ROW));
        icon(p, which, Rect::from_center_size(r.center(), vec2(9.0, 9.0)), if to.is_some() { TEXT } else { LINE });
        if ui.interact(r, ui.auto_id_with(("m2d.nav", which, l.id, prop.path)), Sense::click()).clicked()
            && let Some(to) = to
        {
            actions.push(Action::SetTime(to));
        }
    }
    let add = Rect::from_center_size(Pos2::new(x(28.0), mid), vec2(12.0, ROW));
    icon(p, "diamond", Rect::from_center_size(add.center(), vec2(11.0, 11.0)), if here { BLUE_VALUE } else { LINE });
    if ui.interact(add, ui.auto_id_with(("m2d.addkey", l.id, prop.path)), Sense::click()).on_hover_text("Add or remove a keyframe here").clicked() {
        actions.push(Action::ToggleKey { layer: l.id, path: prop.path });
    }
    stopwatch(ui, Rect::from_center_size(Pos2::new(x(92.0), mid), vec2(14.0, ROW)), l.id, prop, !l.locked, actions);
    let graph = Pos2::new(x(108.0), mid);
    p.line_segment([graph + vec2(-4.0, -4.0), graph + vec2(-4.0, 4.0)], Stroke::new(1.0, WEAK));
    p.line_segment([graph + vec2(-4.0, 4.0), graph + vec2(4.0, -3.0)], Stroke::new(1.0, WEAK));
    text(p, Pos2::new(x(120.0), mid), Align2::LEFT_CENTER, prop.label, 11.0, TEXT);
    let width = (split - x(196.0) - 8.0).clamp(60.0, 140.0);
    value_fields(ui, Rect::from_min_size(Pos2::new(x(196.0), y + 1.0), vec2(width, ROW - 2.0)), l.id, prop, st.drag_serial, actions);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timecodes_and_ruler_labels_count_frames() {
        assert_eq!(timecode(0.0, 30.0), "0:00:00:00");
        assert_eq!(timecode(61.5, 30.0), "0:01:01:15");
        assert_eq!(ruler_label(0, 30.0), "00f");
        assert_eq!(ruler_label(5, 30.0), "05f");
        assert_eq!(ruler_label(30, 30.0), "01:00f");
        assert_eq!(ruler_step(10.0, 30.0, 44.0), 5);
        assert_eq!(value_text("transform/position", &[960.0, 540.0, 0.0]), "960.0, 540.0");
        assert_eq!(value_text("transform/opacity", &[100.0]), "100%");
    }
}
