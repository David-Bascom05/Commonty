//! Whole rows and columns put in or taken out. Everything in the file that
//! says where a cell is moves along: cells, formulas on every sheet, names,
//! joined cells, rules, tables, notes, pictures and charts. The workbook is
//! written anew so and opened again; what was before is held whole, and undo
//! goes back to it. What names cells and is not known here refuses the change
use crate::book::{Book, Cell, Changed, Key};
use crate::follow::{self, before, By, Sheets, To};
use crate::formula::{cut, letters, moved, Area, Expr, Part, COLUMNS, ROWS};
use crate::graph::Around;
use crate::load::links;
use crate::save::without_chain;
use crate::tree::{changed, Do, Node};
use crate::work::Run;
use crate::xml::{escaped, Tag, Tags};
use crate::{Refused, Value, DAMAGED};
use std::cell::{Cell as Held, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// put in at once
const AT_ONCE: u32 = 10_000;
/// cells of workbooks held for undo
pub(crate) const HELD: usize = 4_000_000;
const NOT_KNOWN: Refused = Refused("This sheet has something in it that can't move along here. Open it in Excel to insert or delete rows and columns.");
const SEVERAL: Refused = Refused("A formula in this file goes over several sheets, which can't follow here. Open it in Excel to insert or delete rows and columns.");
const LOST: Refused = Refused("This can't be done safely here: read again, a cell was not the same. Nothing was changed.");

/// Rows, or columns, of one sheet: put in before `at`, or taken out from it on
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    pub sheet: usize,
    pub columns: bool,
    pub at: u32,
    pub count: u32,
    pub gone: bool,
}

impl Lines {
    fn most(&self) -> u32 {
        if self.columns { COLUMNS } else { ROWS }
    }
    /// Where a line is now
    fn one(&self, n: u32) -> Option<u32> {
        match (n < self.at, self.gone) {
            (true, _) => Some(n),
            (_, true) => n.checked_sub(self.count).filter(|m| *m >= self.at),
            (_, false) => n.checked_add(self.count).filter(|m| *m < self.most()),
        }
    }
    /// Where one was, of those that are left
    fn was(&self, n: u32) -> u32 {
        match (n < self.at, self.gone) {
            (true, _) => n,
            (_, true) => n + self.count,
            (_, false) => n.saturating_sub(self.count),
        }
    }
    /// From the first to the last: what was put in between belongs to it, and
    /// one that reaches to the end of the sheet goes on doing so
    fn span(&self, (a, b): (u32, u32)) -> Option<(u32, u32)> {
        let end = b == self.most() - 1;
        if self.gone {
            let last = self.at + self.count - 1;
            let x = if a < self.at { a } else if a > last { a - self.count } else { self.at };
            let y = if b < self.at || end { b } else if b > last { b - self.count } else { self.at.checked_sub(1)? };
            (!(a >= self.at && b <= last) && x <= y).then_some((x, y))
        } else {
            let y = if b < self.at { b } else { (b + self.count).min(self.most() - 1) };
            Some((self.one(a)?, y))
        }
    }
    fn side(&self, a: Area) -> (u32, u32) {
        if self.columns { (a.left, a.right) } else { (a.top, a.bottom) }
    }
    fn area(&self, a: Area) -> Option<Area> {
        let (x, y) = self.span(self.side(a))?;
        Some(if self.columns { Area { left: x, right: y, ..a } } else { Area { top: x, bottom: y, ..a } })
    }
    /// An area a rule for looks is for: what is put in right after it takes that
    /// from the cells before, as it takes their look
    fn dressed(&self, a: Area) -> Option<Area> {
        let next = !self.gone && self.side(a).1 + 1 == self.at;
        let end = self.at + self.count - 1;
        if next { Some(if self.columns { Area { right: end, ..a } } else { Area { bottom: end, ..a } }) } else { self.area(a) }
    }
    fn cell(&self, (r, c): (u32, u32)) -> Option<(u32, u32)> {
        Some(if self.columns { (r, self.one(c)?) } else { (self.one(r)?, c) })
    }
    // whether an area holds the very same cells as before
    fn is_whole(&self, a: Area) -> bool {
        let (x, y) = self.side(a);
        y < self.at || (x >= self.at + if self.gone { self.count } else { 0 } && y < self.most() - 1)
    }
    // whether lines are put in or taken out within it, not only beside it
    fn cuts(&self, a: Area) -> bool {
        let (x, y) = self.side(a);
        if self.gone { x < self.at + self.count && y >= self.at } else { x < self.at && y >= self.at }
    }
    fn to(&self, sheet: usize, a: Area) -> To {
        match self.area(a) {
            _ if sheet != self.sheet => To::Same,
            None => To::Gone,
            Some(b) if a == b => To::Same,
            Some(b) => To::Now(sheet, b),
        }
    }
}

