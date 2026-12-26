//! The page tree (7.7.3) and what a page inherits from it, and the
//! document's information dictionary. Nothing in a file is trusted to be a
//! tree: a node is visited once, the depth and the page count are bounded.
use crate::cancel::Cancel;
use crate::document::Document;
use crate::error::{Error, Result};
use crate::object::{Dict, Name, ObjId, Object};
use std::collections::HashSet;
use std::sync::Arc;

/// A page as drawing needs it: its dictionary with what the tree above it gives
/// (`/Resources`, `/MediaBox`, `/CropBox`, `/Rotate`) filled in
#[derive(Clone, Debug)]
pub struct Page {
    pub id: ObjId,
    pub dict: Dict,
    /// `[llx, lly, urx, ury]`, normalised so that the first is the lower left
    pub media_box: [f64; 4],
    /// the visible area: `/CropBox` inside the media box, else the media box
    pub crop_box: [f64; 4],
    /// 0, 90, 180 or 270
    pub rotate: i32,
}

impl Page {
    /// A place in user space turned into where it is on the page as shown: points from the top left,
    /// y down, the crop box cut and `/Rotate` (clockwise) applied
    pub fn to_view(&self, x: f64, y: f64) -> (f64, f64) {
        let (u, v) = (x - self.crop_box[0], y - self.crop_box[1]);
        let (w, h) = (self.crop_box[2] - self.crop_box[0], self.crop_box[3] - self.crop_box[1]);
        match self.rotate {
            90 => (v, u),
            180 => (w - u, v),
            270 => (h - v, w - u),
            _ => (u, h - v),
        }
    }

    /// Width and height of the page as shown (turned by `/Rotate`), in points (1/72 inch)
    pub fn size(&self) -> (f64, f64) {
        let (w, h) = (self.crop_box[2] - self.crop_box[0], self.crop_box[3] - self.crop_box[1]);
        if self.rotate % 180 == 0 { (w, h) } else { (h, w) }
    }
}

const INHERITED: [&str; 4] = ["Resources", "MediaBox", "CropBox", "Rotate"];

