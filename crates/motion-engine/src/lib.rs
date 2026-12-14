//! Luigi Motion's adapter over the original EffectCraft engine.
//!
//! [`MotionEngine`] owns exactly one EffectCraft [`Session`]. Every edit goes through EffectCraft's own command API
//! (`Session::execute` with a stable command id and JSON parameters), and frames come from `Session::render_rgba8`.
//! This crate has no engine of its own: no project model, no layers, no renderer. It has no UI dependency; the Motion
//! screen (`labsgraphics-ui-egui`, native builds only) reads composition and layer facts from it and shows the frames.
//!
//! The EffectCraft sources live unchanged under `third_party/effectcraft`, 3D code included.
//!
//! Threading: `Session` is `Send` and `Sync` (checked by a compile-time assertion in the contract tests), but the adapter
//! does not share it. A `MotionEngine` has one owner and every call takes `&self` or `&mut self`; there is no `unsafe`
//! and no interior sharing. Whoever owns the `MotionEngine` (today the Motion screen, on the UI thread) keeps owning it.
//!
//! Frames: [`MotionEngine::request_frame`] renders on a background worker thread (`frames.rs`) and never waits for
//! pixels. The worker is given a job that owns clones of the immutable project snapshot and the session's layer cache
//! (`Session::thumbnail_job`, EffectCraft's own off-thread render path), never the `Session`. [`MotionEngine::render_cached`]
//! is the blocking path and shares the same one-frame cache.

mod frames;
mod timeline;

pub use timeline::{KeyInfo, LayerAdd, LayerDetail, PropInfo, TRANSFORM_PROPS, effect_catalog};

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Instant;

pub use effectcraft_engine::project::ItemId;
use effectcraft_engine::project::{LayerSource, limits};
use effectcraft_engine::time::{FrameRate, Tick, format_timecode_frames, parse_timecode};
use effectcraft_engine::{EngineError, Event, Session, find_command};
use serde_json::{Value, json};

use frames::{FrameWorker, Key, Wake};

/// The longest composition the adapter accepts, in seconds (the Motion screen's own limit).
pub const MAX_DURATION_SECONDS: f64 = 3600.0;

/// The EffectCraft command ids the adapter itself runs. The code below uses these constants, and
/// [`MotionEngine::verify_commands`] checks [`COMMANDS_USED`] against the engine's registry, so an id the engine renamed
/// or removed is found at start-up instead of when a user first hits it.
pub mod command {
    pub const COMP_NEW: &str = "comp.new";
    pub const COMP_OPEN: &str = "comp.open";
    pub const LAYER_NEW_SOLID: &str = "layer.newSolid";
}

/// Every command id in [`command`].
pub const COMMANDS_USED: &[&str] = &[command::COMP_NEW, command::COMP_OPEN, command::LAYER_NEW_SOLID];

/// How many engine events the adapter keeps for [`MotionEngine::pump`] before dropping the oldest. A caller that never
/// pumps (the Motion screen does not yet) therefore cannot make the queue grow without bound.
pub const MAX_PENDING_EVENTS: usize = 1024;

