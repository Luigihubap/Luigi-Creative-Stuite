# Luigi Art — Stage 2: Paint Thickness and Height Map — Report

Stage 2 only. Built on the existing engine (Smudge / Impasto Mix in `labsgraphics-paint`, commands in
`labsgraphics-engine-paint`); no second painting engine, no interface redesign, nothing removed.
Environment: Rust 1.100.0, Linux, CPU only. No GUI was launched.

**Status: implemented and partly verified. This is NOT a full verification** — see "Not run / incomplete".

## What was built
| Requirement | Implementation |
|---|---|
| 1. Record paint thickness | `Layer::paint_height`: a 16-bit gray surface beside the layer's colour. `HeightStroke` (`paint/src/impasto.rs`) keeps a tiled `f32` working copy per stroke, committed in the same history step as the colour. |
| 2. Ridges / surface variation | `height_target`: per-mode profile (bristle ridges and grooves, dry bristle catches high spots, knife level plateau with raised lip and scraping, soft blend low and smooth), building on existing thickness. |
| 3. Lighting that reads as raised | `surface_light` / `light_row` / `light_region`: slope normals from neighbouring heights (not an emboss filter), diffuse + pit darkening + tight gloss; flat paint and bare canvas are untouched. Applied by the compositor (`compose/src/paint_relief.rs`) at draw time. |
| 4. Bristle vs knife textures | Distinct height profiles per mode (tested). |
| 5. Colour independent of thickness | Colour surface is never written by lighting; relief is computed when drawn. Tested. |
| 6. Adjustable thickness and light | `paintThickness` stroke param (0–100); document `PaintLight` (azimuth, elevation, relief) set by the new command `paint.setPaintLighting` (clamped, own undo step). Options-bar fields added inside the existing Impasto Mix controls: Paint Thickness, Light Direction, Light Height, Relief. |
| 7. Impasto Mix integration | Thickness is recorded by the existing `paint.smudge` impasto path. Also fixed `mix_pigment` for dark colours. |
| 8. Layers / undo / save-open / tools | Thickness is per layer; included in the document history; saved and opened as optional fields (older files open as before). Other tools record no thickness. |
| 9. Large canvases | Tiles are created only where a stroke paints; compositor reads only the rectangle being drawn and skips layers with no thickness there. |

## Fixed during this session (the partial zip had never been compiled)
- `HeightStroke` lacked `Debug` (compile error).
- `labsgraphics-paint` moved from dev- to normal dependency of `labsgraphics-compose` (compile error).
- Soft Blend height profile was taller than the knife plateau (test failure) — lowered.
- Lighting test used a slope that hit the shade limit at both strengths — gentler slope.
- Retouch test compared an 8-bit stored colour to an exact float — now tolerance of 0.01.
- Added `paint.setPaintLighting`, the `paintThickness` doc entry, UI fields, tool-option fields and reset.

## Completed tests (run, passed)
- **`labsgraphics-paint` full suite:** 301 passed, 0 failed, 1 ignored (a pre-existing ignored timing test). Includes the height/lighting maths tests.
- **8 Stage 2 engine tests** (`cargo test -p labsgraphics-engine-paint --lib stage2`): 8 passed, 0 failed:
  height format agrees between `doc` and `paint`; stroke records thickness and colour is unchanged by lighting; thickness option scales height (0 lays none); bristle vs knife surfaces differ (cross-section differs and bristle is rougher along the stroke); undo/redo restore thickness and lighting; lighting clamped and non-numeric values refused; plain Smudge/Blur leave no thickness; 4096×4096 canvas stroke.
- **3 save/open round-trip tests** (`cargo test -p labsgraphics-format --test it paint_thickness`): 3 passed, 0 failed:
  thickness (across a tile boundary) and non-default lighting reload exactly with colour unchanged; default lighting and no thickness open as defaults; a wrong-format thickness surface is dropped on open while colour is kept.
- **Compile checks:** `paint`, `doc`, `compose`, `engine-paint`, `format` and `ui-egui` compile (`cargo check -p labsgraphics-ui-egui` finished with no errors; only pre-existing workspace warnings).
- **Large-canvas timing:** one short impasto stroke on a 4096×4096 document took about 21 ms in the test run (CPU, one machine; a single data point, not a benchmark).

