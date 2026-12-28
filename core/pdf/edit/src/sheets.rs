//! Several pages on one sheet of paper, or a booklet: a copy for the printer, each page made smaller and drawn whole.
use crate::arrange::{dict_of, whole_tree};
use crate::append::{append, check, may_append};
use crate::flat::Flat;
use crate::lock::{same, whole};
use crate::marks::{annotations, key, name, reals};
use crate::retype::content;
use crate::rewrite::{deflated, file};
use crate::running::{left_open, plain, resources};
use crate::Refused;
use commonty_pdf::content::operations;
use commonty_pdf::{Cancel, Dict, Document, ObjId, Object, Page};
use std::fmt::Write;

/// How many pages go on a side of a sheet
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sheets {
    /// 2, 4, 6 or 9, read row by row
    Of(usize),
    /// two to a side, in the order that is right once the sheets, printed on both sides, are folded in the middle
    Booklet,
}

// the paper left free around each page, in points
const FREE: f64 = 14.0;
const MOST: usize = 5000;
// what is for the screen: the sign of a comment and its window, and links, which lead from a page that is no more
const UNPRINTED: [&str; 4] = ["Popup", "Text", "Link", "FileAttachment"];

impl Sheets {
    pub fn each(n: u64) -> Option<Sheets> {
        match n {
            0 => Some(Sheets::Booklet),
            2 | 4 | 6 | 9 => Some(Sheets::Of(n as usize)),
            _ => None,
        }
    }

    fn a_side(self) -> usize {
        match self { Sheets::Of(n) => n, Sheets::Booklet => 2 }
    }

    // the pages of each side, in order; none where a place stays empty
    fn sides(self, pages: usize) -> Vec<Vec<Option<usize>>> {
        let real = |n: usize| (n < pages).then_some(n);
        match self {
            Sheets::Of(n) => (0..pages.div_ceil(n)).map(|s| (s * n..(s + 1) * n).map(real).collect()).collect(),
            Sheets::Booklet => {
                let all = pages.next_multiple_of(4);
                (0..all / 2).map(|s| if s % 2 == 0 { vec![real(all - 1 - s), real(s)] } else { vec![real(s), real(all - 1 - s)] }).collect()
            }
        }
    }
}

struct Paper {
    size: (f64, f64),
    across: usize,
    down: usize,
    free: f64,
}

// the paper of the document's first page, held the way its pages come out largest
fn paper(first: &Page, how: Sheets) -> Paper {
    let (w, h) = first.size();
    let (short, long) = (w.min(h), w.max(h));
    let free = if how == Sheets::Booklet { 0.0 } else { FREE.min(short / 40.0) };
    let grids: &[(usize, usize)] = match how.a_side() { 2 => &[(2, 1), (1, 2)], 4 => &[(2, 2)], 6 => &[(3, 2), (2, 3)], _ => &[(3, 3)] };
    // a booklet is folded between its two pages
    let grids = if how == Sheets::Booklet { &grids[..1] } else { grids };
    let mut best: Option<(f64, Paper)> = None;
    for &(across, down) in grids {
        for size in [(short, long), (long, short)] {
            let p = Paper { size, across, down, free };
            let by = p.fit((w, h));
            if best.as_ref().is_none_or(|b| by > b.0 + 1e-9) {
                best = Some((by, p));
            }
        }
    }
    best.map_or(Paper { size: (long, short), across: how.a_side(), down: 1, free }, |b| b.1)
}

impl Paper {
    fn cell(&self) -> (f64, f64) {
        (self.size.0 / self.across as f64, self.size.1 / self.down as f64)
    }
    fn fit(&self, (w, h): (f64, f64)) -> f64 {
        let c = self.cell();
        ((c.0 - 2.0 * self.free) / w.max(1.0)).min((c.1 - 2.0 * self.free) / h.max(1.0))
    }
    // from the page's own space to its place on the sheet: turned upright, made to fit, in the middle
    fn place(&self, page: &Page, at: usize) -> [f64; 6] {
        let (w, h) = page.size();
        let (cell, by) = (self.cell(), self.fit((w, h)));
        let (x, y) = ((at % self.across) as f64 * cell.0 + (cell.0 - w * by) / 2.0, self.size.1 - (at / self.across + 1) as f64 * cell.1 + (cell.1 - h * by) / 2.0);
        // where three corners of its space are as it is shown, y up
        let to = |u: f64, v: f64| {
            let (a, b) = page.to_view(u, v);
            (x + a * by, y + (h - b) * by)
        };
        let (o, i, j) = (to(0.0, 0.0), to(1.0, 0.0), to(0.0, 1.0));
        [i.0 - o.0, i.1 - o.1, j.0 - o.0, j.1 - o.1, o.0, o.1]
    }
}

