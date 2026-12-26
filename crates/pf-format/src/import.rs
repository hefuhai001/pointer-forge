use crate::ani::parse_ani;
use crate::cur::parse_cur;
use crate::error::FormatError;
use crate::pforge::read_pforge;
use crate::xcursor::read_xcursor_theme_dir;
use pf_core::{Frame, Role, RoleId, Theme, Variant};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

const MAX_ZIP_ENTRIES: usize = 2000;
const MAX_ZIP_FILE_SIZE: u64 = 32 * 1024 * 1024;
const MAX_ZIP_TOTAL_SIZE: u64 = 200 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct ImportResult {
    pub theme: Theme,
    pub warnings: Vec<String>,
}

pub fn import_path(path: &Path) -> Result<ImportResult, FormatError> {
    if path.is_dir() {
        if path.join("cursors").is_dir() {
            let theme = read_xcursor_theme_dir(path)?;
            return Ok(ImportResult {
                theme,
                warnings: Vec::new(),
            });
        }
        let mut files = Vec::new();
        collect_files(path, 0, &mut files)?;
        return import_cur_ani_files(&files);
    }

    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "pforge" => {
            let theme = read_pforge(path)?;
            Ok(ImportResult {
                theme,
                warnings: Vec::new(),
            })
        }
        "cur" | "ani" => import_cur_ani_files(&[path.to_path_buf()]),
        "zip" => import_zip(path),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" => {
            let theme = pf_render::import_image_file(path)
                .map_err(|err| FormatError::Other(err.to_string()))?;
            Ok(ImportResult {
                theme,
                warnings: Vec::new(),
            })
        }
        other => Err(FormatError::Unsupported(format!(
            "unsupported file extension '{other}'"
        ))),
    }
}

pub fn import_cur_ani_files(paths: &[PathBuf]) -> Result<ImportResult, FormatError> {
    let cursor_paths: Vec<&PathBuf> = paths
        .iter()
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "cur" | "ani"))
                .unwrap_or(false)
        })
        .collect();
    if cursor_paths.is_empty() {
        return Err(FormatError::Unsupported(
            "no .cur or .ani files were found".into(),
        ));
    }

    let mut warnings = Vec::new();
    let mut roles: BTreeMap<RoleId, Role> = BTreeMap::new();
    let mut first_name: Option<String> = None;
    let mut parent_name: Option<String> = None;

    for path in cursor_paths {
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("cursor");
        if first_name.is_none() {
            first_name = Some(file_name.to_string());
        }
        let parent = path
            .parent()
            .and_then(|dir| dir.file_name())
            .and_then(|name| name.to_str())
            .map(ToString::to_string);
        if parent_name.is_none() {
            parent_name = parent;
        } else if parent_name != parent {
            parent_name = None;
        }

        let role = match RoleId::from_filename(file_name) {
            Some(role) => role,
            None => {
                warnings.push(format!(
                    "{file_name}: filename did not match a known role; mapped to arrow"
                ));
                RoleId::Arrow
            }
        };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) => {
                warnings.push(format!("{file_name}: could not read file: {err}"));
                continue;
            }
        };
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let variants = if extension == "ani" {
            match parse_ani(&bytes) {
                Ok(ani) => {
                    let first = &ani.frames[0];
                    let size_px = first.image.width as u16;
                    let hotspot = first.hotspot;
                    let frames = ani
                        .frames
                        .into_iter()
                        .map(|frame| Frame {
                            image: frame.image,
                            delay_ms: if frame.delay_ms == 0 {
                                10
                            } else {
                                frame.delay_ms
                            },
                        })
                        .collect::<Vec<_>>();
                    vec![Variant {
                        size_px,
                        scale: 1.0,
                        hotspot,
                        frames,
                    }]
                }
                Err(err) => {
                    warnings.push(format!("{file_name}: {err}"));
                    continue;
                }
            }
        } else {
            match parse_cur(&bytes) {
                Ok(images) => images
                    .into_iter()
                    .map(|image| Variant {
                        size_px: image.width,
                        scale: 1.0,
                        hotspot: image.hotspot,
                        frames: vec![Frame {
                            image: image.image,
                            delay_ms: 0,
                        }],
                    })
                    .collect(),
                Err(err) => {
                    warnings.push(format!("{file_name}: {err}"));
                    continue;
                }
            }
        };

        let entry = roles.entry(role).or_insert_with(|| Role {
            variants: Vec::new(),
        });
        for variant in variants {
            if let Some(existing) = entry
                .variants
                .iter_mut()
                .find(|item| item.size_px == variant.size_px && item.scale == variant.scale)
            {
                if variant.frames.len() > existing.frames.len() {
                    *existing = variant;
                }
            } else {
                entry.variants.push(variant);
            }
        }
    }

    if roles.is_empty() {
        return Err(FormatError::InvalidPackage(format!(
            "no valid cursor files were imported{}",
            if warnings.is_empty() {
                String::new()
            } else {
                format!(": {}", warnings.join("; "))
            }
        )));
    }

    let name = parent_name
        .filter(|name| !name.trim().is_empty())
        .or_else(|| {
            first_name
                .as_deref()
                .and_then(|name| Path::new(name).file_stem())
                .and_then(|stem| stem.to_str())
                .map(ToString::to_string)
        })
        .unwrap_or_else(|| "Imported Cursor Pack".into());
    let mut theme = Theme::new(format!("pforge.import.{}", sanitize_id(&name)), name);
    theme.version = "1.0.0".into();
    theme.description = Some("Imported from Windows cursor files".into());
    theme.roles = roles;
    theme.validate()?;
    Ok(ImportResult { theme, warnings })
}

