# Skin Tone Lab - user guide

Skin Tone Lab is **not a brush**. Paint or smudge your portrait with your normal tools, then treat
the skin with this Lab.

## Non-destructive workflow (separate layer)
1. Paint/smudge as usual.
2. **Layer > Duplicate Layer…** - the copy is your "Skin Treatment" layer. Select it.
3. *(Optional, for exact face/skin areas)* make a selection with Lasso / Quick Selection. The Lab
   only treats inside the selection (soft edges give soft treatment).
4. **Filter > Plug-ins > Skin Tone Lab…** (needs the patched LAS2 build for live preview, see `host-patch/`). Tick **Preview**; the portrait updates as you move any control; untick it to see the original.
   The dialog opens neutral (Preset = Custom = no change); choose a preset or move a slider. **Reset** returns to your untouched painting. **Cancel** discards everything. Press **OK** only when satisfied. Only the copy is changed; your painting underneath is untouched.
5. Afterwards: the copy's eye icon = before/after, the copy's **layer opacity = overall strength**, and
   deleting the layer = full reset.
Optional: Layer > Smart Objects > Convert to Smart Object may keep it editable as a smart filter (not tested in this release).

## Controls
All sliders are **fine-tune offsets from the chosen preset** (0 = exactly the preset). Choose **Custom** for a neutral start.
- **Preset**: Natural Oil, Warm Portrait, Rich Deep Skin, Classic Oil, Custom.
- **Strength** 0-100: treatment strength. 0 = unchanged.
- **View**: Result / Before only / Before and after split (+ Split position) / Skin mask preview.
  **These are for looking only: set View back to Result before pressing OK.**
- **Skin selection**: *Skin only* (auto-detect on/off), *Skin range* (Any / Deep / Medium / Light - use Deep or
  Medium to keep similar-coloured backgrounds out), *Skin hue*, *Hue range*, *Dark limit*, *Bright limit*,
  *Vivid limit* (keeps vivid reds/oranges such as cloth and beads out), *Edge softness*.
  Use *Skin mask preview* (green = treated) to tune. Auto-detect is colour-based: where cloth or a
  background has skin colour, add a selection.
- **Skin tone**: *Tone family* (Rosy, Peach, Golden, Olive, Caramel, Chestnut, Mahogany) + *Tone amount*;
  *Lightness*, *Saturation*, *Hue shift* (+ = yellower).
- **Colour**: *Warmth*, *Redness*, *Golden* undertone.
- **Light and shadow**: *Shadow depth*, *Shadow warmth* (warm umber vs cool), *Highlights*, *Contrast*, *Glow* (warm subsurface light between light and shadow).
- **Oil finish**: *Oil sheen*, *Oil blend* (melts stroke edges), *Brush texture* (+ *Brush scale*, *Brush angle*), *Canvas grain*.
- **Detail**: *Detail keep* (100 = your brushwork preserved; lower = smoother, higher = crisper) and *Detail radius*.
- **Reset**: the dialog's Reset (hold Alt and the Cancel button turns into Reset) restores every control to its default.

## Notes
- RGB documents only (other colour modes are refused with an error, the image is not touched).
- Large images take longer (about 17 s for 6 MP on one CPU core; faster on multi-core).
