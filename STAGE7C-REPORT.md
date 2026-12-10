# Motion Stage 7C: camera animation

NOT COMPILED, NOT RUN, NOT TESTED, not clippy-ed, not rustfmt-ed (no Rust toolchain in the sandbox). Only a bracket-balance scan was done.
Build on GitHub (`cargo test -p labsgraphics-ui-egui`, then clippy) and send back any error.

## Changed files (Motion only; Graphics and Luigi Art untouched; no new engine, timeline or dependency)
- crates/ui-egui/src/scene3d/anim.rs: `Target` (Object or Camera), tracks and key picks now name a target, `Channel::Focal` support, camera values read and
  written by the same sampler, 5 new tests (and the 7A/7B tests adapted to `Target`).
- crates/ui-egui/src/scene3d.rs: `Channel::Focal` (animation only; the transform tools never use it), camera tracks dropped when a camera is deleted,
  camera ids passed to the load check, the Animation actions act on the selected camera or object.
- crates/ui-egui/src/panels/motion_3d.rs: the existing Animation section follows the selection (see below).
- STAGE7C-REPORT.md

## What is implemented (by reading; none of it has run)
1. A camera's Position and Rotation are keyframed, and its Focal Length (a track whose value is the focal length in mm).
2. Any number of cameras (the scene's limit of 16) can be animated, each with its own tracks, curves and keyframes.
3. The same Linear / Ease In / Ease Out / Ease In-Out buttons choose the curve for each camera track; camera rotation also takes the short way.
4. Add, select and delete work as for objects: select a camera in the Cameras list, move the playhead, press Position / Rotation / Focal Length / All under
   "Key at playhead"; click a diamond to pick a key; "Delete key". Each is one Undo/Redo step (the existing `Change::Keys`). Picking a key selects its camera.
   The timeline strip shows the selected camera's three rows. An Orthographic camera has no Focal Length button (a focal track it already has is still shown).
5. Save and restore: tracks carry a `camera` flag (`#[serde(default)]`, so every older scene reads its tracks as object tracks). On load a track whose camera
   is not there, or whose channel the target does not have, is dropped.
6. Playback and scrubbing write the sampled values into the scene's cameras (the same list the Camera controls and the viewport read), so when the viewport
   looks through a camera (View Through Camera) it follows the playhead; the view redraws as the scene revision moves, as for objects.

## Limits
- Not compiled or run; no visual check. Expect compile errors or lints on the first build.
- Focal Length is interpolated like the others (curve per track); an Orthographic camera's size is not animated.
- Editing a camera by hand (Camera controls) does not auto-key; scrubbing or playing overwrites an unkeyed edit of an animated channel.
- Camera edits made in the Camera controls are not Undo steps (as before); only keyframe add/delete/curve changes are.
- Deleting a camera removes its keyframes with it (not restored by Undo, as camera deletion itself was never an Undo step).
- Only the selected camera's keys are drawn in the timeline; there is no "all cameras" overview, and no automatic camera switching (cuts) over time.
- Still per-axis degree blending for rotation, one curve per track, quadratic easings, as in 7B. The Animation controls remain small, inside Hierarchy & Scene.
