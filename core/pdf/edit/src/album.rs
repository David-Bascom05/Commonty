//! Pictures made into a PDF, a page each.
use crate::arrange::whole_tree;
use crate::blank::{blanks, MOST_BLANK};
use crate::marks::{finish, key, Out};
use crate::photo::Photo;
use crate::running::plain;
use crate::Refused;
use commonty_pdf::{Cancel, Dict, Document, Object};
use std::collections::{BTreeMap, HashSet};

/// All its pictures together, in bytes, at most
pub const MOST_ALBUM: usize = 200 << 20;
// the longer side of a page, as A4 has it; the other is as the picture's
const LONG: f64 = 842.0;

/// A PDF with a page for each picture, which fills it
pub fn album(photos: &[Photo], cancel: &Cancel) -> Result<Document, Refused> {
    if photos.is_empty() || photos.len() > MOST_BLANK || photos.iter().map(Photo::weight).sum::<usize>() > MOST_ALBUM {
        return Err(Refused::TooMuch);
    }
    let sizes: Vec<(f64, f64)> = photos.iter().map(|p| {
        let (w, h) = p.size();
        let by = LONG / w.max(h).max(1) as f64;
        ((w as f64 * by).max(3.0), (h as f64 * by).max(3.0))
    }).collect();
    let doc = blanks(&sizes, cancel)?;
    let (_, pages) = whole_tree(&doc, cancel)?;
    let mut out = Out { changed: BTreeMap::new(), next: doc.size() };
    for ((page, photo), (w, h)) in pages.iter().zip(photos).zip(sizes) {
        cancel.check()?;
        let (mut picture, through) = photo.objects();
        if let Some(t) = through {
            picture.dict.insert(key("SMask"), out.add(Object::Stream(t))?);
        }
        let names = Dict::from([(key("Im"), out.add(Object::Stream(picture))?)]);
        let mut d = page.dict.clone();
        d.insert(key("Resources"), Object::Dict(Dict::from([(key("XObject"), Object::Dict(names))])));
        d.insert(key("Contents"), out.add(Object::Stream(plain(photo.look(w, h).as_bytes())))?);
        out.changed.insert(page.id.num, Object::Dict(d));
    }
    finish(&doc, &pages, out, true, HashSet::new(), cancel)
}