// a page with its marks and answers as one picture of the sheet
fn drawn(f: &mut Flat, n: usize, page: &Page, cancel: &Cancel) -> Result<Object, Refused> {
    let doc = f.doc;
    let mut data = b"q\n".to_vec();
    data.extend(content(doc, page, cancel)?);
    let ops = operations(&data, doc.limits().operators, doc.limits().nesting, cancel)?;
    let left = left_open(&ops).filter(|_| left_open(&ops[1..]).is_some()).ok_or(Refused::CannotOn(n, "its content is not in order"))?;
    let mut more = "\nQ".repeat(left);
    let mut res = resources(doc, page);
    let mut xs = doc.dict_get(&res, "XObject").and_then(|x| x.as_dict().cloned()).unwrap_or_default();
    let all = annotations(doc, page);
    if all.len() > MOST {
        return Err(Refused::TooMuch);
    }
    let mut next = 0usize;
    for a in all {
        let held = doc.resolve(&a);
        let Some(d) = held.as_dict().filter(|d| !d.get(&key("Subtype")).and_then(Object::as_name).is_some_and(|s| UNPRINTED.iter().any(|u| *s == **u))) else { continue };
        let Some((look, m)) = f.shown(page, &a, d).map_err(|e| match e { Refused::Cannot(why) => Refused::CannotOn(n, why), e => e })? else { continue };
        while xs.contains_key(&key(&format!("Mark{next}"))) {
            next += 1;
        }
        let called = format!("Mark{next}");
        let _ = write!(more, "\nq {:.5} {:.5} {:.5} {:.5} {:.3} {:.3} cm /{called} Do Q", m[0], m[1], m[2], m[3], m[4], m[5]);
        xs.insert(key(&called), look);
    }
    if !xs.is_empty() {
        res.insert(key("XObject"), Object::Dict(xs));
    }
    data.extend(more.into_bytes());
    let mut s = plain(&deflated(&data)?);
    s.dict.extend([(key("Filter"), name("FlateDecode")), (key("Type"), name("XObject")), (key("Subtype"), name("Form")), (key("BBox"), reals(&page.crop_box)), (key("Resources"), Object::Dict(res))]);
    if let Some(g) = page.dict.get(&key("Group")) {
        s.dict.insert(key("Group"), g.clone());
    }
    f.out.add(Object::Stream(s))
}

/// A copy of `doc` with its pages on sheets of the paper it has: comments' signs, links, the contents list and the form
/// do not come along, what is marked and filled in is drawn. Written anew and read back
pub fn sheets(doc: &Document, how: Sheets, cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let (_, pages) = whole_tree(doc, cancel)?;
    let first = pages.first().ok_or(Refused::OtherFile)?;
    let root = doc.root().ok_or(Refused::OtherFile)?;
    let sides = how.sides(pages.len());
    let paper = paper(first, how);
    let mut f = Flat::of(doc);
    let looks = pages.iter().enumerate().map(|(n, p)| { cancel.check()?; drawn(&mut f, n, p, cancel) }).collect::<Result<Vec<_>, _>>()?;
    let tree = f.out.add(Object::Null)?;
    let mut kids = vec![];
    for side in &sides {
        let (mut data, mut xs) = (String::new(), Dict::new());
        for (at, page) in side.iter().enumerate().filter_map(|(at, p)| Some((at, (*p)?))) {
            let m = paper.place(&pages[page], at);
            let _ = writeln!(data, "q {:.6} {:.6} {:.6} {:.6} {:.4} {:.4} cm /Page{at} Do Q", m[0], m[1], m[2], m[3], m[4], m[5]);
            xs.insert(key(&format!("Page{at}")), looks[page].clone());
        }
        let content = f.out.add(Object::Stream(plain(data.as_bytes())))?;
        kids.push(f.out.add(Object::Dict(Dict::from([
            (key("Type"), name("Page")), (key("Parent"), tree.clone()), (key("MediaBox"), reals(&[0.0, 0.0, paper.size.0, paper.size.1])),
            (key("Resources"), Object::Dict(Dict::from([(key("XObject"), Object::Dict(xs))]))), (key("Contents"), content),
        ])))?);
    }
    let count = kids.len();
    let Object::Ref(ObjId { num, .. }) = tree else { return Err(Refused::OtherFile) };
    f.out.changed.insert(num, Object::Dict(Dict::from([(key("Type"), name("Pages")), (key("Kids"), Object::Array(kids)), (key("Count"), Object::Int(count as i64))])));
    // of the catalog only what the drawing of a page needs, and what the file says of itself
    let old = dict_of(doc, root)?;
    let mut catalog = Dict::from([(key("Type"), name("Catalog")), (key("Pages"), tree)]);
    catalog.extend(["Version", "Extensions", "OCProperties", "OutputIntents", "Metadata", "Lang"].iter().filter_map(|k| Some((key(k), old.get(&key(k))?.clone()))));
    f.out.changed.insert(root.num, Object::Dict(catalog));
    let new = Document::open(append(doc, &f.out.changed), doc.limits().clone(), cancel)?;
    check(doc, &new, &f.out.changed)?;
    let plan = whole(&new, cancel)?;
    let last = same(&plan, &new, Document::open(file(&new, &plan, None, cancel)?, doc.limits().clone(), cancel)?, cancel)?;
    if last.pages(cancel)?.len() != count {
        return Err(Refused::ReadBack("its pages"));
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::Sheets;

    #[test]
    fn a_booklet_is_in_order_once_it_is_folded() {
        let of = |n| Sheets::Booklet.sides(n);
        assert_eq!(of(8), [[Some(7), Some(0)], [Some(1), Some(6)], [Some(5), Some(2)], [Some(3), Some(4)]]);
        assert_eq!(of(5), [[None, Some(0)], [Some(1), None], [None, Some(2)], [Some(3), Some(4)]]);
        assert_eq!(of(1), [[None, Some(0)], [None, None]]);
        assert_eq!(Sheets::Of(4).sides(5), [vec![Some(0), Some(1), Some(2), Some(3)], vec![Some(4), None, None, None]]);
    }
}
