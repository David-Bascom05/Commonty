//! An open workbook: its cells, what is typed into them, and back again
use crate::follow::{self, Move, Sheets, To};
use crate::formula::{self, Area, Expr, Uses, COLUMNS, ROWS};
use crate::graph::{Around, Graph};
use crate::load::{self, Loaded};
use crate::package::Package;
use crate::series::How;
use crate::styles::{Borders, Look, Made, Numbers, Shape, Styles};
use crate::work::{year, Run};
use crate::{functions, typed, Order, Refused, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// Sheet, row and column, each from 0
pub(crate) type Key = (usize, u32, u32);

/// cells changed at once, and all that undo keeps
pub(crate) const AT_ONCE: usize = 100_000;
const KEPT: usize = 2_000_000;
/// characters of a cell, as in Excel
const LONGEST: usize = 32_767;
pub(crate) const NONE: Refused = Refused("There is no such cell.");
pub(crate) const MANY: Refused = Refused("That is more cells than can be changed at once.");
const OVER: &str = "A formula over several cells can't be copied here.";
/// functions that fetch or run something: never typed here, whatever the file has
const REACHES_OUT: [&str; 4] = ["WEBSERVICE", "RTD", "CALL", "REGISTER.ID"];
/// the year where the clock says none
pub(crate) const FALLBACK: i64 = 2026;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cell {
    pub(crate) value: Value,
    pub(crate) style: u32,
    /// its place in `Book::formulas`; 0 is none
    pub(crate) formula: u32,
    /// what it was worked out from has changed since, and it was not worked out again
    pub(crate) stale: bool,
    /// to be worked out: only while a change is made
    pub(crate) wait: bool,
}

pub(crate) struct Formula {
    pub(crate) text: Arc<str>,
    /// the cell its text is written for: another that shares it reads it moved
    pub(crate) at: (u32, u32),
    pub(crate) tree: Option<Expr>,
    pub(crate) shared: Option<u32>,
    /// the cells it is over as one, `{=…}`
    pub(crate) over: Option<Area>,
    /// it is another each time: TODAY, RAND
    pub(crate) again: bool,
    /// it uses a function not known here
    pub(crate) strange: bool,
}
impl Formula {
    pub(crate) fn none() -> Formula {
        Formula::of("".into(), (0, 0), None)
    }
    pub(crate) fn of(text: Arc<str>, at: (u32, u32), tree: Option<Expr>) -> Formula {
        let (mut again, mut strange, mut read) = (false, false, tree.is_some());
        if let Some(t) = &tree {
            t.each(&mut |e| match e {
                Expr::Call(n, _) => {
                    again = again || functions::is_new_each_time(n);
                    strange = strange || !functions::is_known(n);
                }
                Expr::Unknown => read = false,
                _ => {}
            });
        }
        // what can't be read as a tree may still name one
        strange = strange || (!read && !formula::strangers(&text).is_empty());
        Formula { text, at, tree, shared: None, over: None, again, strange }
    }
}

#[derive(Default)]
pub(crate) struct Column {
    pub(crate) rows: Vec<u32>,
    pub(crate) cells: Vec<Cell>,
}
impl Column {
    pub(crate) fn get(&self, r: u32) -> Option<&Cell> {
        self.rows.binary_search(&r).ok().map(|i| &self.cells[i])
    }
    pub(crate) fn get_mut(&mut self, r: u32) -> Option<&mut Cell> {
        self.rows.binary_search(&r).ok().map(|i| &mut self.cells[i])
    }
    fn put(&mut self, r: u32, cell: Option<Cell>) {
        match (self.rows.binary_search(&r), cell) {
            (Ok(i), Some(c)) => self.cells[i] = c,
            (Ok(i), None) => {
                self.rows.remove(i);
                self.cells.remove(i);
            }
            (Err(i), Some(c)) => {
                self.rows.insert(i, r);
                self.cells.insert(i, c);
            }
            (Err(_), None) => {}
        }
    }
}

#[derive(Default)]
pub(crate) struct Sheet {
    pub(crate) name: String,
    /// in small letters, as formulas are read
    pub(crate) low: String,
    /// None for a sheet that is a chart
    pub(crate) file: Option<String>,
    pub(crate) columns: Vec<Column>,
    pub(crate) merged: Vec<Area>,
    pub(crate) arrays: Vec<Area>,
    pub(crate) pivots: Vec<Area>,
    pub(crate) locked: bool,
    pub(crate) hidden: BTreeSet<u32>,
    /// what is filtered, its headings with it, and whether a column of it is
    pub(crate) filter: Option<(Area, bool)>,
    /// the looks a new cell gets: of its row, or of its column (from, to, style)
    pub(crate) row_looks: HashMap<u32, u32>,
    pub(crate) column_looks: Vec<(u32, u32, u32)>,
}
impl Sheet {
    pub(crate) fn style(&self, r: u32, c: u32) -> u32 {
        self.get(r, c).map_or_else(|| self.bare(r, c), |c| c.style)
    }
    /// the look of a place without a cell
    pub(crate) fn bare(&self, r: u32, c: u32) -> u32 {
        self.row_looks.get(&r).copied().or_else(|| self.column_looks.iter().find(|(a, b, _)| (*a..=*b).contains(&c)).map(|x| x.2)).unwrap_or(0)
    }
    pub(crate) fn column(&mut self, c: u32) -> &mut Column {
        let c = c as usize;
        if self.columns.len() <= c {
            self.columns.resize_with(c + 1, Column::default);
        }
        &mut self.columns[c]
    }
    pub(crate) fn get(&self, r: u32, c: u32) -> Option<&Cell> {
        self.columns.get(c as usize)?.get(r)
    }
}

/// A table of a sheet, all in small letters
pub(crate) struct Table {
    pub(crate) name: String,
    pub(crate) sheet: usize,
    pub(crate) area: Area,
    pub(crate) head: u32,
    pub(crate) foot: u32,
    pub(crate) columns: Vec<String>,
    pub(crate) filter: Option<(Area, bool)>,
}

/// A cell as it is now
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub sheet: usize,
    pub row: u32,
    pub column: u32,
    pub value: Value,
    /// its style in the file; one from `Changed::styles` where the change gave it another
    pub style: u32,
    /// its result is out of date and is not in the file until Excel works it out
    pub stale: bool,
    /// out of date, but `value` is what was last saved, and stays in the file:
    /// its formula uses a function not known here
    pub kept: bool,
}

