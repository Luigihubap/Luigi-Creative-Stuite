# Acrylic Blend Brush — implementation handoff

## Source
Built from `LAS2-canvas-texture-fixed.zip`.

## Changes made
- Updated the Luigi Art Studio Tools panel's existing Mixer tool shortcut to display as **Acrylic** with an explanatory tooltip.
- Kept the underlying `Tool::MixerBrush` selection and `paint.mixerBrush` command unchanged. This reuses the existing live mixer pipeline, which samples canvas colour, carries a paint reservoir, mixes picked-up pigment, and commits through the existing document edit/history path.
- No changes were made to Canvas Properties / Canvas Texture, Impasto Mix, Smudge, layer handling, or Undo/Redo code.

## Important limitations
This is a conservative first integration, not the complete requested feature:
- The Artistic paint-and-blend behaviour is provided by the existing Mixer Brush engine; it has not been extended with a dedicated Acrylic Blend settings model in this patch.
- Automatic Acrylic Painting (image analysis and automatic painterly stroke generation) is **not implemented**.
- The new tool is currently an Acrylic-labelled entry point to the existing Mixer Brush, not a separate engine or a fully independent tool identity.

## Verification
- Source-level inspection confirmed the existing Mixer Brush command and settings pipeline are present.
- Rust/Cargo compilation and automated tests were not run because `rustc` and `cargo` are unavailable in the editing environment.
- This ZIP is an uncompiled development handoff. Build and test it before treating the change as complete.
