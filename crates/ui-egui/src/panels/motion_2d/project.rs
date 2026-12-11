//! The bridge from the 2D Motion screen to the real `motion2d` project model (`luigi_motion2d::project`).
//!
//! Create Comp makes a real composition item in a real [`Project`]: its name is the item's name and its width, height,
//! frame rate (an exact rational), start time (`display_start`), duration (in engine ticks) and background colour are the
//! [`Comp`]'s own fields. The composition is created empty (`Comp::layers` has no layer), with the engine's defaults for
//! everything the dialog does not ask for, so layers, keyframes and saving (`Project::to_json`) can be added to the same
//! data later. The screen only reads the composition back from the project; it keeps no copy of it.

use std::sync::Arc;

use egui::Color32;
use luigi_motion2d::color::Label;
use luigi_motion2d::project::{Comp, ItemId, ItemKind, Project};
use luigi_motion2d::time::{FrameRate, Tick, format_timecode_frames};

/// What the New Composition dialog asks for, already checked.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CompSpec {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Whole frames per second.
    pub fps: u32,
    /// Start time and duration in frames.
    pub start_frames: u32,
    pub duration_frames: u32,
    /// Background colour as sRGB bytes.
    pub background: [u8; 3],
}

/// Adds the composition to `project` as a project item at the top level and returns its id.
pub(super) fn create(project: &mut Project, spec: &CompSpec) -> Result<ItemId, String> {
    if spec.fps == 0 || spec.duration_frames == 0 {
        return Err("A composition needs a frame rate and a duration.".to_owned());
    }
    let rate = FrameRate::new(i64::from(spec.fps), 1);
    let mut comp = Comp::new(spec.width, spec.height, rate, rate.tick_of(i64::from(spec.duration_frames)));
    comp.display_start = rate.tick_of(i64::from(spec.start_frames));
    comp.background = spec.background.map(|c| f32::from(c) / 255.0);
    let id = project.add_item(&spec.name, Label::Sandstone, None, ItemKind::Comp(Arc::new(comp)));
    // The engine brings sizes and rates within its limits when it adds an item; what it kept must be what was asked for.
    match read(project, id) {
        Some(view) if view.matches(spec) => Ok(id),
        _ => {
            project.items.remove(&id);
            Err("The engine could not store a composition with these settings.".to_owned())
        }
    }
}

/// A composition as the screen shows it, read from the project.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CompView {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rate: FrameRate,
    pub start_frames: i64,
    pub duration_frames: i64,
    pub background: Color32,
    pub layers: usize,
}

impl CompView {
    fn matches(&self, spec: &CompSpec) -> bool {
        self.name == spec.name
            && (self.width, self.height) == (spec.width, spec.height)
            && self.rate == FrameRate::new(i64::from(spec.fps), 1)
            && self.start_frames == i64::from(spec.start_frames)
            && self.duration_frames == i64::from(spec.duration_frames)
    }

    /// The frame rate as text: `60` for 60 fps, `29.97` for 30000/1001.
    pub fn fps_text(&self) -> String {
        let fps = self.rate.as_f64();
        if (fps - fps.round()).abs() < 1e-9 { format!("{fps:.0}") } else { format!("{fps:.2}") }
    }

    /// A frame count as `hh:mm:ss:ff` at this composition's rate.
    pub fn timecode(&self, frame: i64) -> String {
        format_timecode_frames(frame, self.rate, false)
    }

    /// Frames per timecode second (the rate rounded up).
    pub fn timecode_base(&self) -> u32 {
        u32::try_from(self.rate.timecode_base()).unwrap_or(1).max(1)
    }
}