/// What a change came to
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changed {
    pub cells: Vec<Shown>,
    /// styles that are new
    pub styles: Vec<Made>,
    /// the first cell the person changed: sheet, row and column
    pub at: Option<(usize, u32, u32)>,
    pub undo: bool,
    pub redo: bool,
    /// differs from what was last saved
    pub unsaved: bool,
    /// results out of date, on all sheets
    pub stale: usize,
    /// those of them that show what was last saved
    pub kept: usize,
    /// rows or columns came or went: the file to be shown anew, before `cells`
    pub file: Option<Vec<u8>>,
}

/// A cell as it is typed
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    /// why it can't be changed
    pub fixed: Option<Refused>,
    /// the number of its look, or of the row's or column's it would have
    pub style: u32,
}

struct Step {
    id: u64,
    at: Key,
    before: Vec<(Key, Option<Cell>)>,
    after: Vec<(Key, Option<Cell>)>,
}

pub struct Book {
    pub(crate) package: Package,
    pub(crate) main: String,
    pub(crate) styles_file: Option<String>,
    pub(crate) sheets: Vec<Sheet>,
    pub(crate) styles: Styles,
    pub(crate) formulas: Vec<Formula>,
    pub(crate) names: HashMap<(Option<usize>, String), Option<Expr>>,
    pub(crate) tables: Vec<Table>,
    pub(crate) from_1904: bool,
    pub(crate) undone: bool,
    pub(crate) exact: bool,
    /// what the file has in the cells that were changed
    pub(crate) first: BTreeMap<Key, Option<Cell>>,
    graph: Option<Graph>,
    steps: Vec<Step>,
    /// how many of `steps` are done: the rest were taken back
    done: usize,
    /// the last step that is not kept any more; and the one it stood at when it was saved
    base: u64,
    saved: u64,
    steps_made: u64,
    pub(crate) stale: usize,
    pub(crate) kept: usize,
    uses: Option<Uses>,
    /// cells whose formula was tried on the file's own cells; those that came
    /// to something else, and their formulas
    pub(crate) tried: HashSet<Key>,
    pub(crate) doubted: HashSet<Key>,
    pub(crate) odd: HashSet<u32>,
    /// formulas to be worked out with the first change: they have no result
    pending: Vec<Key>,
    /// and those that are with every change
    again: Vec<Key>,
    /// what was copied: how many rows and columns, and its cells
    held: Option<Held>,
    /// the book before rows, columns or sheets last came or went, each with what was
    /// done to it; and those taken back
    earlier: Vec<Book>,
    began: Option<Key>,
    /// where to look once it is taken back, if not there
    back: Option<Key>,
    later: Vec<Book>,
}

struct Held {
    from: Key,
    rows: u32,
    columns: u32,
    /// cut, not copied: its formulas mean the same cells as before
    cut: bool,
    /// the step in which the formulas that mean its cells followed them
    followed: Option<u64>,
    cells: Vec<(u32, u32, Cell)>,
}

impl Book {
    pub fn open(bytes: Vec<u8>) -> Result<Book, Refused> {
        let package = Package::open(bytes)?;
        // two of one name: which is meant can't be said
        let loaded = load::load(&package)?;
        let names: HashSet<&str> = loaded.sheets.iter().map(|s| &*s.name).collect();
        if names.len() < loaded.sheets.len() {
            return Err(crate::DAMAGED);
        }
        let Loaded { main, styles_file, sheets, styles, formulas, names, tables, from_1904, undone, exact } = loaded;
        let (mut pending, mut again, mut stale) = (Vec::new(), Vec::new(), 0);
        for (s, sheet) in sheets.iter().enumerate() {
            for (c, column) in sheet.columns.iter().enumerate() {
                for (r, x) in column.rows.iter().zip(&column.cells).filter(|(_, x)| x.formula != 0) {
                    stale += usize::from(x.stale);
                    if x.stale || undone {
                        pending.push((s, *r, c as u32));
                    }
                    if formulas[x.formula as usize].again {
                        again.push((s, *r, c as u32));
                    }
                }
            }
        }
        Ok(Book { package, main, styles_file, sheets, styles, formulas, names, tables, from_1904, undone, exact, first: BTreeMap::new(), graph: None, steps: Vec::new(), done: 0, base: 0, saved: 0, steps_made: 0, stale, kept: 0, uses: None, tried: HashSet::new(), doubted: HashSet::new(), odd: HashSet::new(), pending, again, held: None, began: None, back: None, earlier: Vec::new(), later: Vec::new() })
    }

    /// The sheet of this name
    pub fn sheet(&self, name: &str) -> Option<usize> {
        self.sheets.iter().position(|s| s.name == name && s.file.is_some())
    }

