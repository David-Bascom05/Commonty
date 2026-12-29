//! Whole sheets: put in, named anew, moved and taken out. What says a sheet's
//! name in the file says the new one, and what meant one that is gone says
//! #REF!, as in Excel. The workbook is written anew so and opened again, as for
//! rows and columns (shift.rs); undo goes back to what was before
use crate::book::{Book, Changed, Key};
use crate::follow::{before, named};
use crate::formula::{cut, Expr, Part};
use crate::graph::Around;
use crate::load::links;
use crate::package::Package;
use crate::save::{without, without_chain, TYPES};
use crate::shift::HELD;
use crate::tree::{changed, Do, Node};
use crate::xml::{escaped, Tags};
use crate::{Refused, DAMAGED};
use std::collections::{BTreeMap, BTreeSet, HashSet};

const NOT_KNOWN: Refused = Refused("This file has something in it that can't follow here. Open it in Excel to change its sheets.");
const SEVERAL: Refused = Refused("A formula in this file goes over several sheets, which can't follow here. Open it in Excel to change its sheets.");
const LOST: Refused = Refused("This can't be done safely here: read again, a cell was not the same. Nothing was changed.");
const NONE: Refused = Refused("There is no such sheet.");
/// functions that are told a sheet in a text, or tell it
const BY_TEXT: [&str; 2] = ["INDIRECT", "CELL"];
/// letters in a name, as Excel counts them
const LONGEST: usize = 31;

/// What is done to a sheet, each by where it stands among all of the file
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tab {
    /// an empty one right after this one, named as Excel would
    Add { after: usize },
    Rename { sheet: usize, name: String },
    /// to right before another, or to the end
    Move { sheet: usize, to: Option<usize> },
    Delete { sheet: usize },
}

/// Why a sheet can't be called so
fn named_well(name: &str) -> Result<(), Refused> {
    if name.trim().is_empty() {
        return Err(Refused("A sheet needs a name."));
    }
    if name.encode_utf16().count() > LONGEST {
        return Err(Refused("A sheet's name can have 31 characters at most."));
    }
    if name.contains(|c: char| c.is_control() || ":\\/?*[]".contains(c)) {
        return Err(Refused("A sheet's name can't have any of these in it: \\ / ? * [ ] :"));
    }
    if name.starts_with('\'') || name.ends_with('\'') {
        return Err(Refused("A sheet's name can't begin or end with an apostrophe."));
    }
    if name.eq_ignore_ascii_case("history") {
        return Err(Refused("Excel keeps the name History for itself."));
    }
    Ok(())
}

/// A sheet by its old name, in small letters, and by its new one; None: it is gone
struct Renames<'a> {
    old: &'a str,
    new: Option<&'a str>,
    /// the tables that go with it
    tables: HashSet<&'a str>,
}

