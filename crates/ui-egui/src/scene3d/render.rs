//! Motion Stage 9A: the offline rendering spike.
//!
//! Renders the real 3D Motion scene to RGBA pixels at a fixed resolution, with no window, no GPU and no viewport. It runs
//! the viewport's own drawing code (`draw_background`, `draw_ground`, `draw_ground_shadows`, `draw_grid`, `draw_objects`:
//! the same functions `draw_through_camera` and the viewport call) into an egui [`egui::Context`] of its own, tessellates
//! what was drawn exactly as the viewport does, and fills the triangles on the CPU (vertex colours, image textures with
//! their UV, edge anti-aliasing from egui's feathering, the clip rectangles). Nothing here touches the Graphics document
//! export, Luigi Art, the Graphics workspace or the interface; nothing outside this file calls it yet (Stage 9B wires the
//! encoders), so it is only reached by its tests.
//!
//! The scene is drawn into a frame [`REFERENCE_HEIGHT`] points tall and scaled to the output with `pixels_per_point =
//! height / REFERENCE_HEIGHT`. So line weights, shadow blur and the viewport's texture subdivision (which is chosen in
//! points) look the same at 720p, 1080p and 4K, and the frame is exactly `width` x `height` pixels on every machine.
//!
//! Stage 9A review fixes: the session keeps one scene copy without the undo history (no per-frame clone of the history);
//! rasterisation is exact in f64, walks only the covered span of each row (thin diagonal triangles such as grid lines no
//! longer cost a full bounding box) and works in 32-row bands, so memory is a few MB beyond the output and the bands run on
//! several threads (native builds).
#![allow(dead_code)]

use super::*;

/// The smallest and largest frame side the renderer accepts, in pixels.
pub(crate) const MIN_SIDE: u32 = 16;
pub(crate) const MAX_SIDE: u32 = 4096;
/// The frame height, in points, the scene is drawn at before it is scaled to the output size.
pub(crate) const REFERENCE_HEIGHT: f32 = 720.0;
/// Rows filled together: one band's colour buffer is `width * BAND_ROWS * 16` bytes.
const BAND_ROWS: usize = 32;

/// The highest frame rate and the most frames an export may have (10 minutes at 240 fps is 144,000 frames).
pub(crate) const MAX_FPS: f32 = 240.0;
pub(crate) const MAX_FRAMES: usize = 200_000;

fn check_fps(fps: f32) -> Result<(), String> {
    if !fps.is_finite() || fps <= 0.0 || fps > MAX_FPS {
        return Err(format!("the frame rate must be a number above 0 and at most {MAX_FPS}"));
    }
    Ok(())
}

/// How many frames an export of `duration` seconds at `fps` has: a looping animation does not repeat its first pose at the
/// end; one that does not loop includes its last pose. Zero, negative and non-finite values are refused, and so is a count
/// above [`MAX_FRAMES`] (the arithmetic is done in f64 and checked before anything is converted).
pub(crate) fn frame_count(duration: f32, fps: f32, looping: bool) -> Result<usize, String> {
    check_fps(fps)?;
    if !duration.is_finite() || duration <= 0.0 {
        return Err("the duration must be a number above 0".to_owned());
    }
    let steps = (f64::from(duration) * f64::from(fps)).round().max(1.0);
    let count = steps + if looping { 0.0 } else { 1.0 };
    if count > MAX_FRAMES as f64 {
        return Err(format!("{count} frames is more than the {MAX_FRAMES} an export may have; shorten it or lower the frame rate"));
    }
    Ok(count as usize)
}

/// The animation time of frame `index` (0-based) at `fps`; the same refusals as [`frame_count`].
pub(crate) fn frame_time(index: usize, fps: f32) -> Result<f32, String> {
    check_fps(fps)?;
    if index > MAX_FRAMES {
        return Err(format!("frame {index} is past the {MAX_FRAMES} an export may have"));
    }
    Ok((index as f64 / f64::from(fps)) as f32)
}

/// One rendered frame: `width * height` pixels of RGBA, rows from the top, alpha always 255.
pub(crate) struct RenderedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Renders frames of one scene at one fixed size. Make one per export and reuse it for every frame: it keeps the uploaded
/// textures and one copy of the scene (without its undo history) between frames.
pub(crate) struct OfflineRenderer {
    ctx: egui::Context,
    width: u32,
    height: u32,
    scene: Scene,
    threads: usize,
}

impl OfflineRenderer {
    /// A renderer of `width` x `height` frames (each side `MIN_SIDE..=MAX_SIDE`) of `scene`.
    pub(crate) fn new(scene: &Scene, width: u32, height: u32) -> Result<Self, String> {
        if !(MIN_SIDE..=MAX_SIDE).contains(&width) || !(MIN_SIDE..=MAX_SIDE).contains(&height) {
            return Err(format!("{width} x {height} is outside the supported {MIN_SIDE} to {MAX_SIDE} pixels per side"));
        }
        let mut scene = scene.clone();
        scene.undo.clear();
        scene.redo.clear();
        scene.selected = None;
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
        Ok(Self { ctx: egui::Context::default(), width, height, scene, threads })
    }

    /// Fewer or more worker threads (1 is fully sequential). The pixels do not depend on it.
    pub(crate) fn with_threads(mut self, threads: usize) -> Self {
        self.threads = threads.clamp(1, 16);
        self
    }