    pub fn value(&self, sheet: usize, row: u32, column: u32) -> Value {
        self.sheets.get(sheet).and_then(|s| s.get(row, column)).map_or(Value::Empty, |c| c.value.clone())
    }

    /// The formula of a cell, without its "="
    pub fn formula(&self, sheet: usize, row: u32, column: u32) -> Option<String> {
        let c = self.sheets.get(sheet)?.get(row, column)?;
        (c.formula != 0).then(|| self.text_of(c.formula, row, column))
    }
    pub(crate) fn text_of(&self, formula: u32, r: u32, c: u32) -> String {
        let f = &self.formulas[formula as usize];
        if f.at == (r, c) {
            return f.text.to_string();
        }
        formula::moved(&f.text, i64::from(r) - i64::from(f.at.0), i64::from(c) - i64::from(f.at.1)).unwrap_or_else(|| f.text.to_string())
    }

    /// What stands in the line a cell is typed in, and whether it may be
    pub fn said(&self, sheet: usize, row: u32, column: u32, order: Order, now: f64) -> Said {
        let style = self.sheets.get(sheet).map_or(0, |s| s.style(row, column));
        let text = match self.formula(sheet, row, column) {
            Some(f) => format!("={}", formula::shown(&f)),
            None => typed::said(&self.value(sheet, row, column), self.styles.get(style).shape, order, year(now), self.from_1904),
        };
        Said { text, fixed: self.fixed(sheet, row, column), style }
    }

    pub(crate) fn fixed(&self, sheet: usize, r: u32, c: u32) -> Option<Refused> {
        let Some(s) = self.sheets.get(sheet).filter(|s| s.file.is_some() && r < ROWS && c < COLUMNS) else { return Some(NONE) };
        let within = |all: &[Area]| all.iter().any(|a| a.holds(r, c));
        if s.locked && self.styles.get(s.style(r, c)).locked {
            Some(Refused("This cell is locked: the sheet is protected in Excel."))
        } else if within(&s.arrays) {
            Some(Refused("This cell is part of a formula over several cells, which can't be changed here."))
        } else if within(&s.pivots) {
            Some(Refused("This cell is part of a pivot table, which can't be changed here."))
        } else if self.tables.iter().any(|t| t.sheet == sheet && t.head > 0 && t.area.top == r && t.area.holds(r, c)) {
            Some(Refused("The headings of a table can't be changed here."))
        } else if s.merged.iter().any(|a| a.holds(r, c) && (a.top, a.left) != (r, c)) {
            Some(Refused("This cell is merged with the one before it."))
        } else {
            None
        }
    }

    /// What was typed into cells of one sheet, each its row, column and text.
    /// All of it or, where one cell can't be changed, nothing. `now`: this
    /// moment here, in days as Excel counts them from 1900
    pub fn set(&mut self, sheet: usize, cells: &[(u32, u32, String)], order: Order, now: f64) -> Result<Changed, Refused> {
        if cells.len() > AT_ONCE {
            return Err(MANY);
        }
        let mut after: BTreeMap<Key, Option<Cell>> = BTreeMap::new();
        if self.uses.is_none() && cells.iter().any(|c| c.2.starts_with('=')) {
            self.uses = Some(self.uses());
        }
        for (r, c, text) in cells {
            if let Some(why) = self.fixed(sheet, *r, *c) {
                return Err(why);
            }
            if text.chars().count() > LONGEST {
                return Err(Refused("A cell holds 32,767 characters at most."));
            }
            let (there, mut style) = (self.sheets[sheet].get(*r, *c).is_some(), self.sheets[sheet].style(*r, *c));
            let shape = self.styles.get(style).shape;
            if let Some(f) = text.strip_prefix('=').filter(|f| !f.trim().is_empty() && shape != Shape::Text) {
                // as it was, whatever is in it
                if self.formula(sheet, *r, *c).is_some_and(|old| formula::shown(&old) == f) {
                    continue;
                }
                let around = Around { sheets: &self.sheets, names: &self.names, tables: &self.tables };
                let (text, tree) = formula::typed(f, *r, *c, &around, sheet, self.uses.as_ref().unwrap_or(&Uses::new()))?;
                if shape == Shape::General {
                    style = self.look(&tree, (sheet, *r, *c)).and_then(|id| self.styles.with(style, id)).unwrap_or(style);
                }
                // a column of one formula is one
                let last = self.formulas.len() - 1;
                let made = after.values().next_back().and_then(Option::as_ref).is_some_and(|c| c.formula as usize == last && last > 0);
                let formula = if made && self.text_of(last as u32, *r, *c) == text { last } else {
                    self.formulas.push(Formula::of(text.into(), (*r, *c), Some(tree)));
                    last + 1
                };
                after.insert((sheet, *r, *c), Some(Cell { style, formula: formula as u32, ..Cell::default() }));
                continue;
            }
            let t = typed::read(&text.replace("\r\n", "\n"), shape, order, year(now), self.from_1904);
            let mut value = t.value;
            if shape == Shape::General {
                if let Some(id) = t.format {
                    match self.styles.with(style, id) {
                        Some(n) => style = n,
                        // a file without styles would show a day as a number
                        None if id >= 9 => value = Value::Text(text.as_str().into()),
                        None => {}
                    }
                }
            }
            let new = (value != Value::Empty || (there && style != 0)).then_some(Cell { value, style, ..Cell::default() });
            after.insert((sheet, *r, *c), new);
        }
        self.apply(after, now, &HashSet::new())
    }

