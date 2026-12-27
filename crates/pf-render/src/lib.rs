#![forbid(unsafe_code)]

use image::{AnimationDecoder, ImageDecoder, ImageReader, Limits};
use pf_core::{
    Frame, MAX_FRAMES, MAX_IMAGE_DIMENSION, RgbaImage, Role, RoleId, Theme, ThemeError, Variant,
};
use std::io::{Cursor, Read};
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

const MAX_INPUT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_INPUT_DIMENSION: u32 = MAX_IMAGE_DIMENSION * 16;
const MAX_DECODE_ALLOC_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TOTAL_GIF_BYTES: u64 = 64 * 1024 * 1024;

fn check_input_size(len: u64) -> Result<(), RenderError> {
    if len > MAX_INPUT_BYTES {
        return Err(RenderError::Other(format!(
            "image file exceeds {MAX_INPUT_BYTES} bytes"
        )));
    }
    Ok(())
}

fn decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_INPUT_DIMENSION);
    limits.max_image_height = Some(MAX_INPUT_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    limits
}

/// Decode a PNG/JPEG/WebP/GIF/SVG file into RGBA frames.
pub fn decode_image_bytes(bytes: &[u8], extension: &str) -> Result<Vec<Frame>, RenderError> {
    check_input_size(bytes.len() as u64)?;
    let ext = extension.trim_start_matches('.').to_ascii_lowercase();
    match ext.as_str() {
        "svg" => {
            let image = rasterize_svg(bytes)?;
            Ok(vec![Frame { image, delay_ms: 0 }])
        }
        "gif" => decode_gif(bytes),
        "png" | "jpg" | "jpeg" | "webp" => {
            let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
            let mut limits = decode_limits();
            reader.limits(limits.clone());
            let mut decoder = reader.into_decoder()?;
            let (width, height) = decoder.dimensions();
            // A grayscale source can fit the decoder budget but exceed it as RGBA.
            let rgba_bytes = u64::from(width) * u64::from(height) * 4;
            limits.reserve(decoder.total_bytes().max(rgba_bytes))?;
            decoder.set_limits(limits)?;
            let decoded = image::DynamicImage::from_decoder(decoder)?;
            let image = fit_rgba_buffer(decoded.into_rgba8())?;
            Ok(vec![Frame { image, delay_ms: 0 }])
        }
        other => Err(RenderError::Unsupported(format!(
            "unsupported image extension '{other}'"
        ))),
    }
}

pub fn decode_image_file(path: &Path) -> Result<Vec<Frame>, RenderError> {
    let file = std::fs::File::open(path)?;
    check_input_size(file.metadata()?.len())?;
    let mut bytes = Vec::new();
    file.take(MAX_INPUT_BYTES + 1).read_to_end(&mut bytes)?;
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    decode_image_bytes(&bytes, extension)
}

pub fn import_image_file(path: &Path) -> Result<Theme, RenderError> {
    let frames = decode_image_file(path)?;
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
    let mut decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes))?;
    decoder.set_limits(decode_limits())?;
    let mut frames = Vec::new();
    let mut remaining = MAX_TOTAL_GIF_BYTES;
    for frame in decoder.into_frames() {
        if frames.len() == MAX_FRAMES {
            return Err(RenderError::Other(format!(
                "GIF contains more than {MAX_FRAMES} frames"
            )));
        }
        let frame = frame?;
        remaining = remaining
            .checked_sub(frame.buffer().as_raw().len() as u64)
            .ok_or_else(|| {
                RenderError::Other(format!(
                    "GIF decoded frames exceed {MAX_TOTAL_GIF_BYTES} bytes"
                ))
            })?;
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        let delay_ms = (numerator / denominator.max(1)).clamp(10, 1000) as u16;
        let image = fit_rgba_buffer(frame.into_buffer())?;
        frames.push(Frame { image, delay_ms });
    }
    match frames.as_mut_slice() {
        [] => return Err(RenderError::Other("GIF contains no frames".into())),
        [only] => only.delay_ms = 0,
        _ => {}
    }
    Ok(frames)
}

fn parse_svg(bytes: &[u8]) -> Result<usvg::Tree, RenderError> {
    check_input_size(bytes.len() as u64)?;
    let text = std::str::from_utf8(bytes).map_err(|err| RenderError::Svg(err.to_string()))?;
    let xml = usvg::roxmltree::Document::parse_with_options(
        text,
        usvg::roxmltree::ParsingOptions {
            nodes_limit: 10_000,
            ..Default::default()
        },
    )
    .map_err(|err| RenderError::Svg(err.to_string()))?;
    let options = usvg::Options {
        max_depth: 64,
        ..Default::default()
    };
    // The renderer decodes embedded images independently of our image reader. Only
    // accept self-contained raster data, and budget its expanded size up front.
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    let rejected = AtomicBool::new(false);
    let remaining = AtomicU64::new(MAX_DECODE_ALLOC_BYTES);
    let mut resolvers = usvg::Resolvers::default();
    resolvers.image_href.resolve_string = Box::new(|_, _, _| {
        rejected.store(true, Ordering::Relaxed);
        None
    });
    resolvers.image_href.resolve_data = Box::new(|_, data, _, _| {
        let resolve = || {
            let mut reader = ImageReader::new(Cursor::new(data.as_slice()))
                .with_guessed_format()
                .ok()?;
            reader.limits(decode_limits());
            let format = reader.format()?;
            let (width, height) = reader.into_dimensions().ok()?;
            let size = u64::from(width) * u64::from(height) * 4;
            remaining
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                    left.checked_sub(size)
                })
                .ok()?;
            match format {
                image::ImageFormat::Png => Some(usvg::ImageKind::PNG(data)),
                image::ImageFormat::Jpeg => Some(usvg::ImageKind::JPEG(data)),
                image::ImageFormat::Gif => Some(usvg::ImageKind::GIF(data)),
                image::ImageFormat::WebP => Some(usvg::ImageKind::WEBP(data)),
                _ => None,
            }
        };
        let image = resolve();
        if image.is_none() {
            rejected.store(true, Ordering::Relaxed);
        }
        image
    });
    let tree = usvg::Tree::from_xmltree(&xml, &options, &resolvers)
        .map_err(|err| RenderError::Svg(err.to_string()))?;
    if rejected.load(Ordering::Relaxed) {
        return Err(RenderError::Svg(
            "external, unsupported, or oversized image reference".into(),
        ));
    }
    Ok(tree)
}

