# Motion Stage 9A - offline rendering spike (second review revision)

STATUS: NOT PROVEN. Nothing here has been compiled or run (no Rust toolchain in the authoring environment). 9A passes
only when the tests below pass on your build AND the saved PNGs look like the Motion viewport. 9B is not started.

## Files changed (since the first 9A zip)
- `crates/ui-egui/src/scene3d/render.rs` - rewritten (renderer + tests). API changed:
  `OfflineRenderer::new(&scene, w, h)` then `.render(time, camera)` (was `new(w, h)` + `render(&scene, ..)`).
- `STAGE9A-REPORT.md` - this file.
Unchanged: `scene3d.rs` (still just `mod render;`), Cargo.toml/Cargo.lock (no dependencies), Graphics export, Luigi Art, Graphics, UI.

## Review findings and exactly what was fixed
1. Memory (fixed): `Scene` was cloned per frame (twice), including the undo/redo history, so a long export copied the
   whole history every frame. Now one copy is made per export with undo/redo cleared and reused for every frame.
2. Memory (fixed): the full-frame f32 RGBA buffer was 133 MB at 4K and 268 MB at 4096x4096 on top of the output. Now the
   frame is filled in 32-row bands; scratch is ~2 MB per thread, plus the RGBA8 output (33 MB at 4K).
3. Performance (fixed): every triangle tested every pixel of its bounding box, so each thin diagonal grid-line/shadow-edge
   triangle cost up to a whole frame of tests. Now each row computes the covered column span analytically and tests only
   those pixels (exact per-pixel test kept, so the result is the same).
4. Performance (fixed): single threaded. Bands now run on up to 8 threads (not on wasm); output is independent of thread
   count (test compares 1 vs 4 threads).
5. Rasterization precision (fixed): edge functions were f32; with sides of thousands of pixels products lose whole
   pixels. Now f64 for edge/area/barycentrics.
6. Resolution-dependent look (fixed, behaviour change): the viewport picks texture subdivision, shadow blur and 1 px strokes in
   pixels, so 4K would have looked thinner and with coarser texture warp than 720p. The scene is now drawn in a 720-point
   frame and scaled by `pixels_per_point = height / 720`: 1080p/4K are the 720p picture scaled (strokes scale too).
7. Animation (fixed/added): `frame_count(duration, fps, looping)` and `frame_time(i, fps)` helpers (a non-looping export
   includes its last pose, a looping one does not repeat frame 0); a non-finite time is rejected.
8. Tests added: premultiplied alpha (single and two-layer), semi-transparent texel, clip rect and scale, thin diagonal
   triangle winding independence, thread independence, brightness, ground shadows, textured material, keyframes
   (object and camera, ease curve, any frame order, hold past last key), 1920x1080 and odd sizes, plus an ignored
   timing test (`-- --ignored --nocapture`) for 1080p and 4K.

## Reviewed, no defect found by reading
- Alpha: vertex colours and textures are premultiplied; blend is src + dst*(1-a) in gamma space, as egui's renderer does.
- Texture: bilinear with half-texel offset, repeat wrap, premultiply before filtering (matches LINEAR/Repeat upload).
- Draw order and functions are the same as the viewport's (`draw_background`, ground, ground shadows, grid, objects).
- Lighting/shadows/reflections run in those shared functions, not re-implemented here.
- Animation: `apply_animation` writes only keyed channels as a pure function of time (held before first / after last
  key), so any frame order gives the same frame. `set_time` clamps to the duration; a looping export must pass times < duration.

## Still requires compilation / visual testing
- Compile: expect small fixes, especially egui 0.37 fork calls (`run_ui`, `tessellate(shapes, scale)` with a scale that
  differs from the context's, `Primitive::Mesh`), the test-only struct literals (`Material`, `TextureAsset`) and `Interp` use.
- Run: `cargo test -p labsgraphics-ui-egui scene3d::render` (all must pass).
- Look: `LMOTION_SPIKE_OUT=out cargo test ...` saves PNGs (cube, orthographic camera, shadow, textured). Compare with the
  Motion viewport for lighting, shadows, reflections, textures/UV. No pixel-diff against the GPU viewport exists.
- Measure: the ignored timing test; speed and memory figures here are estimates, not measurements.
- Test thresholds (shadow pixel count, textured-centre redness) are guesses until run.

## Known limits
Selection outlines/gizmos are not drawn; no motion blur; textures use the viewport's affine mapping (same artefacts);
frames are opaque (alpha 255) over the scene background; max 4096 per side.

## Encoder licensing / Windows (desk research from memory, no network - verify before 9B)
GIF and PNG sequence reuse existing code (`craft-image-codecs` GIF encoder, `encode_png`), no new dependency. MP4: Windows
Media Foundation H.264 (OS-provided, Windows-only, even width/height) looks best; openh264 patent cover applies only to
Cisco's binary; avoid bundling FFmpeg/libx264 (GPL). WebM: libvpx (BSD) needs a C/MSVC build; rav1e (BSD-2) is slow - optional.

## Second review changes
- `frame_count(duration, fps, looping)` and `frame_time(index, fps)` now return `Result`. They refuse zero, negative and non-finite
  duration/fps, fps above `MAX_FPS` (240), and a count above `MAX_FRAMES` (200,000; 10 minutes at 240 fps is 144,001). The product
  is computed in f64 and checked before converting, so nothing wraps or saturates. New test `frame_count_and_time_refuse_bad_values`.
- Clippy: `#[allow(clippy::too_many_arguments)]` on the test helper `mesh_of_quad`.
- Compile-risk re-read: no other findings by reading; it is still uncompiled.

## Running the 9A tests on Windows (PowerShell)
Needs Rust (rustup, the toolchain in `rust-toolchain.toml`), Visual Studio Build Tools (C++ workload) and internet access for the
git dependencies. The first build is long.
```
cd "luigi graphics new\lu"
# 1. the 9A tests
cargo test -p labsgraphics-ui-egui scene3d::render -- --nocapture
# 2. the proof PNGs
$env:LMOTION_SPIKE_OUT = "$PWD\spike_out"
cargo test -p labsgraphics-ui-egui scene3d::render -- --nocapture
explorer spike_out
# 3. optional timing at 1080p and 4K
cargo test -p labsgraphics-ui-egui scene3d::render -- --ignored --nocapture
```
PNGs written: `spike_cube_1280x720.png`, `spike_ortho_640x360.png`, `spike_shadow_640x360.png`, `spike_textured_640x360.png`.
Check them against the Motion viewport: lighting, shadows, textures. If you only build on GitHub Actions, add the same `cargo test`
line to a workflow step and upload `spike_out` as an artifact.

## 9A REMAINS UNVERIFIED
It has not been compiled or run. 9A passes only when every test above passes and the PNGs have been looked at and match the viewport.