/// What can go wrong between the adapter and the engine.
#[derive(Debug, thiserror::Error)]
pub enum MotionError {
    /// The settings were refused before the engine was asked.
    #[error("{0}")]
    Settings(String),
    /// The engine refused or failed a command.
    #[error("EffectCraft command `{command}` failed: {source}")]
    Command { command: &'static str, source: EngineError },
    /// A command succeeded but did not answer what the adapter needs.
    #[error("EffectCraft command `{0}` returned no composition id")]
    NoCompId(&'static str),
    /// Rendering failed.
    #[error("EffectCraft could not render the frame: {0}")]
    Render(EngineError),
    /// The engine panicked while rendering; the session is still usable.
    #[error("EffectCraft stopped while rendering the frame")]
    RenderPanicked,
    /// There is no composition with that id.
    #[error("There is no such composition.")]
    NoComp,
    /// The background frame renderer could not be started.
    #[error("The frame renderer could not start: {0}")]
    Worker(String),
}

/// A rendered frame: opaque 8-bit RGBA over the composition background, row by row from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A frame from [`MotionEngine::render_cached`].
#[derive(Clone, Debug)]
pub struct Rendered {
    pub frame: Arc<Frame>,
    /// Changes whenever the pixels were rendered anew; equal ids mean the same pixels, so a caller keeps its texture.
    pub frame_id: u64,
    /// How long the render that produced this frame took.
    pub render_ms: f64,
}

/// The answer of [`MotionEngine::request_frame`]. It always comes back at once.
#[derive(Clone, Debug)]
pub enum FrameStatus {
    /// The frame for exactly what was asked.
    Ready(Rendered),
    /// A background render is making it. `stale` is the newest frame of the same composition rendered before, to show
    /// meanwhile (for another time, size or edit state), or `None`. Ask again when [`MotionEngine::set_frame_wake`]'s
    /// callback runs.
    Pending { stale: Option<Rendered> },
    /// It cannot be rendered. The same request is not retried: it fails again at once until something changes.
    Failed(Arc<MotionError>),
}

/// How [`MotionEngine::request_frame`] has been served so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Answered from the frame cache.
    pub cache_hits: u64,
    /// Sent to the background renderer.
    pub submitted: u64,
    /// Not sent because the same frame was already running, waiting, or known to fail.
    pub duplicates: u64,
    /// Sent but replaced by a newer request before it started, so never rendered.
    pub superseded: u64,
    /// Rendered successfully and collected.
    pub completed: u64,
    /// Finished without a frame (a render panic, or the project was closed).
    pub failed: u64,
}

/// A message the engine wants shown (`Event::Toast`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub message: String,
    pub error: bool,
}

/// What [`MotionEngine::pump`] found since the previous pump.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pump {
    /// The project, the preferences or a finished background job changed something a view may show: re-read the
    /// snapshot and ask for the frame again.
    pub changed: bool,
    /// A background job (import, proxy, offloaded work) finished.
    pub jobs_finished: bool,
    /// The engine asked for its frame caches to be dropped; the adapter's own frame cache already was.
    pub purged: bool,
    /// Messages for the user, oldest first.
    pub toasts: Vec<Toast>,
    /// A composition a command asked to be opened (the last one, if several).
    pub open_comp: Option<ItemId>,
    /// Events meant for EffectCraft's own frontend (panels, URLs, clipboard) that this adapter does not act on.
    pub ignored: usize,
    /// Events lost because more than [`MAX_PENDING_EVENTS`] piled up between pumps.
    pub dropped: usize,
    /// A background frame finished since the previous pump (ask [`MotionEngine::request_frame`] again).
    pub frame_ready: bool,
}

/// The composition's settings for [`MotionEngine::create_comp`], as EffectCraft's `comp.new` takes them.
#[derive(Clone, Debug, PartialEq)]
pub struct CompSettings {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// `hh:mm:ss:ff` shown for time 0 (`startTimecode`).
    pub start_timecode: String,
    /// Seconds.
    pub duration: f64,
    /// Red, green and blue, 0 to 1.
    pub background: [f32; 3],
}

impl Default for CompSettings {
    /// A 1920 x 1080, 30 fps, ten second composition on a black background.
    fn default() -> Self {
        Self { name: "Comp 1".to_owned(), width: 1920, height: 1080, fps: 30.0, start_timecode: "00:00:00:00".to_owned(), duration: 10.0, background: [0.0, 0.0, 0.0] }
    }
}

