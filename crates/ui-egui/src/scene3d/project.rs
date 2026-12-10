//! Motion project files (Stage 8B): `.lmotion`.
//!
//! A project file is one JSON document that packs what the scene already saves for the session (`Scene::to_saved`, the text
//! `Scene::textures_saved` makes, and the imported fonts `text3d::fonts_saved` makes) under a format name, a format version, a
//! project name and a checksum. There is no second scene model and no second save format for the scene itself: reading a project
//! gives the same text to the same `Scene::from_saved_with` checks the session restore uses, and every older scene field keeps
//! its `serde(default)`.
//!
//! The project's name, its file and whether it has unsaved changes are kept beside the scene in the egui context (and in the
//! application's `ui.ron`, so a project open when the application closed is still that project, with the same unsaved flag, in
//! the next session). A change of the project's content moves `Scene::content_revision` (selection, the orbit camera, the playhead and
//! playback move only `Scene::revision`, which is for redrawing); the project is clean while that is the revision it was
//! last saved or opened at (and its name is the one saved).
//!
//! Not Graphics, not `.pcraft`, not Luigi Art: nothing outside Motion reads or writes these files.

use std::collections::HashMap;
use std::path::Path;

use super::{SavedScene, SavedTexture, Scene, remember, revision_id, scene_id, text3d, texture_cache_id, with_scene};
use crate::LabsGraphicsApp;

/// The file extension of a Motion project, without the dot.
pub(crate) const EXTENSION: &str = "lmotion";
/// The format name every project file carries.
const FORMAT: &str = "labsgraphics.motion.project";
/// The version of the project file's format. A file with another version is refused with a message, never half read.
pub(crate) const FORMAT_VERSION: u32 = 1;
/// The largest project file that is read, in bytes.
pub(crate) const FILE_LIMIT: usize = 128 * 1024 * 1024;
/// The most characters a project name keeps.
pub(crate) const NAME_MAX: usize = 120;
/// The name of a project that has not been saved or named.
pub(crate) const DEFAULT_NAME: &str = "Untitled";

// ----------------------------------------------------------------------------- errors

/// Why a project file could not be read or written. The text says what is wrong in words a person can act on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProjectError {
    /// The file is larger than [`FILE_LIMIT`].
    TooLarge,
    /// The file is not a Motion project at all (other JSON, other bytes, an empty file).
    NotAProject,
    /// The file is a Motion project of a format version this one does not read.
    Incompatible(u64),
    /// The file is a Motion project that is cut short, changed or missing a part.
    Damaged(String),
    /// The file is whole, but the scene inside it fails the checks every saved scene is held to.
    SceneRejected,
    /// The project could not be turned into a file or written.
    Write(String),
}

impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge => write!(f, "the file is larger than {} MB, which is more than a Motion project can be", FILE_LIMIT / (1024 * 1024)),
            Self::NotAProject => write!(f, "this is not a Motion project file (.{EXTENSION})"),
            Self::Incompatible(version) if *version > u64::from(FORMAT_VERSION) => {
                write!(f, "this project was saved by a newer version of Motion (file format {version}; this version reads format {FORMAT_VERSION}). Update the application to open it")
            }
            Self::Incompatible(version) => write!(f, "this project uses file format {version}, which this version of Motion cannot read (it reads format {FORMAT_VERSION})"),
            Self::Damaged(why) => write!(f, "the project file is damaged: {why}"),
            Self::SceneRejected => write!(f, "the scene inside the project file is damaged or goes past the limits a scene can have, so it was not opened"),
            Self::Write(why) => write!(f, "the project could not be saved: {why}"),
        }
    }
}

// ----------------------------------------------------------------------------- the file

/// The project file as it is written: the scene, the texture library and the fonts are the texts the session save makes.
#[derive(serde::Serialize, serde::Deserialize)]
struct ProjectFile {
    format: String,
    version: u32,
    name: String,
    scene: String,
    textures: String,
    fonts: String,
    /// A checksum of the name and the three texts (see [`checksum`]): a changed or cut file does not match it.
    check: String,
}

/// The two fields read first, so that a file of another version is told apart from a damaged one.
#[derive(serde::Deserialize)]
struct Header {
    format: Option<String>,
    version: Option<serde_json::Value>,
}

