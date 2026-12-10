# Labs Graphics app icon

The **glossy blue ribbon "A"**: the Labs Graphics logo.

- `brand-mark.png`: the bare "A" on a transparent background (128 px). Drawn at the left of the title
  bar by `crates/ui-egui/src/panels/brand.rs`.
- `labsgraphics.svg`, `labsgraphics-small.svg`: the "A" on a white rounded tile (`viewBox="0 0 512 512"`,
  `rx=112`), as an SVG wrapping a PNG. Used for the Linux scalable icon.
- `labsgraphics-1024.png`: 1024 px render on the macOS 824/1024 grid.
- `labsgraphics.icns`: macOS bundle icon. `labsgraphics.ico`: Windows icon, 16-256 px.
- `hicolor/<size>/apps/ai.storyteller.labsgraphics.png` (16-512): Linux icon theme.

The nightly-channel files (`labsgraphics-nightly*`) use the same "A" on a dark navy tile, so the two channels are easy to tell apart.
