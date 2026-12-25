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

/// The outline of a glyph of `font`, or none (no such glyph, a space, a font with no stand-in)
pub fn outline(font: &Font, g: &Glyph) -> Option<Vec<Cmd>> {
    if let Face::Type1(t) = &font.face {
        // by the glyph's name; a code the program has no name for falls to the character's standard one
        let name = font.glyph_name(g.code as u8).filter(|n| t.has(n)).or_else(|| g.text.chars().next().and_then(crate::encoding::glyph_name).map(String::from))?;
        return t.outline(&name);
    }
    let data: &[u8] = match &font.face {
        Face::Embedded(d) => d.as_slice(),
        Face::Stand(d) => d,
        Face::Nothing | Face::Type1(_) => return None,
    };
    let face = ttf_parser::Face::parse(data, 0).ok()?;
    let gid = match &font.face {
        Face::Embedded(_) if font.cid_gid.is_some() => ttf_parser::GlyphId(font.cid_gid.as_ref().and_then(|m| m.get(g.code as usize)).copied().unwrap_or(0)),
        Face::Embedded(_) if font.gid_is_code => ttf_parser::GlyphId(g.code.min(u16::MAX as u32) as u16),
        Face::Embedded(_) if font.cff_names && !font.composite => font.glyph_name(g.code as u8).and_then(|n| face.glyph_index_by_name(&n))?,
        _ => {
            let ch = g.text.chars().next()?;
            face.glyph_index(ch).or_else(|| {
                // a symbolic TrueType font keeps its glyphs in the private area
                let c = g.code;
                [0xF000u32, 0].iter().find_map(|base| char::from_u32(base.saturating_add(c)).and_then(|ch| face.glyph_index(ch)))
            })?
        }
    };
    let mut b = B { cmds: vec![], k: 1.0 / face.units_per_em() as f64 };
    face.outline_glyph(gid, &mut b)?;
    Some(b.cmds)
}