impl Renames<'_> {
    /// A formula's text; None where it stays
    fn formula(&self, s: &str) -> Result<Option<String>, Refused> {
        if !s.contains('!') && self.tables.is_empty() {
            return Ok(None);
        }
        let Some(parts) = cut(s) else {
            // one that can't be read stays as it is, if it can't mean this sheet
            return if !self.old.is_empty() && s.to_lowercase().contains(self.old) { Err(NOT_KNOWN) } else { Ok(None) };
        };
        let text = |i: usize| parts.get(i).map_or("", |p| &s[p.from..p.to]);
        let past = |mut i: usize| {
            while parts.get(i).is_some_and(|p| p.part == Part::Space) {
                i += 1;
            }
            i
        };
        let (mut out, mut i, mut other) = (String::with_capacity(s.len() + 16), 0, false);
        while i < parts.len() {
            let t = text(i);
            if matches!(parts[i].part, Part::Table | Part::Name) && self.tables.contains(&*t.split('[').next().unwrap_or_default().to_lowercase()) {
                return Err(Refused("Formulas on other sheets use a table of this one, so it can't be deleted here."));
            }
            if parts[i].part != Part::Sheet || named(t).as_deref() != Some(self.old) {
                if parts[i].part == Part::Sheet && !t.contains('[') && t.contains(':') {
                    return Err(SEVERAL);
                }
                out.push_str(t);
                i += 1;
                continue;
            }
            other = true;
            i += 1;
            if let Some(new) = self.new {
                out.push_str(&before(new));
                continue;
            }
            // with what it said of the sheet: a cell or two, lines, a name
            out.push_str("#REF!");
            let at = past(i);
            if !parts.get(at).is_some_and(|p| matches!(p.part, Part::Cell | Part::Whole | Part::Name | Part::Error)) {
                continue;
            }
            i = at + 1;
            let colon = past(i);
            let to = past(colon + 1);
            if parts[at].part == Part::Cell && text(colon) == ":" && parts.get(to).is_some_and(|p| p.part == Part::Cell) {
                i = to + 1;
            }
        }
        Ok(other.then_some(out))
    }

    /// An element that says a formula, or a sheet's name by itself
    fn element(&self, n: &Node, xml: &str) -> Result<Do, Refused> {
        let mut out = Do::default();
        let says = matches!(n.tag.name, "f" | "formula" | "formula1" | "formula2" | "sqref" | "calculatedColumnFormula" | "totalsRowFormula" | "definedName" | "FmlaLink" | "FmlaRange" | "FmlaTxbx" | "FmlaGroup");
        if says && n.kids.is_empty() {
            out.words = self.formula(&n.words(xml)?)?;
        }
        let keys: &[&'static str] = match n.tag.name {
            "cfvo" => &["val"],
            "hyperlink" => &["location"],
            _ => &["textlink", "fmlaLink", "fmlaRange", "fmlaTxbx", "fmlaGroup"],
        };
        for k in keys {
            let Some(v) = n.tag.attr(k) else { continue };
            // (a link that is no place in the file is not a formula)
            let new = if *k == "location" { self.formula(&v).ok().flatten() } else { self.formula(&v)? };
            out.attrs.extend(new.map(|new| (*k, Some(new))));
        }
        if let (true, Some(new)) = (matches!(n.tag.name, "worksheetSource" | "dataRef") && n.tag.attr("id").is_none() && n.tag.attr("sheet").is_some_and(|s| s.to_lowercase() == self.old), self.new) {
            out.attrs.push(("sheet", Some(new.into())));
        }
        Ok(out)
    }

    /// A file that has cells: those by themselves, for there may be millions
    fn sheet(&self, xml: &str) -> Result<Option<String>, Refused> {
        let (mut out, mut done, mut t, mut inside) = (String::new(), 0, Tags::new(xml), false);
        while let Some(tag) = t.next()? {
            if tag.name == "sheetData" {
                inside = tag.open && !tag.close;
            }
            if !inside || tag.name != "f" || !tag.open || tag.close {
                continue;
            }
            let mut words = Tags::new(xml);
            words.at = tag.to;
            let Some(new) = self.formula(&words.words()?)? else { continue };
            out.push_str(&xml[done..tag.to]);
            out.push_str(&escaped(&new));
            out.push_str(&format!("</{}f>", tag.prefix));
            done = t.past(&tag)?;
        }
        let cells = (done > 0).then(|| out + &xml[done..]);
        Ok(changed(cells.as_deref().unwrap_or(xml), "sheetData", &mut |n| self.element(n, cells.as_deref().unwrap_or(xml)))?.or(cells))
    }
}

// all files that can be come to from the first one, but by way of `without`
pub(crate) fn reached(p: &Package, without: Option<&str>) -> Result<BTreeSet<String>, Refused> {
    let (mut seen, mut todo) = (BTreeSet::new(), vec![String::new()]);
    while let Some(f) = todo.pop() {
        for (_, to) in links(p, &f)?.into_values() {
            let to = to.to_lowercase();
            if p.has(&to) && without != Some(&*to) && seen.insert(to.clone()) {
                todo.push(to);
            }
        }
    }
    Ok(seen)
}
pub(crate) fn rels_of(file: &str) -> String {
    let (dir, name) = file.rsplit_once('/').unwrap_or(("", file));
    format!("{dir}/_rels/{name}.rels").trim_start_matches('/').to_string()
}
// one more at the end of a file's outer element
pub(crate) fn within(xml: &str, one: &dyn Fn(&str) -> String) -> Result<String, Refused> {
    let mut t = Tags::new(xml);
    let root = t.next()?.filter(|t| t.open).ok_or(DAMAGED)?;
    if root.close {
        return Ok(format!("{}{}{}</{}{}>{}", &xml[..root.from], root.with(&[], false), one(root.prefix), root.prefix, root.name, &xml[root.to..]));
    }
    let at = xml.rfind("</").ok_or(DAMAGED)?;
    Ok(format!("{}{}{}", &xml[..at], one(root.prefix), &xml[at..]))
}

