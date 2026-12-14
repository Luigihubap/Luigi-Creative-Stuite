//! Stage 3B: frames are rendered on a background worker, never on the caller's thread, and never twice for the same
//! request, checked against the real EffectCraft engine.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use effectcraft_engine::project::ItemId;
use labsgraphics_motion_engine::{CompSettings, FrameStatus, MotionEngine, MotionError, Rendered};
use serde_json::json;

fn settings(name: &str) -> CompSettings {
    CompSettings { name: name.to_owned(), width: 160, height: 90, fps: 30.0, duration: 2.0, ..CompSettings::default() }
}

/// Asks again until the frame is ready (the way the Motion screen does on each repaint).
fn wait_ready(engine: &mut MotionEngine, comp: ItemId, seconds: f64, max_side: u32) -> Rendered {
    let started = Instant::now();
    loop {
        match engine.request_frame(comp, seconds, max_side) {
            FrameStatus::Ready(r) => return r,
            FrameStatus::Pending { .. } => {}
            FrameStatus::Failed(e) => panic!("the frame failed: {e}"),
        }
        assert!(started.elapsed() < Duration::from_secs(30), "the frame never arrived");
        thread::sleep(Duration::from_millis(1));
    }
}

fn red_comp() -> (MotionEngine, ItemId) {
    let mut engine = MotionEngine::new();
    let comp = engine.create_comp(&settings("Frames")).expect("comp.new");
    engine.add_solid("Red", "#ff0000").expect("layer.newSolid");
    (engine, comp)
}

#[test]
fn a_request_returns_at_once_and_the_background_frame_matches_the_blocking_render() {
    let (mut engine, comp) = red_comp();
    let first = engine.request_frame(comp, 0.0, 0);
    assert!(matches!(first, FrameStatus::Pending { stale: None }), "nothing rendered yet: pending, no stale frame, got {first:?}");
    assert!(engine.render_busy());

    let ready = wait_ready(&mut engine, comp, 0.0, 0);
    let blocking = engine.render_frame(comp, 0.0, 0).expect("blocking render");
    assert_eq!((ready.frame.width, ready.frame.height), (blocking.width, blocking.height));
    assert_eq!(ready.frame.rgba, blocking.rgba, "the worker's pixels are exactly the engine's own render");
    assert!(ready.render_ms >= 0.0);
    let centre = (45 * 160 + 80) * 4;
    assert!(ready.frame.rgba[centre] > 200 && ready.frame.rgba[centre + 3] == 255, "the red solid");
}

#[test]
fn the_same_frame_is_not_rendered_twice() {
    let (mut engine, comp) = red_comp();
    // Twice in a row, before the worker can have finished either way: one job.
    let _ = engine.request_frame(comp, 0.0, 0);
    let _ = engine.request_frame(comp, 0.0, 0);
    let first = wait_ready(&mut engine, comp, 0.0, 0);
    for _ in 0..5 {
        match engine.request_frame(comp, 0.0, 0) {
            FrameStatus::Ready(r) => assert_eq!(r.frame_id, first.frame_id, "the same cached frame"),
            other => panic!("expected the cached frame, got {other:?}"),
        }
    }
    let stats = engine.frame_stats();
    assert_eq!(stats.submitted, 1, "one render for six requests: {stats:?}");
    assert_eq!(stats.completed, 1);
    assert!(stats.cache_hits >= 5);
    assert!(!engine.render_busy());
}

#[test]
fn an_edit_renders_a_new_frame_and_the_old_one_is_shown_meanwhile() {
    let (mut engine, comp) = red_comp();
    let before = wait_ready(&mut engine, comp, 0.0, 0);

    engine.add_solid("Blue", "#0000ff").expect("layer.newSolid");
    let status = engine.request_frame(comp, 0.0, 0);
    match &status {
        FrameStatus::Pending { stale: Some(old) } => assert_eq!(old.frame_id, before.frame_id, "the previous frame keeps showing"),
        other => panic!("expected pending with the previous frame, got {other:?}"),
    }
    let after = wait_ready(&mut engine, comp, 0.0, 0);
    assert_ne!(after.frame_id, before.frame_id);
    assert_ne!(after.frame.rgba, before.frame.rgba, "the new solid changed the picture");
    assert_eq!(engine.frame_stats().submitted, 2);
}

#[test]
fn a_stale_frame_is_never_shown_for_another_composition() {
    let (mut engine, a) = red_comp();
    let _ = wait_ready(&mut engine, a, 0.0, 0);
    let b = engine.create_comp(&settings("Other")).expect("comp.new");
    match engine.request_frame(b, 0.0, 0) {
        FrameStatus::Pending { stale } => assert!(stale.is_none(), "composition A's picture must not stand in for B"),
        other => panic!("expected pending, got {other:?}"),
    }
}

