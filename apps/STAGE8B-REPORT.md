# Motion Stage 8B: project file foundation (`.lmotion`)

NOT COMPILED, NOT RUN, NOT TESTED, not clippy-ed, not rustfmt-ed (no Rust toolchain in the sandbox, as for 5A to 7D). Only a bracket-balance scan and a read-through were done.
Build on GitHub (`cargo test -p labsgraphics-ui-egui`, then clippy) and send back any error.

## Changed files (Motion only; Graphics, Luigi Art, `.pcraft` and the document save path untouched)
- crates/ui-egui/src/scene3d/project.rs (NEW): the `.lmotion` format, project name / file / unsaved tracking, New / Open / Save / Save As, 8 tests.
- crates/ui-egui/src/scene3d.rs: `pub(crate) mod project;`, `restore_once` and `remember` call the project's state restore and save (4 lines).
- crates/ui-egui/src/scene3d/text3d.rs: `fonts_restore` now returns (kept, listed) so a font that was left out can be reported (it returned nothing before; the one caller ignores it).
- crates/ui-egui/src/panels/motion_3d.rs: one project row at the top of the existing Hierarchy & Scene panel (`project_bar`). No panel, menu or layout was added or moved.
- STAGE8B-REPORT.md

## What it does (by reading; none of it has run)
1. **Reuses the existing save.** A project file packs three texts the app already makes: `Scene::to_saved` (objects, transforms, materials, UV settings, environment, lights, cameras,
   text / extrusion / bevel / part materials, animation: tracks, keyframes, easing, duration, playhead, loop), `Scene::textures_saved` (the pictures) and `text3d::fonts_saved`
   (imported fonts). Reading hands the scene text to `Scene::from_saved_with`, the same checks session restore uses. No new scene model, serialiser or engine; `SAVE_VERSION` unchanged.
2. **One versioned file.** JSON: `format` ("labsgraphics.motion.project"), `version` (1), `name`, `scene`, `textures`, `fonts`, `check` (64-bit FNV-1a of name + the three texts).
3. **New / Open / Save / Save As** (Hierarchy & Scene > Project row; Motion only). Save writes to `<file>.tmp`, reads it back and compares, then moves it over the target, so a failed
   save never leaves a half-written project. A name without `.lmotion` gets it added (refused if that file already exists). Save with no file yet asks where (Save As).
4. **Project name and unsaved changes.** The name is editable in the row; a dot shows unsaved changes (scene revision moved since the last save/open, or the name changed). New and Open
   need a second click ("Confirm New") when there are unsaved changes. Name, file and flag are kept in `ui.ron` with the scene, so the next session shows the same project and flag.
5. **Errors, never a silent empty scene.** Refused with a message on the status line, scene and project left exactly as they were: not a project / empty file; newer or older format
   version; cut short, missing part or checksum mismatch ("damaged"); scene fails its checks; file over 128 MB; write failures. Parts that are dropped by the scene's own repair
   (lights, cameras, animation tracks, textures, a material's texture link, fonts) are counted and named in the "Opened ..." message.
6. **Open replaces the session scene cleanly:** history starts empty, the GPU texture cache is cleared (ids repeat between projects), the saved session copies are rewritten, the viewport redraws.
7. **Tests written (not run):** full round trip through a real file (objects, transforms, material + texture + UV, environment, spot light, two cameras with one viewed, extruded/bevelled
   text with a part material, object/camera/light keyframes with easing, duration/loop/playhead; compares the saved scene text and the texture library of both scenes, name, path and the
   unsaved flag through edit / save / rename / reopen); New; session restore of project and flag; not-a-project / cut / wrong version / changed / missing part / bad scene;
   failed open changes nothing; dropped light is reported; names, paths and checksum; unwritable folder.

## Limits and known weaknesses
- Not compiled or run; no visual check. Expect compile errors or lints on the first build (for example `format_push_string`, `egui::TextEdit` use as in the other panels).
- No File menu entries, shortcuts (Ctrl+S), title-bar name, recent-files list or "save before closing?" prompt; the interface was kept as approved, so the row is the only entry point.
  Closing with unsaved changes asks nothing (the session copy in `ui.ron` still comes back).
- Dirty tracking follows `Scene::revision`, which also moves for saved view state: orbiting the scene camera, selecting, scrubbing or playing the timeline count as changes. Undoing back to the
  saved state still shows "unsaved".
- File writing uses `std::fs` (as the existing material export does). On the web build Save cannot write to a path; Open works from bytes but the project then has no file.
- Imported fonts are a process-wide list that cannot be emptied: New keeps them, and Save writes every font imported this session (within the existing 8 files / 24 MB limits), not only the ones used.
- A damaged object, material or text setting still refuses the whole scene (the existing rule); only lights, cameras, tracks, textures and fonts are dropped one by one.
- The checksum finds accidental damage, not tampering. Project files are about a third larger than the data (base64 inside JSON strings).
- After Open the animation is not re-evaluated at the playhead (the saved objects already hold the sampled values); not checked visually.
- A scene restored from a session saved before 8B shows as "Untitled" with unsaved changes. New and Open are not Undo steps.
