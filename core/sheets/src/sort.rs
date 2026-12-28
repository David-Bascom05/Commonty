//! Rows put in order by one of their columns, as Excel does it: a formula goes
//! with its row and means the cells as far from it as before, those elsewhere go
//! on meaning the place they name. Hidden rows stay. Links and notes go along
use crate::book::{Book, Cell, Changed, Key};
use crate::formula::{cut, moved, Area, Part};
use crate::load::links;
use crate::shift::{note_at, HELD};
use crate::tree::{changed, Do};
use crate::work::Run;
use crate::{Refused, Value, DAMAGED};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};

const NOTES: [&str; 3] = ["comments", "threadedComment", "vmlDrawing"];
// (200,000 rows of four: 3 s)
const CELLS: u64 = 1_000_000;
/// what words may begin with, in Excel's order; then digits, then letters
const SIGNS: &str = " _!\"#$%&()*,./:;?@[\\]^`{|}~+<=>";

/// What is to be put in order: its area with its headings, and how many rows
/// of it those are
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Block {
    pub(crate) area: Area,
    pub(crate) heads: u32,
}

// letters with a mark on them stand beside those without
fn plain(c: char) -> &'static str {
    const LIKE: [(&str, &str); 24] = [("àáâãäåāăą", "a"), ("çćĉċč", "c"), ("ðďđ", "d"), ("èéêëēĕėęě", "e"), ("ĝğġģ", "g"), ("ĥħ", "h"), ("ìíîïĩīĭįı", "i"), ("ĵ", "j"), ("ķ", "k"), ("ĺļľŀł", "l"), ("ñńņňŋ", "n"), ("òóôõöøōŏő", "o"), ("ŕŗř", "r"), ("śŝşšș", "s"), ("ţťŧț", "t"), ("ùúûüũūŭůűų", "u"), ("ŵ", "w"), ("ýÿŷ", "y"), ("źżž", "z"), ("æ", "ae"), ("œ", "oe"), ("ß", "ss"), ("þ", "th"), ("ĳ", "ij")];
    LIKE.iter().find(|(all, _)| all.contains(c)).map_or("", |x| x.1)
}
/// Words by their place in the alphabet: capitals and marks count for nothing,
/// and a hyphen or an apostrophe only where all else is the same
fn words(s: &str) -> (Vec<u32>, usize) {
    let mut out = Vec::with_capacity(s.len());
    let mut left = 0;
    for c in s.chars().flat_map(char::to_lowercase) {
        if matches!(c, '-' | '\'' | '\u{2019}') {
            left += 1;
            continue;
        }
        let like = if c.is_ascii() { "" } else { plain(c) };
        let place = |c: char| SIGNS.find(c).map_or(64 + c as u32, |i| i as u32);
        if like.is_empty() { out.push(place(c)) } else { out.extend(like.chars().map(place)) }
    }
    (out, left)
}

