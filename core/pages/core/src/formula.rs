// The formula language of database properties (docs/design/pages.md,
// Databases). Small on purpose: no loops, no recursion of its own, a formula
// naming another is evaluated in order with cycles refused, and every
// evaluation stops after STEPS steps (T17). Formulas come from other members,
// so the parser takes untrusted input: bounded length and depth.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const STEPS: u32 = 10_000;
pub const MAX_SOURCE: usize = 4096;
pub const MAX_DEPTH: usize = 64;
pub const MAX_TEXT: usize = 1 << 16;
pub const MAX_LIST: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", content = "v", rename_all = "lowercase")]
pub enum Value {
    Empty,
    Num(f64),
    Text(String),
    Bool(bool),
    // milliseconds since 1970, UTC
    Date(i64),
    List(Vec<Value>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Lit(Value),
    Current,
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    TooLong,
    TooDeep,
    Syntax(usize),
    UnknownFunction(String),
    Arity(String),
    Type(&'static str),
    NoProperty(String),
    Cycle(String),
    OutOfSteps,
    TooBig,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Sym(&'static str),
}

fn lex(src: &str) -> Result<Vec<(usize, Tok)>, Error> {
    if src.len() > MAX_SOURCE {
        return Err(Error::TooLong);
    }
    let b: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out = vec![];
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let s = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == '.') {
                i += 1;
            }
            let t: String = b[s..i].iter().collect();
            out.push((s, Tok::Num(t.parse().map_err(|_| Error::Syntax(s))?)));
        } else if c == '"' {
            let s = i;
            i += 1;
            let mut t = String::new();
            loop {
                match b.get(i) {
                    None => return Err(Error::Syntax(s)),
                    Some('"') => break,
                    Some('\\') => {
                        match b.get(i + 1) {
                            Some('n') => t.push('\n'),
                            Some(x) => t.push(*x),
                            None => return Err(Error::Syntax(i)),
                        }
                        i += 2;
                        continue;
                    }
                    Some(x) => t.push(*x),
                }
                i += 1;
            }
            i += 1;
            out.push((s, Tok::Str(t)));
        } else if c.is_alphabetic() || c == '_' {
            let s = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            out.push((s, Tok::Ident(b[s..i].iter().collect())));
        } else {
            let two: String = b[i..(i + 2).min(b.len())].iter().collect();
            let sym = ["==", "!=", "<=", ">=", "&&", "||"].into_iter().find(|s| *s == two);
            if let Some(s) = sym {
                out.push((i, Tok::Sym(s)));
                i += 2;
            } else {
                let one = ["+", "-", "*", "/", "%", "<", ">", "(", ")", ",", "!", "[", "]"]
                    .into_iter()
                    .find(|s| s.starts_with(c))
                    .ok_or(Error::Syntax(i))?;
                out.push((i, Tok::Sym(one)));
                i += 1;
            }
        }
    }
    Ok(out)
}

