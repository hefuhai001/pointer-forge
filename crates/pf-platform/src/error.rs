#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("backend is not available: {0}")]
    Unavailable(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("invalid theme: {0}")]
    InvalidTheme(String),
    #[error("verification failed: {0}")]
    VerificationFailed(String),
    #[error("platform error: {0}")]
    Platform(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("theme error: {0}")]
    Theme(#[from] pf_core::ThemeError),
    #[error("{0}")]
    Other(String),
}