    // the functions of the file that are not known here
    fn uses(&self) -> Uses {
        let mut out = Uses::new();
        for f in self.formulas.iter().filter(|f| f.strange && f.over.is_none()) {
            let there: HashMap<String, String> = formula::strangers(&f.text).into_iter().collect();
            if let Some(t) = &f.tree {
                t.each(&mut |e| if let Expr::Call(n, args) = e {
                    if let Some(as_written) = there.get(&**n).filter(|_| !REACHES_OUT.contains(&&**n)) {
                        out.entry(n.to_string()).or_insert_with(|| (as_written.clone(), BTreeSet::new())).1.insert(args.len());
                    }
                });
            }
        }
        out
    }

    /// Cells copied, to be put elsewhere as they are, with their looks and formulas
    pub fn copy(&mut self, sheet: usize, area: Area, cut: bool) -> Result<(), Refused> {
        let held = self.hold(sheet, area, cut)?;
        if cut {
            // not trusted there, not trusted where it goes: once cut it can't be tried any more
            let run = Run::new(0.0);
            for (r, c, x) in held.cells.iter().filter(|(_, _, x)| x.formula != 0) {
                if !self.sure((sheet, area.top + r, area.left + c), &run) {
                    self.odd.insert(x.formula);
                }
            }
        }
        self.held = Some(held);
        Ok(())
    }
    fn hold(&self, sheet: usize, a: Area, cut: bool) -> Result<Held, Refused> {
        let s = self.sheets.get(sheet).filter(|s| s.file.is_some() && a.is_real()).ok_or(NONE)?;
        let mut cells = Vec::new();
        for (c, column) in s.columns.iter().enumerate().take(a.right as usize + 1).skip(a.left as usize) {
            for i in column.rows.partition_point(|r| *r < a.top)..column.rows.partition_point(|r| *r <= a.bottom) {
                if cells.len() >= AT_ONCE {
                    return Err(MANY);
                }
                cells.push((column.rows[i] - a.top, c as u32 - a.left, column.cells[i].clone()));
            }
        }
        Ok(Held { from: (sheet, a.top, a.left), rows: a.bottom.saturating_sub(a.top) + 1, columns: a.right.saturating_sub(a.left) + 1, cut, followed: None, cells })
    }

    /// What was copied, put in from the first cell of `to`, and as often as it
    /// goes into it. Formulas mean the cells as far from them as before. What
    /// was cut is put in once, and every formula goes on meaning the same cells
    pub fn paste(&mut self, sheet: usize, to: Area, now: f64) -> Result<Changed, Refused> {
        let mut held = self.held.take().ok_or(Refused("There is nothing copied."))?;
        // where they were is empty by now, and they are nowhere else yet
        let gone = held.cut && held.cells.iter().all(|(r, c, _)| self.sheets[held.from.0].get(held.from.1 + r, held.from.2 + c).is_none_or(|x| x.formula == 0 && x.value == Value::Empty));
        let follow = gone && !held.followed.is_some_and(|id| self.steps[..self.done].iter().any(|s| s.id == id));
        let made = self.steps_made;
        let out = self.lay(&held, sheet, to, now, follow);
        if follow && out.is_ok() && self.steps_made > made {
            held.followed = Some(self.steps_made);
        }
        self.held = Some(held);
        out
    }
    /// The first row of an area put into the others, or its first column
    pub fn fill(&mut self, sheet: usize, a: Area, across: bool, now: f64) -> Result<Changed, Refused> {
        if !a.is_real() {
            return Err(NONE);
        }
        let first = if across { Area { right: a.left, ..a } } else { Area { bottom: a.top, ..a } };
        self.spread(sheet, first, a, How::Copied, now)
    }

    fn lay(&mut self, held: &Held, sheet: usize, to: Area, now: f64, follow: bool) -> Result<Changed, Refused> {
        if !to.is_real() {
            return Err(NONE);
        }
        // once, but where whole copies of it fill what is chosen
        let times = |all: u32, one: u32| if all % one == 0 && !held.cut { all / one } else { 1 };
        let (down, across) = (times(to.bottom.saturating_sub(to.top) + 1, held.rows), times(to.right.saturating_sub(to.left) + 1, held.columns));
        let (rows, columns) = (u64::from(down) * u64::from(held.rows), u64::from(across) * u64::from(held.columns));
        if rows * columns > AT_ONCE as u64 {
            return Err(MANY);
        }
        let (rows, columns) = (rows as u32, columns as u32);
        let s = self.sheets.get(sheet).filter(|s| s.file.is_some()).ok_or(NONE)?;
        if to.top + rows > ROWS || to.left + columns > COLUMNS {
            return Err(Refused("That reaches past the end of the sheet."));
        }
        let cells: HashMap<(u32, u32), &Cell> = held.cells.iter().map(|(r, c, x)| ((*r, *c), x)).collect();
        // of cells joined to one only the first can hold anything
        let joined: Vec<Area> = s.merged.iter().filter(|m| m.top < to.top + rows && m.bottom >= to.top && m.left < to.left + columns && m.right >= to.left).copied().collect();
        let (mut after, mut quiet) = (BTreeMap::new(), HashSet::new());
        let run = Run::new(now);
        let from = Area { top: held.from.1, left: held.from.2, bottom: held.from.1 + held.rows - 1, right: held.from.2 + held.columns - 1 };
        let by = follow.then_some(Move { from: (held.from.0, from), to: (sheet, to.top, to.left) });
        for r in 0..rows {
            for c in 0..columns {
                let (at, from) = ((sheet, to.top + r, to.left + c), (r % held.rows, c % held.columns));
                if joined.iter().any(|m| m.holds(at.1, at.2) && (m.top, m.left) != (at.1, at.2)) {
                    continue;
                }
                if let Some(why) = self.fixed(sheet, at.1, at.2) {
                    return Err(why);
                }
                let Some(cell) = cells.get(&from) else {
                    after.insert(at, None);
                    continue;
                };
                let was = (held.from.0, held.from.1 + from.0, held.from.2 + from.1);
                if !held.cut {
                    after.insert(at, Some(self.copied(cell, was, at, &run)?));
                    continue;
                }
                let mut new = (*cell).clone();
                if new.formula != 0 {
                    if self.formulas[new.formula as usize].over.is_some() {
                        return Err(Refused(OVER));
                    }
                    // not trusted there, not trusted here
                    if self.sheets[was.0].get(was.1, was.2).is_some_and(|x| x.formula == new.formula) {
                        self.sure(was, &run);
                    }
                    let text = self.text_of(new.formula, was.1, was.2);
                    let text = self.followed(&text, (was.0, sheet), by.as_ref()).unwrap_or(text);
                    new.formula = self.like(new.formula, text, at);
                    // what was last saved goes along with it
                    if self.formulas[new.formula as usize].strange {
                        after.insert(at, Some(new));
                        continue;
                    }
                    (new.value, new.stale) = (Value::Empty, false);
                }
                after.insert(at, Some(new));
            }
        }
        if let Some(by) = by {
            for (key, new) in self.follow(&by, &run)? {
                if let std::collections::btree_map::Entry::Vacant(e) = after.entry(key) {
                    e.insert(Some(new));
                    quiet.insert(key);
                }
            }
        }
        self.apply(after, now, &quiet)
    }