/// Rasterize an SVG at its intrinsic size, capped to the maximum cursor size.
pub fn rasterize_svg(bytes: &[u8]) -> Result<RgbaImage, RenderError> {
    let tree = parse_svg(bytes)?;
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
    render_svg(&tree, target_width, target_height)
}

/// Rasterize an SVG into an exact pixel size.
pub fn rasterize_svg_at(bytes: &[u8], width: u32, height: u32) -> Result<RgbaImage, RenderError> {
    if width == 0 || height == 0 || width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(RenderError::Other(format!(
            "invalid SVG target size {width}x{height}"
        )));
    }
    render_svg(&parse_svg(bytes)?, width, height)
}

fn render_svg(tree: &usvg::Tree, width: u32, height: u32) -> Result<RgbaImage, RenderError> {
    let size = tree.size();
    if size.width() <= 0.0 || size.height() <= 0.0 {
        return Err(RenderError::Svg("SVG has zero intrinsic size".into()));
    }
    let scale_x = width as f32 / size.width();
    let scale_y = height as f32 / size.height();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| RenderError::Other("could not allocate SVG pixmap".into()))?;
    let transform = resvg::tiny_skia::Transform::from_scale(scale_x, scale_y);
    resvg::render(tree, transform, &mut pixmap.as_mut());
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

fn static_role(svg: &str, hotspot_32: (u16, u16)) -> Role {
    let image_32 = rasterize_svg_at(svg.as_bytes(), 32, 32).expect("built-in SVG must render");
    let image_64 = rasterize_svg_at(svg.as_bytes(), 64, 64).expect("built-in SVG must render");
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
                hotspot: (hotspot_32.0 * 2, hotspot_32.1 * 2),
                frames: vec![Frame {
                    image: image_64,
                    delay_ms: 0,
                }],
            },
        ],
    }
}

fn animated_role(frames_svg: &[String], delay_ms: u16, hotspot_32: (u16, u16)) -> Role {
    let mut variants = Vec::new();
    for (size, scale) in [(32u16, 1.0f32), (64, 2.0)] {
        let mut frames = Vec::new();
        for svg in frames_svg {
            let image = rasterize_svg_at(svg.as_bytes(), size as u32, size as u32)
                .expect("built-in SVG must render");
            frames.push(Frame { image, delay_ms });
        }
        let hotspot = (hotspot_32.0 * size / 32, hotspot_32.1 * size / 32);
        variants.push(Variant {
            size_px: size,
            scale,
            hotspot,
            frames,
        });
    }
    Role { variants }
}

fn theme_with_roles(id: &str, name: &str, description: &str, roles: Vec<(RoleId, Role)>) -> Theme {
    let mut theme = Theme::new(id, name);
    theme.version = "1.0.0".into();
    theme.author = Some("PointerForge".into());
    theme.license = Some("CC0-1.0".into());
    theme.description = Some(description.into());
    for (role_id, role) in roles {
        theme.roles.insert(role_id, role);
    }
    theme.validate().expect("built-in theme must be valid");
    theme
}

/// All original, CC0 cursor themes bundled with PointerForge.
pub fn builtin_themes() -> Vec<Theme> {
    vec![
        sample_theme(),
        neon_theme(),
        sakura_theme(),
        mecha_theme(),
        pixel_theme(),
        ghost_theme(),
    ]
}

/// An original, CC0 sample theme used for first-run demos and tests.
pub fn sample_theme() -> Theme {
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
    let busy_frames: Vec<String> = [0, 90, 180, 270]
        .into_iter()
        .map(|angle| {
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<circle cx="16" cy="16" r="10" fill="none" stroke="#0f172a" stroke-width="5"/>
<path d="M16 6 A10 10 0 0 1 26 16" fill="none" stroke="#38bdf8" stroke-width="3" stroke-linecap="round" transform="rotate({angle} 16 16)"/>
</svg>"##
            )
        })
        .collect();
    theme_with_roles(
        "com.pointerforge.aurora",
        "Aurora Glass",
        "Original sample cursor theme for PointerForge.",
        vec![
            (RoleId::Arrow, static_role(arrow_svg, (3, 2))),
            (RoleId::Text, static_role(text_svg, (16, 16))),
            (RoleId::Link, static_role(hand_svg, (13, 5))),
            (RoleId::Busy, animated_role(&busy_frames, 100, (16, 16))),
        ],
    )
}

