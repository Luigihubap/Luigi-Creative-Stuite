//! Retouching tools as commands: Clone Stamp, Pattern Stamp, Healing Brush, Spot Healing Brush,
//! Patch, Content-Aware Move, Remove, Dodge, Burn, Sponge, Blur, Sharpen, Smudge, History Brush and
//! Art History Brush.
//!
//! Every command takes a Photoshop-style brush (`points`, `size`, `hardness`, `opacity`, `flow`,
//! `spacing`, `layer`), respects the active selection as a mask and the layer's transparency lock, and
//! works at any depth (8/16/32f) and colour model. Like the Brush, each paints the targeted surface:
//! the layer's pixels, its mask (`"target":"mask"`), an alpha channel or the Quick Mask (`"target"`,
//! filled in from the Channels panel when absent). The pixel algorithms live in `labsgraphics-algo`
//! (`poisson`, `inpaint`, `retouch`) and the dab machinery in `labsgraphics-paint::retouch`; this module
//! only parses parameters and wires them together.

use crate::preset_store::PresetStoreExt;
use labsgraphics_algo::inpaint::{self, CompleteParams};
use labsgraphics_algo::poisson;
use labsgraphics_algo::retouch::{ToneRange, dodge_burn, local_blur, local_sharpen, sponge};
use labsgraphics_color::{BlendMode, PixelFormat, SampleType};
use labsgraphics_doc::{Document, LayerContent, LayerId};
use labsgraphics_geom::Rect;
use labsgraphics_paint::retouch::{Footprint, Region, Smudge, alpha_index, apply_coverage, apply_dab_stroke, restore_coverage};
use labsgraphics_paint::{BrushSettings, Stroke, StrokePoint};
use labsgraphics_raster::{Surface, from_rgba_into, to_rgba};
use rayon::prelude::*;
use serde_json::{Value, json};

use crate::commands::{CommandSpec, parse_blend};
use crate::{EngineError, Result, Session};

mod art_history;
mod clone_sampling;
mod content_aware_move;
mod patch;
mod pattern_stamp;
pub use pattern_stamp::{
    INDEXED_REFUSAL as PATTERN_STAMP_INDEXED_REFUSAL, live_impressionist as live_pattern_impressionist, press_refusal as pattern_stamp_press_refusal,
};
mod periodic;
mod remove;
pub use content_aware_move::{ContentAwarePreview, preview as content_aware_move_preview};
pub use patch::preview as patch_preview;

fn bad(cmd: &str, msg: impl Into<String>) -> EngineError {
    EngineError::BadParams { cmd: cmd.into(), msg: msg.into() }
}

/// A single stroke's accumulated coverage must stay at or under this many pixels (8192², so a
/// stroke corner to corner across a 24–36 MP canvas fits). Larger footprints return an error
/// instead of allocating.
const MAX_STROKE_PIXELS: u64 = 67_108_864;

/// Refuse a stroke whose footprint would not fit the coverage budget, from the points and brush
/// size alone, before the renderer allocates anything for it.
fn reject_huge_stroke(cmd: &str, stroke: &Stroke) -> Result<()> {
    // Dynamics place dabs beyond the input points, so half the tip is not the whole reach:
    // Scattering offsets a centre by up to its amount times the tip size, and a Dual Brush dab
    // reaches its own radius further. Pad by what those can add so this estimate does not fall
    // short of what the renderer will cover. It is only the cheap early-out; the rendered extent
    // is admitted for real in `coverage` below.
    let b = &stroke.brush;
    let size = f64::from(b.size.max(1.0));
    let scatter = if b.scattering.enabled { size * f64::from(b.scattering.scatter.jitter.max(0.0)) } else { 0.0 };
    let dual = if b.dual_brush.enabled { f64::from(b.dual_brush.size.max(0.0)) * 0.5 } else { 0.0 };
    let pad = size.mul_add(0.5, 4.0) + scatter + dual;
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for q in &stroke.points {
        min_x = min_x.min(q.x);
        min_y = min_y.min(q.y);
        max_x = max_x.max(q.x);
        max_y = max_y.max(q.y);
    }
    if !min_x.is_finite() || !min_y.is_finite() || !max_x.is_finite() || !max_y.is_finite() {
        return Err(bad(cmd, "point coordinates must be finite"));
    }
    let w = (max_x - min_x + pad * 2.0).ceil().max(1.0);
    let h = (max_y - min_y + pad * 2.0).ceil().max(1.0);
    if !w.is_finite() || !h.is_finite() || w > 1.0e9 || h > 1.0e9 {
        return Err(bad(cmd, format!("stroke too large (at most {MAX_STROKE_PIXELS} px)")));
    }
    let area = (w as u64).saturating_mul(h as u64);
    if area > MAX_STROKE_PIXELS {
        return Err(bad(cmd, format!("stroke too large ({w:.0}×{h:.0} px, at most {MAX_STROKE_PIXELS})")));
    }
    Ok(())
}

