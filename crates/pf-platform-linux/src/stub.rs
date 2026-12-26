use pf_core::{AppPaths, Theme};
use pf_platform::{
    ApplyOptions, ApplyReport, BackendCapability, BackendError, CursorBackend, PlatformKind,
    SupportLevel, SystemSnapshot, VerifyReport,
};

pub struct LinuxBackend {
    _paths: AppPaths,
}

impl LinuxBackend {
    pub fn new(paths: AppPaths) -> Self {
        Self { _paths: paths }
    }
}

impl CursorBackend for LinuxBackend {
    fn probe(&self) -> BackendCapability {
        BackendCapability {
            platform: PlatformKind::LinuxX11,
            backend_name: "linux-xcursor".into(),
            level: SupportLevel::L3,
            available: false,
            needs_helper: false,
            needs_permission: false,
            limitations: vec!["Linux backend can only run on Linux.".into()],
            supported_roles: Vec::new(),
            details: "Build for Linux to enable the Xcursor and desktop adapter backend.".into(),
        }
    }

    fn snapshot(&self) -> Result<SystemSnapshot, BackendError> {
        Err(BackendError::Unavailable(
            "Linux backend is not available on this platform".into(),
        ))
    }

    fn apply(
        &self,
        _theme: &Theme,
        _options: &ApplyOptions,
        _snapshot: &SystemSnapshot,
    ) -> Result<ApplyReport, BackendError> {
        Err(BackendError::Unavailable(
            "Linux backend is not available on this platform".into(),
        ))
    }

    fn verify(&self, _report: &ApplyReport) -> VerifyReport {
        VerifyReport::failed("Linux backend is not available on this platform")
    }

    fn restore(&self, _snapshot: &SystemSnapshot) -> Result<(), BackendError> {
        Err(BackendError::Unavailable(
            "Linux backend is not available on this platform".into(),
        ))
    }
}
