use crate::error::FormatError;
use pf_core::{Frame, RgbaImage, Role, RoleId, Theme, Variant};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const XCURSOR_MAGIC: u32 = 0x7275_6358; // "Xcur" little-endian
const XCURSOR_FILE_VERSION: u32 = 0x0001_0000;
const XCURSOR_IMAGE_TYPE: u32 = 0xfffd_0002;
const XCURSOR_IMAGE_VERSION: u32 = 1;
const XCURSOR_IMAGE_HEADER_LEN: u32 = 36;
const MAX_XCURSOR_IMAGES: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XcursorImage {
    pub nominal_size: u16,
    pub width: u16,
    pub height: u16,
    pub hotspot: (u16, u16),
    pub delay_ms: u16,
    pub image: RgbaImage,
}

pub fn parse_xcursor(bytes: &[u8]) -> Result<Vec<XcursorImage>, FormatError> {
    if bytes.len() < 16 {
        return Err(FormatError::InvalidXcursor(
            "file is shorter than Xcursor header".into(),
        ));
    }
    let magic = read_u32(bytes, 0)?;
    if magic != XCURSOR_MAGIC {
        return Err(FormatError::InvalidXcursor(format!(
            "bad magic 0x{magic:08x} (expected 0x{XCURSOR_MAGIC:08x})"
        )));
    }
    let header_size = read_u32(bytes, 4)? as usize;
    let version = read_u32(bytes, 8)?;
    if header_size < 16 || header_size > bytes.len() {
        return Err(FormatError::InvalidXcursor(format!(
            "invalid header size {header_size}"
        )));
    }
    if version >> 16 != 1 {
        return Err(FormatError::InvalidXcursor(format!(
            "unsupported Xcursor version 0x{version:08x}"
        )));
    }
    let ntoc = read_u32(bytes, 12)? as usize;
    if ntoc > MAX_XCURSOR_IMAGES {
        return Err(FormatError::LimitExceeded(format!(
            "Xcursor has {ntoc} TOC entries, limit is {MAX_XCURSOR_IMAGES}"
        )));
    }
    let toc_end = header_size
        .checked_add(
            ntoc.checked_mul(12)
                .ok_or_else(|| FormatError::InvalidXcursor("TOC size overflow".into()))?,
        )
        .ok_or_else(|| FormatError::InvalidXcursor("TOC offset overflow".into()))?;
    if toc_end > bytes.len() {
        return Err(FormatError::InvalidXcursor("truncated TOC".into()));
    }

    let mut images = Vec::new();
    for index in 0..ntoc {
        let toc = header_size + index * 12;
        let chunk_type = read_u32(bytes, toc)?;
        let subtype = read_u32(bytes, toc + 4)?;
        let position = read_u32(bytes, toc + 8)? as usize;
        if chunk_type != XCURSOR_IMAGE_TYPE {
            continue;
        }
        let chunk_header_size = read_u32(bytes, position)?;
        if chunk_header_size < XCURSOR_IMAGE_HEADER_LEN {
            return Err(FormatError::InvalidXcursor(format!(
                "image chunk header size {chunk_header_size} is too small"
            )));
        }
        let chunk_type = read_u32(bytes, position + 4)?;
        if chunk_type != XCURSOR_IMAGE_TYPE {
            return Err(FormatError::InvalidXcursor(format!(
                "TOC type 0x{chunk_type:08x} does not match image chunk"
            )));
        }
        let chunk_version = read_u32(bytes, position + 12)?;
        if chunk_version != XCURSOR_IMAGE_VERSION {
            return Err(FormatError::InvalidXcursor(format!(
                "unsupported image chunk version {chunk_version}"
            )));
        }
        let width = read_u32(bytes, position + 16)?;
        let height = read_u32(bytes, position + 20)?;
        let xhot = read_u32(bytes, position + 24)?;
        let yhot = read_u32(bytes, position + 28)?;
        let delay = read_u32(bytes, position + 32)?;
        if width == 0 || height == 0 || width > 512 || height > 512 {
            return Err(FormatError::InvalidXcursor(format!(
                "invalid image dimensions {width}x{height}"
            )));
        }
        if xhot >= width || yhot >= height {
            return Err(FormatError::InvalidXcursor(format!(
                "hotspot ({xhot}, {yhot}) is outside {width}x{height}"
            )));
        }
        let pixel_offset = position
            .checked_add(chunk_header_size as usize)
            .ok_or_else(|| FormatError::InvalidXcursor("pixel offset overflow".into()))?;
        let pixel_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| FormatError::InvalidXcursor("pixel size overflow".into()))?;
        let pixel_end = pixel_offset
            .checked_add(pixel_bytes)
            .ok_or_else(|| FormatError::InvalidXcursor("pixel end overflow".into()))?;
        if pixel_end > bytes.len() {
            return Err(FormatError::InvalidXcursor("truncated image pixels".into()));
        }
        let mut pixels = Vec::with_capacity(pixel_bytes);
        for chunk in bytes[pixel_offset..pixel_end].chunks_exact(4) {
            let argb = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            pixels.extend_from_slice(&argb_to_rgba(argb));
        }
        let nominal_size = u16::try_from(subtype).map_err(|_| {
            FormatError::InvalidXcursor(format!("nominal size {subtype} exceeds u16"))
        })?;
        if nominal_size == 0 {
            return Err(FormatError::InvalidXcursor("nominal size is zero".into()));
        }
        images.push(XcursorImage {
            nominal_size,
            width: width as u16,
            height: height as u16,
            hotspot: (xhot as u16, yhot as u16),
            delay_ms: delay.min(u16::MAX as u32) as u16,
            image: RgbaImage::new(width, height, pixels)?,
        });
    }
    if images.is_empty() {
        return Err(FormatError::InvalidXcursor(
            "file contains no image chunks".into(),
        ));
    }
    Ok(images)
}

