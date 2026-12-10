# Stage 2 - 2D Motion interface (UI only)

STATUS: NOT COMPILED, NOT RUN. This environment has no Rust toolchain, so no test has been executed.
Run: `cargo test -p labsgraphics-ui-egui panels::motion_2d` and `cargo build`. Expect possible small compile fixes
(the project uses a forked egui 0.37; I used only APIs already seen in the repo plus standard egui widgets).

## Files
- NEW `crates/ui-egui/src/panels/motion_2d.rs` - the whole 2D Motion UI + unit tests.
- `panels.rs` - `pub(crate) mod motion_2d;`
- `app/frame.rs` - in the window body: if Motion is current and in 2D mode, draw `motion_2d::show`; else the existing dock.
- `canvas/document_area.rs` - one line: a small "2D Motion | 3D Motion" switch over the 3D viewport.
- Unchanged: Graphics, Luigi Art, 3D Motion (9A/9B, scene3d, motion_3d.rs), registry/layouts. No EffectCraft code.

## Behaviour
1. Motion opens in 2D: dark workspace, top bar (Select/Pen/Text, 2D | 3D Motion switch), tool strip, blank viewer, Effects & Presets,
   Transform & Keyframes, Layers & Assets, bottom timeline (empty). No composition is created automatically.
2. New Composition (button in viewer and in timeline header) opens "Create New 2D Motion Composition".
3. Dialog: 16:9 Landscape / 9:16 Portrait (sets 1920x1080 / 1080x1920), name (default 2D_Motion_01), width x height,
   FPS (24, 25, 30, 50, 60; default 60), start time and duration (hh:mm:ss:ff; defaults 00:00:00:00 / 00:00:10:00), background colour.
4. Cancel closes without creating. Create Comp (disabled with a message when invalid) creates the comp: viewer shows it at its
   aspect ratio in its background colour, top bar shows name/size/fps, timeline ruler is drawn from its duration.
5. 3D Motion is reached via the 2D | 3D switch (top bar in 2D; top-right corner of the 3D viewport) and is otherwise unchanged.

## Not functional by design (no engine yet)
Effects list, transform fields, layers, keyframes, playback, tools beyond highlighting are display only; panels say so / are empty.
Mode and compositions live in memory only (not saved, no project file).

## Tests (written, NOT run)
timecode parse/format, dialog defaults, orientation sizes, invalid forms refused, nothing created by default.
Manual checks to do: open Motion -> blank; New Composition -> dialog; Cancel -> closed, still blank; Create Comp -> comp shown;
switch to 3D Motion and back; Graphics and Luigi Art unchanged.

## Visual refinement pass (second Stage 2 pass)
Changed only `panels/motion_2d.rs` (plus this report). Graphics, Luigi Art and all 3D engine code are untouched.
- Top bar: Home, "V" box, icon buttons (Select, Pen, Text, Type, Hand, Zoom), pill "2D Motion" (active) | "3D - Coming Soon" (inactive), "New composition" button.
- Tool strip: 18 painted line icons, foreground/background swatches and mask icon at the bottom.
- Right side in two columns like the reference: Effects & Presets (search box that really filters, folder tree with expandable Animation Presets / Text) and Properties: None; Transform & Keyframes (empty disabled fields, Ease icons, Keyframes diamonds) and Layers & Assets (thumbnail, locks, Opacity row, empty list).
- Timeline: timecodes, search, transport icons and Play (disabled), Graph Editor tab, Layer Name / Mode / Track Matte / Parent & Link headers, ruler (frames) only once a comp exists, playhead at start, status line "Frame Render Time: -" (no fake number).
- Viewer: blank grey pasteboard until Create Comp; then the comp in its background colour at its aspect ratio.
- Dialog: styled card with Landscape / Portrait icon tiles (selected tile blue), Composition Settings rows laid out as in the reference, Cancel (grey) and Create Comp (blue) pills; invalid input shows a message and disables Create Comp. The eyedropper next to Background Color is left out (egui has no screen picker; it would do nothing).
- No fake layers, effects, keyframes or animation. Transport, ease, keyframe and zoom controls are drawn but disabled.
- Because 3D is shown as "Coming Soon", 3D Motion is no longer reachable from the UI. Its code is intact; set `THREE_D_COMING_SOON` to `false` in motion_2d.rs to switch to it from the pill again.
- STILL NOT COMPILED OR RUN (no Rust toolchain here). Only a bracket-balance check was run.
