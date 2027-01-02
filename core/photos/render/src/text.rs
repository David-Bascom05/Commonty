//! Words on an edited photo, drawn as the editor's canvas draws them
//! (photos.md, Editing): `700 <size>px "Public Sans"` filled at its point,
//! the point on the left end of the baseline. The font is the one the app's
//! pages use (app/web/fonts/PublicSans.woff2, unpacked to TrueType with
//! `fonttools ttLib.woff2 decompress`, pinned by its hash in the tests): a
//! variable font, at weight 700 as the page asks. Shaped by HarfBuzz's rules
//! (rustybuzz: kerning and ligatures as the window's engine makes them) and
//! filled by ab_glyph.
use ab_glyph::{point, Font, FontRef, GlyphId, PxScale, VariableFont};
use image::RgbImage;

pub(crate) const FONT: &[u8] = include_bytes!("../fonts/PublicSans.ttf");
const WEIGHT: f32 = 700.0;

/// Fill `text` in `col` (0..255 each), `px` pixels to the em, its baseline
/// starting at (`x`, `y`). A character the font lacks is left out (the
/// window would take it from another font). `alpha`: how solid, 0 to 1.
pub(crate) fn fill(img: &mut RgbImage, text: &str, x: f32, y: f32, px: f32, col: [f32; 3], alpha: f32) -> Result<(), String> {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    if alpha < 1.0 {
        // seen through as one: letters that touch are no darker there
        let l = layer(text, x, y, px)?;
        for (i, c) in l.cover.iter().enumerate() {
            let (px, py) = (l.left + i as i64 % l.width as i64, l.top + i as i64 / l.width as i64);
            if px < 0 || py < 0 || px >= iw || py >= ih { continue; }
            let c = *c as f32 / 255.0 * alpha;
            for (v, k) in img.get_pixel_mut(px as u32, py as u32).0.iter_mut().zip(col) { *v = (*v as f32 * (1.0 - c) + k * c).round().clamp(0.0, 255.0) as u8; }
        }
        return Ok(());
    }
    cover(text, x, y, px, |px, py, c| {
        if px < 0 || py < 0 || px >= iw || py >= ih {
            return;
        }
        let p = img.get_pixel_mut(px as u32, py as u32);
        for (v, k) in p.0.iter_mut().zip(col) {
            *v = (*v as f32 * (1.0 - c) + k * c).round().clamp(0.0, 255.0) as u8;
        }
    })
}

/// The words alone, as `fill` draws them on a picture, for the editor to lay
/// over its canvas: how much of each pixel they cover (0..255) in the
/// smallest box that holds them, the box's top left in the picture's pixels
pub struct Layer {
    pub left: i64,
    pub top: i64,
    pub width: u32,
    pub height: u32,
    pub cover: Vec<u8>,
}

pub fn layer(text: &str, x: f32, y: f32, px: f32) -> Result<Layer, String> {
    let mut dots = Vec::new();
    cover(text, x, y, px, |px, py, c| dots.push((px, py, c)))?;
    let (Some(left), Some(top)) = (dots.iter().map(|d| d.0).min(), dots.iter().map(|d| d.1).min()) else {
        return Ok(Layer { left: 0, top: 0, width: 0, height: 0, cover: Vec::new() });
    };
    let width = dots.iter().map(|d| d.0).max().unwrap_or(left) - left + 1;
    let height = dots.iter().map(|d| d.1).max().unwrap_or(top) - top + 1;
    // glyphs that overlap cover as `fill` paints them, one over the other
    let mut a = vec![0f32; (width * height) as usize];
    for (px, py, c) in dots {
        let i = ((py - top) * width + (px - left)) as usize;
        a[i] = 1.0 - (1.0 - a[i]) * (1.0 - c);
    }
    let cover = a.iter().map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8).collect();
    Ok(Layer { left, top, width: width as u32, height: height as u32, cover })
}

// each pixel the words cover and by how much (0..1], glyph after glyph
fn cover(text: &str, x: f32, y: f32, px: f32, mut dot: impl FnMut(i64, i64, f32)) -> Result<(), String> {
    let mut face = rustybuzz::Face::from_slice(FONT, 0).ok_or("the font does not read")?;
    face.set_variations(&[rustybuzz::Variation { tag: rustybuzz::ttf_parser::Tag::from_bytes(b"wght"), value: WEIGHT }]);
    let mut font = FontRef::try_from_slice(FONT).map_err(|e| e.to_string())?;
    font.set_variation(b"wght", WEIGHT);
    let upem = font.units_per_em().ok_or("the font has no em")?;
    // ab_glyph scales by the font's height (ascent - descent), CSS by its em
    let scale = PxScale::from(px * font.height_unscaled() / upem);
    let per_unit = px / upem;
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    let shaped = rustybuzz::shape(&face, &[], buffer);
    // as the window's engine sets them (measured against its canvas, the
    // walk's PhotoEditText): the baseline on a whole pixel, each glyph's own
    // advance in whole pixels, the font's kerning added as it is
    let y = y.round();
    let mut pen = x;
    for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        let at = point(pen + pos.x_offset as f32 * per_unit, y - pos.y_offset as f32 * per_unit);
        let own = face.glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(u16::try_from(info.glyph_id).unwrap_or(0))).unwrap_or(0) as f32 * per_unit;
        pen += own.round() + (pos.x_advance as f32 * per_unit - own);
        let id = u16::try_from(info.glyph_id).map_err(|_| "a glyph beyond the font")?;
        if id == 0 {
            continue;
        }
        let Some(outline) = font.outline_glyph(GlyphId(id).with_scale_and_position(scale, at)) else { continue };
        let b = outline.px_bounds();
        outline.draw(|gx, gy, c| {
            if c > 0.0 {
                dot(b.min.x as i64 + gx as i64, b.min.y as i64 + gy as i64, c.min(1.0));
            }
        });
    }
    Ok(())
}
