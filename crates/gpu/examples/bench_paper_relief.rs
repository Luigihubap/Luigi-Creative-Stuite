//! Luigi Art paper and Acrylic paint thickness: CPU compositor vs GPU compositor, on your own GPU.
//!
//! ```text
//! cargo run --release -p labsgraphics-gpu --example bench_paper_relief [-- --quick] [-- --csv results.csv]
//! ```
//!
//! Before the GPU gained the paper (`Kernel::Paper`) and the paint-relief lighting, any document with a canvas
//! texture or colour, or with Acrylic thickness, was composited entirely on the CPU. This measures, for documents of
//! several sizes and for four ways of painting them, what a full-document redraw costs on each compositor:
//!
//! * `cpu`      — `labsgraphics_compose::render`, the compositor the app falls back to (and the parity oracle).
//! * `gpu cold` — the first GPU render: pipeline use, page uploads and the composite.
//! * `gpu edit` — a whole-document edit (a layer's opacity changes): the redraw that was the slow, CPU one.
//! * `gpu dab`  — a brush-sized change to a layer's pixels and thickness, refreshing only the damaged rectangle.
//!
//! `gpu edit` and `gpu dab` are medians (p50) and 95th percentiles (p95) over several runs, in milliseconds of wall
//! time with the GPU synchronised (`device.poll(Wait)`), so they include queueing and upload. `gpu ms` is the GPU's
//! own execution time from timestamp queries when the adapter supports them.
//!
//! A document the GPU still refuses prints `CPU FALLBACK: <reason>`, the same reason the app shows in its notice.
//! Read the first lines: if the adapter is reported as software (llvmpipe, WARP, SwiftShader), the GPU numbers
//! measure a CPU emulation and say nothing about your graphics card.

use std::fmt::Write as _;
use std::time::Instant;

use labsgraphics_color::{Color, ColorMode, SampleType};
use labsgraphics_doc::{CanvasSurface, CanvasTexture, Document, Layer, LayerContent, paint_height_format};
use labsgraphics_geom::{Rect, Size};
use labsgraphics_gpu::{Compositor, NativeContext};
use labsgraphics_raster::Surface;

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Plain,
    Paper,
    Relief,
    PaperAndRelief,
}

impl Look {
    const ALL: [Look; 4] = [Look::Plain, Look::Paper, Look::Relief, Look::PaperAndRelief];
    fn name(self) -> &'static str {
        match self {
            Look::Plain => "plain white",
            Look::Paper => "paper only",
            Look::Relief => "thickness only",
            Look::PaperAndRelief => "paper + thickness",
        }
    }
    fn paper(self) -> bool {
        matches!(self, Look::Paper | Look::PaperAndRelief)
    }
    fn relief(self) -> bool {
        matches!(self, Look::Relief | Look::PaperAndRelief)
    }
}

/// Rolling ridges of paint thickness over `rect` (deterministic, no bare cells).
fn ridges(rect: Rect, phase: f32) -> Surface {
    let mut s = Surface::new(paint_height_format());
    let (w, h) = (rect.width() as usize, rect.height() as usize);
    let mut data = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (gx, gy) = ((rect.x0 + x as i32) as f32, (rect.y0 + y as i32) as f32);
            let v = 0.5 + 0.35 * (gx * 0.05 + phase).sin() * (gy * 0.043).cos() + 0.15 * ((gx + gy) * 0.31).sin();
            data.push(v.clamp(0.05, 1.0));
        }
    }
    s.write_region(rect, &data);
    s
}

