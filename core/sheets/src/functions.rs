//! The functions known here, each as Excel's own help tells it
use crate::eval::{alike, error, known, order, power, Eval, Got, Many, Res, Stop, DIV, NA, NUM, REF, VALUE};
use crate::formula::{letters, Area, Expr, COLUMNS, ROWS};
use crate::{typed, written, Value};
use std::cmp::Ordering;

/// Of values, one each: in a list they are taken one by one
const PLAIN: &str = " ABS SIGN SQRT EXP LN LOG LOG10 POWER MOD QUOTIENT INT TRUNC ROUND ROUNDUP ROUNDDOWN MROUND CEILING FLOOR EVEN ODD PI SIN COS TAN ASIN ACOS ATAN ATAN2 SINH COSH TANH DEGREES RADIANS FACT COMBIN PERMUT RAND RANDBETWEEN NOT TRUE FALSE LEN LEFT RIGHT MID UPPER LOWER PROPER TRIM CLEAN SUBSTITUTE REPLACE FIND SEARCH REPT EXACT CHAR CODE UNICHAR UNICODE VALUE TEXT DATE YEAR MONTH DAY HOUR MINUTE SECOND TIME TODAY NOW WEEKDAY WEEKNUM ISOWEEKNUM EDATE EOMONTH DAYS DAYS360 DATEDIF YEARFRAC DATEVALUE PMT PV FV NPER RATE IPMT PPMT SLN SYD DB DDB EFFECT NOMINAL NA ADDRESS ISEVEN ISODD ";
/// Of values too, and an error is one they look at
const LOOKS: &str = " ISBLANK ISERROR ISERR ISNA ISNUMBER ISTEXT ISNONTEXT ISLOGICAL TYPE ERROR.TYPE ";
/// Of areas and lists
const LISTS: &str = " SUM PRODUCT SUMSQ AVERAGE AVERAGEA COUNT COUNTA COUNTBLANK MIN MAX MEDIAN MODE MODE.SNGL LARGE SMALL RANK RANK.EQ RANK.AVG STDEV STDEV.S STDEVP STDEV.P VAR VAR.S VARP VAR.P PERCENTILE PERCENTILE.INC QUARTILE QUARTILE.INC GEOMEAN HARMEAN AVEDEV DEVSQ CORREL PEARSON SLOPE INTERCEPT RSQ SUMPRODUCT SUMIF SUMIFS COUNTIF COUNTIFS AVERAGEIF AVERAGEIFS MAXIFS MINIFS SUBTOTAL GCD LCM IF IFS IFERROR IFNA SWITCH AND OR XOR CHOOSE VLOOKUP HLOOKUP LOOKUP XLOOKUP MATCH XMATCH INDEX ROW ROWS COLUMN COLUMNS CONCATENATE CONCAT TEXTJOIN N T NPV IRR XNPV XIRR NETWORKDAYS WORKDAY ISREF OFFSET INDIRECT ";
/// Those that came after 2007: in the file their names say so
const LATER: &str = " CONCAT TEXTJOIN IFS IFNA SWITCH MAXIFS MINIFS XLOOKUP XMATCH XOR DAYS ISOWEEKNUM UNICHAR UNICODE MODE.SNGL RANK.EQ RANK.AVG STDEV.S STDEV.P VAR.S VAR.P PERCENTILE.INC QUARTILE.INC ";
const AGAIN: [&str; 4] = ["TODAY", "NOW", "RAND", "RANDBETWEEN"];

fn within(all: &str, name: &str) -> bool {
    all.contains(&format!(" {name} "))
}
pub(crate) fn is_known(name: &str) -> bool {
    [PLAIN, LOOKS, LISTS].iter().any(|l| within(l, name))
}
pub(crate) fn is_later(name: &str) -> bool {
    within(LATER, name)
}
/// Whether it is another each time it is looked at
pub(crate) fn is_new_each_time(name: &str) -> bool {
    AGAIN.contains(&name)
}

/// How many arguments each takes; those of one alone are not told
const TAKES: &str = " PI 0 0 RAND 0 0 TRUE 0 0 FALSE 0 0 TODAY 0 0 NOW 0 0 NA 0 0 LOG 1 2 TRUNC 1 2 LEFT 1 2 RIGHT 1 2 WEEKDAY 1 2 WEEKNUM 1 2 POWER 2 2 MOD 2 2 QUOTIENT 2 2 ROUND 2 2 ROUNDUP 2 2 ROUNDDOWN 2 2 MROUND 2 2 CEILING 2 2 FLOOR 2 2 ATAN2 2 2 COMBIN 2 2 PERMUT 2 2 RANDBETWEEN 2 2 REPT 2 2 EXACT 2 2 TEXT 2 2 EDATE 2 2 EOMONTH 2 2 DAYS 2 2 EFFECT 2 2 NOMINAL 2 2 MID 3 3 FIND 2 3 SEARCH 2 3 DATE 3 3 TIME 3 3 DAYS360 2 3 DATEDIF 3 3 YEARFRAC 2 3 SLN 3 3 SUBSTITUTE 3 4 REPLACE 4 4 SYD 4 4 PMT 3 5 PV 3 5 FV 3 5 NPER 3 5 DB 4 5 DDB 4 5 ADDRESS 2 3 RATE 3 6 IPMT 4 6 PPMT 4 6 SUM 1 255 PRODUCT 1 255 SUMSQ 1 255 AVERAGE 1 255 AVERAGEA 1 255 COUNT 1 255 COUNTA 1 255 MIN 1 255 MAX 1 255 MEDIAN 1 255 MODE 1 255 MODE.SNGL 1 254 LARGE 2 2 SMALL 2 2 RANK 2 3 RANK.EQ 2 3 RANK.AVG 2 3 STDEV 1 255 STDEV.S 1 254 STDEVP 1 255 STDEV.P 1 254 VAR 1 255 VAR.S 1 254 VARP 1 255 VAR.P 1 254 PERCENTILE 2 2 PERCENTILE.INC 2 2 QUARTILE 2 2 QUARTILE.INC 2 2 GEOMEAN 1 255 HARMEAN 1 255 AVEDEV 1 255 DEVSQ 1 255 CORREL 2 2 PEARSON 2 2 SLOPE 2 2 INTERCEPT 2 2 RSQ 2 2 SUMPRODUCT 1 255 SUMIF 2 3 SUMIFS 3 255 COUNTIF 2 2 COUNTIFS 2 254 AVERAGEIF 2 3 AVERAGEIFS 3 255 MAXIFS 3 253 MINIFS 3 253 SUBTOTAL 2 255 GCD 1 255 LCM 1 255 IF 2 3 IFS 2 254 IFERROR 2 2 IFNA 2 2 SWITCH 3 254 AND 1 255 OR 1 255 XOR 1 254 CHOOSE 2 255 VLOOKUP 3 4 HLOOKUP 3 4 LOOKUP 2 3 XLOOKUP 3 6 MATCH 2 3 XMATCH 2 4 INDEX 2 3 ROW 0 1 COLUMN 0 1 CONCATENATE 1 255 CONCAT 1 253 TEXTJOIN 3 252 NPV 2 255 IRR 1 2 XNPV 3 3 XIRR 2 3 NETWORKDAYS 2 3 WORKDAY 2 3 OFFSET 3 5 INDIRECT 1 1 ";

/// Why Excel would not take a function with these arguments: it calls a file
/// with such a formula broken
pub(crate) fn unfit(name: &str, args: &[Expr]) -> Option<&'static str> {
    let (least, most) = TAKES.split_once(&format!(" {name} ")).map_or((1, 1), |(_, rest)| {
        let mut n = rest.split(' ').map(|n| n.parse().unwrap_or(1));
        (n.next().unwrap_or(1), n.next().unwrap_or(1))
    });
    let bare = matches!(args, [Expr::Nothing]) && least > 0;
    let pairs = match name {
        "IFS" | "COUNTIFS" => args.len() % 2 == 1,
        "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => args.len() % 2 == 0,
        _ => false,
    };
    if args.len() < least || args.len() > most || bare || pairs {
        return Some("A function in this formula has too few or too many arguments.");
    }
    // only cells will do here, nothing worked out
    let cells = |i: usize| match name {
        "SUMIF" | "AVERAGEIF" => i != 1,
        "COUNTIF" | "COUNTBLANK" => i == 0,
        "COUNTIFS" => i % 2 == 0,
        "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => i == 0 || i % 2 == 1,
        "SUBTOTAL" => i > 0,
        "RANK" | "RANK.EQ" | "RANK.AVG" => i == 1,
        "ROW" | "COLUMN" => true,
        "OFFSET" => i == 0,
        _ => false,
    };
    let far = |e: &Expr| matches!(e, Expr::Ref(_) | Expr::Name(_) | Expr::Table(..)) || matches!(e, Expr::Call(n, _) if matches!(&**n, "INDEX" | "IF" | "CHOOSE" | "OFFSET" | "INDIRECT"));
    args.iter().enumerate().any(|(i, e)| cells(i) && !far(e)).then_some("A function in this formula takes only cells there, like A1:A9.")
}

fn n(x: f64) -> Res<Value> {
    if x.is_finite() { Ok(Value::Number(x)) } else { Err(NUM) }
}
fn yes(b: bool) -> Res<Value> {
    Ok(Value::Bool(b))
}
fn t(s: impl Into<std::sync::Arc<str>>) -> Res<Value> {
    let s = s.into();
    if s.chars().count() > 32_767 { Err(VALUE) } else { Ok(Value::Text(s)) }
}

/// `x` with its point moved, and no digit lost by it: of the 15 Excel keeps
fn shifted(x: f64, by: i32) -> f64 {
    let s = format!("{x:.14e}");
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    format!("{m}e{}", e.parse::<i32>().unwrap_or(0) + by).parse().unwrap_or(x)
}
#[derive(Clone, Copy)]
enum Way {
    Near,
    Up,
    Down,
}
fn rounded(x: f64, digits: i64, way: Way) -> Res<f64> {
    let d = digits.clamp(-300, 300) as i32;
    if x == 0.0 || d > 290 {
        return Ok(x);
    }
    let y = shifted(x, d);
    let y = match way {
        Way::Near => y.round(),
        Way::Down => y.trunc(),
        Way::Up => y.abs().ceil().copysign(y),
    };
    Some(if y == 0.0 { 0.0 } else { shifted(y, -d) }).filter(|v| v.is_finite()).ok_or(NUM)
}
// to a whole number, but for a last bit that is none
fn whole(x: f64, up: bool) -> f64 {
    let near = x.round();
    if alike(x, near) { near } else if up { x.ceil() } else { x.floor() }
}

