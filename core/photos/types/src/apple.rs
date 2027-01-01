//! An iPhone's own HDR part: a small grey picture beside the photo, in a HEIC
//! or after a JPEG, and two numbers in the maker's note that say how bright
//! its white is. Read as Apple tells it ("Applying Apple HDR effect to your
//! photos"); the code is ours. What is written is Ultra HDR (gain.rs).
use crate::gain::{Gain, MOST};
use crate::heif::{self, Said};
use crate::{heic, system, Space};
use commonty_photos_core::exif;

const KIND: &[u8] = b"urn:com:apple:photo:2020:aux:hdrgainmap";

/// Whether a second JPEG's XMP says it is one
pub(crate) fn says(xmp: &[u8]) -> bool { const NAME: &[u8] = b"HDRGainMapVersion"; xmp.windows(NAME.len()).any(|w| w == NAME) }

/// How many stops brighter than white its brightest place is; None where the
/// file does not say, or says none
pub(crate) fn room(file: &[u8]) -> Option<f32> {
    let (a, b) = exif::apple_bright(file)?;
    let stops = match (a < 1.0, b <= 0.01) {
        (true, true) => -20.0 * b + 1.8,
        (true, false) => -0.101 * b + 1.601,
        (false, true) => -70.0 * b + 3.0,
        (false, false) => -0.303 * b + 2.303,
    };
    // (the brightest there can be is three)
    (stops > 0.0).then_some(stops.min(3.0))
}

/// Stops of a place, by its level from 0 to 1, written by Rec. 709's curve
pub(crate) fn stops(level: f32, room: f32) -> f32 {
    let light = if level < 0.081 { level / 4.5 } else { ((level + 0.099) / 1.099).powf(1.0 / 0.45) };
    (1.0 + (room.exp2() - 1.0) * light.clamp(0.0, 1.0)).log2()
}

/// That of a HEIC
pub(crate) fn heic(file: &[u8]) -> Option<Gain> { heic_by(file, system::picture) }

pub(crate) fn heic_by(file: &[u8], by: impl FnOnce(&[u8], &heif::Heif, (u32, u32)) -> Result<heic::Rgb, String>) -> Option<Gain> {
    let heif = heif::read(file)?;
    let (main, id) = (heif.primary, heif.aux(heif.primary, KIND)?);
    let room = room(file)?;
    let (w, h) = heif.size(id)?;
    if u64::from(w) * u64::from(h) > MOST { return None; }
    // turned as the photo is, where it does not say so itself
    let itself = heif.said(id).iter().any(|s| matches!(s, Said::Turned(_) | Said::Mirrored(_)));
    let turned = (!itself).then(|| heif.turned(main));
    let light = heic::decoded_by(&heic::with_first(file, id)?, turned, by).ok()?.light();
    let stops = light.pixels.chunks_exact(3).map(|p| [stops(Space::Srgb.encode(p[0]), room); 3]).collect();
    Some(Gain::new((light.width, light.height), stops, room))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &[u8] = include_bytes!("../tests/files/apple.heic");

    #[test]
    fn a_second_picture_too_large_is_not_decoded() {
        let mut large = FILE.to_vec();
        let at = large.windows(4).enumerate().filter(|(_, w)| w == b"ispe").map(|(i, _)| i + 8).nth(1).unwrap();
        // within what a photo may be, and past what its second picture may
        large[at..at + 8].copy_from_slice(&[0, 0, 0x1f, 0x40, 0, 0, 0x1f, 0x40]);
        assert!(heic_by(&large, |_, _, _| panic!("the system is not asked")).is_none());
        assert!(heic_by(FILE, |_, _, size| { assert_eq!(size, (32, 32)); Err("asked".into()) }).is_none());
    }

    #[test]
    fn a_damaged_one_is_none_or_within_what_a_screen_shows() {
        let (mut n, mut read) = (7u64, 0);
        let mut next = |most: usize| { n ^= n << 13; n ^= n >> 7; n ^= n << 17; (n % most as u64) as usize };
        for _ in 0..20_000 {
            let mut f = FILE.to_vec();
            for _ in 0..=next(3) { let at = next(f.len()); f[at] = next(256) as u8; }
            f.truncate(f.len() - if next(8) == 0 { next(f.len()) } else { 0 });
            let g = heic_by(&f, |_, _, (w, h)| if w * h > 1 << 16 { Err("large".into()) } else { Ok(heic::Rgb { numbers: vec![u16::MAX; w as usize * h as usize * 3], space: None }) });
            if let Some(g) = g { read += 1; assert!(g.room.1 > 0.0 && g.room.1 <= 3.0 && g.stops.iter().flatten().all(|s| (0.0..=3.01).contains(s)), "{g:?}"); }
        }
        assert!(read > 1000, "{read}");
    }

    #[test]
    fn how_bright_is_as_apple_says() {
        for ((a, b), stops) in [((0.8, 0.0), Some(1.8)), ((0.8, 1.0), Some(1.5)), ((1.2, 0.0), Some(3.0)), ((1.2, 1.0), Some(2.0)), ((0.8, 20.0), None), ((0.8, -5.0), Some(3.0))] {
            let mut f = FILE.to_vec();
            let at = f.windows(8).position(|w| w == [0, 0, 0x1f, 0x40, 0, 0, 0x27, 0x10]).unwrap();
            for (i, v) in [a, b].into_iter().enumerate() { f[at + i * 8..][..4].copy_from_slice(&((v * 10_000.0) as i32).to_be_bytes()); }
            assert_eq!(room(&f).map(|s| (s * 100.0).round() / 100.0), stops, "{a} {b}");
        }
        assert!(room(include_bytes!("../tests/files/exif.heic")).is_none());
    }
}