fn neon_theme() -> Theme {
    let arrow_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<defs>
<linearGradient id="neon" x1="0" y1="0" x2="1" y2="1">
<stop offset="0" stop-color="#00f0ff"/>
<stop offset="1" stop-color="#ff2bd6"/>
</linearGradient>
</defs>
<path d="M3 2 L3 25 L9.5 19.5 L14 29 L18 27 L13.5 18 L22 18 Z" fill="#12081f" stroke="#12081f" stroke-width="2.5" stroke-linejoin="round"/>
<path d="M3 2 L3 25 L9.5 19.5 L14 29 L18 27 L13.5 18 L22 18 Z" fill="#1b0b2e" stroke="url(#neon)" stroke-width="1.6" stroke-linejoin="round"/>
<path d="M5.5 6 L5.5 20 L9 16.8 L12.2 24 L14 23.2 L10.8 16 L17 16 Z" fill="#ff2bd6"/>
<path d="M5.5 6 L5.5 20 L9 16.8 L12.2 24 L14 23.2 L10.8 16 L17 16 Z" fill="none" stroke="#00f0ff" stroke-width="0.8" stroke-linejoin="round"/>
<path d="M24 3 L25 6 L28 7 L25 8 L24 11 L23 8 L20 7 L23 6 Z" fill="#ffe600"/>
</svg>"##;
    let text_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M10 4 H22 M10 28 H22 M16 4 V28" fill="none" stroke="#12081f" stroke-width="6" stroke-linecap="round"/>
<path d="M10 4 H22 M10 28 H22 M16 4 V28" fill="none" stroke="#00f0ff" stroke-width="2.6" stroke-linecap="round"/>
<path d="M16 8 V24" fill="none" stroke="#ff2bd6" stroke-width="1.4" stroke-linecap="round"/>
</svg>"##;
    let link_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M12 28 C9 25 8 22 8 19 V12 C8 10.5 9.2 9.5 10.5 9.5 C11.8 9.5 13 10.5 13 12 V7 C13 5.5 14.2 4.5 15.5 4.5 C16.8 4.5 18 5.5 18 7 V12 V9 C18 7.5 19.2 6.5 20.5 6.5 C21.8 6.5 23 7.5 23 9 V14 V12 C23 10.5 24.2 9.5 25.5 9.5 C26.8 9.5 28 10.5 28 12 V21 C28 25 25 28 21 28 Z" fill="#1b0b2e" stroke="#00f0ff" stroke-width="1.6" stroke-linejoin="round"/>
<path d="M13 17 H23" stroke="#ff2bd6" stroke-width="2" stroke-linecap="round"/>
<path d="M24 3 L25 6 L28 7 L25 8 L24 11 L23 8 L20 7 L23 6 Z" fill="#ffe600"/>
</svg>"##;
    let precision_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<circle cx="16" cy="16" r="7" fill="none" stroke="#12081f" stroke-width="4.5"/>
<path d="M16 2 V10 M16 22 V30 M2 16 H10 M22 16 H30" stroke="#12081f" stroke-width="4.5" stroke-linecap="round"/>
<circle cx="16" cy="16" r="7" fill="none" stroke="#00f0ff" stroke-width="2"/>
<path d="M16 2 V10 M16 22 V30 M2 16 H10 M22 16 H30" stroke="#00f0ff" stroke-width="2" stroke-linecap="round"/>
<circle cx="16" cy="16" r="2" fill="#ff2bd6"/>
</svg>"##;
    let unavailable_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<circle cx="16" cy="16" r="10" fill="#12081f" stroke="#12081f" stroke-width="2"/>
<circle cx="16" cy="16" r="10" fill="none" stroke="#ff2bd6" stroke-width="2.4"/>
<path d="M9 9 L23 23" stroke="#00f0ff" stroke-width="2.6" stroke-linecap="round"/>
</svg>"##;
    let busy_frames: Vec<String> = (0..8)
        .map(|index| {
            let angle = index * 45;
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<circle cx="16" cy="16" r="9.5" fill="none" stroke="#12081f" stroke-width="5"/>
<circle cx="16" cy="16" r="9.5" fill="none" stroke="#ff2bd6" stroke-width="2.4" stroke-opacity="0.35"/>
<path d="M16 6.5 A9.5 9.5 0 0 1 25.5 16" fill="none" stroke="#00f0ff" stroke-width="3" stroke-linecap="round" transform="rotate({angle} 16 16)"/>
<circle cx="16" cy="16" r="2" fill="#ffe600"/>
</svg>"##
            )
        })
        .collect();
    theme_with_roles(
        "com.pointerforge.neon",
        "Neon Arcade",
        "Retro arcade neon cursors with a spinning glow ring.",
        vec![
            (RoleId::Arrow, static_role(arrow_svg, (3, 2))),
            (RoleId::Text, static_role(text_svg, (16, 16))),
            (RoleId::Link, static_role(link_svg, (13, 5))),
            (RoleId::Busy, animated_role(&busy_frames, 80, (16, 16))),
            (RoleId::Precision, static_role(precision_svg, (16, 16))),
            (RoleId::Unavailable, static_role(unavailable_svg, (16, 16))),
        ],
    )
}