pub fn write_xcursor(images: &[XcursorImage]) -> Result<Vec<u8>, FormatError> {
    if images.is_empty() {
        return Err(FormatError::InvalidXcursor(
            "cannot write an empty Xcursor file".into(),
        ));
    }
    if images.len() > MAX_XCURSOR_IMAGES {
        return Err(FormatError::LimitExceeded(format!(
            "Xcursor contains {} images, limit is {MAX_XCURSOR_IMAGES}",
            images.len()
        )));
    }
    for image in images {
        image.image.validate()?;
        if image.image.width != image.width as u32 || image.image.height != image.height as u32 {
            return Err(FormatError::InvalidXcursor(
                "XcursorImage dimensions do not match its pixel buffer".into(),
            ));
        }
        if image.width == 0 || image.height == 0 || image.width > 512 || image.height > 512 {
            return Err(FormatError::InvalidXcursor(format!(
                "invalid image dimensions {}x{}",
                image.width, image.height
            )));
        }
        if image.hotspot.0 >= image.width || image.hotspot.1 >= image.height {
            return Err(FormatError::InvalidXcursor(format!(
                "hotspot ({}, {}) is outside {}x{}",
                image.hotspot.0, image.hotspot.1, image.width, image.height
            )));
        }
        if image.nominal_size == 0 {
            return Err(FormatError::InvalidXcursor("nominal size is zero".into()));
        }
    }

    let ntoc = images.len();
    let header_len = 16 + ntoc * 12;
    let mut positions = Vec::with_capacity(ntoc);
    let mut position = header_len;
    for image in images {
        positions.push(position as u32);
        let chunk_len = XCURSOR_IMAGE_HEADER_LEN as usize + image.image.pixels.len();
        position = position
            .checked_add(chunk_len)
            .ok_or_else(|| FormatError::InvalidXcursor("Xcursor file size overflow".into()))?;
    }

    let mut out = Vec::with_capacity(position);
    out.extend_from_slice(&XCURSOR_MAGIC.to_le_bytes());
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&XCURSOR_FILE_VERSION.to_le_bytes());
    out.extend_from_slice(&(ntoc as u32).to_le_bytes());
    for (image, position) in images.iter().zip(&positions) {
        out.extend_from_slice(&XCURSOR_IMAGE_TYPE.to_le_bytes());
        out.extend_from_slice(&(image.nominal_size as u32).to_le_bytes());
        out.extend_from_slice(&position.to_le_bytes());
    }
    for image in images {
        out.extend_from_slice(&XCURSOR_IMAGE_HEADER_LEN.to_le_bytes());
        out.extend_from_slice(&XCURSOR_IMAGE_TYPE.to_le_bytes());
        out.extend_from_slice(&(image.nominal_size as u32).to_le_bytes());
        out.extend_from_slice(&XCURSOR_IMAGE_VERSION.to_le_bytes());
        out.extend_from_slice(&(image.width as u32).to_le_bytes());
        out.extend_from_slice(&(image.height as u32).to_le_bytes());
        out.extend_from_slice(&(image.hotspot.0 as u32).to_le_bytes());
        out.extend_from_slice(&(image.hotspot.1 as u32).to_le_bytes());
        out.extend_from_slice(&(image.delay_ms as u32).to_le_bytes());
        for pixel in image.image.pixels.chunks_exact(4) {
            let argb = rgba_to_argb([pixel[0], pixel[1], pixel[2], pixel[3]]);
            out.extend_from_slice(&argb.to_le_bytes());
        }
    }
    Ok(out)
}

