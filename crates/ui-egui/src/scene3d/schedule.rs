//! Motion Stage 9B: frame scheduling.
//!
//! Turns "FPS + start/end (or start/duration) + loop + camera" into an exact, deterministic list of frames for the 9A
//! [`OfflineRenderer`]. It only plans and validates: it does not change the 9A renderer, does not encode, and nothing
//! outside this file calls it yet (the encoders in a later stage will). Frame counts and limits reuse 9A's
//! [`frame_count`] ([`MAX_FPS`], [`MAX_FRAMES`]); a frame's time is a pure function of its index, so any frame can be
//! rendered in any order, or again, with the same timestamp.
#![allow(dead_code)]

use super::render::{frame_count, OfflineRenderer, RenderedFrame};
use super::Scene;

/// The frame rates an export offers.
pub(crate) const SUPPORTED_FPS: [u32; 5] = [24, 25, 30, 50, 60];

/// How the end of the range is given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Extent {
    /// The range ends at this time (seconds).
    End(f32),
    /// The range is this long (seconds).
    Duration(f32),
}

/// What the person asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScheduleRequest {
    pub fps: u32,
    /// Start time in seconds (0 or more).
    pub start: f32,
    pub extent: Extent,
    /// A looping range does not repeat its first pose at the end; a non-looping one includes its last pose.
    pub looping: bool,
    /// `None`: the camera the viewport looks through, else the scene's first camera, else the orbit view.
    pub camera: Option<u64>,
}

/// One frame to render.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScheduledFrame {
    pub index: usize,
    /// Animation time in seconds.
    pub time: f32,
    /// The same time in whole microseconds (exact integers for a later encoder's timestamps).
    pub micros: u64,
    pub camera: Option<u64>,
}

/// A validated plan. Build it with [`FrameSchedule::plan`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FrameSchedule {
    fps: u32,
    start: f32,
    end: f32,
    looping: bool,
    camera: Option<u64>,
    count: usize,
}

impl FrameSchedule {
    /// Validates `request` against `scene` and plans the frames. Refused: an fps that is not one of
    /// [`SUPPORTED_FPS`]; a start or end that is not a finite number, a negative start, an end not after the start or past
    /// the scene's animation length; a camera that is not in the scene; and more frames than 9A allows.
    pub(crate) fn plan(scene: &Scene, request: &ScheduleRequest) -> Result<Self, String> {
        if !SUPPORTED_FPS.contains(&request.fps) {
            return Err(format!("the frame rate must be one of 24, 25, 30, 50 or 60, not {}", request.fps));
        }
        let start = request.start;
        if !start.is_finite() || start < 0.0 {
            return Err("the start time must be a number, 0 or more".to_owned());
        }
        let end = match request.extent {
            Extent::End(end) => end,
            Extent::Duration(duration) => {
                if !duration.is_finite() || duration <= 0.0 {
                    return Err("the duration must be a number above 0".to_owned());
                }
                (f64::from(start) + f64::from(duration)) as f32
            }
        };
        if !end.is_finite() {
            return Err("the end time must be a number".to_owned());
        }
        if end <= start {
            return Err("the end time must be after the start time".to_owned());
        }
        let length = scene.animation.duration;
        if end > length {
            return Err(format!("the end time {end} s is past the end of the animation ({length} s)"));
        }
        let camera = match request.camera {
            Some(id) => {
                if scene.camera(id).is_none() {
                    return Err(format!("camera {id} is not in the scene"));
                }
                Some(id)
            }
            // The renderer's own default (viewing camera, else the first one), fixed here so the plan cannot drift.
            None => scene.viewing().or_else(|| scene.cameras.first()).map(|camera| camera.id),
        };
        let span = (f64::from(end) - f64::from(start)) as f32;
        let count = frame_count(span, request.fps as f32, request.looping)?;
        Ok(Self { fps: request.fps, start, end, looping: request.looping, camera, count })
    }

    pub(crate) fn fps(&self) -> u32 {
        self.fps
    }