/// The stroke's coverage, with the **rendered** extent admitted before the dense buffer exists.
///
/// `reject_huge_stroke` estimates from the input points; this is the real bound. Rendering is
/// tiled, so it holds only the tiles the dabs touch; the extent is read from those tiles once
/// every dab is placed (tips, dynamics and scattering included) and checked against `max`, and
/// only a stroke that fits is made dense. `max` is a parameter so tests can inject a small budget.
fn coverage_within(cmd: &str, stroke: &Stroke, max: u64) -> Result<(Rect, Vec<f32>)> {
    labsgraphics_paint::retouch::stroke_coverage_within(stroke, max).ok_or_else(|| bad(cmd, format!("stroke too large (at most {max} px)")))
}

/// [`coverage_within`] at the shared allowance.
fn coverage(cmd: &str, stroke: &Stroke) -> Result<(Rect, Vec<f32>)> {
    coverage_within(cmd, stroke, MAX_STROKE_PIXELS)
}

/// A pixel layer, a layer with a mask, or a targeted alpha channel / Quick Mask (as the Brush).
fn has_pixel_layer(s: &Session) -> std::result::Result<(), String> {
    if crate::channel_cmds::edits_channel(s) {
        return Ok(());
    }
    let d = s.active().ok_or("no document open")?;
    let l = d.active_layer.and_then(|id| d.doc.layer(id)).ok_or("no active layer")?;
    if matches!(l.content, LayerContent::Raster(_)) || l.mask.is_some() {
        Ok(())
    } else {
        Err(format!("active layer is {} {} layer, not a pixel layer", l.content.article(), l.content.kind_name()))
    }
}

/// The stroke paints layer pixels (not a mask or channel), so other layers can be sampled.
fn targets_pixels(p: &Value) -> bool {
    crate::channel_cmds::target_of(p) == crate::channel_cmds::Target::Pixels
}

fn num(p: &Value, k: &str, d: f32) -> f32 {
    p.get(k).and_then(Value::as_f64).map_or(d, |v| v as f32)
}
fn has_document(s: &Session) -> std::result::Result<(), String> {
    s.active().map(|_| ()).ok_or_else(|| "no document open".into())
}

/// Stage 2: how the paint thickness (height map) is lit. Only the view changes: no pixel, colour
/// or thickness is touched, and the change is its own history step.
fn set_paint_lighting(s: &mut Session, p: &Value) -> Result<Value> {
    let cur = s.active().map(|d| d.doc.paint_light).ok_or_else(|| bad("paint.setPaintLighting", "no document open"))?;
    for k in ["azimuth", "elevation", "relief"] {
        if let Some(v) = p.get(k)
            && !v.as_f64().is_some_and(f64::is_finite)
        {
            return Err(bad("paint.setPaintLighting", format!("{k} must be a number")));
        }
    }
    let light = labsgraphics_doc::PaintLight { azimuth: num(p, "azimuth", cur.azimuth), elevation: num(p, "elevation", cur.elevation), relief: num(p, "relief", cur.relief) }.clamped();
    s.edit("Paint Lighting", |doc, _| {
        doc.paint_light = light;
        Ok(())
    })?;
    Ok(json!({"azimuth": light.azimuth, "elevation": light.elevation, "relief": light.relief}))
}

