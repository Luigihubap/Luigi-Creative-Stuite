# Motion Stage 7D: light animation

NOT COMPILED, NOT RUN, NOT TESTED, not clippy-ed, not rustfmt-ed (no Rust toolchain in the sandbox). Only a bracket-balance scan and a read-through of the diff were done.
Build on GitHub (`cargo test -p labsgraphics-ui-egui`, then clippy) and send back any error.

## Changed files (Motion only; Graphics and Luigi Art untouched; no new engine, timeline or dependency)
- crates/ui-egui/src/scene3d/anim.rs: `Target::Light`, `Track.light`, `light_supports` (which channels a light's kind uses), light values read and written by the
  same sampler as objects and cameras, `Scene::target_has`, light-aware load check, selection and history restore, 10 new tests.
- crates/ui-egui/src/scene3d.rs: four new `Channel` values (Color, Intensity, Range, SpotAngle; animation only, the transform tools never use them), light tracks
  dropped when a light is deleted, light ids and kinds passed to the load check.
- crates/ui-egui/src/panels/motion_3d.rs: the existing Animation section follows a selected light (channel rows, key buttons, curve buttons, key readout).
- STAGE7D-REPORT.md

## What is implemented (by reading; none of it has run)
1. A light's Position and Rotation are keyframed where its kind uses them: Point has Position; Directional has Rotation; Spot has both. Rotation takes the short way
   round, as for objects and cameras.
2. Intensity and Colour are keyframed for every kind. Colour is blended per channel (red, green, blue) and held to whole numbers 0 to 255; Intensity is held to 0..10.
3. A Spot light's Spot Angle and Range are keyframed (Point has Range only; Directional has neither). Values are held to the same limits a typed value has.
4. Any number of lights (the scene's limit of 64) can be animated at once, each with its own tracks, curves and keyframes.
5. It reuses the existing system: the same `Track`, `Keyframe`, `Interp` curves (Linear / Ease In / Ease Out / Ease In-Out per track), playhead, Play / Pause / Stop / Loop,
   `Change::Keys` Undo/Redo, and the same Animation section. No second engine or timeline.
6. Use: select a light in the Lights list (or click a light marker), move the playhead, press Position / Rotation / Colour / Intensity / Range / Spot Angle / All under
   "Key at playhead". Click a diamond to pick a key (that selects its light); "Delete key" removes it. The timeline shows one row per channel the light's kind uses.
   Each add, delete and curve change is one Undo/Redo step.
7. Save and restore: tracks carry a `light` flag (`#[serde(default)]`, so every scene saved before 7D reads as before). On load, a track whose light is not there, whose channel
   the light's kind does not use, or which is marked as both a camera's and a light's is dropped; values are clamped and keys sorted as for other tracks.
8. Playback and scrubbing write the sampled values into the scene's lights (the same list the Lights controls, the shading, the shadows and the light markers read), and the
   scene revision moves, so the viewport redraws with the new lighting. Tests check the lit surface and a light's reach (`incoming`) at several playhead times.

## Limits
- Not compiled or run; no visual check. Expect compile errors or lints on the first build. The tests were written by reading the code, not run.
- Editing a light by hand (Lights controls) does not auto-key; scrubbing or playing overwrites an unkeyed edit of an animated channel.
- Light edits in the Lights controls are not Undo steps (as before); only keyframe add/delete/curve changes are. Undo of a keyframe change does not re-evaluate the lights
  at the playhead until the next scrub or tick (as for objects and cameras).
- Deleting a light removes its keyframes with it (not restored by Undo, as light deletion itself was never an Undo step).
- Colour blends in sRGB values, not in linear light. Rotation is still per-axis degree blending; one curve per track; quadratic easings only.
- On/off (visible) and the shadow switch are not animated; the light's kind cannot change, so a track never changes its channel set.
- A Directional light's position is not a channel (it has no effect). The timeline strip grows to six rows for a Spot light; it is still inside Hierarchy & Scene.
- Many lights with shadows on are slow to draw while playing (each light is worked out for every face, as before); no performance check was made.