    /// A cell of `was` as it is copied to `at`: its formula means the cells as far from it
    pub(crate) fn copied(&mut self, cell: &Cell, was: Key, at: Key, run: &Run) -> Result<Cell, Refused> {
        let mut new = cell.clone();
        if new.formula != 0 {
            if self.formulas[new.formula as usize].over.is_some() {
                return Err(Refused(OVER));
            }
            // not trusted there, not trusted here
            if self.sheets[was.0].get(was.1, was.2).is_some_and(|x| x.formula == new.formula) {
                self.sure(was, run);
            }
            if !self.text_of(new.formula, was.1, was.2).contains("#REF!") && self.text_of(new.formula, at.1, at.2).contains("#REF!") {
                return Err(Refused("A formula copied there would need cells past the edge of the sheet."));
            }
            (new.value, new.stale) = (Value::Empty, false);
        }
        Ok(new)
    }

    fn followed(&self, text: &str, sheets: (usize, usize), by: Option<&Move>) -> Option<String> {
        let find = |n: &str| self.sheets.iter().position(|s| s.low == n);
        // (whole columns and rows stay where they are)
        let to = |s: usize, a: Area, whole: bool| by.filter(|_| !whole).and_then(|m| m.after(s, a)).map_or(To::Same, |(s, a)| To::Now(s, a));
        follow::followed(text, sheets, &Sheets { find: &find, name: &|s| follow::before(&self.sheets[s].name) }, &to)
    }
    // a formula in place of another, trusted as much
    pub(crate) fn like(&mut self, old: u32, text: String, at: Key) -> u32 {
        let tree = formula::read(&text, at.1, at.2);
        self.formulas.push(Formula::of(text.into(), (at.1, at.2), tree));
        let new = self.formulas.len() as u32 - 1;
        if self.odd.contains(&old) {
            self.odd.insert(new);
        }
        new
    }

    // every formula that means cells that were moved, as it is to be
    fn follow(&mut self, by: &Move, run: &Run) -> Result<Vec<(Key, Cell)>, Refused> {
        // a name would go on standing for the empty cells
        for (_, tree) in self.names.iter().filter(|((_, n), _)| !n.to_uppercase().starts_with("_XLNM.")) {
            let mut hit = false;
            if let Some(t) = tree {
                t.each(&mut |e| hit = hit || self.means(e, (usize::MAX, 0, 0), by));
            }
            if hit {
                return Err(Refused("These cells have a name in this file, which can't go along with them here. Undo, then copy them instead."));
            }
        }
        let mut found = Vec::new();
        for (s, sheet) in self.sheets.iter().enumerate() {
            for (c, column) in sheet.columns.iter().enumerate() {
                for (r, x) in column.rows.iter().zip(&column.cells).filter(|(_, x)| x.formula != 0) {
                    let (key, f) = ((s, *r, c as u32), &self.formulas[x.formula as usize]);
                    let at = f.over.map_or(key, |a| (s, a.top, a.left));
                    let mut hit = f.tree.is_none();
                    if let Some(t) = &f.tree {
                        t.each(&mut |e| hit = hit || matches!(e, Expr::Unknown) || self.means(e, at, by));
                    }
                    if !hit {
                        continue;
                    }
                    let text = if f.over.is_some() { f.text.to_string() } else { self.text_of(x.formula, key.1, key.2) };
                    let Some(text) = self.followed(&text, (s, s), Some(by)) else { continue };
                    if f.over.is_some() {
                        return Err(Refused("A formula over several cells uses these cells, and can't follow them here. Undo, then copy them instead."));
                    }
                    if found.len() >= AT_ONCE {
                        return Err(MANY);
                    }
                    found.push((key, x.clone(), text));
                }
            }
        }
        Ok(found.into_iter().map(|(key, old, text)| {
            if !self.sure(key, run) {
                self.odd.insert(old.formula);
            }
            let formula = self.like(old.formula, text, key);
            (key, Cell { formula, ..old })
        }).collect())
    }
    fn means(&self, e: &Expr, at: Key, by: &Move) -> bool {
        let Expr::Ref(r) = e else { return false };
        let sheet = r.sheet.as_ref().map_or(Some(at.0), |n| self.sheets.iter().position(|s| s.low == **n));
        sheet.zip(r.at(at.1, at.2)).is_some_and(|(s, a)| by.after(s, a).is_some())
    }

