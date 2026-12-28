//! Rows that don't have what is wanted in a column are hidden, as Excel's filter
//! does it. Which those are is told: what a cell reads as is known where it is
//! shown. The file says both, what is wanted and the rows hidden: Excel opens it
//! as it was left, and its own filter goes on from there
use crate::book::{Book, Changed, Key, Sheet};
use crate::formula::{letters, Area, Expr};
use crate::load::links;
use crate::shift::{said, HELD};
use crate::tree::{changed, Do, Node};
use crate::xml::{escaped, Tag, Tags};
use crate::{Refused, DAMAGED};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

const MOST: usize = 10_000; // values of one column: as many as Excel's own list has
const OTHER: Refused = Refused("Other cells of this sheet are filtered. Choose one of those, and show all rows first.");
const LOST: Refused = Refused("These rows can't be filtered safely here. Nothing was changed.");
/// what stands before a filter in a sheet
const BEFORE: [&str; 9] = ["sheetPr", "dimension", "sheetViews", "sheetFormatPr", "cols", "sheetData", "sheetCalcPr", "sheetProtection", "protectedRanges"];

/// What is wanted of a column: cells that read so, those with nothing in
/// them, and days: year, month, day
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keep {
    pub texts: Vec<String>,
    pub blank: bool,
    pub days: Vec<(u32, u32, u32)>,
}
/// Rows of an area, whose first is its headings, filtered by one column
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    pub sheet: usize,
    pub area: Area,
    /// None: every column shows all
    pub column: Option<u32>,
    /// None: this column shows all
    pub keep: Option<Keep>,
    /// the rows of the area that are then hidden, by this column or another: from, to
    pub hidden: Vec<(u32, u32)>,
}

impl Book {
    /// What is filtered from here: a table, what is filtered already, or the
    /// rows around, their headings with them
    pub fn to_filter(&self, sheet: usize, chosen: Area, column: u32) -> Result<Area, Refused> {
        const NOTHING: Refused = Refused("There are no rows to filter here.");
        let s = self.sheets.get(sheet).filter(|s| s.file.is_some()).ok_or(NOTHING)?;
        if let Some(t) = self.tables.iter().find(|t| t.sheet == sheet && t.area.holds(chosen.top, column)) {
            return if t.head == 0 { Err(Refused("This table has no headings to filter by.")) } else { Ok(Area { bottom: t.area.bottom - t.foot, ..t.area }) };
        }
        // (one over headings alone filters nothing)
        if let Some((a, on)) = s.filter.filter(|(a, _)| a.bottom > a.top) {
            // (a column chosen whole begins above it)
            if a.holds(chosen.top.max(a.top), column) && chosen.bottom >= a.top {
                return Ok(a);
            }
            if on {
                return Err(OTHER);
            }
        }
        self.meant(sheet, chosen, column).map(|b| b.area).filter(|a| a.bottom > a.top && (a.left..=a.right).contains(&column)).ok_or(NOTHING)
    }

