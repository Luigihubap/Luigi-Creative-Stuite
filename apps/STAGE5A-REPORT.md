# Motion Stage 5A: environment and background

NOT COMPILED, NOT RUN, NOT TESTED. The sandbox this was written in has no Rust toolchain (no `cargo`, no `rustc`) and no
network. The change was written by reading the Stage 4D code and read through afterwards, with a crude bracket-balance check.
Build on GitHub (`cargo test -p labsgraphics-ui-egui`, plus clippy and rustfmt if CI runs them) and send any compile error or
failing test back.

## Changed files (Motion only)
- crates/ui-egui/src/scene3d.rs          (Environment settings, drawing of background/ground/grid, brightness, persistence, 8 unit tests)
- crates/ui-egui/src/panels/motion_3d.rs (the Environment & Lighting panel, which was a placeholder)
- STAGE5A-REPORT.md

Not touched: Graphics, Luigi Art, the panel layout/registry, the materials/textures code, the Move/Rotate/Scale tools. No new
rendering engine and no new dependency: it is the same painter-based viewport (`scene3d::show`).

## What is implemented (by reading; none of it has run)
1. Environment & Lighting panel: Background (Solid / Gradient), colour pickers, Brightness slider, Ground plane toggle with a
   colour, Grid toggle, Size and Line spacing sliders, Reset environment.
2. Background colour picker: one colour for Solid; a Top and a Bottom colour for Gradient (vertical, top to bottom).
3. Brightness (0 to 2, 1 = as before): multiplies the colour of every object face and of the ground. It does not change the
   background colour or the Materials preview sphere.
4. Ground plane: a flat square at height 0 as far out as the grid size, in its own colour (default off). Drawn under the grid and
   the objects. If a corner is behind the camera it is drawn in tiles so the part in front still shows.
5. Grid: show/hide, Size (1 to 50 units each way) and Line spacing (0.1 to 10), cut to 100 lines each way. The X/Z axis lines stay
   coloured. Over a light background the grid lines switch to a lighter grey so they still show.
6. Live: every change goes through the existing scene (`Action::EditEnvironment` -> `Scene::set_environment`), moves the scene
   revision, and the viewport redraws at once.
7. Persistence: the environment is part of the saved scene (same `ui.ron` mechanism as objects and materials), with serde
   defaults, so a Stage 4D saved scene opens with the default environment. Out-of-range numbers are held in range on load.
   SAVE_VERSION is unchanged.
8. Defaults reproduce the old viewport exactly (dark solid background, grid 10 units, spacing 1, no ground, brightness 1).

## Tests written (not run)
Defaults equal the old look; set/clamp/refuse/no-op; grid line count and cut to 100; brightness maths keeps opacity; grid colour
over a light background; viewport painting (background/ground/grid shape counts through `Context::run_ui`, as the Stage 4C test does);
saved round trip, older file without environment, out-of-range values held; context persistence into a new session.

## What remains incomplete or limited
- Environment changes are not steps of Edit > Undo/Redo (materials and transforms still are).
- No sun, ambient light, shadows, fog, sky image or HDR; Brightness is a plain multiplier on face colours. The ground is a flat
  colour (no lighting, reflection or shadow) and the grid is drawn over it without depth testing.
- Gradient is vertical only (no angle, no radial). Brightness does not touch the background or the Materials preview.
- Still painter's-order drawing, no depth buffer (as in earlier stages).
- One environment per installation, saved with the one scene (not a project file).
- Things most likely to need a fix at build time: `egui::Mesh::colored_vertex`/`add_triangle`, `Shape::mesh`, `ui.add_enabled_ui`,
  `Slider::logarithmic`, `Context::run_ui` in the new paint test. Rustfmt (width 160) and clippy were not run.