    /// Out of date, but shown and saved as it last was: a function not known
    /// here worked it out. (Not the 0 of a program that works nothing out)
    pub(crate) fn keeps(&self, c: &Cell) -> bool {
        c.stale && self.formulas[c.formula as usize].strange && c.value != Value::Empty && !(self.undone && c.value == Value::Number(0.0))
    }
    pub(crate) fn counted(&mut self, was: Option<&Cell>, new: Option<&Cell>) {
        let is = |c: Option<&Cell>| (usize::from(c.is_some_and(|c| c.stale)), usize::from(c.is_some_and(|c| self.keeps(c))));
        let (was, new) = (is(was), is(new));
        self.stale = self.stale + new.0 - was.0;
        self.kept = self.kept + new.1 - was.1;
    }

    pub(crate) fn steps_made(&self) -> u64 {
        self.steps_made
    }

    // these cells as they are to be, then every result they reach. `quiet`:
    // formulas nobody typed, never a reason to refuse it
    pub(crate) fn apply(&mut self, mut after: BTreeMap<Key, Option<Cell>>, now: f64, quiet: &HashSet<Key>) -> Result<Changed, Refused> {
        // typed as it was: nothing changed
        after.retain(|(s, r, c), new| {
            let old = self.sheets[*s].get(*r, *c);
            match (old, new.as_ref()) {
                (Some(o), Some(n)) if n.formula != 0 && o.formula != 0 => o.style != n.style || self.text_of(o.formula, *r, *c) != self.text_of(n.formula, *r, *c)
                    // (its last result came along, and is of other cells)
                    || (self.formulas[n.formula as usize].strange && o.value != n.value),
                (o, n) => o != n,
            }
        });
        let Some(at) = after.keys().next().copied() else { return Ok(self.told(&[])) };
        let typed: HashSet<Key> = after.iter().filter(|(_, c)| c.as_ref().is_some_and(|c| c.formula != 0)).map(|(k, _)| *k).collect();
        let mut before: BTreeMap<Key, Option<Cell>> = after.keys().map(|(s, r, c)| ((*s, *r, *c), self.sheets[*s].get(*r, *c).cloned())).collect();
        self.draw(&typed, &after);
        let new: Vec<_> = after.into_iter().collect();
        self.put(&new);
        let pending = std::mem::take(&mut self.pending);
        let mut from: Vec<Key> = new.iter().map(|(k, _)| *k).chain(pending.iter().copied()).chain(self.again.iter().copied()).collect();
        self.again.extend(typed.iter().filter(|(s, r, c)| self.sheets[*s].get(*r, *c).is_some_and(|x| self.formulas[x.formula as usize].again)));
        from.sort_unstable();
        from.dedup();
        let mut todo = self.graph.as_mut().map_or_else(Vec::new, |g| g.reached(&from));
        if self.graph.as_ref().is_some_and(Graph::is_crowded) {
            self.graph = None;
        }
        todo.extend(from);
        // one overwritten since the graph was made has no formula left
        todo.retain(|(s, r, c)| self.sheets[*s].get(*r, *c).is_some_and(|x| x.formula != 0));
        todo.sort_unstable();
        todo.dedup();
        for (s, r, c) in &todo {
            before.entry((*s, *r, *c)).or_insert_with(|| self.sheets[*s].get(*r, *c).cloned());
        }
        if let Err(why) = self.work(&todo, &typed.difference(quiet).copied().collect(), &Run::new(now)) {
            self.put(&before.into_iter().collect::<Vec<_>>());
            self.pending = pending;
            return Err(why);
        }
        before.retain(|(s, r, c), old| self.sheets[*s].get(*r, *c) != old.as_ref());
        // (those still without a result are told too: until now they looked empty)
        let keys: BTreeSet<Key> = before.keys().copied().chain(pending.into_iter().filter(|(s, r, c)| self.sheets[*s].get(*r, *c).is_some_and(|x| x.stale))).collect();
        self.stepped(at, before.into_iter().collect());
        let keys: Vec<Key> = keys.into_iter().collect();
        Ok(Changed { at: Some(at), ..self.told(&keys) })
    }

    // a change made, from what was there before: what undo takes back
    fn stepped(&mut self, at: Key, before: Vec<(Key, Option<Cell>)>) {
        let after = before.iter().map(|((s, r, c), _)| ((*s, *r, *c), self.sheets[*s].get(*r, *c).cloned())).collect();
        self.steps.truncate(self.done);
        self.later.clear();
        self.steps_made += 1;
        self.steps.push(Step { id: self.steps_made, at, before, after });
        self.done += 1;
        while self.steps.len() > 1 && self.steps.iter().map(|s| s.after.len()).sum::<usize>() > KEPT {
            self.base = self.steps.remove(0).id;
            self.done -= 1;
            // what was before it can't be come back to
            self.earlier.clear();
        }
    }

