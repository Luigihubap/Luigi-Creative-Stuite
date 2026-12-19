# Acrylic Blend — Smooth mode fix report

## Problem (reproduced before changing anything)
Smooth only scaled Rough's numbers down, so both modes used one renderer and looked almost the
same. Automatic painting laid flat-colour strokes up to ~50 px wide on a heavily blurred ground:
blocky opaque patches, a pale halo round the head, lost eyes/lips/braids.
Baseline renders: `acrylic-smooth-renders/before_baseline_source_smooth_rough.png`.

## Changes (one shared engine, no second engine, no new UI, settings unchanged)
- `crates/paint/src/acrylic.rs` — Smooth has its own per-pixel renderer:
  soft hair fibres (smooth noise, no lane edges) that never empty a pixel of paint; a fine, subtle
  canvas weave (zero at Roughness 0); a glaze body curve that builds gradually (never opaque in one
  dab); a directional smear of the paint already on the canvas behind each dab (`DabFrame::smear`);
  thinner paint-height record. Rough's code path is unchanged.
- `crates/paint/src/mixer.rs` — shared dab loop uses `body_for` and the Smooth smear (reads a copy
  of the dab rectangle taken before painting, so it cannot feed on itself).
- `crates/paint/src/acrylic_auto.rs` — Smooth planning: smaller brushes (`radii_for`), tighter ground,
  lower threshold, finer grid, soft tip (hardness 0.3), glaze flow, finer reference in the last pass,
  smaller colour jitter, and each stroke painted as short linked pieces loaded with the photograph's
  colour along the stroke while the pickup well carries over (gradual colour pickup/blend).
  Rough planning is unchanged (`radii()` still returns the old sizes).
- `crates/paint/examples/acrylic_compare.rs` — render harness (PPM in/out, smooth|rough).

## Verified
- `cargo test -p labsgraphics-paint`: 317 passed, 0 failed (incl. Mixer regression tests and 4 new
  tests: Smooth never empties paint / calmer than Rough; fibres, weave, smear and glaze differ from
  Rough; Smooth closer to the photo than Rough; Smooth deterministic; Rough brush sizes unchanged).
- Rendered Smooth and Rough on three portraits (pencil drawing, oil painting, digital painting) and
  compared with the reference painting: see `acrylic-smooth-renders/`.
  Smooth: soft transitions, no visible stroke boundaries, facial detail kept, finer marks.
  Rough: bold bristle-built strokes. The two are visibly different renders.

## Also verified
- engine-paint: builds, 7/7 acrylic tests pass. ui-egui: library compiles.

## Not verified / limits
- `labsgraphics-engine-paint` builds and its 7 acrylic tests pass; `labsgraphics-ui-egui` library
  compiles (`cargo check`). The full engine-paint and ui-egui test suites were not run, and the
  Windows installer and the running app were not built or launched here.
- No render of manual Smooth strokes was made; manual Smooth is covered by unit tests only.
- No Luigi Art screenshot was supplied; the oil portrait was used as the reference look.
- Smooth is slower (~10 s for 640x800, release) and still hits the 30,000-stroke cap; raising the cap
  to 60,000 changed the result very little. Auto painting still runs on the UI thread.
- The canvas weave in Smooth shows through the paint-height map (Canvas Properties lighting), not as
  a colour overlay (no fake texture). Reference's visible linen weave is therefore only approximated.
- Rough output is unchanged: its bristle marks in auto mode are modest and its halo remains.