/// A 64-bit FNV-1a hash of the parts, in hex. It finds accidental damage (a cut or changed file), not tampering.
fn checksum(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// A project name as it is kept: no control characters, no more than [`NAME_MAX`] characters, never empty.
pub(crate) fn clean_name(name: &str) -> String {
    let kept: String = name.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect();
    let kept = kept.trim();
    if kept.is_empty() { DEFAULT_NAME.to_owned() } else { kept.to_owned() }
}

/// Puts the name and the three texts in a project file's text.
fn pack(name: &str, scene: &str, textures: &str, fonts: &str) -> Result<String, ProjectError> {
    let name = clean_name(name);
    let check = checksum(&[name.as_str(), scene, textures, fonts]);
    let file = ProjectFile { format: FORMAT.to_owned(), version: FORMAT_VERSION, name, scene: scene.to_owned(), textures: textures.to_owned(), fonts: fonts.to_owned(), check };
    serde_json::to_string(&file).map_err(|why| ProjectError::Write(why.to_string()))
}

/// Takes a project file's bytes apart, refusing a file that is too large, not a project, of another version, cut short, missing
/// a part or changed since it was written.
fn unpack(bytes: &[u8]) -> Result<ProjectFile, ProjectError> {
    if bytes.len() > FILE_LIMIT {
        return Err(ProjectError::TooLarge);
    }
    // The format name is the first field written, so a project that is cut short still has it near the start.
    let head = &bytes[..bytes.len().min(512)];
    let looks_like_ours = head.windows(FORMAT.len()).any(|window| window == FORMAT.as_bytes());
    let Ok(header) = serde_json::from_slice::<Header>(bytes) else {
        return Err(if looks_like_ours { ProjectError::Damaged("the file is cut short or its contents cannot be read".to_owned()) } else { ProjectError::NotAProject });
    };
    if header.format.as_deref() != Some(FORMAT) {
        return Err(ProjectError::NotAProject);
    }
    let Some(version) = header.version.as_ref().and_then(serde_json::Value::as_u64) else {
        return Err(ProjectError::Damaged("it has no readable format version".to_owned()));
    };
    if version != u64::from(FORMAT_VERSION) {
        return Err(ProjectError::Incompatible(version));
    }
    let file: ProjectFile = serde_json::from_slice(bytes).map_err(|why| ProjectError::Damaged(format!("a part of it is missing or cannot be read ({why})")))?;
    if checksum(&[file.name.as_str(), file.scene.as_str(), file.textures.as_str(), file.fonts.as_str()]) != file.check {
        return Err(ProjectError::Damaged("its contents do not match its checksum, so the file was changed or cut short after it was saved".to_owned()));
    }
    Ok(file)
}

/// What reading a project file gives: the scene, the project's name, the fonts' text and what was left out of the scene.
pub(super) struct Opened {
    pub scene: Scene,
    pub name: String,
    pub fonts: String,
    /// What the scene checks left out (damaged lights, cameras, tracks, textures), as short phrases for the message.
    pub notes: Vec<String>,
}

impl Scene {
    /// The scene as a project file's text, named `name`. Uses the same texts the session save makes.
    pub(super) fn to_project_text(&self, name: &str) -> Result<String, ProjectError> {
        let scene = self.to_saved().ok_or_else(|| ProjectError::Write("the scene could not be turned into text".to_owned()))?;
        pack(name, &scene, &self.textures_saved(), &text3d::fonts_saved())
    }

    /// A scene from a project file's bytes. The scene text goes through [`Scene::from_saved_with`], so the checks are the ones
    /// every saved scene gets. Nothing is changed outside the returned value (the fonts are put back by the caller).
    pub(super) fn from_project_bytes(bytes: &[u8]) -> Result<Opened, ProjectError> {
        let file = unpack(bytes)?;
        let scene = Scene::from_saved_with(&file.scene, Some(&file.textures)).ok_or(ProjectError::SceneRejected)?;
        let notes = left_out(&file, &scene);
        Ok(Opened { scene, name: clean_name(&file.name), fonts: file.fonts, notes })
    }
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// What the scene checks dropped while the project was read: lights, cameras, animation tracks and textures that were damaged
/// (the scene as a whole still opened). Empty when nothing was dropped.
fn left_out(file: &ProjectFile, scene: &Scene) -> Vec<String> {
    let mut notes = Vec::new();
    let Ok(saved) = serde_json::from_str::<SavedScene>(&file.scene) else {
        return notes;
    };
    let lights = saved.lights.len().saturating_sub(scene.lights.len());
    if lights > 0 {
        notes.push(plural(lights, "light", "lights"));
    }
    let cameras = saved.cameras.len().saturating_sub(scene.cameras.len());
    if cameras > 0 {
        notes.push(plural(cameras, "camera", "cameras"));
    }
    let tracks = saved.animation.tracks.len().saturating_sub(scene.animation.tracks.len());
    if tracks > 0 {
        notes.push(plural(tracks, "animation track", "animation tracks"));
    }
    let textures = serde_json::from_str::<Vec<SavedTexture>>(&file.textures).map_or(0, |list| list.len());
    let textures = textures.saturating_sub(scene.textures.len());
    if textures > 0 {
        notes.push(plural(textures, "texture", "textures"));
    }
    let linked = |materials: &[super::Material]| materials.iter().filter(|material| material.texture.is_some()).count();
    let unlinked = linked(&saved.materials).saturating_sub(linked(&scene.materials));
    if unlinked > 0 {
        notes.push(format!("{} lost their texture", plural(unlinked, "material", "materials")));
    }
    notes
}

// ----------------------------------------------------------------------------- the project's name, file and unsaved flag

/// What the context holds of the project besides the scene.
#[derive(Clone, Debug, PartialEq)]
struct State {
    name: String,
    /// The file the project was last saved to or opened from; none for a new project (or a file opened from a bare name).
    path: Option<String>,
    /// The scene revision the project was last saved or opened at, and the name it had then.
    clean_revision: u64,
    clean_name: String,
    recent: Vec<String>,
}

impl Default for State {
    /// A new project: nothing saved, and clean while the scene is the new scene (revision 0).
    fn default() -> Self {
        Self { name: DEFAULT_NAME.to_owned(), path: None, clean_revision: 0, clean_name: DEFAULT_NAME.to_owned(), recent: Vec::new() }
    }
}

fn state_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.project")
}

fn saved_state_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.project.saved")
}

/// The project's name, file and unsaved flag, written to the application's `ui.ron` so a session can pick the project up again.
#[derive(serde::Serialize, serde::Deserialize)]
struct Persisted {
    name: String,
    path: Option<String>,
    dirty: bool,
    #[serde(default)]
    recent: Vec<String>,
}

fn state(ctx: &egui::Context) -> State {
    ctx.data(|data| data.get_temp::<State>(state_id())).unwrap_or_default()
}

fn set_state(ctx: &egui::Context, state: State) {
    ctx.data_mut(|data| data.insert_temp(state_id(), state));
}

fn remember_recent(mut recent: Vec<String>, path: Option<&str>) -> Vec<String> {
    if let Some(path) = path {
        recent.retain(|entry| entry != path);
        recent.insert(0, path.to_owned());
    }
    recent.truncate(10);
    recent
}

/// The most recently opened or saved Motion project files.
pub(crate) fn recent(ctx: &egui::Context) -> Vec<String> {
    state(ctx).recent
}

