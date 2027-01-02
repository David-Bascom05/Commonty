//! A person's own picture as a sticker: a cut-out, an emoji, a picture chosen.
//! It is read as a file from anyone: its size is looked at before it is read.
use image::{ImageReader, RgbaImage};
use std::io::Cursor;

pub const MOST_SIDE: u32 = 4096;
const MOST_BYTES: usize = 20 << 20;

/// The picture, if it is one a sticker may be.
pub fn check(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.len() > MOST_BYTES { return Err("a picture too large for a sticker".into()); }
    let open = || ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string());
    let (w, h) = open()?.into_dimensions().map_err(|_| "not a picture a sticker can be made of".to_string())?;
    if w == 0 || h == 0 || w > MOST_SIDE || h > MOST_SIDE { return Err("a picture too large for a sticker".into()); }
    let mut r = open()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(u64::from(w) * u64::from(h) * 8 + (1 << 20));
    r.limits(limits);
    Ok(r.decode().map_err(|_| "not a picture a sticker can be made of".to_string())?.into_rgba8())
}