enum By {
    Number(f64),
    Words((Vec<u32>, usize)),
    Bool(bool),
    Error,
    None,
}
impl By {
    fn of(v: &Value) -> By {
        match v {
            Value::Number(n) => By::Number(*n),
            Value::Text(s) => By::Words(words(s)),
            Value::Bool(b) => By::Bool(*b),
            Value::Error(_) => By::Error,
            Value::Empty => By::None,
        }
    }
    fn rank(&self) -> u8 {
        match self {
            By::Number(_) => 0,
            By::Words(_) => 1,
            By::Bool(_) => 2,
            By::Error => 3,
            By::None => 4,
        }
    }
    fn order(&self, other: &By, down: bool) -> Ordering {
        let all = match (self, other) {
            // the empty ones are last either way
            (By::None, _) | (_, By::None) => return self.rank().cmp(&other.rank()),
            (By::Number(a), By::Number(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
            (By::Words(a), By::Words(b)) => a.cmp(b),
            (By::Bool(a), By::Bool(b)) => a.cmp(b),
            _ => self.rank().cmp(&other.rank()),
        };
        if down { all.reverse() } else { all }
    }
}

/// A formula of row `from` as it stands in row `to`: a cell said with no sheet
/// is as far away as before, one with its sheet is the same as before
fn sorted(s: &str, by: i64) -> Option<String> {
    let parts = cut(s)?;
    let (mut out, mut own, mut any) = (String::with_capacity(s.len()), true, false);
    for (i, p) in parts.iter().enumerate() {
        let text = &s[p.from..p.to];
        match p.part {
            Part::Sheet => own = false,
            Part::Space => {}
            Part::Cell | Part::Whole => {
                // the second of "S!A1:B2" is of that sheet too
                if own {
                    let new = moved(text, by, 0)?;
                    any = any || new != text;
                    out.push_str(&new);
                    continue;
                }
                own = parts[i + 1..].iter().find(|p| p.part != Part::Space).is_none_or(|p| &s[p.from..p.to] != ":");
            }
            Part::Sign if text == ":" => {}
            _ => own = true,
        }
        out.push_str(text);
    }
    Some(if any { out } else { s.to_string() })
}

impl Book {
    /// What a person means who sorts from one cell: the table it is in, else
    /// all around it up to an empty row and column. None where nothing is
    pub(crate) fn block(&self, sheet: usize, r: u32, c: u32) -> Option<Block> {
        let s = self.sheets.get(sheet).filter(|s| s.file.is_some())?;
        if let Some(t) = self.tables.iter().find(|t| t.sheet == sheet && t.area.holds(r, c)) {
            return Some(Block { area: Area { bottom: t.area.bottom.checked_sub(t.foot)?, ..t.area }, heads: t.head });
        }
        let full = |r: u32, c: u32| s.get(r, c).is_some_and(|x| x.formula != 0 || x.value != Value::Empty);
        let (rows, columns) = s.columns.iter().enumerate().fold((0, 0), |(a, b), (c, x)| x.rows.last().map_or((a, b), |r| (a.max(*r), b.max(c as u32))));
        let mut a = Area { top: r, left: c, bottom: r, right: c };
        // (each side again until none grows: the corners count, as in Excel)
        loop {
            let was = a;
            let (x, y) = (a.left.saturating_sub(1), (a.right + 1).min(columns));
            while a.top > 0 && (x..=y).any(|c| full(a.top - 1, c)) { a.top -= 1 }
            while a.bottom < rows && (x..=y).any(|c| full(a.bottom + 1, c)) { a.bottom += 1 }
            let (x, y) = (a.top.saturating_sub(1), (a.bottom + 1).min(rows));
            let within = |c: u32| s.columns.get(c as usize).is_some_and(|k| k.rows[k.rows.partition_point(|r| *r < x)..].iter().take_while(|r| **r <= y).any(|r| full(*r, c)));
            while a.left > 0 && within(a.left - 1) { a.left -= 1 }
            while a.right < columns && within(a.right + 1) { a.right += 1 }
            if a == was {
                break;
            }
        }
        // no row or column of it empty at its edge
        let line = |a: &Area, r: u32| (a.left..=a.right).any(|c| full(r, c));
        while a.top < a.bottom && !line(&a, a.top) { a.top += 1 }
        while a.bottom > a.top && !line(&a, a.bottom) { a.bottom -= 1 }
        if !line(&a, a.top) {
            return None;
        }
        let heads = u32::from(self.is_headed(sheet, a));
        Some(Block { area: a, heads })
    }

    /// The rows a person means who chose these cells, without their headings:
    /// from one cell, or whole columns, all of the block; from several rows
    /// those. Always as wide as the block: a row is never torn apart
    pub fn to_sort(&self, sheet: usize, chosen: Area, column: u32) -> Result<Area, Refused> {
        const NOTHING: Refused = Refused("There are no rows to sort here.");
        let s = self.sheets.get(sheet).filter(|s| s.file.is_some() && chosen.is_real()).ok_or(NOTHING)?;
        let last = s.columns.iter().filter_map(|c| c.rows.last()).max().copied().unwrap_or(0);
        let own = s.columns.get(column as usize);
        let block = if chosen.top == 0 && chosen.bottom >= last {
            // the longest the column goes through, not a title above it
            let mut best: Option<Block> = None;
            let mut next = 0;
            for r in own.map_or(&[][..], |c| &c.rows[..]) {
                if *r < next {
                    continue;
                }
                let Some(b) = self.block(sheet, *r, column).filter(|b| b.area.holds(*r, column)) else { continue };
                next = b.area.bottom + 1;
                if best.as_ref().is_none_or(|x| b.area.bottom - b.area.top > x.area.bottom - x.area.top) {
                    best = Some(b);
                }
            }
            best
        } else {
            self.block(sheet, chosen.top, column)
        };
        let mut b = block.ok_or(NOTHING)?;
        let some = chosen.top != chosen.bottom && !(chosen.top == 0 && chosen.bottom >= last);
        if some {
            let heads = if chosen.top <= b.area.top { (b.area.top + b.heads).saturating_sub(chosen.top) } else { 0 };
            b = Block { area: Area { top: chosen.top, bottom: chosen.bottom.min(last), ..b.area }, heads };
        }
        let area = Area { top: b.area.top + b.heads, ..b.area };
        if area.bottom <= area.top || !(area.left..=area.right).contains(&column) {
            return Err(NOTHING);
        }
        Ok(area)
    }

    /// Whether the first row says what the others are: words over something
    /// else, or words that look otherwise than those below
    fn is_headed(&self, sheet: usize, a: Area) -> bool {
        let Some(s) = self.sheets.get(sheet) else { return false };
        if a.bottom <= a.top {
            return false;
        }
        let at = |r: u32, c: u32| s.get(r, c).filter(|x| x.value != Value::Empty);
        let first: Vec<_> = (a.left..=a.right).filter_map(|c| at(a.top, c).map(|x| (c, x))).collect();
        !first.is_empty()
            && first.iter().all(|(_, x)| x.formula == 0 && matches!(x.value, Value::Text(_)))
            && first.iter().any(|(c, x)| at(a.top + 1, *c).is_some_and(|y| !matches!(y.value, Value::Text(_)) || y.style != x.style))
    }

    /// The rows of an area in the order of what one of its columns holds;
    /// `down`: the last first
    pub fn sort(&mut self, sheet: usize, a: Area, column: u32, down: bool, now: f64) -> Result<Changed, Refused> {
        let s = self.sheets.get(sheet).filter(|s| s.file.is_some() && a.is_real() && a.left <= column && column <= a.right).ok_or(Refused("There is no such sheet."))?;
        if u64::from(a.bottom - a.top + 1) * u64::from(a.right - a.left + 1) > CELLS {
            return Err(Refused("That is more than can be sorted at once."));
        }
        let meets = |m: &Area| m.top <= a.bottom && m.bottom >= a.top && m.left <= a.right && m.right >= a.left;
        if s.merged.iter().any(meets) {
            return Err(Refused("Some of these cells are joined, so their rows can't be sorted. Take the cells apart in Excel first."));
        }
        if s.arrays.iter().any(meets) {
            return Err(Refused("A formula over several cells is among these rows, so they can't be sorted."));
        }
        if s.pivots.iter().any(meets) {
            return Err(Refused("These cells are part of a pivot table, which can't be sorted here."));
        }
        if s.locked {
            return Err(Refused("The sheet is protected in Excel, so it can't be sorted here."));
        }
        if self.tables.iter().any(|t| t.sheet == sheet && meets(&t.area) && (a.top < t.area.top + t.head || a.bottom + t.foot > t.area.bottom || a.left < t.area.left || a.right > t.area.right)) {
            return Err(Refused("These cells reach past a table, or into its headings or totals. Choose one cell in the table to sort it."));
        }
        let rows: Vec<u32> = (a.top..=a.bottom).filter(|r| !s.hidden.contains(r)).collect();
        let mut keys = Vec::with_capacity(rows.len());
        for r in &rows {
            let x = s.get(*r, column);
            // its result is not known here: neither is its place
            if x.is_some_and(|x| x.stale) {
                return Err(Refused("Some results in this column are not worked out here, so their order is not known. Sort it in Excel."));
            }
            keys.push((By::of(x.map_or(&Value::Empty, |x| &x.value)), *r));
        }
        // (those alike stay in the order they are in)
        keys.sort_by(|x, y| x.0.order(&y.0, down));
        let from: HashMap<u32, u32> = keys.iter().zip(&rows).filter(|((_, from), to)| from != *to).map(|((_, from), to)| (*to, *from)).collect();
        if from.is_empty() {
            return Ok(Changed { at: Some((sheet, a.top, a.left)), ..self.told(&[]) });
        }

        // links and notes stand in files of their own, by the cell they are at
        let goes: HashMap<u32, u32> = from.iter().map(|(to, from)| (*from, *to)).collect();
        let to = |r: u32, c: u32| goes.get(&r).copied().filter(|_| a.left <= c && c <= a.right);
        // (first whether they can go along: what is refused changes nothing)
        let beside = self.has_beside(sheet)? && !self.beside(sheet, a, &to)?.is_empty();

        let run = Run::new(now);
        let mut after: BTreeMap<Key, Option<Cell>> = BTreeMap::new();
        for c in a.left..=a.right {
            for (to, from) in &from {
                let was = (sheet, *from, c);
                // a cell that is not there has the look of its row or column
                let look = self.sheets[sheet].style(*from, c);
                let Some(old) = self.sheets[sheet].get(*from, c).cloned() else {
                    let same = look == self.sheets[sheet].bare(*to, c);
                    after.insert((sheet, *to, c), if same { None } else { Some(Cell { style: look, ..Cell::default() }) });
                    continue;
                };
                let mut new = old.clone();
                if old.formula != 0 {
                    self.sure(was, &run);
                    let text = self.text_of(old.formula, was.1, was.2);
                    let to_be = sorted(&text, i64::from(*to) - i64::from(*from)).ok_or(Refused("A formula among these rows can't be read here, so they can't be sorted."))?;
                    if to_be.contains("#REF!") && !text.contains("#REF!") {
                        return Err(Refused("A formula among these rows would need cells past the edge of the sheet once they are sorted."));
                    }
                    new.formula = self.like(old.formula, to_be, (sheet, *to, c));
                    if !self.formulas[new.formula as usize].strange {
                        (new.value, new.stale) = (Value::Empty, false);
                    }
                }
                after.insert((sheet, *to, c), Some(new));
            }
        }
        let quiet = after.keys().copied().collect();
        let at = Some((sheet, a.top, a.left));
        let made = self.steps_made();
        let out = self.apply(after, now, &quiet)?;
        if !beside {
            return Ok(Changed { at, ..out });
        }
        let new = self.bytes().and_then(Book::open).and_then(|mid| Book::open(mid.package.with(&mid.beside(sheet, a, &to)?)?));
        let new = new.and_then(|mut n| self.carry(&mut n, BTreeSet::new(), &Some, now).map(|()| n));
        // undo goes back to before the rows went, not only their links
        if self.steps_made() > made {
            self.taken_back();
        }
        let at = (sheet, a.top, a.left);
        self.became(new?, at);
        while self.held_cells() > HELD && self.forget() {}
        Ok(self.whole(Some(at)))
    }

    // whether links or notes stand beside the cells of a sheet
    fn has_beside(&self, sheet: usize) -> Result<bool, Refused> {
        let file = self.sheets[sheet].file.as_ref().ok_or(DAMAGED)?;
        Ok(self.package.text(file)?.contains("hyperlink ") || links(&self.package, file)?.values().any(|(k, _)| NOTES.contains(&&**k)))
    }

    // the files beside a sheet that name the cells its rows had
    fn beside(&self, sheet: usize, a: Area, to: &dyn Fn(u32, u32) -> Option<u32>) -> Result<BTreeMap<String, Option<String>>, Refused> {
        let mut out = BTreeMap::new();
        let file = self.sheets[sheet].file.as_ref().ok_or(DAMAGED)?;
        let within = |x: &Area| x.top <= a.bottom && x.bottom >= a.top && x.left <= a.right && x.right >= a.left;
        let place = |n: &crate::tree::Node| -> Result<Do, Refused> {
            let Some(x) = n.tag.attr("ref").and_then(|r| Area::read(&r)) else { return Ok(Do::default()) };
            if within(&x) && (x.top, x.left) != (x.bottom, x.right) {
                return Err(Refused("A link over several cells is among these rows, so they can't be sorted here."));
            }
            Ok(Do { attrs: to(x.top, x.left).map(|r| ("ref", Some(format!("{}{}", crate::formula::letters(x.left), r + 1)))).into_iter().collect(), ..Do::default() })
        };
        let xml = self.package.text(file)?;
        if xml.contains("hyperlink ") {
            if let Some(new) = changed(&xml, "sheetData", &mut |n| if n.tag.name == "hyperlink" { place(n) } else { Ok(Do::default()) })? {
                out.insert(file.clone(), Some(new));
            }
        }
        for (kind, f) in links(&self.package, file)?.into_values().filter(|(_, f)| self.package.has(f)) {
            let xml = match &*kind {
                k if NOTES.contains(&k) => self.package.text(&f)?,
                _ => continue,
            };
            let new = if kind == "vmlDrawing" {
                changed(&xml, "", &mut |n| {
                    let Some(data) = n.kid("ClientData").filter(|_| n.tag.name == "shape") else { return Ok(Do::default()) };
                    let num = |k: &str| data.kid(k).map(|x| x.words(&xml)).transpose().map(|w| w.and_then(|w| w.trim().parse::<u32>().ok()));
                    let (Some(r), Some(c)) = (num("Row")?, num("Column")?) else { return Ok(Do::default()) };
                    let Some(now) = to(r, c) else { return Ok(Do::default()) };
                    Ok(Do { xml: note_at(n.whole(&xml), false, r, now)?, ..Do::default() })
                })?
            } else {
                changed(&xml, "", &mut |n| if matches!(n.tag.name, "comment" | "threadedComment") { place(n) } else { Ok(Do::default()) })?
            };
            if let Some(new) = new {
                out.insert(f, Some(new));
            }
        }
        Ok(out)
    }
}
