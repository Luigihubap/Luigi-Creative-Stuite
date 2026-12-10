//! Stage 6A: the mesh of a 3D text object.
//!
//! The mesh is made from the real outlines of the font's glyphs: the text is laid out line by line by the application's shared
//! text engine (`labsgraphics_text::shared`, the one the Type tool uses, so installed and imported fonts are the same ones), each
//! glyph's outline is flattened to polygons, and the polygons (outer contours and their holes) are cut into triangles by ear
//! clipping. The result is a flat [`Mesh`] on the XY plane, facing +Z, seen from both sides, centred on the origin, that the
//! existing drawing, shading, shadow, reflection, picking and material code treat like any other shape. With an extrusion depth (Stage 6B) the mesh is a closed solid centred on z = 0: front, back and
//! side faces. With a bevel (Stage 6C) the edge between the front or back and the sides is cut away in `segments` steps: the
//! outline of every letter and hole is moved inwards by the bevel width (mitred at the corners) and the front and back are cut
//! from those smaller outlines; strips of faces join them to the sides.
//!
//! A built mesh is kept in a small cache keyed by the text settings and the font database's generation, so a frame does not lay the
//! text out again.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use labsgraphics_doc::text::{CharStyle, ParagraphRun, ParagraphStyle, TextRun, TextShape};
use labsgraphics_text::render::PathEl;

use super::{Mesh, PART_BACK, PART_BEVEL, PART_FRONT, PART_SIDE, TEXT_BEVEL_FLAT, TEXT_BEVEL_SEGMENTS_MAX, TEXT_BEVEL_SEGMENTS_MIN, TEXT_DEPTH_FLAT, TEXT_LINES_MAX, TextAlign, TextProps};

/// The size the text is laid out at (pixels at 72 dpi, so one pixel per point). The outlines are then scaled to the text's size.
const LAYOUT_PX: f32 = 100.0;
/// Where the vertical middle of the block sits above the first baseline, in ems: about the middle of the capital letters.
const MIDDLE: f32 = 0.35;
/// The segments a curve of a glyph outline is cut into, tried in turn: a text that would be past the triangle limit with the
/// first is cut again with fewer segments to a curve before any glyph is left out.
const CURVE_STEPS_TRIED: [usize; 4] = [6, 4, 3, 2];
/// The most triangles a text mesh keeps; glyphs past it (after the coarsest cut) are left out.
const TRIANGLE_LIMIT: usize = 60_000;
/// How many built meshes are kept.
const CACHE_LIMIT: usize = 24;
/// How far round a line of text a click still picks it, in ems.
const PICK_MARGIN: f32 = 0.1;
/// The share of half the extrusion depth a bevel may take, so that a straight wall is always left between the front and back bevels.
const BEVEL_DEPTH_SHARE: f32 = 0.98;
/// The longest a corner's mitre may be, in bevel widths: sharper corners get a slightly narrower bevel instead of a spike.
const MITER_LIMIT: f32 = 3.0;
/// How often a glyph's bevel width is halved to find one that keeps its outline whole (the width, then half, then a quarter ...),
/// before the glyph is given sharp edges.
const BEVEL_FIT_TRIES: usize = 5;

type P2 = [f32; 2];

type Key = (String, String, [u32; 7], TextAlign, [bool; 2], u64);

static CACHE: Mutex<Vec<(Key, Arc<Mesh>)>> = Mutex::new(Vec::new());

/// Set while a text could not be built because the installed fonts are still being read.
static WAITING: AtomicBool = AtomicBool::new(false);

/// Whether a text is waiting for the font engine (so the viewport should be drawn again soon).
pub(super) fn waiting() -> bool {
    WAITING.load(Ordering::Relaxed)
}

/// The mesh of the text `props` describes. While the installed fonts are still being scanned (or when the text has nothing to
/// draw) it is empty, and an empty mesh made because the fonts were not ready is not kept, so the next frame tries again.
pub(super) fn mesh(props: &TextProps) -> Arc<Mesh> {
    prepare();
    let key: Key = (
        props.text.clone(),
        props.font.clone(),
        [props.size.to_bits(), props.line_height.to_bits(), props.tracking.to_bits(), props.depth.to_bits(), props.bevel_depth.to_bits(), props.bevel_width.to_bits(), props.bevel_segments],
        props.align,
        [props.bold, props.italic],
        labsgraphics_text::fonts::shared_generation(),
    );
    {
        let cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, kept)) = cache.iter().find(|(own, _)| *own == key) {
            return Arc::clone(kept);
        }
    }
    let Some(built) = build(props) else {
        WAITING.store(true, Ordering::Relaxed);
        return Arc::new(Mesh::new(Vec::new(), true));
    };
    WAITING.store(false, Ordering::Relaxed);
    let built = Arc::new(built);
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.push((key, Arc::clone(&built)));
    if cache.len() > CACHE_LIMIT {
        cache.remove(0);
    }
    built
}

// ----------------------------------------------------------------------------- imported fonts

/// The biggest font file kept with the saved scene, the most kept together, and how many files.
const FONT_FILE_LIMIT: usize = 8 * 1024 * 1024;
const FONT_SAVED_LIMIT: usize = 24 * 1024 * 1024;
const FONT_SAVED_COUNT: usize = 8;

/// A font file imported for 3D text: its bytes, whether it is in the text engine yet (a font that came back from a saved scene is
/// put there once the engine is ready) and whether it is kept with the saved scene.
struct Embedded {
    data: Arc<Vec<u8>>,
    registered: bool,
    saved: bool,
}

static FONTS: Mutex<Vec<Embedded>> = Mutex::new(Vec::new());
static FONTS_REVISION: AtomicU64 = AtomicU64::new(0);

/// Moves whenever the set of imported fonts changes, so the saved copy is written again.
pub(super) fn fonts_revision() -> u64 {
    FONTS_REVISION.load(Ordering::Relaxed)
}

/// Adds a font file to the text engine and keeps its bytes for the saved scene. Returns the family names added (none: not a font).
pub(super) fn import_font(bytes: Vec<u8>) -> Vec<String> {
    let added = labsgraphics_text::shared().lock().unwrap_or_else(PoisonError::into_inner).fonts.register_font_data(bytes.clone());
    if added.is_empty() {
        return added;
    }
    let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    if !fonts.iter().any(|own| own.data.as_slice() == bytes.as_slice()) {
        let held: usize = fonts.iter().filter(|own| own.saved).map(|own| own.data.len()).sum();
        let count = fonts.iter().filter(|own| own.saved).count();
        let saved = bytes.len() <= FONT_FILE_LIMIT && held + bytes.len() <= FONT_SAVED_LIMIT && count < FONT_SAVED_COUNT;
        fonts.push(Embedded { data: Arc::new(bytes), registered: true, saved });
        FONTS_REVISION.fetch_add(1, Ordering::Relaxed);
    }
    added
}

/// How many imported fonts are not kept with the saved scene (too large, or past the limits).
pub(super) fn unsaved_fonts() -> usize {
    FONTS.lock().unwrap_or_else(PoisonError::into_inner).iter().filter(|own| !own.saved).count()
}

/// The imported fonts that are kept, as text to save (a list of base64 font files).
pub(super) fn fonts_saved() -> String {
    use base64::Engine as _;
    let fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    let list: Vec<String> = fonts.iter().filter(|own| own.saved).map(|own| base64::engine::general_purpose::STANDARD.encode(own.data.as_slice())).collect();
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_owned())
}

