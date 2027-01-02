//! A photo's own pixels for a view zoomed past the screen's picture
//! (photos.md, Browsing): the original decoded once and turned upright, then
//! cut into pieces the window draws beside each other, at its own size and at
//! halves of it. The window never holds more than the pieces in sight.
use commonty_photos_core::recipe::Recipe;
use crate::stages::{self, Photo};
use commonty_photos_types::Gain;
use image::{imageops, RgbImage};
use std::sync::{Arc, Mutex};

/// A piece's side, in its level's pixels.
pub const PIECE: u32 = 512;
/// How many times the original is halved at most.
pub const LEVELS: usize = 5;

/// A square's side the eyedropper reads (`Deep::pixels`).
pub const SQUARE: u32 = 64;

pub struct Deep {
    // the original, then each half the one before
    levels: Vec<RgbImage>,
    // the file, where it holds more than those pixels: an edit is drawn on all of it
    wide: Option<Vec<u8>>,
    // its brighter part: each piece has its own of it
    gain: Option<Gain>,
    // the original through an edit's tools, for the eyedropper: the last edit's
    looked: Mutex<Option<(Recipe, Arc<RgbImage>)>>,
}

impl Deep {
    /// Decoded, or why this device cannot (a file it does not draw).
    pub fn open(original: &[u8]) -> Result<Deep, String> {
        let (img, more, gain) = crate::taken::seen(original)?;
        Ok(Deep { wide: more.then(|| original.to_vec()), gain, ..Self::of(img) })
    }

    /// The same with its edits drawn, so that zoomed in it is the photo seen
    /// fitted.
    pub fn edited(original: &[u8], recipe: &Recipe) -> Result<Deep, String> { Self::edited_with(original, recipe, &commonty_photos_pieces::Bare) }
    /// The same with what is `kept` on this device (edit.rs, `edited_with`).
    pub fn edited_with(original: &[u8], recipe: &Recipe, kept: &dyn commonty_photos_pieces::Kept) -> Result<Deep, String> {
        Ok(Deep { gain: crate::hdr::edited(original, recipe, kept), ..Self::of(crate::edit::drawn_with(original, recipe, None, kept)?) })
    }

    fn of(whole: RgbImage) -> Deep {
        let mut levels = vec![whole];
        while levels.len() < LEVELS {
            let half = halved(&levels[levels.len() - 1]);
            levels.push(half);
        }
        Deep { levels, wide: None, gain: None, looked: Mutex::default() }
    }

    /// The upright original's size.
    pub fn size(&self) -> (u32, u32) { self.levels[0].dimensions() }

    /// One piece as a JPEG with every pixel's colour kept (4:4:4), a pixel
    /// wider and taller than its place where the picture goes on.
    pub fn piece(&self, level: usize, column: u32, row: u32) -> Result<Vec<u8>, String> {
        let img = self.levels.get(level).ok_or("no such piece")?;
        let at = |n: u32, side: u32| n.checked_mul(PIECE).filter(|p| *p < side).ok_or("no such piece");
        let (x, y) = (at(column, img.width())?, at(row, img.height())?);
        let (w, h) = ((PIECE + 1).min(img.width() - x), (PIECE + 1).min(img.height() - y));
        let piece = crate::jpeg(&imageops::crop_imm(img, x, y, w, h).to_image(), 95)?;
        let of = |n: u32, side: u32| n as f32 / side as f32;
        let gain = self.gain.as_ref().map(|g| g.part((of(x, img.width()), of(y, img.height()), of(w, img.width()), of(h, img.height())), w.div_ceil(4), h.div_ceil(4)));
        Ok(crate::hdr::beside(gain.as_ref(), piece))
    }

    /// The colours of one square of the original as the editor shows them,
    /// with the recipe's adjustments and no JPEG between: its width, height,
    /// and three bytes a pixel.
    pub fn pixels(&self, column: u32, row: u32, look: &Recipe) -> Result<(u32, u32, Vec<u8>), String> {
        let looked = self.looked(look)?;
        let img = looked.as_deref().unwrap_or(&self.levels[0]);
        let at = |n: u32, side: u32| n.checked_mul(SQUARE).filter(|p| *p < side).ok_or("no such pixels");
        let (x, y) = (at(column, img.width())?, at(row, img.height())?);
        let (w, h) = (SQUARE.min(img.width() - x), SQUARE.min(img.height() - y));
        let mut square = imageops::crop_imm(img, x, y, w, h).to_image();
        crate::edit::adjust(&mut square, look);
        Ok((w, h, square.into_raw()))
    }

