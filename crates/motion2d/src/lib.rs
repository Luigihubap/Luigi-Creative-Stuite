//! Luigi 2D Motion Engine (Stages 1A and 1B).
//!
//! A standalone crate (no workspace dependencies; used by the UI's 2D Motion screen since Stage 3A) holding the 2D motion engine's base layers, derived from EffectCraft
//! (MIT OR Apache-2.0; see `NOTICE`):
//!
//! * [`time`]: exact integer media time ([`time::Tick`], frame rates, timecode).
//! * [`geom`]: 2D/3D vectors, matrices, rectangles and layer-transform composition.
//! * [`color`]: RGBA, transfer curves, colour spaces, ICC profiles and blend modes.
//! * [`keyframe`]: animated values, temporal ease, spatial motion paths and interpolation.
//! * [`raster`]: float pixel buffers and the pixel operations on them (blur, warp, flow, inpaint, scopes).
//! * [`path`]: Bezier path operations on keyframe shape paths (booleans, offset, trim, fit, variable stroke).
//! * [`text`]: font database, shaping, bidi, line breaking and glyph outlines for keyframe text documents.
//! * [`project`]: the project model (items, compositions, layers, properties, render queue, `.ecproj` envelope).
//!
//! The module has no UI, no I/O and no dependency on any other Labs Graphics crate, so it can be
//! used by the Graphics, Luigi Art and Motion workspaces later without touching them.

#![forbid(unsafe_code)]

pub mod color;
pub mod geom;
pub mod keyframe;
pub mod path;
pub mod project;
pub mod raster;
pub mod text;
pub mod time;
