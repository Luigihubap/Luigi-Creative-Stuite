//! Paint relief looks the same at every reduction: each reduced path averages the lit pixels
//! rather than lighting a shrunken copy or skipping the light.

use labsgraphics_color::{ColorMode, SampleType};
use labsgraphics_compose::{Buffer, proxy::proxy_document, render, render_reduced_by, viewport};
use labsgraphics_doc::{Document, Layer, LayerContent, PaintLight, Size, paint_height_format};
use labsgraphics_geom::Rect;
use labsgraphics_raster::{Interrupt, Surface};

const W: i32 = 512;

/// Uniform grey paint (one colour everywhere) with 16 px wide raised ridges every 32 px.
fn ridged() -> Document {
    let mut d = Document::new("zoom", Size::new(W as u32, W as u32), ColorMode::Rgb, SampleType::U8);
    let mut colour = Surface::new(d.pixel_format());
    colour.fill_rect(Rect::new(0, 0, W, W), &[0.5, 0.5, 0.5, 1.0]);
    let mut height = Surface::new(paint_height_format());
    for x in (8..W).step_by(32) {
        for step in 0..8 {
            height.fill_rect(Rect::new(x + step, 0, x + 16 - step, W), &[0.1 * (step + 1) as f32]);
        }
    }
    let mut layer = Layer::new("paint", LayerContent::Raster(colour));
    layer.paint_height = Some(height);
    d.layers.push(layer);
    d.paint_light = PaintLight { azimuth: 180.0, elevation: 40.0, relief: 100.0 };
    d
}

fn contrast(b: &Buffer) -> f32 {
    let (lo, hi) = b.px.iter().fold((1.0f32, 0.0f32), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])));
    hi - lo
}

fn average(b: &Buffer, f: i32, x: i32, y: i32) -> f32 {
    let mut sum = 0.0;
    for dy in 0..f {
        for dx in 0..f {
            sum += b.get(x * f + dx, y * f + dy)[0];
        }
    }
    sum / (f * f) as f32
}

#[test]
fn every_reduction_shows_the_average_of_the_lit_paint() {
    let d = ridged();
    let full = render(&d, d.bounds());
    assert!(contrast(&full) > 0.1, "the ridges are shaded at 100 %");
    for f in [2, 4] {
        let reduced = render_reduced_by(&d, d.bounds(), f);
        let page = viewport::render_page(&d, d.bounds(), f, Interrupt::NONE).unwrap();
        let preview = viewport::preview_page(&d, d.bounds(), f, Interrupt::NONE).unwrap();
        for (name, b) in [("reduced", &reduced), ("page", &page), ("preview", &preview)] {
            assert!(contrast(b) > 0.05, "{name} at 1/{f} looks flat: {}", contrast(b));
            for y in [0, 7, W / f as i32 - 1] {
                for x in 0..W / f as i32 {
                    let (got, want) = (b.get(x, y)[0], average(&full, f as i32, x, y));
                    assert!((got - want).abs() < 2.0 / 255.0, "{name} 1/{f} at {x},{y}: {got} vs {want}");
                }
            }
        }
    }
}

#[test]
fn a_proxy_shrinks_the_thickness_with_the_colour() {
    let d = ridged();
    let p = proxy_document(&d, 4);
    let h = p.layers[0].paint_height.as_ref().unwrap();
    assert!(h.content_bounds().x1 <= (W / 4 + 256).min(W / 2), "thickness left at full size: {:?}", h.content_bounds());
    assert!(contrast(&render(&p, p.bounds())) > 0.05);
}