pub(crate) fn said(a: Area) -> String {
    let one = |r: u32, c: u32| format!("{}{}", letters(c), r + 1);
    if (a.top, a.left) == (a.bottom, a.right) { one(a.top, a.left) } else { format!("{}:{}", one(a.top, a.left), one(a.bottom, a.right)) }
}
// "A1:B2 D4", as rules say what they are for
fn areas(s: &str) -> Result<Vec<Area>, Refused> {
    s.split_whitespace().map(|x| Area::read(x).ok_or(NOT_KNOWN)).collect()
}
fn corner(all: &[Area]) -> Option<(u32, u32)> {
    Some((all.iter().map(|a| a.top).min()?, all.iter().map(|a| a.left).min()?))
}

/// The box of a note, whose cell is in another row, or column, now
pub(crate) fn note_at(whole: &str, columns: bool, was: u32, now: u32) -> Result<Option<String>, Refused> {
    let (line, sides, most) = if columns { ("Column", [0, 4], COLUMNS) } else { ("Row", [2, 6], ROWS) };
    changed(whole, "", &mut |k| {
        let words = if k.tag.name == line {
            Some(now.to_string())
        } else if k.tag.name == "Anchor" {
            let mut p: Vec<i64> = k.words(whole)?.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if p.len() != 8 {
                return Err(NOT_KNOWN);
            }
            for i in sides {
                p[i] = (p[i] + i64::from(now) - i64::from(was)).clamp(0, i64::from(most) - 1);
            }
            Some(p.iter().map(i64::to_string).collect::<Vec<_>>().join(", "))
        } else {
            None
        };
        Ok(Do { words, ..Do::default() })
    })
}

struct Mover<'a> {
    book: &'a Book,
    by: Lines,
}

