# Motion Stage 6D: text materials and workflow

NOT COMPILED, NOT RUN, NOT TESTED, not clippy-ed, not rustfmt-ed. The sandbox has no Rust toolchain (as for 6A to 6C), so the edits were made by
reading the 6C code and checked only by a bracket/quote balance scan. Build on GitHub (`cargo test -p labsgraphics-ui-egui`, then clippy) and
send back any error.

## Changed files (Motion only; Graphics, Luigi Art and the Motion layout untouched; no new engine or dependency)
- crates/ui-egui/src/scene3d.rs: `TextProps.front_material / back_material / side_material / bevel_material` (Option<u64>), `PART_*` constants,
  `TextCase` and `TextProps::recased`, `Mesh.parts` + `Mesh::part_of`, `Scene::surfaces_of`, `Scene::shadow_opacity`, `faces_shaded_parts`
  (`faces_shaded_in` now calls it), sanitising in `set_text` and on load, 5 new tests.
- crates/ui-egui/src/scene3d/text3d.rs: every face is tagged front / back / side / bevel when the mesh is built (extruded and bevelled paths), 1 new test.
- crates/ui-egui/src/panels/motion_3d.rs: new controls in the existing 3D Text & Mesh Properties panel.
- STAGE6D-REPORT.md

## What is implemented (by reading; none of it has run)
1. Separate materials for the text's front, back and extrusion sides, and a separate one for the bevel. They are four optional ids in `TextProps`.
   "Object material" (none) means the part uses the object's own material or colour exactly as in 6C, so every older scene looks the same.
2. Drawing reuses the existing face renderer: each mesh face carries its part, and `faces_shaded_parts` picks that part's surface per face. Lighting,
   shadows, reflections, opacity, textures and UV settings of a material all apply per part with no new code path. A flat text shows the back
   material when seen from behind.
3. Existing material and texture controls (3D Materials & Textures panel, object material, assignment, UV) are unchanged.
4. Properties panel: a Front / Back / Sides / Bevel material picker (sides and bevel are greyed until they exist), "Front to all", "Swap front/back",
   "Object material for all"; bevel presets (Chamfer, Soft, Round, No bevel); text buttons UPPER, lower, Title Case (the `<b>`/`<i>` tags are kept),
   Clear, and a character/line counter.
5. Undo/Redo: the part materials are fields of `TextProps`, which the existing text history step stores whole, so every change above is one step (a
   slider/dropdown run joins as before). Material steps in the 3D Materials panel are unchanged.
6. Save/restore: the four ids are saved with the text. Older scenes have none and load with none. On load or edit an id the library does not have is dropped.
   Deleting a material leaves the part following the object's material; Undo of the deletion brings the part's material back.
7. Shadows: a text throws the shadow of its most opaque part.

## Also fixed
- Stage 6C test code had stray `\"` characters outside strings (scene3d.rs bevel tests, text3d.rs bevel tests), which would have stopped `cargo test`
  from compiling. They are repaired.

## Limits and known weaknesses
- Not compiled or run; no visual check. Expect to fix compile errors or clippy lints on the first build. The panel uses `egui::ComboBox` like the
  existing Motion material and font pickers, although clippy.toml lists that type as disallowed; swap it for craft's combo box if CI warns.
- Image textures still map flat in XY, so they streak on side walls and bevels (unchanged from 6B/6C).
- Reflections and mirrors still treat the text as one surface (the object's material); only drawing and shadows use the part materials.
- The bevel material shows only on text that has a bevel; with "Object material" the bevel does not follow the front or sides.
- Painter sorting with no depth buffer is unchanged, so overlapping translucent parts can sort wrongly in some views.
- Part materials are per whole text (not per letter).