struct Parser {
    t: Vec<(usize, Tok)>,
    i: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i).map(|x| &x.1)
    }
    fn at(&self) -> usize {
        self.t.get(self.i).map_or(usize::MAX, |x| x.0)
    }
    fn sym(&mut self, s: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Sym(x)) if *x == s) {
            self.i += 1;
            return true;
        }
        false
    }
    fn word(&mut self, w: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Ident(x)) if x == w) {
            self.i += 1;
            return true;
        }
        false
    }
    fn deeper(&mut self) -> Result<(), Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Error::TooDeep);
        }
        Ok(())
    }
    fn expr(&mut self) -> Result<Expr, Error> {
        self.deeper()?;
        let mut l = self.and()?;
        while self.sym("||") || self.word("or") {
            l = Expr::Bin(Op::Or, Box::new(l), Box::new(self.and()?));
        }
        self.depth -= 1;
        Ok(l)
    }
    fn and(&mut self) -> Result<Expr, Error> {
        let mut l = self.not()?;
        while self.sym("&&") || self.word("and") {
            l = Expr::Bin(Op::And, Box::new(l), Box::new(self.not()?));
        }
        Ok(l)
    }
    fn not(&mut self) -> Result<Expr, Error> {
        if self.sym("!") || self.word("not") {
            self.deeper()?;
            let e = Expr::Not(Box::new(self.not()?));
            self.depth -= 1;
            return Ok(e);
        }
        self.cmp()
    }
    fn cmp(&mut self) -> Result<Expr, Error> {
        let l = self.add()?;
        for (s, op) in [("==", Op::Eq), ("!=", Op::Ne), ("<=", Op::Le), (">=", Op::Ge), ("<", Op::Lt), (">", Op::Gt)] {
            if self.sym(s) {
                return Ok(Expr::Bin(op, Box::new(l), Box::new(self.add()?)));
            }
        }
        Ok(l)
    }
    fn add(&mut self) -> Result<Expr, Error> {
        let mut l = self.mul()?;
        loop {
            if self.sym("+") {
                l = Expr::Bin(Op::Add, Box::new(l), Box::new(self.mul()?));
            } else if self.sym("-") {
                l = Expr::Bin(Op::Sub, Box::new(l), Box::new(self.mul()?));
            } else {
                return Ok(l);
            }
        }
    }
    fn mul(&mut self) -> Result<Expr, Error> {
        let mut l = self.unary()?;
        loop {
            let op = if self.sym("*") {
                Op::Mul
            } else if self.sym("/") {
                Op::Div
            } else if self.sym("%") {
                Op::Rem
            } else {
                return Ok(l);
            };
            l = Expr::Bin(op, Box::new(l), Box::new(self.unary()?));
        }
    }
    fn unary(&mut self) -> Result<Expr, Error> {
        if self.sym("-") {
            self.deeper()?;
            let e = Expr::Neg(Box::new(self.unary()?));
            self.depth -= 1;
            return Ok(e);
        }
        self.primary()
    }
    fn primary(&mut self) -> Result<Expr, Error> {
        let at = self.at();
        match self.peek().cloned() {
            Some(Tok::Num(n)) => {
                self.i += 1;
                Ok(Expr::Lit(Value::Num(n)))
            }
            Some(Tok::Str(s)) => {
                self.i += 1;
                Ok(Expr::Lit(Value::Text(s)))
            }
            Some(Tok::Sym("(")) => {
                self.i += 1;
                let e = self.expr()?;
                if !self.sym(")") {
                    return Err(Error::Syntax(self.at()));
                }
                Ok(e)
            }
            Some(Tok::Sym("[")) => {
                self.i += 1;
                let args = self.args("]")?;
                Ok(Expr::Call("list".into(), args))
            }
            Some(Tok::Ident(w)) => {
                self.i += 1;
                match w.as_str() {
                    "true" => return Ok(Expr::Lit(Value::Bool(true))),
                    "false" => return Ok(Expr::Lit(Value::Bool(false))),
                    "current" => return Ok(Expr::Current),
                    _ => {}
                }
                if !self.sym("(") {
                    return Err(Error::Syntax(at));
                }
                let args = self.args(")")?;
                Ok(Expr::Call(w, args))
            }
            _ => Err(Error::Syntax(at)),
        }
    }
    fn args(&mut self, close: &str) -> Result<Vec<Expr>, Error> {
        let mut v = vec![];
        if self.sym(close) {
            return Ok(v);
        }
        loop {
            v.push(self.expr()?);
            if self.sym(close) {
                return Ok(v);
            }
            if !self.sym(",") {
                return Err(Error::Syntax(self.at()));
            }
        }
    }
}

pub fn parse(src: &str) -> Result<Expr, Error> {
    let mut p = Parser { t: lex(src)?, i: 0, depth: 0 };
    let e = p.expr()?;
    if p.i != p.t.len() {
        return Err(Error::Syntax(p.at()));
    }
    Ok(e)
}

// the row a formula reads, and the database's other formulas
pub struct Row<'a> {
    pub values: &'a BTreeMap<String, Value>,
    pub formulas: &'a BTreeMap<String, Expr>,
    pub now_ms: i64,
}

pub fn evaluate(e: &Expr, row: &Row) -> Result<Value, Error> {
    let mut ev = Eval { row, steps: 0, open: BTreeSet::new(), current: vec![] };
    ev.eval(e)
}

