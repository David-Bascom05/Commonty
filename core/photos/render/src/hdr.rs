//! The brighter part of a photo (Ultra HDR), through an edit (photos.md, Pixel
//! phones). The edit is drawn twice at that part's own small size, on the
//! photo and on the photo with it; what then differs is the edited photo's.
//! So it follows every tool, those that come later too, and nothing here
//! knows them.
//!
//! Threat: a face is blurred or covered, and the small picture beside the
//! photo still shows it. It is framed and marked by the same code as the photo
//! (`edit::framed`, `edit::marked`): a blur averages it, and under a mark it
//! says nothing.
use crate::{edit, light::Picture, Photo};
use commonty_photos_core::recipe::Recipe;
use commonty_photos_types::{Gain, Light, Space};
use image::{imageops, Rgb, RgbImage};

// a phone's is 1,008 wide; a larger one shows no more on a screen
const SIDE: u32 = 2048;

// of a screen's picture: a quarter of it on each side, as phones make them
const SHOWN: u32 = 640;

/// A picture to be shown with the photo's brighter part beside it, which a
/// window draws where it and its screen can (photos-types.md, HDR on a screen)
pub(crate) fn beside(gain: Option<&Gain>, picture: Vec<u8>) -> Vec<u8> {
    let Some(g) = gain else { return picture };
    g.small(SHOWN).beside(&picture).unwrap_or(picture)
}

/// Only what an open photo shows has it: the grid stays as bright as the page
pub(crate) fn shown(made: crate::Renditions, gain: Option<&Gain>) -> crate::Renditions {
    crate::Renditions { screen: beside(gain, made.screen), half: beside(gain, made.half), ..made }
}

/// The brighter part of a photo's file: what is beside it, or in it
pub(crate) fn of(original: &[u8], opened: &commonty_photos_types::Photo) -> Option<Gain> {
    use commonty_photos_core::kept::{sniff, Kind};
    let own = commonty_photos_types::gain(original);
    if own.is_some() || sniff(original) == Kind::Jpeg || opened.is_screens() { return own; }
    Gain::of(&opened.fitted(SHOWN))
}

/// The same as it is once the photo is edited, as its export has it
pub(crate) fn edited(original: &[u8], recipe: &Recipe) -> Option<Gain> {
    through(original, recipe, &commonty_photos_types::gain(original)?, Space::Srgb).ok()
}

/// The edited photo's file, whose colours are `space`'s, with its brighter part, where the original has one.
/// One that cannot be read or drawn is left out: the photo is the same
/// photo without.
pub(crate) fn kept(original: &[u8], recipe: &Recipe, edited: Vec<u8>, space: Space) -> Vec<u8> {
    let Some(gain) = commonty_photos_types::gain(original) else { return edited };
    through(original, recipe, &gain, space).and_then(|g| g.beside(&edited)).unwrap_or_else(|e| {
        eprintln!("photos: an edit without its HDR part: {e}");
        edited
    })
}

fn through(original: &[u8], recipe: &Recipe, gain: &Gain, space: Space) -> Result<Gain, String> {
    let photo = commonty_photos_types::open(original)?;
    let whole = photo.size();
    let plain = photo.fitted(gain.width.max(gain.height).min(SIDE));
    drop(photo);
    let bright = gain.lit(&plain);
    let drawn = |l: Light| {
        let p = Photo::taken(Picture { width: l.width, height: l.height, px: l.pixels.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect() }, whole).light(recipe)?;
        Ok::<_, String>(Light { width: p.width, height: p.height, pixels: p.px.into_flattened() })
    };
    let gain = gain.between(&drawn(plain)?, &drawn(bright)?, space);
    marked(&gain, recipe, whole)
}

// framed and marked as the photo is, as a picture of its levels; `whole` is
// the photo's size before
fn marked(gain: &Gain, recipe: &Recipe, whole: (u32, u32)) -> Result<Gain, String> {
    let all = || gain.stops.iter().flatten().copied();
    let (min, max) = (all().fold(0f32, f32::min), all().fold(0f32, f32::max));
    let span = (max - min).max(0.01);
    let levels = RgbImage::from_raw(gain.width, gain.height, all().map(|v| ((v - min) / span * 255.0 + 0.5) as u8).collect()).ok_or("a picture")?;
    let mut framed = if recipe.crop.is_some() || recipe.straighten != 0.0 {
        // at the photo's own size: cut at one of its small places, it would lie
        // some of the photo's pixels beside what it makes bright
        let large = edit::framed(imageops::resize(&levels, whole.0, whole.1, imageops::FilterType::Triangle), recipe);
        let to = |n: u32, of: u32, small: u32| (u64::from(n) * u64::from(small) / u64::from(of.max(1))).max(1) as u32;
        let (side, small) = (whole.0.max(whole.1), gain.width.max(gain.height));
        imageops::resize(&large, to(large.width(), side, small), to(large.height(), side, small), imageops::FilterType::Triangle)
    } else {
        edit::framed(levels, recipe)
    };
    if !recipe.markup.is_empty() {
        // what the marks leave of black and of white says how much of each
        // place they cover, and what they add
        let flat = |v: u8| { let mut img = RgbImage::from_pixel(framed.width(), framed.height(), Rgb([v; 3])); edit::marked(&mut img, recipe).map(|()| img) };
        let (black, white) = (flat(0)?, flat(255)?);
        edit::marked(&mut framed, recipe)?;
        let none = -min / span * 255.0;
        for ((p, b), w) in framed.pixels_mut().zip(black.pixels()).zip(white.pixels()) {
            for i in 0..3 {
                let covered = 255.0 - (f32::from(w.0[i]) - f32::from(b.0[i])).max(0.0);
                p.0[i] = (f32::from(p.0[i]) - f32::from(b.0[i]) + none * covered / 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
    }
    let stops = framed.pixels().map(|p| p.0.map(|v| f32::from(v) / 255.0 * span + min)).collect();
    Ok(gain.with(framed.width(), framed.height(), stops))
}