    /// The scene at `time` seconds (`None`: as it stands) through the camera `camera` (`None`: the camera the viewport looks
    /// through, else the scene's first camera, else the orbit view). Keyframes are sampled from the time alone, so frames
    /// can be rendered in any order with the same result.
    pub(crate) fn render(&mut self, time: Option<f32>, camera: Option<u64>) -> Result<RenderedFrame, String> {
        if let Some(time) = time {
            if !time.is_finite() {
                return Err("the frame time is not a number".to_owned());
            }
            self.scene.set_time(time);
        }
        let shown = &self.scene;
        let eye: Option<SceneCamera> = match camera {
            Some(id) => Some(shown.camera(id).cloned().ok_or_else(|| format!("camera {id} is not in the scene"))?),
            None => shown.viewing().or_else(|| shown.cameras.first()).cloned(),
        };
        let textures = texture_ids(&self.ctx, &shown.textures);
        let scale = self.height as f32 / REFERENCE_HEIGHT;
        let frame = Rect::from_min_size(Pos2::ZERO, vec2(self.width as f32 / scale, REFERENCE_HEIGHT));
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(frame);
        let mut output = self.ctx.run_ui(raw, |ui| {
            let painter = ui.painter().with_clip_rect(frame);
            match &eye {
                Some(camera) => draw_through_camera(&painter, frame, shown, camera, &textures),
                None => {
                    draw_background(&painter, frame, &shown.environment);
                    let projector = Projector::new(&shown.camera, frame);
                    draw_ground(&painter, &projector, &shown.environment);
                    draw_ground_shadows(&painter, &projector, shown);
                    draw_grid(&painter, &projector, &shown.environment);
                    draw_objects(&painter, shown, &projector, &textures);
                }
            }
        });
        // Nothing uploads textures here (the pixels are filled on the CPU), so the changes are dropped on purpose.
        output.textures_delta.clear();
        let primitives = self.ctx.tessellate(output.shapes, scale);
        let mut lookup: HashMap<egui::TextureId, &TextureImage> = HashMap::new();
        for asset in &shown.textures {
            if let Some(id) = textures.get(&asset.id) {
                lookup.insert(*id, &asset.image);
            }
        }
        let rgba = rasterize(&primitives, &lookup, self.width as usize, self.height as usize, scale, self.threads);
        Ok(RenderedFrame { width: self.width, height: self.height, rgba })
    }
}

/// A triangle ready to fill: positions in output pixels (f64), always wound the same way round.
struct Tri<'a> {
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    area: f64,
    colors: [[f32; 4]; 3],
    uvs: [[f32; 2]; 3],
    texture: Option<&'a TextureImage>,
    /// The pixel columns `x0..x1` and rows `y0..y1` it can touch (its box inside the clip rectangle and the image).
    x0: f64,
    x1: f64,
    y0: usize,
    y1: usize,
}

/// Fills every mesh of `primitives` into a `width` x `height` image, in order (painter's order), and returns it as RGBA8.
/// The meshes are in points; `scale` is the pixels per point. A texture that is not in `textures` (egui's own white pixel,
/// which flat shapes use) is white.
fn rasterize(primitives: &[egui::ClippedPrimitive], textures: &HashMap<egui::TextureId, &TextureImage>, width: usize, height: usize, scale: f32, threads: usize) -> Vec<u8> {
    let s = f64::from(scale);
    let mut tris: Vec<Tri> = Vec::new();
    for clipped in primitives {
        let egui::epaint::Primitive::Mesh(mesh) = &clipped.primitive else { continue };
        let texture = textures.get(&mesh.texture_id).copied();
        // The clip rectangle as the GPU's scissor takes it: scaled, then rounded to whole pixels.
        let clip_x0 = (f64::from(clipped.clip_rect.min.x) * s).round().clamp(0.0, width as f64);
        let clip_x1 = (f64::from(clipped.clip_rect.max.x) * s).round().clamp(0.0, width as f64);
        let clip_y0 = (f64::from(clipped.clip_rect.min.y) * s).round().clamp(0.0, height as f64);
        let clip_y1 = (f64::from(clipped.clip_rect.max.y) * s).round().clamp(0.0, height as f64);
        for triangle in mesh.indices.chunks_exact(3) {
            let corner = |index: u32| mesh.vertices.get(index as usize);
            let (Some(v0), Some(v1), Some(v2)) = (corner(triangle[0]), corner(triangle[1]), corner(triangle[2])) else { continue };
            let point = |v: &egui::epaint::Vertex| [f64::from(v.pos.x) * s, f64::from(v.pos.y) * s];
            let mut area = edge_function(point(v0), point(v1), point(v2));
            if !area.is_finite() || area.abs() < 1e-9 {
                continue;
            }
            // Every triangle is walked the same way round, whichever way the mesh wound it.
            let order: [&egui::epaint::Vertex; 3] = if area < 0.0 {
                area = -area;
                [v0, v2, v1]
            } else {
                [v0, v1, v2]
            };
            let [a, b, c] = order.map(point);
            // A pixel is tested at its centre, x + 0.5.
            let x0 = (a[0].min(b[0]).min(c[0]) - 0.5).ceil().max(clip_x0);
            let x1 = ((a[0].max(b[0]).max(c[0]) - 0.5).floor() + 1.0).min(clip_x1);
            let y0 = (a[1].min(b[1]).min(c[1]) - 0.5).ceil().max(clip_y0);
            let y1 = ((a[1].max(b[1]).max(c[1]) - 0.5).floor() + 1.0).min(clip_y1);
            if !(x0 < x1 && y0 < y1) {
                continue;
            }
            let colors = order.map(|vertex| {
                let [r, g, b, a] = vertex.color.to_array();
                [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0]
            });
            let uvs = order.map(|vertex| [vertex.uv.x, vertex.uv.y]);
            tris.push(Tri { a, b, c, area, colors, uvs, texture, x0, x1, y0: y0 as usize, y1: y1 as usize });
        }
    }
    let mut out = vec![0u8; width * height * 4];
    fill_bands(&tris, width, &mut out, threads);
    out
}

