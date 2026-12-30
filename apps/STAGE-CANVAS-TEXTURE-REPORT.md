# Luigi Art: Canvas Texture selection

NOT COMPILED, NOT RUN AS A WORKSPACE, NOT clippy-ed, NOT rustfmt-ed (the sandbox has no Rust 1.100 toolchain, as in earlier stages).
Done here: a bracket-balance scan of every changed file, and the new `CanvasSurface` model (`crates/doc/src/canvas_surface.rs`) was compiled
on its own with rustc 1.75 (serde/derive attributes stripped) and its 7 tests pass. Everything else needs `cargo test` on GitHub; send back any error.

## 1. Inspection (what exists, and how the feature fits)
| Area | What I found | Consequence |
|---|---|---|
| Canvas Properties (`ui-egui/panels/canvas_props.rs`) | Two sliders, Grain and Roughness, kept in `app.ui` and written into the active brush's `texture` (Canvas pattern). Nothing in the document. | Kept untouched; the new control sits under them. |
| Paper / background | `Document::with_background` makes an opaque white locked Background layer; the compositor starts from a transparent root buffer (`multichannel::backdrop_with`). No paper concept. | Paper is a new document field, drawn by the compositor. |
| Impasto / paint thickness | `Layer::paint_height` + `Document::paint_light`, lit by `compose::paint_relief` on the CPU. Saved through `format` (`DocM.paint_light`), set by command `paint.setPaintLighting`. | The canvas surface copies that exact route (doc field, command, manifest, damage check, CPU compositor) so nothing new in the pipeline. |
| Brush engine | `Texture { pattern, scale, depth, contrast }` on the brush already modulates strokes (all brushes incl. Impasto, Smudge, Soft, Dry use it). | Reused. No second painting engine. The chosen texture sets the brush grain pattern and scale. |
| GPU compositor | No kernel for paint thickness; falls back to CPU (`Unsupported`). | Same fallback for a textured/coloured canvas. |

## 2. What was added
1. **Model** `doc/canvas_surface.rs`: `CanvasTexture` (Watercolor, Rough Canvas, Cold Pressed, Hot Pressed, Handmade Paper, Washi, Smooth Paper, Plain White), `CanvasSurface { texture, color: Option<[u8;3]> (None = default white), scale 10..400 % }`, and a deterministic procedural paper height (`height`, `shade`, `paper_at`). The dialog thumbnails, the canvas and the tests all read the same function, so a thumbnail is what the canvas gets. `Document::canvas_surface` (default = Plain White, default colour, 100 %).
2. **Command** `paint.setCanvasSurface` (`texture`, `color` as `#rrggbb` or `"default"`, `scale`): omitted fields keep their value, bad values refused, scale clamped, its own undo step, journaled, scriptable.
3. **Compositor** `compose/paper.rs`: (a) the root backdrop is the opaque paper, so a document without an opaque Background shows and exports it; (b) the document's Background layer is multiplied by the paper (white Background shows the colour and tooth). Layers above composite over it normally, so translucent paint lets the tooth show through. No layer pixel is ever written; changing the surface changes only the view and the export. Hooks: `multichannel::backdrop_with`, `composite_pixel_layer`, `render_content`. GPU planner returns `Unsupported` only when the paper changes something (a bare scale change on Plain White stays on the GPU). `damage.rs` recomposites everything on a surface change.
4. **Save/restore** `format`: `DocM.canvas_surface` (optional, omitted when default, so old files and default documents are byte-identical; clamped on open).
5. **UI** `canvas_props.rs`: a "Canvas Texture" row under Grain/Roughness (small swatch of the current paper + button with its name) opens a dialog: eight texture thumbnails, Canvas Colour (a Default swatch, 17 paper colours, custom picker), Texture Scale slider, a live Preview (paper plus a sample translucent stroke), OK / Cancel. Nothing reaches the document until OK. Flat fills only, no gradients; own layout, not Rebelle's.
6. **Brush interaction** `apply()`: the texture picks the brush grain pattern (Watercolor and Smooth = noise, Rough Canvas = weave, the rest = paper fibre with different seeds) and the scale multiplies the brush texture scale. Because every brush reads `Texture`, Impasto, Smudge, Soft Brush and Dry Brush strokes show the same tooth. `follow_document` re-matches the brush when the document surface changes from anywhere (undo/redo, script, reopened project).
   **Plain White with the default colour keeps exactly the old Canvas grain**, so existing behaviour is unchanged unless the user picks a texture.

