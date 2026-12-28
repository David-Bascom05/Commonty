//! What depends on what: which formulas a changed cell reaches. Each cell or
//! area a formula names is an interval of rows, sorted by its first; a
//! formula once reached is taken out, so that a column of running totals
//! costs no more than its length
use crate::book::{Key, Sheet, Table};
use crate::formula::{Area, Expr};
use std::collections::{HashMap, HashSet, VecDeque};

struct Item {
    area: Area,
    who: u32,
}

/// The areas of one sheet that formulas name
#[derive(Default)]
struct Lines {
    items: Vec<Item>,
    /// over them, a tree of the last row each part reaches
    ends: Vec<i64>,
    leaves: usize,
    out: Vec<usize>,
}

impl Lines {
    fn built(mut items: Vec<Item>) -> Lines {
        items.sort_by_key(|i| i.area.top);
        let leaves = items.len().next_power_of_two();
        let mut ends = vec![-1; leaves * 2];
        for (i, x) in items.iter().enumerate() {
            ends[leaves + i] = i64::from(x.area.bottom);
        }
        for i in (1..leaves).rev() {
            ends[i] = ends[2 * i].max(ends[2 * i + 1]);
        }
        Lines { items, ends, leaves, out: Vec::new() }
    }
    fn put(&mut self, i: usize, end: i64) {
        let mut n = self.leaves + i;
        self.ends[n] = end;
        while n > 1 {
            n /= 2;
            self.ends[n] = self.ends[2 * n].max(self.ends[2 * n + 1]);
        }
    }
    /// Those that hold the cell, each told once until `back`
    fn hit(&mut self, r: u32, c: u32, told: &mut Vec<u32>) {
        let most = self.items.partition_point(|i| i.area.top <= r);
        let (mut stack, mut found) = (vec![(1usize, 0usize, self.leaves)], Vec::new());
        while let Some((n, from, long)) = stack.pop() {
            if from >= most || self.ends.get(n).is_none_or(|e| *e < i64::from(r)) {
                continue;
            }
            if long == 1 {
                if self.items[from].area.holds(r, c) {
                    found.push(from);
                }
                continue;
            }
            let half = long / 2;
            stack.push((2 * n, from, half));
            stack.push((2 * n + 1, from + half, half));
        }
        for i in found {
            told.push(self.items[i].who);
            self.put(i, -1);
            self.out.push(i);
        }
    }
    fn back(&mut self) {
        for i in std::mem::take(&mut self.out) {
            self.put(i, i64::from(self.items[i].area.bottom));
        }
    }
}

/// What a formula reads: areas, or `all` where that can't be known
#[derive(Default)]
pub(crate) struct Reads {
    pub(crate) areas: Vec<(usize, Area)>,
    pub(crate) all: bool,
}

pub(crate) struct Around<'a> {
    pub(crate) sheets: &'a [Sheet],
    pub(crate) names: &'a HashMap<(Option<usize>, String), Option<Expr>>,
    pub(crate) tables: &'a [Table],
}

/// functions whose cells are known only once they are worked out
const FAR: [&str; 5] = ["INDIRECT", "OFFSET", "CELL", "INFO", "GETPIVOTDATA"];

