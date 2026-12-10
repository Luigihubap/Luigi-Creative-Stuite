# Motion Stage 7A: keyframe foundation

NOT COMPILED, NOT RUN, NOT TESTED, not clippy-ed, not rustfmt-ed. The sandbox has no Rust toolchain (as for 6A to 6D). The edits were checked
only by a bracket-balance scan. Build on GitHub (`cargo test -p labsgraphics-ui-egui`, then clippy) and send back any error.

## Inspection result
Motion had no timeline of its own. The only timeline in the project is the document video timeline (`panels/timeline_ui.rs`, `doc.timeline`),
which belongs to Graphics documents and was left untouched. Keyframes were therefore added to the existing Motion scene (`Scene` in
`scene3d.rs`), reusing its objects, its Position/Rotation/Scale `Channel`, `put`/`channel_value`, its Undo/Redo (`Change`), its `apply` action
queue and its save/restore. No new engine, no new dependency, no new panel (the approved layout is unchanged).

## Changed files (Motion only; Graphics and Luigi Art untouched)
- crates/ui-egui/src/scene3d/anim.rs (new): keyframe data, interpolation, playback, sanitising, 8 tests.
- crates/ui-egui/src/scene3d.rs: `mod anim`; `Channel` gets serde; `Scene.animation`; `Change::Keys` (undo/redo); `Scene::remove` drops the
  object's keys; `SavedScene.animation` (save, load, `#[serde(default)]` so older scenes load); 9 `Action::Anim*` variants; `Outline.animation`.
- crates/ui-egui/src/panels/motion_3d.rs: an "Animation" section in the existing Hierarchy & Scene panel.
- STAGE7A-REPORT.md

## What is implemented (by reading; none of it has run)
1. Keyframes for Position, Rotation and Scale. A track is one object's one channel; each keyframe holds a time (seconds) and an X/Y/Z value.
   Linear between keyframes, held before the first and after the last.
2. Add: select an object, move the playhead, click Position / Rotation / Scale / All under "Key at playhead" (keys the object's current values;
   a key at the same time is updated). Select: click a diamond in the timeline. Delete: "Delete key". Add and delete are single Undo/Redo steps.
3. Keys are stored per object and channel, with time and value, in the scene.
4. Playback: Play/Pause, Stop (back to 0), Loop, time box, length box (0.5 to 600 s, default 5 s), a ruler with a red playhead that can be
   clicked or dragged. Playing and scrubbing write the sampled values into the objects' own position/rotation/scale, so the viewport,
   gizmos and the object fields follow.
5. Save/restore: tracks, length, playhead time and Loop are saved with the scene and read back with the same checks as other scene data
   (bad numbers dropped, unknown objects dropped, times and values clamped, keys sorted). Playing state and the picked key are not saved.

## Limits and known weaknesses
- Not compiled or run; no visual check. Expect compile errors or clippy lints on the first build. The Animation controls are small because they
  sit inside the Hierarchy & Scene panel (no dedicated timeline panel, to keep the approved interface unchanged).
- Playback only advances while the Hierarchy & Scene panel is drawn (open and not collapsed away); close it and playback holds.
- Linear interpolation only (no easing or curves); rotation is interpolated per axis in degrees, not as quaternions.
- A keyframe's time or value cannot be edited directly: delete it, or move the playhead and key again (same time replaces the value).
- Moving an object by hand does not auto-key it. After a manual edit of an animated channel, scrubbing or playing overwrites that edit with
  the animated value unless it was keyed.
- Undo does not cover playhead moves, Play/Stop, Loop or the length (only adding and deleting keyframes). Changing the length moves keys past
  the new end onto it and clears the picked key.
- Only objects are animated (no cameras, lights, materials or text properties).
- Playback does not write a saved copy every frame; the pause does.
