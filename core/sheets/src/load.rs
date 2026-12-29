//! An Excel file read whole, as far as changing it needs
use crate::book::{Cell, Column, Formula, Sheet, Table};
use crate::formula::{self, Area, Expr, COLUMNS, ROWS};
use crate::package::Package;
use crate::styles::Styles;
use crate::xml::{cell_said, Tag, Tags};
use crate::{Refused, Value, DAMAGED};
use std::collections::HashMap;
use std::sync::Arc;

const SHEETS: usize = 2_000;
const CELLS: usize = 2_000_000;
const TOO_LARGE: Refused = Refused("This spreadsheet is too large to be changed here.");

/// By id, what a file of the package names: the last word of its kind, and the file
pub(crate) fn links(p: &Package, of: &str) -> Result<HashMap<String, (String, String)>, Refused> {
    let (dir, file) = of.rsplit_once('/').unwrap_or(("", of));
    let at = format!("{dir}/_rels/{file}.rels");
    let mut out = HashMap::new();
    if !p.has(&at) {
        return Ok(out);
    }
    let xml = p.text(&at)?;
    let mut t = Tags::new(&xml);
    while let Some(tag) = t.next()? {
        if tag.name != "Relationship" || !tag.open || tag.attr("TargetMode").as_deref() == Some("External") {
            continue;
        }
        if let (Some(id), Some(kind), Some(to)) = (tag.attr("Id"), tag.attr("Type"), tag.attr("Target")) {
            let mut path: Vec<&str> = if to.starts_with('/') { Vec::new() } else { dir.split('/').filter(|d| !d.is_empty()).collect() };
            for part in to.split('/') {
                match part {
                    ".." => drop(path.pop()),
                    "" | "." => {}
                    _ => path.push(part),
                }
            }
            out.insert(id.into(), (kind.rsplit('/').next().unwrap_or_default().into(), path.join("/")));
        }
    }
    Ok(out)
}
pub(crate) fn of_kind(links: &HashMap<String, (String, String)>, kind: &str) -> Option<String> {
    links.values().find(|(k, _)| k == kind).map(|(_, f)| f.clone())
}

pub(crate) struct Loaded {
    pub(crate) main: String,
    pub(crate) styles_file: Option<String>,
    pub(crate) sheets: Vec<Sheet>,
    pub(crate) styles: Styles,
    pub(crate) formulas: Vec<Formula>,
    pub(crate) names: HashMap<(Option<usize>, String), Option<Expr>>,
    pub(crate) tables: Vec<Table>,
    pub(crate) from_1904: bool,
    /// everything is to be worked out on opening
    pub(crate) undone: bool,
    /// not worked out by what is shown, "precision as displayed"
    pub(crate) exact: bool,
}

