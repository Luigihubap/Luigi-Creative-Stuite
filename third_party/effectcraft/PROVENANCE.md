# Vendored EffectCraft engine

The crates under `crates/` are the original EffectCraft engine (v0.26.0, MIT OR Apache-2.0; see `LICENSE-MIT`,
`LICENSE-APACHE`, `NOTICE`, `ATTRIBUTION.md`), copied unchanged, 3D code included.

Included: the engine stack that `effectcraft-host` needs (time, geom, color, raster, keyframe, path, project, text,
effects, segment, track, svg, pdf, psd, render, model, media, export, expr, lottie, aep, interchange, sam2, engine,
script, plugin, helper-host, host), plus `assets/fonts` and `extensions/scriptui-panels`, which `text` and `engine`
embed with `include_bytes!`/`include_str!` through relative paths.

Not included: the UI (`ui-egui`), the apps, the MCP server (`automation`), `gpu`, EffectCraft's `xtask`, docs and tests
outside the crates.

Only change to a file: the root `Cargo.toml`'s `members`/`default-members` are `crates/*` (the original also listed
`apps/*` and `xtask`). It is its own cargo workspace, excluded from the Luigi workspace; `crates/motion-engine`
reaches it by path.
