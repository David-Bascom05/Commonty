//! A glyph's outline, as drawing commands in thousandths of the size's unit square (the font's units over its
//! units per em): the rasteriser flattens them where it knows the scale.
use crate::font::{Face, Font, Glyph};
use ttf_parser::OutlineBuilder;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Move(f64, f64),
    Line(f64, f64),
    Quad(f64, f64, f64, f64),
    Cubic(f64, f64, f64, f64, f64, f64),
    Close,
}

struct B {
    cmds: Vec<Cmd>,
    k: f64,
}

impl OutlineBuilder for B {
    fn move_to(&mut self, x: f32, y: f32) { self.cmds.push(Cmd::Move(x as f64 * self.k, y as f64 * self.k)) }
    fn line_to(&mut self, x: f32, y: f32) { self.cmds.push(Cmd::Line(x as f64 * self.k, y as f64 * self.k)) }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) { self.cmds.push(Cmd::Quad(x1 as f64 * self.k, y1 as f64 * self.k, x as f64 * self.k, y as f64 * self.k)) }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let k = self.k;
        self.cmds.push(Cmd::Cubic(x1 as f64 * k, y1 as f64 * k, x2 as f64 * k, y2 as f64 * k, x as f64 * k, y as f64 * k))
    }
    fn close(&mut self) { self.cmds.push(Cmd::Close) }
}

/// A font program opened, a stand-in at its weight
pub(crate) fn open(data: &[u8], style: crate::font::Style) -> Option<ttf_parser::Face<'_>> {
    let mut face = ttf_parser::Face::parse(data, 0).ok()?;
    if style.bold && face.is_variable() {
        let _ = face.set_variation(ttf_parser::Tag::from_bytes(b"wght"), 700.0);
    }
    Some(face)
}

/// A simple embedded TrueType font's glyph for a code when its text has no Unicode entry (9.6.6.4): the
/// Macintosh table by the code itself, the symbolic table by the code in the private area, then the glyph's
/// name in the `post` table, then any table by the code
fn by_code(face: &ttf_parser::Face, font: &Font, code: u32) -> Option<ttf_parser::GlyphId> {
    use ttf_parser::PlatformId;
    let subs: Vec<ttf_parser::cmap::Subtable> = face.tables().cmap.map(|c| c.subtables.into_iter().collect()).unwrap_or_default();
    let in_table = |plat: PlatformId, enc: Option<u16>, cp: u32| subs.iter().filter(|s| s.platform_id == plat && enc.is_none_or(|e| s.encoding_id == e)).find_map(|s| s.glyph_index(cp)).filter(|g| g.0 != 0);
    in_table(PlatformId::Macintosh, Some(0), code)
        .or_else(|| in_table(PlatformId::Windows, Some(0), 0xF000u32.saturating_add(code)))
        .or_else(|| in_table(PlatformId::Windows, Some(0), code))
        .or_else(|| font.glyph_name(code as u8).and_then(|n| face.glyph_index_by_name(&n)))
        .or_else(|| subs.iter().find_map(|s| s.glyph_index(code)).filter(|g| g.0 != 0))
}

/// The outline of a glyph of `font`, or none (no such glyph, a space, a font with no stand-in)
pub fn outline(font: &Font, g: &Glyph) -> Option<Vec<Cmd>> {
    if let Face::Type1(t) = &font.face {
        // by the glyph's name; a code the program has no name for falls to the character's standard one
        let name = font.glyph_name(g.code as u8).filter(|n| t.has(n)).or_else(|| g.text.chars().next().and_then(crate::encoding::glyph_name).map(String::from))?;
        return t.outline(&name);
    }
    let data: &[u8] = match &font.face {
        Face::Embedded(d) => d.as_slice(),
        Face::Stand(d, _) => d,
        Face::Nothing | Face::Type1(_) => return None,
    };
    let style = match &font.face { Face::Stand(_, s) => *s, _ => crate::font::Style::default() };
    let face = open(data, style)?;
    let gid = match &font.face {
        Face::Embedded(_) if font.cid_gid.is_some() => ttf_parser::GlyphId(font.cid_gid.as_ref().and_then(|m| m.get(g.code as usize)).copied().unwrap_or(0)),
        Face::Embedded(_) if font.gid_is_code => ttf_parser::GlyphId(g.code.min(u16::MAX as u32) as u16),
        Face::Embedded(_) if font.cff_names && !font.composite => font.glyph_name(g.code as u8).and_then(|n| face.glyph_index_by_name(&n))?,
        _ => {
            let by_unicode = g.text.chars().next().and_then(|ch| face.glyph_index(ch));
            match by_unicode {
                Some(id) => id,
                None if matches!(&font.face, Face::Embedded(_)) && !font.composite => by_code(&face, font, g.code)?,
                None => {
                    // a stand-in has Unicode only; a symbolic one keeps its glyphs in the private area
                    let c = g.code;
                    [0xF000u32, 0].iter().find_map(|base| char::from_u32(base.saturating_add(c)).and_then(|ch| face.glyph_index(ch)))?
                }
            }
        }
    };
    let mut b = B { cmds: vec![], k: 1.0 / face.units_per_em() as f64 };
    face.outline_glyph(gid, &mut b)?;
    if style.oblique {
        // a slant of 12 degrees
        for c in &mut b.cmds {
            match c {
                Cmd::Move(x, y) | Cmd::Line(x, y) => *x += *y * 0.2126,
                Cmd::Quad(x1, y1, x, y) => { *x1 += *y1 * 0.2126; *x += *y * 0.2126 }
                Cmd::Cubic(x1, y1, x2, y2, x, y) => { *x1 += *y1 * 0.2126; *x2 += *y2 * 0.2126; *x += *y * 0.2126 }
                Cmd::Close => {}
            }
        }
    }
    Some(b.cmds)
}
