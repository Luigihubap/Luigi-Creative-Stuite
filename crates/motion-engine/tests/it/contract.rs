//! Stage 3A contract tests: what the adapter promises the Motion screen, checked against the real EffectCraft engine.

use effectcraft_engine::Session;
use labsgraphics_motion_engine::{COMMANDS_USED, CompSettings, MAX_PENDING_EVENTS, MotionEngine, MotionError};
use serde_json::{Value, json};

fn settings() -> CompSettings {
    // 2 seconds at 30 fps: 60 frames, the last one at 59/30 s.
    CompSettings { name: "Contract".to_owned(), width: 160, height: 90, fps: 30.0, duration: 2.0, ..CompSettings::default() }
}

fn assert_send<T: Send>() {}

#[test]
fn session_and_adapter_are_send() {
    // Compile-time checks, no unsafe: if EffectCraft ever stores something that is not `Send`, this stops building.
    assert_send::<Session>();
    assert_send::<MotionEngine>();
}

#[test]
fn every_command_the_adapter_runs_exists_in_the_engine() {
    let engine = MotionEngine::new();
    assert!(!COMMANDS_USED.is_empty());
    assert_eq!(engine.verify_commands(), Ok(()));
}

#[test]
fn the_parameters_the_adapter_sends_are_in_each_commands_schema() {
    // The engine ignores unknown keys silently when a command is run, so a typo would never fail: compare with the
    // schema the engine publishes through `command.describe`.
    let sent: &[(&str, &[&str])] = &[
        ("comp.new", &["name", "width", "height", "frameRate", "startTimecode", "duration", "background"]),
        ("comp.open", &["comp"]),
        ("layer.newSolid", &["name", "color"]),
    ];
    assert_eq!(sent.iter().map(|(id, _)| *id).collect::<Vec<_>>(), COMMANDS_USED, "every command the adapter runs is listed here");
    let mut engine = MotionEngine::new();
    for (id, keys) in sent {
        let described = engine.execute("command.describe", json!({ "command": id })).expect("command.describe");
        let props = described.pointer("/schema/properties").and_then(Value::as_object).unwrap_or_else(|| panic!("`{id}` publishes no schema properties"));
        for key in *keys {
            assert!(props.contains_key(*key), "`{id}` does not take `{key}`; it takes {:?}", props.keys().collect::<Vec<_>>());
        }
    }
}

#[test]
fn a_read_only_query_does_not_invalidate_the_cached_frame() {
    let mut engine = MotionEngine::new();
    let comp = engine.create_comp(&settings()).expect("comp.new");
    engine.add_solid("Red", "#ff0000").expect("layer.newSolid");
    let first = engine.render_cached(comp, 0.0, 0).expect("render");
    let revision = engine.revision();

    engine.execute("command.describe", json!({ "command": "comp.new" })).expect("a query");
    engine.execute("command.describe", json!({ "command": "layer.newSolid" })).expect("a query");

    assert_eq!(engine.revision(), revision, "queries are not edits");
    let again = engine.render_cached(comp, 0.0, 0).expect("render");
    assert_eq!(again.frame_id, first.frame_id, "the frame was not rendered again");
}

#[test]
fn an_edit_invalidates_the_cached_frame_and_undo_restores_the_pixels() {
    let mut engine = MotionEngine::new();
    let comp = engine.create_comp(&settings()).expect("comp.new");
    let empty = engine.render_cached(comp, 0.0, 0).expect("render");
    let r0 = engine.revision();

    engine.add_solid("Red", "#ff0000").expect("layer.newSolid");
    assert!(engine.revision() > r0, "an edit moves the revision");
    let red = engine.render_cached(comp, 0.0, 0).expect("render");
    assert_ne!(red.frame_id, empty.frame_id);
    assert_ne!(red.frame.rgba, empty.frame.rgba);

    let r1 = engine.revision();
    engine.execute("edit.undo", json!({})).expect("edit.undo");
    assert!(engine.revision() > r1, "undo is a change too, and the revision never goes down");
    let undone = engine.render_cached(comp, 0.0, 0).expect("render");
    assert_ne!(undone.frame_id, red.frame_id);
    assert_eq!(undone.frame.rgba, empty.frame.rgba, "undo gives back the empty frame");
}

#[test]
fn time_is_snapped_clamped_and_validated() {
    let mut engine = MotionEngine::new();
    let comp = engine.create_comp(&settings()).expect("comp.new");
    assert_eq!(engine.time(comp).expect("time"), 0.0, "a new composition starts at 0");

    assert!((engine.set_time(comp, 0.5).expect("set_time") - 0.5).abs() < 1e-9);
    assert!((engine.time(comp).expect("time") - 0.5).abs() < 1e-9);
    // 0.51 s is 15.3 frames: the engine snaps to frame 15.
    assert!((engine.set_time(comp, 0.51).expect("set_time") - 0.5).abs() < 1e-9);
    // Past the end: the last frame (59/30 s). Before the start: 0.
    assert!((engine.set_time(comp, 99.0).expect("set_time") - 59.0 / 30.0).abs() < 1e-6);
    assert_eq!(engine.set_time(comp, -3.0).expect("set_time"), 0.0);

    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(engine.set_time(comp, bad), Err(MotionError::Settings(_))), "{bad} is refused");
        assert!(matches!(engine.render_frame(comp, bad, 0), Err(MotionError::Settings(_))), "{bad} is not rendered");
    }
    let missing = effectcraft_engine::project::ItemId(9999);
    assert!(matches!(engine.time(missing), Err(MotionError::NoComp)));
    assert!(matches!(engine.set_time(missing, 1.0), Err(MotionError::NoComp)));
}