#[test]
fn quick_requests_end_on_the_last_one_and_every_job_is_accounted_for() {
    let (mut engine, comp) = red_comp();
    engine.execute("layer.timing", json!({ "out": 1.0 })).expect("layer.timing");
    // 59 different times asked in a burst, as a scrub would.
    let times: Vec<f64> = (0..59).map(|f| f64::from(f) / 30.0).collect();
    for t in &times {
        let _ = engine.request_frame(comp, *t, 0);
    }
    let last = *times.last().expect("times");
    let ready = wait_ready(&mut engine, comp, last, 0);
    let blocking = engine.render_frame(comp, last, 0).expect("blocking");
    assert_eq!(ready.frame.rgba, blocking.rgba, "the answer is the last request's frame");

    let stats = engine.frame_stats();
    assert!(!engine.render_busy());
    assert_eq!(stats.submitted, stats.completed + stats.superseded + stats.failed, "every queued job either ran or was replaced: {stats:?}");
    assert_eq!(stats.submitted, 59);
    assert_eq!(stats.failed, 0);
    assert!(stats.completed >= 1);
}

#[test]
fn the_wake_callback_runs_when_a_frame_is_ready() {
    let (mut engine, comp) = red_comp();
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = woken.clone();
    engine.set_frame_wake(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    let _ = engine.request_frame(comp, 0.0, 0);
    let started = Instant::now();
    while woken.load(Ordering::SeqCst) == 0 {
        assert!(started.elapsed() < Duration::from_secs(30), "no wake-up");
        thread::sleep(Duration::from_millis(1));
    }
    assert!(matches!(engine.request_frame(comp, 0.0, 0), FrameStatus::Ready(_)));
}

#[test]
fn the_pump_reports_a_finished_frame_once() {
    let (mut engine, comp) = red_comp();
    let _ = engine.pump();
    let _ = engine.request_frame(comp, 0.0, 0);
    let started = Instant::now();
    let report = loop {
        let p = engine.pump();
        if p.frame_ready {
            break p;
        }
        assert!(started.elapsed() < Duration::from_secs(30), "the frame never arrived");
        thread::sleep(Duration::from_millis(1));
    };
    assert!(report.changed, "a new frame is a change");
    let again = engine.pump();
    assert!(!again.frame_ready && !again.changed, "reported once");
    assert!(matches!(engine.request_frame(comp, 0.0, 0), FrameStatus::Ready(_)), "the pump put it in the cache");
    assert_eq!(engine.frame_stats().submitted, 1);
}

#[test]
fn the_blocking_and_background_paths_share_one_cache() {
    // Blocking first, then asked in the background: a hit, no job.
    let (mut engine, comp) = red_comp();
    let blocking = engine.render_cached(comp, 0.0, 0).expect("render_cached");
    match engine.request_frame(comp, 0.0, 0) {
        FrameStatus::Ready(r) => assert_eq!(r.frame_id, blocking.frame_id),
        other => panic!("expected the blocking render's frame, got {other:?}"),
    }
    assert_eq!(engine.frame_stats().submitted, 0);

    // Background first, then blocking: the same frame, not rendered again.
    let (mut engine, comp) = red_comp();
    let background = wait_ready(&mut engine, comp, 0.0, 0);
    let again = engine.render_cached(comp, 0.0, 0).expect("render_cached");
    assert_eq!(again.frame_id, background.frame_id);
}

#[test]
fn a_bad_request_fails_at_once_and_starts_no_worker() {
    let mut engine = MotionEngine::new();
    let comp = engine.create_comp(&settings("A")).expect("comp.new");
    for bad in [f64::NAN, f64::INFINITY] {
        match engine.request_frame(comp, bad, 0) {
            FrameStatus::Failed(e) => assert!(matches!(*e, MotionError::Settings(_))),
            other => panic!("expected a failure, got {other:?}"),
        }
    }
    match engine.request_frame(ItemId(9999), 0.0, 0) {
        FrameStatus::Failed(e) => assert!(matches!(*e, MotionError::NoComp)),
        other => panic!("expected a failure, got {other:?}"),
    }
    assert!(!engine.render_busy());
    assert_eq!(engine.frame_stats().submitted, 0);
}

#[test]
fn request_current_follows_the_playhead_in_the_background() {
    let (mut engine, comp) = red_comp();
    engine.execute("layer.timing", json!({ "out": 1.0 })).expect("layer.timing");
    let centre = (45 * 160 + 80) * 4;

    engine.set_time(comp, 0.5).expect("set_time");
    let started = Instant::now();
    let on = loop {
        match engine.request_current(comp, 0) {
            FrameStatus::Ready(r) => break r,
            FrameStatus::Pending { .. } => {}
            FrameStatus::Failed(e) => panic!("{e}"),
        }
        assert!(started.elapsed() < Duration::from_secs(30));
        thread::sleep(Duration::from_millis(1));
    };
    engine.set_time(comp, 1.5).expect("set_time");
    let off = loop {
        match engine.request_current(comp, 0) {
            FrameStatus::Ready(r) => break r,
            FrameStatus::Pending { .. } => {}
            FrameStatus::Failed(e) => panic!("{e}"),
        }
        assert!(started.elapsed() < Duration::from_secs(60));
        thread::sleep(Duration::from_millis(1));
    };
    assert!(on.frame.rgba[centre] > 200, "the layer is on at 0.5 s");
    assert!(off.frame.rgba[centre] < 10, "and off at 1.5 s");
}

#[test]
fn dropping_the_engine_while_a_frame_renders_is_clean() {
    let (mut engine, comp) = red_comp();
    let _ = engine.request_frame(comp, 0.0, 0);
    let _ = engine.request_frame(comp, 0.5, 0);
    drop(engine);
}