    pub fn filter(&mut self, f: &Filter, now: f64) -> Result<Changed, Refused> {
        let (s, a) = (self.sheets.get(f.sheet).ok_or(DAMAGED)?, f.area);
        let file = s.file.clone().ok_or(DAMAGED)?;
        if s.locked {
            return Err(Refused("The sheet is protected in Excel, so it can't be filtered here."));
        }
        let ordered = f.hidden.windows(2).all(|w| w[0].1 < w[1].0) && f.hidden.iter().all(|(x, y)| a.top < *x && x <= y && *y <= a.bottom);
        if !a.is_real() || a.bottom <= a.top || !ordered || f.column.is_some_and(|c| c < a.left || c > a.right) {
            return Err(DAMAGED);
        }
        if f.keep.as_ref().is_some_and(|k| k.texts.len() + k.days.len() > MOST) {
            return Err(Refused("That is more values than a filter can hold. Choose fewer."));
        }
        let table = self.tables.iter().any(|t| t.sheet == f.sheet && t.head == 1 && Area { bottom: t.area.bottom - t.foot, ..t.area } == a);
        if !table && self.tables.iter().any(|t| t.sheet == f.sheet && t.area.top <= a.bottom && t.area.bottom >= a.top && t.area.left <= a.right && t.area.right >= a.left) {
            return Err(Refused("These cells reach past a table. Choose one cell in the table to filter it."));
        }
        if !table && s.filter.is_some_and(|(x, on)| on && x != a) {
            return Err(OTHER);
        }

        let mid = Book::open(self.bytes()?).map_err(|_| LOST)?;
        let mut files = BTreeMap::new();
        let mut xml = mid.package.text(&file)?;
        if table {
            let (at, own) = mid.table_file(&file, a)?;
            files.insert(at, Some(filtered(&own, "table", a, f)?.0));
        } else {
            let on;
            (xml, on) = filtered(&xml, "worksheet", a, f)?;
            xml = marked(&xml, on)?;
            files.insert(mid.main.clone(), Some(named(&mid.package.text(&mid.main)?, f.sheet, &format!("'{}'!{}", mid.sheets[f.sheet].name.replace('\'', "''"), fixed(a)))?));
        }
        let hides = |r: u32| f.hidden.binary_search_by(|(x, y)| if *y < r { Ordering::Less } else if *x > r { Ordering::Greater } else { Ordering::Equal }).is_ok();
        // (what says that it is not hidden stays)
        let new = rows(&xml, (a.top + 1, a.bottom), &|r, tag| if hides(r) { vec![("hidden", Some("1".into()))] } else if tag.is_some_and(|t| t.on("hidden") == Some(true)) { vec![("hidden", None)] } else { Vec::new() })?;
        files.insert(file, Some(new));
        let mut new = Book::open(mid.package.with(&files)?).map_err(|_| LOST)?;
        if !mid.is_same_but_hidden(&new, f) {
            return Err(LOST);
        }
        let dirty = mid.counting();
        let at: Key = (f.sheet, a.top, f.column.unwrap_or(a.left));
        self.carry(&mut new, dirty, &Some, now)?;
        self.became(new, at);
        while self.held_cells() > HELD && self.forget() {}
        Ok(self.whole(Some(at)))
    }

    /// The formulas that count only the rows that are seen
    pub(crate) fn counting(&self) -> BTreeSet<Key> {
        let mut out = BTreeSet::new();
        for (key, x) in self.formulas_in() {
            let mut counts = false;
            if let Some(t) = &self.formulas[x.formula as usize].tree {
                t.each(&mut |e| counts = counts || matches!(e, Expr::Call(n, _) if matches!(&**n, "SUBTOTAL" | "AGGREGATE")));
            }
            if counts {
                out.insert(key);
            }
        }
        out
    }
    /// Read again: every cell as it was
    pub(crate) fn has_the_cells_of(&self, new: &Book) -> bool {
        let cells = |s: &Sheet| s.columns.iter().map(|c| c.rows.len()).sum::<usize>();
        self.sheets.len() == new.sheets.len() && self.sheets.iter().zip(&new.sheets).all(|(old, new)| {
            cells(old) == cells(new) && old.columns.iter().zip(&new.columns).all(|(x, y)| x.rows == y.rows && x.cells.iter().zip(&y.cells).all(|(x, y)| (&x.value, x.style, x.formula) == (&y.value, y.style, y.formula)))
        })
    }

    fn table_file(&self, sheet: &str, a: Area) -> Result<(String, String), Refused> {
        for (_, f) in links(&self.package, sheet)?.into_values().filter(|(k, f)| k == "table" && self.package.has(f)) {
            let xml = self.package.text(&f)?;
            let mut t = Tags::new(&xml);
            while let Some(tag) = t.next()? {
                if tag.name == "table" && tag.open {
                    if tag.attr("ref").and_then(|r| Area::read(&r)).is_some_and(|x| (x.top, x.left, x.right) == (a.top, a.left, a.right)) {
                        return Ok((f, xml));
                    }
                    break;
                }
            }
        }
        Err(LOST)
    }

    // and those rows hidden that were to be
    fn is_same_but_hidden(&self, new: &Book, f: &Filter) -> bool {
        self.has_the_cells_of(new) && self.sheets.iter().zip(&new.sheets).enumerate().all(|(i, (old, new))| {
            if i != f.sheet {
                return old.hidden == new.hidden;
            }
            old.hidden.iter().copied().filter(|r| *r <= f.area.top || *r > f.area.bottom).chain(f.hidden.iter().flat_map(|(x, y)| *x..=*y)).collect::<BTreeSet<u32>>() == new.hidden
        })
    }
}