fn argb_to_rgba(argb: u32) -> [u8; 4] {
    let a = ((argb >> 24) & 0xff) as u8;
    if a == 0 {
        return [0, 0, 0, 0];
    }
    let r = ((argb >> 16) & 0xff) as u32;
    let g = ((argb >> 8) & 0xff) as u32;
    let b = (argb & 0xff) as u32;
    let a32 = a as u32;
    [
        ((r * 255 + a32 / 2) / a32).min(255) as u8,
        ((g * 255 + a32 / 2) / a32).min(255) as u8,
        ((b * 255 + a32 / 2) / a32).min(255) as u8,
        a,
    ]
}

fn rgba_to_argb(rgba: [u8; 4]) -> u32 {
    let a = rgba[3] as u32;
    let r = (rgba[0] as u32 * a + 127) / 255;
    let g = (rgba[1] as u32 * a + 127) / 255;
    let b = (rgba[2] as u32 * a + 127) / 255;
    (a << 24) | (r << 16) | (g << 8) | b
}

/// Read an Xcursor theme directory (`<dir>/cursors/` + `index.theme`) into a Theme.
pub fn read_xcursor_theme_dir(dir: &Path) -> Result<Theme, FormatError> {
    let cursors_dir = dir.join("cursors");
    if !cursors_dir.is_dir() {
        return Err(FormatError::InvalidXcursor(format!(
            "{} does not contain a cursors/ directory",
            dir.display()
        )));
    }
    let index = read_index_theme(dir);
    let theme_name = index
        .name
        .clone()
        .unwrap_or_else(|| dir_name(dir).unwrap_or_else(|| "Xcursor Theme".into()));
    let id = format!("pforge.xcursor.{}", sanitize_id(&theme_name));
    let mut theme = Theme::new(id, theme_name);
    theme.version = "1.0.0".into();
    theme.description = Some("Imported from an Xcursor theme".into());

    let mut candidates: BTreeMap<RoleId, Vec<(String, Vec<XcursorImage>)>> = BTreeMap::new();
    let entries = std::fs::read_dir(&cursors_dir)?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some(role) = RoleId::from_xcursor_name(file_name) else {
            continue;
        };
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        let images = match parse_xcursor(&bytes) {
            Ok(images) => images,
            Err(_) => continue,
        };
        candidates
            .entry(role)
            .or_default()
            .push((file_name.to_string(), images));
    }

    for (role, mut files) in candidates {
        files.sort_by_key(|(name, _)| {
            if name == role.xcursor_primary() {
                0
            } else if role.xcursor_names().iter().any(|alias| alias == name) {
                1
            } else {
                2
            }
        });
        let Some((_, images)) = files.into_iter().next() else {
            continue;
        };
        let mut by_size: BTreeMap<u16, Vec<XcursorImage>> = BTreeMap::new();
        for image in images {
            by_size.entry(image.nominal_size).or_default().push(image);
        }
        let mut variants = Vec::new();
        for (size, images) in by_size {
            let first = &images[0];
            let width = first.image.width;
            let height = first.image.height;
            let hotspot = first.hotspot;
            let animated = images.len() > 1 || images.iter().any(|image| image.delay_ms > 0);
            let mut frames = Vec::new();
            for image in images {
                if image.image.width != width || image.image.height != height {
                    continue;
                }
                let delay_ms = if animated {
                    image.delay_ms.clamp(10, 1000)
                } else {
                    0
                };
                frames.push(Frame {
                    image: image.image,
                    delay_ms,
                });
            }
            if frames.is_empty() {
                continue;
            }
            if frames.len() == 1 {
                frames[0].delay_ms = 0;
            }
            variants.push(Variant {
                size_px: size,
                scale: 1.0,
                hotspot,
                frames,
            });
        }
        if !variants.is_empty() {
            theme.roles.insert(role, Role { variants });
        }
    }

    if theme.roles.is_empty() {
        return Err(FormatError::InvalidXcursor(
            "no recognized cursor files were found in cursors/".into(),
        ));
    }
    theme.validate()?;
    Ok(theme)
}

