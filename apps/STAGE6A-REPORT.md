# Motion Stage 6A: 3D text foundation

NOT COMPILED, NOT RUN, NOT TESTED. The sandbox this was written in has no Rust toolchain (no `cargo`, no `rustc`) and no network,
as for Stages 5A to 5D. The code was written by reading the Stage 5D code and re-read afterwards, with a bracket-balance check. The
one piece of logic that is not trivial, the triangulation (outlines with holes into triangles), was ported line by line to Python and
checked there (square, square with a hole, island inside a hole, L shape, a "B"-like shape, ring, 20 random concave polygons: areas
exact). That checks the algorithm, not the Rust. Build on GitHub (`cargo test -p labsgraphics-ui-egui`, plus clippy and rustfmt if CI
runs them) and send back any compile error or failing test.

## Changed files (Motion only)
- crates/ui-egui/src/scene3d.rs            (Primitive::Text, TextProps/TextAlign, Object3d.text, Change::Text, Action::EditText, set_text,
                                            persistence checks, mesh_of, seamless drawing of triangulated meshes, 7 new tests)
- crates/ui-egui/src/scene3d/text3d.rs     (NEW: text layout, glyph outlines to triangles, mesh cache, 9 tests)
- crates/ui-egui/src/panels/motion_3d.rs   (the existing "3D Text & Mesh Properties" panel now edits 3D text; font list; Import Font)
- STAGE6A-REPORT.md

Not touched: Graphics, Luigi Art, the panel registry and layout, the text crate, materials/textures code, lights, cameras, the
Move/Rotate/Scale tools. No second engine, no new dependency: it is the same painter-based viewport; fonts come from the existing
shared text engine (`labsgraphics_text::shared`, the one the Type tool uses).

## What is implemented (by reading; none of it has run)
1. A real 3D text object: `Primitive::Text`. Add Object lists "Text" (the menu walks `Primitive::ALL`). The mesh is cut from the
   font's actual glyph outlines (curves flattened, outer contours and holes joined and ear-clipped), flat on the XY plane, facing +Z,
   visible from both sides, centred on the object's origin.
2. Create and edit content: the 3D Text & Mesh Properties panel has a multi-line text box (newlines make lines; up to 200 characters
   and 12 lines). Edits are live.
3. Font selection: a searchable list of the text engine's families (bundled, installed, and any imported), "Default" for the default
   family, and an "Import Font..." button (TTF, OTF, TTC, OTC) that registers the file in the shared engine, so it also shows in the
   Type tool's font list for the session.
4. Alignment (Left, Center, Right, applied between lines of a multi-line text) and size (the em height in scene units, 0.05 to 10).
5. The Scene Hierarchy lists it like any object (name, show/hide, select, rename, delete, duplicate-free as before).
6. Select (click on a letter, or in the Hierarchy), Move, Rotate and Scale with the existing gizmos and the numeric fields: nothing
   in them was changed, the text is an `Object3d` with the same transform. The selection outline follows the letters' edges.
