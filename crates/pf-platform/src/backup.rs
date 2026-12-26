use crate::backend::{SystemSnapshot, now_unix_millis};
use crate::error::BackendError;
use crate::util::atomic_write;
use pf_core::AppPaths;
use std::path::PathBuf;

const BASELINE_FILE: &str = "baseline.json";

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
    if let Some(oldest) = list_backups(paths)?.into_iter().next() {
        let bytes = std::fs::read(oldest)?;
        let snapshot: SystemSnapshot = serde_json::from_slice(&bytes)?;
        save_baseline(paths, &snapshot)?;
        return Ok(());
    }
    save_baseline(paths, snapshot)?;
    Ok(())
}

pub fn save_backup(paths: &AppPaths, snapshot: &SystemSnapshot) -> Result<PathBuf, BackendError> {
    paths.ensure()?;
    let name = format!("backup-{:013}.json", now_unix_millis());
    let path = paths.backup_path(&name);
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
