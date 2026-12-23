//! Paint thickness (`Layer::paint_height`) follows the colour through every canvas geometry change.

use labsgraphics_color::{ColorMode, SampleType};
use labsgraphics_doc::{Document, Layer, LayerContent, Size, paint_height_format};
use labsgraphics_geom::Rect;
use labsgraphics_raster::Surface;
use serde_json::{Value, json};

use crate::Session;

const BLOCK: Rect = Rect { x0: 12, y0: 8, x1: 28, y1: 20 };

/// An off-centre block of paint with thickness on a transparent layer, so a mirrored or unmoved
/// height map can't pass. With `background`, the block is painted on an opaque Background.
fn session(background: bool) -> Session {
    let mut doc = Document::new("relief", Size::new(64, 48), ColorMode::Rgb, SampleType::U8);
    let mut colour = Surface::new(doc.pixel_format());
    if background {
        colour.fill_rect(Rect::new(0, 0, 64, 48), &[1.0, 1.0, 1.0, 1.0]);
    }
    colour.fill_rect(BLOCK, &[0.5, 0.0, 0.0, 1.0]);
    let mut height = Surface::new(paint_height_format());
    height.fill_rect(BLOCK, &[0.8]);
    let mut layer = Layer::new(if background { "Background" } else { "paint" }, LayerContent::Raster(colour));
    if background {
        layer.locks.transparency = true;
        layer.locks.position = true;
    }
    layer.paint_height = Some(height);
    doc.layers.push(layer);
    let mut s = crate::session();
    s.add_document(doc, None);
    s
}

fn doc(s: &Session) -> &Document {
    &s.active().unwrap().doc
}

fn run(s: &mut Session, cmd: &str, p: Value) {
    s.execute(cmd, p).unwrap_or_else(|e| panic!("{cmd}: {e}"));
}

/// The bounds of the red paint and of the raised thickness, inside the canvas.
fn bounds(d: &Document) -> (Rect, Rect) {
    let layer = &d.layers[0];
    let colour = layer.surface().unwrap();
    let height = layer.paint_height.as_ref().unwrap();
    let grow = |r: Rect, x: i32, y: i32| if r.is_empty() { Rect::new(x, y, x + 1, y + 1) } else { r.union(&Rect::new(x, y, x + 1, y + 1)) };
    let (mut c, mut h) = (Rect::EMPTY, Rect::EMPTY);
    for y in 0..d.size.height as i32 {
        for x in 0..d.size.width as i32 {
            let p = colour.pixel(x, y);
            if p[3] > 0.5 && p[1] < 0.5 {
                c = grow(c, x, y);
            }
            if height.pixel(x, y)[0] > 0.4 {
                h = grow(h, x, y);
            }
        }
    }
    (c, h)
}

fn aligned(d: &Document, what: &str) {
    let (c, h) = bounds(d);
    assert!(!h.is_empty(), "{what}: the thickness was lost");
    for (a, b) in [(c.x0, h.x0), (c.y0, h.y0), (c.x1, h.x1), (c.y1, h.y1)] {
        assert!((a - b).abs() <= 1, "{what}: colour {c:?} and thickness {h:?} disagree");
    }
    assert_eq!(d.layers[0].paint_height.as_ref().unwrap().format(), paint_height_format(), "{what}: format");
}

#[test]
fn thickness_follows_every_canvas_change_and_undo() {
    let cases = [
        ("image.imageSize", json!({"width": 192, "height": 144})),
        ("image.imageSize", json!({"width": 32, "height": 24})),
        ("image.imageSize", json!({"width": 96, "height": 48, "resample": "nearest"})),
        ("image.canvasSize", json!({"width": 100, "height": 90, "anchor": "bottomRight"})),
        ("image.canvasSize", json!({"width": 40, "height": 32, "anchor": "topLeft"})),
        ("image.crop", json!({"x": 6, "y": 4, "width": 40, "height": 30})),
        ("image.crop", json!({"x": -10, "y": -6, "width": 80, "height": 60, "deleteCroppedPixels": false})),
        ("image.crop", json!({"x": 4, "y": 2, "width": 40, "height": 30, "targetWidth": 120, "targetHeight": 90})),
        ("image.crop", json!({"x": 2, "y": 2, "width": 56, "height": 40, "angle": 12})),
        ("image.imageRotation.flipCanvasHorizontal", json!({})),
        ("image.imageRotation.flipCanvasVertical", json!({})),
        ("image.rotation.arbitrary", json!({"angle": 90})),
        ("image.rotation.arbitrary", json!({"angle": 180})),
        ("image.rotation.arbitrary", json!({"angle": 30})),
        ("image.perspectiveCrop", json!({"corners": [[4.0, 2.0], [52.0, 2.0], [52.0, 38.0], [4.0, 38.0]], "width": 96, "height": 72})),
    ];
    for background in [false, true] {
        for (cmd, p) in &cases {
            let what = format!("{cmd} {p} (background {background})");
            let mut s = session(background);
            let before = doc(&s).layers[0].paint_height.clone().unwrap();
            run(&mut s, cmd, p.clone());
            aligned(doc(&s), &what);
            let after = bounds(doc(&s)).1;
            run(&mut s, "edit.undo", json!({}));
            aligned(doc(&s), &what);
            let restored = doc(&s).layers[0].paint_height.as_ref().unwrap();
            assert_eq!(restored.read_region(Rect::new(0, 0, 64, 48)), before.read_region(Rect::new(0, 0, 64, 48)), "{what}: undo");
            run(&mut s, "edit.redo", json!({}));
            assert_eq!(bounds(doc(&s)).1, after, "{what}: redo");
        }
    }
}

#[test]
fn trim_moves_thickness_with_the_paint() {
    let mut s = session(false);
    run(&mut s, "image.trim", json!({}));
    aligned(doc(&s), "trim");
}

#[test]
fn image_size_keeps_the_relief_depth_and_survives_save_and_reopen() {
    let mut s = session(false);
    let relief = doc(&s).paint_light.relief;
    run(&mut s, "image.imageSize", json!({"percent": 300}));
    let d = doc(&s);
    assert!((d.paint_light.relief - relief * 3.0).abs() < 0.5, "relief strength follows the scale: {}", d.paint_light.relief);
    let peak = d.layers[0].paint_height.as_ref().unwrap().pixel(60, 42)[0];
    assert!((peak - 0.8).abs() < 0.01, "the stored thickness is not flattened or clipped: {peak}");

    let bytes = labsgraphics_format::save_to_bytes(d, &Default::default()).unwrap();
    let back = labsgraphics_format::load_from_bytes(&bytes).unwrap();
    assert_eq!(back.paint_light, d.paint_light);
    aligned(&back, "reopened");

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(doc(&s).paint_light.relief, relief);
}

#[test]
fn depth_conversion_and_plain_documents_are_left_alone() {
    let mut s = session(false);
    run(&mut s, "image.mode.bits16", json!({}));
    assert_eq!(doc(&s).layers[0].paint_height.as_ref().unwrap().format(), paint_height_format());

    let mut bare = doc(&session(false)).clone();
    bare.layers[0].paint_height = None;
    let mut plain = crate::session();
    plain.add_document(bare, None);
    let relief = doc(&plain).paint_light.relief;
    run(&mut plain, "image.imageSize", json!({"percent": 200}));
    assert_eq!(doc(&plain).paint_light.relief, relief, "a document without thickness keeps its light");
}
