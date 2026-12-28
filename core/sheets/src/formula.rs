//! A formula as it stands in the file: cut into its parts, read as a tree,
//! and moved to another cell. References are kept as they are from the cell
//! the formula is in, so that a thousand rows of one formula are one tree
use crate::graph::Around;
use crate::{functions, Refused};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

pub(crate) const ROWS: u32 = 1_048_576;
pub(crate) const COLUMNS: u32 = 16_384;
const LONGEST: usize = 32_768;
const DEEPEST: usize = 100;
const HIGHEST: usize = 250;

/// Part of a formula: where it stands in the text
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Part {
    Number,
    Text,
    Error,
    /// a cell, `B$2`
    Cell,
    /// whole columns `A:C` or rows `1:3`
    Whole,
    /// what stands before a `!`, with it
    Sheet,
    /// a function's name, with its `(`
    Call,
    /// a name, TRUE and FALSE
    Name,
    /// a table's part in its brackets, with the table's name if it is said
    Table,
    Space,
    /// an operator, a bracket, a comma
    Sign,
}

pub(crate) struct Cut {
    pub(crate) part: Part,
    pub(crate) from: usize,
    pub(crate) to: usize,
}

pub(crate) const ERRORS: [&str; 9] = ["#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A", "#SPILL!", "#CALC!"];

/// A place along one side: as it is said (`$`), or from the formula's own cell
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Coord {
    pub(crate) fixed: bool,
    pub(crate) n: i32,
}

impl Coord {
    fn at(self, base: u32, most: u32) -> Option<u32> {
        let n = if self.fixed { i64::from(self.n) } else { i64::from(base) + i64::from(self.n) };
        u32::try_from(n).ok().filter(|n| *n < most)
    }
}

/// Cells of a sheet, the last ones too
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Area {
    pub top: u32,
    pub left: u32,
    pub bottom: u32,
    pub right: u32,
}

impl Area {
    pub fn holds(&self, r: u32, c: u32) -> bool {
        r >= self.top && r <= self.bottom && c >= self.left && c <= self.right
    }

    /// Within a sheet, its first cell before its last
    pub(crate) fn is_real(&self) -> bool {
        self.top <= self.bottom && self.left <= self.right && self.bottom < ROWS && self.right < COLUMNS
    }

