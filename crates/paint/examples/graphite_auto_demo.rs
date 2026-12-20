//! Automatic Sketch on a picture: `graphite_auto_demo in.ppm out.ppm [detail] [sensitivity] [darkness] [thickness] [construction] [seed]`
//! Writes the sketch layer composited over white paper (lines only).
use labsgraphics_color::PixelFormat;
use labsgraphics_geom::Rect;
use labsgraphics_paint::graphite_auto::{AutoGraphiteSettings, auto_graphite};
use labsgraphics_paint::mixer::MixerSettings;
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
    let _ = tok();
    pos += 1;
    (w, h, b[pos..].to_vec())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (w, h, px) = read_ppm(&a[1]);
    let f = |i: usize, d: f32| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let fmt = PixelFormat::RGBA8;
    let bounds = Rect::new(0, 0, w as i32, h as i32);
    let mut src = Surface::new(fmt);
    let mut data = vec![0.0f32; w * h * fmt.channels()];
    for (i, out) in data.chunks_exact_mut(fmt.channels()).enumerate() {
        let c = |k: usize| px[i * 3 + k] as f32 / 255.0;
        from_rgba_into(&fmt, [c(0), c(1), c(2), 1.0], out);
    }
    src.write_region(bounds, &data);
    let s = AutoGraphiteSettings { detail: f(3, 0.55), edge_sensitivity: f(4, 0.5), line_darkness: f(5, 0.55), line_thickness: f(6, 0.35), construction: f(7, 0.5), seed: f(8, 1.0) as u64, ..Default::default() };
    let mut target = Surface::new(fmt);
    let mut m = MixerSettings::default();
    m.graphite.enabled = true;
    let t = std::time::Instant::now();
    let r = auto_graphite(&src, &mut target, bounds, &s, &m).unwrap();
    eprintln!("{r:?} in {:.1}s", t.elapsed().as_secs_f32());
    let mut buf = Vec::with_capacity(w * h * 3);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let p = target.rgba(x, y);
            for c in 0..3 {
                buf.push(((1.0 - p[3] + p[3] * p[c]) * 255.0).round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    let mut o = std::fs::File::create(&a[2]).unwrap();
    write!(o, "P6\n{w} {h}\n255\n").unwrap();
    o.write_all(&buf).unwrap();
}