## Not run / incomplete
- **`labsgraphics-engine-paint` full suite:** started, hit the 298 s limit I had per command. 464 tests had passed and none had failed when it stopped (it was inside a slow content-aware patch test), but there is **no final result**. Existing-functionality status for this crate is therefore *unconfirmed*, not "passed".
- **Not run at all:** full suites of `labsgraphics-compose`, `labsgraphics-doc`, `labsgraphics-format` (other than the 3 new tests), `labsgraphics-engine-core` (including its damage-tracking tests), `labsgraphics-gpu`, and the `labsgraphics-ui-egui` tests.
- **No test exists for:** the compositor relief output (that lighting actually changes composited pixels on screen, and that a zero relief or no-thickness layer composites exactly as before); the GPU→CPU fallback for layers with thickness; interaction with selections, masks and layer opacity beyond the commit-time unit test in `paint`; a wide-canvas compositing benchmark; the UI fields behaving correctly when used (compile-checked only).
- **Not done:** live relief preview during a stroke (the relief appears when the stroke is committed).
- **No visual verification:** the application was not launched; how the relief looks was not inspected, and the shading constants (`RELIEF_PX`, gloss, cavity) are untuned.
- Round-trip coverage is for `.pcraft` via `save_to_bytes`/`load_from_bytes` only; the app's own save/open dialog path and other formats were not exercised.

## Files changed (summary)
`crates/paint/src/{impasto,retouch}.rs`, `crates/doc/src/{lib,paint_light}.rs`, `crates/compose/src/{paint_relief,composite,content,lib}.rs` + `Cargo.toml`, `crates/engine-core/src/damage.rs`, `crates/engine-paint/src/cmd/retouch_cmds.rs` + `retouch_cmds/{dab,tests}.rs`, `crates/format/src/{convert,manifest}.rs` + `tests/it/{main,paint_thickness_roundtrip}.rs`, `crates/gpu/src/plan/planner.rs`, `crates/ui-egui/src/{state/tool_options,tools/retouch_ui,tools/tool_reset,tools/retouch_ui/bar/tone}.rs`.
`STAGE2-STATUS.md` (earlier partial note) is kept, with a pointer to this report.

## To finish verification
`cargo test -p labsgraphics-engine-paint` (allow several minutes), then `-p labsgraphics-compose -p labsgraphics-doc -p labsgraphics-format -p labsgraphics-engine-core`, and add a compositor test for relief output.

---
## Update (interim, later than the sections above — supersedes them where they differ)
Full results are NOT final. What had been run when this ZIP was made:
- `labsgraphics-engine-paint` full suite: 736 passed, 1 failed, 6 ignored. The failure, `smudge_uses_the_brush_settings_spacing` (plain Smudge, no Impasto), also fails on the original Stage 1 commit b52c8e6, so it is pre-existing, not caused by Stage 2. Not fixed.
- `labsgraphics-compose` lib: 583 passed, 2 ignored. Integration tests: 17 passed, 1 failed — my new `stronger_relief_shades_more_and_zero_relief_is_exactly_flat` (both strengths hit the shading limit). The test was changed to lower strengths; the fix is NOT yet re-run.
- `labsgraphics-doc` and `labsgraphics-format`: finished with exit code 0 (counts not read).
- Added, never run: `crates/gpu/src/plan/tests.rs::paint_thickness_falls_back_to_the_cpu_and_plain_layers_stay_on_the_gpu` (planner level only; no GPU adapter was available).
- Not run / no result: `labsgraphics-gpu` suite, `labsgraphics-engine-core`, `labsgraphics-ui-egui` tests.
- New compositor tests are in `crates/compose/tests/it/paint_relief.rs` (7 tests: 6 passed, 1 failed as above).

---
## Verification attempt, 16 December 2026 (latest)
**Stage 2 verification is still incomplete. No new test result was obtained.**
- No engine-core test log was found in the uploaded ZIP.
- `cargo test --locked -p labsgraphics-engine-core` was started with Rust 1.100.0 on one CPU core. It was still compiling when the session's tool limit was reached: **no tests ran, no pass or fail**.
- `labsgraphics-ui-egui` tests: **not run**.
- Compose relief test `stronger_relief_shades_more_and_zero_relief_is_exactly_flat`: the earlier fix is **still not re-run**.
- GPU: the project owner reports a GPU integration failure related to R32Float on a software GPU. It was **not reproduced or verified** here, and no log of it was found in this report. Treat it as an open, reported failure.
- Known pre-existing failure (from the earlier run above): `smudge_uses_the_brush_settings_spacing`, which also fails on original Stage 1. Unchanged.
- This attempt made no source code changes; only this section was added.
