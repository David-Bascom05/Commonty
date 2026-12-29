//! Cells merged into one and taken apart, and rows and columns that stand still
//! while the others scroll. Both are said in the sheet's own file; of the cells
//! only those that go under others are emptied
use crate::book::{Book, Cell, Changed, Key, AT_ONCE, MANY};
use crate::formula::{letters, Area, COLUMNS, ROWS};
use crate::shift::HELD;
use crate::styles::{Across, Look};
use crate::tree::Node;
use crate::{Refused, Value, DAMAGED};
use std::collections::{BTreeMap, HashSet};

const LOST: Refused = Refused("This can't be changed safely here. Nothing was changed.");
const MOST: u32 = 10_000; // rows, each merged by itself
/// what stands before the merged cells in a sheet
const BEFORE: [&str; 14] = ["sheetPr", "dimension", "sheetViews", "sheetFormatPr", "cols", "sheetData", "sheetCalcPr", "sheetProtection", "protectedRanges", "scenarios", "autoFilter", "sortState", "dataConsolidate", "customSheetViews"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Merge {
    /// into one, what is in it in the middle
    Center,
    One,
    /// each row by itself
    Rows,
    Apart,
}

impl Book {
    /// Cells made one, or taken apart; and how many lost what was in them. As in
    /// Excel the first of them is kept, or where that is empty the first that is not
    pub fn merge(&mut self, sheet: usize, a: Area, how: Merge, now: f64) -> Result<(Changed, usize), Refused> {
        let s = self.sheets.get(sheet).ok_or(DAMAGED)?;
        let file = s.file.clone().ok_or(DAMAGED)?;
        if s.locked {
            return Err(Refused("The sheet is protected in Excel, so its cells can't be merged here."));
        }
        if !a.is_real() {
            return Err(DAMAGED);
        }
        let meets = |m: &Area| m.top <= a.bottom && m.bottom >= a.top && m.left <= a.right && m.right >= a.left;
        let over = |m: &Area| meets(m) && !(a.holds(m.top, m.left) && a.holds(m.bottom, m.right));
        let new: Vec<Area> = match how {
            Merge::Apart => Vec::new(),
            Merge::Rows if a.left == a.right => Vec::new(),
            Merge::Rows if a.bottom - a.top >= MOST => return Err(Refused("That is more rows than can be merged at once.")),
            Merge::Rows => (a.top..=a.bottom).map(|r| Area { top: r, bottom: r, ..a }).collect(),
            _ if (a.top, a.left) == (a.bottom, a.right) => Vec::new(),
            _ => vec![a],
        };
        if new.is_empty() && (how != Merge::Apart || !s.merged.iter().any(meets)) {
            return Ok((self.told(&[]), 0));
        }
        if how != Merge::Apart {
            if s.merged.iter().any(over) {
                return Err(Refused("Some of these cells are merged with others. Choose all of those too."));
            }
            if self.tables.iter().any(|t| t.sheet == sheet && meets(&t.area)) {
                return Err(Refused("Cells of a table can't be merged."));
            }
            if s.arrays.iter().any(meets) {
                return Err(Refused("Some of these cells are part of a formula over several cells, so they can't be merged here."));
            }
            if s.pivots.iter().any(meets) {
                return Err(Refused("Some of these cells are part of a pivot table, so they can't be merged here."));
            }
        }
        let mut mid = Book::open(self.bytes()?).map_err(|_| LOST)?;
        self.carry(&mut mid, Default::default(), &Some, now)?;
        let lost = mid.emptied(sheet, &new, now)?;
        if how == Merge::Center {
            mid.dressed(sheet, Area { bottom: a.top, right: a.left, ..a }, Look { across: Some(Some(Across::Center)), ..Look::default() }, None, None)?;
        }
        let drawn = Book::open(mid.bytes()?).map_err(|_| LOST)?;
        let xml = with_merged(&drawn.package.text(&file)?, &meets, &new)?;
        let mut done = Book::open(drawn.package.with(&BTreeMap::from([(file, Some(xml))]))?).map_err(|_| LOST)?;
        let areas = |all: &[Area]| all.iter().map(|m| (m.top, m.left, m.bottom, m.right)).collect::<HashSet<_>>();
        let wanted: Vec<Area> = mid.sheets[sheet].merged.iter().filter(|m| !meets(m)).chain(&new).copied().collect();
        if !drawn.has_the_cells_of(&done) || areas(&done.sheets[sheet].merged) != areas(&wanted) {
            return Err(LOST);
        }
        mid.carry(&mut done, Default::default(), &Some, now)?;
        let at = (sheet, a.top, a.left);
        self.became(done, at);
        while self.held_cells() > HELD && self.forget() {}
        Ok((self.whole(Some(at)), lost))
    }

    // of each area only its first cell holds anything then; how many others did
    fn emptied(&mut self, sheet: usize, areas: &[Area], now: f64) -> Result<usize, Refused> {
        // (they are all as wide as each other, one under the other)
        let (Some(first), Some(last)) = (areas.first(), areas.last()) else { return Ok(0) };
        let of = |r: u32| if areas.len() > 1 { (r - first.top) as usize } else { 0 };
        let mut full: BTreeMap<usize, Vec<(u32, u32)>> = BTreeMap::new();
        for (c, column) in self.sheets[sheet].columns.iter().enumerate().take(first.right as usize + 1).skip(first.left as usize) {
            let from = column.rows.partition_point(|r| *r < first.top);
            for (r, x) in column.rows[from..].iter().zip(&column.cells[from..]).take_while(|(r, _)| **r <= last.bottom) {
                if x.value != Value::Empty || x.formula != 0 {
                    full.entry(of(*r)).or_default().push((*r, c as u32));
                }
            }
        }
        let (mut lost, mut moves) = (0, Vec::new());
        let mut after: BTreeMap<Key, Option<Cell>> = BTreeMap::new();
        for (i, mut cells) in full {
            cells.sort_unstable();
            let kept = cells.remove(0);
            lost += cells.len();
            if kept != (areas[i].top, areas[i].left) {
                moves.push((kept, areas[i]));
            }
            for (r, c) in cells {
                after.insert((sheet, r, c), self.bared((sheet, r, c)));
            }
        }
        if after.len() + moves.len() > AT_ONCE {
            return Err(MANY);
        }
        self.apply(after, now, &HashSet::new())?;
        // one that moves is cut and put in: formulas go on meaning it
        for ((r, c), to) in moves {
            const STAYS: Refused = Refused("What is in these cells can't move to the first of them: the file has a name for it, or a formula over several cells uses it.");
            self.copy(sheet, Area { top: r, left: c, bottom: r, right: c }, true)?;
            let bare = self.bared((sheet, r, c));
            self.apply(BTreeMap::from([((sheet, r, c), bare)]), now, &HashSet::new())?;
            self.paste(sheet, Area { bottom: to.top, right: to.left, ..to }, now).map_err(|_| STAYS)?;
        }
        Ok(lost)
    }
    // a cell with nothing in it, in the look it has
    fn bared(&self, (s, r, c): Key) -> Option<Cell> {
        self.sheets[s].get(r, c).filter(|x| x.style != 0).map(|x| Cell { style: x.style, ..Cell::default() })
    }

    /// The first rows and columns stand still while the others scroll; none of either: all scroll
    pub fn freeze(&mut self, sheet: usize, rows: u32, columns: u32, now: f64) -> Result<Changed, Refused> {
        let file = self.sheets.get(sheet).and_then(|s| s.file.clone()).ok_or(DAMAGED)?;
        if rows >= ROWS || columns >= COLUMNS {
            return Err(DAMAGED);
        }
        let mid = Book::open(self.bytes()?).map_err(|_| LOST)?;
        let xml = mid.package.text(&file)?;
        let new = with_pane(&xml, rows, columns)?;
        if new == xml {
            return Ok(self.told(&[]));
        }
        let mut new = Book::open(mid.package.with(&BTreeMap::from([(file, Some(new))]))?).map_err(|_| LOST)?;
        if !mid.has_the_cells_of(&new) {
            return Err(LOST);
        }
        self.carry(&mut new, Default::default(), &Some, now)?;
        let at = (sheet, rows, columns);
        self.became(new, at);
        while self.held_cells() > HELD && self.forget() {}
        Ok(self.whole(Some(at)))
    }
}

fn name(a: Area) -> String {
    format!("{}{}:{}{}", letters(a.left), a.top + 1, letters(a.right), a.bottom + 1)
}

// the sheet with its merged cells anew: those that meet what is chosen go
fn with_merged(xml: &str, meets: &dyn Fn(&Area) -> bool, new: &[Area]) -> Result<String, Refused> {
    let nodes = Node::read(xml, "sheetData")?;
    let all = nodes.iter().find(|n| n.tag.name == "worksheet").ok_or(DAMAGED)?;
    let p = all.tag.prefix;
    let old = all.kid("mergeCells");
    let mut out: Vec<String> = old.map_or(&[][..], |o| &o.kids[..]).iter().filter(|k| k.tag.name == "mergeCell" && !k.tag.attr("ref").and_then(|r| Area::read(&r)).is_some_and(|a| meets(&a))).map(|k| k.whole(xml).to_string()).collect();
    out.extend(new.iter().map(|a| format!("<{p}mergeCell ref=\"{}\"/>", name(*a))));
    let list = if out.is_empty() { String::new() } else { format!("<{p}mergeCells count=\"{}\">{}</{p}mergeCells>", out.len(), out.concat()) };
    let (from, to) = match old {
        Some(o) => (o.tag.from, o.tag.from + o.whole(xml).len()),
        None => all.kids.iter().rfind(|k| BEFORE.contains(&k.tag.name)).map(|k| k.tag.from + k.whole(xml).len()).map(|at| (at, at)).ok_or(DAMAGED)?,
    };
    Ok([&xml[..from], &list, &xml[to..]].concat())
}

// each view of the sheet with this pane, or with none. What is chosen in it stays so
fn with_pane(xml: &str, rows: u32, columns: u32) -> Result<String, Refused> {
    let nodes = Node::read(xml, "sheetData")?;
    let all = nodes.iter().find(|n| n.tag.name == "worksheet").ok_or(DAMAGED)?;
    let p = all.tag.prefix;
    let none = rows == 0 && columns == 0;
    let (pane, others): (&str, &[&str]) = match (rows > 0, columns > 0) {
        (true, true) => ("bottomRight", &["topRight", "bottomLeft"]),
        (true, false) => ("bottomLeft", &[]),
        _ => ("topRight", &[]),
    };
    let said = if none { String::new() } else {
        let split = |k: &str, n: u32| if n > 0 { format!(" {k}=\"{n}\"") } else { String::new() };
        format!("<{p}pane{}{} topLeftCell=\"{}{}\" activePane=\"{pane}\" state=\"frozen\"/>{}", split("xSplit", columns), split("ySplit", rows), letters(columns), rows + 1, others.iter().map(|o| format!("<{p}selection pane=\"{o}\"/>")).collect::<String>())
    };
    let Some(views) = all.kid("sheetViews").filter(|v| v.kid("sheetView").is_some()) else {
        if none {
            return Ok(xml.into());
        }
        let new = format!("<{p}sheetViews><{p}sheetView workbookViewId=\"0\">{said}</{p}sheetView></{p}sheetViews>");
        // (a list of views without any goes)
        let (from, to) = match all.kid("sheetViews") {
            Some(o) => (o.tag.from, o.tag.from + o.whole(xml).len()),
            None => all.kids.iter().rfind(|k| BEFORE[..2].contains(&k.tag.name)).map(|k| k.tag.from + k.whole(xml).len()).map(|at| (at, at)).unwrap_or((all.tag.to, all.tag.to)),
        };
        return Ok([&xml[..from], &new, &xml[to..]].concat());
    };
    let (mut out, mut done) = (String::with_capacity(xml.len() + 512), 0);
    for v in views.kids.iter().filter(|k| k.tag.name == "sheetView") {
        let had = v.kid("pane");
        if none && had.is_none() {
            continue;
        }
        let active = had.and_then(|h| h.tag.attr("activePane")).map_or("topLeft".to_string(), |a| a.into_owned());
        let of = |k: &Node| k.tag.attr("pane").map_or("topLeft".to_string(), |a| a.into_owned());
        let chosen = v.kids.iter().filter(|k| k.tag.name == "selection").find(|k| of(k) == active).or_else(|| v.kid("selection"));
        let chosen = chosen.map_or(String::new(), |k| k.tag.with(&[("pane", (!none).then(|| pane.into()))], true));
        let chosen = if chosen.is_empty() && !none { format!("<{p}selection pane=\"{pane}\"/>") } else { chosen };
        let rest: String = v.kids.iter().filter(|k| !["pane", "selection"].contains(&k.tag.name)).map(|k| k.whole(xml)).collect();
        // what stands still begins with the first row, and a page laid out has no such thing
        let mut attrs = vec![("topLeftCell", None)];
        if v.tag.attr("view").as_deref() == Some("pageLayout") {
            attrs.push(("view", None));
        }
        out.push_str(&xml[done..v.tag.from]);
        out.push_str(&format!("{}{said}{chosen}{rest}</{p}sheetView>", v.tag.with(&attrs, false)));
        done = v.tag.from + v.whole(xml).len();
    }
    out.push_str(&xml[done..]);
    Ok(out)
}