fn import_zip(path: &Path) -> Result<ImportResult, FormatError> {
    let bytes = std::fs::read(path)?;
    let mut archive = ZipArchive::new(std::io::Cursor::new(bytes.as_slice()))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(FormatError::LimitExceeded(format!(
            "archive has {} entries, limit is {MAX_ZIP_ENTRIES}",
            archive.len()
        )));
    }
    let mut names = Vec::with_capacity(archive.len());
    let mut total = 0u64;
    for index in 0..archive.len() {
        let file = archive.by_index(index)?;
        let name = file
            .name()
            .map_err(|err| FormatError::InvalidPackage(format!("invalid zip entry name: {err}")))?
            .into_owned();
        validate_zip_name(&name)?;
        if file.size() > MAX_ZIP_FILE_SIZE {
            return Err(FormatError::LimitExceeded(format!(
                "zip entry {name} is too large"
            )));
        }
        total = total.saturating_add(file.size());
        if total > MAX_ZIP_TOTAL_SIZE {
            return Err(FormatError::LimitExceeded(
                "zip archive expands beyond the size limit".into(),
            ));
        }
        names.push(name);
    }

    if names.iter().any(|name| name == "manifest.json") {
        return read_pforge(path).map(|theme| ImportResult {
            theme,
            warnings: Vec::new(),
        });
    }

    let temp = tempfile::tempdir()?;
    extract_zip(&mut archive, temp.path())?;
    if temp.path().join("cursors").is_dir() {
        let theme = read_xcursor_theme_dir(temp.path())?;
        return Ok(ImportResult {
            theme,
            warnings: Vec::new(),
        });
    }
    let mut files = Vec::new();
    collect_files(temp.path(), 0, &mut files)?;
    import_cur_ani_files(&files)
}

fn extract_zip(
    archive: &mut ZipArchive<std::io::Cursor<&[u8]>>,
    target: &Path,
) -> Result<(), FormatError> {
    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        let name = file
            .name()
            .map_err(|err| FormatError::InvalidPackage(format!("invalid zip entry name: {err}")))?
            .into_owned();
        validate_zip_name(&name)?;
        if name.ends_with('/') {
            continue;
        }
        let out_path = target.join(&name);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut data = Vec::with_capacity(file.size() as usize);
        file.read_to_end(&mut data)?;
        std::fs::write(out_path, data)?;
    }
    Ok(())
}

fn validate_zip_name(name: &str) -> Result<(), FormatError> {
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

fn collect_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) -> Result<(), FormatError> {
    if depth > 4 {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, depth + 1, out)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    out.sort();
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ani::{AniFile, AniFrame, write_ani};
    use crate::cur::{CurImage, write_cur};
    use pf_core::RgbaImage;

    fn write_cursor(path: &Path, color: [u8; 4]) {
        let image = RgbaImage::filled(32, 32, color).unwrap();
        let cursor = CurImage::new(image, (2, 3)).unwrap();
        std::fs::write(path, write_cur(&[cursor]).unwrap()).unwrap();
    }

    #[test]
    fn imports_a_folder_of_windows_cursors() {
        let dir = tempfile::tempdir().unwrap();
        write_cursor(&dir.path().join("arrow.cur"), [255, 0, 0, 255]);
        write_cursor(&dir.path().join("text.cur"), [0, 255, 0, 255]);
        let image = RgbaImage::filled(32, 32, [0, 0, 255, 255]).unwrap();
        let ani = AniFile {
            frames: vec![
                AniFrame {
                    image: image.clone(),
                    hotspot: (16, 16),
                    delay_ms: 80,
                },
                AniFrame {
                    image: RgbaImage::filled(32, 32, [255, 255, 0, 255]).unwrap(),
                    hotspot: (16, 16),
                    delay_ms: 80,
                },
            ],
        };
        std::fs::write(dir.path().join("busy.ani"), write_ani(&ani).unwrap()).unwrap();

        let result = import_path(dir.path()).unwrap();
        assert_eq!(result.theme.role_count(), 3);
        assert!(result.theme.roles.contains_key(&RoleId::Arrow));
        assert!(result.theme.roles.contains_key(&RoleId::Text));
        assert!(result.theme.roles.contains_key(&RoleId::Busy));
        assert_eq!(
            result.theme.roles[&RoleId::Busy].variants[0].frames.len(),
            2
        );
        assert!(result.warnings.is_empty());
    }

    #[test]
    fn imports_a_zip_of_windows_cursors() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("pack.zip");
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let image = RgbaImage::filled(32, 32, [255, 0, 0, 255]).unwrap();
        let bytes = write_cur(&[CurImage::new(image, (0, 0)).unwrap()]).unwrap();
        writer.start_file("arrow.cur", options).unwrap();
        std::io::Write::write_all(&mut writer, &bytes).unwrap();
        writer.finish().unwrap();

        let result = import_path(&zip_path).unwrap();
        assert!(result.theme.roles.contains_key(&RoleId::Arrow));
    }

    #[test]
    fn rejects_zip_path_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("evil.zip");
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("../evil.cur", options).unwrap();
        std::io::Write::write_all(&mut writer, b"data").unwrap();
        writer.finish().unwrap();
        assert!(import_path(&zip_path).is_err());
    }
}
