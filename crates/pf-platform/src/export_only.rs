use crate::backend::{
    ApplyOptions, ApplyReport, BackendCapability, CursorBackend, PlatformKind, SystemSnapshot,
    VerifyReport,
};
use crate::error::BackendError;
use pf_core::Theme;

pub struct ExportOnlyBackend {
    platform: PlatformKind,
    reason: String,
}

impl ExportOnlyBackend {
    pub fn new(platform: PlatformKind, reason: impl Into<String>) -> Self {
        Self {
            platform,
            reason: reason.into(),
        }
    }
}

impl CursorBackend for ExportOnlyBackend {
    fn probe(&self) -> BackendCapability {
        BackendCapability::export_only(self.platform, self.reason.clone())
    }

    fn snapshot(&self) -> Result<SystemSnapshot, BackendError> {
        Ok(SystemSnapshot::new(
            self.platform,
            serde_json::json!({ "export_only": true }),
        ))
    }

    fn apply(
        &self,
        _theme: &Theme,
        _options: &ApplyOptions,
        _snapshot: &SystemSnapshot,
    ) -> Result<ApplyReport, BackendError> {
        Err(BackendError::Unavailable(self.reason.clone()))
    }

    fn verify(&self, _report: &ApplyReport) -> VerifyReport {
        VerifyReport::failed("export-only backend does not modify the system")
    }

    fn restore(&self, _snapshot: &SystemSnapshot) -> Result<(), BackendError> {
        Ok(())
    }
}