/// Takes back the fonts [`fonts_saved`] made. Text that cannot be read, or a file that is too large or past the limits, is
/// left out; the others are kept and are put in the text engine by [`prepare`] once it is ready. Returns how many fonts were
/// kept (one already held counts as kept) and how many the text listed, so a caller can say that some were left out.
pub(super) fn fonts_restore(text: &str) -> (usize, usize) {
    use base64::Engine as _;
    let Ok(list) = serde_json::from_str::<Vec<String>>(text) else {
        return (0, 0);
    };
    let total = list.len();
    let mut kept = 0_usize;
    let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut held: usize = fonts.iter().filter(|own| own.saved).map(|own| own.data.len()).sum();
    for item in list.into_iter().take(FONT_SAVED_COUNT) {
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(item.as_bytes()) else {
            continue;
        };
        if bytes.len() > FONT_FILE_LIMIT {
            continue;
        }
        if fonts.iter().any(|own| own.data.as_slice() == bytes.as_slice()) {
            kept += 1;
            continue;
        }
        if held + bytes.len() > FONT_SAVED_LIMIT {
            continue;
        }
        held += bytes.len();
        fonts.push(Embedded { data: Arc::new(bytes), registered: false, saved: true });
        kept += 1;
    }
    FONTS_REVISION.fetch_add(1, Ordering::Relaxed);
    (kept, total)
}

/// Puts the fonts that are not in the text engine yet in it, once the engine is ready. Cheap when there are none.
pub(super) fn prepare() {
    if FONTS.lock().unwrap_or_else(PoisonError::into_inner).iter().all(|own| own.registered) {
        return;
    }
    let Some(engine) = labsgraphics_text::try_shared() else {
        return;
    };
    let mut engine = engine.lock().unwrap_or_else(PoisonError::into_inner);
    let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    for font in fonts.iter_mut().filter(|own| !own.registered) {
        let _ = engine.register_font_data(font.data.as_slice().to_vec());
        font.registered = true;
    }
}

// ----------------------------------------------------------------------------- layout

/// One laid out line: its glyph outlines (in layout pixels, y down), where its text starts, how wide it is and how many rows
/// the engine made of it (more than one only when a justified line wrapped, which is then not used).
struct Line {
    outlines: Vec<Vec<PathEl>>,
    left: f32,
    width: f32,
    baseline: f32,
    rows: usize,
}

/// A stretch of a line's plain text and whether the tags `<b>` and `<i>` make it bold and italic: (byte length, bold, italic).
type Span = (usize, bool, bool);

/// Splits `text` into its plain text and the spans the tags `<b>`, `</b>`, `<i>` and `</i>` make. `state` (bold, italic) carries over
/// from the line before and on to the next, so a tag may be opened on one line and closed on a later one.
fn parse_markup(text: &str, state: &mut (bool, bool)) -> (String, Vec<Span>) {
    let mut plain = String::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let tag = [("<b>", 0, true), ("</b>", 0, false), ("<i>", 1, true), ("</i>", 1, false)].into_iter().find(|(name, _, _)| rest.starts_with(name));
        if let Some((name, which, on)) = tag {
            if which == 0 {
                state.0 = on;
            } else {
                state.1 = on;
            }
            rest = &rest[name.len()..];
            continue;
        }
        let Some(c) = rest.chars().next() else { break };
        match spans.last_mut() {
            Some(last) if last.1 == state.0 && last.2 == state.1 => last.0 += c.len_utf8(),
            _ => spans.push((c.len_utf8(), state.0, state.1)),
        }
        plain.push(c);
        rest = &rest[c.len_utf8()..];
    }
    (plain, spans)
}

/// Lays one line of `props` out; with `justify_to` it is stretched to that width (spaces grow).
fn lay_out(engine: &mut labsgraphics_text::TextEngine, props: &TextProps, text: &str, spans: &[Span], justify_to: Option<f32>) -> Line {
    let style_of = |bold: bool, italic: bool| CharStyle { font_family: props.font.clone(), size_pt: LAYOUT_PX, tracking: props.tracking, weight: if props.bold || bold { 700 } else { 400 }, italic: props.italic || italic, ..CharStyle::default() };
    let runs: Vec<TextRun> = if spans.is_empty() { vec![TextRun { len: text.len(), style: style_of(false, false) }] } else { spans.iter().map(|(len, bold, italic)| TextRun { len: *len, style: style_of(*bold, *italic) }).collect() };
    let mut layer = labsgraphics_doc::TextLayer { text: text.to_owned(), font_family: props.font.clone(), size_pt: LAYOUT_PX, runs, ..Default::default() };
    if let Some(width) = justify_to {
        layer.shape = TextShape::Box { x: 0.0, y: 0.0, width, height: LAYOUT_PX * 4.0 };
        layer.paragraphs = vec![ParagraphRun { len: text.len(), style: ParagraphStyle { align: labsgraphics_doc::text::TextAlign::JustifyAll, ..ParagraphStyle::default() } }];
    }
    let layout = engine.layout(&layer, 72.0);
    let (low, high) = layout.lines.iter().fold((f32::MAX, f32::MIN), |(low, high), line| (low.min(line.x0), high.max(line.x1)));
    let (left, width) = if low <= high { (low, high - low) } else { (0.0, 0.0) };
    let baseline = layout.lines.first().map_or(0.0, |line| line.baseline);
    let outlines = labsgraphics_text::render::glyph_outlines(&layout, &labsgraphics_geom::Affine::IDENTITY, None).into_iter().map(|glyph| glyph.elements).collect();
    Line { outlines, left, width, baseline, rows: layout.lines.len() }
}

/// Lays `props` out and cuts it into triangles. None while the font engine is not ready.
fn build(props: &TextProps) -> Option<Mesh> {
    // A test waits for the installed-fonts scan (as the Type tool's tests do), so the text is built on the first try.
    #[cfg(test)]
    let _ = labsgraphics_text::shared();
    let engine = labsgraphics_text::try_shared()?;
    let mut engine = engine.lock().unwrap_or_else(PoisonError::into_inner);
    let mut state = (false, false);
    let parsed: Vec<(String, Vec<Span>)> = props.text.lines().take(TEXT_LINES_MAX).map(|text| parse_markup(text, &mut state)).collect();
    let texts: Vec<&str> = parsed.iter().map(|(plain, _)| plain.as_str()).collect();
    let mut lines: Vec<Line> = Vec::new();
    for (plain, spans) in &parsed {
        lines.push(lay_out(&mut engine, props, plain, spans, None));
    }
    if props.align == TextAlign::Justify {
        // Every line but the last that has a space and is shorter than the widest is laid out again, stretched to the widest.
        let block = lines.iter().map(|line| line.width).fold(0.0_f32, f32::max);
        for (index, text) in texts.iter().enumerate().take(texts.len().saturating_sub(1)) {
            if lines[index].width < block - 0.5 && text.trim().contains(char::is_whitespace) {
                let stretched = lay_out(&mut engine, props, text, &parsed[index].1, Some(block));
                if stretched.rows == 1 {
                    lines[index] = stretched;
                }
            }
        }
    }
    drop(engine);
    let mut result: Option<Mesh> = None;
    for steps in CURVE_STEPS_TRIED {
        let (mesh, complete) = assemble(&lines, props, steps);
        result = Some(mesh);
        if complete {
            break;
        }
    }
    let mut mesh = result?;
    if !extruded(props) {
        mesh.boundary = boundary_edges(&mesh);
    }
    Some(mesh)
}

/// The mesh of the laid out `lines` with curves cut into `steps` segments; false when glyphs had to be left out for the limit.
fn extruded(props: &TextProps) -> bool {
    props.depth >= TEXT_DEPTH_FLAT
}

