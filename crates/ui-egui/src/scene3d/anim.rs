//! Stage 7A: keyframes for the Motion scene. Stage 7B adds the interpolation of a track (Linear, Ease In, Ease Out, Ease In-Out) and the
//! shortest-way interpolation of rotations. Stage 7C animates the scene's cameras with the same tracks, curves, playhead and history (a track's
//! target is an object or a camera; a camera has Position, Rotation and Focal Length channels). Stage 7D animates the scene's lights the same way (a
//! light has Position, Rotation, Colour, Intensity, Range and Spot Angle channels, those its kind uses; see [`light_supports`]).
//!
//! No second engine: the keyframes live on the existing [`Scene`], they are sampled into the objects' own `position`, `rotation` and
//! `scale` (the values the Move, Rotate and Scale tools and the Hierarchy panel already edit), and adding or deleting a keyframe is a
//! step of the scene's own Undo and Redo ([`Change::Keys`]). A track is one object's one channel (Position, Rotation or Scale) with its
//! keyframes sorted by time; between two keyframes the value is linear, before the first and after the last it holds. The playhead
//! (`time`, in seconds) and playback also live here. The animation is saved with the scene (see `SavedScene`).

use super::{Change, Channel, FOCAL_MAX, FOCAL_MIN, HISTORY_LIMIT, INTENSITY_MAX, LightKind, POSITION_LIMIT, RANGE_MAX, RANGE_MIN, ROTATION_LIMIT, SCALE_MAX, SCALE_MIN, SPOT_ANGLE_MAX, SPOT_ANGLE_MIN, Scene, V3};

/// The default, shortest and longest length of the animation, in seconds.
pub(crate) const DURATION_DEFAULT: f32 = 5.0;
pub(crate) const DURATION_MIN: f32 = 0.5;
pub(crate) const DURATION_MAX: f32 = 600.0;
/// The most keyframes one track holds, and the most tracks a scene holds.
pub(crate) const KEYS_PER_TRACK_LIMIT: usize = 500;
pub(crate) const TRACKS_LIMIT: usize = 3000;
/// Two keyframes closer than this (seconds) are one: adding at the same time replaces the value.
const SAME_TIME: f32 = 0.001;

/// How a track moves between two of its keyframes (Stage 7B). The curve shapes the progress `t` from 0 to 1 over each segment; the values at
/// the keyframes themselves are exact whatever the curve.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Interp {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

impl Interp {
    pub(crate) const ALL: [Interp; 4] = [Interp::Linear, Interp::EaseIn, Interp::EaseOut, Interp::EaseInOut];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::EaseIn => "Ease In",
            Self::EaseOut => "Ease Out",
            Self::EaseInOut => "Ease In-Out",
        }
    }

    /// The progress `t` (0 to 1) shaped by the curve: quadratic in, quadratic out, or both (slow at each end).
    pub(crate) fn shape(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseIn => t * t,
            Self::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            Self::EaseInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (2.0 - 2.0 * t) * (2.0 - 2.0 * t) / 2.0
                }
            }
        }
    }
}

/// One keyframe: a time in seconds from the start and the value the channel has then.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Keyframe {
    pub time: f32,
    pub value: V3,
}

/// What a track animates: an object, a scene camera or a scene light (their ids are counted apart).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Object(u64),
    Camera(u64),
    Light(u64),
}

impl Target {
    pub(crate) fn id(self) -> u64 {
        match self {
            Self::Object(id) | Self::Camera(id) | Self::Light(id) => id,
        }
    }

    /// Whether the target has the channel: an object has Position, Rotation and Scale; a camera has Position, Rotation and Focal Length; a light has
    /// Position, Rotation, Colour, Intensity, Range and Spot Angle (which of them a given light uses depends on its kind: see [`light_supports`],
    /// which the scene applies when it keys a light).
    pub(crate) fn supports(self, channel: Channel) -> bool {
        match self {
            Self::Object(_) => matches!(channel, Channel::Position | Channel::Rotation | Channel::Scale),
            Self::Camera(_) => matches!(channel, Channel::Position | Channel::Rotation | Channel::Focal),
            Self::Light(_) => matches!(channel, Channel::Position | Channel::Rotation | Channel::Color | Channel::Intensity | Channel::Range | Channel::SpotAngle),
        }
    }
}

/// Whether a light of `kind` uses the channel: a Point light has a position, colour, intensity and range (it shines every way, so no rotation or
/// angle); a Directional light has a rotation, colour and intensity (no position, range or angle matters); a Spot light has all six.
pub(crate) fn light_supports(kind: LightKind, channel: Channel) -> bool {
    match channel {
        Channel::Color | Channel::Intensity => true,
        Channel::Position | Channel::Range => kind != LightKind::Directional,
        Channel::Rotation => kind != LightKind::Point,
        Channel::SpotAngle => kind == LightKind::Spot,
        Channel::Scale | Channel::Focal => false,
    }
}

/// The keyframes of one target's one channel, sorted by time.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Track {
    /// The id of the object, or of the camera when `camera` is set (Stage 7C), or of the light when `light` is set (Stage 7D); tracks saved before are objects'.
    pub object: u64,
    #[serde(default)]
    pub camera: bool,
    /// Stage 7D: the id is a light's (tracks saved before it are objects' or cameras').
    #[serde(default)]
    pub light: bool,
    pub channel: Channel,
    pub keys: Vec<Keyframe>,
    /// Stage 7B: how the track moves between its keyframes. Tracks saved before it read as Linear.
    #[serde(default)]
    pub interp: Interp,
}

impl Track {
    /// Whether the track's target is there (and, for a light, has the channel: that depends on its kind) and the track is not marked as both a
    /// camera's and a light's. `lights` are the ids and kinds of the scene's lights.
    fn is_known(&self, objects: &[u64], cameras: &[u64], lights: &[(u64, LightKind)]) -> bool {
        match self.target() {
            Target::Object(id) => objects.contains(&id),
            Target::Camera(id) => !self.light && cameras.contains(&id),
            Target::Light(id) => !self.camera && lights.iter().any(|(own, kind)| *own == id && light_supports(*kind, self.channel)),
        }
    }

    pub(crate) fn target(&self) -> Target {
        if self.light {
            Target::Light(self.object)
        } else if self.camera {
            Target::Camera(self.object)
        } else {
            Target::Object(self.object)
        }
    }
}

/// A keyframe picked out: the target, the channel and the place in the track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct KeyRef {
    pub target: Target,
    pub channel: Channel,
    pub index: usize,
}

/// All the animation data of a scene.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Animation {
    pub tracks: Vec<Track>,
    /// The length in seconds.
    pub duration: f32,
    /// The playhead, in seconds.
    pub time: f32,
    pub looping: bool,
    /// Playback is not saved: a new session starts paused.
    #[serde(skip)]
    pub playing: bool,
    /// The keyframe picked in the timeline (not saved).
    #[serde(skip)]
    pub selected: Option<KeyRef>,
}

