# Acrylic Blend Brush — final delivery report

## What was built
One shared engine: the Mixer Brush (`crates/paint/src/mixer.rs`) with Acrylic behaviour (`acrylic.rs`). No second engine.

**Artistic mode (manual):** bristle streaks, canvas tooth / dry-brush, colour drag from the canvas, opaque body curve, drying along the stroke, per-stroke colour variation, paint thickness written to the layer height map (Impasto), Smooth/Rough switch. All 8 sliders + mode + enable are wired to the engine (`brush.mixer.acrylic`, also accepted as `acrylic` on `paint.mixerBrush`).

**Automatic mode:** `crates/paint/src/acrylic_auto.rs` + command `paint.acrylicAuto`. Blurred underpainting, then coarse-to-fine error-driven strokes that follow edges (isophotes), painted by the same Mixer engine. Progress (0..1), seed (deterministic), selection-aware, one Undo step, thickness into height map.

**UI:** Luigi Art Tools panel: the Acrylic button enables Acrylic mode; new "Acrylic Blend" and "Automatic Acrylic Painting" sections below Size/Blend. Existing tools and layout untouched.

**Stage 1 bug fixed:** raw string in `retouch_cmds.rs` (`paint.setCanvasSurface` params) ended early at `"#rrggbb"` and broke the build. Also fixed one test that built `MixerSettings` without `..Default::default()`.

## Verified
- `labsgraphics-paint`: compiles; tests passed (32 run in the acrylic/mixer filter: 12 new + existing Mixer frozen-kernel regression tests).
- `labsgraphics-engine-paint`: library compiles.
- `labsgraphics-ui-egui`: library compiles.

## Not verified (see bottom section for any update)
- 7 new engine tests (end of `crates/engine-paint/src/cmd/brush_cmds/tests.rs`) are written but were NOT run; command names used in them (select.rect, select.none, layer.setVisible, edit.undo) are unconfirmed.
- Full engine-paint and ui-egui test suites NOT run: regressions in other tools are not ruled out.
- App was NOT launched; NO screenshots of either mode; output quality vs reference images not judged.

## Known limits
- Auto Paint runs on the UI thread (large images freeze the window); max 25 megapixels.
- Auto Paint paints from the layer's current pixels: Undo before re-running with another Progress/Seed.
- Thickness is only visible with Canvas Properties lighting.
