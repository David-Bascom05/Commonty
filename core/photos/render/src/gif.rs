//! A GIF made of pictures, one after another (docs/design/photos-live.md).
use image::{codecs::gif::{GifEncoder, Repeat}, Delay, Frame};

/// The most pictures in one, and the most pixels of one of them
pub const MOST: usize = 120;
const PIXELS: u64 = 1_000_000;

/// These pictures (JPEG, PNG or WebP, all of one size), each shown `ms`
/// milliseconds, over and over.
pub fn of(pictures: &[Vec<u8>], ms: u32) -> Result<Vec<u8>, String> {
    if pictures.is_empty() || pictures.len() > MOST { return Err(format!("1 to {MOST} pictures")); }
    let mut out = Vec::new();
    {
        // 1 is the most careful about colours, 30 the fastest
        let mut gif = GifEncoder::new_with_speed(&mut out, 10);
        gif.set_repeat(Repeat::Infinite).map_err(|e| e.to_string())?;
        let mut size = None;
        for p in pictures {
            let mut r = image::ImageReader::new(std::io::Cursor::new(p)).with_guessed_format().map_err(|e| e.to_string())?;
            let mut limits = image::Limits::default();
            (limits.max_image_width, limits.max_image_height) = (Some(4096), Some(4096));
            r.limits(limits);
            let img = r.decode().map_err(|e| e.to_string())?.to_rgba8();
            if u64::from(img.width()) * u64::from(img.height()) > PIXELS { return Err("too large for a GIF".into()); }
            if *size.get_or_insert(img.dimensions()) != img.dimensions() { return Err("pictures of more than one size".into()); }
            gif.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(ms.clamp(20, 10_000), 1))).map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{AnimationDecoder, Rgb, RgbImage};

    fn jpeg(w: u32, c: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&RgbImage::from_pixel(w, 24, Rgb(c))).unwrap();
        out
    }

    #[test]
    fn every_picture_is_in_it_for_its_time() {
        let gif = of(&[jpeg(32, [200, 10, 10]), jpeg(32, [10, 10, 200])], 80).unwrap();
        let frames = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(&gif)).unwrap().into_frames().collect_frames().unwrap();
        assert_eq!(frames.len(), 2);
        assert!(frames.iter().all(|f| f.delay().numer_denom_ms() == (80, 1)));
        let first = |n: usize| frames[n].buffer().get_pixel(5, 5).0;
        assert!(first(0)[0] > 180 && first(1)[2] > 180);
        assert!(of(&[], 80).is_err() && of(&vec![vec![]; MOST + 1], 80).is_err());
        assert!(of(&[jpeg(32, [0; 3]), jpeg(16, [0; 3])], 80).is_err() && of(&[b"no picture".to_vec()], 80).is_err());
    }
}