impl Default for Animation {
    fn default() -> Self {
        Self { tracks: Vec::new(), duration: DURATION_DEFAULT, time: 0.0, looping: false, playing: false, selected: None }
    }
}

/// Holds a channel's value within the limits a typed value has.
fn clamp_value(channel: Channel, value: V3) -> V3 {
    match channel {
        Channel::Position => value.map(|v| v.clamp(-POSITION_LIMIT, POSITION_LIMIT)),
        Channel::Rotation => value.map(|v| v.clamp(-ROTATION_LIMIT, ROTATION_LIMIT)),
        Channel::Scale => value.map(|v| v.clamp(SCALE_MIN, SCALE_MAX)),
        // The focal length is the X value; the others are not used.
        Channel::Focal => [value[0].clamp(FOCAL_MIN, FOCAL_MAX), 0.0, 0.0],
        // Stage 7D: a light's colour is red, green and blue as whole numbers from 0 to 255; the others are the X value only.
        Channel::Color => value.map(|v| v.clamp(0.0, 255.0).round()),
        Channel::Intensity => [value[0].clamp(0.0, INTENSITY_MAX), 0.0, 0.0],
        Channel::Range => [value[0].clamp(RANGE_MIN, RANGE_MAX), 0.0, 0.0],
        Channel::SpotAngle => [value[0].clamp(SPOT_ANGLE_MIN, SPOT_ANGLE_MAX), 0.0, 0.0],
    }
}

impl Animation {
    /// The track of `target`'s `channel`, if it has keyframes.
    pub(crate) fn track(&self, target: Target, channel: Channel) -> Option<&Track> {
        self.tracks.iter().find(|track| track.target() == target && track.channel == channel)
    }

    /// The keyframe `key` names, if it is still there.
    pub(crate) fn key(&self, key: KeyRef) -> Option<&Keyframe> {
        self.track(key.target, key.channel).and_then(|track| track.keys.get(key.index))
    }

    /// Puts a keyframe in the track (made if need be), sorted by time. A keyframe at the same time (see `SAME_TIME`) takes the new value
    /// instead. Returns where it is, or none for a time or value that is not a number or a track that is full.
    pub(crate) fn add_key(&mut self, target: Target, channel: Channel, time: f32, value: V3) -> Option<usize> {
        if !target.supports(channel) || !time.is_finite() || value.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let time = time.clamp(0.0, self.duration);
        let value = clamp_value(channel, value);
        let at = match self.tracks.iter().position(|track| track.target() == target && track.channel == channel) {
            Some(at) => at,
            None => {
                if self.tracks.len() >= TRACKS_LIMIT {
                    return None;
                }
                self.tracks.push(Track { object: target.id(), camera: matches!(target, Target::Camera(_)), light: matches!(target, Target::Light(_)), channel, keys: Vec::new(), interp: Interp::Linear });
                self.tracks.len() - 1
            }
        };
        let track = self.tracks.get_mut(at)?;
        if let Some(index) = track.keys.iter().position(|key| (key.time - time).abs() < SAME_TIME) {
            track.keys[index].value = value;
            return Some(index);
        }
        if track.keys.len() >= KEYS_PER_TRACK_LIMIT {
            return None;
        }
        let index = track.keys.partition_point(|key| key.time < time);
        track.keys.insert(index, Keyframe { time, value });
        Some(index)
    }

    /// Takes the keyframe out; a track left with none goes too. Returns whether there was one.
    pub(crate) fn delete_key(&mut self, key: KeyRef) -> bool {
        let Some(at) = self.tracks.iter().position(|track| track.target() == key.target && track.channel == key.channel) else {
            return false;
        };
        if key.index >= self.tracks[at].keys.len() {
            return false;
        }
        self.tracks[at].keys.remove(key.index);
        if self.tracks[at].keys.is_empty() {
            self.tracks.remove(at);
        }
        self.selected = None;
        true
    }

    /// Drops every track of the object, camera or light (it was deleted).
    pub(crate) fn remove_target(&mut self, target: Target) {
        self.tracks.retain(|track| track.target() != target);
        if self.selected.is_some_and(|key| key.target == target) {
            self.selected = None;
        }
    }

    /// The value of the track at `time`: between the two keyframes round it the track's curve (see [`Interp`]), the first's value before
    /// the first keyframe and the last's after the last. A Rotation track turns the short way round (never more than half a turn between
    /// two keyframes); a longer turn needs a keyframe in between. A Colour track blends red, green and blue and gives whole numbers.
    pub(crate) fn sample(track: &Track, time: f32) -> Option<V3> {
        let first = track.keys.first()?;
        let last = track.keys.last()?;
        if time <= first.time {
            return Some(first.value);
        }
        if time >= last.time {
            return Some(last.value);
        }
        let after = track.keys.partition_point(|key| key.time <= time);
        let (a, b) = (track.keys.get(after.checked_sub(1)?)?, track.keys.get(after)?);
        let span = b.time - a.time;
        let t = if span > 0.0 { (time - a.time) / span } else { 0.0 };
        let t = track.interp.shape(t);
        let value = [0, 1, 2].map(|i| {
            let mut delta = b.value[i] - a.value[i];
            if track.channel == Channel::Rotation {
                delta -= 360.0 * (delta / 360.0).round();
            }
            a.value[i] + delta * t
        });
        Some(clamp_value(track.channel, value))
    }

    /// Makes the data safe to use after it was read from a file that may have been changed: the lengths and times are held in range,
    /// a keyframe that is not a number is left out, tracks of objects, cameras or lights that are not there, of a channel the target has not (a light's
    /// channels depend on its kind), marked as both a camera's and a light's, or repeated are left out, the keyframes are sorted and kept to the limits,
    /// and the selection is cleared. `lights` are the ids and kinds of the scene's lights.
    pub(crate) fn checked(mut self, objects: &[u64], cameras: &[u64], lights: &[(u64, LightKind)]) -> Self {
        self.duration = if self.duration.is_finite() { self.duration.clamp(DURATION_MIN, DURATION_MAX) } else { DURATION_DEFAULT };
        self.time = if self.time.is_finite() { self.time.clamp(0.0, self.duration) } else { 0.0 };
        self.playing = false;
        self.selected = None;
        let duration = self.duration;
        let mut kept: Vec<Track> = Vec::new();
        for mut track in self.tracks.into_iter().take(TRACKS_LIMIT) {
            if !track.is_known(objects, cameras, lights) || !track.target().supports(track.channel) || kept.iter().any(|own| own.target() == track.target() && own.channel == track.channel) {
                continue;
            }
            track.keys.retain(|key| key.time.is_finite() && key.value.iter().all(|v| v.is_finite()));
            for key in &mut track.keys {
                key.time = key.time.clamp(0.0, duration);
                key.value = clamp_value(track.channel, key.value);
            }
            track.keys.sort_by(|a, b| a.time.total_cmp(&b.time));
            track.keys.dedup_by(|b, a| (b.time - a.time).abs() < SAME_TIME);
            track.keys.truncate(KEYS_PER_TRACK_LIMIT);
            if !track.keys.is_empty() {
                kept.push(track);
            }
        }
        self.tracks = kept;
        self
    }
}