fn rect(doc: &Document, o: Option<Arc<Object>>) -> Option<[f64; 4]> {
    let o = o?;
    let a = o.as_array()?;
    if a.len() < 4 {
        return None;
    }
    let mut v = [0.0; 4];
    for (i, x) in a.iter().take(4).enumerate() {
        v[i] = doc.resolve(x).as_f64().filter(|f| f.is_finite())?;
    }
    Some([v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

impl Document {
    /// The catalog dictionary
    pub fn catalog(&self) -> Result<Arc<Object>> {
        self.get(self.root().ok_or(Error::Syntax { at: 0, what: "no document catalog" })?)
    }

    /// Every page, in order: the page tree walked once, each node once. Pages
    /// of a tree that is cut short, or loops, are those that could be reached
    pub fn pages(&self, cancel: &Cancel) -> Result<Vec<Page>> {
        let cat = self.catalog()?;
        let root = cat.as_dict().and_then(|d| d.get(&Name::new("Pages"))).and_then(Object::as_ref);
        let Some(root) = root else { return Ok(vec![]) };
        let mut out = vec![];
        let mut seen = HashSet::new();
        // (node, depth, what it inherited)
        let mut stack: Vec<(ObjId, usize, Dict)> = vec![(root, 0, Dict::new())];
        while let Some((id, depth, inherited)) = stack.pop() {
            cancel.check()?;
            if !seen.insert(id.num) {
                continue;
            }
            if depth > self.limits().page_tree_depth {
                return Err(Error::Limit("page tree depth"));
            }
            let Ok(node) = self.get(id) else { continue };
            let Some(d) = node.as_dict() else { continue };
            let kids = self.dict_get(d, "Kids");
            let is_node = kids.as_ref().is_some_and(|k| k.as_array().is_some());
            let mut inh = inherited;
            for k in INHERITED {
                if let Some(v) = d.get(&Name::new(k)) {
                    inh.insert(Name::new(k), v.clone());
                }
            }
            if is_node {
                if let Some(kids) = kids.as_deref().and_then(Object::as_array) {
                    // pushed in reverse: the first kid is read first
                    for kid in kids.iter().rev() {
                        if let Object::Ref(r) = kid {
                            stack.push((*r, depth + 1, inh.clone()));
                        }
                    }
                }
            } else {
                if out.len() >= self.limits().objects {
                    return Err(Error::Limit("pages"));
                }
                out.push(self.make_page(id, d, &inh));
            }
        }
        Ok(out)
    }

    fn make_page(&self, id: ObjId, d: &Dict, inherited: &Dict) -> Page {
        let mut dict = d.clone();
        for (k, v) in inherited {
            dict.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let media = rect(self, self.dict_get(&dict, "MediaBox")).filter(|r| r[2] > r[0] && r[3] > r[1]).unwrap_or([0.0, 0.0, 612.0, 792.0]);
        // the crop box inside the media box
        let crop = rect(self, self.dict_get(&dict, "CropBox"))
            .map(|c| [c[0].max(media[0]), c[1].max(media[1]), c[2].min(media[2]), c[3].min(media[3])])
            .filter(|c| c[2] > c[0] && c[3] > c[1])
            .unwrap_or(media);
        let rot = self.dict_get(&dict, "Rotate").and_then(|r| r.as_i64()).unwrap_or(0).rem_euclid(360);
        let rotate = ((rot + 45) / 90 * 90 % 360) as i32;
        Page { id, dict, media_box: media, crop_box: crop, rotate }
    }

    /// The title the file gives itself (`/Info /Title`), as text
    pub fn title(&self) -> Option<String> {
        let info = self.trailer().get(&Name::new("Info"))?;
        let info = self.resolve(info);
        let t = self.dict_get(info.as_dict()?, "Title")?;
        let Object::String(s) = &*t else { return None };
        let text = text_string(&s.bytes);
        let text = text.trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}

/// A PDF text string (7.9.2.2): UTF-16BE or UTF-8 with a byte order mark,
/// else PDFDocEncoding (here Latin-1 with the punctuation of 0x80 to 0x9f)
pub fn text_string(b: &[u8]) -> String {
    if let Some(rest) = b.strip_prefix(&[0xfe, 0xff]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = b.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    b.iter()
        .map(|&c| match c {
            0x18 => '\u{2d8}', 0x19 => '\u{2c7}', 0x1a => '\u{2c6}', 0x1b => '\u{2d9}', 0x1c => '\u{2dd}', 0x1d => '\u{2db}', 0x1e => '\u{2da}', 0x1f => '\u{2dc}',
            0x80 => '\u{2022}', 0x81 => '\u{2020}', 0x82 => '\u{2021}', 0x83 => '\u{2026}', 0x84 => '\u{2014}', 0x85 => '\u{2013}', 0x86 => '\u{192}', 0x87 => '\u{2044}',
            0x88 => '\u{2039}', 0x89 => '\u{203a}', 0x8a => '\u{2212}', 0x8b => '\u{2030}', 0x8c => '\u{201e}', 0x8d => '\u{201c}', 0x8e => '\u{201d}', 0x8f => '\u{2018}',
            0x90 => '\u{2019}', 0x91 => '\u{201a}', 0x92 => '\u{2122}', 0x93 => '\u{fb01}', 0x94 => '\u{fb02}', 0x95 => '\u{141}', 0x96 => '\u{152}', 0x97 => '\u{160}',
            0x98 => '\u{178}', 0x99 => '\u{17d}', 0x9a => '\u{131}', 0x9b => '\u{142}', 0x9c => '\u{153}', 0x9d => '\u{161}', 0x9e => '\u{17e}', 0xa0 => '\u{20ac}',
            c => c as char,
        })
        .collect()
}
