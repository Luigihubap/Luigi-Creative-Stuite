# Luigi Motion painting performance review

## Status

Source review completed against the Painter's Shelf ZIP. One targeted hot-path optimisation has been added to the bristle-smudge path. **This update has NOT been compiled, tested, or benchmarked here**: the archive targets Rust 1.100.0, but no Rust toolchain is installed in this environment and the toolchain download is unavailable. Do not treat this ZIP as a verified release until the commands below pass.

## What the source already provides

- The canvas is presented by `ui-egui/src/gpu_canvas.rs` using mip-mapped sampling. The documented canvas path says pan/zoom samples the existing composite rather than recompositing the document for every zoom step.
- Brush edits upload only their damage rectangle.
- The GPU compositor handles supported documents and falls back to the CPU compositor for unsupported features or texture-limit cases.
- The GPU paper/paint-relief work adds paper texture and Acrylic paint-height support to the GPU compositor. Its report records GPU/CPU parity tests on lavapipe, but explicitly does **not** claim a real-GPU speedup or a completed app launch.
- The Impasto resize/zoom report records height-map resize/crop/rotate fixes and focused tests. It also lists Free Transform/Move height-map handling and large-document preview performance as remaining limitations.
- PNG and TIFF export paths already preserve resolution metadata; existing tests cover 300 PPI round trips. The New Document dialog supports inches and a selectable PPI value, but its first-run default is 1920 × 1080 at 72 PPI. Set print dimensions and 300 PPI when creating a fine-art print document.

## Source-level optimisation in this update

`crates/paint/src/retouch.rs` now reuses horizontal canvas-tooth noise samples across rows of a bristle-smudge dab, and calculates the vertical thread sample once per row. The scratch vector is retained by the Smudge instance and reused across dabs. The canvas-tooth formula is kept in the same operation order, with a regression test comparing the cached and original calculations exactly.

This targets the extra work introduced by Bristle Drag / Knife Drag. It is a source-level optimisation only; no speedup is claimed until benchmarked on the user's machine.

## Existing benchmark evidence and caveats

`docs/scorecard.md` is generated from a 2026-10-05 single-run baseline on an Apple M4 Pro under exceptionally high system load. It is useful for identifying scenarios, not for claiming current Windows performance. It reports several older brush scenarios above their budgets, while a 36 MP plain brush dab is tracked separately. These figures are not measurements of this Painter's Shelf ZIP on the user's computer.

## Verification on the target Windows computer

Run from the project root with the project's Rust 1.100.0 toolchain and Visual Studio C++ build tools installed:

```powershell
cargo test -p labsgraphics-paint cached_canvas_tooth_samples_match_the_original_formula
cargo test -p labsgraphics-paint bristles_make_the_drag_streaky_across_the_stroke
cargo test -p labsgraphics-paint
cargo test -p labsgraphics-gpu
cargo run --release -p labsgraphics-ui-egui --example interactive_bench -- --size 7360x4912 --reps 5
cargo run --release -p labsgraphics-ui-egui --example large_image_bench -- --size 7200x10800 --depth 16 --op brush
cargo run --release -p labsgraphics-ui-egui --example huge_doc_bench -- --size 20000x20000 --op view
```

The last two large-document runs are stress tests; monitor memory and stop if Windows begins paging heavily. Record the GPU adapter name and benchmark output. Also test manual strokes in the actual app at 100%, 200%, 400% and 800% zoom with Block-in, Oil Blend, Bristle Drag and Knife Drag. Check for input lag, delayed canvas refresh, and a hitch when the stroke is released.

## Print-quality check

For a 24 × 36 inch framed print, create a document at 7200 × 10800 pixels and 300 PPI. Export PNG or TIFF and verify the exported pixel dimensions and 300 PPI metadata. Do not upscale a small 1920 × 1080 painting and expect it to gain genuine detail; create the document at the intended print dimensions before painting.