impl Mover<'_> {
    /// A formula's text as it stands on `sheet`; None where it stays
    fn formula(&self, s: &str, sheet: usize) -> Result<Option<String>, Refused> {
        if !s.contains(|c: char| c.is_ascii_digit() || c == ':') {
            return Ok(None);
        }
        let parts = cut(s).ok_or(NOT_KNOWN)?;
        if parts.iter().any(|p| p.part == Part::Sheet && !s[p.from..p.to].contains('[') && s[p.from..p.to].contains(':')) {
            return Err(SEVERAL);
        }
        let find = |n: &str| self.book.sheets.iter().position(|s| s.low == n);
        let to: By = &|s, a, _| self.by.to(s, a);
        Ok(follow::followed(s, (sheet, sheet), &Sheets { find: &find, name: &|s| before(&self.book.sheets[s].name) }, to))
    }
    fn words(&self, n: &Node, xml: &str, sheet: usize) -> Result<Do, Refused> {
        Ok(Do { words: self.formula(&n.words(xml)?, sheet)?, ..Do::default() })
    }
    // formulas said in attributes
    fn attrs(&self, n: &Node, keys: &[&'static str], sheet: usize) -> Result<Do, Refused> {
        let mut out = Do::default();
        for k in keys {
            if let Some(new) = n.tag.attr(k).map(|v| self.formula(&v, sheet)).transpose()?.flatten() {
                out.attrs.push((k, Some(new)));
            }
        }
        Ok(out)
    }
    fn place(&self, n: &Node, key: &'static str) -> Result<Do, Refused> {
        let Some(v) = n.tag.attr(key) else { return Ok(Do::default()) };
        let new: Vec<String> = areas(&v)?.into_iter().filter_map(|a| self.by.area(a)).map(said).collect();
        Ok(Do { gone: new.is_empty(), attrs: vec![(key, Some(new.join(" ")))], ..Do::default() })
    }

    /// What of a sheet is not its cells
    fn rules(&self, xml: &str, sheet: usize) -> Result<Option<String>, Refused> {
        let here = sheet == self.by.sheet;
        // where the formulas of a rule are written from: its first cell, and the first that is left
        let from: RefCell<Option<[(u32, u32); 2]>> = RefCell::new(None);
        let looks = Held::new(false);
        changed(xml, "sheetData", &mut |n| {
            let name = n.tag.name;
            if matches!(name, "conditionalFormatting" | "dataValidation" | "sparkline" | "ignoredError") {
                looks.set(name == "conditionalFormatting");
            }
            let area = |a: Area| if looks.get() { self.by.dressed(a) } else { self.by.area(a) };
            if here && matches!(name, "conditionalFormatting" | "dataValidation" | "sparkline") {
                let sqref = match n.tag.attr("sqref") {
                    Some(s) => s.into_owned(),
                    None => n.kid("sqref").ok_or(NOT_KNOWN)?.words(xml)?,
                };
                let old = areas(&sqref)?;
                let new: Vec<Area> = old.iter().filter_map(|a| area(*a)).collect();
                let (Some(a), Some(b)) = (corner(&old), corner(&new)) else { return Ok(Do { gone: true, ..Do::default() }) };
                let was = if self.by.columns { (b.0, self.by.was(b.1)) } else { (self.by.was(b.0), b.1) };
                // (what a small chart draws is said from no cell)
                *from.borrow_mut() = (name != "sparkline").then_some([a, was]);
                let attrs = if n.tag.attr("sqref").is_some() { vec![("sqref", Some(new.into_iter().map(said).collect::<Vec<_>>().join(" ")))] } else { Vec::new() };
                return Ok(Do { attrs, ..Do::default() });
            }
            if name == "sparklineGroup" {
                *from.borrow_mut() = None;
            }
            Ok(match name {
                "formula" | "formula1" | "formula2" | "f" if n.kids.is_empty() => {
                    let old = n.words(xml)?;
                    let there = match *from.borrow() {
                        Some([a, b]) if here && a != b => moved(&old, i64::from(b.0) - i64::from(a.0), i64::from(b.1) - i64::from(a.1)).ok_or(NOT_KNOWN)?,
                        _ => old.clone(),
                    };
                    let new = self.formula(&there, sheet)?.unwrap_or(there);
                    Do { words: (new != old).then_some(new), ..Do::default() }
                }
                // (a rule's own number, "=B2" too)
                "cfvo" if n.tag.attr("type").as_deref() == Some("formula") || n.tag.attr("val").is_some_and(|v| v.contains(|c: char| c.is_ascii_alphabetic())) => self.attrs(n, &["val"], sheet)?,
                _ if !here => Do::default(),
                "sqref" => {
                    let new: Vec<String> = areas(&n.words(xml)?)?.into_iter().filter_map(area).map(said).collect();
                    Do { words: Some(new.join(" ")), ..Do::default() }
                }
                "sheetData" | "selection" | "sheetView" | "pane" => Do::default(),
                "dimension" => match self.place(n, "ref")? {
                    Do { gone: true, .. } => Do { attrs: vec![("ref", Some("A1".into()))], ..Do::default() },
                    x => x,
                },
                "mergeCell" => {
                    let new = n.tag.attr("ref").and_then(|r| Area::read(&r)).and_then(|a| self.by.area(a));
                    // one cell alone is joined to nothing
                    Do { gone: new.is_none_or(|a| a.top == a.bottom && a.left == a.right), attrs: vec![("ref", new.map(said))], ..Do::default() }
                }
                "hyperlink" | "sortCondition" | "sortState" => self.place(n, "ref")?,
                "protectedRange" | "ignoredError" => self.place(n, "sqref")?,
                "cellWatch" => self.place(n, "r")?,
                "autoFilter" => self.filter(n)?,
                "brk" => {
                    let of = n.tag.num("id").ok_or(NOT_KNOWN)?;
                    let own = xml[..n.tag.from].rfind("Breaks").is_some_and(|i| xml[..i].ends_with(if self.by.columns { "col" } else { "row" }));
                    let new = if own { self.by.one(of) } else { Some(of) };
                    Do { gone: new.is_none(), attrs: vec![("id", new.map(|n| n.to_string()))], ..Do::default() }
                }
                "col" if self.by.columns => {
                    let (a, b) = (n.tag.num("min").and_then(|n| n.checked_sub(1)).ok_or(DAMAGED)?, n.tag.num("max").and_then(|n| n.checked_sub(1)).ok_or(DAMAGED)?);
                    // those put in are as wide as the one before them
                    let new = if !self.by.gone && a < self.by.at && b + 1 >= self.by.at { Some((a, (b + self.by.count).min(COLUMNS - 1))) } else { self.by.span((a, b)) };
                    Do { gone: new.is_none(), attrs: new.map_or(Vec::new(), |(a, b)| vec![("min", Some((a + 1).to_string())), ("max", Some((b + 1).to_string()))]), ..Do::default() }
                }
                "controls" | "oleObjects" | "scenarios" | "dataConsolidate" | "smartTags" | "singleXmlCells" => return Err(NOT_KNOWN),
                _ if ["ref", "sqref", "r1", "r2", "cell"].iter().any(|k| n.tag.attr(k).is_some()) => return Err(NOT_KNOWN),
                _ => Do::default(),
            })
        })
    }
    fn filter(&self, n: &Node) -> Result<Do, Refused> {
        let Some(a) = n.tag.attr("ref").and_then(|r| Area::read(&r)) else { return Ok(Do::default()) };
        let first = Area { bottom: a.top, ..a };
        if self.by.gone && !self.by.columns && self.by.cuts(first) {
            return Err(Refused("One of these rows holds the buttons of a filter. Take the filter off in Excel first."));
        }
        if self.by.columns && self.by.cuts(a) && n.kid("filterColumn").is_some() {
            return Err(Refused("A filter is on over these columns. Show all rows first."));
        }
        self.place(n, "ref")
    }

    /// The cells of a sheet, `inner` what stands in its <sheetData>
    fn cells(&self, inner: &str, sheet: usize) -> Result<Option<String>, Refused> {
        let (by, book, here) = (self.by, self.book, sheet == self.by.sheet);
        let s = &book.sheets[sheet];
        // formulas as they are to be; those that share one each get their own once any is another
        let mut texts: BTreeMap<(u32, u32), String> = BTreeMap::new();
        let mut open: HashSet<u32> = HashSet::new();
        for (c, column) in s.columns.iter().enumerate() {
            for (r, x) in column.rows.iter().zip(&column.cells).filter(|(_, x)| x.formula != 0) {
                let (f, at) = (&book.formulas[x.formula as usize], (*r, c as u32));
                if f.over.is_some_and(|a| (a.top, a.left) != at) || (here && by.cell(at).is_none()) {
                    continue;
                }
                let text = if f.over.is_some() { f.text.to_string() } else { book.text_of(x.formula, at.0, at.1) };
                let new = self.formula(&text, sheet)?;
                if f.shared.is_some() && (new.is_some() || (here && by.cell(at) != Some(at))) {
                    open.insert(x.formula);
                }
                texts.extend(new.map(|t| (at, t)));
            }
        }
        if here {
            // one that others share, whose own cell goes
            open.extend(s.columns.iter().flat_map(|c| &c.cells).map(|x| x.formula).filter(|f| *f != 0 && book.formulas[*f as usize].shared.is_some() && by.cell(book.formulas[*f as usize].at).is_none()));
            if s.arrays.iter().any(|a| by.cuts(*a) && by.area(*a).is_some()) {
                return Err(Refused("A formula over several cells reaches into these rows or columns, so they can't be changed here."));
            }
        }
        if !here && texts.is_empty() {
            return Ok(None);
        }

        let (mut out, mut done, mut t) = (String::with_capacity(inner.len() + 4096), 0, Tags::new(inner));
        let (mut row, mut above, mut put) = (None::<u32>, (Vec::<(u32, u32)>::new(), None::<u32>), here && !by.gone && !by.columns);
        // rows put in look like the one above them
        let fresh = |p: &str, (cells, own): &(Vec<(u32, u32)>, Option<u32>)| {
            let mut out = String::new();
            if !cells.is_empty() || own.is_some() {
                for r in by.at..by.at + by.count {
                    let look = own.map_or(String::new(), |s| format!(" s=\"{s}\" customFormat=\"1\""));
                    out.push_str(&format!("<{p}row r=\"{}\"{look}>", r + 1));
                    cells.iter().for_each(|(c, s)| out.push_str(&format!("<{p}c r=\"{}{}\" s=\"{s}\"/>", letters(*c), r + 1)));
                    out.push_str(&format!("</{p}row>"));
                }
            }
            out
        };
        let mut prefix = "";
        while let Some(tag) = t.next()? {
            if tag.name != "row" || !tag.open {
                continue;
            }
            prefix = tag.prefix;
            let r = tag.num("r").map_or(row.map_or(0, |b| b + 1), |n| n.saturating_sub(1));
            row = Some(r);
            out.push_str(&inner[done..tag.from]);
            if put && r >= by.at {
                put = false;
                out.push_str(&fresh(tag.prefix, &above));
            }
            let to = if here && !by.columns { by.one(r) } else { Some(r) };
            let Some(to) = to else {
                done = t.past(&tag)?;
                continue;
            };
            let last = put && r + 1 == by.at;
            if last {
                above.1 = tag.num("s").filter(|_| tag.on("customFormat") == Some(true));
            }
            if here {
                let mut attrs = vec![("r", Some((to + 1).to_string()))];
                if by.columns {
                    attrs.push(("spans", None));
                }
                out.push_str(&tag.with(&attrs, tag.close));
            } else {
                out.push_str(&inner[tag.from..tag.to]);
            }
            done = tag.to;
            if tag.close {
                continue;
            }
            let mut c = 0;
            loop {
                let x = t.next()?.ok_or(DAMAGED)?;
                if x.name == "row" && !x.open {
                    out.push_str(&inner[done..x.to]);
                    done = x.to;
                    break;
                }
                if x.name != "c" || !x.open {
                    continue;
                }
                if let Some(at) = x.attr("r").and_then(|a| Area::read(&a)) {
                    c = at.left;
                }
                let (at, style) = ((r, c), x.num("s").unwrap_or(0));
                c += 1;
                if last && style != 0 {
                    above.0.push((at.1, style));
                }
                let end = t.past(&x)?;
                out.push_str(&inner[done..x.from]);
                done = end;
                let Some(now) = (if here { by.cell(at) } else { Some(at) }) else { continue };
                if here {
                    out.push_str(&x.with(&[("r", Some(format!("{}{}", letters(now.1), now.0 + 1)))], x.close));
                } else {
                    out.push_str(&inner[x.from..x.to]);
                }
                if !x.close {
                    self.inside(&inner[x.to..end], at, sheet, &texts, &open, &mut out)?;
                }
                // columns put in look like the one before them
                if here && by.columns && !by.gone && at.1 + 1 == by.at && style != 0 {
                    for k in by.at..by.at + by.count {
                        out.push_str(&format!("<{}c r=\"{}{}\" s=\"{style}\"/>", x.prefix, letters(k), now.0 + 1));
                    }
                }
            }
        }
        out.push_str(&inner[done..]);
        if put {
            out.push_str(&fresh(prefix, &above));
        }
        Ok(Some(out))
    }
    // what stands in a cell, with its formula as it is to be
    fn inside(&self, inner: &str, at: (u32, u32), sheet: usize, texts: &BTreeMap<(u32, u32), String>, open: &HashSet<u32>, out: &mut String) -> Result<(), Refused> {
        let (mut t, mut done) = (Tags::new(inner), 0);
        let formula = self.book.sheets[sheet].get(at.0, at.1).map_or(0, |c| c.formula);
        while let Some(f) = t.next()? {
            if f.name != "f" || !f.open {
                continue;
            }
            let end = t.past(&f)?;
            let kind = f.attr("t");
            if kind.as_deref() == Some("dataTable") {
                return Err(NOT_KNOWN);
            }
            let own = |s: &str, tag: &Tag, attrs: &[(&str, Option<String>)]| format!("{}{}</{}f>", tag.with(attrs, false), escaped(s), tag.prefix);
            let new = if kind.as_deref() == Some("shared") && open.contains(&formula) {
                let text = texts.get(&at).cloned().unwrap_or_else(|| self.book.text_of(formula, at.0, at.1));
                Some(own(&text, &f, &[("t", None), ("ref", None), ("si", None)]))
            } else if let Some(a) = f.attr("ref").and_then(|a| Area::read(&a)).filter(|_| sheet == self.by.sheet && kind.as_deref() == Some("array")) {
                let text = texts.get(&at).cloned().unwrap_or_else(|| self.book.formulas[formula as usize].text.to_string());
                Some(own(&text, &f, &[("ref", self.by.area(a).map(said))]))
            } else {
                texts.get(&at).map(|s| own(s, &f, &[]))
            };
            if let Some(new) = new {
                out.push_str(&inner[done..f.from]);
                out.push_str(&new);
                done = end;
            }
        }
        out.push_str(&inner[done..]);
        Ok(())
    }

    fn sheet(&self, xml: &str, sheet: usize) -> Result<Option<String>, Refused> {
        // the cells first: they stand before most that follows
        let (mut t, mut data) = (Tags::new(xml), None);
        while let Some(tag) = t.next()? {
            if tag.name == "sheetData" && tag.open {
                data = Some((tag, t.past(&tag)?));
                break;
            }
        }
        let mut cells = None;
        if let Some((tag, end)) = data.filter(|(t, _)| !t.close) {
            let close = xml[..end].rfind("</").ok_or(DAMAGED)?;
            cells = self.cells(&xml[tag.to..close], sheet)?.map(|new| [&xml[..tag.to], &new, &xml[close..]].concat());
        }
        let rules = self.rules(cells.as_deref().unwrap_or(xml), sheet)?;
        Ok(rules.or(cells))
    }

    /// Pictures and charts that float over the sheet
    fn floats(&self, xml: &str, sheet: Option<usize>) -> Result<Option<String>, Refused> {
        let here = sheet == Some(self.by.sheet);
        let (line, off) = if self.by.columns { ("col", "colOff") } else { ("row", "rowOff") };
        changed(xml, "", &mut |n| {
            if n.tag.attr("textlink").is_some() {
                return self.attrs(n, &["textlink"], usize::MAX);
            }
            if !here || !matches!(n.tag.name, "twoCellAnchor" | "oneCellAnchor") {
                return Ok(Do::default());
            }
            let how = n.tag.attr("editAs").unwrap_or("twoCell".into());
            if how == "absolute" {
                return Ok(Do::default());
            }
            let num = |k: &str| n.kid(k).and_then(|f| f.kid(line)).map(|l| l.words(xml)).transpose().map(|w| w.and_then(|w| w.trim().parse::<u32>().ok()));
            let a = num("from")?.ok_or(NOT_KNOWN)?;
            let b = num("to")?;
            let end = self.by.most() - 1;
            let land = |n: u32| self.by.one(n).map_or((if self.by.gone { self.by.at } else { end }, true), |n| (n, false));
            let from = land(a);
            // it goes along whole, or grows and shrinks with what is under it; never to nothing
            let to = b.map(|b| match land(b) {
                (_, true) if from.1 => (from.0 + (b - a.min(b)), false),
                _ if how == "oneCell" => ((from.0 + (b - a.min(b))).min(end), false),
                x => x,
            });
            if from == (a, false) && to.is_none_or(|t| Some(t.0) == b && !t.1) {
                return Ok(Do::default());
            }
            // the two places, and all else as it is
            let mut done = 0;
            let new = changed(n.whole(xml), "", &mut |k| {
                let corner = matches!(k.tag.name, "from" | "to") && k.kid(line).is_some() && done < 2;
                if !corner {
                    return self.attrs(k, &["textlink"], usize::MAX);
                }
                done += 1;
                let Some((line_now, edge)) = (if k.tag.name == "from" { Some(from) } else { to }) else { return Ok(Do::default()) };
                let one = changed(k.whole(n.whole(xml)), "", &mut |x| Ok(Do { words: if x.tag.name == line { Some(line_now.to_string()) } else if x.tag.name == off && edge { Some("0".into()) } else { None }, ..Do::default() }))?;
                Ok(Do { xml: one, ..Do::default() })
            })?;
            Ok(Do { xml: new, ..Do::default() })
        })
    }

    /// The boxes of notes, which Excel finds by the cell they name
    fn boxes(&self, xml: &str, sheet: usize) -> Result<Option<String>, Refused> {
        let here = sheet == self.by.sheet;
        if !here && !xml.contains("Fmla") {
            return Ok(None);
        }
        let line = if self.by.columns { "Column" } else { "Row" };
        changed(xml, "", &mut |n| {
            if matches!(n.tag.name, "FmlaLink" | "FmlaRange" | "FmlaTxbx" | "FmlaGroup") {
                return self.words(n, xml, sheet);
            }
            let Some(data) = n.kid("ClientData").filter(|_| here && n.tag.name == "shape") else { return Ok(Do::default()) };
            if data.tag.attr("ObjectType").as_deref() != Some("Note") {
                return Err(NOT_KNOWN);
            }
            let was: u32 = data.kid(line).ok_or(NOT_KNOWN)?.words(xml)?.trim().parse().map_err(|_| NOT_KNOWN)?;
            let Some(now) = self.by.one(was) else { return Ok(Do { gone: true, ..Do::default() }) };
            if now == was {
                return Ok(Do::default());
            }
            let new = note_at(n.whole(xml), self.by.columns, was, now)?;
            Ok(Do { xml: new, ..Do::default() })
        })
    }

    fn notes(&self, xml: &str) -> Result<Option<String>, Refused> {
        changed(xml, "", &mut |n| if matches!(n.tag.name, "comment" | "threadedComment") { self.place(n, "ref") } else { Ok(Do::default()) })
    }

    fn table(&self, xml: &str, sheet: usize) -> Result<Option<String>, Refused> {
        let here = sheet == self.by.sheet;
        changed(xml, "", &mut |n| Ok(match n.tag.name {
            "calculatedColumnFormula" | "totalsRowFormula" => self.words(n, xml, sheet)?,
            _ if !here => Do::default(),
            "table" => {
                let a = n.tag.attr("ref").and_then(|r| Area::read(&r)).ok_or(DAMAGED)?;
                let (head, foot) = (n.tag.num("headerRowCount").unwrap_or(1).min(1), n.tag.num("totalsRowCount").unwrap_or(0).min(1));
                if self.by.columns && self.by.cuts(a) {
                    return Err(Refused("These columns are part of a table, whose columns can't be inserted or deleted here yet."));
                }
                if self.by.gone && self.by.cuts(a) {
                    let holds = |r: u32| (self.by.at..self.by.at + self.by.count).contains(&r);
                    let rows = (a.top + head..=a.bottom.saturating_sub(foot)).filter(|r| !holds(*r)).count();
                    if (head > 0 && holds(a.top)) || (foot > 0 && holds(a.bottom)) || rows == 0 {
                        return Err(Refused("These rows hold the headings, the totals or the last row of a table, which can't be deleted here."));
                    }
                }
                self.place(n, "ref")?
            }
            "autoFilter" => self.filter(n)?,
            "sortState" | "sortCondition" => self.place(n, "ref")?,
            _ => Do::default(),
        }))
    }

    fn pivot(&self, xml: &str) -> Result<Option<String>, Refused> {
        changed(xml, "", &mut |n| {
            if n.tag.name != "location" {
                return Ok(Do::default());
            }
            let a = n.tag.attr("ref").and_then(|r| Area::read(&r)).ok_or(NOT_KNOWN)?;
            // its filters stand above it, with a row between
            let top = n.tag.num("rowPageCount").map_or(a.top, |n| a.top.saturating_sub(n + 1));
            if self.by.cuts(Area { top, ..a }) {
                return Err(Refused("These rows or columns are part of a pivot table, which can't be changed here."));
            }
            self.place(n, "ref")
        })
    }
    fn source(&self, xml: &str) -> Result<Option<String>, Refused> {
        let name = &self.book.sheets[self.by.sheet].low;
        changed(xml, "", &mut |n| {
            if n.tag.name != "worksheetSource" || n.tag.attr("ref").is_none() || n.tag.attr("id").is_some() || n.tag.attr("sheet").is_none_or(|s| s.to_lowercase() != *name) {
                return Ok(Do::default());
            }
            match self.place(n, "ref")? {
                Do { gone: true, .. } => Err(Refused("A pivot table is made from these cells, so they can't all be deleted here.")),
                x => Ok(x),
            }
        })
    }

    fn names(&self, xml: &str) -> Result<Option<String>, Refused> {
        changed(xml, "", &mut |n| {
            if n.tag.name != "definedName" {
                return Ok(Do::default());
            }
            let s = n.words(xml)?;
            // one that says a cell from where it is used goes on doing so
            let settled = cut(&s).ok_or(NOT_KNOWN)?.iter().all(|p| match p.part {
                Part::Cell => s[p.from..p.to].matches('$').count() == 2,
                Part::Whole => s[p.from..p.to].matches('$').count() == 2,
                _ => true,
            });
            if settled { self.words(n, xml, usize::MAX) } else { Ok(Do::default()) }
        })
    }

    /// Every file of the package that is another now
    fn files(&self) -> Result<BTreeMap<String, Option<String>>, Refused> {
        let (p, book) = (&self.book.package, self.book);
        if ["xl/revisions/", "xl/macrosheets/", "xl/dialogsheets/"].iter().any(|d| p.any(d)) {
            return Err(NOT_KNOWN);
        }
        let mut out = BTreeMap::new();
        let mut put = |name: &str, new: Option<String>| if let Some(new) = new { out.insert(name.to_string(), Some(new)); };
        // whose the files are that a sheet has beside it
        let mut drawn: BTreeMap<String, usize> = BTreeMap::new();
        for (s, sheet) in book.sheets.iter().enumerate() {
            let Some(file) = &sheet.file else { continue };
            put(file, self.sheet(&p.text(file)?, s)?);
            for (kind, f) in links(p, file)?.into_values().filter(|(_, f)| p.has(f)) {
                match &*kind {
                    "drawing" => drop(drawn.insert(f.to_lowercase(), s)),
                    "table" => put(&f, self.table(&p.text(&f)?, s)?),
                    "vmlDrawing" => put(&f, self.boxes(&p.text(&f)?, s)?),
                    _ if s != self.by.sheet => {}
                    "comments" | "threadedComment" => put(&f, self.notes(&p.text(&f)?)?),
                    "pivotTable" => put(&f, self.pivot(&p.text(&f)?)?),
                    "printerSettings" | "image" | "customProperty" | "slicer" | "timeline" | "hyperlink" => {}
                    _ => return Err(NOT_KNOWN),
                }
            }
        }
        for name in p.names() {
            let own = name.rsplit('/').next().unwrap_or_default();
            if !name.ends_with(".xml") || name.contains("/_rels/") {
                continue;
            }
            if name.starts_with("xl/drawings/") {
                put(&name, self.floats(&p.text(&name)?, drawn.get(&name).copied())?);
            } else if name.starts_with("xl/charts/") && !own.starts_with("style") && !own.starts_with("colors") {
                let xml = p.text(&name)?;
                put(&name, changed(&xml, "", &mut |n| if matches!(n.tag.name, "f" | "sqref") && n.kids.is_empty() { self.words(n, &xml, usize::MAX) } else { Ok(Do::default()) })?);
            } else if name.starts_with("xl/ctrlprops/") {
                put(&name, changed(&p.text(&name)?, "", &mut |n| self.attrs(n, &["fmlaLink", "fmlaRange", "fmlaTxbx", "fmlaGroup"], usize::MAX))?);
            } else if name.starts_with("xl/pivotcache/pivotcachedefinition") {
                put(&name, self.source(&p.text(&name)?)?);
            }
        }
        put(&book.main, self.names(&p.text(&book.main)?)?);
        without_chain(p, &book.main, &mut out)?;
        Ok(out)
    }
}

