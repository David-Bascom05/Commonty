//! Which part of a page shows (`/CropBox`, 14.11.2). What lies outside it is
//! hidden and still in the file.
use crate::append::{append, check, may_append, Clean};
use crate::arrange::{dict_of, whole_tree};
use crate::marks::{from_view, key, reals, Bounds};
use crate::Refused;
use commonty_pdf::{Cancel, Document, Page};
use std::collections::BTreeMap;

/// The narrowest and lowest a page is cropped to, in points
pub const LEAST_PAGE: f64 = 18.0;

/// `doc` with `pages` cropped, each to a box of it as it is shown now, or (`None`) to all there is of it, read back:
/// an update after its own bytes
pub fn crop(doc: &Document, pages: &[(usize, Option<Bounds>)], cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let (_, all) = whole_tree(doc, cancel)?;
    let (mut clean, mut changed, mut want) = (Clean::new(doc, cancel), BTreeMap::new(), BTreeMap::new());
    for (at, to) in pages {
        let page = all.get(*at).ok_or(Refused::OtherFile)?;
        let to = part(page, *to)?;
        if want.insert(*at, to).is_some() {
            return Err(Refused::OtherFile);
        }
        if near(&to, &page.crop_box) {
            continue;
        }
        if !clean.is(page.id.num) {
            return Err(Refused::Damaged("an object to change was not read whole"));
        }
        let mut d = dict_of(doc, page.id)?;
        d.insert(key("CropBox"), reals(&to));
        changed.insert(page.id.num, commonty_pdf::Object::Dict(d));
    }
    if changed.is_empty() {
        return Err(Refused::Unchanged);
    }
    let new = Document::open(append(doc, &changed), doc.limits().clone(), cancel)?;
    check(doc, &new, &changed)?;
    let got = whole_tree(&new, cancel).map_err(|_| Refused::ReadBack("its pages"))?.1;
    let right = |(i, (g, was)): (usize, (&Page, &Page))| g.id == was.id && g.rotate == was.rotate && g.media_box == was.media_box && near(&g.crop_box, want.get(&i).unwrap_or(&was.crop_box));
    if got.len() != all.len() || !got.iter().zip(&all).enumerate().all(right) {
        return Err(Refused::ReadBack("its pages"));
    }
    Ok(new)
}

// the box in the page's own space, on what shows of it now
fn part(page: &Page, to: Option<Bounds>) -> Result<Bounds, Refused> {
    let Some([l, t, r, b]) = to else { return Ok(page.media_box) };
    if [l, t, r, b].iter().any(|v| !v.is_finite()) {
        return Err(Refused::TooMuch);
    }
    let (w, h) = page.size();
    let ([l, r], [t, b]) = ([l, r].map(|v| v.clamp(0.0, w)), [t, b].map(|v| v.clamp(0.0, h)));
    // a page may be smaller than that itself
    if r - l < LEAST_PAGE.min(w) || b - t < LEAST_PAGE.min(h) {
        return Err(Refused::OffPage);
    }
    let (a, c) = (from_view(page, l, t), from_view(page, r, b));
    Ok([a.0.min(c.0), a.1.min(c.1), a.0.max(c.0), a.1.max(c.1)])
}

fn near(a: &Bounds, b: &Bounds) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02)
}
