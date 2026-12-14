# Stage 3C: Luigi Motion interface (test build)

Status: **not verified as working.** The library code compiled; no tests were run and the screen has not been seen running.

## What was built
- Timeline: expandable layers; Position, Scale, Rotation and Opacity rows; stopwatches; keyframe navigators and diamonds;
  layer switches; blend mode, track matte and parent menus; coloured layer bars; time ruler, zoom and playhead.
- Viewer: magnification, preview resolution, play/step controls, timecode.
- Panels: the engine's effects (double-click to apply), layer properties, transform fields, easing buttons,
  add and delete layer buttons.
- Flat dark colours, "LM" brand box, 2D | 3D switch.

## 3D
The 3D tab is visible and opens the existing 3D workspace. No new 3D features; full 3D work is left for Stage 3H.

## Removed or replaced on the 2D screen
- The "3D Coming Soon" label: the tab is now clickable.
- The static preset folder list: replaced by the engine's real effects.
- The disabled "New Composition From Footage" card: replaced by the 2D Motion and 3D Workspace cards.
- The "Graph Editor" label and the decorative thumbnail, lock and opacity items in Layers & Assets.
- The ruler-label unit test for the old seconds ruler (a frame-ruler test replaces it).

## Checks (Linux, Rust 1.100.0, offline)
| Check | Result |
|---|---|
| `cargo check -p labsgraphics-motion-engine` | Passed |
| `cargo check -p labsgraphics-ui-egui --lib` | Passed, 29 warnings |
| `cargo test -p labsgraphics-motion-engine` (includes the new `tests/it/timeline.rs`) | **Not run**: build did not finish |
| `cargo test -p labsgraphics-ui-egui --lib -- motion_2d` | **Not run** |
| Clippy, rustfmt, web (wasm) build, Windows build | **Not run** |
| Manual clicking through the screen, comparison with the screenshots | **Not done** |

## Unfinished
- Render button (export is not connected).
- Dragging or trimming layer bars; Graph Editor.
- Some left toolbar tools stay disabled.
- Effect settings cannot be edited in the timeline (only the four transform rows).
- Two warning fixes (unused `CursorIcon` import, unused `tool` field) are in `stage3c-warning-fixes.patch`,
  **not applied in this ZIP** and not compiled.

## Project files
- `third_party/effectcraft` and Luigi Art were not edited. Nothing was committed; `.git/index` differs only because I ran `git status`.
- Changed files compared with the uploaded Stage 3B ZIP:

- `.git/index` (changed)
- `Cargo.lock` (changed)
- `crates/motion-engine/Cargo.toml` (changed)
- `crates/motion-engine/src/lib.rs` (changed)
- `crates/motion-engine/src/timeline.rs` (new)
- `crates/motion-engine/tests/it/main.rs` (changed)
- `crates/motion-engine/tests/it/timeline.rs` (new)
- `crates/ui-egui/src/panels/motion_2d/backend_native.rs` (changed)
- `crates/ui-egui/src/panels/motion_2d/backend_stub.rs` (changed)
- `crates/ui-egui/src/panels/motion_2d/panels.rs` (new)
- `crates/ui-egui/src/panels/motion_2d/timeline.rs` (new)
- `crates/ui-egui/src/panels/motion_2d/view.rs` (changed)
- `crates/ui-egui/src/panels/motion_2d.rs` (changed)
