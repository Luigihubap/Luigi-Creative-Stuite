# Motion Stage 4C: image textures and UV mapping

NOT COMPILED, NOT RUN, NOT TESTED. The sandbox this was written in has no Rust toolchain (no `cargo`, no `rustc`), and
no network. The change was written by reading the Stage 4B code and read through afterwards, with a crude bracket-balance
check. Build on GitHub (`cargo test -p labsgraphics-ui-egui`, plus clippy and rustfmt if CI runs them) and send any
compile error or failing test back. Expect some: the code uses several library calls that were copied from how this repo
already uses them, but could not be checked against the libraries (see "Things most likely to need a fix").

## Changed files (Motion only)
- crates/ui-egui/src/scene3d.rs          (texture library, UV mapping, textured drawing, history, persistence, 17 new unit tests)
- crates/ui-egui/src/panels/motion_3d.rs (3D Materials & Textures panel: Import Texture, library list, assign, UV controls)
- STAGE4C-REPORT.md

Not touched: Graphics, Luigi Art, the panel layout/registry, the Move/Rotate/Scale tools, the Hierarchy & Scene panel.
No new rendering engine and no new dependency: it is the same painter-based viewport (`scene3d::show`).

## What is implemented (by reading; none of it has run)
1. Import PNG, JPG and JPEG: "Import Texture…" in 3D Materials & Textures opens the application's existing file picker
   (png/jpg/jpeg). The type is decided by the file's first bytes, not its name; the decoder is size-bounded; the image
   becomes 8-bit RGBA, shrunk to at most 1024 px on its longer side. Anything else is refused with a sentence
   (returned to the host as the callback error; I did not check where the host shows it).
2. The panel lists the texture library with a thumbnail, name and size (hover); a click selects; Delete removes it.
3. "Use selected texture" gives the selected material the selected texture; "Remove" takes it off.
4. UV controls for the selected material (shown when it has a texture): Scale X/Y (repeats, 0.01 to 100), Position X/Y
   (positive moves the image right/up), Rotation (degrees, counter-clockwise), Reset coordinates.
5. The viewport draws every object whose material has a texture with the image on its faces, and the material preview
   sphere shows it too. Coordinates come from the shape: cube faces and the plane and the flat ends of cylinder/cone show
   the whole image upright; sphere, cylinder and cone sides and the torus wrap it round (middle of the image faces +Z),
   with the wrap seam handled. Large faces are cut into smaller triangles before projection so the image keeps its
   perspective instead of bending along a diagonal. The image repeats at the edges when Scale is above 1.
6. Material colour, metallic, roughness and opacity are kept: editing them leaves the texture and UV values alone, and
   assigning a texture leaves them alone. The colour tints the image (white shows it unchanged); the face lighting and the
   opacity apply on top. Undo/Redo: importing, deleting, assigning/removing a texture are steps of the existing history,
   and a drag of any UV value is one step (the same run mechanism as the colour sliders).
7. Persistence: the library is kept with the existing scene persistence (egui memory written to ui.ron), in a second key
   that is rewritten only when the library changes, not on every camera move. Texture id, scale, offset, rotation and the
   selected texture are saved with the scene. A Stage 4B saved scene still opens (new fields have defaults). A damaged
   texture is dropped and the materials that used it fall back to a plain colour; the scene still opens.

## What remains incomplete or limited
- Not a project file: still one scene per installation (ui.ron). The Undo history is not saved.
- Saved images are re-encoded as PNG: at most 16 textures and 12 MB of PNG in total (an import beyond that is refused
  with a message). A full library makes ui.ron large and every autosave of it slower. Undoing an import keeps the image
  in memory for Redo.
- Texture coordinates are automatic per shape; there is no UV editor, no per-face mapping, no unwrap. A non-uniform object
  scale stretches the image. Mapping is on the material only (no texture on an object without a material).
- Shading of textured faces is flat per face (as before). The highlight is added to the face colour that multiplies the
  image, so on a textured surface a glossy highlight is much weaker than on a plain colour. The default new material
  colour is light grey (200), so a texture on a new material looks about 20% dim until the colour is set to white.
- Still painter's-order drawing, no depth buffer: intersecting objects, or translucent textured objects, can blend in
  the wrong order. Image faces are drawn as meshes without an outline.
- Only the image's first frame/8-bit RGBA is used: 16-bit or CMYK sources are converted; no colour profile handling.
- The web build (wasm) was not considered beyond using the same file-picker helper.
- Environment & Lighting and 3D Text & Mesh Properties are still placeholders (not in scope).

## Things most likely to need a fix at build time
- `labsgraphics_codecs`: `Image::from_raw` takes `u32` width/height (assumed from the repo's tests), `DecodeOptions`/`Limits`
  field names as used in home_recent_ui.rs, and that the codec error type implements `Display`.
- egui: `TextureOptions::wrap_mode = TextureWrapMode::Repeat`, `Mesh::with_texture`, `epaint::Vertex { pos, uv, color }`,
  `Rect::from_points`; in the tests `Context::run_ui` (as frame_stages.rs uses it) and `FullOutput::shapes`.
- Line widths: the repo's rustfmt max_width is 160 and the new code was not run through rustfmt; clippy's
  cognitive_complexity (deny) was not run on the new functions.

## Tests written (not run)
In scene3d.rs: PNG/JPEG decode and refusal of other bytes; shrinking; UV transform; cube/round-shape UVs (no jump inside a
face); textured faces vs plain; the viewport paints a mesh with the texture; import/assign/UV values keep the material
values; limits; undo/redo (a UV drag is one step); delete texture; library size limits; saved scene round trip with
textures and with a damaged library; a Stage 4B-style saved scene; ui.ron-style persistence through the context; actions.
