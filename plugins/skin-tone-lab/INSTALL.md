# Installing Skin Tone Lab (v1.0.2)

Skin Tone Lab is an **independent plug-in** (one file: `plugin/org.luigi.skin-tone-lab.wasm`).
Your LAS2 program already supports plug-ins, so nothing in the program is replaced or changed:
Acrylic, Graphite, and every other tool are untouched. To remove it, delete the file.

## Recommended: permanent install (loads every time you start the app)
1. Run `install/install-windows.ps1` (right-click > Run with PowerShell). It copies the plug-in to
   `C:\Users\<you>\LuigiPlugins`. (Or copy the `.wasm` into any folder you like.)
2. In the app: **Edit > Preferences > Plug-ins**, tick **Use Additional Plug-ins Folder**, and set
   **Additional Plug-ins Folder** to that folder.
3. Restart the app. You now have **Filter > Plug-ins > Skin Tone Lab…**

## Quick one-off install (lasts until you close the app)
**Filter > Plug-ins > Install Plug-in…** and pick `org.luigi.skin-tone-lab.wasm`.
(Plug-ins installed this way are forgotten at exit; use the folder method above to keep it.)

## Rebuilding from source (optional)
Rust 1.95+ with `rustup target add wasm32-unknown-unknown`, then `source/build.sh`.

## Live preview needs one LAS2 update (read this)
Skin Tone Lab 1.0.2 is written for live preview (every control updates the portrait while you move it), but LAS2 itself builds plug-in
dialogs with the Preview box switched off. Fix: apply the one-line patch in `host-patch/` and rebuild LAS2 (`host-patch/README.md`).
Until you run a patched build, the plug-in works but changes show only after OK.
