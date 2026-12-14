//! The Motion screen's engine on the web build: there is none. The EffectCraft engine is native only, so the screen
//! stays the empty interface and New Composition is disabled.

use super::view::{Action, Snapshot, Spec, Status};

pub(super) fn available() -> bool {
    false
}

pub(super) fn snapshot() -> Snapshot {
    Snapshot::default()
}

pub(super) fn status() -> Status {
    Status::default()
}

pub(super) fn create(_spec: &Spec) -> Result<(), String> {
    Err("2D Motion's engine is not part of the web build.".to_owned())
}

pub(super) fn select(_id: u64) {}

pub(super) fn frame(_ctx: &egui::Context, _comp: u64, _max_side: u32) -> Option<(egui::TextureId, [u32; 2])> {
    None
}

pub(super) fn apply(_action: &Action) {}

pub(super) fn effects() -> Vec<(&'static str, &'static str, &'static str)> {
    Vec::new()
}
