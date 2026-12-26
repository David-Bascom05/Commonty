//! A font as text needs it: which character each code is, and how far each code advances (9.6, 9.7). Drawing the
//! glyphs is another matter (the outlines come with the rasteriser).
use crate::cancel::Cancel;
use crate::cmap::CMap;
use crate::document::Document;
use crate::encoding::{base_named, decode, glyph_unicode, Base};
use crate::object::{Dict, Object};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// One code of a shown string
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub code: u32,
    /// what it reads as ("" when nothing says)
    pub text: String,
    /// its advance, in thousandths of the text size
    pub width: f64,
    /// a single-byte code 32: word spacing applies to it
    pub space: bool,
}

/// How a stand-in is made to look like the bold or slanted font a PDF names, when the library has no cut of
/// its own (the one variable font has a weight axis; a slant is a shear of its outlines)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub oblique: bool,
}

/// Where a font's outlines come from
#[derive(Clone, Debug)]
pub enum Face {
    /// the file's own TrueType or OpenType program
    Embedded(Arc<Vec<u8>>),
    /// one of the library's fonts, standing in for a font the file does not carry
    Stand(&'static [u8], Style),
    /// a Type 1 program (FontFile), its charstrings run by `type1.rs`
    Type1(Arc<crate::type1::Type1>),
    /// a font with no stand-in (Symbol, Zapf Dingbats): its place is left empty
    Nothing,
}

/// A Type 3 font: each glyph is a small content stream
#[derive(Clone, Debug)]
pub struct Type3 {
    /// glyph space to text space
    pub matrix: [f64; 6],
    /// glyph name to its content stream
    pub procs: Dict,
    pub resources: Option<Dict>,
}

#[derive(Clone, Debug)]
pub struct Font {
    pub type3: Option<Type3>,
    pub face: Face,
    /// the glyph is the code itself (a composite font with an identity map)
    pub gid_is_code: bool,
    /// a bare CFF program: its glyphs are found by name
    pub cff_names: bool,
    /// a composite font's map from code (CID) to glyph, when the program is not indexed by CID itself
    pub cid_gid: Option<Vec<u16>>,
    /// glyph names the encoding's `/Differences` gave
    names: Vec<Option<String>>,
    /// the PDF names a base encoding itself (else a Type 1 program's own encoding is the base)
    explicit_base: bool,
    pub base_font: String,
    /// Type0 (codes of more than a byte, by the code space)
    pub composite: bool,
    chars: Vec<Option<char>>,
    to_unicode: Option<CMap>,
    encoding_cmap: Option<CMap>,
    first: i64,
    widths: Vec<f64>,
    missing: f64,
    dw: f64,
    cid_widths: HashMap<u32, f64>,
    /// the width of a code of a standard font that has no /Widths
    standard: Option<Standard>,
    /// the outlines drawn so far
    pub(crate) drawn: Drawn,
}

/// A font's outlines by their glyphs' codes: each is worked out once, for all the pages that show it
#[derive(Debug, Default)]
pub(crate) struct Drawn(Mutex<HashMap<u32, Outline>>);
pub(crate) type Outline = Option<Arc<Vec<crate::glyph::Cmd>>>;

impl Drawn {
    // what is kept at most, so that a font of tens of thousands of glyphs does not grow without end
    const MOST: usize = 2048;
    pub(crate) fn get(&self, code: u32, make: impl FnOnce() -> Outline) -> Outline {
        let kept = || self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(o) = kept().get(&code) {
            return o.clone();
        }
        let o = make();
        // an outline of thousands of points would make 2,048 of them large: it is worked out each time
        if o.as_ref().is_none_or(|o| o.len() <= 512) {
            let mut k = kept();
            if k.len() < Self::MOST {
                k.insert(code, o.clone());
            }
        }
        o
    }
}

// a copy may be changed: it begins without
impl Clone for Drawn {
    fn clone(&self) -> Drawn {
        Drawn::default()
    }
}

fn num(doc: &Document, o: &Object) -> Option<f64> {
    doc.resolve(o).as_f64()
}

/// Whose widths a font has that brings none
#[derive(Clone, Copy)]
#[derive(Debug)]
enum Standard {
    Mono,
    /// by WinAnsi code, whatever encoding the font is used with
    Letters(&'static [u16; 256]),
    /// by the font's own code
    Signs(&'static [u16; 256]),
    /// the stand-in's own: Tinos goes as far as Times, letter by letter
    Face,
}

impl Standard {
    fn named(base_font: &str) -> Standard {
        let n = base_font.to_ascii_lowercase();
        if n.contains("courier") {
            Standard::Mono
        } else if n.contains("dingbat") {
            Standard::Signs(&crate::widths::DINGBATS)
        } else if n.contains("symbol") {
            Standard::Signs(&crate::widths::SYMBOL)
        } else if n.contains("times") {
            Standard::Face
        } else if n.contains("bold") {
            Standard::Letters(&crate::widths::HELVETICA_BOLD)
        } else {
            Standard::Letters(&crate::widths::HELVETICA)
        }
    }

    fn width(self, code: u8, ch: Option<char>) -> Option<f64> {
        let w = match self {
            Standard::Mono => 600,
            Standard::Signs(t) => t[code as usize],
            Standard::Letters(t) => {
                let ch = ch?;
                (32..=255u8).find(|c| decode(Base::WinAnsi, *c) == Some(ch)).map_or(0, |c| t[c as usize])
            }
            Standard::Face => 0,
        };
        (w > 0).then_some(w as f64)
    }
}

impl Font {
    /// About how many bytes it holds, without what the library brings along
    pub(crate) fn held(&self) -> usize {
        let program = match &self.face {
            Face::Embedded(d) => d.len(),
            Face::Type1(t) => t.held(),
            Face::Stand(..) | Face::Nothing => 0,
        };
        program + self.cid_gid.as_ref().map_or(0, |m| m.len() * 2) + self.cid_widths.len() * 16 + self.widths.len() * 8 + 4096
    }

    pub fn load(doc: &Document, dict: &Dict, cancel: &Cancel) -> Font {
        let name_of = |d: &Dict, k: &str| doc.dict_get(d, k).and_then(|o| o.as_name().and_then(|n| n.as_str().map(String::from)));
        let subtype = name_of(dict, "Subtype").unwrap_or_default();
        let base_font = name_of(dict, "BaseFont").unwrap_or_default();
        let composite = subtype == "Type0";
        let mut f = Font {
            type3: None, face: Face::Nothing, gid_is_code: false, cff_names: false, cid_gid: None, names: vec![None; 256], explicit_base: false, base_font: base_font.clone(), composite, chars: vec![None; 256], to_unicode: None, encoding_cmap: None,
            first: 0, widths: vec![], missing: 0.0, dw: 1000.0, cid_widths: HashMap::new(), standard: None, drawn: Drawn::default(),
        };
        // ToUnicode
        if let Some(tu) = doc.dict_get(dict, "ToUnicode") {
            if let Ok(bytes) = doc.stream_data(&tu, cancel) {
                let m = CMap::parse(&bytes);
                if !m.is_empty() {
                    f.to_unicode = Some(m);
                }
            }
        }
        if composite {
            // the encoding CMap's code space, when it is a stream; a name is two bytes
            if let Some(e) = doc.dict_get(dict, "Encoding") {
                if matches!(&*e, Object::Stream(_)) {
                    if let Ok(bytes) = doc.stream_data(&e, cancel) {
                        f.encoding_cmap = Some(CMap::parse(&bytes));
                    }
                }
            }
            let desc = doc.dict_get(dict, "DescendantFonts").and_then(|d| d.as_array().and_then(|a| a.first().cloned()));
            let cid = desc.map(|d| doc.resolve(&d));
            if let Some(cd) = cid.as_deref().and_then(Object::as_dict) {
                f.dw = doc.dict_get(cd, "DW").and_then(|o| o.as_f64()).unwrap_or(1000.0);
                if let Some(w) = doc.dict_get(cd, "W") {
                    f.read_cid_widths(doc, w.as_array().unwrap_or(&[]));
                }
                let program = embedded(doc, cd, cancel);
                let is_cff = program.as_ref().is_some_and(|(_, wrapped)| *wrapped);
                f.face = program.map(|(d, _)| Face::Embedded(d)).unwrap_or_else(|| stand_in(&base_font));
                // an identity map (or none) makes the code the glyph
                let map = doc.dict_get(cd, "CIDToGIDMap");
                f.gid_is_code = matches!(&f.face, Face::Embedded(_)) && map.as_ref().is_none_or(|m| m.as_name().is_some());
                if let (Some(m), Face::Embedded(_)) = (&map, &f.face) {
                    if matches!(&**m, Object::Stream(_)) {
                        if let Ok(b) = doc.stream_data(m, cancel) {
                            f.cid_gid = Some(b.chunks(2).take(65536).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect());
                        }
                    }
                }
                // a CID-keyed CFF program: its charset says which glyph is which CID
                if let (true, Face::Embedded(d)) = (is_cff, &f.face) {
                    if let Ok(face) = ttf_parser::Face::parse(d, 0) {
                        if let Some(cff) = face.tables().cff {
                            let mut m = vec![0u16; 65536];
                            let mut any = false;
                            for g in 0..face.number_of_glyphs() {
                                if let Some(cid) = cff.glyph_cid(ttf_parser::GlyphId(g)) {
                                    m[cid as usize] = g;
                                    any = true;
                                }
                            }
                            if any {
                                f.cid_gid = Some(m);
                            }
                        }
                    }
                }
            } else {
                f.face = stand_in(&base_font);
            }
            return f;
        }
        // simple fonts: the base encoding and the differences
        let enc = doc.dict_get(dict, "Encoding");
        let mut base = match subtype.as_str() { "TrueType" => Base::WinAnsi, _ => Base::Standard };
        let mut diffs: Vec<(usize, char)> = vec![];
        match enc.as_deref() {
            Some(Object::Name(n)) => { if let Some(b) = n.as_str().and_then(base_named) { base = b; f.explicit_base = true } }
            Some(Object::Dict(d)) => {
                if let Some(b) = name_of(d, "BaseEncoding").as_deref().and_then(base_named) { base = b; f.explicit_base = true }
                if let Some(a) = doc.dict_get(d, "Differences") {
                    let mut code = 0usize;
                    for item in a.as_array().unwrap_or(&[]).iter().take(1024) {
                        match &*doc.resolve(item) {
                            Object::Int(i) => code = (*i).clamp(0, 255) as usize,
                            Object::Name(n) => {
                                if let Some(c) = n.as_str().and_then(glyph_unicode) {
                                    diffs.push((code, c));
                                }
                                if code < 256 {
                                    f.names[code] = n.as_str().map(String::from);
                                }
                                code += 1;
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
        for c in 0..=255u8 {
            f.chars[c as usize] = decode(base, c);
        }
        for (c, ch) in diffs {
            if c < 256 {
                f.chars[c] = Some(ch);
            }
        }
        // widths
        f.first = doc.dict_get(dict, "FirstChar").and_then(|o| o.as_i64()).unwrap_or(0);
        if let Some(w) = doc.dict_get(dict, "Widths") {
            f.widths = w.as_array().unwrap_or(&[]).iter().take(256).map(|o| num(doc, o).unwrap_or(0.0)).collect();
        }
        if let Some(d) = doc.dict_get(dict, "FontDescriptor") {
            if let Some(d) = d.as_dict() {
                f.missing = doc.dict_get(d, "MissingWidth").and_then(|o| o.as_f64()).unwrap_or(0.0);
            }
        }
        if subtype == "Type3" {
            let mut matrix = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0];
            if let Some(m) = doc.dict_get(dict, "FontMatrix") {
                let v: Vec<f64> = m.as_array().unwrap_or(&[]).iter().take(6).filter_map(|o| num(doc, o)).collect();
                if v.len() == 6 && v.iter().all(|x| x.is_finite()) {
                    matrix.copy_from_slice(&v);
                }
            }
            // widths are in glyph space: thousandths of the text size
            for w in &mut f.widths {
                *w *= matrix[0] * 1000.0;
            }
            f.missing *= matrix[0] * 1000.0;
            f.type3 = Some(Type3 {
                matrix,
                procs: doc.dict_get(dict, "CharProcs").and_then(|d| d.as_dict().cloned()).unwrap_or_default(),
                resources: doc.dict_get(dict, "Resources").and_then(|d| d.as_dict().cloned()),
            });
            return f;
        }
        match embedded(doc, dict, cancel) {
            Some((d, by_name)) => { f.face = Face::Embedded(d); f.cff_names = by_name }
            None => f.face = type1_of(doc, dict, cancel).map(Face::Type1).unwrap_or_else(|| stand_in(&base_font)),
        }
        if f.widths.is_empty() {
            f.standard = Some(Standard::named(&base_font));
        }
        f
    }

    fn read_cid_widths(&mut self, doc: &Document, w: &[Object]) {
        let mut i = 0;
        while i < w.len() && self.cid_widths.len() < 1 << 18 {
            let Some(first) = num(doc, &w[i]) else { break };
            match w.get(i + 1).map(|o| doc.resolve(o)) {
                Some(a) if a.as_array().is_some() => {
                    for (k, x) in a.as_array().unwrap_or(&[]).iter().enumerate().take(1 << 16) {
                        self.cid_widths.insert((first as u32).saturating_add(k as u32), num(doc, x).unwrap_or(self.dw));
                    }
                    i += 2;
                }
                Some(last) => {
                    let (Some(last), Some(width)) = (last.as_f64(), w.get(i + 2).and_then(|o| num(doc, o))) else { break };
                    let (lo, hi) = (first as u32, (last as u32).min((first as u32).saturating_add(1 << 16)));
                    for c in lo..=hi {
                        self.cid_widths.insert(c, width);
                    }
                    i += 3;
                }
                None => break,
            }
        }
    }

    /// A character's advance in the stand-in font, in thousandths of the size
    fn face_advance(&self, ch: Option<char>) -> Option<f64> {
        let data = match &self.face {
            Face::Stand(d, _) => *d,
            _ => return None,
        };
        let style = match &self.face { Face::Stand(_, s) => *s, _ => Style::default() };
        let face = crate::glyph::open(data, style)?;
        let g = face.glyph_index(ch?)?;
        Some(face.glyph_hor_advance(g)? as f64 * 1000.0 / face.units_per_em() as f64)
    }

    /// The glyph name of a simple font's code: the encoding's own, else the standard one for its character
    pub fn glyph_name(&self, code: u8) -> Option<String> {
        if let (Face::Type1(t), false) = (&self.face, self.explicit_base) {
            // the program's own encoding is the base, unless the PDF names one
            if let Some(n) = self.names[code as usize].clone().or_else(|| t.encoding.get(&code).cloned()) {
                return Some(n);
            }
        }
        self.names[code as usize].clone().or_else(|| self.chars[code as usize].and_then(crate::encoding::glyph_name).map(String::from))
    }

    /// The codes of a shown string, with what each reads as and how far it goes
    pub fn glyphs(&self, s: &[u8]) -> Vec<Glyph> {
        let mut out = vec![];
        let mut i = 0;
        while i < s.len() {
            if self.composite {
                let n = self.encoding_cmap.as_ref().map_or(2.min(s.len() - i), |m| m.code_len(&s[i..]));
                let code = s[i..i + n].iter().fold(0u32, |a, b| (a << 8) | *b as u32);
                i += n;
                let text = self.to_unicode.as_ref().and_then(|m| m.lookup(code)).unwrap_or_else(|| "\u{fffd}".to_string());
                let width = self.cid_widths.get(&code).copied().unwrap_or(self.dw);
                out.push(Glyph { code, text, width, space: n == 1 && code == 32 });
            } else {
                let c = s[i];
                i += 1;
                let text = self.to_unicode.as_ref().and_then(|m| m.lookup(c as u32)).or_else(|| self.chars[c as usize].map(String::from)).unwrap_or_default();
                let idx = c as i64 - self.first;
                let width = if idx >= 0 && (idx as usize) < self.widths.len() { self.widths[idx as usize] } else if let Some(s) = self.standard { s.width(c, self.chars[c as usize]).or_else(|| self.face_advance(self.chars[c as usize])).unwrap_or(500.0) } else { self.missing };
                out.push(Glyph { code: c as u32, text, width, space: c == 32 });
            }
        }
        out
    }
}

/// The program a font carries that can be drawn, and whether its glyphs are found by name (a bare CFF, wrapped):
/// TrueType (FontFile2), OpenType (FontFile3) or a Type 1C program (FontFile3)
fn embedded(doc: &Document, font: &Dict, cancel: &Cancel) -> Option<(Arc<Vec<u8>>, bool)> {
    let d = doc.dict_get(font, "FontDescriptor")?;
    let d = d.as_dict()?;
    for key in ["FontFile2", "FontFile3"] {
        if let Some(ff) = doc.dict_get(d, key) {
            let Ok(bytes) = doc.stream_data(&ff, cancel) else { continue };
            if ttf_parser::Face::parse(&bytes, 0).is_ok() {
                return Some((Arc::new(bytes), false));
            }
            if key == "FontFile3" {
                let is_1c = matches!(&*ff, Object::Stream(s) if doc.dict_get(&s.dict, "Subtype").and_then(|o| o.as_name().map(|n| n == "Type1C" || n == "CIDFontType0C")) == Some(true));
                if is_1c {
                    if let Some(w) = crate::cff::wrap(&bytes).filter(|w| ttf_parser::Face::parse(w, 0).is_ok()) {
                        return Some((Arc::new(w), true));
                    }
                }
            }
        }
    }
    None
}

/// A Type 1 program (FontFile) a font carries, if it reads
fn type1_of(doc: &Document, font: &Dict, cancel: &Cancel) -> Option<Arc<crate::type1::Type1>> {
    let d = doc.dict_get(font, "FontDescriptor")?;
    let ff = doc.dict_get(d.as_dict()?, "FontFile")?;
    let bytes = doc.stream_data(&ff, cancel).ok()?;
    crate::type1::Type1::parse(&bytes).map(Arc::new)
}

/// The library's font for a name (a subset prefix `ABCDEF+` is dropped)
pub fn stand_in(base_font: &str) -> Face {
    let name = base_font.split_once('+').filter(|(p, _)| p.len() == 6).map_or(base_font, |(_, n)| n).to_ascii_lowercase();
    if name.contains("symbol") || name.contains("dingbat") {
        return Face::Nothing;
    }
    let bold = name.contains("bold") || name.contains("black") || name.contains("heavy");
    let italic = name.contains("italic") || name.contains("oblique");
    let serif = ["times", "georgia", "garamond", "palatino", "minion", "cambria", "bookman", "century", "serif"].iter().any(|k| name.contains(k)) && !name.contains("sans");
    if serif {
        Face::Stand(crate::fonts::times(bold, italic), Style::default())
    } else {
        Face::Stand(crate::fonts::PUBLIC_SANS, Style { bold, oblique: italic })
    }
}
