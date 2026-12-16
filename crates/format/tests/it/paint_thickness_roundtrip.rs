//! Stage 2: a layer's paint thickness (height map) and the document's Paint Lighting survive
//! save and open, stay apart from the colour, and old documents without them still open.

use labsgraphics_color::{ColorMode, SampleType};
use labsgraphics_doc::{Document, Layer, LayerContent, PaintLight, Size, paint_height_format};
use labsgraphics_geom::Rect;
use labsgraphics_raster::Surface;

fn doc_with_thickness() -> Document {
    let mut doc = Document::new("Impasto", Size::new(300, 200), ColorMode::Rgb, SampleType::U8);
    let mut colour = Surface::new(doc.pixel_format());
    colour.fill_rect(Rect::new(0, 0, 300, 200), &[0.1, 0.2, 0.9, 1.0]);
    colour.fill_rect(Rect::new(100, 80, 200, 120), &[0.95, 0.85, 0.05, 1.0]);
    let mut layer = Layer::new("Paint", LayerContent::Raster(colour));
    // A thickness patch that crosses a tile boundary, with varied heights.
    let mut h = Surface::new(paint_height_format());
    h.fill_rect(Rect::new(100, 80, 200, 120), &[0.5]);
    h.fill_rect(Rect::new(120, 90, 180, 100), &[0.9]);
    layer.paint_height = Some(h);
    doc.layers.push(layer);
    doc.paint_light = PaintLight { azimuth: 210.0, elevation: 33.0, relief: 175.0 };
    doc
}

#[test]
fn thickness_and_lighting_round_trip() {
    let doc = doc_with_thickness();
    let bytes = labsgraphics_format::save_to_bytes(&doc, &Default::default()).unwrap();
    let back = labsgraphics_format::load_from_bytes(&bytes).unwrap();
    assert_eq!(back.paint_light, doc.paint_light, "lighting reloads exactly");
    let (a, b) = (doc.layers[0].paint_height.as_ref().unwrap(), back.layers[0].paint_height.as_ref().expect("thickness reloads"));
    assert_eq!(b.format(), paint_height_format());
    for (x, y) in [(0, 0), (99, 79), (100, 80), (125, 95), (150, 95), (199, 119), (250, 150)] {
        assert_eq!(a.rgba(x, y), b.rgba(x, y), "thickness at {x},{y}");
    }
    let (ca, cb) = (doc.layers[0].surface().unwrap(), back.layers[0].surface().unwrap());
    for (x, y) in [(0, 0), (150, 100), (250, 150)] {
        assert_eq!(ca.rgba(x, y), cb.rgba(x, y), "colour at {x},{y} is unchanged by the thickness");
    }
}

#[test]
fn default_lighting_and_no_thickness_open_as_defaults() {
    let mut doc = doc_with_thickness();
    doc.layers[0].paint_height = None;
    doc.paint_light = PaintLight::default();
    let bytes = labsgraphics_format::save_to_bytes(&doc, &Default::default()).unwrap();
    let back = labsgraphics_format::load_from_bytes(&bytes).unwrap();
    assert!(back.layers[0].paint_height.is_none());
    assert!(back.paint_light.is_default());
}

#[test]
fn a_thickness_surface_in_the_wrong_format_is_dropped_on_open_and_colour_is_kept() {
    let mut doc = doc_with_thickness();
    // Not the 16-bit gray the height map must be: it must not be read back as thickness.
    let mut wrong = Surface::new(doc.pixel_format());
    wrong.fill_rect(Rect::new(0, 0, 300, 200), &[0.5, 0.5, 0.5, 1.0]);
    doc.layers[0].paint_height = Some(wrong);
    let bytes = labsgraphics_format::save_to_bytes(&doc, &Default::default()).unwrap();
    let back = labsgraphics_format::load_from_bytes(&bytes).unwrap();
    assert!(back.layers[0].paint_height.is_none());
    assert_eq!(back.layers[0].surface().unwrap().rgba(150, 100), doc.layers[0].surface().unwrap().rgba(150, 100));
}
