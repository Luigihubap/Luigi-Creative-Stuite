//! The Motion screen's engine on native builds: one EffectCraft session (through `labsgraphics-motion-engine`) for the
//! screen, created the first time a composition is made. The screen reads facts from it and shows its frames; it does
//! not animate anything itself.

use std::cell::RefCell;

use labsgraphics_motion_engine::{CompSettings, FrameStatus, ItemId, LayerAdd, LayerKind, MotionEngine, Rendered};

use super::view::{Action, Add, CompView, KeyView, Kind, LayerView, PropView, Snapshot, Spec, Status};

#[derive(Default)]
struct Host {
    engine: Option<MotionEngine>,
    /// The texture of the frame on screen, and the engine's id of the frame it holds.
    texture: Option<(u64, egui::TextureHandle)>,
    error: Option<String>,
    render_ms: Option<f64>,
    /// A render that failed, so it is not retried every UI frame: (composition, revision, size).
    failed: Option<(u64, u64, u32, u64)>,
    /// Whether the engine has been told to ask this screen for a repaint when a background frame is done.
    wake_installed: bool,
    #[cfg(test)]
    uploads: u64,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host::default());
}

fn with_host<R>(f: impl FnOnce(&mut Host) -> R) -> R {
    HOST.with(|h| f(&mut h.borrow_mut()))
}

/// Whether this build has the engine.
pub(super) fn available() -> bool {
    true
}

fn kind(k: LayerKind) -> Kind {
    match k {
        LayerKind::Footage => Kind::Footage,
        LayerKind::Comp => Kind::Comp,
        LayerKind::Solid => Kind::Solid,
        LayerKind::Text => Kind::Text,
        LayerKind::Shape => Kind::Shape,
        LayerKind::Null => Kind::Null,
        LayerKind::Other => Kind::Other,
    }
}

/// The compositions and the active one with its layers.
pub(super) fn snapshot() -> Snapshot {
    with_host(|h| {
        let Some(engine) = &mut h.engine else { return Snapshot::default() };
        let active = engine.active_comp().map(|c| {
            let details = engine.layer_details(c.id);
            CompView {
                id: c.id.0,
                name: c.name,
                width: c.width,
                height: c.height,
                fps: c.fps,
                start_code: c.start_timecode,
                duration_code: c.duration_timecode,
                duration_seconds: c.duration_seconds,
                time_seconds: engine.time(c.id).unwrap_or(0.0),
                // Both lists are the composition's layers in stack order.
                layers: c.layers.into_iter().zip(details).map(|(l, d)| layer_view(l, d)).collect(),
            }
        });
        Snapshot { comps: engine.comps().into_iter().map(|(id, name)| (id.0, name)).collect(), active }
    })
}

fn layer_view(l: labsgraphics_motion_engine::LayerInfo, d: labsgraphics_motion_engine::LayerDetail) -> LayerView {
    LayerView {
        name: l.name,
        kind: kind(l.kind),
        in_seconds: l.in_seconds,
        out_seconds: l.out_seconds,
        id: d.id,
        video: d.video,
        audio: d.audio,
        solo: d.solo,
        locked: d.locked,
        preserve_transparency: d.preserve_transparency,
        selected: d.selected,
        blend_mode: d.blend_mode,
        parent: d.parent,
        matte: d.matte,
        props: d
            .props
            .into_iter()
            .map(|p| PropView {
                label: p.label,
                path: p.path,
                value: p.value,
                keys: p.keys.into_iter().map(|k| KeyView { seconds: k.seconds, eased: k.eased, hold: k.hold, selected: k.selected }).collect(),
            })
            .collect(),
    }
}

/// Carries out one edit. A refusal is kept in [`status`].
pub(super) fn apply(action: &Action) {
    with_host(|h| {
        let Some(engine) = &mut h.engine else { return };
        let done = match action {
            Action::SetTime(seconds) => match engine.active_comp() {
                Some(c) => engine.set_time(c.id, *seconds).map(|_| ()),
                None => Ok(()),
            },
            Action::Add(kind) => engine.add_layer(match kind {
                Add::Solid => LayerAdd::Solid,
                Add::Shape => LayerAdd::Shape,
                Add::Text => LayerAdd::Text,
            }),
            Action::Select { layer, toggle } => engine.select_layer(*layer, *toggle),
            Action::Switch { layer, name, on } => engine.set_switch(*layer, name, *on),
            Action::Blend { layer, mode } => engine.set_blend_mode(*layer, mode),
            Action::Parent { layer, parent } => engine.set_parent(*layer, *parent),
            Action::Matte { layer, matte } => engine.set_matte(*layer, *matte),
            Action::Set { layer, path, value, merge } => engine.set_property(*layer, path, value, merge),
            Action::Stopwatch { layer, path } => engine.toggle_stopwatch(*layer, path),
            Action::ToggleKey { layer, path } => engine.toggle_key(*layer, path),
            Action::SelectKey { layer, path, seconds, toggle } => engine.select_key(*layer, path, *seconds, *toggle),
            Action::MoveKey { layer, path, from, to } => engine.move_key(*layer, path, *from, *to),
            Action::Ease(which) => engine.ease_selected(which),
            Action::Effect(id) => engine.apply_effect(id),
            Action::Delete => engine.delete_selection(),
            Action::Undo => engine.undo(),
            Action::Redo => engine.redo(),
        };
        // Moving the playhead must not wipe the message of a refused edit.
        if !matches!(action, Action::SetTime(_)) || done.is_err() {
            h.error = done.err().map(|e| e.to_string());
        }
    });
}

