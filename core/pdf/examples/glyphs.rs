//! A test tool: for the font object N of a PDF, which codes 0..=255 have an outline
use commonty_pdf::{font::Font, glyph::outline, Cancel, Document, Limits, ObjId};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let d = Document::open(std::fs::read(&a[1]).unwrap(), Limits::default(), &Cancel::new()).unwrap();
    let n: u32 = a[2].parse().unwrap();
    let o = d.get(ObjId { num: n, gen: 0 }).unwrap();
    let f = Font::load(&d, o.as_dict().unwrap(), &Cancel::new());
    println!("face={:?} cff_names={} composite={}", std::mem::discriminant(&f.face), f.cff_names, f.composite);
    let mut have = vec![];
    for c in 0u8..=255 {
        let g = &f.glyphs(&[c])[0];
        if outline(&f, g).is_some() { have.push(c); }
    }
    println!("{} codes with outlines: {:?}", have.len(), &have[..have.len().min(40)]);
    println!("name(40)={:?} name(50)={:?} width(50)={}", f.glyph_name(40), f.glyph_name(50), f.glyphs(&[50])[0].width);
}