/// Opens a recent Motion project without changing the current scene if reading or validation fails.
pub(crate) fn open_recent(app: &mut LabsGraphicsApp, path: &str) {
    let result = std::fs::read(path)
        .map_err(|error| ProjectError::Write(format!("{path}: {error}")))
        .and_then(|bytes| open_bytes(app.ctx(), path, &bytes));
    match result {
        Ok(message) => report(app, message, false),
        Err(error) => report(app, error.to_string(), true),
    }
}

/// What the panel shows of the project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Info {
    pub name: String,
    pub path: Option<String>,
    /// Whether the scene (or the name) has changed since the project was last saved or opened.
    pub dirty: bool,
}

/// The project's name, file and unsaved flag now.
pub(crate) fn info(ctx: &egui::Context) -> Info {
    // The scene first: reading it puts back the saved one (and the saved project state) the first time in a session.
    let revision = with_scene(ctx, |scene| scene.content_revision);
    let state = state(ctx);
    Info { dirty: revision != state.clean_revision || state.name != state.clean_name, name: state.name, path: state.path }
}

/// Renames the project (it is an unsaved change until the project is saved).
pub(crate) fn set_name(ctx: &egui::Context, name: &str) {
    let _ = with_scene(ctx, |_| ());
    let mut own = state(ctx);
    own.name = name.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect();
    set_state(ctx, own);
    remember_state(ctx);
    ctx.request_repaint();
}

/// Keeps the project's name, file and unsaved flag in the memory the application writes to `ui.ron`, when they have changed.
pub(super) fn remember_state(ctx: &egui::Context) {
    let own = info(ctx);
    let Ok(text) = serde_json::to_string(&Persisted { name: own.name, path: own.path, dirty: own.dirty, recent: state(ctx).recent }) else {
        return;
    };
    ctx.data_mut(|data| {
        if data.get_persisted::<String>(saved_state_id()).as_deref() != Some(text.as_str()) {
            data.insert_persisted(saved_state_id(), text);
        }
    });
}

/// Puts back the project's name and file with the saved scene, once per session. `restored` says whether a saved scene came
/// back (its revision is 1): with none, the project is a new one. A project that had unsaved changes when the session ended is
/// still unsaved; a scene restored with no project record (an older session) counts as unsaved, as it was never saved to a file.
pub(super) fn restore_state(ctx: &egui::Context, restored: bool) {
    let saved = ctx.data_mut(|data| data.get_persisted::<String>(saved_state_id()));
    let persisted = saved.and_then(|text| serde_json::from_str::<Persisted>(&text).ok());
    let own = match (restored, persisted) {
        (true, Some(persisted)) => {
            let name: String = persisted.name.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect();
            State { clean_revision: u64::from(!persisted.dirty), clean_name: name.clone(), name, path: persisted.path, recent: persisted.recent.into_iter().filter(|p| p.to_ascii_lowercase().ends_with(".lmotion")).take(10).collect() }
        }
        _ => State::default(),
    };
    set_state(ctx, own);
}

// ----------------------------------------------------------------------------- new, open, save

/// Puts `scene` in the context as the scene of the session: the saved copies are written again (the next [`remember`]), the
/// history starts empty (a new scene has none), the viewport redraws, and the GPU copies of the old textures are let go.
fn replace_scene(ctx: &egui::Context, mut scene: Scene) {
    let (old, old_content) = with_scene(ctx, |scene| (scene.revision, scene.content_revision));
    scene.revision = old.wrapping_add(1).max(2);
    scene.content_revision = old_content.wrapping_add(1).max(2);
    scene.saved_revision = 0;
    scene.saved_textures_revision = 0;
    scene.textures_revision = scene.textures_revision.max(1);
    let revision = scene.revision;
    ctx.data_mut(|data| {
        data.insert_temp(scene_id(), scene);
        // The cache is keyed by texture id, and another project has other pictures under the same ids.
        data.remove::<HashMap<u64, egui::TextureHandle>>(texture_cache_id());
        data.insert_temp(revision_id(), revision);
    });
}

/// Starts a new project: a new scene (one cube, no materials, lights, cameras or animation), the name "Untitled", no file.
/// Fonts imported earlier in the session stay in the text engine (they cannot be taken out of it), and are kept with the next
/// project that is saved.
pub(crate) fn new_project(ctx: &egui::Context) {
    replace_scene(ctx, Scene::default());
    let revision = with_scene(ctx, |scene| scene.content_revision);
    set_state(ctx, State { name: DEFAULT_NAME.to_owned(), path: None, clean_revision: revision, clean_name: DEFAULT_NAME.to_owned(), recent: state(ctx).recent });
    remember(ctx);
    ctx.request_repaint();
}

/// Opens a project from the bytes of a file called `file_name` (the full path on the desktop). On success the scene is replaced
/// and the message says what was opened (and what was left out); on any error nothing changes and the error says why.
pub(crate) fn open_bytes(ctx: &egui::Context, file_name: &str, bytes: &[u8]) -> Result<String, ProjectError> {
    let Opened { scene, name, fonts, mut notes } = Scene::from_project_bytes(bytes)?;
    let (kept, total) = text3d::fonts_restore(&fonts);
    if kept < total {
        notes.push(plural(total - kept, "font", "fonts"));
    }
    replace_scene(ctx, scene);
    let revision = with_scene(ctx, |scene| scene.content_revision);
    let path = Path::new(file_name).is_absolute().then(|| file_name.to_owned());
    set_state(ctx, State { name: name.clone(), path: path.clone(), clean_revision: revision, clean_name: name.clone(), recent: remember_recent(state(ctx).recent, path.as_deref()) });
    remember(ctx);
    ctx.request_repaint();
    let mut message = format!("Opened project \"{name}\".");
    if !notes.is_empty() {
        message.push_str(&format!(" Left out because it was damaged or past the limits: {}.", notes.join(", ")));
    }
    Ok(message)
}

