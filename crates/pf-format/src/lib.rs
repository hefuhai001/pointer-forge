#![forbid(unsafe_code)]

pub mod ani;
pub mod cur;
pub mod error;
pub mod export;
pub mod import;
pub mod pforge;
pub mod store;
pub mod xcursor;

pub use ani::{AniFile, AniFrame, parse_ani, write_ani};
pub use cur::{CurImage, parse_cur, write_cur};
pub use error::FormatError;
pub use export::{export_cur_ani, export_pforge, export_xcursor_theme};
pub use import::{ImportResult, import_cur_ani_files, import_path};
pub use pforge::{read_pforge, read_pforge_bytes, write_pforge, write_pforge_bytes};
pub use store::ThemeStore;
pub use xcursor::{
    XcursorImage, parse_xcursor, read_xcursor_theme_dir, write_xcursor, write_xcursor_theme,
};

// Unlike source artwork, cursor assets must already fit without resampling.
fn decode_cursor_png(bytes: &[u8]) -> Result<pf_core::RgbaImage, FormatError> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(pf_core::MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(pf_core::MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(16 * 1024 * 1024);
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    reader.limits(limits);
    let rgba = reader.decode()?.into_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(pf_core::RgbaImage::new(width, height, rgba.into_raw())?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_cursor_png_hits_decoder_limits() {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(pf_core::MAX_IMAGE_DIMENSION + 1, 1)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        assert!(matches!(
            decode_cursor_png(bytes.get_ref()),
            Err(FormatError::Image(image::ImageError::Limits(_)))
        ));
    }
}
