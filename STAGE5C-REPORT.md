# Motion Stage 5C: camera system

NOT COMPILED, NOT RUN, NOT TESTED. The sandbox this was written in has no Rust toolchain (no `cargo`, no `rustc`) and no
network. The change was written by reading the Stage 5B code and read through afterwards, with a crude bracket-balance check and
a hand check of the expected numbers in the new tests. Build on GitHub (`cargo test -p labsgraphics-ui-egui`, plus clippy and
rustfmt if CI runs them) and send any compile error or failing test back.

## Changed files (Motion only)
- crates/ui-egui/src/scene3d.rs          (scene cameras: model, add/select/rename/edit/delete, camera view, projection, markers, picking, preview, persistence, 13 unit tests)
- crates/ui-egui/src/panels/motion_3d.rs (Cameras section in Hierarchy & Scene)
- STAGE5C-REPORT.md

Not touched: Graphics, Luigi Art, panel layout/registry, materials/textures, Stage 5A environment, Stage 5B lights (only
read), the Move/Rotate/Scale tools. No second engine: the existing `Projector` got an orthographic option and a `for_camera`
constructor, and a camera view runs the viewport's own drawing (`draw_background`, `draw_ground`, `draw_grid`, `draw_objects`,
the same lighting and brightness). The viewport's orbit camera (`Camera`) is unchanged and is still the scene view.

## What is implemented (by reading; none of it has run)
1. Add / select / rename / delete cameras: "+ Perspective" and "+ Orthographic" in Hierarchy & Scene, a row per camera (click to
   select), name box, Delete. Names kept unique ("Camera 2"); ids never reused; up to 16 cameras. Cameras can also be selected by
   clicking their marker in the viewport (lights first, then cameras, then objects).
2. Perspective and Orthographic modes (switchable on the selected camera).
3. Position and rotation (typed values; the camera looks along -Z turned by the rotation, X then Y then Z, in degrees, like
   objects), Focal length (10 to 300 mm, on a 24 mm tall frame; the panel shows the field of view) for Perspective, Size (frame
   height in scene units) for Orthographic.
4. Switch views: "View Through Camera" makes the viewport look through the selected camera; "Back to Scene View" (panel) or a
   "Scene View" button in the viewport returns. Looking through a camera, the viewport shows the scene in a 16:9 frame on a dark
   surround, labelled "Camera View: name (mode)"; nothing in it orbits, picks or drags, and no gizmos, light or camera markers
   or selection tint are drawn. Deleting the camera being viewed returns to the scene view.
5. Camera preview: under the selected camera's controls, a 16:9 thumbnail of the scene seen through it, live.
6. Multiple cameras in one scene, switched between by View Through Camera; each shows a pyramid marker in the scene view
   (accent colour when selected).
7. Persistence: cameras, the selected camera, the id counter and the active camera view are saved with the scene (same `ui.ron`
   mechanism, serde defaults, SAVE_VERSION unchanged); a Stage 5B scene opens with no cameras. On load a camera with a bad number or
   a repeated id is left out and the rest kept; values are held in range; a missing selected/viewed camera is dropped.
8. Orthographic back-face test uses the camera's direction, not the eye position.

## Tests written (not run)
Add/select/names/limit/id reuse; one selection at a time across objects, lights and cameras; rename/mode/edit/clamp/refuse/delete;
view switching and delete-while-viewing; perspective projection (centre, behind camera, up/right, focal length doubling,
rotations); orthographic projection (no shrinking, size sets the frame, direction to eye); 16:9 frame; drawing through a camera and
the preview; markers and picking; a cube straight on in orthographic shows one face; saved round trip and an older file;
damaged list; context persistence into a new session and the Actions.

## What remains incomplete or limited
- Camera edits are not steps of Edit > Undo/Redo (nor are lights and environment). Delete camera cannot be undone.
- Cameras have no gizmo and no "look at" or "match to scene view": position and rotation are typed values only.
- The frame is always 16:9 (no resolution/aspect setting, no near/far clip, no depth of field, no safe-area guides); Export is
  unchanged and does not render through a camera.
- The camera view has no navigation (by design) and no picking; there is no picture-in-picture inset in the scene view.
- Drawing is still painter's order with no depth buffer; an Orthographic camera clips only behind its own position.
- Things most likely to need a fix at build time: `ui.put`, `Painter::with_clip_rect`, `usize::div_ceil`, `Context::run_ui`
  inside the new paint tests, and the let-chains. Rustfmt (width 160) and clippy were not run; clippy may flag `cameras_section`
  or `draw_cameras` for length.
