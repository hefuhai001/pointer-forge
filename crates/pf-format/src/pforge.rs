use crate::error::FormatError;
use pf_core::{
    Frame, ManifestFrame, ManifestRole, ManifestVariant, RgbaImage, Role, RoleId, SCHEMA_VERSION,
    Theme, ThemeManifest, Variant,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const MAX_ENTRIES: usize = 2000;
const MAX_FILE_SIZE: u64 = 32 * 1024 * 1024;
const MAX_TOTAL_UNCOMPRESSED: u64 = 200 * 1024 * 1024;
const MAX_COMPRESSION_RATIO: u64 = 100;

pub fn read_pforge(path: &Path) -> Result<Theme, FormatError> {
    let bytes = std::fs::read(path)?;
    read_pforge_bytes(&bytes)
}

pub fn write_pforge(path: &Path, theme: &Theme) -> Result<(), FormatError> {
    let bytes = write_pforge_bytes(theme)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)?;
    Ok(())
}

pub fn read_pforge_bytes(bytes: &[u8]) -> Result<Theme, FormatError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    if archive.len() > MAX_ENTRIES {
        return Err(FormatError::LimitExceeded(format!(
            "theme package has {} entries, limit is {MAX_ENTRIES}",
            archive.len()
        )));
    }

    let mut total_uncompressed = 0u64;
    let mut names = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let file = archive.by_index(index)?;
        let name = file.name().map_err(|err| {
            FormatError::InvalidPackage(format!("entry {index} has an invalid name: {err}"))
        })?;
        validate_entry_name(&name)?;
        let size = file.size();
        let compressed = file.compressed_size();
        if size > MAX_FILE_SIZE {
            return Err(FormatError::LimitExceeded(format!(
                "entry {name} is {size} bytes, limit is {MAX_FILE_SIZE}"
            )));
        }
        if compressed > 0 && size / compressed > MAX_COMPRESSION_RATIO {
            return Err(FormatError::LimitExceeded(format!(
                "entry {name} has a compression ratio above {MAX_COMPRESSION_RATIO}:1"
            )));
        }
        total_uncompressed = total_uncompressed.saturating_add(size);
        if total_uncompressed > MAX_TOTAL_UNCOMPRESSED {
            return Err(FormatError::LimitExceeded(format!(
                "theme package expands beyond {MAX_TOTAL_UNCOMPRESSED} bytes"
            )));
        }
        names.push(name.into_owned());
    }

    let manifest_bytes = read_entry(&mut archive, "manifest.json")?;
    let manifest: ThemeManifest = serde_json::from_slice(&manifest_bytes)?;
    if manifest.schema_version != SCHEMA_VERSION {
        return Err(FormatError::Unsupported(format!(
            "theme package schema version {} is not supported (expected {SCHEMA_VERSION})",
            manifest.schema_version
        )));
    }
    let checksums_bytes = read_entry(&mut archive, "checksums.json")?;
    let checksums: BTreeMap<String, String> = serde_json::from_slice(&checksums_bytes)?;
    verify_checksum("manifest.json", &manifest_bytes, &checksums)?;

    let mut image_cache: HashMap<String, RgbaImage> = HashMap::new();
    let mut roles = BTreeMap::new();
    for (role_id, manifest_role) in &manifest.roles {
        let mut variants = Vec::with_capacity(manifest_role.variants.len());
        for manifest_variant in &manifest_role.variants {
            let mut frames = Vec::with_capacity(manifest_variant.frames.len());
            for manifest_frame in &manifest_variant.frames {
                validate_asset_path(&manifest_frame.file)?;
                let image = if let Some(cached) = image_cache.get(&manifest_frame.file) {
                    cached.clone()
                } else {
                    let data = read_entry(&mut archive, &manifest_frame.file)?;
                    verify_checksum(&manifest_frame.file, &data, &checksums)?;
                    let decoded =
                        image::load_from_memory_with_format(&data, image::ImageFormat::Png)?;
                    let rgba = decoded.to_rgba8();
                    let (width, height) = rgba.dimensions();
                    let image = RgbaImage::new(width, height, rgba.into_raw())?;
                    image_cache.insert(manifest_frame.file.clone(), image.clone());
                    image
                };
                frames.push(Frame {
                    image,
                    delay_ms: manifest_frame.delay_ms,
                });
            }
            variants.push(Variant {
                size_px: manifest_variant.size_px,
                scale: manifest_variant.scale,
                hotspot: (manifest_variant.hotspot[0], manifest_variant.hotspot[1]),
                frames,
            });
        }
        roles.insert(*role_id, Role { variants });
    }

    let theme = Theme {
        schema_version: manifest.schema_version,
        id: manifest.id,
        name: manifest.name,
        version: manifest.version,
        author: manifest.author,
        license: manifest.license,
        description: manifest.description,
        roles,
        platform_overrides: manifest.platform_overrides,
    };
    theme.validate()?;
    Ok(theme)
}