pub(super) fn effects() -> Vec<(&'static str, &'static str, &'static str)> {
    labsgraphics_motion_engine::effect_catalog()
}

/// The last error and render time, as the latest [`frame`] or [`select`] left them.
pub(super) fn status() -> Status {
    with_host(|h| Status { error: h.error.clone(), render_ms: h.render_ms })
}

/// Creates a composition through EffectCraft's `comp.new` and makes it the active one. The error is a message for the
/// dialog; nothing is created then.
pub(super) fn create(spec: &Spec) -> Result<(), String> {
    let settings = CompSettings {
        name: spec.name.clone(),
        width: spec.width,
        height: spec.height,
        fps: f64::from(spec.fps),
        start_timecode: spec.start.clone(),
        duration: f64::from(spec.duration_frames) / f64::from(spec.fps.max(1)),
        background: spec.background.map(|c| f32::from(c) / 255.0),
    };
    with_host(|h| {
        let engine = h.engine.get_or_insert_with(MotionEngine::new);
        engine.create_comp(&settings).map_err(|e| e.to_string())?;
        h.error = None;
        h.failed = None;
        h.render_ms = None;
        Ok(())
    })
}

/// Makes the composition `id` the active one (EffectCraft's `comp.open`).
pub(super) fn select(id: u64) {
    with_host(|h| {
        let Some(engine) = &mut h.engine else { return };
        h.error = match engine.select_comp(ItemId(id)) {
            Ok(()) => None,
            Err(e) => Some(e.to_string()),
        };
        h.failed = None;
    });
}

/// The active composition's frame at its current time as a texture, rendered by EffectCraft on a background thread with the
/// longest side at most `max_side`. It never waits for the render: while the frame is being made it returns the frame
/// shown before (same composition) or `None`, and the engine asks for a repaint when the new one is done. The engine
/// renders again, and the texture is uploaded again, only when the composition changed or `max_side` did. A render
/// error is kept in [`status`] and gives `None`.
pub(super) fn frame(ctx: &egui::Context, comp: u64, max_side: u32) -> Option<(egui::TextureId, [u32; 2])> {
    with_host(|h| {
        let engine = h.engine.as_mut()?;
        if !h.wake_installed {
            // Runs on the render thread; `Context` is `Send + Sync`, and a repaint request is all it does.
            let repaint = ctx.clone();
            engine.set_frame_wake(move || repaint.request_repaint());
            h.wake_installed = true;
        }
        let time = engine.time(ItemId(comp)).unwrap_or(0.0);
        let key = (comp, engine.revision(), max_side, time.to_bits());
        if h.failed == Some(key) {
            return None;
        }
        match engine.request_frame(ItemId(comp), time, max_side) {
            FrameStatus::Ready(r) => {
                h.render_ms = Some(r.render_ms);
                show(h, ctx, &r)
            }
            FrameStatus::Pending { stale } => stale.and_then(|r| show(h, ctx, &r)),
            FrameStatus::Failed(e) => {
                h.error = Some(e.to_string());
                h.failed = Some(key);
                h.texture = None;
                None
            }
        }
    })
}

/// `r` as the texture on screen: uploaded only when it is a frame the texture does not hold yet.
fn show(h: &mut Host, ctx: &egui::Context, r: &Rendered) -> Option<(egui::TextureId, [u32; 2])> {
    let size = [r.frame.width, r.frame.height];
    if h.texture.as_ref().is_none_or(|(id, _)| *id != r.frame_id) {
        let image = egui::ColorImage::from_rgba_unmultiplied([r.frame.width as usize, r.frame.height as usize], &r.frame.rgba);
        match &mut h.texture {
            Some((id, tex)) => {
                tex.set(image, egui::TextureOptions::LINEAR);
                *id = r.frame_id;
            }
            None => h.texture = Some((r.frame_id, ctx.load_texture("labsgraphics.motion.2d.frame", image, egui::TextureOptions::LINEAR))),
        }
        #[cfg(test)]
        {
            h.uploads += 1;
        }
    }
    h.texture.as_ref().map(|(_, t)| (t.id(), size))
}

/// [`frame`] asked again until the background render is done (tests only: the screen never waits).
#[cfg(test)]
pub(super) fn frame_settled(ctx: &egui::Context, comp: u64, max_side: u32) -> Option<(egui::TextureId, [u32; 2])> {
    let started = std::time::Instant::now();
    loop {
        let shown = frame(ctx, comp, max_side);
        if !with_host(|h| h.engine.as_ref().is_some_and(MotionEngine::render_busy)) {
            return shown;
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(60), "the frame never arrived");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[cfg(test)]
pub(super) fn uploads() -> u64 {
    with_host(|h| h.uploads)
}

#[cfg(test)]
pub(super) fn engine_mut<R>(f: impl FnOnce(&mut MotionEngine) -> R) -> Option<R> {
    with_host(|h| h.engine.as_mut().map(f))
}
