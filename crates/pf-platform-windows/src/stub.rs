use pf_core::{AppPaths, Theme};
use pf_platform::{
    ApplyOptions, ApplyReport, BackendCapability, BackendError, CursorBackend, PlatformKind,
    SupportLevel, SystemSnapshot, VerifyReport,
};

pub struct WindowsBackend {
    _paths: AppPaths,
}

impl WindowsBackend {
    pub fn new(paths: AppPaths) -> Self {
        Self { _paths: paths }
    }
}

impl CursorBackend for WindowsBackend {
    fn probe(&self) -> BackendCapability {
        BackendCapability {
            platform: PlatformKind::Windows,
            backend_name: "windows-registry".into(),
            level: SupportLevel::L3,
            available: false,
            needs_helper: false,
            needs_permission: false,
            limitations: vec!["Windows backend can only run on Windows.".into()],
            supported_roles: Vec::new(),
            details: "Build for Windows to enable the native cursor scheme backend.".into(),
        }
    }

    fn snapshot(&self) -> Result<SystemSnapshot, BackendError> {
        Err(BackendError::Unavailable(
            "Windows backend is not available on this platform".into(),
        ))
    }

    fn apply(
        &self,
        _theme: &Theme,
        _options: &ApplyOptions,
        _snapshot: &SystemSnapshot,
    ) -> Result<ApplyReport, BackendError> {
        Err(BackendError::Unavailable(
            "Windows backend is not available on this platform".into(),
        ))
    }

    fn verify(&self, _report: &ApplyReport) -> VerifyReport {
        VerifyReport::failed("Windows backend is not available on this platform")
    }

    fn restore(&self, _snapshot: &SystemSnapshot) -> Result<(), BackendError> {
        Err(BackendError::Unavailable(
            "Windows backend is not available on this platform".into(),
        ))
    }
}
