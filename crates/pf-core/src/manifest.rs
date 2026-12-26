use crate::role::RoleId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThemeManifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub canvas: Option<CanvasSpec>,
    pub roles: BTreeMap<RoleId, ManifestRole>,
    #[serde(default)]
    pub platform_overrides: PlatformOverrides,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CanvasSpec {
    pub base_size: u16,
    #[serde(default)]
    pub sizes: Vec<u16>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManifestRole {
    pub variants: Vec<ManifestVariant>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManifestVariant {
    pub size_px: u16,
    pub scale: f32,
    pub hotspot: [u16; 2],
    pub frames: Vec<ManifestFrame>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManifestFrame {
    pub file: String,
    pub delay_ms: u16,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlatformOverrides {
    #[serde(default)]
    pub macos: Option<MacosOverrides>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MacosOverrides {
    #[serde(default)]
    pub min_major: Option<u32>,
    #[serde(default)]
    pub role_aliases: BTreeMap<RoleId, Vec<String>>,
}
