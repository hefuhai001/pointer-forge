#![forbid(unsafe_code)]

use image::AnimationDecoder;
use pf_core::{
    Frame, MAX_FRAMES, MAX_IMAGE_DIMENSION, RgbaImage, Role, RoleId, Theme, ThemeError, Variant,
};
use std::io::Cursor;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("theme error: {0}")]
    Theme(#[from] ThemeError),
    #[error("svg error: {0}")]
    Svg(String),
    #[error("unsupported image format: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Other(String),
}

/// Decode a PNG/JPEG/WebP/GIF/SVG file into RGBA frames.
pub fn decode_image_bytes(bytes: &[u8], extension: &str) -> Result<Vec<Frame>, RenderError> {
    let ext = extension.trim_start_matches('.').to_ascii_lowercase();
    match ext.as_str() {
        "svg" => {
            let image = rasterize_svg(bytes)?;
            Ok(vec![Frame { image, delay_ms: 0 }])
        }
        "gif" => decode_gif(bytes),
        "png" | "jpg" | "jpeg" | "webp" => {
            let decoded = image::load_from_memory(bytes)?;
            let rgba = decoded.to_rgba8();
            let image = fit_rgba_buffer(rgba)?;
            Ok(vec![Frame { image, delay_ms: 0 }])
        }
        other => Err(RenderError::Unsupported(format!(
            "unsupported image extension '{other}'"
        ))),
    }
}

pub fn import_image_file(path: &Path) -> Result<Theme, RenderError> {
    let bytes = std::fs::read(path)?;
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    let frames = decode_image_bytes(&bytes, extension)?;
    let first = frames
        .first()
        .ok_or_else(|| RenderError::Other("image contains no frames".into()))?;
    let width = first.image.width;
    let height = first.image.height;
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("image");
    let name = if stem.trim().is_empty() {
        "Imported Image".to_string()
    } else {
        stem.to_string()
    };
    let mut theme = Theme::new(format!("pforge.image.{}", sanitize_id(&name)), name);
    theme.version = "1.0.0".into();
    theme.description = Some("Imported from an image file".into());
    theme.roles.insert(
        RoleId::Arrow,
        Role {
            variants: vec![Variant {
                size_px: width.max(height) as u16,
                scale: 1.0,
                hotspot: RoleId::Arrow.default_hotspot(width, height),
                frames,
            }],
        },
    );
    theme.validate()?;
    Ok(theme)
}

fn decode_gif(bytes: &[u8]) -> Result<Vec<Frame>, RenderError> {
    let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes))?;
    let decoded = decoder.into_frames().collect_frames()?;
    if decoded.is_empty() {
        return Err(RenderError::Other("GIF contains no frames".into()));
    }
    if decoded.len() > MAX_FRAMES {
        return Err(RenderError::Other(format!(
            "GIF contains {} frames, limit is {MAX_FRAMES}",
            decoded.len()
        )));
    }
    let animated = decoded.len() > 1;
    let mut frames = Vec::with_capacity(decoded.len());
    for frame in decoded {
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        let delay_ms = if animated {
            let ms = numerator / denominator.max(1);
            ms.clamp(10, 1000) as u16
        } else {
            0
        };
        let buffer = frame.into_buffer();
        let image = fit_rgba_buffer(buffer)?;
        frames.push(Frame { image, delay_ms });
    }
    Ok(frames)
}

/// Rasterize an SVG at its intrinsic size, capped to the maximum cursor size.
pub fn rasterize_svg(bytes: &[u8]) -> Result<RgbaImage, RenderError> {
    let tree = usvg::Tree::from_data(
        bytes,
        &usvg::Options::default(),
        &usvg::Resolvers::default(),
    )
    .map_err(|err| RenderError::Svg(err.to_string()))?;
    let size = tree.size();
    let width = size.width().ceil().max(1.0) as u32;
    let height = size.height().ceil().max(1.0) as u32;
    let scale = if width.max(height) > MAX_IMAGE_DIMENSION {
        MAX_IMAGE_DIMENSION as f32 / width.max(height) as f32
    } else {
        1.0
    };
    let target_width = ((width as f32 * scale).round() as u32).max(1);
    let target_height = ((height as f32 * scale).round() as u32).max(1);
    rasterize_svg_at(bytes, target_width, target_height)
}