fn sakura_theme() -> Theme {
    let arrow_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<defs>
<linearGradient id="petal" x1="0" y1="0" x2="1" y2="1">
<stop offset="0" stop-color="#ffd1e3"/>
<stop offset="1" stop-color="#ff8fb8"/>
</linearGradient>
</defs>
<path d="M3 2 L3 25 L9.5 19.5 L14 29 L18 27 L13.5 18 L22 18 Z" fill="#fff7fb" stroke="#4a1d3a" stroke-width="2" stroke-linejoin="round"/>
<path d="M5.5 6 L5.5 20 L9 16.8 L12.2 24 L14 23.2 L10.8 16 L17 16 Z" fill="url(#petal)"/>
<g transform="translate(24 7)">
<circle cx="0" cy="-3" r="2.2" fill="#ff8fb8"/>
<circle cx="2.85" cy="-0.93" r="2.2" fill="#ff8fb8"/>
<circle cx="1.76" cy="2.43" r="2.2" fill="#ff8fb8"/>
<circle cx="-1.76" cy="2.43" r="2.2" fill="#ff8fb8"/>
<circle cx="-2.85" cy="-0.93" r="2.2" fill="#ff8fb8"/>
<circle cx="0" cy="0" r="1.6" fill="#ffcf5c"/>
</g>
</svg>"##;
    let text_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M10 4 H22 M10 28 H22 M16 4 V28" fill="none" stroke="#4a1d3a" stroke-width="5.5" stroke-linecap="round"/>
<path d="M10 4 H22 M10 28 H22 M16 4 V28" fill="none" stroke="#ff8fb8" stroke-width="2.6" stroke-linecap="round"/>
<circle cx="16" cy="16" r="2.2" fill="#ffcf5c"/>
</svg>"##;
    let link_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M12 28 C9 25 8 22 8 19 V12 C8 10.5 9.2 9.5 10.5 9.5 C11.8 9.5 13 10.5 13 12 V7 C13 5.5 14.2 4.5 15.5 4.5 C16.8 4.5 18 5.5 18 7 V12 V9 C18 7.5 19.2 6.5 20.5 6.5 C21.8 6.5 23 7.5 23 9 V14 V12 C23 10.5 24.2 9.5 25.5 9.5 C26.8 9.5 28 10.5 28 12 V21 C28 25 25 28 21 28 Z" fill="#fff7fb" stroke="#4a1d3a" stroke-width="2" stroke-linejoin="round"/>
<path d="M13 17 H23" stroke="#ff8fb8" stroke-width="2" stroke-linecap="round"/>
<g transform="translate(24 7)">
<circle cx="0" cy="-2.4" r="1.8" fill="#ff8fb8"/>
<circle cx="2.28" cy="-0.74" r="1.8" fill="#ff8fb8"/>
<circle cx="1.41" cy="1.94" r="1.8" fill="#ff8fb8"/>
<circle cx="-1.41" cy="1.94" r="1.8" fill="#ff8fb8"/>
<circle cx="-2.28" cy="-0.74" r="1.8" fill="#ff8fb8"/>
<circle cx="0" cy="0" r="1.3" fill="#ffcf5c"/>
</g>
</svg>"##;
    let precision_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<circle cx="16" cy="16" r="7" fill="none" stroke="#4a1d3a" stroke-width="4.5"/>
<path d="M16 2 V10 M16 22 V30 M2 16 H10 M22 16 H30" stroke="#4a1d3a" stroke-width="4.5" stroke-linecap="round"/>
<circle cx="16" cy="16" r="7" fill="none" stroke="#ff8fb8" stroke-width="2"/>
<path d="M16 2 V10 M16 22 V30 M2 16 H10 M22 16 H30" stroke="#ff8fb8" stroke-width="2" stroke-linecap="round"/>
<circle cx="16" cy="16" r="2" fill="#ffcf5c"/>
</svg>"##;
    let unavailable_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<circle cx="16" cy="16" r="10" fill="#fff7fb" stroke="#4a1d3a" stroke-width="2.4"/>
<circle cx="16" cy="16" r="10" fill="none" stroke="#ff8fb8" stroke-width="1.6"/>
<path d="M9 9 L23 23" stroke="#4a1d3a" stroke-width="3.2" stroke-linecap="round"/>
<path d="M9 9 L23 23" stroke="#ff8fb8" stroke-width="1.6" stroke-linecap="round"/>
</svg>"##;
    let busy_frames: Vec<String> = (0..8)
        .map(|index| {
            let angle = index * 45;
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<g transform="rotate({angle} 16 16)">
<ellipse cx="16" cy="9.5" rx="3.6" ry="5.2" fill="#ff8fb8" stroke="#4a1d3a" stroke-width="1.2"/>
<ellipse cx="16" cy="9.5" rx="3.6" ry="5.2" fill="#ff8fb8" stroke="#4a1d3a" stroke-width="1.2" transform="rotate(72 16 16)"/>
<ellipse cx="16" cy="9.5" rx="3.6" ry="5.2" fill="#ff8fb8" stroke="#4a1d3a" stroke-width="1.2" transform="rotate(144 16 16)"/>
<ellipse cx="16" cy="9.5" rx="3.6" ry="5.2" fill="#ff8fb8" stroke="#4a1d3a" stroke-width="1.2" transform="rotate(216 16 16)"/>
<ellipse cx="16" cy="9.5" rx="3.6" ry="5.2" fill="#ff8fb8" stroke="#4a1d3a" stroke-width="1.2" transform="rotate(288 16 16)"/>
<circle cx="16" cy="16" r="3.2" fill="#ffcf5c" stroke="#4a1d3a" stroke-width="1.2"/>
</g>
</svg>"##
            )
        })
        .collect();
    theme_with_roles(
        "com.pointerforge.sakura",
        "Sakura Breeze",
        "Soft pink blossom cursors with a spinning sakura spinner.",
        vec![
            (RoleId::Arrow, static_role(arrow_svg, (3, 2))),
            (RoleId::Text, static_role(text_svg, (16, 16))),
            (RoleId::Link, static_role(link_svg, (13, 5))),
            (RoleId::Busy, animated_role(&busy_frames, 90, (16, 16))),
            (RoleId::Precision, static_role(precision_svg, (16, 16))),
            (RoleId::Unavailable, static_role(unavailable_svg, (16, 16))),
        ],
    )
}

