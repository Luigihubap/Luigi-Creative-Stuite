//! Render check for the Acrylic Blend engine: paints a portrait with Automatic Acrylic Painting in
//! Smooth or Rough mode and writes the result, so the output can be compared with a reference.
//!
//! `cargo run --release -p labsgraphics-paint --example acrylic_compare -- in.ppm out.ppm smooth|rough [seed] [progress]`
//! Images are binary PPM (P6). The settings are the ones the Luigi Art panel uses by default.
use labsgraphics_color::PixelFormat;
use labsgraphics_geom::Rect;
use labsgraphics_paint::BrushSettings;
use labsgraphics_paint::acrylic::AcrylicMode;
use labsgraphics_paint::acrylic_auto::{AutoAcrylicSettings, auto_acrylic, default_mixer};
use labsgraphics_raster::{Surface, from_rgba_into};
use std::io::{Read, Write};

fn read_ppm(path: &str) -> (usize, usize, Vec<u8>) {
    let mut b = Vec::new();
    std::fs::File::open(path).unwrap().read_to_end(&mut b).unwrap();
    let mut pos = 0;
    let mut tok = || {
        while b[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let s = pos;
        while !b[pos].is_ascii_whitespace() {
            pos += 1;
        }
        String::from_utf8_lossy(&b[s..pos]).to_string()
    };
    assert_eq!(tok(), "P6");
    let (w, h) = (tok().parse::<usize>().unwrap(), tok().parse::<usize>().unwrap());
    let _max = tok();
    pos += 1;
    (w, h, b[pos..].to_vec())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (w, h, px) = read_ppm(&a[1]);
    let rough = a[3] == "rough";
    let seed: u64 = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(1);
    let progress: f32 = a.get(5).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let fmt = PixelFormat::RGBA8;
    let mut src = Surface::new(fmt);
    let bounds = Rect::new(0, 0, w as i32, h as i32);
    let mut data = vec![0.0f32; w * h * fmt.channels()];
    for (i, out) in data.chunks_exact_mut(fmt.channels()).enumerate() {
        let c = |k: usize| px[i * 3 + k] as f32 / 255.0;
        from_rgba_into(&fmt, [c(0), c(1), c(2), 1.0], out);
    }
    src.write_region(bounds, &data);
    let mut mixer = default_mixer();
    mixer.acrylic.mode = if rough { AcrylicMode::Rough } else { AcrylicMode::Smooth };
    // The panel's brush: Mixer defaults for wet / mix.
    let brush = BrushSettings::default();
    mixer.wet = labsgraphics_paint::mixer::MixerSettings::default().wet;
    mixer.mix = labsgraphics_paint::mixer::MixerSettings::default().mix;
    let cap: usize = std::env::var("CAP").ok().and_then(|v| v.parse().ok()).unwrap_or(30_000);
    let s = AutoAcrylicSettings { seed, progress, max_strokes: cap, ..Default::default() };
    let t = std::time::Instant::now();
    let (out, rep) = auto_acrylic(&src, bounds, &s, &mixer, &brush, None).unwrap();
    eprintln!("{} strokes {:?} radii {:?} in {:.1}s", rep.strokes, rep.per_layer, rep.radii, t.elapsed().as_secs_f32());
    let mut f = std::fs::File::create(&a[2]).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    let mut o = Vec::with_capacity(w * h * 3);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let p = out.rgba(x, y);
            for c in 0..3 {
                o.push((p[c].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            }
        }
    }
    f.write_all(&o).unwrap();
}