/// Luigi Art's canvas surface (texture, colour, scale): the paper under the layers. Only the view and the export
/// change (no layer pixel is touched) and the change is its own history step. Any field left out keeps its value;
/// `color` is `"#rrggbb"`, or `"default"` / `null` for the default (white).
fn set_canvas_surface(s: &mut Session, p: &Value) -> Result<Value> {
    const NAME: &str = "paint.setCanvasSurface";
    let cur = s.active().map(|d| d.doc.canvas_surface).ok_or_else(|| bad(NAME, "no document open"))?;
    let texture = match p.get("texture") {
        None => cur.texture,
        Some(v) => v.as_str().and_then(labsgraphics_doc::CanvasTexture::from_id).ok_or_else(|| bad(NAME, "texture must be one of watercolor, roughCanvas, coldPressed, hotPressed, handmade, washi, smoothPaper, plainWhite"))?,
    };
    let color = match p.get("color") {
        None => cur.color,
        Some(Value::Null) => None,
        Some(Value::String(c)) if c == "default" => None,
        Some(Value::String(c)) => Some(parse_hex_rgb(c).ok_or_else(|| bad(NAME, "color must be \"#rrggbb\" or \"default\""))?),
        Some(_) => return Err(bad(NAME, "color must be \"#rrggbb\" or \"default\"")),
    };
    if let Some(v) = p.get("scale")
        && !v.as_f64().is_some_and(f64::is_finite)
    {
        return Err(bad(NAME, "scale must be a number"));
    }
    let surface = labsgraphics_doc::CanvasSurface { texture, color, scale: num(p, "scale", cur.scale) }.clamped();
    s.edit("Canvas Texture", |doc, _| {
        doc.canvas_surface = surface;
        Ok(())
    })?;
    let hex = surface.color.map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
    Ok(json!({"texture": surface.texture.id(), "color": hex, "scale": surface.scale}))
}

fn parse_hex_rgb(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

fn flag(p: &Value, k: &str, d: bool) -> bool {
    p.get(k).and_then(Value::as_bool).unwrap_or(d)
}
fn string<'a>(p: &'a Value, k: &str, d: &'a str) -> &'a str {
    p.get(k).and_then(Value::as_str).unwrap_or(d)
}
fn point(p: &Value, k: &str) -> Option<(f64, f64)> {
    let a = p.get(k)?.as_array()?;
    Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
}

/// The brush a retouching stroke paints with: the tool's brush (`base`, its tip, hardness and
/// shape dynamics) with the shared params of `p` applied. UI previews of a stroke (the Spot Healing
/// Brush's trail) render their coverage with it, so they match what the command changes.
pub fn stroke_brush(base: &BrushSettings, p: &Value) -> BrushSettings {
    let pct = |k: &str, d: f32, lo: f32, hi: f32| num(p, k, d).clamp(lo, hi) / 100.0;
    BrushSettings {
        size: num(p, "size", base.size).max(1.0),
        hardness: pct("hardness", base.hardness * 100.0, 0.0, 100.0),
        opacity: pct("opacity", 100.0, 1.0, 100.0),
        flow: pct("flow", 100.0, 1.0, 100.0),
        // Brush Settings › Brush Tip Shape › Spacing, as the Brush uses it (#2140).
        spacing: pct("spacing", base.spacing * 100.0, 1.0, 1000.0),
        // The options bar's Smoothing; the UI sends 0 for a ⇧-click line, which isn't smoothed (#11887).
        smoothing: match p.get("smoothing") {
            Some(_) => labsgraphics_paint::Smoothing { enabled: true, amount: pct("smoothing", 0.0, 0.0, 100.0), ..base.smoothing.clone() },
            None => base.smoothing.clone(),
        },
        erase: false,
        ..base.clone()
    }
}

/// Parse the shared brush params into a stroke on a layer (`None` when an alpha channel or the
/// Quick Mask is targeted).
fn parse_brush(s: &Session, p: &Value, cmd: &str) -> Result<(Stroke, Option<LayerId>)> {
    let pts: Vec<StrokePoint> = p
        .get("points")
        .and_then(Value::as_array)
        .ok_or_else(|| bad(cmd, "missing `points`"))?
        .iter()
        .filter_map(|v| {
            let a = v.as_array()?;
            Some(StrokePoint::new(a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2).and_then(Value::as_f64).unwrap_or(1.0) as f32))
        })
        .collect();
    if pts.is_empty() {
        return Err(bad(cmd, "`points` is empty"));
    }
    crate::brush_cmds::check_coords(&pts, cmd)?;
    // A History Brush stroke carries the brush it was pressed with (`"brush"`, deep-merged onto the
    // session brush as `paint.stroke`'s is): a tool key mid-stroke changes the session brush, and
    // the commit, its fallback and a replayed action must all paint what the press began.
    let base = match p.get("brush").filter(|v| v.is_object()) {
        Some(patch) if cmd == "paint.historyBrush" => {
            let mut b = crate::brush_cmds::merge_brush(&s.tools.brush, patch, cmd)?;
            s.load_brush_tips(&mut b).map_err(|e| bad(cmd, e))?;
            b
        }
        _ => (*s.tools.brush).clone(),
    };
    let mut brush = stroke_brush(&base, p);
    // The Eraser's Erase to History in Pencil or Block mode paints back through that hard tip.
    if flag(p, "eraseToHistory", false) && (flag(p, "pencil", false) || flag(p, "block", false)) {
        brush = crate::brush_cmds::pencil_shape(brush, p)?;
    }
    // Owner edition: the Smudge tool ignores the brush's own opacity, flow, pressure and fading, so any brush (an
    // imported stamp with a low opacity or a very soft edge, say) smudges the same: Strength alone says how much
    // paint is dragged. A default brush is unchanged by this.
    if cmd == "paint.smudge" && labsgraphics_paint::SIGNATURE_PAINT {
        brush.opacity = 1.0;
        brush.flow = 1.0;
        brush.hardness = brush.hardness.max(0.6);
        brush.pressure_opacity = false;
        brush.transfer = Default::default();
        brush.scattering = Default::default();
        // Plain Smudge follows Brush Settings › Spacing. Impasto Mix keeps its own fixed range, so
        // its marks don't change with that setting.
        if p.get("impasto").and_then(Value::as_str).and_then(labsgraphics_paint::impasto::ImpastoMode::parse).is_some() {
            brush.spacing_enabled = true;
            brush.spacing = brush.spacing.clamp(0.02, 0.12);
        }
    }
    crate::brush_defs::validate_brush(&brush, cmd)?;
    if crate::channel_cmds::is_channel_target(p) {
        return Ok((Stroke { brush, points: pts }, None));
    }
    let id = crate::commands::layer_param(s, p)?;
    Ok((Stroke { brush, points: pts }, Some(id)))
}

