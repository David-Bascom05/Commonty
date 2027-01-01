//! A font somebody added as a file. It may be made to harm: it is read here
//! first, bounded, and refused if anything in it does not read.
use rustybuzz::ttf_parser::{name_id, Face, GlyphId, OutlineBuilder};

/// The most bytes a font of a person's own may have
pub const OWN_MOST: usize = 30 << 20;
// what one letter's outline may have: the most drawn ones have a few hundred
const STEPS: usize = 50_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    /// what it calls itself, "Family" or "Family Bold"
    pub name: String,
    pub weights: (u16, u16),
}

#[derive(Default)]
struct Count(usize, bool);
impl Count {
    fn one(&mut self, p: &[f32]) { self.0 += 1; self.1 |= p.iter().any(|v| !v.is_finite() || v.abs() > 1e6); }
}
impl OutlineBuilder for Count {
    fn move_to(&mut self, x: f32, y: f32) { self.one(&[x, y]); }
    fn line_to(&mut self, x: f32, y: f32) { self.one(&[x, y]); }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) { self.one(&[a, b, x, y]); }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) { self.one(&[a, b, c, d, x, y]); }
    fn close(&mut self) {}
}

/// What a font file is, or why it is not taken, in words for a person
pub fn check(b: &[u8]) -> Result<Own, String> {
    if b.len() > OWN_MOST { return Err("this font is larger than 30 MB".into()); }
    if b.starts_with(b"wOF") { return Err("this is a font for web pages; add its .ttf or .otf file".into()); }
    if b.starts_with(b"ttcf") { return Err("this file holds several fonts; add one .ttf or .otf file".into()); }
    let bad = || "this font cannot be read".to_string();
    let f = Face::parse(b, 0).map_err(|_| bad())?;
    if !(16..=16384).contains(&f.units_per_em()) || f.ascender() <= f.descender() { return Err(bad()); }
    rustybuzz::Face::from_slice(b, 0).ok_or_else(bad)?;
    // every letter's outline, once
    let mut drawn = 0;
    for g in 0..f.number_of_glyphs() {
        let mut c = Count::default();
        if f.outline_glyph(GlyphId(g), &mut c).is_some() { drawn += 1; }
        if c.0 > STEPS || c.1 { return Err(bad()); }
    }
    if drawn == 0 { return Err("this font has no letters that can be drawn".into()); }
    let say = |id: u16| f.names().into_iter().filter(|n| n.name_id == id && n.is_unicode()).find_map(|n| n.to_string());
    let clean = |s: String| s.chars().filter(|c| !c.is_control() && !"/\\<>:\"|?*".contains(*c)).take(60).collect::<String>().trim().trim_matches('.').to_string();
    let family = clean(say(name_id::TYPOGRAPHIC_FAMILY).or_else(|| say(name_id::FAMILY)).unwrap_or_default());
    let style = clean(say(name_id::TYPOGRAPHIC_SUBFAMILY).or_else(|| say(name_id::SUBFAMILY)).unwrap_or_default());
    let name = match (family.is_empty(), style.as_str()) { (true, _) => "Font".into(), (_, "" | "Regular") => family, _ => format!("{family} {style}") };
    let heavy = f.variation_axes().into_iter().find(|a| a.tag.to_bytes() == *b"wght").map(|a| (a.min_value.clamp(1.0, 1000.0) as u16, a.max_value.clamp(1.0, 1000.0) as u16));
    let one = f.weight().to_number().clamp(1, 1000);
    Ok(Own { name, weights: heavy.filter(|w| w.0 <= w.1).unwrap_or((one, one)) })
}
