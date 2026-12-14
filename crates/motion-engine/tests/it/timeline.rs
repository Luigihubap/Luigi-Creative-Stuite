//! Stage 3C: the edits behind the timeline, checked against the real engine.

use labsgraphics_motion_engine::{CompSettings, ItemId, LayerAdd, MotionEngine, effect_catalog};

fn setup() -> (MotionEngine, ItemId, u64) {
    let mut e = MotionEngine::new();
    let comp = e.create_comp(&CompSettings { width: 160, height: 90, ..CompSettings::default() }).expect("comp");
    e.add_layer(LayerAdd::Solid).expect("solid");
    let layer = e.layer_details(comp)[0].id;
    (e, comp, layer)
}

#[test]
fn every_layer_kind_is_added_selected_and_has_four_rows() {
    let (mut e, comp, _) = setup();
    e.add_layer(LayerAdd::Shape).expect("shape");
    e.add_layer(LayerAdd::Text).expect("text");
    let layers = e.layer_details(comp);
    assert_eq!(layers.len(), 3);
    assert!(layers[0].selected);
    for l in &layers {
        assert_eq!(l.props.iter().map(|p| p.label).collect::<Vec<_>>(), ["Position", "Scale", "Rotation", "Opacity"]);
    }
}

#[test]
fn stopwatch_values_keys_select_ease_move_and_delete() {
    let (mut e, comp, layer) = setup();
    let path = "transform/opacity";
    e.toggle_stopwatch(layer, path).expect("animate");
    e.set_time(comp, 1.0).expect("time");
    e.set_property(layer, path, &[40.0], "a").expect("set");
    let opacity = |e: &mut MotionEngine| e.layer_details(comp)[0].props[3].clone();
    let p = opacity(&mut e);
    assert_eq!(p.value, [40.0]);
    assert_eq!(p.keys.iter().map(|k| k.seconds).collect::<Vec<_>>(), [0.0, 1.0]);
    e.select_key(layer, path, 1.0, false).expect("select");
    assert!(e.has_selected_keys() && opacity(&mut e).keys[1].selected);
    e.ease_selected("both").expect("ease");
    assert!(opacity(&mut e).keys[1].eased);
    e.ease_selected("linear").expect("linear");
    assert!(!opacity(&mut e).keys[1].eased);
    for which in ["in", "out", "hold"] {
        e.ease_selected(which).expect(which);
    }
    assert!(opacity(&mut e).keys[1].hold);
    e.move_key(layer, path, 1.0, 2.0).expect("move");
    assert_eq!(opacity(&mut e).keys[1].seconds, 2.0);
    e.select_key(layer, path, 2.0, false).expect("select");
    e.delete_selection().expect("delete key");
    assert_eq!(opacity(&mut e).keys.len(), 1);
    e.undo().expect("undo");
    assert_eq!(opacity(&mut e).keys.len(), 2);
    e.redo().expect("redo");
    e.toggle_key(layer, path).expect("toggle key");
}

#[test]
fn switches_modes_parent_matte_vector_values_and_effects() {
    let (mut e, comp, first) = setup();
    e.add_layer(LayerAdd::Shape).expect("shape");
    let top = e.layer_details(comp)[0].id;
    e.set_property(top, "transform/position", &[10.0, 20.0, 0.0], "p").expect("position");
    e.set_blend_mode(top, "Multiply").expect("mode");
    e.set_parent(top, Some(first)).expect("parent");
    e.set_matte(top, Some((first, "luma"))).expect("matte");
    for switch in ["video", "audio", "solo", "preserveTransparency", "lock"] {
        e.set_switch(top, switch, switch != "video").expect(switch);
    }
    let l = e.layer_details(comp)[0].clone();
    assert_eq!((l.blend_mode.as_str(), l.parent, l.matte.map(|m| m.0)), ("Multiply", Some(first), Some(first)));
    assert!(!l.video && l.solo && l.locked && l.preserve_transparency);
    e.select_layer(first, false).expect("select");
    let catalog = effect_catalog();
    let blur = catalog.iter().find(|c| c.1 == "Gaussian Blur").expect("effect");
    e.apply_effect(blur.2).expect("apply");
    e.delete_selection().expect("delete layer");
    assert_eq!(e.layer_details(comp).len(), 1);
}
