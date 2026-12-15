# Stage 3C: Luigi Motion interface (test build), continuation

Status: **compiles; not verified as working.** Nothing was run or seen on screen; no tests were run.

## Done in the earlier Stage 3C pass (unchanged here)
Timeline (layers, Position/Scale/Rotation/Opacity rows, stopwatches, keyframes, switches, menus, ruler, zoom, playhead),
viewer controls, engine effects panel, layer properties, transform fields, easing, add/delete layer, 2D | 3D switch.

## Changed in this pass
1. **Graph Editor restored.** A "Graph Editor" button in the timeline header toggles a value-curve view of the selected layer's
   animated properties (each property scaled to its own range, up to 3 components coloured). Hold keys draw as steps and
   eased keys as smooth curves (a visual approximation of the easing, not the engine's exact curve). Click a key to select it; the
   Ease buttons then apply. Curves are read-only: keys cannot be dragged in the graph. Needs `KeyInfo.value` (new, from
   the engine's `prop.get`).
2. **New Composition From Footage restored** as a third card in the empty viewer, **disabled** (footage import is not connected).
3. **Animation Presets and Text folders restored** in Effects & Presets, using the engine's own lists:
   `animation_presets()` (folders by category, applied with `anim.applyBuiltinPreset`) and `text_presets()`
   (applied with `layer.applyTextPreset` to the first selected layer; the engine refuses non-text layers and the message is shown).
   Double-click applies; the search box filters them. Added to the adapter: `animation_preset_catalog`, `text_preset_catalog`,
   `apply_animation_preset`, `apply_text_preset`.
4. **Warning fixes.** `stage3c-warning-fixes.patch` was **not in the uploaded ZIP**, so the two fixes it was described as
   containing were made by hand (checked first: neither was already applied): removed the unused `CursorIcon` import and the unused
   `tool` field of the Motion state.
5. Git history (`_.git`, as uploaded), Stage 3B rendering work, Graphics, Luigi Art, `third_party/effectcraft`: not touched. Stage 3D not started.

## Files changed in this pass
- `crates/motion-engine/src/lib.rs`, `crates/motion-engine/src/timeline.rs`
- `crates/ui-egui/src/panels/motion_2d.rs`
- `crates/ui-egui/src/panels/motion_2d/{view,backend_native,backend_stub,panels,timeline}.rs`
- `STAGE3C-REPORT.md`

## Checks (Linux, Rust 1.100.0)
| Check | Result |
|---|---|
| `cargo check -p labsgraphics-motion-engine -p labsgraphics-ui-egui --lib` | **Passed** (needed network for git dependencies; the earlier `--offline` attempt failed only for that reason) |
| Warnings | 23 in the ui-egui lib; none from the two fixed items. 3 in `motion_2d.rs` are deprecated `egui::Id::new` calls (not addressed) |
| `cargo test` (engine, ui-egui) | **Not run** |
| Clippy, rustfmt, wasm build, Windows build | **Not run** |
| Manual run / visual check of Graph Editor, presets, footage card | **Not done** |

## Unfinished
- Render button; dragging/trimming layer bars; editing keys inside the Graph Editor; editing effect settings in the timeline.
- Footage import. Some left toolbar tools stay disabled.
- Preset buttons not tested against the engine's refusal paths (no layer, non-text layer).