pub(crate) fn wild(p: &[char], s: &[char]) -> bool {
    let (mut i, mut j, mut star) = (0, 0, None);
    while j < s.len() {
        match p.get(i) {
            Some('*') => {
                star = Some((i, j));
                i += 1;
                continue;
            }
            Some('?') => {
                i += 1;
                j += 1;
                continue;
            }
            Some('~') if matches!(p.get(i + 1), Some('*' | '?' | '~')) && p[i + 1] == s[j] => {
                i += 2;
                j += 1;
                continue;
            }
            Some(c) if *c == s[j] && !(*c == '~' && matches!(p.get(i + 1), Some('*' | '?' | '~'))) => {
                i += 1;
                j += 1;
                continue;
            }
            _ => {}
        }
        let Some((at, from)) = star else { return false };
        star = Some((at, from + 1));
        i = at + 1;
        j = from + 1;
    }
    p[i..].iter().all(|c| *c == '*')
}
fn low(s: &str) -> Vec<char> {
    s.to_lowercase().chars().collect()
}

/// What SUMIF and its like look for: ">5", "R*", 12
enum Wants {
    Is(Value),
    Like(Vec<char>),
    Blank,
    // an empty cell or no words
    Bare,
    Not(Box<Wants>),
    By(Ordering, bool, f64),
}
impl Wants {
    fn of(e: &Eval, v: Value) -> Res<Wants> {
        let Value::Text(s) = &v else { return Ok(Wants::Is(if v == Value::Empty { Value::Number(0.0) } else { v })) };
        let (op, rest) = ["<=", ">=", "<>", "<", ">", "="].iter().find_map(|o| s.strip_prefix(o).map(|r| (*o, r))).unwrap_or(("", s));
        let number = match e.number_in(rest) {
            Ok(n) if !rest.trim().is_empty() => Some(n),
            // "1/2/2026", "5%": by the ways of the country it was written in
            Err(Stop::Dunno) if rest.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '$' | '.')) => return Err(Stop::Dunno),
            _ => None,
        };
        if let ("<" | ">" | "<=" | ">=", side) = (op, if op.starts_with('<') { Ordering::Less } else { Ordering::Greater }) {
            return number.map(|x| Wants::By(side, op.len() == 2, x)).ok_or(Stop::Dunno);
        }
        let is = match (number, rest) {
            (Some(x), _) => Wants::Is(Value::Number(x)),
            (_, "") => if op.is_empty() { Wants::Bare } else { Wants::Blank },
            (_, r) if r.eq_ignore_ascii_case("true") || r.eq_ignore_ascii_case("false") => Wants::Is(Value::Bool(r.len() == 4)),
            (_, r) if r.starts_with('#') => Wants::Is(error(&r.to_uppercase())),
            (_, r) => Wants::Like(low(r)),
        };
        Ok(if op == "<>" { Wants::Not(is.into()) } else { is })
    }
    fn met(&self, v: &Value) -> bool {
        match self {
            Wants::Is(Value::Number(n)) => match v {
                Value::Number(x) => alike(*x, *n),
                Value::Text(s) => s.trim().parse().is_ok_and(|x: f64| alike(x, *n)),
                _ => false,
            },
            Wants::Is(w) => v == w,
            Wants::Like(p) => matches!(v, Value::Text(s) if wild(p, &low(s))),
            Wants::Blank => *v == Value::Empty,
            Wants::Bare => matches!(v, Value::Empty) || matches!(v, Value::Text(s) if s.is_empty()),
            Wants::Not(w) => !w.met(v),
            Wants::By(side, same, n) => matches!(v, Value::Number(x) if if alike(*x, *n) { *same } else { x.partial_cmp(n) == Some(*side) }),
        }
    }
}

/// A list of values as a lookup goes through it
struct Row {
    from: Got,
    across: bool,
    long: u32,
}

