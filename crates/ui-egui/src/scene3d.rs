//! Motion's 3D scene and viewport (Stage 3B, steps 1 to 4A).
//!
//! The scene is a list of real objects (a primitive, a transform, a colour, visibility) and an orbit camera. The
//! viewport is the application's own central canvas area: [`crate::canvas::document_area`] hands its room to
//! [`show`] while the Motion workspace is current, and to nothing of this module in any other workspace, so Graphics
//! and Luigi Art never reach it. The scene is drawn with egui's painter (a perspective projection, back-face
//! culling and a painter's-order sort), so the application's renderer and GPU canvas are left alone.
//!
//! Left-drag orbits, middle-drag, right-drag or Shift+left-drag pans, the wheel zooms, a double click resets the view.
//! A click selects the object under the pointer (a ray through the click against the object's faces), a click on
//! empty space selects nothing. Step 2 adds six primitives (cube, sphere, cylinder, cone, plane, torus), the Add Object
//! menu over the viewport, and the scene operations the Hierarchy & Scene panel runs (select, rename, show/hide, delete).
//! Step 3A adds the Move tool: the Move button over the viewport turns it on, and the selected object then carries an X, a
//! Y and a Z arrow. Dragging an arrow moves the object along that axis only, and the object's real position (the one the
//! Hierarchy & Scene panel shows and edits) follows. Step 3B adds the Rotate tool beside it (the two are never on
//! together): the selected object carries an X, a Y and a Z ring, and dragging a ring turns the object about that
//! scene axis, its real rotation values following. Step 3C adds the Scale tool, a third one of the set: the selected
//! object carries an X, a Y and a Z handle along its own axes, and dragging one stretches the object along that axis
//! alone, its real scale values following. Step 3D makes every finished drag of the three tools one step of Edit › Undo
//! and Redo (see [`history_step`]): the scene keeps the steps and the application's own Undo and Redo commands run them
//! while Motion is current, as they run a Pen draft's, and fall through to the document's History when the scene has none.
//! Stage 4A adds materials to the scene: a list of named materials (a colour, a metallic and a roughness value), the
//! one an object is assigned, and the shading that draws them (a diffuse term and a highlight, in [`shade`]). The
//! 3D Materials & Textures panel edits them and draws their preview with the same shading. No image textures yet.
//! Stage 4B adds an opacity to a material (a translucent object is drawn with its far side showing through). Material
//! changes are steps of the same Undo and Redo as the transform drags (a slider drag is one step), and the scene (objects,
//! materials, assignments, selection and camera) is kept in the egui memory the application saves between sessions, to
//! come back at the next launch (see [`remember`]; the Undo history does not).
//! Stage 4C adds image textures: PNG and JPEG images are imported into a texture library in the scene (see
//! [`decode_texture`]), a material can have one with a scale, offset and rotation of its own, and the faces of every
//! object that has the material are drawn with the image, still lit and tinted by the material's colour, metallic,
//! roughness and opacity. Texture coordinates come from the shape ([`face_uvs`]). Importing, deleting and assigning a
//! texture and editing its coordinates are steps of the same Undo and Redo, and the library is kept with the scene (see
//! [`remember`]).
//! Stage 5D adds shadows and environment reflections to the same painter-based drawing (no second renderer): the scene's
//! lights throw shadows on the ground plane (an object's lit faces carried along the light's rays to the ground, see
//! [`ground_shadows`]) and on the objects (a ray from each face towards each light against every object's triangles, see
//! [`ShadowWorld`]), with an intensity and a softness; and a metallic or smooth surface reflects the background and ground
//! colours and, when one is met first along the mirror direction, another object (see [`reflected_in`]) with an intensity. The settings
//! are part of [`Environment`], so they are live and saved, and they are steps of Undo and Redo (a slider drag is one step), as
//! are the per-light and per-object shadow switches (see [`FlagTarget`]). The default sun can cast shadows too (see
//! [`Environment::sun_shadows`]), and a big face is drawn in cells so a shadow's shape shows across it.
//! Stage 6A adds a real 3D text object (`Primitive::Text`, see [`TextProps`]): its text, font, alignment and size are kept on the
//! object, its mesh is cut from the font's glyph outlines (see `text3d`), and it is selected, moved, rotated, scaled, given
//! materials, shaded, shadowed and saved like every other object. Stage 6B adds an extrusion depth ([`TextProps::depth`]): above 0 the mesh is a closed solid (front, back and sides); 0 is the flat Stage 6A text.
//! Stage 6C adds a bevel to the extruded text. Stage 6D lets the front, back, side walls and bevel of a text each have their own material ([`TextProps::front_material`] and the
//! three after it; the mesh tags each face with its part, see `Mesh::parts`) and adds quick text edits to the Properties panel.

use std::collections::HashMap;
use std::sync::Arc;

mod anim;
pub(crate) mod project;
mod render;
mod schedule;
mod text3d;

pub(crate) use anim::{Animation, DURATION_MAX, DURATION_MIN, Interp, KeyRef, Target, light_supports};

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2};

use crate::LabsGraphicsApp;

type V3 = [f32; 3];

/// The id of the Motion workspace, as `workspace_ui` stores it.
const MOTION: &str = "motion";

/// Whether the Motion workspace is the current one: the only workspace the 3D viewport shows in.
pub(crate) fn active(app: &LabsGraphicsApp) -> bool {
    app.workspaces.set.current == MOTION
}

// ----------------------------------------------------------------------------- scene

/// The shapes an object can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Primitive {
    Cube,
    Sphere,
    Cylinder,
    Cone,
    Plane,
    Torus,
    /// Stage 6A: 3D text (its content and font are in the object's [`TextProps`]).
    Text,
}

impl Primitive {
    /// Every shape, in the order the Add Object menu lists them.
    pub(crate) const ALL: [Primitive; 7] = [Self::Cube, Self::Sphere, Self::Cylinder, Self::Cone, Self::Plane, Self::Torus, Self::Text];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Cube => "Cube",
            Self::Sphere => "Sphere",
            Self::Cylinder => "Cylinder",
            Self::Cone => "Cone",
            Self::Plane => "Plane",
            Self::Torus => "Torus",
            Self::Text => "Text",
        }
    }

    /// The height of the shape's centre above the ground when it stands on it.
    fn rest_height(self) -> f32 {
        match self {
            Self::Cube | Self::Sphere | Self::Cylinder | Self::Cone => 0.5,
            Self::Plane => 0.0,
            Self::Torus => TORUS_MINOR,
            Self::Text => 0.3,
        }
    }

    fn color(self) -> [u8; 3] {
        match self {
            Self::Cube => [176, 184, 196],
            Self::Sphere => [214, 142, 124],
            Self::Cylinder => [132, 176, 210],
            Self::Cone => [222, 190, 110],
            Self::Plane => [150, 176, 150],
            Self::Torus => [170, 144, 202],
            Self::Text => [236, 236, 240],
        }
    }
}

/// One object of the scene. The transform is in scene units and degrees (rotation about X, then Y, then Z). The `id`
/// is given once, never changes and is never given to another object, even after a delete.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Object3d {
    pub id: u64,
    pub name: String,
    pub primitive: Primitive,
    pub position: V3,
    pub rotation: V3,
    pub scale: V3,
    pub visible: bool,
    pub color: [u8; 3],
    /// The material the object is assigned (its id); none draws the object in its own `color`.
    pub material: Option<u64>,
    /// Whether the object throws shadows, and whether the shadows of others fall on it (both on unless saved off).
    #[serde(default = "yes")]
    pub casts_shadow: bool,
    #[serde(default = "yes")]
    pub receives_shadow: bool,
    /// The text of a 3D text object (`Primitive::Text`); none for every other shape.
    #[serde(default)]
    pub text: Option<TextProps>,
}

// ----------------------------------------------------------------------------- 3D text (Stage 6A)

/// The most characters, and lines, a 3D text keeps.
pub(crate) const TEXT_LIMIT: usize = 200;
pub(crate) const TEXT_LINES_MAX: usize = 12;
/// The range of a 3D text's size: the height of its em in scene units.
pub(crate) const TEXT_SIZE_MIN: f32 = 0.05;
pub(crate) const TEXT_SIZE_MAX: f32 = 10.0;
const TEXT_FONT_LIMIT: usize = 128;
/// The range of the distance between baselines (in ems) and of the letter spacing (in 1/1000 em) of a 3D text.
pub(crate) const TEXT_LINE_HEIGHT_MIN: f32 = 0.5;
pub(crate) const TEXT_LINE_HEIGHT_MAX: f32 = 3.0;
pub(crate) const TEXT_TRACKING_MIN: f32 = -200.0;
pub(crate) const TEXT_TRACKING_MAX: f32 = 1000.0;
/// The range of a 3D text's extrusion depth, in scene units. Below `TEXT_DEPTH_FLAT` the text is flat (one double-sided layer).
pub(crate) const TEXT_DEPTH_MAX: f32 = 5.0;
pub(crate) const TEXT_DEPTH_FLAT: f32 = 0.005;
/// Stage 6C: the range of a 3D text's bevel (scene units for the depth along Z and the width across the face) and of the number of
/// segments its profile is cut into. A bevel needs both a depth and a width of at least `TEXT_BEVEL_FLAT` and an extrusion depth.
pub(crate) const TEXT_BEVEL_DEPTH_MAX: f32 = 1.0;
pub(crate) const TEXT_BEVEL_WIDTH_MAX: f32 = 1.0;
pub(crate) const TEXT_BEVEL_FLAT: f32 = 0.002;
pub(crate) const TEXT_BEVEL_SEGMENTS_MIN: u32 = 1;
pub(crate) const TEXT_BEVEL_SEGMENTS_MAX: u32 = 8;

/// How the lines of a 3D text sit against each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
    /// Every line but the last is stretched to the width of the widest line (the last one is left aligned).
    Justify,
}

impl TextAlign {
    pub(crate) const ALL: [TextAlign; 4] = [Self::Left, Self::Center, Self::Right, Self::Justify];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Center => "Center",
            Self::Right => "Right",
            Self::Justify => "Justify",
        }
    }
}

fn text_size() -> f32 {
    0.5
}

fn text_line_height() -> f32 {
    1.2
}

fn text_bevel_width() -> f32 {
    0.03
}

fn text_bevel_segments() -> u32 {
    3
}

/// What makes a 3D text: its content (lines are split by a newline), the font family (empty: the default family), the alignment
/// of its lines and its size (the height of the em, in scene units).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TextProps {
    pub text: String,
    #[serde(default)]
    pub font: String,
    #[serde(default = "text_size")]
    pub size: f32,
    #[serde(default)]
    pub align: TextAlign,
    /// The distance between baselines, in ems.
    #[serde(default = "text_line_height")]
    pub line_height: f32,
    /// The letter spacing, in 1/1000 em (negative: tighter).
    #[serde(default)]
    pub tracking: f32,
    /// The whole text in a bold weight, and in italics, where the font has them.
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    /// Stage 6B: how far the text is extruded along Z, in scene units (centred on the object's origin). 0 is flat, as in Stage 6A.
    #[serde(default)]
    pub depth: f32,
    /// Stage 6C: how far down the sides the bevel reaches along Z, in scene units. 0 is no bevel (sharp edges, as in Stage 6B). It is
    /// held to half the extrusion depth when the mesh is built, so the front and back bevels never cross.
    #[serde(default)]
    pub bevel_depth: f32,
    /// Stage 6C: how far in from the letter's outline the bevel reaches across the front and back faces, in scene units. A bevel
    /// that would overlap itself on a thin stroke is narrowed there when the mesh is built.
    #[serde(default = "text_bevel_width")]
    pub bevel_width: f32,
    /// Stage 6C: how many flat steps the bevel's profile has: 1 is a straight chamfer, more make it a rounder edge.
    #[serde(default = "text_bevel_segments")]
    pub bevel_segments: u32,
    /// Stage 6D: the material (its id) of the text's front face, back face, side walls and bevel. None: the part uses the object's own
    /// material (or its colour), as in Stage 6C. An id the library no longer has is treated as none, so undoing a material's deletion
    /// brings the assignment back. A flat text has only the front, and shows the back material from behind.
    #[serde(default)]
    pub front_material: Option<u64>,
    #[serde(default)]
    pub back_material: Option<u64>,
    #[serde(default)]
    pub side_material: Option<u64>,
    #[serde(default)]
    pub bevel_material: Option<u64>,
}

impl Default for TextProps {
    fn default() -> Self {
        Self { text: "Text".to_owned(), font: String::new(), size: text_size(), align: TextAlign::Center, line_height: text_line_height(), tracking: 0.0, bold: false, italic: false, depth: 0.0, bevel_depth: 0.0, bevel_width: text_bevel_width(), bevel_segments: text_bevel_segments(), front_material: None, back_material: None, side_material: None, bevel_material: None }
    }
}

impl TextProps {
    /// The settings held within their limits (the size in its range, the text and the font name cut to length, control
    /// characters other than the newline dropped); none for a size that is not a number.
    pub(crate) fn checked(mut self) -> Option<Self> {
        if !self.size.is_finite() || !self.line_height.is_finite() || !self.tracking.is_finite() || !self.depth.is_finite() || !self.bevel_depth.is_finite() || !self.bevel_width.is_finite() {
            return None;
        }
        self.size = self.size.clamp(TEXT_SIZE_MIN, TEXT_SIZE_MAX);
        self.line_height = self.line_height.clamp(TEXT_LINE_HEIGHT_MIN, TEXT_LINE_HEIGHT_MAX);
        self.tracking = self.tracking.clamp(TEXT_TRACKING_MIN, TEXT_TRACKING_MAX);
        self.depth = self.depth.clamp(0.0, TEXT_DEPTH_MAX);
        self.bevel_depth = self.bevel_depth.clamp(0.0, TEXT_BEVEL_DEPTH_MAX);
        self.bevel_width = self.bevel_width.clamp(0.0, TEXT_BEVEL_WIDTH_MAX);
        self.bevel_segments = self.bevel_segments.clamp(TEXT_BEVEL_SEGMENTS_MIN, TEXT_BEVEL_SEGMENTS_MAX);
        self.text = self.text.chars().filter(|c| *c == '\n' || !c.is_control()).take(TEXT_LIMIT).collect();
        self.font = self.font.chars().filter(|c| !c.is_control()).take(TEXT_FONT_LIMIT).collect();
        Some(self)
    }

    /// Stage 6D: the part materials that are in `known` (a sorted list of the library's ids); one that is not becomes none. Used when a
    /// scene is read, so a damaged or edited file cannot point at a material that does not exist.
    pub(crate) fn keep_materials(mut self, known: &[u64]) -> Self {
        let keep = |id: Option<u64>| id.filter(|id| known.binary_search(id).is_ok());
        self.front_material = keep(self.front_material);
        self.back_material = keep(self.back_material);
        self.side_material = keep(self.side_material);
        self.bevel_material = keep(self.bevel_material);
        self
    }

    /// The material of the part `part` (one of the `PART_*` numbers).
    pub(crate) fn part_material(&self, part: usize) -> Option<u64> {
        match part {
            PART_FRONT => self.front_material,
            PART_BACK => self.back_material,
            PART_SIDE => self.side_material,
            _ => self.bevel_material,
        }
    }

    /// Stage 6D: the same material (or none) on all four parts.
    pub(crate) fn set_all_materials(&mut self, material: Option<u64>) {
        self.front_material = material;
        self.back_material = material;
        self.side_material = material;
        self.bevel_material = material;
    }

    /// Stage 6D: the text in upper case, lower case or with every word capitalised; the `<b>` and `<i>` tags are left as they are.
    pub(crate) fn recased(&self, case: TextCase) -> String {
        let mut out = String::with_capacity(self.text.len());
        let (mut tag, mut word_start) = (false, true);
        for c in self.text.chars() {
            match c {
                '<' => {
                    tag = true;
                    out.push(c);
                }
                '>' if tag => {
                    tag = false;
                    out.push(c);
                }
                _ if tag => out.push(c),
                _ => {
                    match case {
                        TextCase::Upper => out.extend(c.to_uppercase()),
                        TextCase::Lower => out.extend(c.to_lowercase()),
                        TextCase::Title if word_start => out.extend(c.to_uppercase()),
                        TextCase::Title => out.extend(c.to_lowercase()),
                    }
                    word_start = c.is_whitespace();
                }
            }
        }
        out
    }
}

/// Stage 6D: how the text's letters are cased by the Properties buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextCase {
    Upper,
    Lower,
    Title,
}

/// Stage 6D: the parts of a 3D text's mesh a face belongs to. A mesh of any other shape has every face in `PART_FRONT`.
pub(crate) const PART_FRONT: usize = 0;
pub(crate) const PART_BACK: usize = 1;
pub(crate) const PART_SIDE: usize = 2;
pub(crate) const PART_BEVEL: usize = 3;

/// Which of an object's three transform values a step of the history changed: the Move tool's position, the Rotate
/// tool's rotation or the Scale tool's scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Channel {
    Position,
    Rotation,
    Scale,
    /// Stage 7C: a camera's focal length (only the animation uses it; the transform tools never do). Its value is the X of the V3.
    Focal,
    /// Stage 7D: a light's colour (red, green, blue as 0 to 255), intensity, range and spot angle (only the animation uses them). The single
    /// values are the X of the V3.
    Color,
    Intensity,
    Range,
    SpotAngle,
}

/// One step of the history. A `Transform` is a finished drag of a transform tool, the object's value before it and
/// after it; only the one value is held, so undoing a move leaves a rotation typed in Properties since as it is.
/// `Materials` is a change to the materials or the texture library (made, renamed, edited, deleted, assigned, a texture
/// imported, deleted or given): the materials, the textures and the assignments before it and after it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Change {
    Transform { id: u64, channel: Channel, before: V3, after: V3 },
    Materials { kind: MaterialEdit, before: MaterialState, after: MaterialState },
    /// The scene's environment (background, ground, shadows, reflections) before and after a change; a slider drag is one step.
    Environment { before: Environment, after: Environment },
    /// A shadow switch of a light or an object, before and after.
    Flag { target: FlagTarget, before: bool, after: bool },
    /// The settings of a 3D text object before and after a change (typing or a size drag joins the step before it).
    Text { id: u64, before: TextProps, after: TextProps },
    /// Stage 7A: the animation's tracks (every keyframe) before and after a keyframe was added or deleted.
    Keys { before: Vec<anim::Track>, after: Vec<anim::Track> },
}

/// Which shadow switch a `Change::Flag` is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FlagTarget {
    LightCasts(u64),
    ObjectCasts(u64),
    ObjectReceives(u64),
}

impl Change {
    /// Whether this step is about the object `id`, so that it goes with the object when that is deleted.
    fn is_about_object(&self, id: u64) -> bool {
        match self {
            Self::Transform { id: own, .. } => *own == id,
            Self::Flag { target: FlagTarget::ObjectCasts(own) | FlagTarget::ObjectReceives(own), .. } => *own == id,
            Self::Text { id: own, .. } => *own == id,
            _ => false,
        }
    }
}

/// What a step of the materials history is, so that the many values one slider drag or one typed name goes through
/// become one step: a change of the same kind, while the run is open, joins the step before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MaterialEdit {
    /// Made, deleted or assigned: always a step of its own.
    Other,
    /// The values of the material `id` (colour, metallic, roughness, opacity).
    Values(u64),
    /// The name of the material `id`.
    Name(u64),
    /// The texture coordinates (scale, offset, rotation) of the material `id`.
    Uv(u64),
    /// The name of the texture `id`.
    TextureName(u64),
    /// The environment settings: one slider drag or click is one step.
    Environment,
    /// The settings of the 3D text `id`.
    Text(u64),
}

/// The scene's materials and which material each object has: what a step of the materials history puts back.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MaterialState {
    materials: Vec<Material>,
    assigned: Vec<(u64, Option<u64>)>,
    selected_material: Option<u64>,
    textures: Vec<TextureAsset>,
    selected_texture: Option<u64>,
}

/// How many steps the history keeps; the oldest go first.
const HISTORY_LIMIT: usize = 200;

/// The longest name a material can have.
const MATERIAL_NAME_LIMIT: usize = 64;

/// A material: how a surface looks. `color` is the base colour, `metallic` (0 to 1) how much the surface is a metal
/// (darker where it is lit evenly, with a highlight in its own colour) and `roughness` (0 to 1) how spread the highlight
/// is (1 has none). `opacity` (0 to 1) is how much of the surface shows: 1 is solid, less lets what is behind the
/// object show through, 0 is invisible. The `id` is given once, never changes and is never given to another material,
/// even after a delete.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Material {
    pub id: u64,
    pub name: String,
    pub color: [u8; 3],
    pub metallic: f32,
    pub roughness: f32,
    #[serde(default = "solid")]
    pub opacity: f32,
    /// The texture (its id) the material shows over its colour; none is a plain colour.
    #[serde(default)]
    pub texture: Option<u64>,
    /// How the texture sits on the surface (see [`UvProps`]).
    #[serde(default = "unit_pair")]
    pub uv_scale: [f32; 2],
    #[serde(default)]
    pub uv_offset: [f32; 2],
    #[serde(default)]
    pub uv_rotation: f32,
}

fn solid() -> f32 {
    1.0
}

/// The default of a shadow switch that is on unless it was saved off.
fn yes() -> bool {
    true
}

fn unit_pair() -> [f32; 2] {
    [1.0; 2]
}

impl Material {
    /// The name the lists show: an empty name shows as this.
    pub(crate) fn label(&self) -> &str {
        if self.name.is_empty() { "Untitled Material" } else { self.name.as_str() }
    }

    fn surface(&self) -> Surface {
        let texture = self.texture.map(|id| TexRef { id, scale: self.uv_scale, offset: self.uv_offset, rotation: self.uv_rotation });
        Surface { color: self.color, metallic: self.metallic, roughness: self.roughness, opacity: self.opacity, texture }
    }

    /// The material's texture coordinate settings.
    pub(crate) fn uv(&self) -> UvProps {
        UvProps { scale: self.uv_scale, offset: self.uv_offset, rotation: self.uv_rotation }
    }
}

/// The values of a material that the editor changes together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MaterialProps {
    pub color: [u8; 3],
    pub metallic: f32,
    pub roughness: f32,
    pub opacity: f32,
}

/// What the shading needs of a surface: an object's material, or, with none, the object's own colour (no highlight).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Surface {
    color: [u8; 3],
    metallic: f32,
    roughness: f32,
    opacity: f32,
    texture: Option<TexRef>,
}

/// The texture a surface shows and how it sits on it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TexRef {
    id: u64,
    scale: [f32; 2],
    offset: [f32; 2],
    rotation: f32,
}

impl Surface {
    fn plain(color: [u8; 3]) -> Self {
        Self { color, metallic: 0.0, roughness: 1.0, opacity: 1.0, texture: None }
    }
}

/// An orbit camera: it looks at `target` from `distance` away, at `yaw` around the vertical and `pitch` above the ground.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: V3,
}

impl Default for Camera {
    fn default() -> Self {
        Self { yaw: 0.6, pitch: 0.45, distance: 7.0, target: [0.0, 0.5, 0.0] }
    }
}

impl Camera {
    fn eye(&self) -> V3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        add(self.target, scale(self.distance, [cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw]))
    }
}

/// How a scene camera projects: Perspective (things shrink with distance, the focal length sets the field of view) or
/// Orthographic (no shrinking: the size sets how many scene units fit the height of the frame).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum CameraMode {
    Perspective,
    Orthographic,
}

impl CameraMode {
    pub(crate) const ALL: [CameraMode; 2] = [Self::Perspective, Self::Orthographic];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Perspective => "Perspective",
            Self::Orthographic => "Orthographic",
        }
    }
}

/// A camera of the scene, to look through (the viewport's own orbit [`Camera`] is the scene view and is not one of these).
/// It looks along straight ahead (negative Z) turned by `rotation` (degrees, about X, then Y, then Z) from `position`.
/// A Perspective camera has a `focal_length` in millimetres (on a 24 mm tall frame, so 35 mm is a 54 degree view);
/// an Orthographic camera has an `ortho_size`, the height of the frame in scene units. Frames are 16:9. The `id` is
/// given once and never given to another camera.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct SceneCamera {
    pub id: u64,
    pub name: String,
    pub mode: CameraMode,
    pub position: V3,
    pub rotation: V3,
    pub focal_length: f32,
    pub ortho_size: f32,
}

impl SceneCamera {
    /// The name the lists show: an empty name shows as "Camera".
    pub(crate) fn label(&self) -> &str {
        if self.name.is_empty() { "Camera" } else { self.name.as_str() }
    }

    /// The values the Camera controls edit together.
    pub(crate) fn props(&self) -> CameraProps {
        CameraProps { position: self.position, rotation: self.rotation, focal_length: self.focal_length, ortho_size: self.ortho_size }
    }
}

/// The values of a camera that the editor changes together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CameraProps {
    pub position: V3,
    pub rotation: V3,
    pub focal_length: f32,
    pub ortho_size: f32,
}

/// The height of the camera's frame for focal lengths, in millimetres.
const SENSOR_HEIGHT: f32 = 24.0;
/// The shortest and longest focal length, in millimetres.
pub(crate) const FOCAL_MIN: f32 = 10.0;
pub(crate) const FOCAL_MAX: f32 = 300.0;
/// The smallest and largest frame height of an Orthographic camera, in scene units.
pub(crate) const ORTHO_SIZE_MIN: f32 = 0.5;
pub(crate) const ORTHO_SIZE_MAX: f32 = 200.0;
/// The most cameras a scene holds.
pub(crate) const CAMERA_LIMIT: usize = 16;
const CAMERA_NAME_LIMIT: usize = 64;
/// How near (in pixels) a click has to be to a camera's marker in the viewport to select the camera.
const CAMERA_GRAB: f32 = 12.0;

/// Holds a camera's numbers within their limits; false when one is not a number.
fn sanitize_camera(camera: &mut SceneCamera) -> bool {
    let values = [camera.position[0], camera.position[1], camera.position[2], camera.rotation[0], camera.rotation[1], camera.rotation[2], camera.focal_length, camera.ortho_size];
    if !values.iter().all(|value| value.is_finite()) {
        return false;
    }
    camera.position = camera.position.map(|value| value.clamp(-POSITION_LIMIT, POSITION_LIMIT));
    camera.rotation = camera.rotation.map(|value| value.clamp(-ROTATION_LIMIT, ROTATION_LIMIT));
    camera.focal_length = camera.focal_length.clamp(FOCAL_MIN, FOCAL_MAX);
    camera.ortho_size = camera.ortho_size.clamp(ORTHO_SIZE_MIN, ORTHO_SIZE_MAX);
    camera.name = camera.name.chars().take(CAMERA_NAME_LIMIT).collect();
    true
}

/// The kinds of light: a Point light shines in every direction from a position, a Directional light (a sun) shines the
/// same way everywhere, a Spot light shines in a cone from a position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum LightKind {
    Point,
    Directional,
    Spot,
}

impl LightKind {
    pub(crate) const ALL: [LightKind; 3] = [Self::Point, Self::Directional, Self::Spot];

    /// The name a new light of this kind starts with.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Point => "Point Light",
            Self::Directional => "Directional Light",
            Self::Spot => "Spot Light",
        }
    }

    /// The short name for buttons and lists.
    pub(crate) fn short(self) -> &'static str {
        match self {
            Self::Point => "Point",
            Self::Directional => "Directional",
            Self::Spot => "Spot",
        }
    }
}

/// One light of the scene. A Directional light shines along its rotation (about X, then Y, then Z, in degrees, from
/// straight down) and has no position that matters; a Spot light shines the same way from its position, inside a cone
/// `spot_angle` degrees wide; a Point light has a position only. `range` (Point and Spot) is how far the light reaches: it
/// fades out smoothly to nothing there. `intensity` is a multiplier (1 is the default sun's strength). The `id` is given
/// once, never changes and is never given to another light, even after a delete.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Light {
    pub id: u64,
    pub name: String,
    pub kind: LightKind,
    pub position: V3,
    pub rotation: V3,
    pub color: [u8; 3],
    pub intensity: f32,
    pub range: f32,
    pub spot_angle: f32,
    pub visible: bool,
    /// Whether this light throws shadows (on unless saved off).
    #[serde(default = "yes")]
    pub casts_shadow: bool,
}

impl Light {
    /// The name the lists show: an empty name shows as the kind's.
    pub(crate) fn label(&self) -> &str {
        if self.name.is_empty() { self.kind.label() } else { self.name.as_str() }
    }

    /// The values the Lights controls edit together.
    pub(crate) fn props(&self) -> LightProps {
        LightProps { position: self.position, rotation: self.rotation, color: self.color, intensity: self.intensity, range: self.range, spot_angle: self.spot_angle }
    }
}

/// The values of a light that the editor changes together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LightProps {
    pub position: V3,
    pub rotation: V3,
    pub color: [u8; 3],
    pub intensity: f32,
    pub range: f32,
    pub spot_angle: f32,
}

/// The most a light's intensity can be, how far a light can reach and how wide a spot can be (degrees).
pub(crate) const INTENSITY_MAX: f32 = 10.0;
pub(crate) const RANGE_MIN: f32 = 0.1;
pub(crate) const RANGE_MAX: f32 = 1000.0;
pub(crate) const SPOT_ANGLE_MIN: f32 = 1.0;
pub(crate) const SPOT_ANGLE_MAX: f32 = 170.0;
/// The most lights a scene holds (each one is worked out for every face drawn).
pub(crate) const LIGHT_LIMIT: usize = 64;
/// The longest name a light can have.
const LIGHT_NAME_LIMIT: usize = 64;
/// How near (in pixels) a click has to be to a light's marker in the viewport to select the light.
const LIGHT_GRAB: f32 = 12.0;

/// Holds a light's numbers within their limits; false when one is not a number.
fn sanitize_light(light: &mut Light) -> bool {
    let values = [light.position[0], light.position[1], light.position[2], light.rotation[0], light.rotation[1], light.rotation[2], light.intensity, light.range, light.spot_angle];
    if !values.iter().all(|value| value.is_finite()) {
        return false;
    }
    light.position = light.position.map(|value| value.clamp(-POSITION_LIMIT, POSITION_LIMIT));
    light.rotation = light.rotation.map(|value| value.clamp(-ROTATION_LIMIT, ROTATION_LIMIT));
    light.intensity = light.intensity.clamp(0.0, INTENSITY_MAX);
    light.range = light.range.clamp(RANGE_MIN, RANGE_MAX);
    light.spot_angle = light.spot_angle.clamp(SPOT_ANGLE_MIN, SPOT_ANGLE_MAX);
    light.name = light.name.chars().take(LIGHT_NAME_LIMIT).collect();
    true
}

/// How the viewport's background is filled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum BackgroundMode {
    /// One colour.
    #[default]
    Solid,
    /// Two colours, the first at the top of the view and the second at the bottom.
    Gradient,
}

/// The most the environment brightness can be (1 is as before; 0 is dark, 2 is twice as bright).
pub(crate) const BRIGHTNESS_MAX: f32 = 2.0;
/// How far out the grid and the ground go from the origin, in scene units, and how far apart the grid lines are.
pub(crate) const GRID_EXTENT_MIN: f32 = 1.0;
pub(crate) const GRID_EXTENT_MAX: f32 = 50.0;
pub(crate) const GRID_SPACING_MIN: f32 = 0.1;
pub(crate) const GRID_SPACING_MAX: f32 = 10.0;
/// The most grid lines drawn each way from the middle (a small spacing on a large grid is cut to this).
const GRID_LINES_MAX: i32 = 100;

/// The scene's environment: the viewport's background, how bright the scene is lit, the ground plane and the grid. The
/// defaults are how the viewport looked before the environment existed (a dark solid background, the grid ten units
/// out each way, no ground plane, brightness 1). Saved with the scene.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Environment {
    pub background: BackgroundMode,
    /// The solid background colour.
    pub color: [u8; 3],
    /// The gradient's top and bottom colours.
    pub gradient_top: [u8; 3],
    pub gradient_bottom: [u8; 3],
    /// A multiplier on the light the objects and the ground are drawn with (0 to [`BRIGHTNESS_MAX`]).
    pub brightness: f32,
    pub ground_visible: bool,
    pub ground_color: [u8; 3],
    pub grid_visible: bool,
    /// How far out the grid and the ground go each way, in scene units, and the distance between grid lines.
    pub grid_extent: f32,
    pub grid_spacing: f32,
    /// Whether the scene's lights cast shadows: on the ground plane (see `ground_shadows`) and on the objects (see
    /// `ShadowWorld`). Off by default, so a scene opens as it always did.
    pub shadows: bool,
    /// How dark a shadow is (0 none, 1 the light is taken away down to the ambient floor) and how soft its edge is (0 hard
    /// edge, 1 the softest the light's size allows).
    pub shadow_intensity: f32,
    pub shadow_softness: f32,
    /// Whether the ground plane shows the objects' shadows (it needs the ground plane to be shown).
    pub ground_shadows: bool,
    /// Whether metallic and smooth surfaces reflect the environment (its sky and ground colours), and how strongly (0 to 1).
    pub reflections: bool,
    pub reflection_intensity: f32,
    /// Whether the default sun (the light a scene has while it has no lights) casts shadows. Off by default.
    pub sun_shadows: bool,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            background: BackgroundMode::Solid,
            color: [34, 36, 40],
            gradient_top: [74, 96, 128],
            gradient_bottom: [20, 22, 26],
            brightness: 1.0,
            ground_visible: false,
            ground_color: [52, 55, 61],
            grid_visible: true,
            grid_extent: 10.0,
            grid_spacing: 1.0,
            shadows: false,
            shadow_intensity: 0.6,
            shadow_softness: 0.3,
            ground_shadows: true,
            reflections: false,
            reflection_intensity: 0.6,
            sun_shadows: false,
        }
    }
}

impl Environment {
    /// The same environment with every number held within its limits; one that is not a number goes back to its default.
    fn checked(self) -> Self {
        let own = Self::default();
        let held = |value: f32, low: f32, high: f32, default: f32| if value.is_finite() { value.clamp(low, high) } else { default };
        Self {
            brightness: held(self.brightness, 0.0, BRIGHTNESS_MAX, own.brightness),
            grid_extent: held(self.grid_extent, GRID_EXTENT_MIN, GRID_EXTENT_MAX, own.grid_extent),
            grid_spacing: held(self.grid_spacing, GRID_SPACING_MIN, GRID_SPACING_MAX, own.grid_spacing),
            shadow_intensity: held(self.shadow_intensity, 0.0, 1.0, own.shadow_intensity),
            shadow_softness: held(self.shadow_softness, 0.0, 1.0, own.shadow_softness),
            reflection_intensity: held(self.reflection_intensity, 0.0, 1.0, own.reflection_intensity),
            ..self
        }
    }

    /// How many grid lines are drawn each way from the middle, and how far out the last one is.
    fn grid_lines(&self) -> (i32, f32) {
        let count = (self.grid_extent / self.grid_spacing).round().clamp(1.0, GRID_LINES_MAX as f32) as i32;
        (count, count as f32 * self.grid_spacing)
    }
}

/// How far from the origin an object can be put along any axis.
pub(crate) const POSITION_LIMIT: f32 = 10_000.0;

/// The most degrees a typed rotation can be, either way, about an axis.
pub(crate) const ROTATION_LIMIT: f32 = 3600.0;

/// The least and the most an object's scale can be along an axis.
pub(crate) const SCALE_MIN: f32 = 0.01;
pub(crate) const SCALE_MAX: f32 = 1000.0;

/// The longest name an object can have.
const NAME_LIMIT: usize = 64;

/// The scene: its objects, the selection and the camera. `revision` moves with every change, so the canvas region redraws.
#[derive(Clone, Debug)]
pub(crate) struct Scene {
    pub objects: Vec<Object3d>,
    pub selected: Option<u64>,
    pub menu_open: bool,
    /// Whether the Move tool is on: the selected object shows its axis arrows.
    pub move_mode: bool,
    /// The axis arrow being dragged, while one is.
    pub gizmo_drag: Option<AxisDrag>,
    /// Whether the Rotate tool is on: the selected object shows its axis rings.
    pub rotate_mode: bool,
    /// The ring being dragged, while one is.
    pub ring_drag: Option<RingDrag>,
    /// Whether the Scale tool is on: the selected object shows its axis handles.
    pub scale_mode: bool,
    /// The handle being dragged, while one is.
    pub scale_drag: Option<ScaleDrag>,
    /// The steps Undo takes back, the oldest first, and the ones Redo puts back, the latest undone last.
    pub undo: Vec<Change>,
    pub redo: Vec<Change>,
    /// The scene's materials in the order they were made, the one the Materials panel has selected and the next id.
    pub materials: Vec<Material>,
    pub selected_material: Option<u64>,
    pub next_material_id: u64,
    /// The texture library in the order the images were imported, the one the Materials panel has selected and the next id.
    pub textures: Vec<TextureAsset>,
    pub selected_texture: Option<u64>,
    pub next_texture_id: u64,
    /// Moves when the library changes; the saved copy of the library (see [`remember`]) is written when it differs from
    /// `saved_textures_revision`.
    pub textures_revision: u64,
    pub saved_textures_revision: u64,
    /// The kind of change to the materials whose step is still open: more of it joins that step.
    pub material_run: Option<MaterialEdit>,
    /// The revision last put in the saved copy of the scene (see [`remember`]).
    pub saved_revision: u64,
    /// The drag in progress: the object, the value it changes and what it was when the drag began. It becomes one step
    /// of the history when the drag ends, if the value is not what it was.
    pub pending: Option<(u64, Channel, V3)>,
    pub camera: Camera,
    /// The background, brightness, ground plane and grid.
    pub environment: Environment,
    /// The scene's lights in the order they were made, the one selected and the next id. A scene with no light is lit by
    /// the default sun; with any, only by its lights.
    pub lights: Vec<Light>,
    pub selected_light: Option<u64>,
    pub next_light_id: u64,
    /// The scene's cameras in the order they were made, the one selected, the next id, and the one the viewport looks
    /// through (none: the scene view, the orbit camera).
    pub cameras: Vec<SceneCamera>,
    pub selected_camera: Option<u64>,
    pub next_camera_id: u64,
    pub view_camera: Option<u64>,
    pub next_id: u64,
    pub revision: u64,
    /// Moves only with changes to the project's content (see `touch`), not with selection, the orbit camera or playback. The
    /// project's unsaved flag follows this one.
    pub content_revision: u64,
    /// Stage 7A: the keyframes, the playhead and playback (see `anim`).
    pub animation: Animation,
}

impl Default for Scene {
    /// A new scene holds one cube standing on the ground, nothing selected.
    fn default() -> Self {
        let cube = Object3d {
            id: 1,
            name: "Cube".to_owned(),
            primitive: Primitive::Cube,
            position: [0.0, 0.5, 0.0],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            visible: true,
            color: Primitive::Cube.color(),
            material: None,
            casts_shadow: true,
            receives_shadow: true,
            text: None,
        };
        Self { objects: vec![cube], selected: None, menu_open: false, move_mode: false, gizmo_drag: None, rotate_mode: false, ring_drag: None, scale_mode: false, scale_drag: None, undo: Vec::new(), redo: Vec::new(), materials: Vec::new(), selected_material: None, next_material_id: 1, textures: Vec::new(), selected_texture: None, next_texture_id: 1, textures_revision: 0, saved_textures_revision: 0, material_run: None, saved_revision: 0, pending: None, camera: Camera::default(), environment: Environment::default(), lights: Vec::new(), selected_light: None, next_light_id: 1, cameras: Vec::new(), selected_camera: None, next_camera_id: 1, view_camera: None, next_id: 2, revision: 0, content_revision: 0, animation: Animation::default() }
    }
}

impl Scene {
    /// A change to what the project holds (objects, materials, lights, cameras, environment, keyframes...): the viewport redraws, the
    /// session copy is written again and the project has unsaved changes.
    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.content_revision = self.content_revision.wrapping_add(1);
    }

    /// A change of what is shown or picked (selection, tool modes, the orbit camera, the playhead, playback, the open menu): the
    /// viewport redraws and the session copy is written again, but the project's content, and so its unsaved flag, is untouched.
    fn touch_view(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn object(&self, id: u64) -> Option<&Object3d> {
        self.objects.iter().find(|object| object.id == id)
    }

    pub(crate) fn selected_object(&self) -> Option<&Object3d> {
        self.selected.and_then(|id| self.object(id))
    }

    /// `base`, or `base 2`, `base 3`... when the name is taken.
    fn unique_name(&self, base: &str) -> String {
        let taken = |name: &str| self.objects.iter().any(|object| object.name == name);
        if !taken(base) {
            return base.to_owned();
        }
        (2..).map(|number| format!("{base} {number}")).find(|name| !taken(name.as_str())).unwrap_or_else(|| base.to_owned())
    }

    /// Adds an object of `primitive` standing on the ground beside the others, selects it and returns its id.
    pub(crate) fn add(&mut self, primitive: Primitive) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        // Each new object takes the next place along the X axis (right, left, further right...), by its id, so a delete
        // does not move the places of the others.
        let slot = usize::try_from(id.saturating_sub(1)).unwrap_or(0);
        let side = if slot % 2 == 1 { 1.0 } else { -1.0 };
        let x = side * slot.div_ceil(2) as f32 * 1.8;
        let name = self.unique_name(primitive.label());
        self.objects.push(Object3d {
            id,
            name,
            primitive,
            position: [x, primitive.rest_height(), 0.0],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            visible: true,
            color: primitive.color(),
            material: None,
            casts_shadow: true,
            receives_shadow: true,
            text: (primitive == Primitive::Text).then(TextProps::default),
        });
        self.selected = Some(id);
        self.selected_light = None;
        self.selected_camera = None;
        self.touch();
        id
    }

    /// Selects the object `id` (none clears the selection). An id that is not in the scene selects nothing.
    pub(crate) fn select(&mut self, id: Option<u64>) {
        let id = id.filter(|id| self.object(*id).is_some());
        // Selecting an object (or clicking on nothing) lets go of the selected light: one thing is selected at a time.
        let light_let_go = self.selected_light.take().is_some();
        let camera_let_go = self.selected_camera.take().is_some();
        if self.selected != id || light_let_go || camera_let_go {
            self.selected = id;
            self.touch_view();
        }
    }

    pub(crate) fn rename(&mut self, id: u64, name: &str) {
        let name: String = name.chars().take(NAME_LIMIT).collect();
        if let Some(object) = self.objects.iter_mut().find(|object| object.id == id)
            && object.name != name
        {
            object.name = name;
            self.touch();
        }
    }

    pub(crate) fn set_visible(&mut self, id: u64, visible: bool) {
        if let Some(object) = self.objects.iter_mut().find(|object| object.id == id)
            && object.visible != visible
        {
            object.visible = visible;
            self.touch();
        }
    }

    /// Deletes the object `id`; the selection goes with it. Returns whether there was such an object.
    pub(crate) fn remove(&mut self, id: u64) -> bool {
        let before = self.objects.len();
        self.objects.retain(|object| object.id != id);
        let removed = self.objects.len() != before;
        if removed {
            // The object's steps go with it: there is nothing left for them to restore.
            self.end_drags();
            self.animation.remove_target(Target::Object(id));
            self.undo.retain(|change| !change.is_about_object(id));
            self.redo.retain(|change| !change.is_about_object(id));
            if self.selected == Some(id) {
                self.selected = None;
            }
            self.touch();
        }
        removed
    }

    pub(crate) fn material(&self, id: u64) -> Option<&Material> {
        self.materials.iter().find(|material| material.id == id)
    }

    /// What `object` is drawn with: its material when it has one, else its own colour.
    fn surface_of(&self, object: &Object3d) -> Surface {
        object.material.and_then(|id| self.material(id)).map_or_else(|| Surface::plain(object.color), Material::surface)
    }

    /// Stage 6D: what each part of `object` is drawn with, in `PART_*` order: the surface of the material the part is assigned (3D text
    /// only), or else the object's own (`surface_of`). Every part of any other object has the object's surface.
    fn surfaces_of(&self, object: &Object3d) -> [Surface; 4] {
        let base = self.surface_of(object);
        let mut out = [base; 4];
        if let (Primitive::Text, Some(props)) = (object.primitive, object.text.as_ref()) {
            for (part, slot) in out.iter_mut().enumerate() {
                if let Some(material) = props.part_material(part).and_then(|id| self.material(id)) {
                    *slot = material.surface();
                }
            }
        }
        out
    }

    /// Stage 6D: how much of `object` stops light for its shadow: the most opaque of its parts.
    fn shadow_opacity(&self, object: &Object3d) -> f32 {
        self.surfaces_of(object).iter().map(|surface| surface.opacity.clamp(0.0, 1.0)).fold(0.0_f32, f32::max)
    }

    /// `base`, or `base 2`, `base 3`... when a material already has the name.
    fn unique_material_name(&self, base: &str) -> String {
        let taken = |name: &str| self.materials.iter().any(|material| material.name == name);
        if !taken(base) {
            return base.to_owned();
        }
        (2..).map(|number| format!("{base} {number}")).find(|name| !taken(name.as_str())).unwrap_or_else(|| base.to_owned())
    }

    /// Makes a material (light grey, not metallic, half rough, solid), selects it and returns its id.
    pub(crate) fn create_material(&mut self) -> u64 {
        let before = self.material_state();
        let id = self.next_material_id;
        self.next_material_id += 1;
        let name = self.unique_material_name("Material");
        self.materials.push(Material { id, name, color: [200, 200, 200], metallic: 0.0, roughness: 0.5, opacity: 1.0, texture: None, uv_scale: [1.0; 2], uv_offset: [0.0; 2], uv_rotation: 0.0 });
        self.selected_material = Some(id);
        self.record_materials(MaterialEdit::Other, before);
        self.touch();
        id
    }

    /// Selects the material `id` in the Materials panel (none clears it). An id that is not in the scene selects nothing.
    pub(crate) fn select_material(&mut self, id: Option<u64>) {
        let id = id.filter(|id| self.material(*id).is_some());
        if self.selected_material != id {
            self.selected_material = id;
            self.touch_view();
        }
    }

    pub(crate) fn rename_material(&mut self, id: u64, name: &str) {
        let name: String = name.chars().take(MATERIAL_NAME_LIMIT).collect();
        let before = self.material_state();
        if let Some(material) = self.materials.iter_mut().find(|material| material.id == id)
            && material.name != name
        {
            material.name = name;
            self.record_materials(MaterialEdit::Name(id), before);
            self.touch();
        }
    }

    /// Gives the material `id` the values `props`. A value that is not a number is refused and the others are held
    /// within 0 and 1. Returns whether the material changed.
    pub(crate) fn set_material(&mut self, id: u64, props: MaterialProps) -> bool {
        if !props.metallic.is_finite() || !props.roughness.is_finite() || !props.opacity.is_finite() {
            return false;
        }
        let (metallic, roughness, opacity) = (props.metallic.clamp(0.0, 1.0), props.roughness.clamp(0.0, 1.0), props.opacity.clamp(0.0, 1.0));
        let before = self.material_state();
        match self.materials.iter_mut().find(|material| material.id == id) {
            Some(material) if (material.color, material.metallic, material.roughness, material.opacity) != (props.color, metallic, roughness, opacity) => {
                (material.color, material.metallic, material.roughness, material.opacity) = (props.color, metallic, roughness, opacity);
                self.record_materials(MaterialEdit::Values(id), before);
                self.touch();
                true
            }
            _ => false,
        }
    }

    /// Deletes the material `id`: the objects that had it go back to their own colour. Returns whether there was one.
    pub(crate) fn delete_material(&mut self, id: u64) -> bool {
        let state = self.material_state();
        let before = self.materials.len();
        self.materials.retain(|material| material.id != id);
        if self.materials.len() == before {
            return false;
        }
        for object in self.objects.iter_mut().filter(|object| object.material == Some(id)) {
            object.material = None;
        }
        if self.selected_material == Some(id) {
            self.selected_material = None;
        }
        self.record_materials(MaterialEdit::Other, state);
        self.touch();
        true
    }

    /// Assigns the material `material` (none takes the assignment away) to the object `id`. Refused for an object or a
    /// material that is not in the scene. Returns whether the object changed.
    pub(crate) fn assign_material(&mut self, id: u64, material: Option<u64>) -> bool {
        if material.is_some_and(|material| self.material(material).is_none()) {
            return false;
        }
        let before = self.material_state();
        match self.objects.iter_mut().find(|object| object.id == id) {
            Some(object) if object.material != material => {
                object.material = material;
                self.record_materials(MaterialEdit::Other, before);
                self.touch();
                true
            }
            _ => false,
        }
    }

    /// Makes a copy of the material `id` (the same colour, metallic, roughness, opacity, texture and texture coordinates)
    /// under a name and an id of its own, selects the copy and returns its id. The objects that have the original keep
    /// it. Refused (none) for a material that is not in the scene or when the scene holds [`SAVED_MATERIAL_LIMIT`]
    /// materials already. A step of the history.
    pub(crate) fn duplicate_material(&mut self, id: u64) -> Option<u64> {
        let source = self.material(id)?.clone();
        if self.materials.len() >= SAVED_MATERIAL_LIMIT {
            return None;
        }
        let before = self.material_state();
        let copy_id = self.next_material_id;
        self.next_material_id += 1;
        let stem: String = source.label().chars().take(MATERIAL_NAME_LIMIT - 16).collect();
        let name = self.unique_material_name(&format!("{stem} copy"));
        self.materials.push(Material { id: copy_id, name, ..source });
        self.selected_material = Some(copy_id);
        self.record_materials(MaterialEdit::Other, before);
        self.touch();
        Some(copy_id)
    }

    /// Gives every object of the scene the material `material`, as one step of the history (see
    /// [`Scene::assign_material_many`]).
    pub(crate) fn assign_material_to_all(&mut self, material: u64) -> usize {
        let ids: Vec<u64> = self.objects.iter().map(|object| object.id).collect();
        self.assign_material_many(&ids, material)
    }

    /// Gives the objects `ids` the material `material`, as one step of the history. Refused (0) for a material that is
    /// not in the scene; an id that is not an object is skipped. Returns how many objects changed; the ones that had it
    /// already are left as they are.
    pub(crate) fn assign_material_many(&mut self, ids: &[u64], material: u64) -> usize {
        if self.material(material).is_none() {
            return 0;
        }
        let before = self.material_state();
        let mut changed = 0;
        for object in self.objects.iter_mut().filter(|object| ids.contains(&object.id) && object.material != Some(material)) {
            object.material = Some(material);
            changed += 1;
        }
        if changed > 0 {
            self.record_materials(MaterialEdit::Other, before);
            self.touch();
        }
        changed
    }

    /// The materials and the texture library as text to keep in a file of their own (see [`Scene::import_library`]).
    /// None when there is neither.
    pub(crate) fn library_saved(&self) -> Option<String> {
        if self.materials.is_empty() && self.textures.is_empty() {
            return None;
        }
        serde_json::to_string(&SavedLibrary { version: LIBRARY_VERSION, materials: self.materials.clone(), textures: self.textures_saved() }).ok()
    }

    /// Adds the materials and textures of a library file to the scene, as one step of the history. They get new ids and
    /// a name not taken (the scene's own are not touched); each material keeps its texture, with the texture's new id, and
    /// its texture coordinates. The file may be damaged: numbers are checked as a typed value is, a texture that cannot
    /// be read is left out, and a file that would go past the limits is refused whole. Returns how many materials came in.
    pub(crate) fn import_library(&mut self, text: &str) -> Result<usize, String> {
        let library: SavedLibrary = serde_json::from_str(text).map_err(|_| "this is not a material library file".to_owned())?;
        if library.version != LIBRARY_VERSION {
            return Err("this material library is from another version".to_owned());
        }
        let textures = Self::textures_from_saved(&library.textures);
        let mut materials = library.materials;
        if materials.is_empty() && textures.is_empty() {
            return Err("the material library is empty".to_owned());
        }
        if self.materials.len() + materials.len() > SAVED_MATERIAL_LIMIT {
            return Err(format!("the scene would hold more than {SAVED_MATERIAL_LIMIT} materials"));
        }
        let held: usize = self.textures.iter().map(|texture| texture.image.png.len()).sum();
        let added: usize = textures.iter().map(|texture| texture.image.png.len()).sum();
        if self.textures.len() + textures.len() > TEXTURE_LIMIT || held + added > TEXTURE_BYTES_LIMIT {
            return Err(format!("there is no room in the texture library ({TEXTURE_LIMIT} textures, {} MB). Delete a texture first.", TEXTURE_BYTES_LIMIT / (1024 * 1024)));
        }
        if !materials.iter_mut().all(sanitize_material) {
            return Err("the material library is damaged".to_owned());
        }
        let before = self.material_state();
        let mut renumbered: Vec<(u64, u64)> = Vec::new();
        for texture in textures {
            let id = self.next_texture_id;
            self.next_texture_id += 1;
            renumbered.push((texture.id, id));
            self.textures.push(TextureAsset { id, image: texture.image });
        }
        let count = materials.len();
        for mut material in materials {
            let id = self.next_material_id;
            self.next_material_id += 1;
            material.id = id;
            material.texture = material.texture.and_then(|old| renumbered.iter().find(|(from, _)| *from == old).map(|(_, to)| *to));
            let base = if material.name.is_empty() { "Material".to_owned() } else { material.name.clone() };
            material.name = self.unique_material_name(&base).chars().take(MATERIAL_NAME_LIMIT).collect();
            self.selected_material = Some(id);
            self.materials.push(material);
        }
        self.textures_revision = self.textures_revision.wrapping_add(1);
        self.record_materials(MaterialEdit::Other, before);
        self.touch();
        Ok(count)
    }

    pub(crate) fn light(&self, id: u64) -> Option<&Light> {
        self.lights.iter().find(|light| light.id == id)
    }

    /// Adds a light of `kind` above the ground beside the other lights (a new Point light, a sun from above and to one
    /// side, or a Spot light pointing down), selects it (and so lets go of the selected object) and returns its id.
    /// Refused (none) when the scene holds [`LIGHT_LIMIT`] lights.
    pub(crate) fn add_light(&mut self, kind: LightKind) -> Option<u64> {
        if self.lights.len() >= LIGHT_LIMIT {
            return None;
        }
        let id = self.next_light_id;
        self.next_light_id += 1;
        let slot = usize::try_from(id.saturating_sub(1)).unwrap_or(0);
        let side = if slot % 2 == 1 { 1.0 } else { -1.0 };
        let x = side * slot.div_ceil(2) as f32 * 1.5;
        let (position, rotation, range, spot_angle) = match kind {
            LightKind::Point => ([x, 3.0, 0.0], [0.0; 3], 10.0, 45.0),
            LightKind::Directional => ([x, 4.0, 0.0], [35.0, 0.0, -25.0], 10.0, 45.0),
            LightKind::Spot => ([x, 4.0, 0.0], [0.0; 3], 12.0, 45.0),
        };
        let taken = |name: &str| self.lights.iter().any(|light| light.name == name);
        let base = kind.label();
        let name = if taken(base) { (2..).map(|number| format!("{base} {number}")).find(|name| !taken(name.as_str())).unwrap_or_else(|| base.to_owned()) } else { base.to_owned() };
        self.lights.push(Light { id, name, kind, position, rotation, color: [255; 3], intensity: 1.0, range, spot_angle, visible: true, casts_shadow: true });
        self.selected = None;
        self.selected_camera = None;
        self.selected_light = Some(id);
        self.touch();
        Some(id)
    }

    /// Selects the light `id` (none clears it); selecting a light lets go of the selected object. An id that is not in the
    /// scene selects nothing.
    pub(crate) fn select_light(&mut self, id: Option<u64>) {
        let id = id.filter(|id| self.light(*id).is_some());
        if self.selected_light != id || (id.is_some() && (self.selected.is_some() || self.selected_camera.is_some())) {
            self.selected_light = id;
            if id.is_some() {
                self.selected = None;
                self.selected_camera = None;
            }
            self.touch_view();
        }
    }

    pub(crate) fn rename_light(&mut self, id: u64, name: &str) {
        let name: String = name.chars().take(LIGHT_NAME_LIMIT).collect();
        if let Some(light) = self.lights.iter_mut().find(|light| light.id == id)
            && light.name != name
        {
            light.name = name;
            self.touch();
        }
    }

    pub(crate) fn set_light_visible(&mut self, id: u64, visible: bool) {
        if let Some(light) = self.lights.iter_mut().find(|light| light.id == id)
            && light.visible != visible
        {
            light.visible = visible;
            self.touch();
        }
    }

    /// Gives the light `id` the values `props`. A value that is not a number is refused and the others are held within
    /// their limits. Returns whether the light changed.
    pub(crate) fn set_light(&mut self, id: u64, props: LightProps) -> bool {
        let Some(light) = self.lights.iter().find(|light| light.id == id) else {
            return false;
        };
        let mut wanted = Light { position: props.position, rotation: props.rotation, color: props.color, intensity: props.intensity, range: props.range, spot_angle: props.spot_angle, ..light.clone() };
        if !sanitize_light(&mut wanted) || *light == wanted {
            return false;
        }
        if let Some(own) = self.lights.iter_mut().find(|light| light.id == id) {
            *own = wanted;
        }
        self.touch();
        true
    }

    /// Deletes the light `id`; the selection goes with it. Returns whether there was such a light.
    pub(crate) fn delete_light(&mut self, id: u64) -> bool {
        let before = self.lights.len();
        self.lights.retain(|light| light.id != id);
        if self.lights.len() == before {
            return false;
        }
        self.animation.remove_target(Target::Light(id));
        if self.selected_light == Some(id) {
            self.selected_light = None;
        }
        self.touch();
        true
    }

    pub(crate) fn camera(&self, id: u64) -> Option<&SceneCamera> {
        self.cameras.iter().find(|camera| camera.id == id)
    }

    /// The camera the viewport looks through, if it is looking through one that is in the scene.
    pub(crate) fn viewing(&self) -> Option<&SceneCamera> {
        self.view_camera.and_then(|id| self.camera(id))
    }

    /// Adds a camera of `mode` back and above the origin, looking at it a little down (beside the other cameras), selects
    /// it (and so lets go of the selected object and light) and returns its id. Refused (none) when the scene holds
    /// [`CAMERA_LIMIT`] cameras.
    pub(crate) fn add_camera(&mut self, mode: CameraMode) -> Option<u64> {
        if self.cameras.len() >= CAMERA_LIMIT {
            return None;
        }
        let id = self.next_camera_id;
        self.next_camera_id += 1;
        let slot = usize::try_from(id.saturating_sub(1)).unwrap_or(0);
        let side = if slot % 2 == 1 { 1.0 } else { -1.0 };
        let x = side * slot.div_ceil(2) as f32 * 2.0;
        let taken = |name: &str| self.cameras.iter().any(|camera| camera.name == name);
        let name = if taken("Camera") { (2..).map(|number| format!("Camera {number}")).find(|name| !taken(name.as_str())).unwrap_or_else(|| "Camera".to_owned()) } else { "Camera".to_owned() };
        self.cameras.push(SceneCamera { id, name, mode, position: [x, 2.0, 6.0], rotation: [-15.0, 0.0, 0.0], focal_length: 35.0, ortho_size: 8.0 });
        self.selected = None;
        self.selected_light = None;
        self.selected_camera = Some(id);
        self.touch();
        Some(id)
    }

    /// Selects the camera `id` (none clears it); selecting a camera lets go of the selected object and light. An id that
    /// is not in the scene selects nothing.
    pub(crate) fn select_camera(&mut self, id: Option<u64>) {
        let id = id.filter(|id| self.camera(*id).is_some());
        if self.selected_camera != id || (id.is_some() && (self.selected.is_some() || self.selected_light.is_some())) {
            self.selected_camera = id;
            if id.is_some() {
                self.selected = None;
                self.selected_light = None;
            }
            self.touch_view();
        }
    }

    pub(crate) fn rename_camera(&mut self, id: u64, name: &str) {
        let name: String = name.chars().take(CAMERA_NAME_LIMIT).collect();
        if let Some(camera) = self.cameras.iter_mut().find(|camera| camera.id == id)
            && camera.name != name
        {
            camera.name = name;
            self.touch();
        }
    }

    pub(crate) fn set_camera_mode(&mut self, id: u64, mode: CameraMode) {
        if let Some(camera) = self.cameras.iter_mut().find(|camera| camera.id == id)
            && camera.mode != mode
        {
            camera.mode = mode;
            self.touch();
        }
    }

    /// Gives the camera `id` the values `props`. A value that is not a number is refused and the others are held within
    /// their limits. Returns whether the camera changed.
    pub(crate) fn set_camera(&mut self, id: u64, props: CameraProps) -> bool {
        let Some(camera) = self.camera(id) else {
            return false;
        };
        let mut wanted = SceneCamera { position: props.position, rotation: props.rotation, focal_length: props.focal_length, ortho_size: props.ortho_size, ..camera.clone() };
        if !sanitize_camera(&mut wanted) || *camera == wanted {
            return false;
        }
        if let Some(own) = self.cameras.iter_mut().find(|camera| camera.id == id) {
            *own = wanted;
        }
        self.touch();
        true
    }

    /// Deletes the camera `id`; the selection goes with it, and the viewport goes back to the scene view if it was looking
    /// through it. Returns whether there was such a camera.
    pub(crate) fn delete_camera(&mut self, id: u64) -> bool {
        let before = self.cameras.len();
        self.cameras.retain(|camera| camera.id != id);
        if self.cameras.len() == before {
            return false;
        }
        self.animation.remove_target(Target::Camera(id));
        if self.selected_camera == Some(id) {
            self.selected_camera = None;
        }
        if self.view_camera == Some(id) {
            self.view_camera = None;
        }
        self.touch();
        true
    }

    /// Makes the viewport look through the camera `id`, or (none) show the scene view. An id that is not a camera of the
    /// scene shows the scene view.
    pub(crate) fn set_view_camera(&mut self, id: Option<u64>) {
        let id = id.filter(|id| self.camera(*id).is_some());
        if self.view_camera != id {
            self.view_camera = id;
            self.touch_view();
        }
    }

    /// Gives the scene the environment `environment`. A value that is not a number is refused and the others are held
    /// within their limits. Returns whether the environment changed. A step of the history (a drag of one slider is one step).
    pub(crate) fn set_environment(&mut self, environment: Environment) -> bool {
        let numbers = [environment.brightness, environment.grid_extent, environment.grid_spacing, environment.shadow_intensity, environment.shadow_softness, environment.reflection_intensity];
        if !numbers.iter().all(|value| value.is_finite()) {
            return false;
        }
        let environment = environment.checked();
        if self.environment == environment {
            return false;
        }
        let before = self.environment;
        self.environment = environment;
        self.record_environment(before);
        self.touch();
        true
    }

    /// Makes the change of the environment from `before` to now a step of the history. A change made while the run of one
    /// drag or click is open joins the step that run began instead of making another.
    fn record_environment(&mut self, before: Environment) {
        let after = self.environment;
        self.redo.clear();
        if self.material_run == Some(MaterialEdit::Environment)
            && let Some(Change::Environment { after: last_after, .. }) = self.undo.last_mut()
        {
            *last_after = after;
            return;
        }
        self.material_run = Some(MaterialEdit::Environment);
        self.undo.push(Change::Environment { before, after });
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
    }

    /// Whether the shadow switch `target` is on, none when its light or object is gone.
    fn flag_value(&self, target: FlagTarget) -> Option<bool> {
        match target {
            FlagTarget::LightCasts(id) => self.lights.iter().find(|light| light.id == id).map(|light| light.casts_shadow),
            FlagTarget::ObjectCasts(id) => self.object(id).map(|object| object.casts_shadow),
            FlagTarget::ObjectReceives(id) => self.object(id).map(|object| object.receives_shadow),
        }
    }

    /// Puts `value` in the shadow switch `target`. Returns false when its light or object is gone.
    fn put_flag(&mut self, target: FlagTarget, value: bool) -> bool {
        match target {
            FlagTarget::LightCasts(id) => self.lights.iter_mut().find(|light| light.id == id).map(|light| light.casts_shadow = value).is_some(),
            FlagTarget::ObjectCasts(id) => self.objects.iter_mut().find(|object| object.id == id).map(|object| object.casts_shadow = value).is_some(),
            FlagTarget::ObjectReceives(id) => self.objects.iter_mut().find(|object| object.id == id).map(|object| object.receives_shadow = value).is_some(),
        }
    }

    /// Puts `props` in the 3D text object `id` without a step of the history. Returns false when there is no such text.
    fn put_text(&mut self, id: u64, props: &TextProps) -> bool {
        match self.objects.iter_mut().find(|object| object.id == id && object.primitive == Primitive::Text) {
            Some(object) => {
                object.text = Some(props.clone());
                true
            }
            None => false,
        }
    }

    /// Changes the content, font, alignment or size of the 3D text object `id` as a step of the history (the typing of one
    /// run, or one drag of the size, is one step). The settings are held within their limits. Returns whether it changed.
    pub(crate) fn set_text(&mut self, id: u64, props: TextProps) -> bool {
        let Some(props) = props.checked() else {
            return false;
        };
        // Stage 6D: a part material the library does not have is dropped (the part follows the object's material again).
        let mut known: Vec<u64> = self.materials.iter().map(|material| material.id).collect();
        known.sort_unstable();
        let props = props.keep_materials(&known);
        let Some(before) = self.object(id).filter(|object| object.primitive == Primitive::Text).and_then(|object| object.text.clone()) else {
            return false;
        };
        if before == props || !self.put_text(id, &props) {
            return false;
        }
        self.redo.clear();
        if self.material_run == Some(MaterialEdit::Text(id))
            && let Some(Change::Text { id: last, after, .. }) = self.undo.last_mut()
            && *last == id
        {
            *after = props;
            self.touch();
            return true;
        }
        self.material_run = Some(MaterialEdit::Text(id));
        self.undo.push(Change::Text { id, before, after: props });
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.touch();
        true
    }

    /// Sets a shadow switch as a step of the history. Returns whether it changed.
    pub(crate) fn set_shadow_flag(&mut self, target: FlagTarget, value: bool) -> bool {
        let Some(before) = self.flag_value(target) else {
            return false;
        };
        if before == value || !self.put_flag(target, value) {
            return false;
        }
        self.material_run = None;
        self.redo.clear();
        self.undo.push(Change::Flag { target, before, after: value });
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.touch();
        true
    }

    pub(crate) fn texture(&self, id: u64) -> Option<&TextureAsset> {
        self.textures.iter().find(|texture| texture.id == id)
    }

    /// Puts a decoded image in the texture library, selects it and returns its id. Refused (with a sentence) when the
    /// library is full or its saved copies would take more than [`TEXTURE_BYTES_LIMIT`]. A step of the history.
    pub(crate) fn import_texture(&mut self, image: TextureImage) -> Result<u64, String> {
        if self.textures.len() >= TEXTURE_LIMIT {
            return Err(format!("The texture library is full ({TEXTURE_LIMIT} textures). Delete one to import another."));
        }
        let held: usize = self.textures.iter().map(|texture| texture.image.png.len()).sum();
        if held + image.png.len() > TEXTURE_BYTES_LIMIT {
            return Err(format!("{}: the texture library would be over {} MB. Delete a texture to make room.", image.name, TEXTURE_BYTES_LIMIT / (1024 * 1024)));
        }
        let before = self.material_state();
        let id = self.next_texture_id;
        self.next_texture_id += 1;
        self.textures.push(TextureAsset { id, image });
        self.selected_texture = Some(id);
        self.textures_revision = self.textures_revision.wrapping_add(1);
        self.record_materials(MaterialEdit::Other, before);
        self.touch();
        Ok(id)
    }

    /// Renames the texture `id` (held to the name limit). A name being typed is one step of the history.
    pub(crate) fn rename_texture(&mut self, id: u64, name: &str) {
        let name: String = name.chars().take(NAME_LIMIT).collect();
        let before = self.material_state();
        if let Some(texture) = self.textures.iter_mut().find(|texture| texture.id == id)
            && texture.image.name != name
        {
            texture.image.name = name;
            self.textures_revision = self.textures_revision.wrapping_add(1);
            self.record_materials(MaterialEdit::TextureName(id), before);
            self.touch();
        }
    }

    /// Makes a copy of the texture `id` (it shares the image) under a name and an id of its own, selects it and returns
    /// its id. Refused with a sentence when the library is full or over its size limit. A step of the history.
    pub(crate) fn duplicate_texture(&mut self, id: u64) -> Result<u64, String> {
        let source = self.texture(id).ok_or_else(|| "That texture is not in the library.".to_owned())?.image.clone();
        if self.textures.len() >= TEXTURE_LIMIT {
            return Err(format!("The texture library is full ({TEXTURE_LIMIT} textures). Delete one to duplicate another."));
        }
        let held: usize = self.textures.iter().map(|texture| texture.image.png.len()).sum();
        if held + source.png.len() > TEXTURE_BYTES_LIMIT {
            return Err(format!("The texture library would be over {} MB. Delete a texture to make room.", TEXTURE_BYTES_LIMIT / (1024 * 1024)));
        }
        let before = self.material_state();
        let copy_id = self.next_texture_id;
        self.next_texture_id += 1;
        let stem: String = if source.name.is_empty() { "Untitled Texture".to_owned() } else { source.name.chars().take(NAME_LIMIT - 16).collect() };
        let taken = |name: &str| self.textures.iter().any(|texture| texture.image.name == name);
        let base = format!("{stem} copy");
        let name = if taken(&base) { (2..).map(|number| format!("{base} {number}")).find(|name| !taken(name.as_str())).unwrap_or_else(|| base.clone()) } else { base };
        self.textures.push(TextureAsset { id: copy_id, image: TextureImage { name, ..source } });
        self.selected_texture = Some(copy_id);
        self.textures_revision = self.textures_revision.wrapping_add(1);
        self.record_materials(MaterialEdit::Other, before);
        self.touch();
        Ok(copy_id)
    }

    /// Selects the texture `id` in the Materials panel (none clears it). An id that is not in the library selects nothing.
    pub(crate) fn select_texture(&mut self, id: Option<u64>) {
        let id = id.filter(|id| self.texture(*id).is_some());
        if self.selected_texture != id {
            self.selected_texture = id;
            self.touch_view();
        }
    }

    /// Deletes the texture `id`: the materials that had it go back to their plain colour. Returns whether there was one.
    pub(crate) fn delete_texture(&mut self, id: u64) -> bool {
        let before = self.material_state();
        let count = self.textures.len();
        self.textures.retain(|texture| texture.id != id);
        if self.textures.len() == count {
            return false;
        }
        for material in self.materials.iter_mut().filter(|material| material.texture == Some(id)) {
            material.texture = None;
        }
        if self.selected_texture == Some(id) {
            self.selected_texture = None;
        }
        self.textures_revision = self.textures_revision.wrapping_add(1);
        self.record_materials(MaterialEdit::Other, before);
        self.touch();
        true
    }

    /// Gives the material `material` the texture `texture` (none takes it away). Its colour, metallic, roughness, opacity
    /// and texture coordinates stay as they are. Refused for a material or a texture that is not in the scene. Returns
    /// whether the material changed.
    pub(crate) fn set_material_texture(&mut self, material: u64, texture: Option<u64>) -> bool {
        if texture.is_some_and(|texture| self.texture(texture).is_none()) {
            return false;
        }
        let before = self.material_state();
        match self.materials.iter_mut().find(|own| own.id == material) {
            Some(own) if own.texture != texture => {
                own.texture = texture;
                self.record_materials(MaterialEdit::Other, before);
                self.touch();
                true
            }
            _ => false,
        }
    }

    /// Gives the material `id` the texture coordinates `uv`. A value that is not a number is refused and the others are
    /// held within their limits. A slider drag is one step of the history. Returns whether the material changed.
    pub(crate) fn set_material_uv(&mut self, id: u64, uv: UvProps) -> bool {
        if ![uv.scale[0], uv.scale[1], uv.offset[0], uv.offset[1], uv.rotation].iter().all(|value| value.is_finite()) {
            return false;
        }
        let scale = uv.scale.map(|value| value.clamp(UV_SCALE_MIN, UV_SCALE_MAX));
        let offset = uv.offset.map(|value| value.clamp(-UV_OFFSET_LIMIT, UV_OFFSET_LIMIT));
        let rotation = uv.rotation.clamp(-UV_ROTATION_LIMIT, UV_ROTATION_LIMIT);
        let before = self.material_state();
        match self.materials.iter_mut().find(|material| material.id == id) {
            Some(material) if (material.uv_scale, material.uv_offset, material.uv_rotation) != (scale, offset, rotation) => {
                (material.uv_scale, material.uv_offset, material.uv_rotation) = (scale, offset, rotation);
                self.record_materials(MaterialEdit::Uv(id), before);
                self.touch();
                true
            }
            _ => false,
        }
    }

    /// The materials and assignments as they are now.
    fn material_state(&self) -> MaterialState {
        MaterialState {
            materials: self.materials.clone(),
            assigned: self.objects.iter().map(|object| (object.id, object.material)).collect(),
            selected_material: self.selected_material,
            textures: self.textures.clone(),
            selected_texture: self.selected_texture,
        }
    }

    /// Puts `state` back: the materials, the objects' assignments (an object that has been deleted since is left out)
    /// and the selected material. Ids already given stay given, so a material made later never reuses one.
    fn restore_materials(&mut self, state: &MaterialState) {
        self.materials = state.materials.clone();
        if self.textures != state.textures {
            self.textures = state.textures.clone();
            self.textures_revision = self.textures_revision.wrapping_add(1);
        }
        self.selected_texture = state.selected_texture.filter(|id| self.texture(*id).is_some());
        for (id, material) in &state.assigned {
            if let Some(object) = self.objects.iter_mut().find(|object| object.id == *id) {
                object.material = material.filter(|material| state.materials.iter().any(|own| own.id == *material));
            }
        }
        self.selected_material = state.selected_material.filter(|id| self.material(*id).is_some());
    }

    /// Makes the change to the materials from `before` to now a step of the history. A change of the same kind as the
    /// open run (a slider drag, a name being typed) joins the step that run began instead of making another.
    fn record_materials(&mut self, kind: MaterialEdit, before: MaterialState) {
        let after = self.material_state();
        if after == before {
            return;
        }
        self.redo.clear();
        if kind != MaterialEdit::Other
            && self.material_run == Some(kind)
            && let Some(Change::Materials { kind: last, after: last_after, .. }) = self.undo.last_mut()
            && *last == kind
        {
            *last_after = after;
            return;
        }
        self.material_run = (kind != MaterialEdit::Other).then_some(kind);
        self.undo.push(Change::Materials { kind, before, after });
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
    }

    /// Closes the open run of value changes (the pointer is up): the next change is a step of its own. A name being
    /// typed stays open until something else is done, as the keyboard has no pointer to let go.
    pub(crate) fn end_material_run(&mut self) {
        if matches!(self.material_run, Some(MaterialEdit::Values(_) | MaterialEdit::Uv(_) | MaterialEdit::Environment | MaterialEdit::Text(_))) {
            self.material_run = None;
        }
    }

    /// The value of the object `id` that `channel` names.
    fn channel_value(&self, id: u64, channel: Channel) -> Option<V3> {
        self.object(id).and_then(|object| match channel {
            Channel::Position => Some(object.position),
            Channel::Rotation => Some(object.rotation),
            Channel::Scale => Some(object.scale),
            Channel::Focal | Channel::Color | Channel::Intensity | Channel::Range | Channel::SpotAngle => None,
        })
    }

    /// Puts `value` in the object's `channel` exactly as it is: it is a value the object had, so it is not checked again.
    fn put(&mut self, id: u64, channel: Channel, value: V3) -> bool {
        let Some(object) = self.objects.iter_mut().find(|object| object.id == id) else {
            return false;
        };
        match channel {
            Channel::Position => object.position = value,
            Channel::Rotation => object.rotation = value,
            Channel::Scale => object.scale = value,
            Channel::Focal | Channel::Color | Channel::Intensity | Channel::Range | Channel::SpotAngle => return false,
        }
        true
    }

    /// Whether a drag of a transform tool is in progress.
    fn dragging(&self) -> bool {
        self.gizmo_drag.is_some() || self.ring_drag.is_some() || self.scale_drag.is_some() || self.pending.is_some()
    }

    /// A drag of the object `id`'s `channel` begins: remembers the value it has now.
    pub(crate) fn begin_change(&mut self, id: u64, channel: Channel) {
        self.commit_change();
        self.pending = self.channel_value(id, channel).map(|value| (id, channel, value));
    }

    /// The drag in progress ends: it becomes one step of the history when it changed the value, and a step done anew
    /// takes the steps that were undone away. A drag that came back to where it began leaves no step.
    pub(crate) fn commit_change(&mut self) {
        let Some((id, channel, before)) = self.pending.take() else {
            return;
        };
        let Some(after) = self.channel_value(id, channel) else {
            return;
        };
        if after != before {
            self.undo.push(Change::Transform { id, channel, before, after });
            self.material_run = None;
            if self.undo.len() > HISTORY_LIMIT {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.touch();
        }
    }

    /// Ends whatever drag is in progress, in any of the three tools, as one step of the history.
    pub(crate) fn end_drags(&mut self) {
        let was = self.dragging();
        self.commit_change();
        self.gizmo_drag = None;
        self.ring_drag = None;
        self.scale_drag = None;
        if was {
            self.touch_view();
        }
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.dragging() && !self.undo.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.dragging() && !self.redo.is_empty()
    }

    /// Puts the step's values back (`back`) or forward: an object gets the value it had before or after, the materials
    /// their state before or after. Returns false for a step whose object is gone.
    fn apply_change(&mut self, change: &Change, back: bool) -> bool {
        match change {
            Change::Transform { id, channel, before, after } => self.put(*id, *channel, if back { *before } else { *after }),
            Change::Materials { before, after, .. } => {
                self.restore_materials(if back { before } else { after });
                true
            }
            Change::Environment { before, after } => {
                self.environment = if back { *before } else { *after };
                true
            }
            Change::Flag { target, before, after } => self.put_flag(*target, if back { *before } else { *after }),
            Change::Text { id, before, after } => self.put_text(*id, if back { before } else { after }),
            Change::Keys { before, after } => {
                self.restore_tracks(if back { before } else { after });
                true
            }
        }
    }

    /// Takes back the latest step: the object gets the value it had before. Returns whether there was one.
    pub(crate) fn undo(&mut self) -> bool {
        if self.dragging() {
            return false;
        }
        self.material_run = None;
        while let Some(change) = self.undo.pop() {
            if self.apply_change(&change, true) {
                self.redo.push(change);
                self.touch();
                return true;
            }
        }
        false
    }

    /// Puts back the step last undone: the object gets the value the drag gave it. Returns whether there was one.
    pub(crate) fn redo(&mut self) -> bool {
        if self.dragging() {
            return false;
        }
        self.material_run = None;
        while let Some(change) = self.redo.pop() {
            if self.apply_change(&change, false) {
                self.undo.push(change);
                self.touch();
                return true;
            }
        }
        false
    }

    /// Turns the Move tool on or off. Turning it off ends a drag in progress.
    pub(crate) fn set_move_mode(&mut self, on: bool) {
        if self.move_mode != on {
            self.end_drags();
            self.move_mode = on;
            self.gizmo_drag = None;
            if on {
                self.rotate_mode = false;
                self.ring_drag = None;
                self.scale_mode = false;
                self.scale_drag = None;
            }
            self.touch_view();
        }
    }

    /// Turns the Rotate tool on or off. Turning it on turns the Move tool off; turning it off ends a drag in progress.
    pub(crate) fn set_rotate_mode(&mut self, on: bool) {
        if self.rotate_mode != on {
            self.end_drags();
            self.rotate_mode = on;
            self.ring_drag = None;
            if on {
                self.move_mode = false;
                self.gizmo_drag = None;
                self.scale_mode = false;
                self.scale_drag = None;
            }
            self.touch_view();
        }
    }

    /// Turns the Scale tool on or off. Turning it on turns the Move and Rotate tools off; turning it off ends a drag
    /// in progress.
    pub(crate) fn set_scale_mode(&mut self, on: bool) {
        if self.scale_mode != on {
            self.end_drags();
            self.scale_mode = on;
            self.scale_drag = None;
            if on {
                self.move_mode = false;
                self.gizmo_drag = None;
                self.rotate_mode = false;
                self.ring_drag = None;
            }
            self.touch_view();
        }
    }

    /// Gives the object `id` the scale `scale`. A value that is not a number is refused and the others are held
    /// within [`SCALE_MIN`] and [`SCALE_MAX`], so an object never flattens to nothing or turns inside out. Returns
    /// whether the scale changed.
    pub(crate) fn set_scale(&mut self, id: u64, scale: V3) -> bool {
        if scale.iter().any(|value| !value.is_finite()) {
            return false;
        }
        let scale = scale.map(|value| value.clamp(SCALE_MIN, SCALE_MAX));
        match self.objects.iter_mut().find(|object| object.id == id) {
            Some(object) if object.scale != scale => {
                object.scale = scale;
                self.touch();
                true
            }
            _ => false,
        }
    }

    /// Gives the object `id` the rotation `rotation` (degrees about X, then Y, then Z). A value that is not a number
    /// is refused and the others are held within [`ROTATION_LIMIT`]. Returns whether the rotation changed.
    pub(crate) fn set_rotation(&mut self, id: u64, rotation: V3) -> bool {
        if rotation.iter().any(|value| !value.is_finite()) {
            return false;
        }
        let rotation = rotation.map(|value| value.clamp(-ROTATION_LIMIT, ROTATION_LIMIT));
        match self.objects.iter_mut().find(|object| object.id == id) {
            Some(object) if object.rotation != rotation => {
                object.rotation = rotation;
                self.touch();
                true
            }
            _ => false,
        }
    }

    /// Puts the object `id` at `position` (scene units). A value that is not a number is refused and the others are
    /// held within [`POSITION_LIMIT`]. Returns whether the position changed.
    pub(crate) fn set_position(&mut self, id: u64, position: V3) -> bool {
        if position.iter().any(|value| !value.is_finite()) {
            return false;
        }
        let position = position.map(|value| value.clamp(-POSITION_LIMIT, POSITION_LIMIT));
        match self.objects.iter_mut().find(|object| object.id == id) {
            Some(object) if object.position != position => {
                object.position = position;
                self.touch();
                true
            }
            _ => false,
        }
    }

    pub(crate) fn set_menu(&mut self, open: bool) {
        if self.menu_open != open {
            self.menu_open = open;
            self.touch_view();
        }
    }
}

fn scene_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.scene3d")
}

fn revision_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.scene3d.revision")
}

fn saved_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.scene3d.saved")
}

fn loaded_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.scene3d.loaded")
}

/// The saved copy of the texture library, kept apart from the scene's so that the images are written only when the
/// library changes, not every time the camera moves.
fn saved_textures_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.scene3d.saved_textures")
}

/// The saved copy of the fonts imported for 3D text (the font files, as base64 text), and the revision of them last written.
fn saved_fonts_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.scene3d.saved_fonts")
}

fn saved_fonts_revision_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.scene3d.saved_fonts_revision")
}

/// Adds the font file `bytes` to the text engine (and so to the Type tool's list) and keeps it with the saved scene, so that
/// 3D text set in it looks the same in a later session or on another machine. Returns the family names added; none when the
/// file holds no font that can be read.
pub(crate) fn import_font(bytes: Vec<u8>) -> Vec<String> {
    text3d::import_font(bytes)
}

/// How many imported fonts are in use this session but too large (or too many) to be saved with the scene.
pub(crate) fn unsaved_fonts() -> usize {
    text3d::unsaved_fonts()
}

/// Puts the fonts that came back from a saved scene in the text engine as soon as it is ready (it is not while the installed
/// fonts are still being read). Cheap when there is nothing to put.
pub(crate) fn prepare_fonts() {
    text3d::prepare();
}

/// Runs `f` on the scene, which lives in the egui context's memory for the session. The first time in a session the
/// scene saved by the last one (see [`remember`]) is put back, if there is one.
fn with_scene<R>(ctx: &egui::Context, f: impl FnOnce(&mut Scene) -> R) -> R {
    restore_once(ctx);
    ctx.data_mut(|data| f(data.get_temp_mut_or_insert_with(scene_id(), Scene::default)))
}

/// Puts back the scene saved by an earlier session, once. A saved copy that cannot be read or does not hold up to the
/// checks of [`Scene::from_saved`] is left, and the session starts with a new scene.
fn restore_once(ctx: &egui::Context) {
    if ctx.data(|data| data.get_temp::<bool>(loaded_id())).is_some() {
        return;
    }
    let saved = ctx.data_mut(|data| data.get_persisted::<String>(saved_id()));
    let textures = ctx.data_mut(|data| data.get_persisted::<String>(saved_textures_id()));
    // The fonts imported for 3D text come back before the scene, so that its text finds them (they are put in the text engine
    // once the installed fonts have been read).
    if let Some(fonts) = ctx.data_mut(|data| data.get_persisted::<String>(saved_fonts_id())) {
        text3d::fonts_restore(&fonts);
    }
    let restored = ctx.data_mut(|data| {
        data.insert_temp(loaded_id(), true);
        if let Some(scene) = saved.as_deref().and_then(|text| Scene::from_saved_with(text, textures.as_deref())) {
            data.insert_temp(scene_id(), scene);
            true
        } else {
            false
        }
    });
    // Stage 8B: the project's name and file come back with the scene (see `project`).
    project::restore_state(ctx, restored);
}

/// Keeps a saved copy of the scene (its objects, materials, selection and camera) in the egui memory that the
/// application writes to its `ui.ron` between sessions, whenever the scene has changed and no drag is in progress. The
/// texture library has a saved copy of its own, written only when the library has changed.
fn remember(ctx: &egui::Context) {
    let (text, textures) = with_scene(ctx, |scene| {
        if scene.revision == scene.saved_revision || scene.dragging() {
            return (None, None);
        }
        scene.saved_revision = scene.revision;
        let textures = (scene.textures_revision != scene.saved_textures_revision).then(|| {
            scene.saved_textures_revision = scene.textures_revision;
            scene.textures_saved()
        });
        (scene.to_saved(), textures)
    });
    if let Some(text) = text {
        ctx.data_mut(|data| data.insert_persisted(saved_id(), text));
    }
    if let Some(text) = textures {
        ctx.data_mut(|data| data.insert_persisted(saved_textures_id(), text));
    }
    let fonts = text3d::fonts_revision();
    if ctx.data(|data| data.get_temp::<u64>(saved_fonts_revision_id())) != Some(fonts) {
        ctx.data_mut(|data| {
            data.insert_temp(saved_fonts_revision_id(), fonts);
            data.insert_persisted(saved_fonts_id(), text3d::fonts_saved());
        });
    }
    // Stage 8B: the project's name, file and unsaved-changes flag are kept beside the scene.
    project::remember_state(ctx);
    // A text drawn while the installed fonts were still being read is empty: look again soon.
    if text3d::waiting() {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

/// The version of the saved scene's format.
const SAVE_VERSION: u32 = 1;
/// The most objects and materials a saved scene can hold: a file with more is not read.
const SAVED_OBJECT_LIMIT: usize = 5000;
const SAVED_MATERIAL_LIMIT: usize = 1000;

/// What is saved of a scene. The history, the open menu and the tools in use are not: a new session starts without them.
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedScene {
    version: u32,
    objects: Vec<Object3d>,
    materials: Vec<Material>,
    selected: Option<u64>,
    selected_material: Option<u64>,
    next_id: u64,
    next_material_id: u64,
    camera: Camera,
    #[serde(default)]
    selected_texture: Option<u64>,
    #[serde(default)]
    next_texture_id: u64,
    #[serde(default)]
    environment: Environment,
    #[serde(default)]
    lights: Vec<Light>,
    #[serde(default)]
    selected_light: Option<u64>,
    #[serde(default)]
    next_light_id: u64,
    #[serde(default)]
    cameras: Vec<SceneCamera>,
    #[serde(default)]
    selected_camera: Option<u64>,
    #[serde(default)]
    next_camera_id: u64,
    #[serde(default)]
    view_camera: Option<u64>,
    #[serde(default)]
    animation: Animation,
}

/// The version of a material library file's format.
const LIBRARY_VERSION: u32 = 1;

/// A material library file: the materials and the texture library (the text [`Scene::textures_saved`] makes).
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedLibrary {
    version: u32,
    materials: Vec<Material>,
    textures: String,
}

/// Holds a material's numbers within their limits, as a typed value is; false when one is not a number.
fn sanitize_material(material: &mut Material) -> bool {
    let values = [material.metallic, material.roughness, material.opacity, material.uv_scale[0], material.uv_scale[1], material.uv_offset[0], material.uv_offset[1], material.uv_rotation];
    if !values.iter().all(|value| value.is_finite()) {
        return false;
    }
    material.uv_scale = material.uv_scale.map(|value| value.clamp(UV_SCALE_MIN, UV_SCALE_MAX));
    material.uv_offset = material.uv_offset.map(|value| value.clamp(-UV_OFFSET_LIMIT, UV_OFFSET_LIMIT));
    material.uv_rotation = material.uv_rotation.clamp(-UV_ROTATION_LIMIT, UV_ROTATION_LIMIT);
    material.metallic = material.metallic.clamp(0.0, 1.0);
    material.roughness = material.roughness.clamp(0.0, 1.0);
    material.opacity = material.opacity.clamp(0.0, 1.0);
    material.name = material.name.chars().take(MATERIAL_NAME_LIMIT).collect();
    true
}

/// One texture of the saved library: its id, name and PNG (as base64 text).
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedTexture {
    id: u64,
    name: String,
    png: String,
}

impl Scene {
    /// The texture library as text to save (the images as PNG in base64).
    fn textures_saved(&self) -> String {
        use base64::Engine as _;
        let saved: Vec<SavedTexture> = self
            .textures
            .iter()
            .map(|texture| SavedTexture { id: texture.id, name: texture.image.name.clone(), png: base64::engine::general_purpose::STANDARD.encode(texture.image.png.as_slice()) })
            .collect();
        serde_json::to_string(&saved).unwrap_or_else(|_| "[]".to_owned())
    }

    /// The textures of a library [`Scene::textures_saved`] made. The text may have been changed or damaged, so a texture
    /// that cannot be read, is too large, is past the limits or repeats an id is left out, the others are kept.
    fn textures_from_saved(text: &str) -> Vec<TextureAsset> {
        use base64::Engine as _;
        let Ok(saved) = serde_json::from_str::<Vec<SavedTexture>>(text) else {
            return Vec::new();
        };
        let mut assets: Vec<TextureAsset> = Vec::new();
        let mut held = 0_usize;
        for item in saved.into_iter().take(TEXTURE_LIMIT) {
            let Ok(png) = base64::engine::general_purpose::STANDARD.decode(item.png.as_bytes()) else {
                continue;
            };
            if assets.iter().any(|own| own.id == item.id) || held + png.len() > TEXTURE_BYTES_LIMIT || !png.starts_with(&PNG_SIGNATURE) {
                continue;
            }
            let Ok((width, height, pixels)) = decode_rgba(&png) else {
                continue;
            };
            if width.max(height) > TEXTURE_MAX_SIDE {
                continue;
            }
            held += png.len();
            let name: String = item.name.chars().take(NAME_LIMIT).collect();
            assets.push(TextureAsset { id: item.id, image: TextureImage { name, width, height, rgba: Arc::new(pixels), png: Arc::new(png) } });
        }
        assets
    }

    /// The scene as text to save.
    fn to_saved(&self) -> Option<String> {
        let saved = SavedScene {
            version: SAVE_VERSION,
            objects: self.objects.clone(),
            materials: self.materials.clone(),
            selected: self.selected,
            selected_material: self.selected_material,
            next_id: self.next_id,
            next_material_id: self.next_material_id,
            camera: self.camera.clone(),
            selected_texture: self.selected_texture,
            next_texture_id: self.next_texture_id,
            environment: self.environment,
            lights: self.lights.clone(),
            selected_light: self.selected_light,
            next_light_id: self.next_light_id,
            cameras: self.cameras.clone(),
            selected_camera: self.selected_camera,
            next_camera_id: self.next_camera_id,
            view_camera: self.view_camera,
            animation: self.animation.clone(),
        };
        serde_json::to_string(&saved).ok()
    }

    /// A scene from text [`Scene::to_saved`] made. The text may have been changed or damaged since, so it is checked as
    /// a typed value is: numbers that are not numbers refuse the whole scene, the others are held within their limits,
    /// an id given twice refuses it, and a material or a selection that is not there is dropped.
    fn from_saved(text: &str) -> Option<Scene> {
        Self::from_saved_with(text, None)
    }

    /// [`Scene::from_saved`] with the saved texture library (see [`Scene::textures_saved`]), if there is one. A material
    /// whose texture is not in the library comes back with a plain colour.
    fn from_saved_with(text: &str, textures: Option<&str>) -> Option<Scene> {
        let saved: SavedScene = serde_json::from_str(text).ok()?;
        if saved.version != SAVE_VERSION || saved.objects.len() > SAVED_OBJECT_LIMIT || saved.materials.len() > SAVED_MATERIAL_LIMIT {
            return None;
        }
        let mut materials = saved.materials;
        for material in &mut materials {
            let uv_values = [material.uv_scale[0], material.uv_scale[1], material.uv_offset[0], material.uv_offset[1], material.uv_rotation];
            if !(material.metallic.is_finite() && material.roughness.is_finite() && material.opacity.is_finite() && uv_values.iter().all(|value| value.is_finite())) {
                return None;
            }
            material.uv_scale = material.uv_scale.map(|value| value.clamp(UV_SCALE_MIN, UV_SCALE_MAX));
            material.uv_offset = material.uv_offset.map(|value| value.clamp(-UV_OFFSET_LIMIT, UV_OFFSET_LIMIT));
            material.uv_rotation = material.uv_rotation.clamp(-UV_ROTATION_LIMIT, UV_ROTATION_LIMIT);
            material.metallic = material.metallic.clamp(0.0, 1.0);
            material.roughness = material.roughness.clamp(0.0, 1.0);
            material.opacity = material.opacity.clamp(0.0, 1.0);
            material.name = material.name.chars().take(MATERIAL_NAME_LIMIT).collect();
        }
        let library = textures.map(Self::textures_from_saved).unwrap_or_default();
        for material in &mut materials {
            material.texture = material.texture.filter(|id| library.iter().any(|texture| texture.id == *id));
        }
        let mut material_ids: Vec<u64> = materials.iter().map(|material| material.id).collect();
        material_ids.sort_unstable();
        if material_ids.windows(2).any(|pair| pair[0] == pair[1]) {
            return None;
        }
        let mut objects = saved.objects;
        for object in &mut objects {
            if ![object.position, object.rotation, object.scale].iter().flatten().all(|value| value.is_finite()) {
                return None;
            }
            object.position = object.position.map(|value| value.clamp(-POSITION_LIMIT, POSITION_LIMIT));
            object.rotation = object.rotation.map(|value| value.clamp(-ROTATION_LIMIT, ROTATION_LIMIT));
            object.scale = object.scale.map(|value| value.clamp(SCALE_MIN, SCALE_MAX));
            object.name = object.name.chars().take(NAME_LIMIT).collect();
            object.material = object.material.filter(|id| material_ids.binary_search(id).is_ok());
            // A 3D text always has its settings, any other shape none; settings that are damaged refuse the scene as a bad number does.
            object.text = match (object.primitive == Primitive::Text, object.text.take()) {
                (true, Some(props)) => Some(props.checked()?.keep_materials(&material_ids)),
                (true, None) => Some(TextProps::default()),
                (false, _) => None,
            };
        }
        let mut object_ids: Vec<u64> = objects.iter().map(|object| object.id).collect();
        object_ids.sort_unstable();
        if object_ids.windows(2).any(|pair| pair[0] == pair[1]) {
            return None;
        }
        // A light with a number that is not a number, or an id given twice, is left out; the others are kept.
        let mut lights: Vec<Light> = Vec::new();
        for mut light in saved.lights.into_iter().take(LIGHT_LIMIT) {
            if sanitize_light(&mut light) && !lights.iter().any(|own| own.id == light.id) {
                lights.push(light);
            }
        }
        let selected_light = saved.selected_light.filter(|id| lights.iter().any(|light| light.id == *id));
        let next_light_id = saved.next_light_id.max(lights.iter().map(|light| light.id.saturating_add(1)).max().unwrap_or(1)).max(1);
        // A camera with a number that is not a number, or an id given twice, is left out; the others are kept.
        let mut cameras: Vec<SceneCamera> = Vec::new();
        for mut camera in saved.cameras.into_iter().take(CAMERA_LIMIT) {
            if sanitize_camera(&mut camera) && !cameras.iter().any(|own| own.id == camera.id) {
                cameras.push(camera);
            }
        }
        let has_camera = |id: &u64| cameras.iter().any(|camera| camera.id == *id);
        let selected_camera = saved.selected_camera.filter(has_camera);
        let view_camera = saved.view_camera.filter(has_camera);
        let next_camera_id = saved.next_camera_id.max(cameras.iter().map(|camera| camera.id.saturating_add(1)).max().unwrap_or(1)).max(1);
        let camera_ids: Vec<u64> = cameras.iter().map(|camera| camera.id).collect();
        let light_ids: Vec<(u64, LightKind)> = lights.iter().map(|light| (light.id, light.kind)).collect();
        let camera = saved.camera;
        let camera_ok = camera.yaw.is_finite() && camera.pitch.is_finite() && camera.distance.is_finite() && camera.distance > 0.0 && camera.distance <= 100_000.0 && camera.target.iter().all(|value| value.is_finite());
        Some(Scene {
            selected: saved.selected.filter(|id| object_ids.binary_search(id).is_ok()),
            selected_material: saved.selected_material.filter(|id| material_ids.binary_search(id).is_ok()),
            next_id: saved.next_id.max(object_ids.last().map_or(1, |id| id.saturating_add(1))),
            next_material_id: saved.next_material_id.max(material_ids.last().map_or(1, |id| id.saturating_add(1))),
            selected_texture: saved.selected_texture.filter(|id| library.iter().any(|texture| texture.id == *id)),
            next_texture_id: saved.next_texture_id.max(library.iter().map(|texture| texture.id).max().map_or(1, |id| id.saturating_add(1))).max(1),
            textures: library,
            camera: if camera_ok { camera } else { Camera::default() },
            environment: saved.environment.checked(),
            lights,
            selected_light,
            next_light_id,
            cameras,
            selected_camera,
            next_camera_id,
            view_camera,
            animation: saved.animation.checked(&object_ids, &camera_ids, &light_ids),
            objects,
            materials,
            revision: 1,
            content_revision: 1,
            saved_revision: 1,
            textures_revision: 1,
            saved_textures_revision: 1,
            ..Scene::default()
        })
    }
}

/// What the canvas region's version holds of the scene: 0 outside Motion, else the scene's revision (1 before the
/// viewport has drawn). A change of the scene or the camera moves it, so the dock redraws the canvas.
pub(crate) fn stamp(app: &LabsGraphicsApp) -> u64 {
    if !active(app) {
        return 0;
    }
    app.ctx().data(|data| data.get_temp::<u64>(revision_id())).map_or(1, |revision| revision.wrapping_add(2))
}

/// Runs `f` on the scene from outside the viewport (the Hierarchy panel, the Add Object menu) and publishes the new
/// revision, so the canvas region redraws. `f` must not touch the context: the scene lives under its lock.
fn edit<R>(ctx: &egui::Context, f: impl FnOnce(&mut Scene) -> R) -> R {
    let (result, revision) = with_scene(ctx, |scene| {
        let result = f(scene);
        (result, scene.revision)
    });
    ctx.data_mut(|data| data.insert_temp(revision_id(), revision));
    remember(ctx);
    result
}

/// A change the Hierarchy panel or the Add Object menu asks for. It is collected while the interface is drawn and run
/// afterwards by [`apply`], because the scene cannot be borrowed while widgets read the context.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Add(Primitive),
    /// The settings of a 3D text object (see [`TextProps`]).
    EditText(u64, TextProps),
    Select(Option<u64>),
    Rename(u64, String),
    Show(u64, bool),
    Delete(u64),
    Menu(bool),
    Move(bool),
    SetPosition(u64, V3),
    Rotate(bool),
    SetRotation(u64, V3),
    Scale(bool),
    SetScale(u64, V3),
    NewMaterial,
    SelectMaterial(Option<u64>),
    RenameMaterial(u64, String),
    EditMaterial(u64, MaterialProps),
    DeleteMaterial(u64),
    /// Makes a copy of the material (selected afterwards).
    DuplicateMaterial(u64),
    /// Gives every object the material.
    AssignMaterialToAll(u64),
    /// The objects, then the material they are given.
    AssignMaterialToMany(Vec<u64>, u64),
    /// The pointer is up: the next change of a material's values is a step of the history of its own.
    EndMaterialRun,
    /// The object, then the material it is given (none takes it away).
    AssignMaterial(u64, Option<u64>),
    SelectTexture(Option<u64>),
    DeleteTexture(u64),
    RenameTexture(u64, String),
    DuplicateTexture(u64),
    /// The material, then the texture it is given (none takes it away).
    SetMaterialTexture(u64, Option<u64>),
    /// The material, then its texture coordinates.
    EditUv(u64, UvProps),
    /// The scene's environment (see [`Environment`]).
    EditEnvironment(Environment),
    /// A shadow switch of a light or an object (a step of the history).
    SetShadowFlag(FlagTarget, bool),
    AddCamera(CameraMode),
    SelectCamera(Option<u64>),
    RenameCamera(u64, String),
    EditCamera(u64, CameraProps),
    SetCameraMode(u64, CameraMode),
    DeleteCamera(u64),
    /// Look through the camera (none: back to the scene view).
    ViewCamera(Option<u64>),
    AddLight(LightKind),
    SelectLight(Option<u64>),
    RenameLight(u64, String),
    EditLight(u64, LightProps),
    ShowLight(u64, bool),
    DeleteLight(u64),
    /// Stage 7A: keys the selected object's (Stage 7C: or selected camera's, Stage 7D: or selected light's) channels at the playhead.
    AnimAddKeys(Vec<Channel>),
    AnimSelectKey(Option<KeyRef>),
    AnimDeleteKey,
    AnimSetTime(f32),
    AnimPlay(bool),
    AnimStop,
    AnimTick(f32),
    AnimDuration(f32),
    AnimLoop(bool),
    /// Stage 7B: the interpolation of the selected object's (camera's, light's) track for the channel.
    AnimSetInterp(Channel, Interp),
}

/// Runs `action` on the scene and asks for a new frame.
pub(crate) fn apply(ctx: &egui::Context, action: Action) {
    edit(ctx, |scene| match action {
        Action::Add(primitive) => {
            scene.add(primitive);
        }
        Action::EditText(id, props) => {
            scene.set_text(id, props);
        }
        Action::Select(id) => scene.select(id),
        Action::Rename(id, name) => scene.rename(id, &name),
        Action::Show(id, visible) => scene.set_visible(id, visible),
        Action::Delete(id) => {
            scene.remove(id);
        }
        Action::Menu(open) => scene.set_menu(open),
        Action::Move(on) => scene.set_move_mode(on),
        Action::NewMaterial => {
            scene.create_material();
        }
        Action::SelectMaterial(id) => scene.select_material(id),
        Action::RenameMaterial(id, name) => scene.rename_material(id, &name),
        Action::EditMaterial(id, props) => {
            scene.set_material(id, props);
        }
        Action::DeleteMaterial(id) => {
            scene.delete_material(id);
        }
        Action::DuplicateMaterial(id) => {
            scene.duplicate_material(id);
        }
        Action::AssignMaterialToAll(id) => {
            scene.assign_material_to_all(id);
        }
        Action::AssignMaterialToMany(ids, material) => {
            scene.assign_material_many(&ids, material);
        }
        Action::AssignMaterial(id, material) => {
            scene.assign_material(id, material);
        }
        Action::EndMaterialRun => scene.end_material_run(),
        Action::SelectTexture(id) => scene.select_texture(id),
        Action::DeleteTexture(id) => {
            scene.delete_texture(id);
        }
        Action::RenameTexture(id, name) => scene.rename_texture(id, &name),
        Action::DuplicateTexture(id) => {
            // A refusal (library full) leaves the library as it was; the panel disables the button when full.
            let _ = scene.duplicate_texture(id);
        }
        Action::SetMaterialTexture(material, texture) => {
            scene.set_material_texture(material, texture);
        }
        Action::EditUv(id, uv) => {
            scene.set_material_uv(id, uv);
        }
        Action::EditEnvironment(environment) => {
            scene.set_environment(environment);
        }
        Action::SetShadowFlag(target, value) => {
            scene.set_shadow_flag(target, value);
        }
        Action::AddCamera(mode) => {
            scene.add_camera(mode);
        }
        Action::SelectCamera(id) => scene.select_camera(id),
        Action::RenameCamera(id, name) => scene.rename_camera(id, &name),
        Action::EditCamera(id, props) => {
            scene.set_camera(id, props);
        }
        Action::SetCameraMode(id, mode) => scene.set_camera_mode(id, mode),
        Action::DeleteCamera(id) => {
            scene.delete_camera(id);
        }
        Action::ViewCamera(id) => scene.set_view_camera(id),
        Action::AddLight(kind) => {
            scene.add_light(kind);
        }
        Action::SelectLight(id) => scene.select_light(id),
        Action::RenameLight(id, name) => scene.rename_light(id, &name),
        Action::EditLight(id, props) => {
            scene.set_light(id, props);
        }
        Action::ShowLight(id, visible) => scene.set_light_visible(id, visible),
        Action::DeleteLight(id) => {
            scene.delete_light(id);
        }
        Action::AnimAddKeys(channels) => {
            if let Some(target) = scene.animation_target() {
                scene.add_keyframes(target, &channels);
            }
        }
        Action::AnimSelectKey(key) => scene.select_key(key),
        Action::AnimDeleteKey => {
            scene.delete_selected_key();
        }
        Action::AnimSetTime(time) => scene.set_time(time),
        Action::AnimPlay(on) => scene.set_playing(on),
        Action::AnimStop => scene.stop_playback(),
        Action::AnimTick(dt) => scene.tick(dt),
        Action::AnimDuration(duration) => scene.set_duration(duration),
        Action::AnimLoop(on) => scene.set_looping(on),
        Action::AnimSetInterp(channel, interp) => {
            if let Some(target) = scene.animation_target() {
                scene.set_interp(target, channel, interp);
            }
        }
        Action::Scale(on) => scene.set_scale_mode(on),
        Action::SetScale(id, value) => {
            scene.set_scale(id, value);
        }
        Action::Rotate(on) => scene.set_rotate_mode(on),
        Action::SetRotation(id, rotation) => {
            scene.set_rotation(id, rotation);
        }
        Action::SetPosition(id, position) => {
            scene.set_position(id, position);
        }
    });
    ctx.request_repaint();
}

/// Puts a decoded image in the scene's texture library (see [`decode_texture`]) and returns its id, or says why it cannot
/// (the library is full). A step of Edit › Undo and Redo.
pub(crate) fn import_texture(ctx: &egui::Context, image: TextureImage) -> Result<u64, String> {
    let result = edit(ctx, |scene| scene.import_texture(image));
    ctx.request_repaint();
    result
}

/// The scene's materials and textures as the text of a library file, if there are any.
pub(crate) fn library_text(ctx: &egui::Context) -> Option<String> {
    with_scene(ctx, |scene| scene.library_saved())
}

/// Adds the materials and textures of a library file to the scene (see [`Scene::import_library`]) and returns how many
/// materials came in, or says why not. A step of Edit › Undo and Redo.
pub(crate) fn import_library_text(ctx: &egui::Context, text: &str) -> Result<usize, String> {
    let result = edit(ctx, |scene| scene.import_library(text));
    ctx.request_repaint();
    result
}

/// Whether `id` is Edit › Undo (true) or Redo (false); no other command is the history's.
fn history_command(id: &str) -> Option<bool> {
    match id {
        "edit.undo" => Some(true),
        "edit.redo" => Some(false),
        _ => None,
    }
}

/// Edit › Undo and Redo while Motion is current: they take back and put back the scene's steps, the finished drags of
/// the Move, Rotate and Scale tools, as the Pen's hooks do for a path being drawn (`vector_ui::pen_history_step`), so
/// the menu, the keyboard and automation all reach them. `None` when `id` is not Undo or Redo, Motion is not current
/// or the scene has no step to take, which leaves the command to the document's History as before.
pub(crate) fn history_step(app: &mut LabsGraphicsApp, id: &str) -> Option<Result<(), String>> {
    let undo = history_command(id)?;
    if !active(app) {
        return None;
    }
    let ctx = app.ctx().clone();
    let done = edit(&ctx, |scene| if undo { scene.undo() } else { scene.redo() });
    if !done {
        return None;
    }
    ctx.request_repaint();
    Some(Ok(()))
}

/// Whether [`history_step`] decides if `id` is enabled: `Some(true)` while Motion is current and the scene has a step to
/// take, otherwise `None`, which leaves the state to the document's History.
pub(crate) fn history_enabled(app: &LabsGraphicsApp, id: &str) -> Option<bool> {
    let undo = history_command(id)?;
    if !active(app) {
        return None;
    }
    with_scene(app.ctx(), |scene| if undo { scene.can_undo() } else { scene.can_redo() }).then_some(true)
}

/// One object as the Hierarchy panel lists it.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub id: u64,
    pub name: String,
    pub primitive: Primitive,
    pub visible: bool,
    pub position: V3,
    pub rotation: V3,
    pub scale: V3,
    pub material: Option<u64>,
    pub casts_shadow: bool,
    pub receives_shadow: bool,
    pub text: Option<TextProps>,
}

/// What the Hierarchy panel shows: the objects in scene order and the selected one.
#[derive(Clone, Debug)]
pub(crate) struct Outline {
    pub rows: Vec<Row>,
    pub selected: Option<u64>,
    pub materials: Vec<Material>,
    pub selected_material: Option<u64>,
    pub textures: Vec<TextureAsset>,
    pub selected_texture: Option<u64>,
    pub environment: Environment,
    pub lights: Vec<Light>,
    pub selected_light: Option<u64>,
    pub cameras: Vec<SceneCamera>,
    pub selected_camera: Option<u64>,
    pub view_camera: Option<u64>,
    pub animation: Animation,
}

/// The scene's objects, copied out for the Hierarchy panel to draw.
pub(crate) fn outline(ctx: &egui::Context) -> Outline {
    with_scene(ctx, |scene| Outline {
        rows: scene
            .objects
            .iter()
            .map(|object| Row { id: object.id, name: object.name.clone(), primitive: object.primitive, visible: object.visible, position: object.position, rotation: object.rotation, scale: object.scale, material: object.material, casts_shadow: object.casts_shadow, receives_shadow: object.receives_shadow, text: object.text.clone() })
            .collect(),
        selected: scene.selected,
        materials: scene.materials.clone(),
        selected_material: scene.selected_material,
        textures: scene.textures.clone(),
        selected_texture: scene.selected_texture,
        environment: scene.environment,
        lights: scene.lights.clone(),
        selected_light: scene.selected_light,
        cameras: scene.cameras.clone(),
        selected_camera: scene.selected_camera,
        view_camera: scene.view_camera,
        animation: scene.animation.clone(),
    })
}

// ----------------------------------------------------------------------------- image textures

/// The most pixels along either side of a texture kept in the scene: a larger image is shrunk to this on import.
pub(crate) const TEXTURE_MAX_SIDE: usize = 1024;
/// The most textures the scene holds, and the most bytes their saved (PNG) copies take together. The saved copies go
/// into the application's `ui.ron`, so they are bounded.
pub(crate) const TEXTURE_LIMIT: usize = 16;
pub(crate) const TEXTURE_BYTES_LIMIT: usize = 12 * 1024 * 1024;
/// The largest image file that is read as a texture.
const TEXTURE_SOURCE_LIMIT: usize = 32 * 1024 * 1024;
/// How far a material's texture can be scaled (as a repeat count), moved and turned.
pub(crate) const UV_SCALE_MIN: f32 = 0.01;
pub(crate) const UV_SCALE_MAX: f32 = 100.0;
pub(crate) const UV_OFFSET_LIMIT: f32 = 100.0;
pub(crate) const UV_ROTATION_LIMIT: f32 = 3600.0;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const JPEG_SIGNATURE: [u8; 3] = [0xFF, 0xD8, 0xFF];

/// A decoded texture image: 8-bit RGBA pixels (straight alpha, rows from the top) and the PNG that is saved with the
/// scene. Never changed once made, so copies share the bytes.
#[derive(Clone, PartialEq)]
pub(crate) struct TextureImage {
    pub name: String,
    pub width: usize,
    pub height: usize,
    pub rgba: Arc<Vec<u8>>,
    pub png: Arc<Vec<u8>>,
}

impl std::fmt::Debug for TextureImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TextureImage({:?}, {}x{})", self.name, self.width, self.height)
    }
}

/// A texture in the scene's library. The `id` is given once, never changes and is never given to another texture,
/// even after a delete.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextureAsset {
    pub id: u64,
    pub image: TextureImage,
}

impl TextureAsset {
    /// The name the lists show.
    pub(crate) fn label(&self) -> &str {
        if self.image.name.is_empty() { "Untitled Texture" } else { self.image.name.as_str() }
    }
}

/// What the Materials panel edits of how a material's texture sits on a surface. `scale` is how many times the image
/// repeats across the surface (2 shows it twice), `offset` moves it (right and up when positive) as a share of the image,
/// `rotation` turns it counter-clockwise, in degrees, about the middle of the surface's mapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct UvProps {
    pub scale: [f32; 2],
    pub offset: [f32; 2],
    pub rotation: f32,
}

impl Default for UvProps {
    fn default() -> Self {
        Self { scale: [1.0; 2], offset: [0.0; 2], rotation: 0.0 }
    }
}

/// Reads PNG or JPEG bytes as a texture: the type is told by the file's first bytes (not its name), the decoder is
/// bounded, an image larger than [`TEXTURE_MAX_SIDE`] is shrunk, and a PNG copy is made for saving. The error is a
/// sentence for the status line.
pub(crate) fn decode_texture(file_name: &str, bytes: &[u8]) -> Result<TextureImage, String> {
    let name = std::path::Path::new(file_name).file_name().and_then(|own| own.to_str()).unwrap_or(file_name);
    let name: String = name.chars().take(NAME_LIMIT).collect();
    if bytes.len() > TEXTURE_SOURCE_LIMIT {
        return Err(format!("{name}: the file is larger than {} MB", TEXTURE_SOURCE_LIMIT / (1024 * 1024)));
    }
    if !(bytes.starts_with(&PNG_SIGNATURE) || bytes.starts_with(&JPEG_SIGNATURE)) {
        return Err(format!("{name}: only PNG and JPEG images can be used as textures"));
    }
    let (width, height, pixels) = decode_rgba(bytes).map_err(|why| format!("{name}: {why}"))?;
    let (width, height, pixels) = shrink_to_fit(width, height, pixels);
    let png = encode_png(width, height, &pixels).map_err(|why| format!("{name}: {why}"))?;
    Ok(TextureImage { name, width, height, rgba: Arc::new(pixels), png: Arc::new(png) })
}

/// The pixels of an encoded image as 8-bit RGBA, with the decoder held to a size it can be trusted with.
fn decode_rgba(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let options = labsgraphics_codecs::DecodeOptions {
        limits: labsgraphics_codecs::Limits { max_width: 8192, max_height: 8192, max_pixels: 32_000_000, max_alloc: 256_000_000 },
        ..Default::default()
    };
    let image = labsgraphics_codecs::decode_with(bytes, &options).map_err(|error| error.to_string())?;
    let rgba = image.convert(labsgraphics_codecs::ChannelLayout::Rgba, labsgraphics_codecs::SampleType::U8);
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    if width == 0 || height == 0 || rgba.data().len() != width * height * 4 {
        return Err("the image could not be read".to_owned());
    }
    Ok((width, height, rgba.data().to_vec()))
}

fn encode_png(width: usize, height: usize, pixels: &[u8]) -> Result<Vec<u8>, String> {
    let image = labsgraphics_codecs::Image::from_raw(width as u32, height as u32, labsgraphics_codecs::ChannelLayout::Rgba, labsgraphics_codecs::SampleType::U8, pixels.to_vec())
        .map_err(|error| error.to_string())?;
    labsgraphics_codecs::encode(&image, labsgraphics_codecs::Format::Png, &Default::default()).map_err(|error| error.to_string())
}

/// `pixels` (RGBA, `width` by `height`) as they are when the longer side is at most [`TEXTURE_MAX_SIDE`], else shrunk to
/// that by averaging the source pixels each new pixel covers.
fn shrink_to_fit(width: usize, height: usize, pixels: Vec<u8>) -> (usize, usize, Vec<u8>) {
    let longest = width.max(height);
    if longest <= TEXTURE_MAX_SIDE {
        return (width, height, pixels);
    }
    let factor = longest as f32 / TEXTURE_MAX_SIDE as f32;
    let new_width = ((width as f32 / factor).round() as usize).clamp(1, TEXTURE_MAX_SIDE);
    let new_height = ((height as f32 / factor).round() as usize).clamp(1, TEXTURE_MAX_SIDE);
    let mut out = vec![0_u8; new_width * new_height * 4];
    for y in 0..new_height {
        let (top, bottom) = (y * height / new_height, (((y + 1) * height).div_ceil(new_height)).min(height));
        let bottom = bottom.max(top + 1);
        for x in 0..new_width {
            let (left, right) = (x * width / new_width, (((x + 1) * width).div_ceil(new_width)).min(width));
            let right = right.max(left + 1);
            let mut sum = [0_u32; 4];
            for source_y in top..bottom {
                for source_x in left..right {
                    let at = (source_y * width + source_x) * 4;
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(pixels[at + channel]);
                    }
                }
            }
            let count = ((bottom - top) * (right - left)) as u32;
            let at = (y * new_width + x) * 4;
            for (channel, total) in sum.iter().enumerate() {
                out[at + channel] = ((total + count / 2) / count) as u8;
            }
        }
    }
    (new_width, new_height, out)
}

/// The texture coordinates of a material's `uv` after its scale, turn and offset (see [`UvProps`]): the surface's own
/// coordinates are scaled and turned about the middle of the image, then moved.
fn transform_uv(uv: [f32; 2], scale: [f32; 2], offset: [f32; 2], rotation: f32) -> [f32; 2] {
    let q = [(uv[0] - 0.5) * scale[0], (uv[1] - 0.5) * scale[1]];
    let (sin, cos) = rotation.to_radians().sin_cos();
    let turned = [cos * q[0] - sin * q[1], sin * q[0] + cos * q[1]];
    [turned[0] + 0.5 - offset[0], turned[1] + 0.5 + offset[1]]
}

/// A cube face's coordinates for the point `p` of a face with outward `normal`: the image is upright and not mirrored
/// seen from outside (on a top or bottom face its top edge is away from a viewer at the front).
fn cube_uv(p: V3, normal: V3) -> [f32; 2] {
    let [nx, ny, nz] = normal;
    if nx.abs() >= ny.abs() && nx.abs() >= nz.abs() {
        [if nx > 0.0 { 0.5 - p[2] } else { 0.5 + p[2] }, 0.5 - p[1]]
    } else if ny.abs() >= nz.abs() {
        [0.5 + p[0], if ny > 0.0 { 0.5 + p[2] } else { 0.5 - p[2] }]
    } else {
        [if nz > 0.0 { 0.5 + p[0] } else { 0.5 - p[0] }, 0.5 - p[1]]
    }
}

/// Where each corner of one face of `primitive` sits in the image, before the material's own scale, turn and offset.
/// `points` are the face's corners in the mesh's own space and `normal` its outward unit normal. A cube face, the plane
/// and the flat ends of the cylinder and cone show the whole image; the sphere, the sides of the cylinder and cone and
/// the torus wrap it round (longitude across with the middle of the image facing +Z, latitude or height down), a face over the wrap line taking coordinates
/// past 1 so that the image runs on across it (the texture repeats), and a point on the axis (a pole or the cone's tip)
/// taking the middle of its face's other corners.
fn face_uvs(primitive: Primitive, points: &[V3], normal: V3) -> Vec<[f32; 2]> {
    let (mut uvs, wrap) = raw_uvs(primitive, points, normal);
    // A point on the axis has no longitude of its own.
    let on_axis: Vec<bool> = points.iter().map(|p| wrap[0] && primitive != Primitive::Torus && p[0].abs() < 1e-5 && p[2].abs() < 1e-5).collect();
    for (axis, wraps) in wrap.iter().enumerate() {
        if *wraps {
            unwrap_axis(&mut uvs, &on_axis, axis);
        }
    }
    let others: Vec<f32> = uvs.iter().zip(&on_axis).filter(|(_, axis_point)| !**axis_point).map(|(uv, _)| uv[0]).collect();
    if !others.is_empty() {
        let middle = others.iter().sum::<f32>() / others.len() as f32;
        for (uv, axis_point) in uvs.iter_mut().zip(&on_axis) {
            if *axis_point {
                uv[0] = middle;
            }
        }
    }
    uvs
}

/// The coordinates of a face's corners before the wrap line is dealt with, and which of the two axes wrap round.
fn raw_uvs(primitive: Primitive, points: &[V3], normal: V3) -> (Vec<[f32; 2]>, [bool; 2]) {
    let longitude = |p: V3| 0.75 - p[2].atan2(p[0]) / std::f32::consts::TAU;
    let flat_end = normal[1].abs() > 0.99;
    let end_uv = |p: V3| if normal[1] > 0.0 { [0.5 + p[0], 0.5 + p[2]] } else { [0.5 + p[0], 0.5 - p[2]] };
    match primitive {
        Primitive::Cube => (points.iter().map(|p| cube_uv(*p, normal)).collect(), [false; 2]),
        Primitive::Plane => (points.iter().map(|p| [0.5 + p[0] / (2.0 * PLANE_HALF), 0.5 + p[2] / (2.0 * PLANE_HALF)]).collect(), [false; 2]),
        // Text lies in the XY plane: one image repeat per two scene units across and up.
        Primitive::Text => (points.iter().map(|p| [0.5 + p[0] * 0.5, 0.5 - p[1] * 0.5]).collect(), [false; 2]),
        Primitive::Cylinder | Primitive::Cone if flat_end => (points.iter().map(|p| end_uv(*p)).collect(), [false; 2]),
        Primitive::Cylinder | Primitive::Cone => (points.iter().map(|p| [longitude(*p), 0.5 - p[1] / (2.0 * ROUND_HALF_HEIGHT)]).collect(), [true, false]),
        Primitive::Sphere => (points.iter().map(|p| [longitude(*p), (p[1] / SPHERE_RADIUS).clamp(-1.0, 1.0).acos() / std::f32::consts::PI]).collect(), [true, false]),
        Primitive::Torus => (
            points
                .iter()
                .map(|p| {
                    let reach = (p[0] * p[0] + p[2] * p[2]).sqrt();
                    [longitude(*p), 0.5 - p[1].atan2(reach - TORUS_MAJOR) / std::f32::consts::TAU]
                })
                .collect(),
            [true, true],
        ),
    }
}

/// Makes the values of `axis` run on across the wrap line when a face's corners lie on both sides of it (they span more
/// than half the image): the ones on the low side take 1 more. Corners on the axis are left out of the decision and the change.
fn unwrap_axis(uvs: &mut [[f32; 2]], on_axis: &[bool], axis: usize) {
    let own: Vec<f32> = uvs.iter().zip(on_axis).filter(|(_, axis_point)| !**axis_point).map(|(uv, _)| uv[axis]).collect();
    let (low, high) = own.iter().fold((f32::MAX, f32::MIN), |(low, high), value| (low.min(*value), high.max(*value)));
    if high - low > 0.5 {
        for (uv, axis_point) in uvs.iter_mut().zip(on_axis) {
            if !*axis_point && uv[axis] < 0.5 {
                uv[axis] += 1.0;
            }
        }
    }
}

/// One face drawn with an image: triangles with their own screen points and image coordinates. A big face is cut into
/// smaller triangles in the scene before it is projected, so that the image keeps its perspective across it instead of
/// bending along one diagonal.
struct TexturedFace {
    texture: u64,
    vertices: Vec<(Pos2, [f32; 2])>,
}

/// How many times a face's triangles are halved, by the room its outline takes on the screen.
fn subdivision_level(points: &[Pos2]) -> u32 {
    let bounds = Rect::from_points(points);
    match bounds.width().max(bounds.height()) {
        size if size < 48.0 => 0,
        size if size < 120.0 => 1,
        size if size < 300.0 => 2,
        _ => 3,
    }
}

type Corner = (V3, [f32; 2]);

/// Adds the triangle `corners` (scene points with their image coordinates) to `out`, cut `level` times into four.
fn push_triangle(out: &mut Vec<(Pos2, [f32; 2])>, projector: &Projector, corners: [Corner; 3], level: u32) {
    if level == 0 {
        let projected: Vec<(Pos2, [f32; 2])> = corners.iter().filter_map(|(point, uv)| projector.project(*point).map(|(screen, _)| (screen, *uv))).collect();
        if projected.len() == 3 {
            out.extend(projected);
        }
        return;
    }
    let middle = |a: Corner, b: Corner| -> Corner { (scale(0.5, add(a.0, b.0)), [(a.1[0] + b.1[0]) * 0.5, (a.1[1] + b.1[1]) * 0.5]) };
    let [a, b, c] = corners;
    let (ab, bc, ca) = (middle(a, b), middle(b, c), middle(c, a));
    for part in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
        push_triangle(out, projector, part, level - 1);
    }
}

/// The textured triangles of a face whose corners in the scene are `corners`, with image coordinates `uvs` and outline
/// `outline` on the screen.
fn textured_face(texture: u64, corners: &[V3], uvs: &[[f32; 2]], outline: &[Pos2], projector: &Projector) -> TexturedFace {
    let level = subdivision_level(outline);
    let with_uv: Vec<Corner> = corners.iter().copied().zip(uvs.iter().copied()).collect();
    let mut vertices = Vec::new();
    if level == 0 {
        for index in 1..with_uv.len() - 1 {
            push_triangle(&mut vertices, projector, [with_uv[0], with_uv[index], with_uv[index + 1]], 0);
        }
    } else {
        let middle_uv = [uvs.iter().map(|uv| uv[0]).sum::<f32>() / uvs.len() as f32, uvs.iter().map(|uv| uv[1]).sum::<f32>() / uvs.len() as f32];
        let middle: Corner = (centre(corners), middle_uv);
        for index in 0..with_uv.len() {
            push_triangle(&mut vertices, projector, [middle, with_uv[index], with_uv[(index + 1) % with_uv.len()]], level);
        }
    }
    TexturedFace { texture, vertices }
}

/// The textured triangles for one face of `primitive` seen through `projector`, when its surface has a texture: `local` are
/// the face's corners in the mesh's own space and `world` the same corners in the scene.
fn textured_for(surface: &Surface, primitive: Primitive, local: &[V3], world: &[V3], outline: &[Pos2], projector: &Projector) -> Option<TexturedFace> {
    let texture = surface.texture?;
    let uvs: Vec<[f32; 2]> = face_uvs(primitive, local, face_normal(local)).into_iter().map(|uv| transform_uv(uv, texture.scale, texture.offset, texture.rotation)).collect();
    Some(textured_face(texture.id, world, &uvs, outline, projector))
}

fn texture_cache_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.scene3d.texture_handles")
}

/// The GPU textures of the scene's textures, made the first time they are needed and kept (one per texture, repeating
/// at the edges so a scale above 1 tiles), keyed by texture id. Must not be called while the scene is borrowed.
pub(crate) fn texture_ids(ctx: &egui::Context, assets: &[TextureAsset]) -> HashMap<u64, egui::TextureId> {
    let mut cache: HashMap<u64, egui::TextureHandle> = ctx.data_mut(|data| data.get_temp(texture_cache_id())).unwrap_or_default();
    cache.retain(|id, _| assets.iter().any(|asset| asset.id == *id));
    for asset in assets {
        cache.entry(asset.id).or_insert_with(|| {
            let image = egui::ColorImage::from_rgba_unmultiplied([asset.image.width, asset.image.height], asset.image.rgba.as_slice());
            let mut options = egui::TextureOptions::LINEAR;
            options.wrap_mode = egui::TextureWrapMode::Repeat;
            ctx.load_texture(format!("labsgraphics.motion.texture.{}", asset.id), image, options)
        });
    }
    let ids = cache.iter().map(|(id, handle)| (*id, handle.id())).collect();
    ctx.data_mut(|data| data.insert_temp(texture_cache_id(), cache));
    ids
}

/// Draws `face`: with its image when it has one and the image is on the GPU, else as a flat polygon with `edge`.
fn paint_face(painter: &egui::Painter, face: Face, textures: &HashMap<u64, egui::TextureId>, edge: Stroke) {
    if let Some(textured) = &face.textured
        && let Some(texture) = textures.get(&textured.texture)
    {
        let mut mesh = egui::Mesh::with_texture(*texture);
        for (index, (pos, uv)) in textured.vertices.iter().enumerate() {
            mesh.vertices.push(egui::epaint::Vertex { pos: *pos, uv: pos2(uv[0], uv[1]), color: face.color });
            mesh.indices.push(index as u32);
        }
        painter.add(Shape::mesh(mesh));
        return;
    }
    painter.add(Shape::convex_polygon(face.points, face.color, edge));
}

// ----------------------------------------------------------------------------- vector maths

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(s: f32, a: V3) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalized(a: V3) -> V3 {
    let length = dot(a, a).sqrt();
    if length < 1e-6 { a } else { scale(1.0 / length, a) }
}

/// `p` turned by `degrees` about X, then Y, then Z.
fn rotated(p: V3, degrees: V3) -> V3 {
    let [rx, ry, rz] = degrees.map(f32::to_radians);
    let (sx, cx) = rx.sin_cos();
    let p = [p[0], p[1] * cx - p[2] * sx, p[1] * sx + p[2] * cx];
    let (sy, cy) = ry.sin_cos();
    let p = [p[0] * cy + p[2] * sy, p[1], -p[0] * sy + p[2] * cy];
    let (sz, cz) = rz.sin_cos();
    [p[0] * cz - p[1] * sz, p[0] * sz + p[1] * cz, p[2]]
}

// ----------------------------------------------------------------------------- camera projection

/// A perspective projection of the camera's view into a rectangle of the screen.
struct Projector {
    eye: V3,
    right: V3,
    up: V3,
    forward: V3,
    focal: f32,
    center: Pos2,
    /// Pixels per scene unit when the projection is orthographic (the camera does not make distant things smaller).
    ortho: Option<f32>,
}

/// The nearest depth that is drawn.
const NEAR: f32 = 0.05;

/// The vertical field of view's half-angle tangent (45 degrees).
const HALF_FOV_TAN: f32 = 0.414_213_57;

impl Projector {
    fn new(camera: &Camera, rect: Rect) -> Self {
        let eye = camera.eye();
        let forward = normalized(sub(camera.target, eye));
        let right = normalized(cross(forward, [0.0, 1.0, 0.0]));
        let up = cross(right, forward);
        Self { eye, right, up, forward, focal: rect.height().max(1.0) * 0.5 / HALF_FOV_TAN, center: rect.center(), ortho: None }
    }

    /// The projection of the scene camera `camera` into `frame` (its whole height is the camera's frame height).
    fn for_camera(camera: &SceneCamera, frame: Rect) -> Self {
        let forward = normalized(rotated([0.0, 0.0, -1.0], camera.rotation));
        let right = normalized(cross(forward, rotated([0.0, 1.0, 0.0], camera.rotation)));
        let up = cross(right, forward);
        let height = frame.height().max(1.0);
        let (focal, ortho) = match camera.mode {
            CameraMode::Perspective => (height * camera.focal_length / SENSOR_HEIGHT, None),
            CameraMode::Orthographic => (1.0, Some(height / camera.ortho_size)),
        };
        Self { eye: camera.position, right, up, forward, focal, center: frame.center(), ortho }
    }

    /// The direction from the scene point `p` towards the eye (not made a unit): for an orthographic projection every point
    /// looks back along the camera's own direction.
    fn toward_eye(&self, p: V3) -> V3 {
        if self.ortho.is_some() { scale(-1.0, self.forward) } else { sub(self.eye, p) }
    }

    /// The screen point and the depth of the scene point `p`; none behind the camera.
    fn project(&self, p: V3) -> Option<(Pos2, f32)> {
        let relative = sub(p, self.eye);
        let depth = dot(relative, self.forward);
        if depth < NEAR {
            return None;
        }
        if let Some(pixels) = self.ortho {
            return Some((pos2(self.center.x + dot(relative, self.right) * pixels, self.center.y - dot(relative, self.up) * pixels), depth));
        }
        let x = dot(relative, self.right) / depth * self.focal;
        let y = dot(relative, self.up) / depth * self.focal;
        Some((pos2(self.center.x + x, self.center.y - y), depth))
    }

    /// The direction of the ray from the eye through the screen point `point` (the inverse of [`Self::project`]).
    fn ray(&self, point: Pos2) -> V3 {
        let x = (point.x - self.center.x) / self.focal;
        let y = (self.center.y - point.y) / self.focal;
        normalized(add(self.forward, add(scale(x, self.right), scale(y, self.up))))
    }
}

// ----------------------------------------------------------------------------- the meshes

/// A shape's surface: shared corner points and faces as lists of them, counter-clockwise seen from outside. Every face
/// is a convex polygon. A plane has one face and is drawn from both sides.
struct Mesh {
    vertices: Vec<V3>,
    faces: Vec<Vec<usize>>,
    double_sided: bool,
    /// For a mesh cut into triangles from outlines (3D text): the edges that only one face has. Its faces are drawn without seams
    /// and only these edges are outlined. Empty for the other shapes.
    boundary: std::collections::HashSet<(usize, usize)>,
    /// Extra faces that only picking uses (a click on one selects the object): for 3D text, a box round each line, so that a click
    /// in the hole of an O or between the letters selects the text. They are not drawn.
    pick: Vec<Vec<usize>>,
    /// Stage 6D: which part (`PART_*`) each face of `faces` belongs to, one entry per face; empty when every face is the front.
    parts: Vec<u8>,
}

const ORIGIN: V3 = [0.0; 3];

impl Mesh {
    fn new(vertices: Vec<V3>, double_sided: bool) -> Self {
        Self { vertices, faces: Vec::new(), double_sided, boundary: std::collections::HashSet::new(), pick: Vec::new(), parts: Vec::new() }
    }

    /// The part (`PART_*`) the face number `face` belongs to.
    fn part_of(&self, face: usize) -> usize {
        self.parts.get(face).map_or(PART_FRONT, |part| usize::from(*part))
    }

    /// Adds a face, listed the other way round when that is what makes it face away from `inside`: a point on the
    /// inner side of the surface there. The faces of every shape are built this way, so none depends on a winding
    /// worked out by hand.
    fn face(&mut self, mut ids: Vec<usize>, inside: V3) {
        if ids.len() < 3 {
            return;
        }
        let points: Vec<V3> = ids.iter().map(|id| self.vertices[*id]).collect();
        if dot(face_normal(&points), sub(centre(&points), inside)) < 0.0 {
            ids.reverse();
        }
        self.faces.push(ids);
    }
}

/// The unit normal of a polygon by Newell's method: right for a face that is not quite flat. It points to the side
/// the corners go round counter-clockwise.
fn face_normal(points: &[V3]) -> V3 {
    let mut normal = [0.0_f32; 3];
    for (index, current) in points.iter().enumerate() {
        let next = points[(index + 1) % points.len()];
        normal[0] += (current[1] - next[1]) * (current[2] + next[2]);
        normal[1] += (current[2] - next[2]) * (current[0] + next[0]);
        normal[2] += (current[0] - next[0]) * (current[1] + next[1]);
    }
    normalized(normal)
}

fn centre(points: &[V3]) -> V3 {
    scale(1.0 / points.len().max(1) as f32, points.iter().fold(ORIGIN, |sum, point| add(sum, *point)))
}

/// The unit cube's corners.
const CUBE_CORNERS: [V3; 8] = [
    [-0.5, -0.5, -0.5],
    [0.5, -0.5, -0.5],
    [0.5, 0.5, -0.5],
    [-0.5, 0.5, -0.5],
    [-0.5, -0.5, 0.5],
    [0.5, -0.5, 0.5],
    [0.5, 0.5, 0.5],
    [-0.5, 0.5, 0.5],
];

/// The cube's faces as corner indices.
const CUBE_FACES: [[usize; 4]; 6] = [[4, 5, 6, 7], [1, 0, 3, 2], [5, 1, 2, 6], [0, 4, 7, 3], [3, 7, 6, 2], [0, 1, 5, 4]];

/// The sphere's radius and how finely it is cut.
const SPHERE_RADIUS: f32 = 0.5;
const SPHERE_RINGS: usize = 10;
const SPHERE_SEGMENTS: usize = 16;

/// The cylinder's and the cone's radius, half height and number of sides.
const ROUND_RADIUS: f32 = 0.5;
const ROUND_HALF_HEIGHT: f32 = 0.5;
const ROUND_SEGMENTS: usize = 20;

/// The plane's half width.
const PLANE_HALF: f32 = 0.75;

/// The torus' radius to the middle of its tube, the tube's radius, and how finely each is cut.
const TORUS_MAJOR: f32 = 0.35;
const TORUS_MINOR: f32 = 0.15;
const TORUS_AROUND: usize = 24;
const TORUS_TUBE: usize = 12;

/// The mesh of `primitive`, centred on the origin and about one unit across.
fn build_mesh(primitive: Primitive) -> Mesh {
    match primitive {
        Primitive::Cube => cube_mesh(),
        Primitive::Sphere => sphere_mesh(),
        Primitive::Cylinder => cylinder_mesh(),
        Primitive::Cone => cone_mesh(),
        Primitive::Plane => plane_mesh(),
        Primitive::Torus => torus_mesh(),
        // A text's mesh depends on its settings: see `mesh_of`.
        Primitive::Text => Mesh::new(Vec::new(), true),
    }
}

/// The mesh of `object`: its shape's, or for 3D text the one cut from its text (kept between frames).
fn mesh_of(object: &Object3d) -> Arc<Mesh> {
    match (&object.text, object.primitive) {
        (Some(props), Primitive::Text) => text3d::mesh(props),
        _ => Arc::new(build_mesh(object.primitive)),
    }
}

fn cube_mesh() -> Mesh {
    let mut mesh = Mesh::new(CUBE_CORNERS.to_vec(), false);
    for face in CUBE_FACES {
        mesh.face(face.to_vec(), ORIGIN);
    }
    mesh
}

fn sphere_mesh() -> Mesh {
    sphere_mesh_cut(SPHERE_RINGS, SPHERE_SEGMENTS)
}

/// The sphere cut into `rings` bands of `segments` faces each (the material preview cuts it finer).
fn sphere_mesh_cut(rings: usize, segments: usize) -> Mesh {
    let mut vertices = vec![[0.0, SPHERE_RADIUS, 0.0]];
    for ring in 1..rings {
        let theta = std::f32::consts::PI * ring as f32 / rings as f32;
        for segment in 0..segments {
            let phi = std::f32::consts::TAU * segment as f32 / segments as f32;
            vertices.push([SPHERE_RADIUS * theta.sin() * phi.cos(), SPHERE_RADIUS * theta.cos(), SPHERE_RADIUS * theta.sin() * phi.sin()]);
        }
    }
    vertices.push([0.0, -SPHERE_RADIUS, 0.0]);
    let bottom = vertices.len() - 1;
    // The corner on ring `ring` (1 is the first below the top), `segment` round.
    let at = |ring: usize, segment: usize| 1 + (ring - 1) * segments + segment % segments;
    let mut mesh = Mesh::new(vertices, false);
    for segment in 0..segments {
        mesh.face(vec![0, at(1, segment), at(1, segment + 1)], ORIGIN);
        for ring in 1..rings - 1 {
            mesh.face(vec![at(ring, segment), at(ring + 1, segment), at(ring + 1, segment + 1), at(ring, segment + 1)], ORIGIN);
        }
        mesh.face(vec![bottom, at(rings - 1, segment + 1), at(rings - 1, segment)], ORIGIN);
    }
    mesh
}

/// `ROUND_SEGMENTS` points on a circle of the round shapes' radius at height `y`.
fn circle(y: f32) -> Vec<V3> {
    (0..ROUND_SEGMENTS)
        .map(|segment| {
            let angle = std::f32::consts::TAU * segment as f32 / ROUND_SEGMENTS as f32;
            [ROUND_RADIUS * angle.cos(), y, ROUND_RADIUS * angle.sin()]
        })
        .collect()
}

fn cylinder_mesh() -> Mesh {
    let mut vertices = circle(-ROUND_HALF_HEIGHT);
    vertices.extend(circle(ROUND_HALF_HEIGHT));
    let mut mesh = Mesh::new(vertices, false);
    for segment in 0..ROUND_SEGMENTS {
        let next = (segment + 1) % ROUND_SEGMENTS;
        mesh.face(vec![segment, next, ROUND_SEGMENTS + next, ROUND_SEGMENTS + segment], ORIGIN);
    }
    mesh.face((0..ROUND_SEGMENTS).collect(), ORIGIN);
    mesh.face((ROUND_SEGMENTS..2 * ROUND_SEGMENTS).collect(), ORIGIN);
    mesh
}

fn cone_mesh() -> Mesh {
    let mut vertices = circle(-ROUND_HALF_HEIGHT);
    vertices.push([0.0, ROUND_HALF_HEIGHT, 0.0]);
    let mut mesh = Mesh::new(vertices, false);
    for segment in 0..ROUND_SEGMENTS {
        mesh.face(vec![segment, (segment + 1) % ROUND_SEGMENTS, ROUND_SEGMENTS], ORIGIN);
    }
    mesh.face((0..ROUND_SEGMENTS).collect(), ORIGIN);
    mesh
}

fn plane_mesh() -> Mesh {
    let vertices = vec![[-PLANE_HALF, 0.0, -PLANE_HALF], [PLANE_HALF, 0.0, -PLANE_HALF], [PLANE_HALF, 0.0, PLANE_HALF], [-PLANE_HALF, 0.0, PLANE_HALF]];
    let mut mesh = Mesh::new(vertices, true);
    // The face looks up; it is drawn and picked from below as well.
    mesh.face(vec![0, 1, 2, 3], [0.0, -1.0, 0.0]);
    mesh
}

fn torus_mesh() -> Mesh {
    let mut vertices = Vec::with_capacity(TORUS_AROUND * TORUS_TUBE);
    for around in 0..TORUS_AROUND {
        let phi = std::f32::consts::TAU * around as f32 / TORUS_AROUND as f32;
        for tube in 0..TORUS_TUBE {
            let theta = std::f32::consts::TAU * tube as f32 / TORUS_TUBE as f32;
            let reach = TORUS_MAJOR + TORUS_MINOR * theta.cos();
            vertices.push([reach * phi.cos(), TORUS_MINOR * theta.sin(), reach * phi.sin()]);
        }
    }
    let at = |around: usize, tube: usize| (around % TORUS_AROUND) * TORUS_TUBE + tube % TORUS_TUBE;
    let mut mesh = Mesh::new(vertices, false);
    for around in 0..TORUS_AROUND {
        // The inside of this part of the surface is the middle of the tube there, not the origin.
        let phi = std::f32::consts::TAU * (around as f32 + 0.5) / TORUS_AROUND as f32;
        let inside = [TORUS_MAJOR * phi.cos(), 0.0, TORUS_MAJOR * phi.sin()];
        for tube in 0..TORUS_TUBE {
            mesh.face(vec![at(around, tube), at(around + 1, tube), at(around + 1, tube + 1), at(around, tube + 1)], inside);
        }
    }
    mesh
}

/// The corners of `object`'s mesh in the scene.
fn world_vertices(object: &Object3d, mesh: &Mesh) -> Vec<V3> {
    let scaled = |corner: V3| [corner[0] * object.scale[0], corner[1] * object.scale[1], corner[2] * object.scale[2]];
    mesh.vertices.iter().map(|corner| add(object.position, rotated(scaled(*corner), object.rotation))).collect()
}

// ----------------------------------------------------------------------------- shading and faces

/// The direction the light comes from, until the scene has a sun of its own.
const LIGHT: V3 = [-0.4, 0.8, 0.5];

/// One face ready to draw: its depth, its outline, the mesh corners it goes through and its lit colour.
struct Face {
    depth: f32,
    points: Vec<Pos2>,
    ids: Vec<usize>,
    color: Color32,
    /// The face's image triangles, when its surface has a texture.
    textured: Option<TexturedFace>,
    /// Whether this is one cell of a bigger face split to show a shadow's shape (it is drawn without an outline of its own).
    cell: bool,
    /// For a cell: its edges that lie on the edge of the bigger face, which are drawn as the face's outline.
    border: Vec<[Pos2; 2]>,
}

/// The colour of a face with `normal` seen along `view` (the unit direction to the eye): the surface's colour lit from
/// [`LIGHT`] over an ambient floor, darker as it is more metallic, and a highlight that is tighter and stronger the
/// smoother it is and takes the surface's colour the more metallic it is. A plain surface (roughness 1) has no highlight.
/// The colour carries the surface's opacity as its alpha, so a face of a translucent material blends with what was
/// drawn behind it (the faces are drawn far to near).
fn shade(surface: &Surface, normal: V3, view: V3) -> Color32 {
    shade_reached(surface, normal, view, 1.0)
}

/// [`shade`] where only `through` (1 all of it, 0 none) of the default sun reaches the face: the sun's shadow.
fn shade_reached(surface: &Surface, normal: V3, view: V3, through: f32) -> Color32 {
    let through = through.clamp(0.0, 1.0);
    let light = normalized(LIGHT);
    let diffuse = (0.30 + 0.70 * dot(normal, light).max(0.0) * through) * (1.0 - 0.7 * surface.metallic);
    let smooth = 1.0 - surface.roughness;
    let highlight = dot(normal, normalized(add(light, view))).max(0.0).powf(8.0 + 120.0 * smooth) * smooth * (0.25 + 0.75 * surface.metallic) * through;
    let channel = |value: u8| {
        let base = f32::from(value);
        // The highlight is white for a plain material and the surface's colour for a metal.
        let spec = 255.0 + (base - 255.0) * surface.metallic;
        (base * diffuse + spec * highlight).round().clamp(0.0, 255.0) as u8
    };
    let (r, g, b) = (channel(surface.color[0]), channel(surface.color[1]), channel(surface.color[2]));
    let alpha = (surface.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    if alpha == 255 { Color32::from_rgb(r, g, b) } else { Color32::from_rgba_unmultiplied(r, g, b, alpha) }
}

/// The direction a light shines in: straight down turned by its rotation.
fn light_direction(light: &Light) -> V3 {
    normalized(rotated([0.0, -1.0, 0.0], light.rotation))
}

/// What the light gives the point `at`: its colour times its intensity (times, for a Point or Spot light, a fall-off that
/// is 1 at the light and 0 at its range, and for a Spot light a cone that is 1 inside and fades to 0 at the edge), and the
/// unit direction from the point to the light. None when the light does not reach the point.
fn incoming(light: &Light, at: V3) -> Option<([f32; 3], V3)> {
    let color = light.color.map(|channel| f32::from(channel) / 255.0 * light.intensity);
    if light.kind == LightKind::Directional {
        return Some((color, scale(-1.0, light_direction(light))));
    }
    let offset = sub(light.position, at);
    let distance = dot(offset, offset).sqrt();
    if distance <= 1e-4 || distance >= light.range {
        return None;
    }
    let to_light = scale(1.0 / distance, offset);
    let near = distance / light.range;
    let mut gain = (1.0 - near * near).powi(2);
    if light.kind == LightKind::Spot {
        let half = (light.spot_angle * 0.5).to_radians();
        let (outer, inner) = (half.cos(), (half * 0.8).cos());
        let across = dot(scale(-1.0, to_light), light_direction(light));
        if across <= outer {
            return None;
        }
        let x = ((across - outer) / (inner - outer)).clamp(0.0, 1.0);
        gain *= x * x * (3.0 - 2.0 * x);
    }
    Some((color.map(|channel| channel * gain), to_light))
}

/// [`shade`] with the scene's lights instead of the default sun: the same ambient floor, the diffuse light and the
/// highlight of every light that is on and reaches the point `at`, each in its own colour and strength, so a coloured
/// light tints the surface and a light that does not reach leaves the ambient floor alone.
fn shade_lit(surface: &Surface, normal: V3, view: V3, at: V3, lights: &[Light]) -> Color32 {
    shade_lit_seen(surface, normal, view, at, lights, &|_| 1.0)
}

/// [`shade_lit`] where `reach` says how much of each light gets to the point (1 all of it, 0 none of it: the point is in
/// that light's shadow). It is asked only for a light that shines on the face, and what it answers scales that light's
/// diffuse light and highlight; the ambient floor is not touched.
fn shade_lit_seen(surface: &Surface, normal: V3, view: V3, at: V3, lights: &[Light], reach: &dyn Fn(&Light) -> f32) -> Color32 {
    let mut lit = [0.30_f32; 3];
    let mut spec = [0.0_f32; 3];
    let smooth = 1.0 - surface.roughness;
    for light in lights.iter().filter(|light| light.visible) {
        let Some((rgb, to_light)) = incoming(light, at) else {
            continue;
        };
        let facing = dot(normal, to_light).max(0.0);
        let through = if facing > 0.0 { reach(light).clamp(0.0, 1.0) } else { 1.0 };
        let highlight = dot(normal, normalized(add(to_light, view))).max(0.0).powf(8.0 + 120.0 * smooth) * smooth * (0.25 + 0.75 * surface.metallic);
        for ((lit, spec), strength) in lit.iter_mut().zip(spec.iter_mut()).zip(rgb) {
            *lit += 0.70 * strength * facing * through;
            *spec += strength * highlight * through;
        }
    }
    let darker = 1.0 - 0.7 * surface.metallic;
    let mut out = [0_u8; 3];
    for (index, channel) in out.iter_mut().enumerate() {
        let base = f32::from(surface.color[index]);
        let tone = 255.0 + (base - 255.0) * surface.metallic;
        *channel = (base * lit[index] * darker + tone * spec[index]).round().clamp(0.0, 255.0) as u8;
    }
    let alpha = (surface.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    if alpha == 255 { Color32::from_rgb(out[0], out[1], out[2]) } else { Color32::from_rgba_unmultiplied(out[0], out[1], out[2], alpha) }
}

/// The selected object's colour and outline.
const ACCENT: Color32 = Color32::from_rgb(255, 170, 40);

/// `color` a quarter of the way to [`ACCENT`]: the selected object's faces.
fn tinted(color: Color32) -> Color32 {
    let mix = |own: u8, accent: u8| (f32::from(own) * 0.75 + f32::from(accent) * 0.25).round().clamp(0.0, 255.0) as u8;
    // The tint keeps the face's opacity: the alpha is the same before and after (the colour is stored premultiplied).
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    let (r, g, b) = (mix(r, ACCENT.r()), mix(g, ACCENT.g()), mix(b, ACCENT.b()));
    if a == 255 { Color32::from_rgb(r, g, b) } else { Color32::from_rgba_unmultiplied(r, g, b, a) }
}

/// The faces of `object` that face the camera, projected. A selected object's faces are tinted.
fn faces(object: &Object3d, projector: &Projector, selected: bool) -> Vec<Face> {
    faces_with(object, &Surface::plain(object.color), projector, selected)
}

/// [`faces`] drawn with `surface`: the object's material, which the scene looks up.
fn faces_with(object: &Object3d, surface: &Surface, projector: &Projector, selected: bool) -> Vec<Face> {
    faces_lit(object, surface, projector, selected, &[])
}

/// [`faces_with`] lit by `lights`: with none, by the default sun as before; with any, by those alone.
fn faces_lit(object: &Object3d, surface: &Surface, projector: &Projector, selected: bool, lights: &[Light]) -> Vec<Face> {
    faces_shaded(object, surface, projector, selected, lights, None, None)
}

/// [`faces_lit`] with what Stage 5D adds: the shadows other objects (and a torus itself) throw on each face from `shadows`,
/// and the reflection of the environment `reflections` in a metallic or smooth surface. With neither it is [`faces_lit`].
fn faces_shaded(object: &Object3d, surface: &Surface, projector: &Projector, selected: bool, lights: &[Light], shadows: Option<&ShadowWorld>, reflections: Option<&Environment>) -> Vec<Face> {
    faces_shaded_in(object, surface, projector, selected, lights, shadows, reflections, &[], false)
}

/// [`faces_shaded`] with the two things the viewport adds: `mirrors`, the other objects a reflective surface shows (empty
/// for none), and `crisp`, which splits a big square face into cells, each tested for shadow on its own, so that the shadow's
/// shape shows across it instead of one tone for the whole face.
#[allow(clippy::too_many_arguments)]
fn faces_shaded_in(object: &Object3d, surface: &Surface, projector: &Projector, selected: bool, lights: &[Light], shadows: Option<&ShadowWorld>, reflections: Option<&Environment>, mirrors: &[Mirror], crisp: bool) -> Vec<Face> {
    faces_shaded_parts(object, &[*surface; 4], projector, selected, lights, shadows, reflections, mirrors, crisp)
}

/// [`faces_shaded_in`] with a surface for each part of the object (`PART_*` order, see [`Scene::surfaces_of`]): a 3D text's front,
/// back, sides and bevel can each have their own material. With four equal surfaces it is [`faces_shaded_in`].
#[allow(clippy::too_many_arguments)]
fn faces_shaded_parts(object: &Object3d, surfaces: &[Surface; 4], projector: &Projector, selected: bool, lights: &[Light], shadows: Option<&ShadowWorld>, reflections: Option<&Environment>, mirrors: &[Mirror], crisp: bool) -> Vec<Face> {
    let mesh = mesh_of(object);
    let corners = world_vertices(object, &mesh);
    let mut visible = Vec::new();
    for (face_index, ids) in mesh.faces.iter().enumerate() {
        let points: Vec<V3> = ids.iter().map(|id| corners[*id]).collect();
        let mut normal = face_normal(&points);
        let toward = projector.toward_eye(centre(&points));
        let mut part = mesh.part_of(face_index);
        if dot(normal, toward) <= 0.0 {
            // A solid object hides its far side; a translucent one shows it through the near side.
            if !mesh.double_sided && surfaces[part].opacity >= 1.0 {
                continue;
            }
            // A flat 3D text is one double sided layer: seen from behind it shows the back material.
            if mesh.double_sided && part == PART_FRONT && object.primitive == Primitive::Text {
                part = PART_BACK;
            }
            normal = scale(-1.0, normal);
        }
        let surface = &surfaces[part];
        let projected: Vec<(Pos2, f32)> = points.iter().filter_map(|corner| projector.project(*corner)).collect();
        if projected.len() < points.len() {
            continue;
        }
        let depth = projected.iter().map(|(_, depth)| depth).sum::<f32>() / projected.len() as f32;
        let to_eye = normalized(toward);
        // The colour of a piece of this face (`at` its corners) whose shadow is tested at `samples`.
        let colour_of = |at: &[V3], samples: &[V3]| -> Color32 {
            let color = if lights.is_empty() {
                match shadows {
                    Some(world) => shade_reached(surface, normal, to_eye, world.sun_through(samples, normal, object.id)),
                    None => shade(surface, normal, to_eye),
                }
            } else if let Some(world) = shadows {
                shade_lit_seen(surface, normal, to_eye, centre(at), lights, &|light| world.light_through(light, samples, normal, object.id))
            } else {
                shade_lit(surface, normal, to_eye, centre(at), lights)
            };
            // An image face is tinted by its colour, so it is left out: a reflection would stain the image.
            match reflections {
                Some(environment) if surface.texture.is_none() => {
                    let hit = if mirrors.is_empty() {
                        None
                    } else {
                        let mirror = normalized(sub(scale(2.0 * dot(normal, to_eye), normal), to_eye));
                        mirror_hit(mirrors, add(centre(at), scale(SHADOW_BIAS, normal)), mirror, object.id)
                    };
                    reflected_in(color, surface, normal, to_eye, environment, hit)
                }
                _ => color,
            }
        };
        // A big square face in a shadow is split into cells, each shaded on its own.
        if crisp && shadows.is_some() && surface.texture.is_none() && points.len() == 4 && polygon_area(&points) > SHADOW_BIG_FACE {
            let n = ((polygon_area(&points) / SHADOW_CELL_AREA).sqrt().ceil() as usize).clamp(2, SHADOW_CELLS_MAX);
            let step = 1.0 / n as f32;
            let lerp = |a: V3, b: V3, t: f32| add(a, scale(t, sub(b, a)));
            let grid = |u: f32, v: f32| lerp(lerp(points[0], points[1], u), lerp(points[3], points[2], u), v);
            let mut cells = Vec::new();
            let mut whole = true;
            'cells: for row in 0..n {
                for column in 0..n {
                    let (u0, u1, v0, v1) = (column as f32 * step, (column + 1) as f32 * step, row as f32 * step, (row + 1) as f32 * step);
                    let at = [grid(u0, v0), grid(u1, v0), grid(u1, v1), grid(u0, v1)];
                    let screen: Vec<(Pos2, f32)> = at.iter().filter_map(|corner| projector.project(*corner)).collect();
                    if screen.len() < 4 {
                        whole = false;
                        break 'cells;
                    }
                    let outline: Vec<Pos2> = screen.iter().map(|(point, _)| *point).collect();
                    let mut border = Vec::new();
                    for (edge, on_edge) in [(0, row == 0), (1, column == n - 1), (2, row == n - 1), (3, column == 0)] {
                        if on_edge {
                            border.push([outline[edge], outline[(edge + 1) % 4]]);
                        }
                    }
                    let color = colour_of(&at, &[centre(&at)]);
                    let cell_depth = screen.iter().map(|(_, depth)| depth).sum::<f32>() / 4.0;
                    cells.push(Face { depth: cell_depth, points: outline, ids: ids.clone(), color: if selected { tinted(color) } else { color }, textured: None, cell: true, border });
                }
            }
            if whole {
                visible.extend(cells);
                continue;
            }
        }
        let samples = if shadows.is_some() { shadow_points(&points) } else { Vec::new() };
        let color = colour_of(&points, &samples);
        let outline: Vec<Pos2> = projected.iter().map(|(point, _)| *point).collect();
        let local: Vec<V3> = ids.iter().map(|id| mesh.vertices[*id]).collect();
        let textured = textured_for(surface, object.primitive, &local, &points, &outline, projector);
        // The triangles of a text are drawn without seams, with only the letters' own edges outlined.
        let seamless = !mesh.boundary.is_empty();
        let border: Vec<[Pos2; 2]> = if seamless {
            (0..ids.len())
                .filter_map(|index| {
                    let next = (index + 1) % ids.len();
                    let (a, b) = (ids[index], ids[next]);
                    mesh.boundary.contains(&if a < b { (a, b) } else { (b, a) }).then(|| [outline[index], outline[next]])
                })
                .collect()
        } else {
            Vec::new()
        };
        visible.push(Face { depth, points: outline, ids: ids.clone(), color: if selected { tinted(color) } else { color }, textured, cell: seamless, border });
    }
    visible
}

/// The edges that only one of `faces` has: where the shown surface ends, the object's outline.
fn silhouette(faces: &[Face]) -> Vec<[Pos2; 2]> {
    let mut edges: HashMap<(usize, usize), (u32, [Pos2; 2])> = HashMap::new();
    for face in faces {
        for index in 0..face.ids.len() {
            let next = (index + 1) % face.ids.len();
            let (a, b) = (face.ids[index], face.ids[next]);
            let key = if a < b { (a, b) } else { (b, a) };
            edges.entry(key).or_insert((0, [face.points[index], face.points[next]])).0 += 1;
        }
    }
    edges.into_values().filter(|(count, _)| *count == 1).map(|(_, line)| line).collect()
}


// ----------------------------------------------------------------------------- shadows and reflections (Stage 5D)

/// How big the softest light is: a Point or Spot light is a ball this many scene units in radius, a Directional light a disc
/// this many radians across as the surface sees it. A softness between 0 and 1 takes that share of it.
const SHADOW_RADIUS_MAX: f32 = 1.0;
const SHADOW_SPREAD_MAX: f32 = 0.12;
/// A face larger than this (square units) is tested at several points spread over it, so that a shadow edge across it
/// darkens it by the share it covers; a smaller one is tested at its centre alone.
const SHADOW_BIG_FACE: f32 = 0.25;
/// How far a shadow ray starts above the surface it leaves, so that the surface does not shadow itself.
const SHADOW_BIAS: f32 = 0.01;
/// A big face is split into cells of about this area (square units), at most [`SHADOW_CELLS_MAX`] across, when drawn.
const SHADOW_CELL_AREA: f32 = 0.04;
const SHADOW_CELLS_MAX: usize = 8;
/// How many bands the soft edge of a ground shadow is drawn in (the innermost is the full shadow).
const SHADOW_BANDS: usize = 4;

/// The id the default sun goes by in a [`ShadowWorld`]; no light of the scene has it.
const SUN_ID: u64 = u64::MAX;

/// The default sun as a Directional light shining along [`LIGHT`] backwards, for the shadows it throws.
fn sun_light() -> Light {
    let shine = scale(-1.0, normalized(LIGHT));
    let rx = (-shine[2]).clamp(-1.0, 1.0).asin();
    let rz = shine[0].atan2(-shine[1]);
    Light { id: SUN_ID, name: String::new(), kind: LightKind::Directional, position: ORIGIN, rotation: [rx.to_degrees(), 0.0, rz.to_degrees()], color: [255; 3], intensity: 1.0, range: 10.0, spot_angle: 45.0, visible: true, casts_shadow: true }
}

/// The lights that are on in `scene` (or the default sun when it has none and the sun is set to cast shadows) and the ones
/// of them that throw shadows.
fn shadow_casters(scene: &Scene) -> (Vec<Light>, Vec<Light>) {
    let on: Vec<Light> = scene.lights.iter().filter(|light| light.visible).cloned().collect();
    if on.is_empty() {
        if scene.environment.sun_shadows {
            let sun = sun_light();
            return (vec![sun.clone()], vec![sun]);
        }
        return (Vec::new(), Vec::new());
    }
    let casting = on.iter().filter(|light| light.casts_shadow).cloned().collect();
    (on, casting)
}

/// One object as something that throws a shadow: its triangles in the world, a ball round it (a ray that misses the ball
/// misses the object) and how much of the light it stops (its opacity).
struct Occluder {
    id: u64,
    /// A convex solid cannot shadow a face that looks at the light; a torus can.
    concave: bool,
    centre: V3,
    radius: f32,
    stop: f32,
    triangles: Vec<[V3; 3]>,
}

/// The places one light is tested from: the positions inside a Point or Spot light's ball, or the unit directions towards a
/// Directional light across its disc.
struct LightSamples {
    id: u64,
    positional: bool,
    samples: Vec<V3>,
}

/// What is needed to say whether a point is in a light's shadow: every object that is shown, the lights' sample places and
/// how dark a shadow is. It is built once for each drawing of the scene and only when shadows are on.
struct ShadowWorld {
    occluders: Vec<Occluder>,
    lights: Vec<LightSamples>,
    intensity: f32,
}

/// The sample places of `light` for a softness of `softness` (0 to 1): one for a hard shadow, five (the middle and four
/// round it) for a Directional light, seven (the middle and six along the axes) for a Point or Spot light.
fn light_samples(light: &Light, softness: f32) -> LightSamples {
    if light.kind == LightKind::Directional {
        let toward = scale(-1.0, light_direction(light));
        let helper = if toward[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
        let across = normalized(cross(toward, helper));
        let along = cross(toward, across);
        let spread = softness * SHADOW_SPREAD_MAX;
        let mut samples = vec![toward];
        if spread > 1e-4 {
            for offset in [across, scale(-1.0, across), along, scale(-1.0, along)] {
                samples.push(normalized(add(toward, scale(spread, offset))));
            }
        }
        return LightSamples { id: light.id, positional: false, samples };
    }
    let radius = softness * SHADOW_RADIUS_MAX;
    let mut samples = vec![light.position];
    if radius > 1e-4 {
        for axis in [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            samples.push(add(light.position, scale(radius, axis)));
        }
    }
    LightSamples { id: light.id, positional: true, samples }
}

/// Whether the ray from `origin` going `direction` (a unit vector) passes through the ball at `centre`.
fn ray_meets_sphere(origin: V3, direction: V3, centre: V3, radius: f32) -> bool {
    let to = sub(centre, origin);
    let along = dot(to, direction);
    let squared = dot(to, to);
    squared <= radius * radius || (along > 0.0 && squared - along * along <= radius * radius)
}

/// The area of the convex polygon `points`.
fn polygon_area(points: &[V3]) -> f32 {
    let mut sum = [0.0_f32; 3];
    for index in 1..points.len().saturating_sub(1) {
        sum = add(sum, cross(sub(points[index], points[0]), sub(points[index + 1], points[0])));
    }
    0.5 * dot(sum, sum).sqrt()
}

/// The points of a face a shadow is tested at: its centre, and for a face larger than [`SHADOW_BIG_FACE`] also up to four
/// points half way from the centre to its corners.
fn shadow_points(points: &[V3]) -> Vec<V3> {
    let middle = centre(points);
    let mut out = vec![middle];
    if polygon_area(points) > SHADOW_BIG_FACE {
        let step = points.len().div_ceil(4).max(1);
        out.extend(points.iter().step_by(step).map(|corner| add(middle, scale(0.5, sub(*corner, middle)))));
    }
    out
}

impl ShadowWorld {
    /// The shadow world of `scene`; none when shadows are off, their intensity is 0 or no light that is on casts shadows (the
    /// default sun counts only when the environment lets it cast shadows and the scene has no lights).
    fn of(scene: &Scene) -> Option<Self> {
        let environment = &scene.environment;
        if !environment.shadows || environment.shadow_intensity <= 0.0 {
            return None;
        }
        let (_, casting) = shadow_casters(scene);
        if casting.is_empty() {
            return None;
        }
        let mut occluders = Vec::new();
        for object in scene.objects.iter().filter(|object| object.visible && object.casts_shadow) {
            let stop = scene.shadow_opacity(object);
            if stop <= 0.0 {
                continue;
            }
            let mesh = mesh_of(object);
            let corners = world_vertices(object, &mesh);
            let middle = centre(&corners);
            let radius = corners.iter().map(|corner| dot(sub(*corner, middle), sub(*corner, middle)).sqrt()).fold(0.0_f32, f32::max);
            let mut triangles = Vec::new();
            for ids in &mesh.faces {
                for index in 1..ids.len().saturating_sub(1) {
                    triangles.push([corners[ids[0]], corners[ids[index]], corners[ids[index + 1]]]);
                }
            }
            occluders.push(Occluder { id: object.id, concave: object.primitive == Primitive::Torus, centre: middle, radius, stop, triangles });
        }
        let lights = casting.iter().map(|light| light_samples(light, environment.shadow_softness)).collect();
        Some(Self { occluders, lights, intensity: environment.shadow_intensity })
    }

    /// How much of the light along the ray from `origin` going `direction` (a unit vector) gets through the objects, up to
    /// `reach` away: 1 when nothing is in the way, less for each object the ray meets (a translucent one lets some through).
    fn passes(&self, origin: V3, direction: V3, reach: f32, own: u64) -> f32 {
        let mut through = 1.0;
        for occluder in &self.occluders {
            if occluder.id == own && !occluder.concave {
                continue;
            }
            if !ray_meets_sphere(origin, direction, occluder.centre, occluder.radius) {
                continue;
            }
            let blocked = occluder.triangles.iter().any(|[a, b, c]| ray_triangle(origin, direction, *a, *b, *c).is_some_and(|distance| distance < reach));
            if blocked {
                through *= 1.0 - occluder.stop;
            }
        }
        through
    }

    /// The share of `light` that reaches the face of the object `own` whose test points are `points` and whose normal is
    /// `normal`: the mean, over the points and the light's sample places, of what the objects let through.
    fn reaching(&self, light: &Light, points: &[V3], normal: V3, own: u64) -> f32 {
        let Some(places) = self.lights.iter().find(|places| places.id == light.id) else {
            return 1.0;
        };
        let mut total = 0.0;
        let mut count = 0.0;
        for point in points {
            let origin = add(*point, scale(SHADOW_BIAS, normal));
            for sample in &places.samples {
                let (direction, reach) = if places.positional {
                    let to = sub(*sample, origin);
                    let distance = dot(to, to).sqrt();
                    if distance <= 1e-4 {
                        continue;
                    }
                    (scale(1.0 / distance, to), distance)
                } else {
                    (*sample, f32::INFINITY)
                };
                total += self.passes(origin, direction, reach, own);
                count += 1.0;
            }
        }
        if count == 0.0 { 1.0 } else { total / count }
    }

    /// What is left of the default sun on a face (1 when the sun casts no shadow here).
    fn sun_through(&self, points: &[V3], normal: V3, own: u64) -> f32 {
        1.0 - self.intensity * (1.0 - self.reaching(&sun_light(), points, normal, own))
    }

    /// What is left of `light` on that face once the shadow intensity is applied: 1 in the light, 1 minus the intensity in
    /// a full shadow.
    fn light_through(&self, light: &Light, points: &[V3], normal: V3, own: u64) -> f32 {
        1.0 - self.intensity * (1.0 - self.reaching(light, points, normal, own))
    }
}

/// `points` (a convex polygon) cut to the side of a plane where `keep` is not negative; what is left is convex too.
fn clip_polygon(points: &[V3], keep: &dyn Fn(V3) -> f32) -> Vec<V3> {
    let mut out = Vec::new();
    for (index, current) in points.iter().enumerate() {
        let next = points[(index + 1) % points.len()];
        let (here, there) = (keep(*current), keep(next));
        if here >= 0.0 {
            out.push(*current);
        }
        if (here >= 0.0) != (there >= 0.0) {
            out.push(add(*current, scale(here / (here - there), sub(next, *current))));
        }
    }
    out
}

/// One shadow on the ground: a convex polygon at height 0 in the world, how dark it is (0 to 1) and how wide its soft edge
/// is, in scene units.
#[derive(Clone, Debug, PartialEq)]
struct GroundShadow {
    points: Vec<V3>,
    darkness: f32,
    blur: f32,
}

/// The shadow `face` (a convex polygon of an object) throws on the ground from `light`: the part of the face above the
/// ground and below the light, carried along the light's rays to the ground, cut to the square `half` out each way, and
/// the width of its soft edge for `softness`. None when the face looks away from the light, the light does not reach it or
/// the shadow is not on the ground.
fn ground_shadow_of(light: &Light, face: &[V3], double_sided: bool, half: f32, softness: f32) -> Option<(Vec<V3>, f32)> {
    let (_, to_light) = incoming(light, centre(face))?;
    if !double_sided && dot(face_normal(face), to_light) <= 0.0 {
        return None;
    }
    let positional = light.kind != LightKind::Directional;
    let down = light_direction(light);
    if !positional && down[1] > -0.02 {
        return None;
    }
    let above = clip_polygon(face, &|point| point[1]);
    let lit = if positional { clip_polygon(&above, &|point| light.position[1] - 0.05 - point[1]) } else { above };
    if lit.len() < 3 {
        return None;
    }
    let height = lit.iter().map(|point| point[1]).sum::<f32>() / lit.len() as f32;
    let carried: Vec<V3> = lit
        .iter()
        .map(|point| {
            if positional {
                let t = light.position[1] / (light.position[1] - point[1]);
                [light.position[0] + (point[0] - light.position[0]) * t, 0.0, light.position[2] + (point[2] - light.position[2]) * t]
            } else {
                let t = -point[1] / down[1];
                [point[0] + down[0] * t, 0.0, point[2] + down[2] * t]
            }
        })
        .collect();
    let mut shadow: Vec<V3> = carried;
    for side in 0..4usize {
        let axis: usize = if side < 2 { 0 } else { 2 };
        let sign: f32 = if side % 2 == 0 { -1.0 } else { 1.0 };
        let keep = move |point: V3| -> f32 { half + sign * point[axis] };
        shadow = clip_polygon(&shadow, &keep);
        if shadow.len() < 3 {
            return None;
        }
    }
    // The penumbra is wider the further the shadow's caster is above the ground and the bigger the light is.
    let width = if positional {
        2.0 * softness * SHADOW_RADIUS_MAX * height / (light.position[1] - height).max(0.1)
    } else {
        2.0 * softness * SHADOW_SPREAD_MAX * height / down[1].abs().max(0.2)
    };
    Some((shadow, width.clamp(0.0, half * 0.5)))
}

/// The shadows the scene's lights throw on the ground, darkest last (so that a darker shadow is not hidden by a lighter
/// one). Empty unless shadows and ground shadows are on, the ground plane is shown and a light is on. Each light takes its
/// share of the intensity, by its strength against the others', and a translucent object throws a lighter shadow.
fn ground_shadows(scene: &Scene) -> Vec<GroundShadow> {
    let environment = &scene.environment;
    if !(environment.shadows && environment.ground_shadows && environment.ground_visible) || environment.shadow_intensity <= 0.0 {
        return Vec::new();
    }
    let (on, casting) = shadow_casters(scene);
    let lights: Vec<&Light> = casting.iter().collect();
    let power = |light: &Light| light.color.iter().map(|channel| f32::from(*channel)).sum::<f32>() / 765.0 * light.intensity;
    let total: f32 = on.iter().map(|light| power(light)).sum();
    if total <= 1e-6 {
        return Vec::new();
    }
    let (_, half) = environment.grid_lines();
    let mut out = Vec::new();
    for light in lights {
        let darkness = environment.shadow_intensity * power(light) / total;
        for object in scene.objects.iter().filter(|object| object.visible && object.casts_shadow) {
            let opacity = scene.shadow_opacity(object);
            if opacity <= 0.0 {
                continue;
            }
            let mesh = mesh_of(object);
            let corners = world_vertices(object, &mesh);
            for ids in &mesh.faces {
                let face: Vec<V3> = ids.iter().map(|id| corners[*id]).collect();
                if let Some((points, blur)) = ground_shadow_of(light, &face, mesh.double_sided, half, environment.shadow_softness) {
                    out.push(GroundShadow { points, darkness: darkness * opacity, blur });
                }
            }
        }
    }
    out.sort_by(|a, b| a.darkness.total_cmp(&b.darkness));
    out
}

/// How many pixels one scene unit is on the ground near `at`, the larger of its X and Z lengths.
fn pixels_per_unit(projector: &Projector, at: V3) -> f32 {
    let length = |offset: V3| match (projector.project(at), projector.project(add(at, offset))) {
        (Some((from, _)), Some((to, _))) => (to - from).length(),
        _ => 0.0,
    };
    let found = length([1.0, 0.0, 0.0]).max(length([0.0, 0.0, 1.0]));
    if found > 0.0 { found } else { 20.0 }
}

/// Draws the ground shadows over the ground plane (and under the grid and the objects) in the ground's own colour made darker.
/// A shadow is a solid polygon; a soft one is drawn in [`SHADOW_BANDS`] + 1 passes from the widest and lightest to the
/// narrowest and darkest, each pass with a border that is as wide as that band, so the edge fades out.
fn draw_ground_shadows(painter: &egui::Painter, projector: &Projector, scene: &Scene) {
    let shadows = ground_shadows(scene);
    if shadows.is_empty() {
        return;
    }
    let [r, g, b, _] = brightened(rgb(scene.environment.ground_color), scene.environment.brightness).to_srgba_unmultiplied();
    let mut shapes: Vec<(Vec<Pos2>, f32, f32)> = Vec::new();
    for shadow in &shadows {
        let points: Option<Vec<Pos2>> = shadow.points.iter().map(|point| projector.project(*point).map(|(on_screen, _)| on_screen)).collect();
        if let Some(points) = points {
            shapes.push((points, shadow.darkness, shadow.blur * pixels_per_unit(projector, centre(&shadow.points))));
        }
    }
    let soft = shapes.iter().any(|(_, _, blur)| *blur >= 1.0);
    let first = if soft { 0 } else { SHADOW_BANDS };
    for band in first..=SHADOW_BANDS {
        let fraction = (band + 1) as f32 / (SHADOW_BANDS + 1) as f32;
        for (points, darkness, blur) in &shapes {
            let tone = 1.0 - darkness * fraction;
            let scaled = |value: u8| (f32::from(value) * tone).round().clamp(0.0, 255.0) as u8;
            let fill = Color32::from_rgb(scaled(r), scaled(g), scaled(b));
            let reach = if *blur >= 1.0 { blur * (1.0 - band as f32 / SHADOW_BANDS as f32) } else { 0.0 };
            // A border of the fill's own colour (at least one pixel) hides the seams between the polygons.
            painter.add(Shape::convex_polygon(points.clone(), fill, Stroke::new((2.0 * reach).max(1.0), fill)));
        }
    }
}

/// The environment's colour (0 to 255 per channel) seen along the unit direction `direction`: a Solid background is its one
/// colour everywhere; a Gradient goes from its bottom colour straight down to its top colour straight up; with the ground
/// plane shown, what is below the horizon is the ground's colour (blended in over a short way below the horizon).
fn environment_color(environment: &Environment, direction: V3) -> [f32; 3] {
    let up = direction[1].clamp(-1.0, 1.0);
    let between = |from: [u8; 3], to: [u8; 3], t: f32| -> [f32; 3] { std::array::from_fn::<f32, 3, _>(|index| f32::from(from[index]) + (f32::from(to[index]) - f32::from(from[index])) * t) };
    let sky = match environment.background {
        BackgroundMode::Solid => between(environment.color, environment.color, 0.0),
        BackgroundMode::Gradient => between(environment.gradient_bottom, environment.gradient_top, 0.5 + 0.5 * up),
    };
    if environment.ground_visible && up < 0.0 {
        let t = (-up / 0.25).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        let ground = environment.ground_color.map(f32::from);
        return std::array::from_fn::<f32, 3, _>(|index| sky[index] + (ground[index] - sky[index]) * t);
    }
    sky
}

/// `color` (a lit face of `surface` with `normal`, seen along the unit `view`) with the environment reflected in it. How
/// much is reflected is the reflection intensity times a Fresnel term (weak head-on and strong at a grazing angle for a
/// plain surface, strong all over for a metal) times how smooth or metallic the surface is: a rough, non-metallic surface
/// reflects nothing, so a plain object and a default material look as they did. The reflected colour is the environment
/// along the mirror direction, blurred towards its average by the roughness, and tinted by the surface colour for a metal.
fn reflected(color: Color32, surface: &Surface, normal: V3, view: V3, environment: &Environment) -> Color32 {
    reflected_in(color, surface, normal, view, environment, None)
}

/// [`reflected`] where `other`, when there is one, is the colour (0 to 255 each) of the object the mirror direction meets
/// first: it is reflected instead of the environment's sky and ground.
fn reflected_in(color: Color32, surface: &Surface, normal: V3, view: V3, environment: &Environment, other: Option<[f32; 3]>) -> Color32 {
    let smooth = 1.0 - surface.roughness.clamp(0.0, 1.0);
    let gate = surface.metallic + (1.0 - surface.metallic) * smooth;
    let facing = dot(normal, view).clamp(0.0, 1.0);
    let head_on = 0.08 + (0.9 - 0.08) * surface.metallic;
    let fresnel = head_on + (1.0 - head_on) * (1.0 - facing).powi(5);
    let amount = (environment.reflection_intensity * fresnel * gate).clamp(0.0, 1.0);
    if amount <= 0.0 {
        return color;
    }
    let mirror = normalized(sub(scale(2.0 * dot(normal, view), normal), view));
    let sharp = other.unwrap_or_else(|| environment_color(environment, mirror));
    let samples = [environment_color(environment, [0.0, 1.0, 0.0]), environment_color(environment, [0.0, -1.0, 0.0]), environment_color(environment, [1.0, 0.0, 0.0])];
    let blur = surface.roughness.clamp(0.0, 1.0).powi(2);
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    let own = [r, g, b];
    let out: [u8; 3] = std::array::from_fn::<u8, 3, _>(|index| {
        let average = (samples[0][index] + samples[1][index] + samples[2][index]) / 3.0;
        let seen = sharp[index] + (average - sharp[index]) * blur;
        let tint = 1.0 + (f32::from(surface.color[index]) / 255.0 - 1.0) * surface.metallic;
        (f32::from(own[index]) * (1.0 - amount) + seen * tint * amount).round().clamp(0.0, 255.0) as u8
    });
    if a == 255 { Color32::from_rgb(out[0], out[1], out[2]) } else { Color32::from_rgba_unmultiplied(out[0], out[1], out[2], a) }
}

/// One object as something a reflective surface can show: its triangles, a ball round it and its colour.
struct Mirror {
    id: u64,
    concave: bool,
    centre: V3,
    radius: f32,
    color: [f32; 3],
    triangles: Vec<[V3; 3]>,
}

/// The objects of `scene` that a reflection can show: the ones that are shown and mostly solid.
fn mirrors_of(scene: &Scene) -> Vec<Mirror> {
    let mut out = Vec::new();
    for object in scene.objects.iter().filter(|object| object.visible) {
        let surface = scene.surface_of(object);
        if surface.opacity < 0.5 {
            continue;
        }
        let mesh = mesh_of(object);
        let corners = world_vertices(object, &mesh);
        let middle = centre(&corners);
        let radius = corners.iter().map(|corner| dot(sub(*corner, middle), sub(*corner, middle)).sqrt()).fold(0.0_f32, f32::max);
        let mut triangles = Vec::new();
        for ids in &mesh.faces {
            for index in 1..ids.len().saturating_sub(1) {
                triangles.push([corners[ids[0]], corners[ids[index]], corners[ids[index + 1]]]);
            }
        }
        // Lit a little less than face on, as most of what a reflection shows is at a slant.
        let color = surface.color.map(|channel| f32::from(channel) * 0.8);
        out.push(Mirror { id: object.id, concave: object.primitive == Primitive::Torus, centre: middle, radius, color, triangles });
    }
    out
}

/// The colour of the nearest object the ray from `origin` going `direction` (a unit vector) meets; the object `own` is
/// skipped unless it is concave. None when it meets none.
fn mirror_hit(mirrors: &[Mirror], origin: V3, direction: V3, own: u64) -> Option<[f32; 3]> {
    let mut best: Option<(f32, [f32; 3])> = None;
    for mirror in mirrors {
        if mirror.id == own && !mirror.concave {
            continue;
        }
        if !ray_meets_sphere(origin, direction, mirror.centre, mirror.radius) {
            continue;
        }
        for [a, b, c] in &mirror.triangles {
            if let Some(distance) = ray_triangle(origin, direction, *a, *b, *c)
                && distance > 1e-4
                && best.is_none_or(|(nearest, _)| distance < nearest)
            {
                best = Some((distance, mirror.color));
            }
        }
    }
    best.map(|(_, color)| color)
}

// ----------------------------------------------------------------------------- picking

/// How far along the ray from `origin` going `direction` the triangle `a`, `b`, `c` is hit, from either side
/// (Moeller-Trumbore); none when the ray misses it.
fn ray_triangle(origin: V3, direction: V3, a: V3, b: V3, c: V3) -> Option<f32> {
    let edge1 = sub(b, a);
    let edge2 = sub(c, a);
    let p = cross(direction, edge2);
    let determinant = dot(edge1, p);
    if determinant.abs() < 1e-9 {
        return None;
    }
    let inverse = 1.0 / determinant;
    let from_a = sub(origin, a);
    let u = dot(from_a, p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(from_a, edge1);
    let v = dot(direction, q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let distance = dot(edge2, q) * inverse;
    (distance > NEAR).then_some(distance)
}

/// The id of the nearest visible object the ray through the screen point `point` hits; none on empty space.
fn pick(scene: &Scene, projector: &Projector, point: Pos2) -> Option<u64> {
    let direction = projector.ray(point);
    let mut best: Option<(f32, u64)> = None;
    for object in scene.objects.iter().filter(|object| object.visible) {
        let mesh = mesh_of(object);
        let corners = world_vertices(object, &mesh);
        for ids in mesh.faces.iter().chain(mesh.pick.iter()) {
            // A face is a convex polygon: its triangles are a fan from its first corner.
            for index in 1..ids.len().saturating_sub(1) {
                let hit = ray_triangle(projector.eye, direction, corners[ids[0]], corners[ids[index]], corners[ids[index + 1]]);
                if let Some(distance) = hit
                    && best.is_none_or(|(nearest, _)| distance < nearest)
                {
                    best = Some((distance, object.id));
                }
            }
        }
    }
    best.map(|(_, id)| id)
}

// ----------------------------------------------------------------------------- drawing

const BACKGROUND: Color32 = Color32::from_rgb(34, 36, 40);
/// The light squares of the material preview's backdrop.
const CHECKER: Color32 = Color32::from_rgb(58, 61, 67);
const GRID: Color32 = Color32::from_rgb(58, 61, 67);
const AXIS_X: Color32 = Color32::from_rgb(150, 64, 64);
const AXIS_Z: Color32 = Color32::from_rgb(64, 96, 150);

/// `rgb` as a colour.
fn rgb(color: [u8; 3]) -> Color32 {
    Color32::from_rgb(color[0], color[1], color[2])
}

/// `color` with its red, green and blue times `factor` (its opacity unchanged).
fn brightened(color: Color32, factor: f32) -> Color32 {
    if (factor - 1.0).abs() < 1e-6 {
        return color;
    }
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    let scaled = |value: u8| (f32::from(value) * factor).round().clamp(0.0, 255.0) as u8;
    if a == 255 { Color32::from_rgb(scaled(r), scaled(g), scaled(b)) } else { Color32::from_rgba_unmultiplied(scaled(r), scaled(g), scaled(b), a) }
}

/// Fills `rect` with the environment's background: its colour, or its gradient from the top colour to the bottom one.
fn draw_background(painter: &egui::Painter, rect: Rect, environment: &Environment) {
    match environment.background {
        BackgroundMode::Solid => {
            painter.rect_filled(rect, 0.0, rgb(environment.color));
        }
        BackgroundMode::Gradient => {
            let (top, bottom) = (rgb(environment.gradient_top), rgb(environment.gradient_bottom));
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(rect.left_top(), top);
            mesh.colored_vertex(rect.right_top(), top);
            mesh.colored_vertex(rect.right_bottom(), bottom);
            mesh.colored_vertex(rect.left_bottom(), bottom);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            painter.add(Shape::mesh(mesh));
        }
    }
}

/// The grid's line colour: [`GRID`], or a lighter one over a light background so the lines still show.
fn grid_color(environment: &Environment) -> Color32 {
    let luminance = |color: [u8; 3]| (u32::from(color[0]) * 3 + u32::from(color[1]) * 6 + u32::from(color[2])) / 10;
    let behind = match environment.background {
        BackgroundMode::Solid => luminance(environment.color),
        BackgroundMode::Gradient => (luminance(environment.gradient_top) + luminance(environment.gradient_bottom)) / 2,
    };
    if behind > 128 { Color32::from_rgb(150, 155, 165) } else { GRID }
}

/// The ground plane: a flat square at height 0 as far out as the grid goes, in the ground colour lit by the brightness.
/// A square with a corner behind the camera is drawn in tiles, so that the part in front still shows.
fn draw_ground(painter: &egui::Painter, projector: &Projector, environment: &Environment) {
    if !environment.ground_visible {
        return;
    }
    let (_, half) = environment.grid_lines();
    let fill = brightened(rgb(environment.ground_color), environment.brightness);
    let corners = |x0: f32, z0: f32, x1: f32, z1: f32| -> Option<Vec<Pos2>> {
        [[x0, 0.0, z0], [x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1]].iter().map(|corner| projector.project(*corner).map(|(point, _)| point)).collect()
    };
    if let Some(points) = corners(-half, -half, half, half) {
        painter.add(Shape::convex_polygon(points, fill, Stroke::NONE));
        return;
    }
    let tiles = 8_i32;
    let size = 2.0 * half / tiles as f32;
    for row in 0..tiles {
        for column in 0..tiles {
            let (x0, z0) = (-half + column as f32 * size, -half + row as f32 * size);
            if let Some(points) = corners(x0, z0, x0 + size, z0 + size) {
                painter.add(Shape::convex_polygon(points, fill, Stroke::new(0.5, fill)));
            }
        }
    }
}

/// The ground grid, as far out each way as the environment says, with the X and Z axes coloured. Nothing when the grid
/// is hidden.
fn draw_grid(painter: &egui::Painter, projector: &Projector, environment: &Environment) {
    if !environment.grid_visible {
        return;
    }
    let (count, half) = environment.grid_lines();
    let line_color = grid_color(environment);
    for step in -count..=count {
        let at = step as f32 * environment.grid_spacing;
        let along_x = (projector.project([-half, 0.0, at]), projector.project([half, 0.0, at]));
        let along_z = (projector.project([at, 0.0, -half]), projector.project([at, 0.0, half]));
        for (line, axis) in [(along_x, AXIS_X), (along_z, AXIS_Z)] {
            if let (Some((from, _)), Some((to, _))) = line {
                let (color, width) = if step == 0 { (axis, 1.5) } else { (line_color, 1.0) };
                painter.line_segment([from, to], Stroke::new(width, color));
            }
        }
    }
}

/// The largest 16:9 rectangle that fits inside `rect` with a margin: the camera's frame.
fn camera_frame(rect: Rect) -> Rect {
    let available = rect.shrink(12.0);
    let width = available.width().min(available.height() * 16.0 / 9.0).max(1.0);
    Rect::from_center_size(rect.center(), vec2(width, width * 9.0 / 16.0))
}

/// The scene as `camera` sees it, drawn into `frame` with the viewport's own drawing (background, ground, grid, objects, the
/// same lighting and brightness); the painter's clip should be the frame. Nothing is shown as selected, as in a render.
fn draw_through_camera(painter: &egui::Painter, frame: Rect, scene: &Scene, camera: &SceneCamera, textures: &HashMap<u64, egui::TextureId>) {
    let mut shown = scene.clone();
    shown.selected = None;
    draw_background(painter, frame, &shown.environment);
    let projector = Projector::for_camera(camera, frame);
    draw_ground(painter, &projector, &shown.environment);
    draw_ground_shadows(painter, &projector, &shown);
    draw_grid(painter, &projector, &shown.environment);
    draw_objects(painter, &shown, &projector, textures);
}

/// The Cameras panel's preview of the camera `id`: the scene seen through it, in `rect` (a 16:9 shape is best), with its
/// own frame. A camera that is not in the scene shows an empty frame.
pub(crate) fn paint_camera_preview(ctx: &egui::Context, painter: &egui::Painter, rect: Rect, id: u64) {
    let scene = with_scene(ctx, |scene| scene.clone());
    painter.rect_filled(rect, 0.0, Color32::from_gray(18));
    if let Some(camera) = scene.camera(id) {
        let textures = texture_ids(ctx, &scene.textures);
        draw_through_camera(&painter.with_clip_rect(rect), rect, &scene, camera, &textures);
    }
}

/// The nearest camera whose marker is within [`CAMERA_GRAB`] pixels of `point`.
fn pick_camera(scene: &Scene, projector: &Projector, point: Pos2) -> Option<u64> {
    scene
        .cameras
        .iter()
        .filter_map(|camera| projector.project(camera.position).map(|(at, _)| (at.distance(point), camera.id)))
        .filter(|(distance, _)| *distance <= CAMERA_GRAB)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id)
}

/// A marker for every camera: its frame as a pyramid from the camera's position (the accent colour when selected).
fn draw_cameras(painter: &egui::Painter, scene: &Scene, projector: &Projector) {
    for camera in &scene.cameras {
        let Some((at, _)) = projector.project(camera.position) else {
            continue;
        };
        let selected = scene.selected_camera == Some(camera.id);
        let color = if selected { ACCENT } else { Color32::from_rgb(120, 200, 255) };
        let line = Stroke::new(1.5, color);
        let forward = normalized(rotated([0.0, 0.0, -1.0], camera.rotation));
        let right = normalized(cross(forward, rotated([0.0, 1.0, 0.0], camera.rotation)));
        let up = cross(right, forward);
        let depth = 0.8;
        let half_height = match camera.mode {
            CameraMode::Perspective => depth * (SENSOR_HEIGHT * 0.5) / camera.focal_length,
            CameraMode::Orthographic => 0.3,
        };
        let half_width = half_height * 16.0 / 9.0;
        let middle = add(camera.position, scale(depth, forward));
        let corners: Vec<Option<Pos2>> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .iter()
            .map(|(x, y)| projector.project(add(middle, add(scale(x * half_width, right), scale(y * half_height, up)))).map(|(point, _)| point))
            .collect();
        for (index, corner) in corners.iter().enumerate() {
            if let Some(corner) = corner {
                painter.line_segment([at, *corner], line);
                if let Some(next) = corners[(index + 1) % corners.len()] {
                    painter.line_segment([*corner, next], line);
                }
            }
        }
        painter.circle(at, 4.0, color, Stroke::new(1.0, Color32::from_gray(20)));
    }
}

/// The nearest visible light whose marker is within [`LIGHT_GRAB`] pixels of `point`.
fn pick_light(scene: &Scene, projector: &Projector, point: Pos2) -> Option<u64> {
    scene
        .lights
        .iter()
        .filter(|light| light.visible)
        .filter_map(|light| projector.project(light.position).map(|(at, _)| (at.distance(point), light.id)))
        .filter(|(distance, _)| *distance <= LIGHT_GRAB)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id)
}

/// A marker for every light that is on: a dot in the light's colour (a ring of rays and an arrow for a Directional light,
/// a cone for a Spot light), outlined in the accent colour when selected.
fn draw_lights(painter: &egui::Painter, scene: &Scene, projector: &Projector) {
    for light in scene.lights.iter().filter(|light| light.visible) {
        let Some((at, _)) = projector.project(light.position) else {
            continue;
        };
        let edge = Stroke::new(1.5, if scene.selected_light == Some(light.id) { ACCENT } else { Color32::from_gray(20) });
        let line = Stroke::new(1.5, if scene.selected_light == Some(light.id) { ACCENT } else { rgb(light.color) });
        let direction = light_direction(light);
        match light.kind {
            LightKind::Point => {}
            LightKind::Directional => {
                for step in 0..8 {
                    let angle = step as f32 * std::f32::consts::TAU / 8.0;
                    let ray = vec2(angle.cos(), angle.sin());
                    painter.line_segment([at + ray * 9.0, at + ray * 13.0], line);
                }
                if let Some((to, _)) = projector.project(add(light.position, scale(1.5, direction))) {
                    painter.line_segment([at, to], line);
                }
            }
            LightKind::Spot => {
                let length = light.range.min(2.0);
                let tip = add(light.position, scale(length, direction));
                let helper = if direction[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
                let across = normalized(cross(direction, helper));
                let up = cross(direction, across);
                let radius = length * (light.spot_angle * 0.5).to_radians().tan().min(20.0);
                let rim: Vec<Option<Pos2>> = (0..16)
                    .map(|step| {
                        let angle = step as f32 * std::f32::consts::TAU / 16.0;
                        projector.project(add(tip, add(scale(radius * angle.cos(), across), scale(radius * angle.sin(), up)))).map(|(point, _)| point)
                    })
                    .collect();
                for (index, point) in rim.iter().enumerate() {
                    if let (Some(from), Some(to)) = (point, rim[(index + 1) % rim.len()]) {
                        painter.line_segment([*from, to], line);
                    }
                    if index % 4 == 0
                        && let Some(point) = point
                    {
                        painter.line_segment([at, *point], line);
                    }
                }
            }
        }
        painter.circle(at, 6.0, rgb(light.color), edge);
    }
}

/// Every visible object's faces, far to near, then the selected object's outline.
fn draw_objects(painter: &egui::Painter, scene: &Scene, projector: &Projector, textures: &HashMap<u64, egui::TextureId>) {
    let world = ShadowWorld::of(scene);
    let reflections = (scene.environment.reflections && scene.environment.reflection_intensity > 0.0).then_some(&scene.environment);
    let mirrors = if reflections.is_some() { mirrors_of(scene) } else { Vec::new() };
    let mut all: Vec<Face> = scene
        .objects
        .iter()
        .filter(|object| object.visible)
        .flat_map(|object| faces_shaded_parts(object, &scene.surfaces_of(object), projector, scene.selected == Some(object.id), &scene.lights, world.as_ref().filter(|_| object.receives_shadow), reflections, &mirrors, true))
        .collect();
    let brightness = scene.environment.brightness;
    for face in &mut all {
        face.color = brightened(face.color, brightness);
    }
    all.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    for face in all {
        // An image face has no outline: the seams between its triangles would show.
        let dark = face.color.gamma_multiply(0.6);
        let edge = if face.textured.is_some() {
            Stroke::NONE
        } else if face.cell {
            // A cell hides its seams with its own colour; only the edge of the whole face is drawn dark.
            Stroke::new(1.0, face.color)
        } else {
            Stroke::new(1.0, dark)
        };
        let border = face.border.clone();
        paint_face(painter, face, textures, edge);
        for [from, to] in border {
            painter.line_segment([from, to], Stroke::new(1.0, dark));
        }
    }
    if let Some(object) = scene.selected_object().filter(|object| object.visible) {
        for [from, to] in silhouette(&faces(object, projector, true)) {
            painter.line_segment([from, to], Stroke::new(2.5, ACCENT));
        }
    }
}

// ----------------------------------------------------------------------------- the material preview

/// The Materials panel's preview of `material`: a sphere lit as the scene lights its objects, drawn with the same
/// shading into `rect`.
pub(crate) fn paint_material_preview(painter: &egui::Painter, rect: Rect, material: &Material, textures: &HashMap<u64, egui::TextureId>) {
    painter.rect_filled(rect, 6.0, BACKGROUND);
    // A chequered backdrop, so that an opacity below 1 can be seen against something.
    let cell = (rect.width() / 8.0).max(4.0);
    let squares = (rect.width() / cell).ceil() as i32;
    for row in 0..squares {
        for column in 0..squares {
            if (row + column) % 2 == 0 {
                let square = Rect::from_min_size(rect.min + vec2(column as f32 * cell, row as f32 * cell), vec2(cell, cell)).intersect(rect);
                painter.rect_filled(square, 0.0, CHECKER);
            }
        }
    }
    let mut faces = material_preview_faces(rect, &material.surface());
    faces.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    for face in faces {
        // A solid face gets an outline of its own colour (it hides the seams between faces); a translucent one would
        // show that outline doubled, so it has none.
        let edge = if face.color.a() == 255 && face.textured.is_none() { Stroke::new(1.0, face.color) } else { Stroke::NONE };
        paint_face(painter, face, textures, edge);
    }
}

/// The faces of the preview sphere for `surface`, in a camera looking at it from the front and a little above.
fn material_preview_faces(rect: Rect, surface: &Surface) -> Vec<Face> {
    let camera = Camera { yaw: 0.0, pitch: 0.25, distance: 2.1, target: ORIGIN };
    let projector = Projector::new(&camera, rect);
    let mesh = sphere_mesh_cut(24, 40);
    let sphere = Object3d {
        id: 0,
        name: String::new(),
        primitive: Primitive::Sphere,
        position: ORIGIN,
        rotation: [0.0; 3],
        scale: [1.0; 3],
        visible: true,
        color: surface.color,
        material: None,
        casts_shadow: true,
        receives_shadow: true,
        text: None,
    };
    let corners = world_vertices(&sphere, &mesh);
    mesh.faces
        .iter()
        .filter_map(|ids| {
            let points: Vec<V3> = ids.iter().map(|id| corners[*id]).collect();
            let normal = face_normal(&points);
            let to_eye = normalized(sub(projector.eye, centre(&points)));
            if dot(normal, to_eye) <= 0.0 {
                return None;
            }
            let projected: Vec<(Pos2, f32)> = points.iter().filter_map(|corner| projector.project(*corner)).collect();
            if projected.len() < points.len() {
                return None;
            }
            let depth = projected.iter().map(|(_, depth)| depth).sum::<f32>() / projected.len() as f32;
            let outline: Vec<Pos2> = projected.iter().map(|(point, _)| *point).collect();
            let textured = textured_for(surface, Primitive::Sphere, &points, &points, &outline, &projector);
            Some(Face { depth, points: outline, ids: ids.clone(), color: shade(surface, normal, to_eye), textured, cell: false, border: Vec::new() })
        })
        .collect()
}

// ----------------------------------------------------------------------------- the Move tool

/// The three axes of the scene, as the Move tool's arrows: X (red), Y (green), Z (blue).
const AXES: [V3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
const AXIS_COLORS: [Color32; 3] = [Color32::from_rgb(226, 76, 76), Color32::from_rgb(96, 200, 96), Color32::from_rgb(84, 132, 232)];
const AXIS_NAMES: [&str; 3] = ["X", "Y", "Z"];

/// An arrow's length as a share of the distance to the camera, so it keeps its size on the screen as the view zooms.
const ARROW_SHARE: f32 = 0.2;

/// How near to an arrow, in screen points, the pointer takes hold of it.
const GRAB_RADIUS: f32 = 9.0;

/// An arrow being dragged: its axis, the object's position when the drag began and where along the axis the pointer
/// took hold. The object is always put at `start` plus the pointer's travel along the axis, so it does not drift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AxisDrag {
    pub axis: usize,
    pub start: V3,
    pub grab: f32,
}

/// The length of the arrows of an object at `origin`.
fn arrow_length(projector: &Projector, origin: V3) -> f32 {
    let depth = dot(sub(origin, projector.eye), projector.forward).max(NEAR);
    depth * ARROW_SHARE
}

/// The screen ends (object, tip) of the arrow along `axis` of an object at `origin`; none when either is out of view.
fn arrow_ends(projector: &Projector, origin: V3, axis: usize) -> Option<(Pos2, Pos2)> {
    let tip = add(origin, scale(arrow_length(projector, origin), AXES[axis]));
    Some((projector.project(origin)?.0, projector.project(tip)?.0))
}

/// The distance from the point `p` to the segment `a`-`b`.
fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let along = b - a;
    let length_squared = along.length_sq();
    let t = if length_squared < 1e-6 { 0.0 } else { ((p - a).dot(along) / length_squared).clamp(0.0, 1.0) };
    (p - (a + along * t)).length()
}

/// The arrow of an object at `origin` that the screen point `point` is on, the nearest within [`GRAB_RADIUS`].
fn hit_arrow(projector: &Projector, origin: V3, point: Pos2) -> Option<usize> {
    (0..3)
        .filter_map(|axis| {
            let (from, to) = arrow_ends(projector, origin, axis)?;
            let distance = segment_distance(point, from, to);
            (distance <= GRAB_RADIUS).then_some((distance, axis))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, axis)| axis)
}

/// Where along the line through `origin` going `axis` (a unit vector) the ray from `eye` going `direction` passes
/// closest to it, as a distance from `origin`; none when the ray runs parallel to the line.
fn axis_param(origin: V3, axis: V3, eye: V3, direction: V3) -> Option<f32> {
    let w = sub(origin, eye);
    let b = dot(axis, direction);
    let denominator = 1.0 - b * b;
    if denominator < 1e-4 {
        return None;
    }
    Some((b * dot(direction, w) - dot(axis, w)) / denominator)
}

/// The arrow drag that starts at the screen point `point` on the object at `position`, when an arrow is there.
fn begin_drag(projector: &Projector, position: V3, point: Pos2) -> Option<AxisDrag> {
    let axis = hit_arrow(projector, position, point)?;
    let grab = axis_param(position, AXES[axis], projector.eye, projector.ray(point))?;
    Some(AxisDrag { axis, start: position, grab })
}

/// Where the drag puts the object when the pointer is at `point`; none when the pointer's ray runs along the axis.
fn dragged_position(projector: &Projector, drag: &AxisDrag, point: Pos2) -> Option<V3> {
    let now = axis_param(drag.start, AXES[drag.axis], projector.eye, projector.ray(point))?;
    Some(add(drag.start, scale(now - drag.grab, AXES[drag.axis])))
}

/// `color` halfway to white: an arrow the pointer is on.
fn brighter(color: Color32) -> Color32 {
    let mix = |value: u8| (f32::from(value) * 0.5 + 127.5).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(mix(color.r()), mix(color.g()), mix(color.b()))
}

/// The Move tool's arrows on the selected object: a line and an arrowhead for each axis, the one under the pointer or
/// being dragged brighter. Drawn over the scene.
fn draw_gizmo(painter: &egui::Painter, scene: &Scene, projector: &Projector, hovered: Option<usize>) {
    let Some(object) = scene.selected_object().filter(|object| object.visible && scene.move_mode) else {
        return;
    };
    let active = scene.gizmo_drag.map(|drag| drag.axis).or(hovered);
    for axis in 0..3 {
        let Some((from, to)) = arrow_ends(projector, object.position, axis) else {
            continue;
        };
        let color = if active == Some(axis) { brighter(AXIS_COLORS[axis]) } else { AXIS_COLORS[axis] };
        let width = if active == Some(axis) { 3.5 } else { 2.5 };
        painter.line_segment([from, to], Stroke::new(width, color));
        let direction = to - from;
        if direction.length() > 1.0 {
            let forward = direction.normalized();
            let side = vec2(-forward.y, forward.x);
            let base = to - forward * 12.0;
            painter.add(Shape::convex_polygon(vec![to + forward * 4.0, base + side * 5.5, base - side * 5.5], color, Stroke::NONE));
            painter.text(to + forward * 14.0, Align2::CENTER_CENTER, AXIS_NAMES[axis], FontId::proportional(11.0), color);
        }
    }
}

// ----------------------------------------------------------------------------- the Rotate tool

/// How many straight pieces a ring is drawn and picked as.
const RING_SEGMENTS: usize = 64;

/// A ring being dragged: its axis, the object's rotation when the drag began, the pointer's last angle round the axis
/// and the angle it has gone through since the press (in radians, going past a half turn without a jump). The object
/// always takes `start` turned by `total`, so it does not drift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RingDrag {
    pub axis: usize,
    pub start: V3,
    pub last: f32,
    pub total: f32,
}

/// The radius of the rings of an object at `origin`.
fn ring_radius(projector: &Projector, origin: V3) -> f32 {
    arrow_length(projector, origin) * 0.9
}

/// Two unit vectors in the plane across `axis`, `u` then `v` so that `u` turned toward `v` is a positive turn about it.
fn plane_basis(axis: usize) -> (V3, V3) {
    let helper = if axis == 1 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = normalized(cross(AXES[axis], helper));
    (u, cross(AXES[axis], u))
}

/// The points of the ring about `axis` of an object at `origin`, going round once (the first point comes again last).
fn ring_points(origin: V3, axis: usize, radius: f32) -> Vec<V3> {
    let (u, v) = plane_basis(axis);
    (0..=RING_SEGMENTS)
        .map(|step| {
            let angle = std::f32::consts::TAU * step as f32 / RING_SEGMENTS as f32;
            add(origin, add(scale(radius * angle.cos(), u), scale(radius * angle.sin(), v)))
        })
        .collect()
}

/// The ring of an object at `origin` that the screen point `point` is on, the nearest within [`GRAB_RADIUS`].
fn hit_ring(projector: &Projector, origin: V3, point: Pos2) -> Option<usize> {
    let radius = ring_radius(projector, origin);
    (0..3)
        .filter_map(|axis| {
            let screen: Vec<Option<Pos2>> = ring_points(origin, axis, radius).iter().map(|p| projector.project(*p).map(|(at, _)| at)).collect();
            let distance = screen.windows(2).filter_map(|pair| Some(segment_distance(point, pair[0]?, pair[1]?))).min_by(f32::total_cmp)?;
            (distance <= GRAB_RADIUS).then_some((distance, axis))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, axis)| axis)
}

/// The angle, in radians, of the pointer round `axis` through `origin`: where the ray through the screen point `point`
/// meets the plane across the axis, measured in [`plane_basis`]. None when the ray runs along that plane or away from it.
fn ring_angle(projector: &Projector, origin: V3, axis: usize, point: Pos2) -> Option<f32> {
    let direction = projector.ray(point);
    let denominator = dot(direction, AXES[axis]);
    if denominator.abs() < 1e-3 {
        return None;
    }
    let along = dot(sub(origin, projector.eye), AXES[axis]) / denominator;
    if along <= 0.0 {
        return None;
    }
    let relative = sub(add(projector.eye, scale(along, direction)), origin);
    let (u, v) = plane_basis(axis);
    Some(dot(relative, v).atan2(dot(relative, u)))
}

/// `angle` brought into a half turn either side of none: the shortest way round.
fn shortest(angle: f32) -> f32 {
    let turn = std::f32::consts::TAU;
    angle - turn * (angle / turn).round()
}

/// The rotation (degrees about X, then Y, then Z) of an object that had `start` and is turned about the scene axis
/// `axis` by `radians` more. The turns about the scene axes do not add in these three values, so the new rotation is
/// worked out as a whole and written back as three angles, each within a half turn.
fn rotation_after(start: V3, axis: usize, radians: f32) -> V3 {
    let mut turn = [0.0; 3];
    turn[axis] = radians.to_degrees();
    // The columns of the object's turn, each turned again about the axis.
    let column = |index: usize| rotated(rotated(AXES[index], start), turn);
    let (c0, c1, c2) = (column(0), column(1), column(2));
    let pitch = (-c0[2]).clamp(-1.0, 1.0).asin();
    let (x, y, z) = if pitch.cos() > 1e-4 {
        (c1[2].atan2(c2[2]), pitch, c0[1].atan2(c0[0]))
    } else {
        // Looking straight along an axis the first and last turns are one: the last is taken as none.
        ((-c2[1]).atan2(c1[1]), pitch, 0.0)
    };
    [x, y, z].map(f32::to_degrees)
}

/// The ring drag that starts at the screen point `point` on the object at `position` turned `rotation`, when a ring is there.
fn begin_ring_drag(projector: &Projector, position: V3, rotation: V3, point: Pos2) -> Option<RingDrag> {
    let axis = hit_ring(projector, position, point)?;
    let last = ring_angle(projector, position, axis, point)?;
    Some(RingDrag { axis, start: rotation, last, total: 0.0 })
}

/// The Rotate tool's rings on the selected object: one for each axis, the half nearer the camera bright and the half
/// behind it dim, the one under the pointer or being dragged brighter. Drawn over the scene.
fn draw_rings(painter: &egui::Painter, scene: &Scene, projector: &Projector, hovered: Option<usize>) {
    let Some(object) = scene.selected_object().filter(|object| object.visible && scene.rotate_mode) else {
        return;
    };
    let active = scene.ring_drag.map(|drag| drag.axis).or(hovered);
    let radius = ring_radius(projector, object.position);
    let to_eye = sub(projector.eye, object.position);
    for axis in 0..3 {
        let color = if active == Some(axis) { brighter(AXIS_COLORS[axis]) } else { AXIS_COLORS[axis] };
        let width = if active == Some(axis) { 3.5 } else { 2.5 };
        let points = ring_points(object.position, axis, radius);
        for pair in points.windows(2) {
            let (Some((from, _)), Some((to, _))) = (projector.project(pair[0]), projector.project(pair[1])) else {
                continue;
            };
            let near = dot(sub(centre(pair), object.position), to_eye) >= 0.0;
            painter.line_segment([from, to], Stroke::new(width, if near { color } else { color.gamma_multiply(0.3) }));
        }
        if let Some((at, _)) = projector.project(points[0]) {
            painter.text(at, Align2::CENTER_CENTER, AXIS_NAMES[axis], FontId::proportional(11.0), color);
        }
    }
}

// ----------------------------------------------------------------------------- the Scale tool

/// A handle being dragged: its axis (of the object, so it turns with it), the object's place, turn and scale when the
/// drag began, the handle's length and where along it the pointer took hold. The object always takes `start` times
/// the handle's growth, so it does not drift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScaleDrag {
    pub axis: usize,
    pub position: V3,
    pub direction: V3,
    pub start: V3,
    pub length: f32,
    pub grab: f32,
}

/// The direction of the handle `axis` of an object turned `rotation`: the object's own axis.
fn handle_direction(rotation: V3, axis: usize) -> V3 {
    rotated(AXES[axis], rotation)
}

/// The screen ends (object, tip) of the handle along `direction` from `origin`; none when either is out of view.
fn handle_ends(projector: &Projector, origin: V3, direction: V3) -> Option<(Pos2, Pos2)> {
    let tip = add(origin, scale(arrow_length(projector, origin), direction));
    Some((projector.project(origin)?.0, projector.project(tip)?.0))
}

/// The handle of an object at `origin` turned `rotation` that the screen point `point` is on, the nearest within
/// [`GRAB_RADIUS`].
fn hit_handle(projector: &Projector, origin: V3, rotation: V3, point: Pos2) -> Option<usize> {
    (0..3)
        .filter_map(|axis| {
            let (from, to) = handle_ends(projector, origin, handle_direction(rotation, axis))?;
            let distance = segment_distance(point, from, to);
            (distance <= GRAB_RADIUS).then_some((distance, axis))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, axis)| axis)
}

/// The handle drag that starts at the screen point `point` on an object at `position` turned `rotation` and scaled `size`.
fn begin_scale_drag(projector: &Projector, position: V3, rotation: V3, size: V3, point: Pos2) -> Option<ScaleDrag> {
    let axis = hit_handle(projector, position, rotation, point)?;
    let direction = handle_direction(rotation, axis);
    let grab = axis_param(position, direction, projector.eye, projector.ray(point))?;
    Some(ScaleDrag { axis, position, direction, start: size, length: arrow_length(projector, position), grab })
}

/// The scale the drag gives the object when the pointer is at `point`: the dragged axis grows with the pointer's
/// travel along the handle, by the handle's length for a doubling, and the other two stay as they were. None when the
/// pointer's ray runs along the axis.
fn dragged_scale(projector: &Projector, drag: &ScaleDrag, point: Pos2) -> Option<V3> {
    let now = axis_param(drag.position, drag.direction, projector.eye, projector.ray(point))?;
    let mut size = drag.start;
    size[drag.axis] = (drag.start[drag.axis] * (1.0 + (now - drag.grab) / drag.length.max(1e-3))).clamp(SCALE_MIN, SCALE_MAX);
    Some(size)
}

/// The Scale tool's handles on the selected object: a line and a square for each axis, the one under the pointer or
/// being dragged brighter. Drawn over the scene.
fn draw_handles(painter: &egui::Painter, scene: &Scene, projector: &Projector, hovered: Option<usize>) {
    let Some(object) = scene.selected_object().filter(|object| object.visible && scene.scale_mode) else {
        return;
    };
    let active = scene.scale_drag.map(|drag| drag.axis).or(hovered);
    for axis in 0..3 {
        let Some((from, to)) = handle_ends(projector, object.position, handle_direction(object.rotation, axis)) else {
            continue;
        };
        let color = if active == Some(axis) { brighter(AXIS_COLORS[axis]) } else { AXIS_COLORS[axis] };
        let width = if active == Some(axis) { 3.5 } else { 2.5 };
        painter.line_segment([from, to], Stroke::new(width, color));
        painter.rect_filled(Rect::from_center_size(to, vec2(10.0, 10.0)), 1.0, color);
        let outward = if (to - from).length() > 1.0 { (to - from).normalized() } else { vec2(0.0, -1.0) };
        painter.text(to + outward * 14.0, Align2::CENTER_CENTER, AXIS_NAMES[axis], FontId::proportional(11.0), color);
    }
}

// ----------------------------------------------------------------------------- navigation

/// What the pointer did over the viewport this pass, read before the scene is borrowed (the scene lives in the egui
/// context's memory, whose lock the input reads must not be taken under).
struct Gesture {
    drag: egui::Vec2,
    pans: bool,
    orbits: bool,
    scroll: f32,
    pinch: f32,
    reset: bool,
}

fn gesture(response: &egui::Response, ui: &egui::Ui) -> Gesture {
    let (shift, scroll, pinch) = ui.input(|input| (input.modifiers.shift, input.smooth_scroll_delta.y, input.zoom_delta()));
    let primary = response.dragged_by(egui::PointerButton::Primary);
    let pans = response.dragged_by(egui::PointerButton::Middle) || response.dragged_by(egui::PointerButton::Secondary) || (shift && primary);
    // The wheel and a pinch zoom only while the pointer is over the viewport.
    let over = response.hovered();
    Gesture {
        drag: response.drag_delta(),
        pans,
        orbits: primary && !pans,
        scroll: if over { scroll } else { 0.0 },
        pinch: if over { pinch } else { 1.0 },
        reset: response.double_clicked(),
    }
}

/// Applies a gesture to the camera. Returns whether the camera changed.
fn navigate(camera: &mut Camera, gesture: &Gesture) -> bool {
    let before = camera.clone();
    if gesture.pans {
        pan(camera, gesture.drag);
    } else if gesture.orbits {
        camera.yaw -= gesture.drag.x * 0.01;
        camera.pitch = (camera.pitch + gesture.drag.y * 0.01).clamp(-1.5, 1.5);
    }
    camera.distance = (camera.distance * (1.0 - gesture.scroll * 0.002) / gesture.pinch).clamp(1.5, 80.0);
    if gesture.reset {
        *camera = Camera::default();
    }
    camera.yaw != before.yaw || camera.pitch != before.pitch || camera.distance != before.distance || camera.target != before.target
}

/// Moves the camera's target with the drag, in the screen's plane.
fn pan(camera: &mut Camera, drag: egui::Vec2) {
    let eye = camera.eye();
    let forward = normalized(sub(camera.target, eye));
    let right = normalized(cross(forward, [0.0, 1.0, 0.0]));
    let up = cross(right, forward);
    let amount = camera.distance * 0.0015;
    camera.target = sub(camera.target, scale(drag.x * amount, right));
    camera.target = add(camera.target, scale(drag.y * amount, up));
}

// ----------------------------------------------------------------------------- the Add Object menu

/// The Add Object button's and its menu's width, and one row's height.
const MENU_WIDTH: f32 = 112.0;
const ROW: f32 = 24.0;
const MENU_FILL: Color32 = Color32::from_rgb(44, 46, 52);

/// The Add Object button, at the top right of the viewport.
fn button_rect(rect: Rect) -> Rect {
    Rect::from_min_size(pos2(rect.right() - MENU_WIDTH - 10.0, rect.top() + 8.0), vec2(MENU_WIDTH, ROW))
}

/// The Move button, left of the Add Object button.
fn move_button_rect(rect: Rect) -> Rect {
    let add = button_rect(rect);
    Rect::from_min_size(pos2(add.left() - MOVE_WIDTH - 6.0, add.top()), vec2(MOVE_WIDTH, ROW))
}

/// The Rotate button, left of the Move button.
fn rotate_button_rect(rect: Rect) -> Rect {
    let move_button = move_button_rect(rect);
    Rect::from_min_size(pos2(move_button.left() - ROTATE_WIDTH - 6.0, move_button.top()), vec2(ROTATE_WIDTH, ROW))
}

/// The Scale button, left of the Rotate button.
fn scale_button_rect(rect: Rect) -> Rect {
    let rotate = rotate_button_rect(rect);
    Rect::from_min_size(pos2(rotate.left() - SCALE_WIDTH - 6.0, rotate.top()), vec2(SCALE_WIDTH, ROW))
}

/// The Scale button's width.
const SCALE_WIDTH: f32 = 64.0;

/// The Rotate button's width.
const ROTATE_WIDTH: f32 = 64.0;

/// The Move button's width.
const MOVE_WIDTH: f32 = 64.0;

/// The open menu, under the button: one row for each shape.
fn menu_rect(rect: Rect) -> Rect {
    let button = button_rect(rect);
    Rect::from_min_size(pos2(button.left(), button.bottom() + 4.0), vec2(MENU_WIDTH, Primitive::ALL.len() as f32 * ROW + 8.0))
}

/// Whether the screen point `point` is on the Add Object button or, while it is open, its menu: a click there is not
/// the viewport's.
fn over_menu(rect: Rect, open: bool, point: Pos2) -> bool {
    button_rect(rect).contains(point) || move_button_rect(rect).contains(point) || rotate_button_rect(rect).contains(point) || scale_button_rect(rect).contains(point) || (open && menu_rect(rect).contains(point))
}

/// The Move button: it turns the Move tool on and off, and shows when it is on.
fn move_button(ui: &mut egui::Ui, ctx: &egui::Context, rect: Rect, on: bool) {
    let button = egui::Button::new("Move").selected(on);
    if ui.put(move_button_rect(rect), button).on_hover_text("Move tool: drag an axis arrow to move the selected object").clicked() {
        apply(ctx, Action::Move(!on));
    }
}

/// The Rotate button: it turns the Rotate tool on and off (and the Move tool off), and shows when it is on.
fn rotate_button(ui: &mut egui::Ui, ctx: &egui::Context, rect: Rect, on: bool) {
    let button = egui::Button::new("Rotate").selected(on);
    if ui.put(rotate_button_rect(rect), button).on_hover_text("Rotate tool: drag a ring to turn the selected object about that axis").clicked() {
        apply(ctx, Action::Rotate(!on));
    }
}

/// The Scale button: it turns the Scale tool on and off (and the Move and Rotate tools off), and shows when it is on.
fn scale_button(ui: &mut egui::Ui, ctx: &egui::Context, rect: Rect, on: bool) {
    let button = egui::Button::new("Scale").selected(on);
    if ui.put(scale_button_rect(rect), button).on_hover_text("Scale tool: drag a handle to stretch the selected object along that axis").clicked() {
        apply(ctx, Action::Scale(!on));
    }
}

/// The Add Object button and, while it is open, the menu under it. A row adds that shape to the scene, selected;
/// Escape or a click in the viewport closes it. Drawn over the scene, so after it.
fn add_object_menu(ui: &mut egui::Ui, ctx: &egui::Context, rect: Rect, open: bool) {
    if ui.put(button_rect(rect), egui::Button::new("+ Add Object")).clicked() {
        apply(ctx, Action::Menu(!open));
    }
    if !open {
        return;
    }
    if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        apply(ctx, Action::Menu(false));
        return;
    }
    let menu = menu_rect(rect);
    ui.painter().rect_filled(menu, 4.0, MENU_FILL);
    for (row, primitive) in Primitive::ALL.into_iter().enumerate() {
        let at = Rect::from_min_size(pos2(menu.left() + 4.0, menu.top() + 4.0 + row as f32 * ROW), vec2(MENU_WIDTH - 8.0, ROW - 2.0));
        if ui.put(at, egui::Button::new(primitive.label())).clicked() {
            apply(ctx, Action::Add(primitive));
            apply(ctx, Action::Menu(false));
        }
    }
}

// ----------------------------------------------------------------------------- the viewport

/// The 3D viewport in the room `ui` has: the canvas area's, while Motion is current.
pub(crate) fn show(ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let rect = ui.max_rect();
    // As the document canvas does: every pointer move over the area runs a pass, so a drag reaches the camera.
    let on_screen = ctx.layer_transform_to_global(ui.layer_id()).map_or(rect, |to_screen| to_screen * rect);
    craft::ui::runtime::pointer::follows_pointer(&ctx, on_screen);
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    // Looking through a camera, the viewport only shows: nothing in it orbits, picks or drags.
    let camera_view = with_scene(&ctx, |scene| scene.viewing().is_some());
    let mut gesture = if camera_view { Gesture { drag: egui::Vec2::ZERO, pans: false, orbits: false, scroll: 0.0, pinch: 1.0, reset: false } } else { gesture(&response, ui) };
    // The pointer reads for the Move tool's arrows, taken before the scene is borrowed.
    let (press_origin, shift) = ui.input(|input| (input.pointer.press_origin(), input.modifiers.shift));
    let hover = response.hover_pos().filter(|_| !camera_view);
    let pointer = response.interact_pointer_pos();
    let primary_down = !camera_view && response.dragged_by(egui::PointerButton::Primary);
    // A click that ends a press without a drag. One on the Add Object button or its menu belongs to them.
    let click = response.interact_pointer_pos().filter(|_| response.clicked() && !camera_view);
    let drag_started = response.drag_started() && !camera_view;
    let (scene, revision, hovered) = with_scene(&ctx, |scene| {
        let projector = Projector::new(&scene.camera, rect);
        let arrows_on = scene.move_mode;
        let selected_at = scene.selected_object().filter(|object| object.visible).map(|object| (object.id, object.position));
        // A press on an arrow of the selected object starts a drag of that arrow, not an orbit.
        if drag_started
            && arrows_on
            && !shift
            && let (Some((id, position)), Some(point)) = (selected_at, press_origin)
            && !over_menu(rect, scene.menu_open, point)
        {
            scene.gizmo_drag = begin_drag(&projector, position, point);
            if scene.gizmo_drag.is_some() {
                scene.begin_change(id, Channel::Position);
            }
        }
        if let Some(drag) = scene.gizmo_drag {
            if !arrows_on || !primary_down || selected_at.is_none() {
                scene.end_drags();
            } else {
                if let (Some((id, _)), Some(point)) = (selected_at, pointer)
                    && let Some(position) = dragged_position(&projector, &drag, point)
                {
                    scene.set_position(id, position);
                }
                // The drag belongs to the arrow: the camera neither orbits nor pans with it.
                gesture.drag = egui::Vec2::ZERO;
                gesture.orbits = false;
                gesture.pans = false;
            }
        }
        // The same for the Rotate tool's rings.
        let rings_on = scene.rotate_mode;
        if drag_started
            && rings_on
            && !shift
            && let (Some((id, position)), Some(point)) = (selected_at, press_origin)
            && !over_menu(rect, scene.menu_open, point)
            && let Some(rotation) = scene.object(id).map(|object| object.rotation)
        {
            scene.ring_drag = begin_ring_drag(&projector, position, rotation, point);
            if scene.ring_drag.is_some() {
                scene.begin_change(id, Channel::Rotation);
            }
        }
        if let Some(mut drag) = scene.ring_drag {
            if !rings_on || !primary_down || selected_at.is_none() {
                scene.end_drags();
            } else {
                if let (Some((id, position)), Some(point)) = (selected_at, pointer)
                    && let Some(now) = ring_angle(&projector, position, drag.axis, point)
                {
                    drag.total += shortest(now - drag.last);
                    drag.last = now;
                    scene.ring_drag = Some(drag);
                    scene.set_rotation(id, rotation_after(drag.start, drag.axis, drag.total));
                }
                // The drag belongs to the ring: the camera neither orbits nor pans with it.
                gesture.drag = egui::Vec2::ZERO;
                gesture.orbits = false;
                gesture.pans = false;
            }
        }
        // And for the Scale tool's handles.
        let handles_on = scene.scale_mode;
        if drag_started
            && handles_on
            && !shift
            && let (Some((id, position)), Some(point)) = (selected_at, press_origin)
            && !over_menu(rect, scene.menu_open, point)
            && let Some((rotation, size)) = scene.object(id).map(|object| (object.rotation, object.scale))
        {
            scene.scale_drag = begin_scale_drag(&projector, position, rotation, size, point);
            if scene.scale_drag.is_some() {
                scene.begin_change(id, Channel::Scale);
            }
        }
        if let Some(drag) = scene.scale_drag {
            if !handles_on || !primary_down || selected_at.is_none() {
                scene.end_drags();
            } else {
                if let (Some((id, _)), Some(point)) = (selected_at, pointer)
                    && let Some(size) = dragged_scale(&projector, &drag, point)
                {
                    scene.set_scale(id, size);
                }
                // The drag belongs to the handle: the camera neither orbits nor pans with it.
                gesture.drag = egui::Vec2::ZERO;
                gesture.orbits = false;
                gesture.pans = false;
            }
        }
        let selected_turn = selected_at.and_then(|(id, _)| scene.object(id)).map_or([0.0; 3], |object| object.rotation);
        let over_arrow = |point: Pos2| {
            selected_at.is_some_and(|(_, position)| {
                (arrows_on && hit_arrow(&projector, position, point).is_some())
                    || (rings_on && hit_ring(&projector, position, point).is_some())
                    || (handles_on && hit_handle(&projector, position, selected_turn, point).is_some())
            })
        };
        if navigate(&mut scene.camera, &gesture) {
            scene.touch_view();
        }
        if drag_started {
            scene.set_menu(false);
        }
        if let Some(point) = click.filter(|point| !over_menu(rect, scene.menu_open, *point) && !over_arrow(*point)) {
            let projector = Projector::new(&scene.camera, rect);
            match (pick_light(scene, &projector, point), pick_camera(scene, &projector, point)) {
                (Some(light), _) => scene.select_light(Some(light)),
                (None, Some(camera)) => scene.select_camera(Some(camera)),
                (None, None) => {
                    let hit = pick(scene, &projector, point);
                    scene.select(hit);
                }
            }
            scene.set_menu(false);
        }
        let hovered = hover
            .filter(|point| scene.gizmo_drag.is_none() && scene.ring_drag.is_none() && scene.scale_drag.is_none() && !over_menu(rect, scene.menu_open, *point))
            .and_then(|point| {
                let (_, position) = selected_at?;
                if arrows_on {
                    hit_arrow(&projector, position, point)
                } else if rings_on {
                    hit_ring(&projector, position, point)
                } else if handles_on {
                    hit_handle(&projector, position, selected_turn, point)
                } else {
                    None
                }
            });
        (scene.clone(), scene.revision, hovered)
    });
    if hovered.is_some() || scene.gizmo_drag.is_some() || scene.ring_drag.is_some() || scene.scale_drag.is_some() {
        ctx.set_cursor_icon(egui::CursorIcon::Grab);
    }
    ctx.data_mut(|data| data.insert_temp(revision_id(), revision));
    remember(&ctx);
    let painter = ui.painter_at(rect);
    let textures = texture_ids(&ctx, &scene.textures);
    if let Some(camera) = scene.viewing() {
        // Through the camera: its 16:9 frame in the middle of a dark surround, the scene drawn into it, no tools.
        painter.rect_filled(rect, 0.0, Color32::from_gray(18));
        let frame = camera_frame(rect);
        draw_through_camera(&ui.painter_at(frame), frame, &scene, camera, &textures);
        let edge = Stroke::new(1.0, Color32::from_gray(120));
        let [a, b, c, d] = [frame.left_top(), frame.right_top(), frame.right_bottom(), frame.left_bottom()];
        for pair in [[a, b], [b, c], [c, d], [d, a]] {
            painter.line_segment(pair, edge);
        }
        let name = format!("Camera View: {} ({})", camera.label(), camera.mode.label());
        painter.text(rect.left_top() + vec2(10.0, 8.0), Align2::LEFT_TOP, name, FontId::proportional(12.0), Color32::from_gray(170));
        if ui.put(Rect::from_min_size(rect.left_top() + vec2(10.0, 28.0), vec2(92.0, 22.0)), egui::Button::new("Scene View")).on_hover_text("Go back to the scene view").clicked() {
            with_scene(&ctx, |scene| scene.set_view_camera(None));
        }
    } else {
        draw_background(&painter, rect, &scene.environment);
        let projector = Projector::new(&scene.camera, rect);
        draw_ground(&painter, &projector, &scene.environment);
        draw_ground_shadows(&painter, &projector, &scene);
        draw_grid(&painter, &projector, &scene.environment);
        draw_objects(&painter, &scene, &projector, &textures);
        draw_lights(&painter, &scene, &projector);
        draw_cameras(&painter, &scene, &projector);
        draw_gizmo(&painter, &scene, &projector, hovered);
        draw_rings(&painter, &scene, &projector, hovered);
        draw_handles(&painter, &scene, &projector, hovered);
        painter.text(rect.left_top() + vec2(10.0, 8.0), Align2::LEFT_TOP, "Perspective View", FontId::proportional(12.0), Color32::from_gray(170));
        if let Some(object) = scene.selected_object() {
            let text = format!("Selected: {}", object.name);
            painter.text(rect.left_bottom() + vec2(10.0, -8.0), Align2::LEFT_BOTTOM, text, FontId::proportional(12.0), ACCENT);
        }
        if scene.objects.is_empty() {
            painter.text(rect.center(), Align2::CENTER_CENTER, "The scene is empty. Use Add Object to put a shape in it.", FontId::proportional(13.0), Color32::from_gray(150));
        }
    }
    scale_button(ui, &ctx, rect, scene.scale_mode);
    rotate_button(ui, &ctx, rect, scene.rotate_mode);
    move_button(ui, &ctx, rect, scene.move_mode);
    add_object_menu(ui, &ctx, rect, scene.menu_open);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))
    }

    /// The signed volume of a closed mesh whose faces go counter-clockwise seen from outside: positive.
    fn volume(mesh: &Mesh) -> f32 {
        mesh.faces
            .iter()
            .map(|ids| (1..ids.len() - 1).map(|k| dot(mesh.vertices[ids[0]], cross(mesh.vertices[ids[k]], mesh.vertices[ids[k + 1]])) / 6.0).sum::<f32>())
            .sum()
    }

    /// Whether every edge of the mesh belongs to exactly two faces: a closed surface with no gap.
    fn is_closed(mesh: &Mesh) -> bool {
        let mut edges: HashMap<(usize, usize), u32> = HashMap::new();
        for ids in &mesh.faces {
            for index in 0..ids.len() {
                let (a, b) = (ids[index], ids[(index + 1) % ids.len()]);
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        edges.values().all(|count| *count == 2)
    }

    /// The screen point of an object's middle.
    fn middle_of(scene: &Scene, id: u64) -> Pos2 {
        let object = scene.object(id).expect("the object exists");
        Projector::new(&scene.camera, rect()).project(object.position).expect("in front of the camera").0
    }

    #[test]
    fn the_camera_target_projects_to_the_middle_of_the_view() {
        let camera = Camera::default();
        let projector = Projector::new(&camera, rect());
        let (point, depth) = projector.project(camera.target).expect("the target is in front of the camera");
        assert!((point - rect().center()).length() < 1e-3, "{point:?}");
        assert!((depth - camera.distance).abs() < 1e-3, "{depth}");
    }

    #[test]
    fn a_point_behind_the_camera_is_not_drawn() {
        let camera = Camera::default();
        let projector = Projector::new(&camera, rect());
        let behind = add(camera.eye(), scale(2.0, sub(camera.eye(), camera.target)));
        assert!(projector.project(behind).is_none());
    }

    #[test]
    fn the_ray_through_a_projected_point_comes_back_to_it() {
        let projector = Projector::new(&Camera::default(), rect());
        let point = [1.0, 0.3, -0.7];
        let (screen, depth) = projector.project(point).expect("in front of the camera");
        let ray = projector.ray(screen);
        let back = add(projector.eye, scale(depth / dot(ray, projector.forward), ray));
        assert!(sub(back, point).iter().all(|difference| difference.abs() < 1e-3), "{back:?}");
    }

    #[test]
    fn a_cube_shows_up_to_three_faces_and_a_hidden_one_none() {
        let scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let shown = faces(&scene.objects[0], &projector, false).len();
        assert!((1..=3).contains(&shown), "{shown} faces");
        let mut hidden = scene.objects[0].clone();
        hidden.visible = false;
        let mut drawn: Vec<Face> = Vec::new();
        for object in [&hidden].into_iter().filter(|object| object.visible) {
            drawn.extend(faces(object, &projector, false));
        }
        assert!(drawn.is_empty());
    }

    #[test]
    fn the_scene_starts_with_one_real_object_and_nothing_selected() {
        let scene = Scene::default();
        assert_eq!(scene.objects.len(), 1);
        assert_eq!(scene.objects[0].primitive, Primitive::Cube);
        assert!(scene.next_id > scene.objects[0].id);
        assert_eq!(scene.selected, None);
    }

    #[test]
    fn every_solid_shape_is_a_closed_surface_that_faces_outward() {
        for (primitive, expected) in [
            (Primitive::Cube, 1.0),
            (Primitive::Sphere, 0.5236),
            (Primitive::Cylinder, 0.7854),
            (Primitive::Cone, 0.2618),
            (Primitive::Torus, 0.1554),
        ] {
            let mesh = build_mesh(primitive);
            assert!(is_closed(&mesh), "{primitive:?} has a gap");
            let measured = volume(&mesh);
            assert!(measured > expected * 0.85 && measured < expected * 1.02, "{primitive:?}: volume {measured}, about {expected} expected");
        }
    }

    #[test]
    fn the_plane_is_one_flat_face_seen_from_both_sides() {
        let mesh = build_mesh(Primitive::Plane);
        assert_eq!(mesh.faces.len(), 1);
        assert!(mesh.double_sided);
        let object = Object3d { id: 9, name: "Plane".to_owned(), primitive: Primitive::Plane, position: [0.0; 3], rotation: [0.0; 3], scale: [1.0; 3], visible: true, color: [200; 3], material: None, casts_shadow: true, receives_shadow: true, text: None };
        let mut camera = Camera::default();
        assert_eq!(faces(&object, &Projector::new(&camera, rect()), false).len(), 1, "from above");
        camera.pitch = -0.45;
        assert_eq!(faces(&object, &Projector::new(&camera, rect()), false).len(), 1, "from below");
    }

    #[test]
    fn adding_puts_each_shape_in_the_scene_selected_with_its_own_id() {
        let mut scene = Scene::default();
        let mut ids = vec![scene.objects[0].id];
        for primitive in Primitive::ALL {
            let id = scene.add(primitive);
            assert!(!ids.contains(&id), "{id} is used twice");
            ids.push(id);
            assert_eq!(scene.selected, Some(id));
            assert_eq!(scene.object(id).map(|object| object.primitive), Some(primitive));
        }
        assert_eq!(scene.objects.len(), 1 + Primitive::ALL.len());
        // A second cube does not take the first one's name.
        let second = scene.add(Primitive::Cube);
        let name = scene.object(second).map(|object| object.name.clone()).expect("the cube");
        assert!(name.starts_with("Cube "), "a numbered name, got {name}");
        assert_eq!(scene.objects.iter().filter(|object| object.name == name).count(), 1, "no other object has the name {name}");
    }

    #[test]
    fn new_objects_stand_apart_and_on_the_ground() {
        let mut scene = Scene::default();
        let sphere = scene.add(Primitive::Sphere);
        let plane = scene.add(Primitive::Plane);
        let (sphere, plane) = (scene.object(sphere).expect("added"), scene.object(plane).expect("added"));
        assert_eq!(sphere.position, [1.8, 0.5, 0.0]);
        assert_eq!(plane.position, [-1.8, 0.0, 0.0]);
    }

    #[test]
    fn renaming_hiding_and_deleting_keep_the_other_objects_and_their_ids() {
        let mut scene = Scene::default();
        let sphere = scene.add(Primitive::Sphere);
        let cone = scene.add(Primitive::Cone);
        let before = scene.object(cone).expect("added").clone();
        scene.rename(sphere, "Ball");
        scene.set_visible(sphere, false);
        assert_eq!(scene.object(sphere).map(|object| (object.name.as_str(), object.visible)), Some(("Ball", false)));
        scene.select(Some(sphere));
        assert!(scene.remove(sphere));
        assert!(!scene.remove(sphere), "already gone");
        assert_eq!(scene.selected, None, "the selection goes with the object");
        assert!(scene.object(sphere).is_none());
        let after = scene.object(cone).expect("still there");
        assert_eq!((after.id, after.position, after.rotation, after.scale), (before.id, before.position, before.rotation, before.scale));
        // The deleted id is not given again.
        let next = scene.add(Primitive::Cube);
        assert!(next > cone, "{next}");
    }

    #[test]
    fn a_name_is_cut_to_its_limit_and_a_missing_id_selects_nothing() {
        let mut scene = Scene::default();
        scene.rename(1, &"x".repeat(200));
        assert_eq!(scene.objects[0].name.chars().count(), NAME_LIMIT);
        scene.select(Some(77));
        assert_eq!(scene.selected, None);
    }

    #[test]
    fn every_change_moves_the_revision_and_a_no_op_does_not() {
        let mut scene = Scene::default();
        let start = scene.revision;
        scene.select(Some(1));
        assert_ne!(scene.revision, start);
        let now = scene.revision;
        scene.select(Some(1));
        scene.set_visible(1, true);
        scene.rename(1, "Cube");
        assert_eq!(scene.revision, now);
    }

    #[test]
    fn a_click_picks_the_object_under_it_and_empty_space_picks_nothing() {
        let mut scene = Scene::default();
        let sphere = scene.add(Primitive::Sphere);
        let cylinder = scene.add(Primitive::Cylinder);
        let projector = Projector::new(&scene.camera, rect());
        for id in [1, sphere, cylinder] {
            assert_eq!(pick(&scene, &projector, middle_of(&scene, id)), Some(id), "object {id}");
        }
        assert_eq!(pick(&scene, &projector, pos2(5.0, 5.0)), None);
        scene.set_visible(sphere, false);
        assert_eq!(pick(&scene, &projector, middle_of(&scene, sphere)), None, "a hidden object cannot be picked");
    }

    #[test]
    fn the_nearer_object_wins_where_two_overlap() {
        let mut scene = Scene::default();
        let near = scene.add(Primitive::Sphere);
        // Put the sphere between the camera and the cube, on the line of sight to the cube's middle.
        let projector = Projector::new(&scene.camera, rect());
        let cube = scene.object(1).expect("the cube").position;
        let toward_eye = normalized(sub(projector.eye, cube));
        scene.objects.iter_mut().find(|object| object.id == near).expect("added").position = add(cube, scale(2.0, toward_eye));
        assert_eq!(pick(&scene, &projector, middle_of(&scene, 1)), Some(near));
    }

    #[test]
    fn the_selected_object_has_an_outline_and_a_plain_one_is_not_tinted() {
        let mut scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let plain = faces(&scene.objects[0], &projector, false);
        let marked = faces(&scene.objects[0], &projector, true);
        assert_ne!(plain[0].color, marked[0].color);
        // Three faces of a cube seen from a corner end in a six-sided outline.
        let outline = silhouette(&marked);
        assert!(outline.len() >= 4, "{} outline edges", outline.len());
        scene.select(Some(1));
        assert_eq!(scene.selected_object().map(|object| object.id), Some(1));
    }

    #[test]
    fn the_move_tool_starts_off_and_turns_on_and_off_with_a_new_revision() {
        let mut scene = Scene::default();
        assert!(!scene.move_mode);
        let start = scene.revision;
        scene.set_move_mode(true);
        assert!(scene.move_mode);
        assert_ne!(scene.revision, start);
        scene.gizmo_drag = Some(AxisDrag { axis: 0, start: [0.0; 3], grab: 0.0 });
        scene.set_move_mode(false);
        assert!(!scene.move_mode && scene.gizmo_drag.is_none());
    }

    #[test]
    fn set_position_changes_the_real_position_and_refuses_bad_numbers() {
        let mut scene = Scene::default();
        assert!(scene.set_position(1, [1.0, 2.0, 3.0]));
        assert_eq!(scene.objects[0].position, [1.0, 2.0, 3.0]);
        let now = scene.revision;
        assert!(!scene.set_position(1, [1.0, 2.0, 3.0]), "the same place is no change");
        assert!(!scene.set_position(1, [f32::NAN, 0.0, 0.0]));
        assert!(!scene.set_position(77, [0.0; 3]), "no such object");
        assert_eq!(scene.revision, now);
        assert!(scene.set_position(1, [1.0e9, 0.0, 0.0]));
        assert_eq!(scene.objects[0].position[0], POSITION_LIMIT);
    }

    #[test]
    fn a_press_on_an_arrow_takes_that_axis_and_empty_space_takes_none() {
        let scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let origin = scene.objects[0].position;
        for axis in 0..3 {
            let (from, to) = arrow_ends(&projector, origin, axis).expect("in view");
            let middle = from + (to - from) * 0.6;
            assert_eq!(hit_arrow(&projector, origin, middle), Some(axis), "axis {axis}");
        }
        assert_eq!(hit_arrow(&projector, origin, pos2(5.0, 5.0)), None);
    }

    #[test]
    fn dragging_an_arrow_moves_the_object_along_that_axis_only() {
        let scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let origin = scene.objects[0].position;
        for axis in 0..3 {
            let (from, to) = arrow_ends(&projector, origin, axis).expect("in view");
            let press = from + (to - from) * 0.6;
            let drag = begin_drag(&projector, origin, press).expect("an arrow is there");
            assert_eq!(drag.axis, axis);
            // Pointer where the same axis point one unit further along projects.
            let grabbed = add(origin, scale(drag.grab, AXES[axis]));
            let target = add(grabbed, AXES[axis]);
            let (point, _) = projector.project(target).expect("in view");
            let moved = dragged_position(&projector, &drag, point).expect("a position");
            let expected = add(origin, AXES[axis]);
            assert!(sub(moved, expected).iter().all(|difference| difference.abs() < 1e-2), "axis {axis}: {moved:?}");
            // Back at the press point the object is back where it began.
            let home = dragged_position(&projector, &drag, press).expect("a position");
            assert!(sub(home, origin).iter().all(|difference| difference.abs() < 1e-3), "{home:?}");
        }
    }

    #[test]
    fn an_axis_the_ray_runs_along_gives_no_position() {
        assert_eq!(axis_param([0.0; 3], [1.0, 0.0, 0.0], [5.0, 1.0, 0.0], [1.0, 0.0, 0.0]), None);
    }

    #[test]
    fn the_rotate_tool_and_the_move_tool_are_never_on_together() {
        let mut scene = Scene::default();
        assert!(!scene.rotate_mode);
        scene.set_move_mode(true);
        scene.set_rotate_mode(true);
        assert!(scene.rotate_mode && !scene.move_mode);
        scene.set_move_mode(true);
        assert!(scene.move_mode && !scene.rotate_mode);
        scene.set_rotate_mode(true);
        scene.ring_drag = Some(RingDrag { axis: 1, start: [0.0; 3], last: 0.0, total: 0.0 });
        scene.set_rotate_mode(false);
        assert!(!scene.rotate_mode && scene.ring_drag.is_none());
    }

    #[test]
    fn set_rotation_changes_the_real_rotation_and_refuses_bad_numbers() {
        let mut scene = Scene::default();
        assert!(scene.set_rotation(1, [10.0, 20.0, 30.0]));
        assert_eq!(scene.objects[0].rotation, [10.0, 20.0, 30.0]);
        let now = scene.revision;
        assert!(!scene.set_rotation(1, [10.0, 20.0, 30.0]));
        assert!(!scene.set_rotation(1, [f32::INFINITY, 0.0, 0.0]));
        assert!(!scene.set_rotation(77, [0.0; 3]));
        assert_eq!(scene.revision, now);
        assert!(scene.set_rotation(1, [1.0e6, 0.0, 0.0]));
        assert_eq!(scene.objects[0].rotation[0], ROTATION_LIMIT);
    }

    #[test]
    fn a_turn_about_a_scene_axis_is_that_turn_whatever_the_start() {
        for start in [[0.0, 0.0, 0.0], [30.0, 50.0, -20.0], [-100.0, 80.0, 170.0]] {
            for axis in 0..3 {
                let result = rotation_after(start, axis, 0.7);
                let mut turn = [0.0; 3];
                turn[axis] = 0.7_f32.to_degrees();
                for point in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.3, -0.8, 0.5]] {
                    let expected = rotated(rotated(point, start), turn);
                    let got = rotated(point, result);
                    assert!(sub(got, expected).iter().all(|difference| difference.abs() < 1e-3), "{start:?} axis {axis}: {got:?} vs {expected:?}");
                }
            }
        }
        // A quarter turn about Y of an unturned object puts X where Y's turn does.
        let quarter = rotation_after([0.0; 3], 1, std::f32::consts::FRAC_PI_2);
        assert!((quarter[1] - 90.0).abs() < 1e-3 && quarter[0].abs() < 1e-3 && quarter[2].abs() < 1e-3, "{quarter:?}");
        // Looking straight along an axis still gives the right turn.
        let up = rotation_after([0.0, 80.0, 0.0], 1, 10.0_f32.to_radians());
        let got = rotated([1.0, 0.0, 0.0], up);
        let expected = rotated([1.0, 0.0, 0.0], [0.0, 90.0, 0.0]);
        assert!(sub(got, expected).iter().all(|difference| difference.abs() < 1e-3), "{up:?}");
    }

    #[test]
    fn a_press_on_a_ring_takes_that_axis_and_empty_space_takes_none() {
        let scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let origin = scene.objects[0].position;
        let radius = ring_radius(&projector, origin);
        for axis in 0..3 {
            let (u, v) = plane_basis(axis);
            // A point a little way round, where no other ring crosses this one.
            let on_ring = add(origin, add(scale(radius * 0.7_f32.cos(), u), scale(radius * 0.7_f32.sin(), v)));
            let (point, _) = projector.project(on_ring).expect("in view");
            assert!(hit_ring(&projector, origin, point).is_some(), "axis {axis}");
        }
        assert_eq!(hit_ring(&projector, origin, pos2(5.0, 5.0)), None);
    }

    #[test]
    fn dragging_a_ring_turns_the_object_by_the_angle_the_pointer_goes_round() {
        let scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let origin = scene.objects[0].position;
        let radius = ring_radius(&projector, origin);
        for axis in 0..3 {
            let (u, v) = plane_basis(axis);
            let at = |angle: f32| {
                let p = add(origin, add(scale(radius * angle.cos(), u), scale(radius * angle.sin(), v)));
                projector.project(p).expect("in view").0
            };
            let from = ring_angle(&projector, origin, axis, at(0.4)).expect("on the plane");
            let to = ring_angle(&projector, origin, axis, at(0.4 + 0.5)).expect("on the plane");
            assert!((shortest(to - from).abs() - 0.5).abs() < 1e-2, "axis {axis}: {}", to - from);
        }
        assert!((shortest(3.5) - (3.5 - std::f32::consts::TAU)).abs() < 1e-5);
    }

    #[test]
    fn the_three_transform_tools_are_never_on_together() {
        let mut scene = Scene::default();
        assert!(!scene.scale_mode);
        scene.set_move_mode(true);
        scene.set_scale_mode(true);
        assert!(scene.scale_mode && !scene.move_mode && !scene.rotate_mode);
        scene.set_rotate_mode(true);
        assert!(scene.rotate_mode && !scene.scale_mode);
        scene.set_scale_mode(true);
        assert!(scene.scale_mode && !scene.rotate_mode);
        scene.set_move_mode(true);
        assert!(scene.move_mode && !scene.scale_mode);
        scene.set_scale_mode(true);
        scene.scale_drag = Some(ScaleDrag { axis: 0, position: [0.0; 3], direction: [1.0, 0.0, 0.0], start: [1.0; 3], length: 1.0, grab: 0.0 });
        scene.set_scale_mode(false);
        assert!(!scene.scale_mode && scene.scale_drag.is_none());
    }

    #[test]
    fn set_scale_changes_the_real_scale_and_refuses_bad_numbers() {
        let mut scene = Scene::default();
        assert!(scene.set_scale(1, [2.0, 3.0, 4.0]));
        assert_eq!(scene.objects[0].scale, [2.0, 3.0, 4.0]);
        let now = scene.revision;
        assert!(!scene.set_scale(1, [2.0, 3.0, 4.0]));
        assert!(!scene.set_scale(1, [f32::NAN, 1.0, 1.0]));
        assert!(!scene.set_scale(77, [1.0; 3]));
        assert_eq!(scene.revision, now);
        assert!(scene.set_scale(1, [0.0, -5.0, 1.0e9]));
        assert_eq!(scene.objects[0].scale, [SCALE_MIN, SCALE_MIN, SCALE_MAX]);
    }

    #[test]
    fn a_press_on_a_handle_takes_that_axis_of_the_object_and_empty_space_takes_none() {
        let scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let origin = scene.objects[0].position;
        for rotation in [[0.0; 3], [0.0, 30.0, 0.0]] {
            for axis in 0..3 {
                let (from, to) = handle_ends(&projector, origin, handle_direction(rotation, axis)).expect("in view");
                assert_eq!(hit_handle(&projector, origin, rotation, from + (to - from) * 0.8), Some(axis), "{rotation:?} axis {axis}");
            }
        }
        assert_eq!(hit_handle(&projector, origin, [0.0; 3], pos2(5.0, 5.0)), None);
    }

    #[test]
    fn dragging_a_handle_scales_that_axis_alone_and_by_the_pointer_travel() {
        let scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let origin = scene.objects[0].position;
        let rotation = [0.0, 30.0, 0.0];
        let size = [1.0, 2.0, 3.0];
        for axis in 0..3 {
            let (from, to) = handle_ends(&projector, origin, handle_direction(rotation, axis)).expect("in view");
            let press = from + (to - from) * 0.8;
            let drag = begin_scale_drag(&projector, origin, rotation, size, press).expect("a handle is there");
            assert_eq!(drag.axis, axis);
            // Pointer where the handle's line is half its length further along: the axis grows by half.
            let grabbed = add(origin, scale(drag.grab, drag.direction));
            let (point, _) = projector.project(add(grabbed, scale(0.5 * drag.length, drag.direction))).expect("in view");
            let grown = dragged_scale(&projector, &drag, point).expect("a scale");
            let mut expected = size;
            expected[axis] *= 1.5;
            assert!(sub(grown, expected).iter().all(|difference| difference.abs() < 1e-2), "axis {axis}: {grown:?}");
            // Back at the press point the scale is back where it began; far the other way it stops at the least.
            let home = dragged_scale(&projector, &drag, press).expect("a scale");
            assert!(sub(home, size).iter().all(|difference| difference.abs() < 1e-3), "{home:?}");
            let (back, _) = projector.project(add(grabbed, scale(-5.0 * drag.length, drag.direction))).expect("in view");
            assert_eq!(dragged_scale(&projector, &drag, back).expect("a scale")[axis], SCALE_MIN);
        }
    }

    /// A drag of `channel` of the object `id`, as the viewport runs it: begin, many moves, end.
    fn drag(scene: &mut Scene, id: u64, channel: Channel, values: &[V3]) {
        scene.begin_change(id, channel);
        for value in values {
            match channel {
                Channel::Position => scene.set_position(id, *value),
                Channel::Rotation => scene.set_rotation(id, *value),
                Channel::Scale => scene.set_scale(id, *value),
                Channel::Focal | Channel::Color | Channel::Intensity | Channel::Range | Channel::SpotAngle => false,
            };
        }
        scene.end_drags();
    }

    #[test]
    fn a_whole_drag_is_one_step_whatever_the_number_of_moves() {
        let mut scene = Scene::default();
        let start = scene.objects[0].position;
        let moves: Vec<V3> = (1..=40).map(|step| [step as f32 * 0.1, 0.5, 0.0]).collect();
        drag(&mut scene, 1, Channel::Position, &moves);
        assert_eq!(scene.undo.len(), 1);
        assert_eq!(scene.objects[0].position, [4.0, 0.5, 0.0]);
        assert!(scene.undo());
        assert_eq!(scene.objects[0].position, start, "the exact position from before the drag");
        assert!(!scene.undo(), "no second step");
        assert!(scene.redo());
        assert_eq!(scene.objects[0].position, [4.0, 0.5, 0.0], "the position the drag gave");
        assert!(!scene.redo());
    }

    #[test]
    fn move_rotate_and_scale_each_undo_and_redo_in_order() {
        let mut scene = Scene::default();
        let first = scene.objects[0].clone();
        drag(&mut scene, 1, Channel::Position, &[[1.0, 0.5, 0.0], [2.0, 0.5, 1.0]]);
        drag(&mut scene, 1, Channel::Rotation, &[[0.0, 15.0, 0.0], [0.0, 40.0, 10.0]]);
        drag(&mut scene, 1, Channel::Scale, &[[1.5, 1.0, 1.0], [2.0, 1.0, 3.0]]);
        let done = scene.objects[0].clone();
        assert_eq!((done.position, done.rotation, done.scale), ([2.0, 0.5, 1.0], [0.0, 40.0, 10.0], [2.0, 1.0, 3.0]));
        assert!(scene.undo());
        assert_eq!((scene.objects[0].position, scene.objects[0].rotation, scene.objects[0].scale), ([2.0, 0.5, 1.0], [0.0, 40.0, 10.0], first.scale));
        assert!(scene.undo());
        assert_eq!((scene.objects[0].position, scene.objects[0].rotation), ([2.0, 0.5, 1.0], first.rotation));
        assert!(scene.undo());
        assert_eq!(scene.objects[0].position, first.position);
        assert!(scene.redo() && scene.redo() && scene.redo());
        let again = &scene.objects[0];
        assert_eq!((again.position, again.rotation, again.scale), (done.position, done.rotation, done.scale));
    }

    #[test]
    fn a_drag_that_changed_nothing_is_no_step_and_a_new_step_ends_redo() {
        let mut scene = Scene::default();
        drag(&mut scene, 1, Channel::Position, &[]);
        let start = scene.objects[0].position;
        drag(&mut scene, 1, Channel::Position, &[[3.0, 0.5, 0.0], start]);
        assert!(scene.undo.is_empty());
        drag(&mut scene, 1, Channel::Position, &[[3.0, 0.5, 0.0]]);
        assert!(scene.undo());
        assert!(scene.can_redo());
        drag(&mut scene, 1, Channel::Scale, &[[2.0, 2.0, 2.0]]);
        assert!(!scene.can_redo(), "a new step takes the undone ones away");
    }

    #[test]
    fn undo_is_refused_in_the_middle_of_a_drag() {
        let mut scene = Scene::default();
        drag(&mut scene, 1, Channel::Position, &[[1.0, 0.5, 0.0]]);
        scene.begin_change(1, Channel::Scale);
        scene.set_scale(1, [2.0; 3]);
        assert!(!scene.can_undo() && !scene.undo());
        scene.end_drags();
        assert!(scene.can_undo());
    }

    #[test]
    fn switching_tools_in_a_drag_ends_it_as_one_step() {
        let mut scene = Scene::default();
        scene.set_move_mode(true);
        scene.gizmo_drag = Some(AxisDrag { axis: 0, start: scene.objects[0].position, grab: 0.0 });
        scene.begin_change(1, Channel::Position);
        scene.set_position(1, [2.0, 0.5, 0.0]);
        scene.set_rotate_mode(true);
        assert_eq!(scene.undo.len(), 1);
        assert!(scene.gizmo_drag.is_none() && scene.pending.is_none());
    }

    #[test]
    fn a_step_restores_only_its_own_value_and_not_one_typed_since() {
        let mut scene = Scene::default();
        drag(&mut scene, 1, Channel::Position, &[[1.0, 0.5, 0.0]]);
        scene.set_rotation(1, [0.0, 90.0, 0.0]);
        assert!(scene.undo());
        assert_eq!(scene.objects[0].rotation, [0.0, 90.0, 0.0]);
    }

    #[test]
    fn deleting_an_object_takes_its_steps_and_the_others_keep_theirs() {
        let mut scene = Scene::default();
        let sphere = scene.add(Primitive::Sphere);
        drag(&mut scene, 1, Channel::Position, &[[1.0, 0.5, 0.0]]);
        drag(&mut scene, sphere, Channel::Scale, &[[2.0; 3]]);
        scene.remove(sphere);
        assert_eq!(scene.undo.len(), 1);
        assert!(scene.undo());
        assert_eq!(scene.objects[0].position, [0.0, 0.5, 0.0]);
    }

    #[test]
    fn the_history_keeps_the_latest_steps_only() {
        let mut scene = Scene::default();
        for step in 1..=(HISTORY_LIMIT + 10) {
            drag(&mut scene, 1, Channel::Position, &[[step as f32, 0.5, 0.0]]);
        }
        assert_eq!(scene.undo.len(), HISTORY_LIMIT);
    }

    #[test]
    fn edit_undo_and_redo_run_the_scenes_steps_in_motion_and_leave_the_rest_to_history() {
        let mut app = LabsGraphicsApp::new(labsgraphics_engine::Session::new(), crate::Services::default());
        let ctx = app.ctx().clone();
        assert_eq!(history_enabled(&app, "edit.undo"), None, "Graphics");
        assert!(history_step(&mut app, "edit.undo").is_none());
        crate::menus::invoke(&mut app, &ctx, "window.workspace.motion", serde_json::json!({})).unwrap();
        assert_eq!(history_enabled(&app, "edit.undo"), None, "no step yet");
        edit(&ctx, |scene| drag(scene, 1, Channel::Position, &[[1.0, 0.5, 0.0], [2.0, 0.5, 0.0]]));
        let position = |ctx: &egui::Context| with_scene(ctx, |scene| scene.objects[0].position);
        assert_eq!(history_enabled(&app, "edit.undo"), Some(true));
        assert_eq!(history_enabled(&app, "edit.redo"), None);
        assert_eq!(history_enabled(&app, "edit.copy"), None);
        let before = stamp(&app);
        crate::menus::invoke(&mut app, &ctx, "edit.undo", serde_json::json!({})).unwrap();
        assert_eq!(position(&ctx), [0.0, 0.5, 0.0]);
        assert_ne!(stamp(&app), before, "the panels and the canvas redraw");
        assert_eq!(history_enabled(&app, "edit.redo"), Some(true));
        assert_eq!(outline(&ctx).rows[0].position, [0.0, 0.5, 0.0], "the Properties values");
        crate::menus::invoke(&mut app, &ctx, "edit.redo", serde_json::json!({})).unwrap();
        assert_eq!(position(&ctx), [2.0, 0.5, 0.0]);
    }

    fn material_props(scene: &Scene, id: u64) -> MaterialProps {
        let material = scene.material(id).expect("the material exists");
        MaterialProps { color: material.color, metallic: material.metallic, roughness: material.roughness, opacity: material.opacity }
    }

    #[test]
    fn materials_are_made_selected_named_apart_and_never_reuse_an_id() {
        let mut scene = Scene::default();
        assert!(scene.materials.is_empty());
        let first = scene.create_material();
        let second = scene.create_material();
        assert_ne!(first, second);
        assert_eq!(scene.selected_material, Some(second));
        assert_eq!(scene.material(first).map(|material| material.name.as_str()), Some("Material"));
        assert_eq!(scene.material(second).map(|material| material.name.as_str()), Some("Material 2"));
        assert!(scene.delete_material(first));
        assert!(!scene.delete_material(first), "already gone");
        let third = scene.create_material();
        assert!(third > second, "{third}");
        scene.select_material(Some(first));
        assert_eq!(scene.selected_material, None, "a missing id selects nothing");
    }

    #[test]
    fn a_material_is_renamed_and_its_values_are_stored_and_held_in_range() {
        let mut scene = Scene::default();
        let id = scene.create_material();
        scene.rename_material(id, &"m".repeat(200));
        assert_eq!(scene.material(id).map(|material| material.name.chars().count()), Some(MATERIAL_NAME_LIMIT));
        scene.rename_material(id, "");
        assert_eq!(scene.material(id).map(Material::label), Some("Untitled Material"));
        assert!(scene.set_material(id, MaterialProps { color: [10, 20, 30], metallic: 0.8, roughness: 0.2, opacity: 1.0 }));
        assert_eq!(material_props(&scene, id), MaterialProps { color: [10, 20, 30], metallic: 0.8, roughness: 0.2, opacity: 1.0 });
        let now = scene.revision;
        assert!(!scene.set_material(id, material_props(&scene, id)), "the same values are no change");
        assert!(!scene.set_material(id, MaterialProps { color: [0; 3], metallic: f32::NAN, roughness: 0.0, opacity: 1.0 }));
        assert!(!scene.set_material(99, material_props(&scene, id)));
        assert_eq!(scene.revision, now);
        assert!(scene.set_material(id, MaterialProps { color: [10, 20, 30], metallic: 5.0, roughness: -1.0, opacity: 1.0 }));
        assert_eq!((scene.materials[0].metallic, scene.materials[0].roughness), (1.0, 0.0));
    }

    #[test]
    fn assigning_a_material_changes_what_the_object_is_drawn_with_and_a_delete_takes_it_back() {
        let mut scene = Scene::default();
        let id = scene.create_material();
        scene.set_material(id, MaterialProps { color: [1, 2, 3], metallic: 0.4, roughness: 0.3, opacity: 1.0 });
        let own = scene.objects[0].color;
        assert_eq!(scene.surface_of(&scene.objects[0]), Surface::plain(own));
        assert!(scene.assign_material(1, Some(id)));
        assert_eq!(scene.surface_of(&scene.objects[0]), Surface { color: [1, 2, 3], metallic: 0.4, roughness: 0.3, opacity: 1.0, texture: None });
        assert!(!scene.assign_material(1, Some(id)), "already assigned");
        assert!(!scene.assign_material(1, Some(99)), "no such material");
        assert!(!scene.assign_material(77, Some(id)), "no such object");
        // An edit of the material shows on every object that has it.
        scene.set_material(id, MaterialProps { color: [9, 9, 9], metallic: 0.4, roughness: 0.3, opacity: 1.0 });
        assert_eq!(scene.surface_of(&scene.objects[0]).color, [9, 9, 9]);
        assert!(scene.delete_material(id));
        assert_eq!(scene.objects[0].material, None);
        assert_eq!(scene.surface_of(&scene.objects[0]), Surface::plain(own));
        let other = scene.create_material();
        assert!(scene.assign_material(1, Some(other)));
        assert!(scene.assign_material(1, None));
        assert_eq!(scene.objects[0].material, None);
    }

    #[test]
    fn a_plain_surface_is_shaded_as_before_and_a_smooth_one_has_a_highlight() {
        let normal = normalized([-0.4, 0.8, 0.5]);
        let view = normal;
        // Facing the light, a plain surface is its colour at full light and has no highlight.
        assert_eq!(shade(&Surface::plain([100, 150, 200]), normal, view), Color32::from_rgb(100, 150, 200));
        let rough = shade(&Surface { color: [100, 100, 100], metallic: 0.0, roughness: 1.0, opacity: 1.0, texture: None }, normal, view);
        let glossy = shade(&Surface { color: [100, 100, 100], metallic: 0.0, roughness: 0.0, opacity: 1.0, texture: None }, normal, view);
        assert!(glossy.r() > rough.r(), "{glossy:?} {rough:?}");
        // Away from the light's mirror direction the highlight is gone.
        let away = shade(&Surface { color: [100, 100, 100], metallic: 0.0, roughness: 0.0, opacity: 1.0, texture: None }, normal, [0.0, 0.0, -1.0]);
        assert!(away.r() < glossy.r());
        // A metal is darker where only lit evenly and its highlight takes the colour.
        let metal = shade(&Surface { color: [200, 100, 50], metallic: 1.0, roughness: 0.4, opacity: 1.0, texture: None }, [0.0, -1.0, 0.0], view);
        let plain = shade(&Surface::plain([200, 100, 50]), [0.0, -1.0, 0.0], view);
        assert!(metal.r() < plain.r());
    }

    #[test]
    fn a_selected_object_with_a_material_is_drawn_in_it_and_the_preview_has_faces() {
        let mut scene = Scene::default();
        let id = scene.create_material();
        scene.set_material(id, MaterialProps { color: [255, 0, 0], metallic: 0.0, roughness: 1.0, opacity: 1.0 });
        let projector = Projector::new(&scene.camera, rect());
        let plain = faces(&scene.objects[0], &projector, false);
        scene.assign_material(1, Some(id));
        let object = &scene.objects[0];
        let with = faces_with(object, &scene.surface_of(object), &projector, false);
        assert_eq!(plain.len(), with.len());
        assert!(with.iter().all(|face| face.color.r() > face.color.g()), "the faces are red");
        let preview = material_preview_faces(Rect::from_min_size(pos2(0.0, 0.0), vec2(120.0, 120.0)), &Surface::plain([10, 200, 10]));
        assert!(preview.len() > 100);
        assert!(preview.iter().all(|face| face.color.g() >= face.color.r()));
    }

    #[test]
    fn opacity_is_stored_held_in_range_and_shown_by_every_object_that_has_the_material() {
        let mut scene = Scene::default();
        let id = scene.create_material();
        assert_eq!(scene.material(id).map(|material| material.opacity), Some(1.0), "a new material is solid");
        let props = MaterialProps { opacity: 0.4, ..material_props(&scene, id) };
        assert!(scene.set_material(id, props));
        assert_eq!(scene.material(id).map(|material| material.opacity), Some(0.4));
        assert!(!scene.set_material(id, props), "the same values are no change");
        assert!(!scene.set_material(id, MaterialProps { opacity: f32::NAN, ..props }), "not a number is refused");
        assert!(scene.set_material(id, MaterialProps { opacity: 7.0, ..props }));
        assert_eq!(scene.material(id).map(|material| material.opacity), Some(1.0));
        assert!(scene.set_material(id, MaterialProps { opacity: -2.0, ..props }));
        assert_eq!(scene.material(id).map(|material| material.opacity), Some(0.0));
        scene.set_material(id, props);
        scene.assign_material(1, Some(id));
        assert_eq!(scene.surface_of(&scene.objects[0]).opacity, 0.4);
        assert_eq!(Surface::plain([1, 2, 3]).opacity, 1.0, "an object with no material is solid");
    }

    #[test]
    fn a_translucent_surface_is_drawn_translucent_and_a_solid_one_is_not() {
        let normal = normalized([-0.4, 0.8, 0.5]);
        let solid = shade(&Surface { color: [100, 100, 100], metallic: 0.0, roughness: 1.0, opacity: 1.0, texture: None }, normal, normal);
        let half = shade(&Surface { color: [100, 100, 100], metallic: 0.0, roughness: 1.0, opacity: 0.5, texture: None }, normal, normal);
        let none = shade(&Surface { color: [100, 100, 100], metallic: 0.0, roughness: 1.0, opacity: 0.0, texture: None }, normal, normal);
        assert_eq!(solid.a(), 255);
        assert!(half.a() > none.a() && half.a() < solid.a(), "{none:?} {half:?} {solid:?}");
        // The selection's tint changes the colour and leaves the opacity.
        assert_eq!(tinted(half).a(), half.a());
        assert_eq!(tinted(solid).a(), 255);
        // The faces of an object in a translucent material carry it into the viewport and the preview.
        let mut scene = Scene::default();
        let id = scene.create_material();
        scene.set_material(id, MaterialProps { color: [255, 0, 0], metallic: 0.0, roughness: 1.0, opacity: 0.3 });
        scene.assign_material(1, Some(id));
        let projector = Projector::new(&scene.camera, rect());
        let object = &scene.objects[0];
        let with = faces_with(object, &scene.surface_of(object), &projector, false);
        assert!(!with.is_empty() && with.iter().all(|face| face.color.a() < 255));
        let preview = material_preview_faces(Rect::from_min_size(pos2(0.0, 0.0), vec2(120.0, 120.0)), &scene.material(id).map(Material::surface).unwrap_or(Surface::plain([0; 3])));
        assert!(preview.iter().all(|face| face.color.a() < 255));
    }

    fn solid_props(scene: &Scene, id: u64, metallic: f32) -> MaterialProps {
        MaterialProps { metallic, ..material_props(scene, id) }
    }

    #[test]
    fn material_changes_undo_and_redo_with_the_assignments_they_changed() {
        let mut scene = Scene::default();
        let id = scene.create_material();
        scene.assign_material(1, Some(id));
        assert!(scene.delete_material(id));
        assert_eq!(scene.objects[0].material, None);
        // Undo puts the deleted material back with the object that had it, then takes the assignment, then the material.
        assert!(scene.undo());
        assert_eq!(scene.material(id).map(|material| material.id), Some(id));
        assert_eq!(scene.objects[0].material, Some(id));
        assert!(scene.undo());
        assert_eq!(scene.objects[0].material, None);
        assert!(scene.undo());
        assert!(scene.materials.is_empty());
        assert!(!scene.can_undo());
        assert!(scene.redo() && scene.redo() && scene.redo());
        assert!(scene.materials.is_empty() && scene.objects[0].material.is_none());
        // A material made after that does not take the id of the one that was deleted.
        assert_ne!(scene.create_material(), id);
    }

    #[test]
    fn one_slider_drag_is_one_step_and_the_next_drag_another() {
        let mut scene = Scene::default();
        let id = scene.create_material();
        let steps = scene.undo.len();
        for metallic in [0.1, 0.2, 0.3] {
            scene.set_material(id, solid_props(&scene, id, metallic));
        }
        assert_eq!(scene.undo.len(), steps + 1, "the drag is one step");
        scene.end_material_run();
        scene.set_material(id, solid_props(&scene, id, 0.9));
        assert_eq!(scene.undo.len(), steps + 2, "the next drag is another");
        assert!(scene.undo());
        assert_eq!(scene.material(id).map(|material| material.metallic), Some(0.3));
        assert!(scene.undo());
        assert_eq!(scene.material(id).map(|material| material.metallic), Some(0.0), "the first drag is back as it began");
        assert!(scene.redo());
        assert_eq!(scene.material(id).map(|material| material.metallic), Some(0.3));
    }

    #[test]
    fn material_and_transform_steps_undo_in_the_order_they_were_made() {
        let mut scene = Scene::default();
        drag(&mut scene, 1, Channel::Position, &[[0.0, 0.5, 0.0], [3.0, 0.5, 0.0]]);
        let id = scene.create_material();
        scene.assign_material(1, Some(id));
        assert!(scene.undo());
        assert_eq!(scene.objects[0].material, None);
        assert!(scene.undo());
        assert!(scene.materials.is_empty());
        assert_eq!(scene.objects[0].position, [3.0, 0.5, 0.0]);
        assert!(scene.undo());
        assert_eq!(scene.objects[0].position, [0.0, 0.5, 0.0]);
        // A new change takes the undone steps away.
        assert!(scene.redo());
        scene.create_material();
        assert!(!scene.can_redo());
    }

    #[test]
    fn a_deleted_object_does_not_stop_a_material_step_from_undoing() {
        let mut scene = Scene::default();
        let id = scene.create_material();
        scene.assign_material(1, Some(id));
        scene.remove(1);
        assert!(scene.undo(), "the assignment of an object that is gone is left out");
        assert!(scene.objects.is_empty());
        assert!(scene.undo());
        assert!(scene.materials.is_empty());
    }

    #[test]
    fn a_saved_scene_comes_back_with_its_materials_assignments_and_camera() {
        let mut scene = Scene::default();
        let id = scene.create_material();
        scene.rename_material(id, "Glass");
        scene.set_material(id, MaterialProps { color: [10, 20, 30], metallic: 0.7, roughness: 0.1, opacity: 0.35 });
        scene.assign_material(1, Some(id));
        scene.camera.yaw = 1.25;
        let text = scene.to_saved().expect("the scene is saved");
        let back = Scene::from_saved(&text).expect("the saved scene is read");
        assert_eq!(back.materials, scene.materials);
        assert_eq!(back.objects[0].material, Some(id));
        assert_eq!(back.camera.yaw, 1.25);
        assert_eq!(back.next_material_id, scene.next_material_id);
        assert!(back.undo.is_empty(), "the history is not saved");
    }

    #[test]
    fn a_saved_scene_that_is_damaged_is_refused_or_held_within_its_limits() {
        let mut scene = Scene::default();
        let id = scene.create_material();
        scene.assign_material(1, Some(id));
        let text = scene.to_saved().expect("saved");
        assert!(Scene::from_saved("not a scene").is_none());
        assert!(Scene::from_saved(&text.replace("\"version\":1", "\"version\":99")).is_none(), "another version");
        // A material that is not there leaves the object with its own colour; a value out of range is held.
        let held = Scene::from_saved(&text.replace("\"opacity\":1.0", "\"opacity\":9.0")).expect("read");
        assert_eq!(held.materials[0].opacity, 1.0);
        let mut other = scene.clone();
        other.materials.clear();
        let orphan = Scene::from_saved(&other.to_saved().expect("saved")).expect("read");
        assert_eq!(orphan.objects[0].material, None);
        // The same id twice is refused, and the next ids are past every id in the file.
        other.materials = vec![scene.materials[0].clone(), scene.materials[0].clone()];
        assert!(Scene::from_saved(&other.to_saved().expect("saved")).is_none());
        let mut late = scene.clone();
        late.next_id = 1;
        late.next_material_id = 1;
        let late = Scene::from_saved(&late.to_saved().expect("saved")).expect("read");
        assert!(late.next_id > 1 && late.next_material_id > id);
    }

    #[test]
    fn the_scene_is_kept_in_the_context_and_comes_back_in_a_new_session() {
        let first = egui::Context::default();
        let id = edit(&first, |scene| scene.create_material());
        edit(&first, |scene| {
            scene.set_material(id, MaterialProps { color: [1, 2, 3], metallic: 0.5, roughness: 0.5, opacity: 0.6 });
        });
        let saved = first.data_mut(|data| data.get_persisted::<String>(saved_id())).expect("a saved copy is kept");
        // A new session: the memory holds the saved text and nothing else.
        let second = egui::Context::default();
        second.data_mut(|data| data.insert_persisted(saved_id(), saved));
        let opacity = with_scene(&second, |scene| scene.material(id).map(|material| material.opacity));
        assert_eq!(opacity, Some(0.6));
    }

    #[test]
    fn a_translucent_object_shows_its_far_side_and_a_solid_one_does_not() {
        let mut scene = Scene::default();
        let id = scene.create_material();
        scene.assign_material(1, Some(id));
        let projector = Projector::new(&scene.camera, rect());
        let solid = faces_with(&scene.objects[0], &scene.surface_of(&scene.objects[0]), &projector, false).len();
        scene.set_material(id, MaterialProps { opacity: 0.5, ..material_props(&scene, id) });
        let glass = faces_with(&scene.objects[0], &scene.surface_of(&scene.objects[0]), &projector, false).len();
        assert!(glass > solid, "{glass} {solid}");
        // The selection's outline and the picking still use the visible faces alone.
        assert_eq!(faces(&scene.objects[0], &projector, true).len(), solid);
    }

    #[test]
    fn the_viewport_belongs_to_motion_alone() {
        let mut app = LabsGraphicsApp::new(labsgraphics_engine::Session::new(), crate::Services::default());
        assert_eq!(stamp(&app), 0, "Graphics");
        let ctx = app.ctx().clone();
        crate::menus::invoke(&mut app, &ctx, "window.workspace.pixelArt", serde_json::json!({})).unwrap();
        assert_eq!(stamp(&app), 0, "Luigi Art");
        crate::menus::invoke(&mut app, &ctx, "window.workspace.motion", serde_json::json!({})).unwrap();
        assert!(active(&app));
        assert_ne!(stamp(&app), 0, "Motion");
    }

    // ------------------------------------------------------------------------- Stage 4C: image textures

    /// A PNG of `width` by `height` pixels with a gradient in it.
    fn test_png(width: usize, height: usize) -> Vec<u8> {
        let pixels: Vec<u8> = (0..width * height).flat_map(|index| [(index % 251) as u8, (index / width) as u8, 128, 255]).collect();
        encode_png(width, height, &pixels).expect("a PNG is made")
    }

    fn test_jpeg(width: u32, height: u32) -> Vec<u8> {
        let pixels: Vec<u8> = (0..width * height).flat_map(|index| [(index % 200) as u8, 90, (index / width) as u8]).collect();
        let image = labsgraphics_codecs::Image::from_raw(width, height, labsgraphics_codecs::ChannelLayout::Rgb, labsgraphics_codecs::SampleType::U8, pixels).expect("an image");
        labsgraphics_codecs::encode(&image, labsgraphics_codecs::Format::Jpeg, &Default::default()).expect("a JPEG is made")
    }

    /// A scene whose cube has a material with an imported texture: the scene, the material and the texture.
    fn textured_scene() -> (Scene, u64, u64) {
        let mut scene = Scene::default();
        let image = decode_texture("grid.png", &test_png(8, 8)).expect("the PNG is read");
        let texture = scene.import_texture(image).expect("the texture is imported");
        let material = scene.create_material();
        assert!(scene.set_material_texture(material, Some(texture)));
        assert!(scene.assign_material(1, Some(material)));
        (scene, material, texture)
    }

    #[test]
    fn png_and_jpeg_files_are_read_as_textures_and_other_bytes_are_refused() {
        let png = decode_texture("C:/pictures/brick.png", &test_png(8, 4)).expect("a PNG is read");
        assert_eq!((png.name.as_str(), png.width, png.height), ("brick.png", 8, 4));
        assert_eq!(png.rgba.len(), 8 * 4 * 4);
        assert_eq!(&png.rgba[0..4], &[0, 0, 128, 255]);
        let jpeg = decode_texture("photo.jpeg", &test_jpeg(16, 16)).expect("a JPEG is read");
        assert_eq!((jpeg.width, jpeg.height), (16, 16));
        assert!(decode_texture("notes.png", b"not an image at all").is_err());
        let gif = decode_texture("loop.gif", b"GIF89a\x01\x00\x01\x00\x00\x00\x00;").expect_err("a GIF is not a texture");
        assert!(gif.contains("PNG and JPEG"), "{gif}");
        assert!(decode_texture("cut.png", &PNG_SIGNATURE).is_err(), "a PNG that stops after its signature");
    }

    #[test]
    fn a_large_image_is_shrunk_to_the_texture_size_and_a_small_one_is_kept() {
        let (width, height, pixels) = shrink_to_fit(2048, 1000, vec![200; 2048 * 1000 * 4]);
        assert_eq!((width, height), (1024, 500));
        assert_eq!(pixels.len(), width * height * 4);
        assert!(pixels.iter().all(|value| *value == 200), "an even colour stays that colour");
        let (width, height, _) = shrink_to_fit(300, 5000, vec![0; 300 * 5000 * 4]);
        assert_eq!(height, TEXTURE_MAX_SIDE);
        assert!(width >= 1 && width < 100, "{width}");
        let (width, height, pixels) = shrink_to_fit(64, 32, vec![7; 64 * 32 * 4]);
        assert_eq!((width, height, pixels.len()), (64, 32, 64 * 32 * 4));
    }

    #[test]
    fn the_texture_transform_scales_moves_and_turns_the_coordinates() {
        let close = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5;
        assert!(close(transform_uv([0.3, 0.7], [1.0; 2], [0.0; 2], 0.0), [0.3, 0.7]), "the defaults change nothing");
        assert!(close(transform_uv([1.0, 1.0], [2.0, 2.0], [0.0; 2], 0.0), [1.5, 1.5]), "scale 2 repeats the image twice");
        assert!(close(transform_uv([0.5, 0.5], [1.0; 2], [0.1, 0.2], 0.0), [0.4, 0.7]), "a positive offset moves the image right and up");
        assert!(close(transform_uv([1.0, 0.5], [1.0; 2], [0.0; 2], 90.0), [0.5, 1.0]), "a quarter turn");
        assert!(close(transform_uv([0.5, 0.5], [3.0, 3.0], [0.0; 2], 123.0), [0.5, 0.5]), "the middle stays put");
    }

    #[test]
    fn a_cube_face_shows_the_whole_image_upright() {
        let front = [[-0.5, -0.5, 0.5], [0.5, -0.5, 0.5], [0.5, 0.5, 0.5], [-0.5, 0.5, 0.5]];
        assert_eq!(face_uvs(Primitive::Cube, &front, [0.0, 0.0, 1.0]), vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
        let right = [[0.5, -0.5, 0.5], [0.5, -0.5, -0.5], [0.5, 0.5, -0.5], [0.5, 0.5, 0.5]];
        let uvs = face_uvs(Primitive::Cube, &right, [1.0, 0.0, 0.0]);
        assert_eq!(uvs[3], [0.0, 0.0], "the top near corner is the image's top left seen from the right");
        assert_eq!(uvs[2], [1.0, 0.0]);
        // Every face of the cube covers the image exactly once.
        let mesh = build_mesh(Primitive::Cube);
        for ids in &mesh.faces {
            let points: Vec<V3> = ids.iter().map(|id| mesh.vertices[*id]).collect();
            let uvs = face_uvs(Primitive::Cube, &points, face_normal(&points));
            let (u, v): (Vec<f32>, Vec<f32>) = uvs.iter().map(|uv| (uv[0], uv[1])).unzip();
            assert_eq!((u.iter().cloned().fold(f32::MAX, f32::min), u.iter().cloned().fold(f32::MIN, f32::max)), (0.0, 1.0));
            assert_eq!((v.iter().cloned().fold(f32::MAX, f32::min), v.iter().cloned().fold(f32::MIN, f32::max)), (0.0, 1.0));
        }
    }

    #[test]
    fn the_round_shapes_wrap_the_image_without_a_jump_inside_any_face() {
        for primitive in [Primitive::Sphere, Primitive::Cylinder, Primitive::Cone, Primitive::Torus, Primitive::Plane] {
            let mesh = build_mesh(primitive);
            for ids in &mesh.faces {
                let points: Vec<V3> = ids.iter().map(|id| mesh.vertices[*id]).collect();
                let uvs = face_uvs(primitive, &points, face_normal(&points));
                assert_eq!(uvs.len(), points.len());
                for axis in 0..2 {
                    let low = uvs.iter().map(|uv| uv[axis]).fold(f32::MAX, f32::min);
                    let high = uvs.iter().map(|uv| uv[axis]).fold(f32::MIN, f32::max);
                    assert!(low.is_finite() && high.is_finite(), "{primitive:?}");
                    let flat_end = ids.len() == ROUND_SEGMENTS || primitive == Primitive::Plane;
                    let tall = axis == 1 && matches!(primitive, Primitive::Cylinder | Primitive::Cone);
                    // A flat end, the plane and the height of a cylinder or cone's side span the whole image (a span of 1);
                    // any other face is a small patch of it.
                    assert!(high - low <= if flat_end || tall { 1.0001 } else { 0.5 }, "{primitive:?} axis {axis}: {low}..{high}");
                }
            }
        }
        // A sphere's coordinates stay within the image from pole to pole.
        let mesh = build_mesh(Primitive::Sphere);
        for ids in &mesh.faces {
            let points: Vec<V3> = ids.iter().map(|id| mesh.vertices[*id]).collect();
            assert!(face_uvs(Primitive::Sphere, &points, face_normal(&points)).iter().all(|uv| (-0.0001..=1.0001).contains(&uv[1])));
        }
    }

    #[test]
    fn a_textured_material_draws_image_triangles_and_a_plain_one_does_not() {
        let (mut scene, material, _) = textured_scene();
        let projector = Projector::new(&scene.camera, rect());
        let textured = faces_with(&scene.objects[0], &scene.surface_of(&scene.objects[0]), &projector, false);
        assert!(!textured.is_empty());
        for face in &textured {
            let image = face.textured.as_ref().expect("every visible face has an image");
            assert!(image.vertices.len() >= 6 && image.vertices.len() % 3 == 0, "{}", image.vertices.len());
        }
        scene.set_material_texture(material, None);
        let plain = faces_with(&scene.objects[0], &scene.surface_of(&scene.objects[0]), &projector, false);
        assert!(plain.iter().all(|face| face.textured.is_none()));
        assert_eq!(plain.len(), textured.len());
    }

    #[test]
    fn the_viewport_paints_a_textured_object_with_its_texture() {
        let ctx = egui::Context::default();
        let (scene, _, texture) = textured_scene();
        assert!(texture_ids(&ctx, &scene.textures).contains_key(&texture), "the texture is on the GPU");
        assert!(texture_ids(&ctx, &[]).is_empty(), "a texture that is gone is let go");
        let ids = texture_ids(&ctx, &scene.textures);
        let wanted = *ids.get(&texture).expect("the texture is uploaded again when it is back");
        fn meshes_with(shape: &Shape, texture: egui::TextureId) -> usize {
            match shape {
                Shape::Mesh(mesh) => usize::from(mesh.texture_id == texture),
                Shape::Vec(shapes) => shapes.iter().map(|shape| meshes_with(shape, texture)).sum(),
                _ => 0,
            }
        }
        let output = crate::testing::run_ui(&ctx, egui::RawInput::default(), |ui| {
            let projector = Projector::new(&scene.camera, rect());
            draw_objects(ui.painter(), &scene, &projector, &ids);
        });
        let painted: usize = output.shapes.iter().map(|clipped| meshes_with(&clipped.shape, wanted)).sum();
        assert!(painted >= 1, "no mesh with the texture was painted");
    }

    #[test]
    fn a_texture_is_imported_selected_given_to_a_material_and_leaves_the_material_as_it_was() {
        let mut scene = Scene::default();
        let material = scene.create_material();
        let props = MaterialProps { color: [10, 20, 30], metallic: 0.6, roughness: 0.2, opacity: 0.5 };
        assert!(scene.set_material(material, props));
        let texture = scene.import_texture(decode_texture("a.png", &test_png(4, 4)).expect("read")).expect("imported");
        assert_eq!(scene.selected_texture, Some(texture));
        assert!(!scene.set_material_texture(material, Some(texture + 1)), "a texture that is not there is refused");
        assert!(scene.set_material_texture(material, Some(texture)));
        assert!(!scene.set_material_texture(material, Some(texture)), "no change, no step");
        assert!(scene.set_material_uv(material, UvProps { scale: [2.0, 3.0], offset: [0.25, -0.5], rotation: 45.0 }));
        assert_eq!(material_props(&scene, material), props, "the colour, metallic, roughness and opacity are kept");
        // The other way round: editing the values keeps the texture and its coordinates.
        assert!(scene.set_material(material, MaterialProps { metallic: 0.1, ..props }));
        let own = scene.material(material).expect("the material");
        assert_eq!((own.texture, own.uv_scale, own.uv_offset, own.uv_rotation), (Some(texture), [2.0, 3.0], [0.25, -0.5], 45.0));
        assert_eq!(scene.surface_of(&Object3d { material: Some(material), ..scene.objects[0].clone() }).texture.map(|reference| reference.id), Some(texture));
    }

    #[test]
    fn texture_coordinates_that_are_not_numbers_are_refused_and_the_rest_are_held_within_their_limits() {
        let (mut scene, material, _) = textured_scene();
        assert!(!scene.set_material_uv(material, UvProps { scale: [f32::NAN, 1.0], ..UvProps::default() }));
        assert!(!scene.set_material_uv(material, UvProps { rotation: f32::INFINITY, ..UvProps::default() }));
        assert!(scene.set_material_uv(material, UvProps { scale: [0.0, 1e9], offset: [-1e9, 1e9], rotation: 1e9 }));
        let uv = scene.material(material).expect("the material").uv();
        assert_eq!(uv, UvProps { scale: [UV_SCALE_MIN, UV_SCALE_MAX], offset: [-UV_OFFSET_LIMIT, UV_OFFSET_LIMIT], rotation: UV_ROTATION_LIMIT });
    }

    #[test]
    fn texture_steps_are_steps_of_undo_and_redo_and_a_drag_of_the_coordinates_is_one() {
        let mut scene = Scene::default();
        let material = scene.create_material();
        let texture = scene.import_texture(decode_texture("a.png", &test_png(4, 4)).expect("read")).expect("imported");
        scene.set_material_texture(material, Some(texture));
        // A drag of a coordinate goes through many values: one step until the pointer is up.
        for turn in [10.0, 20.0, 30.0] {
            scene.set_material_uv(material, UvProps { rotation: turn, ..UvProps::default() });
        }
        scene.end_material_run();
        scene.set_material_uv(material, UvProps { rotation: 90.0, ..UvProps::default() });
        assert!(scene.undo());
        assert_eq!(scene.material(material).expect("the material").uv_rotation, 30.0);
        assert!(scene.undo());
        assert_eq!(scene.material(material).expect("the material").uv_rotation, 0.0, "the whole drag in one step");
        assert!(scene.undo());
        assert_eq!(scene.material(material).expect("the material").texture, None);
        assert!(scene.undo());
        assert!(scene.textures.is_empty() && scene.selected_texture.is_none(), "the import is a step too");
        let revision = scene.textures_revision;
        assert!(scene.redo() && scene.redo());
        assert_eq!(scene.material(material).expect("the material").texture, Some(texture));
        assert_ne!(scene.textures_revision, revision, "the saved library follows");
        assert!(scene.redo() && scene.redo());
        assert_eq!(scene.material(material).expect("the material").uv_rotation, 90.0);
        assert!(!scene.can_redo());
    }

    #[test]
    fn deleting_a_texture_puts_its_materials_back_to_a_plain_colour_and_undo_brings_it_back() {
        let (mut scene, material, texture) = textured_scene();
        assert!(!scene.delete_texture(texture + 1));
        assert!(scene.delete_texture(texture));
        assert!(scene.textures.is_empty());
        assert_eq!(scene.material(material).expect("the material").texture, None);
        assert_eq!(scene.selected_texture, None);
        assert!(scene.surface_of(&scene.objects[0]).texture.is_none());
        assert!(scene.undo());
        assert_eq!(scene.material(material).expect("the material").texture, Some(texture));
        assert_eq!(scene.textures.len(), 1);
        // An id is never given twice.
        scene.delete_texture(texture);
        let next = scene.import_texture(decode_texture("b.png", &test_png(2, 2)).expect("read")).expect("imported");
        assert!(next > texture);
    }

    #[test]
    fn the_texture_library_has_a_size_and_stops_taking_images_when_it_is_full() {
        let mut scene = Scene::default();
        for number in 0..TEXTURE_LIMIT {
            let image = decode_texture(&format!("{number}.png"), &test_png(2, 2)).expect("read");
            scene.import_texture(image).expect("room for it");
        }
        let one_more = decode_texture("more.png", &test_png(2, 2)).expect("read");
        let why = scene.import_texture(one_more).expect_err("the library is full");
        assert!(why.contains("full"), "{why}");
        assert_eq!(scene.textures.len(), TEXTURE_LIMIT);
        let mut heavy = Scene::default();
        let mut image = decode_texture("big.png", &test_png(2, 2)).expect("read");
        image.png = Arc::new(vec![0; TEXTURE_BYTES_LIMIT + 1]);
        assert!(heavy.import_texture(image).is_err(), "more saved bytes than the limit");
    }

    #[test]
    fn a_saved_scene_comes_back_with_its_textures_and_the_assignments_to_them() {
        let (mut scene, material, texture) = textured_scene();
        scene.set_material_uv(material, UvProps { scale: [4.0, 2.0], offset: [0.1, 0.2], rotation: 15.0 });
        let text = scene.to_saved().expect("the scene is saved");
        let library = scene.textures_saved();
        let back = Scene::from_saved_with(&text, Some(&library)).expect("the saved scene is read");
        assert_eq!(back.textures.len(), 1);
        assert_eq!((back.textures[0].id, back.textures[0].image.width, back.textures[0].image.height), (texture, 8, 8));
        assert_eq!(back.textures[0].image.rgba, scene.textures[0].image.rgba, "the pixels are the same");
        assert_eq!(back.selected_texture, Some(texture));
        assert!(back.next_texture_id > texture);
        let own = back.material(material).expect("the material");
        assert_eq!((own.texture, own.uv()), (Some(texture), UvProps { scale: [4.0, 2.0], offset: [0.1, 0.2], rotation: 15.0 }));
        assert_eq!(back.objects[0].material, Some(material));
        // Without the library, or with a damaged one, the scene still opens and the material is a plain colour.
        assert_eq!(Scene::from_saved(&text).expect("read").material(material).expect("the material").texture, None);
        let damaged = Scene::from_saved_with(&text, Some("[{\"id\":1,\"name\":\"x\",\"png\":\"AAAA\"}]")).expect("read");
        assert!(damaged.textures.is_empty());
        assert_eq!(damaged.material(material).expect("the material").texture, None);
        let not_json = Scene::from_saved_with(&text, Some("not json")).expect("read");
        assert!(not_json.textures.is_empty());
    }

    #[test]
    fn a_scene_saved_before_textures_existed_still_opens() {
        let mut scene = Scene::default();
        let id = scene.create_material();
        let text = scene.to_saved().expect("saved");
        // Remove everything Stage 4C added to the text, as a Stage 4B file would not have it.
        let old = text
            .replace(",\"texture\":null", "")
            .replace(",\"uv_scale\":[1.0,1.0]", "")
            .replace(",\"uv_offset\":[0.0,0.0]", "")
            .replace(",\"uv_rotation\":0.0", "")
            .replace(",\"selected_texture\":null", "")
            .replace(",\"next_texture_id\":1", "");
        assert!(!old.contains("uv_scale") && !old.contains("next_texture_id"), "{old}");
        let back = Scene::from_saved(&old).expect("an older file is read");
        let own = back.material(id).expect("the material");
        assert_eq!((own.texture, own.uv()), (None, UvProps::default()));
    }

    #[test]
    fn the_texture_library_is_kept_in_the_context_and_comes_back_in_a_new_session() {
        let first = egui::Context::default();
        let texture = import_texture(&first, decode_texture("tile.png", &test_png(8, 8)).expect("read")).expect("imported");
        let material = edit(&first, |scene| {
            let material = scene.create_material();
            scene.set_material_texture(material, Some(texture));
            material
        });
        let scene_text = first.data_mut(|data| data.get_persisted::<String>(saved_id())).expect("the scene is kept");
        let library = first.data_mut(|data| data.get_persisted::<String>(saved_textures_id())).expect("the library is kept");
        let second = egui::Context::default();
        second.data_mut(|data| {
            data.insert_persisted(saved_id(), scene_text);
            data.insert_persisted(saved_textures_id(), library);
        });
        let back = with_scene(&second, |scene| (scene.texture(texture).map(|own| own.image.width), scene.material(material).and_then(|own| own.texture)));
        assert_eq!(back, (Some(8), Some(texture)));
    }

    #[test]
    fn importing_through_the_context_refuses_a_full_library_with_a_sentence() {
        let ctx = egui::Context::default();
        for number in 0..TEXTURE_LIMIT {
            import_texture(&ctx, decode_texture(&format!("{number}.png"), &test_png(2, 2)).expect("read")).expect("room");
        }
        assert!(import_texture(&ctx, decode_texture("x.png", &test_png(2, 2)).expect("read")).is_err());
        assert_eq!(outline(&ctx).textures.len(), TEXTURE_LIMIT);
    }

    #[test]
    fn texture_actions_run_on_the_scene_and_move_its_revision() {
        let ctx = egui::Context::default();
        let texture = import_texture(&ctx, decode_texture("a.png", &test_png(4, 4)).expect("read")).expect("imported");
        let material = edit(&ctx, |scene| scene.create_material());
        apply(&ctx, Action::SetMaterialTexture(material, Some(texture)));
        apply(&ctx, Action::EditUv(material, UvProps { scale: [2.0, 2.0], ..UvProps::default() }));
        let view = outline(&ctx);
        assert_eq!(view.materials[0].texture, Some(texture));
        assert_eq!(view.materials[0].uv_scale, [2.0, 2.0]);
        apply(&ctx, Action::SelectTexture(None));
        assert_eq!(outline(&ctx).selected_texture, None);
        apply(&ctx, Action::DeleteTexture(texture));
        assert!(outline(&ctx).textures.is_empty());
    }

    #[test]
    fn a_duplicate_has_the_values_texture_and_coordinates_of_the_original_under_a_name_and_id_of_its_own() {
        let (mut scene, material, texture) = textured_scene();
        scene.set_material(material, MaterialProps { color: [10, 20, 30], metallic: 0.4, roughness: 0.3, opacity: 0.8 });
        scene.set_material_uv(material, UvProps { scale: [3.0, 2.0], offset: [0.25, 0.5], rotation: 30.0 });
        scene.rename_material(material, "Brick");
        let copy = scene.duplicate_material(material).expect("the material is duplicated");
        assert_ne!(copy, material);
        assert_eq!(scene.selected_material, Some(copy));
        let (original, own) = (scene.material(material).expect("the original").clone(), scene.material(copy).expect("the copy").clone());
        assert_eq!(original.name, "Brick");
        assert_eq!(own.name, "Brick copy");
        assert_eq!((own.color, own.metallic, own.roughness, own.opacity), (original.color, original.metallic, original.roughness, original.opacity));
        assert_eq!((own.texture, own.uv()), (Some(texture), original.uv()));
        assert_eq!(scene.objects[0].material, Some(material), "the object keeps the original");
        let second = scene.duplicate_material(material).expect("a second copy");
        assert_eq!(scene.material(second).map(|own| own.name.as_str()), Some("Brick copy 2"));
        assert!(second > copy, "an id is never reused");
        assert_eq!(scene.duplicate_material(999), None, "a material that is not there is refused");
    }

    #[test]
    fn a_duplicate_is_one_step_that_undoes_and_redoes_and_editing_it_leaves_the_original_alone() {
        let (mut scene, material, _) = textured_scene();
        scene.end_material_run();
        let count = scene.materials.len();
        let copy = scene.duplicate_material(material).expect("duplicated");
        assert!(scene.set_material(copy, MaterialProps { color: [1, 2, 3], ..material_props(&scene, copy) }));
        assert_eq!(scene.material(material).map(|own| own.color), Some([200, 200, 200]), "the original is unchanged");
        scene.end_material_run();
        assert!(scene.undo(), "the colour change");
        assert!(scene.undo(), "the duplicate");
        assert_eq!(scene.materials.len(), count);
        assert!(scene.material(copy).is_none());
        assert!(scene.redo() && scene.redo());
        assert_eq!(scene.material(copy).map(|own| own.color), Some([1, 2, 3]));
        // The ids stay given: a material made after the undo does not take the copy's id.
        assert!(scene.undo() && scene.undo());
        assert!(scene.create_material() > copy);
    }

    #[test]
    fn deleting_a_duplicate_leaves_the_original_its_texture_and_its_objects() {
        let (mut scene, material, texture) = textured_scene();
        let copy = scene.duplicate_material(material).expect("duplicated");
        let sphere = scene.add(Primitive::Sphere);
        assert!(scene.assign_material(sphere, Some(copy)));
        assert!(scene.delete_material(copy));
        assert_eq!(scene.object(sphere).and_then(|own| own.material), None);
        assert_eq!(scene.objects[0].material, Some(material));
        assert_eq!(scene.material(material).and_then(|own| own.texture), Some(texture));
        assert!(scene.texture(texture).is_some(), "a material's delete never deletes the image");
    }

    #[test]
    fn one_material_is_given_to_every_object_in_one_step_that_undoes() {
        let mut scene = Scene::default();
        let second = scene.add(Primitive::Sphere);
        let third = scene.add(Primitive::Plane);
        let material = scene.create_material();
        assert!(scene.assign_material(1, Some(material)));
        scene.end_material_run();
        assert_eq!(scene.assign_material_to_all(material), 2, "the cube had it already");
        assert!([1, second, third].iter().all(|id| scene.object(*id).and_then(|own| own.material) == Some(material)));
        assert_eq!(scene.assign_material_to_all(material), 0, "nothing left to change");
        assert_eq!(scene.assign_material_to_all(999), 0, "a material that is not there is refused");
        assert!(scene.undo());
        assert_eq!((scene.object(second).and_then(|own| own.material), scene.object(third).and_then(|own| own.material)), (None, None));
        assert_eq!(scene.objects[0].material, Some(material), "the earlier step stands");
        assert!(scene.redo());
        assert_eq!(scene.object(third).and_then(|own| own.material), Some(material));
    }

    #[test]
    fn a_duplicate_with_its_texture_and_coordinates_comes_back_in_a_new_session() {
        let first = egui::Context::default();
        let texture = import_texture(&first, decode_texture("tile.png", &test_png(8, 8)).expect("read")).expect("imported");
        let (material, copy) = edit(&first, |scene| {
            let material = scene.create_material();
            scene.set_material_texture(material, Some(texture));
            scene.set_material_uv(material, UvProps { scale: [4.0, 4.0], offset: [0.5, 0.0], rotation: 90.0 });
            scene.rename_material(material, "Tile");
            let copy = scene.duplicate_material(material).expect("duplicated");
            scene.assign_material(1, Some(copy));
            (material, copy)
        });
        let scene_text = first.data_mut(|data| data.get_persisted::<String>(saved_id())).expect("the scene is kept");
        let library = first.data_mut(|data| data.get_persisted::<String>(saved_textures_id())).expect("the library is kept");
        let second = egui::Context::default();
        second.data_mut(|data| {
            data.insert_persisted(saved_id(), scene_text);
            data.insert_persisted(saved_textures_id(), library);
        });
        let back = with_scene(&second, |scene| (scene.material(material).cloned(), scene.material(copy).cloned(), scene.objects[0].material, scene.texture(texture).is_some()));
        let (original, own, assigned, has_image) = back;
        let (original, own) = (original.expect("the original"), own.expect("the copy"));
        assert_eq!((own.name.as_str(), own.texture, own.uv()), ("Tile copy", Some(texture), original.uv()));
        assert_eq!(original.uv(), UvProps { scale: [4.0, 4.0], offset: [0.5, 0.0], rotation: 90.0 });
        assert_eq!((assigned, has_image), (Some(copy), true));
    }

    #[test]
    fn duplicate_and_assign_to_all_actions_run_on_the_scene() {
        let ctx = egui::Context::default();
        apply(&ctx, Action::Add(Primitive::Sphere));
        apply(&ctx, Action::NewMaterial);
        let material = outline(&ctx).materials[0].id;
        apply(&ctx, Action::DuplicateMaterial(material));
        let view = outline(&ctx);
        assert_eq!(view.materials.len(), 2);
        assert_eq!(view.selected_material, Some(view.materials[1].id));
        apply(&ctx, Action::AssignMaterialToAll(material));
        assert!(outline(&ctx).rows.iter().all(|row| row.material == Some(material)));
    }

    #[test]
    fn a_texture_is_renamed_and_duplicated_with_undo_and_the_copy_shares_the_image() {
        let (mut scene, material, texture) = textured_scene();
        scene.end_material_run();
        scene.rename_texture(texture, "Bricks");
        assert_eq!(scene.texture(texture).map(TextureAsset::label), Some("Bricks"));
        scene.rename_texture(texture, &"t".repeat(200));
        assert_eq!(scene.texture(texture).map(|own| own.image.name.chars().count()), Some(NAME_LIMIT));
        scene.rename_texture(texture, "Bricks");
        let copy = scene.duplicate_texture(texture).expect("duplicated");
        assert_ne!(copy, texture);
        assert_eq!(scene.selected_texture, Some(copy));
        assert_eq!(scene.texture(copy).map(|own| own.image.name.as_str()), Some("Bricks copy"));
        assert!(Arc::ptr_eq(&scene.texture(copy).expect("copy").image.png, &scene.texture(texture).expect("own").image.png));
        assert_eq!(scene.material(material).and_then(|own| own.texture), Some(texture), "materials keep their texture");
        assert!(scene.undo());
        assert!(scene.texture(copy).is_none());
        assert!(scene.redo());
        assert!(scene.texture(copy).is_some());
        assert_eq!(scene.duplicate_texture(999), Err("That texture is not in the library.".to_owned()));
    }

    #[test]
    fn a_duplicate_texture_is_refused_when_the_library_is_full_and_a_rename_is_saved() {
        let mut scene = Scene::default();
        for number in 0..TEXTURE_LIMIT {
            scene.import_texture(decode_texture(&format!("{number}.png"), &test_png(2, 2)).expect("read")).expect("room");
        }
        let first = scene.textures[0].id;
        assert!(scene.duplicate_texture(first).is_err());
        scene.rename_texture(first, "Renamed");
        let library = scene.textures_saved();
        let back = Scene::textures_from_saved(&library);
        assert_eq!(back.iter().find(|own| own.id == first).map(|own| own.image.name.as_str()), Some("Renamed"));
    }

    #[test]
    fn some_objects_get_a_material_in_one_step_and_the_others_do_not() {
        let mut scene = Scene::default();
        let second = scene.add(Primitive::Sphere);
        let third = scene.add(Primitive::Cone);
        let material = scene.create_material();
        assert_eq!(scene.assign_material_many(&[second, third, 999], material), 2);
        assert_eq!(scene.objects[0].material, None);
        assert_eq!(scene.assign_material_many(&[second], 999), 0);
        assert!(scene.undo());
        assert_eq!((scene.object(second).and_then(|own| own.material), scene.object(third).and_then(|own| own.material)), (None, None));
    }

    #[test]
    fn a_library_file_brings_materials_textures_and_coordinates_into_another_scene_with_new_ids() {
        let (mut first, material, texture) = textured_scene();
        first.set_material_uv(material, UvProps { scale: [2.0, 3.0], offset: [0.1, 0.2], rotation: 15.0 });
        first.rename_material(material, "Wall");
        let text = first.library_saved().expect("a library is made");
        let mut scene = Scene::default();
        let own = scene.create_material();
        scene.rename_material(own, "Wall");
        let own_texture = scene.import_texture(decode_texture("other.png", &test_png(4, 4)).expect("read")).expect("imported");
        scene.end_material_run();
        assert_eq!(scene.import_library(&text), Ok(1));
        assert_eq!(scene.materials.len(), 2);
        let came = scene.materials.last().expect("the new material").clone();
        assert_ne!(came.id, own);
        assert_eq!(came.name, "Wall 2", "the scene's own material keeps its name");
        assert_eq!(came.uv(), UvProps { scale: [2.0, 3.0], offset: [0.1, 0.2], rotation: 15.0 });
        let new_texture = came.texture.expect("the texture came with it");
        assert_ne!(new_texture, own_texture);
        assert_eq!(scene.texture(new_texture).map(|asset| asset.image.width), Some(8));
        assert_eq!(scene.texture(own_texture).map(|asset| asset.image.width), Some(4), "the scene's own texture is untouched");
        assert_eq!(scene.selected_material, Some(came.id));
        assert!(scene.undo());
        assert_eq!((scene.materials.len(), scene.textures.len()), (1, 1));
        assert!(scene.redo());
        assert_eq!((scene.materials.len(), scene.textures.len()), (2, 2));
    }

    #[test]
    fn a_library_file_that_is_wrong_damaged_or_too_big_is_refused_and_changes_nothing() {
        let (first, _, _) = textured_scene();
        let text = first.library_saved().expect("a library");
        let mut scene = Scene::default();
        assert!(scene.import_library("not a library").is_err());
        assert!(scene.import_library(&text.replace("\"version\":1", "\"version\":9")).is_err());
        assert!(scene.import_library(&text.replace("\"opacity\":1.0", "\"opacity\":null")).is_err());
        for number in 0..TEXTURE_LIMIT {
            scene.import_texture(decode_texture(&format!("{number}.png"), &test_png(2, 2)).expect("read")).expect("room");
        }
        let (steps, materials) = (scene.undo.len(), scene.materials.len());
        assert!(scene.import_library(&text).is_err(), "no room for the texture");
        assert_eq!((scene.undo.len(), scene.materials.len()), (steps, materials));
        assert_eq!(Scene::default().library_saved(), None, "an empty scene has nothing to export");
    }

    #[test]
    fn the_default_environment_is_the_viewport_as_it_was_before() {
        let environment = Environment::default();
        assert_eq!((environment.background, environment.color), (BackgroundMode::Solid, [34, 36, 40]));
        assert_eq!(rgb(environment.color), BACKGROUND);
        assert_eq!((environment.grid_visible, environment.ground_visible, environment.brightness), (true, false, 1.0));
        assert_eq!(environment.grid_lines(), (10, 10.0));
        assert_eq!(grid_color(&environment), GRID);
        assert_eq!(Scene::default().environment, environment);
    }

    #[test]
    fn the_environment_is_set_held_in_range_and_a_no_op_or_a_bad_number_changes_nothing() {
        let mut scene = Scene::default();
        let now = scene.revision;
        assert!(!scene.set_environment(Environment::default()), "the same environment is no change");
        assert!(!scene.set_environment(Environment { brightness: f32::NAN, ..Environment::default() }));
        assert!(!scene.set_environment(Environment { grid_extent: f32::INFINITY, ..Environment::default() }));
        assert_eq!(scene.revision, now);
        let wanted = Environment { background: BackgroundMode::Gradient, brightness: 9.0, grid_extent: 500.0, grid_spacing: 0.0, ground_visible: true, ..Environment::default() };
        assert!(scene.set_environment(wanted));
        assert!(scene.revision > now);
        let held = scene.environment;
        assert_eq!((held.brightness, held.grid_extent, held.grid_spacing), (BRIGHTNESS_MAX, GRID_EXTENT_MAX, GRID_SPACING_MIN));
        assert_eq!((held.background, held.ground_visible), (BackgroundMode::Gradient, true));
    }

    #[test]
    fn the_grid_size_sets_how_many_lines_and_how_far_and_is_cut_to_a_hundred() {
        let size = |extent: f32, spacing: f32| Environment { grid_extent: extent, grid_spacing: spacing, ..Environment::default() }.grid_lines();
        assert_eq!(size(10.0, 2.0), (5, 10.0));
        assert_eq!(size(5.0, 0.5), (10, 5.0));
        assert_eq!(size(1.0, 10.0), (1, 10.0), "at least one line each way");
        let (count, half) = size(50.0, 0.1);
        assert_eq!(count, 100);
        assert!((half - 10.0).abs() < 1e-3, "{half}");
    }

    #[test]
    fn brightness_scales_the_colour_and_keeps_the_opacity() {
        let color = Color32::from_rgb(100, 120, 200);
        assert_eq!(brightened(color, 1.0), color);
        assert_eq!(brightened(color, 0.5), Color32::from_rgb(50, 60, 100));
        assert_eq!(brightened(color, 2.0), Color32::from_rgb(200, 240, 255), "held at 255");
        assert_eq!(brightened(color, 0.0), Color32::from_rgb(0, 0, 0));
        let glass = Color32::from_rgba_unmultiplied(100, 100, 100, 128);
        assert_eq!(brightened(glass, 0.5).to_srgba_unmultiplied()[3], 128);
    }

    #[test]
    fn a_light_background_gets_lighter_grid_lines() {
        let light = Environment { color: [240, 240, 240], ..Environment::default() };
        assert_ne!(grid_color(&light), GRID);
        let gradient = Environment { background: BackgroundMode::Gradient, gradient_top: [250; 3], gradient_bottom: [230; 3], ..Environment::default() };
        assert_ne!(grid_color(&gradient), GRID);
    }

    #[test]
    fn the_viewport_paints_the_background_the_ground_and_the_grid_as_the_environment_says() {
        fn leaves(shape: &Shape) -> usize {
            match shape {
                Shape::Vec(shapes) => shapes.iter().map(leaves).sum(),
                _ => 1,
            }
        }
        let count = |environment: Environment| {
            let scene = Scene { environment, ..Scene::default() };
            let ctx = egui::Context::default();
            let output = crate::testing::run_ui(&ctx, egui::RawInput::default(), |ui| {
                let projector = Projector::new(&scene.camera, rect());
                draw_background(ui.painter(), rect(), &scene.environment);
                draw_ground(ui.painter(), &projector, &scene.environment);
                draw_grid(ui.painter(), &projector, &scene.environment);
            });
            output.shapes.iter().map(|clipped| leaves(&clipped.shape)).sum::<usize>()
        };
        let plain = count(Environment::default());
        assert!(count(Environment { grid_visible: false, ..Environment::default() }) < plain, "no grid, fewer shapes");
        assert!(count(Environment { ground_visible: true, ..Environment::default() }) > plain, "a ground plane is one more shape");
        assert!(count(Environment { grid_extent: 4.0, ..Environment::default() }) < plain, "a smaller grid has fewer lines");
        assert!(count(Environment { background: BackgroundMode::Gradient, ..Environment::default() }) >= plain);
    }

    #[test]
    fn the_environment_comes_back_with_the_saved_scene_and_an_older_file_gets_the_default() {
        let mut scene = Scene::default();
        let wanted = Environment { background: BackgroundMode::Gradient, color: [1, 2, 3], gradient_top: [9, 8, 7], gradient_bottom: [6, 5, 4], brightness: 1.5, ground_visible: true, ground_color: [10, 20, 30], grid_visible: false, grid_extent: 20.0, grid_spacing: 2.5, shadows: true, shadow_intensity: 0.8, shadow_softness: 0.5, ground_shadows: false, reflections: true, reflection_intensity: 0.7, sun_shadows: true };
        assert!(scene.set_environment(wanted));
        let text = scene.to_saved().expect("saved");
        assert_eq!(Scene::from_saved(&text).expect("read").environment, wanted);
        // A Stage 4D file has no environment.
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
        value.as_object_mut().expect("an object").remove("environment");
        let old = Scene::from_saved(&value.to_string()).expect("an older file is read");
        assert_eq!(old.environment, Environment::default());
        // Numbers out of range are held, a field left out takes its default.
        value["environment"] = serde_json::json!({ "brightness": 50.0, "grid_extent": -4.0 });
        let held = Scene::from_saved(&value.to_string()).expect("read").environment;
        assert_eq!((held.brightness, held.grid_extent, held.grid_visible), (BRIGHTNESS_MAX, GRID_EXTENT_MIN, true));
        // A Stage 5C file has no shadow or reflection settings: they are the defaults (off).
        assert!(!held.shadows && !held.reflections && held.ground_shadows);
        assert_eq!((held.shadow_intensity, held.shadow_softness, held.reflection_intensity), (0.6, 0.3, 0.6));
    }

    #[test]
    fn the_environment_is_kept_in_the_context_and_comes_back_in_a_new_session() {
        let first = egui::Context::default();
        let wanted = Environment { brightness: 0.4, grid_visible: false, ..Environment::default() };
        apply(&first, Action::EditEnvironment(wanted));
        assert_eq!(outline(&first).environment, wanted);
        let saved = first.data_mut(|data| data.get_persisted::<String>(saved_id())).expect("a saved copy is kept");
        let second = egui::Context::default();
        second.data_mut(|data| data.insert_persisted(saved_id(), saved));
        assert_eq!(outline(&second).environment, wanted);
    }

    fn lit_up(scene: &Scene, normal: V3, at: V3) -> Color32 {
        shade_lit(&Surface::plain([200; 3]), normal, [0.0, 0.0, 1.0], at, &scene.lights)
    }

    fn near(a: u8, b: u8) -> bool {
        a.abs_diff(b) <= 1
    }

    #[test]
    fn lights_are_added_selected_named_apart_held_to_a_limit_and_never_reuse_an_id() {
        let mut scene = Scene::default();
        assert!(scene.lights.is_empty());
        let a = scene.add_light(LightKind::Point).expect("room");
        let b = scene.add_light(LightKind::Point).expect("room");
        let c = scene.add_light(LightKind::Spot).expect("room");
        let d = scene.add_light(LightKind::Directional).expect("room");
        assert!(a < b && b < c && c < d);
        assert_eq!(scene.selected_light, Some(d));
        let names: Vec<&str> = scene.lights.iter().map(|light| light.name.as_str()).collect();
        assert_eq!(names, ["Point Light", "Point Light 2", "Spot Light", "Directional Light"]);
        assert!(scene.delete_light(b));
        assert!(!scene.delete_light(b), "already gone");
        assert!(scene.add_light(LightKind::Point).expect("room") > d, "an id is never reused");
        while scene.lights.len() < LIGHT_LIMIT {
            assert!(scene.add_light(LightKind::Point).is_some());
        }
        assert_eq!(scene.add_light(LightKind::Point), None, "the scene is full");
    }

    #[test]
    fn selecting_a_light_lets_go_of_the_object_and_the_other_way_round() {
        let mut scene = Scene::default();
        let light = scene.add_light(LightKind::Point).expect("room");
        scene.select(Some(1));
        assert_eq!((scene.selected, scene.selected_light), (Some(1), None));
        scene.select_light(Some(light));
        assert_eq!((scene.selected, scene.selected_light), (None, Some(light)));
        scene.select(None);
        assert_eq!(scene.selected_light, None, "a click on nothing selects nothing");
        scene.select_light(Some(999));
        assert_eq!(scene.selected_light, None, "a missing id selects nothing");
        scene.select_light(Some(light));
        let object = scene.add(Primitive::Cube);
        assert_eq!((scene.selected, scene.selected_light), (Some(object), None));
    }

    #[test]
    fn a_light_is_renamed_switched_edited_held_in_range_and_deleted() {
        let mut scene = Scene::default();
        let id = scene.add_light(LightKind::Spot).expect("room");
        scene.rename_light(id, &"l".repeat(200));
        assert_eq!(scene.light(id).map(|light| light.name.chars().count()), Some(LIGHT_NAME_LIMIT));
        scene.rename_light(id, "");
        assert_eq!(scene.light(id).map(Light::label), Some("Spot Light"));
        scene.rename_light(id, "Key");
        scene.set_light_visible(id, false);
        assert_eq!(scene.light(id).map(|light| light.visible), Some(false));
        let props = scene.light(id).expect("light").props();
        let now = scene.revision;
        assert!(!scene.set_light(id, props), "the same values are no change");
        assert!(!scene.set_light(id, LightProps { intensity: f32::NAN, ..props }));
        assert!(!scene.set_light(999, props));
        assert_eq!(scene.revision, now);
        assert!(scene.set_light(id, LightProps { color: [10, 20, 30], intensity: 99.0, range: 0.0, spot_angle: 500.0, position: [1.0, 2.0, 3.0], ..props }));
        let light = scene.light(id).expect("light");
        assert_eq!((light.color, light.intensity, light.range, light.spot_angle, light.position), ([10, 20, 30], INTENSITY_MAX, RANGE_MIN, SPOT_ANGLE_MAX, [1.0, 2.0, 3.0]));
        assert_eq!(light.name, "Key");
        assert!(scene.delete_light(id));
        assert_eq!(scene.selected_light, None);
    }

    #[test]
    fn a_light_with_no_turn_shines_straight_down() {
        let light = Light { id: 1, name: String::new(), kind: LightKind::Directional, position: ORIGIN, rotation: [0.0; 3], color: [255; 3], intensity: 1.0, range: 10.0, spot_angle: 45.0, visible: true, casts_shadow: true };
        let direction = light_direction(&light);
        assert!(direction[0].abs() < 1e-5 && (direction[1] + 1.0).abs() < 1e-5 && direction[2].abs() < 1e-5, "{direction:?}");
    }

    #[test]
    fn a_directional_light_lights_the_faces_it_shines_on_and_leaves_the_others_ambient() {
        let mut scene = Scene::default();
        let id = scene.add_light(LightKind::Directional).expect("room");
        assert!(scene.set_light(id, LightProps { rotation: [0.0; 3], ..scene.light(id).expect("light").props() }));
        let (up, down) = (lit_up(&scene, [0.0, 1.0, 0.0], ORIGIN), lit_up(&scene, [0.0, -1.0, 0.0], ORIGIN));
        assert!(near(up.r(), 200), "{up:?}");
        assert!(near(down.r(), 60), "{down:?}");
        // The same wherever the point is: a sun has no place.
        assert_eq!(lit_up(&scene, [0.0, 1.0, 0.0], [50.0, 7.0, -3.0]), up);
    }

    #[test]
    fn a_light_s_colour_tints_and_its_intensity_scales_and_a_light_that_is_off_gives_nothing() {
        let mut scene = Scene::default();
        let id = scene.add_light(LightKind::Directional).expect("room");
        let base = scene.light(id).expect("light").props();
        scene.set_light(id, LightProps { rotation: [0.0; 3], color: [255, 0, 0], ..base });
        let red = lit_up(&scene, [0.0, 1.0, 0.0], ORIGIN);
        assert!(near(red.r(), 200) && near(red.g(), 60) && near(red.b(), 60), "{red:?}");
        scene.set_light(id, LightProps { rotation: [0.0; 3], color: [255; 3], intensity: 0.5, ..base });
        assert!(near(lit_up(&scene, [0.0, 1.0, 0.0], ORIGIN).r(), 130));
        scene.set_light(id, LightProps { rotation: [0.0; 3], color: [255; 3], intensity: 2.0, ..base });
        assert_eq!(lit_up(&scene, [0.0, 1.0, 0.0], ORIGIN).r(), 255, "held at 255");
        scene.set_light_visible(id, false);
        assert!(near(lit_up(&scene, [0.0, 1.0, 0.0], ORIGIN).r(), 60), "an off light leaves the ambient floor");
    }

    #[test]
    fn a_point_light_fades_with_distance_and_gives_nothing_past_its_range() {
        let mut scene = Scene::default();
        let id = scene.add_light(LightKind::Point).expect("room");
        let base = scene.light(id).expect("light").props();
        scene.set_light(id, LightProps { position: [0.0, 3.0, 0.0], range: 10.0, ..base });
        let close = lit_up(&scene, [0.0, 1.0, 0.0], ORIGIN).r();
        let far = lit_up(&scene, [0.0, 1.0, 0.0], [0.0, 0.0, 8.0]).r();
        assert!(close > far && far > 60, "{close} {far}");
        assert!(near(lit_up(&scene, [0.0, 1.0, 0.0], [0.0, 0.0, 30.0]).r(), 60), "past the range");
        scene.set_light(id, LightProps { position: [0.0, 3.0, 0.0], range: 2.0, ..base });
        assert!(near(lit_up(&scene, [0.0, 1.0, 0.0], ORIGIN).r(), 60), "a shorter range no longer reaches");
        assert!(incoming(scene.light(id).expect("light"), [0.0, 3.0, 0.0]).is_none(), "nothing at the light itself");
    }

    #[test]
    fn a_spot_light_lights_inside_its_cone_and_not_outside_and_a_wider_angle_reaches_further_out() {
        let mut scene = Scene::default();
        let id = scene.add_light(LightKind::Spot).expect("room");
        let base = scene.light(id).expect("light").props();
        scene.set_light(id, LightProps { position: [0.0, 3.0, 0.0], rotation: [0.0; 3], range: 20.0, spot_angle: 40.0, ..base });
        let inside = lit_up(&scene, [0.0, 1.0, 0.0], ORIGIN).r();
        let outside = lit_up(&scene, [0.0, 1.0, 0.0], [4.0, 0.0, 0.0]).r();
        assert!(inside > 150 && near(outside, 60), "{inside} {outside}");
        scene.set_light(id, LightProps { position: [0.0, 3.0, 0.0], rotation: [0.0; 3], range: 20.0, spot_angle: 160.0, ..base });
        assert!(lit_up(&scene, [0.0, 1.0, 0.0], [4.0, 0.0, 0.0]).r() > 60, "a wide cone reaches the same point");
    }

    #[test]
    fn a_scene_with_no_lights_is_drawn_as_before_and_with_a_light_it_is_not() {
        let mut scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let object = scene.objects[0].clone();
        let surface = Surface::plain([200; 3]);
        let before: Vec<Color32> = faces_with(&object, &surface, &projector, false).iter().map(|face| face.color).collect();
        let none: Vec<Color32> = faces_lit(&object, &surface, &projector, false, &scene.lights).iter().map(|face| face.color).collect();
        assert_eq!(before, none);
        let id = scene.add_light(LightKind::Directional).expect("room");
        scene.set_light(id, LightProps { color: [0, 0, 255], rotation: [0.0; 3], ..scene.light(id).expect("light").props() });
        let lit: Vec<Color32> = faces_lit(&object, &surface, &projector, false, &scene.lights).iter().map(|face| face.color).collect();
        assert_ne!(before, lit);
        assert!(lit.iter().all(|color| color.b() >= color.r()), "a blue light leaves no face redder than blue");
    }

    #[test]
    fn lights_are_painted_as_markers_and_a_click_on_one_picks_it() {
        fn leaves(shape: &Shape) -> usize {
            match shape {
                Shape::Vec(shapes) => shapes.iter().map(leaves).sum(),
                _ => 1,
            }
        }
        let mut scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let count = |scene: &Scene| {
            let ctx = egui::Context::default();
            let output = crate::testing::run_ui(&ctx, egui::RawInput::default(), |ui| draw_lights(ui.painter(), scene, &projector));
            output.shapes.iter().map(|clipped| leaves(&clipped.shape)).sum::<usize>()
        };
        assert_eq!(count(&scene), 0);
        let point = scene.add_light(LightKind::Point).expect("room");
        scene.set_light(point, LightProps { position: [0.0, 0.5, 0.0], ..scene.light(point).expect("light").props() });
        let one = count(&scene);
        assert!(one >= 1);
        scene.add_light(LightKind::Directional);
        scene.add_light(LightKind::Spot);
        assert!(count(&scene) > one + 2, "a sun and a spot draw rays and a cone");
        let (at, _) = projector.project(scene.light(point).expect("light").position).expect("in view");
        assert_eq!(pick_light(&scene, &projector, at + vec2(3.0, 2.0)), Some(point));
        assert_eq!(pick_light(&scene, &projector, at + vec2(200.0, 200.0)), None);
        scene.set_light_visible(point, false);
        assert_eq!(pick_light(&scene, &projector, at), None, "an off light has no marker");
    }

    #[test]
    fn the_lights_come_back_with_the_saved_scene_and_an_older_file_has_none() {
        let mut scene = Scene::default();
        let sun = scene.add_light(LightKind::Directional).expect("room");
        let spot = scene.add_light(LightKind::Spot).expect("room");
        scene.rename_light(spot, "Stage");
        scene.set_light(spot, LightProps { color: [255, 200, 100], intensity: 3.5, range: 25.0, spot_angle: 30.0, position: [1.0, 5.0, -2.0], rotation: [10.0, 20.0, 30.0] });
        scene.set_light_visible(sun, false);
        let text = scene.to_saved().expect("saved");
        let back = Scene::from_saved(&text).expect("read");
        assert_eq!(back.lights, scene.lights);
        assert_eq!(back.selected_light, Some(spot));
        assert_eq!(back.next_light_id, scene.next_light_id);
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
        for key in ["lights", "selected_light", "next_light_id"] {
            value.as_object_mut().expect("an object").remove(key);
        }
        let old = Scene::from_saved(&value.to_string()).expect("a Stage 5A file is read");
        assert!(old.lights.is_empty() && old.selected_light.is_none() && old.next_light_id == 1);
    }

    #[test]
    fn a_damaged_light_list_is_held_within_its_limits_and_the_scene_still_opens() {
        let mut scene = Scene::default();
        let id = scene.add_light(LightKind::Point).expect("room");
        let text = scene.to_saved().expect("saved");
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
        value["lights"][0]["intensity"] = serde_json::json!(500.0);
        value["lights"][0]["range"] = serde_json::json!(-4.0);
        let twin = value["lights"][0].clone();
        value["lights"].as_array_mut().expect("lights").push(twin);
        value["selected_light"] = serde_json::json!(777);
        value["next_light_id"] = serde_json::json!(0);
        let back = Scene::from_saved(&value.to_string()).expect("the scene opens");
        assert_eq!(back.lights.len(), 1, "an id given twice is left out");
        assert_eq!((back.lights[0].intensity, back.lights[0].range), (INTENSITY_MAX, RANGE_MIN));
        assert_eq!(back.selected_light, None, "a selection that is not there is dropped");
        assert!(back.next_light_id > id);
    }

    #[test]
    fn the_lights_are_kept_in_the_context_and_come_back_in_a_new_session_and_the_actions_run() {
        let first = egui::Context::default();
        apply(&first, Action::AddLight(LightKind::Spot));
        let id = outline(&first).lights[0].id;
        let props = outline(&first).lights[0].props();
        apply(&first, Action::EditLight(id, LightProps { intensity: 2.5, spot_angle: 60.0, ..props }));
        apply(&first, Action::RenameLight(id, "Rim".to_owned()));
        apply(&first, Action::ShowLight(id, false));
        let view = outline(&first);
        assert_eq!((view.lights[0].name.as_str(), view.lights[0].intensity, view.lights[0].visible, view.selected_light), ("Rim", 2.5, false, Some(id)));
        let saved = first.data_mut(|data| data.get_persisted::<String>(saved_id())).expect("a saved copy is kept");
        let second = egui::Context::default();
        second.data_mut(|data| data.insert_persisted(saved_id(), saved));
        assert_eq!(outline(&second).lights, view.lights);
        apply(&second, Action::SelectLight(None));
        apply(&second, Action::DeleteLight(id));
        assert!(outline(&second).lights.is_empty());
    }

    #[test]
    fn cameras_are_added_selected_named_apart_held_to_a_limit_and_never_reuse_an_id() {
        let mut scene = Scene::default();
        assert!(scene.cameras.is_empty() && scene.view_camera.is_none());
        let a = scene.add_camera(CameraMode::Perspective).expect("room");
        let b = scene.add_camera(CameraMode::Orthographic).expect("room");
        let c = scene.add_camera(CameraMode::Perspective).expect("room");
        assert!(a < b && b < c);
        assert_eq!(scene.selected_camera, Some(c));
        let names: Vec<&str> = scene.cameras.iter().map(|camera| camera.name.as_str()).collect();
        assert_eq!(names, ["Camera", "Camera 2", "Camera 3"]);
        assert_eq!(scene.camera(b).map(|camera| camera.mode), Some(CameraMode::Orthographic));
        assert!(scene.delete_camera(b));
        assert!(!scene.delete_camera(b));
        assert!(scene.add_camera(CameraMode::Perspective).expect("room") > c, "an id is never reused");
        while scene.cameras.len() < CAMERA_LIMIT {
            assert!(scene.add_camera(CameraMode::Perspective).is_some());
        }
        assert_eq!(scene.add_camera(CameraMode::Perspective), None, "the scene is full");
    }

    #[test]
    fn one_thing_is_selected_at_a_time_among_objects_lights_and_cameras() {
        let mut scene = Scene::default();
        let light = scene.add_light(LightKind::Point).expect("room");
        let camera = scene.add_camera(CameraMode::Perspective).expect("room");
        assert_eq!((scene.selected, scene.selected_light, scene.selected_camera), (None, None, Some(camera)), "a camera lets go of the light");
        scene.select_light(Some(light));
        assert_eq!((scene.selected_light, scene.selected_camera), (Some(light), None));
        scene.select_camera(Some(camera));
        assert_eq!((scene.selected_light, scene.selected_camera), (None, Some(camera)));
        scene.select(Some(1));
        assert_eq!((scene.selected, scene.selected_camera), (Some(1), None));
        scene.select_camera(Some(camera));
        assert_eq!(scene.selected, None);
        scene.select(None);
        assert_eq!(scene.selected_camera, None, "a click on nothing selects nothing");
        scene.select_camera(Some(999));
        assert_eq!(scene.selected_camera, None);
        scene.select_camera(Some(camera));
        scene.add(Primitive::Cube);
        assert_eq!(scene.selected_camera, None, "a new object is the selection");
        scene.select_camera(Some(camera));
        scene.add_light(LightKind::Spot);
        assert_eq!(scene.selected_camera, None, "a new light is the selection");
    }

    #[test]
    fn a_camera_is_renamed_switched_edited_held_in_range_and_deleted() {
        let mut scene = Scene::default();
        let id = scene.add_camera(CameraMode::Perspective).expect("room");
        scene.rename_camera(id, &"c".repeat(200));
        assert_eq!(scene.camera(id).map(|camera| camera.name.chars().count()), Some(CAMERA_NAME_LIMIT));
        scene.rename_camera(id, "");
        assert_eq!(scene.camera(id).map(SceneCamera::label), Some("Camera"));
        scene.rename_camera(id, "Hero");
        scene.set_camera_mode(id, CameraMode::Orthographic);
        assert_eq!(scene.camera(id).map(|camera| camera.mode), Some(CameraMode::Orthographic));
        let props = scene.camera(id).expect("camera").props();
        let now = scene.revision;
        assert!(!scene.set_camera(id, props), "the same values are no change");
        assert!(!scene.set_camera(id, CameraProps { focal_length: f32::NAN, ..props }));
        assert!(!scene.set_camera(999, props));
        assert_eq!(scene.revision, now);
        assert!(scene.set_camera(id, CameraProps { position: [1.0, 2.0, 3.0], rotation: [4.0, 5.0, 6.0], focal_length: 5000.0, ortho_size: 0.0 }));
        let camera = scene.camera(id).expect("camera");
        assert_eq!((camera.position, camera.rotation, camera.focal_length, camera.ortho_size), ([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], FOCAL_MAX, ORTHO_SIZE_MIN));
        assert_eq!(camera.name, "Hero");
        assert!(scene.delete_camera(id));
        assert_eq!(scene.selected_camera, None);
    }

    #[test]
    fn the_viewport_looks_through_a_camera_and_goes_back_and_a_deleted_camera_ends_the_view() {
        let mut scene = Scene::default();
        let one = scene.add_camera(CameraMode::Perspective).expect("room");
        let two = scene.add_camera(CameraMode::Orthographic).expect("room");
        assert!(scene.viewing().is_none());
        scene.set_view_camera(Some(one));
        assert_eq!(scene.viewing().map(|camera| camera.id), Some(one));
        scene.set_view_camera(Some(two));
        assert_eq!(scene.viewing().map(|camera| camera.id), Some(two), "cameras are switched between");
        scene.set_view_camera(Some(999));
        assert!(scene.viewing().is_none(), "a missing camera shows the scene view");
        scene.set_view_camera(Some(two));
        assert!(scene.delete_camera(two));
        assert_eq!(scene.view_camera, None);
        scene.set_view_camera(Some(one));
        scene.set_view_camera(None);
        assert!(scene.viewing().is_none());
        assert_eq!(scene.cameras.len(), 1, "going back keeps the cameras");
    }

    #[test]
    fn a_perspective_camera_looks_along_its_turn_and_a_longer_lens_magnifies() {
        let frame = rect();
        let mut camera = SceneCamera { id: 1, name: String::new(), mode: CameraMode::Perspective, position: [0.0, 0.0, 10.0], rotation: [0.0; 3], focal_length: 24.0, ortho_size: 8.0 };
        let projector = Projector::for_camera(&camera, frame);
        let (middle, depth) = projector.project(ORIGIN).expect("in front");
        assert!((middle - frame.center()).length() < 1e-3 && (depth - 10.0).abs() < 1e-4, "{middle:?} {depth}");
        assert!(projector.project([0.0, 0.0, 20.0]).is_none(), "behind the camera");
        // The size on screen is the frame height times the focal length over 24 mm, times the height over the distance.
        let (up, _) = projector.project([0.0, 1.0, 0.0]).expect("in front");
        let (right, _) = projector.project([1.0, 0.0, 0.0]).expect("in front");
        assert!(up.y < frame.center().y && right.x > frame.center().x, "up is up and right is right");
        let wide = (frame.center().y - up.y).abs();
        camera.focal_length = 48.0;
        let (longer, _) = Projector::for_camera(&camera, frame).project([0.0, 1.0, 0.0]).expect("in front");
        assert!(((frame.center().y - longer.y).abs() - 2.0 * wide).abs() < 1e-2, "twice the focal length, twice the size");
        // Turned half-way round about Y, the camera looks along +Z: the origin is now behind it.
        camera.rotation = [0.0, 180.0, 0.0];
        assert!(Projector::for_camera(&camera, frame).project(ORIGIN).is_none());
        // Turned down 90 degrees it looks along -Y.
        camera.rotation = [-90.0, 0.0, 0.0];
        camera.position = [0.0, 10.0, 0.0];
        assert!(Projector::for_camera(&camera, frame).project(ORIGIN).is_some());
    }

    #[test]
    fn an_orthographic_camera_does_not_shrink_with_distance_and_its_size_sets_the_frame() {
        let frame = rect();
        let camera = SceneCamera { id: 1, name: String::new(), mode: CameraMode::Orthographic, position: [0.0, 0.0, 10.0], rotation: [0.0; 3], focal_length: 35.0, ortho_size: 6.0 };
        let projector = Projector::for_camera(&camera, frame);
        let (near, _) = projector.project([1.0, 1.0, 5.0]).expect("in front");
        let (far, _) = projector.project([1.0, 1.0, -30.0]).expect("in front");
        assert!((near - far).length() < 1e-3, "the same place at any distance");
        let (top, _) = projector.project([0.0, 3.0, 0.0]).expect("in front");
        assert!((top.y - frame.top()).abs() < 1e-3, "half the size above the middle is the top edge: {top:?}");
        assert!(projector.toward_eye([5.0, 5.0, 5.0]).iter().zip([0.0, 0.0, 1.0]).all(|(a, b)| (a - b).abs() < 1e-5), "every point looks back along the camera");
        let bigger = SceneCamera { ortho_size: 12.0, ..camera };
        let (smaller, _) = Projector::for_camera(&bigger, frame).project([0.0, 3.0, 0.0]).expect("in front");
        assert!(smaller.y > top.y, "a larger frame shows the same thing smaller");
    }

    #[test]
    fn the_camera_frame_is_sixteen_by_nine_inside_the_view() {
        let frame = camera_frame(rect());
        assert!((frame.width() / frame.height() - 16.0 / 9.0).abs() < 1e-3);
        assert!(rect().contains_rect(frame));
        let tall = camera_frame(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 600.0)));
        assert!(tall.width() <= 200.0 && (tall.width() / tall.height() - 16.0 / 9.0).abs() < 1e-3);
    }

    #[test]
    fn the_scene_seen_through_a_camera_is_drawn_and_a_different_camera_draws_it_differently() {
        fn leaves(shape: &Shape) -> usize {
            match shape {
                Shape::Vec(shapes) => shapes.iter().map(leaves).sum(),
                _ => 1,
            }
        }
        let mut scene = Scene::default();
        let id = scene.add_camera(CameraMode::Perspective).expect("room");
        let count = |scene: &Scene, id: u64| {
            let ctx = egui::Context::default();
            let camera = scene.camera(id).expect("camera").clone();
            let output = crate::testing::run_ui(&ctx, egui::RawInput::default(), |ui| draw_through_camera(ui.painter(), camera_frame(rect()), scene, &camera, &HashMap::new()));
            output.shapes.iter().map(|clipped| leaves(&clipped.shape)).sum::<usize>()
        };
        let looking = count(&scene, id);
        assert!(looking > 1, "the frame, the grid and the cube are drawn");
        scene.set_camera(id, CameraProps { rotation: [0.0, 180.0, 0.0], ..scene.camera(id).expect("camera").props() });
        assert!(count(&scene, id) < looking, "a camera turned away sees less");
        // The preview paints for a camera in the context's scene and an empty frame for one that is gone.
        let ctx = egui::Context::default();
        apply(&ctx, Action::AddCamera(CameraMode::Orthographic));
        let camera = outline(&ctx).cameras[0].id;
        let output = crate::testing::run_ui(&ctx, egui::RawInput::default(), |ui| {
            paint_camera_preview(&ctx, ui.painter(), rect(), camera);
            paint_camera_preview(&ctx, ui.painter(), rect(), 999);
        });
        assert!(output.shapes.iter().map(|clipped| leaves(&clipped.shape)).sum::<usize>() >= 3);
    }

    #[test]
    fn camera_markers_are_painted_and_a_click_on_one_picks_it() {
        fn leaves(shape: &Shape) -> usize {
            match shape {
                Shape::Vec(shapes) => shapes.iter().map(leaves).sum(),
                _ => 1,
            }
        }
        let mut scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let count = |scene: &Scene| {
            let ctx = egui::Context::default();
            let output = crate::testing::run_ui(&ctx, egui::RawInput::default(), |ui| draw_cameras(ui.painter(), scene, &projector));
            output.shapes.iter().map(|clipped| leaves(&clipped.shape)).sum::<usize>()
        };
        assert_eq!(count(&scene), 0);
        let id = scene.add_camera(CameraMode::Perspective).expect("room");
        scene.set_camera(id, CameraProps { position: [0.0, 0.5, 0.0], ..scene.camera(id).expect("camera").props() });
        assert!(count(&scene) >= 5, "a pyramid and a dot");
        let (at, _) = projector.project([0.0, 0.5, 0.0]).expect("in view");
        assert_eq!(pick_camera(&scene, &projector, at + vec2(3.0, 2.0)), Some(id));
        assert_eq!(pick_camera(&scene, &projector, at + vec2(200.0, 200.0)), None);
    }

    #[test]
    fn a_cube_seen_straight_on_through_an_orthographic_camera_shows_one_face() {
        let scene = Scene::default();
        let mut object = scene.objects[0].clone();
        object.position = ORIGIN;
        object.rotation = [0.0; 3];
        object.scale = [1.0; 3];
        let surface = Surface::plain([200; 3]);
        let camera = SceneCamera { id: 1, name: String::new(), mode: CameraMode::Orthographic, position: [0.0, 0.0, 50.0], rotation: [0.0; 3], focal_length: 35.0, ortho_size: 6.0 };
        let projector = Projector::for_camera(&camera, rect());
        let faces = faces_with(&object, &surface, &projector, false);
        assert_eq!(faces.len(), 1, "a cube seen straight on from the front shows only its front face");
    }

    #[test]
    fn the_cameras_come_back_with_the_saved_scene_and_an_older_file_has_none() {
        let mut scene = Scene::default();
        let one = scene.add_camera(CameraMode::Perspective).expect("room");
        let two = scene.add_camera(CameraMode::Orthographic).expect("room");
        scene.rename_camera(two, "Top");
        scene.set_camera(two, CameraProps { position: [0.0, 9.0, 0.0], rotation: [-90.0, 0.0, 0.0], focal_length: 80.0, ortho_size: 12.5 });
        scene.set_view_camera(Some(one));
        scene.select_camera(Some(two));
        let text = scene.to_saved().expect("saved");
        let back = Scene::from_saved(&text).expect("read");
        assert_eq!(back.cameras, scene.cameras);
        assert_eq!((back.selected_camera, back.view_camera, back.next_camera_id), (Some(two), Some(one), scene.next_camera_id));
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
        for key in ["cameras", "selected_camera", "next_camera_id", "view_camera"] {
            value.as_object_mut().expect("an object").remove(key);
        }
        let old = Scene::from_saved(&value.to_string()).expect("a Stage 5B file is read");
        assert!(old.cameras.is_empty() && old.selected_camera.is_none() && old.view_camera.is_none() && old.next_camera_id == 1);
    }

    #[test]
    fn a_damaged_camera_list_is_held_within_its_limits_and_the_scene_still_opens() {
        let mut scene = Scene::default();
        let id = scene.add_camera(CameraMode::Perspective).expect("room");
        let text = scene.to_saved().expect("saved");
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
        value["cameras"][0]["focal_length"] = serde_json::json!(9000.0);
        value["cameras"][0]["ortho_size"] = serde_json::json!(-1.0);
        let twin = value["cameras"][0].clone();
        value["cameras"].as_array_mut().expect("cameras").push(twin);
        value["selected_camera"] = serde_json::json!(777);
        value["view_camera"] = serde_json::json!(778);
        value["next_camera_id"] = serde_json::json!(0);
        let back = Scene::from_saved(&value.to_string()).expect("the scene opens");
        assert_eq!(back.cameras.len(), 1, "an id given twice is left out");
        assert_eq!((back.cameras[0].focal_length, back.cameras[0].ortho_size), (FOCAL_MAX, ORTHO_SIZE_MIN));
        assert_eq!((back.selected_camera, back.view_camera), (None, None), "a camera that is not there is dropped");
        assert!(back.next_camera_id > id);
    }

    #[test]
    fn the_cameras_are_kept_in_the_context_and_come_back_in_a_new_session_and_the_actions_run() {
        let first = egui::Context::default();
        apply(&first, Action::AddCamera(CameraMode::Perspective));
        let id = outline(&first).cameras[0].id;
        let props = outline(&first).cameras[0].props();
        apply(&first, Action::EditCamera(id, CameraProps { focal_length: 85.0, ..props }));
        apply(&first, Action::RenameCamera(id, "Close".to_owned()));
        apply(&first, Action::SetCameraMode(id, CameraMode::Orthographic));
        apply(&first, Action::ViewCamera(Some(id)));
        let view = outline(&first);
        assert_eq!((view.cameras[0].name.as_str(), view.cameras[0].focal_length, view.cameras[0].mode, view.view_camera), ("Close", 85.0, CameraMode::Orthographic, Some(id)));
        let saved = first.data_mut(|data| data.get_persisted::<String>(saved_id())).expect("a saved copy is kept");
        let second = egui::Context::default();
        second.data_mut(|data| data.insert_persisted(saved_id(), saved));
        assert_eq!(outline(&second).cameras, view.cameras);
        assert_eq!(outline(&second).view_camera, Some(id), "the view through the camera comes back too");
        apply(&second, Action::ViewCamera(None));
        apply(&second, Action::SelectCamera(Some(id)));
        apply(&second, Action::DeleteCamera(id));
        assert!(outline(&second).cameras.is_empty());
    }

    // ------------------------------------------------------------------------- Stage 5D: shadows and reflections

    /// The default cube standing on a shown ground plane, one light shining straight down (Directional) or from 4 units
    /// above the middle (Point), and shadows on.
    fn shadow_scene(kind: LightKind) -> Scene {
        let mut scene = Scene::default();
        let id = scene.add_light(kind).expect("room");
        let light = scene.lights.iter_mut().find(|light| light.id == id).expect("the light");
        light.rotation = [0.0; 3];
        light.position = [0.0, 4.0, 0.0];
        assert!(scene.set_environment(Environment { shadows: true, ground_visible: true, ..Environment::default() }));
        scene
    }

    /// The smallest and largest X and Z of every point of `shadows`.
    fn footprint(shadows: &[GroundShadow]) -> [f32; 4] {
        let points = shadows.iter().flat_map(|shadow| shadow.points.iter());
        points.fold([f32::MAX, f32::MIN, f32::MAX, f32::MIN], |at, point| [at[0].min(point[0]), at[1].max(point[0]), at[2].min(point[2]), at[3].max(point[2])])
    }

    #[test]
    fn shadows_and_reflections_start_off_and_their_numbers_are_held_in_range() {
        let defaults = Environment::default();
        assert!(!defaults.shadows && !defaults.reflections && defaults.ground_shadows);
        let mut scene = Scene::default();
        assert!(ShadowWorld::of(&scene).is_none(), "no shadows until they are turned on");
        let wanted = Environment { shadows: true, shadow_intensity: 9.0, shadow_softness: -1.0, reflections: true, reflection_intensity: 5.0, ..defaults };
        assert!(scene.set_environment(wanted));
        let held = scene.environment;
        assert_eq!((held.shadow_intensity, held.shadow_softness, held.reflection_intensity), (1.0, 0.0, 1.0));
        assert!(!scene.set_environment(Environment { shadow_intensity: f32::NAN, ..held }), "not a number is refused");
        assert!(!scene.set_environment(Environment { reflection_intensity: f32::INFINITY, ..held }));
        assert!(!scene.set_environment(held), "the same settings are no change");
    }

    #[test]
    fn a_ground_shadow_is_the_object_carried_along_the_light_to_the_ground() {
        // A sun straight down: the cube's top (1 unit up) lands on the ground as it is, half a unit out each way.
        let sun = shadow_scene(LightKind::Directional);
        let [x0, x1, z0, z1] = footprint(&ground_shadows(&sun));
        assert!([x0, x1, z0, z1].iter().zip([-0.5, 0.5, -0.5, 0.5]).all(|(found, wanted)| (found - wanted).abs() < 1e-3), "{x0} {x1} {z0} {z1}");
        // A point light 4 units above the middle: the top (1 unit up) is magnified 4 / (4 - 1) from the light.
        let lamp = shadow_scene(LightKind::Point);
        let [x0, x1, _, z1] = footprint(&ground_shadows(&lamp));
        assert!((x1 - 2.0 / 3.0).abs() < 1e-3 && (x0 + 2.0 / 3.0).abs() < 1e-3 && (z1 - 2.0 / 3.0).abs() < 1e-3, "{x0} {x1} {z1}");
        // A light turned 45 degrees carries the shadow half a unit sideways: the side that faces the light (from the cube's foot
        // to a unit along) and the top (a unit along) together are two units wide, centred half a unit off to one side.
        let mut slanted = shadow_scene(LightKind::Directional);
        slanted.lights[0].rotation = [0.0, 0.0, 45.0];
        let [x0, x1, ..] = footprint(&ground_shadows(&slanted));
        assert!((x1 - x0 - 2.0).abs() < 1e-2 && (((x0 + x1) / 2.0).abs() - 0.5).abs() < 1e-2, "{x0} {x1}");
    }

    #[test]
    fn a_ground_shadow_needs_shadows_the_ground_a_light_that_is_on_and_a_shadow_that_is_not_nothing() {
        let mut scene = shadow_scene(LightKind::Directional);
        let base = scene.environment;
        assert!(!ground_shadows(&scene).is_empty());
        for (name, environment) in [
            ("shadows off", Environment { shadows: false, ..base }),
            ("ground hidden", Environment { ground_visible: false, ..base }),
            ("ground shadows off", Environment { ground_shadows: false, ..base }),
            ("intensity 0", Environment { shadow_intensity: 0.0, ..base }),
        ] {
            scene.environment = environment;
            assert!(ground_shadows(&scene).is_empty(), "{name}");
        }
        scene.environment = base;
        scene.lights[0].visible = false;
        assert!(ground_shadows(&scene).is_empty(), "a light that is off throws no shadow");
        assert!(ShadowWorld::of(&scene).is_none());
        // With no light at all the default sun lights the scene and throws no shadow.
        scene.lights.clear();
        assert!(ground_shadows(&scene).is_empty() && ShadowWorld::of(&scene).is_none());
    }

    #[test]
    fn the_intensity_sets_how_dark_a_ground_shadow_is_and_the_softness_how_wide_its_edge_is() {
        let mut scene = shadow_scene(LightKind::Directional);
        let base = scene.environment;
        let darkest = |scene: &Scene| ground_shadows(scene).iter().map(|shadow| shadow.darkness).fold(0.0_f32, f32::max);
        let widest = |scene: &Scene| ground_shadows(scene).iter().map(|shadow| shadow.blur).fold(0.0_f32, f32::max);
        scene.environment = Environment { shadow_intensity: 1.0, shadow_softness: 0.0, ..base };
        assert!((darkest(&scene) - 1.0).abs() < 1e-4 && widest(&scene) == 0.0, "full and hard");
        scene.environment = Environment { shadow_intensity: 0.5, shadow_softness: 1.0, ..base };
        assert!((darkest(&scene) - 0.5).abs() < 1e-4);
        // The top of the cube is 1 unit up under a sun straight down: 2 * 1 * 0.12 * 1 / 1.
        assert!((widest(&scene) - 0.24).abs() < 1e-3, "{}", widest(&scene));
        // A translucent object throws a lighter shadow.
        let material = scene.create_material();
        scene.set_material(material, MaterialProps { color: [200; 3], metallic: 0.0, roughness: 1.0, opacity: 0.5 });
        scene.assign_material(1, Some(material));
        assert!((darkest(&scene) - 0.25).abs() < 1e-4, "{}", darkest(&scene));
        // Two lights share the intensity by their strength: an equal pair gives each half of it.
        let second = scene.add_light(LightKind::Directional).expect("room");
        scene.lights.iter_mut().find(|light| light.id == second).expect("the light").rotation = [0.0; 3];
        scene.set_material(material, MaterialProps { color: [200; 3], metallic: 0.0, roughness: 1.0, opacity: 1.0 });
        assert!((darkest(&scene) - 0.25).abs() < 1e-4, "{}", darkest(&scene));
    }

    /// The default cube on the ground and a second cube `x` units to the side, 2.5 up, in the light of a sun straight down.
    fn two_cubes(x: f32) -> (Scene, u64) {
        let mut scene = shadow_scene(LightKind::Directional);
        let above = scene.add(Primitive::Cube);
        assert!(scene.set_position(above, [x, 2.5, 0.0]));
        (scene, above)
    }

    #[test]
    fn an_object_in_the_way_puts_a_face_in_shadow_and_one_that_is_not_stays_lit() {
        let (scene, above) = two_cubes(0.0);
        let world = ShadowWorld::of(&scene).expect("shadows are on");
        let light = &scene.lights[0];
        let up = [0.0, 1.0, 0.0];
        // The top of the first cube (y = 1) has the second cube straight above it: full shadow, 1 - 0.6 left.
        let under = world.light_through(light, &[[0.0, 1.0, 0.0]], up, 1);
        assert!((under - 0.4).abs() < 1e-3, "{under}");
        // The same point with the second cube hidden is in the light.
        let mut hidden = scene.clone();
        hidden.set_visible(above, false);
        let world = ShadowWorld::of(&hidden).expect("shadows are on");
        assert!((world.light_through(&hidden.lights[0], &[[0.0, 1.0, 0.0]], up, 1) - 1.0).abs() < 1e-6);
        // A point off to the side is in the light, and the top of the upper cube is not shadowed by that cube itself.
        let world = ShadowWorld::of(&scene).expect("shadows are on");
        assert!((world.light_through(light, &[[3.0, 1.0, 0.0]], up, 1) - 1.0).abs() < 1e-6);
        assert!((world.light_through(light, &[[0.0, 3.0, 0.0]], up, above) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_shadow_edge_across_a_face_darkens_it_by_the_share_it_covers() {
        // The second cube spans X 0.1 to 1.1: of the five points a face this big is tested at (the middle and four at
        // 0.25 from it), the two at X = 0.25 are shadowed and the other three are not.
        let (scene, _) = two_cubes(0.6);
        let world = ShadowWorld::of(&scene).expect("shadows are on");
        let object = scene.object(1).expect("the first cube");
        let top: Vec<V3> = {
            let mesh = mesh_of(object);
            let corners = world_vertices(object, &mesh);
            let ids = mesh.faces.iter().find(|ids| ids.iter().all(|id| (corners[*id][1] - 1.0).abs() < 1e-4)).expect("the top face");
            ids.iter().map(|id| corners[*id]).collect()
        };
        let samples = shadow_points(&top);
        assert_eq!(samples.len(), 5);
        let reaching = world.reaching(&scene.lights[0], &samples, [0.0, 1.0, 0.0], 1);
        assert!((reaching - 0.6).abs() < 1e-3, "{reaching}");
        // The intensity scales it: 1 - 0.6 * (1 - 0.6) is what is left of the light.
        assert!((world.light_through(&scene.lights[0], &samples, [0.0, 1.0, 0.0], 1) - 0.76).abs() < 1e-3);
    }

    #[test]
    fn a_translucent_object_lets_some_light_through_and_a_shadowed_face_is_drawn_darker() {
        let (mut scene, above) = two_cubes(0.0);
        let material = scene.create_material();
        scene.set_material(material, MaterialProps { color: [200; 3], metallic: 0.0, roughness: 1.0, opacity: 0.5 });
        scene.assign_material(above, Some(material));
        let world = ShadowWorld::of(&scene).expect("shadows are on");
        let half = world.light_through(&scene.lights[0], &[[0.0, 1.0, 0.0]], [0.0, 1.0, 0.0], 1);
        // Half the light is stopped: 1 - 0.6 * 0.5.
        assert!((half - 0.7).abs() < 1e-3, "{half}");
        // The faces of the first cube, drawn with and without the shadows, differ on the top and nowhere else gets lighter.
        scene.assign_material(above, None);
        let projector = Projector::new(&scene.camera, rect());
        let object = scene.object(1).expect("the cube").clone();
        let surface = Surface::plain([200; 3]);
        let world = ShadowWorld::of(&scene).expect("shadows are on");
        let lit = faces_lit(&object, &surface, &projector, false, &scene.lights);
        let shaded = faces_shaded(&object, &surface, &projector, false, &scene.lights, Some(&world), None);
        assert_eq!(lit.len(), shaded.len());
        assert!(shaded.iter().zip(&lit).all(|(shadowed, plain)| shadowed.color.r() <= plain.color.r()));
        assert!(shaded.iter().zip(&lit).any(|(shadowed, plain)| shadowed.color.r() < plain.color.r()), "the top face is darker");
    }

    #[test]
    fn a_torus_can_shadow_itself_and_a_convex_solid_cannot() {
        let mut scene = shadow_scene(LightKind::Directional);
        scene.set_visible(1, false);
        let ring = scene.add(Primitive::Torus);
        let world = ShadowWorld::of(&scene).expect("shadows are on");
        assert!(world.occluders.iter().any(|occluder| occluder.id == ring && occluder.concave));
        assert!(world.occluders.iter().all(|occluder| occluder.id == ring || occluder.id == 1 && !occluder.concave));
    }

    #[test]
    fn the_ground_shadows_are_painted_and_a_soft_one_takes_more_passes() {
        fn leaves(shape: &Shape) -> usize {
            match shape {
                Shape::Vec(shapes) => shapes.iter().map(leaves).sum(),
                _ => 1,
            }
        }
        let count = |scene: &Scene| {
            let ctx = egui::Context::default();
            let output = crate::testing::run_ui(&ctx, egui::RawInput::default(), |ui| {
                let projector = Projector::new(&scene.camera, rect());
                draw_ground_shadows(ui.painter(), &projector, scene);
            });
            output.shapes.iter().map(|clipped| leaves(&clipped.shape)).sum::<usize>()
        };
        let mut scene = shadow_scene(LightKind::Directional);
        let base = scene.environment;
        scene.environment = Environment { shadows: false, ..base };
        let none = count(&scene);
        scene.environment = Environment { shadow_softness: 0.0, ..base };
        let hard = count(&scene);
        assert!(hard > none, "a shadow is painted");
        scene.environment = Environment { shadow_softness: 1.0, ..base };
        assert!(count(&scene) > hard, "a soft edge is drawn in more passes");
        scene.environment = Environment { ground_visible: false, ..base };
        assert_eq!(count(&scene), none, "no ground, no ground shadow");
        scene.environment = Environment { ground_shadows: false, ..base };
        assert_eq!(count(&scene), none, "ground shadows off paint nothing");
    }

    #[test]
    fn the_environment_is_seen_in_every_direction_from_its_background_and_its_ground() {
        let solid = Environment::default();
        assert_eq!(environment_color(&solid, [0.0, 1.0, 0.0]), [34.0, 36.0, 40.0]);
        assert_eq!(environment_color(&solid, [0.0, -1.0, 0.0]), [34.0, 36.0, 40.0], "no ground plane: the background all round");
        let gradient = Environment { background: BackgroundMode::Gradient, gradient_top: [200, 100, 0], gradient_bottom: [0, 100, 200], ..solid };
        assert_eq!(environment_color(&gradient, [0.0, 1.0, 0.0]), [200.0, 100.0, 0.0]);
        assert_eq!(environment_color(&gradient, [0.0, -1.0, 0.0]), [0.0, 100.0, 200.0]);
        assert_eq!(environment_color(&gradient, [0.0, 0.0, 1.0]), [100.0, 100.0, 100.0], "the horizon is half way");
        let grounded = Environment { ground_visible: true, ground_color: [10, 20, 30], ..gradient };
        assert_eq!(environment_color(&grounded, [0.0, -1.0, 0.0]), [10.0, 20.0, 30.0]);
        assert_eq!(environment_color(&grounded, [0.0, 1.0, 0.0]), [200.0, 100.0, 0.0], "the sky is unchanged by the ground");
    }

    #[test]
    fn a_smooth_metal_shows_the_environment_and_a_plain_surface_shows_nothing_of_it() {
        let environment = Environment { reflections: true, reflection_intensity: 1.0, background: BackgroundMode::Gradient, gradient_top: [200, 100, 0], gradient_bottom: [0, 100, 200], ..Environment::default() };
        let facing = [0.0, 0.0, 1.0];
        let black = Color32::from_rgb(0, 0, 0);
        // A white mirror seen head on reflects the horizon, (100, 100, 100), with 0.9 of its strength.
        let mirror = Surface { color: [255; 3], metallic: 1.0, roughness: 0.0, opacity: 1.0, texture: None };
        let shown = reflected(black, &mirror, facing, facing, &environment);
        assert!((i32::from(shown.r()) - 90).abs() <= 1 && (i32::from(shown.g()) - 90).abs() <= 1 && (i32::from(shown.b()) - 90).abs() <= 1, "{shown:?}");
        // A rough, non-metallic surface (a plain object, a default material) is not touched.
        let rough = Surface { color: [255; 3], metallic: 0.0, roughness: 1.0, opacity: 1.0, texture: None };
        assert_eq!(reflected(black, &rough, facing, facing, &environment), black);
        assert_eq!(reflected(black, &Surface::plain([9, 9, 9]), facing, facing, &environment), black);
        // Intensity 0 reflects nothing; more intensity reflects more.
        assert_eq!(reflected(black, &mirror, facing, facing, &Environment { reflection_intensity: 0.0, ..environment }), black);
        let half = reflected(black, &mirror, facing, facing, &Environment { reflection_intensity: 0.5, ..environment });
        assert!(half.r() < shown.r() && half.r() > 0);
        // A metal's colour tints what it reflects: a red metal takes the green and blue out of the grey horizon.
        let red = Surface { color: [255, 0, 0], ..mirror };
        let tinted = reflected(black, &red, facing, facing, &environment);
        assert!(tinted.r() > 0 && tinted.g() == 0 && tinted.b() == 0, "{tinted:?}");
        // Roughness blurs the reflection towards the average of the environment.
        let up = normalized([0.0, 1.0, 1.0]);
        let sharp = reflected(black, &mirror, facing, up, &environment);
        let blurred = reflected(black, &Surface { roughness: 0.9, ..mirror }, facing, up, &environment);
        assert_ne!(sharp, blurred);
        // The alpha of a translucent face is kept.
        let glass = Color32::from_rgba_unmultiplied(0, 0, 0, 100);
        assert_eq!(reflected(glass, &mirror, facing, facing, &environment).a(), 100);
    }

    #[test]
    fn shadow_switches_are_steps_of_undo_and_redo_and_turn_a_shadow_off() {
        let (mut scene, above) = two_cubes(0.0);
        let light = scene.lights[0].id;
        assert!(ShadowWorld::of(&scene).is_some());
        // The upper cube stops throwing: the first cube's top is lit again.
        assert!(scene.set_shadow_flag(FlagTarget::ObjectCasts(above), false));
        let world = ShadowWorld::of(&scene).expect("the light still casts");
        assert!((world.light_through(&scene.lights[0], &[[0.0, 1.0, 0.0]], [0.0, 1.0, 0.0], 1) - 1.0).abs() < 1e-6);
        assert!(scene.undo());
        assert!(scene.object(above).is_some_and(|object| object.casts_shadow));
        assert!(scene.redo());
        assert!(scene.object(above).is_some_and(|object| !object.casts_shadow));
        // A light that does not cast leaves no shadow world at all.
        assert!(scene.set_shadow_flag(FlagTarget::LightCasts(light), false));
        assert!(ShadowWorld::of(&scene).is_none() && ground_shadows(&scene).is_empty());
        assert!(!scene.set_shadow_flag(FlagTarget::LightCasts(light), false), "no change is no step");
    }

    #[test]
    fn the_default_sun_casts_shadows_only_when_it_is_set_to_and_the_scene_has_no_lights() {
        let mut scene = Scene::default();
        let above = scene.add(Primitive::Cube);
        assert!(scene.set_position(above, [0.0, 2.5, 0.0]));
        assert!(scene.set_environment(Environment { shadows: true, ground_visible: true, ..Environment::default() }));
        assert!(ShadowWorld::of(&scene).is_none());
        assert!(scene.set_environment(Environment { sun_shadows: true, ..scene.environment }));
        assert!(ShadowWorld::of(&scene).is_some());
        assert!(!ground_shadows(&scene).is_empty(), "the sun throws a shadow on the ground");
        scene.add_light(LightKind::Directional);
        scene.lights[0].casts_shadow = false;
        assert!(ShadowWorld::of(&scene).is_none(), "with a light the sun is gone");
    }

    #[test]
    fn environment_changes_are_steps_and_one_drag_is_one_step() {
        let mut scene = Scene::default();
        let before = scene.environment;
        assert!(scene.set_environment(Environment { shadow_intensity: 0.7, ..before }));
        assert!(scene.set_environment(Environment { shadow_intensity: 0.8, ..before }));
        scene.end_material_run();
        assert!(scene.set_environment(Environment { reflections: true, ..scene.environment }));
        assert!(scene.undo());
        assert!((scene.environment.shadow_intensity - 0.8).abs() < 1e-6 && !scene.environment.reflections);
        assert!(scene.undo());
        assert_eq!(scene.environment, before);
        assert!(scene.redo());
        assert!((scene.environment.shadow_intensity - 0.8).abs() < 1e-6);
    }

    #[test]
    fn a_reflective_surface_shows_another_object_in_its_mirror_direction() {
        let mut scene = Scene::default();
        let red = scene.add(Primitive::Cube);
        assert!(scene.set_position(red, [0.0, 3.0, 0.0]));
        let mirrors = mirrors_of(&scene);
        // From the top of the first cube straight up the second cube is met; sideways nothing is.
        assert!(mirror_hit(&mirrors, [0.0, 1.0, 0.0], [0.0, 1.0, 0.0], 1).is_some());
        assert!(mirror_hit(&mirrors, [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], 1).is_none());
    }

    /// Measures what shadows cost: run it with `cargo test -p <this crate> shadow_cost -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn shadow_cost_is_measured() {
        let mut scene = Scene::default();
        for index in 0..12 {
            let id = scene.add(Primitive::Cube);
            scene.set_position(id, [(index % 4) as f32 * 1.6 - 2.4, 0.5 + (index / 4) as f32 * 1.2, (index / 4) as f32 * 1.5 - 1.5]);
        }
        for kind in [LightKind::Directional, LightKind::Point, LightKind::Spot] {
            scene.add_light(kind);
        }
        scene.set_environment(Environment { shadows: true, ground_visible: true, shadow_softness: 0.5, reflections: true, ..Environment::default() });
        let projector = Projector::new(&scene.camera, rect());
        let start = std::time::Instant::now();
        let world = ShadowWorld::of(&scene);
        let built = start.elapsed();
        let mirrors = mirrors_of(&scene);
        let start = std::time::Instant::now();
        let mut count = 0;
        for object in &scene.objects {
            count += faces_shaded_parts(object, &scene.surfaces_of(object), &projector, false, &scene.lights, world.as_ref(), Some(&scene.environment), &mirrors, true).len();
        }
        let shaded = start.elapsed();
        let start = std::time::Instant::now();
        let ground = ground_shadows(&scene).len();
        let grounded = start.elapsed();
        println!("{} objects, {} lights: world {built:?}, {count} faces shaded in {shaded:?}, {ground} ground shadows in {grounded:?}", scene.objects.len(), scene.lights.len());
        assert!(shaded.as_secs_f32() < 5.0, "drawing the scene with shadows should stay interactive");
    }

    #[test]
    fn reflections_change_the_faces_of_a_metal_when_on_and_leave_every_other_face_as_it_was() {
        let scene = Scene::default();
        let projector = Projector::new(&scene.camera, rect());
        let object = scene.objects[0].clone();
        let environment = Environment { reflections: true, reflection_intensity: 1.0, ..Environment::default() };
        let colors = |surface: &Surface, reflections: Option<&Environment>| -> Vec<Color32> { faces_shaded(&object, surface, &projector, false, &[], None, reflections).iter().map(|face| face.color).collect() };
        let metal = Surface { color: [220, 180, 60], metallic: 1.0, roughness: 0.1, opacity: 1.0, texture: None };
        assert_ne!(colors(&metal, None), colors(&metal, Some(&environment)), "a metal reflects");
        assert_eq!(colors(&metal, None), colors(&metal, Some(&Environment { reflection_intensity: 0.0, ..environment })));
        let plain = Surface::plain([200; 3]);
        assert_eq!(colors(&plain, None), colors(&plain, Some(&environment)), "a plain surface is as it was");
        // A surface with an image on it is left alone (its colour tints the image).
        let image = Surface { texture: Some(TexRef { id: 1, scale: [1.0; 2], offset: [0.0; 2], rotation: 0.0 }), ..metal };
        assert_eq!(colors(&image, None), colors(&image, Some(&environment)));
    }

    #[test]
    fn the_shadow_and_reflection_settings_are_kept_in_the_context_and_come_back_in_a_new_session() {
        let first = egui::Context::default();
        let wanted = Environment { shadows: true, shadow_intensity: 0.35, shadow_softness: 0.9, ground_shadows: false, reflections: true, reflection_intensity: 0.2, ..Environment::default() };
        apply(&first, Action::EditEnvironment(wanted));
        assert_eq!(outline(&first).environment, wanted);
        let saved = first.data_mut(|data| data.get_persisted::<String>(saved_id())).expect("a saved copy is kept");
        let second = egui::Context::default();
        second.data_mut(|data| data.insert_persisted(saved_id(), saved));
        assert_eq!(outline(&second).environment, wanted);
    }

    #[test]
    fn the_camera_view_and_the_preview_draw_the_shadows_without_trouble() {
        let mut scene = shadow_scene(LightKind::Directional);
        let id = scene.add_camera(CameraMode::Perspective).expect("room");
        let camera = scene.camera(id).expect("the camera").clone();
        let frame = camera_frame(rect());
        let count = |scene: &Scene| {
            let ctx = egui::Context::default();
            let output = crate::testing::run_ui(&ctx, egui::RawInput::default(), |ui| {
                draw_through_camera(ui.painter(), frame, scene, &camera, &HashMap::new());
            });
            output.shapes.len()
        };
        let with = count(&scene);
        let base = scene.environment;
        scene.environment = Environment { shadows: false, ..base };
        assert!(with >= count(&scene), "the camera view draws the same shadows as the scene view");
    }

    // ------------------------------------------------------------------------- 3D text (Stage 6A)

    fn text_props(text: &str) -> TextProps {
        TextProps { text: text.to_owned(), ..TextProps::default() }
    }

    #[test]
    fn adding_text_makes_a_text_object_with_default_settings_and_no_other_shape_has_any() {
        let mut scene = Scene::default();
        assert!(scene.objects[0].text.is_none());
        let id = scene.add(Primitive::Text);
        let object = scene.object(id).expect("the text");
        assert_eq!(object.primitive, Primitive::Text);
        assert_eq!(object.name, "Text");
        assert_eq!(object.text, Some(TextProps::default()));
        assert_eq!(scene.selected, Some(id), "it is selected as every new object is");
        assert!(Primitive::ALL.contains(&Primitive::Text), "so the Add Object menu lists it");
    }

    #[test]
    fn set_text_edits_the_text_and_joins_typing_into_one_step_of_undo() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        assert!(scene.set_text(id, text_props("A")));
        assert!(scene.set_text(id, text_props("AB")));
        assert!(scene.set_text(id, TextProps { font: "Inter".to_owned(), size: 1.5, align: TextAlign::Right, ..text_props("AB") }));
        assert!(!scene.set_text(id, TextProps { font: "Inter".to_owned(), size: 1.5, align: TextAlign::Right, ..text_props("AB") }), "no change, no step");
        let object = scene.object(id).expect("the text");
        assert_eq!(object.text.as_ref().map(|text| (text.text.as_str(), text.font.as_str(), text.size, text.align)), Some(("AB", "Inter", 1.5, TextAlign::Right)));
        assert!(scene.undo());
        assert_eq!(scene.object(id).and_then(|object| object.text.clone()), Some(TextProps::default()), "one step took back the whole run");
        assert!(scene.redo());
        assert_eq!(scene.object(id).and_then(|object| object.text.as_ref().map(|text| text.text.clone())), Some("AB".to_owned()));
    }

    #[test]
    fn set_text_refuses_bad_values_and_other_shapes_and_holds_the_limits() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        assert!(!scene.set_text(id, TextProps { size: f32::NAN, ..text_props("x") }));
        assert!(!scene.set_text(1, text_props("x")), "the cube is not text");
        assert!(!scene.set_text(99, text_props("x")), "no such object");
        assert!(scene.set_text(id, TextProps { size: 1.0e9, ..text_props("x") }));
        assert_eq!(scene.object(id).and_then(|object| object.text.as_ref().map(|text| text.size)), Some(TEXT_SIZE_MAX));
        assert!(scene.set_text(id, TextProps { size: 0.0, ..text_props("x") }));
        assert_eq!(scene.object(id).and_then(|object| object.text.as_ref().map(|text| text.size)), Some(TEXT_SIZE_MIN));
        assert!(scene.set_text(id, text_props(&"a".repeat(TEXT_LIMIT + 50))));
        assert_eq!(scene.object(id).and_then(|object| object.text.as_ref().map(|text| text.text.chars().count())), Some(TEXT_LIMIT));
        assert!(scene.set_text(id, text_props("a\u{7}b\nc")));
        assert_eq!(scene.object(id).and_then(|object| object.text.as_ref().map(|text| text.text.clone())), Some("ab\nc".to_owned()), "controls other than the newline are dropped");
    }

    #[test]
    fn text_is_moved_turned_scaled_and_given_a_material_like_any_object() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        assert!(scene.set_position(id, [1.0, 2.0, 3.0]));
        assert!(scene.set_rotation(id, [10.0, 20.0, 30.0]));
        assert!(scene.set_scale(id, [2.0, 2.0, 2.0]));
        let material = scene.create_material();
        assert!(scene.assign_material(id, Some(material)));
        let object = scene.object(id).expect("the text");
        assert_eq!((object.position, object.rotation, object.scale, object.material), ([1.0, 2.0, 3.0], [10.0, 20.0, 30.0], [2.0; 3], Some(material)));
        assert!(object.text.is_some(), "and its settings stay");
    }

    #[test]
    fn text_survives_saving_and_loading() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        assert!(scene.set_text(id, TextProps { font: "Inter".to_owned(), size: 0.8, align: TextAlign::Left, ..text_props("Hello\nWorld") }));
        assert!(scene.set_position(id, [4.0, 0.5, -1.0]));
        let saved = scene.to_saved().expect("saved");
        let loaded = Scene::from_saved(&saved).expect("read");
        let object = loaded.object(id).expect("the text came back");
        assert_eq!(object.primitive, Primitive::Text);
        assert_eq!(object.text, Some(TextProps { text: "Hello\nWorld".to_owned(), font: "Inter".to_owned(), size: 0.8, align: TextAlign::Left, ..TextProps::default() }));
        assert_eq!(object.position, [4.0, 0.5, -1.0]);
        assert!(loaded.objects[0].text.is_none(), "the cube has none");
    }

    #[test]
    fn a_scene_saved_without_text_settings_still_loads_and_a_text_without_settings_gets_the_defaults() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        scene.objects.iter_mut().find(|object| object.id == id).expect("the text").text = None;
        let loaded = Scene::from_saved(&scene.to_saved().expect("saved")).expect("read");
        assert_eq!(loaded.object(id).and_then(|object| object.text.clone()), Some(TextProps::default()));
        // Damaged settings (a size that is not a number) refuse the scene, as a bad transform does.
        let mut with_text = Scene::default();
        with_text.add(Primitive::Text);
        let saved = with_text.to_saved().expect("saved");
        let damaged = saved.replace("\"size\":0.5", "\"size\":null");
        assert_ne!(saved, damaged, "the size is in the saved text");
        assert!(Scene::from_saved(&damaged).is_none());
    }

    #[test]
    fn text_is_drawn_and_picked_and_a_deleted_text_takes_its_steps_with_it() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        let object = scene.object(id).expect("the text").clone();
        let projector = Projector::new(&Camera::default(), rect());
        let shown = faces(&object, &projector, false);
        assert!(!shown.is_empty(), "the letters have faces");
        assert!(shown.iter().all(|face| face.cell), "drawn without seams between the triangles");
        assert!(shown.iter().any(|face| !face.border.is_empty()), "with the letters' own edges outlined");
        assert!(scene.set_text(id, text_props("Q")));
        assert!(scene.remove(id));
        assert!(scene.undo.iter().all(|change| !change.is_about_object(id)));
    }

    #[test]
    fn extrusion_depth_is_held_in_range_saved_undone_and_makes_a_solid() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        assert!(scene.set_text(id, TextProps { depth: 1.0e9, ..text_props("Hi") }));
        assert_eq!(scene.object(id).and_then(|object| object.text.as_ref().map(|text| text.depth)), Some(TEXT_DEPTH_MAX));
        assert!(scene.set_text(id, TextProps { depth: 0.4, ..text_props("Hi") }));
        let object = scene.object(id).expect("the text").clone();
        let mesh = mesh_of(&object);
        assert!(!mesh.double_sided, "an extruded text is a closed solid");
        assert!(mesh.faces.iter().any(|face| face.len() == 4), "it has side faces");
        let loaded = Scene::from_saved(&scene.to_saved().expect("saves")).expect("loads");
        assert_eq!(loaded.object(id).and_then(|object| object.text.as_ref().map(|text| text.depth)), Some(0.4));
        assert!(!scene.set_text(id, TextProps { depth: f32::NAN, ..text_props("Hi") }));
        assert!(scene.undo());
        assert_eq!(scene.object(id).and_then(|object| object.text.as_ref().map(|text| text.depth)), Some(0.0), "the run of edits is one step");
    }

    #[test]
    fn bevel_settings_are_held_in_range_saved_undone_and_older_scenes_load_without_one() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        let bevelled = TextProps { depth: 1.0, bevel_depth: 1.0e9, bevel_width: 1.0e9, bevel_segments: 999, ..text_props("Hi") };
        assert!(scene.set_text(id, bevelled));
        let held = scene.object(id).and_then(|object| object.text.clone()).expect("the text");
        assert_eq!((held.bevel_depth, held.bevel_width, held.bevel_segments), (TEXT_BEVEL_DEPTH_MAX, TEXT_BEVEL_WIDTH_MAX, TEXT_BEVEL_SEGMENTS_MAX));
        assert!(!scene.set_text(id, TextProps { bevel_width: f32::NAN, ..held.clone() }));
        assert!(!scene.set_text(id, TextProps { bevel_depth: f32::INFINITY, ..held.clone() }));
        assert!(scene.set_text(id, TextProps { bevel_segments: 0, ..held.clone() }));
        assert_eq!(scene.object(id).and_then(|object| object.text.as_ref().map(|text| text.bevel_segments)), Some(TEXT_BEVEL_SEGMENTS_MIN));
        let loaded = Scene::from_saved(&scene.to_saved().expect("saves")).expect("loads");
        assert_eq!(loaded.object(id).and_then(|object| object.text.clone()), scene.object(id).and_then(|object| object.text.clone()));
        assert!(scene.undo());
        assert_eq!(scene.object(id).and_then(|object| object.text.as_ref().map(|text| text.bevel_depth)), Some(0.0), "the run of edits is one step");
        // A text saved before Stage 6C has no bevel fields: it loads with no bevel.
        let old: TextProps = serde_json::from_str(r#"{"text":"Hi","depth":0.4}"#).expect("reads");
        assert_eq!(old.bevel_depth, 0.0);
    }

    #[test]
    fn a_bevelled_text_is_a_closed_solid_that_keeps_its_depth() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        assert!(scene.set_text(id, TextProps { depth: 0.6, bevel_depth: 0.1, bevel_width: 0.02, bevel_segments: 3, ..text_props("Hi") }));
        let mesh = mesh_of(scene.object(id).expect("the text"));
        assert!(!mesh.double_sided);
        let (low, high) = mesh.vertices.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v[2]), high.max(v[2])));
        assert!((high - 0.3).abs() < 1e-4 && (low + 0.3).abs() < 1e-4, "z runs {low} to {high}");
        let plain = TextProps { bevel_depth: 0.0, ..scene.object(id).and_then(|object| object.text.clone()).expect("props") };
        assert!(scene.set_text(id, plain));
        let sharp = mesh_of(scene.object(id).expect("the text"));
        assert!(mesh.faces.len() > sharp.faces.len(), "the bevel adds faces");
    }

    #[test]
    fn the_new_text_settings_are_held_in_range_and_saved() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        assert!(scene.set_text(id, TextProps { line_height: 99.0, tracking: -9999.0, bold: true, italic: true, align: TextAlign::Justify, ..text_props("a b") }));
        let props = scene.object(id).and_then(|object| object.text.clone()).expect("the text");
        assert_eq!((props.line_height, props.tracking), (TEXT_LINE_HEIGHT_MAX, TEXT_TRACKING_MIN));
        let loaded = Scene::from_saved(&scene.to_saved().expect("saves")).expect("loads");
        assert_eq!(loaded.object(id).and_then(|object| object.text.clone()), Some(props));
        assert!(!scene.set_text(id, TextProps { tracking: f32::NAN, ..text_props("x") }));
    }

    // ------------------------------------------------------------------------- 3D text materials (Stage 6D)

    fn two_materials(scene: &mut Scene) -> (u64, u64) {
        let plain = scene.create_material();
        let gold = scene.create_material();
        assert!(scene.set_material(gold, MaterialProps { color: [220, 180, 60], metallic: 1.0, roughness: 0.2, opacity: 1.0 }));
        (plain, gold)
    }

    #[test]
    fn each_part_of_a_text_can_have_its_own_material_and_none_follows_the_object() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        let (plain, gold) = two_materials(&mut scene);
        assert!(scene.assign_material(id, Some(plain)));
        let object = scene.object(id).expect("the text").clone();
        let all_plain = scene.surfaces_of(&object);
        assert!(all_plain.iter().all(|surface| *surface == all_plain[0]), "no part material: every part has the object's");
        assert!(scene.set_text(id, TextProps { front_material: Some(gold), bevel_material: Some(gold), ..text_props("Hi") }));
        let object = scene.object(id).expect("the text").clone();
        let surfaces = scene.surfaces_of(&object);
        let gold_surface = scene.material(gold).expect("gold").surface();
        assert_eq!(surfaces[PART_FRONT], gold_surface);
        assert_eq!(surfaces[PART_BEVEL], gold_surface);
        assert_eq!(surfaces[PART_BACK], all_plain[PART_BACK], "the back keeps the object's material");
        assert_eq!(surfaces[PART_SIDE], all_plain[PART_SIDE]);
        // Another shape is never split into parts.
        let cube = scene.surfaces_of(&scene.objects[0]);
        assert!(cube.iter().all(|surface| *surface == cube[0]));
    }

    #[test]
    fn part_materials_are_a_step_of_undo_and_redo_and_are_saved() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        let (plain, gold) = two_materials(&mut scene);
        assert!(scene.set_text(id, TextProps { depth: 0.4, side_material: Some(plain), ..text_props("Hi") }));
        scene.end_material_run();
        assert!(scene.set_text(id, TextProps { depth: 0.4, side_material: Some(plain), back_material: Some(gold), ..text_props("Hi") }));
        let loaded = Scene::from_saved(&scene.to_saved().expect("saves")).expect("loads");
        assert_eq!(loaded.object(id).and_then(|object| object.text.clone()), scene.object(id).and_then(|object| object.text.clone()));
        assert!(scene.undo());
        let after_undo = scene.object(id).and_then(|object| object.text.clone()).expect("the text");
        assert_eq!((after_undo.side_material, after_undo.back_material), (Some(plain), None));
        assert!(scene.redo());
        assert_eq!(scene.object(id).and_then(|object| object.text.as_ref().map(|text| text.back_material)), Some(Some(gold)));
    }

    #[test]
    fn a_part_material_that_does_not_exist_is_dropped_and_deleting_one_falls_back_until_undone() {
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        let (_, gold) = two_materials(&mut scene);
        assert!(scene.set_text(id, TextProps { front_material: Some(999), ..text_props("Hi") }));
        assert_eq!(scene.object(id).and_then(|object| object.text.as_ref().map(|text| text.front_material)), Some(None), "an unknown id is dropped");
        scene.end_material_run();
        assert!(scene.set_text(id, TextProps { front_material: Some(gold), ..text_props("Hi") }));
        scene.end_material_run();
        assert!(scene.delete_material(gold));
        let object = scene.object(id).expect("the text").clone();
        assert_eq!(scene.surfaces_of(&object)[PART_FRONT], scene.surface_of(&object), "a deleted material: the part follows the object");
        assert!(scene.undo());
        let object = scene.object(id).expect("the text").clone();
        assert_eq!(scene.surfaces_of(&object)[PART_FRONT], scene.material(gold).expect("back again").surface());
        // A scene file that names a material it does not have loses only that assignment.
        let mut damaged = scene.to_saved().expect("saves");
        damaged = damaged.replace(&format!("\"front_material\":{gold}"), "\"front_material\":424242");
        let loaded = Scene::from_saved(&damaged).expect("loads");
        assert_eq!(loaded.object(id).and_then(|object| object.text.as_ref().map(|text| text.front_material)), Some(None));
    }

    #[test]
    fn a_text_saved_before_part_materials_loads_with_none_and_the_most_opaque_part_throws_the_shadow() {
        let old: TextProps = serde_json::from_str(r#"{"text":"Hi","depth":0.4,"bevel_depth":0.05}"#).expect("reads");
        assert_eq!((old.front_material, old.back_material, old.side_material, old.bevel_material), (None, None, None, None));
        let mut scene = Scene::default();
        let id = scene.add(Primitive::Text);
        let (plain, gold) = two_materials(&mut scene);
        assert!(scene.set_material(plain, MaterialProps { color: [200; 3], metallic: 0.0, roughness: 0.5, opacity: 0.2 }));
        assert!(scene.assign_material(id, Some(plain)));
        let object = scene.object(id).expect("the text").clone();
        assert!((scene.shadow_opacity(&object) - 0.2).abs() < 1e-6);
        assert!(scene.set_text(id, TextProps { front_material: Some(gold), ..text_props("Hi") }));
        let object = scene.object(id).expect("the text").clone();
        assert!((scene.shadow_opacity(&object) - 1.0).abs() < 1e-6, "a solid front stops the light");
    }

    #[test]
    fn recasing_changes_the_letters_and_leaves_the_tags() {
        let props = text_props("hello <b>wORLD</b> now");
        assert_eq!(props.recased(TextCase::Upper), "HELLO <b>WORLD</b> NOW");
        assert_eq!(props.recased(TextCase::Lower), "hello <b>world</b> now");
        assert_eq!(props.recased(TextCase::Title), "Hello <b>World</b> Now");
    }
}
