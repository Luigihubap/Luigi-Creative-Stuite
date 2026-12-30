//! Shading test: Automatic Sketch for the outline, then the Graphite shading engine (Soft style,
//! progressive build-up in passes of 2B -> 6B) laid down by a script that follows the photo's tones.
//! This is a TEST HARNESS for judging the shading engine; the app's Automatic Sketch never shades.
//! `graphite_shade_demo in.ppm out.ppm`
use labsgraphics_color::PixelFormat;
use labsgraphics_geom::Rect;
use labsgraphics_paint::graphite::{GraphiteSettings, PencilGrade, ShadeStyle};
use labsgraphics_paint::graphite_auto::{AutoGraphiteSettings, auto_graphite};
use labsgraphics_paint::mixer::{MixerSettings, MixerState, apply_mixer_stroke};
use labsgraphics_paint::{BrushSettings, Stroke, StrokePoint};
use labsgraphics_raster::{Surface, from_rgba_into};
use std::io::{Read, Write};

fn read_ppm(path: &str) -> (usize, usize, Vec<u8>) {
    let mut b = Vec::new();
    std::fs::File::open(path).unwrap().read_to_end(&mut b).unwrap();
    let mut pos = 0;
    let mut tok = || {
        while b[pos].is_ascii_whitespace() { pos += 1; }
        let s = pos;
        while !b[pos].is_ascii_whitespace() { pos += 1; }
        String::from_utf8_lossy(&b[s..pos]).to_string()
    };
    assert_eq!(tok(), "P6");
    let (w, h) = (tok().parse::<usize>().unwrap(), tok().parse::<usize>().unwrap());
    let _ = tok();
    pos += 1;
    (w, h, b[pos..].to_vec())
}

