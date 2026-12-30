# Skin Tone Lab 1.0.2 - test report

Source tested against: LAS2-acrylic-smooth-fix_orignial_foundation.zip. Linux, headless.

## Live preview: finding
- Cause (verified in the LAS2 source): the plug-in dialog is built by `filter_dialog::open_with_spec` with `previews("plugin.run")`, which is false, so the
  Preview box is off and sliders cannot update the canvas. `docs/plugins.md` says plug-in dialogs have a live preview; the code path to enable it was not wired.
  This is a LAS2 host issue, not a plug-in setting. A plug-in cannot fix it.
- Fix: one line in `previews()`; delivered as `host-patch/enable-plugin-live-preview.patch` (applies cleanly; proven on a pristine copy of the file).
- The preview machinery it switches on already exists in LAS2: a generic canvas driver for any open dialog with Preview on, computed on a background worker with a
  proxy-resolution copy of the document, and `plugin.run` pixel-length scaling.

## VERIFIED
- The patched `labsgraphics-ui-egui` crate compiles (cargo check, no errors; none of its 9 warnings are in the changed file).
- Patch applies cleanly to the source file and the result is byte-identical to my patched copy.
- Plug-in side: dialog defaults are neutral (new test + real engine: `plugin.run` with no parameters changes 0.0000), so Reset shows your original.
- Reduced-resolution preview fidelity (what you see while dragging vs what OK applies), dark-skin painting, proxy factors 2 and 4: mean colour shift on skin
  matches to within ~5% (e.g. Warm Portrait red +0.0513 preview vs +0.0550 full); low-frequency tone/colour error 6-15% of the treatment; differences are
  fine texture only (noise cannot match between resolutions).
- Real engine: duplicate layer, treat copy, hide copy => composite identical to the original (max diff 0.000000); 10.7% of pixels changed by Natural Oil.
- 17 unit tests pass; sandbox host test (banding, selection blend, 6.4 MP in ~17 s on one core) passed on 1.0.1, unchanged code path.
- Earlier results still hold: all 19 controls move the skin in the intended direction; hair/clothes/jewellery/background protection.

## NOT VERIFIED - be aware
- The live preview itself, inside the running LAS2 desktop app. I cannot open the GUI here, and I could not build or run LAS2's UI test-suite (about 800 crates
  with the GPU stack; the machine has 1 CPU and ~3 GB free disk). I therefore did NOT see sliders update a canvas, nor press Reset / Cancel / OK in the real dialog.
  The fix is based on reading the host code, not on watching it run.
- Windows loading, and compatibility with your installed build.
