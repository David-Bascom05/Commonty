//! A photo as a file of another type and size (photos.md, Photo types:
//! Export), for programs, the command and an export. Where its edit allows,
//! all the file holds goes in: colours wider than a screen's, 16 bits.
use crate::{edit, light::Picture, stages, Photo};
use commonty_photos_core::{developed::Look, kept, raw, recipe::Recipe};
use commonty_photos_types::{self as types, Format, Light, Space};

/// What is asked for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Copy {
    pub format: Format,
    /// Its longer side, in pixels; never larger than the photo
    pub side: Option<u32>,
    /// A camera's raw file developed from its sensor's data. Without it, and
    /// without a tool in its edit, it is the picture the camera put inside
    pub developed: bool,
}

/// The formats there are, by the word a program says and a file's name ends in
pub fn format(word: &str) -> Option<(Format, &'static str)> {
    Some(match word {
        "jpeg" | "jpg" => (Format::Jpeg(92), "jpg"),
        "png" => (Format::Png, "png"),
        "tiff" | "tif" => (Format::Tiff, "tif"),
        "avif" => (Format::Avif(80), "avif"),
        "heic" => (Format::Heic(85), "heic"),
        _ => return None,
    })
}

/// The photo, with its edit where there is one, as another file. One that
/// hides something this version cannot draw is refused, as everywhere.
pub fn copy(original: &[u8], recipe: Option<&Recipe>, how: &Copy) -> Result<Vec<u8>, String> {
    // (a raw file without an edit, developed, has its camera's look)
    let none = if how.developed && raw::is_raw(kept::sniff(original)) { Look::Camera.alone() } else { Recipe::default() };
    let recipe = recipe.filter(|r| !r.is_empty()).unwrap_or(&none);
    recipe.check()?;
    if recipe.uncovers() { return Err(edit::NEWER.into()); }
    let (light, space) = if in_light(recipe) { lit(original, recipe, how)? } else {
        // drawn in a screen's numbers
        let p = Picture::of(&edit::drawn(original, recipe, None)?);
        (match how.side { Some(side) => p.small(side), None => p }, Space::Srgb)
    };
    let file = types::write(&Light { width: light.width, height: light.height, pixels: light.px.into_flattened() }, space, how.format)?;
    Ok(if matches!(how.format, Format::Jpeg(_)) { crate::hdr::kept(original, recipe, file, space) } else { file })
}

// Whether all of an edit can be drawn on light: its tools are stages, and it
// only frames the photo. The older adjustments, filters and marks are a
// screen's. A tool drawn in another place than the stages is not known here
fn in_light(r: &Recipe) -> bool {
    let plain = Recipe { turns: r.turns, flip: r.flip, straighten: r.straighten, crop: r.crop, trim: r.trim, tools: r.tools.clone(), ..Recipe::default() };
    *r == plain && r.tools.keys().all(|t| stages::STAGES.iter().any(|s| s.tools.contains(&t.as_str())))
}

fn lit(original: &[u8], recipe: &Recipe, how: &Copy) -> Result<(Picture, Space), String> {
    let camera = raw::is_raw(kept::sniff(original)) && !how.developed && !stages::any(recipe);
    let (photo, missing) = if camera { types::open_inside(original).map(|p| (p, None)) } else { types::open_or_inside(original) }?;
    if let (true, Some(why)) = (how.developed, &missing) { return Err(format!("its raw file can't be developed yet: {why}")); }
    let (whole, space) = (photo.size(), photo.space());
    let (plain, raw) = (recipe.is_empty(), if camera { None } else { crate::taken::of_raw(&photo, missing.is_some(), original) });
    let l = match how.side { Some(side) if plain => photo.fitted(side), _ => photo.light() };
    drop(photo);
    let mut p = Picture { width: l.width, height: l.height, px: l.pixels.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect() };
    if plain { return Ok((p, space)); }
    if stages::any(recipe) { p = Photo::taken(p, whole).raw(raw).light(recipe)?; }
    p = framed(&p, recipe);
    if let Some(side) = how.side { p = p.small(side); }
    Ok((p, space))
}

// `edit::framed` of light: each place asks where it comes from
fn framed(p: &Picture, r: &Recipe) -> Picture {
    let (w, h) = (p.width as usize, p.height as usize);
    let (tw, th) = if r.turns % 2 == 1 { (h, w) } else { (w, h) };
    // of the photo flipped, then turned
    let turned = |x: usize, y: usize| {
        let (x, y) = match r.turns % 4 { 1 => (y, h - 1 - x), 2 => (w - 1 - x, h - 1 - y), 3 => (w - 1 - y, x), _ => (x, y) };
        p.px[y * w + if r.flip { w - 1 - x } else { x }]
    };
    let (fw, fh) = (tw as f32, th as f32);
    let (sin, cos) = r.straighten.to_radians().sin_cos();
    let zoom = cos + sin.abs() * (fw.max(fh) / fw.min(fh));
    let straight = |x: usize, y: usize| {
        if r.straighten == 0.0 { return turned(x, y); }
        let (dx, dy) = ((x as f32 + 0.5 - fw / 2.0) / zoom, (y as f32 + 0.5 - fh / 2.0) / zoom);
        let (sx, sy) = (dx * cos + dy * sin + fw / 2.0 - 0.5, -dx * sin + dy * cos + fh / 2.0 - 0.5);
        let (x0, y0) = (sx.floor(), sy.floor());
        let (fx, fy) = (sx - x0, sy - y0);
        let at = |x: f32, y: f32| turned(x.clamp(0.0, fw - 1.0) as usize, y.clamp(0.0, fh - 1.0) as usize);
        let (a, b, c, d) = (at(x0, y0), at(x0 + 1.0, y0), at(x0, y0 + 1.0), at(x0 + 1.0, y0 + 1.0));
        [0, 1, 2].map(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
    };
    let (left, top, cw, ch) = r.frame(p.width, p.height);
    let mut px = vec![[0f32; 3]; cw as usize * ch as usize];
    crate::light::rows(&mut px, cw as usize, |from, part| {
        for (i, o) in part.iter_mut().enumerate() { *o = straight(left as usize + i % cw as usize, top as usize + from + i / cw as usize); }
    });
    Picture { width: cw, height: ch, px }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::recipe::Rect;
    use image::{Rgb, RgbImage};

    #[test]
    fn light_is_framed_as_a_screens_picture_is() {
        let img = RgbImage::from_fn(60, 40, |x, y| Rgb([(x * 4) as u8, (y * 6) as u8, 90]));
        for turns in 0..4 {
            for (flip, straighten, crop) in [(false, 0.0, None), (true, 0.0, None), (true, 0.0, Some(Rect { x: 0.13, y: 0.3, w: 0.5, h: 0.41 })), (false, 7.0, Some(Rect { x: 0.2, y: 0.1, w: 0.7, h: 0.7 })), (true, -12.0, None)] {
                let r = Recipe { turns, flip, straighten, crop, ..Recipe::default() };
                let (ours, theirs) = (framed(&Picture::of(&img), &r).shown(), edit::framed(img.clone(), &r));
                assert_eq!(ours.dimensions(), theirs.dimensions());
                // (between two places, light and a screen's numbers have another middle)
                let most = ours.as_raw().iter().zip(theirs.as_raw()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                assert!(most <= if straighten == 0.0 { 0 } else { 2 }, "{r:?}: {most}");
            }
        }
    }
}
