//! Acrylic mixes its loaded and picked-up colours like pigments; the plain Mixer Brush does not.

use super::*;
use crate::impasto::{mix_paint, rgb_to_hsv};
use crate::mixer::{MixerSettings, MixerState, apply_mixer_stroke};
use labsgraphics_color::PixelFormat;
use labsgraphics_raster::Surface;
use labsgraphics_geom::Rect;

const BLUE: [f32; 3] = [0.05, 0.2, 0.9];
const YELLOW: [f32; 3] = [0.95, 0.85, 0.05];

#[test]
fn two_strong_colours_mix_as_pigment() {
    let m = rgb_to_hsv(mix_paint(YELLOW, BLUE, 0.5));
    assert!((80.0..170.0).contains(&m[0]) && m[1] > 0.3, "{m:?}");
}

#[test]
fn white_and_black_tint_and_shade_as_before() {
    let red = [0.8, 0.1, 0.1];
    for other in [[1.0, 1.0, 1.0], [0.0, 0.0, 0.0], [0.5, 0.5, 0.5]] {
        let m = mix_paint(red, other, 0.5);
        for c in 0..3 {
            assert!((m[c] - (red[c] + other[c]) / 2.0).abs() < 1e-6, "{other:?}: {m:?}");
        }
    }
}

/// Yellow paint dragged through a blue canvas; returns a pixel along the stroke.
fn yellow_over_blue(acrylic: bool) -> [f32; 4] {
    let mut s = Surface::new(PixelFormat::RGBA8);
    s.fill_rect(Rect::new(0, 0, 200, 20), &[BLUE[0], BLUE[1], BLUE[2], 1.0]);
    let mut m = MixerSettings { wet: 1.0, load: 1.0, mix: 0.5, flow: 1.0, ..Default::default() };
    m.acrylic.enabled = acrylic;
    m.acrylic.variation = 0.0;
    let mut state = MixerState::default();
    state.load([YELLOW[0], YELLOW[1], YELLOW[2], 1.0]);
    let stroke = Stroke {
        brush: BrushSettings { size: 8.0, hardness: 1.0, spacing: 0.25, pressure_size: false, ..Default::default() },
        points: vec![StrokePoint::new(4.0, 10.0, 1.0), StrokePoint::new(196.0, 10.0, 1.0)],
    };
    apply_mixer_stroke(&mut s, None, &stroke, &m, &mut state, None, false).unwrap();
    // Early in the stroke, where the brush has just picked the blue up.
    s.rgba(9, 10)
}

#[test]
fn an_acrylic_stroke_turns_yellow_over_blue_greener() {
    let (acrylic, plain) = (yellow_over_blue(true), yellow_over_blue(false));
    let green_lead = |c: [f32; 4]| c[1] - c[0].max(c[2]);
    assert!(green_lead(acrylic) > green_lead(plain) + 0.05, "acrylic {acrylic:?} plain {plain:?}");
}
