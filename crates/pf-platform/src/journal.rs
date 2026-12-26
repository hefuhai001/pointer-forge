use crate::backend::{SystemSnapshot, now_unix};
use crate::error::BackendError;
use crate::util::atomic_write;
use pf_core::AppPaths;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingApply {
    pub schema_version: u32,
    pub theme_id: String,
    pub theme_name: String,
    pub backend: String,
    pub snapshot: SystemSnapshot,
    pub phase: String,
    pub started_at_unix: u64,
}

impl PendingApply {
    pub fn new(
        theme_id: impl Into<String>,
        theme_name: impl Into<String>,
        backend: impl Into<String>,
        snapshot: SystemSnapshot,
    ) -> Self {
        Self {
            schema_version: 1,
            theme_id: theme_id.into(),
            theme_name: theme_name.into(),
            backend: backend.into(),
            snapshot,
            phase: "applying".into(),
            started_at_unix: now_unix(),
        }
    }
}

pub fn write_journal(paths: &AppPaths, pending: &PendingApply) -> Result<(), BackendError> {
    paths.ensure()?;
    let bytes = serde_json::to_vec_pretty(pending)?;
    atomic_write(&paths.journal_path(), &bytes)
}

pub fn read_journal(paths: &AppPaths) -> Result<Option<PendingApply>, BackendError> {
    let path = paths.journal_path();
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = std::fs::read(path)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}

pub fn clear_journal(paths: &AppPaths) -> Result<(), BackendError> {
    let path = paths.journal_path();
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}
