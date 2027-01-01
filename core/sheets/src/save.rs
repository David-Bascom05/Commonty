//! The file written anew: only changed cells are put into their sheet, and
//! every other byte of the sheet, and every other file of the package, stays.
//! A result out of date is taken out: none is better than a wrong one, and
//! Excel and LibreOffice work it out when they open the file. Only that of a
//! function not known here stays as it was last saved. What was made is
//! read back and compared before anyone gets it
use crate::book::{Book, Cell, Column};
use crate::formula::{letters, Area};
use crate::load::{links, of_kind};
use crate::package::Package;
use crate::xml::{cell_text, escaped, Tag, Tags};
use crate::{Refused, Value, DAMAGED};
use std::collections::{BTreeMap, HashSet};

const LOST: Refused = Refused("This spreadsheet can't be saved safely: read again, it was not the same. Nothing was changed in the file.");
pub(crate) const TYPES: &str = "[Content_Types].xml";

enum Sum {
    None,
    /// as it stands in the file
    Same,
    Text(String),
}
struct Edit {
    cell: Cell,
    /// what was last saved stays, though it is out of date
    kept: bool,
    /// only its look is another: all that is in it stays, letter by letter
    look: bool,
    sum: Sum,
}

impl Book {
    /// The file as it is now
    pub fn save(&self) -> Result<Vec<u8>, Refused> {
        let out = self.bytes()?;
        let new = Book::open(out.clone()).map_err(|_| LOST)?;
        if !self.same(&new) || (self.has_new_looks() && !self.styles.same(&new.styles)) {
            return Err(LOST);
        }
        Ok(out)
    }
    fn has_new_looks(&self) -> bool {
        self.first.iter().any(|((s, r, c), was)| self.sheets[*s].get(*r, *c).is_some_and(|x| Some(x) != was.as_ref() && self.styles.is_new(x.style)))
    }

    pub(crate) fn bytes(&self) -> Result<Vec<u8>, Refused> {
        let mut edits: Vec<BTreeMap<(u32, u32), Edit>> = self.sheets.iter().map(|_| BTreeMap::new()).collect();
        // formulas other cells share, whose own cell has lost it
        let (mut lost, mut chain, mut looks) = (HashSet::new(), false, false);
        for ((s, r, c), was) in &self.first {
            let now = self.sheets[*s].get(*r, *c);
            if now == was.as_ref() {
                continue;
            }
            let (old, new) = (was.as_ref().map_or(0, |c| c.formula), now.map_or(0, |c| c.formula));
            let kept = now.is_some_and(|c| self.keeps(c));
            if kept && now.zip(was.as_ref()).is_some_and(|(n, w)| (n.formula, n.style, &n.value) == (w.formula, w.style, &w.value)) {
                continue;
            }
            if old != new {
                chain = true;
                let f = &self.formulas[old as usize];
                if old != 0 && f.shared.is_some() && f.at == (*r, *c) {
                    lost.insert((*s, old));
                }
            }
            let sum = if new == 0 { Sum::None } else if new == old { Sum::Same } else { Sum::Text(self.text_of(new, *r, *c)) };
            let cell = now.cloned().unwrap_or_default();
            let look = (kept || !cell.stale) && was.as_ref().is_some_and(|w| Cell { style: cell.style, ..w.clone() } == cell);
            looks = looks || self.styles.is_new(cell.style);
            edits[*s].insert((*r, *c), Edit { cell, kept, look, sum });
        }
        for (s, f) in lost {
            for (c, column) in self.sheets[s].columns.iter().enumerate() {
                for (r, cell) in column.rows.iter().zip(&column.cells).filter(|(_, x)| x.formula == f) {
                    let at = (*r, c as u32);
                    edits[s].insert(at, Edit { cell: cell.clone(), kept: self.keeps(cell), look: false, sum: Sum::Text(self.text_of(f, at.0, at.1)) });
                }
            }
        }

        let mut files: BTreeMap<String, Option<String>> = BTreeMap::new();
        for (s, edits) in edits.into_iter().enumerate().filter(|(_, e)| !e.is_empty()) {
            let file = self.sheets[s].file.as_ref().ok_or(DAMAGED)?;
            files.insert(file.clone(), Some(put(&self.package.text(file)?, edits)?));
        }
        if looks {
            let file = self.styles_file.as_ref().ok_or(DAMAGED)?;
            files.insert(file.clone(), Some(self.styles.write(&self.package.text(file)?)?));
        }
        if self.is_stale() {
            files.insert(self.main.clone(), Some(worked_out_on_opening(&self.package.text(&self.main)?)?));
        }
        if chain {
            without_chain(&self.package, &self.main, &mut files)?;
        }
        self.package.with(&files)
    }