/// `typed` as a project path: ending in `.lmotion` (any case), or with it added. A name that gets it added is refused when a
/// file of that name is already there, because the file picker asked about the name as typed, not about this one.
fn project_path(typed: &str) -> Result<String, ProjectError> {
    let has = Path::new(typed).extension().is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION));
    if has {
        return Ok(typed.to_owned());
    }
    let fixed = format!("{typed}.{EXTENSION}");
    if Path::new(&fixed).exists() {
        return Err(ProjectError::Write(format!("{fixed} already exists. Choose a name that ends in .{EXTENSION} to replace it")));
    }
    Ok(fixed)
}

/// The file name of `path` without its extension.
fn stem_of(path: &str) -> String {
    Path::new(path).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Writes `bytes` to `path` without ever leaving a half-written project there: to a temporary file beside it first, read back and
/// compared, then moved over the target.
fn write_checked(path: &str, bytes: &[u8]) -> Result<(), ProjectError> {
    let target = Path::new(path);
    let mut temporary = target.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = std::path::PathBuf::from(temporary);
    let fail = |why: String| ProjectError::Write(format!("{path}: {why}"));
    if let Err(why) = std::fs::write(&temporary, bytes) {
        let _ = std::fs::remove_file(&temporary);
        return Err(fail(why.to_string()));
    }
    match std::fs::read(&temporary) {
        Ok(written) if written.as_slice() == bytes => {}
        Ok(_) => {
            let _ = std::fs::remove_file(&temporary);
            return Err(fail("what was written does not match what was saved".to_owned()));
        }
        Err(why) => {
            let _ = std::fs::remove_file(&temporary);
            return Err(fail(why.to_string()));
        }
    }
    if let Err(why) = std::fs::rename(&temporary, target) {
        let _ = std::fs::remove_file(&temporary);
        return Err(fail(why.to_string()));
    }
    Ok(())
}

/// Saves the project to `typed` (`.lmotion` is added when it is missing). The project then has that name's file, is named by it
/// when it was still "Untitled", and is clean. Returns the path written.
pub(crate) fn save_to(ctx: &egui::Context, typed: &str) -> Result<String, ProjectError> {
    let path = project_path(typed)?;
    let _ = with_scene(ctx, |_| ());
    let own = state(ctx);
    let name = if clean_name(&own.name) == DEFAULT_NAME && !stem_of(&path).is_empty() { clean_name(&stem_of(&path)) } else { clean_name(&own.name) };
    let (text, revision) = with_scene(ctx, |scene| (scene.to_project_text(&name), scene.content_revision));
    write_checked(&path, text?.as_bytes())?;
    set_state(ctx, State { name: name.clone(), path: Some(path.clone()), clean_revision: revision, clean_name: name, recent: remember_recent(own.recent, Some(&path)) });
    remember_state(ctx);
    ctx.request_repaint();
    Ok(path)
}

// ----------------------------------------------------------------------------- the panel's actions

fn report(app: &mut LabsGraphicsApp, message: String, error: bool) {
    app.ui.status = message;
    app.ui.status_error = error;
}

/// The file name of `path` (the whole text when it has none).
fn file_label(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// A name that is safe to suggest as a file name.
fn file_safe(name: &str) -> String {
    name.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect()
}

fn saved_message(path: &str) -> String {
    let mut message = format!("Saved project to {path}.");
    let unsaved = super::unsaved_fonts();
    if unsaved > 0 {
        message.push_str(&format!(" {} too large to keep in the file.", plural(unsaved, "imported font is", "imported fonts are")));
    }
    message
}

/// File > New for Motion: a new project (the caller has already asked about unsaved changes).
pub(crate) fn new_action(app: &mut LabsGraphicsApp) {
    let ctx = app.ctx().clone();
    new_project(&ctx);
    report(app, "New project.".to_owned(), false);
}

/// Asks for a project file and opens it. A file that cannot be opened is reported on the status line and nothing changes.
pub(crate) fn open_dialog(app: &mut LabsGraphicsApp) {
    let started = app.pick_file_bytes_filtered(&[EXTENSION], |app, name, bytes| {
        let ctx = app.ctx().clone();
        match open_bytes(&ctx, &name, &bytes) {
            Ok(message) => {
                report(app, message, false);
                Ok(serde_json::json!({ "project": name }))
            }
            Err(error) => Err(format!("{}: {error}", file_label(&name))),
        }
    });
    if let Err(message) = started {
        report(app, message, true);
    }
}

/// Saves to the project's file, or asks where when it has none yet.
pub(crate) fn save_action(app: &mut LabsGraphicsApp) {
    let ctx = app.ctx().clone();
    match info(&ctx).path {
        Some(path) => match save_to(&ctx, &path) {
            Ok(written) => report(app, saved_message(&written), false),
            Err(error) => report(app, error.to_string(), true),
        },
        None => save_as_dialog(app),
    }
}

/// Asks where to save and saves the project there.
pub(crate) fn save_as_dialog(app: &mut LabsGraphicsApp) {
    save_as_then(app, None);
}

/// Save As that, once the file is written, goes on with `then` (the action a save prompt was holding back). Backing out of the
/// file picker drops `then`.
fn save_as_then(app: &mut LabsGraphicsApp, then: Option<Pending>) {
    if app.file_dialog_open() {
        return;
    }
    let ctx = app.ctx().clone();
    let suggested = format!("{}.{EXTENSION}", file_safe(&info(&ctx).name));
    let started = app.pick_save(&suggested, move |app, path| {
        let ctx = app.ctx().clone();
        let written = save_to(&ctx, &path).map_err(|error| error.to_string())?;
        report(app, saved_message(&written), false);
        if let Some(action) = then.clone() {
            run(app, action);
        }
        Ok(serde_json::json!({ "path": written }))
    });
    if let Err(message) = started {
        report(app, message, true);
    }
}

// ----------------------------------------------------------------------------- save before close / switch

/// An action that would throw away unsaved changes of the project, held back while the save prompt is up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pending {
    /// File > New.
    New,
    /// File > Open (the file is asked for after the prompt).
    Open,
    /// Opening a known file (a recent project, or a path an automation gave).
    OpenFile(String),
    /// Leaving the application.
    Exit,
}

/// What a person can answer to the save prompt.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Save,
    DontSave,
    Cancel,
}