/// Write a Theme as an Xcursor theme directory. Returns the installed theme name.
pub fn write_xcursor_theme(
    theme: &Theme,
    target_dir: &Path,
    theme_name: &str,
) -> Result<(), FormatError> {
    theme.validate()?;
    let theme_name = sanitize_theme_name(theme_name);
    let cursors_dir = target_dir.join("cursors");
    std::fs::create_dir_all(&cursors_dir)?;

    let mut written = BTreeSet::new();
    for (role, role_data) in &theme.roles {
        let mut images = Vec::new();
        for variant in &role_data.variants {
            let animated = variant.frames.len() > 1;
            for frame in &variant.frames {
                images.push(XcursorImage {
                    nominal_size: variant.size_px,
                    width: frame.image.width as u16,
                    height: frame.image.height as u16,
                    hotspot: variant.hotspot,
                    delay_ms: if animated {
                        frame.delay_ms.clamp(10, 1000)
                    } else {
                        0
                    },
                    image: frame.image.clone(),
                });
            }
        }
        images.sort_by_key(|image| image.nominal_size);
        let bytes = write_xcursor(&images)?;
        let primary = role.xcursor_primary();
        let primary_path = cursors_dir.join(primary);
        std::fs::write(&primary_path, &bytes)?;
        written.insert(primary.to_string());
        for alias in role.xcursor_aliases() {
            if written.contains(alias) {
                continue;
            }
            let alias_path = cursors_dir.join(alias);
            write_alias(&primary_path, &alias_path, primary)?;
            written.insert(alias.to_string());
        }
    }

    let index = format!(
        "[Icon Theme]\nName={theme_name}\nComment=PointerForge cursor theme\nInherits=Adwaita\n"
    );
    std::fs::write(target_dir.join("index.theme"), index)?;
    let cursor_theme = format!("[Icon Theme]\nInherits={theme_name}\n");
    std::fs::write(target_dir.join("cursor.theme"), cursor_theme)?;
    std::fs::write(target_dir.join(".pointerforge"), &theme.id)?;
    Ok(())
}

fn write_alias(
    primary_path: &Path,
    alias_path: &Path,
    primary_name: &str,
) -> Result<(), FormatError> {
    #[cfg(not(unix))]
    let _ = primary_name;
    if alias_path.exists() {
        let _ = std::fs::remove_file(alias_path);
    }
    #[cfg(unix)]
    {
        if std::os::unix::fs::symlink(primary_name, alias_path).is_ok() {
            return Ok(());
        }
    }
    // Windows and filesystems without symlink support fall back to a copy.
    let _ = primary_path;
    let bytes = std::fs::read(primary_path)?;
    std::fs::write(alias_path, bytes)?;
    Ok(())
}

#[derive(Default)]
struct IndexTheme {
    name: Option<String>,
    #[allow(dead_code)]
    inherits: Option<String>,
}

