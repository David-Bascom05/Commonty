//! Cells drawn on over the ones beside them, as Excel does it: numbers, days
//! and names go on as they began, all else is put in again and again, and
//! formulas mean the cells as far from them as before. Rows that a filter
//! hides are passed over, never written on unseen
use crate::book::{Book, Cell, Changed, Key, AT_ONCE, MANY, NONE};
use crate::formula::Area;
use crate::styles::Shape;
use crate::typed::{digits, serial, unserial};
use crate::work::Run;
use crate::{Refused, Value};
use std::collections::{BTreeMap, HashSet};

const LISTS: [&[&str]; 4] = [
    &["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
    &["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
    &["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
    &["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
];
/// a number longer than this is no count
const LONG: usize = 15;
const DAY: f64 = 86_400.0;

/// What goes on into the next cells
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum How {
    /// the cells as they are
    Copied,
    /// as they began; one number alone stays the same
    On,
    /// the other way round: one number alone counts, all else stays
    Other,
}

/// What some cells one after the other are the beginning of
#[derive(Clone, Debug, PartialEq)]
enum Goes {
    Line { first: f64, step: f64, seconds: bool },
    Months { year: i64, month: i64, day: i64, step: i64, last: bool, from_1904: bool },
    Names { list: usize, first: i64, step: i64, case: Case },
    Count { before: String, after: String, first: i64, step: i64, width: usize },
    /// 1st, 2nd
    Place { after: String, first: i64, step: i64 },
    /// Q1 to Q4, and Q1 again
    Quarter { before: String, first: i64, step: i64 },
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Small,
    Capital,
    Large,
}

fn case(s: &str) -> Case {
    if s.chars().all(char::is_lowercase) { Case::Small } else if s.chars().all(char::is_uppercase) { Case::Large } else { Case::Capital }
}
fn ending(n: i64) -> &'static str {
    match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}
// how far apart they are, where each is as far from the one before
fn even(of: &[i64], round: Option<i64>) -> Option<i64> {
    let by = |a: i64, b: i64| round.map_or(b - a, |r| (b - a).rem_euclid(r));
    let step = by(*of.first()?, *of.get(1)?);
    of.windows(2).all(|w| by(w[0], w[1]) == step).then_some(step)
}
// one alone goes on by one
fn steps(of: &[i64], round: Option<i64>) -> Option<i64> {
    if of.len() == 1 { Some(1) } else { even(of, round) }
}

/// Words with a number at their end, or before them: (before, number, digits, after)
fn counted(s: &str) -> Option<(&str, i64, usize, &str)> {
    let at = s.len() - s.bytes().rev().take_while(u8::is_ascii_digit).count();
    let (before, n, after) = if at < s.len() { (&s[..at], &s[at..], "") } else {
        let to = s.bytes().take_while(u8::is_ascii_digit).count();
        // "1st", "2 rooms"; not "4x4 car"
        if to == 0 || !(s[to..].starts_with(' ') || ["st", "nd", "rd", "th"].iter().any(|e| s[to..].strip_prefix(e).is_some_and(|r| r.is_empty() || r.starts_with(' ')))) {
            return None;
        }
        ("", &s[..to], &s[to..])
    };
    (n.len() <= LONG).then(|| Some((before, n.parse().ok()?, n.len(), after)))?
}

fn numbers(of: &[f64], shape: Shape, from_1904: bool) -> Option<Goes> {
    let days = matches!(shape, Shape::Date | Shape::Both);
    let seconds = shape == Shape::Time && of.iter().all(|n| ((n * DAY).round() / DAY - n).abs() < 1e-9);
    let line = |first, step| Some(Goes::Line { first, step, seconds });
    if let [one] = of {
        return match shape {
            Shape::Date | Shape::Both => line(*one, 1.0),
            Shape::Time => line(*one, 1.0 / 24.0),
            _ => line(*one, 1.0),
        };
    }
    None.or_else(|| {
        // days of the same number in each month, or the last of each
        let all: Vec<(i64, i64, i64)> = of.iter().map(|n| (days && n.fract() == 0.0).then(|| unserial(*n as i64, from_1904))?).collect::<Option<_>>()?;
        let step = even(&all.iter().map(|(y, m, _)| y * 12 + m).collect::<Vec<_>>(), None).filter(|s| *s != 0)?;
        let last = all.iter().all(|(y, m, d)| *d == long(*y, *m));
        let day = all.iter().map(|x| x.2).max()?;
        (last || all.iter().all(|(y, m, d)| *d == day.min(long(*y, *m)))).then(|| Goes::Months { year: all[0].0, month: all[0].1, day, step, last, from_1904 })
    }).or_else(|| {
        // the straight line nearest to them, which even steps are on
        let n = of.len() as f64;
        let (mid, high) = ((n - 1.0) / 2.0, of.iter().sum::<f64>() / n);
        let (up, over) = of.iter().enumerate().fold((0.0, 0.0), |(u, o), (i, y)| (u + (i as f64 - mid) * (y - high), o + (i as f64 - mid).powi(2)));
        let step = of[1] - of[0];
        let is_even = of.windows(2).all(|w| (w[1] - w[0] - step).abs() <= step.abs().max(high.abs()) * 1e-12);
        if is_even { line(of[0], step) } else { line(high - up / over * mid, up / over) }
    })
}
fn long(y: i64, m: i64) -> i64 {
    match m {
        2 => 28 + i64::from((y % 4 == 0 && y % 100 != 0) || y % 400 == 0),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn texts(of: &[&str]) -> Option<Goes> {
    for (list, names) in LISTS.iter().enumerate() {
        let Some(at) = of.iter().map(|s| names.iter().position(|n| n.eq_ignore_ascii_case(s)).map(|i| i as i64)).collect::<Option<Vec<i64>>>() else { continue };
        // May alone is as short as it is long
        if let Some(step) = steps(&at, Some(names.len() as i64)) {
            return Some(Goes::Names { list, first: at[0], step, case: case(of[0]) });
        }
    }
    let all: Vec<_> = of.iter().map(|s| counted(s)).collect::<Option<_>>()?;
    let (before, first, width, after) = all[0];
    let ns: Vec<i64> = all.iter().map(|x| x.1).collect();
    if after.is_empty() && ["q", "qtr", "quarter"].contains(&before.trim_end().to_lowercase().as_str()) && all.iter().all(|x| x.0 == before && (1..=4).contains(&x.1) && x.2 == 1) {
        return steps(&ns, Some(4)).map(|step| Goes::Quarter { before: before.into(), first, step });
    }
    let step = steps(&ns, None)?;
    let rest = |x: &(&str, i64, usize, &str)| x.3.strip_prefix(ending(x.1)).filter(|r| r.is_empty() || r.starts_with(' ')).map(str::to_string);
    if let Some(after) = rest(&all[0]).filter(|_| before.is_empty() && !after.is_empty()) {
        return all.iter().all(|x| rest(x).as_ref() == Some(&after)).then_some(Goes::Place { after, first, step });
    }
    // as many digits as they had: 08, 09, 10
    let padded = all.iter().any(|x| x.2 > 1 && x.1.to_string().len() < x.2);
    (!after.starts_with(|c: char| c.is_ascii_alphabetic()) && all.iter().all(|x| x.0 == before && x.3 == after)).then(|| Goes::Count { before: before.into(), after: after.into(), first, step, width: if padded { width } else { 0 } })
}

impl Goes {
    /// The one `n` after the first; before it, where `n` is less than none
    fn at(&self, n: i64) -> Option<Value> {
        let on = |first: i64, step: i64| step.checked_mul(n)?.checked_add(first);
        let text = |s: String| Some(Value::Text(s.into()));
        match self {
            Goes::Line { first, step, seconds } => {
                let x = first + step * n as f64;
                let x = if *seconds { (x * DAY).round() / DAY } else { digits(x).parse().unwrap_or(x) };
                x.is_finite().then_some(Value::Number(if x == 0.0 { 0.0 } else { x }))
            }
            Goes::Months { year, month, day, step, last, from_1904 } => {
                let m = on(year * 12 + month - 1, *step)?;
                let (y, m) = (m.div_euclid(12), m.rem_euclid(12) + 1);
                let most = long(y, m);
                serial(y, m, if *last { most } else { most.min(*day) }, *from_1904).map(|n| Value::Number(n as f64))
            }
            Goes::Names { list, first, step, case } => {
                let name = LISTS[*list][on(*first, *step)?.rem_euclid(LISTS[*list].len() as i64) as usize];
                text(match case { Case::Small => name.to_lowercase(), Case::Large => name.to_uppercase(), Case::Capital => name.into() })
            }
            // there is no room -1: it counts up again, as in Excel
            Goes::Count { before, after, first, step, width } => text(format!("{before}{:0width$}{after}", on(*first, *step)?.abs())),
            Goes::Place { after, first, step } => on(*first, *step).map(i64::abs).and_then(|n| text(format!("{n}{}{after}", ending(n)))),
            Goes::Quarter { before, first, step } => text(format!("{before}{}", (on(*first, *step)? - 1).rem_euclid(4) + 1)),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Number(Shape),
    Text,
    None,
}

/// The cells of one row or column that are there already, and how they go on
struct Began {
    all: i64,
    /// from which on, how many, and what they begin
    parts: Vec<(i64, i64, Goes)>,
}
impl Began {
    fn of(cells: &[Option<(&Value, Shape)>], how: How, from_1904: bool) -> Began {
        let kind = |i: usize| match cells[i] {
            Some((Value::Number(_), s)) => Kind::Number(match s { Shape::Date | Shape::Time | Shape::Both => s, _ => Shape::General }),
            Some((Value::Text(_), _)) => Kind::Text,
            _ => Kind::None,
        };
        let mut parts = Vec::new();
        let mut i = 0;
        while i < cells.len() && how != How::Copied {
            let k = kind(i);
            let n = (i..cells.len()).take_while(|j| kind(*j) == k).count();
            let part = &cells[i..i + n];
            let goes = match k {
                // Ctrl held: the other of the two
                Kind::Number(s) => {
                    let of: Vec<f64> = part.iter().filter_map(|c| match c { Some((Value::Number(n), _)) => Some(*n), _ => None }).collect();
                    let alone = n == 1 && s == Shape::General;
                    (alone == (how == How::Other)).then(|| numbers(&of, s, from_1904)).flatten()
                }
                Kind::Text if how == How::On => texts(&part.iter().filter_map(|c| match c { Some((Value::Text(t), _)) => Some(&**t), _ => None }).collect::<Vec<_>>()),
                _ => None,
            };
            if let Some(g) = goes {
                parts.push((i as i64, n as i64, g));
            } else if k == Kind::Text && n > 1 && how == How::On {
                // "Item 1" and "Monday" under each other: each by itself
                for (j, c) in part.iter().enumerate() {
                    if let Some((Value::Text(t), _)) = c {
                        if let Some(g) = texts(&[t]) { parts.push(((i + j) as i64, 1, g)); }
                    }
                }
            }
            i += n;
        }
        Began { all: cells.len() as i64, parts }
    }
    /// Cell `i` counted from the first there: which of those it is like, and what it holds instead
    fn at(&self, i: i64) -> (usize, Option<Value>) {
        let (round, like) = (i.div_euclid(self.all), i.rem_euclid(self.all));
        let on = self.parts.iter().find(|(from, n, _)| (*from..from + n).contains(&like));
        (like as usize, on.and_then(|(from, n, g)| g.at(round * n + like - from)))
    }
}

impl Book {
    /// The cells `from` drawn on to fill `to`, which holds them and reaches
    /// further one way. None: down, as far as the cells beside them go. With
    /// what is filled then
    pub fn series(&mut self, sheet: usize, from: Area, to: Option<Area>, other: bool, now: f64) -> Result<(Changed, Area), Refused> {
        if !from.is_real() {
            return Err(NONE);
        }
        let to = match to {
            Some(to) => to,
            None => Area { bottom: self.as_far(sheet, from)?, ..from },
        };
        Ok((self.spread(sheet, from, to, if other { How::Other } else { How::On }, now)?, to))
    }

    // the last row next to it without a gap: on the left, or else on the right
    fn as_far(&self, sheet: usize, a: Area) -> Result<u32, Refused> {
        let s = self.sheets.get(sheet).filter(|s| s.file.is_some()).ok_or(NONE)?;
        let there = |r: u32, c: u32| s.get(r, c).is_some_and(|x| x.formula != 0 || x.value != Value::Empty);
        let down = |c: u32| (a.bottom + 1..).take_while(|r| there(*r, c)).last();
        Ok(a.left.checked_sub(1).and_then(down).or_else(|| a.right.checked_add(1).and_then(down)).unwrap_or(a.bottom))
    }

    // a row that a filter hides
    fn put_away(&self, sheet: usize, r: u32) -> bool {
        let of = |f: &Option<(Area, bool)>| f.is_some_and(|(a, on)| on && (a.top..=a.bottom).contains(&r));
        self.sheets[sheet].hidden.contains(&r) && (of(&self.sheets[sheet].filter) || self.tables.iter().any(|t| t.sheet == sheet && of(&t.filter)))
    }

    pub(crate) fn spread(&mut self, sheet: usize, from: Area, to: Area, how: How, now: f64) -> Result<Changed, Refused> {
        let s = self.sheets.get(sheet).filter(|s| s.file.is_some() && from.is_real() && to.is_real()).ok_or(NONE)?;
        let sides = [to.top != from.top, to.left != from.left, to.bottom != from.bottom, to.right != from.right];
        if to.top > from.top || to.left > from.left || to.bottom < from.bottom || to.right < from.right || sides.iter().filter(|x| **x).count() > 1 {
            return Err(NONE);
        }
        if !sides.contains(&true) {
            return Ok(self.told(&[]));
        }
        if u64::from(to.bottom - to.top + 1) * u64::from(to.right - to.left + 1) > AT_ONCE as u64 {
            return Err(MANY);
        }
        let across = sides[1] || sides[3];
        let seen = |r: &u32| !self.put_away(sheet, *r);
        // the lines that go on, and in each the cells there and those to come, counted from the first
        let along = |a: u32, z: u32| (a..=z).filter(|n| across || seen(n)).collect::<Vec<u32>>();
        let (lines, there, before, after) = if across {
            ((from.top..=from.bottom).filter(seen).collect::<Vec<_>>(), along(from.left, from.right), along(to.left, from.left).split_last().map(|x| x.1.to_vec()), along(from.right, to.right))
        } else {
            ((from.left..=from.right).collect(), along(from.top, from.bottom), Some((to.top..from.top).filter(seen).collect()), (from.bottom..=to.bottom).filter(|r| *r == from.bottom || seen(r)).collect())
        };
        if there.is_empty() {
            return Ok(self.told(&[]));
        }
        let to_come: Vec<(u32, i64)> = before.unwrap_or_default().into_iter().rev().zip(1..).map(|(p, i)| (p, -i)).chain(after.into_iter().skip(1).zip(there.len() as i64..)).collect();
        let joined: Vec<Area> = s.merged.iter().filter(|m| m.top <= to.bottom && m.bottom >= to.top && m.left <= to.right && m.right >= to.left).copied().collect();
        let (mut out, run) = (BTreeMap::new(), Run::new(now));
        for line in lines {
            let place = |p: u32| -> Key { if across { (sheet, line, p) } else { (sheet, p, line) } };
            let cells: Vec<Option<Cell>> = there.iter().map(|p| { let (s, r, c) = place(*p); self.sheets[s].get(r, c).cloned() }).collect();
            let began = Began::of(&cells.iter().map(|c| c.as_ref().filter(|c| c.formula == 0).map(|c| (&c.value, self.styles.get(c.style).shape))).collect::<Vec<_>>(), how, self.from_1904);
            for (p, i) in &to_come {
                let at = place(*p);
                // of cells joined to one only the first can hold anything
                if joined.iter().any(|m| m.holds(at.1, at.2) && (m.top, m.left) != (at.1, at.2)) {
                    continue;
                }
                if let Some(why) = self.fixed(sheet, at.1, at.2) {
                    return Err(why);
                }
                let (like, value) = began.at(*i);
                let new = match (&cells[like], value) {
                    (Some(c), Some(value)) => Some(Cell { value, style: c.style, ..Cell::default() }),
                    (Some(c), None) => Some(self.copied(c, place(there[like]), at, &run)?),
                    (None, _) => None,
                };
                out.insert(at, new);
            }
        }
        self.apply(out, now, &HashSet::new())
    }
}
