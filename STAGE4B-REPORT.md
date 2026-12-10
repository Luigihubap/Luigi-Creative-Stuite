# Motion Stage 4B: material properties (with undo, saving and translucent far sides)

NOT COMPILED OR RUN. The sandbox this was written in has no Rust toolchain. The change was read through only.
Build on GitHub (`cargo test -p labsgraphics-ui-egui`, clippy) and send any compile error back.

Changed files
- crates/ui-egui/src/scene3d.rs          (opacity; material steps in the Undo/Redo history; saved copy of the scene; far side of translucent objects)
- crates/ui-egui/src/panels/motion_3d.rs (Opacity slider; closes a slider drag's Undo step when the pointer is up)

Functional (by reading and by the unit tests written for it, which have not run)
- Base colour, Metallic, Roughness and Opacity in 3D Materials & Textures; live preview on a chequered backdrop.
- Every edit changes the scene's material and the viewport redraws every object that has it.
- Material changes (new, rename, edit, delete, assign) are steps of Edit > Undo and Redo, in order with the move,
  rotate and scale steps. A slider drag or a colour pick is one step; typing a name is one step.
- The scene (objects, materials, assignments, selection, camera) is kept in egui memory that the application already
  writes to ui.ron between sessions (eframe persistence), and read back, with checks, the next time Motion is used.
- A translucent object shows its far side through the near side.

Not touched: Graphics, Luigi Art, panel layout/registry, the Move/Rotate/Scale tools.

Still incomplete
- Not a project file: the saved scene is one per installation (in ui.ron), not a file you can open, send or keep
  several of. The Undo history is not saved.
- Translucency is painter's-order: faces are sorted by their middle, so intersecting translucent objects, or very large
  faces, can blend in the wrong order. No real depth buffer.
- Undo keeps the whole list of materials in each step (cheap for a scene this size).
- Material changes made while the pointer is not used (arrow keys on a slider) join one step until something else is done.
