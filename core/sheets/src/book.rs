//! An open workbook: its cells, what is typed into them, and back again
use crate::formula::{self, Area, Expr, COLUMNS, ROWS};
use crate::graph::{Around, Graph};
use crate::load::{self, Loaded};
use crate::package::Package;
use crate::styles::Styles;
use crate::{typed, Order, Refused, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// Sheet, row and column, each from 0
pub(crate) type Key = (usize, u32, u32);

/// cells changed at once, and all that undo keeps
const AT_ONCE: usize = 100_000;
const KEPT: usize = 2_000_000;
/// characters of a cell, as in Excel
const LONGEST: usize = 32_767;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cell {
    pub(crate) value: Value,
    pub(crate) style: u32,
    /// its place in `Book::formulas`; 0 is none
    pub(crate) formula: u32,
    /// what it was worked out from has changed since, and it was not worked out again
    pub(crate) stale: bool,
}

pub(crate) struct Formula {
    pub(crate) text: Arc<str>,
    /// the cell its text is written for: another that shares it reads it moved
    pub(crate) at: (u32, u32),
    pub(crate) tree: Option<Expr>,
    pub(crate) shared: Option<u32>,
}
impl Formula {
    pub(crate) fn none() -> Formula {
        Formula { text: "".into(), at: (0, 0), tree: None, shared: None }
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
    /// None for a sheet that is a chart
    pub(crate) file: Option<String>,
    pub(crate) columns: Vec<Column>,
    pub(crate) merged: Vec<Area>,
    pub(crate) arrays: Vec<Area>,
    pub(crate) pivots: Vec<Area>,
    pub(crate) locked: bool,
    /// the looks a new cell gets: of its row, or of its column (from, to, style)
    pub(crate) row_looks: HashMap<u32, u32>,
    pub(crate) column_looks: Vec<(u32, u32, u32)>,
}
impl Sheet {
    pub(crate) fn style(&self, r: u32, c: u32) -> u32 {
        self.get(r, c).map(|c| c.style).or_else(|| self.row_looks.get(&r).copied()).or_else(|| self.column_looks.iter().find(|(a, b, _)| (*a..=*b).contains(&c)).map(|x| x.2)).unwrap_or(0)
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
    pub(crate) columns: Vec<String>,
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
}

/// What a change came to
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changed {
    pub cells: Vec<Shown>,
    /// styles that are new: the number, the one of the file it is like, and the number of its format
    pub styles: Vec<(u32, u32, u32)>,
    /// the first cell the person changed: sheet, row and column
    pub at: Option<(usize, u32, u32)>,
    pub undo: bool,
    pub redo: bool,
    /// differs from what was last saved
    pub unsaved: bool,
    /// results out of date, on all sheets
    pub stale: usize,
}

/// A cell as it is typed
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    /// why it can't be changed
    pub fixed: Option<Refused>,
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
    names: HashMap<(Option<usize>, String), Option<Expr>>,
    tables: Vec<Table>,
    pub(crate) from_1904: bool,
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
    stale: usize,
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
        let Loaded { main, styles_file, sheets, styles, formulas, names, tables, from_1904 } = loaded;
        Ok(Book { package, main, styles_file, sheets, styles, formulas, names, tables, from_1904, first: BTreeMap::new(), graph: None, steps: Vec::new(), done: 0, base: 0, saved: 0, steps_made: 0, stale: 0 })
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
    pub fn said(&self, sheet: usize, row: u32, column: u32, order: Order, year: i64) -> Said {
        let text = match self.formula(sheet, row, column) {
            Some(f) => format!("={f}"),
            None => {
                let style = self.sheets.get(sheet).map_or(0, |s| s.style(row, column));
                typed::said(&self.value(sheet, row, column), self.styles.get(style).shape, order, year, self.from_1904)
            }
        };
        Said { text, fixed: self.fixed(sheet, row, column) }
    }

    fn fixed(&self, sheet: usize, r: u32, c: u32) -> Option<Refused> {
        let Some(s) = self.sheets.get(sheet).filter(|s| s.file.is_some() && r < ROWS && c < COLUMNS) else { return Some(Refused("There is no such cell.")) };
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
            Some(Refused("This cell is joined to the one before it."))
        } else {
            None
        }
    }

    /// What was typed into cells of one sheet, each its row, column and text.
    /// All of it or, where one cell can't be changed, nothing. `year`: this one
    pub fn set(&mut self, sheet: usize, cells: &[(u32, u32, String)], order: Order, year: i64) -> Result<Changed, Refused> {
        if cells.len() > AT_ONCE {
            return Err(Refused("That is more cells than can be changed at once."));
        }
        let mut after: BTreeMap<Key, Option<Cell>> = BTreeMap::new();
        for (r, c, text) in cells {
            if let Some(why) = self.fixed(sheet, *r, *c) {
                return Err(why);
            }
            if text.chars().count() > LONGEST {
                return Err(Refused("A cell holds 32,767 characters at most."));
            }
            if text.starts_with('=') && text.len() > 1 {
                return Err(Refused("Formulas can't be typed here yet."));
            }
            let (there, style) = (self.sheets[sheet].get(*r, *c).is_some(), self.sheets[sheet].style(*r, *c));
            let t = typed::read(&text.replace("\r\n", "\n"), self.styles.get(style).shape, order, year, self.from_1904);
            let mut value = t.value;
            let mut style = style;
            if self.styles.get(style).shape == crate::styles::Shape::General {
                if let Some(id) = t.format {
                    match self.styles.with(style, id) {
                        Some(n) => style = n,
                        // a file without styles would show a day as a number
                        None if id >= 9 => value = Value::Text(text.as_str().into()),
                        None => {}
                    }
                }
            }
            let new = (value != Value::Empty || (there && style != 0)).then_some(Cell { value, style, formula: 0, stale: false });
            after.insert((sheet, *r, *c), new);
        }
        // typed as it was: nothing changed
        after.retain(|(s, r, c), new| self.sheets[*s].get(*r, *c) != new.as_ref());
        if after.is_empty() {
            return Ok(self.told(&[]));
        }
        let changed: Vec<Key> = after.keys().copied().collect();
        let typed: HashSet<Key> = changed.iter().copied().collect();
        for key in self.reached(&changed) {
            if typed.contains(&key) {
                continue;
            }
            // one overwritten since the graph was made has no formula left
            if let Some(cell) = self.sheets[key.0].get(key.1, key.2).filter(|c| c.formula != 0 && !c.stale) {
                after.insert(key, Some(Cell { stale: true, ..cell.clone() }));
            }
        }
        let after: Vec<(Key, Option<Cell>)> = after.into_iter().collect();
        let before: Vec<_> = after.iter().map(|((s, r, c), _)| ((*s, *r, *c), self.sheets[*s].get(*r, *c).cloned())).collect();
        self.steps.truncate(self.done);
        self.put(&after);
        self.steps_made += 1;
        self.steps.push(Step { id: self.steps_made, at: changed[0], before, after });
        self.done += 1;
        while self.steps.len() > 1 && self.steps.iter().map(|s| s.after.len()).sum::<usize>() > KEPT {
            self.base = self.steps.remove(0).id;
            self.done -= 1;
        }
        let keys: Vec<Key> = self.steps[self.done - 1].after.iter().map(|(k, _)| *k).collect();
        Ok(Changed { at: Some(changed[0]), ..self.told(&keys) })
    }

    fn reached(&mut self, changed: &[Key]) -> Vec<Key> {
        if self.graph.is_none() {
            let around = Around { sheets: &self.sheets, names: &self.names, tables: &self.tables };
            let mut all = Vec::new();
            for (s, sheet) in self.sheets.iter().enumerate() {
                for (c, column) in sheet.columns.iter().enumerate() {
                    for (r, cell) in column.rows.iter().zip(&column.cells) {
                        if cell.formula != 0 {
                            let key = (s, *r, c as u32);
                            all.push((key, around.reads(self.formulas[cell.formula as usize].tree.as_ref(), key)));
                        }
                    }
                }
            }
            self.graph = Some(Graph::built(self.sheets.len(), all.into_iter()));
        }
        self.graph.as_mut().map_or_else(Vec::new, |g| g.reached(changed))
    }

    fn put(&mut self, cells: &[(Key, Option<Cell>)]) {
        for ((s, r, c), new) in cells {
            let column = self.sheets[*s].column(*c);
            let was = column.get(*r).cloned();
            self.stale = self.stale + usize::from(new.as_ref().is_some_and(|c| c.stale)) - usize::from(was.as_ref().is_some_and(|c| c.stale));
            column.put(*r, new.clone());
            self.first.entry((*s, *r, *c)).or_insert(was);
        }
    }

    pub fn undo(&mut self) -> Changed {
        self.step(false)
    }
    pub fn redo(&mut self) -> Changed {
        self.step(true)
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

    fn told(&self, keys: &[Key]) -> Changed {
        let cells: Vec<Shown> = keys.iter().map(|(s, r, c)| {
            let cell = self.sheets[*s].get(*r, *c).cloned().unwrap_or_default();
            Shown { sheet: *s, row: *r, column: *c, value: cell.value, style: cell.style, stale: cell.stale }
        }).collect();
        let mut new: Vec<u32> = cells.iter().map(|c| c.style).collect();
        new.sort_unstable();
        new.dedup();
        let styles = new.into_iter().filter_map(|n| self.styles.made(n).map(|(like, id)| (n, like, id))).collect();
        Changed { cells, styles, at: None, undo: self.done > 0, redo: self.done < self.steps.len(), unsaved: self.unsaved(), stale: self.stale }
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
