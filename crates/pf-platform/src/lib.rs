#![forbid(unsafe_code)]

pub mod backend;
pub mod backup;
pub mod error;
pub mod export_only;
pub mod journal;
pub mod service;
mod util;

pub use backend::{
    ApplyOptions, ApplyReport, BackendCapability, CheckResult, CursorBackend, PlatformKind,
    SupportLevel, SystemSnapshot, VerifyReport, now_unix, now_unix_millis,
};
pub use backup::{list_backups, load_latest_backup, save_backup};
pub use error::BackendError;
pub use export_only::ExportOnlyBackend;
pub use journal::{PendingApply, clear_journal, read_journal, write_journal};
pub use service::{ApplyOutcome, apply_theme, pending_apply, restore_latest, restore_snapshot};
