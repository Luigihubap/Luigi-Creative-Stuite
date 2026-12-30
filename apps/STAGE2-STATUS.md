> **Superseded.** This is the earlier partial-state note, kept unchanged below. See STAGE2-REPORT.md for the current, tested state.

# Stage 2 (paint thickness) - PARTIAL, UNVERIFIED
Nothing here was compiled or run (no Rust toolchain in the sandbox). No test result exists.
Done: mix_pigment dark-colour fix, height/lighting maths (paint/impasto.rs), Smudge height store,
Layer.paint_height + Document.paint_light, save/open optional fields, compositor relief lighting,
GPU->CPU fallback, damage.rs fields, engine stroke wiring (paintThickness param).
Not done: paint.setPaintLighting command, UI controls (thickness/light/relief), format-agreement test,
round-trip/undo/large-canvas tests, live relief preview. Build first and fix compile errors.
