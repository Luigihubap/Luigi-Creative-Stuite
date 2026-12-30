# Motion Step 2: primitives and selection

NOT COMPILED OR RUN. The sandbox this was written in has no Rust toolchain and no network. The geometry (mesh
orientation, closed surfaces, volumes, ray picking) was checked in a Python copy of the same code; the Rust itself
has only been read through, not built. Build on GitHub and send any compile error back.

Changed files
- crates/ui-egui/src/scene3d.rs        (extended; same scene, camera, projector and navigation)
- crates/ui-egui/src/panels/motion_3d.rs  (Hierarchy & Scene panel is real; the other 3D panels are unchanged)
- packaging/windows/{install-policy.json,check-install-policy.ps1,labsgraphics.wxs}  (installer folder-name fix)

Not touched: Graphics and Luigi Art workspaces, canvas/document_area.rs, panel layout/registry.