    fn same(&self, new: &Book) -> bool {
        let one = |s: usize, r: u32, c: u32| {
            let (old, new_) = (self.sheets[s].get(r, c).cloned().unwrap_or_default(), new.sheets[s].get(r, c).cloned().unwrap_or_default());
            let sum = |b: &Book, x: &Cell| (x.formula != 0).then(|| b.text_of(x.formula, r, c));
            (if old.stale && !self.keeps(&old) { new_.value == Value::Empty } else { old.value == new_.value }) && old.style == new_.style && sum(self, &old) == sum(new, &new_)
        };
        let all = |book: &Book| book.sheets.iter().enumerate().all(|(s, x)| x.columns.iter().enumerate().all(|(c, Column { rows, .. })| rows.iter().all(|r| one(s, *r, c as u32))));
        self.sheets.len() == new.sheets.len() && all(self) && all(new)
    }
}

// the order Excel last worked them out in names a cell without a formula:
// Excel calls such a file broken, and makes the list anew
pub(crate) fn without_chain(package: &Package, main: &str, files: &mut BTreeMap<String, Option<String>>) -> Result<(), Refused> {
    let Some(list) = of_kind(&links(package, main)?, "calcChain").filter(|f| package.has(f)) else { return Ok(()) };
    let (dir, file) = main.rsplit_once('/').unwrap_or(("", main));
    let rels = format!("{dir}/_rels/{file}.rels");
    let last = list.rsplit('/').next().unwrap_or_default();
    files.insert(rels.clone(), Some(without(&package.text(&rels)?, "Relationship", &|t| t.attr("Type").is_some_and(|k| k.ends_with("/calcChain")))?));
    files.insert(TYPES.into(), Some(without(&package.text(TYPES)?, "Override", &|t| t.attr("PartName").is_some_and(|p| p.ends_with(&format!("/{last}"))))?));
    files.insert(list, None);
    Ok(())
}

fn name((r, c): (u32, u32)) -> String {
    format!("{}{}", letters(c), r + 1)
}

// a cell as it goes into its sheet; `was`: whether it was there, `sum` its
// formula as it stands in the file
fn written(p: &str, at: (u32, u32), e: &Edit, was: bool, own: &str) -> String {
    let c = &e.cell;
    let sum = match &e.sum {
        Sum::None => String::new(),
        Sum::Same => own.to_string(),
        Sum::Text(s) => format!("<{p}f>{}</{p}f>", escaped(s)),
    };
    let (kind, value) = match &c.value {
        _ if c.stale && !e.kept => ("", String::new()),
        Value::Empty => ("", String::new()),
        Value::Number(n) => ("", format!("<{p}v>{}</{p}v>", if *n != 0.0 && !(1e-9..1e20).contains(&n.abs()) { format!("{n:E}") } else { n.to_string() })),
        Value::Bool(b) => (" t=\"b\"", format!("<{p}v>{}</{p}v>", u8::from(*b))),
        Value::Error(s) => (" t=\"e\"", format!("<{p}v>{}</{p}v>", escaped(s))),
        Value::Text(s) if !sum.is_empty() => (" t=\"str\"", format!("<{p}v>{}</{p}v>", cell_text(s))),
        // in the cell itself: the texts all sheets share stay as they are
        Value::Text(s) => (" t=\"inlineStr\"", format!("<{p}is><{p}t xml:space=\"preserve\">{}</{p}t></{p}is>", cell_text(s))),
    };
    if sum.is_empty() && value.is_empty() && c.style == 0 && !was {
        return String::new();
    }
    let style = if c.style == 0 { String::new() } else { format!(" s=\"{}\"", c.style) };
    if sum.is_empty() && value.is_empty() {
        return format!("<{p}c r=\"{}\"{style}/>", name(at));
    }
    format!("<{p}c r=\"{}\"{style}{kind}>{sum}{value}</{p}c>", name(at))
}