pub(crate) fn load(p: &Package) -> Result<Loaded, Refused> {
    if p.any("_xmlsignatures/") {
        return Err(Refused("This spreadsheet is signed. A change would break its signature."));
    }
    let main = of_kind(&links(p, "")?, "officeDocument").unwrap_or_else(|| "xl/workbook.xml".into());
    if !p.has(&main) {
        return Err(Refused("This file is not a spreadsheet."));
    }
    let named = links(p, &main)?;
    let xml = p.text(&main)?;
    let (mut t, mut places, mut names, mut from_1904) = (Tags::new(&xml), Vec::new(), Vec::new(), false);
    let (mut undone, mut exact) = (false, true);
    while let Some(tag) = t.next()? {
        match tag.name {
            "calcPr" if tag.open => (undone, exact) = (tag.on("fullCalcOnLoad").unwrap_or(false), tag.on("fullPrecision").unwrap_or(true)),
            "workbookPr" if tag.open => from_1904 = tag.on("date1904").unwrap_or(false),
            "sheet" if tag.open => {
                let to = tag.attr("id").and_then(|id| named.get(&*id)).filter(|(k, f)| k == "worksheet" && p.has(f));
                places.push((tag.attr("name").unwrap_or_default().to_string(), to.map(|(_, f)| f.clone())));
                if places.len() > SHEETS {
                    return Err(TOO_LARGE);
                }
            }
            "definedName" if tag.open && !tag.close => {
                let (name, sheet) = (tag.attr("name").unwrap_or_default().to_uppercase(), tag.num("localSheetId").map(|n| n as usize));
                // (one that says a cell from where it is used is not known here)
                let of = formula::read(&t.words()?, 0, 0).filter(settled);
                names.push(((sheet, name), of));
            }
            _ => {}
        }
    }
    let styles_file = of_kind(&named, "styles").filter(|f| p.has(f));
    let styles = Styles::read(styles_file.as_ref().map(|f| p.text(f)).transpose()?.as_deref())?;
    let shared = match of_kind(&named, "sharedStrings").filter(|f| p.has(f)) {
        Some(f) => texts(&p.text(&f)?)?,
        None => Vec::new(),
    };
    let mut out = Loaded { main, styles_file, sheets: Vec::new(), styles, formulas: vec![Formula::none()], names: names.into_iter().collect(), tables: Vec::new(), from_1904, undone, exact };
    let mut left = CELLS;
    for (name, file) in places {
        let mut s = Sheet { low: name.to_lowercase(), name, file, ..Sheet::default() };
        if let Some(file) = s.file.clone() {
            cells(&p.text(&file)?, &shared, from_1904, &mut s, &mut out.formulas, &mut left)?;
            for (kind, f) in links(p, &file)?.into_values() {
                if (kind != "table" && kind != "pivotTable") || !p.has(&f) {
                    continue;
                }
                let xml = p.text(&f)?;
                let mut t = Tags::new(&xml);
                let mut table = None;
                while let Some(tag) = t.next()? {
                    match tag.name {
                        "table" if tag.open => {
                            let area = tag.attr("ref").and_then(|r| Area::read(&r)).ok_or(DAMAGED)?;
                            let name = tag.attr("displayName").or_else(|| tag.attr("name")).unwrap_or_default().to_lowercase();
                            table = Some(Table { name, sheet: out.sheets.len(), area, head: tag.num("headerRowCount").unwrap_or(1).min(1), foot: tag.num("totalsRowCount").unwrap_or(0).min(1), columns: Vec::new(), filter: None });
                        }
                        "tableColumn" if tag.open => {
                            if let Some(t) = &mut table {
                                t.columns.push(cell_said(tag.attr("name").unwrap_or_default().to_string()).to_lowercase());
                            }
                        }
                        "autoFilter" if tag.open => {
                            if let Some(t) = &mut table {
                                t.filter = filter(&xml, &tag)?;
                            }
                        }
                        "location" if tag.open => s.pivots.extend(tag.attr("ref").and_then(|r| Area::read(&r))),
                        _ => {}
                    }
                }
                out.tables.extend(table);
            }
        }
        out.sheets.push(s);
    }
    Ok(out)
}

// what a filter is over, and whether it is on
fn filter(xml: &str, tag: &Tag) -> Result<Option<(Area, bool)>, Refused> {
    let mut t = Tags::new(xml);
    t.at = tag.to;
    let to = Tags { s: xml, at: tag.to }.past(tag)?;
    let mut on = false;
    while let Some(x) = t.next()?.filter(|x| !tag.close && x.from < to) {
        // one that only hides its button filters nothing
        on = on || (x.open && !matches!(x.name, "filterColumn" | "extLst" | "ext"));
    }
    Ok(tag.attr("ref").and_then(|r| Area::read(&r)).map(|a| (a, on)))
}

// whether an expression means the same cells wherever it is used
fn settled(e: &Expr) -> bool {
    let mut yes = true;
    e.each(&mut |e| if let Expr::Ref(r) = e { yes = yes && r.sheet.is_some() && [r.from.0, r.from.1, r.to.0, r.to.1].iter().all(|c| c.fixed) });
    yes
}