impl Scene {
    /// The value of the target's `channel` now (a camera's focal length is the X value).
    fn target_value(&self, target: Target, channel: Channel) -> Option<V3> {
        match target {
            Target::Object(id) => self.channel_value(id, channel),
            Target::Camera(id) => self.camera(id).and_then(|camera| match channel {
                Channel::Position => Some(camera.position),
                Channel::Rotation => Some(camera.rotation),
                Channel::Focal => Some([camera.focal_length, 0.0, 0.0]),
                Channel::Scale | Channel::Color | Channel::Intensity | Channel::Range | Channel::SpotAngle => None,
            }),
            Target::Light(id) => self.light(id).and_then(|light| match channel {
                Channel::Position => Some(light.position),
                Channel::Rotation => Some(light.rotation),
                Channel::Color => Some(light.color.map(f32::from)),
                Channel::Intensity => Some([light.intensity, 0.0, 0.0]),
                Channel::Range => Some([light.range, 0.0, 0.0]),
                Channel::SpotAngle => Some([light.spot_angle, 0.0, 0.0]),
                Channel::Scale | Channel::Focal => None,
            }),
        }
    }

    /// Whether `target` exists and has `channel` (a light's channels depend on its kind: see [`light_supports`]).
    pub(crate) fn target_has(&self, target: Target, channel: Channel) -> bool {
        match target {
            Target::Light(id) => self.light(id).is_some_and(|light| light_supports(light.kind, channel)),
            Target::Object(id) => target.supports(channel) && self.object(id).is_some(),
            Target::Camera(id) => target.supports(channel) && self.camera(id).is_some(),
        }
    }

    /// Puts an animated value in the object or camera (the values are held within the limits already).
    fn put_target(&mut self, target: Target, channel: Channel, value: V3) -> bool {
        match target {
            Target::Object(id) => self.put(id, channel, value),
            Target::Camera(id) => {
                let Some(camera) = self.cameras.iter_mut().find(|camera| camera.id == id) else {
                    return false;
                };
                match channel {
                    Channel::Position => camera.position = value,
                    Channel::Rotation => camera.rotation = value,
                    Channel::Focal => camera.focal_length = value[0],
                    Channel::Scale | Channel::Color | Channel::Intensity | Channel::Range | Channel::SpotAngle => return false,
                }
                true
            }
            Target::Light(id) => {
                let Some(light) = self.lights.iter_mut().find(|light| light.id == id) else {
                    return false;
                };
                match channel {
                    Channel::Position => light.position = value,
                    Channel::Rotation => light.rotation = value,
                    // The sampler gives whole numbers from 0 to 255; the cast only converts them.
                    Channel::Color => light.color = value.map(|v| v.round().clamp(0.0, 255.0) as u8),
                    Channel::Intensity => light.intensity = value[0],
                    Channel::Range => light.range = value[0],
                    Channel::SpotAngle => light.spot_angle = value[0],
                    Channel::Scale | Channel::Focal => return false,
                }
                true
            }
        }
    }

    /// What the Animation controls act on: the selected light, camera or object (one thing is selected at a time).
    pub(crate) fn animation_target(&self) -> Option<Target> {
        self.selected_light
            .filter(|id| self.light(*id).is_some())
            .map(Target::Light)
            .or_else(|| self.selected_camera.filter(|id| self.camera(*id).is_some()).map(Target::Camera))
            .or_else(|| self.selected.filter(|id| self.object(*id).is_some()).map(Target::Object))
    }

    /// Writes every animated value at the playhead into the objects, cameras and lights, as the transform tools and the Camera controls would,
    /// so the viewport (and a view through a camera) shows it. Returns whether any changed.
    fn apply_animation(&mut self) -> bool {
        let time = self.animation.time;
        let mut changed = false;
        for index in 0..self.animation.tracks.len() {
            let track = &self.animation.tracks[index];
            let (target, channel) = (track.target(), track.channel);
            let Some(value) = Animation::sample(track, time) else {
                continue;
            };
            if self.target_value(target, channel).is_some_and(|now| now != value) {
                changed |= self.put_target(target, channel, value);
            }
        }
        changed
    }