// a sheet with the changed cells in their places
fn put(xml: &str, mut edits: BTreeMap<(u32, u32), Edit>) -> Result<String, Refused> {
    let (mut out, mut done, mut t) = (String::with_capacity(xml.len() + 4096), 0, Tags::new(xml));
    let here = |e: &Edit| !matches!((&e.cell.value, &e.sum, e.cell.style), (Value::Empty, Sum::None, 0));
    let most = edits.iter().filter(|(_, e)| here(e)).fold((0, 0), |m, ((r, c), _)| (m.0.max(*r), m.1.max(*c)));
    // rows that are not in the file yet, before `until`
    let rows = |p: &str, edits: &mut BTreeMap<(u32, u32), Edit>, until: u32| {
        let later = edits.split_off(&(until, 0));
        let now = std::mem::replace(edits, later);
        let (mut out, mut open) = (String::new(), None);
        for (at, e) in now {
            let cell = written(p, at, &e, false, "");
            if cell.is_empty() {
                continue;
            }
            if open != Some(at.0) {
                if open.is_some() {
                    out.push_str(&format!("</{p}row>"));
                }
                out.push_str(&format!("<{p}row r=\"{}\">", at.0 + 1));
                open = Some(at.0);
            }
            out.push_str(&cell);
        }
        if open.is_some() {
            out.push_str(&format!("</{p}row>"));
        }
        out
    };
    let mut before: Option<u32> = None;
    while let Some(tag) = t.next()? {
        match tag.name {
            "dimension" if tag.open => {
                let Some(a) = tag.attr("ref").and_then(|r| Area::read(&r)) else { continue };
                if most.0 > a.bottom || most.1 > a.right {
                    let to = format!("{}:{}", name((a.top, a.left)), name((a.bottom.max(most.0), a.right.max(most.1))));
                    out.push_str(&xml[done..tag.from]);
                    out.push_str(&tag.with(&[("ref", Some(to))], tag.close));
                    done = tag.to;
                }
            }
            "sheetData" => {
                if tag.open && !tag.close {
                    continue;
                }
                out.push_str(&xml[done..tag.from]);
                let more = rows(tag.prefix, &mut edits, u32::MAX);
                if tag.open {
                    out.push_str(&format!("{}{more}</{}sheetData>", tag.with(&[], false), tag.prefix));
                } else {
                    out.push_str(&more);
                    out.push_str(&xml[tag.from..tag.to]);
                }
                out.push_str(&xml[tag.to..]);
                return Ok(out);
            }
            "row" if tag.open => {
                let r = tag.num("r").map_or(before.map_or(0, |b| b + 1), |n| n.saturating_sub(1));
                before = Some(r);
                if edits.first_key_value().is_none_or(|((first, _), _)| *first > r) {
                    continue;
                }
                out.push_str(&xml[done..tag.from]);
                out.push_str(&rows(tag.prefix, &mut edits, r));
                done = tag.from;
                let later = edits.split_off(&(r + 1, 0));
                let mut own = std::mem::replace(&mut edits, later);
                if own.is_empty() {
                    continue;
                }
                // which columns the row says it has: no longer so with one past them
                let spans = tag.attr("spans").and_then(|s| s.rsplit([':', ' ']).next().and_then(|n| n.parse::<u32>().ok()));
                let first = tag.attr("spans").and_then(|s| s.split(':').next().and_then(|n| n.parse::<u32>().ok()));
                let past = own.keys().any(|(_, c)| spans.is_some_and(|n| c + 1 > n) || first.is_some_and(|n| c + 1 < n));
                let changes: &[(&str, Option<String>)] = if past { &[("spans", None)] } else { &[] };
                if tag.close {
                    out.push_str(&tag.with(changes, false));
                    for ((_, c), e) in &own {
                        out.push_str(&written(tag.prefix, (r, *c), e, false, ""));
                    }
                    out.push_str(&format!("</{}row>", tag.prefix));
                    done = tag.to;
                    continue;
                }
                if past {
                    out.push_str(&tag.with(changes, false));
                    done = tag.to;
                }
                let mut c = 0;
                loop {
                    let x = t.next()?.ok_or(DAMAGED)?;
                    if x.name == "row" && !x.open {
                        out.push_str(&xml[done..x.from]);
                        for ((_, c), e) in &own {
                            out.push_str(&written(tag.prefix, (r, *c), e, false, ""));
                        }
                        done = x.from;
                        break;
                    }
                    if x.name != "c" || !x.open {
                        continue;
                    }
                    if let Some(at) = x.attr("r").and_then(|a| Area::read(&a)) {
                        c = at.left;
                    }
                    let (sum, to) = inside(&mut t, &x, xml)?;
                    // those that stand before it, then it
                    while let Some(e) = own.first_entry().filter(|e| e.key().1 <= c) {
                        let ((_, k), e) = e.remove_entry();
                        out.push_str(&xml[done..x.from]);
                        done = x.from;
                        if k == c && e.look {
                            out.push_str(&x.with(&[("s", Some(e.cell.style).filter(|n| *n != 0).map(|n| n.to_string()))], x.close));
                            out.push_str(&xml[x.to..to]);
                            done = to;
                        } else if k == c {
                            out.push_str(&written(x.prefix, (r, c), &e, true, sum));
                            done = to;
                        } else {
                            out.push_str(&written(x.prefix, (r, k), &e, false, ""));
                        }
                    }
                    c += 1;
                }
            }
            _ => {}
        }
    }
    Err(DAMAGED)
}