/// Turns the flat mesh (front faces facing +Z) into a closed solid of the given depth centred on z = 0: the front moves to
/// +depth/2, a copy of it reversed goes to -depth/2 (the back faces, facing -Z) and every edge only one front triangle has gets a
/// side face (a quad facing outwards). Only the rims of the front and the back are outlined, so the sides show no seams.
fn extrude(mesh: &mut Mesh, depth: f32) {
    let half = depth / 2.0;
    let count = mesh.vertices.len();
    for vertex in &mut mesh.vertices {
        vertex[2] = half;
    }
    let back: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| [v[0], v[1], -half]).collect();
    mesh.vertices.extend(back);
    // The front triangles are counter-clockwise, so the solid is on the left of each of their edges; an edge whose reverse no
    // triangle has is on the outline (a bridge to a hole is walked both ways and so is not).
    let mut directed: HashSet<(usize, usize)> = HashSet::new();
    for ids in &mesh.faces {
        for index in 0..ids.len() {
            directed.insert((ids[index], ids[(index + 1) % ids.len()]));
        }
    }
    let mut edges: Vec<(usize, usize)> = directed.iter().copied().filter(|(a, b)| !directed.contains(&(*b, *a))).collect();
    edges.sort_unstable();
    let backs: Vec<Vec<usize>> = mesh.faces.iter().map(|ids| vec![ids[0] + count, ids[2] + count, ids[1] + count]).collect();
    // Stage 6D: the front triangles are the front, their reversed copies the back, the quads below the sides.
    mesh.parts = vec![PART_FRONT as u8; mesh.faces.len()];
    mesh.parts.extend(std::iter::repeat_n(PART_BACK as u8, backs.len()));
    mesh.faces.extend(backs);
    let ordered = |a: usize, b: usize| if a < b { (a, b) } else { (b, a) };
    for (a, b) in edges {
        mesh.faces.push(vec![a, a + count, b + count, b]);
        mesh.parts.push(PART_SIDE as u8);
        mesh.boundary.insert(ordered(a, b));
        mesh.boundary.insert(ordered(a + count, b + count));
    }
    mesh.double_sided = false;
}

fn ordered(a: usize, b: usize) -> (usize, usize) {
    if a < b { (a, b) } else { (b, a) }
}

/// The bevel of an extruded text as it is built: the depth (held to what the extrusion allows), the width and the profile steps.
#[derive(Clone, Copy, Debug)]
struct Bevel {
    depth: f32,
    width: f32,
    segments: usize,
}

/// The bevel `props` ask for: none for a flat text, or when the depth or the width is (nearly) nothing.
fn bevel_of(props: &TextProps) -> Option<Bevel> {
    if !extruded(props) || props.bevel_depth < TEXT_BEVEL_FLAT || props.bevel_width < TEXT_BEVEL_FLAT {
        return None;
    }
    let depth = props.bevel_depth.min(props.depth / 2.0 * BEVEL_DEPTH_SHARE);
    (depth > 1e-6).then_some(Bevel { depth, width: props.bevel_width, segments: props.bevel_segments.clamp(TEXT_BEVEL_SEGMENTS_MIN, TEXT_BEVEL_SEGMENTS_MAX) as usize })
}

/// The solid of one glyph with indices of its own: its vertices, faces (counter-clockwise seen from outside) and the rim edges to outline.
struct Solid {
    vertices: Vec<[f32; 3]>,
    faces: Vec<Vec<usize>>,
    /// Stage 6D: the part (`PART_*`) of each face, one per entry of `faces`.
    parts: Vec<u8>,
    rim: Vec<(usize, usize)>,
}

impl Solid {
    fn add(&mut self, face: Vec<usize>, part: usize) {
        self.faces.push(face);
        self.parts.push(part as u8);
    }
}

/// The contours turned the way the solid is on the left of each one: the solid contours counter-clockwise, the holes clockwise
/// (the same rule as [`triangulate`]: the contours wound as the largest one are solid).
fn orient(contours: &[Vec<P2>]) -> Vec<Vec<P2>> {
    let areas: Vec<f32> = contours.iter().map(|contour| signed_area(contour)).collect();
    let lead = (0..areas.len()).max_by(|a, b| areas[*a].abs().total_cmp(&areas[*b].abs()));
    let lead_positive = lead.is_none_or(|index| areas[index] >= 0.0);
    contours
        .iter()
        .zip(&areas)
        .map(|(contour, area)| {
            let solid = (*area >= 0.0) == lead_positive;
            let mut contour = contour.clone();
            if (*area >= 0.0) != solid {
                contour.reverse();
            }
            contour
        })
        .collect()
}

/// For each point of `ring` (the solid on the left of its edges) the vector that, taken `d` times, moves both edges at the point
/// `d` to the left. It is the mitre of the corner, held to `MITER_LIMIT` in length.
fn miters(ring: &[P2]) -> Vec<P2> {
    let count = ring.len();
    let normal = |a: P2, b: P2| -> P2 {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = (dx * dx + dy * dy).sqrt();
        if length < 1e-12 { [0.0, 0.0] } else { [-dy / length, dx / length] }
    };
    (0..count)
        .map(|index| {
            let (before, here, after) = (ring[(index + count - 1) % count], ring[index], ring[(index + 1) % count]);
            let (n0, n1) = (normal(before, here), normal(here, after));
            let denominator = 1.0 + n0[0] * n1[0] + n0[1] * n1[1];
            let mut m = if denominator > 1e-3 { [(n0[0] + n1[0]) / denominator, (n0[1] + n1[1]) / denominator] } else { n0 };
            let length = (m[0] * m[0] + m[1] * m[1]).sqrt();
            if length > MITER_LIMIT {
                m = [m[0] / length * MITER_LIMIT, m[1] / length * MITER_LIMIT];
            }
            m
        })
        .collect()
}

fn offset_ring(ring: &[P2], miter: &[P2], d: f32) -> Vec<P2> {
    ring.iter().zip(miter).map(|(p, m)| [p[0] + m[0] * d, p[1] + m[1] * d]).collect()
}

/// Whether the `inset` contours still are the shape of `original` made smaller: every edge goes the way it did, a solid contour is
/// smaller and a hole larger but neither turned inside out, and no two edges of the inset cross (as where a thin stroke would be
/// pushed through itself).
fn inset_holds(original: &[Vec<P2>], inset: &[Vec<P2>]) -> bool {
    for (before, after) in original.iter().zip(inset) {
        let count = before.len();
        for index in 0..count {
            let next = (index + 1) % count;
            let (a, b, c, d) = (before[index], before[next], after[index], after[next]);
            if (b[0] - a[0]) * (d[0] - c[0]) + (b[1] - a[1]) * (d[1] - c[1]) <= 0.0 {
                return false;
            }
        }
        let (was, is) = (signed_area(before), signed_area(after));
        let kept = if was > 0.0 { is > 0.0 && is < was } else { is < 0.0 && is < was };
        if !kept {
            return false;
        }
    }
    let edges: Vec<(P2, P2)> = inset.iter().flat_map(|ring| (0..ring.len()).map(move |index| (ring[index], ring[(index + 1) % ring.len()]))).collect();
    for first in 0..edges.len() {
        for second in first + 1..edges.len() {
            if crosses(edges[first].0, edges[first].1, edges[second].0, edges[second].1) {
                return false;
            }
        }
    }
    true
}

