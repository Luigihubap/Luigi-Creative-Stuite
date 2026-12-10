# Motion Stage 5B: 3D lighting system

NOT COMPILED, NOT RUN, NOT TESTED. The sandbox this was written in has no Rust toolchain (no `cargo`, no `rustc`) and no
network. The change was written by reading the Stage 5A code and read through afterwards, with a crude bracket-balance check
and a hand check of the expected numbers in the new tests. Build on GitHub (`cargo test -p labsgraphics-ui-egui`, plus clippy and
rustfmt if CI runs them) and send any compile error or failing test back.

## Changed files (Motion only)
- crates/ui-egui/src/scene3d.rs          (lights: model, add/select/rename/edit/delete, lighting maths, viewport markers and picking, persistence, 13 unit tests)
- crates/ui-egui/src/panels/motion_3d.rs (Lights section in Hierarchy & Scene; a one-line pointer in Environment & Lighting)
- STAGE5B-REPORT.md

Not touched: Graphics, Luigi Art, panel layout/registry, materials/textures code, Stage 5A environment code (only read by the new
lighting: Brightness still multiplies the final face colours), the Move/Rotate/Scale tools. No new rendering engine: the lights
are worked out inside the existing painter-based viewport (`faces_with` became a thin wrapper over a new `faces_lit`).

## What is implemented (by reading; none of it has run)
1. Three real light kinds: Point (position, shines everywhere, fades to nothing at its Range), Directional (a sun: direction only,
   same everywhere), Spot (position + direction + cone, with a soft edge, fading to nothing at its Range).
2. Add (+ Point / + Directional / + Spot in Hierarchy & Scene), select (click its row or its marker in the viewport), rename,
   turn on/off, delete. Names are kept unique ("Point Light 2"); ids are never reused; up to 64 lights.
3. Colour picker and Intensity (0 to 10; 1 = the default sun's strength) per light.
4. Spot angle (1 to 170 degrees, full cone) and Range (0.1 to 1000 units, Point and Spot only); Position (Point/Spot) and Direction
   (rotation from straight down, Directional/Spot) as typed values.
5. Hierarchy: a Lights section under the objects, one row per light with an on/off box, its name and kind. Selecting a light lets
   go of the selected object and the other way round.
6. Object illumination: each face is lit by every light that is on and reaches it (ambient floor 0.30 as before + diffuse + the
   existing highlight, each in the light's colour). A coloured light tints; a light out of range leaves the ambient floor.
   Live: any change moves the scene revision and the viewport redraws.
   Rule: a scene with NO lights is lit by the default sun exactly as before; once it has any light, only its lights light it
   (so turning every light off gives ambient-only, dark faces; deleting them all brings the default sun back).
7. Viewport markers: a dot in the light's colour; a Directional light also shows rays and an arrow along its direction; a Spot
   light shows its cone. The selected light is outlined in the accent colour. Off lights show no marker.
8. Persistence: lights, the selected light and the id counter are saved with the scene (same `ui.ron` mechanism, serde defaults,
   SAVE_VERSION unchanged); a Stage 5A scene opens with no lights. On load a light with a bad number or a repeated id is left out
   and the others are kept; values are held in range.

## Tests written (not run)
Add/select/names/limit/id reuse; object-light selection exclusivity; rename/switch/edit/clamp/refuse/delete; the direction maths;
directional, colour, intensity, off-light, point fall-off and range, spot cone and angle (numbers worked out by hand); no lights =
drawn as before and a light changes the faces; markers painted and picked; saved round trip and an older file; damaged list; context
persistence into a new session and the Actions.

## What remains incomplete or limited
- Light edits are not steps of Edit > Undo/Redo (nor are Stage 5A environment edits). Delete light cannot be undone.
- No shadows, no ambient colour/strength control, no light-linking, no IES/area lights. Each face is lit flat at its centre (no
  per-pixel or per-vertex lighting), so large faces under a nearby point or spot light show one tone.
- Lights have no gizmo: they are moved and turned by typed values only (the Move/Rotate tools act on objects).
- The Materials preview sphere keeps its own fixed light; it does not follow the scene's lights.
- The default sun is not a light you can edit; it only exists while the scene has no lights.
- Drawing is still painter's order with no depth buffer; markers are drawn over the objects.
- Things most likely to need a fix at build time: `Painter::circle`, the let-chains in `draw_lights`, `usize::div_ceil`,
  `Context::run_ui` in the marker test. Rustfmt (width 160) and clippy were not run; clippy may flag `lights_section` or
  `draw_lights` for length/complexity.