fn mecha_theme() -> Theme {
    let arrow_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<defs>
<linearGradient id="core" x1="0" y1="0" x2="1" y2="1">
<stop offset="0" stop-color="#22d3ee"/>
<stop offset="1" stop-color="#0ea5e9"/>
</linearGradient>
</defs>
<path d="M3 2 L3 25 L9.5 19.5 L14 29 L18 27 L13.5 18 L22 18 Z" fill="#0b1220" stroke="#0b1220" stroke-width="2.5" stroke-linejoin="miter"/>
<path d="M3 2 L3 25 L9.5 19.5 L14 29 L18 27 L13.5 18 L22 18 Z" fill="#1e293b" stroke="#22d3ee" stroke-width="1.5" stroke-linejoin="miter"/>
<path d="M5.5 6 L5.5 20 L9 16.8 L12.2 24 L14 23.2 L10.8 16 L17 16 Z" fill="url(#core)"/>
<path d="M6.5 8 L6.5 17 L8.5 15.2 L11.2 21.2" fill="none" stroke="#ff7a1a" stroke-width="1.2" stroke-linecap="round"/>
<g transform="translate(25 7)" stroke="#22d3ee" stroke-width="1.2" fill="none">
<circle cx="0" cy="0" r="3"/>
<path d="M-5 0 H-2 M2 0 H5 M0 -5 V-2 M0 2 V5"/>
</g>
</svg>"##;
    let text_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M10 4 H22 M10 28 H22 M16 4 V28" fill="none" stroke="#0b1220" stroke-width="6" stroke-linecap="square"/>
<path d="M10 4 H22 M10 28 H22 M16 4 V28" fill="none" stroke="#22d3ee" stroke-width="2.4" stroke-linecap="square"/>
<rect x="14.5" y="14.5" width="3" height="3" fill="#ff7a1a"/>
</svg>"##;
    let link_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M12 28 C9 25 8 22 8 19 V12 C8 10.5 9.2 9.5 10.5 9.5 C11.8 9.5 13 10.5 13 12 V7 C13 5.5 14.2 4.5 15.5 4.5 C16.8 4.5 18 5.5 18 7 V12 V9 C18 7.5 19.2 6.5 20.5 6.5 C21.8 6.5 23 7.5 23 9 V14 V12 C23 10.5 24.2 9.5 25.5 9.5 C26.8 9.5 28 10.5 28 12 V21 C28 25 25 28 21 28 Z" fill="#1e293b" stroke="#22d3ee" stroke-width="1.6" stroke-linejoin="round"/>
<path d="M13 17 H23" stroke="#ff7a1a" stroke-width="2" stroke-linecap="round"/>
<g transform="translate(25 7)" stroke="#22d3ee" stroke-width="1.2" fill="none">
<circle cx="0" cy="0" r="3"/>
<path d="M-5 0 H-2 M2 0 H5 M0 -5 V-2 M0 2 V5"/>
</g>
</svg>"##;
    let precision_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<circle cx="16" cy="16" r="7" fill="none" stroke="#0b1220" stroke-width="4.5"/>
<path d="M16 2 V10 M16 22 V30 M2 16 H10 M22 16 H30" stroke="#0b1220" stroke-width="4.5" stroke-linecap="square"/>
<circle cx="16" cy="16" r="7" fill="none" stroke="#22d3ee" stroke-width="2"/>
<path d="M16 2 V10 M16 22 V30 M2 16 H10 M22 16 H30" stroke="#22d3ee" stroke-width="2" stroke-linecap="square"/>
<rect x="14.5" y="14.5" width="3" height="3" fill="#ff7a1a"/>
</svg>"##;
    let unavailable_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<polygon points="16,4 27,10 27,22 16,28 5,22 5,10" fill="#0b1220" stroke="#22d3ee" stroke-width="2"/>
<path d="M10 10 L22 22" stroke="#ff7a1a" stroke-width="2.8" stroke-linecap="square"/>
</svg>"##;
    let busy_frames: Vec<String> = (0..8)
        .map(|index| {
            let angle = index * 45;
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<g transform="rotate({angle} 16 16)">
<polygon points="16,4.5 25.5,10 25.5,22 16,27.5 6.5,22 6.5,10" fill="none" stroke="#0b1220" stroke-width="5" stroke-linejoin="miter"/>
<polygon points="16,4.5 25.5,10 25.5,22 16,27.5 6.5,22 6.5,10" fill="#1e293b" stroke="#22d3ee" stroke-width="2" stroke-linejoin="miter"/>
<polygon points="16,9 22,12.5 22,19.5 16,23 10,19.5 10,12.5" fill="none" stroke="#ff7a1a" stroke-width="1.6" stroke-linejoin="miter"/>
<circle cx="16" cy="16" r="2.4" fill="#22d3ee"/>
</g>
</svg>"##
            )
        })
        .collect();
    theme_with_roles(
        "com.pointerforge.mecha",
        "Mecha Core",
        "Sci-fi HUD cursors with a rotating reactor core.",
        vec![
            (RoleId::Arrow, static_role(arrow_svg, (3, 2))),
            (RoleId::Text, static_role(text_svg, (16, 16))),
            (RoleId::Link, static_role(link_svg, (13, 5))),
            (RoleId::Busy, animated_role(&busy_frames, 80, (16, 16))),
            (RoleId::Precision, static_role(precision_svg, (16, 16))),
            (RoleId::Unavailable, static_role(unavailable_svg, (16, 16))),
        ],
    )
}