/// functions that say where a cell is
const PLACES: [&str; 2] = ["ROW", "COLUMN"];

impl Book {
    /// Rows or columns put in or taken out. The page reads the file of
    /// `Changed` anew
    pub fn lines(&mut self, by: Lines, now: f64) -> Result<Changed, Refused> {
        let s = self.sheets.get(by.sheet).filter(|s| s.file.is_some()).ok_or(Refused("There is no such sheet."))?;
        if by.count == 0 || by.at >= by.most() || by.count > by.most() - by.at {
            return Err(Refused("There are no such rows or columns."));
        }
        if s.locked {
            return Err(Refused("The sheet is protected in Excel, so its rows and columns can't be changed here."));
        }
        if !by.gone {
            if by.count > AT_ONCE {
                return Err(Refused("That is more than can be inserted at once."));
            }
            let past = by.most() - by.count;
            let full = |c: usize, r: u32| if by.columns { c as u32 >= past } else { r >= past };
            if s.columns.iter().enumerate().any(|(c, x)| x.rows.iter().zip(&x.cells).any(|(r, x)| full(c, *r) && (x.value != Value::Empty || x.formula != 0))) {
                return Err(Refused("There are cells at the end of the sheet that would be pushed off it."));
            }
        }
        // as it is now, in the file's own words
        let mid = Book::open(self.bytes()?).map_err(|_| LOST)?;
        let mover = Mover { book: &mid, by };
        let mut new = Book::open(mid.package.with(&mover.files()?)?).map_err(|_| LOST)?;
        if !mid.shifted(&new, by) {
            return Err(LOST);
        }
        let to = |(s, r, c): Key| if s == by.sheet { by.cell((r, c)).map(|(r, c)| (s, r, c)) } else { Some((s, r, c)) };

        // what is worked out anew: what lost or gained cells, or says where it is
        let mut dirty = BTreeSet::new();
        let around = Around { sheets: &mid.sheets, names: &mid.names, tables: &mid.tables };
        for (key, x) in mid.formulas_in() {
            let f = &mid.formulas[x.formula as usize];
            let reads = around.reads(f.tree.as_ref(), f.over.map_or(key, |a| (key.0, a.top, a.left)));
            let mut place = false;
            if let Some(t) = &f.tree {
                t.each(&mut |e| place = place || matches!(e, Expr::Call(n, _) if PLACES.contains(&&**n)));
            }
            if reads.all || place || reads.areas.iter().any(|(s, a)| *s == by.sheet && !by.is_whole(*a)) {
                dirty.insert(key);
            }
        }
        let at = if by.columns { (by.sheet, 0, by.at) } else { (by.sheet, by.at, 0) };
        self.carry(&mut new, dirty, &to, now)?;
        self.became(new, at);
        while self.held_cells() > HELD && self.forget() {}
        Ok(self.whole(Some(at)))
    }