    /// Cells given a look: what they hold stays, and nothing is worked out.
    /// With letters of another size their rows are as high as they need
    pub fn dress(&mut self, sheet: usize, a: Area, look: Look, numbers: Option<Numbers>, borders: Option<Borders>, now: f64) -> Result<Changed, Refused> {
        if look.size.is_some_and(|n| !(2..=818).contains(&n)) {
            return Err(Refused("Text can be from 1 to 409 points large."));
        }
        if look.size.is_some() { self.grown(sheet, a, look, numbers, borders, now) } else { self.dressed(sheet, a, look, numbers, borders) }
    }
    pub(crate) fn dressed(&mut self, sheet: usize, a: Area, look: Look, numbers: Option<Numbers>, borders: Option<Borders>) -> Result<Changed, Refused> {
        let s = self.sheets.get(sheet).filter(|s| s.file.is_some() && a.is_real()).ok_or(NONE)?;
        if s.locked {
            return Err(Refused("The sheet is protected in Excel, so how it looks can't be changed here."));
        }
        if u64::from(a.bottom - a.top + 1) * u64::from(a.right - a.left + 1) > AT_ONCE as u64 {
            return Err(MANY);
        }
        // as many digits as the first cell shows
        let shown = match s.get(a.top, a.left).map(|c| &c.value) {
            Some(Value::Number(n)) => format!("{:.10e}", n.abs()).parse::<f64>().map_or(0, |n| n.to_string().split_once('.').map_or(0, |x| x.1.len().min(9))),
            _ => 0,
        };
        let (mut same, mut new) = (HashMap::new(), Vec::new());
        for r in a.top..=a.bottom {
            for c in a.left..=a.right {
                let old = self.sheets[sheet].style(r, c);
                let look = Look { edges: borders.map_or(look.edges, |b| b.of(a, r, c)), ..look };
                let to = match same.get(&(old, look.edges)) {
                    Some(n) => *n,
                    None => {
                        let format = numbers.and_then(|to| self.styles.numbers(old, to, shown)).or(look.format);
                        let n = self.styles.dressed(old, Look { format, ..look }).ok_or(Refused("This file has no list of looks, or it is full. Open it in Excel to change how it looks."))?;
                        same.insert((old, look.edges), n);
                        n
                    }
                };
                if to != old {
                    let there = self.sheets[sheet].get(r, c).cloned().unwrap_or_default();
                    new.push(((sheet, r, c), Some(Cell { style: to, ..there })));
                }
            }
        }
        // the edge of a cell is that of the next one too
        for (r, c, side) in borders.map_or_else(Vec::new, |b| b.beside(a)).into_iter().filter(|(r, c, _)| *r < ROWS && *c < COLUMNS) {
            let Some(there) = self.sheets[sheet].get(r, c).filter(|x| self.styles.get(x.style).edges[side]).cloned() else { continue };
            let mut edges = [None; 4];
            edges[side] = Some(None);
            if let Some(style) = self.styles.dressed(there.style, Look { edges, ..Look::default() }) {
                new.push(((sheet, r, c), Some(Cell { style, ..there })));
            }
        }
        if new.is_empty() {
            return Ok(self.told(&[]));
        }
        let before: Vec<_> = new.iter().map(|(k, _)| (*k, self.sheets[k.0].get(k.1, k.2).cloned())).collect();
        self.put(&new);
        self.stepped((sheet, a.top, a.left), before);
        let keys: Vec<Key> = new.iter().map(|(k, _)| *k).collect();
        Ok(Changed { at: Some((sheet, a.top, a.left)), ..self.told(&keys) })
    }

    // what depends on what, with the formulas that are new
    fn draw(&mut self, typed: &HashSet<Key>, after: &BTreeMap<Key, Option<Cell>>) {
        let around = Around { sheets: &self.sheets, names: &self.names, tables: &self.tables };
        let reads = |key: Key, f: u32| (key, match self.formulas[f as usize].over {
            Some(a) => around.reads(self.formulas[f as usize].tree.as_ref(), (key.0, a.top, a.left)),
            None => around.reads(self.formulas[f as usize].tree.as_ref(), key),
        });
        if self.graph.is_none() {
            let mut all = Vec::new();
            for (s, sheet) in self.sheets.iter().enumerate() {
                for (c, column) in sheet.columns.iter().enumerate() {
                    all.extend(column.rows.iter().zip(&column.cells).filter(|(_, x)| x.formula != 0).map(|(r, x)| reads((s, *r, c as u32), x.formula)));
                }
            }
            self.graph = Some(Graph::built(self.sheets.len(), all.into_iter()));
        }
        if typed.is_empty() {
            return;
        }
        let more: Vec<_> = typed.iter().filter_map(|k| after[k].as_ref().map(|x| reads(*k, x.formula))).collect();
        if let Some(g) = &mut self.graph {
            g.add(more);
        }
    }

    fn put(&mut self, cells: &[(Key, Option<Cell>)]) {
        for ((s, r, c), new) in cells {
            let column = self.sheets[*s].column(*c);
            let was = column.get(*r).cloned();
            column.put(*r, new.clone());
            self.counted(was.as_ref(), new.as_ref());
            self.first.entry((*s, *r, *c)).or_insert(was);
        }
    }

    pub fn undo(&mut self) -> Changed {
        if self.done == 0 { if let Some(b) = self.earlier.pop() { return self.other(b, false) } }
        self.step(false)
    }
    pub fn redo(&mut self) -> Changed {
        if self.done == self.steps.len() { if let Some(b) = self.later.pop() { return self.other(b, true) } }
        self.step(true)
    }