/// Rasterize an SVG into an exact pixel size.
pub fn rasterize_svg_at(bytes: &[u8], width: u32, height: u32) -> Result<RgbaImage, RenderError> {
    if width == 0 || height == 0 || width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(RenderError::Other(format!(
            "invalid SVG target size {width}x{height}"
        )));
    }
    let tree = usvg::Tree::from_data(
        bytes,
        &usvg::Options::default(),
        &usvg::Resolvers::default(),
    )
    .map_err(|err| RenderError::Svg(err.to_string()))?;
    let size = tree.size();
    if size.width() <= 0.0 || size.height() <= 0.0 {
        return Err(RenderError::Svg("SVG has zero intrinsic size".into()));
    }
    let scale_x = width as f32 / size.width();
    let scale_y = height as f32 / size.height();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| RenderError::Other("could not allocate SVG pixmap".into()))?;
    let transform = resvg::tiny_skia::Transform::from_scale(scale_x, scale_y);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let data = pixmap.data();
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for pixel in data.chunks_exact(4) {
        pixels.extend_from_slice(&premultiplied_to_straight([
            pixel[0], pixel[1], pixel[2], pixel[3],
        ]));
    }
    Ok(RgbaImage::new(width, height, pixels)?)
}

fn premultiplied_to_straight(pixel: [u8; 4]) -> [u8; 4] {
    let a = pixel[3] as u32;
    if a == 0 {
        return [0, 0, 0, 0];
    }
    [
        ((pixel[0] as u32 * 255 + a / 2) / a).min(255) as u8,
        ((pixel[1] as u32 * 255 + a / 2) / a).min(255) as u8,
        ((pixel[2] as u32 * 255 + a / 2) / a).min(255) as u8,
        pixel[3],
    ]
}

pub fn resize_rgba(image: &RgbaImage, width: u32, height: u32) -> Result<RgbaImage, RenderError> {
    image.validate()?;
    if width == 0 || height == 0 || width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(RenderError::Other(format!(
            "invalid resize target {width}x{height}"
        )));
    }
    if image.width == width && image.height == height {
        return Ok(image.clone());
    }
    let buffer = image::RgbaImage::from_raw(image.width, image.height, image.pixels.clone())
        .ok_or_else(|| RenderError::Other("could not build resize buffer".into()))?;
    let resized = image::imageops::resize(
        &buffer,
        width,
        height,
        image::imageops::FilterType::Lanczos3,
    );
    Ok(RgbaImage::new(width, height, resized.into_raw())?)
}

fn fit_rgba_buffer(buffer: image::RgbaImage) -> Result<RgbaImage, RenderError> {
    let (width, height) = buffer.dimensions();
    let largest = width.max(height);
    if largest <= MAX_IMAGE_DIMENSION {
        return Ok(RgbaImage::new(width, height, buffer.into_raw())?);
    }
    let scale = MAX_IMAGE_DIMENSION as f32 / largest as f32;
    let target_width = ((width as f32 * scale).round() as u32).max(1);
    let target_height = ((height as f32 * scale).round() as u32).max(1);
    let resized = image::imageops::resize(
        &buffer,
        target_width,
        target_height,
        image::imageops::FilterType::Lanczos3,
    );
    Ok(RgbaImage::new(
        target_width,
        target_height,
        resized.into_raw(),
    )?)
}

pub fn fit_within(image: &RgbaImage, max_dimension: u32) -> Result<RgbaImage, RenderError> {
    let largest = image.width.max(image.height);
    if largest <= max_dimension {
        return Ok(image.clone());
    }
    let scale = max_dimension as f32 / largest as f32;
    let width = ((image.width as f32 * scale).round() as u32).max(1);
    let height = ((image.height as f32 * scale).round() as u32).max(1);
    resize_rgba(image, width, height)
}

/// Resize a variant to a new nominal pixel size, preserving aspect ratio and hotspot.
pub fn resize_variant(variant: &Variant, new_size: u16) -> Result<Variant, RenderError> {
    if new_size == 0 || new_size as u32 > MAX_IMAGE_DIMENSION {
        return Err(RenderError::Other(format!(
            "invalid target variant size {new_size}"
        )));
    }
    let first = variant
        .frames
        .first()
        .ok_or_else(|| RenderError::Other("variant has no frames".into()))?;
    let largest = first.image.width.max(first.image.height).max(1);
    let scale = new_size as f32 / largest as f32;
    let width = ((first.image.width as f32 * scale).round() as u32).max(1);
    let height = ((first.image.height as f32 * scale).round() as u32).max(1);
    let mut frames = Vec::with_capacity(variant.frames.len());
    for frame in &variant.frames {
        frames.push(Frame {
            image: resize_rgba(&frame.image, width, height)?,
            delay_ms: frame.delay_ms,
        });
    }
    let hotspot = (
        ((variant.hotspot.0 as f32 * scale).round() as u32).min(width - 1) as u16,
        ((variant.hotspot.1 as f32 * scale).round() as u32).min(height - 1) as u16,
    );
    Ok(Variant {
        size_px: new_size,
        scale: 1.0,
        hotspot,
        frames,
    })
}

