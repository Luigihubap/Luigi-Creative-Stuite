# GPU paper and paint-relief compositing: change report

## Cause of the warning
`crates/gpu/src/plan.rs` refused the GPU for any document with a canvas texture or colour ("canvas texture or colour
(composited on the CPU)"). Behind it, the planner also refused any raster layer with paint thickness (`paint_height`,
created by Acrylic). Documents painted with Acrylic on textured paper hit both, so every whole-document edit was a CPU redraw.

## Changes
- `Kernel::Paper` (`fs_paper`): the opaque paper backdrop, ported from `compose::paper` / `CanvasSurface`.
- Paper tint of the Background layer and paint-relief lighting: in the shader's single layer fetch (`layer_texel`), in the
  CPU's order (relief, paper, mask).
- `Role::Height`: paint thickness uploaded as R32F through the CPU's own `read_region` (identical values), bound in the
  otherwise unused `tex_b` slot, with a 1-tile apron into neighbouring page cells so there are no page seams.
- Passes using relief or paper are never batched. Parameters travel in the `q0..q2` uniform words.
- `compose::relief_params` and `paint::impasto::{light_vector, RELIEF_PX}` made public so the GPU uses the CPU's light vector.
- `paper_height` is written with one `return` after the `switch` and `fbm` has a runtime-bounded loop with no `break`, to
  stay clear of the FXC X3507 failure the project documents (untested on FXC here).
- Remaining CPU fallbacks: a height surface with a non-zero default pixel, and a non-raster Background while paper is visible.
- New: `crates/gpu/examples/bench_paper_relief.rs`, `scripts/windows/bench-paper-relief.{ps1,bat}`.
- Not touched: brush/pencil engines, `engine-paint`, `mixer.rs`, Skin Tone Lab, zoom/resize/threading/memory code.

## Tests run (Linux sandbox, GPU = lavapipe software Vulkan, Rust 1.100.0)
- gpu unit tests: 67 passed.
- gpu integration suite: 158 passed, 1 pre-existing `#[ignore]` (stress test).
- New: 8 GPU-vs-CPU parity tests (every texture/scale/colour, 8/16/32-bit, 6 lights, paper height with relief, masks, blend
  modes, clipping, groups, effects, chunk/tile/page seams, four-tile corner, incremental edits) and 4 planner tests.
- Mutation check: removing the height apron makes the seam tests fail (95/255 error at the 2048 px page edge); restored.
- `paint`: 338 passed. `compose`: 591 unit + 18 integration passed.
- clippy: no errors in gpu/compose. Default clippy fails on the pre-existing `crates/paint/src/mixer.rs:323`
  (cognitive complexity 40/30), a file this change does not touch.
- `cargo check -p labsgraphics` (whole app) passed earlier in the work.

## NOT verified
- The full application build/link was not completed, so the app has not been launched.
- No real GPU, DirectX 12 or FXC run. Run `scripts\windows\bench-paper-relief.bat -Quick` (add `-Fxc`) and send back
  `bench-results\*.txt` and `*.csv`.
- No GPU speedup is claimed. Sandbox CPU-compositor timings (2048x1536): about 86 ms plain, about 1.4 s with paper,
  about 1.7 s with paper plus thickness; the sandbox's "GPU" is a CPU emulation and its numbers mean nothing.