impl Eval<'_> {
    pub(crate) fn call(&self, name: &str, args: &[Expr], lists: bool) -> Res<Got> {
        let lists = lists || self.whole;
        if within(PLAIN, name) {
            let all: Vec<&Expr> = args.iter().collect();
            return self.each(&all, lists, &|v| self.plain(name, v));
        }
        if within(LOOKS, name) {
            let [a] = args else { return Err(Stop::Dunno) };
            let look = |v: &Value| looked(name, v);
            if lists {
                let got = match self.eval(a, true) {
                    Err(Stop::Error(e)) => Got::One(error(e)),
                    g => g?,
                };
                let m = self.list(got)?;
                let cells = m.cells.iter().map(look).collect::<Res<Vec<_>>>()?;
                return Ok(if cells.len() == 1 { Got::One(cells[0].clone()) } else { Got::Many(Many { cells, ..m }) });
            }
            return look(&self.raw(a)?).map(Got::One);
        }
        if !within(LISTS, name) {
            return Err(Stop::Dunno);
        }
        self.listed(name, args, lists)
    }

    fn listed(&self, name: &str, args: &[Expr], lists: bool) -> Res<Got> {
        let num = |i: usize| self.one(&args[i]).and_then(|v| self.num(&v));
        let opt = |i: usize, or: f64| if args.len() > i { num(i) } else { Ok(or) };
        let has = |a: usize, b: usize| if (a..=b).contains(&args.len()) { Ok(()) } else { Err(Stop::Dunno) };
        let one = |v: Res<Value>| v.map(Got::One);
        match name {
            "IF" => {
                has(2, 3)?;
                let or = || if args.len() > 2 { self.eval(&args[2], lists) } else { Ok(Got::One(Value::Bool(false))) };
                if lists {
                    let m = self.eval(&args[0], true).and_then(|g| self.list(g))?;
                    if m.cells.len() > 1 {
                        // before 2019 only a formula over cells as one took it for each
                        if !self.whole {
                            return Err(Stop::Dunno);
                        }
                        let part = |g: Res<Got>| match g {
                            Err(Stop::Error(e)) => Ok(Many { rows: 1, cols: 1, cells: vec![error(e)] }),
                            g => self.list(g?),
                        };
                        let (a, b) = (part(self.eval(&args[1], true))?, part(or())?);
                        let pick = |c: &Value| match self.truth(c) {
                            Ok(yes) => Ok(Value::Bool(yes)),
                            Err(Stop::Error(e)) => Ok(error(e)),
                            Err(e) => Err(e),
                        };
                        let cells = m.cells.iter().enumerate().map(|(i, c)| {
                            let (r, k) = (i as u32 / m.cols, i as u32 % m.cols);
                            let at = |x: &Many| {
                                let (r, k) = (if x.rows == 1 { 0 } else { r }, if x.cols == 1 { 0 } else { k });
                                if r < x.rows && k < x.cols { x.cells[(r * x.cols + k) as usize].clone() } else { error("#N/A") }
                            };
                            Ok(match pick(c)? {
                                Value::Bool(true) => at(&a),
                                Value::Bool(false) => at(&b),
                                e => e,
                            })
                        }).collect::<Res<Vec<_>>>()?;
                        return Ok(Got::Many(Many { cells, ..m }));
                    }
                }
                let v = self.one(&args[0])?;
                let got = if self.truth(&v)? { self.eval(&args[1], lists) } else { or() }?;
                // an argument left out is 0
                Ok(if matches!(got, Got::One(Value::Empty)) { Got::One(Value::Number(0.0)) } else { got })
            }
            "IFS" => {
                if args.len() % 2 == 1 {
                    return Err(Stop::Dunno);
                }
                for p in args.chunks(2) {
                    if self.truth(&self.one(&p[0])?)? {
                        return self.eval(&p[1], lists);
                    }
                }
                Err(NA)
            }
            "IFERROR" | "IFNA" => {
                has(2, 2)?;
                match self.eval(&args[0], lists) {
                    Ok(Got::Many(_)) => Err(Stop::Dunno),
                    Ok(g) => match self.single(g)? {
                        Value::Error(e) if name == "IFERROR" || &*e == "#N/A" => self.eval(&args[1], lists),
                        Value::Error(e) => Err(known(&e)),
                        Value::Empty => one(n(0.0)),
                        v => Ok(Got::One(v)),
                    },
                    Err(Stop::Error(e)) if name == "IFERROR" || e == "#N/A" => self.eval(&args[1], lists),
                    Err(e) => Err(e),
                }
            }
            "SWITCH" => {
                has(3, 255)?;
                let v = self.one(&args[0])?;
                for p in args[1..].chunks(2) {
                    let [when, then] = p else { return self.eval(&p[0], lists) };
                    let w = self.one(when)?;
                    if std::mem::discriminant(&v) == std::mem::discriminant(&w) && order(&v, &w, true)?.is_eq() {
                        return self.eval(then, lists);
                    }
                }
                Err(NA)
            }
            "CHOOSE" => {
                let k = num(0)? as usize;
                if k == 0 || k >= args.len() { Err(VALUE) } else { self.eval(&args[k], lists) }
            }
            "AND" | "OR" | "XOR" => {
                let mut all = Vec::new();
                for a in args {
                    match self.eval(a, lists)? {
                        Got::One(v) => all.push(self.truth(&v)?),
                        g => {
                            for v in &self.list(g)?.cells {
                                match v {
                                    Value::Error(e) => return Err(known(e)),
                                    Value::Empty | Value::Text(_) => {}
                                    v => all.push(self.truth(v)?),
                                }
                            }
                        }
                    }
                }
                if all.is_empty() {
                    return Err(VALUE);
                }
                one(yes(match name {
                    "AND" => all.iter().all(|b| *b),
                    "OR" => all.iter().any(|b| *b),
                    _ => all.iter().filter(|b| **b).count() % 2 == 1,
                }))
            }
            "N" | "T" => {
                has(1, 1)?;
                if size(&self.eval(&args[0], true)?) != (1, 1) {
                    return Err(Stop::Dunno);
                }
                let v = self.one(&args[0])?;
                one(match (name, v) {
                    ("N", Value::Text(_) | Value::Empty) => n(0.0),
                    ("N", v) => self.num(&v).and_then(n),
                    (_, v @ Value::Text(_)) => Ok(v),
                    _ => t(""),
                })
            }
            "OFFSET" => {
                has(3, 5)?;
                let Got::Area(s, a) = self.eval(&args[0], false)? else { return Err(VALUE) };
                let long = |i: usize, or: u32| match args.get(i) {
                    None | Some(Expr::Nothing) => Ok(i64::from(or)),
                    Some(e) => self.one(e).and_then(|v| self.whole_number(&v)),
                };
                let (h, w) = (long(3, a.bottom - a.top + 1)?, long(4, a.right - a.left + 1)?);
                let (top, left) = (i64::from(a.top) + long(1, 0)?, i64::from(a.left) + long(2, 0)?);
                if h < 0 || w < 0 {
                    return Err(Stop::Dunno);
                }
                if h == 0 || w == 0 || top < 0 || left < 0 || top + h > i64::from(ROWS) || left + w > i64::from(COLUMNS) {
                    return Err(REF);
                }
                Ok(Got::Area(s, Area { top: top as u32, left: left as u32, bottom: (top + h - 1) as u32, right: (left + w - 1) as u32 }))
            }
            "INDIRECT" => {
                has(1, 1)?;
                let to = self.text(&self.one(&args[0])?)?;
                match crate::formula::read(&to, self.at.1, self.at.2) {
                    Some(e @ (Expr::Ref(_) | Expr::Name(_) | Expr::Table(..))) => self.eval(&e, false),
                    Some(Expr::Unknown) => Err(Stop::Dunno),
                    _ => Err(REF),
                }
            }
            "ISREF" => one(yes(matches!(args, [a] if matches!(self.eval(a, lists), Ok(Got::Area(..)))))),
            "ROW" | "COLUMN" => {
                let (r, c) = match args {
                    [] => (self.at.1, self.at.2),
                    [a] => match self.eval(a, lists)? {
                        Got::Area(_, a) if lists && name == "ROW" && a.top != a.bottom => {
                            if a.bottom - a.top > 100_000 {
                                return Err(Stop::Dunno);
                            }
                            let cells: Vec<Value> = (a.top..=a.bottom).map(|r| Value::Number(f64::from(r + 1))).collect();
                            return Ok(Got::Many(Many { rows: cells.len() as u32, cols: 1, cells }));
                        }
                        Got::Area(_, a) if lists && name == "COLUMN" && a.left != a.right => {
                            let cells: Vec<Value> = (a.left..=a.right).map(|c| Value::Number(f64::from(c + 1))).collect();
                            return Ok(Got::Many(Many { rows: 1, cols: cells.len() as u32, cells }));
                        }
                        Got::Area(_, a) => (a.top, a.left),
                        _ => return Err(VALUE),
                    },
                    _ => return Err(Stop::Dunno),
                };
                one(n(f64::from(if name == "ROW" { r } else { c }) + 1.0))
            }
            "ROWS" | "COLUMNS" => {
                has(1, 1)?;
                let (r, c) = size(&self.eval(&args[0], lists)?);
                one(n(f64::from(if name == "ROWS" { r } else { c })))
            }
            "CONCATENATE" => {
                let mut s = String::new();
                for a in args {
                    s += &self.text(&self.one(a)?)?;
                }
                one(t(s))
            }
            "CONCAT" | "TEXTJOIN" => {
                let skip = if name == "TEXTJOIN" { has(3, 255)?; 2 } else { 0 };
                let (with, bare) = if skip > 0 { (self.text(&self.one(&args[0])?)?, self.truth(&self.one(&args[1])?)?) } else { (String::new(), true) };
                let mut all = Vec::new();
                for a in &args[skip..] {
                    for v in &self.list(self.eval(a, lists)?)?.cells {
                        let s = self.text(v)?;
                        if !(bare && s.is_empty()) {
                            all.push(s);
                        }
                    }
                }
                one(t(all.join(&with)))
            }
            "VLOOKUP" | "HLOOKUP" => {
                has(3, 4)?;
                let v = self.one(&args[0])?;
                let g = self.eval(&args[1], lists)?;
                let (rows, cols) = size(&g);
                let down = name == "VLOOKUP";
                let k = num(2)?.trunc();
                let near = args.len() < 4 || self.truth(&self.one(&args[3])?)?;
                if k < 1.0 {
                    // #N/A where nothing is found either, #VALUE! else
                    return Err(Stop::Dunno);
                }
                if k > f64::from(if down { cols } else { rows }) {
                    return Err(REF);
                }
                let k = k as u32 - 1;
                let list = Row { from: g, across: !down, long: if down { rows } else { cols } };
                let i = if near { self.nearest(&list, &v)? } else { self.found(&list, &v, true, false)? }.ok_or(NA)?;
                self.part(&list.from, if down { (i, k) } else { (k, i) }).map(filled).map(Got::One)
            }
            "LOOKUP" => {
                has(2, 3)?;
                let v = self.one(&args[0])?;
                let g = self.eval(&args[1], true)?;
                let (rows, cols) = size(&g);
                let across = cols > rows;
                let list = Row { from: g, across, long: rows.max(cols) };
                let i = self.nearest(&list, &v)?.ok_or(NA)?;
                if args.len() < 3 {
                    return self.part(&list.from, if across { (rows - 1, i) } else { (i, cols - 1) }).map(filled).map(Got::One);
                }
                let out = self.eval(&args[2], true)?;
                let (r, c) = size(&out);
                if r > 1 && c > 1 {
                    return Err(NA);
                }
                self.part(&out, if c > r { (0, i) } else { (i, 0) }).map(filled).map(Got::One)
            }
            "MATCH" => {
                has(2, 3)?;
                let v = self.one(&args[0])?;
                let list = self.line(&args[1])?;
                let how = opt(2, 1.0)?;
                let i = if how == 0.0 {
                    self.found(&list, &v, true, false)?
                } else if how > 0.0 {
                    self.nearest(&list, &v)?
                } else {
                    // the last that is not smaller, in a list that falls
                    let mut last = None;
                    for i in 0..list.long {
                        let x = self.nth(&list, i)?;
                        if std::mem::discriminant(&x) == std::mem::discriminant(&v) {
                            if order(&x, &v, false)?.is_lt() {
                                break;
                            }
                            last = Some(i);
                        }
                    }
                    last
                };
                one(n(f64::from(i.ok_or(NA)? + 1)))
            }
            "XMATCH" | "XLOOKUP" => {
                let more = if name == "XMATCH" { has(2, 4)?; 2 } else { has(3, 6)?; 4 };
                let v = self.one(&args[0])?;
                let list = self.line(&args[1])?;
                let given = |i: usize, or: f64| if matches!(args.get(i), Some(Expr::Nothing)) { Ok(or) } else { opt(i, or) };
                let (how, back) = (given(more, 0.0)?, given(more + 1, 1.0)?);
                if back.abs() != 1.0 {
                    return Err(Stop::Dunno);
                }
                let mut i = self.found(&list, &v, how == 2.0, back < 0.0)?;
                if i.is_none() && how.abs() == 1.0 {
                    let want = if how > 0.0 { Ordering::Greater } else { Ordering::Less };
                    let mut best: Option<(u32, Value)> = None;
                    for i in 0..list.long {
                        let x = self.nth(&list, i)?;
                        if std::mem::discriminant(&x) == std::mem::discriminant(&v) && order(&x, &v, false)? == want {
                            let nearer = match &best {
                                None => true,
                                Some((_, b)) => order(&x, b, false)? == want.reverse(),
                            };
                            if nearer {
                                best = Some((i, x));
                            }
                        }
                    }
                    i = best.map(|b| b.0);
                }
                if name == "XMATCH" {
                    return one(n(f64::from(i.ok_or(NA)? + 1)));
                }
                let Some(i) = i else {
                    return if args.len() > 3 && !matches!(args[3], Expr::Nothing) { self.eval(&args[3], lists) } else { Err(NA) };
                };
                let out = self.eval(&args[2], lists)?;
                let (r, c) = size(&out);
                match (list.across, r, c) {
                    (true, 1, c) if c == list.long => self.part(&out, (0, i)).map(filled).map(Got::One),
                    (false, r, 1) if r == list.long => self.part(&out, (i, 0)).map(filled).map(Got::One),
                    (true, _, c) if c == list.long => Err(Stop::Dunno),
                    (false, r, _) if r == list.long => Err(Stop::Dunno),
                    _ => Err(VALUE),
                }
            }
            "INDEX" => {
                has(2, 3)?;
                let g = self.eval(&args[0], lists)?;
                let (rows, cols) = size(&g);
                let (mut r, mut c) = (num(1)?.trunc(), opt(2, 0.0)?.trunc());
                if args.len() == 2 && rows == 1 {
                    (r, c) = (1.0, r);
                } else if args.len() == 2 && cols > 1 && !lists {
                    return Err(REF);
                }
                if r < 0.0 || c < 0.0 {
                    return Err(VALUE);
                }
                if r > f64::from(rows) || c > f64::from(cols) {
                    return Err(REF);
                }
                let (r, c) = (r as u32, c as u32);
                match g {
                    Got::Area(s, a) => {
                        let (t, b) = if r == 0 { (a.top, a.bottom) } else { (a.top + r - 1, a.top + r - 1) };
                        let (l, e) = if c == 0 { (a.left, a.right) } else { (a.left + c - 1, a.left + c - 1) };
                        Ok(Got::Area(s, Area { top: t, left: l, bottom: b, right: e }))
                    }
                    g => self.part(&g, (r.max(1) - 1, c.max(1) - 1)).and_then(|v| if (r == 0 && rows > 1) || (c == 0 && cols > 1) { Err(Stop::Dunno) } else { Ok(Got::One(v)) }),
                }
            }
            "SUMPRODUCT" => {
                let all = args.iter().map(|a| self.eval(a, true).and_then(|g| self.list(g))).collect::<Res<Vec<_>>>()?;
                let first = all.first().ok_or(Stop::Dunno)?;
                if all.iter().any(|m| (m.rows, m.cols) != (first.rows, first.cols)) {
                    return Err(VALUE);
                }
                if first.cells.len() == 1 && all.iter().any(|m| !matches!(m.cells[0], Value::Number(_) | Value::Error(_))) {
                    return Err(Stop::Dunno);
                }
                let mut sum = 0.0;
                for i in 0..first.cells.len() {
                    let mut x = 1.0;
                    for m in &all {
                        x *= match &m.cells[i] {
                            Value::Number(n) => *n,
                            Value::Error(e) => return Err(known(e)),
                            _ => 0.0,
                        };
                    }
                    sum += x;
                }
                one(n(sum))
            }
            "SUMIF" | "AVERAGEIF" | "COUNTIF" => {
                has(2, if name == "COUNTIF" { 2 } else { 3 })?;
                let Got::Area(s, a) = self.eval(&args[0], false)? else { return Err(Stop::Dunno) };
                let of = if args.len() > 2 {
                    // as large as what is looked at, from its first cell
                    let Got::Area(s, b) = self.eval(&args[2], false)? else { return Err(Stop::Dunno) };
                    let (bottom, right) = (b.top + a.bottom - a.top, b.left + a.right - a.left);
                    if bottom >= ROWS || right >= COLUMNS {
                        return Err(Stop::Dunno);
                    }
                    (s, Area { top: b.top, left: b.left, bottom, right })
                } else {
                    (s, a)
                };
                one(self.by(name, of, &[((s, a), Wants::of(self, self.raw(&args[1])?)?)]))
            }
            "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" | "COUNTIFS" => {
                let from = usize::from(name != "COUNTIFS");
                if args.len() < from + 2 || (args.len() - from) % 2 == 1 {
                    return Err(Stop::Dunno);
                }
                let area = |e: &Expr| match self.eval(e, false)? {
                    Got::Area(s, a) => Ok((s, a)),
                    _ => Err(Stop::Dunno),
                };
                let of = area(&args[0])?;
                let mut wants = Vec::new();
                for p in args[from..].chunks(2) {
                    let a = area(&p[0])?;
                    if (a.1.bottom - a.1.top, a.1.right - a.1.left) != (of.1.bottom - of.1.top, of.1.right - of.1.left) {
                        return Err(VALUE);
                    }
                    wants.push((a, Wants::of(self, self.raw(&p[1])?)?));
                }
                one(self.by(name, of, &wants))
            }
            "COUNTBLANK" => {
                let Got::Area(s, a) = self.eval(args.first().ok_or(Stop::Dunno)?, false)? else { return Err(Stop::Dunno) };
                let full = self.cells(s, a)?.iter().filter(|(_, _, v)| **v != Value::Empty && !matches!(v, Value::Text(s) if s.is_empty())).count();
                one(n(f64::from(a.bottom - a.top + 1) * f64::from(a.right - a.left + 1) - full as f64))
            }
            "SUBTOTAL" => {
                has(2, 255)?;
                let which = num(0)?.trunc();
                let (which, all) = if which > 100.0 { (which - 100.0, false) } else { (which, true) };
                let name = *["AVERAGE", "COUNT", "COUNTA", "MAX", "MIN", "PRODUCT", "STDEV", "STDEVP", "SUM", "VAR", "VARP"].get((which - 1.0) as usize).filter(|_| which >= 1.0).ok_or(VALUE)?;
                let mut x = Vec::new();
                for a in &args[1..] {
                    let Got::Area(s, a) = self.eval(a, false)? else { return Err(VALUE) };
                    let sheet = &self.around.sheets[s];
                    // rows a filter hides are not counted, those hidden by hand are: in what is filtered
                    // all are the filter's, and elsewhere which it was isn't known
                    let filtered: Vec<_> = self.around.tables.iter().filter(|t| t.sheet == s).map(|t| t.filter).chain([sheet.filter]).flatten().filter(|f| f.1).collect();
                    if all && sheet.hidden.range(a.top..=a.bottom).any(|r| !filtered.iter().any(|(f, _)| f.top < *r && *r <= f.bottom)) {
                        return Err(Stop::Dunno);
                    }
                    for (r, c, v) in self.cells(s, a)? {
                        if sheet.hidden.contains(&r) || sheet.get(r, c).is_some_and(|x| x.formula != 0 && (self.says)(x.formula, "SUBTOTAL(")) {
                            continue;
                        }
                        match v {
                            Value::Error(e) if name != "COUNT" && name != "COUNTA" => return Err(known(e)),
                            v => x.push(v.clone()),
                        }
                    }
                }
                if name == "COUNTA" {
                    return one(n(x.iter().filter(|v| **v != Value::Empty).count() as f64));
                }
                one(sums(name, &x.iter().filter_map(|v| if let Value::Number(n) = v { Some(*n) } else { None }).collect::<Vec<_>>()))
            }
            "COUNT" | "COUNTA" => {
                let mut k = 0usize;
                for a in args {
                    let counts = |v: &Value, given: bool| match v {
                        Value::Empty => name == "COUNTA" && given,
                        Value::Number(_) => true,
                        Value::Bool(_) => given || name == "COUNTA",
                        Value::Text(s) => name == "COUNTA" || (given && self.number_in(s).is_ok()),
                        Value::Error(_) => name == "COUNTA",
                    };
                    k += match self.eval(a, lists) {
                        Err(Stop::Error(_)) => usize::from(name == "COUNTA"),
                        Err(e) => return Err(e),
                        Ok(Got::One(v)) => usize::from(counts(&v, true)),
                        Ok(Got::Area(s, a)) => self.cells(s, a)?.iter().filter(|(_, _, v)| counts(v, false)).count(),
                        Ok(Got::Many(m)) => m.cells.iter().filter(|v| counts(v, false)).count(),
                    };
                }
                one(n(k as f64))
            }
            "LARGE" | "SMALL" | "PERCENTILE" | "PERCENTILE.INC" | "QUARTILE" | "QUARTILE.INC" => {
                has(2, 2)?;
                let mut x = self.numbers(&args[..1], lists)?;
                let k = num(1)?;
                x.sort_by(f64::total_cmp);
                if x.is_empty() {
                    return Err(NUM);
                }
                if name == "LARGE" || name == "SMALL" {
                    let k = k.ceil();
                    if k < 1.0 || k > x.len() as f64 {
                        return Err(NUM);
                    }
                    return one(n(if name == "SMALL" { x[k as usize - 1] } else { x[x.len() - k as usize] }));
                }
                let p = if name.starts_with('Q') { k.trunc() / 4.0 } else { k };
                if !(0.0..=1.0).contains(&p) {
                    return Err(NUM);
                }
                let at = p * (x.len() - 1) as f64;
                let i = at.floor() as usize;
                one(n(x.get(i + 1).map_or(x[i], |next| x[i] + (at - i as f64) * (next - x[i]))))
            }
            "RANK" | "RANK.EQ" | "RANK.AVG" => {
                has(2, 3)?;
                let v = num(0)?;
                let up = opt(2, 0.0)? != 0.0;
                let x = self.numbers(&args[1..2], lists)?;
                let same = x.iter().filter(|a| **a == v).count();
                if same == 0 {
                    return Err(NA);
                }
                let before = x.iter().filter(|a| if up { **a < v } else { **a > v }).count();
                one(n(before as f64 + if name == "RANK.AVG" { (same as f64 + 1.0) / 2.0 } else { 1.0 }))
            }
            "CORREL" | "PEARSON" | "SLOPE" | "INTERCEPT" | "RSQ" => {
                has(2, 2)?;
                let (a, b) = (self.list(self.eval(&args[0], lists)?)?, self.list(self.eval(&args[1], lists)?)?);
                if a.cells.len() != b.cells.len() {
                    return Err(NA);
                }
                let mut p = Vec::new();
                for v in a.cells.iter().zip(&b.cells) {
                    match v {
                        (Value::Error(e), _) | (_, Value::Error(e)) => return Err(known(e)),
                        (Value::Number(y), Value::Number(x)) => p.push((*x, *y)),
                        _ => {}
                    }
                }
                let k = p.len() as f64;
                let (mx, my) = (p.iter().map(|p| p.0).sum::<f64>() / k, p.iter().map(|p| p.1).sum::<f64>() / k);
                let (sxx, syy, sxy) = p.iter().fold((0.0, 0.0, 0.0), |s, (x, y)| (s.0 + (x - mx).powi(2), s.1 + (y - my).powi(2), s.2 + (x - mx) * (y - my)));
                if p.is_empty() || sxx == 0.0 || (syy == 0.0 && matches!(name, "CORREL" | "PEARSON" | "RSQ")) {
                    return Err(DIV);
                }
                let r = sxy / (sxx * syy).sqrt();
                one(n(match name {
                    "SLOPE" => sxy / sxx,
                    "INTERCEPT" => my - sxy / sxx * mx,
                    "RSQ" => r * r,
                    _ => r,
                }))
            }
            "NPV" => {
                has(2, 255)?;
                let rate = num(0)?;
                if rate == -1.0 {
                    return Err(DIV);
                }
                one(n(self.numbers(&args[1..], lists)?.iter().enumerate().map(|(i, x)| x / (1.0 + rate).powi(i as i32 + 1)).sum()))
            }
            "IRR" => {
                has(1, 2)?;
                let x = self.numbers(&args[..1], lists)?;
                if !(x.iter().any(|v| *v > 0.0) && x.iter().any(|v| *v < 0.0)) {
                    return Err(NUM);
                }
                one(n(zero(opt(1, 0.1)?, &|r| x.iter().enumerate().fold((0.0, 0.0), |s, (i, v)| {
                    let i = i as f64;
                    (s.0 + v / (1.0 + r).powf(i), s.1 - i * v / (1.0 + r).powf(i + 1.0))
                }))?))
            }
            "XNPV" | "XIRR" => {
                let dated = usize::from(name == "XNPV");
                has(2 + dated, 3)?;
                let (x, days) = (self.numbers(&args[dated..=dated], lists)?, self.numbers(&args[dated + 1..dated + 2], lists)?);
                if x.len() != days.len() || x.is_empty() {
                    return Err(NUM);
                }
                let at = |r: f64| x.iter().zip(&days).fold((0.0, 0.0), |s, (v, d)| {
                    let t = (d.trunc() - days[0].trunc()) / 365.0;
                    (s.0 + v / (1.0 + r).powf(t), s.1 - t * v / (1.0 + r).powf(t + 1.0))
                });
                if name == "XNPV" {
                    return one(n(at(num(0)?).0));
                }
                if !(x.iter().any(|v| *v > 0.0) && x.iter().any(|v| *v < 0.0)) {
                    return Err(NUM);
                }
                one(n(zero(opt(2, 0.1)?, &at)?))
            }
            "NETWORKDAYS" | "WORKDAY" => {
                has(2, 3)?;
                let (from, to) = (num(0)?.floor() as i64, num(1)?.trunc() as i64);
                let off: Vec<i64> = if args.len() > 2 { self.numbers(&args[2..], lists)?.iter().map(|d| d.floor() as i64).collect() } else { Vec::new() };
                let works = |d: i64| self.weekday(d) < 5 && !off.contains(&d);
                if from.abs() > 3_000_000 || to.abs() > 3_000_000 {
                    return Err(NUM);
                }
                self.left.set(self.left.get().checked_sub(from.abs_diff(to) + 1).ok_or(Stop::Dunno)?);
                if name == "NETWORKDAYS" {
                    let k = (from.min(to)..=from.max(to)).filter(|d| works(*d)).count() as f64;
                    return one(n(if from > to { -k } else { k }));
                }
                let (mut d, mut left) = (from, to.abs());
                while left > 0 {
                    d += to.signum();
                    left -= i64::from(works(d));
                    if !(0..3_000_000).contains(&d) {
                        return Err(NUM);
                    }
                }
                one(n(d as f64))
            }
            "SUM" if args.len() == 1 => {
                let g = self.eval(&args[0], lists)?;
                if let Got::Area(s, a) = &g {
                    if a.left == a.right {
                        return one(n(self.running(*s, *a)?));
                    }
                }
                let mut x = Vec::new();
                self.numbers_of(g, false, &mut x)?;
                one(sums(name, &x))
            }
            // one value alone that is no number is an error to it
            "MODE" | "MODE.SNGL" if args.iter().any(|a| !matches!(self.eval(a, lists), Ok(Got::Many(_) | Got::One(Value::Number(_))) | Err(Stop::Needs(_))) && !matches!(self.eval(a, lists), Ok(Got::Area(_, a)) if (a.top, a.left) != (a.bottom, a.right))) => Err(Stop::Dunno),
            _ => one(sums(name, &self.numbers_a(args, lists, name == "AVERAGEA")?)),
        }
    }

    /// The numbers of these: of cells only what are numbers there, of what
    /// stands in the formula itself all that can be one
    fn numbers(&self, args: &[Expr], lists: bool) -> Res<Vec<f64>> {
        self.numbers_a(args, lists, false)
    }
    fn numbers_a(&self, args: &[Expr], lists: bool, all: bool) -> Res<Vec<f64>> {
        let mut out = Vec::new();
        for a in args {
            self.numbers_of(self.eval(a, lists)?, all, &mut out)?;
        }
        Ok(out)
    }
    fn numbers_of(&self, g: Got, all: bool, out: &mut Vec<f64>) -> Res<()> {
        let mut take = |v: &Value| {
            match v {
                Value::Number(n) => out.push(*n),
                Value::Error(e) => return Err(known(e)),
                Value::Bool(b) if all => out.push(f64::from(u8::from(*b))),
                Value::Text(_) if all => out.push(0.0),
                _ => {}
            }
            Ok(())
        };
        match g {
            Got::One(v) => take(&Value::Number(self.num(&v)?)),
            Got::Area(s, a) => {
                let mut cells = self.cells(s, a)?;
                if a.left != a.right {
                    cells.sort_by_key(|(r, c, _)| (*r, *c));
                }
                cells.iter().try_for_each(|(_, _, v)| take(v))
            }
            Got::Many(m) => m.cells.iter().try_for_each(&mut take),
        }
    }

    // a column added up; a column of running totals goes on from the one before
    fn running(&self, s: usize, a: Area) -> Res<f64> {
        let key = (self.file.is_some(), s, a.top, a.left);
        let before = self.sums.borrow().get(&key).copied().filter(|(bottom, _)| *bottom <= a.bottom);
        let (from, mut sum) = before.map_or((a.top, 0.0), |(b, x)| (b + 1, x));
        if from <= a.bottom {
            for (_, _, v) in self.cells(s, Area { top: from, ..a })? {
                match v {
                    Value::Number(n) => sum += n,
                    Value::Error(e) => return Err(known(e)),
                    _ => {}
                }
            }
        }
        self.sums.borrow_mut().insert(key, (a.bottom, sum));
        Ok(sum)
    }

    // SUMIF and all of its kind: the cells of `of` whose neighbours are as wanted
    fn by(&self, name: &str, (s, of): (usize, Area), wants: &[((usize, Area), Wants)]) -> Res<Value> {
        // a cell not there is empty: beyond the last of all there is nothing but such
        let end = |s: usize, a: Area| {
            let c = &self.around.sheets[s].columns;
            let last = c.iter().take(a.right as usize + 1).skip(a.left as usize).filter_map(|c| c.rows.last()).max();
            last.map_or(0, |l| (l + 1).saturating_sub(a.top)).min(a.bottom - a.top + 1)
        };
        let rows = wants.iter().map(|((s, a), _)| end(*s, *a)).max().unwrap_or(0).max(end(s, of));
        let cols = of.right - of.left + 1;
        let whole = u64::from(rows) * u64::from(cols);
        self.left.set(self.left.get().checked_sub(whole * wants.len() as u64).ok_or(Stop::Dunno)?);
        if whole > 4_000_000 {
            return Err(Stop::Dunno);
        }
        let mut met = vec![true; whole as usize];
        let mut beyond = true;
        for ((s, a), w) in wants {
            if rows == 0 {
                beyond = beyond && w.met(&Value::Empty);
                continue;
            }
            let cut = Area { bottom: a.top + rows - 1, ..*a };
            let bare = w.met(&Value::Empty);
            let mut here = vec![bare; whole as usize];
            for (r, c, v) in self.cells(*s, cut)? {
                here[((r - a.top) * cols + c - a.left) as usize] = w.met(v);
            }
            met.iter_mut().zip(here).for_each(|(m, h)| *m = *m && h);
            beyond = beyond && bare;
        }
        if name.starts_with("COUNT") {
            let more = if beyond { (f64::from(of.bottom - of.top + 1) - f64::from(rows)) * f64::from(cols) } else { 0.0 };
            return n(met.iter().filter(|m| **m).count() as f64 + more);
        }
        let mut x = Vec::new();
        if rows > 0 {
            for (r, c, v) in self.cells(s, Area { bottom: of.top + rows - 1, ..of })? {
                if met[((r - of.top) * cols + c - of.left) as usize] {
                    match v {
                        Value::Number(n) => x.push(*n),
                        Value::Error(e) => return Err(known(e)),
                        _ => {}
                    }
                }
            }
        }
        sums(name.trim_end_matches("IFS").trim_end_matches("IF"), &x)
    }

    fn line(&self, e: &Expr) -> Res<Row> {
        let from = self.eval(e, true)?;
        let (r, c) = size(&from);
        if r > 1 && c > 1 {
            return Err(NA);
        }
        Ok(Row { from, across: c > 1, long: r.max(c) })
    }
    fn part(&self, g: &Got, (r, c): (u32, u32)) -> Res<Value> {
        let (rows, cols) = size(g);
        if r >= rows || c >= cols {
            return Err(NA);
        }
        match g {
            Got::One(v) => Ok(v.clone()),
            Got::Many(m) => Ok(m.cells[(r * cols + c) as usize].clone()),
            Got::Area(s, a) => self.cell(*s, a.top + r, a.left + c),
        }
    }
    fn nth(&self, l: &Row, i: u32) -> Res<Value> {
        self.part(&l.from, if l.across { (0, i) } else { (i, 0) })
    }

    // the first, or the last, that is it
    fn found(&self, l: &Row, v: &Value, stars: bool, last: bool) -> Res<Option<u32>> {
        let like = match v {
            Value::Text(s) if stars && s.contains(['*', '?', '~']) => Some(low(s)),
            _ => None,
        };
        let v = &if *v == Value::Empty { Value::Number(0.0) } else { v.clone() };
        let is = |x: &Value| match (&like, x, v) {
            (Some(p), Value::Text(s), _) => wild(p, &low(s)),
            (_, Value::Number(a), Value::Number(b)) => a == b,
            (_, Value::Text(a), Value::Text(b)) => a == b || a.to_lowercase() == b.to_lowercase(),
            (_, Value::Bool(a), Value::Bool(b)) => a == b,
            _ => false,
        };
        // of an area only the cells there are
        if let Got::Area(s, a) = &l.from {
            let line = if l.across { Area { bottom: a.top, ..*a } } else { Area { right: a.left, ..*a } };
            let mut all = self.cells(*s, line)?.into_iter().filter(|(_, _, x)| is(x)).map(|(r, c, _)| if l.across { c - a.left } else { r - a.top });
            return Ok(if last { all.next_back() } else { all.next() });
        }
        for i in 0..l.long {
            let i = if last { l.long - 1 - i } else { i };
            if is(&self.nth(l, i)?) {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }
    // the last that is not larger, in a list that rises: by halves, as Excel looks
    fn nearest(&self, l: &Row, v: &Value) -> Res<Option<u32>> {
        let v = &if *v == Value::Empty { Value::Number(0.0) } else { v.clone() };
        let like = |x: &Value| std::mem::discriminant(x) == std::mem::discriminant(v);
        let list: Vec<(u32, Value)> = if let Got::Area(s, a) = &l.from {
            let line = if l.across { Area { bottom: a.top, ..*a } } else { Area { right: a.left, ..*a } };
            self.cells(*s, line)?.into_iter().filter(|(_, _, x)| like(x)).map(|(r, c, x)| (if l.across { c - a.left } else { r - a.top }, x.clone())).collect()
        } else {
            (0..l.long).map(|i| self.nth(l, i).map(|x| (i, x))).collect::<Res<Vec<_>>>()?.into_iter().filter(|(_, x)| like(x)).collect()
        };
        // one that doesn't rise is found in by Excel's own steps, which aren't known here
        for w in list.windows(2) {
            if order(&w[0].1, &w[1].1, false)?.is_gt() {
                return Err(Stop::Dunno);
            }
        }
        let mut last = None;
        for (i, x) in &list {
            if order(x, v, false)?.is_gt() {
                break;
            }
            last = Some(*i);
        }
        Ok(last)
    }

    /// Monday is 0
    fn weekday(&self, d: i64) -> i64 {
        (d + if self.from_1904 { 1462 } else { 0 } + 5).rem_euclid(7)
    }
    // year, month and day of a day's number, and the seconds of its hour
    fn moment(&self, v: &Value) -> Res<((i64, i64, i64), i64)> {
        let x = self.num(v)?;
        if !(0.0..2_958_466.0).contains(&x) {
            return Err(NUM);
        }
        let (mut d, mut s) = (x.floor() as i64, ((x - x.floor()) * 86_400.0).round() as i64);
        if s == 86_400 {
            (d, s) = (d + 1, 0);
        }
        // Excel's day 0
        let day = if d == 0 && !self.from_1904 { (1900, 1, 0) } else { typed::unserial(d, self.from_1904).ok_or(NUM)? };
        Ok((day, s))
    }
    fn day(&self, v: &Value) -> Res<(i64, i64, i64)> {
        let x = self.num(v)?;
        Ok(self.moment(&Value::Number(x.floor()))?.0)
    }
    // months and days past their end go on into the next
    fn serial(&self, y: i64, m: i64, d: i64) -> Res<f64> {
        let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
        let x = typed::serial(y, m, 1, self.from_1904).ok_or(NUM)? + d - 1;
        if (0..2_958_466).contains(&x) { Ok(x as f64) } else { Err(NUM) }
    }

    fn plain(&self, name: &str, a: &[Value]) -> Res<Value> {
        let has = |x: usize, y: usize| if (x..=y).contains(&a.len()) { Ok(()) } else { Err(Stop::Dunno) };
        let num = |i: usize| self.num(a.get(i).ok_or(Stop::Dunno)?);
        let opt = |i: usize, or: f64| a.get(i).map_or(Ok(or), |v| self.num(v));
        let int = |i: usize| self.whole_number(a.get(i).ok_or(Stop::Dunno)?);
        let text = |i: usize| self.text(a.get(i).ok_or(Stop::Dunno)?);
        let day = |i: usize| self.day(a.get(i).ok_or(Stop::Dunno)?);
        let most = match name {
            "PI" | "RAND" | "TRUE" | "FALSE" | "TODAY" | "NOW" | "NA" => 0,
            "LOG" | "TRUNC" | "LEFT" | "RIGHT" | "WEEKDAY" | "WEEKNUM" | "POWER" | "MOD" | "QUOTIENT" | "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "MROUND" | "CEILING" | "FLOOR" | "ATAN2" | "COMBIN" | "PERMUT" | "RANDBETWEEN" | "REPT" | "EXACT" | "TEXT" | "EDATE" | "EOMONTH" | "DAYS" | "EFFECT" | "NOMINAL" => 2,
            "MID" | "FIND" | "SEARCH" | "DATE" | "TIME" | "DAYS360" | "DATEDIF" | "YEARFRAC" | "SLN" => 3,
            "SUBSTITUTE" | "REPLACE" | "SYD" => 4,
            "PMT" | "PV" | "FV" | "NPER" | "DB" | "DDB" | "ADDRESS" => 5,
            "RATE" | "IPMT" | "PPMT" => 6,
            _ => 1,
        };
        has(usize::from(most > 0), most)?;
        match name {
            "ABS" => n(num(0)?.abs()),
            "SIGN" => n(num(0)?.partial_cmp(&0.0).map_or(0.0, |o| f64::from(o as i8))),
            "SQRT" => n(Some(num(0)?).filter(|x| *x >= 0.0).ok_or(NUM)?.sqrt()),
            "EXP" => n(num(0)?.exp()),
            "LN" | "LOG10" => {
                let x = Some(num(0)?).filter(|x| *x > 0.0).ok_or(NUM)?;
                n(if name == "LN" { x.ln() } else { x.log10() })
            }
            "LOG" => {
                let (x, b) = (num(0)?, opt(1, 10.0)?);
                if x <= 0.0 || b <= 0.0 {
                    return Err(NUM);
                }
                if b == 1.0 { Err(DIV) } else { n(if b == 10.0 { x.log10() } else { x.ln() / b.ln() }) }
            }
            "POWER" => power(num(0)?, num(1)?).and_then(n),
            "MOD" => {
                let (x, y) = (num(0)?, num(1)?);
                if y == 0.0 {
                    return Err(DIV);
                }
                if (x / y).abs() > 1e12 {
                    return Err(Stop::Dunno);
                }
                n(x - y * whole(x / y, false))
            }
            "QUOTIENT" => if num(1)? == 0.0 { Err(DIV) } else { n((num(0)? / num(1)?).trunc()) },
            "INT" => n(whole(num(0)?, false)),
            "TRUNC" => n(rounded(num(0)?, opt(1, 0.0)? as i64, Way::Down)?),
            "ROUND" => n(rounded(num(0)?, int(1)?, Way::Near)?),
            "ROUNDUP" => n(rounded(num(0)?, int(1)?, Way::Up)?),
            "ROUNDDOWN" => n(rounded(num(0)?, int(1)?, Way::Down)?),
            "MROUND" => {
                let (x, m) = (num(0)?, num(1)?);
                if m == 0.0 || x == 0.0 {
                    return n(0.0);
                }
                if x * m < 0.0 { Err(NUM) } else { n(rounded(x / m, 0, Way::Near)? * m) }
            }
            "CEILING" | "FLOOR" => {
                let (x, m) = (num(0)?, num(1)?);
                if x == 0.0 || (m == 0.0 && name == "CEILING") {
                    return n(0.0);
                }
                if m == 0.0 {
                    return Err(DIV);
                }
                if x > 0.0 && m < 0.0 {
                    return Err(NUM);
                }
                // both below nothing: away from it, or towards it
                n(whole(x / m, name == "CEILING") * m)
            }
            "EVEN" | "ODD" => {
                let (x, odd) = (num(0)?, f64::from(u8::from(name == "ODD")));
                let up = (whole((x.abs() - odd) / 2.0, true) * 2.0 + odd).max(odd);
                n(if x < 0.0 { -up } else { up })
            }
            "PI" => n(std::f64::consts::PI),
            "SIN" => n(num(0)?.sin()),
            "COS" => n(num(0)?.cos()),
            "TAN" => n(num(0)?.tan()),
            "ASIN" => n(num(0)?.asin()),
            "ACOS" => n(num(0)?.acos()),
            "ATAN" => n(num(0)?.atan()),
            "ATAN2" => if num(0)? == 0.0 && num(1)? == 0.0 { Err(DIV) } else { n(num(1)?.atan2(num(0)?)) },
            "SINH" => n(num(0)?.sinh()),
            "COSH" => n(num(0)?.cosh()),
            "TANH" => n(num(0)?.tanh()),
            "DEGREES" => n(num(0)?.to_degrees()),
            "RADIANS" => n(num(0)?.to_radians()),
            "FACT" => {
                let k = int(0)?;
                if !(0..=170).contains(&k) { Err(NUM) } else { n((1..=k).map(|i| i as f64).product()) }
            }
            "COMBIN" | "PERMUT" => {
                let (k, m) = (int(0)?, int(1)?);
                if k < 0 || m < 0 || k < m || m > 100_000 {
                    return Err(NUM);
                }
                let x = (0..m).fold(1.0, |x, i| x * (k - i) as f64 / if name == "COMBIN" { (i + 1) as f64 } else { 1.0 });
                n(if x < 1e15 { x.round() } else { x })
            }
            "RAND" => n(self.chance()),
            "RANDBETWEEN" => {
                let (x, y) = (num(0)?.ceil(), num(1)?.floor());
                if x > y { Err(NUM) } else { n(x + (self.chance() * (y - x + 1.0)).floor()) }
            }
            "NOT" => yes(!self.truth(&a[0])?),
            "TRUE" | "FALSE" => yes(name == "TRUE"),
            "NA" => Err(NA),
            "ISEVEN" | "ISODD" => {
                let (Value::Number(_) | Value::Empty) = a[0] else { return Err(Stop::Dunno) };
                yes((int(0)? % 2 == 0) == (name == "ISEVEN"))
            }
            "LEN" | "LEFT" | "RIGHT" | "MID" | "REPLACE" => {
                let s: Vec<u16> = text(0)?.encode_utf16().collect();
                // half of a letter is none
                let cut = |s: &[u16]| String::from_utf16(s).map_err(|_| Stop::Dunno);
                let count = |i: usize, or: f64| opt(i, or).map(|k| k.trunc().clamp(-1.0, 1e9)).and_then(|k| usize::try_from(k as i64).map_err(|_| VALUE));
                match name {
                    "LEN" => n(s.len() as f64),
                    "LEFT" => t(cut(&s[..count(1, 1.0)?.min(s.len())])?),
                    "RIGHT" => t(cut(&s[s.len() - count(1, 1.0)?.min(s.len())..])?),
                    _ => {
                        has(3, 4)?;
                        let from = count(1, 0.0)?.checked_sub(1).ok_or(VALUE)?.min(s.len());
                        let to = (from + count(2, 0.0)?).min(s.len());
                        if name == "MID" { t(cut(&s[from..to])?) } else { t(cut(&s[..from])? + &text(3)? + &cut(&s[to..])?) }
                    }
                }
            }
            "UPPER" => t(text(0)?.to_uppercase()),
            "LOWER" => t(text(0)?.to_lowercase()),
            "PROPER" => {
                let mut inside = false;
                t(text(0)?.chars().flat_map(|c| {
                    let s: String = if inside { c.to_lowercase().collect() } else { c.to_uppercase().collect() };
                    inside = c.is_alphabetic();
                    s.chars().collect::<Vec<_>>()
                }).collect::<String>())
            }
            "TRIM" => t(text(0)?.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")),
            "CLEAN" => t(text(0)?.chars().filter(|c| *c >= ' ').collect::<String>()),
            "SUBSTITUTE" => {
                has(3, 4)?;
                let (s, old, new) = (text(0)?, text(1)?, text(2)?);
                if old.is_empty() {
                    return t(s);
                }
                if a.len() < 4 {
                    return t(s.replace(&old, &new));
                }
                let k = usize::try_from(int(3)?).ok().and_then(|k| k.checked_sub(1)).ok_or(VALUE)?;
                match s.match_indices(&old).nth(k).map(|(i, _)| i) {
                    Some(i) => t(format!("{}{new}{}", &s[..i], &s[i + old.len()..])),
                    None => t(s),
                }
            }
            "FIND" | "SEARCH" => {
                has(2, 3)?;
                let (what, s) = (text(0)?, text(1)?);
                let from = usize::try_from(opt(2, 1.0)? as i64 - 1).map_err(|_| VALUE)?;
                if name == "SEARCH" && what.contains(['*', '?', '~']) {
                    return Err(Stop::Dunno);
                }
                let (what, s) = if name == "SEARCH" { (what.to_lowercase(), s.to_lowercase()) } else { (what, s) };
                let (what, s): (Vec<u16>, Vec<u16>) = (what.encode_utf16().collect(), s.encode_utf16().collect());
                if from > s.len() {
                    return Err(VALUE);
                }
                let i = if what.is_empty() { Some(0) } else { s[from..].windows(what.len()).position(|w| w == what) };
                n((i.ok_or(VALUE)? + from + 1) as f64)
            }
            "REPT" => {
                let (s, k) = (text(0)?, int(1)?);
                if k < 0 || s.len() as f64 * k as f64 > 131_068.0 { Err(VALUE) } else { t(s.repeat(k as usize)) }
            }
            "EXACT" => yes(text(0)? == text(1)?),
            "CHAR" | "UNICHAR" => {
                let k = int(0)?;
                // past 127 CHAR goes by the machine's own letters
                match (name, k) {
                    ("CHAR", 1..=127) | ("UNICHAR", 1..=0x10_FFFF) => t(u32::try_from(k).ok().and_then(char::from_u32).ok_or(VALUE)?.to_string()),
                    ("CHAR", 128..=255) => Err(Stop::Dunno),
                    _ => Err(VALUE),
                }
            }
            "CODE" | "UNICODE" => {
                let c = text(0)?.chars().next().ok_or(VALUE)? as u32;
                if name == "CODE" && c > 127 { Err(Stop::Dunno) } else { n(f64::from(c)) }
            }
            "VALUE" => match &a[0] {
                Value::Bool(_) => Err(VALUE),
                Value::Text(s) if s.trim().is_empty() => Err(VALUE),
                v => self.num(v).and_then(n),
            },
            "TEXT" => {
                has(2, 2)?;
                match &a[0] {
                    v @ (Value::Text(_) | Value::Bool(_)) => t(self.text(v)?),
                    v => t(written::by(self.num(v)?, &text(1)?, self.from_1904).ok_or(Stop::Dunno)?),
                }
            }
            "DATE" => {
                let (y, m, d) = (int(0)?, int(1)?, int(2)?);
                if !(0..=9999).contains(&y) || m.abs() > 100_000 || d.abs() > 4_000_000 || self.from_1904 && y < 1904 {
                    return Err(if !(0..=9999).contains(&y) { NUM } else { Stop::Dunno });
                }
                n(self.serial(if y < 1900 { y + 1900 } else { y }, m, d)?)
            }
            "YEAR" => n(day(0)?.0 as f64),
            "MONTH" => n(day(0)?.1 as f64),
            "DAY" => n(day(0)?.2 as f64),
            "HOUR" | "MINUTE" | "SECOND" => {
                let s = self.moment(&a[0])?.1;
                n(match name {
                    "HOUR" => s / 3600,
                    "MINUTE" => s / 60 % 60,
                    _ => s % 60,
                } as f64)
            }
            "TIME" => {
                let s = int(0)? * 3600 + int(1)? * 60 + int(2)?;
                if s < 0 { Err(NUM) } else { n((s % 86_400) as f64 / 86_400.0) }
            }
            "TODAY" => n(self.today().floor()),
            "NOW" => n(self.today()),
            "WEEKDAY" => {
                let d = self.weekday(num(0)?.floor() as i64);
                match opt(1, 1.0)? as i64 {
                    1 | 17 => n(((d + 1) % 7 + 1) as f64),
                    2 | 11 => n((d + 1) as f64),
                    3 => n(d as f64),
                    k @ 12..=16 => n(((d - (k - 11)).rem_euclid(7) + 1) as f64),
                    _ => Err(NUM),
                }
            }
            "WEEKNUM" | "ISOWEEKNUM" => {
                let d = num(0)?.floor();
                let (y, _, _) = day(0)?;
                let kind = if name == "ISOWEEKNUM" { 21 } else { opt(1, 1.0)? as i64 };
                if kind == 21 {
                    // the week of its Thursday
                    let thursday = d as i64 - self.weekday(d as i64) + 3;
                    let (y, _, _) = typed::unserial(thursday, self.from_1904).ok_or(Stop::Dunno)?;
                    return n(((thursday - self.serial(y, 1, 1)? as i64) / 7 + 1) as f64);
                }
                let first = self.serial(y, 1, 1)? as i64;
                let shift = match kind {
                    1 | 17 => (self.weekday(first) + 1) % 7,
                    2 | 11 => self.weekday(first),
                    _ => return Err(Stop::Dunno),
                };
                n(((d as i64 - first + shift) / 7 + 1) as f64)
            }
            "EDATE" | "EOMONTH" => {
                let ((y, m, d), by) = (day(0)?, num(1)?.trunc() as i64);
                if by.abs() > 100_000 {
                    return Err(NUM);
                }
                let last = self.serial(y, m + by + 1, 1)? - 1.0;
                if name == "EOMONTH" { n(last) } else { n(last.min(self.serial(y, m + by, d)?)) }
            }
            "DAYS" => n(num(0)?.floor() - num(1)?.floor()),
            "DAYS360" | "YEARFRAC" => {
                let k = opt(2, 0.0)? as i64;
                has(2, 3)?;
                let (mut from, mut to) = (num(0)?.floor(), num(1)?.floor());
                if name == "YEARFRAC" {
                    if from > to {
                        (from, to) = (to, from);
                    }
                    match k {
                        2 => return n((to - from) / 360.0),
                        3 => return n((to - from) / 365.0),
                        0 | 4 => {}
                        1 => return Err(Stop::Dunno),
                        _ => return Err(NUM),
                    }
                }
                let ((y, m, mut d), (y2, m2, mut d2)) = (self.day(&Value::Number(from))?, self.day(&Value::Number(to))?);
                let last = |y: i64, m: i64| self.serial(y, m + 1, 1).and_then(|x| self.day(&Value::Number(x - 1.0))).map(|x| x.2);
                if k != 0 {
                    (d, d2) = (d.min(30), d2.min(30));
                } else if m == 2 && d == last(y, 2)? {
                    // the end of February goes by rules that differ between the two
                    return Err(Stop::Dunno);
                } else {
                    d = d.min(30);
                    if d2 == 31 && d == 30 {
                        d2 = 30;
                    } else if d2 == 31 && name == "DAYS360" {
                        return n(((y2 - y) * 360 + (m2 + 1 - m) * 30 + 1 - d) as f64);
                    }
                }
                let days = ((y2 - y) * 360 + (m2 - m) * 30 + d2 - d) as f64;
                n(if name == "DAYS360" { days } else { days / 360.0 })
            }
            "DATEDIF" => {
                has(3, 3)?;
                if num(0)?.floor() > num(1)?.floor() {
                    return Err(NUM);
                }
                let ((y, m, d), (y2, m2, d2)) = (day(0)?, day(1)?);
                let months = (y2 - y) * 12 + m2 - m - i64::from(d2 < d);
                match text(2)?.to_uppercase().as_str() {
                    "Y" => n((months / 12) as f64),
                    "M" => n(months as f64),
                    "YM" => n((months % 12) as f64),
                    "D" => n(num(1)?.floor() - num(0)?.floor()),
                    "MD" | "YD" => Err(Stop::Dunno),
                    _ => Err(NUM),
                }
            }
            "DATEVALUE" => {
                let s = text(0)?;
                let p: Vec<i64> = s.trim().split('-').filter_map(|p| p.parse().ok()).collect();
                match p[..] {
                    [y @ 1900..=9999, m @ 1..=12, d @ 1..=31] => n(typed::serial(y, m, d, self.from_1904).ok_or(VALUE)? as f64),
                    _ => Err(Stop::Dunno),
                }
            }
            "PMT" | "PV" | "FV" | "NPER" => {
                has(3, 5)?;
                let (x, y, z, w, late) = (num(0)?, num(1)?, num(2)?, opt(3, 0.0)?, opt(4, 0.0)?);
                let late = if late == 0.0 { 1.0 } else { 1.0 + x };
                if x == 0.0 {
                    return match name {
                        "PMT" => if y == 0.0 { Err(NUM) } else { n(-(z + w) / y) },
                        "NPER" => if y == 0.0 { Err(NUM) } else { n(-(z + w) / y) },
                        _ => n(-(w + z * y)),
                    };
                }
                let grown = (1.0 + x).powf(y);
                match name {
                    "PMT" => if y == 0.0 { Err(NUM) } else { n(-(z * grown + w) * x / ((grown - 1.0) * late)) },
                    "PV" => n(-(w + z * late * (grown - 1.0) / x) / grown),
                    "FV" => n(-(w * grown + z * late * (grown - 1.0) / x)),
                    _ => {
                        let p = y * late / x;
                        n(((p - w) / (p + z)).ln() / (1.0 + x).ln())
                    }
                }
            }
            "RATE" => {
                has(3, 6)?;
                let (k, p, v, f, late) = (num(0)?, num(1)?, num(2)?, opt(3, 0.0)?, opt(4, 0.0)?);
                let late = f64::from(u8::from(late != 0.0));
                let at = |r: f64| if r.abs() < 1e-11 { v + p * k + f } else { let g = (1.0 + r).powf(k); v * g + p * (1.0 + r * late) * (g - 1.0) / r + f };
                n(zero(opt(5, 0.1)?, &|r| (at(r), (at(r + 1e-7) - at(r - 1e-7)) / 2e-7))?)
            }
            "IPMT" | "PPMT" => {
                has(4, 6)?;
                let (r, per, k, v, f, late) = (num(0)?, num(1)?, num(2)?, num(3)?, opt(4, 0.0)?, opt(5, 0.0)?);
                if per < 1.0 || per >= k + 1.0 {
                    return Err(NUM);
                }
                let of = |x: f64| Value::Number(x);
                let pay = self.plain("PMT", &[of(r), of(k), of(v), of(f), of(late)]).and_then(|v| self.num(&v))?;
                let left = self.plain("FV", &[of(r), of(per - 1.0), of(pay), of(v), of(late)]).and_then(|v| self.num(&v))?;
                let interest = if late != 0.0 { if per == 1.0 { 0.0 } else { (left - pay) * r } } else { left * r };
                n(if name == "IPMT" { interest } else { pay - interest })
            }
            "SLN" => if num(2)? == 0.0 { Err(DIV) } else { n((num(0)? - num(1)?) / num(2)?) },
            "SYD" => {
                has(4, 4)?;
                let (life, per) = (num(2)?, num(3)?);
                if life <= 0.0 || per < 1.0 || per > life { Err(NUM) } else { n((num(0)? - num(1)?) * (life - per + 1.0) * 2.0 / (life * (life + 1.0))) }
            }
            "DDB" | "DB" => {
                has(4, 5)?;
                let (cost, left, life, per) = (num(0)?, num(1)?, num(2)?, num(3)?);
                if cost < 0.0 || left < 0.0 || life <= 0.0 || per < 1.0 || per > life + 1.0 || per.fract() != 0.0 || life > 10_000.0 {
                    return Err(if per.fract() == 0.0 { NUM } else { Stop::Dunno });
                }
                let mut worth = cost;
                if name == "DDB" {
                    if per > life {
                        return Err(NUM);
                    }
                    let by = (opt(4, 2.0)? / life).min(1.0);
                    let mut gone = 0.0;
                    for _ in 0..per as i64 {
                        gone = (worth * by).min((worth - left).max(0.0));
                        worth -= gone;
                    }
                    return n(gone);
                }
                let first = opt(4, 12.0)?;
                if cost == 0.0 || (per > life && first == 12.0) {
                    return if cost == 0.0 { n(0.0) } else { Err(NUM) };
                }
                let rate = rounded(1.0 - (left / cost).powf(1.0 / life), 3, Way::Near)?;
                let mut gone = 0.0;
                for i in 1..=per as i64 {
                    gone = if i == 1 { cost * rate * first / 12.0 } else if i as f64 > life { worth * rate * (12.0 - first) / 12.0 } else { worth * rate };
                    worth -= gone;
                }
                n(gone)
            }
            "EFFECT" | "NOMINAL" => {
                let (r, k) = (num(0)?, num(1)?.trunc());
                if r <= 0.0 || k < 1.0 {
                    return Err(NUM);
                }
                n(if name == "EFFECT" { (1.0 + r / k).powf(k) - 1.0 } else { ((1.0 + r).powf(1.0 / k) - 1.0) * k })
            }
            "ADDRESS" => {
                has(2, 3)?;
                let (r, c, k) = (int(0)?, int(1)?, opt(2, 1.0)? as i64);
                if r < 1 || r > i64::from(ROWS) || c < 1 || c > i64::from(COLUMNS) || !(1..=4).contains(&k) {
                    return Err(VALUE);
                }
                t(format!("{}{}{}{r}", if k == 1 || k == 3 { "$" } else { "" }, letters(c as u32 - 1), if k <= 2 { "$" } else { "" }))
            }
            _ => Err(Stop::Dunno),
        }
    }
    fn today(&self) -> f64 {
        self.now - if self.from_1904 { 1462.0 } else { 0.0 }
    }
    fn chance(&self) -> f64 {
        let s = self.seed.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
        self.seed.set(s);
        let s = (s ^ (s >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let s = (s ^ (s >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((s ^ (s >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

// an empty cell that is looked up is 0
fn filled(v: Value) -> Value {
    if v == Value::Empty { Value::Number(0.0) } else { v }
}
fn size(g: &Got) -> (u32, u32) {
    match g {
        Got::One(_) => (1, 1),
        Got::Many(m) => (m.rows, m.cols),
        Got::Area(_, a) => (a.bottom - a.top + 1, a.right - a.left + 1),
    }
}

fn looked(name: &str, v: &Value) -> Res<Value> {
    let na = matches!(v, Value::Error(e) if &**e == "#N/A");
    let bad = matches!(v, Value::Error(_));
    if name == "TYPE" {
        return n(match v {
            Value::Number(_) | Value::Empty => 1.0,
            Value::Text(_) => 2.0,
            Value::Bool(_) => 4.0,
            Value::Error(_) => 16.0,
        });
    }
    if name == "ERROR.TYPE" {
        let Value::Error(e) = v else { return Err(NA) };
        return n(crate::formula::ERRORS[..7].iter().position(|k| *k == &**e).ok_or(Stop::Dunno)? as f64 + 1.0);
    }
    yes(match name {
        "ISBLANK" => *v == Value::Empty,
        "ISERROR" => bad,
        "ISERR" => bad && !na,
        "ISNA" => na,
        "ISNUMBER" => matches!(v, Value::Number(_)),
        "ISTEXT" => matches!(v, Value::Text(_)),
        "ISNONTEXT" => !matches!(v, Value::Text(_)),
        _ => matches!(v, Value::Bool(_)),
    })
}

// where a curve crosses nothing: `f` answers how high it is there and how steep
fn zero(guess: f64, f: &dyn Fn(f64) -> (f64, f64)) -> Res<f64> {
    let mut r = guess;
    for _ in 0..200 {
        let (y, d) = f(r);
        if !y.is_finite() || !d.is_finite() || d == 0.0 {
            return Err(Stop::Dunno);
        }
        let next = (r - y / d).max((r - 1.0) / 2.0);
        if (next - r).abs() < 1e-12 * (1.0 + r.abs()) {
            return Ok(next);
        }
        r = next;
    }
    Err(Stop::Dunno)
}

/// Of numbers in any order: SUM, AVERAGE, MAX and their like
fn sums(name: &str, x: &[f64]) -> Res<Value> {
    let k = x.len() as f64;
    let sum = || x.iter().sum::<f64>();
    let mean = || if x.is_empty() { Err(DIV) } else { Ok(sum() / k) };
    let off = || mean().map(|m| x.iter().map(|v| (v - m).powi(2)).sum::<f64>());
    let spread = |less: f64| if k - less <= 0.0 { Err(DIV) } else { Ok(off()? / (k - less)) };
    let least = |first: f64| if x.iter().any(|v| *v < 0.0) { Err(NUM) } else { Ok(x.iter().fold(first, |g, v| if g < 0.0 { v.trunc() } else { gcd(g, v.trunc()) })) };
    n(match name {
        "SUM" => sum(),
        "PRODUCT" => if x.is_empty() { 0.0 } else { x.iter().product() },
        "SUMSQ" => x.iter().map(|v| v * v).sum(),
        "AVERAGE" | "AVERAGEA" => mean()?,
        "MIN" => x.iter().copied().reduce(f64::min).unwrap_or(0.0),
        "MAX" => x.iter().copied().reduce(f64::max).unwrap_or(0.0),
        "COUNT" => k,
        "STDEV" | "STDEV.S" => spread(1.0)?.sqrt(),
        "STDEVP" | "STDEV.P" => spread(0.0)?.sqrt(),
        "VAR" | "VAR.S" => spread(1.0)?,
        "VARP" | "VAR.P" => spread(0.0)?,
        "DEVSQ" => if x.is_empty() { return Err(NUM) } else { off()? },
        "AVEDEV" => {
            let m = mean().map_err(|_| NUM)?;
            x.iter().map(|v| (v - m).abs()).sum::<f64>() / k
        }
        "GEOMEAN" | "HARMEAN" => {
            if x.is_empty() || x.iter().any(|v| *v <= 0.0) {
                return Err(NUM);
            }
            if name == "GEOMEAN" { (x.iter().map(|v| v.ln()).sum::<f64>() / k).exp() } else { k / x.iter().map(|v| 1.0 / v).sum::<f64>() }
        }
        "MEDIAN" => {
            let mut x = x.to_vec();
            x.sort_by(f64::total_cmp);
            match x.len() {
                0 => return Err(NUM),
                n if n % 2 == 1 => x[n / 2],
                n => (x[n / 2 - 1] + x[n / 2]) / 2.0,
            }
        }
        "MODE" | "MODE.SNGL" => {
            let mut many: std::collections::HashMap<u64, (usize, usize)> = std::collections::HashMap::new();
            for (i, v) in x.iter().enumerate() {
                many.entry(v.to_bits()).or_insert((0, i)).0 += 1;
            }
            let (count, at) = many.into_values().max_by_key(|(n, i)| (*n, usize::MAX - i)).ok_or(NA)?;
            if count < 2 {
                return Err(NA);
            }
            x[at]
        }
        "GCD" => least(0.0)?,
        "LCM" => {
            least(0.0)?;
            x.iter().map(|v| v.trunc()).fold(1.0, |l, v| if v == 0.0 { 0.0 } else { l / gcd(l, v).max(1.0) * v })
        }
        _ => return Err(Stop::Dunno),
    })
}
fn gcd(mut a: f64, mut b: f64) -> f64 {
    while b != 0.0 {
        (a, b) = (b, a % b);
    }
    a
}