/// Add resampled variants for the requested nominal sizes when they are missing.
pub fn resample_theme(theme: &Theme, sizes: &[u16]) -> Result<Theme, RenderError> {
    theme.validate()?;
    let mut result = theme.clone();
    for (role_id, role) in &mut result.roles {
        let source_variants = role.variants.clone();
        for &size in sizes {
            if role.variants.iter().any(|variant| variant.size_px == size) {
                continue;
            }
            let Some(source) = source_variants
                .iter()
                .min_by_key(|variant| variant.size_px.abs_diff(size))
            else {
                continue;
            };
            let resized = resize_variant(source, size)?;
            role.variants.push(resized);
        }
        role.variants.sort_by_key(|variant| variant.size_px);
        let _ = role_id;
    }
    result.validate()?;
    Ok(result)
}

/// An original, CC0 sample theme used for first-run demos and tests.
pub fn sample_theme() -> Theme {
    let mut theme = Theme::new("com.pointerforge.aurora", "Aurora Glass");
    theme.version = "1.0.0".into();
    theme.author = Some("PointerForge".into());
    theme.license = Some("CC0-1.0".into());
    theme.description = Some("Original sample cursor theme for PointerForge.".into());

    let arrow_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M3 2 L3 25 L9.5 19.5 L14 29 L18 27 L13.5 18 L22 18 Z" fill="#f8fafc" stroke="#0f172a" stroke-width="2" stroke-linejoin="round"/>
<path d="M5.5 6 L5.5 20 L9 16.8 L12.2 24 L14 23.2 L10.8 16 L17 16 Z" fill="#38bdf8"/>
</svg>"##;
    let text_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M10 4 H22 M10 28 H22 M16 4 V28" fill="none" stroke="#0f172a" stroke-width="5" stroke-linecap="round"/>
<path d="M10 4 H22 M10 28 H22 M16 4 V28" fill="none" stroke="#f8fafc" stroke-width="2.5" stroke-linecap="round"/>
</svg>"##;
    let hand_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M12 28 C9 25 8 22 8 19 V12 C8 10.5 9.2 9.5 10.5 9.5 C11.8 9.5 13 10.5 13 12 V7 C13 5.5 14.2 4.5 15.5 4.5 C16.8 4.5 18 5.5 18 7 V12 V9 C18 7.5 19.2 6.5 20.5 6.5 C21.8 6.5 23 7.5 23 9 V14 V12 C23 10.5 24.2 9.5 25.5 9.5 C26.8 9.5 28 10.5 28 12 V21 C28 25 25 28 21 28 Z" fill="#f8fafc" stroke="#0f172a" stroke-width="2" stroke-linejoin="round"/>
<path d="M13 17 H23" stroke="#38bdf8" stroke-width="2" stroke-linecap="round"/>
</svg>"##;

    for (role, svg, hotspot_32) in [
        (RoleId::Arrow, arrow_svg, (3u16, 2u16)),
        (RoleId::Text, text_svg, (16, 16)),
        (RoleId::Link, hand_svg, (13, 5)),
    ] {
        let image_32 = rasterize_svg_at(svg.as_bytes(), 32, 32).expect("sample SVG must render");
        let image_64 = rasterize_svg_at(svg.as_bytes(), 64, 64).expect("sample SVG must render");
        let hotspot_64 = (hotspot_32.0 * 2, hotspot_32.1 * 2);
        theme.roles.insert(
            role,
            Role {
                variants: vec![
                    Variant {
                        size_px: 32,
                        scale: 1.0,
                        hotspot: hotspot_32,
                        frames: vec![Frame {
                            image: image_32,
                            delay_ms: 0,
                        }],
                    },
                    Variant {
                        size_px: 64,
                        scale: 2.0,
                        hotspot: hotspot_64,
                        frames: vec![Frame {
                            image: image_64,
                            delay_ms: 0,
                        }],
                    },
                ],
            },
        );
    }

    let mut busy_variants = Vec::new();
    for (size, scale) in [(32u16, 1.0f32), (64, 2.0)] {
        let mut frames = Vec::new();
        for angle in [0, 90, 180, 270] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<circle cx="16" cy="16" r="10" fill="none" stroke="#0f172a" stroke-width="5"/>
<path d="M16 6 A10 10 0 0 1 26 16" fill="none" stroke="#38bdf8" stroke-width="3" stroke-linecap="round" transform="rotate({angle} 16 16)"/>
</svg>"##
            );
            let image = rasterize_svg_at(svg.as_bytes(), size as u32, size as u32)
                .expect("sample SVG must render");
            frames.push(Frame {
                image,
                delay_ms: 100,
            });
        }
        busy_variants.push(Variant {
            size_px: size,
            scale,
            hotspot: (size / 2, size / 2),
            frames,
        });
    }
    theme.roles.insert(
        RoleId::Busy,
        Role {
            variants: busy_variants,
        },
    );
    theme.validate().expect("sample theme must be valid");
    theme
}

