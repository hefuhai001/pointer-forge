use pf_core::ThemeError;

#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("theme validation error: {0}")]
    Theme(#[from] ThemeError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid CUR file: {0}")]
    InvalidCur(String),
    #[error("invalid ANI file: {0}")]
    InvalidAni(String),
    #[error("invalid Xcursor file: {0}")]
    InvalidXcursor(String),
    #[error("invalid theme package: {0}")]
    InvalidPackage(String),
    #[error("checksum mismatch for {0}")]
    ChecksumMismatch(String),
    #[error("unsupported format: {0}")]
    Unsupported(String),
    #[error("limit exceeded: {0}")]
    LimitExceeded(String),
    #[error("path is not allowed: {0}")]
    UnsafePath(String),
    #[error("svg error: {0}")]
    Svg(String),
    #[error("{0}")]
    Other(String),
}
