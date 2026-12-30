//! Painted Background Studio through a full session.
use labsgraphics_doc::LayerContent;
use labsgraphics_engine::Session;
use serde_json::json;
const APPLY: &str = "layer.paintedBackground";

fn doc(w: u32, h: u32) -> Session {
    let mut s = Session::new();
    s.execute("file.new", json!({"width": w, "height": h})).unwrap();
    s.execute("layer.new.layer", json!({"name": "Portrait"})).unwrap();
    s
}
fn pixels(s: &Session, i: usize) -> Vec<f32> {
    let d = &s.active().unwrap().doc;
    let LayerContent::Raster(f) = &d.layers[i].content else { panic!("not raster") };
    f.read_region(d.bounds())
}
#[test]
fn keeps_hand_painting_layers_and_undo_and_psd_pixels() {
    let mut s = doc(640, 480);
    s.execute(APPLY, json!({"style": 3})).unwrap();
    s.execute("edit.fill", json!({"contents": "color", "color": "#3366cc"})).unwrap();
    let first = pixels(&s, 1);
    let before = s.active().unwrap().doc.layers.len();
    s.execute(APPLY, json!({"style": 44})).unwrap();
    let d = &s.active().unwrap().doc;
    assert_eq!(d.layers.len(), before + 1);
    assert_eq!(d.layers.last().unwrap().name, "Portrait");
    assert!(!d.layers[1].visible);
    assert_eq!(pixels(&s, 1), first);
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(s.active().unwrap().doc.layers.len(), before);
    assert!(s.active().unwrap().doc.layers[1].visible);
    let dir = std::env::temp_dir();
    for ext in ["png", "psd"] { s.execute("file.saveACopy", json!({"path": dir.join(format!("pbg.{ext}"))})).unwrap(); }
    let bounds = s.active().unwrap().doc.bounds();
    let psd = labsgraphics_io::import("pbg.psd", &std::fs::read(dir.join("pbg.psd")).unwrap()).unwrap().document;
    assert_eq!(psd.bounds(), bounds);
    let back = psd.layers.iter().find(|l| l.name.starts_with("Painted")).expect("background layer in PSD");
    let LayerContent::Raster(f) = &back.content else { panic!("not raster") };
    assert_eq!(f.read_region(bounds), first);
    let png = labsgraphics_io::import("pbg.png", &std::fs::read(dir.join("pbg.png")).unwrap()).unwrap().document;
    assert_eq!(png.bounds(), bounds);
    let LayerContent::Raster(f) = &png.layers[0].content else { panic!("not raster") };
    assert_eq!(f.read_region(bounds), first);
}

#[test]
#[ignore = "slow: run with --ignored"]
fn nine_thousand_square() {
    let mut s = doc(9000, 9000);
    s.execute(APPLY, json!({"style": 25, "blur": 1.0})).unwrap();
    let d = &s.active().unwrap().doc;
    let LayerContent::Raster(f) = &d.layers[1].content else { panic!() };
    let mut px = [0.0; 64];
    f.read_pixel(8999, 8999, &mut px);
    assert!(px[3] > 0.99);
}