fn read_index_theme(dir: &Path) -> IndexTheme {
    let Ok(text) = std::fs::read_to_string(dir.join("index.theme")) else {
        return IndexTheme::default();
    };
    let mut result = IndexTheme::default();
    let mut in_icon_theme = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_icon_theme = line.eq_ignore_ascii_case("[Icon Theme]");
            continue;
        }
        if !in_icon_theme {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            let value = value.trim();
            if key.eq_ignore_ascii_case("Name") && !value.is_empty() {
                result.name = Some(value.to_string());
            } else if key.eq_ignore_ascii_case("Inherits") && !value.is_empty() {
                result.inherits = Some(value.to_string());
            }
        }
    }
    result
}

fn dir_name(dir: &Path) -> Option<String> {
    dir.file_name()
        .and_then(|name| name.to_str())
        .map(ToString::to_string)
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
        "theme".into()
    } else {
        trimmed.chars().take(40).collect()
    }
}

fn sanitize_theme_name(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.') {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "pforge-theme".into()
    } else {
        trimmed.chars().take(64).collect()
    }
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, FormatError> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or_else(|| FormatError::InvalidXcursor("unexpected end of file".into()))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_image(color: [u8; 4]) -> RgbaImage {
        let mut image = RgbaImage::filled(32, 32, [0, 0, 0, 0]).unwrap();
        for y in 0..32 {
            for x in 0..32 {
                if x < 16 && y < 16 {
                    image.set_pixel(x, y, color);
                }
            }
        }
        image
    }

    #[test]
    fn roundtrips_xcursor_images() {
        let images = vec![
            XcursorImage {
                nominal_size: 32,
                width: 32,
                height: 32,
                hotspot: (4, 5),
                delay_ms: 0,
                image: sample_image([255, 0, 0, 255]),
            },
            XcursorImage {
                nominal_size: 32,
                width: 32,
                height: 32,
                hotspot: (4, 5),
                delay_ms: 80,
                image: sample_image([0, 255, 0, 128]),
            },
        ];
        let bytes = write_xcursor(&images).unwrap();
        let parsed = parse_xcursor(&bytes).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].hotspot, (4, 5));
        assert_eq!(parsed[0].image.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(parsed[1].delay_ms, 80);
        let [r, g, b, a] = parsed[1].image.pixel(0, 0);
        assert_eq!((r, g, b, a), (0, 255, 0, 128));
    }

    #[test]
    fn writes_and_reads_theme_directory() {
        let dir = tempfile::tempdir().unwrap();
        let mut theme = Theme::new("com.example.xcursor", "Example");
        theme.roles.insert(
            RoleId::Arrow,
            Role {
                variants: vec![Variant {
                    size_px: 32,
                    scale: 1.0,
                    hotspot: (2, 2),
                    frames: vec![Frame {
                        image: sample_image([10, 20, 30, 255]),
                        delay_ms: 0,
                    }],
                }],
            },
        );
        theme.roles.insert(
            RoleId::Busy,
            Role {
                variants: vec![Variant {
                    size_px: 32,
                    scale: 1.0,
                    hotspot: (16, 16),
                    frames: vec![
                        Frame {
                            image: sample_image([255, 0, 0, 255]),
                            delay_ms: 80,
                        },
                        Frame {
                            image: sample_image([0, 0, 255, 255]),
                            delay_ms: 80,
                        },
                    ],
                }],
            },
        );
        write_xcursor_theme(&theme, dir.path(), "pforge-example").unwrap();
        assert!(dir.path().join("cursors/left_ptr").is_file());
        assert!(dir.path().join("cursors/default").is_file());
        assert!(dir.path().join("cursors/watch").is_file());
        assert!(dir.path().join("index.theme").is_file());

        let imported = read_xcursor_theme_dir(dir.path()).unwrap();
        assert!(imported.roles.contains_key(&RoleId::Arrow));
        assert!(imported.roles.contains_key(&RoleId::Busy));
        let busy = &imported.roles[&RoleId::Busy].variants[0];
        assert_eq!(busy.frames.len(), 2);
        assert_eq!(busy.frames[0].delay_ms, 80);
    }

    #[test]
    fn rejects_bad_magic() {
        assert!(parse_xcursor(b"not xcursor").is_err());
        assert!(write_xcursor(&[]).is_err());
    }
}
