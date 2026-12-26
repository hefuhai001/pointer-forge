#![forbid(unsafe_code)]

use pf_core::AppPaths;
use pf_platform::CursorBackend;

/// Select the native backend for the current target.
pub fn detect_backend(paths: AppPaths) -> Box<dyn CursorBackend> {
    #[cfg(target_os = "windows")]
    {
        Box::new(pf_platform_windows::WindowsBackend::new(paths))
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(pf_platform_macos::MacosBackend::new(paths))
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(pf_platform_linux::LinuxBackend::new(paths))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Box::new(pf_platform::ExportOnlyBackend::new(
            pf_platform::PlatformKind::Unknown,
            "This operating system is not supported for applying cursor themes.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_platform::PlatformKind;

    #[test]
    fn selects_backend_for_current_target() {
        let dir = tempfile::tempdir().unwrap();
        let backend = detect_backend(AppPaths::at(dir.path()));
        let capability = backend.probe();
        #[cfg(target_os = "windows")]
        assert_eq!(capability.platform, PlatformKind::Windows);
        #[cfg(target_os = "macos")]
        assert_eq!(capability.platform, PlatformKind::MacOs);
        #[cfg(target_os = "linux")]
        assert!(matches!(
            capability.platform,
            PlatformKind::LinuxX11 | PlatformKind::LinuxWayland | PlatformKind::Unknown
        ));
    }
}
