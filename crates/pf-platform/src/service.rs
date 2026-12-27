use crate::backend::{
    ActiveTheme, ApplyOptions, ApplyReport, CursorBackend, SupportLevel, SystemSnapshot,
    VerifyReport,
};
use crate::backup::{
    ensure_baseline, load_active_theme, load_baseline, load_latest_backup, load_oldest_backup,
    save_active_theme, save_backup,
};
use crate::error::BackendError;
use crate::journal::{PendingApply, clear_journal, read_journal, write_journal};
use pf_core::{AppPaths, Theme};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct ApplyOutcome {
    pub report: ApplyReport,
    pub snapshot: SystemSnapshot,
    pub backup_path: PathBuf,
}

/// Apply a theme with snapshot, backup, journal, verification, and automatic rollback.
pub fn apply_theme(
    backend: &dyn CursorBackend,
    paths: &AppPaths,
    theme: &Theme,
    options: &ApplyOptions,
) -> Result<ApplyOutcome, BackendError> {
    let capability = backend.probe();
    if !capability.available || capability.level == SupportLevel::L3 {
        return Err(BackendError::Unavailable(format!(
            "{} cannot apply themes on this system: {}",
            capability.backend_name,
            capability.limitations.join("; ")
        )));
    }
    theme
        .validate()
        .map_err(|err| BackendError::InvalidTheme(err.to_string()))?;

    if read_journal(paths)?.is_some() {
        return Err(BackendError::Other(
            "restore the unfinished apply transaction before applying another theme".into(),
        ));
    }
    let mut snapshot = backend.snapshot()?;
    snapshot.active_theme = load_active_theme(paths);
    ensure_baseline(paths, &snapshot)?;
    let backup_path = save_backup(paths, &snapshot)?;
    let pending = PendingApply::new(
        theme.id.clone(),
        theme.name.clone(),
        capability.backend_name.clone(),
        snapshot.clone(),
    );
    write_journal(paths, &pending)?;

    match backend.apply(theme, options, &snapshot) {
        Ok(mut report) => {
            let verification = backend.verify(&report);
            report.verification = verification.clone();
            if !verification.ok {
                let reason = format!(
                    "{} of {} checks failed",
                    verification.checks.iter().filter(|check| !check.ok).count(),
                    verification.checks.len()
                );
                return match rollback_after_failure(backend, paths, &snapshot, &pending) {
                    Ok(()) => Err(BackendError::VerificationFailed(reason)),
                    Err(rollback_err) => Err(BackendError::Other(format!(
                        "verification failed: {reason}; {rollback_err}"
                    ))),
                };
            }
            if let Err(metadata_err) =
                save_active_theme(paths, &ActiveTheme::Theme(theme.id.clone()))
            {
                let reason = format!("could not record active theme: {metadata_err}");
                return match rollback_after_failure(backend, paths, &snapshot, &pending) {
                    Ok(()) => Err(BackendError::Other(reason)),
                    Err(rollback_err) => {
                        Err(BackendError::Other(format!("{reason}; {rollback_err}")))
                    }
                };
            }
            clear_journal(paths)?;
            Ok(ApplyOutcome {
                report,
                snapshot,
                backup_path,
            })
        }
        Err(err) => match rollback_after_failure(backend, paths, &snapshot, &pending) {
            Ok(()) => Err(err),
            Err(rollback_err) => Err(BackendError::Other(format!(
                "apply failed: {err}; {rollback_err}"
            ))),
        },
    }
}

