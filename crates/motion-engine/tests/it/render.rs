//! The real EffectCraft engine creates compositions, adds a layer and renders frames, all through its own command
//! API and `Session::render_rgba8`.

use effectcraft_engine::project::ItemId;
use labsgraphics_motion_engine::{CompSettings, LayerKind, MotionEngine, MotionError};

fn settings() -> CompSettings {
    CompSettings { name: "Proof".to_owned(), width: 320, height: 180, duration: 2.0, ..CompSettings::default() }
}

#[test]
fn engine_renders_a_solid_layer_through_its_command_api() {
    let mut engine = MotionEngine::new();
    let comp = engine.create_comp(&settings()).expect("comp.new");

    // The composition exists in the engine's own project.
    let c = engine.session().project.comp(comp).expect("the project holds the composition");
    assert_eq!((c.width, c.height), (320, 180));

    // A frame of the empty composition: the engine's background only.
    let empty = engine.render_frame(comp, 0.0, 0).expect("render empty comp");
    assert_eq!((empty.width, empty.height), (320, 180));
    assert_eq!(empty.rgba.len(), 320 * 180 * 4);

    // A red solid through `layer.newSolid`, rendered over it.
    engine.add_solid("Red", "#ff0000").expect("layer.newSolid");
    let frame = engine.render_frame(comp, 0.0, 0).expect("render");
    assert_eq!((frame.width, frame.height), (320, 180));
    assert_eq!(frame.rgba.len(), 320 * 180 * 4, "the pixel buffer holds width x height RGBA pixels");
    assert!(!frame.rgba.is_empty());
    assert!(frame.rgba.iter().any(|b| *b != 0), "the frame is not all zero bytes");

    // The solid fills the frame: its centre pixel is red.
    let at = (90 * 320 + 160) * 4;
    let px = &frame.rgba[at..at + 4];
    assert!(px[0] > 200 && px[1] < 40 && px[2] < 40, "centre pixel is red, got {px:?}");
    assert_eq!(px[3], 255, "opaque");
    assert_ne!(frame.rgba, empty.rgba, "adding the layer changed the rendered frame");
}

#[test]
fn render_without_a_composition_is_an_error() {
    let engine = MotionEngine::new();
    assert!(engine.render_frame(ItemId(999), 0.0, 0).is_err());
}

#[test]
fn a_new_composition_gets_the_settings_given_and_a_black_background() {
    let mut engine = MotionEngine::new();
    assert!(engine.active_comp().is_none(), "no composition until one is created");
    let id = engine
        .create_comp(&CompSettings { name: "Promo".to_owned(), width: 640, height: 360, fps: 25.0, start_timecode: "00:00:02:00".to_owned(), duration: 4.0, ..CompSettings::default() })
        .expect("create");
    let info = engine.active_comp().expect("the new composition is active");
    assert_eq!(info.id, id);
    assert_eq!((info.name.as_str(), info.width, info.height), ("Promo", 640, 360));
    assert!((info.fps - 25.0).abs() < 1e-9);
    assert_eq!(info.start_timecode, "00:00:02:00");
    assert_eq!(info.duration_timecode, "00:00:04:00");
    assert!((info.duration_seconds - 4.0).abs() < 1e-9);
    assert_eq!(info.background, [0.0, 0.0, 0.0], "black by default");
    assert!(info.layers.is_empty());
    // The empty composition renders its black background.
    let frame = engine.render_frame(id, 0.0, 0).expect("render");
    assert!(frame.rgba.chunks_exact(4).all(|p| p == [0, 0, 0, 255]));
}

#[test]
fn the_background_setting_reaches_the_render() {
    let mut engine = MotionEngine::new();
    let id = engine.create_comp(&CompSettings { width: 64, height: 64, background: [1.0, 1.0, 1.0], ..CompSettings::default() }).expect("create");
    let frame = engine.render_frame(id, 0.0, 0).expect("render");
    assert!(frame.rgba.chunks_exact(4).all(|p| p == [255, 255, 255, 255]));
}

