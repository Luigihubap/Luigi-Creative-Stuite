# Motion Stage 6B: 3D text extrusion

NOT COMPILED, NOT RUN, NOT TESTED, not clippy-ed, not rustfmt-ed. The sandbox has no Rust toolchain (as for 6A). The edits were made by
reading the 6A code and re-read with a bracket-balance check only. Build on GitHub (`cargo test -p labsgraphics-ui-egui`) and send back
any error.

## Changed files (Motion only; Graphics and Luigi Art untouched, no new engine or dependency)
- crates/ui-egui/src/scene3d.rs (TextProps.depth, TEXT_DEPTH_MAX / TEXT_DEPTH_FLAT, range check on load, 1 new test)
- crates/ui-egui/src/scene3d/text3d.rs (extrude(), cache key includes depth, triangle limit for solids, 2 new tests)
- crates/ui-egui/src/panels/motion_3d.rs (Extrusion depth slider in the 3D Text & Mesh Properties panel)
- STAGE6B-REPORT.md

## What is implemented (by reading, none of it has run)
1. Extrusion depth on 3D text: `TextProps.depth`, 0 to 5 scene units, centred on the object's origin (saved with the scene, serde default 0,
   so Stage 6A scenes load unchanged and stay flat).
2. Real geometry above depth 0.005: front faces (+Z), a reversed copy as back faces (-Z), and a side quad for every outline edge
   (outer contours and holes), facing outwards. The mesh is a closed solid, single sided, so back faces are hidden as for the cube.
3. A slider in the panel (Extrusion depth, 0 = flat); a drag is one Undo step, like other text edits.
4. Live: the mesh is rebuilt when the value changes (the mesh cache key includes the depth).
5. Selection, Move, Rotate, Scale, materials, Hierarchy, shadows, reflections and persistence use the same Object3d as before; none of
   that code was changed. Only the mesh differs. Selection outline follows the solid's silhouette.
6. Clicking still picks the text (faces plus the per-line pick box on the front plane).

## Incomplete or limited
- Not compiled or run; no visual check of the result.
- No bevel (as asked): edges are sharp.
- Curved sides are faceted (one flat quad per curve segment), shaded flat, with no smoothing. Letter rims are outlined, side seams are not.
- Image textures map flat in XY, so they streak along the side walls.
- Draw order is still painter-sorted with no depth buffer; a solid text can sort wrongly against other objects, and concave letters can
  show a wall in front of a nearer wall in some views.
- An extruded text is limited to a third of the flat triangle limit (20,000 front triangles), with coarser curves tried first, then glyphs dropped.
- Overlapping glyph parts are each walled, so a wall can sit inside the solid (hidden by the surface, but costs triangles).
- Per-character styles are only bold/italic tags (Stage 6A fix pass); depth applies to the whole text.