fn rollback_after_failure(
    backend: &dyn CursorBackend,
    paths: &AppPaths,
    snapshot: &SystemSnapshot,
    pending: &PendingApply,
) -> Result<(), BackendError> {
    if let Err(rollback_err) = backend.restore(snapshot) {
        let mut failed_pending = pending.clone();
        failed_pending.phase = "rollback_failed".into();
        let journal_note = match write_journal(paths, &failed_pending) {
            Ok(()) => " transaction journal preserved for recovery.".to_string(),
            Err(journal_err) => format!(
                " transaction journal could not be updated ({journal_err}); the existing journal was retained."
            ),
        };
        return Err(BackendError::Other(format!(
            "automatic rollback failed: {rollback_err}.{journal_note}"
        )));
    }

    clear_journal(paths).map_err(|err| {
        BackendError::Other(format!(
            "rollback succeeded, but clearing the transaction journal failed: {err}"
        ))
    })
}

pub fn restore_snapshot(
    backend: &dyn CursorBackend,
    paths: &AppPaths,
    snapshot: &SystemSnapshot,
) -> Result<(), BackendError> {
    backend.restore(snapshot)?;
    save_active_theme(paths, &snapshot.active_theme)?;
    clear_journal(paths)?;
    Ok(())
}

pub fn restore_latest(
    backend: &dyn CursorBackend,
    paths: &AppPaths,
) -> Result<SystemSnapshot, BackendError> {
    let snapshot = match read_journal(paths)? {
        Some(pending) => pending.snapshot,
        None => load_latest_backup(paths)?
            .ok_or_else(|| BackendError::Other("no backup snapshot is available".into()))?,
    };
    restore_snapshot(backend, paths, &snapshot)?;
    Ok(snapshot)
}

/// Restore the cursor settings from before PointerForge was first applied.
pub fn restore_baseline(
    backend: &dyn CursorBackend,
    paths: &AppPaths,
) -> Result<SystemSnapshot, BackendError> {
    let mut snapshot = match load_baseline(paths)? {
        Some(snapshot) => snapshot,
        None => load_oldest_backup(paths)?
            .ok_or_else(|| BackendError::Other("no baseline snapshot is available".into()))?,
    };
    snapshot.active_theme = ActiveTheme::SystemDefault;
    restore_snapshot(backend, paths, &snapshot)?;
    Ok(snapshot)
}

pub fn pending_apply(paths: &AppPaths) -> Result<Option<PendingApply>, BackendError> {
    read_journal(paths)
}

