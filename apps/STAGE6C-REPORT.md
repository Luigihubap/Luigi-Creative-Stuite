# Motion Stage 6C: bevel and text finishing

NOT COMPILED, NOT RUN, NOT TESTED, not clippy-ed, not rustfmt-ed. The sandbox has no Rust toolchain (as for 6A and 6B). The edits were
made by reading the 6B code and checked by a bracket-balance scan. The winding, face count and volume of the bevel geometry were checked
only with a throwaway Python port of the same algorithm on a square prism (volume matched the hand calculation); the Rust code itself has
never run. Build on GitHub (`cargo test -p labsgraphics-ui-egui`, then clippy) and send back any error.

## Changed files (Motion only; Graphics, Luigi Art and the Motion interface layout untouched; no new engine or dependency)
- crates/ui-egui/src/scene3d.rs: `TextProps.bevel_depth / bevel_width / bevel_segments`, `TEXT_BEVEL_*` constants, limits in `checked()`, 2 new tests.
- crates/ui-egui/src/scene3d/text3d.rs: `bevel_of`, `orient`, `miters`, `inset_holds`, `solid_glyph`; `assemble` uses them when a bevel is set; cache key includes the bevel; 6 new tests.
- crates/ui-egui/src/panels/motion_3d.rs: Bevel depth, Bevel width and Bevel segments sliders in the existing 3D Text & Mesh Properties panel.
- STAGE6C-REPORT.md

## What is implemented (by reading; none of it has run)
1. Bevel depth (along Z, 0 to 1 unit, 0 = no bevel) and width (across the face, 0 to 1 unit). Both must be above 0.002 and the text must be extruded.
2. Bevel segments 1 to 8: 1 is a straight chamfer; more cut the profile along a quarter ellipse that leaves the side wall and meets the face smoothly.
3. Real geometry: every outline (letters and holes) is moved inwards by the width with mitred corners; the front and back faces are cut from those
   smaller outlines (same ear clipping and hole handling as before), and strips of faces join them to a straight side wall. Winding is set so every face points outwards.
4. Live: the mesh is rebuilt when a value changes (cache key includes the three settings).
5. Preserved: extrusion depth (z still runs +/- depth/2), glyph shapes and holes (outlines stay where they were at the wall), per-glyph triangulation, picking
   (front-plane pick box), selection outline and rim outlines. With bevel depth 0 the Stage 6B code path runs unchanged.
6. Materials, lighting, shadows, reflections, Hierarchy, Move/Rotate/Scale use the same Object3d and mesh type as before; none of that code was changed.
7. Undo/Redo: the settings are fields of `TextProps`, which the existing text history step already stores whole; a slider drag is one step as for depth.
8. Persistence: the three fields are saved with the scene. Scenes from 6A/6B have no such fields and load with no bevel (depth 0).

## Limits and known weaknesses
- Not compiled or run; no visual check. Expect to fix compile errors or clippy lints (for example `needless_range_loop`) on the first build.
- Bevel depth is held to 98% of half the extrusion depth when built (the stored value is kept, the panel says so).
- Where a stroke is too thin for the width (or a curve too tight), that glyph's width is halved up to 4 times, with its depth in proportion so the angle stays;
  if none works, that glyph gets sharp edges. So bevel size can differ between thin and thick letters.
- Corners sharper than about 140 degrees get a slightly narrower bevel (mitre limit 3).
- Shading is flat per face: a round bevel is faceted, smoother only as segments rise. No smooth normals. Side walls of curves are faceted as in 6B.
- Overlapping solid parts of one glyph (some composite glyphs) are each bevelled separately; bevel faces can then lie inside the other part and, with painter
  sorting and no depth buffer, may show wrongly in some views.
- Image textures still map flat in XY and streak along walls and bevels.
- Face limit: a bevelled text may have at most 60,000 faces; coarser curves are tried first, then glyphs are left out. High segment counts on long texts reach it sooner.
- Cost: each rebuild checks every glyph's inset for self-crossing (quadratic in the glyph's points), so dragging a bevel slider on a long text may feel slow.
- Bevel is on both the front and back edges together; no separate front or back settings, no profile choice other than segments.
