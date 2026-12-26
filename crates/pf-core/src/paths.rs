use crate::error::ThemeError;
use directories::BaseDirs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct AppPaths {
    root: PathBuf,
    config_root: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Result<Self, ThemeError> {
        let base = BaseDirs::new()
            .ok_or_else(|| ThemeError::Other("could not determine user directories".into()))?;

        #[cfg(target_os = "windows")]
        let root = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| base.data_local_dir().to_path_buf())
            .join("PointerForge");
        #[cfg(target_os = "windows")]
        let config_root = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| base.config_dir().to_path_buf())
            .join("PointerForge");

        #[cfg(target_os = "macos")]
        let root = base
            .home_dir()
            .join("Library")
            .join("Application Support")
            .join("PointerForge");
        #[cfg(target_os = "macos")]
        let config_root = root.clone();

        #[cfg(all(unix, not(target_os = "macos")))]
        let root = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| base.data_dir().to_path_buf())
            .join("pointerforge");
        #[cfg(all(unix, not(target_os = "macos")))]
        let config_root = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| base.config_dir().to_path_buf())
            .join("pointerforge");

        Ok(Self { root, config_root })
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let config_root = root.join("config");
        Self { root, config_root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config_root(&self) -> &Path {
        &self.config_root
    }

    pub fn library_dir(&self) -> PathBuf {
        self.root.join("library")
    }

    pub fn themes_dir(&self) -> PathBuf {
        self.root.join("themes")
    }

    pub fn installed_dir(&self) -> PathBuf {
        self.root.join("installed")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.root.join("backups")
    }

    pub fn journal_dir(&self) -> PathBuf {
        self.root.join("journal")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn theme_dir(&self, id: &str) -> PathBuf {
        self.themes_dir().join(id)
    }

    pub fn theme_package_path(&self, id: &str) -> PathBuf {
        self.theme_dir(id).join("theme.pforge")
    }

    pub fn installed_theme_dir(&self, id: &str) -> PathBuf {
        self.installed_dir().join(id)
    }

    pub fn backup_path(&self, name: &str) -> PathBuf {
        self.backups_dir().join(name)
    }

    pub fn journal_path(&self) -> PathBuf {
        self.journal_dir().join("pending_apply.json")
    }

    pub fn ensure(&self) -> Result<(), ThemeError> {
        for dir in [
            &self.root,
            &self.config_root,
            &self.library_dir(),
            &self.themes_dir(),
            &self.installed_dir(),
            &self.backups_dir(),
            &self.journal_dir(),
            &self.logs_dir(),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_creates_expected_layout() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path());
        paths.ensure().unwrap();
        assert!(paths.library_dir().is_dir());
        assert!(paths.themes_dir().is_dir());
        assert!(paths.installed_dir().is_dir());
        assert!(paths.backups_dir().is_dir());
        assert!(paths.journal_dir().is_dir());
        assert_eq!(
            paths.theme_package_path("com.example.demo"),
            dir.path()
                .join("themes")
                .join("com.example.demo")
                .join("theme.pforge")
        );
    }
}
