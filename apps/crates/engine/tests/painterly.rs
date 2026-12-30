use labsgraphics_doc::LayerContent;
use labsgraphics_engine::Session;
use serde_json::json;
#[test]
fn brush_in_hides_the_paint_and_keeps_the_original() {
    let mut s = Session::new();
    s.execute("file.new", json!({"width": 300, "height": 240})).unwrap();
    s.execute("layer.new.layer", json!({})).unwrap();
    s.execute("paint.stroke", json!({"points": [[20, 120], [280, 120]], "size": 90, "color": "#a0522d"})).unwrap();
    let pixels = |s: &Session, i: usize| {
        let d = &s.active().unwrap().doc;
        let LayerContent::Raster(f) = &d.layers[i].content else { panic!() };
        f.read_region(d.bounds())
    };
    let (original, before) = (pixels(&s, 1), s.active().unwrap().doc.layers.len());
    s.execute("layer.painterlyFinish", json!({"look": 2, "brushIn": true})).unwrap();
    let d = &s.active().unwrap().doc;
    assert_eq!(d.layers.len(), before + 1);
    assert_eq!(d.layers[2].mask.as_ref().unwrap().value(150, 120), 0.0);
    assert_eq!(pixels(&s, 1), original);
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(s.active().unwrap().doc.layers.len(), before);
}
