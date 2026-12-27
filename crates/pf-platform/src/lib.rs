#![forbid(unsafe_code)]

pub mod backend;
pub mod backup;
pub mod error;
pub mod export_only;
pub mod journal;
pub mod service;
mod util;

pub use backend::{
    ActiveTheme, ApplyOptions, ApplyReport, BackendCapability, CheckResult, CursorBackend,
    PlatformKind, SupportLevel, SystemSnapshot, VerifyReport, now_unix, now_unix_millis,
};
pub use backup::{
    baseline_path, ensure_baseline, list_backups, load_active_theme, load_baseline,
    load_latest_backup, load_oldest_backup, save_backup, save_baseline,
};
pub use error::BackendError;
pub use export_only::ExportOnlyBackend;
pub use journal::{PendingApply, clear_journal, read_journal, write_journal};
pub use service::{
    ApplyOutcome, apply_theme, pending_apply, restore_baseline, restore_latest, restore_snapshot,
};
