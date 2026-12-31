use labsgraphics_doc::LayerContent;
use labsgraphics_engine::Session;
use serde_json::json;

#[test]
fn one_click_adds_one_layer_and_keeps_the_original() {
    for (bristle, oil) in [(false, false), (true, false), (false, true)] {
        let mut s = Session::new();
        s.execute("file.new", json!({"width": 300, "height": 400})).unwrap();
        s.execute("layer.new.layer", json!({})).unwrap();
        s.execute("paint.stroke", json!({"points": [[60, 200], [240, 200]], "size": 120, "color": "#8a4a30"})).unwrap();
        let pixels = |s: &Session, i: usize| {
            let d = &s.active().unwrap().doc;
            let LayerContent::Raster(f) = &d.layers[i].content else { panic!() };
            f.read_region(d.bounds())
        };
        let (original, before) = (pixels(&s, 1), s.active().unwrap().doc.layers.len());
        s.execute("layer.skinSmudge", json!({"bristle": bristle, "oil": oil})).unwrap();
        assert_eq!(s.active().unwrap().doc.layers.len(), before + 1);
        assert_eq!(pixels(&s, 1), original);
        let first = pixels(&s, before);
        // A second click reads the picture, not the first smudge.
        s.execute("layer.skinSmudge", json!({"bristle": bristle, "oil": oil})).unwrap();
        assert_eq!(pixels(&s, before + 1), first);
        s.execute("edit.undo", json!({})).unwrap();
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(s.active().unwrap().doc.layers.len(), before);
    }
}