/// The closed solid of one glyph, centred on z = 0 and `half` to each side, its edges bevelled. The front and back are cut from the
/// outlines moved in by the bevel width; the profile goes from the side wall (at the outline, `bevel.depth` in from the front or
/// back) to the face (the width in) in `segments` steps along a quarter ellipse, so it leaves the wall and meets the face
/// smoothly. A width that would push a thin stroke through itself is halved (and the depth with it, so the angle stays) until the
/// outlines hold; a glyph where none does has sharp edges. Holes are treated as the outlines they are, so they bevel too.
fn solid_glyph(contours: &[Vec<P2>], half: f32, bevel: Bevel) -> Solid {
    let oriented = orient(contours);
    let miter: Vec<Vec<P2>> = oriented.iter().map(|ring| miters(ring)).collect();
    let mut fitted = None;
    for attempt in 0..BEVEL_FIT_TRIES {
        let share = 0.5_f32.powi(attempt as i32);
        let candidate: Vec<Vec<P2>> = oriented.iter().zip(&miter).map(|(ring, m)| offset_ring(ring, m, bevel.width * share)).collect();
        if inset_holds(&oriented, &candidate) {
            fitted = Some((share, candidate));
            break;
        }
    }
    let (segments, depth, width, inset) = match fitted {
        Some((share, inset)) => (bevel.segments, bevel.depth * share, bevel.width * share, inset),
        None => (0, 0.0, 0.0, oriented.clone()),
    };
    let (points, cuts) = triangulate(&inset);
    let mut solid = Solid { vertices: Vec::new(), faces: Vec::new(), parts: Vec::new(), rim: Vec::new() };
    // The front face then the back face, from the inset outlines (a copy of the front, reversed, at the back).
    let front_base = 0;
    solid.vertices.extend(points.iter().map(|p| [p[0], p[1], half]));
    let back_base = solid.vertices.len();
    solid.vertices.extend(points.iter().map(|p| [p[0], p[1], -half]));
    for [a, b, c] in cuts {
        solid.add(vec![front_base + a, front_base + b, front_base + c], PART_FRONT);
        solid.add(vec![back_base + a, back_base + c, back_base + b], PART_BACK);
    }
    let mut first = 0;
    for (ring, m) in oriented.iter().zip(&miter) {
        let count = ring.len();
        // Ring i of the profile, at the front (z positive) and at the back: the last ring is the rim of the face, which the face
        // already has; the others get vertices of their own.
        let mut front: Vec<Vec<usize>> = Vec::new();
        let mut back: Vec<Vec<usize>> = Vec::new();
        for step in 0..=segments {
            if step == segments {
                front.push((0..count).map(|index| front_base + first + index).collect());
                back.push((0..count).map(|index| back_base + first + index).collect());
                continue;
            }
            let angle = step as f32 / segments as f32 * std::f32::consts::FRAC_PI_2;
            let d = width * (1.0 - angle.cos());
            let z = half - depth + depth * angle.sin();
            let moved = offset_ring(ring, m, d);
            let at = solid.vertices.len();
            solid.vertices.extend(moved.iter().map(|p| [p[0], p[1], z]));
            solid.vertices.extend(moved.iter().map(|p| [p[0], p[1], -z]));
            front.push((0..count).map(|index| at + index).collect());
            back.push((0..count).map(|index| at + count + index).collect());
        }
        for index in 0..count {
            let next = (index + 1) % count;
            // The side wall: along the outline between the front and back bevels (or the faces, with no bevel).
            solid.add(vec![front[0][index], back[0][index], back[0][next], front[0][next]], PART_SIDE);
            for step in 0..segments {
                solid.add(vec![front[step + 1][index], front[step][index], front[step][next], front[step + 1][next]], PART_BEVEL);
                solid.add(vec![back[step][index], back[step + 1][index], back[step + 1][next], back[step][next]], PART_BEVEL);
            }
            solid.rim.push((front[segments][index], front[segments][next]));
            solid.rim.push((back[segments][index], back[segments][next]));
        }
        first += count;
    }
    solid
}

fn assemble(lines: &[Line], props: &TextProps, steps: usize) -> (Mesh, bool) {
    let bevel = bevel_of(props);
    // An extruded text has a back and sides too: about three times the triangles of the flat one (counted as front triangles). A
    // bevelled one is counted in all its faces instead, as its bevel strips make the count differ from letter to letter.
    let limit = if bevel.is_none() && extruded(props) { TRIANGLE_LIMIT / 3 } else { TRIANGLE_LIMIT };
    let half = props.depth / 2.0;
    let block = lines.iter().map(|line| line.width).fold(0.0_f32, f32::max);
    let step = LAYOUT_PX * props.line_height;
    let middle = (lines.len().saturating_sub(1)) as f32 * step / 2.0 - MIDDLE * LAYOUT_PX;
    let k = props.size / LAYOUT_PX;
    let mut mesh = Mesh::new(Vec::new(), true);
    let mut triangles = 0_usize;
    let mut complete = true;
    'lines: for (index, line) in lines.iter().enumerate() {
        let shift = match props.align {
            TextAlign::Left | TextAlign::Justify => 0.0,
            TextAlign::Center => (block - line.width) / 2.0,
            TextAlign::Right => block - line.width,
        };
        let down = index as f32 * step;
        let map = |p: [f64; 2]| -> P2 { [(p[0] as f32 - line.left + shift - block / 2.0) * k, -(p[1] as f32 - line.baseline + down - middle) * k] };
        let first_vertex = mesh.vertices.len();
        for outline in &line.outlines {
            let contours = flatten(outline, &map, steps);
            if let Some(bevel) = bevel {
                let solid = solid_glyph(&contours, half, bevel);
                if triangles + solid.faces.len() > limit {
                    complete = false;
                    break 'lines;
                }
                triangles += solid.faces.len();
                let base = mesh.vertices.len();
                mesh.vertices.extend(solid.vertices);
                mesh.faces.extend(solid.faces.into_iter().map(|face| face.into_iter().map(|id| id + base).collect()));
                mesh.parts.extend(solid.parts);
                mesh.boundary.extend(solid.rim.into_iter().map(|(a, b)| ordered(a + base, b + base)));
                continue;
            }
            let (points, cuts) = triangulate(&contours);
            if triangles + cuts.len() > limit {
                complete = false;
                break 'lines;
            }
            triangles += cuts.len();
            let base = mesh.vertices.len();
            mesh.vertices.extend(points.iter().map(|p| [p[0], p[1], 0.0]));
            for [a, b, c] in cuts {
                mesh.faces.push(vec![base + a, base + b, base + c]);
            }
        }
        // A box round the line that only picking uses, so that a click in the hole of an O or between letters selects the text.
        if mesh.vertices.len() > first_vertex {
            let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
            for vertex in &mesh.vertices[first_vertex..] {
                for axis in 0..2 {
                    low[axis] = low[axis].min(vertex[axis]);
                    high[axis] = high[axis].max(vertex[axis]);
                }
            }
            let margin = PICK_MARGIN * props.size;
            let at = mesh.vertices.len();
            // On the front plane: an extruded text is picked there, and `extrude` below moves the flat one's box to it.
            let z = if bevel.is_some() { half } else { 0.0 };
            mesh.vertices.extend([[low[0] - margin, low[1] - margin, z], [high[0] + margin, low[1] - margin, z], [high[0] + margin, high[1] + margin, z], [low[0] - margin, high[1] + margin, z]]);
            mesh.pick.push(vec![at, at + 1, at + 2, at + 3]);
        }
    }
    if bevel.is_none() && extruded(props) {
        extrude(&mut mesh, props.depth);
    }
    if bevel.is_some() {
        // The bevelled letters are closed solids too (front, bevel, sides and back, all facing outwards).
        mesh.double_sided = false;
    }
    (mesh, complete)
}