/// The composition `id` of `project`, if it is one.
pub(super) fn read(project: &Project, id: ItemId) -> Option<CompView> {
    let item = project.item(id)?;
    let comp = item.as_comp()?;
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(CompView {
        name: item.name.clone(),
        width: comp.width,
        height: comp.height,
        rate: comp.frame_rate,
        start_frames: comp.frame_rate.frame_at(comp.display_start),
        duration_frames: comp.frame_rate.frame_at(comp.duration),
        background: Color32::from_rgb(byte(comp.background[0]), byte(comp.background[1]), byte(comp.background[2])),
        layers: comp.layers.iter().count(),
    })
}

/// How many compositions the project holds.
pub(super) fn comp_count(project: &Project) -> usize {
    project.comps().count()
}

/// Ticks per frame check used by tests and by later stages: the duration of `frames` frames at `rate`.
#[allow(dead_code)]
pub(super) fn frames_to_ticks(rate: FrameRate, frames: i64) -> Tick {
    rate.tick_of(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> CompSpec {
        CompSpec { name: "2D_Motion_01".to_owned(), width: 1920, height: 1080, fps: 60, start_frames: 0, duration_frames: 600, background: [255, 255, 255] }
    }

    #[test]
    fn create_stores_a_real_composition_item() {
        let mut project = Project::default();
        let id = create(&mut project, &spec()).unwrap();
        assert_eq!(comp_count(&project), 1);
        let item = project.item(id).unwrap();
        assert_eq!(item.name, "2D_Motion_01");
        let comp = project.comp(id).unwrap();
        assert_eq!((comp.width, comp.height), (1920, 1080));
        assert_eq!(comp.frame_rate, FrameRate::FPS_60);
        assert_eq!(comp.duration, FrameRate::FPS_60.tick_of(600));
        assert_eq!(comp.duration.seconds(), 10.0);
        assert_eq!(comp.display_start, Tick::ZERO);
        assert_eq!(comp.background, [1.0, 1.0, 1.0]);
        assert_eq!(comp.work_area, (Tick::ZERO, comp.duration));
    }

    #[test]
    fn a_new_composition_has_no_layers() {
        let mut project = Project::default();
        let id = create(&mut project, &spec()).unwrap();
        assert_eq!(project.comp(id).unwrap().layers.iter().count(), 0);
        assert_eq!(read(&project, id).unwrap().layers, 0);
    }

    #[test]
    fn start_time_and_other_settings_are_kept() {
        let mut project = Project::default();
        let s = CompSpec { name: "Vertical".to_owned(), width: 1080, height: 1920, fps: 30, start_frames: 45, duration_frames: 90, background: [10, 20, 30], ..spec() };
        let id = create(&mut project, &s).unwrap();
        let view = read(&project, id).unwrap();
        assert_eq!((view.name.as_str(), view.width, view.height, view.start_frames, view.duration_frames), ("Vertical", 1080, 1920, 45, 90));
        assert_eq!(view.rate, FrameRate::FPS_30);
        assert_eq!(view.background, Color32::from_rgb(10, 20, 30));
        assert_eq!(view.timecode(view.start_frames), "00:00:01:15");
        assert_eq!(view.fps_text(), "30");
    }

    #[test]
    fn two_compositions_are_two_items() {
        let mut project = Project::default();
        let a = create(&mut project, &spec()).unwrap();
        let b = create(&mut project, &CompSpec { name: "Second".to_owned(), ..spec() }).unwrap();
        assert_ne!(a, b);
        assert_eq!(comp_count(&project), 2);
    }

    #[test]
    fn refused_settings_leave_the_project_unchanged() {
        let mut project = Project::default();
        assert!(create(&mut project, &CompSpec { duration_frames: 0, ..spec() }).is_err());
        assert!(create(&mut project, &CompSpec { width: 100_000, ..spec() }).is_err());
        assert_eq!(comp_count(&project), 0);
    }

    #[test]
    fn the_project_saves_and_reopens_with_its_composition() {
        let mut project = Project::default();
        let id = create(&mut project, &spec()).unwrap();
        let back = Project::from_json(&project.to_json()).unwrap();
        assert_eq!(read(&back, id), read(&project, id));
    }
}