// a cell's formula as it is written, and where the cell ends
fn inside<'a>(t: &mut Tags<'a>, cell: &Tag, xml: &'a str) -> Result<(&'a str, usize), Refused> {
    let mut sum = "";
    if cell.close {
        return Ok((sum, cell.to));
    }
    loop {
        let x = t.next()?.ok_or(DAMAGED)?;
        if x.name == "c" && !x.open {
            return Ok((sum, x.to));
        }
        if x.name == "f" && x.open {
            sum = &xml[x.from..t.past(&x)?];
        }
    }
}

// Excel works everything out when it opens the file
fn worked_out_on_opening(xml: &str) -> Result<String, Refused> {
    const AFTER: [&str; 9] = ["oleSize", "customWorkbookViews", "pivotCaches", "smartTagPr", "smartTagTypes", "webPublishing", "fileRecoveryPr", "webPublishObjects", "extLst"];
    let mut t = Tags::new(xml);
    let (mut deep, mut at) = (0, None);
    while let Some(tag) = t.next()? {
        if tag.name == "calcPr" && tag.open {
            return Ok([&xml[..tag.from], &tag.with(&[("fullCalcOnLoad", Some("1".into()))], tag.close), &xml[tag.to..]].concat());
        }
        if at.is_none() && ((deep == 1 && tag.open && AFTER.contains(&tag.name)) || (tag.name == "workbook" && !tag.open)) {
            at = Some((tag.from, tag.prefix));
        }
        deep += i32::from(tag.open) - i32::from(tag.close);
    }
    let (at, p) = at.ok_or(DAMAGED)?;
    Ok(format!("{}<{p}calcPr fullCalcOnLoad=\"1\"/>{}", &xml[..at], &xml[at..]))
}

pub(crate) fn without(xml: &str, name: &str, which: &dyn Fn(&Tag) -> bool) -> Result<String, Refused> {
    let (mut out, mut done, mut t) = (String::with_capacity(xml.len()), 0, Tags::new(xml));
    while let Some(tag) = t.next()? {
        if tag.open && tag.name == name && which(&tag) {
            out.push_str(&xml[done..tag.from]);
            done = t.past(&tag)?;
        }
    }
    out.push_str(&xml[done..]);
    Ok(out)
}