struct Tabs<'a> {
    book: &'a Book,
    what: &'a Tab,
    /// where each sheet was that is there now; None for one that is new
    order: Vec<Option<usize>>,
    name: String,
}

impl Tabs<'_> {
    fn now(&self, was: usize) -> Option<usize> {
        self.order.iter().position(|x| *x == Some(was))
    }
    fn renames(&self) -> Option<Renames<'_>> {
        let old = |s: usize| &*self.book.sheets[s].low;
        match self.what {
            Tab::Add { .. } => None,
            // (none is called so: only what goes over several is found)
            Tab::Move { .. } => Some(Renames { old: "", new: None, tables: HashSet::new() }),
            Tab::Rename { sheet, .. } => Some(Renames { old: old(*sheet), new: Some(&self.name), tables: HashSet::new() }),
            Tab::Delete { sheet } => Some(Renames { old: old(*sheet), new: None, tables: self.book.tables.iter().filter(|t| t.sheet == *sheet).map(|t| &*t.name).collect() }),
        }
    }

    /// The workbook's own file: its list of sheets, names, and which is open
    fn workbook(&self, xml: &str, fresh: Option<&str>) -> Result<String, Refused> {
        let renames = self.renames();
        let hidden = Held::default();
        let new = changed(xml, "", &mut |n| Ok(match n.tag.name {
            "workbookProtection" if n.tag.on("lockStructure") == Some(true) => return Err(Refused("The sheets of this file are protected in Excel, so they can't be added, renamed, moved or deleted here.")),
            "customWorkbookView" if matches!(self.what, Tab::Delete { .. }) => return Err(NOT_KNOWN),
            "sheets" => {
                let all: Vec<&Node> = n.kids.iter().filter(|k| k.tag.name == "sheet").collect();
                if all.len() != self.book.sheets.len() || all.len() != n.kids.len() {
                    return Err(NOT_KNOWN);
                }
                let hides = |i: usize| all[i].tag.attr("state").is_some_and(|s| s != "visible");
                hidden.set(self.order.iter().map(|x| x.is_some_and(hides)).collect());
                if !hidden.any_shown() {
                    return Err(Refused("This is the only sheet that is shown. A file needs one."));
                }
                let mut out = n.tag.with(&[], false);
                for x in &self.order {
                    match (x, fresh) {
                        (Some(i), _) if matches!(self.what, Tab::Rename { sheet, .. } if sheet == i) => out.push_str(&all[*i].tag.with(&[("name", Some(self.name.clone()))], true)),
                        (Some(i), _) => out.push_str(all[*i].whole(xml)),
                        (None, Some(id)) => {
                            let one = &all.first().ok_or(DAMAGED)?.tag;
                            let number = all.iter().filter_map(|k| k.tag.num("sheetId")).max().unwrap_or(0).checked_add(1).ok_or(DAMAGED)?;
                            let key = one.full("id").ok_or(DAMAGED)?;
                            out.push_str(&one.with(&[("name", Some(self.name.clone())), ("sheetId", Some(number.to_string())), (key, Some(id.into())), ("state", None)], true));
                        }
                        (None, None) => return Err(DAMAGED),
                    }
                }
                out.push_str(&format!("</{}sheets>", n.tag.prefix));
                Do { xml: Some(out), ..Do::default() }
            }
            "definedName" => {
                let mut out = renames.as_ref().map_or(Ok(Do::default()), |r| r.element(n, xml))?;
                if let Some(of) = n.tag.num("localSheetId") {
                    match self.now(of as usize) {
                        Some(i) => out.attrs.push(("localSheetId", Some(i.to_string()))),
                        None => return Ok(Do { gone: true, ..Do::default() }),
                    }
                }
                out
            }
            _ => Do::default(),
        }))?.unwrap_or_else(|| xml.into());
        // the one that was open still is, or the next one that is shown. It
        // stands before the sheets are said, so it is done after them
        let next = |was: usize| {
            let i = self.now(was).unwrap_or(was).min(self.order.len() - 1);
            (i..self.order.len()).chain((0..i).rev()).find(|i| hidden.shown(*i)).unwrap_or(0)
        };
        Ok(changed(&new, "", &mut |n| {
            if n.tag.name != "workbookView" {
                return Ok(Do::default());
            }
            let mut out = Do::default();
            for k in ["activeTab", "firstSheet"] {
                let was = n.tag.num(k).unwrap_or(0) as usize;
                let to = next(was);
                if to != was {
                    out.attrs.push((k, Some(to.to_string())));
                }
            }
            Ok(out)
        })?.unwrap_or(new))
    }

    /// The package with this done
    fn bytes(&self) -> Result<Vec<u8>, Refused> {
        let (p, book) = (&self.book.package, self.book);
        if ["xl/revisions/", "xl/macrosheets/", "xl/dialogsheets/"].iter().any(|d| p.any(d)) {
            return Err(NOT_KNOWN);
        }
        let (mut out, mut fresh) = (BTreeMap::new(), BTreeMap::new());
        without_chain(p, &book.main, &mut out)?;
        let gone = match self.what {
            Tab::Delete { sheet } => {
                let file = book.sheets[*sheet].file.as_ref().ok_or(NONE)?.to_lowercase();
                if links(p, &file)?.values().any(|(k, _)| matches!(&**k, "pivotTable" | "slicer" | "timeline")) {
                    return Err(Refused("There is a pivot table on this sheet, so it can't be deleted here."));
                }
                reached(p, None)?.difference(&reached(p, Some(&file))?).cloned().collect()
            }
            _ => BTreeSet::new(),
        };
        let text = |out: &BTreeMap<String, Option<String>>, name: &str| out.get(name).cloned().flatten().map_or_else(|| p.text(name), Ok);
        let rels = rels_of(&book.main);
        let mut id = None;
        if matches!(self.what, Tab::Add { .. }) {
            let file = (1..).map(|n| format!("xl/worksheets/sheet{n}.xml")).find(|f| !p.has(f) && !p.has(&rels_of(f))).ok_or(DAMAGED)?;
            let had = text(&out, &rels)?;
            let of = links(p, &book.main)?;
            let one = (1..).map(|n| format!("rId{n}")).find(|i| !had.contains(&format!("\"{i}\"")) && !had.contains(&format!("'{i}'"))).ok_or(DAMAGED)?;
            // of the same kind as the others, which there are two ways to say
            let mut t = Tags::new(&had);
            let mut like = None;
            while let Some(tag) = t.next()? {
                if tag.name == "Relationship" && tag.attr("Id").and_then(|i| of.get(&*i)).is_some_and(|(k, _)| k == "worksheet") {
                    like = Some(tag.with(&[("Id", Some(one.clone())), ("Target", Some(format!("/{file}")))], true));
                    break;
                }
            }
            let like = like.ok_or(NOT_KNOWN)?;
            out.insert(rels.clone(), Some(within(&had, &|_| like.clone())?));
            let kind = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
            out.insert(TYPES.into(), Some(within(&text(&out, TYPES)?, &|x| format!("<{x}Override PartName=\"/{file}\" ContentType=\"{kind}\"/>"))?));
            let strict = p.text(&book.main)?.contains("http://purl.oclc.org/ooxml/spreadsheetml/main");
            let space = if strict { "http://purl.oclc.org/ooxml/spreadsheetml/main" } else { "http://schemas.openxmlformats.org/spreadsheetml/2006/main" };
            fresh.insert(file, format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"{space}\"><sheetData/></worksheet>"));
            id = Some(one);
        }
        if let Some(r) = &self.renames() {
            for name in p.names() {
                if gone.contains(&name) || name.contains("/_rels/") || !name.starts_with("xl/") {
                    continue;
                }
                let is_sheet = book.sheets.iter().any(|s| s.file.as_ref().is_some_and(|f| f.to_lowercase() == name));
                let new = if is_sheet {
                    let xml = p.text(&name)?;
                    if xml.contains('!') || !r.tables.is_empty() { r.sheet(&xml)? } else { None }
                } else if ["xl/drawings/", "xl/charts/", "xl/tables/", "xl/ctrlprops/", "xl/pivotcache/pivotcachedefinition"].iter().any(|d| name.starts_with(d)) && (name.ends_with(".xml") || name.ends_with(".vml")) {
                    let xml = p.text(&name)?;
                    if name.ends_with(".vml") && !xml.contains("Fmla") { None } else { changed(&xml, "", &mut |n| r.element(n, &xml))? }
                } else {
                    None
                };
                if let Some(new) = new {
                    out.insert(name, Some(new));
                }
            }
        }
        if let Tab::Delete { sheet } = self.what {
            let of = links(p, &book.main)?;
            let file = book.sheets[*sheet].file.as_ref().ok_or(NONE)?;
            let ids: HashSet<&str> = of.iter().filter(|(_, (_, f))| f == file).map(|(i, _)| &**i).collect();
            out.insert(rels.clone(), Some(without(&text(&out, &rels)?, "Relationship", &|t| t.attr("Id").is_some_and(|i| ids.contains(&*i)))?));
            out.insert(TYPES.into(), Some(without(&text(&out, TYPES)?, "Override", &|t| t.attr("PartName").is_some_and(|n| gone.contains(&n.trim_start_matches('/').to_lowercase())))?));
            for f in &gone {
                for f in [f.clone(), rels_of(f)] {
                    if p.has(&f) {
                        out.insert(f, None);
                    }
                }
            }
            if let Some((name, xml)) = self.texts(*sheet)? {
                out.insert(name, Some(xml));
            }
        }
        out.insert(book.main.clone(), Some(self.workbook(&p.text(&book.main)?, id.as_deref())?));
        p.grown(&out, &fresh)
    }

    /// The texts all sheets share, without those only the one that is gone had:
    /// the file may be given to somebody who is not to read them
    fn texts(&self, gone: usize) -> Result<Option<(String, String)>, Refused> {
        let (p, book) = (&self.book.package, self.book);
        let Some(list) = crate::load::of_kind(&links(p, &book.main)?, "sharedStrings").filter(|f| p.has(f)) else { return Ok(None) };
        let (mut its, mut others) = (HashSet::new(), HashSet::new());
        for (s, sheet) in book.sheets.iter().enumerate() {
            let Some(file) = &sheet.file else { continue };
            let xml = p.text(file)?;
            let (mut t, mut shared) = (Tags::new(&xml), false);
            while let Some(tag) = t.next()? {
                match tag.name {
                    "c" if tag.open => shared = tag.attr("t").as_deref() == Some("s"),
                    "v" if tag.open && !tag.close && shared => {
                        if let Ok(n) = t.words()?.trim().parse::<usize>() {
                            if s == gone { its.insert(n) } else { others.insert(n) };
                        }
                    }
                    _ => {}
                }
            }
        }
        let xml = p.text(&list)?;
        let (mut out, mut done, mut n, mut t) = (String::with_capacity(xml.len()), 0, 0, Tags::new(&xml));
        while let Some(tag) = t.next()? {
            if tag.name != "si" || !tag.open {
                continue;
            }
            let end = t.past(&tag)?;
            if its.contains(&n) && !others.contains(&n) {
                out.push_str(&xml[done..tag.from]);
                out.push_str(&format!("<{0}si><{0}t></{0}t></{0}si>", tag.prefix));
                done = end;
            }
            n += 1;
        }
        out.push_str(&xml[done..]);
        Ok((done > 0).then_some((list, out)))
    }
}

