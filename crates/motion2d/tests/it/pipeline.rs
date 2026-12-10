//! Stage 1B: the project, path, text and raster modules working with the Stage 1A time, geom, color
//! and keyframe modules.

use luigi_motion2d::color::Label;
use luigi_motion2d::geom::{Mat3, Vec2};
use luigi_motion2d::keyframe::{Keyframe, ShapePath, TextDoc, Value};
use luigi_motion2d::path::{FillRule, fill_coverage, from_kurbo, to_kurbo};
use luigi_motion2d::project::build::{self, Ids};
use luigi_motion2d::project::{Comp, ItemId, ItemKind, LayerSource, Project, Solid};
use luigi_motion2d::raster::{Image, gaussian_blur};
use luigi_motion2d::text::{fonts, layout_doc};
use luigi_motion2d::time::{FrameRate, TICKS_PER_SECOND, Tick};

fn project_with_solid_layer() -> (Project, ItemId) {
    let mut p = Project::default();
    let comp = Comp::new(1280, 720, FrameRate::FPS_24, Tick::from_seconds_f64(5.0));
    let cid = p.add_item("Main", Label::None, None, ItemKind::Comp(comp.clone().into()));
    let sid = p.add_item("Blue", Label::None, None, ItemKind::Solid(Solid { color: [0.0, 0.0, 1.0], width: 1280, height: 720, pixel_aspect: 1.0 }));
    let layer = build::layer(&mut p, &comp, "Blue 1", LayerSource::Solid { item: sid }, (1280, 720), None);
    let Some(c) = p.comp_mut(cid) else { panic!("the composition was just added") };
    c.layers.push(layer);
    (p, cid)
}

#[test]
fn a_layer_property_animates_with_keyframes_and_frame_times() {
    let (mut p, cid) = project_with_solid_layer();
    let rate = FrameRate::FPS_24;
    let Some(comp) = p.comp_mut(cid) else { panic!("composition exists") };
    let Some(prop) = comp.layers[0].props.prop_mut("transform/opacity") else { panic!("every layer has an opacity") };
    prop.keys = vec![Keyframe::new(rate.tick_of(0), Value::Scalar(0.0)), Keyframe::new(rate.tick_of(48), Value::Scalar(100.0))];
    assert!(prop.is_animated());
    let at = |f: i64| match prop.value_at(rate.tick_of(f)) {
        Value::Scalar(v) => v,
        other => panic!("opacity is a scalar, got {other:?}"),
    };
    assert!(at(0) < at(24) && at(24) < at(48), "{} < {} < {}", at(0), at(24), at(48));
}

#[test]
fn a_project_with_animation_survives_a_save_and_load() {
    let (mut p, cid) = project_with_solid_layer();
    let Some(comp) = p.comp_mut(cid) else { panic!("composition exists") };
    let Some(prop) = comp.layers[0].props.prop_mut("transform/position") else { panic!("every layer has a position") };
    prop.keys =
        vec![Keyframe::new(Tick::ZERO, Value::Vec3([0.0, 0.0, 0.0])), Keyframe::new(Tick(2 * TICKS_PER_SECOND), Value::Vec3([300.0, 200.0, 0.0])).hold()];
    let Ok(text) = p.to_file_json() else { panic!("a plain project saves") };
    let Ok(back) = Project::from_json(&text) else { panic!("a saved project loads") };
    let Some(loaded) = back.comp(cid) else { panic!("the composition is still there") };
    assert_eq!(loaded.layers.len(), 1);
    assert_eq!(loaded.layers[0].name, "Blue 1");
    let Some(prop) = loaded.layers[0].props.prop("transform/position") else { panic!("position survives") };
    assert_eq!(prop.keys.len(), 2);
    assert_eq!(prop.keys[1].time, Tick(2 * TICKS_PER_SECOND));
    assert_eq!(prop.keys[1].value, Value::Vec3([300.0, 200.0, 0.0]));
}

#[test]
fn hostile_project_text_is_refused_not_panicked_on() {
    for text in ["", "{", "null", "[]", "{\"schema\": 1e999}", &"[".repeat(10_000)] {
        assert!(Project::from_json(text).is_err(), "{:.20} should not load", text);
    }
}

#[test]
fn a_keyframe_shape_path_round_trips_through_the_path_module_and_fills_pixels() {
    let mask_path = ShapePath::rect([32.0, 32.0], 40.0, 20.0);
    let bez = to_kurbo(&mask_path);
    let back = from_kurbo(&bez);
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].vertices.len(), mask_path.vertices.len());

    let small = fill_coverage(std::slice::from_ref(&bez), &Mat3::IDENTITY, 64, 64, FillRule::NonZero);
    let double = Mat3::scale(Vec2 { x: 1.5, y: 1.5 }) * Mat3::translate(Vec2 { x: -16.0, y: -16.0 });
    let big = fill_coverage(std::slice::from_ref(&bez), &double, 64, 64, FillRule::NonZero);
    let area = |m: &luigi_motion2d::raster::Mask| m.data.iter().map(|&v| f64::from(v)).sum::<f64>();
    assert!(area(&small) > 0.0, "the rectangle covers pixels");
    assert!(area(&big) > area(&small), "a scaled-up rectangle covers more: {} vs {}", area(&big), area(&small));
    // The centre of the rectangle is covered, a corner of the canvas is not.
    assert!(small.data[32 * 64 + 32] > 0.99);
    assert!(small.data[0] < 0.01);
}

#[test]
fn text_documents_lay_out_into_glyph_outlines_that_grow_with_the_text() {
    fonts::scan_system();
    let doc = |t: &str| TextDoc { text: t.into(), size: 40.0, ..Default::default() };
    let short = layout_doc(&doc("Hi"));
    let long = layout_doc(&doc("Hi there, Luigi"));
    assert!(!short.glyphs.is_empty());
    assert!(long.glyphs.len() > short.glyphs.len());
    assert!(long.bounds[2] - long.bounds[0] > short.bounds[2] - short.bounds[0], "longer text is wider");
    assert!(short.glyphs.iter().any(|g| !g.path.is_empty()), "letters have outlines");
    assert_eq!(layout_doc(&doc("")).glyphs.len(), 0);
}

#[test]
fn blurring_a_raster_spreads_energy_without_creating_or_losing_much_of_it() {
    let mut img = Image::new(33, 33);
    img.set(16, 16, [1.0, 1.0, 1.0, 1.0]);
    let blurred = gaussian_blur(&img, 2.0, 2.0, false);
    assert_eq!((blurred.width, blurred.height), (33, 33));
    let centre = blurred.data[blurred.idx(16, 16)][0];
    let near = blurred.data[blurred.idx(17, 16)][0];
    assert!(centre < 1.0 && near > 0.0 && centre > near, "centre {centre}, neighbour {near}");
    let total: f64 = blurred.data.iter().map(|p| f64::from(p[0])).sum();
    assert!((total - 1.0).abs() < 0.05, "energy is conserved: {total}");
}

#[test]
fn project_ids_are_unique_across_builders() {
    let mut next = 1u64;
    let mut ids = Ids(&mut next);
    let a = build::transform(&mut ids, [0.0, 0.0], [10.0, 10.0]);
    let b = build::transform(&mut ids, [0.0, 0.0], [20.0, 20.0]);
    let Some(pa) = a.prop("position") else { panic!("transform has position") };
    let Some(pb) = b.prop("position") else { panic!("transform has position") };
    assert_ne!(pa.uid, pb.uid);
}
