//! Render check for the Graphite Pencil engine: grade ramps, build-up, line weights, soft shading,
//! hatching and cross-hatching on a transparent layer, composited over white paper.
//!
//! `cargo run --release -p labsgraphics-paint --example graphite_demo -- out.ppm`
use labsgraphics_color::PixelFormat;
use labsgraphics_geom::Rect;
use labsgraphics_paint::graphite::{GraphiteSettings, PaperTexture, PencilGrade, ShadeStyle};
use labsgraphics_paint::mixer::{MixerSettings, MixerState, apply_mixer_stroke};
use labsgraphics_paint::{BrushSettings, Stroke, StrokePoint};
use labsgraphics_raster::Surface;
use std::io::Write;

fn stroke(size: f32, hard: f32, flow: f32, pts: &[(f64, f64)]) -> Stroke {
    Stroke {
        brush: BrushSettings { size, hardness: hard, spacing: 0.08, pressure_size: false, flow, ..Default::default() },
        points: pts.iter().map(|&(x, y)| StrokePoint::new(x, y, 1.0)).collect(),
    }
}

fn mixer(g: GraphiteSettings) -> MixerSettings {
    MixerSettings { graphite: GraphiteSettings { enabled: true, ..g }, ..Default::default() }
}

/// A back-and-forth scribble filling a box, like shading by hand.
fn scribble(x0: f64, y0: f64, x1: f64, y1: f64, step: f64, slant: f64) -> Vec<(f64, f64)> {
    let mut v = Vec::new();
    let mut y = y0;
    let mut left = true;
    while y < y1 {
        let (a, b) = if left { (x0, x1) } else { (x1, x0) };
        v.push((a, y));
        v.push((b, y + slant));
        y += step;
        left = !left;
    }
    v
}

