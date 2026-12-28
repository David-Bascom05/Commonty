//! Results worked out again after a change: what the changed cells reach, each
//! once those it needs are there. A formula of the file is tried first on the
//! cells as the file has them, and only one that comes to the file's own
//! result is trusted; any other is out of date from then on, not guessed
use crate::book::{Book, Cell, Formula, Key, FALLBACK};
use crate::eval::{alike, error, Eval, Got, Res, Stop, Sums};
use crate::graph::Around;
use crate::{Refused, Value};
use std::cell::Cell as Slot;
use std::collections::HashSet;

/// cells looked at for one change
const LOOKS: u64 = 60_000_000;
/// cells waiting for others at once
const WAITING: usize = 4_000_000;
pub(crate) const ROUND: Refused = Refused("This formula needs its own result, so it can't be worked out.");
pub(crate) const SEVERAL: Refused = Refused("This formula works on several cells one by one. That can't be worked out here yet.");

pub(crate) struct Run {
    left: Slot<u64>,
    seed: Slot<u64>,
    sums: Sums,
    now: f64,
}
impl Run {
    pub(crate) fn new(now: f64) -> Run {
        Run { left: Slot::new(LOOKS), seed: Slot::new(now.to_bits()), sums: Sums::default(), now }
    }
}

// the same but for the last digits, which two programs seldom share
fn close(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => alike(*a, *b) || (a - b).abs() <= 1e-9 * a.abs().max(b.abs()) || (a - b).abs() < 1e-12,
        _ => a == b,
    }
}
fn settled(v: Value) -> Value {
    match v {
        // a cell that is empty is 0 where a formula shows it
        Value::Empty => Value::Number(0.0),
        // never -0
        Value::Number(0.0) => Value::Number(0.0),
        Value::Number(n) if !n.is_finite() => error("#NUM!"),
        v => v,
    }
}

impl Book {
    fn result(&self, key: Key, f: &Formula, run: &Run, of_file: bool, crossed: &Slot<bool>) -> Res<Value> {
        let tree = f.tree.as_ref().filter(|_| self.exact).ok_or(Stop::Dunno)?;
        let says = |i: u32, what: &str| self.formulas[i as usize].text.to_uppercase().contains(what);
        let e = Eval {
            around: Around { sheets: &self.sheets, names: &self.names, tables: &self.tables },
            at: f.over.map_or(key, |a| (key.0, a.top, a.left)),
            whole: f.over.is_some(),
            now: run.now,
            from_1904: self.from_1904,
            file: of_file.then_some(&self.first),
            says: &says,
            left: &run.left,
            seed: &run.seed,
            sums: &run.sums,
            crossed,
            deep: &Slot::new(0),
            calls: &Slot::new(0),
        };
        let v = match (e.eval(tree, f.over.is_some()), f.over) {
            (Ok(Got::Area(s, a)), Some(over)) => {
                // of an area only the cell that is wanted
                let (r, c) = (if a.top == a.bottom { 0 } else { key.1 - over.top }, if a.left == a.right { 0 } else { key.2 - over.left });
                if a.top + r > a.bottom || a.left + c > a.right { Ok(error("#N/A")) } else { e.cell(s, a.top + r, a.left + c) }
            }
            (Ok(g), Some(over)) => e.list(g).map(|m| m.at(key.1 - over.top, key.2 - over.left)),
            (Ok(g), None) => e.single(g),
            (Err(x), _) => Err(x),
        };
        match v {
            Ok(v) => Ok(settled(v)),
            Err(Stop::Error(x)) => Ok(error(x)),
            Err(x) => Err(x),
        }
    }

    /// Whether the formula of this cell comes to what the file says it does
    pub(crate) fn sure(&mut self, key: Key, run: &Run) -> bool {
        let there = |b: &Book| b.sheets[key.0].get(key.1, key.2).map_or(0, |c| c.formula);
        let was = match self.first.get(&key) {
            Some(c) => c.as_ref(),
            None => self.sheets[key.0].get(key.1, key.2),
        };
        let now = there(self);
        let Some(was) = was.filter(|w| w.formula == now && now != 0) else {
            // typed or copied here
            return !self.odd.contains(&now);
        };
        let f = &self.formulas[now as usize];
        if was.stale || f.again || self.tried.contains(&key) {
            return !self.doubted.contains(&key);
        }
        let same = match self.result(key, f, run, true, &Slot::new(false)) {
            // a program that works nothing out writes 0 and asks for it to be done on opening
            Ok(v) => close(&v, &was.value) || (self.undone && was.value == Value::Number(0.0)),
            Err(_) if run.left.get() == 0 => return false,
            Err(_) => false,
        };
        self.tried.insert(key);
        if !same {
            self.doubted.insert(key);
            self.odd.insert(now);
        }
        same
    }

