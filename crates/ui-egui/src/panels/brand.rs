//! The Luigi Creative Studio brand mark at the left of the title bar: the blue ribbon "A"
//! (`assets/app-icon/brand-mark.png`, see its README), where Photoshop shows its "Ps" tile. The PNG is the bare
//! glyph on a transparent background; the framework `Picture` stores the decoded image once and draws it at the
//! title bar's icon size.

use craft::ui::display::Picture;
use egui::Color32;
use labsgraphics_codecs::{ChannelLayout, SampleType};

/// 128 px: sharp at 20 pt on a 3× display.
const ICON_PNG: &[u8] = include_bytes!("../../../../assets/app-icon/brand-mark.png");

/// The key the picture store keeps the decoded icon under.
const KEY: u64 = 0x7068_6f74_6f63_7266;

/// Luigi Art's mark (128 px, transparent glyph) for the title bar while that workspace is active.
const LUIGI_PNG: &[u8] = include_bytes!("../../../../assets/app-icon/luigi-art-studio-mark.png");
const LUIGI_KEY: u64 = 0x6c75_6967_6961_7274;

/// The id of the built-in workspace that shows Luigi Art's brand in the title bar.
pub(crate) const LUIGI_WORKSPACE_ID: &str = "pixelArt";
/// The name the title bar shows beside Luigi Art's mark.
pub(crate) const LUIGI_NAME: &str = "Luigi Art";

/// The name the app shows for a built-in workspace id: "pixelArt" is Luigi Art.
pub fn workspace_label(workspace_id: &str) -> &str {
    match workspace_id {
        LUIGI_WORKSPACE_ID => LUIGI_NAME,
        other => other,
    }
}

/// The icon's pixels (one transparent pixel if it couldn't be decoded, which a test rules out).
fn decode() -> egui::ColorImage {
    let rgba = labsgraphics_codecs::decode(ICON_PNG).ok().map(|img| img.convert(ChannelLayout::Rgba, SampleType::U8));
    match rgba {
        Some(img) if img.data().len() == img.width() as usize * img.height() as usize * 4 => {
            egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.data())
        }
        _ => egui::ColorImage::filled([1, 1], Color32::TRANSPARENT),
    }
}

fn decode_luigi() -> egui::ColorImage {
    let rgba = labsgraphics_codecs::decode(LUIGI_PNG).ok().map(|img| img.convert(ChannelLayout::Rgba, SampleType::U8));
    match rgba {
        Some(img) if img.data().len() == img.width() as usize * img.height() as usize * 4 => {
            egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.data())
        }
        _ => egui::ColorImage::filled([1, 1], Color32::TRANSPARENT),
    }
}

/// Luigi Art's mark as a decorative picture.
pub(crate) fn luigi_mark() -> Picture<'static> {
    Picture::new("", LUIGI_KEY, &decode_luigi)
}

/// The brand mark as a decorative picture: the empty label keeps a screen reader from announcing it.
pub(crate) fn mark() -> Picture<'static> {
    Picture::new("", KEY, &decode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_decodes_to_a_transparent_128_px_glyph() {
        let img = decode();
        assert_eq!(img.size, [128, 128]);
        // A bare glyph: the corner pixel is transparent and the glyph itself has opaque pixels.
        assert_eq!(img.pixels[0].a(), 0);
        assert!(img.pixels.iter().any(|p| p.a() == 255));
    }
}
