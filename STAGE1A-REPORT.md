# Luigi 2D Motion Engine, Stage 1A: foundation

STATUS: crate compiled and tested in a scratch workspace (see "Not run"). Full LAS2 workspace not built here.

## Added
- `crates/motion2d` (package `labsgraphics-motion2d`, lib `luigi_motion2d`): modules `time`, `geom`, `color`, `keyframe`.
- Licences/attribution: `crates/motion2d/{NOTICE,LICENSE-MIT-EFFECTCRAFT,LICENSE-APACHE-EFFECTCRAFT}`, provenance header in every copied file, section appended to root `NOTICE`.
- `xtask/src/layers.rs`: one registration line (`motion2d`, Standalone). `Cargo.lock`: one package entry (existing serde, serde_json, proptest only).

## Dependencies
serde, serde_json (runtime), proptest (dev), all already in the workspace at the same versions. No new external crate. `serde_json` is used without EffectCraft's `float_roundtrip` feature, so existing crates' parsing is unchanged.

## Not imported
EffectCraft UI, engine, project, render, text, effects and all other crates; `ae_ease_samples` example (After Effects oracle tooling).

## Untouched
Graphics, Luigi Art, 3D Motion, Stage 9A/9B files, `.lmotion`, all UI.

## Results
- `cargo test -p labsgraphics-motion2d`: 121 unit + 11 integration passed, 0 failed.
- `cargo clippy -p labsgraphics-motion2d --all-targets -- -D warnings` with LAS2's workspace lints: clean (one test-helper type alias added to satisfy `type_complexity`).
- `cargo fmt --check`: clean.
- xtask layer-rule tests (layers.rs alone): 18 passed.

## Not run
Full workspace build/test (git dependencies unreachable here), `cargo xtask layers` against real metadata, wasm32 build, Stage 9A/9B tests (still uncompiled, as their report says).