/// Soft-shading swatches: texture x grain, each with a left-to-right build-up of 1..6 passes.
fn ramp(s: &mut Surface) {
    let run = |s: &mut Surface, m: &MixerSettings, st: &Stroke| {
        apply_mixer_stroke(s, None, st, m, &mut MixerState::default(), None, false).unwrap();
    };
    for (r, tex) in [PaperTexture::Smooth, PaperTexture::Natural, PaperTexture::Rough].iter().enumerate() {
        for (c, grain) in [0.25f32, 0.6, 0.9].iter().enumerate() {
            let m = mixer(GraphiteSettings { grade: PencilGrade::B4, darkness: 0.6, shading: ShadeStyle::Soft, texture: *tex, grain: *grain, ..Default::default() });
            let (x0, y0) = (20.0 + c as f64 * 390.0, 20.0 + r as f64 * 290.0);
            for k in 0..6 {
                let xs = x0 + k as f64 * 60.0;
                for _ in 0..(k + 1) {
                    run(s, &m, &stroke(40.0, 0.0, 0.8, &scribble(xs + 25.0, y0 + 25.0, xs + 55.0, y0 + 250.0, 12.0, 3.0)));
                }
            }
        }
    }
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or("graphite.ppm".into());
    let ramp_mode = std::env::args().nth(2).as_deref() == Some("ramp");
    let (w, h) = (1200usize, 900usize);
    let mut s = Surface::new(PixelFormat::RGBA8);
    let run = |s: &mut Surface, m: &MixerSettings, st: &Stroke| {
        apply_mixer_stroke(s, None, st, m, &mut MixerState::default(), None, false).unwrap();
    };
    if ramp_mode {
        ramp(&mut s);
    } else {
    // Row 1: each grade, 1 / 3 / 8 passes of a 16 px wide line.
    for (i, g) in PencilGrade::ALL.iter().enumerate() {
        let m = mixer(GraphiteSettings { grade: *g, darkness: 0.7, ..Default::default() });
        let x = 30.0 + i as f64 * 195.0;
        for (j, passes) in [1, 3, 8].iter().enumerate() {
            for _ in 0..*passes {
                run(&mut s, &m, &stroke(16.0, 0.4, 0.9, &[(x, 40.0 + j as f64 * 30.0), (x + 170.0, 40.0 + j as f64 * 30.0)]));
            }
        }
    }
    // Row 2: fine lines, light/medium/dark, in the three paper textures.
    for (t, tex) in [PaperTexture::Smooth, PaperTexture::Natural, PaperTexture::Rough].iter().enumerate() {
        for (j, dk) in [0.3f32, 0.6, 0.92].iter().enumerate() {
            let m = mixer(GraphiteSettings { grade: PencilGrade::B2, darkness: *dk, texture: *tex, ..Default::default() });
            let (x, y) = (30.0 + t as f64 * 390.0, 170.0 + j as f64 * 22.0);
            let pts: Vec<(f64, f64)> = (0..=36).map(|k| (x + k as f64 * 9.5, y + (k as f64 * 0.5).sin() * 3.0)).collect();
            run(&mut s, &m, &stroke(3.0, 0.7, 1.0, &pts));
        }
    }
    // Row 3: soft shading ramps (1..8 strokes of broad soft graphite) in 4B, dense and soft styles.
    for (i, style) in [ShadeStyle::Soft, ShadeStyle::Dense].iter().enumerate() {
        let m = mixer(GraphiteSettings { grade: PencilGrade::B4, darkness: 0.55, shading: *style, ..Default::default() });
        for k in 0..6 {
            let (x0, y0) = (30.0 + k as f64 * 95.0 + i as f64 * 600.0, 260.0);
            for _ in 0..(k + 1) {
                run(&mut s, &m, &stroke(34.0, 0.0, 0.8, &scribble(x0 + 18.0, y0 + 18.0, x0 + 78.0, y0 + 120.0, 14.0, 8.0)));
            }
        }
    }
    // Row 4: hatching and cross-hatching.
    for (i, (style, follow)) in [(ShadeStyle::Hatch, true), (ShadeStyle::Hatch, false), (ShadeStyle::CrossHatch, true), (ShadeStyle::CrossHatch, false)].iter().enumerate() {
        let m = mixer(GraphiteSettings { grade: PencilGrade::B2, darkness: 0.7, shading: *style, follow_stroke: *follow, hatch_angle: 35.0, hatch_spacing: 0.3, ..Default::default() });
        let (x0, y0) = (30.0 + i as f64 * 290.0, 430.0);
        for pass in 0..4 {
            let slant = if pass % 2 == 0 { 30.0 } else { -30.0 };
            run(&mut s, &m, &stroke(22.0, 0.3, 0.9, &scribble(x0, y0 + 20.0, x0 + 230.0, y0 + 190.0, 9.0 + pass as f64, slant)));
        }
    }
    // Row 5: a sphere shaded with 6B soft graphite, built in layers (progressive build-up).
    let m = mixer(GraphiteSettings { grade: PencilGrade::B6, darkness: 0.6, shading: ShadeStyle::Soft, ..Default::default() });
    let (cx, cy) = (180.0f64, 760.0f64);
    for ring in 0..10 {
        let r = 110.0 - ring as f64 * 9.0;
        let pts: Vec<(f64, f64)> = (0..=40).map(|k| {
            let a = 2.2 + k as f64 / 40.0 * 3.9;
            (cx + 18.0 + r * a.cos() * 0.9, cy + 6.0 + r * a.sin() * 0.9)
        }).collect();
        run(&mut s, &m, &stroke(26.0 - ring as f32, 0.0, 0.7, &pts));
    }
    }
    // Composite on white.
    let bounds = Rect::new(0, 0, w as i32, h as i32);
    let mut f = std::fs::File::create(&out).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    let mut buf = Vec::with_capacity(w * h * 3);
    let _ = bounds;
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let p = s.rgba(x, y);
            for c in 0..3 {
                buf.push(((1.0 - p[3] + p[3] * p[c]) * 255.0).round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    f.write_all(&buf).unwrap();
}