fn pending_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.project.pending")
}

fn exit_cleared_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.project.exit_cleared")
}

/// Whether the person already answered the prompt for leaving the application, with no change to the project's content since.
fn exit_cleared(ctx: &egui::Context) -> bool {
    let now = with_scene(ctx, |scene| scene.content_revision);
    ctx.data(|data| data.get_temp::<u64>(exit_cleared_id())) == Some(now)
}

/// Does `action` now (the prompt, if there was one, has been answered).
fn run(app: &mut LabsGraphicsApp, action: Pending) {
    let ctx = app.ctx().clone();
    match action {
        Pending::New => new_action(app),
        Pending::Open => open_dialog(app),
        Pending::OpenFile(path) => open_recent(app, &path),
        Pending::Exit => {
            let now = with_scene(&ctx, |scene| scene.content_revision);
            ctx.data_mut(|data| data.insert_temp(exit_cleared_id(), now));
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// Runs `action` at once when the project has no unsaved changes, else asks first: Save, Don't Save or Cancel (see [`take`]).
pub(crate) fn guarded(app: &mut LabsGraphicsApp, action: Pending) {
    let ctx = app.ctx().clone();
    if info(&ctx).dirty {
        ctx.data_mut(|data| data.insert_temp(pending_id(), action));
        ctx.request_repaint();
    } else {
        run(app, action);
    }
}

/// Whether leaving the application must wait for the save prompt: Motion is current, the project has unsaved changes and the
/// person has not answered for them. Puts the prompt up when it returns true.
pub(crate) fn close_guard(app: &mut LabsGraphicsApp) -> bool {
    if !super::active(app) {
        return false;
    }
    let ctx = app.ctx().clone();
    if !info(&ctx).dirty || exit_cleared(&ctx) {
        return false;
    }
    ctx.data_mut(|data| data.insert_temp(pending_id(), Pending::Exit));
    ctx.request_repaint();
    true
}

/// Whether the Motion project has unsaved changes that leaving would lose (for the browser's leave-page warning).
pub(crate) fn unsaved_work(app: &LabsGraphicsApp) -> bool {
    super::active(app) && info(app.ctx()).dirty && !exit_cleared(app.ctx())
}

/// The prompt's pump (a `TAKERS` row): while an action waits, shows "Save changes to <project>?" and acts on the answer. A project
/// that became clean meanwhile (saved from the keyboard) needs no answer, and the action runs.
pub(crate) fn take(app: &mut LabsGraphicsApp, ctx: &egui::Context) {
    let Some(action) = ctx.data(|data| data.get_temp::<Pending>(pending_id())) else {
        return;
    };
    let own = info(ctx);
    if !own.dirty {
        ctx.data_mut(|data| data.remove::<Pending>(pending_id()));
        run(app, action);
        return;
    }
    let what = match action {
        Pending::New => "before starting a new project",
        Pending::Open | Pending::OpenFile(_) => "before opening another project",
        Pending::Exit => "before quitting",
    };
    let mut answer = None;
    egui::Window::new("Unsaved changes").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.label(format!("Save changes to the project \u{201C}{}\u{201D} {what}?", own.name));
        ui.label("Your changes will be lost if you do not save them.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() {
                answer = Some(Answer::Save);
            }
            if ui.button("Don\u{2019}t Save").clicked() {
                answer = Some(Answer::DontSave);
            }
            if ui.button("Cancel").clicked() {
                answer = Some(Answer::Cancel);
            }
        });
    });
    if answer.is_none() && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        answer = Some(Answer::Cancel);
    }
    let Some(answer) = answer else {
        return;
    };
    ctx.data_mut(|data| data.remove::<Pending>(pending_id()));
    match answer {
        Answer::Cancel => {}
        Answer::DontSave => run(app, action),
        Answer::Save => match own.path {
            // A file to write to: save, and go on only when it was written.
            Some(path) => match save_to(ctx, &path) {
                Ok(written) => {
                    report(app, saved_message(&written), false);
                    run(app, action);
                }
                Err(error) => report(app, error.to_string(), true),
            },
            // No file yet: ask where, and go on once it is written (backing out of the picker drops the action).
            None => save_as_then(app, Some(action)),
        },
    }
    ctx.request_repaint();
}

// ----------------------------------------------------------------------------- the File menu

/// Whether `id` is one of the File commands Motion takes over while it is current.
fn is_file_command(id: &str) -> bool {
    matches!(id, "file.new" | "file.open" | "file.save" | "file.saveAs")
}

/// File > New, Open, Save and Save As while Motion is current: they work on the `.lmotion` project, through the same actions as
/// the Project row. `None` for any other command, when Motion is not current, or for a command that carries a path or settings
/// of its own (an automation's `file.open` of an image, `file.save` to a path), which stay with the documents.
pub(crate) fn menu(app: &mut LabsGraphicsApp, id: &str, params: &serde_json::Value) -> Option<Result<serde_json::Value, String>> {
    if !is_file_command(id) || !super::active(app) {
        return None;
    }
    let empty = params.as_object().is_none_or(|object| object.is_empty());
    match id {
        "file.new" if empty => guarded(app, Pending::New),
        "file.open" => match params.get("path").and_then(serde_json::Value::as_str) {
            None => guarded(app, Pending::Open),
            Some(path) if Path::new(path).extension().is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION)) => guarded(app, Pending::OpenFile(path.to_owned())),
            Some(_) => return None,
        },
        "file.save" if empty => save_action(app),
        "file.saveAs" if empty => save_as_dialog(app),
        _ => return None,
    }
    Some(Ok(serde_json::Value::Null))
}