/// The edges only one face has: the outlines of the letters (and of their holes).
fn boundary_edges(mesh: &Mesh) -> HashSet<(usize, usize)> {
    let mut counts: HashMap<(usize, usize), u32> = HashMap::new();
    for ids in &mesh.faces {
        for index in 0..ids.len() {
            let (a, b) = (ids[index], ids[(index + 1) % ids.len()]);
            *counts.entry(if a < b { (a, b) } else { (b, a) }).or_insert(0) += 1;
        }
    }
    counts.into_iter().filter(|(_, count)| *count == 1).map(|(edge, _)| edge).collect()
}

// ----------------------------------------------------------------------------- outlines to polygons

/// The closed polygons of one glyph outline, each point put through `map`, each curve cut into `steps` segments.
fn flatten(elements: &[PathEl], map: &dyn Fn([f64; 2]) -> P2, steps: usize) -> Vec<Vec<P2>> {
    let mut contours: Vec<Vec<P2>> = Vec::new();
    let mut current: Vec<P2> = Vec::new();
    let mut at = [0.0_f64; 2];
    for element in elements {
        match *element {
            PathEl::MoveTo(p) => {
                finish(&mut contours, &mut current);
                current.push(map(p));
                at = p;
            }
            PathEl::LineTo(p) => {
                current.push(map(p));
                at = p;
            }
            PathEl::QuadTo(c, p) => {
                for step in 1..=steps {
                    let t = step as f64 / steps as f64;
                    let u = 1.0 - t;
                    current.push(map([u * u * at[0] + 2.0 * u * t * c[0] + t * t * p[0], u * u * at[1] + 2.0 * u * t * c[1] + t * t * p[1]]));
                }
                at = p;
            }
            PathEl::CurveTo(a, b, p) => {
                for step in 1..=steps {
                    let t = step as f64 / steps as f64;
                    let u = 1.0 - t;
                    let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    current.push(map([w0 * at[0] + w1 * a[0] + w2 * b[0] + w3 * p[0], w0 * at[1] + w1 * a[1] + w2 * b[1] + w3 * p[1]]));
                }
                at = p;
            }
            PathEl::Close => finish(&mut contours, &mut current),
        }
    }
    finish(&mut contours, &mut current);
    contours
}

/// Closes `current`: repeated points and a last point equal to the first are dropped, and it is kept when three or more remain.
fn finish(contours: &mut Vec<Vec<P2>>, current: &mut Vec<P2>) {
    let mut points: Vec<P2> = std::mem::take(current);
    points.dedup();
    while points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    if points.len() >= 3 && points.iter().all(|p| p[0].is_finite() && p[1].is_finite()) {
        contours.push(points);
    }
}

// ----------------------------------------------------------------------------- triangulation

fn cross(o: P2, a: P2, b: P2) -> f32 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn signed_area(points: &[P2]) -> f32 {
    let mut sum = 0.0;
    for index in 0..points.len() {
        let (a, b) = (points[index], points[(index + 1) % points.len()]);
        sum += a[0] * b[1] - b[0] * a[1];
    }
    sum / 2.0
}

/// Whether `p` is inside the polygon `contour`.
fn contains(contour: &[P2], p: P2) -> bool {
    let mut inside = false;
    let mut previous = contour[contour.len() - 1];
    for current in contour {
        if (current[1] > p[1]) != (previous[1] > p[1]) && p[0] < (previous[0] - current[0]) * (p[1] - current[1]) / (previous[1] - current[1]) + current[0] {
            inside = !inside;
        }
        previous = *current;
    }
    inside
}

/// Cuts the polygons of one glyph into triangles. Returns the points (those of every contour in order) and the triangles as
/// indices into them, counter-clockwise (so facing +Z). Fonts wind the outer contours one way and the holes the other, so the
/// contours wound as the largest one are solid and the others are holes (the non-zero rule): a solid contour overlapping another
/// one, as in some fonts' composite glyphs, is cut on its own and the two together cover both, with no gap where they meet. A hole
/// belongs to the smallest solid contour round it.
pub(super) fn triangulate(contours: &[Vec<P2>]) -> (Vec<P2>, Vec<[usize; 3]>) {
    let mut points: Vec<P2> = Vec::new();
    let mut rings: Vec<Vec<usize>> = Vec::new();
    for contour in contours {
        let first = points.len();
        points.extend_from_slice(contour);
        rings.push((first..points.len()).collect());
    }
    let polygons: Vec<&[P2]> = contours.iter().map(Vec::as_slice).collect();
    let areas: Vec<f32> = polygons.iter().map(|polygon| signed_area(polygon)).collect();
    let lead = (0..areas.len()).max_by(|a, b| areas[*a].abs().total_cmp(&areas[*b].abs()));
    let lead_positive = lead.is_none_or(|index| areas[index] >= 0.0);
    let solid: Vec<bool> = areas.iter().map(|area| (*area >= 0.0) == lead_positive).collect();
    let mut triangles: Vec<[usize; 3]> = Vec::new();
    for outer in (0..polygons.len()).filter(|index| solid[*index]) {
        let mut ring = rings[outer].clone();
        if areas[outer] < 0.0 {
            ring.reverse();
        }
        // The holes whose smallest solid contour round them is this one.
        let mut holes: Vec<Vec<usize>> = Vec::new();
        for hole in (0..polygons.len()).filter(|index| !solid[*index]) {
            if !contains(polygons[outer], polygons[hole][0]) {
                continue;
            }
            let nearer = (0..polygons.len()).any(|other| other != outer && solid[other] && areas[other].abs() < areas[outer].abs() && contains(polygons[other], polygons[hole][0]));
            if nearer {
                continue;
            }
            let mut inner = rings[hole].clone();
            if areas[hole] > 0.0 {
                inner.reverse();
            }
            holes.push(inner);
        }
        let ring = join_holes(&points, ring, holes);
        ear_clip(&points, ring, &mut triangles);
    }
    triangles.retain(|[a, b, c]| cross(points[*a], points[*b], points[*c]).abs() > 1e-12);
    (points, triangles)
}

fn distance_squared(a: P2, b: P2) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