fn sanitize_id(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "image".into()
    } else {
        trimmed.chars().take(40).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_theme_is_valid_and_animated() {
        let theme = sample_theme();
        theme.validate().unwrap();
        assert_eq!(theme.role_count(), 4);
        assert!(theme.is_animated());
        let busy = &theme.roles[&RoleId::Busy].variants[0];
        assert_eq!(busy.frames.len(), 4);
        assert_eq!(busy.frames[0].delay_ms, 100);
        assert_eq!(busy.frames[0].image.width, 32);
        assert!(
            theme.roles[&RoleId::Arrow].variants[0].frames[0]
                .image
                .pixels
                .chunks_exact(4)
                .any(|pixel| pixel[3] > 0)
        );
    }

    #[test]
    fn resizes_variants_and_preserves_hotspot_ratio() {
        let theme = sample_theme();
        let arrow = theme.best_variant(RoleId::Arrow, Some(32)).unwrap();
        let resized = resize_variant(arrow, 48).unwrap();
        assert_eq!(resized.size_px, 48);
        assert_eq!(resized.frames[0].image.width, 48);
        assert_eq!(resized.hotspot, (5, 3));
        let resampled = resample_theme(&theme, &[24, 48, 96]).unwrap();
        let sizes: Vec<u16> = resampled.roles[&RoleId::Arrow]
            .variants
            .iter()
            .map(|variant| variant.size_px)
            .collect();
        assert_eq!(sizes, vec![24, 32, 48, 64, 96]);
    }

    #[test]
    fn imports_large_image_by_downscaling() {
        let dir = tempfile::tempdir().unwrap();
        let png_path = dir.path().join("large.png");
        let image = image::RgbaImage::from_pixel(660, 829, image::Rgba([10, 20, 30, 255]));
        image.save(&png_path).unwrap();
        let theme = import_image_file(&png_path).unwrap();
        let variant = &theme.roles[&RoleId::Arrow].variants[0];
        assert_eq!(variant.size_px, 512);
        assert_eq!(variant.frames[0].image.width, 408);
        assert_eq!(variant.frames[0].image.height, 512);
        assert_eq!(variant.frames[0].image.pixel(0, 0), [10, 20, 30, 255]);
    }

    #[test]
    fn imports_png_and_svg() {
        let dir = tempfile::tempdir().unwrap();
        let png_path = dir.path().join("arrow.png");
        let image = image::RgbaImage::from_pixel(32, 32, image::Rgba([255, 0, 0, 255]));
        image.save(&png_path).unwrap();
        let theme = import_image_file(&png_path).unwrap();
        assert_eq!(theme.role_count(), 1);
        assert_eq!(
            theme.roles[&RoleId::Arrow].variants[0].frames[0]
                .image
                .width,
            32
        );

        let svg_path = dir.path().join("hand.svg");
        std::fs::write(
            &svg_path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#38bdf8"/></svg>"##,
        )
        .unwrap();
        let theme = import_image_file(&svg_path).unwrap();
        assert_eq!(
            theme.roles[&RoleId::Arrow].variants[0].frames[0]
                .image
                .pixel(16, 16),
            [56, 189, 248, 255]
        );
    }
}
