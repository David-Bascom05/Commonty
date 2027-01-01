//! The system's own decoder of HEVC pictures, one file for each system. Each
//! reads: the file's picture as it lies, before any turn or crop. Apple's also
//! writes one.
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) use apple::{picture, written};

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

/// Whether this system writes HEIC for us: on no other is there an encoder we
/// can count on (photos-types.md)
pub const WRITES_HEIC: bool = cfg!(any(target_os = "macos", target_os = "ios"));

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub(crate) fn written(_: &[u16], _: (u32, u32), _: &[u8], _: u8) -> Result<Vec<u8>, String> {
    Err("HEIC is written on a Mac or an iPhone only. AVIF is as small, and written here".into())
}
