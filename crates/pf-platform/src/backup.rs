use crate::backend::{ActiveTheme, SystemSnapshot, now_unix_millis};
use crate::error::BackendError;
use crate::util::atomic_write;
use pf_core::AppPaths;
use std::path::PathBuf;

const BASELINE_FILE: &str = "baseline.json";
const ACTIVE_THEME_FILE: &str = "active_theme.json";

pub fn baseline_path(paths: &AppPaths) -> PathBuf {
    paths.backups_dir().join(BASELINE_FILE)
}

pub fn save_baseline(paths: &AppPaths, snapshot: &SystemSnapshot) -> Result<PathBuf, BackendError> {
    paths.ensure()?;
    let path = baseline_path(paths);
    let bytes = serde_json::to_vec_pretty(snapshot)?;
    atomic_write(&path, &bytes)?;
    Ok(path)
}

pub fn load_baseline(paths: &AppPaths) -> Result<Option<SystemSnapshot>, BackendError> {
    let path = baseline_path(paths);
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = std::fs::read(path)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}

/// Record the state before PointerForge first touched the system cursors.
pub fn ensure_baseline(paths: &AppPaths, snapshot: &SystemSnapshot) -> Result<(), BackendError> {
    if baseline_path(paths).is_file() {
        return Ok(());
    }
    if let Some(snapshot) = load_oldest_backup(paths)? {
        save_baseline(paths, &snapshot)?;
        return Ok(());
    }
    save_baseline(paths, snapshot)?;
    Ok(())
}

pub fn save_backup(paths: &AppPaths, snapshot: &SystemSnapshot) -> Result<PathBuf, BackendError> {
    paths.ensure()?;
    // Consecutive applies can share a clock tick. Keep filenames in restore order.
    let mut timestamp = now_unix_millis();
    let path = loop {
        let path = paths.backup_path(&format!("backup-{timestamp:013}.json"));
        if !path.try_exists()? {
            break path;
        }
        timestamp += 1;
    };
    let bytes = serde_json::to_vec_pretty(snapshot)?;
    atomic_write(&path, &bytes)?;
    Ok(path)
}

pub fn list_backups(paths: &AppPaths) -> Result<Vec<PathBuf>, BackendError> {
    let dir = paths.backups_dir();
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut backups = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file()
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.starts_with("backup-") && name.ends_with(".json"))
                .unwrap_or(false)
        {
            backups.push(path);
        }
    }
    backups.sort();
    Ok(backups)
}

pub fn load_latest_backup(paths: &AppPaths) -> Result<Option<SystemSnapshot>, BackendError> {
    let Some(path) = list_backups(paths)?.pop() else {
        return Ok(None);
    };
    let bytes = std::fs::read(path)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}

pub fn load_oldest_backup(paths: &AppPaths) -> Result<Option<SystemSnapshot>, BackendError> {
    let Some(path) = list_backups(paths)?.into_iter().next() else {
        return Ok(None);
    };
    let bytes = std::fs::read(path)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}

pub fn load_active_theme(paths: &AppPaths) -> ActiveTheme {
    match std::fs::read(paths.root().join(ACTIVE_THEME_FILE)) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(ActiveTheme::Theme(id)) if pf_core::validate_theme_id(&id).is_ok() => {
                ActiveTheme::Theme(id)
            }
            _ => ActiveTheme::Unknown,
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => ActiveTheme::SystemDefault,
        Err(_) => ActiveTheme::Unknown,
    }
}

pub(crate) fn save_active_theme(
    paths: &AppPaths,
    active: &ActiveTheme,
) -> Result<(), BackendError> {
    let path = paths.root().join(ACTIVE_THEME_FILE);
    if *active == ActiveTheme::SystemDefault {
        return match std::fs::remove_file(path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
            _ => Ok(()),
        };
    }
    atomic_write(&path, &serde_json::to_vec_pretty(active)?)
}
