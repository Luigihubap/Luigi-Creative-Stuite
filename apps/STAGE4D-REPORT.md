# Motion Stage 4D: material and texture management

NOT COMPILED, NOT RUN, NOT TESTED. The sandbox this was written in has no Rust toolchain (no `cargo`, no `rustc`) and no
network. The change was written by reading the Stage 4C code and read through afterwards, with a crude bracket-balance
check only. Build on GitHub (`cargo test -p labsgraphics-ui-egui`, plus clippy and rustfmt if CI runs them) and send any
compile error or failing test back.

## Finding from the inspection
Stage 4B/4C already had most of this list, in one engine (`scene3d.rs` + the 3D Materials & Textures panel): materials with
rename, delete and assign; an image texture library saved with the scene; UV scale/position/rotation per material; Undo/Redo
steps for all of them; saving to the application's `ui.ron`. Stage 4D does not rebuild any of that. It adds only what was missing.

## Changed files (Motion only)
- crates/ui-egui/src/scene3d.rs          (Duplicate material, assign to all objects, two new Actions, 6 new unit tests)
- crates/ui-egui/src/panels/motion_3d.rs (Duplicate button, Assign to all objects button, usage counts in the lists)
- STAGE4D-REPORT.md

Not touched: Graphics, Luigi Art, panel layout/registry, Move/Rotate/Scale tools, Hierarchy & Scene, the texture import code,
the saved-file format (SAVE_VERSION is still 1; no new saved fields, so Stage 4B and 4C saved scenes open as before).

## What is new
1. Duplicate (button next to New Material): copies colour, metallic, roughness, opacity, texture and UV values, names the copy
   "<name> copy" ("copy 2"... when taken), gives it a new id, selects it. Objects that had the original keep it. One Undo step.
2. Assign to all objects: gives every object the selected material in one step (one Undo step). Objects that already have it
   are left alone. Single-object Assign and Remove work as before.
3. Usage counts: the material list shows how many objects use each material ("· 2"); the texture list shows how many materials
   use each texture. The selected material still shows "Used by N objects".
4. `create_material` now takes its name from a shared helper (same names as before: "Material", "Material 2"...).

## What already worked from 4B/4C and is kept (by reading, not run)
- Rename and delete a material (delete returns its objects to their own colour; the texture image is not deleted).
- A saved material can be reused on any number of objects (Hierarchy & Scene material box, or Assign in the Materials panel).
- Texture assignment and UV settings stay on the material; editing colour/metallic/roughness/opacity leaves them alone.
- Materials, assignments, texture library and UV values are written to `ui.ron` after every change and read back on start.
- Material Undo/Redo: every material, texture, assignment and UV change is a step in Edit > Undo/Redo.

## Tests written (not run)
Duplicate copies values, texture and UV with a new id and name; duplicate is one step that undoes/redoes and editing the copy
leaves the original alone; deleting a duplicate leaves the original, its texture and its objects; assign-to-all is one step that
undoes; a duplicate with texture and UV survives a simulated close and reopen (scene text + texture library through the context);
the new Actions run on the scene.

## Added in the follow-up pass (also not compiled or run)
- Texture rename (name box under the texture list; typing a name is one Undo step; saved with the library).
- Texture duplicate (shares the image, new id, "name copy"; refused when the library is full, button disabled then). Undoable.
- Deleting a material or texture that is in use asks for a second click ("Confirm delete"); unused ones delete at once.
- 2 more unit tests.

## Added in the second follow-up pass (also not compiled or run)
- Export Library... / Import Library... (top of the Materials panel): one JSON file holds all materials and the texture library.
  Import adds to the scene (never replaces): new ids, names kept unique ("Wall 2"), textures re-linked, UV kept, one Undo step.
  A wrong, damaged or too-big file is refused whole with a sentence on the status line.
- Choose objects (collapsible list with check boxes) + "Assign to N chosen": a material to several objects in one Undo step.
- Autosave of the window state (`ui.ron`, which holds the scene, materials and textures) every 10 s instead of 30 s
  (`auto_save_interval` in crates/ui-egui/src/app.rs; this is the only change outside the two Motion files, and it affects the
  whole app's autosave timing).
- Duplicate texture is disabled when it would go over the size limit, not only the count limit.
- The "Confirm delete" first click expires after 4 seconds.
- 3 more unit tests (some objects, library import/remap/undo, refused library files).

## What remains incomplete or limited
- A crash can still lose up to 10 s of edits; the library file is a manual export, not an automatic second copy.
- Library files do not carry the scene's objects or assignments (materials and textures only).
- The check boxes in Choose objects are kept for the session, not saved.
- Stage 4C limits unchanged: 16 textures, 12 MB of PNG, 1000 materials, no UV editor, no per-face mapping, flat shading,
  painter's-order drawing; the Undo history is not saved.
- `auto_save_interval` is assumed to exist on this eframe version's `App` trait; if the build says otherwise, delete those two
  small functions in app.rs.
- Rustfmt and clippy were not run; the panel's `materials` function is the one most likely to be flagged for complexity.