/// A document of `size`: a white Background with a grey wash, and `layers` painted layers of translucent colour
/// patches, two of which (the Acrylic ones) carry paint thickness when the look has any.
fn build(size: Size, look: Look, layers: usize) -> Document {
    let mut d = Document::with_background("bench", size, ColorMode::Rgb, SampleType::U8, Color::WHITE);
    let (w, h) = (size.width as i32, size.height as i32);
    d.layers[0].surface_mut().expect("background is raster").fill_rect(Rect::new(w / 8, h / 8, w * 7 / 8, h * 7 / 8), &[0.9, 0.9, 0.88, 1.0]);
    for i in 0..layers {
        let mut l = Layer::new(format!("layer {i}"), LayerContent::Raster(Surface::new(d.pixel_format())));
        let t = i as i32;
        let r = Rect::new(w * (t % 5) / 12, h * (t % 4) / 10, w * (t % 5) / 12 + w / 2, h * (t % 4) / 10 + h / 2);
        let c = [0.2 + 0.1 * (i % 7) as f32, 0.7 - 0.08 * (i % 5) as f32, 0.3 + 0.07 * (i % 9) as f32, 0.55];
        l.surface_mut().expect("raster").fill_rect(r, &c);
        l.opacity = 0.9;
        if look.relief() && i >= layers.saturating_sub(2) {
            l.paint_height = Some(ridges(r, i as f32));
        }
        d.layers.push(l);
    }
    if look.paper() {
        d.canvas_surface = CanvasSurface { texture: CanvasTexture::RoughCanvas, color: Some([246, 240, 224]), scale: 100.0 };
    }
    d
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn gpu_render(comp: &mut Compositor, ctx: &NativeContext, doc: &Document, region: Rect) -> Res<labsgraphics_gpu::Stats> {
    let stats = comp.render(ctx.device(), ctx.queue(), doc, region, |_, _| {})?;
    ctx.device().poll(wgpu::PollType::Wait { submission_index: None, timeout: None })?;
    Ok(stats)
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().collect();
    let quick = args.iter().any(|a| a == "--quick");
    let csv_path = args.iter().position(|a| a == "--csv").and_then(|i| args.get(i + 1)).cloned();
    let ctx = NativeContext::new()?;
    println!(
        "adapter : {} ({:?}){}",
        ctx.adapter_name(),
        ctx.backend(),
        if ctx.is_software() { "  <-- SOFTWARE RENDERER: these are not GPU numbers" } else { "" }
    );
    println!("max 2D texture: {} px   accumulation: {:?}", ctx.max_texture_dimension_2d(), ctx.acc_format());
    println!("mode    : {}\n", if quick { "quick" } else { "full (small, medium, large)" });

    let sizes: &[(&str, Size)] = if quick {
        &[("small 1024x768", Size::new(1024, 768)), ("medium 2048x1536", Size::new(2048, 1536))]
    } else {
        &[("small 1024x768", Size::new(1024, 768)), ("medium 3000x2000", Size::new(3000, 2000)), ("large 6000x4000", Size::new(6000, 4000))]
    };
    let layers = 8;
    let runs = if quick { 7 } else { 11 };
    let mut csv = String::from("size,look,layers,cpu_ms,gpu_cold_ms,gpu_edit_p50_ms,gpu_edit_p95_ms,gpu_edit_gpu_ms,gpu_dab_p50_ms,gpu_dab_p95_ms,fallback\n");

    println!(
        "{:<18} {:<18} {:>10} {:>10} {:>10} {:>10} {:>9} {:>10} {:>10}",
        "document", "look", "cpu ms", "gpu cold", "edit p50", "edit p95", "gpu ms", "dab p50", "dab p95"
    );
    for (label, size) in sizes {
        for look in Look::ALL {
            let mut doc = build(*size, look, layers);
            let bounds = doc.bounds();

            // CPU compositor: the app's fallback path and the oracle. Large documents take seconds: fewer runs.
            let cpu_runs = if size.width * size.height > 4_000_000 { 1 } else { 3 };
            let mut cpu = Vec::new();
            for _ in 0..cpu_runs {
                let t = Instant::now();
                std::hint::black_box(labsgraphics_compose::render(&doc, bounds));
                cpu.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            cpu.sort_by(f64::total_cmp);
            let cpu_ms = percentile(&cpu, 0.5);

            let mut comp = ctx.create_compositor()?;
            comp.measure_gpu_time(ctx.device(), ctx.queue());
            let cold_t = Instant::now();
            if let Err(e) = gpu_render(&mut comp, &ctx, &doc, bounds) {
                println!("{label:<18} {:<18} {cpu_ms:>10.1}   CPU FALLBACK: {e}", look.name());
                let _ = writeln!(csv, "{label},{},{layers},{cpu_ms:.3},,,,,,,\"{e}\"", look.name());
                continue;
            }
            let cold_ms = cold_t.elapsed().as_secs_f64() * 1000.0;

            // A whole-document edit: a middle layer's opacity (the redraw that used to take the CPU path).
            let mid = layers / 2;
            let (mut edit, mut gpu_ms) = (Vec::new(), Vec::new());
            for i in 0..runs {
                doc.layers[mid].opacity = if i % 2 == 0 { 0.55 } else { 0.85 };
                let t = Instant::now();
                gpu_render(&mut comp, &ctx, &doc, bounds)?;
                edit.push(t.elapsed().as_secs_f64() * 1000.0);
                if let Some(g) = comp.take_gpu_timing() {
                    gpu_ms.push(g.ms);
                }
            }
            // Timings arrive a frame or two late: drain what is still in flight.
            for _ in 0..4 {
                gpu_render(&mut comp, &ctx, &doc, Rect::new(0, 0, 8, 8))?;
                if let Some(g) = comp.take_gpu_timing() {
                    gpu_ms.push(g.ms);
                }
            }
            edit.sort_by(f64::total_cmp);
            gpu_ms.sort_by(f64::total_cmp);

            // A brush dab: 256x256 of paint (and thickness) changes, and only that rectangle is refreshed.
            let top = layers; // the last layer: index 0 is the Background
            let (mut dab, centre) = (Vec::new(), (size.width as i32 / 2, size.height as i32 / 2));
            for i in 0..runs {
                let x = centre.0 + (i % 5) * 40 - 80;
                let r = Rect::new(x, centre.1, x + 256, centre.1 + 256);
                let c = 0.3 + 0.05 * i as f32;
                if let Some(s) = doc.layers[top].surface_mut() {
                    s.fill_rect(r, &[c, 0.2, 0.4, 0.8]);
                }
                if let Some(h) = doc.layers[top].paint_height.as_mut() {
                    h.fill_rect(r, &[0.3 + 0.06 * (i % 9) as f32]);
                }
                let damage = r.inflate(1).intersect(&bounds);
                let t = Instant::now();
                gpu_render(&mut comp, &ctx, &doc, damage)?;
                dab.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            dab.sort_by(f64::total_cmp);

            let gms = if gpu_ms.is_empty() { f64::NAN } else { percentile(&gpu_ms, 0.5) };
            let (e50, e95, d50, d95) = (percentile(&edit, 0.5), percentile(&edit, 0.95), percentile(&dab, 0.5), percentile(&dab, 0.95));
            println!("{label:<18} {:<18} {cpu_ms:>10.1} {cold_ms:>10.1} {e50:>10.2} {e95:>10.2} {gms:>9.2} {d50:>10.2} {d95:>10.2}", look.name());
            let _ = writeln!(csv, "{label},{},{layers},{cpu_ms:.3},{cold_ms:.3},{e50:.3},{e95:.3},{gms:.3},{d50:.3},{d95:.3},", look.name());
        }
        println!();
    }
    if let Some(p) = csv_path {
        std::fs::write(&p, csv)?;
        println!("wrote {p}");
    }
    println!("`gpu ms` is NaN when the adapter has no timestamp queries. Send this whole output, not just a summary.");
    Ok(())
}