fn fixed(a: Area) -> String {
    format!("${}${}:${}${}", letters(a.left), a.top + 1, letters(a.right), a.bottom + 1)
}

fn wanted(k: &Keep, p: &str) -> String {
    let mut out = format!("<{p}filters{}>", if k.blank { " blank=\"1\"" } else { "" });
    for t in &k.texts {
        out.push_str(&format!("<{p}filter val=\"{}\"/>", escaped(t).replace('\n', "&#10;").replace('\t', "&#9;").replace('\r', "&#13;")));
    }
    for (y, m, d) in &k.days {
        out.push_str(&format!("<{p}dateGroupItem year=\"{y}\" month=\"{m}\" day=\"{d}\" dateTimeGrouping=\"day\"/>"));
    }
    out + &format!("</{p}filters>")
}

// the sheet, or the table, with this filter in it, and whether any column of it is on
fn filtered(xml: &str, top: &str, a: Area, f: &Filter) -> Result<(String, bool), Refused> {
    let nodes = Node::read(xml, "sheetData")?;
    let all = nodes.iter().find(|n| n.tag.name == top).filter(|n| !n.tag.close || top == "table").ok_or(DAMAGED)?;
    let p = all.tag.prefix;
    // each column of the filter there is, as it stands, by its number
    let mut columns: BTreeMap<u32, String> = BTreeMap::new();
    let old = all.kid("autoFilter").filter(|o| o.tag.attr("ref").and_then(|r| Area::read(&r)) == Some(a));
    let mut on = BTreeSet::new();
    for c in old.map_or(&[][..], |o| &o.kids[..]).iter().filter(|c| c.tag.name == "filterColumn") {
        let n = c.tag.num("colId").ok_or(DAMAGED)?;
        let is = c.kids.iter().any(|k| k.tag.name != "extLst");
        if is && f.column.is_none_or(|x| x - a.left == n) {
            // what says only how its button looks stays
            if c.tag.attr("hiddenButton").is_some() || c.tag.attr("showButton").is_some() {
                columns.insert(n, c.tag.with(&[], true));
            }
        } else {
            columns.insert(n, c.whole(xml).into());
            if is {
                on.insert(n);
            }
        }
    }
    if let (Some(c), Some(k)) = (f.column, &f.keep) {
        let n = c - a.left;
        let open = columns.get(&n).map_or(Ok(format!("<{p}filterColumn colId=\"{n}\">")), |was| Tags::new(was).next().and_then(|t| t.map(|t| t.with(&[], false)).ok_or(DAMAGED)))?;
        columns.insert(n, format!("{open}{}</{p}filterColumn>", wanted(k, p)));
        on.insert(n);
    }
    let new = format!("<{p}autoFilter ref=\"{}\">{}</{p}autoFilter>", said(a), columns.into_values().collect::<String>());
    let out = match all.kid("autoFilter") {
        Some(o) => {
            let whole = o.whole(xml);
            let from = o.tag.from;
            [&xml[..from], &new, &xml[from + whole.len()..]].concat()
        }
        None if all.tag.close => [&xml[..all.tag.from], &all.tag.with(&[], false), &new, &format!("</{p}{top}>"), &xml[all.tag.to..]].concat(),
        None => {
            // (a table's is its first)
            let before = if top == "table" { None } else { all.kids.iter().rfind(|k| BEFORE.contains(&k.tag.name) || k.tag.name == "scenarios") };
            let at = before.map_or(all.tag.to, |k| k.tag.from + k.whole(xml).len());
            [&xml[..at], &new, &xml[at..]].concat()
        }
    };
    Ok((out, !on.is_empty()))
}

// a sheet says that it is filtered
fn marked(xml: &str, on: bool) -> Result<String, Refused> {
    let mut t = Tags::new(xml);
    let mut top = None;
    while let Some(tag) = t.next()? {
        match (tag.name, tag.open) {
            ("sheetPr", true) => return Ok([&xml[..tag.from], &tag.with(&[("filterMode", on.then(|| "1".into()))], tag.close), &xml[tag.to..]].concat()),
            ("worksheet", true) => top = Some(tag),
            _ => break,
        }
    }
    let top = top.ok_or(DAMAGED)?;
    Ok(if on { format!("{}<{}sheetPr filterMode=\"1\"/>{}", &xml[..top.to], top.prefix, &xml[top.to..]) } else { xml.into() })
}