    /// Records the change of the tracks since `before` as one step of the history, when there is one.
    fn record_keys(&mut self, before: Vec<Track>) {
        if before == self.animation.tracks {
            return;
        }
        self.undo.push(Change::Keys { before, after: self.animation.tracks.clone() });
        self.material_run = None;
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Puts the tracks of a history step back, leaving out those of objects, cameras and lights that are gone, and clears the picked keyframe.
    pub(super) fn restore_tracks(&mut self, tracks: &[Track]) {
        let (objects, cameras, lights) = (&self.objects, &self.cameras, &self.lights);
        let there = |track: &Track| match track.target() {
            Target::Object(id) => objects.iter().any(|object| object.id == id),
            Target::Camera(id) => cameras.iter().any(|camera| camera.id == id),
            Target::Light(id) => lights.iter().any(|light| light.id == id),
        };
        self.animation.tracks = tracks.iter().filter(|track| there(track)).cloned().collect();
        self.animation.selected = None;
    }

    /// Keys the target's current value of each of `channels` (those it has) at the playhead (one step of the history). The last one made is
    /// picked. Returns how many keyframes were made or updated.
    pub(crate) fn add_keyframes(&mut self, target: Target, channels: &[Channel]) -> usize {
        self.end_drags();
        let values: Vec<(Channel, V3)> = channels.iter().filter(|channel| self.target_has(target, **channel)).filter_map(|channel| self.target_value(target, *channel).map(|value| (*channel, value))).collect();
        let before = self.animation.tracks.clone();
        let time = self.animation.time;
        let mut made = 0;
        for (channel, value) in values {
            if let Some(index) = self.animation.add_key(target, channel, time, value) {
                self.animation.selected = Some(KeyRef { target, channel, index });
                made += 1;
            }
        }
        self.record_keys(before);
        if made > 0 {
            self.touch();
        }
        made
    }

    /// Picks a keyframe (none: no pick). One that is not there picks nothing.
    pub(crate) fn select_key(&mut self, key: Option<KeyRef>) {
        self.animation.selected = key.filter(|key| self.animation.key(*key).is_some());
        if let Some(key) = self.animation.selected {
            // Picking a keyframe selects what it belongs to (one thing is selected at a time).
            let (object, camera, light) = match key.target {
                Target::Object(id) => (Some(id), None, None),
                Target::Camera(id) => (None, Some(id), None),
                Target::Light(id) => (None, None, Some(id)),
            };
            self.selected = object;
            self.selected_camera = camera;
            self.selected_light = light;
        }
        self.touch_view();
    }

    /// Deletes the picked keyframe (one step of the history). Returns whether there was one.
    pub(crate) fn delete_selected_key(&mut self) -> bool {
        let Some(key) = self.animation.selected else {
            return false;
        };
        let before = self.animation.tracks.clone();
        if !self.animation.delete_key(key) {
            return false;
        }
        self.record_keys(before);
        self.touch();
        true
    }

    /// Gives the target's `channel` track the interpolation `interp` (one step of the history) and shows the result at the playhead.
    /// Returns whether the track exists and changed.
    pub(crate) fn set_interp(&mut self, target: Target, channel: Channel, interp: Interp) -> bool {
        let before = self.animation.tracks.clone();
        let Some(track) = self.animation.tracks.iter_mut().find(|track| track.target() == target && track.channel == channel) else {
            return false;
        };
        if track.interp == interp {
            return false;
        }
        track.interp = interp;
        self.end_drags();
        self.record_keys(before);
        self.apply_animation();
        self.touch();
        true
    }

    /// Moves the playhead (clamped to the length) and puts the animated values in the objects. Playback goes on.
    pub(crate) fn set_time(&mut self, time: f32) {
        if !time.is_finite() {
            return;
        }
        self.end_drags();
        self.animation.time = time.clamp(0.0, self.animation.duration);
        self.apply_animation();
        self.touch_view();
    }

    /// Starts or pauses playback. Starting at the end goes back to the start first.
    pub(crate) fn set_playing(&mut self, on: bool) {
        self.end_drags();
        if on && self.animation.time >= self.animation.duration {
            self.animation.time = 0.0;
        }
        self.animation.playing = on;
        self.apply_animation();
        self.touch_view();
    }

    /// Stops playback and puts the playhead back at the start.
    pub(crate) fn stop_playback(&mut self) {
        self.animation.playing = false;
        self.set_time(0.0);
    }

    /// Moves the playhead on by `dt` seconds while playing; at the end it loops or stops. The values it puts in the objects are not
    /// worth a saved copy each frame, so while the saved copy was up to date it stays so; the pause is saved.
    pub(crate) fn tick(&mut self, dt: f32) {
        if !self.animation.playing || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        if self.dragging() {
            self.animation.playing = false;
            self.touch_view();
            return;
        }
        let mut time = self.animation.time + dt.min(0.25);
        let duration = self.animation.duration;
        let mut paused = false;
        if time >= duration {
            if self.animation.looping {
                time %= duration;
            } else {
                time = duration;
                self.animation.playing = false;
                paused = true;
            }
        }
        self.animation.time = time;
        self.apply_animation();
        let clean = self.revision == self.saved_revision;
        self.touch_view();
        if clean && !paused {
            self.saved_revision = self.revision;
        }
    }

    /// Sets the length of the animation (held within its limits); keyframes past the new end are moved to it.
    pub(crate) fn set_duration(&mut self, duration: f32) {
        if !duration.is_finite() {
            return;
        }
        let duration = duration.clamp(DURATION_MIN, DURATION_MAX);
        for track in &mut self.animation.tracks {
            for key in &mut track.keys {
                key.time = key.time.min(duration);
            }
            track.keys.dedup_by(|b, a| (b.time - a.time).abs() < SAME_TIME);
        }
        self.animation.duration = duration;
        self.animation.time = self.animation.time.min(duration);
        self.animation.selected = None;
        self.touch();
    }

    pub(crate) fn set_looping(&mut self, on: bool) {
        self.animation.looping = on;
        self.touch();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{LightProps, Surface, incoming, shade_lit};
    use super::*;

    fn at(scene: &mut Scene, time: f32) {
        scene.set_time(time);
    }

    #[test]
    fn keyframes_are_added_sorted_and_the_same_time_replaces() {
        let mut animation = Animation::default();
        assert_eq!(animation.add_key(Target::Object(1), Channel::Position, 2.0, [2.0, 0.0, 0.0]), Some(0));
        assert_eq!(animation.add_key(Target::Object(1), Channel::Position, 1.0, [1.0, 0.0, 0.0]), Some(0));
        assert_eq!(animation.add_key(Target::Object(1), Channel::Position, 2.0, [9.0, 0.0, 0.0]), Some(1), "same time replaces");
        let track = animation.track(Target::Object(1), Channel::Position).expect("track");
        assert_eq!(track.keys.len(), 2);
        assert_eq!(track.keys[1].value, [9.0, 0.0, 0.0]);
        assert_eq!(animation.add_key(Target::Object(1), Channel::Position, f32::NAN, [0.0; 3]), None);
        assert_eq!(animation.add_key(Target::Object(1), Channel::Position, 1.0, [f32::NAN, 0.0, 0.0]), None);
    }

    #[test]
    fn sampling_is_linear_and_holds_at_the_ends() {
        let mut animation = Animation::default();
        animation.add_key(Target::Object(1), Channel::Position, 1.0, [0.0, 0.0, 0.0]);
        animation.add_key(Target::Object(1), Channel::Position, 3.0, [4.0, 0.0, 0.0]);
        let track = animation.track(Target::Object(1), Channel::Position).expect("track");
        assert_eq!(Animation::sample(track, 0.0), Some([0.0, 0.0, 0.0]));
        assert_eq!(Animation::sample(track, 2.0), Some([2.0, 0.0, 0.0]));
        assert_eq!(Animation::sample(track, 4.0), Some([4.0, 0.0, 0.0]));
    }

    #[test]
    fn easing_curves_start_and_end_exactly_and_have_their_shape() {
        for interp in Interp::ALL {
            assert_eq!(interp.shape(0.0), 0.0);
            assert_eq!(interp.shape(1.0), 1.0);
        }
        assert_eq!(Interp::Linear.shape(0.5), 0.5);
        assert_eq!(Interp::EaseIn.shape(0.5), 0.25);
        assert_eq!(Interp::EaseOut.shape(0.5), 0.75);
        assert_eq!(Interp::EaseInOut.shape(0.5), 0.5);
        assert!(Interp::EaseInOut.shape(0.25) < 0.25 && Interp::EaseInOut.shape(0.75) > 0.75);
    }

    #[test]
    fn a_track_samples_with_its_own_curve_and_keys_stay_exact() {
        let mut animation = Animation::default();
        animation.add_key(Target::Object(1), Channel::Position, 0.0, [0.0; 3]);
        animation.add_key(Target::Object(1), Channel::Position, 2.0, [4.0, 0.0, 0.0]);
        animation.add_key(Target::Object(1), Channel::Scale, 0.0, [1.0; 3]);
        animation.add_key(Target::Object(1), Channel::Scale, 2.0, [3.0, 1.0, 1.0]);
        animation.tracks[0].interp = Interp::EaseIn;
        let position = animation.track(Target::Object(1), Channel::Position).expect("track");
        assert_eq!(Animation::sample(position, 1.0), Some([1.0, 0.0, 0.0]));
        assert_eq!(Animation::sample(position, 0.0), Some([0.0; 3]));
        assert_eq!(Animation::sample(position, 2.0), Some([4.0, 0.0, 0.0]));
        let scale = animation.track(Target::Object(1), Channel::Scale).expect("track");
        assert_eq!(Animation::sample(scale, 1.0), Some([2.0, 1.0, 1.0]), "another channel stays linear");
    }

    #[test]
    fn rotation_takes_the_short_way_and_other_channels_do_not_wrap() {
        let mut animation = Animation::default();
        animation.add_key(Target::Object(1), Channel::Rotation, 0.0, [350.0, 0.0, 0.0]);
        animation.add_key(Target::Object(1), Channel::Rotation, 2.0, [10.0, 90.0, -170.0]);
        let track = animation.track(Target::Object(1), Channel::Rotation).expect("track");
        let middle = Animation::sample(track, 1.0).expect("value");
        assert!((middle[0] - 360.0).abs() < 1e-3, "350 to 10 goes through 360, not back through 180: {middle:?}");
        assert!((middle[1] - 45.0).abs() < 1e-3);
        assert!((middle[2] + 85.0).abs() < 1e-3, "0 to -170 stays the short way: {middle:?}");
        let mut other = Animation::default();
        other.add_key(Target::Object(1), Channel::Position, 0.0, [350.0, 0.0, 0.0]);
        other.add_key(Target::Object(1), Channel::Position, 2.0, [10.0, 0.0, 0.0]);
        let position = other.track(Target::Object(1), Channel::Position).expect("track");
        assert_eq!(Animation::sample(position, 1.0), Some([180.0, 0.0, 0.0]));
    }

    #[test]
    fn interpolation_is_a_step_of_undo_and_is_saved_and_older_tracks_read_as_linear() {
        let mut scene = Scene::default();
        scene.add_keyframes(Target::Object(1), &[Channel::Position]);
        scene.set_time(2.0);
        scene.set_position(1, [4.0, 0.5, 0.0]);
        scene.add_keyframes(Target::Object(1), &[Channel::Position]);
        scene.set_time(1.0);
        assert_eq!(scene.objects[0].position, [2.0, 0.5, 0.0]);
        assert!(scene.set_interp(Target::Object(1), Channel::Position, Interp::EaseIn));
        assert_eq!(scene.objects[0].position, [1.0, 0.5, 0.0], "the object shows the new curve at the playhead");
        assert!(!scene.set_interp(Target::Object(1), Channel::Position, Interp::EaseIn), "no change, no step");
        assert!(!scene.set_interp(Target::Object(1), Channel::Rotation, Interp::EaseIn), "no such track");
        let text = scene.to_saved().expect("saved");
        let back = Scene::from_saved(&text).expect("read");
        assert_eq!(back.animation.tracks[0].interp, Interp::EaseIn);
        let mut old: serde_json::Value = serde_json::from_str(&text).expect("json");
        old["animation"]["tracks"][0].as_object_mut().expect("track").remove("interp");
        let old = Scene::from_saved(&old.to_string()).expect("older scene");
        assert_eq!(old.animation.tracks[0].interp, Interp::Linear);
        assert!(scene.undo());
        assert_eq!(scene.animation.tracks[0].interp, Interp::Linear);
        assert!(scene.redo());
        assert_eq!(scene.animation.tracks[0].interp, Interp::EaseIn);
    }

    #[test]
    fn deleting_the_last_key_removes_the_track() {
        let mut animation = Animation::default();
        animation.add_key(Target::Object(1), Channel::Scale, 0.0, [1.0; 3]);
        assert!(animation.delete_key(KeyRef { target: Target::Object(1), channel: Channel::Scale, index: 0 }));
        assert!(animation.tracks.is_empty());
        assert!(!animation.delete_key(KeyRef { target: Target::Object(1), channel: Channel::Scale, index: 0 }));
    }

    #[test]
    fn keys_are_made_from_the_object_and_the_scrubbed_time_moves_it() {
        let mut scene = Scene::default();
        scene.set_position(1, [0.0, 0.5, 0.0]);
        assert_eq!(scene.add_keyframes(Target::Object(1), &[Channel::Position]), 1);
        at(&mut scene, 2.0);
        scene.set_position(1, [4.0, 0.5, 0.0]);
        assert_eq!(scene.add_keyframes(Target::Object(1), &[Channel::Position, Channel::Rotation]), 2);
        at(&mut scene, 1.0);
        assert_eq!(scene.objects[0].position, [2.0, 0.5, 0.0]);
        at(&mut scene, 0.0);
        assert_eq!(scene.objects[0].position, [0.0, 0.5, 0.0]);
    }

    #[test]
    fn add_and_delete_are_undone_and_redone() {
        let mut scene = Scene::default();
        scene.add_keyframes(Target::Object(1), &[Channel::Position]);
        assert_eq!(scene.animation.tracks.len(), 1);
        assert!(scene.delete_selected_key());
        assert!(scene.animation.tracks.is_empty());
        assert!(scene.undo());
        assert_eq!(scene.animation.tracks.len(), 1);
        assert!(scene.undo());
        assert!(scene.animation.tracks.is_empty());
        assert!(scene.redo());
        assert_eq!(scene.animation.tracks.len(), 1);
    }

    #[test]
    fn playback_advances_stops_at_the_end_and_loops() {
        let mut scene = Scene::default();
        scene.set_duration(1.0);
        scene.set_playing(true);
        scene.tick(0.2);
        assert!((scene.animation.time - 0.2).abs() < 1e-5 && scene.animation.playing);
        for _ in 0..4 {
            scene.tick(0.25);
        }
        assert_eq!(scene.animation.time, 1.0);
        assert!(!scene.animation.playing);
        scene.set_looping(true);
        scene.set_playing(true);
        scene.tick(0.25);
        assert!(scene.animation.playing && scene.animation.time < 1.0);
        scene.stop_playback();
        assert_eq!((scene.animation.time, scene.animation.playing), (0.0, false));
    }

    #[test]
    fn the_animation_is_saved_and_restored_and_damage_is_repaired() {
        let mut scene = Scene::default();
        scene.add_keyframes(Target::Object(1), &[Channel::Position]);
        scene.set_time(1.5);
        scene.set_position(1, [3.0, 0.5, 0.0]);
        scene.add_keyframes(Target::Object(1), &[Channel::Position]);
        let text = scene.to_saved().expect("saved");
        let back = Scene::from_saved(&text).expect("read");
        assert_eq!(back.animation.tracks, scene.animation.tracks);
        assert_eq!(back.animation.time, 1.5);
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
        value["animation"]["tracks"][0]["object"] = serde_json::json!(999);
        let repaired = Scene::from_saved(&value.to_string()).expect("read");
        assert!(repaired.animation.tracks.is_empty(), "a track of an object that is not there is left out");
        let mut old: serde_json::Value = serde_json::from_str(&text).expect("json");
        old.as_object_mut().expect("object").remove("animation");
        assert!(Scene::from_saved(&old.to_string()).expect("older scene").animation.tracks.is_empty());
    }

    #[test]
    fn deleting_an_object_takes_its_keys() {
        let mut scene = Scene::default();
        scene.add_keyframes(Target::Object(1), &[Channel::Scale]);
        assert!(scene.remove(1));
        assert!(scene.animation.tracks.is_empty());
    }

    #[test]
    fn a_camera_has_position_rotation_and_focal_length_channels_and_an_object_does_not() {
        let mut scene = Scene::default();
        let id = scene.add_camera(super::super::CameraMode::Perspective).expect("room");
        let camera = Target::Camera(id);
        assert_eq!(scene.animation_target(), Some(camera));
        assert!(!camera.supports(Channel::Scale) && !Target::Object(1).supports(Channel::Focal));
        assert_eq!(scene.animation.add_key(Target::Object(1), Channel::Focal, 0.0, [50.0, 0.0, 0.0]), None);
        assert_eq!(scene.animation.add_key(camera, Channel::Scale, 0.0, [1.0; 3]), None);
        assert_eq!(scene.add_keyframes(camera, &[Channel::Position, Channel::Rotation, Channel::Focal, Channel::Scale]), 3, "Scale is not a camera channel");
        assert_eq!(scene.animation.tracks.len(), 3);
    }

    #[test]
    fn scrubbing_and_playback_move_the_camera_and_the_view_through_it() {
        let mut scene = Scene::default();
        let id = scene.add_camera(super::super::CameraMode::Perspective).expect("room");
        let camera = Target::Camera(id);
        scene.set_view_camera(Some(id));
        let start = scene.camera(id).expect("camera").clone();
        scene.add_keyframes(camera, &[Channel::Position, Channel::Focal]);
        scene.set_time(2.0);
        let mut far = start.clone();
        far.position = [start.position[0] + 4.0, start.position[1], start.position[2]];
        far.focal_length = 75.0;
        assert!(scene.set_camera(id, super::super::CameraProps { position: far.position, rotation: far.rotation, focal_length: far.focal_length, ortho_size: far.ortho_size }));
        scene.add_keyframes(camera, &[Channel::Position, Channel::Focal]);
        scene.set_time(1.0);
        let viewed = scene.viewing().expect("looking through the camera");
        assert!((viewed.position[0] - (start.position[0] + 2.0)).abs() < 1e-4);
        assert!((viewed.focal_length - 55.0).abs() < 1e-3);
        scene.set_time(0.0);
        scene.set_playing(true);
        scene.tick(0.25);
        scene.tick(0.25);
        assert!((scene.animation.time - 0.5).abs() < 1e-5);
        assert!((scene.viewing().expect("view").position[0] - (start.position[0] + 1.0)).abs() < 1e-4, "playback moved the viewed camera");
    }

    #[test]
    fn cameras_animate_apart_with_their_own_curves_and_rotation_takes_the_short_way() {
        let mut scene = Scene::default();
        let one = scene.add_camera(super::super::CameraMode::Perspective).expect("room");
        let two = scene.add_camera(super::super::CameraMode::Perspective).expect("room");
        for (id, to) in [(one, 350.0), (two, 90.0)] {
            scene.set_time(0.0);
            assert!(scene.set_camera(id, super::super::CameraProps { position: [0.0, 2.0, 6.0], rotation: [0.0, 0.0, 0.0], focal_length: 35.0, ortho_size: 8.0 }));
            scene.add_keyframes(Target::Camera(id), &[Channel::Rotation]);
            scene.set_time(2.0);
            assert!(scene.set_camera(id, super::super::CameraProps { position: [0.0, 2.0, 6.0], rotation: [0.0, to, 0.0], focal_length: 35.0, ortho_size: 8.0 }));
            scene.add_keyframes(Target::Camera(id), &[Channel::Rotation]);
        }
        assert!(scene.set_interp(Target::Camera(two), Channel::Rotation, Interp::EaseIn));
        scene.set_time(1.0);
        assert!((scene.camera(one).expect("one").rotation[1] + 5.0).abs() < 1e-3, "0 to 350 goes the short way, to -5 at the middle");
        assert!((scene.camera(two).expect("two").rotation[1] - 22.5).abs() < 1e-3, "ease in at the middle is a quarter");
        assert_eq!(scene.animation.track(Target::Camera(one), Channel::Rotation).expect("track").interp, Interp::Linear);
    }

    #[test]
    fn camera_keys_are_selected_deleted_undone_saved_restored_and_go_with_the_camera() {
        let mut scene = Scene::default();
        let id = scene.add_camera(super::super::CameraMode::Perspective).expect("room");
        let camera = Target::Camera(id);
        scene.add_keyframes(camera, &[Channel::Focal]);
        scene.select(None);
        scene.select_key(Some(KeyRef { target: camera, channel: Channel::Focal, index: 0 }));
        assert_eq!(scene.selected_camera, Some(id));
        assert!(scene.delete_selected_key());
        assert!(scene.animation.tracks.is_empty());
        assert!(scene.undo());
        assert_eq!(scene.animation.tracks.len(), 1);
        let text = scene.to_saved().expect("saved");
        let back = Scene::from_saved(&text).expect("read");
        assert_eq!(back.animation.tracks, scene.animation.tracks);
        assert!(back.animation.tracks[0].camera);
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
        value["animation"]["tracks"][0]["object"] = serde_json::json!(777);
        assert!(Scene::from_saved(&value.to_string()).expect("read").animation.tracks.is_empty(), "a track of a camera that is not there is left out");
        let mut other: serde_json::Value = serde_json::from_str(&text).expect("json");
        other["animation"]["tracks"][0]["channel"] = serde_json::json!("Scale");
        assert!(Scene::from_saved(&other.to_string()).expect("read").animation.tracks.is_empty(), "a channel the camera has not is left out");
        assert!(scene.delete_camera(id));
        assert!(scene.animation.tracks.is_empty());
    }

    #[test]
    fn object_tracks_saved_before_cameras_still_read_as_object_tracks() {
        let mut scene = Scene::default();
        scene.add_keyframes(Target::Object(1), &[Channel::Position]);
        let text = scene.to_saved().expect("saved");
        let mut old: serde_json::Value = serde_json::from_str(&text).expect("json");
        old["animation"]["tracks"][0].as_object_mut().expect("track").remove("camera");
        let back = Scene::from_saved(&old.to_string()).expect("older scene");
        assert_eq!(back.animation.tracks[0].target(), Target::Object(1));
    }

    /// Changes the light `id`'s values (the edit must change something).
    fn put_light(scene: &mut Scene, id: u64, edit: impl Fn(&mut LightProps)) {
        let mut props = scene.light(id).expect("light").props();
        edit(&mut props);
        assert!(scene.set_light(id, props), "the edit changes the light");
    }

    #[test]
    fn a_light_has_the_channels_its_kind_uses_and_objects_and_cameras_have_none_of_them() {
        let mut scene = Scene::default();
        let point = scene.add_light(LightKind::Point).expect("room");
        let sun = scene.add_light(LightKind::Directional).expect("room");
        let spot = scene.add_light(LightKind::Spot).expect("room");
        let all = [Channel::Position, Channel::Rotation, Channel::Color, Channel::Intensity, Channel::Range, Channel::SpotAngle];
        assert!(!Target::Light(point).supports(Channel::Scale) && !Target::Light(point).supports(Channel::Focal));
        assert!(!Target::Object(1).supports(Channel::Color) && !Target::Camera(1).supports(Channel::Intensity));
        assert_eq!(scene.animation.add_key(Target::Object(1), Channel::Intensity, 0.0, [1.0, 0.0, 0.0]), None);
        assert_eq!(scene.add_keyframes(Target::Light(point), &all), 4, "position, colour, intensity and range");
        assert_eq!(scene.add_keyframes(Target::Light(sun), &all), 3, "rotation, colour and intensity");
        assert_eq!(scene.add_keyframes(Target::Light(spot), &all), 6, "all six");
        assert_eq!(scene.animation.tracks.len(), 13);
        assert!(scene.animation.tracks.iter().all(|track| track.light && !track.camera));
        assert_eq!(scene.animation.add_key(Target::Light(spot), Channel::Scale, 0.0, [1.0; 3]), None);
    }

    #[test]
    fn a_light_s_position_and_rotation_follow_the_playhead_and_rotation_takes_the_short_way() {
        let mut scene = Scene::default();
        let id = scene.add_light(LightKind::Spot).expect("room");
        let light = Target::Light(id);
        put_light(&mut scene, id, |props| {
            props.position = [0.0, 4.0, 0.0];
            props.rotation = [350.0, 0.0, 0.0];
        });
        assert_eq!(scene.add_keyframes(light, &[Channel::Position, Channel::Rotation]), 2);
        scene.set_time(2.0);
        put_light(&mut scene, id, |props| {
            props.position = [4.0, 4.0, 0.0];
            props.rotation = [10.0, 0.0, 0.0];
        });
        assert_eq!(scene.add_keyframes(light, &[Channel::Position, Channel::Rotation]), 2);
        scene.set_time(1.0);
        let now = scene.light(id).expect("light");
        assert!((now.position[0] - 2.0).abs() < 1e-4, "{:?}", now.position);
        assert!((now.rotation[0] - 360.0).abs() < 1e-3, "350 to 10 goes through 360, not back through 180: {:?}", now.rotation);
        scene.set_time(0.0);
        assert_eq!(scene.light(id).expect("light").position, [0.0, 4.0, 0.0]);
    }

    #[test]
    fn a_light_s_intensity_and_colour_are_keyed_blend_in_whole_numbers_and_change_the_lighting() {
        let mut scene = Scene::default();
        let id = scene.add_light(LightKind::Directional).expect("room");
        let light = Target::Light(id);
        put_light(&mut scene, id, |props| {
            props.rotation = [0.0; 3];
            props.color = [100, 50, 0];
            props.intensity = 0.5;
        });
        assert_eq!(scene.add_keyframes(light, &[Channel::Color, Channel::Intensity]), 2);
        scene.set_time(2.0);
        put_light(&mut scene, id, |props| {
            props.color = [200, 100, 0];
            props.intensity = 1.5;
        });
        assert_eq!(scene.add_keyframes(light, &[Channel::Color, Channel::Intensity]), 2);
        let lit = |scene: &Scene| shade_lit(&Surface::plain([200; 3]), [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3], &scene.lights).r();
        scene.set_time(0.0);
        let dim = lit(&scene);
        scene.set_time(1.0);
        assert_eq!(scene.light(id).expect("light").color, [150, 75, 0]);
        assert!((scene.light(id).expect("light").intensity - 1.0).abs() < 1e-5);
        let middle = lit(&scene);
        scene.set_time(2.0);
        let bright = lit(&scene);
        assert!(dim < middle && middle <= bright, "the surface follows the playhead: {dim} {middle} {bright}");
        assert_eq!(scene.light(id).expect("light").color, [200, 100, 0]);
    }

    #[test]
    fn a_spot_light_s_angle_and_range_are_keyed_and_change_what_it_reaches() {
        let mut scene = Scene::default();
        let wide = scene.add_light(LightKind::Spot).expect("room");
        let short = scene.add_light(LightKind::Spot).expect("room");
        let off_axis = [4.0, 0.0, 0.0];
        // The first spot's angle opens from 20 to 160 degrees; the second's range closes from 40 to 4.
        put_light(&mut scene, wide, |props| {
            props.position = [0.0, 3.0, 0.0];
            props.rotation = [0.0; 3];
            props.range = 40.0;
            props.spot_angle = 20.0;
        });
        put_light(&mut scene, short, |props| {
            props.position = [0.0, 3.0, 0.0];
            props.rotation = [0.0; 3];
            props.range = 40.0;
            props.spot_angle = 160.0;
        });
        assert_eq!(scene.add_keyframes(Target::Light(wide), &[Channel::SpotAngle]), 1);
        assert_eq!(scene.add_keyframes(Target::Light(short), &[Channel::Range]), 1);
        scene.set_time(2.0);
        put_light(&mut scene, wide, |props| props.spot_angle = 160.0);
        put_light(&mut scene, short, |props| props.range = 4.0);
        assert_eq!(scene.add_keyframes(Target::Light(wide), &[Channel::SpotAngle]), 1);
        assert_eq!(scene.add_keyframes(Target::Light(short), &[Channel::Range]), 1);
        scene.set_time(0.0);
        assert!(incoming(scene.light(wide).expect("light"), off_axis).is_none(), "a narrow cone misses the point");
        assert!(incoming(scene.light(short).expect("light"), off_axis).is_some(), "a long range reaches it");
        scene.set_time(1.0);
        assert!((scene.light(wide).expect("light").spot_angle - 90.0).abs() < 1e-3);
        assert!((scene.light(short).expect("light").range - 22.0).abs() < 1e-3);
        scene.set_time(2.0);
        assert!(incoming(scene.light(wide).expect("light"), off_axis).is_some(), "the opened cone reaches it");
        assert!(incoming(scene.light(short).expect("light"), off_axis).is_none(), "the shortened range no longer does");
    }

    #[test]
    fn lights_animate_apart_with_their_own_curves_and_play_together() {
        let mut scene = Scene::default();
        let one = scene.add_light(LightKind::Point).expect("room");
        let two = scene.add_light(LightKind::Point).expect("room");
        for id in [one, two] {
            scene.set_time(0.0);
            put_light(&mut scene, id, |props| props.position = [0.0, 2.0, 0.0]);
            assert_eq!(scene.add_keyframes(Target::Light(id), &[Channel::Position]), 1);
            scene.set_time(2.0);
            put_light(&mut scene, id, |props| props.position = [4.0, 2.0, 0.0]);
            assert_eq!(scene.add_keyframes(Target::Light(id), &[Channel::Position]), 1);
        }
        assert!(scene.set_interp(Target::Light(two), Channel::Position, Interp::EaseIn));
        scene.set_time(1.0);
        assert!((scene.light(one).expect("one").position[0] - 2.0).abs() < 1e-4);
        assert!((scene.light(two).expect("two").position[0] - 1.0).abs() < 1e-4, "ease in at the middle is a quarter");
        assert_eq!(scene.animation.track(Target::Light(one), Channel::Position).expect("track").interp, Interp::Linear);
        scene.set_time(0.0);
        scene.set_playing(true);
        scene.tick(0.25);
        scene.tick(0.25);
        assert!((scene.light(one).expect("one").position[0] - 1.0).abs() < 1e-4, "playback moved the first light");
        assert!((scene.light(two).expect("two").position[0] - 0.25).abs() < 1e-4, "and the second, along its own curve");
    }

    #[test]
    fn scrubbing_and_playback_redraw_the_viewport_and_light_the_surface() {
        let mut scene = Scene::default();
        let id = scene.add_light(LightKind::Point).expect("room");
        put_light(&mut scene, id, |props| {
            props.position = [0.0, 3.0, 0.0];
            props.range = 10.0;
            props.intensity = 0.0;
        });
        assert_eq!(scene.add_keyframes(Target::Light(id), &[Channel::Intensity]), 1);
        scene.set_time(2.0);
        put_light(&mut scene, id, |props| props.intensity = 1.0);
        assert_eq!(scene.add_keyframes(Target::Light(id), &[Channel::Intensity]), 1);
        let lit = |scene: &Scene| shade_lit(&Surface::plain([200; 3]), [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3], &scene.lights).r();
        let before = scene.revision;
        scene.set_time(0.0);
        assert_ne!(scene.revision, before, "scrubbing moves the revision, so the viewport redraws");
        let dark = lit(&scene);
        scene.set_playing(true);
        let started = scene.revision;
        scene.tick(0.25);
        scene.tick(0.25);
        scene.tick(0.25);
        scene.tick(0.25);
        assert_ne!(scene.revision, started, "playback moves the revision too");
        assert!((scene.light(id).expect("light").intensity - 0.5).abs() < 1e-4);
        let half = lit(&scene);
        scene.set_time(2.0);
        let full = lit(&scene);
        assert!(dark < half && half < full, "the surface brightens as the playhead moves: {dark} {half} {full}");
    }

    #[test]
    fn light_keys_are_selected_deleted_undone_and_go_with_the_light() {
        let mut scene = Scene::default();
        let id = scene.add_light(LightKind::Spot).expect("room");
        let light = Target::Light(id);
        scene.add_keyframes(light, &[Channel::Intensity]);
        assert_eq!(scene.animation_target(), Some(light), "a selected light is what the Animation controls act on");
        scene.select(None);
        assert_eq!(scene.animation_target(), None);
        scene.select_key(Some(KeyRef { target: light, channel: Channel::Intensity, index: 0 }));
        assert_eq!(scene.selected_light, Some(id));
        assert!(scene.selected.is_none() && scene.selected_camera.is_none(), "picking a key selects its light and nothing else");
        assert!(scene.delete_selected_key());
        assert!(scene.animation.tracks.is_empty());
        assert!(scene.undo());
        assert_eq!(scene.animation.tracks.len(), 1);
        assert!(scene.redo());
        assert!(scene.animation.tracks.is_empty());
        assert!(scene.undo());
        assert!(scene.set_interp(light, Channel::Intensity, Interp::EaseOut));
        assert!(scene.undo());
        assert_eq!(scene.animation.tracks[0].interp, Interp::Linear);
        assert!(scene.redo());
        assert_eq!(scene.animation.tracks[0].interp, Interp::EaseOut);
        assert!(scene.delete_light(id));
        assert!(scene.animation.tracks.is_empty(), "deleting a light takes its keys");
    }

    #[test]
    fn light_keys_are_saved_and_restored_and_damaged_tracks_are_repaired() {
        let mut scene = Scene::default();
        let id = scene.add_light(LightKind::Spot).expect("room");
        scene.add_keyframes(Target::Light(id), &[Channel::Intensity, Channel::Color]);
        scene.set_interp(Target::Light(id), Channel::Color, Interp::EaseInOut);
        let text = scene.to_saved().expect("saved");
        let back = Scene::from_saved(&text).expect("read");
        assert_eq!(back.animation.tracks, scene.animation.tracks);
        assert!(back.animation.tracks.iter().all(|track| track.light && !track.camera));
        assert_eq!(back.animation.track(Target::Light(id), Channel::Color).expect("track").interp, Interp::EaseInOut);
        // A damaged first track is left out: a light that is not there, one marked as a camera's and a light's, or an object's track (no light mark)
        // of the object with that id, which has no intensity.
        let left_out = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
            edit(&mut value["animation"]["tracks"][0]);
            Scene::from_saved(&value.to_string()).expect("read").animation.tracks.len() == 1
        };
        assert!(left_out(&|track| track["object"] = serde_json::json!(777)), "a track of a light that is not there");
        assert!(left_out(&|track| track["camera"] = serde_json::json!(true)), "a track marked as a camera's and a light's");
        assert!(left_out(&|track| {
            track.as_object_mut().expect("track").remove("light");
        }), "a track without the light mark is an object's");
    }

    #[test]
    fn a_light_s_track_keeps_only_channels_its_kind_uses_when_a_scene_is_read() {
        let mut scene = Scene::default();
        let point = scene.add_light(LightKind::Point).expect("room");
        scene.add_keyframes(Target::Light(point), &[Channel::Intensity]);
        let saved = scene.to_saved().expect("saved");
        for channel in ["SpotAngle", "Rotation", "Scale"] {
            let mut value: serde_json::Value = serde_json::from_str(&saved).expect("json");
            value["animation"]["tracks"][0]["channel"] = serde_json::json!(channel);
            assert!(Scene::from_saved(&value.to_string()).expect("read").animation.tracks.is_empty(), "a point light has no {channel}");
        }
        let mut older: serde_json::Value = serde_json::from_str(&saved).expect("json");
        older.as_object_mut().expect("object").remove("animation");
        assert!(Scene::from_saved(&older.to_string()).expect("older scene").animation.tracks.is_empty());
    }

    #[test]
    fn a_colour_keyframe_is_held_to_whole_numbers_from_0_to_255() {
        let mut animation = Animation::default();
        let light = Target::Light(1);
        assert_eq!(animation.add_key(light, Channel::Color, 0.0, [300.0, -5.0, 127.6]), Some(0));
        assert_eq!(animation.track(light, Channel::Color).expect("track").keys[0].value, [255.0, 0.0, 128.0]);
        assert_eq!(animation.add_key(light, Channel::Intensity, 0.0, [99.0, 0.0, 0.0]), Some(0));
        assert_eq!(animation.track(light, Channel::Intensity).expect("track").keys[0].value, [INTENSITY_MAX, 0.0, 0.0]);
        assert_eq!(animation.add_key(light, Channel::SpotAngle, 0.0, [500.0, 0.0, 0.0]), Some(0));
        assert_eq!(animation.track(light, Channel::SpotAngle).expect("track").keys[0].value, [SPOT_ANGLE_MAX, 0.0, 0.0]);
        assert_eq!(animation.add_key(light, Channel::Range, 0.0, [0.0, 0.0, 0.0]), Some(0));
        assert_eq!(animation.track(light, Channel::Range).expect("track").keys[0].value, [RANGE_MIN, 0.0, 0.0]);
        assert_eq!(animation.add_key(light, Channel::Position, 0.0, [f32::NAN, 0.0, 0.0]), None);
    }
}