#[test]
fn layers_are_listed_with_their_names() {
    let mut engine = MotionEngine::new();
    let id = engine.create_comp(&settings()).expect("create");
    engine.add_solid("Backdrop", "#102030").expect("solid");
    engine.add_solid("Overlay", "#ffffff").expect("solid");
    let info = engine.comp_info(id).expect("info");
    let names: Vec<&str> = info.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names.len(), 2);
    assert!(names.iter().any(|n| n.contains("Backdrop")) && names.iter().any(|n| n.contains("Overlay")), "{names:?}");
    assert!(info.layers.iter().all(|l| l.kind == LayerKind::Solid && l.out_seconds > l.in_seconds));
}

#[test]
fn compositions_can_be_listed_and_selected() {
    let mut engine = MotionEngine::new();
    let a = engine.create_comp(&CompSettings { name: "A".to_owned(), ..settings() }).expect("a");
    let b = engine.create_comp(&CompSettings { name: "B".to_owned(), ..settings() }).expect("b");
    assert_eq!(engine.active_comp().map(|c| c.id), Some(b), "the newest is active");
    let comps = engine.comps();
    assert_eq!(comps.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(), ["A", "B"]);
    engine.select_comp(a).expect("select");
    assert_eq!(engine.active_comp().map(|c| c.id), Some(a));
    assert!(matches!(engine.select_comp(ItemId(9999)), Err(MotionError::NoComp)));
    assert_eq!(engine.active_comp().map(|c| c.id), Some(a), "a refused selection changes nothing");
}

#[test]
fn bad_settings_are_refused_before_the_engine_is_asked() {
    let mut engine = MotionEngine::new();
    let bad = [
        CompSettings { name: "  ".to_owned(), ..CompSettings::default() },
        CompSettings { width: 3, ..CompSettings::default() },
        CompSettings { height: 100_000, ..CompSettings::default() },
        CompSettings { fps: 0.0, ..CompSettings::default() },
        CompSettings { fps: f64::NAN, ..CompSettings::default() },
        CompSettings { fps: 5000.0, ..CompSettings::default() },
        CompSettings { duration: 0.0, ..CompSettings::default() },
        CompSettings { duration: 100_000.0, ..CompSettings::default() },
        CompSettings { start_timecode: "soon".to_owned(), ..CompSettings::default() },
        CompSettings { background: [2.0, 0.0, 0.0], ..CompSettings::default() },
    ];
    for s in &bad {
        assert!(matches!(engine.create_comp(s), Err(MotionError::Settings(_))), "{s:?} should be refused");
    }
    assert!(engine.comps().is_empty(), "nothing was created");
    assert_eq!(engine.revision(), 0, "the engine was never asked");
    assert!(CompSettings::default().validate().is_ok());
}

#[test]
fn an_engine_error_is_returned_not_raised() {
    let mut engine = MotionEngine::new();
    // No composition is open, so the layer command fails; the session stays usable.
    assert!(matches!(engine.add_solid("Nope", "#ff0000"), Err(MotionError::Command { command: "layer.newSolid", .. })));
    assert!(engine.create_comp(&settings()).is_ok());
}

#[test]
fn an_unchanged_composition_is_not_rendered_again() {
    let mut engine = MotionEngine::new();
    let id = engine.create_comp(&settings()).expect("create");
    let first = engine.render_cached(id, 0.0, 0).expect("render");
    let again = engine.render_cached(id, 0.0, 0).expect("cached");
    assert_eq!(first.frame_id, again.frame_id, "same frame, no new render");
    assert!(std::sync::Arc::ptr_eq(&first.frame, &again.frame));
    // A different size, another time and an edit each render anew.
    let small = engine.render_cached(id, 0.0, 100).expect("render small");
    assert_ne!(small.frame_id, first.frame_id);
    assert_eq!(small.frame.width, 100);
    let later = engine.render_cached(id, 1.0, 100).expect("render later");
    assert_ne!(later.frame_id, small.frame_id);
    engine.add_solid("Red", "#ff0000").expect("solid");
    let edited = engine.render_cached(id, 1.0, 100).expect("render edited");
    assert_ne!(edited.frame_id, later.frame_id, "an edit invalidates the cache");
    assert_ne!(edited.frame.rgba, later.frame.rgba);
}

#[test]
fn rendering_a_missing_composition_is_an_error_not_a_panic() {
    let mut engine = MotionEngine::new();
    assert!(engine.render_cached(ItemId(42), 0.0, 0).is_err());
}