pub fn evaluate_property(name: &str, row: &Row) -> Result<Value, Error> {
    let mut ev = Eval { row, steps: 0, open: BTreeSet::new(), current: vec![] };
    ev.prop(name)
}

struct Eval<'r, 'a> {
    row: &'r Row<'a>,
    steps: u32,
    open: BTreeSet<String>,
    current: Vec<Value>,
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Empty => false,
        Value::Bool(b) => *b,
        Value::Num(n) => *n != 0.0,
        Value::Text(t) => !t.is_empty(),
        Value::Date(_) => true,
        Value::List(l) => !l.is_empty(),
    }
}

// a value as text, cut at MAX_TEXT bytes (for showing and sorting)
pub fn text_of(v: &Value) -> String {
    let mut out = String::new();
    let _ = write_text(v, &mut out);
    out
}

// a value as text, refused as soon as it passes MAX_TEXT: nothing longer is
// ever built
pub fn text_bounded(v: &Value) -> Result<String, Error> {
    let mut out = String::new();
    write_text(v, &mut out)?;
    Ok(out)
}

fn push_bounded(out: &mut String, s: &str) -> Result<(), Error> {
    if out.len() + s.len() > MAX_TEXT {
        let room = MAX_TEXT - out.len();
        let mut cut = room.min(s.len());
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        out.push_str(&s[..cut]);
        return Err(Error::TooBig);
    }
    out.push_str(s);
    Ok(())
}

fn write_text(v: &Value, out: &mut String) -> Result<(), Error> {
    match v {
        Value::Empty => Ok(()),
        Value::Num(n) => {
            let s = if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", *n as i64) } else { format!("{n}") };
            push_bounded(out, &s)
        }
        Value::Text(t) => push_bounded(out, t),
        Value::Bool(b) => push_bounded(out, if *b { "true" } else { "false" }),
        Value::Date(d) => push_bounded(out, &format_date(*d)),
        Value::List(l) => {
            for (i, x) in l.iter().enumerate() {
                if i > 0 {
                    push_bounded(out, ", ")?;
                }
                write_text(x, out)?;
            }
            Ok(())
        }
    }
}

// upper or lower case, stopping at MAX_TEXT
fn recase(s: &str, upper: bool) -> Result<String, Error> {
    let mut out = String::with_capacity(s.len().min(MAX_TEXT));
    let mut buf = [0u8; 4];
    for c in s.chars() {
        if upper {
            for u in c.to_uppercase() {
                push_bounded(&mut out, u.encode_utf8(&mut buf))?;
            }
        } else {
            for u in c.to_lowercase() {
                push_bounded(&mut out, u.encode_utf8(&mut buf))?;
            }
        }
    }
    Ok(out)
}

fn num(v: &Value) -> Result<f64, Error> {
    match v {
        Value::Num(n) => Ok(*n),
        Value::Empty => Ok(0.0),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        _ => Err(Error::Type("a number")),
    }
}

fn list(v: Value) -> Result<Vec<Value>, Error> {
    match v {
        Value::List(l) => Ok(l),
        Value::Empty => Ok(vec![]),
        _ => Err(Error::Type("a list")),
    }
}

fn cmp_values(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => x.partial_cmp(y),
        (Value::Text(x), Value::Text(y)) => Some(x.cmp(y)),
        (Value::Date(x), Value::Date(y)) => Some(x.cmp(y)),
        (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(y)),
        (Value::Empty, Value::Empty) => Some(std::cmp::Ordering::Equal),
        _ => None,
    }
}

const DAY: i64 = 86_400_000;

// days from 1970-01-01 for a civil date, and back (Howard Hinnant's algorithm)
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

pub fn format_date(ms: i64) -> String {
    let (y, m, d) = civil_from_days(ms.div_euclid(DAY));
    format!("{y:04}-{m:02}-{d:02}")
}

fn add_months(ms: i64, months: i64) -> i64 {
    let day = ms.div_euclid(DAY);
    let rest = ms.rem_euclid(DAY);
    let (y, m, d) = civil_from_days(day);
    let total = y * 12 + (m - 1) + months;
    let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    let last = days_from_civil(if nm == 12 { ny + 1 } else { ny }, if nm == 12 { 1 } else { nm + 1 }, 1)
        - days_from_civil(ny, nm, 1);
    days_from_civil(ny, nm, d.min(last)) * DAY + rest
}

