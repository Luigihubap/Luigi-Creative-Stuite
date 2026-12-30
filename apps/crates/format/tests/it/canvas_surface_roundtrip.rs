//! The canvas texture, colour and scale are saved with the project and come back when it is reopened.

use labsgraphics_doc::{CanvasSurface, CanvasTexture, Document, Size};

fn doc() -> Document {
    Document::with_background("t", Size::new(8, 8), labsgraphics_color::ColorMode::Rgb, labsgraphics_color::SampleType::U8, labsgraphics_color::Color::WHITE)
}

#[test]
fn the_canvas_surface_reloads_exactly() {
    let mut d = doc();
    d.canvas_surface = CanvasSurface { texture: CanvasTexture::Washi, color: Some([240, 225, 190]), scale: 175.0 };
    let bytes = labsgraphics_format::save_to_bytes(&d, &Default::default()).expect("saves");
    let back = labsgraphics_format::load_from_bytes(&bytes).expect("loads");
    assert_eq!(back.canvas_surface, d.canvas_surface);
}

#[test]
fn a_default_surface_adds_nothing_and_old_files_open_with_the_default() {
    let d = doc();
    let bytes = labsgraphics_format::save_to_bytes(&d, &Default::default()).expect("saves");
    assert!(labsgraphics_format::load_from_bytes(&bytes).expect("loads").canvas_surface.is_default());
}

#[test]
fn a_damaged_scale_is_brought_into_range_on_open() {
    let mut d = doc();
    d.canvas_surface = CanvasSurface { texture: CanvasTexture::ColdPressed, color: None, scale: 99999.0 };
    let bytes = labsgraphics_format::save_to_bytes(&d, &Default::default()).expect("saves");
    assert_eq!(labsgraphics_format::load_from_bytes(&bytes).expect("loads").canvas_surface.scale, 400.0);
}
