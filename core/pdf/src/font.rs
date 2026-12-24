//! A font as text needs it: which character each code is, and how far each code advances (9.6, 9.7). Drawing the
//! glyphs is another matter (the outlines come with the rasteriser).
use crate::cancel::Cancel;
use crate::cmap::CMap;
use crate::document::Document;
use crate::encoding::{base_named, decode, glyph_unicode, Base};
use crate::object::{Dict, Object};
use std::collections::HashMap;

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

#[derive(Clone, Debug)]
pub struct Font {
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
    standard: Option<f64>,
}

fn num(doc: &Document, o: &Object) -> Option<f64> {
    doc.resolve(o).as_f64()
}

impl Font {
    pub fn load(doc: &Document, dict: &Dict, cancel: &Cancel) -> Font {
        let name_of = |d: &Dict, k: &str| doc.dict_get(d, k).and_then(|o| o.as_name().and_then(|n| n.as_str().map(String::from)));
        let subtype = name_of(dict, "Subtype").unwrap_or_default();
        let base_font = name_of(dict, "BaseFont").unwrap_or_default();
        let composite = subtype == "Type0";
        let mut f = Font {
            base_font: base_font.clone(), composite, chars: vec![None; 256], to_unicode: None, encoding_cmap: None,
            first: 0, widths: vec![], missing: 0.0, dw: 1000.0, cid_widths: HashMap::new(), standard: None,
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
            }
            return f;
        }
        // simple fonts: the base encoding and the differences
        let enc = doc.dict_get(dict, "Encoding");
        let mut base = match subtype.as_str() { "TrueType" => Base::WinAnsi, _ => Base::Standard };
        let mut diffs: Vec<(usize, char)> = vec![];
        match enc.as_deref() {
            Some(Object::Name(n)) => { if let Some(b) = n.as_str().and_then(base_named) { base = b } }
            Some(Object::Dict(d)) => {
                if let Some(b) = name_of(d, "BaseEncoding").as_deref().and_then(base_named) { base = b }
                if let Some(a) = doc.dict_get(d, "Differences") {
                    let mut code = 0usize;
                    for item in a.as_array().unwrap_or(&[]).iter().take(1024) {
                        match &*doc.resolve(item) {
                            Object::Int(i) => code = (*i).clamp(0, 255) as usize,
                            Object::Name(n) => {
                                if let Some(c) = n.as_str().and_then(glyph_unicode) {
                                    diffs.push((code, c));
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
        if f.widths.is_empty() {
            // a standard font with no widths: nearly right is all text positions need until the stand-in fonts say
            let n = base_font.to_ascii_lowercase();
            f.standard = Some(if n.contains("courier") { 600.0 } else if n.contains("times") { 500.0 } else { 556.0 });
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
                        self.cid_widths.insert(first as u32 + k as u32, num(doc, x).unwrap_or(self.dw));
                    }
                    i += 2;
                }
                Some(last) => {
                    let (Some(last), Some(width)) = (last.as_f64(), w.get(i + 2).and_then(|o| num(doc, o))) else { break };
                    let (lo, hi) = (first as u32, (last as u32).min(first as u32 + (1 << 16)));
                    for c in lo..=hi {
                        self.cid_widths.insert(c, width);
                    }
                    i += 3;
                }
                None => break,
            }
        }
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
                let width = if idx >= 0 && (idx as usize) < self.widths.len() { self.widths[idx as usize] } else if let Some(s) = self.standard { s } else { self.missing };
                out.push(Glyph { code: c as u32, text, width, space: c == 32 });
            }
        }
        out
    }
}