/// Fills `out` (rows of `width` RGBA pixels) in bands of [`BAND_ROWS`] rows, on `threads` threads where the platform has them.
fn fill_bands(tris: &[Tri], width: usize, out: &mut [u8], threads: usize) {
    let row_bytes = width * 4;
    let bands: Vec<(usize, &mut [u8])> = out.chunks_mut(BAND_ROWS * row_bytes).enumerate().map(|(index, slice)| (index * BAND_ROWS, slice)).collect();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = threads.min(bands.len()).max(1);
        if threads > 1 {
            let mut groups: Vec<Vec<(usize, &mut [u8])>> = (0..threads).map(|_| Vec::new()).collect();
            for (index, band) in bands.into_iter().enumerate() {
                groups[index % threads].push(band);
            }
            std::thread::scope(|scope| {
                for group in groups {
                    scope.spawn(move || {
                        let mut scratch: Vec<[f32; 4]> = Vec::new();
                        for (row0, slice) in group {
                            fill_band(tris, width, row0, slice, &mut scratch);
                        }
                    });
                }
            });
            return;
        }
    }
    let _ = threads;
    let mut scratch: Vec<[f32; 4]> = Vec::new();
    for (row0, slice) in bands {
        fill_band(tris, width, row0, slice, &mut scratch);
    }
}

/// The edge function: positive when `p` is on the inner side of the edge `from` to `to` of a triangle wound the way
/// [`rasterize`] winds them. In f64: with sides of thousands of pixels f32 products lose whole pixels.
fn edge_function(from: [f64; 2], to: [f64; 2], p: [f64; 2]) -> f64 {
    (p[0] - from[0]) * (to[1] - from[1]) - (p[1] - from[1]) * (to[0] - from[0])
}

/// Whether a pixel centre with edge value `w` is inside. A centre exactly on an edge belongs to only one of the two
/// triangles that share it (the edge's two directions are opposite), so a seam is never blended twice.
fn covers(w: f64, from: [f64; 2], to: [f64; 2]) -> bool {
    if w != 0.0 {
        return w > 0.0;
    }
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    dy > 0.0 || (dy == 0.0 && dx < 0.0)
}

