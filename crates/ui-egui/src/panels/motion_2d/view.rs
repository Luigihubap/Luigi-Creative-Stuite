//! What the Motion screen reads from its backend: plain data, the same on native and web builds.

#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

/// What a layer is (colours its swatch and bar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Footage,
    Comp,
    Solid,
    Text,
    Shape,
    Null,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct LayerView {
    pub name: String,
    pub kind: Kind,
    /// Visible span in composition seconds.
    pub in_seconds: f64,
    pub out_seconds: f64,
    pub id: u64,
    pub video: bool,
    pub audio: bool,
    pub solo: bool,
    pub locked: bool,
    pub preserve_transparency: bool,
    pub selected: bool,
    pub blend_mode: String,
    pub parent: Option<u64>,
    pub matte: Option<(u64, String)>,
    pub props: Vec<PropView>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct KeyView {
    pub seconds: f64,
    pub eased: bool,
    pub hold: bool,
    pub selected: bool,
}

/// One transform property row. `value` is the value at the current time.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PropView {
    pub label: &'static str,
    pub path: &'static str,
    pub value: Vec<f64>,
    pub keys: Vec<KeyView>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Add {
    Solid,
    Shape,
    Text,
}

/// What the screen asks the engine to do. Times are composition seconds.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Action {
    SetTime(f64),
    Add(Add),
    Select { layer: u64, toggle: bool },
    Switch { layer: u64, name: &'static str, on: bool },
    Blend { layer: u64, mode: &'static str },
    Parent { layer: u64, parent: Option<u64> },
    Matte { layer: u64, matte: Option<(u64, &'static str)> },
    Set { layer: u64, path: &'static str, value: Vec<f64>, merge: String },
    Stopwatch { layer: u64, path: &'static str },
    ToggleKey { layer: u64, path: &'static str },
    SelectKey { layer: u64, path: &'static str, seconds: f64, toggle: bool },
    MoveKey { layer: u64, path: &'static str, from: f64, to: f64 },
    Ease(&'static str),
    Effect(&'static str),
    Delete,
    Undo,
    Redo,
}

/// The active composition.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CompView {
    pub id: u64,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub start_code: String,
    pub duration_code: String,
    pub duration_seconds: f64,
    /// The current time (the playhead), in composition seconds.
    pub time_seconds: f64,
    /// Top of the stack first.
    pub layers: Vec<LayerView>,
}

impl CompView {
    /// `30 fps`, `29.97 fps`.
    pub(super) fn fps_text(&self) -> String {
        let rounded = (self.fps * 100.0).round() / 100.0;
        if (rounded - rounded.round()).abs() < f64::EPSILON { format!("{} fps", rounded as u32) } else { format!("{rounded} fps") }
    }
}

/// Everything the screen draws for one frame of the UI.
#[derive(Clone, Debug, Default)]
pub(super) struct Snapshot {
    /// Every composition: id and name.
    pub comps: Vec<(u64, String)>,
    pub active: Option<CompView>,
}

/// The last thing that went wrong (a refused selection, a render that failed) and how long the last render took.
#[derive(Clone, Debug, Default)]
pub(super) struct Status {
    pub error: Option<String>,
    pub render_ms: Option<f64>,
}

/// The New Composition dialog's settings, already parsed.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Spec {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// `hh:mm:ss:ff`.
    pub start: String,
    pub duration_frames: u32,
    /// Red, green, blue.
    pub background: [u8; 3],
}
