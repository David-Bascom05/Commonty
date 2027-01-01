//! Words found in what cells hold, as it is typed, and put in place of others:
//! what comes of it is typed anew, so that it is a number, a day or a formula
//! again where it reads so, as in Excel
use crate::book::{Book, Changed, AT_ONCE, NONE};
use crate::styles::Shape;
use crate::typed;
use crate::work::year;
use crate::{Order, Refused, Value};

/// characters looked for at once, as in Excel
const MOST: usize = 255;

/// What is looked for
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seek {
    pub what: String,
    /// capitals count
    pub case: bool,
    /// a cell that holds this and nothing else
    pub whole: bool,
}

struct Sought {
    of: Vec<char>,
    case: bool,
    whole: bool,
}
impl Sought {
    fn new(s: &Seek) -> Result<Sought, Refused> {
        let of: Vec<char> = if s.case { s.what.chars().collect() } else { s.what.chars().flat_map(char::to_lowercase).collect() };
        if of.is_empty() || s.what.chars().count() > MOST {
            return Err(Refused("Type 1 to 255 characters to find."));
        }
        Ok(Sought { of, case: s.case, whole: s.whole })
    }
    // where it ends, if it begins here
    fn begins(&self, s: &str) -> Option<usize> {
        let mut left = self.of.iter();
        for (i, c) in s.char_indices() {
            if self.case {
                if left.next() != Some(&c) { return None; }
            } else if !c.to_lowercase().all(|l| left.next() == Some(&l)) {
                return None;
            }
            if left.len() == 0 {
                return Some(i + c.len_utf8());
            }
        }
        None
    }
    fn is_in(&self, s: &str) -> bool {
        if self.whole { self.begins(s) == Some(s.len()) } else { s.char_indices().any(|(i, _)| self.begins(&s[i..]).is_some()) }
    }
    fn replaced(&self, s: &str, with: &str) -> String {
        if self.whole {
            return with.into();
        }
        let (mut out, mut at) = (String::new(), 0);
        while let Some(c) = s[at..].chars().next() {
            if let Some(n) = self.begins(&s[at..]) {
                out.push_str(with);
                at += n;
            } else {
                out.push(c);
                at += c.len_utf8();
            }
        }
        out
    }
}

impl Book {
    // what a cell holds, as it is typed; of words the words alone
    fn holds(&self, sheet: usize, r: u32, c: u32, order: Order, now: f64) -> String {
        match (self.formula(sheet, r, c), self.value(sheet, r, c)) {
            (None, Value::Text(s)) => s.to_string(),
            _ => self.said(sheet, r, c, order, now).text,
        }
    }

    /// The cells of a sheet that hold it, row by row, and whether there are more
    pub fn find(&self, sheet: usize, seek: &Seek, order: Order, now: f64) -> Result<(Vec<(u32, u32)>, bool), Refused> {
        let sought = Sought::new(seek)?;
        let s = self.sheets.get(sheet).filter(|s| s.file.is_some()).ok_or(NONE)?;
        let mut out: Vec<(u32, u32)> = s.columns.iter().enumerate().flat_map(|(c, column)| column.rows.iter().map(move |r| (*r, c as u32))).filter(|(r, c)| sought.is_in(&self.holds(sheet, *r, *c, order, now))).collect();
        out.sort_unstable();
        let more = out.len() > AT_ONCE;
        out.truncate(AT_ONCE);
        Ok((out, more))
    }

    /// Other words in its place in these cells, all or, where one can't be read
    /// then, none. With how many cells were changed, and how many can't be
    pub fn replace(&mut self, sheet: usize, cells: &[(u32, u32)], seek: &Seek, with: &str, order: Order, now: f64) -> Result<(Changed, usize, usize), Refused> {
        let sought = Sought::new(seek)?;
        let (mut new, mut left) = (Vec::new(), 0);
        for (r, c) in cells {
            let was = self.holds(sheet, *r, *c, order, now);
            // changed since it was found
            if !sought.is_in(&was) {
                continue;
            }
            if self.fixed(sheet, *r, *c).is_some() {
                left += 1;
                continue;
            }
            let mut text = sought.replaced(&was, with);
            if let Value::Text(_) = self.value(sheet, *r, *c) {
                // words that would read as a number stay words; a sign in front of them is one of them
                let shape = self.styles.get(self.sheets[sheet].style(*r, *c)).shape;
                let quoted = shape != Shape::Text && self.formula(sheet, *r, *c).is_none() && typed::said(&Value::Text(was.as_str().into()), shape, order, year(now), self.from_1904) != was;
                if !text.is_empty() && (quoted || (text.starts_with('\'') && !was.starts_with("='"))) {
                    text.insert(0, '\'');
                }
            }
            if text != was {
                new.push((*r, *c, text));
            }
        }
        let n = new.len();
        Ok((self.set(sheet, &new, order, now)?, n, left))
    }
}