/// Fills the rows `row0..row0 + rows` (`out` holds exactly those rows) with every triangle in order and writes RGBA8.
fn fill_band(tris: &[Tri], width: usize, row0: usize, out: &mut [u8], scratch: &mut Vec<[f32; 4]>) {
    let rows = out.len() / (width * 4);
    let row1 = row0 + rows;
    // Premultiplied colour, 0 to 1.
    scratch.clear();
    scratch.resize(width * rows, [0.0; 4]);
    for tri in tris {
        if tri.y1 <= row0 || tri.y0 >= row1 {
            continue;
        }
        let edges = [(tri.b, tri.c), (tri.c, tri.a), (tri.a, tri.b)];
        for y in tri.y0.max(row0)..tri.y1.min(row1) {
            let py = y as f64 + 0.5;
            // Each edge value is a*px + b along the row: that bounds the columns the triangle can cover on this row.
            let mut lo = tri.x0;
            let mut hi = tri.x1;
            let mut empty = false;
            for (from, to) in edges {
                let a = to[1] - from[1];
                let b = -from[0] * a - (py - from[1]) * (to[0] - from[0]);
                if a > 0.0 {
                    lo = lo.max((-b / a - 0.5).floor() - 1.0);
                } else if a < 0.0 {
                    hi = hi.min((-b / a - 0.5).ceil() + 2.0);
                } else if b < 0.0 {
                    empty = true;
                    break;
                }
            }
            if empty || !(lo < hi) {
                continue;
            }
            let (xs, xe) = (lo.max(tri.x0) as usize, hi.min(tri.x1) as usize);
            for x in xs..xe {
                let p = [x as f64 + 0.5, py];
                let (w0, w1, w2) = (edge_function(tri.b, tri.c, p), edge_function(tri.c, tri.a, p), edge_function(tri.a, tri.b, p));
                if !(covers(w0, tri.b, tri.c) && covers(w1, tri.c, tri.a) && covers(w2, tri.a, tri.b)) {
                    continue;
                }
                let (l0, l1, l2) = ((w0 / tri.area) as f32, (w1 / tri.area) as f32, (w2 / tri.area) as f32);
                let mut color = [0.0f32; 4];
                for channel in 0..4 {
                    color[channel] = l0 * tri.colors[0][channel] + l1 * tri.colors[1][channel] + l2 * tri.colors[2][channel];
                }
                if let Some(image) = tri.texture {
                    let u = l0 * tri.uvs[0][0] + l1 * tri.uvs[1][0] + l2 * tri.uvs[2][0];
                    let v = l0 * tri.uvs[0][1] + l1 * tri.uvs[1][1] + l2 * tri.uvs[2][1];
                    let texel = sample(image, [u, v]);
                    for channel in 0..4 {
                        color[channel] *= texel[channel];
                    }
                }
                let pixel = &mut scratch[(y - row0) * width + x];
                let through = 1.0 - color[3].clamp(0.0, 1.0);
                for channel in 0..4 {
                    pixel[channel] = color[channel] + pixel[channel] * through;
                }
            }
        }
    }
    for (pixel, bytes) in scratch.iter().zip(out.chunks_exact_mut(4)) {
        for channel in 0..3 {
            bytes[channel] = (pixel[channel].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
        bytes[3] = 255;
    }
}

/// The premultiplied colour of `image` at `uv` (0 to 1 over the image): bilinear, repeating at the edges, as the viewport's
/// textures are (`TextureOptions::LINEAR` with `Repeat`).
fn sample(image: &TextureImage, uv: [f32; 2]) -> [f32; 4] {
    let (w, h) = (image.width as i64, image.height as i64);
    if w == 0 || h == 0 || image.rgba.len() < (w * h * 4) as usize {
        return [1.0; 4];
    }
    let x = uv[0] * w as f32 - 0.5;
    let y = uv[1] * h as f32 - 0.5;
    let (fx0, fy0) = (x.floor(), y.floor());
    let (tx, ty) = (x - fx0, y - fy0);
    let (ix0, iy0) = (fx0 as i64, fy0 as i64);
    let texel = |ix: i64, iy: i64| -> [f32; 4] {
        let i = ((iy.rem_euclid(h) * w + ix.rem_euclid(w)) * 4) as usize;
        let a = f32::from(image.rgba[i + 3]) / 255.0;
        [f32::from(image.rgba[i]) / 255.0 * a, f32::from(image.rgba[i + 1]) / 255.0 * a, f32::from(image.rgba[i + 2]) / 255.0 * a, a]
    };
    let (t00, t10, t01, t11) = (texel(ix0, iy0), texel(ix0 + 1, iy0), texel(ix0, iy0 + 1), texel(ix0 + 1, iy0 + 1));
    let mut out = [0.0f32; 4];
    for channel in 0..4 {
        let top = t00[channel] + (t10[channel] - t00[channel]) * tx;
        let bottom = t01[channel] + (t11[channel] - t01[channel]) * tx;
        out[channel] = top + (bottom - top) * ty;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKGROUND: [u8; 4] = [34, 36, 40, 255];

    /// A scene with nothing drawn but its solid background.
    fn empty_scene() -> Scene {
        let mut scene = Scene::default();
        scene.objects.clear();
        scene.environment.grid_visible = false;
        scene.environment.ground_visible = false;
        scene
    }

    /// The default cube alone on the background (no grid), so every pixel that differs from the background is the cube.
    fn cube_scene() -> Scene {
        let mut scene = Scene::default();
        scene.environment.grid_visible = false;
        scene.environment.ground_visible = false;
        scene
    }

    fn renderer(scene: &Scene, w: u32, h: u32) -> OfflineRenderer {
        OfflineRenderer::new(scene, w, h).unwrap()
    }

    fn pixel(frame: &RenderedFrame, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * frame.width + x) * 4) as usize;
        [frame.rgba[i], frame.rgba[i + 1], frame.rgba[i + 2], frame.rgba[i + 3]]
    }

    fn brightness(frame: &RenderedFrame) -> u64 {
        frame.rgba.chunks_exact(4).map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])).sum()
    }

    /// The box (x0, y0, x1, y1) of the pixels that differ from the background; none when there are none.
    fn bounds(frame: &RenderedFrame) -> Option<[i64; 4]> {
        let mut found: Option<[i64; 4]> = None;
        for y in 0..frame.height {
            for x in 0..frame.width {
                if pixel(frame, x, y) != BACKGROUND {
                    let (x, y) = (i64::from(x), i64::from(y));
                    found = Some(match found {
                        None => [x, y, x, y],
                        Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
                    });
                }
            }
        }
        found
    }

    fn save_if_asked(name: &str, frame: &RenderedFrame) {
        if let Ok(dir) = std::env::var("LMOTION_SPIKE_OUT") {
            let png = encode_png(frame.width as usize, frame.height as usize, &frame.rgba).expect("png");
            std::fs::create_dir_all(&dir).expect("output folder");
            std::fs::write(std::path::Path::new(&dir).join(name), png).expect("write png");
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn mesh_of_quad(texture: egui::TextureId, color: Color32, x0: f32, y0: f32, x1: f32, y1: f32, uv_shift: f32, clip: Rect) -> Vec<egui::ClippedPrimitive> {
        let mut mesh = egui::Mesh::with_texture(texture);
        let at = |x: f32, y: f32, u: f32, v: f32| egui::epaint::Vertex { pos: pos2(x, y), uv: pos2(u + uv_shift, v + uv_shift), color };
        mesh.vertices.extend([at(x0, y0, 0.0, 0.0), at(x1, y0, 1.0, 0.0), at(x1, y1, 1.0, 1.0), at(x0, y1, 0.0, 1.0)]);
        mesh.indices.extend([0, 1, 2, 0, 2, 3]);
        vec![egui::ClippedPrimitive { clip_rect: clip, primitive: egui::epaint::Primitive::Mesh(mesh) }]
    }

    fn whole(w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(w, h))
    }

    fn at(buffer: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * width + x) * 4;
        [buffer[i], buffer[i + 1], buffer[i + 2], buffer[i + 3]]
    }

    // ---- sizes and coverage

    #[test]
    fn rejects_sizes_outside_the_limits() {
        let scene = cube_scene();
        assert!(OfflineRenderer::new(&scene, 8, 720).is_err());
        assert!(OfflineRenderer::new(&scene, 1280, MAX_SIDE + 1).is_err());
        assert!(OfflineRenderer::new(&scene, MIN_SIDE, MAX_SIDE).is_ok());
    }

    #[test]
    fn frame_is_exactly_the_fixed_resolution() {
        for (w, h) in [(1280, 720), (1920, 1080), (640, 360), (333, 211)] {
            let frame = renderer(&cube_scene(), w, h).render(None, None).unwrap();
            assert_eq!((frame.width, frame.height), (w, h));
            assert_eq!(frame.rgba.len(), (w * h * 4) as usize);
            assert!(frame.rgba.chunks_exact(4).all(|p| p[3] == 255));
        }
    }

    #[test]
    fn background_fills_every_pixel_exactly() {
        // Two triangles cover the frame: no seam, no gap, no pixel blended twice, at odd sizes (band remainders) as well.
        for (w, h) in [(1280, 720), (1920, 1080), (333, 211)] {
            let frame = renderer(&empty_scene(), w, h).render(None, None).unwrap();
            assert!(frame.rgba.chunks_exact(4).all(|p| p == BACKGROUND), "{w}x{h}");
        }
    }

    #[test]
    fn gradient_background_runs_top_to_bottom() {
        let mut scene = empty_scene();
        scene.environment.background = BackgroundMode::Gradient;
        let frame = renderer(&scene, 640, 360).render(None, None).unwrap();
        let (top, bottom) = (pixel(&frame, 320, 0), pixel(&frame, 320, 359));
        assert!(top[2] > bottom[2] + 40, "top {top:?} bottom {bottom:?}");
        assert_eq!(pixel(&frame, 0, 180), pixel(&frame, 639, 180));
    }

    #[test]
    fn the_cube_is_drawn_in_the_middle_and_the_corners_stay_background() {
        let frame = renderer(&cube_scene(), 1280, 720).render(None, None).unwrap();
        save_if_asked("spike_cube_1280x720.png", &frame);
        assert_ne!(pixel(&frame, 640, 360), BACKGROUND);
        for (x, y) in [(0, 0), (1279, 0), (0, 719), (1279, 719)] {
            assert_eq!(pixel(&frame, x, y), BACKGROUND);
        }
        let [x0, y0, x1, y1] = bounds(&frame).expect("the cube is drawn");
        assert!(x0 > 100 && x1 < 1180 && y0 > 40 && y1 < 680, "{x0} {y0} {x1} {y1}");
    }

    // ---- determinism, threads, resolution independence

    #[test]
    fn rendering_is_deterministic_and_does_not_depend_on_threads() {
        let mut scene = cube_scene();
        scene.environment.grid_visible = true;
        scene.environment.ground_visible = true;
        let first = renderer(&scene, 640, 360).with_threads(1).render(None, None).unwrap();
        let again = renderer(&scene, 640, 360).with_threads(1).render(None, None).unwrap();
        let threaded = renderer(&scene, 640, 360).with_threads(4).render(None, None).unwrap();
        assert!(first.rgba == again.rgba);
        assert!(first.rgba == threaded.rgba, "band seams or thread order changed pixels");
        // The same renderer twice gives the same frame.
        let mut one = renderer(&scene, 640, 360);
        assert!(one.render(None, None).unwrap().rgba == one.render(None, None).unwrap().rgba);
    }

    #[test]
    fn geometry_and_line_weight_scale_with_the_resolution() {
        let scene = cube_scene();
        let small = bounds(&renderer(&scene, 320, 180).render(None, None).unwrap()).unwrap();
        let large = bounds(&renderer(&scene, 640, 360).render(None, None).unwrap()).unwrap();
        for index in 0..4 {
            assert!((large[index] - 2 * small[index]).abs() <= 4, "{small:?} {large:?}");
        }
        // The look is that of a 720-point frame: 1080p is the 720p picture at 1.5 times, not a different drawing.
        let a = renderer(&cube_scene(), 1280, 720).render(None, None).unwrap();
        let b = renderer(&cube_scene(), 1920, 1080).render(None, None).unwrap();
        let (a, b) = (bounds(&a).unwrap(), bounds(&b).unwrap());
        for index in 0..4 {
            assert!((b[index] as f64 - 1.5 * a[index] as f64).abs() <= 4.0, "{a:?} {b:?}");
        }
    }

    // ---- the scene, cameras, appearance

    #[test]
    fn the_scene_is_what_is_rendered() {
        let scene = cube_scene();
        let before = renderer(&scene, 640, 360).render(None, None).unwrap();
        let mut moved = cube_scene();
        moved.objects[0].position[0] = 1.5;
        let after = renderer(&moved, 640, 360).render(None, None).unwrap();
        assert!(before.rgba != after.rgba);
        let (a, b) = (bounds(&before).unwrap(), bounds(&after).unwrap());
        assert!(b[0] > a[0] + 20, "{a:?} {b:?}");
        // A time on a scene with no keyframes changes nothing, and the scene given is left as it was.
        let timed = renderer(&scene, 640, 360).render(Some(0.5), None).unwrap();
        assert!(timed.rgba == before.rgba);
        assert_eq!(scene.animation.time, cube_scene().animation.time);
        assert!(renderer(&scene, 640, 360).render(Some(f32::NAN), None).is_err());
    }

    #[test]
    fn a_scene_camera_renders_and_an_unknown_one_is_an_error() {
        let mut scene = cube_scene();
        let id = scene.add_camera(CameraMode::Orthographic).expect("camera");
        let mut renderer = renderer(&scene, 640, 360);
        let frame = renderer.render(None, Some(id)).unwrap();
        save_if_asked("spike_ortho_640x360.png", &frame);
        assert!(bounds(&frame).is_some());
        assert!(renderer.render(None, Some(id + 99)).is_err());
    }

    #[test]
    fn environment_brightness_changes_the_object() {
        let (mut dim, mut bright) = (cube_scene(), cube_scene());
        dim.environment.brightness = 0.5;
        bright.environment.brightness = 1.8;
        let (dim, normal, bright) = (renderer(&dim, 640, 360).render(None, None).unwrap(), renderer(&cube_scene(), 640, 360).render(None, None).unwrap(), renderer(&bright, 640, 360).render(None, None).unwrap());
        assert!(brightness(&dim) < brightness(&normal) && brightness(&normal) < brightness(&bright));
    }

    #[test]
    fn ground_shadows_darken_the_ground() {
        let mut lit = cube_scene();
        lit.environment.ground_visible = true;
        lit.environment.shadows = true;
        lit.environment.sun_shadows = true;
        lit.environment.ground_shadows = true;
        let mut plain = lit.clone();
        plain.environment.shadows = false;
        plain.environment.ground_shadows = false;
        let with = renderer(&lit, 640, 360).render(None, None).unwrap();
        let without = renderer(&plain, 640, 360).render(None, None).unwrap();
        save_if_asked("spike_shadow_640x360.png", &with);
        let darker = with.rgba.chunks_exact(4).zip(without.rgba.chunks_exact(4)).filter(|(a, b)| u32::from(a[0]) + u32::from(a[1]) + u32::from(a[2]) + 30 < u32::from(b[0]) + u32::from(b[1]) + u32::from(b[2])).count();
        assert!(darker > 200, "only {darker} pixels are darker with shadows on");
    }

    #[test]
    fn a_textured_material_shows_its_image_on_the_object() {
        let mut textured = cube_scene();
        let rgba: Vec<u8> = (0..16).flat_map(|_| [255u8, 0, 0, 255]).collect();
        let image = TextureImage { name: "red".to_owned(), width: 4, height: 4, rgba: Arc::new(rgba), png: Arc::new(Vec::new()) };
        textured.textures.push(TextureAsset { id: 1, image });
        textured.materials.push(Material { id: 1, name: "M".to_owned(), color: [255, 255, 255], metallic: 0.0, roughness: 1.0, opacity: 1.0, texture: Some(1), uv_scale: [1.0, 1.0], uv_offset: [0.0, 0.0], uv_rotation: 0.0 });
        textured.objects[0].material = Some(1);
        let mut plain = textured.clone();
        plain.materials[0].texture = None;
        let (with, without) = (renderer(&textured, 640, 360).render(None, None).unwrap(), renderer(&plain, 640, 360).render(None, None).unwrap());
        save_if_asked("spike_textured_640x360.png", &with);
        assert!(with.rgba != without.rgba);
        let [r, g, b, _] = pixel(&with, 320, 180);
        assert!(r > g + 20 && r > b + 20, "centre {r} {g} {b} is not red");
        let [pr, pg, pb, _] = pixel(&without, 320, 180);
        assert!(!(pr > pg + 20 && pr > pb + 20), "the plain white material should not be red");
    }

    // ---- animation sampling

    #[test]
    fn keyframes_are_sampled_at_the_frame_time_in_any_order() {
        let mut scene = cube_scene();
        scene.animation.add_key(Target::Object(1), Channel::Position, 0.0, [-2.0, 0.5, 0.0]).unwrap();
        scene.animation.add_key(Target::Object(1), Channel::Position, 1.0, [2.0, 0.5, 0.0]).unwrap();
        let mut r = renderer(&scene, 640, 360);
        let (start, middle, end) = (r.render(Some(0.0), None).unwrap(), r.render(Some(0.5), None).unwrap(), r.render(Some(1.0), None).unwrap());
        let centre = |frame: &RenderedFrame| {
            let b = bounds(frame).unwrap();
            (b[0] + b[2]) / 2
        };
        assert!(centre(&start) < centre(&middle) - 20 && centre(&middle) < centre(&end) - 20);
        // The middle frame is the cube standing at the middle of the move.
        let mut at_middle = cube_scene();
        at_middle.objects[0].position = [0.0, 0.5, 0.0];
        assert!(middle.rgba == renderer(&at_middle, 640, 360).render(None, None).unwrap().rgba);
        // Past the last key holds the last value; and going back gives the same frames as going forward.
        assert!(r.render(Some(4.0), None).unwrap().rgba == end.rgba);
        assert!(r.render(Some(0.0), None).unwrap().rgba == start.rgba);
        assert!(r.render(Some(0.5), None).unwrap().rgba == middle.rgba);
        // A fresh renderer asked for frame 0.5 first agrees.
        assert!(renderer(&scene, 640, 360).render(Some(0.5), None).unwrap().rgba == middle.rgba);
    }

    #[test]
    fn an_animated_scene_camera_and_an_ease_curve_are_sampled() {
        let mut scene = cube_scene();
        let id = scene.add_camera(CameraMode::Perspective).expect("camera");
        let home = scene.camera(id).unwrap().position;
        scene.animation.add_key(Target::Camera(id), Channel::Position, 0.0, [-2.0, home[1], home[2]]).unwrap();
        scene.animation.add_key(Target::Camera(id), Channel::Position, 1.0, [2.0, home[1], home[2]]).unwrap();
        let mut r = renderer(&scene, 640, 360);
        let (start, middle) = (r.render(Some(0.0), Some(id)).unwrap(), r.render(Some(0.5), Some(id)).unwrap());
        assert!(start.rgba != middle.rgba);
        let mut still = cube_scene();
        let still_id = still.add_camera(CameraMode::Perspective).unwrap();
        still.cameras[0].position = [0.0, home[1], home[2]];
        assert!(middle.rgba == renderer(&still, 640, 360).render(None, Some(still_id)).unwrap().rgba);
        // Ease In: a quarter of the way in time is less than a quarter of the way in distance.
        let mut eased = scene.clone();
        assert!(eased.set_interp(Target::Camera(id), Channel::Position, Interp::EaseIn));
        let (linear_quarter, eased_quarter) = (r.render(Some(0.25), Some(id)).unwrap(), renderer(&eased, 640, 360).render(Some(0.25), Some(id)).unwrap());
        assert!(linear_quarter.rgba != eased_quarter.rgba);
    }

    #[test]
    fn frame_counts_and_times() {
        assert_eq!(frame_count(5.0, 30.0, true), Ok(150));
        assert_eq!(frame_count(5.0, 30.0, false), Ok(151));
        assert_eq!(frame_count(0.5, 24.0, true), Ok(12));
        assert_eq!(frame_count(0.001, 1.0, true), Ok(1));
        assert_eq!(frame_count(600.0, 240.0, false), Ok(144_001));
        assert_eq!(frame_time(0, 30.0), Ok(0.0));
        assert!((frame_time(15, 30.0).unwrap() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn frame_count_and_time_refuse_bad_values() {
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(frame_count(bad, 30.0, true).is_err(), "duration {bad}");
            assert!(frame_count(5.0, bad, true).is_err(), "fps {bad}");
            assert!(frame_time(3, bad).is_err(), "fps {bad}");
        }
        assert!(frame_count(5.0, MAX_FPS + 1.0, true).is_err());
        assert!(frame_time(3, MAX_FPS + 1.0).is_err());
        // Huge products are refused, not wrapped or saturated into a giant allocation.
        assert!(frame_count(f32::MAX, 30.0, false).is_err());
        assert!(frame_count(1.0e9, 240.0, true).is_err());
        assert!(frame_count(1000.0, 240.0, true).is_err());
        assert!(frame_time(usize::MAX, 30.0).is_err());
        assert!(frame_time(MAX_FRAMES + 1, 30.0).is_err());
    }

    // ---- the rasteriser against known answers

    /// A 4 x 4 quad showing a 2 x 2 texture (red, green / blue, white) reads bilinearly (a quarter of the way into the
    /// first texel's neighbours at pixel (1, 1)) and repeats past 1.
    #[test]
    fn textures_are_sampled_with_uv_and_repeat() {
        let rgba = vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255];
        let image = TextureImage { name: "t".to_owned(), width: 2, height: 2, rgba: Arc::new(rgba), png: Arc::new(Vec::new()) };
        let id = egui::TextureId::Managed(7);
        let mut lookup = HashMap::new();
        lookup.insert(id, &image);
        let plain = rasterize(&mesh_of_quad(id, Color32::WHITE, 0.0, 0.0, 4.0, 4.0, 0.0, whole(4.0, 4.0)), &lookup, 4, 4, 1.0, 1);
        let [r, g, b, _] = at(&plain, 4, 1, 1);
        assert!((i32::from(r) - 159).abs() <= 3 && (i32::from(g) - 64).abs() <= 3 && (i32::from(b) - 64).abs() <= 3, "{r} {g} {b}");
        assert_eq!(plain, rasterize(&mesh_of_quad(id, Color32::WHITE, 0.0, 0.0, 4.0, 4.0, 1.0, whole(4.0, 4.0)), &lookup, 4, 4, 1.0, 1));
    }

    /// A texel that is half transparent is premultiplied and blended over what is behind it.
    #[test]
    fn a_transparent_texel_blends_over_the_background() {
        let image = TextureImage { name: "t".to_owned(), width: 1, height: 1, rgba: Arc::new(vec![255, 255, 255, 128]), png: Arc::new(Vec::new()) };
        let id = egui::TextureId::Managed(7);
        let mut lookup = HashMap::new();
        lookup.insert(id, &image);
        let out = rasterize(&mesh_of_quad(id, Color32::WHITE, 0.0, 0.0, 4.0, 4.0, 0.0, whole(4.0, 4.0)), &lookup, 4, 4, 1.0, 1);
        assert_eq!(at(&out, 4, 2, 2), [128, 128, 128, 255]);
    }

    /// Two triangles sharing an edge through pixel centres cover each pixel once, and premultiplied colour is added as
    /// colour + behind * (1 - alpha), not un-premultiplied.
    #[test]
    fn alpha_blending_is_premultiplied_and_a_shared_edge_is_not_blended_twice() {
        let red = Color32::from_rgba_premultiplied(100, 0, 0, 100);
        let single = rasterize(&mesh_of_quad(egui::TextureId::default(), red, 0.0, 0.0, 8.0, 8.0, 0.0, whole(8.0, 8.0)), &HashMap::new(), 8, 8, 1.0, 1);
        assert!(single.chunks_exact(4).all(|p| p == [100, 0, 0, 255]), "the diagonal pixels differ from the rest");
        // A second layer on top: blue 100 at alpha 100 leaves red * (1 - 100/255) = 61.
        let blue = Color32::from_rgba_premultiplied(0, 0, 100, 100);
        let mut both = mesh_of_quad(egui::TextureId::default(), red, 0.0, 0.0, 8.0, 8.0, 0.0, whole(8.0, 8.0));
        both.extend(mesh_of_quad(egui::TextureId::default(), blue, 0.0, 0.0, 8.0, 8.0, 0.0, whole(8.0, 8.0)));
        let out = rasterize(&both, &HashMap::new(), 8, 8, 1.0, 1);
        assert!(out.chunks_exact(4).all(|p| p == [61, 0, 100, 255]), "{:?}", at(&out, 8, 3, 3));
    }

    #[test]
    fn the_clip_rectangle_and_the_scale_are_applied() {
        let white = Color32::WHITE;
        let clipped = rasterize(&mesh_of_quad(egui::TextureId::default(), white, 0.0, 0.0, 8.0, 8.0, 0.0, Rect::from_min_max(pos2(2.0, 2.0), pos2(6.0, 6.0))), &HashMap::new(), 8, 8, 1.0, 1);
        assert_eq!(at(&clipped, 8, 1, 1), [0, 0, 0, 255]);
        assert_eq!(at(&clipped, 8, 3, 3), [255, 255, 255, 255]);
        assert_eq!(at(&clipped, 8, 6, 3), [0, 0, 0, 255]);
        // 2 x 2 points at 2 pixels per point is the 4 x 4 pixels in the corner.
        let scaled = rasterize(&mesh_of_quad(egui::TextureId::default(), white, 0.0, 0.0, 2.0, 2.0, 0.0, whole(4.0, 4.0)), &HashMap::new(), 8, 8, 2.0, 1);
        assert_eq!(at(&scaled, 8, 3, 3), [255, 255, 255, 255]);
        assert_eq!(at(&scaled, 8, 4, 4), [0, 0, 0, 255]);
    }

    /// A long thin diagonal triangle (a grid line) is filled along its span only, and the same either way the mesh winds.
    #[test]
    fn a_thin_diagonal_triangle_is_filled_the_same_whichever_way_it_winds() {
        let white = Color32::WHITE;
        let make = |reverse: bool| {
            let mut mesh = egui::Mesh::default();
            for (x, y) in [(1.0, 1.0), (60.0, 58.0), (60.0, 60.0)] {
                mesh.vertices.push(egui::epaint::Vertex { pos: pos2(x, y), uv: pos2(0.0, 0.0), color: white });
            }
            mesh.indices.extend(if reverse { [0, 2, 1] } else { [0, 1, 2] });
            vec![egui::ClippedPrimitive { clip_rect: whole(64.0, 64.0), primitive: egui::epaint::Primitive::Mesh(mesh) }]
        };
        let (forward, backward) = (rasterize(&make(false), &HashMap::new(), 64, 64, 1.0, 1), rasterize(&make(true), &HashMap::new(), 64, 64, 1.0, 1));
        assert!(forward == backward);
        let filled = forward.chunks_exact(4).filter(|p| p[0] == 255).count();
        assert!((30..400).contains(&filled), "{filled}");
        assert_eq!(at(&forward, 64, 60, 2), [0, 0, 0, 255]);
    }

    // ---- speed and memory (run on purpose: cargo test -p labsgraphics-ui-egui scene3d::render -- --ignored --nocapture)

    #[test]
    #[ignore = "timing run; prints the time per frame"]
    fn frame_time_at_1080p_and_4k() {
        let mut scene = cube_scene();
        scene.environment.grid_visible = true;
        scene.environment.ground_visible = true;
        scene.environment.shadows = true;
        scene.environment.sun_shadows = true;
        for _ in 0..8 {
            scene.add(Primitive::Sphere);
        }
        for (w, h) in [(1920, 1080), (3840, 2160)] {
            let mut r = renderer(&scene, w, h);
            let started = std::time::Instant::now();
            let frames = 5;
            for _ in 0..frames {
                r.render(None, None).unwrap();
            }
            println!("{w}x{h}: {:.0} ms per frame ({} MB output)", started.elapsed().as_secs_f64() * 1000.0 / frames as f64, w * h * 4 / 1_000_000);
        }
    }
}
