# Motion Stage 5D: shadows and reflections

NOT COMPILED, NOT RUN, NOT TESTED. The sandbox this was written in has no Rust toolchain (no `cargo`, no `rustc`) and no
network, as for Stages 5A to 5C. The change was written by reading the Stage 5C code, read through afterwards, with a crude
bracket-balance check and a hand check of the numbers in the new tests. Build on GitHub (`cargo test -p labsgraphics-ui-egui`,
plus clippy and rustfmt if CI runs them) and send any compile error or failing test back.

## Changed files (Motion only)
- crates/ui-egui/src/scene3d.rs          (Environment settings, shadow world and ground shadows, reflections, drawing hooks, 12 new tests, 1 test updated)
- crates/ui-egui/src/panels/motion_3d.rs (Shadows and Reflections controls in Environment & Lighting)
- STAGE5D-REPORT.md

Not touched: Graphics, Luigi Art, panel layout/registry, materials/textures, lights and cameras (only read), the Move/Rotate/Scale
tools, the Materials preview sphere. No second engine and no new dependency: it is the same painter-based viewport. `faces_lit`
became a thin wrapper over a new `faces_shaded`; `shade_lit` became a thin wrapper over `shade_lit_seen`; the settings live in
the existing `Environment`, so they travel through the existing `Action::EditEnvironment`, scene revision and `ui.ron` persistence.

## What the renderer can and cannot support (read first)
The viewport is egui's painter: flat polygons, painter's-order sort, no depth buffer, no GPU shader, one lit colour per face
(computed at the face centre). So real shadow maps, per-pixel shadows, screen-space or ray-traced reflections and HDRI image
lighting are NOT possible without a new renderer, and none of them is faked here. What is implemented is the honest version
of each that fits this renderer, described below.

## What is implemented (by reading; none of it has run)
1. Shadows from scene lights (Environment & Lighting > Shadows > Cast shadows; off by default, so old scenes look as before).
   - Shadows on the ground plane: each face of each shown object that looks at a light is carried along that light's rays to the
     ground (parallel rays for Directional, rays from the position for Point and Spot), cut to the part above the ground and below
     the light and to the ground square, and drawn as a darker copy of the ground colour, under the grid and the objects. A
     Spot or Point light that does not reach an object (range, cone) throws no shadow of it. This is a true projection, so
     the shadow shape is right for any light direction and object.
   - Shadows on the objects: for each face a ray goes from a point just above it towards each light and is tested against the
     triangles of every shown object; a blocked ray removes that light's diffuse light and highlight from the face (the ambient
     floor stays). A face bigger than 0.25 square units is tested at its centre and four more points, so a shadow edge across it
     darkens it by the share it covers. A convex solid never shadows its own lit faces; a torus can.
   - Translucent objects throw a lighter shadow (by their opacity); hidden objects and lights that are off throw none.
2. Shadow intensity (0 to 1) and Shadow softness (0 to 1) sliders.
   Softness treats the light as having a size (a ball of up to 1 unit for Point and Spot, a disc of up to 0.12 rad for Directional).
   On objects it takes 5 or 7 light samples; on the ground the edge is drawn in 5 passes that fade out, wider the higher the
   casting face is above the ground (contact edges stay sharper), widened by the light size.
3. Ground-plane shadows: the "Ground shadows" box. They need the Ground plane to be shown (the panel says so otherwise).
   With several lights each takes its share of the intensity by its strength.
4. Environment reflections (Reflections > Environment reflections; off by default). A metallic or smooth surface reflects the
   background: a Solid background is one colour all round, a Gradient runs from its bottom colour straight down to its top colour
   straight up, and with the Ground plane shown what is below the horizon is the ground colour. The amount is the intensity times a
   Fresnel term times how metallic or smooth the surface is; roughness blurs the reflection towards the environment's average;
   a metal tints it with its colour. A rough, non-metallic surface (and a plain object with no material) reflects nothing.
5. Reflection intensity (0 to 1) slider.
6. Live: every control goes through `Action::EditEnvironment`, which moves the scene revision, so the viewport, a camera view
   and the camera preview redraw at once. Changing a light or an object moves the shadows at once too, because they are worked
   out in each drawing.
7. Persistence: the six new settings are fields of `Environment` (serde defaults, SAVE_VERSION unchanged). A Stage 5C scene opens
   with shadows and reflections off; out-of-range numbers are held in range on load.

## Tests written (not run)
Defaults off and numbers held/refused; ground-shadow footprints worked out by hand (sun straight down: the cube's top lands
as is; a point light 4 units up magnifies it 4/3; a 45 degree sun shifts it half a unit); shadows need the setting, the ground,
a light that is on, and a non-zero intensity; intensity and softness numbers, translucent caster, two lights sharing; an object
in the way shadows a face and one off to the side does not; a shadow edge across a face darkens it by the share covered (0.6 reach,
0.76 left); a translucent caster gives 0.7; a drawn face gets darker; a torus can shadow itself; painted shapes (hard vs soft);
environment colour in every direction; a mirror metal, a rough surface, intensity 0, tint, blur, alpha; faces of a metal change
with reflections on and plain/textured faces do not; context persistence into a new session; the saved round trip (the Stage 5C
test was updated for the new fields, and now also checks an older file gets the defaults); a camera view smoke test.

## What remains incomplete or limited
- No shadow maps and no per-pixel shadows: shadows on OBJECT faces are per face (a face is darkened by the share of its few test
  points that are in shadow), so a shadow does not show a crisp shape across a big face, and a big plane object shows an average
  tone. The crisp shadow shape is on the ground plane.
- Soft ground-shadow edges are a stack of bands that all grow outward from the hard shadow (the shadow looks slightly bigger when
  soft), not a true penumbra. Where shadows of different lights overlap, the darker one wins; they do not add up.
- Ground shadows are on the flat ground at height 0 only; objects do not receive ground-style shadows from each other on arbitrary
  surfaces beyond the per-face test, and a shadow is not cast on an object standing partly under the ground.
- The default sun (the light a scene has while it has no lights) throws no shadow; add a light.
- No per-light "casts shadows" switch and no per-object cast/receive switch; the setting is scene-wide.
- Reflections: only the background and ground colours, as a single colour per face. No HDRI/image environment, no reflections of
  other objects, no mirror floor, no blurred or sharp image of the sky. Textured surfaces and the Materials preview sphere do not
  reflect. A Solid background reflects as one flat colour, so use a Gradient background and the Ground plane to see variation.
- The ground plane itself is a flat colour: it is not lit by the lights, so only shadows (not light pools) show on it.
- Undo/Redo does not cover these settings (as for Stage 5A to 5C environment edits). Export does not render shadows/reflections
  any differently from the viewport: it is unchanged.
- Cost: shadow rays are tested per face per light against every shown object (a bounding ball rejects most), recomputed in each
  drawing. Many lights (the limit is 64) and many objects with shadows on will slow the viewport; this has not been measured.
- Things most likely to need a fix at build time: the `&dyn Fn(V3) -> f32` closures in `ground_shadow_of`, closure inference in
  `clip_polygon(.., &|point| ..)` calls, `std::array::from_fn` return-type inference in `environment_color`/`reflected`, and
  `Context::run_ui` in the new paint tests. Rustfmt (width 160) and clippy were not run; clippy may flag `faces_shaded` (seven
  arguments), `ground_shadow_of`, or the `|light| power(light)` closure. A visual check is also needed for the soft-edge bands:
  egui's thick stroke on sharp polygon corners could show small spikes.