    pub(crate) fn len(&self) -> usize {
        self.count
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub(crate) fn looping(&self) -> bool {
        self.looping
    }

    /// The camera every frame is rendered through (`None`: the orbit view).
    pub(crate) fn camera(&self) -> Option<u64> {
        self.camera
    }

    /// Start and end of the range, in seconds.
    pub(crate) fn range(&self) -> (f32, f32) {
        (self.start, self.end)
    }

    /// Frame `index` (0-based), or `None` past the last one. Time is `start + index / fps` computed in f64 (no running sum),
    /// and a non-looping schedule never goes past `end`.
    pub(crate) fn frame(&self, index: usize) -> Option<ScheduledFrame> {
        if index >= self.count {
            return None;
        }
        let fps = f64::from(self.fps);
        let mut seconds = f64::from(self.start) + index as f64 / fps;
        if seconds > f64::from(self.end) {
            seconds = f64::from(self.end);
        }
        let start_micros = (f64::from(self.start) * 1.0e6).round() as u64;
        let micros = start_micros + (index as u64 * 1_000_000) / u64::from(self.fps);
        let micros = micros.min((f64::from(self.end) * 1.0e6).round() as u64);
        Some(ScheduledFrame { index, time: seconds as f32, micros, camera: self.camera })
    }

    /// All frames in order.
    pub(crate) fn frames(&self) -> impl Iterator<Item = ScheduledFrame> + '_ {
        (0..self.count).filter_map(|index| self.frame(index))
    }

