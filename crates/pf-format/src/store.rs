use crate::error::FormatError;
use crate::pforge::{read_pforge, write_pforge_bytes};
use pf_core::{AppPaths, Theme, ThemeSummary, validate_theme_id};
use std::io::Write;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct ThemeStore {
    paths: AppPaths,
}

impl ThemeStore {
    pub fn open(paths: AppPaths) -> Result<Self, FormatError> {
        paths.ensure()?;
        let store = Self { paths };
        if !store.index_path().is_file() {
            store.rebuild_index()?;
        }
        Ok(store)
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn list(&self) -> Result<Vec<ThemeSummary>, FormatError> {
        let summaries = match self.read_index() {
            Ok(summaries) => summaries,
            Err(_) => return self.rebuild_index(),
        };
        let all_exist = summaries
            .iter()
            .all(|summary| self.paths.theme_package_path(&summary.id).is_file());
        if !all_exist {
            return self.rebuild_index();
        }
        Ok(summaries)
    }

    pub fn load(&self, id: &str) -> Result<Theme, FormatError> {
        validate_theme_id(id)?;
        read_pforge(&self.paths.theme_package_path(id))
    }

    pub fn save(&self, theme: &Theme) -> Result<ThemeSummary, FormatError> {
        theme.validate()?;
        let theme_dir = self.paths.theme_dir(&theme.id);
        std::fs::create_dir_all(&theme_dir)?;
        let bytes = write_pforge_bytes(theme)?;
        atomic_write(&self.paths.theme_package_path(&theme.id), &bytes)?;

        let summary = theme.summary();
        let mut summaries = self.list().unwrap_or_default();
        summaries.retain(|item| item.id != summary.id);
        summaries.push(summary.clone());
        summaries.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        self.write_index(&summaries)?;
        Ok(summary)
    }

    pub fn delete(&self, id: &str) -> Result<(), FormatError> {
        validate_theme_id(id)?;
        let theme_dir = self.paths.theme_dir(id);
        if theme_dir.exists() {
            std::fs::remove_dir_all(&theme_dir)?;
        }
        let mut summaries = self.list().unwrap_or_default();
        summaries.retain(|item| item.id != id);
        self.write_index(&summaries)?;
        Ok(())
    }

    pub fn rebuild_index(&self) -> Result<Vec<ThemeSummary>, FormatError> {
        let mut summaries = Vec::new();
        let themes_dir = self.paths.themes_dir();
        if themes_dir.is_dir() {
            for entry in std::fs::read_dir(&themes_dir)? {
                let entry = entry?;
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let package = path.join("theme.pforge");
                if !package.is_file() {
                    continue;
                }
                if let Ok(theme) = read_pforge(&package) {
                    summaries.push(theme.summary());
                }
            }
        }
        summaries.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        self.write_index(&summaries)?;
        Ok(summaries)
    }

    fn index_path(&self) -> std::path::PathBuf {
        self.paths.library_dir().join("index.json")
    }

    fn read_index(&self) -> Result<Vec<ThemeSummary>, FormatError> {
        let bytes = std::fs::read(self.index_path())?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn write_index(&self, summaries: &[ThemeSummary]) -> Result<(), FormatError> {
        let bytes = serde_json::to_vec_pretty(summaries)?;
        atomic_write(&self.index_path(), &bytes)
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), FormatError> {
    let parent = path
        .parent()
        .ok_or_else(|| FormatError::Other("target path has no parent directory".into()))?;
    std::fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)
        .map(|_| ())
        .map_err(|err| FormatError::Io(err.error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_core::{Frame, RgbaImage, RoleId, Variant};

    fn sample_theme(id: &str, name: &str) -> Theme {
        let mut theme = Theme::new(id, name);
        theme.set_variant(
            RoleId::Arrow,
            Variant {
                size_px: 32,
                scale: 1.0,
                hotspot: (0, 0),
                frames: vec![Frame {
                    image: RgbaImage::filled(32, 32, [255, 255, 255, 255]).unwrap(),
                    delay_ms: 0,
                }],
            },
        );
        theme
    }

    #[test]
    fn saves_lists_loads_and_deletes_themes() {
        let dir = tempfile::tempdir().unwrap();
        let store = ThemeStore::open(AppPaths::at(dir.path())).unwrap();
        let theme = sample_theme("com.example.one", "One");
        let summary = store.save(&theme).unwrap();
        assert_eq!(summary.role_count, 1);
        assert_eq!(store.list().unwrap().len(), 1);
        let loaded = store.load("com.example.one").unwrap();
        assert_eq!(loaded.name, "One");
        store.delete("com.example.one").unwrap();
        assert!(store.list().unwrap().is_empty());
        assert!(store.load("com.example.one").is_err());
    }

    #[test]
    fn rebuilds_a_corrupt_index() {
        let dir = tempfile::tempdir().unwrap();
        let store = ThemeStore::open(AppPaths::at(dir.path())).unwrap();
        store.save(&sample_theme("com.example.one", "One")).unwrap();
        std::fs::write(store.index_path(), b"not json").unwrap();
        let summaries = store.list().unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].id, "com.example.one");
    }

    #[test]
    fn atomic_write_replaces_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(&path, b"old state").unwrap();

        atomic_write(&path, b"new state").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"new state");
    }

    #[test]
    fn rejects_path_like_ids() {
        let dir = tempfile::tempdir().unwrap();
        let store = ThemeStore::open(AppPaths::at(dir.path())).unwrap();
        assert!(store.load("../escape").is_err());
        assert!(store.delete("a/b").is_err());
    }
}
