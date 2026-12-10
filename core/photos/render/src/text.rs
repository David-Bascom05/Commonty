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
/// window would take it from another font).
pub(crate) fn fill(img: &mut RgbImage, text: &str, x: f32, y: f32, px: f32, col: [f32; 3]) -> Result<(), String> {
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
    let (iw, ih) = (img.width() as i64, img.height() as i64);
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
        outline.draw(|gx, gy, cover| {
            let (px, py) = (b.min.x as i64 + gx as i64, b.min.y as i64 + gy as i64);
            if px < 0 || py < 0 || px >= iw || py >= ih || cover <= 0.0 {
                return;
            }
            let c = cover.min(1.0);
            let p = img.get_pixel_mut(px as u32, py as u32);
            for (v, k) in p.0.iter_mut().zip(col) {
                *v = (*v as f32 * (1.0 - c) + k * c).round().clamp(0.0, 255.0) as u8;
            }
        });
    }
    Ok(())
}