fn pixel_theme() -> Theme {
    let arrow_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32" shape-rendering="crispEdges">
<path d="M2 2 L2 26 L8 20 L12 28 L16 26 L12 18 L20 18 Z" fill="#ff9f43" stroke="#2b1b12" stroke-width="2" stroke-linejoin="miter"/>
<path d="M5 6 L5 20 L8 17 L11 24 L13 23 L10 16 L16 16 Z" fill="#ffe8c2"/>
<g fill="#ff6b9d" stroke="#2b1b12" stroke-width="1">
<rect x="21" y="6" width="2" height="2"/>
<rect x="24" y="5" width="2" height="2"/>
<rect x="27" y="6" width="2" height="2"/>
<rect x="22" y="9" width="5" height="4"/>
</g>
</svg>"##;
    let text_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32" shape-rendering="crispEdges">
<rect x="14" y="4" width="4" height="24" fill="#2b1b12"/>
<rect x="15" y="5" width="2" height="22" fill="#ff9f43"/>
<rect x="10" y="4" width="12" height="3" fill="#2b1b12"/>
<rect x="11" y="5" width="10" height="1" fill="#ffe8c2"/>
<rect x="10" y="25" width="12" height="3" fill="#2b1b12"/>
<rect x="11" y="26" width="10" height="1" fill="#ffe8c2"/>
</svg>"##;
    let link_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32" shape-rendering="crispEdges">
<path d="M12 28 C9 25 8 22 8 19 V12 C8 10.5 9.2 9.5 10.5 9.5 C11.8 9.5 13 10.5 13 12 V7 C13 5.5 14.2 4.5 15.5 4.5 C16.8 4.5 18 5.5 18 7 V12 V9 C18 7.5 19.2 6.5 20.5 6.5 C21.8 6.5 23 7.5 23 9 V14 V12 C23 10.5 24.2 9.5 25.5 9.5 C26.8 9.5 28 10.5 28 12 V21 C28 25 25 28 21 28 Z" fill="#ff9f43" stroke="#2b1b12" stroke-width="2" stroke-linejoin="miter"/>
<path d="M13 17 H23" stroke="#ffe8c2" stroke-width="2" stroke-linecap="square"/>
<g fill="#ff6b9d" stroke="#2b1b12" stroke-width="1">
<rect x="21" y="6" width="2" height="2"/>
<rect x="24" y="5" width="2" height="2"/>
<rect x="27" y="6" width="2" height="2"/>
<rect x="22" y="9" width="5" height="4"/>
</g>
</svg>"##;
    let precision_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32" shape-rendering="crispEdges">
<rect x="15" y="2" width="2" height="8" fill="#2b1b12"/>
<rect x="15" y="22" width="2" height="8" fill="#2b1b12"/>
<rect x="2" y="15" width="8" height="2" fill="#2b1b12"/>
<rect x="22" y="15" width="8" height="2" fill="#2b1b12"/>
<rect x="10" y="10" width="12" height="12" fill="none" stroke="#2b1b12" stroke-width="2"/>
<rect x="12" y="12" width="8" height="8" fill="none" stroke="#ff9f43" stroke-width="2"/>
<rect x="15" y="15" width="2" height="2" fill="#ff6b9d"/>
</svg>"##;
    let unavailable_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32" shape-rendering="crispEdges">
<rect x="10" y="4" width="12" height="24" fill="#2b1b12"/>
<rect x="4" y="10" width="24" height="12" fill="#2b1b12"/>
<rect x="6" y="6" width="20" height="20" fill="#2b1b12"/>
<rect x="8" y="8" width="16" height="16" fill="#ffe8c2"/>
<rect x="10" y="10" width="12" height="12" fill="#ff6b9d"/>
<path d="M10 10 L22 22" stroke="#2b1b12" stroke-width="3"/>
</svg>"##;
    let busy_frames: Vec<String> = [0, 90, 180, 270]
        .into_iter()
        .map(|angle| {
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32" shape-rendering="crispEdges">
<g transform="rotate({angle} 16 16)">
<path d="M6 16 L12 10 H20 L26 16 L20 22 H12 Z" fill="#ff9f43" stroke="#2b1b12" stroke-width="2" stroke-linejoin="miter"/>
<path d="M20 16 L27 10 V22 Z" fill="#ff6b9d" stroke="#2b1b12" stroke-width="2" stroke-linejoin="miter"/>
<rect x="10" y="14" width="2" height="2" fill="#2b1b12"/>
<rect x="14" y="12" width="4" height="2" fill="#ffe8c2"/>
<rect x="14" y="18" width="4" height="2" fill="#ffe8c2"/>
</g>
</svg>"##
            )
        })
        .collect();
    theme_with_roles(
        "com.pointerforge.pixel",
        "Pixel Paws",
        "Chunky pixel-art cat paws and a spinning fish.",
        vec![
            (RoleId::Arrow, static_role(arrow_svg, (3, 2))),
            (RoleId::Text, static_role(text_svg, (16, 16))),
            (RoleId::Link, static_role(link_svg, (13, 5))),
            (RoleId::Busy, animated_role(&busy_frames, 120, (16, 16))),
            (RoleId::Precision, static_role(precision_svg, (16, 16))),
            (RoleId::Unavailable, static_role(unavailable_svg, (16, 16))),
        ],
    )
}