fn texts(xml: &str) -> Result<Vec<Arc<str>>, Refused> {
    let (mut t, mut out) = (Tags::new(xml), Vec::new());
    while let Some(tag) = t.next()? {
        if tag.name == "si" && tag.open {
            out.push(if tag.close { "".into() } else { rich(&mut t, "si")?.into() });
        }
    }
    Ok(out)
}
// all the <t> up to the end of `end`, but how a word is read aloud
fn rich(t: &mut Tags, end: &str) -> Result<String, Refused> {
    let mut out = String::new();
    while let Some(tag) = t.next()? {
        match tag.name {
            n if n == end && !tag.open => return Ok(cell_said(out)),
            "rPh" if tag.open => drop(t.past(&tag)?),
            "t" if tag.open && !tag.close => out.push_str(&t.words()?),
            _ => {}
        }
    }
    Err(DAMAGED)
}

fn cells(xml: &str, shared: &[Arc<str>], from_1904: bool, s: &mut Sheet, formulas: &mut Vec<Formula>, left: &mut usize) -> Result<(), Refused> {
    let (mut t, mut r, mut c) = (Tags::new(xml), 0u32, 0u32);
    // one formula many cells share, by its number: where its text stands in `formulas`
    let mut groups: HashMap<u32, u32> = HashMap::new();
    let mut before = None;
    let mut waiting: Vec<(u32, u32, u32)> = Vec::new();
    let mut inside = false;
    while let Some(tag) = t.next()? {
        if tag.name == "sheetData" {
            inside = tag.open && !tag.close;
        }
        // (what floats over the cells has rows of its own, after them)
        if !tag.open || (!inside && matches!(tag.name, "row" | "c")) {
            continue;
        }
        match tag.name {
            "row" => {
                r = tag.num("r").map_or(Some(before.map_or(0, |b: u32| b + 1)), |n| n.checked_sub(1)).filter(|r| *r < ROWS).ok_or(DAMAGED)?;
                if before.is_some_and(|b| r <= b) {
                    return Err(DAMAGED);
                }
                before = Some(r);
                c = 0;
                if tag.on("hidden") == Some(true) {
                    s.hidden.insert(r);
                }
                if let Some(n) = tag.num("s").filter(|_| tag.on("customFormat") == Some(true)) {
                    s.row_looks.insert(r, n);
                }
            }
            "c" => {
                let b = before.ok_or(DAMAGED)?;
                if let Some(at) = tag.attr("r") {
                    let at = Area::read(&at).filter(|a| a.top == b && a.left >= c).ok_or(DAMAGED)?;
                    c = at.left;
                }
                if c >= COLUMNS {
                    return Err(DAMAGED);
                }
                let (style, kind) = (tag.num("s").unwrap_or(0), tag.attr("t").unwrap_or("n".into()));
                let (mut value, mut formula, mut bare) = (Value::Empty, 0, false);
                if !tag.close {
                    loop {
                        let x = t.next()?.ok_or(DAMAGED)?;
                        match x.name {
                            "c" if !x.open => break,
                            "c" | "row" | "sheetData" => return Err(DAMAGED),
                            "is" if x.open && !x.close => value = Value::Text(rich(&mut t, "is")?.into()),
                            "f" if x.open => {
                                let text = if x.close { String::new() } else { t.words()? };
                                let group = x.num("si").filter(|_| x.attr("t").as_deref() == Some("shared"));
                                if let Some(a) = x.attr("ref").filter(|_| matches!(x.attr("t").as_deref(), Some("array" | "dataTable"))) {
                                    s.arrays.push(Area::read(&a).ok_or(DAMAGED)?);
                                }
                                let known = matches!(x.attr("t").as_deref(), None | Some("normal" | "shared"));
                                if text.is_empty() && group.is_some() {
                                    waiting.push((r, c, group.unwrap_or(0)));
                                } else {
                                    formula = u32::try_from(formulas.len()).map_err(|_| TOO_LARGE)?;
                                    if let Some(g) = group {
                                        groups.insert(g, formula);
                                    }
                                    let array = x.attr("t").as_deref() == Some("array");
                                    let tree = if known || array { formula::read(&text, r, c) } else { None };
                                    let over = if array { x.attr("ref").and_then(|a| Area::read(&a)) } else { None };
                                    formulas.push(Formula { shared: group, over, ..Formula::of(text.into(), (r, c), tree) });
                                }
                            }
                            "v" if x.open && !x.close => {
                                let raw = t.words()?;
                                value = read(&kind, raw, shared, from_1904)?;
                            }
                            // a formula that comes to no letters
                            "v" => bare = x.open && kind == "str",
                            _ => {}
                        }
                    }
                }
                if bare && value == Value::Empty {
                    value = Value::Text("".into());
                }
                *left = left.checked_sub(1).ok_or(TOO_LARGE)?;
                s.column(c).push(r, Cell { value, style, formula, ..Cell::default() }).ok_or(DAMAGED)?;
                c += 1;
            }
            "col" if s.column_looks.len() < COLUMNS as usize => {
                if let (Some(a), Some(b), Some(n)) = (tag.num("min"), tag.num("max"), tag.num("style")) {
                    s.column_looks.push((a.saturating_sub(1), b.saturating_sub(1), n));
                }
            }
            // (a view of its own someone made has its own)
            "customSheetViews" => drop(t.past(&tag)?),
            "autoFilter" => s.filter = filter(xml, &tag)?,
            "mergeCell" => s.merged.extend(tag.attr("ref").and_then(|r| Area::read(&r))),
            "sheetProtection" => s.locked = tag.on("sheet").unwrap_or(false),
            _ => {}
        }
    }
    // the cells of a formula over several have its results, and no formula of
    // their own in the file: they go out of date with it
    for a in s.arrays.clone() {
        let Some(f) = s.get(a.top, a.left).map(|c| c.formula).filter(|f| *f != 0) else { continue };
        for column in s.columns.iter_mut().take(a.right as usize + 1).skip(a.left as usize) {
            let from = column.rows.partition_point(|r| *r < a.top);
            let to = column.rows.partition_point(|r| *r <= a.bottom);
            for cell in &mut column.cells[from..to] {
                if cell.formula == 0 {
                    cell.formula = f;
                }
            }
        }
    }
    for (r, c, g) in waiting {
        let f = *groups.get(&g).ok_or(DAMAGED)?;
        s.column(c).get_mut(r).ok_or(DAMAGED)?.formula = f;
    }
    // a program that works nothing out may write a formula and no result
    for cell in s.columns.iter_mut().flat_map(|c| &mut c.cells) {
        cell.stale = cell.formula != 0 && cell.value == Value::Empty;
    }
    Ok(())
}