    // another book in place of this one, which is held on the other side
    fn other(&mut self, mut b: Book, on: bool) -> Changed {
        let at = if on { b.began } else { self.back.or(self.began) };
        (b.saved, b.steps_made) = (self.saved, self.steps_made);
        (b.earlier, b.later) = (std::mem::take(&mut self.earlier), std::mem::take(&mut self.later));
        let was = std::mem::replace(self, b);
        if on { self.earlier.push(was) } else { self.later.push(was) }
        self.whole(at)
    }
    /// This book as `new`, and back with undo
    pub(crate) fn became(&mut self, mut new: Book, at: Key) {
        self.steps.truncate(self.done);
        self.later.clear();
        self.steps_made += 1;
        (new.base, new.steps_made, new.saved, new.began) = (self.steps_made, self.steps_made, self.saved, Some(at));
        new.earlier = std::mem::take(&mut self.earlier);
        let was = std::mem::replace(self, new);
        self.earlier.push(was);
    }
    pub(crate) fn back_at(&mut self, at: Key) {
        self.back = Some(at);
    }
    /// All of it as it stands, for a page that shows none of it yet
    pub fn shown(&self) -> Changed {
        self.whole(None)
    }
    /// The first book held goes, but the last one
    pub(crate) fn forget(&mut self) -> bool {
        let more = self.earlier.len() > 1;
        if more {
            self.earlier.remove(0);
        }
        more
    }
    pub(crate) fn held_cells(&self) -> usize {
        self.earlier.iter().flat_map(|b| &b.sheets).flat_map(|s| &s.columns).map(|c| c.rows.len()).sum()
    }
    /// All a page needs that reads the file anew: what differs from it since
    pub(crate) fn whole(&self, at: Option<Key>) -> Changed {
        let mut keys: BTreeSet<Key> = self.first.iter().filter(|((s, r, c), was)| self.sheets[*s].get(*r, *c) != was.as_ref()).map(|(k, _)| *k).collect();
        keys.extend(self.formulas_in().filter(|(_, x)| x.stale).map(|(k, _)| k));
        let keys: Vec<Key> = keys.into_iter().collect();
        Changed { at, file: Some(self.package.bytes().to_vec()), ..self.told(&keys) }
    }
    pub(crate) fn formulas_in(&self) -> impl Iterator<Item = (Key, &Cell)> {
        self.sheets.iter().enumerate().flat_map(|(s, sheet)| sheet.columns.iter().enumerate().flat_map(move |(c, column)| column.rows.iter().zip(&column.cells).filter(|(_, x)| x.formula != 0).map(move |(r, x)| ((s, *r, c as u32), x))))
    }
    pub(crate) fn pending(&self) -> Vec<Key> {
        self.pending.clone()
    }
    pub(crate) fn set_stale(&mut self, (s, r, c): Key, on: bool) {
        let Some(was) = self.sheets[s].get(r, c).filter(|x| x.formula != 0 && x.stale != on).cloned() else { return };
        let new = Cell { stale: on, ..was.clone() };
        self.counted(Some(&was), Some(&new));
        if let Some(x) = self.sheets[s].column(c).get_mut(r) {
            *x = new;
        }
    }
    /// These results and all they reach, worked out with no step made
    pub(crate) fn rework(&mut self, from: Vec<Key>, now: f64) -> Result<(), Refused> {
        self.pending.clear();
        self.draw(&HashSet::new(), &BTreeMap::new());
        let mut todo = self.graph.as_mut().map_or_else(Vec::new, |g| g.reached(&from));
        todo.extend(from);
        todo.retain(|(s, r, c)| self.sheets[*s].get(*r, *c).is_some_and(|x| x.formula != 0));
        todo.sort_unstable();
        todo.dedup();
        self.work(&todo, &HashSet::new(), &Run::new(now))
    }
    /// The last step undone, and not to be done again
    pub(crate) fn taken_back(&mut self) {
        self.step(false);
        self.steps.truncate(self.done);
    }
    fn step(&mut self, on: bool) -> Changed {
        let Some(i) = (if on { Some(self.done).filter(|n| *n < self.steps.len()) } else { self.done.checked_sub(1) }) else { return self.told(&[]) };
        let cells = std::mem::take(if on { &mut self.steps[i].after } else { &mut self.steps[i].before });
        self.put(&cells);
        self.done = if on { i + 1 } else { i };
        let keys: Vec<Key> = cells.iter().map(|(k, _)| *k).collect();
        *(if on { &mut self.steps[i].after } else { &mut self.steps[i].before }) = cells;
        Changed { at: Some(self.steps[i].at), ..self.told(&keys) }
    }

    pub(crate) fn told(&self, keys: &[Key]) -> Changed {
        let cells: Vec<Shown> = keys.iter().map(|(s, r, c)| {
            let cell = self.sheets[*s].get(*r, *c).cloned().unwrap_or_default();
            let kept = self.keeps(&cell);
            Shown { kept, sheet: *s, row: *r, column: *c, value: cell.value, style: cell.style, stale: cell.stale }
        }).collect();
        let mut new: Vec<u32> = cells.iter().map(|c| c.style).collect();
        new.sort_unstable();
        new.dedup();
        let styles = new.into_iter().filter_map(|n| self.styles.told(n)).collect();
        Changed { cells, styles, at: None, undo: self.done > 0 || !self.earlier.is_empty(), redo: self.done < self.steps.len() || !self.later.is_empty(), unsaved: self.unsaved(), stale: self.stale, kept: self.kept, file: None }
    }

    /// Differs from what was last saved
    pub fn unsaved(&self) -> bool {
        self.saved != self.mark()
    }
    /// Where it stands, to be handed to `kept` once that is on the disk: a
    /// person goes on typing while it is
    pub fn mark(&self) -> u64 {
        self.done.checked_sub(1).map_or(self.base, |i| self.steps[i].id)
    }
    pub fn kept(&mut self, mark: u64) {
        self.saved = mark;
    }
    pub fn sheet_name(&self, sheet: usize) -> &str {
        self.sheets.get(sheet).map_or("", |s| &s.name)
    }
    pub(crate) fn is_stale(&self) -> bool {
        self.stale > 0
    }
}
