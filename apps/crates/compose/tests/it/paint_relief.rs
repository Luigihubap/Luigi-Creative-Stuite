//! Stage 2: the compositor lights a layer's paint thickness. Relief changes composited pixels
//! only where the thickness slopes; zero relief, a flat light-free layer and a layer without
//! thickness composite exactly as before; the stored colour is never altered.

use labsgraphics_color::{ColorMode, SampleType};
use labsgraphics_compose::{Buffer, render, render_tiled};
use labsgraphics_doc::{Document, Layer, LayerContent, PaintLight, paint_height_format};
use labsgraphics_geom::{Rect, Size};
use labsgraphics_raster::Surface;

const W: i32 = 64;

/// A mid-grey opaque layer; with thickness, a raised block over x 20..44, y 20..44.
fn doc(with_thickness: bool, light: PaintLight) -> Document {
    let mut d = Document::new("relief", Size::new(W as u32, W as u32), ColorMode::Rgb, SampleType::U8);
    let mut colour = Surface::new(d.pixel_format());
    colour.fill_rect(Rect::new(0, 0, W, W), &[0.5, 0.5, 0.5, 1.0]);
    let mut layer = Layer::new("paint", LayerContent::Raster(colour));
    if with_thickness {
        let mut h = Surface::new(paint_height_format());
        h.fill_rect(Rect::new(20, 20, 44, 44), &[0.8]);
        layer.paint_height = Some(h);
    }
    d.layers.push(layer);
    d.paint_light = light;
    d
}

fn light(azimuth: f32, relief: f32) -> PaintLight {
    PaintLight { azimuth, elevation: 40.0, relief }
}

fn all(b: &Buffer) -> Vec<[f32; 4]> {
    (0..W).flat_map(|y| (0..W).map(move |x| (x, y))).map(|(x, y)| b.get(x, y)).collect()
}

fn flat_grey(p: [f32; 4]) -> bool {
    p.iter().zip([0.5, 0.5, 0.5, 1.0]).all(|(a, b)| (a - b).abs() < 2.0 / 255.0)
}

#[test]
fn relief_changes_pixels_at_the_edges_of_raised_paint_and_nowhere_else() {
    let d = doc(true, light(135.0, 100.0));
    let b = render(&d, d.bounds());
    // The block's edge (a thickness step) is lit; its flat top and the bare canvas keep the colour.
    let lit = [(20, 30), (43, 30), (30, 20), (30, 43), (19, 30), (44, 30)].iter().filter(|(x, y)| !flat_grey(b.get(*x, *y))).count();
    assert!(lit >= 4, "the step around the raised paint is shaded ({lit} of 6 edge samples)");
    assert!(flat_grey(b.get(32, 32)), "the level top is not shaded: {:?}", b.get(32, 32));
    assert!(flat_grey(b.get(5, 5)), "bare canvas is not shaded: {:?}", b.get(5, 5));
    assert!(all(&b).iter().all(|p| p[3] == 1.0), "relief never changes alpha");
}

#[test]
fn the_light_makes_opposite_edges_light_and_dark_and_direction_matters() {
    let (a, c) = (doc(true, light(180.0, 100.0)), doc(true, light(0.0, 100.0)));
    let (ba, bc) = (render(&a, a.bounds()), render(&c, c.bounds()));
    // Light from the left: the left face of the block is brighter than the right face; swapping the light swaps them.
    let (la, ra) = (ba.get(20, 32)[0].max(ba.get(19, 32)[0]), ba.get(43, 32)[0].min(ba.get(44, 32)[0]));
    assert_ne!(all(&ba), all(&bc), "the light direction changes the composite");
    let (lc, rc) = (bc.get(20, 32)[0].min(bc.get(19, 32)[0]), bc.get(43, 32)[0].max(bc.get(44, 32)[0]));
    assert!(la > ra, "from the left, the left edge is brighter: {la} vs {ra}");
    assert!(rc > lc, "from the right, the right edge is brighter: {rc} vs {lc}");
}

#[test]
fn stronger_relief_shades_more_and_zero_relief_is_exactly_flat() {
    // Low strengths, so neither reaches the shading limit on this steep step.
    let (soft, strong, none) = (doc(true, light(135.0, 2.0)), doc(true, light(135.0, 10.0)), doc(true, light(135.0, 0.0)));
    let dev = |d: &Document| render(d, d.bounds()).px.iter().map(|p| (p[0] - 0.5).abs()).sum::<f32>();
    assert!(dev(&strong) > dev(&soft), "more relief, more shading");
    // Zero relief composites exactly like a layer that never had thickness.
    let plain = doc(false, light(135.0, 100.0));
    assert_eq!(all(&render(&none, none.bounds())), all(&render(&plain, plain.bounds())));
}

#[test]
fn a_layer_without_thickness_is_unchanged_by_any_light() {
    let base = doc(false, PaintLight::default());
    let reference = all(&render(&base, base.bounds()));
    for l in [light(0.0, 400.0), light(90.0, 100.0), light(300.0, 0.0), PaintLight { azimuth: 10.0, elevation: 5.0, relief: 400.0 }] {
        let d = doc(false, l);
        assert_eq!(all(&render(&d, d.bounds())), reference, "{l:?}");
    }
    assert!(reference.iter().copied().all(flat_grey));
}

#[test]
fn the_stored_colour_is_never_altered_by_lighting() {
    let d = doc(true, light(135.0, 400.0));
    let before = d.layers[0].surface().unwrap().clone();
    let _ = render(&d, d.bounds());
    let after = d.layers[0].surface().unwrap();
    for y in 0..W {
        for x in 0..W {
            assert_eq!(before.rgba(x, y), after.rgba(x, y), "{x},{y}");
        }
    }
    assert!(flat_grey(after.rgba(20, 30)) && flat_grey(after.rgba(19, 30)), "edge pixels keep the paint's own colour in storage");
}

#[test]
fn relief_is_the_same_whatever_the_render_tile_size() {
    // The slope reads one pixel beyond each tile, so a tile edge must not show as a seam.
    let d = doc(true, light(135.0, 100.0));
    let whole = all(&render_tiled(&d, d.bounds(), 256));
    for tile in [8, 13, 16, 32] {
        assert_eq!(all(&render_tiled(&d, d.bounds(), tile)), whole, "tile {tile}");
    }
}

#[test]
fn a_partial_render_matches_the_same_pixels_of_a_full_render() {
    let d = doc(true, light(135.0, 100.0));
    let full = render(&d, d.bounds());
    let part = render(&d, Rect::new(15, 15, 30, 30));
    for y in 15..30 {
        for x in 15..30 {
            assert_eq!(part.get(x, y), full.get(x, y), "{x},{y}");
        }
    }
}