pub fn verify_report_ok(report: &VerifyReport) -> bool {
    report.ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{BackendCapability, PlatformKind, SupportLevel, VerifyReport, now_unix};
    use pf_core::{AppPaths, Frame, RgbaImage, RoleId, Variant};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    struct MockBackend {
        fail_apply: AtomicBool,
        fail_verify: AtomicBool,
        fail_restore: AtomicBool,
        restored: Mutex<bool>,
        snapshot_seq: AtomicUsize,
    }

    impl MockBackend {
        fn new() -> Self {
            Self {
                fail_apply: AtomicBool::new(false),
                fail_verify: AtomicBool::new(false),
                fail_restore: AtomicBool::new(false),
                restored: Mutex::new(false),
                snapshot_seq: AtomicUsize::new(0),
            }
        }
    }

    impl CursorBackend for MockBackend {
        fn probe(&self) -> BackendCapability {
            BackendCapability {
                platform: PlatformKind::Unknown,
                backend_name: "mock".into(),
                level: SupportLevel::L1,
                available: true,
                needs_helper: false,
                needs_permission: false,
                limitations: Vec::new(),
                supported_roles: RoleId::ALL.to_vec(),
                details: "mock backend".into(),
            }
        }

        fn snapshot(&self) -> Result<SystemSnapshot, BackendError> {
            let seq = self.snapshot_seq.fetch_add(1, Ordering::SeqCst);
            Ok(SystemSnapshot::new(
                PlatformKind::Unknown,
                serde_json::json!({ "original": true, "seq": seq }),
            ))
        }

        fn apply(
            &self,
            theme: &Theme,
            _options: &ApplyOptions,
            _snapshot: &SystemSnapshot,
        ) -> Result<ApplyReport, BackendError> {
            if self.fail_apply.load(Ordering::SeqCst) {
                return Err(BackendError::Platform("simulated failure".into()));
            }
            Ok(ApplyReport {
                backend: "mock".into(),
                platform: PlatformKind::Unknown,
                level: SupportLevel::L1,
                theme_id: theme.id.clone(),
                theme_name: theme.name.clone(),
                installed_paths: Vec::new(),
                changed_items: vec!["mock".into()],
                warnings: Vec::new(),
                requires_restart: false,
                verification: VerifyReport::new(),
                platform_data: serde_json::json!({ "applied": true }),
                applied_at_unix: now_unix(),
            })
        }

        fn verify(&self, _report: &ApplyReport) -> VerifyReport {
            let mut report = VerifyReport::new();
            report.push(
                "mock",
                !self.fail_verify.load(Ordering::SeqCst),
                "mock check",
            );
            report.finish()
        }

        fn restore(&self, _snapshot: &SystemSnapshot) -> Result<(), BackendError> {
            if self.fail_restore.load(Ordering::SeqCst) {
                return Err(BackendError::Platform("simulated restore failure".into()));
            }
            *self.restored.lock().unwrap() = true;
            Ok(())
        }
    }

    fn theme() -> Theme {
        let mut theme = Theme::new("com.example.mock", "Mock");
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
    fn apply_success_creates_backup_and_clears_journal() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path());
        let backend = MockBackend::new();
        let outcome = apply_theme(&backend, &paths, &theme(), &ApplyOptions::default()).unwrap();
        assert!(outcome.report.verification.ok);
        assert!(outcome.backup_path.is_file());
        assert!(pending_apply(&paths).unwrap().is_none());
        assert!(!*backend.restored.lock().unwrap());
    }

    #[test]
    fn apply_failure_rolls_back_and_clears_journal() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path());
        let backend = MockBackend::new();
        backend.fail_apply.store(true, Ordering::SeqCst);
        let err = apply_theme(&backend, &paths, &theme(), &ApplyOptions::default()).unwrap_err();
        assert!(matches!(err, BackendError::Platform(_)));
        assert!(*backend.restored.lock().unwrap());
        assert!(pending_apply(&paths).unwrap().is_none());
    }

    #[test]
    fn verification_failure_rolls_back() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path());
        let backend = MockBackend::new();
        backend.fail_verify.store(true, Ordering::SeqCst);
        let err = apply_theme(&backend, &paths, &theme(), &ApplyOptions::default()).unwrap_err();
        assert!(matches!(err, BackendError::VerificationFailed(_)));
        assert!(*backend.restored.lock().unwrap());
        assert!(pending_apply(&paths).unwrap().is_none());
    }

    #[test]
    fn failed_rollback_preserves_journal_for_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path());
        let backend = MockBackend::new();
        backend.fail_apply.store(true, Ordering::SeqCst);
        backend.fail_restore.store(true, Ordering::SeqCst);

        let err = apply_theme(&backend, &paths, &theme(), &ApplyOptions::default()).unwrap_err();
        let message = err.to_string();
        assert!(message.contains("automatic rollback failed"));
        let pending = pending_apply(&paths)
            .unwrap()
            .expect("journal is preserved");
        assert_eq!(pending.phase, "rollback_failed");
        backend.fail_apply.store(false, Ordering::SeqCst);
        assert!(apply_theme(&backend, &paths, &theme(), &ApplyOptions::default()).is_err());
        assert_eq!(
            pending_apply(&paths).unwrap().unwrap().snapshot.data,
            pending.snapshot.data
        );
        backend.fail_restore.store(false, Ordering::SeqCst);
        assert_eq!(
            restore_latest(&backend, &paths).unwrap().data,
            pending.snapshot.data
        );
        assert!(pending_apply(&paths).unwrap().is_none());
    }

    #[test]
    fn restore_latest_reinstates_previous_theme_until_baseline_is_restored() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path());
        let backend = MockBackend::new();
        let first = theme();
        let mut second = theme();
        second.id = "com.example.second".into();
        apply_theme(&backend, &paths, &first, &ApplyOptions::default()).unwrap();
        let applied = apply_theme(&backend, &paths, &second, &ApplyOptions::default()).unwrap();
        assert_eq!(applied.snapshot.active_theme.id(), Some(first.id.as_str()));
        assert_eq!(crate::list_backups(&paths).unwrap().len(), 2);
        backend.fail_restore.store(true, Ordering::SeqCst);
        assert!(restore_latest(&backend, &paths).is_err());
        assert_eq!(load_active_theme(&paths).id(), Some(second.id.as_str()));

        backend.fail_restore.store(false, Ordering::SeqCst);
        let restored = restore_latest(&backend, &paths).unwrap();
        assert_eq!(restored.active_theme, ActiveTheme::Theme(first.id));
        assert_eq!(load_active_theme(&paths), restored.active_theme);
        restore_baseline(&backend, &paths).unwrap();
        assert_eq!(load_active_theme(&paths), ActiveTheme::SystemDefault);
    }

    #[test]
    fn legacy_backup_without_theme_identity_stays_unknown_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path());
        paths.ensure().unwrap();
        let backend = MockBackend::new();
        std::fs::write(
            paths.root().join("active_theme.json"),
            br#"{"theme_id":"com.example.old"}"#,
        )
        .unwrap();
        assert_eq!(load_active_theme(&paths).id(), Some("com.example.old"));
        std::fs::write(
            paths.backup_path("backup-0000000000001.json"),
            br#"{"schema_version":1,"platform":"Unknown","created_at_unix":1,"data":{}}"#,
        )
        .unwrap();
        let restored = restore_latest(&backend, &paths).unwrap();
        assert_eq!(restored.active_theme, ActiveTheme::Unknown);
        assert_eq!(load_active_theme(&paths), ActiveTheme::Unknown);
    }

    #[test]
    fn failure_to_record_active_theme_rolls_back_the_apply() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path());
        let backend = MockBackend::new();
        std::fs::create_dir(paths.root().join("active_theme.json")).unwrap();
        let err = apply_theme(&backend, &paths, &theme(), &ApplyOptions::default()).unwrap_err();
        assert!(err.to_string().contains("could not record active theme"));
        assert!(*backend.restored.lock().unwrap());
        assert!(pending_apply(&paths).unwrap().is_none());
    }

    #[test]
    fn restore_latest_uses_newest_backup() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path());
        let backend = MockBackend::new();
        apply_theme(&backend, &paths, &theme(), &ApplyOptions::default()).unwrap();
        let snapshot = restore_latest(&backend, &paths).unwrap();
        assert_eq!(snapshot.data["original"], true);
        assert!(*backend.restored.lock().unwrap());
    }

    #[test]
    fn restore_baseline_uses_first_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path());
        let backend = MockBackend::new();
        apply_theme(&backend, &paths, &theme(), &ApplyOptions::default()).unwrap();
        apply_theme(&backend, &paths, &theme(), &ApplyOptions::default()).unwrap();
        let latest = restore_latest(&backend, &paths).unwrap();
        assert_eq!(latest.data["seq"], 1);
        let baseline = restore_baseline(&backend, &paths).unwrap();
        assert_eq!(baseline.data["seq"], 0);
    }

    #[test]
    fn restore_baseline_falls_back_to_oldest_backup() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path());
        let backend = MockBackend::new();
        apply_theme(&backend, &paths, &theme(), &ApplyOptions::default()).unwrap();
        apply_theme(&backend, &paths, &theme(), &ApplyOptions::default()).unwrap();
        std::fs::remove_file(crate::backup::baseline_path(&paths)).unwrap();
        let baseline = restore_baseline(&backend, &paths).unwrap();
        assert_eq!(baseline.data["seq"], 0);
    }
}
