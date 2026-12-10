# labsgraphics-motion2d (Luigi 2D Motion Engine, Stages 1A and 1B)

Isolated crate (`luigi_motion2d`) with eight modules derived from EffectCraft (MIT OR Apache-2.0, see `NOTICE`):

| Module | Origin | Holds |
|---|---|---|
| `time` | effectcraft-time | `Tick` (254 016 000 000/s), `FrameRate`, timecode parse/format |
| `geom` | effectcraft-geom | `Vec2/3/4`, `Mat3/Mat4`, rectangles, layer-transform composition |
| `color` | effectcraft-color | `Rgba`, transfer curves, colour spaces, ICC profiles, blend modes |
| `keyframe` | effectcraft-keyframe | `Keyframe`, `Value`, `ShapePath`, `TextDoc`, temporal ease, motion paths, `evaluate` |
| `raster` | effectcraft-raster | float `Image`/`Mask`, blur, warp, flow, inpaint, scopes, OpenEXR channel helpers |
| `path` | effectcraft-path | `ShapePath` <-> kurbo, shape builders, booleans, offset, trim, fit, variable stroke, coverage |
| `text` | effectcraft-text | font database, shaping, bidi, line breaking, `layout_doc`, glyph outlines |
| `project` | effectcraft-project | `Project`, items, compositions, layers, property tree, render queue, `.ecproj` save/load |

Dependency order inside the crate: `time`, `geom`, `color` -> `keyframe` -> `raster` -> `path`; `text` and `project` build on `keyframe`.
No UI, no workspace dependencies (registered `Standalone` in `xtask/src/layers.rs`). Nothing else in the workspace depends on it yet.

```sh
cargo test -p labsgraphics-motion2d
cargo clippy -p labsgraphics-motion2d --all-targets -- -D warnings
```
