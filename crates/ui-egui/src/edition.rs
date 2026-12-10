//! Owner and public editions. The build decides: the owner edition is built with `labsgraphics_paint::SIGNATURE_PAINT`
//! true (see `.github/workflows/build-windows.yml`), the public edition with it false. The public edition is the
//! default look of the app; the owner edition also shows the Luigi Art workspace and has the signature painting.

/// Whether this is the owner edition.
pub(crate) fn owner() -> bool {
    labsgraphics_paint::SIGNATURE_PAINT
}
