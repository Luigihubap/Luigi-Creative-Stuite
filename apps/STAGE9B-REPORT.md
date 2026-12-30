# Motion Stage 9B - frame scheduling

STATUS: NOT COMPILED, NOT RUN. The authoring environment has no Rust toolchain, so no test has been executed.
9B passes only when `cargo test -p labsgraphics-ui-egui scene3d::schedule` (and the 9A `scene3d::render` tests) pass on your build.

## Files
- NEW `crates/ui-egui/src/scene3d/schedule.rs` - scheduler + tests.
- `crates/ui-egui/src/scene3d.rs` - one line added: `mod schedule;`.
- Unchanged: 9A `render.rs`, Graphics, Luigi Art, UI, Cargo files. No encoding.

## What it does
- `ScheduleRequest { fps, start, extent: End|Duration, looping, camera }` -> `FrameSchedule::plan(&scene, &request)`.
- FPS only 24, 25, 30, 50, 60 (`SUPPORTED_FPS`).
- Automatic frame count via 9A's `frame_count` (loop: no repeated first pose; non-loop: includes last pose).
- Limits reuse 9A's `MAX_FRAMES` (200,000) and `MAX_FPS`.
- Validation: finite numbers, start >= 0, end > start, end <= scene animation length, known camera.
- Camera: explicit id, else the viewing camera, else the first camera, else the orbit view (same rule as the renderer), fixed at plan time.
- Deterministic timestamps: `frame(i)` = `start + i/fps` in f64 (no running sum), non-loop clamped to `end`, plus exact integer microseconds.
  Any index, any order, same result.
- `FrameSchedule::render(&mut OfflineRenderer, &frame)` just calls the existing `render(Some(time), camera)`.

## Tests (written, not run)
fps counts, refused fps, end vs duration, loop/non-loop, no frame past end, determinism/order, bad inputs, frame limit,
camera default/explicit/unknown, and one render through the 9A renderer.

## Notes
- Untested thresholds/compile details may need small fixes (e.g. import paths in the test module).
- `scene3d/scene3d.rs` is an older stray copy of `scene3d.rs`; I did not touch it.
