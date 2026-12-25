//! Pages turned, taken out and put in another order.
use crate::rewrite::rewrite;
use crate::append::{append, check, may_append, Clean};
use crate::Refused;
use commonty_pdf::{Cancel, Dict, Document, Name, ObjId, Object, Page};
use std::collections::{BTreeMap, HashSet};

/// A page of the file as it is to be: which one, and how far it is turned
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    /// its place in the file, from 0
    pub page: usize,
    /// clockwise from how the file has it, in quarters: 0 to 3
    pub quarters: u8,
}

/// The pages a file is to have. A value: undo is the one before it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrangement {
    of: usize,
    pages: Vec<Placed>,
}

impl Arrangement {
    /// The pages of a file that has `count`, as they are
    pub fn of(count: usize) -> Arrangement {
        Arrangement { of: count, pages: (0..count).map(|page| Placed { page, quarters: 0 }).collect() }
    }
    /// Pages chosen somewhere else (a window). None when a page is not one of
    /// the file's `count`, is there twice, or none is left
    pub fn placed(count: usize, pages: Vec<Placed>) -> Option<Arrangement> {
        let mut seen = HashSet::new();
        let fits = !pages.is_empty() && pages.iter().all(|p| p.page < count && p.quarters < 4 && seen.insert(p.page));
        fits.then_some(Arrangement { of: count, pages })
    }
    pub fn pages(&self) -> &[Placed] {
        &self.pages
    }
    /// Turns the page at `at` clockwise by quarters (back when negative).
    /// This and the two below: false when it cannot be done, and nothing changed
    pub fn rotate(&mut self, at: usize, quarters: i32) -> bool {
        let Some(p) = self.pages.get_mut(at) else { return false };
        p.quarters = (i32::from(p.quarters) + quarters.rem_euclid(4)).rem_euclid(4) as u8;
        true
    }
    /// Takes out the page at `at`; never the last one left
    pub fn delete(&mut self, at: usize) -> bool {
        let can = at < self.pages.len() && self.pages.len() > 1;
        if can {
            self.pages.remove(at);
        }
        can
    }
    /// Moves the page at `from` so that it stands at `to`
    pub fn reorder(&mut self, from: usize, to: usize) -> bool {
        let can = from < self.pages.len() && to < self.pages.len();
        if can {
            let p = self.pages.remove(from);
            self.pages.insert(to, p);
        }
        can
    }
}

/// Whether `save` takes this file at all: asked before anyone arranges its
/// pages for nothing. A page that cannot be written anew is still found at the save
pub fn may_save(doc: &Document, cancel: &Cancel) -> Result<(), Refused> {
    may_append(doc)?;
    whole_tree(doc, cancel).map(drop)
}

/// `doc` with its pages as `to` has them, already read back: its `data()` is
/// what to keep. It begins with every byte of `doc`, unless a page was taken
/// out: then it is written anew, without what only that page used
pub fn save(doc: &Document, to: &Arrangement, cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let (root, pages) = whole_tree(doc, cancel)?;
    if to.of != pages.len() || to.pages.is_empty() {
        return Err(Refused::OtherFile);
    }
    // an update would leave what was on a page in the file
    if to.pages.len() < pages.len() {
        return rewrite(doc, root, &pages, &to.pages, HashSet::new(), cancel);
    }
    let changed = changes(doc, root, &pages, to, cancel)?;
    if changed.is_empty() {
        return Err(Refused::Unchanged);
    }
    cancel.check()?;
    let new = Document::open(append(doc, &changed), doc.limits().clone(), cancel)?;
    check(doc, &new, &changed)?;
    let got = whole_tree(&new, cancel).map_err(|_| Refused::ReadBack("its pages"))?.1;
    let same = got.len() == to.pages.len() && got.iter().zip(&to.pages).all(|(g, p)| same_page(g, &pages[p.page], p.quarters));
    if !same {
        return Err(Refused::ReadBack("its pages"));
    }
    Ok(new)
}

pub fn turned(page: &Page, quarters: u8) -> i32 {
    (page.rotate + i32::from(quarters) * 90) % 360
}

