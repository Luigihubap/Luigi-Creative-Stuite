# Impasto height: resize and zoom fix

## Changes
- `paint_height` follows Image Size, Canvas Size, Crop (including angled and resampling), Trim, rotate, flip and
  Perspective Crop, and is counted in the memory limits.
- Reduced views light impasto at full size and then average; preview proxies shrink the height with the colour.
- Image Size (with Scale Styles) scales the Paint Lighting Relief setting with the image, up to 400%.

## Passed
- Compositor relief tests: 9 (2 new zoom tests; both fail on the previous code).
- New engine resize tests: 4 (includes undo/redo and save/reopen).

## Not run
Full test suites, Clippy, full app build, the running app, real GPU, 24x36 / 40x40 inch canvases.

## Known limits
- Free Transform and Move appear to leave the height behind (read from code, not changed).
- Zoomed-out views and adjustment previews of large impasto documents may be slower.
- After an upscale, new strokes and paper grain on paint are shaded more strongly (lower Relief to taste).

## Added: faster long Acrylic strokes
The live preview now shares unchanged height tiles and rewrites only changed ones.
Passed: 28 paint impasto tests (1 new), 7 engine Acrylic tests, 31 engine Mixer tests.
Timing of the height-update step alone (test build, 1 core): 500 tiles 16.6 ms -> 0.08 ms,
2000 tiles 72 ms -> 0.13 ms. Whole-app stroke speed was not measured.
Not changed: the Impasto Smudge recalculation on pen lift.

## Added: Quick paint buttons (Tools tab, owner edition)
Six paint brushes and three smudges, one click each, using existing presets. Mouse strokes use the
presets' Mouse Pressure; pen pressure overrides it. Interface crate passes `cargo check`.
Not tried in the running app, with a mouse or with a pen.