#[test]
fn setting_the_time_is_not_an_edit() {
    let mut engine = MotionEngine::new();
    let comp = engine.create_comp(&settings()).expect("comp.new");
    engine.add_solid("Red", "#ff0000").expect("layer.newSolid");
    let revision = engine.revision();
    engine.set_time(comp, 1.0).expect("set_time");
    assert_eq!(engine.revision(), revision);
    // The undo history is untouched: one undo still removes the solid, not a time change.
    engine.execute("edit.undo", json!({})).expect("edit.undo");
    assert!(engine.comp_info(comp).expect("comp").layers.is_empty());
}

#[test]
fn render_current_follows_the_comps_time() {
    let mut engine = MotionEngine::new();
    let comp = engine.create_comp(&settings()).expect("comp.new");
    engine.add_solid("Red", "#ff0000").expect("layer.newSolid");
    // The solid is visible for the first second only.
    engine.execute("layer.timing", json!({ "out": 1.0 })).expect("layer.timing");

    engine.set_time(comp, 0.5).expect("set_time");
    let during = engine.render_current(comp, 0).expect("render");
    engine.set_time(comp, 1.5).expect("set_time");
    let after = engine.render_current(comp, 0).expect("render");

    assert_ne!(during.frame_id, after.frame_id, "another time is another frame");
    assert_ne!(during.frame.rgba, after.frame.rgba, "the solid is gone after its out point");
    let centre = (45 * 160 + 80) * 4;
    assert!(during.frame.rgba[centre] > 200, "red while the layer is on");
    assert!(after.frame.rgba[centre] < 10, "background once it is off");

    // The same time again is served from the cache.
    let same = engine.render_current(comp, 0).expect("render");
    assert_eq!(same.frame_id, after.frame_id);
    // And `render_current` is `render_cached` at the current time.
    let explicit = engine.render_cached(comp, engine.time(comp).expect("time"), 0).expect("render");
    assert_eq!(explicit.frame_id, after.frame_id);
}

#[test]
fn pump_reports_what_changed_once() {
    let mut engine = MotionEngine::new();
    let comp = engine.create_comp(&settings()).expect("comp.new");

    let first = engine.pump();
    assert!(first.changed, "the new composition is a change");
    assert_eq!(first.open_comp, Some(comp), "comp.new asked for the composition to be opened");
    assert!(!first.jobs_finished && !first.purged);
    assert_eq!((first.dropped, first.toasts.len()), (0, 0));

    let idle = engine.pump();
    assert!(!idle.changed, "nothing happened since the last pump");
    assert_eq!(idle.open_comp, None);
    assert!(idle.toasts.is_empty());

    engine.add_solid("Red", "#ff0000").expect("layer.newSolid");
    assert!(engine.pump().changed);
    assert!(!engine.pump().changed);

    // A query is not a change.
    engine.execute("command.describe", json!({ "command": "comp.new" })).expect("a query");
    assert!(!engine.pump().changed);
}

#[test]
fn a_purge_request_drops_the_cached_frame() {
    let mut engine = MotionEngine::new();
    let comp = engine.create_comp(&settings()).expect("comp.new");
    let first = engine.render_cached(comp, 0.0, 0).expect("render");
    assert_eq!(engine.render_cached(comp, 0.0, 0).expect("render").frame_id, first.frame_id);

    engine.execute("edit.purge", json!({ "what": "memory" })).expect("edit.purge");
    let report = engine.pump();
    assert!(report.purged && report.changed);
    let after = engine.render_cached(comp, 0.0, 0).expect("render");
    assert_ne!(after.frame_id, first.frame_id, "the frame was rendered again");
    assert_eq!(after.frame.rgba, first.frame.rgba, "with the same pixels");
}

#[test]
fn the_event_queue_stays_bounded_when_nobody_pumps() {
    let mut engine = MotionEngine::new();
    let _comp = engine.create_comp(&settings()).expect("comp.new");
    engine.add_solid("Red", "#ff0000").expect("layer.newSolid");
    // Each undo and redo is one `ProjectChanged` event.
    for _ in 0..(MAX_PENDING_EVENTS / 2 + 100) {
        engine.execute("edit.undo", json!({})).expect("edit.undo");
        engine.execute("edit.redo", json!({})).expect("edit.redo");
    }
    let report = engine.pump();
    assert!(report.dropped > 0, "the oldest events were dropped, not kept without limit");
    assert!(report.changed, "the revision comparison still reports the change");
    assert!(!engine.pump().changed);
}