    // whole, for a tool may look at what is round a place; kept for the next square
    fn looked(&self, look: &Recipe) -> Result<Option<Arc<RgbImage>>, String> {
        if !stages::any(look) { return Ok(None); }
        let mut last = self.looked.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, img)) = last.as_ref() { if r.tools == look.tools { return Ok(Some(img.clone())); } }
        *last = None;
        let img = Arc::new(match &self.wide {
            Some(original) => crate::taken(original, None)?,
            None => Photo::of(&self.levels[0], self.size()),
        }.draw(look)?);
        *last = Some((look.clone(), img.clone()));
        Ok(Some(img))
    }
}

// each pixel the middle of the four under it; an odd last one stands alone
fn halved(img: &RgbImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let raw = img.as_raw();
    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
    let mut out = vec![0u8; hw as usize * hh as usize * 3];
    for (y, line) in out.chunks_exact_mut(hw as usize * 3).enumerate() {
        let row = |n: usize| { let n = n.min(h as usize - 1); &raw[n * w as usize * 3..(n + 1) * w as usize * 3] };
        let (a, b) = (row(2 * y), row(2 * y + 1));
        for (x, px) in line.chunks_exact_mut(3).enumerate() {
            let (l, r) = (6 * x, 3 * (2 * x + 1).min(w as usize - 1));
            for i in 0..3 {
                px[i] = ((u16::from(a[l + i]) + u16::from(a[r + i]) + u16::from(b[l + i]) + u16::from(b[r + i]) + 2) / 4) as u8;
            }
        }
    }
    RgbImage::from_raw(hw, hh, out).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn png(img: &RgbImage) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn pieces_are_the_originals_own_pixels_and_cover_all_of_it() {
        let src = RgbImage::from_fn(1100, 700, |x, y| if (x / 8 + y / 8) % 2 == 0 { Rgb([200, 40, 40]) } else { Rgb([30, 60, 190]) });
        let d = Deep::open(&png(&src)).unwrap();
        assert_eq!(d.size(), (1100, 700));
        for (c, r, w, h) in [(0, 0, 513, 513), (1, 0, 513, 513), (2, 1, 76, 188)] {
            let p = image::load_from_memory(&d.piece(0, c, r).unwrap()).unwrap().into_rgb8();
            assert_eq!(p.dimensions(), (w, h));
            for (x, y) in [(3, 3), (w - 4, h - 4), (w / 2, h / 2)] {
                let (a, b) = (p.get_pixel(x, y).0, src.get_pixel(c * PIECE + x, r * PIECE + y).0);
                assert!((0..3).all(|i| a[i].abs_diff(b[i]) < 24), "{c}-{r} at {x},{y}: {a:?} for {b:?}");
            }
        }
        for (l, c, r) in [(0, 3, 0), (0, 0, 2), (LEVELS, 0, 0), (0, u32::MAX, 0)] { assert!(d.piece(l, c, r).is_err()); }
    }

    #[test]
    fn the_eyedropper_reads_exactly_the_files_pixels() {
        // every pixel a colour of its own
        let src = RgbImage::from_fn(150, 100, |x, y| Rgb([x as u8, y as u8, (x * 7 + y * 13) as u8]));
        let d = Deep::open(&png(&src)).unwrap();
        for (x, y) in [(0, 0), (63, 63), (64, 0), (149, 99), (128, 64), (77, 31)] {
            let (w, h, rgb) = d.pixels(x / SQUARE, y / SQUARE, &Recipe::default()).unwrap();
            assert_eq!(rgb.len(), (w * h * 3) as usize);
            let i = 3 * ((y % SQUARE) * w + x % SQUARE) as usize;
            assert_eq!(rgb[i..i + 3], src.get_pixel(x, y).0, "{x},{y}");
        }
        for (c, r) in [(3, 0), (0, 2), (u32::MAX, 0)] { assert!(d.pixels(c, r, &Recipe::default()).is_err()); }
        // with Brightness up, the colour seen there: the file's, a fifth brighter
        let (w, _, rgb) = d.pixels(1, 0, &Recipe { brightness: 0.2, ..Recipe::default() }).unwrap();
        for (x, y) in [(64, 0), (100, 40), (127, 63)] {
            let i = 3 * (y * w + x - 64) as usize;
            let seen = src.get_pixel(x, y).0.map(|v| (f32::from(v) * 1.2).round().min(255.0) as u8);
            assert_eq!(rgb[i..i + 3], seen, "{x},{y}");
        }
    }

    #[test]
    fn each_level_is_half_the_one_before() {
        let src = RgbImage::from_fn(1001, 601, |x, _| if x % 2 == 0 { Rgb([0; 3]) } else { Rgb([200; 3]) });
        let d = Deep::open(&png(&src)).unwrap();
        assert_eq!(d.levels.iter().map(|l| l.dimensions()).collect::<Vec<_>>(), [(1001, 601), (501, 301), (251, 151), (126, 76), (63, 38)]);
        assert_eq!(d.levels[1].get_pixel(10, 10).0, [100; 3]);
        assert_eq!(d.levels[1].get_pixel(500, 300).0, [0; 3], "an odd last pixel stands alone");
    }
}