// the name Excel keeps for what is filtered in a sheet
fn named(xml: &str, sheet: usize, place: &str) -> Result<String, Refused> {
    const NAME: &str = "_xlnm._FilterDatabase";
    let is = |n: &Node| n.tag.name == "definedName" && n.tag.num("localSheetId") == Some(sheet as u32) && n.tag.attr("name").is_some_and(|x| x.eq_ignore_ascii_case(NAME));
    let mut had = false;
    let new = changed(xml, "", &mut |n| {
        had = had || is(n);
        Ok(Do { words: is(n).then(|| place.to_string()), ..Do::default() })
    })?;
    if had {
        return Ok(new.unwrap_or_else(|| xml.into()));
    }
    let nodes = Node::read(xml, "")?;
    let all = nodes.iter().find(|n| n.tag.name == "workbook" && !n.tag.close).ok_or(DAMAGED)?;
    let p = all.tag.prefix;
    let one = format!("<{p}definedName name=\"{NAME}\" localSheetId=\"{sheet}\" hidden=\"1\">{}</{p}definedName>", escaped(place));
    if let Some(names) = all.kid("definedNames").filter(|n| !n.tag.close) {
        return Ok([&xml[..names.tag.to], &one, &xml[names.tag.to..]].concat());
    }
    let last = all.kids.iter().rfind(|k| matches!(k.tag.name, "sheets" | "functionGroups" | "externalReferences")).ok_or(DAMAGED)?;
    let at = last.tag.from + last.whole(xml).len();
    Ok(format!("{}<{p}definedNames>{one}</{p}definedNames>{}", &xml[..at], &xml[at..]))
}

/// What a tag is to say: none takes it out
pub(crate) type Attrs = Vec<(&'static str, Option<String>)>;
/// Rows from the first to the last told changed: `attrs` says what of each
/// that is there, and of one without cells, which is put in unless that is nothing
pub(crate) fn rows(xml: &str, (first, last): (u32, u32), attrs: &dyn Fn(u32, Option<&Tag>) -> Attrs) -> Result<String, Refused> {
    let (mut out, mut done, mut t) = (String::with_capacity(xml.len() + 1024), 0, Tags::new(xml));
    let (mut before, mut inside, mut next) = (None::<u32>, false, first);
    while let Some(tag) = t.next()? {
        let mut fill = |to: u32, out: &mut String| {
            for r in next..to.min(last + 1) {
                let new: String = attrs(r, None).into_iter().filter_map(|(k, v)| v.map(|v| format!(" {k}=\"{}\"", escaped(&v)))).collect();
                if !new.is_empty() {
                    out.push_str(&format!("<{}row r=\"{}\"{new}/>", tag.prefix, r + 1));
                }
            }
            next = next.max(to);
        };
        if tag.name == "sheetData" {
            if tag.open && !tag.close {
                inside = true;
                continue;
            }
            out.push_str(&xml[done..tag.from]);
            if tag.open {
                // a sheet without a cell
                out.push_str(&tag.with(&[], false));
                fill(u32::MAX, &mut out);
                out.push_str(&format!("</{}sheetData>", tag.prefix));
                done = tag.to;
            } else {
                fill(u32::MAX, &mut out);
                done = tag.from;
            }
            out.push_str(&xml[done..]);
            return Ok(out);
        }
        if inside && tag.open && tag.name == "row" {
            let r = tag.num("r").map_or(Some(before.map_or(0, |b| b + 1)), |n| n.checked_sub(1)).ok_or(DAMAGED)?;
            before = Some(r);
            out.push_str(&xml[done..tag.from]);
            fill(r, &mut out);
            fill(r + 1, &mut String::new());
            done = tag.from;
            // (a row that says no number of its own must, once one is put in before it)
            let mut new = if first <= r && r <= last { attrs(r, Some(&tag)) } else { Vec::new() };
            if tag.attr("r").is_none() {
                new.push(("r", Some((r + 1).to_string())));
            }
            if new.iter().any(|(k, v)| tag.attr(k).as_deref() != v.as_deref()) {
                out.push_str(&tag.with(&new, tag.close));
                done = tag.to;
            }
        }
    }
    Err(LOST)
}
