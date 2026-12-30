# Host patch: live preview for plug-in dialogs (LAS2 source change, 1 line)

## What was wrong (not the plug-in)
Skin Tone Lab cannot turn the Preview box on by itself. Whether a dialog has a live Preview is decided by LAS2 when it
builds the dialog, in `crates/ui-egui/src/dialogs/filter_dialog.rs`:

    pub(crate) fn previews(command: &str) -> bool {
        command.starts_with("filter.") || PREVIEWED.contains(&command)
    }

A plug-in's generated dialog runs the command `plugin.run`, which is neither `filter.*` nor in `PREVIEWED`, so the dialog was
built with its Preview box OFF. Everything else needed for plug-in previews is already in LAS2 (the generic canvas preview
driver, `plugin_cmds::preview_factor`, `scale_for_preview` for `"unit": "px"` params, and `docs/plugins.md` even says plug-in
dialogs have a live preview) - the dialog just never asked for it. So no plug-in can have live preview until this line changes.

## The fix
    command.starts_with("filter.") || command == labsgraphics_engine::plugin_cmds::RUN || PREVIEWED.contains(&command)

(`plugin_cmds::RUN` is already used in the same file.) It also gives the same live preview when you edit a plug-in smart filter.

## Apply it to your repository (Luigi-Creative-Stuite)
    git apply host-patch/enable-plugin-live-preview.patch      # run in the repo root
or edit the one function by hand in `crates/ui-egui/src/dialogs/filter_dialog.rs`.
The patch was proven to apply cleanly to the LAS2-acrylic-smooth-fix source. If your copy of that function differs, make the same one-line change.
Then rebuild through your normal GitHub Actions Windows build and install that build. The plug-in file needs no change for this.

## Check it after you rebuild (2 minutes)
1. Open a portrait, Layer > Duplicate Layer…, select the copy.
2. Filter > Plug-ins > Skin Tone Lab… - the dialog must show a **Preview** checkbox. Tick it.
3. Choose a preset: the canvas must change at once. Drag Warmth, Highlights, Oil sheen: it must follow. Change Skin range: it must follow.
4. Click **Reset** (or hold Alt and press the button that becomes Reset): the canvas returns to your untouched painting.
5. **Cancel**: nothing is applied. Run again and press **OK**: the copy changes, the layer underneath does not (hide the copy to confirm).
