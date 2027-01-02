//! Cells cut and put elsewhere: every formula goes on meaning the same cells,
//! as in Excel. An area that was cut whole goes along; one that lost its first
//! or its last rows (or columns) reaches to where they are now
use crate::formula::{cell, cut, letters, Area, Coord, Part, ROWS};

pub(crate) struct Move {
    pub(crate) from: (usize, Area),
    /// where its first cell is now
    pub(crate) to: (usize, u32, u32),
}

impl Move {
    /// Where the cells of an area are now; None where nothing changes
    pub(crate) fn after(&self, sheet: usize, a: Area) -> Option<(usize, Area)> {
        let (s, m) = self.from;
        if s != sheet {
            return None;
        }
        let (down, across) = (i64::from(self.to.1) - i64::from(m.top), i64::from(self.to.2) - i64::from(m.left));
        let by = |n: u32, d: i64| (i64::from(n) + d) as u32;
        let new = if m.top <= a.top && m.bottom >= a.bottom && m.left <= a.left && m.right >= a.right {
            Area { top: by(a.top, down), left: by(a.left, across), bottom: by(a.bottom, down), right: by(a.right, across) }
        } else if self.to.0 != s {
            return None;
        } else if across == 0 && m.left <= a.left && m.right >= a.right {
            let (top, bottom) = reach((a.top, a.bottom), (m.top, m.bottom), down)?;
            Area { top, bottom, ..a }
        } else if down == 0 && m.top <= a.top && m.bottom >= a.bottom {
            let (left, right) = reach((a.left, a.right), (m.left, m.right), across)?;
            Area { left, right, ..a }
        } else {
            return None;
        };
        ((self.to.0, new) != (s, a)).then_some((self.to.0, new))
    }
}

// one end of a line of cells was moved along it: from the first to the last of
// what stayed and what went. Past the other end it is left as it was
fn reach((first, last): (u32, u32), (from, to): (u32, u32), by: i64) -> Option<(u32, u32)> {
    let moved = |a: u32, b: u32| Some((u32::try_from(i64::from(a) + by).ok()?, u32::try_from(i64::from(b) + by).ok()?));
    if from <= first && (first..last).contains(&to) {
        let (a, b) = moved(first, to)?;
        (a <= last).then(|| (a.min(to + 1), b.max(last)))
    } else if to >= last && from > first && from <= last {
        let (a, b) = moved(from, last)?;
        (b >= first).then(|| (a.min(first), b.max(from - 1)))
    } else {
        None
    }
}

/// The sheets, as a formula names them
pub(crate) struct Sheets<'a> {
    pub(crate) find: &'a dyn Fn(&str) -> Option<usize>,
    pub(crate) name: &'a dyn Fn(usize) -> String,
}

/// A formula's text once cells were moved. `was` and `is`: the sheet it stood
/// on, and the one it stands on now. None where nothing in it changes
pub(crate) fn followed(s: &str, (was, is): (usize, usize), sheets: &Sheets, by: Option<&Move>) -> Option<String> {
    let parts = cut(s)?;
    let text = |i: usize| parts.get(i).map_or("", |p| &s[p.from..p.to]);
    let past = |mut i: usize| {
        while parts.get(i).is_some_and(|p| p.part == Part::Space) {
            i += 1;
        }
        i
    };
    // a cell, or a sheet and a cell: its sheet as it is written, where it is, and what comes after
    let one = |i: usize| -> Option<(&str, (Coord, Coord), usize)> {
        let sheet = if parts.get(i)?.part == Part::Sheet { text(i) } else { "" };
        let i = if sheet.is_empty() { i } else { past(i + 1) };
        let (r, c, _) = cell(text(i).as_bytes()).filter(|_| parts.get(i).is_some_and(|p| p.part == Part::Cell))?;
        Some((sheet, (r, c), i + 1))
    };
    let (mut out, mut i, mut other) = (String::with_capacity(s.len() + 16), 0, false);
    while i < parts.len() {
        let Some((sheet, a, mut next)) = one(i) else {
            // whole columns and rows stay where they are, on their sheet
            if parts[i].part == Part::Whole && was != is && !(i > 0 && parts[..i].iter().rfind(|p| p.part != Part::Space).is_some_and(|p| p.part == Part::Sheet)) {
                out.push_str(&(sheets.name)(was));
                other = true;
            }
            out.push_str(text(i));
            i += 1;
            continue;
        };
        let mut b = a;
        let colon = past(next);
        if text(colon) == ":" {
            if let Some((_, to, n)) = one(past(colon + 1)).filter(|x| x.0.is_empty() || x.0 == sheet) {
                (b, next) = (to, n);
            }
        }
        let own = if sheet.is_empty() { Some(was) } else { named(sheet).and_then(|n| (sheets.find)(&n)) };
        let n = |c: Coord| c.n as u32;
        let area = Area { top: n(a.0).min(n(b.0)), left: n(a.1).min(n(b.1)), bottom: n(a.0).max(n(b.0)), right: n(a.1).max(n(b.1)) };
        let new = own.and_then(|s| by.and_then(|m| m.after(s, area)));
        if new.is_none() && (was == is || !sheet.is_empty()) {
            (i..next).for_each(|i| out.push_str(text(i)));
            i = next;
            continue;
        }
        let (on, area) = new.unwrap_or((was, area));
        if own == Some(on) && !sheet.is_empty() {
            out.push_str(sheet);
        } else if on != is || !sheet.is_empty() {
            out.push_str(&(sheets.name)(on));
        }
        // each corner keeps its `$`, and the order they were written in
        let first = (if n(a.0) <= n(b.0) { area.top } else { area.bottom }, if n(a.1) <= n(b.1) { area.left } else { area.right });
        let last = (if n(a.0) <= n(b.0) { area.bottom } else { area.top }, if n(a.1) <= n(b.1) { area.right } else { area.left });
        out.push_str(&corner(a, first));
        if text(colon) == ":" && next > colon {
            out.push(':');
            out.push_str(&corner(b, last));
        }
        other = true;
        i = next;
    }
    other.then_some(out)
}

fn corner((r, c): (Coord, Coord), (row, column): (u32, u32)) -> String {
    let mark = |k: Coord| if k.fixed { "$" } else { "" };
    debug_assert!(row < ROWS);
    format!("{}{}{}{}", mark(c), letters(column), mark(r), row + 1)
}

// a sheet's name in small letters; None for another file's, and for several sheets
fn named(s: &str) -> Option<String> {
    let s = s.strip_suffix('!')?;
    let s = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).map_or(s.to_string(), |s| s.replace("''", "'"));
    (!s.contains([':', '['])).then(|| s.to_lowercase())
}

/// A sheet's name before a cell: in quotes but where none can be needed
pub(crate) fn before(name: &str) -> String {
    if name.len() > 3 && name.bytes().all(|c| c.is_ascii_alphabetic()) { format!("{name}!") } else { format!("'{}'!", name.replace('\'', "''")) }
}
