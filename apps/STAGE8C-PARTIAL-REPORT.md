# Motion Stage 8C – workflow update (partial)

Starting point: Stage 8B project ZIP. Existing `.lmotion` save/open implementation was retained.

## Implemented in this update
- Added a persisted recent Motion-project path list (up to 10 entries) to the existing Motion project session state. Older persisted state remains readable because the new field has `serde(default)`.
- Saving and opening a project updates the recent list.
- Added recent-project buttons to the existing Motion Project row; opening a recent project reads and validates it through the existing `.lmotion` loader, leaving the current scene unchanged on failure.
- Added Ctrl/Cmd+S handling while the Motion Hierarchy & Scene panel is active. It uses the existing Motion Save action.
- The in-app title and OS window title now show the Motion project name and an unsaved marker while Motion is active.

## Not yet implemented
- File menu entries for Motion New/Open/Save/Save As.
- Save-before-close confirmation for application exit.
- Accurate dirty tracking that excludes selection, camera orbit and timeline playback. The current revision-based tracking remains unchanged.
- Save confirmation when switching projects is still the existing two-click confirmation in the Project row; the new Recent buttons use a confirmation before replacing a dirty scene.

## Verification
No Rust compilation or tests were run for this update. Treat this as a partial Stage 8C source update, not a completed or verified release.