    /// "B2:C5", as other parts of the file say where they are
    pub(crate) fn read(s: &str) -> Option<Area> {
        let (a, b) = s.split_once(':').unwrap_or((s, s));
        let one = |s: &str| cell(s.as_bytes()).filter(|(_, _, n)| *n == s.len()).map(|(r, c, _)| (r.n as u32, c.n as u32));
        let ((t, l), (b, r)) = (one(a)?, one(b)?);
        Some(Area { top: t.min(b), left: l.min(r), bottom: t.max(b), right: l.max(r) })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Ref {
    /// None: the formula's own sheet
    pub(crate) sheet: Option<Arc<str>>,
    pub(crate) from: (Coord, Coord),
    pub(crate) to: (Coord, Coord),
}

impl Ref {
    /// The cells it means for a formula in `r`, `c`; None past the sheet's edge
    pub(crate) fn at(&self, r: u32, c: u32) -> Option<Area> {
        let (t, l) = (self.from.0.at(r, ROWS)?, self.from.1.at(c, COLUMNS)?);
        let (b, e) = (self.to.0.at(r, ROWS)?, self.to.1.at(c, COLUMNS)?);
        Some(Area { top: t.min(b), left: l.min(e), bottom: t.max(b), right: l.max(e) })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Expr {
    Number(f64),
    Text(Arc<str>),
    Bool(bool),
    Error(&'static str),
    Ref(Ref),
    Name(Arc<str>),
    /// a table's part: its name, and what stands in the brackets
    Table(Arc<str>, Arc<str>),
    Call(Arc<str>, Vec<Expr>),
    /// an argument left out
    Nothing,
    Minus(Box<Expr>),
    Plus(Box<Expr>),
    Percent(Box<Expr>),
    Two(Op, Box<Expr>, Box<Expr>),
    Array(Vec<Vec<Expr>>),
    /// what is not known here: other files, several sheets at once, a union
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Add,
    Less,
    Times,
    By,
    Power,
    Join,
    Same,
    Other,
    Below,
    Above,
    AtMost,
    AtLeast,
}

pub(crate) fn letters(c: u32) -> String {
    let (mut s, mut n) = (String::new(), c + 1);
    while n > 0 {
        s.insert(0, char::from(b'A' + ((n - 1) % 26) as u8));
        n = (n - 1) / 26;
    }
    s
}

// "$B" or "$12" at the start: the place, and how long it is
fn column(b: &[u8]) -> Option<(Coord, usize)> {
    let fixed = b.first() == Some(&b'$');
    let at = usize::from(fixed);
    let long = b[at..].iter().take(4).take_while(|c| c.is_ascii_alphabetic()).count();
    if !(1..=3).contains(&long) {
        return None;
    }
    let n = b[at..at + long].iter().fold(0u32, |n, c| n * 26 + u32::from(c.to_ascii_uppercase() - b'A') + 1) - 1;
    (n < COLUMNS).then_some((Coord { fixed, n: n as i32 }, at + long))
}
fn row(b: &[u8]) -> Option<(Coord, usize)> {
    let fixed = b.first() == Some(&b'$');
    let at = usize::from(fixed);
    let long = b[at..].iter().take(8).take_while(|c| c.is_ascii_digit()).count();
    if !(1..=7).contains(&long) || b[at] == b'0' {
        return None;
    }
    let n: u32 = std::str::from_utf8(&b[at..at + long]).ok()?.parse().ok()?;
    (n <= ROWS).then_some((Coord { fixed, n: n as i32 - 1 }, at + long))
}
/// "$B$2" at the start, as places on the sheet
pub(crate) fn cell(b: &[u8]) -> Option<(Coord, Coord, usize)> {
    let (c, n) = column(b)?;
    let (r, m) = row(b.get(n..)?)?;
    Some((r, c, n + m))
}
fn whole(b: &[u8]) -> Option<usize> {
    for one in [column, row] {
        if let Some((_, n)) = one(b) {
            if b.get(n) == Some(&b':') {
                if let Some((_, m)) = one(&b[n + 1..]) {
                    return Some(n + 1 + m);
                }
            }
        }
    }
    None
}
fn wordy(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'\\' | b'?' | b'$') || c >= 0x80
}

/// A formula's text in its parts; None where it is none
pub(crate) fn cut(s: &str) -> Option<Vec<Cut>> {
    let b = s.as_bytes();
    if b.len() > LONGEST {
        return None;
    }
    let (mut out, mut at) = (Vec::new(), 0);
    while at < b.len() {
        let rest = &b[at..];
        let ends = |n: usize| rest.get(n).is_none_or(|c| !wordy(*c) && !matches!(c, b'(' | b'!' | b'['));
        let (part, n) = match rest[0] {
            c if c.is_ascii_whitespace() => (Part::Space, rest.iter().take_while(|c| c.is_ascii_whitespace()).count()),
            b'"' => (Part::Text, quoted(rest, b'"')?),
            b'\'' => {
                let n = quoted(rest, b'\'')?;
                if rest.get(n) != Some(&b'!') {
                    return None;
                }
                (Part::Sheet, n + 1)
            }
            b'#' if ERRORS.iter().any(|e| rest.starts_with(e.as_bytes())) => {
                (Part::Error, ERRORS.iter().find(|e| rest.starts_with(e.as_bytes()))?.len())
            }
            b'[' => {
                let n = brackets(rest)?;
                // another file's sheet, "[1]Sheet!", or this row of the table the formula is in
                let word = rest[n..].iter().take_while(|c| wordy(**c)).count();
                if rest.get(n + word) == Some(&b'!') { (Part::Sheet, n + word + 1) } else { (Part::Table, n) }
            }
            c if wordy(c) => {
                if let Some(n) = whole(rest).filter(|n| ends(*n)) {
                    (Part::Whole, n)
                } else if let Some((_, _, n)) = cell(rest).filter(|(_, _, n)| ends(*n)) {
                    (Part::Cell, n)
                } else if c.is_ascii_digit() || (c == b'.' && rest.get(1).is_some_and(u8::is_ascii_digit)) {
                    (Part::Number, number(rest))
                } else {
                    let n = rest.iter().take_while(|c| wordy(**c)).count();
                    match rest.get(n) {
                        Some(b'(') => (Part::Call, n + 1),
                        Some(b'!') => (Part::Sheet, n + 1),
                        Some(b'[') => (Part::Table, n + brackets(&rest[n..])?),
                        // several sheets: "Jan:Mar!A1"
                        Some(b':') => {
                            let m = rest[n + 1..].iter().take_while(|c| wordy(**c)).count();
                            if m > 0 && rest.get(n + 1 + m) == Some(&b'!') { (Part::Sheet, n + 2 + m) } else { (Part::Name, n) }
                        }
                        _ => (Part::Name, n),
                    }
                }
            }
            b'<' if matches!(rest.get(1), Some(b'=' | b'>')) => (Part::Sign, 2),
            b'>' if rest.get(1) == Some(&b'=') => (Part::Sign, 2),
            b'+' | b'-' | b'*' | b'/' | b'^' | b'&' | b'=' | b'<' | b'>' | b'%' | b'(' | b')' | b',' | b';' | b':' | b'{' | b'}' | b'@' | b'#' => (Part::Sign, 1),
            _ => return None,
        };
        // (never through the middle of a letter)
        if !s.is_char_boundary(at + n) {
            return None;
        }
        out.push(Cut { part, from: at, to: at + n });
        at += n;
    }
    Some(out)
}
// a text in quotes, which stand twice inside it
fn quoted(b: &[u8], q: u8) -> Option<usize> {
    let mut i = 1;
    loop {
        if *b.get(i)? == q {
            if b.get(i + 1) != Some(&q) {
                return Some(i + 1);
            }
            i += 1;
        }
        i += 1;
    }
}
fn brackets(b: &[u8]) -> Option<usize> {
    let (mut deep, mut i) = (0, 0);
    loop {
        match *b.get(i)? {
            // the letter after is meant as itself
            b'\'' => i += 1,
            b'[' => deep += 1,
            b']' => {
                deep -= 1;
                if deep == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
}
fn number(b: &[u8]) -> usize {
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut n = digits(0);
    if b.get(n) == Some(&b'.') {
        n += 1 + digits(n + 1);
    }
    if matches!(b.get(n), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(n + 1), Some(b'+' | b'-')));
        let e = digits((n + 1 + sign).min(b.len()));
        if e > 0 {
            n += 1 + sign + e;
        }
    }
    n
}

/// The formula as it reads `down` and `across` cells further on
pub(crate) fn moved(s: &str, down: i64, across: i64) -> Option<String> {
    let mut out = String::with_capacity(s.len() + 8);
    let side = |c: Coord, by: i64, most: u32| if c.fixed { Some(i64::from(c.n)) } else { Some(i64::from(c.n) + by).filter(|n| (0..i64::from(most)).contains(n)) };
    let show = |r: Option<(Coord, i64)>, c: Option<(Coord, i64)>| {
        let mut s = String::new();
        if let Some((k, n)) = c {
            s.push_str(if k.fixed { "$" } else { "" });
            s.push_str(&letters(n as u32));
        }
        if let Some((k, n)) = r {
            s.push_str(if k.fixed { "$" } else { "" });
            s.push_str(&(n + 1).to_string());
        }
        s
    };
    for p in cut(s)? {
        let text = &s[p.from..p.to];
        match p.part {
            Part::Cell => {
                let (r, c, _) = cell(text.as_bytes())?;
                match (side(r, down, ROWS), side(c, across, COLUMNS)) {
                    (Some(a), Some(b)) => out.push_str(&show(Some((r, a)), Some((c, b)))),
                    _ => out.push_str("#REF!"),
                }
            }
            Part::Whole => {
                let (a, b) = text.split_once(':')?;
                let two: Option<Vec<String>> = [a, b].iter().map(|x| {
                    if let Some((c, _)) = column(x.as_bytes()) {
                        side(c, across, COLUMNS).map(|n| show(None, Some((c, n))))
                    } else {
                        row(x.as_bytes()).and_then(|(r, _)| side(r, down, ROWS).map(|n| show(Some((r, n)), None)))
                    }
                }).collect();
                out.push_str(&two.map_or("#REF!".into(), |t| t.join(":")));
            }
            _ => out.push_str(text),
        }
    }
    Some(out)
}

/// The formula as a tree, as it stands in `r`, `c`; None where it can't be read
pub(crate) fn read(s: &str, r: u32, c: u32) -> Option<Expr> {
    let parts = cut(s)?;
    let mut p = Reader { s, parts, i: 0, r, c, deep: 0, high: 0 };
    let e = p.two(0)?;
    p.space();
    (p.i == p.parts.len()).then_some(e)
}

struct Reader<'a> {
    s: &'a str,
    parts: Vec<Cut>,
    i: usize,
    r: u32,
    c: u32,
    deep: usize,
    /// how many parts stand one within the other in what was read last
    high: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while self.parts.get(self.i).is_some_and(|p| p.part == Part::Space) {
            self.i += 1;
        }
    }
    fn sign(&mut self) -> Option<&str> {
        self.space();
        self.parts.get(self.i).filter(|p| p.part == Part::Sign).map(|p| &self.s[p.from..p.to])
    }
    fn take(&mut self, sign: &str) -> bool {
        let yes = self.sign() == Some(sign);
        self.i += usize::from(yes);
        yes
    }

    // what binds stronger is read first: = < &, + -, * /, ^
    fn two(&mut self, least: u8) -> Option<Expr> {
        self.deep += 1;
        if self.deep > DEEPEST {
            return None;
        }
        let mut left = self.one()?;
        let mut high = self.high;
        while let Some(sign) = self.sign() {
            let (op, how) = match sign {
                "=" => (Op::Same, 1),
                "<>" => (Op::Other, 1),
                "<" => (Op::Below, 1),
                ">" => (Op::Above, 1),
                "<=" => (Op::AtMost, 1),
                ">=" => (Op::AtLeast, 1),
                "&" => (Op::Join, 2),
                "+" => (Op::Add, 3),
                "-" => (Op::Less, 3),
                "*" => (Op::Times, 4),
                "/" => (Op::By, 4),
                "^" => (Op::Power, 5),
                _ => break,
            };
            if how <= least {
                break;
            }
            self.i += 1;
            let right = self.two(how)?;
            left = Expr::Two(op, left.into(), right.into());
            high = high.max(self.high) + 1;
            if high > HIGHEST {
                return None;
            }
        }
        self.high = high;
        self.deep -= 1;
        Some(left)
    }

    // a sign before binds stronger than ^ in Excel: -2^2 is 4
    fn one(&mut self) -> Option<Expr> {
        let mut signs = Vec::new();
        loop {
            if self.take("-") {
                signs.push(true);
            } else if self.take("+") {
                signs.push(false);
            } else if !self.take("@") {
                break;
            }
            if signs.len() > DEEPEST {
                return None;
            }
        }
        let mut e = self.plain()?;
        // cells of a list that grew, two areas joined or crossed: not known here
        loop {
            if self.high > HIGHEST {
                return None;
            }
            if self.take("%") {
                self.high += 1;
                e = Expr::Percent(e.into());
            } else if self.take("#") {
                e = Expr::Unknown;
            } else if self.take(":") {
                e = match (e, self.plain()?) {
                    (Expr::Ref(a), Expr::Ref(b)) if a.from == a.to && b.from == b.to && (b.sheet.is_none() || b.sheet == a.sheet) => Expr::Ref(Ref { sheet: a.sheet, from: a.from, to: b.to }),
                    _ => Expr::Unknown,
                };
            } else if matches!(self.parts.get(self.i).map(|p| p.part), Some(Part::Cell | Part::Whole | Part::Sheet | Part::Name | Part::Table | Part::Call)) {
                self.plain()?;
                e = Expr::Unknown;
            } else {
                break;
            }
        }
        self.high += signs.len();
        for minus in signs.into_iter().rev() {
            e = if minus { Expr::Minus(e.into()) } else { Expr::Plus(e.into()) };
        }
        Some(e)
    }

    fn here(&self, (r, c): (Coord, Coord)) -> (Coord, Coord) {
        let side = |k: Coord, base: u32| if k.fixed { k } else { Coord { fixed: false, n: k.n - base as i32 } };
        (side(r, self.r), side(c, self.c))
    }

    fn plain(&mut self) -> Option<Expr> {
        self.space();
        let p = self.parts.get(self.i)?;
        let (part, text) = (p.part, &self.s[p.from..p.to]);
        self.i += 1;
        self.high = 1;
        Some(match part {
            Part::Number => Expr::Number(text.parse().ok()?),
            Part::Text => Expr::Text(text[1..text.len() - 1].replace("\"\"", "\"").into()),
            Part::Error => Expr::Error(ERRORS.iter().find(|e| **e == text)?),
            Part::Cell => {
                let (r, c, _) = cell(text.as_bytes())?;
                let at = self.here((r, c));
                Expr::Ref(Ref { sheet: None, from: at, to: at })
            }
            Part::Whole => {
                let (a, b) = text.split_once(':')?;
                let all = |n: u32| (Coord { fixed: true, n: 0 }, Coord { fixed: true, n: n as i32 - 1 });
                let (from, to) = if let (Some((l, _)), Some((r, _))) = (column(a.as_bytes()), column(b.as_bytes())) {
                    let (top, bottom) = all(ROWS);
                    ((top, l), (bottom, r))
                } else {
                    let (left, right) = all(COLUMNS);
                    ((row(a.as_bytes())?.0, left), (row(b.as_bytes())?.0, right))
                };
                Expr::Ref(Ref { sheet: None, from: self.here(from), to: self.here(to) })
            }
            Part::Sheet => {
                let name = &text[..text.len() - 1];
                let name = if name.starts_with('\'') { name[1..name.len() - 1].replace("''", "'") } else { name.to_string() };
                let of = self.plain()?;
                match of {
                    // another file's, or several sheets'
                    _ if name.contains([':', '[']) => Expr::Unknown,
                    Expr::Ref(r) if r.sheet.is_none() => Expr::Ref(Ref { sheet: Some(name.to_lowercase().into()), ..r }),
                    Expr::Error(e) => Expr::Error(e),
                    _ => Expr::Unknown,
                }
            }
            Part::Name => match text.to_uppercase().as_str() {
                "TRUE" => Expr::Bool(true),
                "FALSE" => Expr::Bool(false),
                n => Expr::Name(n.into()),
            },
            Part::Table => {
                let at = text.find('[')?;
                Expr::Table(text[..at].to_lowercase().into(), text[at + 1..text.len() - 1].into())
            }
            Part::Call => {
                let name: Arc<str> = text[..text.len() - 1].to_uppercase().trim_start_matches("_XLFN.").trim_start_matches("_XLWS.").into();
                let (mut args, mut high) = (Vec::new(), 0);
                if !self.take(")") {
                    loop {
                        args.push(if matches!(self.sign(), Some("," | ")")) { Expr::Nothing } else { self.two(0)? });
                        high = high.max(self.high);
                        if self.take(")") {
                            break;
                        }
                        if !self.take(",") || args.len() > 255 {
                            return None;
                        }
                    }
                }
                self.high = high + 1;
                Expr::Call(name, args)
            }
            Part::Sign if text == "(" => {
                let e = self.two(0)?;
                // two areas as one, "(A1,B2)": not known here
                let mut e = e;
                while self.take(",") {
                    self.two(0)?;
                    e = Expr::Unknown;
                }
                if !self.take(")") {
                    return None;
                }
                e
            }
            Part::Sign if text == "{" => {
                let mut rows = vec![Vec::new()];
                loop {
                    let e = self.one()?;
                    rows.last_mut()?.push(match e {
                        Expr::Minus(n) => match *n {
                            Expr::Number(n) => Expr::Number(-n),
                            _ => return None,
                        },
                        Expr::Number(_) | Expr::Text(_) | Expr::Bool(_) | Expr::Error(_) => e,
                        _ => return None,
                    });
                    if self.take(";") {
                        rows.push(Vec::new());
                    } else if self.take("}") {
                        break;
                    } else if !self.take(",") {
                        return None;
                    }
                }
                if rows.iter().any(|r| r.len() != rows[0].len()) {
                    return None;
                }
                Expr::Array(rows)
            }
            _ => return None,
        })
    }
}

impl Expr {
    /// Every part of it, itself first
    pub(crate) fn each(&self, f: &mut dyn FnMut(&Expr)) {
        f(self);
        match self {
            Expr::Minus(e) | Expr::Plus(e) | Expr::Percent(e) => e.each(f),
            Expr::Two(_, a, b) => {
                a.each(f);
                b.each(f);
            }
            Expr::Call(_, args) => args.iter().for_each(|a| a.each(f)),
            _ => {}
        }
    }
}

const UNREAD: Refused = Refused("This formula can't be read. Look at its brackets, commas and quotes.");

/// By its name, a function not known here: as the file writes it, with its `(`,
/// and with how many arguments
pub(crate) type Uses = HashMap<String, (String, BTreeSet<usize>)>;

/// The functions of a formula that are not known here, each as it is written
pub(crate) fn strangers(s: &str) -> Vec<(String, String)> {
    let parts = cut(s).unwrap_or_default();
    parts.iter().filter(|p| p.part == Part::Call).filter_map(|p| {
        let there = &s[p.from..p.to];
        let name = there[..there.len() - 1].to_uppercase().trim_start_matches("_XLFN.").trim_start_matches("_XLWS.").to_string();
        (!functions::is_known(&name)).then(|| (name, there.to_string()))
    }).collect()
}

/// A formula as a person typed it, without its "=": as it goes into the file,
/// and its tree. Only one that Excel is sure to open too. `uses`: the functions
/// not known here that the file has
pub(crate) fn typed(s: &str, r: u32, c: u32, around: &Around, of: usize, uses: &Uses) -> Result<(String, Expr), Refused> {
    let s = s.trim();
    let parts = cut(s).filter(|p| !p.is_empty()).ok_or(UNREAD)?;
    let mut out = String::with_capacity(s.len());
    for p in parts {
        let text = &s[p.from..p.to];
        match p.part {
            Part::Call => {
                let name = text[..text.len() - 1].to_uppercase();
                let name = name.trim_start_matches("_XLFN.").trim_start_matches("_XLWS.");
                if !functions::is_known(name) {
                    if let Some((there, _)) = uses.get(name) {
                        out.push_str(there);
                        continue;
                    }
                    return Err(Refused("This formula uses a function that can't be worked out here yet."));
                }
                out.push_str(if functions::is_later(name) { "_xlfn." } else { "" });
                out.push_str(name);
                out.push('(');
            }
            Part::Cell | Part::Whole => out.push_str(&text.to_uppercase()),
            Part::Name if matches!(text.to_uppercase().as_str(), "TRUE" | "FALSE") => out.push_str(&text.to_uppercase()),
            // Excel takes no more in one text
            Part::Text if text.chars().count() > 257 => return Err(Refused("A text in a formula has 255 characters at most.")),
            Part::Sign if text == "@" => {}
            Part::Space => out.push(' '),
            _ => out.push_str(text),
        }
    }
    let tree = read(&out, r, c).ok_or(UNREAD)?;
    if out.len() > 8_192 {
        return Err(Refused("This formula is too long."));
    }
    let mut why = None;
    tree.each(&mut |e| {
        let one = match e {
            Expr::Unknown | Expr::Error("#SPILL!" | "#CALC!") => Some("This formula uses something that can't be worked out here yet."),
            Expr::Name(n) if around.name(of, n).is_none() => Some("This formula has a name that is not in this file."),
            Expr::Ref(Ref { sheet: Some(n), .. }) if around.sheet(n).is_none() => Some("This formula names a sheet that is not in this file."),
            Expr::Table(n, part) if n.is_empty() || part.trim_start().starts_with('@') || around.table(n, (of, r, c)).is_none() => Some("Write a part of a table as Table[Column], or Table[[#This Row],[Column]] for one row."),
            Expr::Call(n, args) if !functions::is_known(n) => (!uses.get(&**n).is_some_and(|u| u.1.contains(&args.len()))).then_some("The function this formula uses can only be typed here with as many arguments as elsewhere in the file."),
            Expr::Call(n, args) => functions::unfit(n, args),
            _ => None,
        };
        why = why.or(one);
    });
    match why {
        Some(w) => Err(Refused(w)),
        None => Ok((out, tree)),
    }
}

/// A formula of the file as a person reads it: newer functions without the
/// mark the file has before their names
pub(crate) fn shown(s: &str) -> String {
    if !s.contains("_xl") {
        return s.to_string();
    }
    let Some(parts) = cut(s) else { return s.to_string() };
    parts.iter().map(|p| {
        let t = &s[p.from..p.to];
        if p.part == Part::Call { t.trim_start_matches("_xlfn.").trim_start_matches("_xlws.") } else { t }
    }).collect()
}
