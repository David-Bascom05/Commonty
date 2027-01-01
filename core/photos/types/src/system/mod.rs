//! The system's own decoder of HEVC pictures, one file for each system. Each
//! has one function: the file's picture as it lies, before any turn or crop.
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) use apple::picture;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::picture;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub(crate) use android::picture;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::picture;
