//! Renditions made on the device at upload (photos.md, Browsing): the grid's
//! square tile at 1x and 2x and the screen's picture, each the real image at
//! the size it is shown, turned upright by its EXIF orientation. Raw files
//! use their camera's embedded preview. Decoding (commonty-photos-types) and
//! resizing use SIMD (image's JPEG decoder, fast_image_resize); JPEG out with jpeg-encoder.
use commonty_photos_core::{kept::{self, Kind}, pack::Size, raw};
use fast_image_resize::{images::{Image, ImageRef}, PixelType, ResizeOptions, Resizer};
use image::DynamicImage;

pub mod adjust;
pub mod masks;
pub mod ask;
mod copy;
mod crop;
mod deep;
mod edit;
mod background;
mod filters;
mod hdr;
mod looked;
mod over;
mod remove;
mod seen;
mod sharper;
pub mod gif;
pub mod light;
pub mod lines;
pub mod matching;
pub mod portrait;
mod cutout;
pub mod put;
pub mod show;
pub use cutout::{sticker, MOST_SIDE as MOST_STICKER};
pub mod stages;
mod taken;
mod text;
pub mod warp;
pub use copy::{copy, copy_with, format, Copy};
pub use deep::Deep;
pub use background::{cutout, stays};
pub use edit::{drawn, drawn_on, drawn_with, edited, edited_of, edited_with, source};
pub use filters::looks_sheet;
pub use image::RgbImage;
pub use looked::Looked;
pub use remove::{marked, shadow_of, worked_on, WORKED_ON};
pub use seen::seen;
pub use stages::Photo;
pub use taken::taken;
pub use text::{layer, Layer};

/// Words painted on a picture as an export paints a text mark (`edited`)
pub fn paint_words(img: &mut image::RgbImage, text: &str, x: f32, y: f32, px: f32, col: [f32; 3]) -> Result<(), String> {
    text::fill(img, text, x, y, px, col, 1.0)
}

pub struct Renditions {
    pub grid: Vec<u8>,
    pub grid2x: Vec<u8>,
    pub screen: Vec<u8>,
    // the screen's picture at half, 1280 pixels on the long side
    pub half: Vec<u8>,
    // the upright picture's size, as shot (or as its preview, for raw)
    pub width: u32,
    pub height: u32,
}

