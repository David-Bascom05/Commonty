//! A formula worked out, as Excel does. What is not known for sure to come
//! out as in Excel is `Dunno`: its cell is out of date then, never guessed.
//! A cell it needs that is itself to be worked out first is told by `Needs`
use crate::book::{Cell, Key};
use crate::formula::{Area, Expr, Op, ERRORS};
use crate::graph::Around;
use crate::{typed, Value};
use std::cell::{Cell as Slot, RefCell};
use std::collections::{BTreeMap, HashMap};

/// By sheet, first row and column, of the file's own cells or not: the last row, and the sum
pub(crate) type Sums = RefCell<HashMap<(bool, usize, u32, u32), (u32, f64)>>;

pub(crate) enum Stop {
    Error(&'static str),
    Dunno,
    Needs(Vec<Key>),
}
pub(crate) type Res<T> = Result<T, Stop>;
pub(crate) const VALUE: Stop = Stop::Error("#VALUE!");
pub(crate) const NUM: Stop = Stop::Error("#NUM!");
pub(crate) const NA: Stop = Stop::Error("#N/A");
pub(crate) const REF: Stop = Stop::Error("#REF!");
pub(crate) const DIV: Stop = Stop::Error("#DIV/0!");

/// of cells told at once that are needed first
const NEEDED: usize = 1024;
/// of cells in a list made of an area
const LISTED: u64 = 2_000_000;
/// parts within parts, names that name others too; functions within functions as in Excel
const DEEPEST: u32 = 300;
const CALLS: u32 = 64;

/// What part of a formula comes to
pub(crate) enum Got {
    One(Value),
    Area(usize, Area),
    Many(Many),
}
/// Values in rows and columns, row by row
#[derive(Clone)]
pub(crate) struct Many {
    pub(crate) rows: u32,
    pub(crate) cols: u32,
    pub(crate) cells: Vec<Value>,
}
impl Many {
    fn one(v: Value) -> Many {
        Many { rows: 1, cols: 1, cells: vec![v] }
    }
    // one row, one column or one value goes on for as long as the other does
    pub(crate) fn at(&self, r: u32, c: u32) -> Value {
        let (r, c) = (if self.rows == 1 { 0 } else { r }, if self.cols == 1 { 0 } else { c });
        if r < self.rows && c < self.cols { self.cells[(r * self.cols + c) as usize].clone() } else { error("#N/A") }
    }
}

pub(crate) fn error(e: &str) -> Value {
    Value::Error(e.into())
}
pub(crate) fn known(e: &str) -> Stop {
    ERRORS.iter().find(|k| **k == e).map_or(Stop::Dunno, |k| Stop::Error(k))
}

pub(crate) struct Eval<'a> {
    pub(crate) around: Around<'a>,
    pub(crate) at: Key,
    /// a formula over cells as one, `{=…}`
    pub(crate) whole: bool,
    /// this moment, as a day's number from 1900
    pub(crate) now: f64,
    pub(crate) from_1904: bool,
    /// the cells as the file has them, not as they are now
    pub(crate) file: Option<&'a BTreeMap<Key, Option<Cell>>>,
    /// whether a formula's text has this in it
    pub(crate) says: &'a dyn Fn(u32, &str) -> bool,
    /// looks at cells still allowed
    pub(crate) left: &'a Slot<u64>,
    pub(crate) seed: &'a Slot<u64>,
    /// columns added up so far, from their first cell: as far as which, and to what
    pub(crate) sums: &'a Sums,
    /// one cell was taken of an area, as formulas did before 2019
    pub(crate) crossed: &'a Slot<bool>,
    /// parts within parts, and functions within functions, now
    pub(crate) deep: &'a Slot<u32>,
    pub(crate) calls: &'a Slot<u32>,
}

