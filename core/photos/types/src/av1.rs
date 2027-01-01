//! AV1's one picture, by heifer-av1-dec: Rust without an unsafe line and
//! without other libraries, so a file that breaks it is a panic, caught where
//! every photo is opened (open.rs).
use crate::MOST_PIXELS;
use heifer_av1_dec::{frames, Decoder};

/// A picture as it is coded: brightness, then its two colours, which may have
/// half the pixels across and down. `codes` are H.273's numbers for its
/// colours, and whether black and white are at the ends.
pub(crate) struct Planes { pub width: usize, pub height: usize, pub bits: u32, pub half: (bool, bool), pub grey: bool, pub codes: (u8, u8, u8, bool), pub planes: [Vec<u16>; 3] }

/// A photo is one frame, or a few that make it finer. A film is not a photo.
const FRAMES: usize = 8;

/// `most` is how many pixels it may have, which its own head says.
pub(crate) fn decoded(data: &[u8], most: u64) -> Result<Planes, String> {
    let bad = |e: heifer_av1_dec::Error| format!("a picture that cannot be read: {e}");
    let frames = frames(data, &[]).map_err(bad)?;
    if frames.len() > FRAMES { return Err("a picture of too many frames".into()); }
    let mut decoder = Decoder::new().with_threads(0).with_max_pixels(most.clamp(1, MOST_PIXELS));
    let mut shown = None;
    for f in &frames { if let Some(p) = decoder.decode(f).map_err(bad)? { shown = Some((p, f.sequence.color)); } }
    let (p, c) = shown.ok_or("a picture that is not there")?;
    let mut planes = p.planes.into_iter();
    Ok(Planes {
        width: p.width as usize, height: p.height as usize, bits: p.bit_depth.into(),
        half: (p.subsampling_x, p.subsampling_y), grey: planes.len() == 1,
        codes: (c.color_primaries, c.transfer_characteristics, c.matrix_coefficients, c.full_range),
        planes: std::array::from_fn(|_| planes.next().unwrap_or_default()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coded() -> Vec<u8> {
        let heif = crate::heif::read(include_bytes!("../tests/files/p444.avif")).unwrap();
        heif.data(heif.primary).unwrap()
    }

    // Threat: a picture whose own head says it is larger than its boxes do
    #[test]
    fn a_picture_larger_than_it_may_be_is_refused() {
        assert_eq!(decoded(&coded(), 48 * 32).unwrap().planes[0].len(), 48 * 32);
        assert!(decoded(&coded(), 48 * 32 - 1).is_err());
    }

    // Threat: a long film in a small file, each picture of it to be decoded
    #[test]
    fn a_film_is_not_a_photo() {
        assert!(decoded(&coded().repeat(FRAMES), MOST_PIXELS).is_ok());
        assert_eq!(decoded(&coded().repeat(FRAMES + 1), MOST_PIXELS).err().as_deref(), Some("a picture of too many frames"));
    }
}