fn read(kind: &str, raw: String, shared: &[Arc<str>], from_1904: bool) -> Result<Value, Refused> {
    let t = raw.trim();
    if raw.is_empty() {
        return Ok(if kind == "str" { Value::Text("".into()) } else { Value::Empty });
    }
    Ok(match kind {
        "s" => Value::Text(t.parse::<usize>().ok().and_then(|n| shared.get(n)).ok_or(DAMAGED)?.clone()),
        "str" | "inlineStr" => Value::Text(cell_said(raw).into()),
        "b" => Value::Bool(t == "1" || t == "true"),
        "e" => Value::Error(t.into()),
        // "2026-12-24T18:30:00", as a few programs write days
        "d" => {
            let (d, h) = t.split_once('T').unwrap_or((t, ""));
            let p: Vec<i64> = d.split('-').filter_map(|x| x.parse().ok()).collect();
            let c: Vec<f64> = h.trim_end_matches('Z').split(':').filter_map(|x| x.parse().ok()).collect();
            let day = if p.len() == 3 { crate::typed::serial(p[0], p[1], p[2], from_1904) } else { None };
            day.map_or(Value::Text(raw.into()), |n| Value::Number(n as f64 + c.iter().zip([3600.0, 60.0, 1.0]).map(|(a, b)| a * b).sum::<f64>() / 86_400.0))
        }
        _ => Value::Number(t.parse().ok().filter(|n: &f64| n.is_finite()).ok_or(DAMAGED)?),
    })
}

impl Column {
    /// The next cell down
    fn push(&mut self, r: u32, cell: Cell) -> Option<()> {
        if self.rows.last().is_some_and(|l| *l >= r) {
            return None;
        }
        self.rows.push(r);
        self.cells.push(cell);
        Some(())
    }
}
