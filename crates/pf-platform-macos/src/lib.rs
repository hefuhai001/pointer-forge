#![forbid(unsafe_code)]

use pf_core::{AppPaths, Theme};
use pf_platform::{
    ApplyOptions, ApplyReport, BackendCapability, BackendError, CursorBackend, PlatformKind,
    SupportLevel, SystemSnapshot, VerifyReport,
};

/// macOS backend scaffold.
///
/// System-wide cursor replacement on macOS requires version-specific private
/// CoreGraphics Services APIs and a signed login helper. Those APIs cannot be
/// verified in this build environment, so the backend deliberately reports L3
/// (edit/export only) instead of pretending that a theme was applied.
pub struct MacosBackend {
    _paths: AppPaths,
}

impl MacosBackend {
    pub fn new(paths: AppPaths) -> Self {
        Self { _paths: paths }
    }

    fn os_version() -> Option<String> {
        #[cfg(target_os = "macos")]
        {
            let output = std::process::Command::new("sw_vers")
                .arg("-productVersion")
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if version.is_empty() {
                None
            } else {
                Some(version)
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }
}

impl CursorBackend for MacosBackend {
    fn probe(&self) -> BackendCapability {
        let version = Self::os_version();
        let running_on_macos = cfg!(target_os = "macos");
        let details = match &version {
            Some(version) => format!(
                "macOS {version} detected. The CGS cursor registration backend is not enabled in this build; themes can be edited and exported."
            ),
            None if running_on_macos => {
                "macOS detected. The CGS cursor registration backend is not enabled in this build; themes can be edited and exported.".into()
            }
            None => "macOS backend can only run on macOS; themes can be edited and exported.".into(),
        };
        BackendCapability {
            platform: PlatformKind::MacOs,
            backend_name: "macos-cgs".into(),
            level: SupportLevel::L3,
            available: true,
            needs_helper: false,
            needs_permission: false,
            limitations: vec![
                "System-wide CGS cursor registration is not enabled in this build; macOS currently supports editing and exporting themes only.".into(),
                "The CGS backend requires version-specific private CoreGraphics Services APIs, read-back verification, and a signed login helper (see docs/product-development.md §9.2).".into(),
                "Mac App Store distribution is not supported for system-wide cursor replacement.".into(),
            ],
            supported_roles: Vec::new(),
            details,
        }
    }

    fn snapshot(&self) -> Result<SystemSnapshot, BackendError> {
        Ok(SystemSnapshot::new(
            PlatformKind::MacOs,
            serde_json::json!({ "export_only": true }),
        ))
    }

    fn apply(
        &self,
        _theme: &Theme,
        _options: &ApplyOptions,
        _snapshot: &SystemSnapshot,
    ) -> Result<ApplyReport, BackendError> {
        Err(BackendError::Unavailable(
            "macOS system-wide cursor replacement is not enabled in this build; export the theme instead"
                .into(),
        ))
    }

    fn verify(&self, _report: &ApplyReport) -> VerifyReport {
        VerifyReport::failed("macOS CGS backend is not enabled in this build")
    }

    fn restore(&self, _snapshot: &SystemSnapshot) -> Result<(), BackendError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_export_only_instead_of_fake_success() {
        let dir = tempfile::tempdir().unwrap();
        let backend = MacosBackend::new(AppPaths::at(dir.path()));
        let capability = backend.probe();
        assert_eq!(capability.level, SupportLevel::L3);
        assert!(capability.supported_roles.is_empty());
        let snapshot = backend.snapshot().unwrap();
        let mut theme = Theme::new("com.example.macos", "macOS Test");
        theme.roles.insert(
            pf_core::RoleId::Arrow,
            pf_core::Role {
                variants: vec![pf_core::Variant {
                    size_px: 32,
                    scale: 1.0,
                    hotspot: (0, 0),
                    frames: vec![pf_core::Frame {
                        image: pf_core::RgbaImage::filled(32, 32, [255, 255, 255, 255]).unwrap(),
                        delay_ms: 0,
                    }],
                }],
            },
        );
        let err = backend
            .apply(&theme, &ApplyOptions::default(), &snapshot)
            .unwrap_err();
        assert!(matches!(err, BackendError::Unavailable(_)));
    }
}
