//! Renditions made on the device at upload (photos.md, Browsing): the grid's
//! square tile at 1x and 2x and the screen's picture, each the real image at
//! the size it is shown, turned upright by its EXIF orientation. Raw files
//! use their camera's embedded preview. Decoding and resizing use SIMD
//! (image's JPEG decoder, fast_image_resize); JPEG out with jpeg-encoder.
use commonty_photos_core::{exif, kept::{self, Kind}, pack::Size};
use fast_image_resize::{images::{Image, ImageRef}, PixelType, ResizeOptions, Resizer};
use image::{DynamicImage, ImageReader, RgbImage};
use std::io::Cursor;

pub struct Renditions {
    pub grid: Vec<u8>,
    pub grid2x: Vec<u8>,
    pub screen: Vec<u8>,
    // the upright picture's size, as shot (or as its preview, for raw)
    pub width: u32,
    pub height: u32,
}

// the most pixels decoded: a crafted file cannot ask for gigabytes
const MOST_PIXELS: u64 = 200_000_000;

fn decode(bytes: &[u8]) -> Result<DynamicImage, String> {
    let mut r = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MOST_PIXELS * 4);
    r.limits(limits);
    let (w, h) = r.into_dimensions().map_err(|e| e.to_string())?;
    if u64::from(w) * u64::from(h) > MOST_PIXELS { return Err("a picture too large to show".into()); }
    let mut r = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MOST_PIXELS * 4);
    r.limits(limits);
    r.decode().map_err(|e| e.to_string())
}

fn upright(img: DynamicImage, orientation: u16) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

fn resize(src: &RgbImage, w: u32, h: u32, crop: Option<(f64, f64, f64, f64)>) -> Result<RgbImage, String> {
    let mut dst = Image::new(w, h, PixelType::U8x3);
    let mut opts = ResizeOptions::new();
    if let Some((l, t, cw, ch)) = crop { opts = opts.crop(l, t, cw, ch); }
    let view = ImageRef::new(src.width(), src.height(), src.as_raw(), PixelType::U8x3).map_err(|e| e.to_string())?;
    Resizer::new().resize(&view, &mut dst, &opts).map_err(|e| e.to_string())?;
    RgbImage::from_raw(w, h, dst.into_vec()).ok_or_else(|| "resize".to_string())
}

fn jpeg(img: &RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let enc = jpeg_encoder::Encoder::new(&mut out, quality);
    enc.encode(img.as_raw(), img.width() as u16, img.height() as u16, jpeg_encoder::ColorType::Rgb).map_err(|e| e.to_string())?;
    Ok(out)
}

/// The renditions of a photo, or an error for a file that is not one this
/// device can draw (a video, HEIC): the caller keeps the original anyway.
pub fn make(original: &[u8]) -> Result<Renditions, String> {
    let kind = kept::sniff(original);
    let details = exif::read(original);
    let source: &[u8] = match kind {
        Kind::Jpeg | Kind::Png | Kind::Webp | Kind::Gif => original,
        Kind::RawTiff => exif::raw_preview(original).ok_or("a raw file without a preview")?,
        _ => return Err("not a picture this device draws".into()),
    };
    let orientation = details.orientation.or_else(|| exif::read(source).orientation).unwrap_or(1);
    let img = upright(decode(source)?, orientation).into_rgb8();
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 { return Err("an empty picture".into()); }
    let long = Size::Screen.pixels();
    let screen = if w.max(h) > long {
        let (sw, sh) = if w >= h { (long, (u64::from(h) * u64::from(long) / u64::from(w)).max(1) as u32) } else { ((u64::from(w) * u64::from(long) / u64::from(h)).max(1) as u32, long) };
        resize(&img, sw, sh, None)?
    } else { img };
    // the grid's square, from the screen's picture: its middle
    let side = screen.width().min(screen.height());
    let crop = Some((f64::from((screen.width() - side) / 2), f64::from((screen.height() - side) / 2), f64::from(side), f64::from(side)));
    let g2 = Size::Grid2x.pixels().min(side);
    let grid2x = resize(&screen, g2, g2, crop)?;
    let g = Size::Grid.pixels().min(side);
    let grid = resize(&grid2x, g, g, None)?;
    Ok(Renditions { grid: jpeg(&grid, 80)?, grid2x: jpeg(&grid2x, 80)?, screen: jpeg(&screen, 85)?, width: w, height: h })
}

/// The most a fitted picture may be on either side (a 4K screen at 2x is
/// under it); larger asks are refused, not made.
pub const MOST_FIT: u32 = 8192;

/// A picture fitted inside `box_w` x `box_h` device pixels (never made
/// larger), as an uncompressed bitmap: what opening a photo draws. Made from
/// the screen rendition here, off the window's thread, so the window only
/// copies pixels it shows one for one (photos.md, Browsing).
pub fn fit(picture: &[u8], box_w: u32, box_h: u32) -> Result<Vec<u8>, String> {
    if box_w == 0 || box_h == 0 || box_w > MOST_FIT || box_h > MOST_FIT { return Err("no such size".into()); }
    let img = decode(picture)?.into_rgb8();
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 { return Err("an empty picture".into()); }
    let scale = (f64::from(box_w) / f64::from(w)).min(f64::from(box_h) / f64::from(h)).min(1.0);
    let (fw, fh) = (((f64::from(w) * scale).round() as u32).max(1), ((f64::from(h) * scale).round() as u32).max(1));
    let fitted = if (fw, fh) == (w, h) { img } else { resize(&img, fw, fh, None)? };
    Ok(bmp(&fitted))
}

// 24-bit, rows top first: every window engine reads it without decoding work
fn bmp(img: &RgbImage) -> Vec<u8> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let stride = (w * 3).div_ceil(4) * 4;
    let size = 54 + stride * h;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    let pad = stride - w * 3;
    for row in img.as_raw().chunks_exact(w * 3) {
        for px in row.chunks_exact(3) { out.extend_from_slice(&[px[2], px[1], px[0]]); }
        out.extend_from_slice(&[0; 3][..pad]);
    }
    out
}

/// A made-up picture, for tests and the UI walk: a gradient in one shade,
/// with fine grain so it is as much work to decode as a photo.
pub fn sample(width: u32, height: u32, shade: u8) -> Vec<u8> {
    let grain = |x: u32, y: u32| (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663)).wrapping_mul(83_492_791) >> 27;
    let img = RgbImage::from_fn(width, height, |x, y| {
        let g = grain(x, y) as u8;
        image::Rgb([((x * 223 / width.max(1)) as u8).saturating_add(g), ((y * 223 / height.max(1)) as u8).saturating_add(g), shade.saturating_add(g)])
    });
    jpeg(&img, 80).unwrap_or_default()
}
