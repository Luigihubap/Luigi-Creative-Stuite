# Luigi 2D Motion Engine, Stage 1B: project, path, text, raster

## Added (all inside `crates/motion2d`, continuing Stage 1A)
- Modules `raster`, `path`, `text`, `project` from EffectCraft 0.26.0, wired into `lib.rs` next to `time`, `geom`, `color`, `keyframe`. Intra-crate paths rewired, provenance header in every copied file, behaviour unchanged.
- Tests: the upstream unit tests moved with the code, plus three upstream text integration tests and `tests/it/pipeline.rs` (7 tests: project + keyframes + save/load, hostile project text, shape path -> coverage mask, text layout -> outlines, raster blur, builder ids).
- Licences: `crates/motion2d/NOTICE` (Stage 1B section), root `NOTICE`, `ATTRIBUTION.md` (3 font rows).

## Dependencies
- Already in `Cargo.lock`, same versions: kurbo 0.13.1, tiny-skia 0.12.0, linesweeper (craft-libs, via the existing `[patch.crates-io]`), skrifa 0.44.0, harfrust 0.12.0, unicode-bidi, unicode-linebreak, tempfile, rayon, log, thiserror 2.
- New: `craft-ecproj-format` and `craft-exr` (craft-libs, at the SAME rev `af4e8181` as every other craft-libs dependency; both only need serde, serde_json, thiserror). Declared in root `[workspace.dependencies]`.
- `Cargo.lock`: only those two packages and the motion2d dependency list were added; no existing entry changed. `cargo metadata --locked` accepts it.

## Fonts
The text module embeds seven OFL fonts. Inter Regular/Medium/SemiBold and JetBrains Mono are byte-identical to files already in `assets/fonts/` and are reused. Inter Bold, Inter Italic and Noto Serif Regular were added to `crates/motion2d/assets/fonts/` with OFL texts and EffectCraft's `.attribution` records.

## Departures from the repo rules (please review)
- `crates/motion2d/Cargo.toml` repeats the workspace lint set plus EffectCraft's own two clippy allowances (`needless_range_loop`, `type_complexity`) instead of `[lints] workspace = true`. Without them clippy reported 19 errors in the imported loops and types. I preferred that to editing numeric code.
- `project::APP_VERSION` is now this workspace's version (0.23.1), not EffectCraft's.

## Results (real LAS2 workspace, `--locked`)
- `cargo test -p labsgraphics-motion2d`: 433 unit + 21 integration passed, 0 failed, 0 ignored.
- `cargo clippy -p labsgraphics-motion2d --all-targets -- -D warnings`: clean.
- `cargo fmt -p labsgraphics-motion2d -- --check`: clean (imported files were formatted with the repo's rustfmt.toml).
- `cargo check -p labsgraphics-motion2d --target wasm32-unknown-unknown`: passed.
- xtask layer-rule unit tests (layers.rs alone): 18 passed.
- Crates `ui-egui`, `geom`, `engine`, `paint` are byte-identical to the uploaded Stage 9B ZIP.

## Not run
Whole-workspace build/test, `cargo xtask layers` against real metadata, Windows build, Stage 9A/9B tests (still uncompiled as their report says). Tests that read system fonts depend on the fonts installed on the machine.