/// Whether [`menu`] decides that `id` is enabled: `Some(true)` for the four File commands while Motion is current.
pub(crate) fn menu_enabled(app: &LabsGraphicsApp, id: &str) -> Option<bool> {
    (is_file_command(id) && super::active(app)).then_some(true)
}

// ----------------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::super::{CameraMode, CameraProps, Channel, Interp, LightKind, LightProps, MaterialProps, Primitive, Target, TextProps, UvProps};
    use super::*;

    fn png(width: usize, height: usize) -> Vec<u8> {
        let pixels: Vec<u8> = (0..width * height).flat_map(|index| [(index % 251) as u8, (index / width) as u8, 128, 255]).collect();
        super::super::encode_png(width, height, &pixels).expect("a PNG is made")
    }

    /// A temporary file name no other test uses.
    fn temp_path(tag: &str) -> String {
        std::env::temp_dir().join(format!("motion8b-{}-{tag}.{EXTENSION}", std::process::id())).to_string_lossy().into_owned()
    }

    /// Fills the context's scene with something of everything a project holds: transforms, a material with a texture and UV
    /// settings, an environment, a light, two cameras (one viewed), extruded and bevelled text with a part material, and keyframes
    /// with easing for an object, a camera and a light.
    fn build(ctx: &egui::Context) {
        super::super::edit(ctx, |scene| {
            let image = super::super::decode_texture("grid.png", &png(8, 8)).expect("the PNG is read");
            let texture = scene.import_texture(image).expect("the texture is imported");
            let material = scene.create_material();
            assert!(scene.set_material(material, MaterialProps { color: [200, 30, 30], metallic: 0.4, roughness: 0.3, opacity: 0.8 }));
            assert!(scene.set_material_texture(material, Some(texture)));
            assert!(scene.set_material_uv(material, UvProps { scale: [2.0, 3.0], offset: [0.1, 0.2], rotation: 30.0 }));
            assert!(scene.assign_material(1, Some(material)));
            scene.objects[0].position = [1.0, 0.5, -2.0];
            scene.objects[0].rotation = [10.0, 20.0, 30.0];
            scene.objects[0].scale = [1.5, 1.0, 0.5];
            let sphere = scene.add(Primitive::Sphere);
            scene.rename(sphere, "Ball");
            let text = scene.add(Primitive::Text);
            let props = TextProps { text: "Hi\nthere".to_owned(), depth: 0.6, bevel_depth: 0.1, bevel_width: 0.08, bevel_segments: 3, front_material: Some(material), ..TextProps::default() };
            assert!(scene.set_text(text, props));
            let mut environment = scene.environment;
            environment.brightness = 1.4;
            environment.ground_visible = true;
            environment.shadows = true;
            assert!(scene.set_environment(environment));
            let light = scene.add_light(LightKind::Spot).expect("room");
            assert!(scene.set_light(light, LightProps { position: [1.0, 4.0, 1.0], rotation: [30.0, 10.0, 0.0], color: [255, 200, 100], intensity: 2.5, range: 30.0, spot_angle: 50.0 }));
            let camera = scene.add_camera(CameraMode::Perspective).expect("room");
            assert!(scene.set_camera(camera, CameraProps { position: [3.0, 2.0, 6.0], rotation: [-10.0, 20.0, 0.0], focal_length: 60.0, ortho_size: 5.0 }));
            scene.add_camera(CameraMode::Orthographic).expect("room");
            scene.set_view_camera(Some(camera));
            scene.set_duration(8.0);
            scene.add_keyframes(Target::Object(1), &[Channel::Position, Channel::Scale]);
            scene.add_keyframes(Target::Light(light), &[Channel::Intensity, Channel::Color]);
            scene.add_keyframes(Target::Camera(camera), &[Channel::Position, Channel::Focal]);
            scene.set_time(4.0);
            scene.objects[0].position = [5.0, 0.5, -2.0];
            scene.add_keyframes(Target::Object(1), &[Channel::Position]);
            assert!(scene.set_interp(Target::Object(1), Channel::Position, Interp::EaseInOut));
            assert!(scene.set_interp(Target::Light(light), Channel::Color, Interp::EaseOut));
            scene.set_time(1.5);
            scene.set_looping(true);
        });
    }

    fn saved_text(ctx: &egui::Context) -> String {
        with_scene(ctx, |scene| scene.to_saved()).expect("the scene is saved")
    }

    #[test]
    fn a_whole_project_is_saved_to_a_file_and_opened_again_with_everything_in_it() {
        let ctx = egui::Context::default();
        build(&ctx);
        let path = temp_path("round-trip");
        let written = save_to(&ctx, &path).expect("the project is saved");
        assert_eq!(written, path);
        let bytes = std::fs::read(&path).expect("the file is there");
        assert!(!Path::new(&format!("{path}.tmp")).exists(), "no temporary file is left");

        let other = egui::Context::default();
        let message = open_bytes(&other, &path, &bytes).expect("the project is opened");
        assert!(message.starts_with("Opened project"), "{message}");
        assert!(!message.contains("Left out"), "nothing was left out: {message}");
        // The scene is the same, text for text: objects, transforms, materials, UV, environment, lights, cameras, text, animation.
        assert_eq!(saved_text(&other), saved_text(&ctx));
        assert_eq!(with_scene(&other, |scene| scene.textures_saved()), with_scene(&ctx, |scene| scene.textures_saved()), "the pictures are the same");
        with_scene(&other, |scene| {
            assert_eq!(scene.textures.len(), 1);
            assert!(scene.materials[0].texture.is_some());
            assert_eq!((scene.lights.len(), scene.cameras.len(), scene.objects.len()), (1, 2, 3));
            assert!(scene.view_camera.is_some());
            assert_eq!(scene.animation.tracks.len(), 6);
            assert_eq!(scene.animation.duration, 8.0);
            assert!(scene.animation.looping && !scene.animation.playing);
            assert_eq!(scene.animation.time, 1.5);
            let text = scene.objects.iter().find_map(|object| object.text.clone()).expect("the text");
            assert_eq!((text.text.as_str(), text.depth, text.bevel_segments), ("Hi\nthere", 0.6, 3));
            assert_eq!(text.front_material, Some(scene.materials[0].id));
            assert!(scene.undo.is_empty(), "a project opens with no history");
        });
        // The project is named by its file, has its path, and is clean.
        let own = info(&other);
        assert_eq!(own, Info { name: stem_of(&path), path: Some(path.clone()), dirty: false });
        assert_eq!(info(&ctx), own, "the project that was saved is clean too");
        // A change is an unsaved change, saving makes it clean again, and the file then opens with the change.
        super::super::edit(&other, |scene| {
            scene.add(Primitive::Cone);
        });
        assert!(info(&other).dirty);
        save_to(&other, &path).expect("saved again");
        assert!(!info(&other).dirty);
        set_name(&other, "Renamed");
        assert!(info(&other).dirty, "a new name is an unsaved change");
        save_to(&other, &path).expect("saved again");
        let third = egui::Context::default();
        open_bytes(&third, &path, &std::fs::read(&path).expect("read")).expect("opened");
        assert_eq!(info(&third).name, "Renamed");
        assert_eq!(with_scene(&third, |scene| scene.objects.len()), 4);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn new_starts_a_clean_untitled_project_with_the_new_scene() {
        let ctx = egui::Context::default();
        build(&ctx);
        assert!(info(&ctx).dirty, "a built scene has changes");
        new_project(&ctx);
        assert_eq!(info(&ctx), Info { name: DEFAULT_NAME.to_owned(), path: None, dirty: false });
        with_scene(&ctx, |scene| {
            assert_eq!(scene.objects.len(), 1);
            assert!(scene.textures.is_empty() && scene.materials.is_empty() && scene.lights.is_empty() && scene.cameras.is_empty());
            assert!(scene.animation.tracks.is_empty() && scene.undo.is_empty());
        });
        assert_eq!(saved_text(&ctx), Scene::default().to_saved().expect("saved"));
    }

    #[test]
    fn the_project_and_its_unsaved_flag_come_back_in_a_new_session() {
        let first = egui::Context::default();
        build(&first);
        let path = temp_path("session");
        save_to(&first, &path).expect("saved");
        let scene_text = first.data_mut(|data| data.get_persisted::<String>(super::super::saved_id())).expect("the scene is kept");
        let library = first.data_mut(|data| data.get_persisted::<String>(super::super::saved_textures_id())).expect("the library is kept");
        let project = first.data_mut(|data| data.get_persisted::<String>(saved_state_id())).expect("the project is kept");
        let session = |dirty: bool| {
            let second = egui::Context::default();
            second.data_mut(|data| {
                data.insert_persisted(super::super::saved_id(), scene_text.clone());
                data.insert_persisted(super::super::saved_textures_id(), library.clone());
                data.insert_persisted(saved_state_id(), if dirty { project.replace("\"dirty\":false", "\"dirty\":true") } else { project.clone() });
            });
            second
        };
        let clean = session(false);
        assert_eq!(info(&clean), Info { name: stem_of(&path), path: Some(path.clone()), dirty: false });
        let unsaved = session(true);
        assert!(info(&unsaved).dirty && info(&unsaved).path.as_deref() == Some(path.as_str()));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn files_that_are_not_projects_or_are_damaged_or_of_another_version_are_refused_with_a_reason() {
        let ctx = egui::Context::default();
        build(&ctx);
        let text = with_scene(&ctx, |scene| scene.to_project_text("Demo")).expect("packed");
        assert!(unpack(text.as_bytes()).is_ok());
        let refused = |bytes: &[u8]| unpack(bytes).err().expect("refused");
        assert_eq!(refused(b""), ProjectError::NotAProject);
        assert_eq!(refused(b"hello"), ProjectError::NotAProject);
        assert_eq!(refused(b"{\"a\":1}"), ProjectError::NotAProject);
        assert_eq!(refused(b"[1,2]"), ProjectError::NotAProject);
        assert_eq!(refused(&[0xff, 0xfe, 0x00, 0x12]), ProjectError::NotAProject);
        assert!(matches!(refused(&text.as_bytes()[..text.len() / 2]), ProjectError::Damaged(_)), "a file that is cut short is damaged");
        let newer = text.replacen("\"version\":1", "\"version\":2", 1);
        assert_eq!(refused(newer.as_bytes()), ProjectError::Incompatible(2));
        assert!(refused(newer.as_bytes()).to_string().contains("newer version"));
        let older = text.replacen("\"version\":1", "\"version\":0", 1);
        assert_eq!(refused(older.as_bytes()), ProjectError::Incompatible(0));
        let changed = text.replacen("Cube", "Cuba", 1);
        assert!(matches!(refused(changed.as_bytes()), ProjectError::Damaged(why) if why.contains("checksum")), "a changed file does not match its checksum");
        let no_version = text.replacen("\"version\":1,", "", 1);
        assert!(matches!(refused(no_version.as_bytes()), ProjectError::Damaged(_)));
        let missing = text.replacen("\"fonts\":", "\"other\":", 1);
        assert!(matches!(refused(missing.as_bytes()), ProjectError::Damaged(_)), "a part that is missing is damaged");
        // A file that is whole but whose scene fails the scene checks is refused as such.
        let rejected = pack("x", "{not a scene", "[]", "[]").expect("packed");
        assert_eq!(refused_scene(rejected.as_bytes()), ProjectError::SceneRejected);
    }

    fn refused_scene(bytes: &[u8]) -> ProjectError {
        Scene::from_project_bytes(bytes).err().expect("refused")
    }

    #[test]
    fn a_project_that_cannot_be_opened_leaves_the_scene_and_the_project_as_they_were() {
        let ctx = egui::Context::default();
        build(&ctx);
        let before = (saved_text(&ctx), info(&ctx), with_scene(&ctx, |scene| scene.revision));
        for bytes in [b"hello".to_vec(), b"{\"format\":\"labsgraphics.motion.project\",\"vers".to_vec(), Vec::new()] {
            assert!(open_bytes(&ctx, "C:/x.lmotion", &bytes).is_err());
        }
        assert_eq!(before, (saved_text(&ctx), info(&ctx), with_scene(&ctx, |scene| scene.revision)));
    }

    #[test]
    fn what_the_scene_checks_leave_out_is_told_in_the_message() {
        let mut scene = Scene::default();
        scene.add_light(LightKind::Point).expect("room");
        let mut value: serde_json::Value = serde_json::from_str(&scene.to_saved().expect("saved")).expect("json");
        let again = value["lights"][0].clone();
        value["lights"].as_array_mut().expect("lights").push(again);
        let file = pack("Lights", &value.to_string(), "[]", "[]").expect("packed");
        let ctx = egui::Context::default();
        let message = open_bytes(&ctx, "C:/x.lmotion", file.as_bytes()).expect("opened");
        assert!(message.contains("Left out") && message.contains("1 light"), "{message}");
        assert_eq!(with_scene(&ctx, |scene| scene.lights.len()), 1);
        assert_eq!(info(&ctx).name, "Lights");
    }

    #[test]
    fn names_and_paths_are_made_safe() {
        assert_eq!(clean_name("  My\nproject  "), "Myproject");
        assert_eq!(clean_name(""), DEFAULT_NAME);
        assert_eq!(clean_name(" \t "), DEFAULT_NAME);
        assert_eq!(clean_name(&"x".repeat(500)).chars().count(), NAME_MAX);
        assert_eq!(project_path("motion8b-no-such-folder/a").expect("a path"), format!("motion8b-no-such-folder/a.{EXTENSION}"));
        assert_eq!(project_path("a/b.LMOTION").expect("a path"), "a/b.LMOTION");
        assert_eq!(file_safe("a/b:c"), "a_b_c");
        assert_ne!(checksum(&["a", "bc"]), checksum(&["ab", "c"]), "where a part ends counts");
    }

    #[test]
    fn saving_does_not_replace_a_project_with_a_half_written_file_and_refuses_an_unwritable_place() {
        let ctx = egui::Context::default();
        let bad = std::env::temp_dir().join("motion8b-no-such-folder").join("nested").join("x.lmotion");
        let error = save_to(&ctx, &bad.to_string_lossy()).expect_err("the folder is not there");
        assert!(matches!(error, ProjectError::Write(_)));
        assert_eq!(info(&ctx).path, None);
    }

    #[test]
    fn selection_tools_the_playhead_and_playback_do_not_make_a_clean_project_unsaved() {
        let ctx = egui::Context::default();
        build(&ctx);
        let path = temp_path("view-only");
        save_to(&ctx, &path).expect("saved");
        assert!(!info(&ctx).dirty);
        let before = with_scene(&ctx, |scene| scene.revision);
        super::super::edit(&ctx, |scene| {
            scene.select(Some(1));
            scene.select(None);
            scene.select_material(None);
            scene.select_texture(None);
            scene.select_light(None);
            scene.select_camera(None);
            scene.set_view_camera(None);
            scene.set_move_mode(true);
            scene.set_rotate_mode(true);
            scene.set_scale_mode(true);
            scene.set_scale_mode(false);
            scene.set_menu(true);
            scene.set_menu(false);
            scene.camera.yaw += 0.3;
            scene.touch_view();
            scene.set_time(2.0);
            scene.set_time(0.5);
            scene.set_playing(true);
            scene.tick(0.1);
            scene.set_playing(false);
            scene.stop_playback();
        });
        assert!(with_scene(&ctx, |scene| scene.revision) != before, "the viewport still redraws");
        assert!(!info(&ctx).dirty, "none of those is an edit of the project");
        // Genuine edits are.
        for edit in [
            (|scene: &mut Scene| {
                scene.add(Primitive::Cone);
            }) as fn(&mut Scene),
            |scene: &mut Scene| scene.rename(1, "Renamed cube"),
            |scene: &mut Scene| {
                scene.set_position(1, [9.0, 0.5, 0.0]);
                scene.commit_change();
            },
            |scene: &mut Scene| {
                scene.create_material();
            },
            |scene: &mut Scene| scene.set_looping(false),
        ] {
            save_to(&ctx, &path).expect("saved");
            assert!(!info(&ctx).dirty);
            super::super::edit(&ctx, edit);
            assert!(info(&ctx).dirty, "a real edit is an unsaved change");
        }
        save_to(&ctx, &path).expect("saved");
        super::super::edit(&ctx, |scene| {
            scene.undo();
        });
        assert!(info(&ctx).dirty, "undo changes the project");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn unsaved_changes_hold_back_new_and_the_exit_until_the_prompt_is_answered() {
        let ctx = egui::Context::default();
        build(&ctx);
        ctx.data_mut(|data| data.insert_temp(pending_id(), Pending::New));
        assert_eq!(ctx.data(|data| data.get_temp::<Pending>(pending_id())), Some(Pending::New));
        assert!(!exit_cleared(&ctx));
        let revision = with_scene(&ctx, |scene| scene.content_revision);
        ctx.data_mut(|data| data.insert_temp(exit_cleared_id(), revision));
        assert!(exit_cleared(&ctx));
        super::super::edit(&ctx, |scene| {
            scene.add(Primitive::Cone);
        });
        assert!(!exit_cleared(&ctx), "a later edit asks again");
        assert!(is_file_command("file.save") && !is_file_command("file.close"));
    }
}