fn ghost_theme() -> Theme {
    let arrow_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M3 2 L3 25 L9.5 19.5 L14 29 L18 27 L13.5 18 L22 18 Z" fill="#f8fafc" stroke="#1e1b4b" stroke-width="2" stroke-linejoin="round"/>
<path d="M5.5 6 L5.5 20 L9 16.8 L12.2 24 L14 23.2 L10.8 16 L17 16 Z" fill="#c4b5fd"/>
<g transform="translate(23 8)">
<path d="M-4 4 C-4 0 -1 -2 2 -2 C5 -2 8 0 8 4 V10 L6 8 L4 10 L2 8 L0 10 V4 Z" fill="#f8fafc" stroke="#1e1b4b" stroke-width="1.2" stroke-linejoin="round"/>
<circle cx="0.5" cy="2" r="0.9" fill="#1e1b4b"/>
<circle cx="4.5" cy="2" r="0.9" fill="#1e1b4b"/>
<circle cx="-0.8" cy="4" r="0.8" fill="#f472b6" opacity="0.8"/>
<circle cx="5.8" cy="4" r="0.8" fill="#f472b6" opacity="0.8"/>
</g>
</svg>"##;
    let text_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M10 4 H22 M10 28 H22 M16 4 V28" fill="none" stroke="#1e1b4b" stroke-width="5.5" stroke-linecap="round"/>
<path d="M10 4 H22 M10 28 H22 M16 4 V28" fill="none" stroke="#c4b5fd" stroke-width="2.6" stroke-linecap="round"/>
<circle cx="16" cy="16" r="2" fill="#f472b6"/>
</svg>"##;
    let link_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M12 28 C9 25 8 22 8 19 V12 C8 10.5 9.2 9.5 10.5 9.5 C11.8 9.5 13 10.5 13 12 V7 C13 5.5 14.2 4.5 15.5 4.5 C16.8 4.5 18 5.5 18 7 V12 V9 C18 7.5 19.2 6.5 20.5 6.5 C21.8 6.5 23 7.5 23 9 V14 V12 C23 10.5 24.2 9.5 25.5 9.5 C26.8 9.5 28 10.5 28 12 V21 C28 25 25 28 21 28 Z" fill="#f8fafc" stroke="#1e1b4b" stroke-width="2" stroke-linejoin="round"/>
<path d="M13 17 H23" stroke="#c4b5fd" stroke-width="2" stroke-linecap="round"/>
<g transform="translate(23 8)">
<path d="M-4 4 C-4 0 -1 -2 2 -2 C5 -2 8 0 8 4 V10 L6 8 L4 10 L2 8 L0 10 V4 Z" fill="#f8fafc" stroke="#1e1b4b" stroke-width="1.2" stroke-linejoin="round"/>
<circle cx="0.5" cy="2" r="0.9" fill="#1e1b4b"/>
<circle cx="4.5" cy="2" r="0.9" fill="#1e1b4b"/>
</g>
</svg>"##;
    let precision_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<circle cx="16" cy="16" r="7" fill="none" stroke="#1e1b4b" stroke-width="4.5"/>
<path d="M16 2 V10 M16 22 V30 M2 16 H10 M22 16 H30" stroke="#1e1b4b" stroke-width="4.5" stroke-linecap="round"/>
<circle cx="16" cy="16" r="7" fill="none" stroke="#c4b5fd" stroke-width="2"/>
<path d="M16 2 V10 M16 22 V30 M2 16 H10 M22 16 H30" stroke="#c4b5fd" stroke-width="2" stroke-linecap="round"/>
<circle cx="16" cy="16" r="2" fill="#f472b6"/>
</svg>"##;
    let unavailable_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<circle cx="16" cy="16" r="10" fill="#f8fafc" stroke="#1e1b4b" stroke-width="2.4"/>
<circle cx="16" cy="16" r="10" fill="none" stroke="#c4b5fd" stroke-width="1.6"/>
<path d="M9 9 L23 23" stroke="#1e1b4b" stroke-width="3.2" stroke-linecap="round"/>
<path d="M9 9 L23 23" stroke="#f472b6" stroke-width="1.6" stroke-linecap="round"/>
</svg>"##;
    let busy_frames: Vec<String> = (0..8)
        .map(|index| {
            let angle = index * 45;
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
<path d="M5 5 L5.7 6.8 L7.5 7.5 L5.7 8.2 L5 10 L4.3 8.2 L2.5 7.5 L4.3 6.8 Z" fill="#fde047"/>
<path d="M27 22 L27.6 23.6 L29 24.2 L27.6 24.8 L27 26.4 L26.4 24.8 L25 24.2 L26.4 23.6 Z" fill="#fde047"/>
<g transform="rotate({angle} 16 16)">
<path d="M8 18 C8 10 11 6 16 6 C21 6 24 10 24 18 V26 L21 23 L18 26 L16 23 L14 26 L11 23 L8 26 Z" fill="#f8fafc" stroke="#1e1b4b" stroke-width="2" stroke-linejoin="round"/>
<circle cx="13" cy="14" r="1.6" fill="#1e1b4b"/>
<circle cx="19" cy="14" r="1.6" fill="#1e1b4b"/>
<circle cx="11" cy="17" r="1.2" fill="#f472b6" opacity="0.8"/>
<circle cx="21" cy="17" r="1.2" fill="#f472b6" opacity="0.8"/>
<path d="M14 18 Q16 20 18 18" fill="none" stroke="#1e1b4b" stroke-width="1.2" stroke-linecap="round"/>
</g>
</svg>"##
            )
        })
        .collect();
    theme_with_roles(
        "com.pointerforge.ghost",
        "Boo!",
        "Friendly little ghosts with a spinning haunt.",
        vec![
            (RoleId::Arrow, static_role(arrow_svg, (3, 2))),
            (RoleId::Text, static_role(text_svg, (16, 16))),
            (RoleId::Link, static_role(link_svg, (13, 5))),
            (RoleId::Busy, animated_role(&busy_frames, 90, (16, 16))),
            (RoleId::Precision, static_role(precision_svg, (16, 16))),
            (RoleId::Unavailable, static_role(unavailable_svg, (16, 16))),
        ],
    )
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
    fn builtin_themes_are_valid_and_distinct() {
        let themes = builtin_themes();
        assert_eq!(themes.len(), 6);
        let mut ids = std::collections::HashSet::new();
        for theme in &themes {
            theme.validate().unwrap();
            assert!(ids.insert(theme.id.clone()), "duplicate id {}", theme.id);
            for role in [RoleId::Arrow, RoleId::Text, RoleId::Link, RoleId::Busy] {
                assert!(
                    theme.roles.contains_key(&role),
                    "{} is missing {}",
                    theme.id,
                    role.as_str()
                );
            }
            if theme.id != "com.pointerforge.aurora" {
                assert!(theme.roles.contains_key(&RoleId::Precision));
                assert!(theme.roles.contains_key(&RoleId::Unavailable));
            }
            let busy = &theme.roles[&RoleId::Busy].variants[0];
            assert!(busy.frames.len() > 1, "{} busy must animate", theme.id);
            assert!(busy.frames.iter().all(|frame| frame.delay_ms > 0));
            let arrow = &theme.roles[&RoleId::Arrow].variants[0];
            assert_eq!(arrow.frames[0].image.width, 32);
            assert!(
                arrow.frames[0]
                    .image
                    .pixels
                    .chunks_exact(4)
                    .any(|pixel| pixel[3] > 0)
            );
        }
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

    fn gif_bytes(count: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        let frame = image::Frame::from_parts(
            image::RgbaImage::new(1, 1),
            0,
            0,
            image::Delay::from_numer_denom_ms(40, 1),
        );
        image::codecs::gif::GifEncoder::new(&mut bytes)
            .encode_frames(std::iter::repeat_n(frame, count))
            .unwrap();
        bytes
    }

    #[test]
    fn gif_frame_limit_preserves_static_and_animated_delays() {
        assert_eq!(decode_gif(&gif_bytes(1)).unwrap()[0].delay_ms, 0);
        let frames = decode_gif(&gif_bytes(MAX_FRAMES)).unwrap();
        assert_eq!(frames.len(), MAX_FRAMES);
        assert!(frames.iter().all(|frame| frame.delay_ms == 40));
        let err = decode_gif(&gif_bytes(MAX_FRAMES + 1)).unwrap_err();
        assert!(err.to_string().contains("more than"));
    }

    #[test]
    fn rejects_oversized_files_and_raster_dimensions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.png");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_INPUT_BYTES + 1)
            .unwrap();
        assert!(
            import_image_file(&path)
                .unwrap_err()
                .to_string()
                .contains("image file exceeds")
        );

        let mut png = Cursor::new(Vec::new());
        image::DynamicImage::new_luma8(MAX_INPUT_DIMENSION + 1, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let mut gif = gif_bytes(1);
        gif[6..8].copy_from_slice(&((MAX_INPUT_DIMENSION + 1) as u16).to_le_bytes());
        for (data, ext) in [(png.into_inner(), "png"), (gif, "gif")] {
            assert!(matches!(
                decode_image_bytes(&data, ext),
                Err(RenderError::Image(image::ImageError::Limits(_)))
            ));
        }
    }

    #[test]
    fn svg_image_references_must_be_bounded_and_self_contained() {
        let svg = |href: &str| {
            format!(
                "<svg xmlns='http://www.w3.org/2000/svg' width='1' height='1'><image width='1' height='1' href='{href}'/></svg>"
            )
        };
        assert!(rasterize_svg(svg("external.png").as_bytes()).is_err());
        let gif = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==";
        assert!(rasterize_svg(svg(gif).as_bytes()).is_ok());
    }

    #[test]
    fn rejects_deep_and_oversized_svg_trees() {
        for content in [
            format!(
                "{}<rect width='1' height='1'/>{}",
                "<g>".repeat(80),
                "</g>".repeat(80)
            ),
            "<g/>".repeat(10_001),
        ] {
            let svg = format!(
                "<svg xmlns='http://www.w3.org/2000/svg' width='32' height='32'>{content}</svg>"
            );
            assert!(matches!(
                rasterize_svg(svg.as_bytes()),
                Err(RenderError::Svg(_))
            ));
        }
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
