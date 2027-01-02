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

/// Whether this is a Windows that lacks Microsoft's HEVC extension, so that it
/// reads no HEIC photo: a small one of ours is tried, so that a damaged photo
/// never says so, and one installed meanwhile is seen
pub fn needs_hevc() -> bool { cfg!(windows) && tried(picture) }

// whether ours cannot be read by it
fn tried(by: impl FnOnce(&[u8], &crate::heif::Heif, (u32, u32)) -> Result<crate::heic::Rgb, String>) -> bool {
    const OURS: &[u8] = include_bytes!("ours.heic");
    crate::heic::decoded_by(OURS, None, by).is_err()
}

/// Whether this system writes HEIC for us: on no other is there an encoder we
/// can count on (photos-types.md)
pub const WRITES_HEIC: bool = cfg!(any(target_os = "macos", target_os = "ios"));

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub(crate) fn written(_: &[u16], _: (u32, u32), _: &[u8], _: u8) -> Result<Vec<u8>, String> {
    Err("HEIC is written on a Mac or an iPhone only. AVIF is as small, and written here".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    // the one that is tried is a good one, so only a missing decoder says so
    #[test]
    fn only_a_missing_decoder_needs_the_extension() {
        assert!(tried(|_, _, _| Err("no decoder".into())));
        assert!(!tried(|_, _, (w, h)| Ok(crate::heic::Rgb { numbers: vec![9; (w * h * 3) as usize], space: None })));
        #[cfg(target_os = "linux")]
        if commonty_storage_ffmpeg::still::available() { assert!(!tried(picture)); }
        assert!(cfg!(windows) || !needs_hevc());
    }
}