// a file's pixels as it holds them, not turned, in sRGB: its colour profile is
// read, and what is drawn from here on needs none
fn decode(bytes: &[u8]) -> Result<DynamicImage, String> {
    let photo = commonty_photos_types::open(bytes)?.turned(1);
    let (w, h) = photo.size();
    RgbImage::from_raw(w, h, photo.srgb()).map(DynamicImage::ImageRgb8).ok_or_else(|| "a picture".to_string())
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
/// device can draw (a video): the caller keeps the original anyway.
/// A raw file's are made from its largest preview (`raw::preview`).
pub fn make(original: &[u8]) -> Result<Renditions, String> {
    let kind = kept::sniff(original);
    match kind {
        // upright as they are opened
        Kind::Jpeg | Kind::Png | Kind::Webp | Kind::Gif | Kind::Tiff | Kind::Jxl | Kind::Avif | Kind::Heic => {
            let photo = commonty_photos_types::open(original)?;
            let (made, gain) = (renditions(taken::screens(&photo)?)?, hdr::of(original, &photo));
            // only what an open photo shows: the grid stays as bright as the page
            Ok(Renditions { screen: hdr::beside(gain.as_ref(), made.screen), half: hdr::beside(gain.as_ref(), made.half), ..made })
        }
        k if raw::is_raw(k) => {
            let p = raw::preview(original).ok_or("a raw file without a preview")?;
            picture(p, raw::details(original, Some(p)).orientation.unwrap_or(1))
        }
        _ => Err("not a picture this device draws".into()),
    }
}

/// The renditions of a picture turned upright by `orientation` (EXIF's, 1
/// to 8): a raw file's preview, read on its own (`raw::previews`), with
/// the raw's orientation.
pub fn picture(source: &[u8], orientation: u16) -> Result<Renditions, String> {
    renditions(upright(decode(source)?, orientation).into_rgb8())
}

fn renditions(img: RgbImage) -> Result<Renditions, String> {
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
    let half = Size::Half.pixels();
    let half = if screen.width().max(screen.height()) > half {
        let (w2, h2) = if screen.width() >= screen.height() { (half, (u64::from(screen.height()) * u64::from(half) / u64::from(screen.width())).max(1) as u32) } else { ((u64::from(screen.width()) * u64::from(half) / u64::from(screen.height())).max(1) as u32, half) };
        jpeg(&resize(&screen, w2, h2, None)?, 85)?
    } else { jpeg(&screen, 85)? };
    Ok(Renditions { grid: jpeg(&grid, 80)?, grid2x: jpeg(&grid2x, 80)?, screen: jpeg(&screen, 85)?, half, width: w, height: h })
}

/// The most a fitted picture may be on either side (a 4K screen at 2x is
/// under it); larger asks are refused, not made.
pub const MOST_FIT: u32 = 8192;

/// A picture fitted inside `box_w` x `box_h` device pixels (never made
/// larger): what opening a photo draws, one for one. Made from the screen
/// rendition on the device, off the window's thread, as a small JPEG of high
/// quality so the window receives and decodes it in a few milliseconds
/// (photos.md, Browsing).
pub fn fit(picture: &[u8], box_w: u32, box_h: u32) -> Result<Vec<u8>, String> {
    if box_w == 0 || box_h == 0 || box_w > MOST_FIT || box_h > MOST_FIT { return Err("no such size".into()); }
    let img = decode(picture)?.into_rgb8();
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 { return Err("an empty picture".into()); }
    let scale = (f64::from(box_w) / f64::from(w)).min(f64::from(box_h) / f64::from(h)).min(1.0);
    let (fw, fh) = (((f64::from(w) * scale).round() as u32).max(1), ((f64::from(h) * scale).round() as u32).max(1));
    let fitted = if (fw, fh) == (w, h) { img } else { resize(&img, fw, fh, None)? };
    Ok(commonty_photos_types::carried(picture, jpeg(&fitted, 92)?))
}

/// A side of one picture on a `sheet`, in pixels.
pub const SHEET_CELL: u32 = 96;
/// Pictures side by side on a `sheet`.
pub const SHEET_ACROSS: u32 = 8;
/// The most pictures on one `sheet`.
pub const SHEET_MOST: usize = 160;

/// Small square tiles as one JPEG, `SHEET_ACROSS` to a row in the order
/// given: a whole screen of the grid in one read and one decode, while the
/// scroll bar is dragged (photos.md, Browsing). One that is missing or
/// cannot be read leaves its place grey.
pub fn sheet(tiles: &[Option<Vec<u8>>]) -> Result<Vec<u8>, String> {
    if tiles.is_empty() || tiles.len() > SHEET_MOST { return Err("no such sheet".into()); }
    let small = |t: &Option<Vec<u8>>| resize(&decode(t.as_ref()?).ok()?.into_rgb8(), SHEET_CELL, SHEET_CELL, None).ok();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4);
    let cells: Vec<Option<RgbImage>> = std::thread::scope(|s| {
        let parts: Vec<_> = tiles.chunks(tiles.len().div_ceil(threads)).map(|c| (c.len(), s.spawn(move || c.iter().map(small).collect::<Vec<_>>()))).collect();
        parts.into_iter().flat_map(|(n, p)| p.join().unwrap_or_else(|_| vec![None; n])).collect()
    });
    let across = (tiles.len() as u32).min(SHEET_ACROSS);
    let mut out = RgbImage::from_pixel(across * SHEET_CELL, (tiles.len() as u32).div_ceil(SHEET_ACROSS) * SHEET_CELL, image::Rgb([225, 228, 226]));
    for (i, cell) in cells.iter().enumerate() {
        let i = i as u32;
        if let Some(c) = cell { image::imageops::replace(&mut out, c, i64::from(i % SHEET_ACROSS * SHEET_CELL), i64::from(i / SHEET_ACROSS * SHEET_CELL)); }
    }
    jpeg(&out, 80)
}

/// Colours to a side of a `glance`.
pub const GLANCE_SIDE: u32 = 4;
/// A picture in grey, its longer side `long` at the most: what the sums of
/// `commonty_photos_core::alike` are made on.
pub fn grey(picture: &[u8], long: u32) -> Result<commonty_photos_core::alike::Grey, String> {
    let img = decode(picture)?.into_luma8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    Ok(commonty_photos_core::alike::Grey::new(w, h, img.into_raw()).ok_or("an empty picture")?.smaller(long as usize))
}

/// What is kept of a tile to tell its photo from others (similar.rs).
pub fn look(tile: &[u8]) -> Option<commonty_photos_core::similar::Look> {
    let img = decode(tile).ok()?.into_rgb8();
    (img.width() == img.height()).then(|| commonty_photos_core::similar::Look::of(img.width() as usize, img.as_raw()))?
}

/// A glance: `GLANCE_SIDE` by `GLANCE_SIDE` colours, red, green and blue.
pub type Glance = [u8; (GLANCE_SIDE * GLANCE_SIDE * 3) as usize];

/// A tile in 16 colours: what stands in its place the moment it is on
/// screen, until its picture is there (photos.md, Browsing). None for one
/// that cannot be read.
pub fn glance(tile: &[u8]) -> Option<Glance> {
    let small = resize(&decode(tile).ok()?.into_rgb8(), GLANCE_SIDE, GLANCE_SIDE, None).ok()?;
    small.into_raw().try_into().ok()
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
