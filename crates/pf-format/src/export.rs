use crate::ani::{AniFile, AniFrame, write_ani};
use crate::cur::{CurImage, write_cur};
use crate::error::FormatError;
use crate::pforge::write_pforge;
use crate::xcursor::write_xcursor_theme;
use pf_core::{RoleId, Theme};
use std::path::{Path, PathBuf};

/// Export each role as a Windows `.cur` or `.ani` file in `target_dir`.
pub fn export_cur_ani(theme: &Theme, target_dir: &Path) -> Result<Vec<PathBuf>, FormatError> {
    theme.validate()?;
    std::fs::create_dir_all(target_dir)?;
    let mut written = Vec::new();
    for role_id in RoleId::ALL {
        let Some(variant) = theme.best_variant(role_id, Some(32)) else {
            continue;
        };
        let animated =
            variant.frames.len() > 1 && variant.frames.iter().any(|frame| frame.delay_ms > 0);
        if animated {
            let frames = variant
                .frames
                .iter()
                .map(|frame| AniFrame {
                    image: frame.image.clone(),
                    hotspot: variant.hotspot,
                    delay_ms: frame.delay_ms.clamp(10, 1000),
                })
                .collect();
            let bytes = write_ani(&AniFile { frames })?;
            let path = target_dir.join(format!("{}.ani", role_id.windows_file_stem()));
            std::fs::write(&path, bytes)?;
            written.push(path);
        } else {
            let frame = &variant.frames[0];
            let cursor = CurImage::new(frame.image.clone(), variant.hotspot)?;
            let bytes = write_cur(&[cursor])?;
            let path = target_dir.join(format!("{}.cur", role_id.windows_file_stem()));
            std::fs::write(&path, bytes)?;
            written.push(path);
        }
    }
    Ok(written)
}

/// Export the theme as an Xcursor theme directory.
pub fn export_xcursor_theme(
    theme: &Theme,
    target_dir: &Path,
    theme_name: &str,
) -> Result<(), FormatError> {
    write_xcursor_theme(theme, target_dir, theme_name)
}

/// Export the theme as a `.pforge` package.
pub fn export_pforge(theme: &Theme, path: &Path) -> Result<(), FormatError> {
    write_pforge(path, theme)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_core::{Frame, RgbaImage, Variant};

    fn theme() -> Theme {
        let mut theme = Theme::new("com.example.export", "Export");
        theme.set_variant(
            RoleId::Arrow,
            Variant {
                size_px: 32,
                scale: 1.0,
                hotspot: (1, 1),
                frames: vec![Frame {
                    image: RgbaImage::filled(32, 32, [255, 255, 255, 255]).unwrap(),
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
                        image: RgbaImage::filled(32, 32, [255, 0, 0, 255]).unwrap(),
                        delay_ms: 80,
                    },
                    Frame {
                        image: RgbaImage::filled(32, 32, [0, 0, 255, 255]).unwrap(),
                        delay_ms: 80,
                    },
                ],
            },
        );
        theme
    }

    #[test]
    fn exports_windows_and_xcursor_formats() {
        let dir = tempfile::tempdir().unwrap();
        let theme = theme();
        let files = export_cur_ani(&theme, &dir.path().join("win")).unwrap();
        assert!(files.iter().any(|path| path.ends_with("arrow.cur")));
        assert!(files.iter().any(|path| path.ends_with("busy.ani")));
        export_xcursor_theme(&theme, &dir.path().join("xcursor"), "pforge-export").unwrap();
        assert!(dir.path().join("xcursor/cursors/left_ptr").is_file());
        export_pforge(&theme, &dir.path().join("theme.pforge")).unwrap();
        assert!(dir.path().join("theme.pforge").is_file());
    }
}