    /// What is known of the results here told to `new`, the file written anew
    /// with its cells at `to`; `dirty` is worked out again there
    pub(crate) fn carry(&mut self, new: &mut Book, dirty: BTreeSet<Key>, to: &dyn Fn(Key) -> Option<Key>, now: f64) -> Result<(), Refused> {
        new.undone = self.undone;
        let run = Run::new(now);
        let unsure: HashSet<Key> = dirty.iter().copied().filter(|k| !self.sure(*k, &run)).collect();
        let all: Vec<(Key, Cell)> = self.formulas_in().map(|(k, x)| (k, x.clone())).collect();
        for (key, x) in all {
            let Some(at) = to(key) else { continue };
            if unsure.contains(&key) || self.doubted.contains(&key) || self.odd.contains(&x.formula) {
                new.doubted.insert(at);
                new.tried.insert(at);
            } else if dirty.contains(&key) {
                new.tried.insert(at);
            }
            new.set_stale(at, x.stale);
        }
        let pending = self.pending().into_iter().filter_map(to);
        new.rework(dirty.into_iter().filter_map(to).chain(pending).collect(), now)
    }

    // whether `new` is this book with the lines put in or taken out, cell by cell
    fn shifted(&self, new: &Book, by: Lines) -> bool {
        let mut left = 0usize;
        let count = |b: &Book| b.sheets.iter().map(|s| s.columns.iter().map(|c| c.rows.len()).sum::<usize>()).sum::<usize>();
        for (s, sheet) in self.sheets.iter().enumerate() {
            for (c, column) in sheet.columns.iter().enumerate() {
                for (r, x) in column.rows.iter().zip(&column.cells) {
                    let at = if s == by.sheet { by.cell((*r, c as u32)) } else { Some((*r, c as u32)) };
                    let Some((r, c)) = at else { continue };
                    left += 1;
                    if new.sheets.get(s).and_then(|n| n.get(r, c)).is_none_or(|n| (&n.value, n.style, n.formula != 0) != (&x.value, x.style, x.formula != 0)) {
                        return false;
                    }
                }
            }
        }
        // and nothing more but the looks of what was put in
        let mut fresh = 0;
        if !by.gone {
            for (c, column) in new.sheets[by.sheet].columns.iter().enumerate() {
                for (r, x) in column.rows.iter().zip(&column.cells) {
                    if (by.at..by.at + by.count).contains(&if by.columns { c as u32 } else { *r }) {
                        fresh += 1;
                        if x.value != Value::Empty || x.formula != 0 {
                            return false;
                        }
                    }
                }
            }
        }
        self.sheets.len() == new.sheets.len() && count(new) == left + fresh
    }
}