7. Existing materials apply to text (the Hierarchy material list, the Materials panel's assign buttons). Colour, metallic, roughness,
   opacity and image textures go through the existing shading; lights, shadows (ground and object) and reflections treat the text's
   triangles as any mesh. Image textures map flat across the text (one repeat per two units).
8. Persistence: `Object3d.text` is saved with the scene in the existing `ui.ron` memory (serde default, SAVE_VERSION unchanged, so
   Stage 5D scenes load). On load a text object without settings gets the defaults, other shapes drop any, the size is held in range,
   a size that is not a number refuses the scene as a bad transform does.
9. Undo and Redo: a text change is a step (`Change::Text`); typing or a size drag joins into one step until something else is done.
   Deleting the object removes its steps.

## Tests written (not run)
scene3d.rs: adding text; set_text with typing joined into one undo step; refusals (NaN, non-text object, missing id) and limits
(size range, 200 characters, control characters); move/rotate/scale/material on text; save and load round trip; a scene with no text
settings loads, and a damaged size refuses it; text draws faces, drawn seamlessly with only letter edges outlined; delete removes steps.
text3d.rs: square, clockwise square, hole, island in a hole, L shape, curve flattening, a real mesh for "Hi" (flat, centred,
double sided, has boundary edges), right alignment moves a short line, size scales the text. The existing tests were left as they
were (one struct literal gained `text: None`).

## Fix pass on the "Incomplete or limited" list (also NOT compiled, NOT run)
Same situation as above: no Rust toolchain here, so none of this has been compiled, run, clippy-ed or rustfmt-ed. Build on GitHub and send back errors.

Fixed (by reading):
- Alignment and styling: added Justify (every line but the last is laid out again by the text engine's own justification, stretched to
  the widest line; a line with no space, or one that would wrap, stays left aligned). Added Line height (0.5 to 3 em), Letter spacing
  (tracking, -200 to 1000 in 1/1000 em) and whole-text Bold and Italic. All are in TextProps with serde defaults, so old scenes load.
- Imported fonts: the font file is now kept with the saved scene (separate persisted entry, base64), up to 8 fonts, 8 MB each, 24 MB in
  total. On load they go into the text engine as soon as it is ready. Fonts over the limits still work for the session and the panel says
  they will not be saved.
- Font list: the panel now shows a spinner and asks for a redraw every 250 ms until the installed-font scan finishes, so the list and
  any text waiting on the font fill in by themselves.
- Picking: each line of text has an invisible pick box (line bounds plus 0.1 em), so a click in the hole of an O or between letters selects it.
- Overlapping outlines: contours are now solid or hole by winding direction (the non-zero rule) instead of nesting parity, so overlapping
  parts of one glyph are each filled and leave no gap.
- Size cap: raised to 60,000 triangles, and a text that would pass it is first cut again with fewer segments per curve (6, 4, 3, 2) before
  any glyph is left out.

Still limited:
- Per-character bold and italic work through tags in the text: <b>..</b> and <i>..</i> (may span lines). Other per-character styles
  (font, size, colour, spacing) are not done; those apply to the whole text.
- Draw order: the viewport is painter-sorted with no depth buffer; adding one is a renderer change outside this stage. A text crossing
  another object can still sort wrongly.
- Bold and Italic need a face of that weight or style in the font; none is synthesised.
- Right-to-left and complex scripts depend on what the text engine's layout gives; not checked.
- No extrusion, no bevel (Stage 6B).
- clippy and rustfmt not run.

Files changed in this pass: crates/ui-egui/src/scene3d.rs, crates/ui-egui/src/scene3d/text3d.rs, crates/ui-egui/src/panels/motion_3d.rs, this report.

## Original notes (Stage 6A, before the fix pass; superseded where the list above says so)
### Incomplete or limited (original)
- Not compiled or run. Expect to fix small compile errors on the first build; none is known.
- No extrusion, no bevel (as asked): the text is flat.
- Alignment is Left, Center, Right only; no justify. No per-character styles, spacing, line-height or kerning controls (the font's
  own shaping and kerning are used). Right-to-left and complex scripts depend on what the text engine's layout gives; not checked.
- Fonts: the list needs the installed-font scan to be finished (until then the default font is used and the panel says so). An
  imported font lives in the text engine for the session; it is NOT stored inside the saved scene, so a scene that uses an imported
  font on another machine or a later session falls back to the default font until the font is imported again (the font name is saved).
- Picking: a click selects only where a letter's triangles are (not in the holes of an O, not between letters).
- Overlapping contours inside one glyph (some variable or composite fonts) are filled by the even-odd rule, which can leave a hole
  where two overlapping parts meet. Self-crossing outlines fall back to a cut that always ends but may mis-fill.
- Large text is bounded: 40,000 triangles; glyphs past that are left out. Built meshes are cached (24), but each edit of the text
  rebuilds the whole text.
- Faces of a text are painter-sorted like all other geometry: no depth buffer, so a text crossing another object can sort wrongly.
- Clippy/rustfmt were not run; some long lines follow the file's existing style.