impl Around<'_> {
    pub(crate) fn sheet(&self, name: &str) -> Option<usize> {
        self.sheets.iter().position(|s| s.low == name)
    }
    /// What a name stands for: None where the file has no such name, and within
    /// it None where that is not known here
    pub(crate) fn name(&self, of: usize, name: &str) -> Option<Option<&Expr>> {
        self.names.get(&(Some(of), name.to_string())).or_else(|| self.names.get(&(None, name.to_string()))).map(Option::as_ref)
    }
    pub(crate) fn table(&self, name: &str, (s, r, c): Key) -> Option<&Table> {
        self.tables.iter().find(|t| if name.is_empty() { t.sheet == s && t.area.holds(r, c) } else { t.name == name })
    }

    pub(crate) fn reads(&self, tree: Option<&Expr>, at: Key) -> Reads {
        let mut out = Reads::default();
        match tree {
            Some(e) => self.add(e, at, 0, &mut out),
            None => out.all = true,
        }
        out
    }
    fn add(&self, e: &Expr, at: Key, deep: usize, out: &mut Reads) {
        e.each(&mut |e| match e {
            Expr::Ref(r) => match r.sheet.as_ref().map_or(Some(at.0), |n| self.sheet(n)) {
                // past the edge it is an error, whatever changes
                Some(s) => out.areas.extend(r.at(at.1, at.2).map(|a| (s, a))),
                None => out.all = true,
            },
            Expr::Name(n) => match self.name(at.0, n) {
                Some(Some(of)) if deep < 20 => self.add(of, at, deep + 1, out),
                Some(_) => out.all = true,
                // an error, whatever changes
                None => {}
            },
            Expr::Table(n, _) => match self.table(n, at) {
                Some(t) => out.areas.push((t.sheet, t.area)),
                None => out.all = true,
            },
            Expr::Call(n, _) if FAR.contains(&&**n) => out.all = true,
            // what is summed is as large as what is looked at, however it is said
            Expr::Call(n, a) if matches!(&**n, "SUMIF" | "AVERAGEIF") && a.len() == 3 => {
                let size = |e: &Expr| if let Expr::Ref(r) = e { r.at(at.1, at.2).map(|a| (a.bottom - a.top, a.right - a.left)) } else { None };
                out.all = out.all || size(&a[0]).is_none() || size(&a[0]) != size(&a[2]);
            }
            Expr::Unknown => out.all = true,
            _ => {}
        });
    }
}

pub(crate) struct Graph {
    lines: Vec<Lines>,
    /// formulas typed since, few: sorted anew with each
    late: Vec<Lines>,
    added: Vec<(usize, Area, u32)>,
    who: Vec<Key>,
    all: Vec<u32>,
}

impl Graph {
    pub(crate) fn built(sheets: usize, formulas: impl Iterator<Item = (Key, Reads)>) -> Graph {
        let mut lines: Vec<Vec<Item>> = (0..sheets).map(|_| Vec::new()).collect();
        let (mut who, mut all) = (Vec::new(), Vec::new());
        for (key, reads) in formulas {
            let n = who.len() as u32;
            who.push(key);
            if reads.all {
                all.push(n);
            } else {
                for (s, area) in reads.areas {
                    lines[s].push(Item { area, who: n });
                }
            }
        }
        Graph { late: lines.iter().map(|_| Lines::default()).collect(), lines: lines.into_iter().map(Lines::built).collect(), added: Vec::new(), who, all }
    }

    /// More formulas
    pub(crate) fn add(&mut self, more: Vec<(Key, Reads)>) {
        let mut touched = HashSet::new();
        for (key, reads) in more {
            let n = self.who.len() as u32;
            self.who.push(key);
            if reads.all {
                self.all.push(n);
            } else {
                touched.extend(reads.areas.iter().map(|a| a.0));
                self.added.extend(reads.areas.into_iter().map(|(s, a)| (s, a, n)));
            }
        }
        for s in touched {
            self.late[s] = Lines::built(self.added.iter().filter(|a| a.0 == s).map(|(_, area, who)| Item { area: *area, who: *who }).collect());
        }
    }
    /// So many came later that it is best made anew
    pub(crate) fn is_crowded(&self) -> bool {
        self.added.len() > 20_000
    }

    /// Every formula the changed cells reach, through others too
    pub(crate) fn reached(&mut self, changed: &[Key]) -> Vec<Key> {
        if changed.is_empty() {
            return Vec::new();
        }
        let (mut out, mut seen, mut told) = (Vec::new(), HashSet::new(), self.all.clone());
        let mut queue: VecDeque<Key> = changed.iter().copied().collect();
        loop {
            for n in told.drain(..) {
                if seen.insert(n) {
                    out.push(self.who[n as usize]);
                    queue.push_back(self.who[n as usize]);
                }
            }
            let Some((s, r, c)) = queue.pop_front() else { break };
            self.lines[s].hit(r, c, &mut told);
            self.late[s].hit(r, c, &mut told);
        }
        self.lines.iter_mut().chain(&mut self.late).for_each(Lines::back);
        out
    }
}
