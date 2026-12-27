use crate::error::BackendError;
use pf_core::{RoleId, Theme};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlatformKind {
    Windows,
    MacOs,
    LinuxX11,
    LinuxWayland,
    Unknown,
}

impl PlatformKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PlatformKind::Windows => "windows",
            PlatformKind::MacOs => "macos",
            PlatformKind::LinuxX11 => "linux-x11",
            PlatformKind::LinuxWayland => "linux-wayland",
            PlatformKind::Unknown => "unknown",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            PlatformKind::Windows => "Windows",
            PlatformKind::MacOs => "macOS",
            PlatformKind::LinuxX11 => "Linux (X11)",
            PlatformKind::LinuxWayland => "Linux (Wayland)",
            PlatformKind::Unknown => "Unknown platform",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SupportLevel {
    L1,
    L2,
    L3,
    Experimental,
}

impl SupportLevel {
    pub fn label(self) -> &'static str {
        match self {
            SupportLevel::L1 => "L1 · System-wide",
            SupportLevel::L2 => "L2 · Theme-level",
            SupportLevel::L3 => "L3 · Export only",
            SupportLevel::Experimental => "Experimental",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            SupportLevel::L1 => {
                "Applies a native system cursor scheme; most apps and system UI update."
            }
            SupportLevel::L2 => {
                "Installs a standard theme and requests a desktop/compositor setting; some apps may need a restart."
            }
            SupportLevel::L3 => "Edits and exports themes only; the system cursor is not modified.",
            SupportLevel::Experimental => {
                "Best-effort fallback with extra permissions and known limitations."
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackendCapability {
    pub platform: PlatformKind,
    pub backend_name: String,
    pub level: SupportLevel,
    pub available: bool,
    pub needs_helper: bool,
    pub needs_permission: bool,
    pub limitations: Vec<String>,
    pub supported_roles: Vec<RoleId>,
    pub details: String,
}

impl BackendCapability {
    pub fn export_only(platform: PlatformKind, reason: impl Into<String>) -> Self {
        Self {
            platform,
            backend_name: "export-only".into(),
            level: SupportLevel::L3,
            available: true,
            needs_helper: false,
            needs_permission: false,
            limitations: vec![reason.into()],
            supported_roles: Vec::new(),
            details: "Theme editing and export remain available.".into(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ApplyOptions {
    /// Optional cursor base size in pixels. When None, the system size is left unchanged.
    pub size_px: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveTheme {
    SystemDefault,
    // Keep the existing active_theme.json representation for named themes.
    #[serde(rename = "theme_id")]
    Theme(String),
    #[default]
    Unknown,
}

impl ActiveTheme {
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Theme(id) => Some(id),
            Self::SystemDefault | Self::Unknown => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SystemSnapshot {
    pub schema_version: u32,
    pub platform: PlatformKind,
    pub created_at_unix: u64,
    pub data: serde_json::Value,
    /// Older snapshots did not record the theme and may not represent the baseline.
    #[serde(default)]
    pub active_theme: ActiveTheme,
}

impl SystemSnapshot {
    pub fn new(platform: PlatformKind, data: serde_json::Value) -> Self {
        Self {
            schema_version: 1,
            platform,
            created_at_unix: now_unix(),
            data,
            active_theme: ActiveTheme::Unknown,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckResult {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VerifyReport {
    pub ok: bool,
    pub checks: Vec<CheckResult>,
    pub warnings: Vec<String>,
}

impl VerifyReport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, name: impl Into<String>, ok: bool, detail: impl Into<String>) {
        self.checks.push(CheckResult {
            name: name.into(),
            ok,
            detail: detail.into(),
        });
    }

    pub fn finish(mut self) -> Self {
        self.ok = !self.checks.is_empty() && self.checks.iter().all(|check| check.ok);
        self
    }

    pub fn failed(reason: impl Into<String>) -> Self {
        let mut report = Self::new();
        report.push("verification", false, reason);
        report.finish()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApplyReport {
    pub backend: String,
    pub platform: PlatformKind,
    pub level: SupportLevel,
    pub theme_id: String,
    pub theme_name: String,
    pub installed_paths: Vec<PathBuf>,
    pub changed_items: Vec<String>,
    pub warnings: Vec<String>,
    pub requires_restart: bool,
    pub verification: VerifyReport,
    pub platform_data: serde_json::Value,
    pub applied_at_unix: u64,
}

pub trait CursorBackend: Send + Sync {
    fn probe(&self) -> BackendCapability;
    fn snapshot(&self) -> Result<SystemSnapshot, BackendError>;
    fn apply(
        &self,
        theme: &Theme,
        options: &ApplyOptions,
        snapshot: &SystemSnapshot,
    ) -> Result<ApplyReport, BackendError>;
    fn verify(&self, report: &ApplyReport) -> VerifyReport;
    fn restore(&self, snapshot: &SystemSnapshot) -> Result<(), BackendError>;
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub fn now_unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}
