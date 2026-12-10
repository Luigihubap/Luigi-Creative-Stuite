# Motion Stage 8C - workflow completion

Built on `luigi_graphics_stage8c_workflow_partial.zip`. The `.lmotion` save/open code, recent-projects list, Ctrl/Cmd+S and the title/unsaved marker from the partial update are unchanged apart from the points below.

## Files changed (all under `crates/ui-egui/src/`)
- `scene3d.rs` - new `Scene::content_revision` and `touch_view()`; view-only changes (selection of objects/materials/textures/lights/cameras, view-camera switch, Move/Rotate/Scale tool toggles, open menu, orbit/pan/zoom, end of a drag that changed nothing) now move only `revision`.
- `scene3d/anim.rs` - picking a keyframe, scrubbing (`set_time`), play/pause and playback ticks use `touch_view()`. Keyframe add/delete, interpolation, duration and looping remain edits.
- `scene3d/project.rs` - unsaved flag now follows `content_revision`; save prompt (`Pending`, `guarded`, `take`, `close_guard`, `unsaved_work`); File-menu handlers `menu` / `menu_enabled`; Save As can continue a held action; two new unit tests.
- `menus/invoke.rs`, `menus/state.rs` - File > New / Open / Save / Save As reach the Motion project (and are enabled) while Motion is current.
- `dialogs.rs` - one row added to `TAKERS` for the prompt.
- `dialogs/discard_ui.rs` - app close asks about an unsaved Motion project (first, and again after document prompts finish); web leave-page warning includes it.
- `panels/motion_3d.rs` - Project row New / Open / Recent use the prompt instead of the two-click confirm.
- `STAGE8C-REPORT.md` (this file).

## Completed
1. File menu New, Open, Save, Save As work on the `.lmotion` project when the Motion workspace is current (same actions as the Project row; shortcuts bound to those commands follow).
2. Save / Don't Save / Cancel prompt before New, Open, opening a recent project and quitting (window close, File > Exit). Save writes to the project file, or asks for a file first (backing out of the picker cancels the action); Don't Save continues; Cancel/Esc stays.
3. Dirty tracking: selection, tool modes, camera orbiting, playback and scrubbing no longer mark a project modified.
4. Edits (add/delete/rename, transforms, materials, textures, lights, cameras, environment, keyframes, text, project rename, undo/redo) still set the unsaved indicator.

## Limitations / not verified
- **Not compiled and no tests run** (no Rust toolchain here). Added tests (`project.rs`) are unrun; expect to fix minor compile errors.
- Scrubbing/playback still write animated values into object transforms, so saving after scrubbing stores the playhead pose; this is not counted as an edit.
- Importing a font alone does not mark the project modified (fonts are saved with the project, but the flag follows the scene).
- The quit prompt appears only while the Motion workspace is current; an unsaved Motion scene in another workspace is still kept by session persistence. `app.quit` automation bypasses a held doc prompt as before but is held by the Motion prompt.
- While Motion is current, File > Open opens `.lmotion` projects only (open images from another workspace); `file.open` with a non-`.lmotion` path still goes to documents.
- The prompt is a simple egui window, not the framework's dialog, and is not exposed to the control protocol.