/// Whether the open segments `a`-`b` and `c`-`d` cross each other.
fn crosses(a: P2, b: P2, c: P2, d: P2) -> bool {
    let (d1, d2) = (cross(a, b, c), cross(a, b, d));
    let (d3, d4) = (cross(c, d, a), cross(c, d, b));
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

/// Whether the segment from `from` to `to` crosses no edge of `ring` (an edge that touches either end is not counted).
fn clear_of(points: &[P2], ring: &[usize], from: P2, to: P2) -> bool {
    (0..ring.len()).all(|index| {
        let (c, d) = (points[ring[index]], points[ring[(index + 1) % ring.len()]]);
        c == from || c == to || d == from || d == to || !crosses(from, to, c, d)
    })
}

/// Joins each hole to the outer ring by a bridge from its right-most point to the nearest ring point it can see, so that
/// the result is one ring that touches itself along the bridges. The holes are taken right-most first.
fn join_holes(points: &[P2], mut ring: Vec<usize>, mut holes: Vec<Vec<usize>>) -> Vec<usize> {
    let right = |hole: &Vec<usize>| hole.iter().map(|id| points[*id][0]).fold(f32::MIN, f32::max);
    holes.sort_by(|a, b| right(b).total_cmp(&right(a)));
    for (number, hole) in holes.iter().enumerate() {
        let Some(at) = (0..hole.len()).max_by(|a, b| points[hole[*a]][0].total_cmp(&points[hole[*b]][0])) else {
            continue;
        };
        let from = points[hole[at]];
        let mut order: Vec<usize> = (0..ring.len()).collect();
        order.sort_by(|a, b| distance_squared(points[ring[*a]], from).total_cmp(&distance_squared(points[ring[*b]], from)));
        let seen = order.iter().copied().find(|index| {
            let to = points[ring[*index]];
            clear_of(points, &ring, from, to) && clear_of(points, hole, from, to) && holes[number + 1..].iter().all(|later| clear_of(points, later, from, to))
        });
        let Some(index) = seen.or_else(|| order.first().copied()) else {
            continue;
        };
        let mut joined: Vec<usize> = ring[..=index].to_vec();
        joined.extend_from_slice(&hole[at..]);
        joined.extend_from_slice(&hole[..=at]);
        joined.extend_from_slice(&ring[index..]);
        ring = joined;
    }
    ring
}

/// Whether `p` is in the triangle `a`, `b`, `c` (counter-clockwise), its edges included.
fn in_triangle(a: P2, b: P2, c: P2, p: P2) -> bool {
    cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0
}

/// Cuts the counter-clockwise `ring` into triangles by cutting off ears: a corner that turns left whose triangle holds no
/// other point of the ring.
fn ear_clip(points: &[P2], mut ring: Vec<usize>, out: &mut Vec<[usize; 3]>) {
    let mut start = 0;
    let mut guard = ring.len() * ring.len() + 16;
    while ring.len() > 3 && guard > 0 {
        guard -= 1;
        let n = ring.len();
        let mut found = None;
        for step in 0..n {
            let at = (start + step) % n;
            let (a, b, c) = (ring[(at + n - 1) % n], ring[at], ring[(at + 1) % n]);
            let (pa, pb, pc) = (points[a], points[b], points[c]);
            if cross(pa, pb, pc) < 0.0 {
                continue;
            }
            let blocked = ring.iter().any(|other| {
                let p = points[*other];
                p != pa && p != pb && p != pc && in_triangle(pa, pb, pc, p)
            });
            if !blocked {
                found = Some(at);
                break;
            }
        }
        // With no ear (a ring that crosses itself), the first left turn is cut so that the work still ends.
        let at = found.or_else(|| (0..n).find(|at| cross(points[ring[(at + n - 1) % n]], points[ring[*at]], points[ring[(at + 1) % n]]) >= 0.0)).unwrap_or(0);
        out.push([ring[(at + n - 1) % n], ring[at], ring[(at + 1) % n]]);
        ring.remove(at);
        start = if at < ring.len() { at } else { 0 };
    }
    if ring.len() == 3 {
        out.push([ring[0], ring[1], ring[2]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area_of(points: &[P2], triangles: &[[usize; 3]]) -> f32 {
        triangles.iter().map(|[a, b, c]| cross(points[*a], points[*b], points[*c]) / 2.0).sum()
    }

    fn square(x: f32, y: f32, size: f32) -> Vec<P2> {
        vec![[x, y], [x + size, y], [x + size, y + size], [x, y + size]]
    }

    #[test]
    fn a_square_is_two_triangles_facing_forward() {
        let (points, triangles) = triangulate(&[square(0.0, 0.0, 2.0)]);
        assert_eq!(triangles.len(), 2);
        assert!((area_of(&points, &triangles) - 4.0).abs() < 1e-5);
        assert!(triangles.iter().all(|[a, b, c]| cross(points[*a], points[*b], points[*c]) > 0.0));
    }

    #[test]
    fn a_clockwise_square_is_turned_the_right_way_round() {
        let mut clockwise = square(0.0, 0.0, 2.0);
        clockwise.reverse();
        let (points, triangles) = triangulate(&[clockwise]);
        assert!((area_of(&points, &triangles) - 4.0).abs() < 1e-5);
    }

    #[test]
    fn a_hole_is_left_open() {
        let mut hole = square(0.5, 0.5, 1.0);
        hole.reverse();
        let (points, triangles) = triangulate(&[square(0.0, 0.0, 2.0), hole]);
        assert!((area_of(&points, &triangles) - 3.0).abs() < 1e-4, "area {}", area_of(&points, &triangles));
    }

    #[test]
    fn two_separate_squares_and_an_island_in_a_hole_are_all_filled() {
        // A 6 x 6 square with a 4 x 4 hole and a 2 x 2 square standing in the hole: 36 - 16 + 4.
        let island = square(2.0, 2.0, 2.0);
        let mut hole = square(1.0, 1.0, 4.0);
        hole.reverse();
        let (points, triangles) = triangulate(&[square(0.0, 0.0, 6.0), hole, island]);
        assert!((area_of(&points, &triangles) - 24.0).abs() < 1e-3, "area {}", area_of(&points, &triangles));
        let (points, triangles) = triangulate(&[square(0.0, 0.0, 1.0), square(3.0, 0.0, 1.0)]);
        assert_eq!(triangles.len(), 4);
        assert!((area_of(&points, &triangles) - 2.0).abs() < 1e-5);
    }

    #[test]
    fn a_concave_polygon_is_filled_exactly() {
        // An L shape of area 3.
        let l = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [1.0, 1.0], [1.0, 2.0], [0.0, 2.0]];
        let (points, triangles) = triangulate(&[l]);
        assert_eq!(triangles.len(), 4);
        assert!((area_of(&points, &triangles) - 3.0).abs() < 1e-5);
    }

    #[test]
    fn a_curve_is_cut_into_segments_and_a_closed_path_into_one_contour() {
        let path = [PathEl::MoveTo([0.0, 0.0]), PathEl::QuadTo([1.0, 2.0], [2.0, 0.0]), PathEl::Close];
        let contours = flatten(&path, &|p| [p[0] as f32, p[1] as f32], 6);
        assert_eq!(contours.len(), 1);
        assert_eq!(contours[0].len(), 6 + 1);
    }

    #[test]
    fn text_makes_a_flat_mesh_centred_on_the_origin() {
        let props = TextProps { text: "Hi".to_owned(), size: 1.0, align: TextAlign::Center, ..TextProps::default() };
        let mesh = mesh(&props);
        assert!(!mesh.faces.is_empty(), "bundled fonts are always there");
        assert!(mesh.vertices.iter().all(|v| v[2] == 0.0));
        let (low, high) = mesh.vertices.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v[0]), high.max(v[0])));
        assert!(low < 0.0 && high > 0.0 && (low + high).abs() < 0.5, "x runs {low} to {high}");
        assert!(!mesh.boundary.is_empty());
        assert!(mesh.double_sided);
    }

    #[test]
    fn right_alignment_puts_a_short_line_at_the_right_of_a_longer_one() {
        let make = |align| TextProps { text: "WWWWWW\ni".to_owned(), size: 1.0, align, ..TextProps::default() };
        let right_edge = |align| mesh(&make(align)).vertices.iter().map(|v| v[0]).fold(f32::MIN, f32::max);
        // The widest line sets the right edge either way; what moves is the short one.
        let low_of_short = |align| {
            let m = mesh(&make(align));
            m.vertices.iter().filter(|v| v[1] < 0.0).map(|v| v[0]).fold(f32::MAX, f32::min)
        };
        assert!(low_of_short(TextAlign::Right) > low_of_short(TextAlign::Left) + 0.5);
        assert!((right_edge(TextAlign::Left) - right_edge(TextAlign::Right)).abs() < 0.05);
    }

    #[test]
    fn the_size_scales_the_text() {
        let width = |size| {
            let m = mesh(&TextProps { text: "Hello".to_owned(), size, align: TextAlign::Center, ..TextProps::default() });
            m.vertices.iter().map(|v| v[0]).fold(f32::MIN, f32::max)
        };
        assert!((width(2.0) / width(1.0) - 2.0).abs() < 0.01);
    }

    #[test]
    fn overlapping_parts_of_one_glyph_leave_no_gap() {
        // Two squares wound the same way that overlap: both are solid, so each is cut whole and together they cover the union.
        let (points, triangles) = triangulate(&[square(0.0, 0.0, 2.0), square(1.0, 1.0, 2.0)]);
        assert_eq!(triangles.len(), 4);
        assert!(area_of(&points, &triangles) >= 7.0 - 1e-4, "area {}", area_of(&points, &triangles));
        // A square wholly inside a bigger one wound the same way is not a hole.
        let (points, triangles) = triangulate(&[square(0.0, 0.0, 4.0), square(1.0, 1.0, 1.0)]);
        assert!(area_of(&points, &triangles) >= 16.0 - 1e-4);
    }

    #[test]
    fn a_hole_of_one_part_is_closed_by_an_overlapping_part() {
        // A 4 x 4 square with a 1 x 1 hole, and another solid square over the hole: the hole is covered by it.
        let mut hole = square(1.0, 1.0, 1.0);
        hole.reverse();
        let (points, triangles) = triangulate(&[square(0.0, 0.0, 4.0), hole, square(0.5, 0.5, 2.0)]);
        assert!(area_of(&points, &triangles) > 16.0 - 1.0 + 4.0 - 1e-3);
    }

    #[test]
    fn a_line_height_and_tracking_move_the_lines_and_the_letters() {
        let height = |line_height| {
            let m = mesh(&TextProps { text: "H\nH".to_owned(), size: 1.0, line_height, ..TextProps::default() });
            m.vertices.iter().map(|v| v[1]).fold(f32::MIN, f32::max) - m.vertices.iter().map(|v| v[1]).fold(f32::MAX, f32::min)
        };
        assert!(height(2.0) > height(1.0) + 0.5);
        let width = |tracking| {
            let m = mesh(&TextProps { text: "HHHH".to_owned(), size: 1.0, tracking, ..TextProps::default() });
            m.vertices.iter().map(|v| v[0]).fold(f32::MIN, f32::max) - m.vertices.iter().map(|v| v[0]).fold(f32::MAX, f32::min)
        };
        assert!(width(500.0) > width(0.0) + 0.5);
    }

    #[test]
    fn justify_stretches_a_short_line_to_the_widest_one() {
        let make = |align| TextProps { text: "WWWWWWWW WWWW\na b\nlast".to_owned(), size: 1.0, align, ..TextProps::default() };
        // The second line's pick box (the boxes are in the order of the lines) is as wide as the line.
        let width_of_second = |align| {
            let m = mesh(&make(align));
            let ids = &m.pick[1];
            m.vertices[ids[1]][0] - m.vertices[ids[0]][0]
        };
        assert!(width_of_second(TextAlign::Justify) > width_of_second(TextAlign::Left) + 1.0);
    }

    #[test]
    fn tags_make_bold_and_italic_spans_and_are_not_drawn() {
        let mut state = (false, false);
        let (plain, spans) = parse_markup("a<b>bc</b>d<i>e", &mut state);
        assert_eq!(plain, "abcde");
        assert_eq!(spans, vec![(1, false, false), (2, true, false), (1, false, false), (1, false, true)]);
        assert_eq!(state, (false, true), "an open tag carries on to the next line");
        let (plain, _) = parse_markup("x</i>y", &mut state);
        assert_eq!(plain, "xy");
    }

    #[test]
    fn extruded_text_is_a_closed_solid_with_front_back_and_sides() {
        let m = mesh(&TextProps { text: "Hi".to_owned(), size: 1.0, depth: 0.4, ..TextProps::default() });
        assert!(!m.double_sided);
        let (low, high) = m.vertices.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v[2]), high.max(v[2])));
        assert!((high - 0.2).abs() < 1e-5 && (low + 0.2).abs() < 1e-5, "z runs {low} to {high}");
        let normal_z = |ids: &[usize]| cross([m.vertices[ids[0]][0], m.vertices[ids[0]][1]], [m.vertices[ids[1]][0], m.vertices[ids[1]][1]], [m.vertices[ids[2]][0], m.vertices[ids[2]][1]]);
        assert!(m.faces.iter().any(|f| f.len() == 3 && m.vertices[f[0]][2] > 0.0 && normal_z(f) > 0.0), "front faces face +Z");
        assert!(m.faces.iter().any(|f| f.len() == 3 && m.vertices[f[0]][2] < 0.0 && normal_z(f) < 0.0), "back faces face -Z");
        let sides = m.faces.iter().filter(|f| f.len() == 4).count();
        assert!(sides >= 8, "the letters have side walls ({sides})");
        assert!(!m.boundary.is_empty());
    }

    fn volume_of(m: &Mesh) -> f32 {
        // The divergence theorem on the faces (a fan of triangles from each face's first corner), in units cubed.
        m.faces
            .iter()
            .map(|face| {
                (1..face.len() - 1)
                    .map(|k| {
                        let (a, b, c) = (m.vertices[face[0]], m.vertices[face[k]], m.vertices[face[k + 1]]);
                        (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0
                    })
                    .sum::<f32>()
            })
            .sum()
    }

    #[test]
    fn a_bevel_cuts_the_edge_off_a_square_prism() {
        let contours = vec![square(0.0, 0.0, 1.0)];
        let bevel = Bevel { depth: 0.1, width: 0.1, segments: 1 };
        let solid = solid_glyph(&contours, 0.25, bevel);
        // 2 triangles front and back, 4 side walls, 4 bevel strips at the front and 4 at the back.
        assert_eq!(solid.faces.len(), 4 + 4 + 8);
        assert!(solid.vertices.iter().all(|v| v[2].abs() <= 0.25 + 1e-6), "nothing is deeper than the extrusion");
        // The front face shrinks by the width on every side: its corners are at 0.1 and 0.9.
        let front: Vec<[f32; 3]> = solid.vertices.iter().copied().filter(|v| (v[2] - 0.25).abs() < 1e-6).collect();
        assert!(front.iter().all(|v| v[0] >= 0.1 - 1e-5 && v[0] <= 0.9 + 1e-5 && v[1] >= 0.1 - 1e-5 && v[1] <= 0.9 + 1e-5));
        // The shape is a closed solid facing outwards (a wrong winding would give a negative or wrong volume): the middle 0.3 of the
        // prism is 1 x 1 and each end is a frustum going from 1 x 1 to 0.8 x 0.8 over 0.1.
        let m = Mesh { vertices: solid.vertices.clone(), faces: solid.faces.clone(), double_sided: false, boundary: Default::default(), pick: Vec::new(), parts: solid.parts.clone() };
        let volume = volume_of(&m);
        let expected = 0.3 + 2.0 * 0.1 * (1.0 - 0.2 + 0.04 / 3.0);
        assert!((volume - expected).abs() < 1e-3, "volume {volume}, expected {expected}");
    }

    #[test]
    fn more_segments_make_a_rounder_profile_with_more_faces_and_the_same_extent() {
        let contours = vec![square(0.0, 0.0, 1.0)];
        let few = solid_glyph(&contours, 0.25, Bevel { depth: 0.1, width: 0.1, segments: 1 });
        let many = solid_glyph(&contours, 0.25, Bevel { depth: 0.1, width: 0.1, segments: 6 });
        assert!(many.faces.len() > few.faces.len());
        let extent = |solid: &Solid| solid.vertices.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v[0]), high.max(v[0])));
        let (a, b) = (extent(&few), extent(&many));
        assert!((a.0 - b.0).abs() < 1e-5 && (a.1 - b.1).abs() < 1e-5);
    }

    #[test]
    fn a_hole_is_beveled_and_stays_open() {
        let mut hole = square(0.3, 0.3, 0.4);
        hole.reverse();
        let solid = solid_glyph(&[square(0.0, 0.0, 1.0), hole], 0.25, Bevel { depth: 0.05, width: 0.05, segments: 2 });
        let m = Mesh { vertices: solid.vertices, faces: solid.faces, double_sided: false, boundary: Default::default(), pick: Vec::new(), parts: solid.parts };
        // No face covers the middle of the hole.
        let covers = |p: P2| {
            m.faces.iter().filter(|face| m.vertices[face[0]][2] > 0.2 && face.len() == 3).any(|face| {
                let (a, b, c) = (m.vertices[face[0]], m.vertices[face[1]], m.vertices[face[2]]);
                in_triangle([a[0], a[1]], [b[0], b[1]], [c[0], c[1]], p)
            })
        };
        assert!(!covers([0.5, 0.5]) && covers([0.1, 0.1]));
        // The flat front face stops one width (0.05) short of the hole on every side: the hole is at 0.3 to 0.7.
        assert!(!covers([0.28, 0.5]) && covers([0.2, 0.5]), "the front face is cut back from the hole by the bevel");
        // The solid (outer square less the hole) has a positive volume, so the hole's walls face into the hole.
        assert!(volume_of(&m) > 0.0 && volume_of(&m) < 0.5 * (1.0 - 0.16));
    }

    #[test]
    fn a_stroke_too_thin_for_the_width_is_narrowed_instead_of_folding_over() {
        // A bar 0.04 thick cannot be moved in 0.1 from both sides.
        let bar = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 0.04], [0.0, 0.04]];
        let solid = solid_glyph(&[bar], 0.25, Bevel { depth: 0.1, width: 0.1, segments: 2 });
        let front: Vec<[f32; 3]> = solid.vertices.iter().copied().filter(|v| (v[2] - 0.25).abs() < 1e-6).collect();
        assert!(!front.is_empty());
        let (low, high) = front.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v[1]), high.max(v[1])));
        assert!(low >= 0.0 && high <= 0.04 && low < high, "the front face runs {low} to {high} across the bar");
    }

    #[test]
    fn bevel_is_held_to_half_the_depth_and_needs_an_extrusion() {
        let props = TextProps { depth: 0.2, bevel_depth: 1.0, bevel_width: 0.05, ..TextProps::default() };
        let bevel = bevel_of(&props).expect("a bevel");
        assert!(bevel.depth <= 0.1 && bevel.depth > 0.05);
        assert!(bevel_of(&TextProps { depth: 0.0, ..props.clone() }).is_none(), "a flat text has none");
        assert!(bevel_of(&TextProps { bevel_depth: 0.0, ..props.clone() }).is_none());
        assert!(bevel_of(&TextProps { bevel_width: 0.0, ..props }).is_none());
    }

    #[test]
    fn bevelled_text_keeps_its_depth_letters_and_holes_and_updates_with_the_settings() {
        let make = |bevel_depth, bevel_segments| TextProps { text: "O".to_owned(), size: 1.0, depth: 0.4, bevel_depth, bevel_width: 0.02, bevel_segments, ..TextProps::default() };
        let sharp = mesh(&make(0.0, 3));
        let bevelled = mesh(&make(0.05, 3));
        let smoother = mesh(&make(0.05, 6));
        let z = |m: &Mesh| m.vertices.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v[2]), high.max(v[2])));
        assert!((z(&bevelled).1 - 0.2).abs() < 1e-5 && (z(&bevelled).0 + 0.2).abs() < 1e-5, "the extrusion depth is kept");
        assert!(bevelled.faces.len() > sharp.faces.len() && smoother.faces.len() > bevelled.faces.len(), "the settings change the mesh");
        let extent = |m: &Mesh| m.vertices.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v[0]), high.max(v[0])));
        let (a, b) = (extent(&sharp), extent(&bevelled));
        assert!((a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05, "the outline of the letter is where it was");
        // The O's hole is still open at the centre of the front face.
        let covers = |m: &Mesh, p: P2| m.faces.iter().filter(|face| face.len() == 3 && m.vertices[face[0]][2] > 0.19).any(|face| {
            let (a, b, c) = (m.vertices[face[0]], m.vertices[face[1]], m.vertices[face[2]]);
            in_triangle([a[0], a[1]], [b[0], b[1]], [c[0], c[1]], p)
        });
        assert!(!covers(&bevelled, [0.0, 0.0]));
    }

    #[test]
    fn depth_below_the_flat_threshold_keeps_the_flat_double_sided_mesh() {
        let m = mesh(&TextProps { text: "Hi".to_owned(), size: 1.0, depth: 0.0, ..TextProps::default() });
        assert!(m.double_sided && m.vertices.iter().all(|v| v[2] == 0.0));
    }

    #[test]
    fn a_click_between_letters_can_pick_the_text() {
        let m = mesh(&TextProps { text: "I I".to_owned(), size: 1.0, ..TextProps::default() });
        assert_eq!(m.pick.len(), 1);
        assert!(m.pick[0].iter().all(|id| *id < m.vertices.len()));
    }

    #[test]
    fn faces_know_their_part_for_a_flat_an_extruded_and_a_bevelled_text() {
        let flat = mesh(&TextProps { text: "Hi".to_owned(), size: 1.0, ..TextProps::default() });
        assert!(flat.parts.is_empty(), "a flat text is all front");
        assert_eq!(flat.part_of(0), PART_FRONT);
        let solid = mesh(&TextProps { text: "Hi".to_owned(), size: 1.0, depth: 0.4, ..TextProps::default() });
        assert_eq!(solid.parts.len(), solid.faces.len());
        let count = |m: &Mesh, part: usize| m.parts.iter().filter(|p| usize::from(**p) == part).count();
        assert_eq!(count(&solid, PART_FRONT), count(&solid, PART_BACK), "the back is a copy of the front");
        assert!(count(&solid, PART_SIDE) > 0 && count(&solid, PART_BEVEL) == 0);
        let bevelled = mesh(&TextProps { text: "Hi".to_owned(), size: 1.0, depth: 0.4, bevel_depth: 0.05, bevel_width: 0.02, bevel_segments: 2, ..TextProps::default() });
        assert_eq!(bevelled.parts.len(), bevelled.faces.len());
        assert!(count(&bevelled, PART_BEVEL) > 0 && count(&bevelled, PART_SIDE) > 0 && count(&bevelled, PART_FRONT) == count(&bevelled, PART_BACK));
        // Front faces are at the front (+Z) and back faces at the back, as the materials are assigned by part.
        assert!(bevelled.faces.iter().enumerate().filter(|(i, _)| bevelled.part_of(*i) == PART_FRONT).all(|(_, f)| bevelled.vertices[f[0]][2] > 0.0));
        assert!(bevelled.faces.iter().enumerate().filter(|(i, _)| bevelled.part_of(*i) == PART_BACK).all(|(_, f)| bevelled.vertices[f[0]][2] < 0.0));
    }
}