## 3. Tests written (not run except where noted)
- doc (`canvas_surface.rs`, **run standalone, 7 pass**): default changes nothing; every texture varies and stays in range; deterministic and distinct; scale stretches; colour tints; clamping; id round trip.
- compose (`paper.rs`): default render unchanged; Background shows colour + tooth; no-Background document shows opaque textured paper; blue 50 % paint stays over the paper and the tooth still shows through it; tiled render equals whole render; stored pixels never change.
- engine-paint (`retouch_cmds/tests.rs`): set / clamp / keep omitted fields / default colour / three-step undo; bad values refused and change nothing; layer pixels untouched; Impasto thickness, Smudge and Blur still work with a texture set.
- format (`canvas_surface_roundtrip.rs`): exact round trip; default adds nothing; damaged scale clamped on open.
- gpu (`plan/tests.rs`): textured or coloured canvas falls back to CPU, Plain White (and bare scale) stays on GPU.
- ui-egui (`canvas_props.rs`): each texture has its own grain, Plain White keeps the old one; eight textures, unique colours; hex colour sent.

## 4. Limits: what was fixed, what is left
Fixed in this update (still NOT compiled; send back any error):
- **Preview is live on the canvas.** While the dialog is open the choice is shown on the canvas like Apply Data Set's Preview: no history state, a clean document stays clean, every command and autosave first puts the real surface back (`canvas_props::end_preview/previewing`, hooked next to the Apply Data Set hooks). OK = one undo step; Cancel / Escape / close box restore.
- **Dialog uses the app's dialog stack** (`StackDialog` + `FormDialog`, registered in `dialogs.rs` TAKERS) instead of a plain `egui::Window`.
- **Paper tooth now drives Impasto relief** (`compose/paint_relief.rs`): where there is paint, the paper height lifts/sinks the thickness before lighting. Plain White changes nothing.
- **Background tint no longer tints paint**: the paper multiply applies to blank (white) Background pixels and fades out for painted ones (`compose/paper.rs`, new test).
- **Brush re-match runs every frame** from `app.rs` (`follow_document`), not only while Canvas Properties is visible.
- **Navigator / thumbnails**: reduced renders go through the normal compositor so they show the paper; the downsampled thumbnail proxy is now skipped for a textured canvas (`proxy_faithful`), so the tooth is not drawn at the wrong scale (new test).

Still open:
- **No separate wet-media (absorption / bleeding) simulation.** The engine has none to reuse and a second engine is a feature of its own; strokes follow the paper through the shared brush grain.
- Lab and CMYK documents: paper is applied only on the normal RGB backdrop path. Multichannel is untouched.
- Textures are procedural, not photographs of paper; no "Get more papers" import.

## 5. Changed files
NEW: `crates/doc/src/canvas_surface.rs`, `crates/compose/src/paper.rs`, `crates/format/tests/it/canvas_surface_roundtrip.rs`, this report.
EDITED: `compose/src/{paper,paint_relief,proxy}.rs`, `ui-egui/src/{app.rs,dialogs.rs,app/commands.rs,menus/invoke.rs,prefs/prefs_ui/save.rs}`, `doc/src/lib.rs`, `engine-core/src/damage.rs`, `format/src/{manifest,convert}.rs`, `format/tests/it/main.rs`, `compose/src/{lib,composite,content,multichannel}.rs`, `gpu/src/plan.rs`, `gpu/src/plan/tests.rs`, `engine-paint/src/cmd/retouch_cmds.rs`, `engine-paint/src/cmd/retouch_cmds/tests.rs`, `ui-egui/src/{state.rs, panels/canvas_props.rs, panels/region_versions.rs}`.