impl CompSettings {
    /// Whether the engine will take these settings as they are, or what is wrong.
    pub fn validate(&self) -> Result<(), MotionError> {
        let bad = |m: String| Err(MotionError::Settings(m));
        if self.name.trim().is_empty() {
            return bad("Enter a composition name.".to_owned());
        }
        let sides = 4..=limits::MAX_SIZE;
        if !sides.contains(&self.width) || !sides.contains(&self.height) {
            return bad(format!("Width and height must be {} to {} px.", sides.start(), sides.end()));
        }
        if !self.fps.is_finite() || !(limits::MIN_FPS..=limits::MAX_FPS).contains(&self.fps) {
            return bad(format!("Frame rate must be {} to {} fps.", limits::MIN_FPS, limits::MAX_FPS));
        }
        if !self.duration.is_finite() || self.duration <= 0.0 {
            return bad("Duration must be longer than zero.".to_owned());
        }
        if self.duration > MAX_DURATION_SECONDS {
            return bad(format!("Duration can be at most {MAX_DURATION_SECONDS} seconds."));
        }
        let rate = FrameRate::from_f64(self.fps);
        if parse_timecode(&self.start_timecode, rate, rate.supports_drop_frame(), 0).is_err() {
            return bad("Start time must be hh:mm:ss:ff.".to_owned());
        }
        if self.background.iter().any(|c| !c.is_finite() || !(0.0..=1.0).contains(c)) {
            return bad("The background colour is not valid.".to_owned());
        }
        Ok(())
    }
}

/// What a layer is, for showing it. 3D-only sources (camera, light, model) are all [`LayerKind::Other`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerKind {
    Footage,
    Comp,
    Solid,
    Text,
    Shape,
    Null,
    Other,
}

/// A layer of a composition, top of the stack first in [`CompInfo::layers`].
#[derive(Clone, Debug, PartialEq)]
pub struct LayerInfo {
    pub name: String,
    pub kind: LayerKind,
    /// Visible span in composition seconds.
    pub in_seconds: f64,
    pub out_seconds: f64,
}

/// A composition as the Motion screen shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct CompInfo {
    pub id: ItemId,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub start_timecode: String,
    pub duration_timecode: String,
    pub duration_seconds: f64,
    pub background: [f32; 3],
    pub layers: Vec<LayerInfo>,
}

struct Cached {
    comp: ItemId,
    revision: u64,
    seconds_bits: u64,
    max_side: u32,
    out: Rendered,
}

/// One EffectCraft [`Session`], driven only through its command API.
pub struct MotionEngine {
    session: Session,
    /// Bumped when something that can change pixels happened without the engine's own revision moving (a finished
    /// background job, a purge request).
    epoch: u64,
    /// The value of [`MotionEngine::revision`] at the previous [`MotionEngine::pump`].
    pumped_revision: u64,
    pending: Vec<Event>,
    dropped_events: usize,
    next_frame_id: u64,
    cache: Option<Cached>,
    /// The background renderer, started by the first [`MotionEngine::request_frame`].
    worker: Option<FrameWorker>,
    wake: Option<Wake>,
    /// The last background render that failed, so the same request is not queued again and again.
    failed: Option<(Key, Arc<MotionError>)>,
    frames_arrived: bool,
    stats: FrameStats,
}

impl Default for MotionEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionEngine {
    /// A new, empty session, fully wired by `effectcraft-host` (media, expressions, scripting, export).
    pub fn new() -> Self {
        Self {
            session: effectcraft_host::session(),
            epoch: 0,
            pumped_revision: 0,
            pending: Vec::new(),
            dropped_events: 0,
            next_frame_id: 1,
            cache: None,
            worker: None,
            wake: None,
            failed: None,
            frames_arrived: false,
            stats: FrameStats::default(),
        }
    }

    /// The session, read-only (project, history, queries).
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// A counter that never goes down and goes up whenever the project, the preferences or a finished background job
    /// may have changed what a frame shows. A frame cached under an older value is stale.
    ///
    /// It is the engine's own `Session::revision` (committed edits, undo and redo included) plus its preferences
    /// revision plus the adapter's epoch. Read-only queries such as `layer.tree` or `command.describe` do not move it.
    pub fn revision(&self) -> u64 {
        self.session.revision.saturating_add(self.session.prefs_revision).saturating_add(self.epoch)
    }