    /// Renders `frame` with the 9A renderer (`render(Some(time), camera)`), unchanged.
    pub(crate) fn render(&self, renderer: &mut OfflineRenderer, frame: &ScheduledFrame) -> Result<RenderedFrame, String> {
        renderer.render(Some(frame.time), frame.camera)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::CameraMode;

    fn request(fps: u32, start: f32, extent: Extent, looping: bool) -> ScheduleRequest {
        ScheduleRequest { fps, start, extent, looping, camera: None }
    }

    fn scene(length: f32) -> Scene {
        let mut scene = Scene::default();
        scene.animation.duration = length;
        scene
    }

    #[test]
    fn every_supported_fps_gives_the_automatic_count() {
        let scene = scene(10.0);
        for fps in SUPPORTED_FPS {
            let looped = FrameSchedule::plan(&scene, &request(fps, 0.0, Extent::Duration(2.0), true)).unwrap();
            let once = FrameSchedule::plan(&scene, &request(fps, 0.0, Extent::Duration(2.0), false)).unwrap();
            assert_eq!(looped.len(), 2 * fps as usize);
            assert_eq!(once.len(), 2 * fps as usize + 1);
            assert_eq!(looped.fps(), fps);
        }
    }

    #[test]
    fn other_frame_rates_are_refused() {
        let scene = scene(10.0);
        for fps in [0, 1, 23, 29, 48, 120, 240, u32::MAX] {
            assert!(FrameSchedule::plan(&scene, &request(fps, 0.0, Extent::Duration(1.0), true)).is_err(), "fps {fps}");
        }
    }

    #[test]
    fn end_and_duration_give_the_same_plan() {
        let scene = scene(10.0);
        let by_end = FrameSchedule::plan(&scene, &request(30, 1.0, Extent::End(3.0), false)).unwrap();
        let by_len = FrameSchedule::plan(&scene, &request(30, 1.0, Extent::Duration(2.0), false)).unwrap();
        assert_eq!(by_end, by_len);
        assert_eq!(by_end.range(), (1.0, 3.0));
        assert_eq!(by_end.len(), 61);
    }

    #[test]
    fn loop_does_not_repeat_the_first_pose_and_non_loop_ends_on_the_end() {
        let scene = scene(5.0);
        let looped = FrameSchedule::plan(&scene, &request(25, 1.0, Extent::End(2.0), true)).unwrap();
        let last = looped.frame(looped.len() - 1).unwrap();
        assert_eq!(looped.len(), 25);
        assert!(last.time < 2.0, "{}", last.time);
        let once = FrameSchedule::plan(&scene, &request(25, 1.0, Extent::End(2.0), false)).unwrap();
        assert_eq!(once.len(), 26);
        assert_eq!(once.frame(25).unwrap().time, 2.0);
        assert_eq!(once.frame(0).unwrap().time, 1.0);
    }

    #[test]
    fn a_non_looping_range_never_passes_its_end() {
        // 0.49 s at 24 fps rounds to 12 steps, whose last pose (0.5 s) would be past the end.
        let scene = scene(5.0);
        let plan = FrameSchedule::plan(&scene, &request(24, 0.0, Extent::End(0.49), false)).unwrap();
        assert!(plan.frames().all(|frame| frame.time <= 0.49));
        assert_eq!(plan.frames().last().unwrap().time, 0.49);
    }

    #[test]
    fn timestamps_are_deterministic_and_order_independent() {
        let scene = scene(60.0);
        let a = FrameSchedule::plan(&scene, &request(30, 0.5, Extent::End(30.0), false)).unwrap();
        let b = FrameSchedule::plan(&scene, &request(30, 0.5, Extent::End(30.0), false)).unwrap();
        let forward: Vec<_> = a.frames().collect();
        assert_eq!(forward, b.frames().collect::<Vec<_>>());
        for index in (0..a.len()).rev().step_by(97) {
            assert_eq!(a.frame(index), Some(forward[index]));
        }
        // No drift: the time is start + index / fps, not a running sum, and microseconds are exact integers.
        let frame = a.frame(885).unwrap();
        assert_eq!(frame.micros, 500_000 + 885 * 1_000_000 / 30);
        assert!((f64::from(frame.time) - (0.5 + 885.0 / 30.0)).abs() < 1e-5);
        assert!(forward.windows(2).all(|pair| pair[1].micros > pair[0].micros));
        assert_eq!(a.frame(a.len()), None);
    }

    #[test]
    fn bad_times_are_refused() {
        let scene = scene(10.0);
        let bad = [
            request(30, -1.0, Extent::End(2.0), false),
            request(30, f32::NAN, Extent::End(2.0), false),
            request(30, f32::INFINITY, Extent::End(2.0), false),
            request(30, 0.0, Extent::End(f32::NAN), false),
            request(30, 0.0, Extent::End(f32::INFINITY), false),
            request(30, 2.0, Extent::End(2.0), false),
            request(30, 3.0, Extent::End(2.0), false),
            request(30, 0.0, Extent::Duration(0.0), false),
            request(30, 0.0, Extent::Duration(-1.0), false),
            request(30, 0.0, Extent::Duration(f32::NAN), false),
            request(30, 0.0, Extent::End(10.5), false),
            request(30, 5.0, Extent::Duration(6.0), false),
        ];
        for item in bad {
            assert!(FrameSchedule::plan(&scene, &item).is_err(), "{item:?}");
        }
    }

    #[test]
    fn the_frame_limit_is_enforced() {
        // 9A's MAX_FRAMES (200,000) is the cap: 60 fps over a very long animation is refused, the largest allowed passes.
        let long = scene(100_000.0);
        assert!(FrameSchedule::plan(&long, &request(60, 0.0, Extent::Duration(100_000.0), false)).is_err());
        let ok = FrameSchedule::plan(&long, &request(60, 0.0, Extent::Duration(3_000.0), true)).unwrap();
        assert_eq!(ok.len(), 180_000);
    }

    #[test]
    fn the_camera_defaults_to_the_viewing_one_and_unknown_cameras_are_refused() {
        let mut scene = scene(5.0);
        let plain = FrameSchedule::plan(&scene, &request(30, 0.0, Extent::Duration(1.0), true)).unwrap();
        assert_eq!(plain.camera(), None, "no cameras: the orbit view");
        let one = scene.add_camera(CameraMode::Perspective).expect("camera");
        let two = scene.add_camera(CameraMode::Orthographic).expect("camera");
        scene.view_camera = Some(two);
        let viewing = FrameSchedule::plan(&scene, &request(30, 0.0, Extent::Duration(1.0), true)).unwrap();
        assert_eq!(viewing.camera(), Some(two));
        scene.view_camera = None;
        let first = FrameSchedule::plan(&scene, &request(30, 0.0, Extent::Duration(1.0), true)).unwrap();
        assert_eq!(first.camera(), Some(one));
        let mut chosen = request(30, 0.0, Extent::Duration(1.0), true);
        chosen.camera = Some(two);
        assert_eq!(FrameSchedule::plan(&scene, &chosen).unwrap().camera(), Some(two));
        chosen.camera = Some(9_999);
        assert!(FrameSchedule::plan(&scene, &chosen).is_err());
        assert_eq!(viewing.frame(0).unwrap().camera, Some(two));
    }

    #[test]
    fn a_scheduled_frame_renders_through_the_9a_renderer() {
        let scene = scene(2.0);
        let plan = FrameSchedule::plan(&scene, &request(24, 0.0, Extent::Duration(0.25), false)).unwrap();
        let mut renderer = OfflineRenderer::new(&scene, 64, 36).unwrap().with_threads(1);
        let first = plan.render(&mut renderer, &plan.frame(0).unwrap()).unwrap();
        let again = plan.render(&mut renderer, &plan.frame(0).unwrap()).unwrap();
        assert_eq!((first.width, first.height), (64, 36));
        assert!(first.rgba == again.rgba);
    }
}