fn blur(src: &[f32], w: usize, h: usize, r: i32) -> Vec<f32> {
    let mut t = vec![0.0; src.len()];
    let mut o = vec![0.0; src.len()];
    for y in 0..h { for x in 0..w {
        let (mut a, mut n) = (0.0, 0.0);
        for d in -r..=r { let xx = (x as i32 + d).clamp(0, w as i32 - 1) as usize; a += src[y * w + xx]; n += 1.0; }
        t[y * w + x] = a / n;
    } }
    for y in 0..h { for x in 0..w {
        let (mut a, mut n) = (0.0, 0.0);
        for d in -r..=r { let yy = (y as i32 + d).clamp(0, h as i32 - 1) as usize; a += t[yy * w + x]; n += 1.0; }
        o[y * w + x] = a / n;
    } }
    o
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (w, h, px) = read_ppm(&a[1]);
    let fmt = PixelFormat::RGBA8;
    let bounds = Rect::new(0, 0, w as i32, h as i32);
    let mut src = Surface::new(fmt);
    let mut data = vec![0.0f32; w * h * fmt.channels()];
    let mut lum = vec![0.0f32; w * h];
    for (i, out) in data.chunks_exact_mut(fmt.channels()).enumerate() {
        let c = |k: usize| px[i * 3 + k] as f32 / 255.0;
        lum[i] = 0.2126 * c(0) + 0.7152 * c(1) + 0.0722 * c(2);
        from_rgba_into(&fmt, [c(0), c(1), c(2), 1.0], out);
    }
    src.write_region(bounds, &data);

    // Tone map: 0 = paper white .. 1 = darkest, smoothed so strokes follow forms, not pores.
    let sm = blur(&lum, w, h, 5);
    let mut sorted = sm.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let (lo, hi) = (sorted[sorted.len() / 50], sorted[sorted.len() * 92 / 100]);
    let dark: Vec<f32> = sm.iter().map(|l| (((hi - l) / (hi - lo).max(1e-3)).clamp(0.0, 1.0)).powf(0.9)).collect();

    // 1. Shading layer: progressive passes of soft graphite.
    let mut shade = Surface::new(fmt);
    let blend = std::env::var("BLEND").is_ok();
    let mut passes: Vec<(PencilGrade, f32, f32, f32, f32)> = vec![
        // grade, tone threshold, angle (deg), darkness, size
        (PencilGrade::B2, 0.10, 38.0, 0.45, 15.0),
        (PencilGrade::B2, 0.25, 42.0, 0.50, 14.0),
        (PencilGrade::B4, 0.40, 34.0, 0.55, 13.0),
        (PencilGrade::B4, 0.55, 46.0, 0.60, 12.0),
        (PencilGrade::B6, 0.70, 40.0, 0.65, 11.0),
        (PencilGrade::B6, 0.84, 36.0, 0.70, 10.0),
    ];
    let n_deposit = passes.len();
    if blend {
        passes.push((PencilGrade::B2, 0.08, 0.0, 0.8, 18.0));
        passes.push((PencilGrade::B2, 0.08, 90.0, 0.8, 18.0));
        passes.push((PencilGrade::B2, 0.08, 45.0, 0.8, 14.0));
    }
    let diag = ((w * w + h * h) as f32).sqrt();
    let mut strokes = 0;
    let t0 = std::time::Instant::now();
    for (pi, (grade, thr, ang, dk, size)) in passes.iter().enumerate() {
        let m = MixerSettings {
            graphite: GraphiteSettings { enabled: true, grade: *grade, darkness: *dk, shading: if pi >= n_deposit { ShadeStyle::Blend } else { ShadeStyle::Soft }, grain: 0.45, variation: 0.35, streaks: 0.2, buildup: 0.6, ..Default::default() },
            ..Default::default()
        };
        let th = ang.to_radians();
        let (dx, dy) = (th.cos(), th.sin());
        let (nx, ny) = (-dy, dx);
        let spacing = size * 0.45;
        let mut c = -diag;
        let mut line = 0u32;
        while c < diag {
            let off = c + ((line * 2654435761u32 >> 8) % 100) as f32 / 100.0 * 1.2;
            // Walk the line, collecting runs where the tone exceeds this pass's threshold.
            let (ox, oy) = (w as f32 / 2.0 + nx * off, h as f32 / 2.0 + ny * off);
            let mut run: Vec<(f64, f64, f32)> = Vec::new();
            let mut t = -diag;
            let flush = |run: &mut Vec<(f64, f64, f32)>, strokes: &mut i32, shade: &mut Surface| {
                if run.len() >= 5 {
                    let st = Stroke {
                        brush: BrushSettings { size: *size, hardness: 0.0, spacing: 0.1, flow: 0.9, pressure_size: false, pressure_opacity: true, mouse_pressure: 0.0, seed: (pi as u64) * 7919 + *strokes as u64, ..Default::default() },
                        points: run.iter().map(|&(x, y, p)| StrokePoint::new(x, y, p)).collect(),
                    };
                    let _ = apply_mixer_stroke(shade, None, &st, &m, &mut MixerState::default(), None, false);
                    *strokes += 1;
                }
                run.clear();
            };
            while t < diag {
                let (x, y) = (ox + dx * t, oy + dy * t);
                let inside = x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32;
                let d = if inside { dark[y as usize * w + x as usize] } else { 0.0 };
                if inside && d > *thr {
                    run.push((f64::from(x), f64::from(y), (0.45 + 0.55 * ((d - thr) / (1.0 - thr)).clamp(0.0, 1.0)).min(1.0)));
                } else {
                    flush(&mut run, &mut strokes, &mut shade);
                }
                t += 3.0;
            }
            flush(&mut run, &mut strokes, &mut shade);
            c += spacing;
            line += 1;
        }
    }
    eprintln!("shading: {strokes} strokes in {:.1}s", t0.elapsed().as_secs_f32());

    // 2. Sketch layer on top.
    let mut sketch = Surface::new(fmt);
    let mut gm = MixerSettings::default();
    gm.graphite.enabled = true;
    let s = AutoGraphiteSettings { detail: 0.35, edge_sensitivity: 0.4, line_darkness: 0.7, line_thickness: 0.4, construction: 0.4, ..Default::default() };
    let r = auto_graphite(&src, &mut sketch, bounds, &s, &gm).unwrap();
    eprintln!("sketch: {r:?}");

    // 3. Composite: paper, shading, sketch.
    let mut buf = Vec::with_capacity(w * h * 3);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let mut v = [1.0f32; 3];
            for layer in [&shade, &sketch] {
                let p = layer.rgba(x, y);
                for c in 0..3 { v[c] = v[c] * (1.0 - p[3]) + p[c] * p[3]; }
            }
            for c in 0..3 { buf.push((v[c] * 255.0).round().clamp(0.0, 255.0) as u8); }
        }
    }
    let mut o = std::fs::File::create(&a[2]).unwrap();
    write!(o, "P6\n{w} {h}\n255\n").unwrap();
    o.write_all(&buf).unwrap();
}