    /// Runs any EffectCraft command by its stable id, e.g. `layer.newSolid`.
    pub fn execute(&mut self, command: &'static str, params: Value) -> Result<Value, MotionError> {
        let answer = self.session.execute(command, params).map_err(|source| MotionError::Command { command, source });
        // Whether it worked or not, take what the command told the frontend, so the queue stays bounded.
        self.absorb_events();
        answer
    }

    /// The ids in [`COMMANDS_USED`] that the engine's command registry does not know; empty when all are present.
    /// Call it once at start-up (or in a test) to catch an engine update that renamed a command.
    pub fn verify_commands(&self) -> Result<(), Vec<&'static str>> {
        let missing: Vec<&'static str> = COMMANDS_USED.iter().copied().filter(|id| find_command(id).is_none()).collect();
        if missing.is_empty() { Ok(()) } else { Err(missing) }
    }

    /// Moves what the engine queued for a frontend into the adapter's own bounded queue, and acts at once on what
    /// concerns the adapter itself (a purge request empties its frame cache).
    fn absorb_events(&mut self) {
        let fresh = self.session.drain_events();
        if fresh.is_empty() {
            return;
        }
        if fresh.iter().any(|e| matches!(e, Event::PurgeCaches)) {
            self.cache = None;
            self.epoch += 1;
        }
        self.pending.extend(fresh);
        if self.pending.len() > MAX_PENDING_EVENTS {
            let excess = self.pending.len() - MAX_PENDING_EVENTS;
            self.pending.drain(..excess);
            self.dropped_events += excess;
        }
    }

    /// Advances the engine's background work and collects what it has to say. Call it regularly (once per UI frame is
    /// fine; it is cheap when idle): it polls finished background jobs and offloaded work, then reports what changed
    /// since the previous call. It never renders and never runs a command.
    pub fn pump(&mut self) -> Pump {
        let jobs = self.session.poll_jobs();
        let offload = self.session.poll_offload();
        let jobs_finished = jobs || offload;
        if jobs_finished {
            // A finished import or proxy can change pixels without a committed edit.
            self.epoch += 1;
        }
        self.absorb_events();
        self.collect_frames();
        let frame_ready = std::mem::take(&mut self.frames_arrived);
        let mut out = Pump { jobs_finished, frame_ready, dropped: std::mem::take(&mut self.dropped_events), ..Pump::default() };
        for event in std::mem::take(&mut self.pending) {
            match event {
                Event::Toast { message, error } => out.toasts.push(Toast { message, error }),
                Event::OpenComp(id) => out.open_comp = Some(id),
                Event::PurgeCaches => out.purged = true,
                Event::ProjectChanged { .. } => {}
                Event::OpenUrl(_) | Event::Frontend { .. } | Event::CopyImage { .. } => out.ignored += 1,
            }
        }
        let now = self.revision();
        out.changed = now != self.pumped_revision || jobs_finished || out.purged || frame_ready;
        self.pumped_revision = now;
        out
    }

    /// The current time of `comp`, in composition seconds (what the engine keeps as the playhead).
    pub fn time(&self, comp: ItemId) -> Result<f64, MotionError> {
        if self.session.project.comp(comp).is_none() {
            return Err(MotionError::NoComp);
        }
        Ok(self.session.time_of(comp).seconds())
    }

    /// Moves `comp`'s current time to `seconds`. The engine snaps it to a whole frame and keeps it inside the
    /// composition; the time actually set is returned. Time is editor state, not an edit: it does not enter the undo
    /// history and does not change [`MotionEngine::revision`], but a frame rendered at the new time differs.
    pub fn set_time(&mut self, comp: ItemId, seconds: f64) -> Result<f64, MotionError> {
        if !seconds.is_finite() {
            return Err(MotionError::Settings("The time must be a finite number of seconds.".to_owned()));
        }
        if self.session.project.comp(comp).is_none() {
            return Err(MotionError::NoComp);
        }
        self.session.set_time_of(comp, Tick::from_seconds_f64(seconds));
        self.absorb_events();
        Ok(self.session.time_of(comp).seconds())
    }

    /// [`MotionEngine::render_cached`] at the composition's current time ([`MotionEngine::time`]).
    pub fn render_current(&mut self, comp: ItemId, max_side: u32) -> Result<Rendered, MotionError> {
        let seconds = self.time(comp)?;
        self.render_cached(comp, seconds, max_side)
    }

    /// Creates a composition with EffectCraft's `comp.new` command and opens it. Returns its item id.
    /// The settings are checked first ([`CompSettings::validate`]).
    pub fn create_comp(&mut self, settings: &CompSettings) -> Result<ItemId, MotionError> {
        settings.validate()?;
        let answer = self.execute(
            command::COMP_NEW,
            json!({
                "name": settings.name.trim(),
                "width": settings.width,
                "height": settings.height,
                "frameRate": settings.fps,
                "startTimecode": settings.start_timecode,
                "duration": settings.duration,
                "background": settings.background,
            }),
        )?;
        answer.get("comp").and_then(Value::as_u64).map(ItemId).ok_or(MotionError::NoCompId(command::COMP_NEW))
    }

    /// Makes `comp` the active composition with EffectCraft's `comp.open` command.
    pub fn select_comp(&mut self, comp: ItemId) -> Result<(), MotionError> {
        if self.session.project.comp(comp).is_none() {
            return Err(MotionError::NoComp);
        }
        self.execute(command::COMP_OPEN, json!({ "comp": comp.0 })).map(|_| ())
    }

    /// Adds a solid layer to the active composition with EffectCraft's `layer.newSolid` command.
    /// `color` is `#rrggbb`. Returns the command's answer.
    pub fn add_solid(&mut self, name: &str, color: &str) -> Result<Value, MotionError> {
        self.execute(command::LAYER_NEW_SOLID, json!({ "name": name, "color": color }))
    }

    /// Every composition of the project, by id, with its name.
    pub fn comps(&self) -> Vec<(ItemId, String)> {
        let project = &self.session.project;
        let mut out: Vec<(ItemId, String)> = project.comps().filter_map(|(id, _)| project.item(*id).map(|it| (*id, it.name.clone()))).collect();
        out.sort_by_key(|(id, _)| id.0);
        out
    }

    /// The active composition, or `None` while there is none.
    pub fn active_comp(&self) -> Option<CompInfo> {
        self.comp_info(self.session.active_comp_id()?)
    }

    /// `comp` as the Motion screen shows it.
    pub fn comp_info(&self, comp: ItemId) -> Option<CompInfo> {
        let project = &self.session.project;
        let c = project.comp(comp)?;
        let name = project.item(comp)?.name.clone();
        let rate = c.frame_rate;
        let layers = c
            .layers
            .iter()
            .map(|l| LayerInfo {
                name: l.name.clone(),
                kind: match l.source {
                    LayerSource::Footage { .. } => LayerKind::Footage,
                    LayerSource::Comp { .. } => LayerKind::Comp,
                    LayerSource::Solid { .. } => LayerKind::Solid,
                    LayerSource::Text => LayerKind::Text,
                    LayerSource::Shape => LayerKind::Shape,
                    LayerSource::Null => LayerKind::Null,
                    _ => LayerKind::Other,
                },
                in_seconds: l.in_point.seconds(),
                out_seconds: l.out_point.seconds(),
            })
            .collect();
        Some(CompInfo {
            id: comp,
            name,
            width: c.width,
            height: c.height,
            fps: rate.as_f64(),
            start_timecode: format_timecode_frames(rate.frame_at(c.display_start), rate, false),
            duration_timecode: format_timecode_frames(rate.frame_at(c.duration), rate, false),
            duration_seconds: c.duration.seconds(),
            background: c.background,
            layers,
        })
    }

    /// Renders composition time `seconds` with `Session::render_rgba8`, scaled so the longest side is at most
    /// `max_side` pixels (0 = full size). Never cached; see [`MotionEngine::render_cached`].
    pub fn render_frame(&self, comp: ItemId, seconds: f64, max_side: u32) -> Result<Frame, MotionError> {
        if !seconds.is_finite() {
            return Err(MotionError::Settings("The time must be a finite number of seconds.".to_owned()));
        }
        let (width, height, rgba) = self.session.render_rgba8(comp, Tick::from_seconds_f64(seconds), max_side).map_err(MotionError::Render)?;
        Ok(Frame { width, height, rgba })
    }

    /// Asks for the frame of `comp` at `seconds`, scaled so its longest side is at most `max_side` pixels (0 = full
    /// size), **without waiting for it**. The pixels are rendered on a background worker; the caller (the UI thread) only
    /// ever does a cache lookup and, at most, queues a job.
    ///
    /// - The same frame is never rendered twice: a cache hit is [`FrameStatus::Ready`]; a frame already running or waiting
    ///   is not queued again; one that failed is not retried until the project, time or size changes.
    /// - Latest wins: one render runs and one waits. A newer request replaces the waiting one, which is never rendered.
    /// - Meanwhile [`FrameStatus::Pending`] carries the newest frame of the same composition to keep showing.
    ///
    /// Call it again when the callback of [`MotionEngine::set_frame_wake`] runs or [`Pump::frame_ready`] is set.
    pub fn request_frame(&mut self, comp: ItemId, seconds: f64, max_side: u32) -> FrameStatus {
        match self.try_request_frame(comp, seconds, max_side) {
            Ok(status) => status,
            Err(e) => FrameStatus::Failed(Arc::new(e)),
        }
    }

    /// [`MotionEngine::request_frame`] at the composition's current time ([`MotionEngine::time`]).
    pub fn request_current(&mut self, comp: ItemId, max_side: u32) -> FrameStatus {
        match self.time(comp) {
            Ok(seconds) => self.request_frame(comp, seconds, max_side),
            Err(e) => FrameStatus::Failed(Arc::new(e)),
        }
    }

    fn try_request_frame(&mut self, comp: ItemId, seconds: f64, max_side: u32) -> Result<FrameStatus, MotionError> {
        if !seconds.is_finite() {
            return Err(MotionError::Settings("The time must be a finite number of seconds.".to_owned()));
        }
        if self.session.project.comp(comp).is_none() {
            return Err(MotionError::NoComp);
        }
        self.collect_frames();
        let key: Key = (comp, self.revision(), seconds.to_bits(), max_side);
        if let Some(c) = &self.cache
            && (c.comp, c.revision, c.seconds_bits, c.max_side) == key
        {
            self.stats.cache_hits += 1;
            return Ok(FrameStatus::Ready(c.out.clone()));
        }
        if let Some((failed_key, error)) = &self.failed
            && *failed_key == key
        {
            self.stats.duplicates += 1;
            return Ok(FrameStatus::Failed(error.clone()));
        }
        let stale = self.cache.as_ref().filter(|c| c.comp == comp).map(|c| c.out.clone());
        self.ensure_worker()?;
        let worker = self.worker.as_ref().ok_or_else(|| MotionError::Worker("not running".to_owned()))?;
        if worker.has(key) {
            self.stats.duplicates += 1;
            return Ok(FrameStatus::Pending { stale });
        }
        // The job owns clones of the project snapshot and the layer cache; the session itself stays here.
        let job = self.session.thumbnail_job(comp, Tick::from_seconds_f64(seconds), max_side).ok_or(MotionError::NoComp)?;
        if worker.submit(key, job) {
            self.stats.superseded += 1;
        }
        self.stats.submitted += 1;
        Ok(FrameStatus::Pending { stale })
    }

    /// Starts the background renderer, or starts it again if its thread is gone.
    fn ensure_worker(&mut self) -> Result<(), MotionError> {
        if self.worker.as_ref().is_some_and(FrameWorker::alive) {
            return Ok(());
        }
        let worker = FrameWorker::spawn().map_err(MotionError::Worker)?;
        worker.set_wake(self.wake.clone());
        self.worker = Some(worker);
        Ok(())
    }

    /// Takes the frames the worker finished into the frame cache (or the failure memory). Returns whether any arrived.
    fn collect_frames(&mut self) -> bool {
        let done = match &self.worker {
            Some(worker) => worker.take_done(),
            None => return false,
        };
        if done.is_empty() {
            return false;
        }
        for d in done {
            match d.result {
                Ok(frame) => self.accept_frame(d.key, frame, d.render_ms),
                Err(failure) => {
                    self.stats.failed += 1;
                    let error = match failure {
                        frames::Failure::Panicked => MotionError::RenderPanicked,
                        frames::Failure::NoPixels => MotionError::Render(EngineError::Other("There is no frame to show: the project was closed.".to_owned())),
                    };
                    self.failed = Some((d.key, Arc::new(error)));
                }
            }
        }
        self.frames_arrived = true;
        true
    }

    fn accept_frame(&mut self, key: Key, frame: Frame, render_ms: f64) {
        self.stats.completed += 1;
        if self.failed.as_ref().is_some_and(|(k, _)| *k == key) {
            self.failed = None;
        }
        // An older render of the same composition never replaces a newer cached frame.
        if self.cache.as_ref().is_some_and(|c| c.comp == key.0 && c.revision > key.1) {
            return;
        }
        let out = Rendered { frame: Arc::new(frame), frame_id: self.next_frame_id, render_ms };
        self.next_frame_id += 1;
        self.cache = Some(Cached { comp: key.0, revision: key.1, seconds_bits: key.2, max_side: key.3, out });
    }

    /// Sets what runs on the worker thread each time a frame has been rendered (the Motion screen asks for a repaint).
    /// It must be quick and must not call back into this engine.
    pub fn set_frame_wake(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        let wake: Wake = Arc::new(wake);
        if let Some(worker) = &self.worker {
            worker.set_wake(Some(wake.clone()));
        }
        self.wake = Some(wake);
    }

    /// Whether a background frame is running, waiting, or finished but not yet collected.
    pub fn render_busy(&self) -> bool {
        self.worker.as_ref().is_some_and(FrameWorker::busy)
    }

    /// How [`MotionEngine::request_frame`] has been served so far.
    pub fn frame_stats(&self) -> FrameStats {
        self.stats
    }

    /// [`MotionEngine::render_frame`], kept: asked again for the same composition, time and size with no command in
    /// between (no edit, no finished job, no purge), it returns the same frame (same `frame_id`) without rendering. A panic inside the engine becomes
    /// [`MotionError::RenderPanicked`].
    pub fn render_cached(&mut self, comp: ItemId, seconds: f64, max_side: u32) -> Result<Rendered, MotionError> {
        let revision = self.revision();
        let key = (comp, revision, seconds.to_bits(), max_side);
        if let Some(c) = &self.cache
            && (c.comp, c.revision, c.seconds_bits, c.max_side) == key
        {
            return Ok(c.out.clone());
        }
        let started = Instant::now();
        let frame = catch_unwind(AssertUnwindSafe(|| self.render_frame(comp, seconds, max_side))).map_err(|_| MotionError::RenderPanicked)??;
        let out = Rendered { frame: Arc::new(frame), frame_id: self.next_frame_id, render_ms: started.elapsed().as_secs_f64() * 1000.0 };
        self.next_frame_id += 1;
        self.cache = Some(Cached { comp, revision, seconds_bits: key.2, max_side, out: out.clone() });
        Ok(out)
    }
}
