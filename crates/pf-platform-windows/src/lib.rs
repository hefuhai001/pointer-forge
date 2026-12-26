#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(not(target_os = "windows"))]
mod stub;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(not(target_os = "windows"))]
pub use stub::WindowsBackend;
#[cfg(target_os = "windows")]
pub use windows::WindowsBackend;