impl Eval<'_> {
    fn step(&self, n: u64) -> Res<()> {
        self.left.set(self.left.get().checked_sub(n).ok_or(Stop::Dunno)?);
        Ok(())
    }
    fn holds<'b>(&self, key: Key, cell: &'b Cell) -> Res<&'b Value> {
        if cell.wait && self.file.is_none() {
            return Err(Stop::Needs(vec![key]));
        }
        if cell.stale { Err(Stop::Dunno) } else { Ok(&cell.value) }
    }
    pub(crate) fn cell(&self, s: usize, r: u32, c: u32) -> Res<Value> {
        self.step(1)?;
        let cell = match self.file.and_then(|f| f.get(&(s, r, c))) {
            Some(was) => was.as_ref(),
            None => self.around.sheets[s].get(r, c),
        };
        cell.map_or(Ok(Value::Empty), |x| self.holds((s, r, c), x).cloned())
    }
    /// The cells of an area that there are, column by column
    pub(crate) fn cells(&self, s: usize, a: Area) -> Res<Vec<(u32, u32, &Value)>> {
        let (mut out, mut needs) = (Vec::new(), Vec::new());
        let was: Vec<_> = self.file.map_or(Vec::new(), |f| f.range((s, a.top, 0)..=(s, a.bottom, u32::MAX)).filter(|((_, _, c), _)| *c >= a.left && *c <= a.right).collect());
        self.step(8 + was.len() as u64)?;
        for (c, column) in self.around.sheets[s].columns.iter().enumerate().take(a.right as usize + 1).skip(a.left as usize) {
            let c = c as u32;
            let (from, to) = (column.rows.partition_point(|r| *r < a.top), column.rows.partition_point(|r| *r <= a.bottom));
            self.step((to - from) as u64)?;
            for i in from..to {
                let r = column.rows[i];
                if !was.is_empty() && was.binary_search_by(|(k, _)| (**k).cmp(&(s, r, c))).is_ok() {
                    continue;
                }
                match self.holds((s, r, c), &column.cells[i]) {
                    Ok(v) => out.push((r, c, v)),
                    Err(Stop::Needs(mut k)) => {
                        needs.append(&mut k);
                        if needs.len() >= NEEDED {
                            return Err(Stop::Needs(needs));
                        }
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        if !needs.is_empty() {
            return Err(Stop::Needs(needs));
        }
        if !was.is_empty() {
            for ((_, r, c), cell) in was {
                if let Some(x) = cell {
                    out.push((*r, *c, self.holds((s, *r, *c), x)?));
                }
            }
            out.sort_by_key(|(r, c, _)| (*c, *r));
        }
        Ok(out)
    }

    pub(crate) fn eval(&self, e: &Expr, lists: bool) -> Res<Got> {
        self.step(1)?;
        let (deep, calls) = (self.deep.get() + 1, self.calls.get() + u32::from(matches!(e, Expr::Call(..))));
        if deep > DEEPEST || calls > CALLS {
            return Err(Stop::Dunno);
        }
        let was = (self.deep.replace(deep), self.calls.replace(calls));
        let got = self.of(e, lists);
        self.deep.set(was.0);
        self.calls.set(was.1);
        got
    }
    fn of(&self, e: &Expr, lists: bool) -> Res<Got> {
        Ok(match e {
            Expr::Number(n) => Got::One(Value::Number(*n)),
            Expr::Text(s) => Got::One(Value::Text(s.clone())),
            Expr::Bool(b) => Got::One(Value::Bool(*b)),
            Expr::Error(e) => return Err(Stop::Error(e)),
            Expr::Nothing => Got::One(Value::Empty),
            Expr::Unknown => return Err(Stop::Dunno),
            Expr::Ref(r) => {
                let s = r.sheet.as_ref().map_or(Some(self.at.0), |n| self.around.sheet(n)).ok_or(REF)?;
                if self.around.sheets[s].file.is_none() {
                    return Err(Stop::Dunno);
                }
                Got::Area(s, r.at(self.at.1, self.at.2).ok_or(REF)?)
            }
            Expr::Name(n) => match self.around.name(self.at.0, n) {
                Some(Some(e)) => {
                    return self.eval(e, lists);
                }
                Some(None) => return Err(Stop::Dunno),
                None => return Err(Stop::Error("#NAME?")),
            },
            Expr::Table(name, part) => {
                let (s, a) = self.table(name, part)?;
                Got::Area(s, a)
            }
            Expr::Array(rows) => {
                let cells = rows.iter().flatten().map(|e| match e {
                    Expr::Number(n) => Value::Number(*n),
                    Expr::Text(s) => Value::Text(s.clone()),
                    Expr::Bool(b) => Value::Bool(*b),
                    Expr::Error(e) => error(e),
                    _ => Value::Empty,
                });
                Got::Many(Many { rows: rows.len() as u32, cols: rows[0].len() as u32, cells: cells.collect() })
            }
            Expr::Minus(e) => self.each(&[e], lists, &|v| Ok(Value::Number(-self.num(&v[0])?)))?,
            Expr::Plus(e) => return self.eval(e, lists),
            Expr::Percent(e) => self.each(&[e], lists, &|v| Ok(Value::Number(self.num(&v[0])? / 100.0)))?,
            Expr::Two(op, a, b) => self.each(&[a, b], lists, &|v| self.two(*op, &v[0], &v[1]))?,
            Expr::Call(name, args) => return self.call(name, args, lists),
        })
    }

    /// `f` of the values these come to; of lists, one by one
    pub(crate) fn each(&self, args: &[&Expr], lists: bool, f: &dyn Fn(&[Value]) -> Res<Value>) -> Res<Got> {
        if !lists {
            let v = args.iter().map(|e| self.one(e)).collect::<Res<Vec<_>>>()?;
            return f(&v).map(Got::One);
        }
        let got = args.iter().map(|e| self.eval(e, true).and_then(|g| self.list(g))).collect::<Res<Vec<_>>>()?;
        self.lift(&got, f)
    }
    pub(crate) fn lift(&self, got: &[Many], f: &dyn Fn(&[Value]) -> Res<Value>) -> Res<Got> {
        let (rows, cols) = got.iter().fold((1, 1), |(r, c), m| (r.max(m.rows), c.max(m.cols)));
        self.step(u64::from(rows) * u64::from(cols))?;
        let mut cells = Vec::with_capacity((rows * cols) as usize);
        for r in 0..rows {
            for c in 0..cols {
                let v: Vec<Value> = got.iter().map(|m| m.at(r, c)).collect();
                let bad = v.iter().find(|v| matches!(v, Value::Error(_))).cloned();
                cells.push(match bad.map_or_else(|| f(&v), Ok) {
                    Ok(v) => v,
                    Err(Stop::Error(e)) => error(e),
                    Err(e) => return Err(e),
                });
            }
        }
        Ok(if rows == 1 && cols == 1 { Got::One(cells.remove(0)) } else { Got::Many(Many { rows, cols, cells }) })
    }

    /// Every value of it, those of empty cells too
    pub(crate) fn list(&self, g: Got) -> Res<Many> {
        Ok(match g {
            Got::One(v) => Many::one(v),
            Got::Many(m) => m,
            Got::Area(s, a) => {
                let (rows, cols) = (a.bottom - a.top + 1, a.right - a.left + 1);
                let n = u64::from(rows) * u64::from(cols);
                if n > LISTED {
                    return Err(Stop::Dunno);
                }
                self.step(n)?;
                let mut cells = vec![Value::Empty; n as usize];
                for (r, c, v) in self.cells(s, a)? {
                    cells[((r - a.top) * cols + c - a.left) as usize] = v.clone();
                }
                Many { rows, cols, cells }
            }
        })
    }

    /// The one value of it, an error too
    pub(crate) fn raw(&self, e: &Expr) -> Res<Value> {
        match self.eval(e, self.whole) {
            Ok(g) => self.single(g),
            Err(Stop::Error(e)) => Ok(error(e)),
            Err(e) => Err(e),
        }
    }
    pub(crate) fn single(&self, g: Got) -> Res<Value> {
        match g {
            Got::One(v) => Ok(v),
            Got::Many(m) if self.whole || m.cells.len() == 1 => Ok(m.cells[0].clone()),
            Got::Many(_) => {
                self.crossed.set(true);
                Err(Stop::Dunno)
            }
            Got::Area(s, a) if a.top == a.bottom && a.left == a.right => self.cell(s, a.top, a.left),
            Got::Area(s, a) if self.whole => self.cell(s, a.top, a.left),
            // of a column the cell of this row, of a row that of this column
            Got::Area(s, a) => {
                self.crossed.set(true);
                let (_, r, c) = self.at;
                if a.left == a.right && r >= a.top && r <= a.bottom {
                    self.cell(s, r, a.left)
                } else if a.top == a.bottom && c >= a.left && c <= a.right {
                    self.cell(s, a.top, c)
                } else {
                    Ok(error("#VALUE!"))
                }
            }
        }
    }
    /// The one value, and an error as one
    pub(crate) fn one(&self, e: &Expr) -> Res<Value> {
        match self.raw(e)? {
            Value::Error(e) => Err(known(&e)),
            v => Ok(v),
        }
    }

    pub(crate) fn num(&self, v: &Value) -> Res<f64> {
        match v {
            Value::Number(n) => Ok(*n),
            Value::Bool(b) => Ok(f64::from(u8::from(*b))),
            Value::Empty => Ok(0.0),
            Value::Text(s) => self.number_in(s),
            Value::Error(e) => Err(known(e)),
        }
    }
    /// A number that stands as words: "12" is one; what may be a day or money
    /// in the way of some country is not known
    pub(crate) fn number_in(&self, s: &str) -> Res<f64> {
        let t = s.trim();
        if t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'e' | b'E')) {
            if let Some(n) = t.parse::<f64>().ok().filter(|n| n.is_finite()) {
                return Ok(n);
            }
        }
        if t.bytes().any(|b| b.is_ascii_digit()) { Err(Stop::Dunno) } else { Err(VALUE) }
    }
    pub(crate) fn whole_number(&self, v: &Value) -> Res<i64> {
        let n = self.num(v)?.trunc();
        if n.abs() < 1e15 { Ok(n as i64) } else { Err(NUM) }
    }
    pub(crate) fn text(&self, v: &Value) -> Res<String> {
        Ok(match v {
            Value::Empty => String::new(),
            Value::Text(s) => s.to_string(),
            Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
            Value::Error(e) => return Err(known(e)),
            Value::Number(n) if *n == 0.0 => "0".into(),
            // past these Excel writes 1E+15 or not, by its version
            Value::Number(n) if (1e-5..1e15).contains(&n.abs()) => typed::digits(*n),
            Value::Number(_) => return Err(Stop::Dunno),
        })
    }
    pub(crate) fn truth(&self, v: &Value) -> Res<bool> {
        match v {
            Value::Text(s) if s.eq_ignore_ascii_case("true") => Ok(true),
            Value::Text(s) if s.eq_ignore_ascii_case("false") => Ok(false),
            Value::Text(_) => Err(VALUE),
            v => Ok(self.num(v)? != 0.0),
        }
    }

    fn two(&self, op: Op, a: &Value, b: &Value) -> Res<Value> {
        let n = |x: f64| if x.is_finite() { Ok(Value::Number(x)) } else { Err(NUM) };
        Ok(match op {
            Op::Add | Op::Less => {
                let (a, b) = (self.num(a)?, self.num(b)?);
                let x = if op == Op::Add { a + b } else { a - b };
                // what is left of two numbers that are the same but for the last bits is nothing
                return n(if x.abs() <= a.abs() * 2f64.powi(-50) { 0.0 } else { x });
            }
            Op::Times => return n(self.num(a)? * self.num(b)?),
            Op::By => {
                let (a, b) = (self.num(a)?, self.num(b)?);
                return if b == 0.0 { Err(DIV) } else { n(a / b) };
            }
            Op::Power => return power(self.num(a)?, self.num(b)?).map(Value::Number),
            Op::Join => Value::Text((self.text(a)? + &self.text(b)?).into()),
            Op::Same => Value::Bool(order(a, b, true)?.is_eq()),
            Op::Other => Value::Bool(order(a, b, true)?.is_ne()),
            Op::Below => Value::Bool(order(a, b, false)?.is_lt()),
            Op::Above => Value::Bool(order(a, b, false)?.is_gt()),
            Op::AtMost => Value::Bool(order(a, b, false)?.is_le()),
            Op::AtLeast => Value::Bool(order(a, b, false)?.is_ge()),
        })
    }

    // "[#This Row],[Cost]", "Cost", "[Jan]:[Mar]": which cells of its table
    fn table(&self, name: &str, part: &str) -> Res<(usize, Area)> {
        let t = self.around.table(name, self.at).ok_or(Stop::Dunno)?;
        let (mut a, mut rows) = (t.area, None);
        let data = (t.area.top + t.head, t.area.bottom.checked_sub(t.foot).ok_or(REF)?);
        let part = part.trim();
        let (part, here) = part.strip_prefix('@').map_or((part, false), |p| (p, true));
        let column = |s: &str| {
            // the letter after ' is meant as itself
            let (mut n, mut chars) = (String::new(), s.chars());
            while let Some(c) = chars.next() {
                n.extend(if c == '\'' { chars.next() } else { Some(c) });
            }
            let n = n.to_lowercase();
            t.columns.iter().position(|c| *c == n).map(|i| t.area.left + i as u32).ok_or(REF)
        };
        let mut pieces = Vec::new();
        if part.starts_with('[') {
            let mut rest = part;
            while !rest.is_empty() {
                let end = rest.char_indices().scan(false, |esc, (i, c)| {
                    let was = std::mem::replace(esc, c == '\'' && !*esc);
                    Some((i, c == ']' && !was))
                }).find(|x| x.1).ok_or(Stop::Dunno)?.0;
                let next = rest[end + 1..].trim_start();
                let join = next.chars().next();
                pieces.push((rest.trim_start().strip_prefix('[').ok_or(Stop::Dunno)?[..end - 1].to_string(), join == Some(':')));
                rest = match join {
                    None => "",
                    Some(':' | ',') => next[1..].trim_start(),
                    _ => return Err(Stop::Dunno),
                };
            }
        } else if !part.is_empty() {
            pieces.push((part.to_string(), false));
        }
        if here {
            rows = Some((self.at.1, self.at.1));
        }
        let (mut first, mut open) = (None, false);
        for (p, joined) in pieces {
            if let Some(what) = p.strip_prefix('#') {
                let more = match what.to_lowercase().as_str() {
                    "all" => (t.area.top, t.area.bottom),
                    "data" => data,
                    "headers" if t.head > 0 => (t.area.top, t.area.top),
                    "totals" if t.foot > 0 => (t.area.bottom, t.area.bottom),
                    "this row" => (self.at.1, self.at.1),
                    _ => return Err(REF),
                };
                rows = Some(rows.map_or(more, |r: (u32, u32)| (r.0.min(more.0), r.1.max(more.1))));
            } else {
                let c = column(&p)?;
                if first.is_some() && !open {
                    return Err(Stop::Dunno);
                }
                a.left = first.unwrap_or(c);
                a.right = c;
                first = Some(a.left);
                open = joined;
            }
        }
        (a.top, a.bottom) = rows.unwrap_or(data);
        if a.top > a.bottom || a.left > a.right || a.top < t.area.top || a.bottom > t.area.bottom {
            return Err(VALUE);
        }
        Ok((t.sheet, a))
    }
}

pub(crate) fn power(a: f64, b: f64) -> Res<f64> {
    if a == 0.0 && b == 0.0 {
        return Err(NUM);
    }
    if a == 0.0 && b < 0.0 {
        return Err(DIV);
    }
    Some(a.powf(b)).filter(|x| x.is_finite()).ok_or(NUM)
}

/// Two numbers as Excel sees them: 15 digits of each
pub(crate) fn alike(a: f64, b: f64) -> bool {
    a == b || ((a - b).abs() <= a.abs() * 1e-14 && format!("{a:.14e}") == format!("{b:.14e}"))
}

/// Which comes first: numbers, then words, then FALSE and TRUE. Words by
/// their place in the alphabet, which is known here of plain letters alone;
/// `same`: only whether they are the same is wanted
pub(crate) fn order(a: &Value, b: &Value, same: bool) -> Res<std::cmp::Ordering> {
    use std::cmp::Ordering;
    let blank = |v: &Value, by: &Value| match (v, by) {
        (Value::Empty, Value::Text(_)) => Value::Text("".into()),
        (Value::Empty, Value::Bool(_)) => Value::Bool(false),
        (Value::Empty, _) => Value::Number(0.0),
        _ => v.clone(),
    };
    let (a, b) = (blank(a, b), blank(b, a));
    let rank = |v: &Value| match v {
        Value::Number(_) | Value::Empty => 0,
        Value::Text(_) => 1,
        _ => 2,
    };
    Ok(match (&a, &b) {
        (Value::Error(e), _) | (_, Value::Error(e)) => return Err(known(e)),
        (Value::Number(a), Value::Number(b)) => if alike(*a, *b) { Ordering::Equal } else { a.total_cmp(b) },
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        (Value::Text(a), Value::Text(b)) => {
            let (a, b) = (a.to_lowercase(), b.to_lowercase());
            let plain = |s: &str| s.bytes().all(|c| c.is_ascii_alphanumeric());
            if a == b {
                Ordering::Equal
            } else if same || (plain(&a) && plain(&b)) || a.is_empty() || b.is_empty() {
                a.cmp(&b)
            } else {
                return Err(Stop::Dunno);
            }
        }
        _ => rank(&a).cmp(&rank(&b)),
    })
}