fn unit_ms(u: &str) -> Option<i64> {
    Some(match u {
        "minutes" | "minute" => 60_000,
        "hours" | "hour" => 3_600_000,
        "days" | "day" => DAY,
        "weeks" | "week" => 7 * DAY,
        _ => return None,
    })
}

impl Eval<'_, '_> {
    fn step(&mut self) -> Result<(), Error> {
        self.steps += 1;
        if self.steps > STEPS {
            return Err(Error::OutOfSteps);
        }
        Ok(())
    }

    fn prop(&mut self, name: &str) -> Result<Value, Error> {
        if let Some(f) = self.row.formulas.get(name) {
            if !self.open.insert(name.to_string()) {
                return Err(Error::Cycle(name.to_string()));
            }
            let saved = std::mem::take(&mut self.current);
            let v = self.eval(f);
            self.current = saved;
            self.open.remove(name);
            return v;
        }
        self.row.values.get(name).cloned().ok_or_else(|| Error::NoProperty(name.to_string()))
    }

    fn eval(&mut self, e: &Expr) -> Result<Value, Error> {
        self.step()?;
        Ok(match e {
            Expr::Lit(v) => v.clone(),
            Expr::Current => self.current.last().cloned().unwrap_or(Value::Empty),
            Expr::Neg(x) => Value::Num(-num(&self.eval(x)?)?),
            Expr::Not(x) => Value::Bool(!truthy(&self.eval(x)?)),
            Expr::Bin(Op::And, a, b) => Value::Bool(truthy(&self.eval(a)?) && truthy(&self.eval(b)?)),
            Expr::Bin(Op::Or, a, b) => Value::Bool(truthy(&self.eval(a)?) || truthy(&self.eval(b)?)),
            Expr::Bin(op, a, b) => {
                let (x, y) = (self.eval(a)?, self.eval(b)?);
                self.bin(*op, x, y)?
            }
            Expr::Call(f, args) => self.call(f, args)?,
        })
    }

