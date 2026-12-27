#![forbid(unsafe_code)]

#[allow(dead_code)]
mod common;

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(not(target_os = "linux"))]
mod stub;

#[cfg(target_os = "linux")]
pub use linux::LinuxBackend;
#[cfg(not(target_os = "linux"))]
pub use stub::LinuxBackend;

pub use common::{DesktopKind, SessionKind};
