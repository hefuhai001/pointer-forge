use crate::role::RoleId;

#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    #[error("invalid theme id: {0}")]
    InvalidId(String),
    #[error("invalid theme name: {0}")]
    InvalidName(String),
    #[error("theme has no roles")]
    NoRoles,
    #[error("role {0:?} has no variants")]
    NoVariants(RoleId),
    #[error("role {0:?} variant has no frames")]
    NoFrames(RoleId),
    #[error("invalid image: {0}")]
    InvalidImage(String),
    #[error("hotspot ({x}, {y}) is outside image bounds {width}x{height}")]
    HotspotOutOfBounds {
        x: u16,
        y: u16,
        width: u32,
        height: u32,
    },
    #[error("frame dimensions differ within a variant")]
    FrameSizeMismatch,
    #[error("too many frames: {0} > {1}")]
    TooManyFrames(usize, usize),
    #[error("invalid frame delay: {0} ms")]
    InvalidDelay(u16),
    #[error("animation duration exceeds limit: {0} ms")]
    DurationTooLong(u32),
    #[error("duplicate variant size/scale: {size_px}px @ {scale}")]
    DuplicateVariant { size_px: u16, scale: f32 },
    #[error("invalid variant: {0}")]
    InvalidVariant(String),
    #[error("unsupported schema version: {0}")]
    UnsupportedSchema(u32),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("{0}")]
    Other(String),
}