    fn bin(&mut self, op: Op, x: Value, y: Value) -> Result<Value, Error> {
        use std::cmp::Ordering::*;
        Ok(match op {
            Op::Add => match (&x, &y) {
                (Value::Text(_), _) | (_, Value::Text(_)) => {
                    let mut t = text_bounded(&x)?;
                    write_text(&y, &mut t)?;
                    Value::Text(t)
                }
                (Value::Date(d), n) | (n, Value::Date(d)) => Value::Date(d + (num(n)? * DAY as f64) as i64),
                _ => Value::Num(num(&x)? + num(&y)?),
            },
            Op::Sub => match (&x, &y) {
                (Value::Date(a), Value::Date(b)) => Value::Num(((a - b) / DAY) as f64),
                (Value::Date(d), n) => Value::Date(d - (num(n)? * DAY as f64) as i64),
                _ => Value::Num(num(&x)? - num(&y)?),
            },
            Op::Mul => Value::Num(num(&x)? * num(&y)?),
            Op::Div => {
                let d = num(&y)?;
                if d == 0.0 {
                    Value::Empty
                } else {
                    Value::Num(num(&x)? / d)
                }
            }
            Op::Rem => {
                let d = num(&y)?;
                if d == 0.0 {
                    Value::Empty
                } else {
                    Value::Num(num(&x)? % d)
                }
            }
            Op::Eq => Value::Bool(x == y),
            Op::Ne => Value::Bool(x != y),
            Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                let o = cmp_values(&x, &y).ok_or(Error::Type("comparable values"))?;
                Value::Bool(match op {
                    Op::Lt => o == Less,
                    Op::Le => o != Greater,
                    Op::Gt => o == Greater,
                    _ => o != Less,
                })
            }
            Op::And | Op::Or => unreachable!(),
        })
    }

    fn args(&mut self, f: &str, args: &[Expr], n: std::ops::RangeInclusive<usize>) -> Result<Vec<Value>, Error> {
        if !n.contains(&args.len()) {
            return Err(Error::Arity(f.to_string()));
        }
        args.iter().map(|a| self.eval(a)).collect()
    }

    fn call(&mut self, f: &str, args: &[Expr]) -> Result<Value, Error> {
        // the lazy ones first: if evaluates one branch, map and filter bind current
        match f {
            "if" => {
                if args.len() != 3 {
                    return Err(Error::Arity(f.into()));
                }
                let c = self.eval(&args[0])?;
                return self.eval(&args[if truthy(&c) { 1 } else { 2 }]);
            }
            "map" | "filter" => {
                if args.len() != 2 {
                    return Err(Error::Arity(f.into()));
                }
                let items = list(self.eval(&args[0])?)?;
                let mut out = vec![];
                for it in items {
                    self.current.push(it.clone());
                    let r = self.eval(&args[1]);
                    self.current.pop();
                    let r = r?;
                    if f == "map" {
                        out.push(r);
                    } else if truthy(&r) {
                        out.push(it);
                    }
                }
                return Ok(Value::List(out));
            }
            "prop" => {
                let a = self.args(f, args, 1..=1)?;
                let Value::Text(name) = &a[0] else { return Err(Error::Type("a property name")) };
                return self.prop(name);
            }
            _ => {}
        }
        let a = match f {
            "now" => self.args(f, args, 0..=0)?,
            "list" => self.args(f, args, 0..=MAX_LIST)?,
            "concat" | "min" | "max" => self.args(f, args, 1..=64)?,
            "dateAdd" | "dateSubtract" | "dateBetween" => self.args(f, args, 3..=3)?,
            "replace" | "slice" => self.args(f, args, 2..=3)?,
            "contains" | "join" | "at" | "round" => self.args(f, args, 1..=2)?,
            _ => self.args(f, args, 1..=1)?,
        };
        let t = text_bounded;
        Ok(match f {
            "now" => Value::Date(self.row.now_ms),
            "list" => Value::List(a),
            "concat" => {
                let mut s = String::new();
                for v in &a {
                    write_text(v, &mut s)?;
                }
                Value::Text(s)
            }
            "length" => match &a[0] {
                Value::List(l) => Value::Num(l.len() as f64),
                v => Value::Num(t(v)?.chars().count() as f64),
            },
            "empty" => Value::Bool(!truthy(&a[0]) && !matches!(a[0], Value::Bool(false) | Value::Num(_))),
            "contains" => match &a[0] {
                Value::List(l) => Value::Bool(a.get(1).is_some_and(|x| l.contains(x))),
                v => {
                    let needle = match a.get(1) {
                        Some(x) => t(x)?,
                        None => return Ok(Value::Bool(false)),
                    };
                    Value::Bool(t(v)?.contains(&needle))
                }
            },
            "upper" => Value::Text(recase(&t(&a[0])?, true)?),
            "lower" => Value::Text(recase(&t(&a[0])?, false)?),
            "replace" => {
                let (s, pat) = (t(&a[0])?, t(&a[1])?);
                let rep = match a.get(2) {
                    Some(x) => t(x)?,
                    None => String::new(),
                };
                // the result's length, worked out before anything is built
                let n = if pat.is_empty() { s.chars().count() + 1 } else { s.matches(pat.as_str()).count() };
                let len = (s.len() - n * pat.len()) as u128 + n as u128 * rep.len() as u128;
                if len > MAX_TEXT as u128 {
                    return Err(Error::TooBig);
                }
                Value::Text(s.replace(&pat, &rep))
            }
            "slice" => {
                let s: Vec<char> = t(&a[0])?.chars().collect();
                let from = (num(&a[1])?.max(0.0) as usize).min(s.len());
                let to = a.get(2).map(num).transpose()?.map_or(s.len(), |x| (x.max(0.0) as usize).min(s.len()));
                Value::Text(s[from..to.max(from)].iter().collect())
            }
            "format" => Value::Text(t(&a[0])?),
            "toNumber" => match &a[0] {
                Value::Text(s) => s.trim().parse().map(Value::Num).unwrap_or(Value::Empty),
                Value::Date(d) => Value::Num(*d as f64),
                v => Value::Num(num(v)?),
            },
            "abs" => Value::Num(num(&a[0])?.abs()),
            "floor" => Value::Num(num(&a[0])?.floor()),
            "ceil" => Value::Num(num(&a[0])?.ceil()),
            "round" => {
                let p = a.get(1).map(num).transpose()?.unwrap_or(0.0).clamp(0.0, 12.0);
                let k = 10f64.powi(p as i32);
                Value::Num((num(&a[0])? * k).round() / k)
            }
            "min" | "max" | "sum" => {
                let vals: Vec<f64> = if a.len() == 1 && matches!(a[0], Value::List(_)) {
                    list(a[0].clone())?.iter().map(num).collect::<Result<_, _>>()?
                } else {
                    a.iter().map(num).collect::<Result<_, _>>()?
                };
                if vals.is_empty() {
                    Value::Empty
                } else {
                    Value::Num(match f {
                        "min" => vals.iter().cloned().fold(f64::INFINITY, f64::min),
                        "max" => vals.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
                        _ => vals.iter().sum(),
                    })
                }
            }
            "join" => {
                let sep = match a.get(1) {
                    Some(x) => t(x)?,
                    None => ", ".into(),
                };
                let mut s = String::new();
                for (i, v) in list(a[0].clone())?.iter().enumerate() {
                    if i > 0 {
                        push_bounded(&mut s, &sep)?;
                    }
                    write_text(v, &mut s)?;
                }
                Value::Text(s)
            }
            "at" => {
                let l = list(a[0].clone())?;
                let i = a.get(1).map(num).transpose()?.unwrap_or(0.0) as i64;
                let i = if i < 0 { l.len() as i64 + i } else { i };
                l.get(i.max(0) as usize).cloned().unwrap_or(Value::Empty)
            }
            "first" => list(a[0].clone())?.first().cloned().unwrap_or(Value::Empty),
            "last" => list(a[0].clone())?.last().cloned().unwrap_or(Value::Empty),
            "formatDate" => match a[0] {
                Value::Date(d) => Value::Text(format_date(d)),
                _ => return Err(Error::Type("a date")),
            },
            "dateAdd" | "dateSubtract" => {
                let Value::Date(d) = a[0] else { return Err(Error::Type("a date")) };
                let n = num(&a[1])? * if f == "dateSubtract" { -1.0 } else { 1.0 };
                let u = t(&a[2])?;
                Value::Date(match u.as_str() {
                    "months" | "month" => add_months(d, n as i64),
                    "years" | "year" => add_months(d, n as i64 * 12),
                    _ => d + (n * unit_ms(&u).ok_or(Error::Type("a date unit"))? as f64) as i64,
                })
            }
            "dateBetween" => {
                let (Value::Date(x), Value::Date(y)) = (&a[0], &a[1]) else { return Err(Error::Type("two dates")) };
                let u = t(&a[2])?;
                let diff = match u.as_str() {
                    "months" | "month" | "years" | "year" => {
                        let (y1, m1, d1) = civil_from_days(x.div_euclid(DAY));
                        let (y2, m2, d2) = civil_from_days(y.div_euclid(DAY));
                        let mut months = (y1 - y2) * 12 + (m1 - m2);
                        if months > 0 && d1 < d2 {
                            months -= 1;
                        } else if months < 0 && d1 > d2 {
                            months += 1;
                        }
                        if u.starts_with("year") {
                            months / 12
                        } else {
                            months
                        }
                    }
                    _ => (x - y) / unit_ms(&u).ok_or(Error::Type("a date unit"))?,
                };
                Value::Num(diff as f64)
            }
            "date" => match &a[0] {
                Value::Text(s) => parse_date(s).map(Value::Date).unwrap_or(Value::Empty),
                Value::Date(d) => Value::Date(*d),
                _ => return Err(Error::Type("a date")),
            },
            _ => return Err(Error::UnknownFunction(f.to_string())),
        })
    }
}

pub fn parse_date(s: &str) -> Option<i64> {
    let p: Vec<&str> = s.trim().split('-').collect();
    if p.len() != 3 {
        return None;
    }
    let (y, m, d): (i64, i64, i64) = (p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(days_from_civil(y, m, d) * DAY)
}
