//! An edit's original, opened with all that is in its file (photos-types): a
//! camera's raw file developed, more than eight bits, colours wider than a
//! screen's. What the stages are given is its light, and not the screen's
//! picture of it.
use crate::{hdr, light::Picture, raw_look::{parts, Raw}, Photo, Renditions};
use commonty_photos_core::{developed::Look, kept, raw};
use commonty_photos_types::{open_or_inside, Gain, Light};
use image::RgbImage;

/// The photo, for its edit to be drawn: whole, or `side` on its longer side,
/// as the editor shows it. A raw file that cannot be developed here is the
/// picture its camera put in it.
pub fn taken(original: &[u8], side: Option<u32>) -> Result<Photo, String> {
    let (photo, missing) = open_or_inside(original)?;
    let raw = of_raw(&photo, missing.is_some(), original);
    let whole = photo.size();
    // a screen's own numbers are a picture already, and every one stays as it is
    if side.is_none() && photo.is_screens() { return Ok(Photo::of(&screens(&photo)?, whole)); }
    let Light { width, height, pixels } = match side { Some(side) => photo.fitted(side), None => photo.light() };
    drop(photo);
    Ok(Photo::taken(Picture { width, height, px: pixels.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect() }, whole).raw(raw))
}

// what is known of its developing, if it is a raw file that was developed
pub(crate) fn of_raw(photo: &commonty_photos_types::Photo, missing: bool, original: &[u8]) -> Option<Raw> {
    (!missing && raw::is_raw(kept::sniff(original))).then(|| Raw { camera: photo.camera().and_then(|c| parts(c.to_vec())) })
}

/// The pictures kept of a raw file, as it is developed for the editor
/// (`taken`), with this look. None of one that could not be: its camera's are
/// kept.
pub fn developed(photo: &Photo, look: Look) -> Option<Result<Renditions, String>> {
    photo.is_developed().then(|| {
        let p = photo.light(&look.alone())?;
        let gain = Gain::of(&Light { width: p.width, height: p.height, pixels: p.px.iter().flatten().copied().collect() });
        let (width, height) = photo.whole();
        Ok(Renditions { width, height, ..hdr::shown(crate::renditions(p.shown())?, gain.as_ref()) })
    })
}

/// Upright and as a screen shows it, of a file that is so once it is opened
pub(crate) fn opened(original: &[u8]) -> Result<RgbImage, String> { screens(&commonty_photos_types::open(original)?) }

pub(crate) fn screens(photo: &commonty_photos_types::Photo) -> Result<RgbImage, String> {
    let (w, h) = photo.size();
    RgbImage::from_raw(w, h, photo.srgb()).ok_or_else(|| "a picture".into())
}

/// The same of every file, whether it holds more than that, and what
/// of it is brighter than white: a raw file
/// shows its camera's picture, and is developed for an edit
pub(crate) fn seen(original: &[u8]) -> Result<(RgbImage, bool, Option<Gain>), String> {
    if raw::is_raw(kept::sniff(original)) { return Ok((crate::edit::source(original)?, true, None)); }
    let photo = commonty_photos_types::open(original)?;
    Ok((screens(&photo)?, !photo.is_screens(), crate::hdr::of(original, &photo)))
}