/// Which of the sheets as they are to be are hidden, told while they are listed
#[derive(Default)]
struct Held(std::cell::RefCell<Vec<bool>>);
impl Held {
    fn set(&self, all: Vec<bool>) {
        *self.0.borrow_mut() = all;
    }
    fn shown(&self, i: usize) -> bool {
        self.0.borrow().get(i) == Some(&false)
    }
    fn any_shown(&self) -> bool {
        self.0.borrow().iter().any(|h| !h)
    }
}

impl Book {
    /// A sheet put in, named, moved or taken out. The page reads the file of
    /// `Changed` anew; its `at` is on the sheet to be looked at then
    pub fn tab(&mut self, what: &Tab, now: f64) -> Result<Changed, Refused> {
        let there = |s: usize| self.sheets.get(s).filter(|s| s.file.is_some()).ok_or(NONE);
        let mut order: Vec<Option<usize>> = (0..self.sheets.len()).map(Some).collect();
        let taken = |low: &str, but: Option<usize>| self.sheets.iter().enumerate().any(|(i, s)| Some(i) != but && s.low == low);
        // where to look once it is done, and once it is undone
        let (at, back, name) = match what {
            Tab::Add { after } => {
                there(*after)?;
                order.insert(after + 1, None);
                let name = (1..).map(|n| format!("Sheet{n}")).find(|n| !taken(&n.to_lowercase(), None)).ok_or(DAMAGED)?;
                (after + 1, *after, name)
            }
            Tab::Rename { sheet, name } => {
                if there(*sheet)?.name == *name {
                    return Ok(self.told(&[]));
                }
                named_well(name)?;
                if taken(&name.to_lowercase(), Some(*sheet)) {
                    return Err(Refused("There is a sheet of that name already, or a hidden one."));
                }
                (*sheet, *sheet, name.clone())
            }
            Tab::Move { sheet, to } => {
                there(*sheet)?;
                if to.is_some_and(|t| t >= order.len()) {
                    return Err(NONE);
                }
                if *to == Some(*sheet) {
                    return Ok(self.told(&[]));
                }
                order.remove(*sheet);
                let at = to.map_or(order.len(), |t| t - usize::from(t > *sheet));
                order.insert(at, Some(*sheet));
                if at == *sheet {
                    return Ok(self.told(&[]));
                }
                (at, *sheet, String::new())
            }
            Tab::Delete { sheet } => {
                there(*sheet)?;
                order.remove(*sheet);
                ((*sheet).min(order.len().saturating_sub(1)), *sheet, String::new())
            }
        };
        let mid = Book::open(self.bytes()?).map_err(|_| LOST)?;
        let tabs = Tabs { book: &mid, what, order, name };
        let mut new = Book::open(tabs.bytes()?).map_err(|_| LOST)?;
        if !tabs.held(&new) {
            return Err(LOST);
        }
        // the one looked at next can be: it is no chart
        let at = (at..new.sheets.len()).chain((0..at).rev()).find(|i| new.sheets[*i].file.is_some()).unwrap_or(0);
        let mut dirty = BTreeSet::new();
        if let Tab::Rename { .. } | Tab::Delete { .. } = what {
            let gone = if let Tab::Delete { sheet } = what { Some(*sheet) } else { None };
            let around = Around { sheets: &mid.sheets, names: &mid.names, tables: &mid.tables };
            // a sheet said in a text, by itself or by way of a name; and once
            // one is gone, a name that can't be read
            let says = |e: &Expr, by: &HashSet<&str>| {
                let mut yes = false;
                e.each(&mut |e| yes = yes || matches!(e, Expr::Call(n, _) if BY_TEXT.contains(&&**n)) || matches!(e, Expr::Name(n) if by.contains(&*n.to_uppercase())));
                yes
            };
            let mut by: HashSet<&str> = HashSet::new();
            loop {
                let more: Vec<&str> = mid.names.iter().filter(|((_, n), e)| !by.contains(&**n) && e.as_ref().map_or(gone.is_some(), |e| says(e, &by))).map(|((_, n), _)| &**n).collect();
                if more.is_empty() {
                    break;
                }
                by.extend(more);
            }
            for (key, x) in mid.formulas_in() {
                let f = &mid.formulas[x.formula as usize];
                let reads = around.reads(f.tree.as_ref(), f.over.map_or(key, |a| (key.0, a.top, a.left)));
                // (what can't be read here but is another now)
                let other = || reads.all && gone.is_some() && tabs.now(key.0).is_some_and(|s| mid.formula(key.0, key.1, key.2) != new.formula(s, key.1, key.2));
                if f.tree.as_ref().is_some_and(|t| says(t, &by)) || reads.areas.iter().any(|(s, _)| Some(*s) == gone) || other() {
                    dirty.insert(key);
                }
            }
        }
        let to = |(s, r, c): Key| tabs.now(s).map(|s| (s, r, c));
        self.carry(&mut new, dirty, &to, now)?;
        self.became(new, (at, 0, 0));
        self.back_at((back, 0, 0));
        while self.held_cells() > HELD && self.forget() {}
        Ok(self.whole(Some((at, 0, 0))))
    }
}

impl Tabs<'_> {
    // whether `new` has the sheets of this book as they are to be, cell by cell
    fn held(&self, new: &Book) -> bool {
        new.sheets.len() == self.order.len() && self.order.iter().zip(&new.sheets).all(|(was, s)| {
            let Some(i) = was else { return s.name == self.name && s.file.is_some() && s.columns.is_empty() };
            let old = &self.book.sheets[*i];
            let name = if matches!(self.what, Tab::Rename { sheet, .. } if sheet == i) { &self.name } else { &old.name };
            s.name == *name && s.file.is_some() == old.file.is_some() && s.columns.len() == old.columns.len() && s.columns.iter().zip(&old.columns).all(|(a, b)| {
                a.rows == b.rows && a.cells.iter().zip(&b.cells).all(|(a, b)| (&a.value, a.style, a.formula != 0) == (&b.value, b.style, b.formula != 0))
            })
        })
    }
}