    /// Every formula of the file tried on the file's own cells: how many come
    /// to the file's result, and what is said of the others
    #[cfg(test)]
    pub(crate) fn try_all(&self, say: &mut dyn FnMut(String)) -> (usize, usize, usize) {
        let (mut same, mut other, mut dunno) = (0, 0, 0);
        for (s, sheet) in self.sheets.iter().enumerate() {
            for (c, column) in sheet.columns.iter().enumerate() {
                for (r, x) in column.rows.iter().zip(&column.cells).filter(|(_, x)| x.formula != 0 && !x.stale) {
                    let (key, f) = ((s, *r, c as u32), &self.formulas[x.formula as usize]);
                    if f.again {
                        continue;
                    }
                    let text = || format!("{}!{}{} ={}", sheet.name, crate::formula::letters(key.2), r + 1, self.text_of(x.formula, *r, key.2).chars().take(200).collect::<String>());
                    match self.result(key, f, &Run::new(46_382.5), true, &Slot::new(false)) {
                        Ok(v) if close(&v, &x.value) => same += 1,
                        Ok(v) => { other += 1; say(format!("OTHER {}\n      here {v:?}, there {:?}", text(), x.value)) }
                        Err(_) => { dunno += 1; say(format!("DUNNO {}", text())) }
                    }
                }
            }
        }
        (same, other, dunno)
    }

    /// All cells of `todo` worked out; `typed` are formulas the person just
    /// typed, which are refused where they go round in a circle
    pub(crate) fn work(&mut self, todo: &[Key], typed: &HashSet<Key>, run: &Run) -> Result<(), Refused> {
        for (s, r, c) in todo {
            if let Some(x) = self.sheets[*s].column(*c).get_mut(*r) {
                x.wait = true;
            }
        }
        let mut active: HashSet<Key> = HashSet::new();
        let crossed = Slot::new(false);
        for start in todo {
            let mut stack = vec![*start];
            while let Some(&key) = stack.last() {
                let Some(cell) = self.sheets[key.0].get(key.1, key.2).filter(|c| c.wait).cloned() else {
                    stack.pop();
                    continue;
                };
                crossed.set(false);
                let got = if self.sure(key, run) { self.result(key, &self.formulas[cell.formula as usize], run, false, &crossed) } else { Err(Stop::Dunno) };
                if crossed.get() && typed.contains(&key) {
                    return Err(SEVERAL);
                }
                let got = match got {
                    Err(Stop::Needs(keys)) => {
                        active.insert(key);
                        if let Some(k) = keys.iter().find(|k| active.contains(k)) {
                            // those that wait, from the one that is needed again, are the circle
                            let from = stack.iter().position(|x| x == k).unwrap_or(0);
                            if stack[from..].iter().any(|x| active.contains(x) && typed.contains(x)) {
                                return Err(ROUND);
                            }
                            Err(Stop::Dunno)
                        } else if stack.len() + keys.len() > WAITING {
                            Err(Stop::Dunno)
                        } else {
                            stack.extend(keys.into_iter().rev());
                            continue;
                        }
                    }
                    got => got,
                };
                active.remove(&key);
                stack.pop();
                let new = match got {
                    Ok(value) => Cell { value, stale: false, wait: false, ..cell.clone() },
                    Err(_) => Cell { stale: true, wait: false, ..cell.clone() },
                };
                self.stale = self.stale + usize::from(new.stale) - usize::from(cell.stale);
                let was = Cell { wait: false, ..cell };
                if new != was {
                    self.first.entry(key).or_insert(Some(was));
                }
                if let Some(x) = self.sheets[key.0].column(key.2).get_mut(key.1) {
                    *x = new;
                }
            }
        }
        Ok(())
    }

    /// The format a formula's result gets in a plain cell: a day's, or that
    /// of the first cell it adds up
    pub(crate) fn look(&self, e: &crate::formula::Expr, at: Key) -> Option<u32> {
        use crate::formula::{Expr, Op};
        let around = Around { sheets: &self.sheets, names: &self.names, tables: &self.tables };
        let day = |id: u32| matches!(id, 14..=17 | 22);
        match e {
            Expr::Ref(r) => {
                let s = r.sheet.as_ref().map_or(Some(at.0), |n| around.sheet(n))?;
                let a = r.at(at.1, at.2)?;
                Some(self.styles.format(self.sheets[s].style(a.top, a.left))).filter(|id| *id != 0 && *id != 49)
            }
            Expr::Minus(e) | Expr::Plus(e) => self.look(e, at),
            Expr::Two(Op::Add, a, b) => self.look(a, at).or_else(|| self.look(b, at)),
            // days between two days are a number
            Expr::Two(Op::Less, a, b) => match (self.look(a, at), self.look(b, at)) {
                (Some(x), Some(y)) if x == y && (day(x) || self.styles.is_day(x)) => None,
                (x, y) => x.or(y),
            },
            Expr::Call(n, args) => match &**n {
                "TODAY" | "DATE" | "EDATE" | "EOMONTH" | "WORKDAY" => Some(14),
                "NOW" => Some(22),
                "SUM" | "MIN" | "MAX" | "AVERAGE" | "MEDIAN" | "ROUND" | "ABS" => args.first().and_then(|a| self.look(a, at)),
                "IF" => args.get(1).and_then(|a| self.look(a, at)),
                _ => None,
            },
            _ => None,
        }
    }
}

/// The year of this moment, as a day's number from 1900
pub(crate) fn year(now: f64) -> i64 {
    crate::typed::unserial(now.floor() as i64, false).map_or(FALLBACK, |d| d.0)
}
