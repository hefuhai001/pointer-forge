#![forbid(unsafe_code)]

pub mod error;
pub mod image;
pub mod manifest;
pub mod mapping;
pub mod paths;
pub mod role;
pub mod theme;

pub use error::ThemeError;
pub use image::{MAX_IMAGE_DIMENSION, RgbaImage};
pub use manifest::{
    CanvasSpec, MacosOverrides, ManifestFrame, ManifestRole, ManifestVariant, PlatformOverrides,
    ThemeManifest,
};
pub use paths::AppPaths;
pub use role::RoleId;
pub use theme::{
    Frame, MAX_ANIMATION_DURATION_MS, MAX_FRAMES, Role, SCHEMA_VERSION, Theme, ThemeSummary,
    Variant, validate_theme_id,
};