/// Run `f` on the targeted surface (layer pixels, layer mask, alpha channel or Quick Mask: the
/// Brush's paint target) inside one undoable step. `f` gets the pre-stroke document (a cheap
/// copy-on-write snapshot), the surface, the selection and the transparency lock.
fn run_stroke(
    s: &mut Session,
    label: &str,
    id: Option<LayerId>,
    p: &Value,
    f: impl FnOnce(&Document, &mut Surface, Option<&Surface>, bool) -> Result<Rect>,
) -> Result<Rect> {
    run_stroke_with(s, label, id, p, f, |_, _| {})
}

/// [`run_stroke`] plus `after`, which edits the document (not just the target surface) in the same
/// history step once the stroke has run: Impasto Mix writes the layer's paint thickness there.
fn run_stroke_with(
    s: &mut Session,
    label: &str,
    id: Option<LayerId>,
    p: &Value,
    f: impl FnOnce(&Document, &mut Surface, Option<&Surface>, bool) -> Result<Rect>,
    after: impl FnOnce(&mut Document, Rect),
) -> Result<Rect> {
    let dmg = s.edit(label, |doc, _| {
        let pre = doc.clone();
        let (surf, lock) = crate::channel_cmds::target_surface(doc, id, p)?;
        // No prune: retouching only rewrites pixels inside the stroke, and scanning every tile of a
        // large layer would dominate the cost of a dab.
        let dmg = f(&pre, surf, pre.selection.as_ref(), lock)?;
        after(doc, dmg);
        Ok(dmg)
    })?;
    s.hint_damage(dmg);
    Ok(dmg)
}

fn damage_json(r: Rect) -> Value {
    json!([r.x0, r.y0, r.width(), r.height()])
}

// ---------------------------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------------------------