// all a page is, but where it hangs and how it is turned
fn same_page(got: &Page, was: &Page, quarters: u8) -> bool {
    let rest = |p: &Page| -> Dict { p.dict.iter().filter(|(k, _)| **k != *"Parent" && **k != *"Rotate").map(|(k, v)| (k.clone(), v.clone())).collect() };
    got.id == was.id && got.rotate == turned(was, quarters) && got.media_box == was.media_box && got.crop_box == was.crop_box && rest(got) == rest(was)
}

fn changes(doc: &Document, root: ObjId, pages: &[Page], to: &Arrangement, cancel: &Cancel) -> Result<BTreeMap<u32, Object>, Refused> {
    let mut out = BTreeMap::new();
    let mut clean = Clean::new(doc, cancel);
    let mut put = |id: ObjId, d: Dict| {
        out.insert(id.num, Object::Dict(d));
        if clean.is(id.num) { Ok(()) } else { Err(Refused::Damaged("an object to change was not read whole")) }
    };
    let moved = to.pages.len() != pages.len() || to.pages.iter().enumerate().any(|(i, p)| i != p.page);
    for p in &to.pages {
        cancel.check()?;
        let page = &pages[p.page];
        let own = dict_of(doc, page.id)?;
        // a page that leaves its node takes along what it had from it
        let hangs_elsewhere = moved && own.get(&Name::new("Parent")) != Some(&Object::Ref(root));
        if !hangs_elsewhere && p.quarters == 0 {
            continue;
        }
        let mut d = if hangs_elsewhere { page.dict.clone() } else { own };
        if hangs_elsewhere {
            d.insert(Name::new("Parent"), Object::Ref(root));
        }
        if p.quarters != 0 {
            d.insert(Name::new("Rotate"), Object::Int(turned(page, p.quarters).into()));
        }
        put(page.id, d)?;
    }
    if moved {
        let mut d = dict_of(doc, root)?;
        d.insert(Name::new("Kids"), Object::Array(to.pages.iter().map(|p| Object::Ref(pages[p.page].id)).collect()));
        d.insert(Name::new("Count"), Object::Int(to.pages.len() as i64));
        put(root, d)?;
    }
    Ok(out)
}

pub fn dict_of(doc: &Document, id: ObjId) -> Result<Dict, Refused> {
    match &*doc.get(id)? {
        Object::Dict(d) => Ok(d.clone()),
        _ => Err(Refused::Damaged("a page is no dictionary")),
    }
}

// The root of the page tree and every page, only when no node was read
// round: a reader skips a kid it cannot read, a writer would lose it for good
pub fn whole_tree(doc: &Document, cancel: &Cancel) -> Result<(ObjId, Vec<Page>), Refused> {
    const HOLE: Refused = Refused::Damaged("its page tree has a hole");
    let pages = doc.pages(cancel)?;
    let root = doc.catalog()?.as_dict().and_then(|d| d.get(&Name::new("Pages"))).and_then(Object::as_ref).ok_or(HOLE)?;
    let ids: HashSet<ObjId> = pages.iter().map(|p| p.id).collect();
    let (mut seen, mut leaves, mut todo) = (HashSet::new(), 0, vec![root]);
    while let Some(id) = todo.pop() {
        cancel.check()?;
        // the generation too: a reference to an older object of that number is to nothing
        if !seen.insert(id.num) || doc.locate(id.num).is_none_or(|l| l.id != id) {
            return Err(HOLE);
        }
        let d = dict_of(doc, id).map_err(|_| HOLE)?;
        match doc.dict_get(&d, "Kids").as_deref() {
            Some(Object::Array(kids)) => {
                for k in kids {
                    todo.push(k.as_ref().ok_or(HOLE)?);
                }
            }
            Some(_) => return Err(HOLE),
            None if ids.contains(&id) && doc.dict_get(&d, "Type").is_none_or(|t| t.as_name().is_none_or(|n| n != "Pages")) => leaves += 1,
            None => return Err(HOLE),
        }
    }
    if leaves == 0 || leaves != pages.len() {
        return Err(HOLE);
    }
    Ok((root, pages))
}
