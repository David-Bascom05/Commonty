//! A picture as the model sees it: made the model's size whatever its shape,
//! and cut into patches. The bytes may be anyone's (a mail's, a shared
//! file's): what is decoded is bounded, and a file that is no picture is an
//! error, nothing more.
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, images::{Image, ImageRef}};
use image::{ImageReader, RgbImage};
use std::io::Cursor;

/// The most pixels decoded: a crafted file cannot ask for gigabytes
const MOST_PIXELS: u64 = 200_000_000;

pub fn decode(bytes: &[u8]) -> Result<RgbImage, String> {
    let reader = || {
        let mut r = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(MOST_PIXELS * 4);
        r.limits(limits);
        Ok::<_, String>(r)
    };
    let (w, h) = reader()?.into_dimensions().map_err(|e| e.to_string())?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MOST_PIXELS {
        return Err("no picture of a size to look at".into());
    }
    Ok(reader()?.decode().map_err(|e| e.to_string())?.into_rgb8())
}

/// `side` by `side` pixels in patches of `patch` by `patch`, row by row:
/// each patch its red, its green and its blue, from -1 to 1
pub fn patches(img: &RgbImage, side: usize, patch: usize) -> Result<Vec<f32>, String> {
    if patch == 0 || side == 0 || !side.is_multiple_of(patch) {
        return Err("no such size".into());
    }
    let mut small = Image::new(side as u32, side as u32, PixelType::U8x3);
    let from = ImageRef::new(img.width(), img.height(), img.as_raw(), PixelType::U8x3).map_err(|e| e.to_string())?;
    let how = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
    Resizer::new().resize(&from, &mut small, &how).map_err(|e| e.to_string())?;
    let px = small.buffer();
    let across = side / patch;
    let mut out = Vec::with_capacity(side * side * 3);
    for p in 0..across * across {
        let (top, left) = (p / across * patch, p % across * patch);
        for colour in 0..3 {
            for y in top..top + patch {
                let row = (y * side + left) * 3;
                out.extend(px[row..row + patch * 3].iter().skip(colour).step_by(3).map(|v| f32::from(*v) / 127.5 - 1.0));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_cut_row_by_row_and_colour_by_colour() {
        // red goes across, green down, blue is full
        let img = RgbImage::from_fn(4, 4, |x, y| image::Rgb([x as u8 * 85, y as u8 * 85, 255]));
        let p = patches(&img, 4, 2).unwrap();
        assert_eq!(p.len(), 48);
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
        let third = 1.0 / 3.0;
        // the second patch: to the right of the first
        assert!(near(&p[12..24], &[third, 1.0, third, 1.0, -1.0, -1.0, -third, -third, 1.0, 1.0, 1.0, 1.0]), "{:?}", &p[12..24]);
        assert!(patches(&img, 5, 2).is_err() && patches(&img, 4, 0).is_err());
    }

    #[test]
    fn what_is_no_picture_or_says_it_is_huge_is_an_error() {
        assert!(decode(b"").is_err() && decode(b"\x89PNG\r\n\x1a\nnonsense").is_err());
        let mut png = Vec::new();
        RgbImage::new(3, 2).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        assert_eq!(decode(&png).unwrap().dimensions(), (3, 2));
        for cut in 0..png.len() - 12 {
            let _ = decode(&png[..cut]);
        }
        // 60,000 by 60,000, said in its head
        png[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
        assert!(decode(&png).is_err());
    }
}