/// The brush every retouching command shares, plus the tool's own params.
macro_rules! brush_params {
    ($extra:literal) => {
        concat!("{", r#""points":[[x,y,pressure?],…],"size":1..5000 px=tool size,"hardness":0..100=tool hardness,"opacity":1..100=100,"flow":1..100=100,"spacing":1..1000 (% of size)=Brush Settings spacing,"smoothing":0..100=options bar Smoothing,"layer":id?=active,"target":"pixels"|"mask"|"filterMask"|"quickMask"|{"channel":i}=Channels panel target"#, $extra, "}")
    };
}

mod clone;
mod dab;
mod heal;
mod sampling;

pub(crate) use crate::content_sampling::{SampleLayers, composite_region};
pub use clone::{LiveRetouch, clone_destination_preview, clone_preview, clone_preview_periodic, healing_preview, healing_preview_periodic};
use clone::{blend_param, clamp_samples, clone_stamp};
pub(crate) use dab::DabEffect;
#[cfg(test)]
use dab::DabTool;
pub use dab::LiveDab;
use dab::dab_cmd;
#[cfg(test)]
use heal::proximity_source_patch;
use heal::{heal_region, healing_brush, history_brush, history_source, spot_healing};
use sampling::sample;

/// The session's offer of a finished live retouching stroke.
pub trait LiveRetouchExt {
    /// [`LiveStrokeExt::offer_live_stroke`](crate::brush_cmds::LiveStrokeExt::offer_live_stroke)
    /// for a live Clone Stamp or History Brush stroke, taken by the `paint.cloneStamp` /
    /// `paint.historyBrush` it was drawn for. Refused for the Healing Brush (it blends on release)
    /// and when the brush, layer or clone source changed during the stroke.
    fn offer_live_retouch(&mut self, live: LiveRetouch) -> Result<()>;

    /// [`LiveStrokeExt::offer_live_stroke`](crate::brush_cmds::LiveStrokeExt::offer_live_stroke)
    /// for a live Dodge, Burn, Sponge, Blur, Sharpen or Smudge stroke, taken by the command it was
    /// drawn for: the stroke's finishing dabs are run first. Refused when the brush, tool options
    /// or layer changed during the stroke.
    fn offer_live_dab(&mut self, live: LiveDab) -> Result<()>;
}

impl LiveRetouchExt for Session {
    fn offer_live_retouch(&mut self, live: LiveRetouch) -> Result<()> {
        let commit = live.into_commit(self)?;
        self.live_commit = Some(commit);
        Ok(())
    }

    fn offer_live_dab(&mut self, live: LiveDab) -> Result<()> {
        // A refused offer withdraws the previous one too.
        self.live_commit = None;
        let commit = live.into_commit(self)?;
        self.live_commit = Some(commit);
        Ok(())
    }
}

/// Retouching command specs.
pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "paint.cloneStamp",
            label: "Clone Stamp",
            menu: &[],
            shortcut: None,
            params: brush_params!(
                r#","source":[sx,sy] (sampled under the first point) | "offset":[dx,dy],"aligned":bool=true,"sampleLayer":"current|currentAndBelow|all"="current","sourceLayer":id? (Current Layer: this layer, else the picked slot's layer/document, else the paint target; explicit source/offset use this document),"mode":"normal|multiply|…"="normal","wrap":bool=false (repeat source and stroke at document edges for Pattern Preview) → {"damage","offset","aligned","nextSource"}"#
            ),
            enabled: has_pixel_layer,
            run: clone_stamp,
            journal: true,
        },
        CommandSpec {
            id: "paint.patternStamp",
            label: "Pattern Stamp",
            menu: &[],
            shortcut: None,
            params: brush_params!(
                r#","pattern":id|name?=Patterns panel current,"scale":1..1000 %=100,"angle":deg=0,"aligned":bool=true,"impressionist":bool=false,"mode":"normal|multiply|…|behind (paints beneath existing pixels)"="normal","phase":[px,py]? → {"damage","phase","aligned","pattern"}"#
            ),
            enabled: pattern_stamp::enabled,
            run: pattern_stamp::run,
            journal: true,
        },
        CommandSpec {
            id: "paint.healingBrush",
            label: "Healing Brush",
            menu: &[],
            shortcut: None,
            params: brush_params!(
                r#","source":[sx,sy] | "offset":[dx,dy],"aligned":bool=true,"sampleLayer":"current|currentAndBelow|all"="current","mode":"normal|…"="normal","wrap":bool=false (View › Pattern Preview: the stroke goes on across the canvas edges) → {"damage","offset","aligned","nextSource"}"#
            ),
            enabled: has_pixel_layer,
            run: healing_brush,
            journal: true,
        },
        CommandSpec {
            id: "paint.spotHealing",
            label: "Spot Healing Brush",
            menu: &[],
            shortcut: None,
            params: brush_params!(r#","type":"contentAware|createTexture|proximityMatch"="contentAware","sampleAllLayers":bool=false"#),
            enabled: has_pixel_layer,
            run: spot_healing,
            journal: true,
        },
        CommandSpec {
            id: "paint.patch",
            label: "Patch",
            menu: &[],
            shortcut: None,
            params: r#"{"offset":[dx,dy] (how far the selection was dragged),"mode":"source|destination"="source","contentAware":bool=false (fill the selection content-aware from the dragged-to place; a background job),"structure":1..7=4 (content-aware: 3..7 copy the middle exactly, 1..2 re-synthesise more of it),"color":0..10=0 (content-aware: how far the copy's level adapts to the selection's surroundings),"sampleAllLayers":bool=false (content-aware),"layer":id?=active,"target":"pixels"|"mask"|"filterMask"|"quickMask"|{"channel":i}=Channels panel target} → {"damage","offset"}"#,
            enabled: patch::enabled,
            run: patch::patch,
            journal: true,
        },
        CommandSpec {
            id: "paint.contentAwareMove",
            label: "Content-Aware Move",
            menu: &[],
            shortcut: None,
            params: r#"{"offset":[dx,dy] (how far the selection was dragged),"mode":"move|extend"="move","structure":1..7=4 (3..7 copy the content exactly but for a band about a patch wide along its edge; 2 widens the band, 1 re-synthesises the content too),"color":0..10=0 (0 keeps the content's level; higher values bring it towards its new place, by up to about 0.04 × color),"sampleAllLayers":bool=false,"scaleX":%=100,"scaleY":%=100 (Transform On Drop: 1..10000, negative flips),"rotate":deg=0 (Transform On Drop, clockwise; scale and rotation are about the selection's centre, before the offset; a transformed patch may reach past the canvas edge),"layer":id?=active,"target":"pixels"|"mask"|"filterMask"|"quickMask"|{"channel":i}=Channels panel target} → {"damage","offset","mode","transformed"?} (a background job; the selection moves, and is transformed, with the content)"#,
            enabled: content_aware_move::enabled,
            run: content_aware_move::content_aware_move,
            journal: true,
        },
        CommandSpec {
            id: "paint.remove",
            label: "Remove",
            menu: &[],
            shortcut: None,
            params: brush_params!(
                r#","strokes":[[[x,y,pressure?],…]|{"points":[…],"size"?,"hardness"?,"spacing"?},…]? (several strokes removed together, as one job and one undo step, each with its own size, hardness and spacing when given; else "points"),"closeLoops":bool=true (a stroke around an object removes what it encloses),"sampleAllLayers":bool=false,"newLayer":bool=false (the fill goes to a new layer above the target, which stays as it was; always on for a Smart Object layer) → {"damage","layer"? (a new edits layer; with "smartObject":true when it holds edits taken from a Smart Object layer, which kept its own pixels)} (a background job)"#
            ),
            enabled: remove::enabled,
            run: remove::remove,
            journal: true,
        },
        CommandSpec {
            id: "paint.dodge",
            label: "Dodge",
            menu: &[],
            shortcut: None,
            params: brush_params!(r#","range":"shadows|midtones|highlights"="midtones","exposure":1..100=50,"protectTones":bool=true"#),
            enabled: has_pixel_layer,
            run: |s, p| dab_cmd(s, p, "paint.dodge"),
            journal: true,
        },
        CommandSpec {
            id: "paint.burn",
            label: "Burn",
            menu: &[],
            shortcut: None,
            params: brush_params!(r#","range":"shadows|midtones|highlights"="midtones","exposure":1..100=50,"protectTones":bool=true"#),
            enabled: has_pixel_layer,
            run: |s, p| dab_cmd(s, p, "paint.burn"),
            journal: true,
        },
        CommandSpec {
            id: "paint.sponge",
            label: "Sponge",
            menu: &[],
            shortcut: None,
            params: brush_params!(r#","mode":"desaturate|saturate"="desaturate","vibrance":bool=true (flow = sponge strength)"#),
            enabled: has_pixel_layer,
            run: |s, p| dab_cmd(s, p, "paint.sponge"),
            journal: true,
        },
        CommandSpec {
            id: "paint.blur",
            label: "Blur",
            menu: &[],
            shortcut: None,
            params: brush_params!(r#","strength":1..100=50,"sampleAllLayers":bool=false"#),
            enabled: has_pixel_layer,
            run: |s, p| dab_cmd(s, p, "paint.blur"),
            journal: true,
        },
        CommandSpec {
            id: "paint.sharpen",
            label: "Sharpen",
            menu: &[],
            shortcut: None,
            params: brush_params!(r#","strength":1..100=50,"protectDetail":bool=true,"sampleAllLayers":bool=false"#),
            enabled: has_pixel_layer,
            run: |s, p| dab_cmd(s, p, "paint.sharpen"),
            journal: true,
        },
        CommandSpec {
            id: "paint.setPaintLighting",
            label: "Paint Lighting",
            menu: &[],
            shortcut: None,
            params: r#"{"azimuth":0..360 degrees=135 (where the light comes from, anticlockwise from the right),"elevation":5..90 degrees=50 (light height; 90 = straight on, no relief),"relief":0..400 %=100 (how deep the paint thickness looks; 0 = flat)}"#,
            enabled: has_document,
            run: set_paint_lighting,
            journal: true,
        },
        CommandSpec {
            id: "paint.setCanvasSurface",
            label: "Canvas Texture",
            menu: &[],
            shortcut: None,
            params: r##"{"texture":"watercolor|roughCanvas|coldPressed|hotPressed|handmade|washi|smoothPaper|plainWhite"=plainWhite (the paper surface),"color":"#rrggbb" or "default" (the paper colour),"scale":10..400 %=100 (texture size)}"##,
            enabled: has_document,
            run: set_canvas_surface,
            journal: true,
        },
        CommandSpec {
            id: "paint.smudge",
            label: "Smudge",
            menu: &[],
            shortcut: None,
            params: brush_params!(
                r#","strength":1..100=50,"fingerPainting":bool=false (starts with the foreground colour),"sampleAllLayers":bool=false,"mode":"normal|darken|lighten|hue|saturation|color|luminosity"="normal" (how the smudged colour replaces the pixel; 8-bit RGB, else Normal),"bristles":0..100=0 (streaky, bristle-like drag along the stroke),"skinBlend":bool=false (Soft Skin Blend painting brush),"skinBlendMix":0..100=65,"skinBlendDetail":0..100=70,"skinBlendPaint":0..100=55,"impasto":"knife|bristle|dryBristle|softBlend"? (owner edition: Impasto Mix, paint that carries, mixes like pigment and leaves a textured mark; with "colorLoad":0..100=60,"texture":0..100=60,"colorVariation":0..100=0,"impastoFollow":bool=true,"impastoAngle":degrees,"paintThickness":0..100=60 (Impasto Mix: how thick the paint is laid, recorded in the layer's height map apart from its colour))"#
            ),
            enabled: has_pixel_layer,
            run: |s, p| dab_cmd(s, p, "paint.smudge"),
            journal: true,
        },
        CommandSpec {
            id: "paint.historyBrush",
            label: "History Brush",
            menu: &[],
            shortcut: None,
            params: brush_params!(
                r#","state":row (a History panel row, as history.setSource: 0 = oldest state, then the current one, then the greyed redo states),"snapshot":id (a history.newSnapshot id; default: the History panel's source, else the oldest held state; a source of another canvas size is an error),"eraseToHistory":bool=false (a layer missing from a source state that holds a single layer paints that layer's own pixels, or a shape's solid colour, else white, outside its shape too, as the Eraser's Erase to History does, instead of an error),"pencil":bool=false and "block":bool=false with "zoom" (with eraseToHistory: the hard aliased tip or the square, as paint.pencil's),"brush":{…}? (BrushSettings fields, deep-merged onto the session brush as paint.stroke's: the brush the stroke was pressed with, so a tool picked mid-stroke changes nothing)"#
            ),
            enabled: has_pixel_layer,
            run: history_brush,
            journal: true,
        },
        CommandSpec {
            id: "paint.artHistoryBrush",
            label: "Art History Brush",
            menu: &[],
            shortcut: None,
            params: brush_params!(
                r#","state":row (a History panel row, as history.setSource),"snapshot":id (a history.newSnapshot id; default: the History panel's source, as paint.historyBrush; a source of another canvas size or colour mode is an error),"style":"tightShort|tightMedium|tightLong|looseMedium|looseLong|dab|tightCurl|looseCurl"="tightShort","area":0..500=50,"tolerance":0..100=0,"opacity":0..100=100 (overrides the common 1..100: how strongly the history state is painted; 0 changes nothing; no flow, mode is Normal)"#
            ),
            enabled: art_history::enabled,
            run: art_history::run,
            journal: true,
        },
    ]
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod clone_source_layer_tests;

#[cfg(test)]
mod patch_history_names_tests;

#[cfg(test)]
mod remove_history_name_tests;