pub fn write_pforge_bytes(theme: &Theme) -> Result<Vec<u8>, FormatError> {
    theme.validate()?;
    let mut manifest_roles = BTreeMap::new();
    let mut assets: Vec<(String, Vec<u8>)> = Vec::new();
    let mut checksums: BTreeMap<String, String> = BTreeMap::new();
    let mut sizes = std::collections::BTreeSet::new();

    for (role_id, role) in &theme.roles {
        let mut manifest_variants = Vec::with_capacity(role.variants.len());
        for (variant_index, variant) in role.variants.iter().enumerate() {
            sizes.insert(variant.size_px);
            let mut manifest_frames = Vec::with_capacity(variant.frames.len());
            for (frame_index, frame) in variant.frames.iter().enumerate() {
                let file = format!(
                    "assets/{}/variant-{}/{}.png",
                    role_id.as_str(),
                    variant_index,
                    frame_index
                );
                let png = encode_png(&frame.image)?;
                checksums.insert(file.clone(), sha256_hex(&png));
                assets.push((file.clone(), png));
                manifest_frames.push(ManifestFrame {
                    file,
                    delay_ms: frame.delay_ms,
                });
            }
            manifest_variants.push(ManifestVariant {
                size_px: variant.size_px,
                scale: variant.scale,
                hotspot: [variant.hotspot.0, variant.hotspot.1],
                frames: manifest_frames,
            });
        }
        manifest_roles.insert(
            *role_id,
            ManifestRole {
                variants: manifest_variants,
            },
        );
    }

    let preview = theme
        .roles
        .get(&RoleId::Arrow)
        .and_then(|role| role.variants.first())
        .and_then(|variant| variant.frames.first())
        .or_else(|| {
            theme
                .roles
                .values()
                .flat_map(|role| role.variants.iter())
                .flat_map(|variant| variant.frames.iter())
                .next()
        });
    let preview_png = if let Some(frame) = preview {
        let png = encode_png(&frame.image)?;
        checksums.insert("preview.png".into(), sha256_hex(&png));
        Some(png)
    } else {
        None
    };

    let manifest = ThemeManifest {
        schema_version: theme.schema_version,
        id: theme.id.clone(),
        name: theme.name.clone(),
        version: theme.version.clone(),
        author: theme.author.clone(),
        license: theme.license.clone(),
        description: theme.description.clone(),
        canvas: Some(pf_core::CanvasSpec {
            base_size: 32,
            sizes: sizes.into_iter().collect(),
        }),
        roles: manifest_roles,
        platform_overrides: theme.platform_overrides.clone(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    checksums.insert("manifest.json".into(), sha256_hex(&manifest_bytes));
    let checksums_bytes = serde_json::to_vec_pretty(&checksums)?;

    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    write_zip_entry(&mut writer, "manifest.json", &manifest_bytes, options)?;
    write_zip_entry(&mut writer, "checksums.json", &checksums_bytes, options)?;
    if let Some(preview_png) = preview_png {
        write_zip_entry(&mut writer, "preview.png", &preview_png, options)?;
    }
    for (path, data) in &assets {
        write_zip_entry(&mut writer, path, data, options)?;
    }
    let cursor = writer.finish()?;
    Ok(cursor.into_inner())
}

fn write_zip_entry(
    writer: &mut ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    data: &[u8],
    options: SimpleFileOptions,
) -> Result<(), FormatError> {
    writer.start_file(name, options)?;
    writer.write_all(data)?;
    Ok(())
}

fn read_entry(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Vec<u8>, FormatError> {
    let mut file = archive
        .by_name(name)
        .map_err(|_| FormatError::InvalidPackage(format!("missing required entry {name}")))?;
    if file.size() > MAX_FILE_SIZE {
        return Err(FormatError::LimitExceeded(format!(
            "entry {name} is {} bytes, limit is {MAX_FILE_SIZE}",
            file.size()
        )));
    }
    let mut data = Vec::with_capacity(file.size() as usize);
    file.read_to_end(&mut data)?;
    Ok(data)
}

fn verify_checksum(
    name: &str,
    data: &[u8],
    checksums: &BTreeMap<String, String>,
) -> Result<(), FormatError> {
    let expected = checksums
        .get(name)
        .ok_or_else(|| FormatError::InvalidPackage(format!("checksum missing for {name}")))?;
    let actual = sha256_hex(data);
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(FormatError::ChecksumMismatch(name.to_string()));
    }
    Ok(())
}

fn validate_entry_name(name: &str) -> Result<(), FormatError> {
    if name.is_empty()
        || name.starts_with('/')
        || name.contains('\\')
        || name
            .split('/')
            .any(|part| part == ".." || part == "." || part.is_empty())
    {
        return Err(FormatError::UnsafePath(name.to_string()));
    }
    Ok(())
}

fn validate_asset_path(path: &str) -> Result<(), FormatError> {
    validate_entry_name(path)?;
    if !path.starts_with("assets/") || !path.ends_with(".png") {
        return Err(FormatError::UnsafePath(format!(
            "asset path must be under assets/ and end with .png: {path}"
        )));
    }
    if !path
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '/' | '_' | '-' | '.'))
    {
        return Err(FormatError::UnsafePath(path.to_string()));
    }
    Ok(())
}

fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, FormatError> {
    image.validate()?;
    let buffer = image::RgbaImage::from_raw(image.width, image.height, image.pixels.clone())
        .ok_or_else(|| FormatError::Other("could not build PNG buffer".into()))?;
    let mut cursor = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(buffer).write_to(&mut cursor, image::ImageFormat::Png)?;
    Ok(cursor.into_inner())
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_theme() -> Theme {
        let mut theme = Theme::new("com.example.pforge", "PForge Demo");
        theme.author = Some("PointerForge Tests".into());
        theme.license = Some("CC0-1.0".into());
        let mut arrow = RgbaImage::filled(32, 32, [0, 0, 0, 0]).unwrap();
        for y in 0..16 {
            for x in 0..16 {
                arrow.set_pixel(x, y, [255, 255, 255, 255]);
            }
        }
        theme.set_variant(
            RoleId::Arrow,
            Variant {
                size_px: 32,
                scale: 1.0,
                hotspot: (1, 2),
                frames: vec![Frame {
                    image: arrow.clone(),
                    delay_ms: 0,
                }],
            },
        );
        theme.set_variant(
            RoleId::Busy,
            Variant {
                size_px: 32,
                scale: 1.0,
                hotspot: (16, 16),
                frames: vec![
                    Frame {
                        image: arrow.clone(),
                        delay_ms: 80,
                    },
                    Frame {
                        image: RgbaImage::filled(32, 32, [255, 0, 0, 255]).unwrap(),
                        delay_ms: 80,
                    },
                ],
            },
        );
        theme
    }

    #[test]
    fn roundtrips_theme_package() {
        let theme = sample_theme();
        let bytes = write_pforge_bytes(&theme).unwrap();
        let parsed = read_pforge_bytes(&bytes).unwrap();
        assert_eq!(parsed.id, theme.id);
        assert_eq!(parsed.name, theme.name);
        assert_eq!(parsed.role_count(), 2);
        assert_eq!(parsed.roles[&RoleId::Arrow].variants[0].hotspot, (1, 2));
        assert_eq!(parsed.roles[&RoleId::Busy].variants[0].frames.len(), 2);
        assert_eq!(
            parsed.roles[&RoleId::Arrow].variants[0].frames[0].image,
            theme.roles[&RoleId::Arrow].variants[0].frames[0].image
        );
    }

    #[test]
    fn preserves_same_size_variants_with_different_scales() {
        let mut theme = sample_theme();
        theme.set_variant(
            RoleId::Arrow,
            Variant {
                size_px: 32,
                scale: 2.0,
                hotspot: (3, 4),
                frames: vec![Frame {
                    image: RgbaImage::filled(32, 32, [255, 0, 0, 255]).unwrap(),
                    delay_ms: 0,
                }],
            },
        );

        let parsed = read_pforge_bytes(&write_pforge_bytes(&theme).unwrap()).unwrap();
        let variants = &parsed.roles[&RoleId::Arrow].variants;
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].scale, 1.0);
        assert_eq!(variants[1].scale, 2.0);
        assert_ne!(variants[0].frames[0].image, variants[1].frames[0].image);
        assert_eq!(
            variants[1].frames[0].image.pixels,
            vec![255, 0, 0, 255].repeat(32 * 32)
        );
    }

    #[test]
    fn rejects_tampered_asset() {
        let theme = sample_theme();
        let bytes = write_pforge_bytes(&theme).unwrap();
        // Flip a byte inside the compressed payload; checksum or PNG decoding must fail.
        let mut tampered = bytes.clone();
        let index = tampered.len() / 2;
        tampered[index] ^= 0xff;
        assert!(read_pforge_bytes(&tampered).is_err());
    }

    #[test]
    fn rejects_unsafe_paths() {
        assert!(validate_asset_path("../evil.png").is_err());
        assert!(validate_asset_path("assets/arrow/32/0.png").is_ok());
        assert!(validate_asset_path("assets/arrow/32/0.exe").is_err());
        assert!(validate_entry_name("assets/../../evil").is_err());
        assert!(validate_entry_name("assets\\evil").is_err());
    }
}
