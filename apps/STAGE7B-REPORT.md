# Motion Stage 7B: interpolation and easing

NOT COMPILED, NOT RUN, NOT TESTED, not clippy-ed, not rustfmt-ed (no Rust toolchain in the sandbox). Only a bracket-balance scan was done.
Build on GitHub (`cargo test -p labsgraphics-ui-egui`, then clippy) and send back any error.

## Changed files (Motion only; Graphics and Luigi Art untouched; no new engine, timeline or dependency)
- crates/ui-egui/src/scene3d/anim.rs: `Interp` (Linear, Ease In, Ease Out, Ease In-Out), `Track.interp`, curve and short-way rotation in
  `Animation::sample`, `Scene::set_interp`, 4 new tests.
- crates/ui-egui/src/scene3d.rs: export of `Interp`, `Action::AnimSetInterp`.
- crates/ui-egui/src/panels/motion_3d.rs: interpolation buttons in the existing Animation section.
- STAGE7B-REPORT.md

## What is implemented (by reading; none of it has run)
1. Four curves shape the progress between two keyframes: linear, ease in (t squared), ease out, ease in-out (slow at both ends). Values at the keyframes
   are exact, and the first/last keyframe values still hold outside the keyed range.
2. The curve is chosen per track, that is per object and per channel (Position, Rotation, Scale separately). In the Animation section a row of
   buttons appears for each keyed channel of the selected object. Choosing one re-evaluates the object at the playhead at once.
3. Rotation tracks turn the short way: each axis moves by at most half a turn between two keyframes (350 to 10 goes through 360, not back through 180).
4. Scrubbing and playback are unchanged: the value is still a pure function of the playhead time, so scrubbing and playing give identical results.
5. Compatibility: `interp` is `#[serde(default)]`, so scenes and tracks saved in 7A load as Linear. Changing a curve is one Undo/Redo step (the
   existing `Change::Keys` snapshot already covers it). Interpolation is saved with the scene.

## Limits
- Not compiled or run; no visual check. Expect compile errors or lints on the first build.
- Short-way rotation also applies to rotation tracks keyed in 7A: a keyframe pair more than 180 degrees apart on an axis (e.g. 0 to 360) now takes the short
  way (no turn). For a full or longer spin add keyframes in between, no more than 180 degrees apart. There is no switch for the long way.
- Rotation is blended per axis in degrees (as the scene stores it), not as quaternions, so combined multi-axis turns are not a true shortest 3D rotation.
- The curve belongs to the whole track, not to one segment; the easings are quadratic only (no cubic or custom Bezier curves).
- The timeline strip does not draw the curve shape.
