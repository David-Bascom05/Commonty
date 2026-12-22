// GitHub Actions' expression language, as far as deciding which jobs run and
// with what needs it: literals, contexts, `.` `[]` `.*`, `! == != < <= > >=
// && || ()`, and the built-in functions. The engine in the job's VM evaluates
// the steps' expressions; this evaluates what has to be known before a job is
// placed (`needs`, `if`, `matrix`, `runs-on`, `timeout-minutes`), and fills
// into a job what the engine cannot know (`needs`, `inputs`, `secrets`).
// GitHub's own coercions: docs "Evaluate expressions in workflows".

use serde_json::{Map, Value};

/// What may still change after it is filled in: nothing longer
pub const LONGEST: usize = 16 * 1024;
const DEEPEST: usize = 64;
const MOST_TOKENS: usize = 4096;
const LONGEST_RESULT: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Literal(Value),
    Context(String),
    Member(Box<Expr>, Box<Expr>),
    /// `a.*`: every element (or value) of `a`
    Star(Box<Expr>),
    Not(Box<Expr>),
    Binary(Box<Expr>, Op, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Op {
    fn text(self) -> &'static str {
        match self {
            Op::Or => "||",
            Op::And => "&&",
            Op::Eq => "==",
            Op::Ne => "!=",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
        }
    }
    fn binds(self) -> u8 {
        match self {
            Op::Or => 1,
            Op::And => 2,
            Op::Eq | Op::Ne => 3,
            Op::Lt | Op::Le | Op::Gt | Op::Ge => 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Name(String),
    Literal(Value),
    Symbol(&'static str),
}

fn tokens(source: &str) -> Result<Vec<Token>, String> {
    if source.len() > LONGEST {
        return Err("expression too long".into());
    }
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if out.len() >= MOST_TOKENS {
            return Err("expression too long".into());
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | '-')) {
                i += 1;
            }
            let name: String = chars[start..i].iter().collect();
            out.push(match name.as_str() {
                "true" => Token::Literal(Value::Bool(true)),
                "false" => Token::Literal(Value::Bool(false)),
                "null" => Token::Literal(Value::Null),
                _ => Token::Name(name),
            });
        } else if c.is_ascii_digit() || (c == '-' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '.') {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            let n = number_of(&text);
            if n.is_nan() {
                return Err(format!("not a number: {text}"));
            }
            out.push(Token::Literal(number(n)));
        } else if c == '\'' {
            let mut text = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err("unterminated string".into()),
                    Some('\'') if chars.get(i + 1) == Some(&'\'') => {
                        text.push('\'');
                        i += 2;
                    }
                    Some('\'') => {
                        i += 1;
                        break;
                    }
                    Some(c) => {
                        text.push(*c);
                        i += 1;
                    }
                }
            }
            out.push(Token::Literal(Value::String(text)));
        } else {
            let pair: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let symbol = ["==", "!=", "<=", ">=", "&&", "||"]
                .iter()
                .copied()
                .find(|s| *s == pair)
                .or_else(|| ["<", ">", "!", "(", ")", "[", "]", ".", ",", "*"].iter().copied().find(|s| s.starts_with(c)))
                .ok_or_else(|| format!("unexpected {c} in expression"))?;
            i += symbol.len();
            out.push(Token::Symbol(symbol));
        }
    }
    Ok(out)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }
    fn eat(&mut self, symbol: &str) -> bool {
        if matches!(self.peek(), Some(Token::Symbol(s)) if *s == symbol) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, symbol: &str) -> Result<(), String> {
        if self.eat(symbol) {
            Ok(())
        } else {
            Err(format!("expected {symbol} in expression"))
        }
    }
    fn binary(&mut self, least: u8) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err("expression too deep".into());
        }
        let mut left = self.unary()?;
        let mut chain = 0;
        loop {
            let op = match self.peek() {
                Some(Token::Symbol("||")) => Op::Or,
                Some(Token::Symbol("&&")) => Op::And,
                Some(Token::Symbol("==")) => Op::Eq,
                Some(Token::Symbol("!=")) => Op::Ne,
                Some(Token::Symbol("<")) => Op::Lt,
                Some(Token::Symbol("<=")) => Op::Le,
                Some(Token::Symbol(">")) => Op::Gt,
                Some(Token::Symbol(">=")) => Op::Ge,
                _ => break,
            };
            if op.binds() < least {
                break;
            }
            // the tree of a long chain is as deep as the chain is long
            chain += 1;
            if chain > 256 {
                return Err("expression too long".into());
            }
            self.at += 1;
            let right = self.binary(op.binds() + 1)?;
            left = Expr::Binary(Box::new(left), op, Box::new(right));
        }
        self.depth -= 1;
        Ok(left)
    }
    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat("!") {
            self.depth += 1;
            if self.depth > DEEPEST {
                return Err("expression too deep".into());
            }
            let inner = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Not(Box::new(inner)));
        }
        self.postfix()
    }
    fn postfix(&mut self) -> Result<Expr, String> {
        let token = self.peek().cloned().ok_or("empty expression")?;
        self.at += 1;
        let mut out = match token {
            Token::Literal(v) => Expr::Literal(v),
            Token::Name(name) => {
                if self.eat("(") {
                    let mut args = Vec::new();
                    if !self.eat(")") {
                        loop {
                            args.push(self.binary(1)?);
                            if self.eat(")") {
                                break;
                            }
                            self.expect(",")?;
                        }
                    }
                    Expr::Call(name, args)
                } else {
                    Expr::Context(name)
                }
            }
            Token::Symbol("(") => {
                let inner = self.binary(1)?;
                self.expect(")")?;
                inner
            }
            Token::Symbol(s) => return Err(format!("unexpected {s} in expression")),
        };
        let mut chain = 0;
        loop {
            if self.eat(".") {
                if self.eat("*") {
                    out = Expr::Star(Box::new(out));
                } else {
                    let Some(Token::Name(name)) = self.peek().cloned() else {
                        return Err("expected a name after . in expression".into());
                    };
                    self.at += 1;
                    out = Expr::Member(Box::new(out), Box::new(Expr::Literal(Value::String(name))));
                }
            } else if self.eat("[") {
                let index = self.binary(1)?;
                self.expect("]")?;
                out = Expr::Member(Box::new(out), Box::new(index));
            } else {
                return Ok(out);
            }
            chain += 1;
            if chain > DEEPEST {
                return Err("expression too deep".into());
            }
        }
    }
}

/// One expression, without its `${{ }}`
pub fn parse(source: &str) -> Result<Expr, String> {
    let mut p = Parser { tokens: tokens(source)?, at: 0, depth: 0 };
    let out = p.binary(1)?;
    if p.at != p.tokens.len() {
        return Err("unexpected text after expression".into());
    }
    Ok(out)
}

/// The run as the status functions see it
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Status {
    /// every job needed (directly or before that) succeeded
    pub success: bool,
    /// one of them failed
    pub failure: bool,
    /// the run was cancelled
    pub cancelled: bool,
}

/// The contexts an evaluation reads, each a JSON object by its name
/// (`github`, `needs`, `matrix`, `inputs`, ...)
#[derive(Clone, Debug, Default)]
pub struct Contexts {
    pub roots: Map<String, Value>,
    pub status: Status,
}

impl Contexts {
    pub fn set(&mut self, name: &str, value: Value) {
        self.roots.insert(name.into(), value);
    }
}

pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// An expression's value as the text it becomes in a workflow
pub fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
            _ => n.to_string(),
        },
        Value::String(s) => s.clone(),
        Value::Array(_) => "Array".into(),
        Value::Object(_) => "Object".into(),
    }
}

fn number(f: f64) -> Value {
    if f.fract() == 0.0 && f.abs() < 9e15 {
        Value::from(f as i64)
    } else {
        serde_json::Number::from_f64(f).map(Value::Number).unwrap_or(Value::Null)
    }
}

fn number_of(s: &str) -> f64 {
    let s = s.trim();
    if s.is_empty() {
        return 0.0;
    }
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => (-1.0, r),
        None => (1.0, s),
    };
    if let Some(h) = rest.strip_prefix("0x") {
        return u64::from_str_radix(h, 16).map(|n| sign * n as f64).unwrap_or(f64::NAN);
    }
    if !rest.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return f64::NAN;
    }
    s.parse().unwrap_or(f64::NAN)
}

fn coerce(v: &Value) -> f64 {
    match v {
        Value::Null => 0.0,
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => number_of(s),
        Value::Array(_) | Value::Object(_) => f64::NAN,
    }
}

fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.to_lowercase() == b.to_lowercase(),
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Array(_), Value::Array(_)) | (Value::Object(_), Value::Object(_)) => a == b,
        _ => {
            let (a, b) = (coerce(a), coerce(b));
            a == b
        }
    }
}

fn order(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    match (a, b) {
        (Value::String(a), Value::String(b)) => Some(a.to_lowercase().cmp(&b.to_lowercase())),
        _ => coerce(a).partial_cmp(&coerce(b)),
    }
}

/// An object's member by name, without regard to case, as GitHub reads them
fn member<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    object.get(key).or_else(|| object.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v))
}

pub fn evaluate(e: &Expr, c: &Contexts) -> Result<Value, String> {
    Ok(match e {
        Expr::Literal(v) => v.clone(),
        Expr::Context(name) => member(&c.roots, name).cloned().ok_or_else(|| format!("unknown context {name}"))?,
        Expr::Member(of, key) => {
            let of_value = evaluate(of, c)?;
            let key = evaluate(key, c)?;
            // a filtered list (`a.*.name`) reads the member of each
            if matches!(**of, Expr::Star(_)) && !matches!(key, Value::Number(_)) {
                let key = text(&key);
                return Ok(Value::Array(
                    of_value
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_object().and_then(|o| member(o, &key)).cloned())
                        .collect(),
                ));
            }
            match &of_value {
                Value::Object(o) => member(o, &text(&key)).cloned().unwrap_or(Value::Null),
                Value::Array(a) => {
                    let i = coerce(&key);
                    (i >= 0.0 && i.fract() == 0.0).then(|| a.get(i as usize).cloned()).flatten().unwrap_or(Value::Null)
                }
                _ => Value::Null,
            }
        }
        Expr::Star(of) => match evaluate(of, c)? {
            Value::Array(a) => Value::Array(a),
            Value::Object(o) => Value::Array(o.values().cloned().collect()),
            _ => Value::Array(vec![]),
        },
        Expr::Not(inner) => Value::Bool(!truthy(&evaluate(inner, c)?)),
        Expr::Binary(a, op, b) => {
            let a = evaluate(a, c)?;
            match op {
                Op::And if !truthy(&a) => return Ok(a),
                Op::Or if truthy(&a) => return Ok(a),
                Op::And | Op::Or => return evaluate(b, c),
                _ => {}
            }
            let b = evaluate(b, c)?;
            Value::Bool(match op {
                Op::Eq => equal(&a, &b),
                Op::Ne => !equal(&a, &b),
                Op::Lt => order(&a, &b).is_some_and(|o| o.is_lt()),
                Op::Le => order(&a, &b).is_some_and(|o| o.is_le()),
                Op::Gt => order(&a, &b).is_some_and(|o| o.is_gt()),
                Op::Ge => order(&a, &b).is_some_and(|o| o.is_ge()),
                Op::And | Op::Or => unreachable!(),
            })
        }
        Expr::Call(name, args) => call(name, args, c)?,
    })
}

fn call(name: &str, args: &[Expr], c: &Contexts) -> Result<Value, String> {
    let lower = name.to_ascii_lowercase();
    let want = |n: std::ops::RangeInclusive<usize>| {
        if n.contains(&args.len()) {
            Ok(())
        } else {
            Err(format!("{name}: wrong number of arguments"))
        }
    };
    let value = |i: usize| evaluate(&args[i], c);
    Ok(match lower.as_str() {
        "success" | "failure" | "cancelled" | "always" => {
            want(0..=0)?;
            Value::Bool(match lower.as_str() {
                "success" => c.status.success && !c.status.cancelled,
                "failure" => c.status.failure && !c.status.cancelled,
                "cancelled" => c.status.cancelled,
                _ => true,
            })
        }
        "contains" => {
            want(2..=2)?;
            let (haystack, needle) = (value(0)?, value(1)?);
            Value::Bool(match &haystack {
                Value::Array(a) => a.iter().any(|v| equal(v, &needle)),
                _ => text(&haystack).to_lowercase().contains(&text(&needle).to_lowercase()),
            })
        }
        "startswith" | "endswith" => {
            want(2..=2)?;
            let (a, b) = (text(&value(0)?).to_lowercase(), text(&value(1)?).to_lowercase());
            Value::Bool(if lower == "startswith" { a.starts_with(&b) } else { a.ends_with(&b) })
        }
        "format" => {
            want(1..=32)?;
            let pattern: Vec<char> = text(&value(0)?).chars().collect();
            let mut given = Vec::new();
            for i in 1..args.len() {
                given.push(text(&value(i)?));
            }
            let mut out = String::new();
            let mut i = 0;
            while i < pattern.len() {
                match (pattern[i], pattern.get(i + 1)) {
                    ('{', Some('{')) => {
                        out.push('{');
                        i += 2;
                    }
                    ('}', Some('}')) => {
                        out.push('}');
                        i += 2;
                    }
                    ('{', _) => {
                        let end = pattern[i..].iter().position(|c| *c == '}').ok_or("format: unclosed {")? + i;
                        let n: usize = pattern[i + 1..end].iter().collect::<String>().parse().map_err(|_| "format: not a number in {}")?;
                        out.push_str(given.get(n).ok_or("format: no such argument")?);
                        i = end + 1;
                    }
                    (ch, _) => {
                        out.push(ch);
                        i += 1;
                    }
                }
                if out.len() > LONGEST_RESULT {
                    return Err("format: too long".into());
                }
            }
            Value::String(out)
        }
        "join" => {
            want(1..=2)?;
            let list = value(0)?;
            let separator = if args.len() == 2 { text(&value(1)?) } else { ",".into() };
            Value::String(match &list {
                Value::Array(a) => a.iter().map(text).collect::<Vec<_>>().join(&separator),
                other => text(other),
            })
        }
        "tojson" => {
            want(1..=1)?;
            Value::String(serde_json::to_string_pretty(&value(0)?).map_err(|e| e.to_string())?)
        }
        "fromjson" => {
            want(1..=1)?;
            let s = text(&value(0)?);
            if s.len() > LONGEST_RESULT {
                return Err("fromJSON: too long".into());
            }
            serde_json::from_str(&s).map_err(|_| "fromJSON: not JSON".to_string())?
        }
        _ => return Err(format!("unknown function {name} here")),
    })
}

/// What is filled into a job before the engine reads it: these contexts, and
/// every secret the job was not given (which GitHub reads as empty). A secret
/// it was given is never written out: the engine reads it itself.
#[derive(Clone, Copy)]
pub struct Known<'a> {
    pub roots: &'a [&'a str],
    pub given_secrets: &'a [&'a str],
}

impl Known<'_> {
    /// `secrets.X` (or `secrets['X']`) of a secret not given
    fn missing_secret(&self, e: &Expr) -> bool {
        matches!(e, Expr::Member(of, key)
            if matches!(&**of, Expr::Context(n) if n.eq_ignore_ascii_case("secrets"))
                && matches!(&**key, Expr::Literal(Value::String(name))
                    if !self.given_secrets.iter().any(|g| g.eq_ignore_ascii_case(name))))
    }
    fn root(&self, name: &str) -> bool {
        self.roots.iter().any(|r| r.eq_ignore_ascii_case(name))
    }
}

/// Whether the expression reads anything to be filled in
fn reads(e: &Expr, k: Known) -> bool {
    if k.missing_secret(e) {
        return true;
    }
    match e {
        Expr::Literal(_) => false,
        Expr::Context(n) => k.root(n),
        Expr::Member(a, b) => reads(a, k) || reads(b, k),
        Expr::Star(a) | Expr::Not(a) => reads(a, k),
        Expr::Binary(a, _, b) => reads(a, k) || reads(b, k),
        Expr::Call(_, args) => args.iter().any(|a| reads(a, k)),
    }
}

/// Whether it calls a status function (then `if:` gets no implicit success())
pub fn calls_status(e: &Expr) -> bool {
    match e {
        Expr::Literal(_) | Expr::Context(_) => false,
        Expr::Member(a, b) => calls_status(a) || calls_status(b),
        Expr::Star(a) | Expr::Not(a) => calls_status(a),
        Expr::Binary(a, _, b) => calls_status(a) || calls_status(b),
        Expr::Call(n, args) => {
            ["success", "failure", "cancelled", "always"].iter().any(|s| n.eq_ignore_ascii_case(s)) || args.iter().any(calls_status)
        }
    }
}

/// An `if:` (with or without `${{ }}`) as GitHub reads it: without a status
/// function it means `success() && (...)`
pub fn condition(source: &str, c: &Contexts) -> Result<bool, String> {
    let source = source.trim();
    if source.is_empty() {
        return Ok(c.status.success && !c.status.cancelled);
    }
    let inner = source.strip_prefix("${{").and_then(|s| s.strip_suffix("}}")).filter(|s| !s.contains("${{"));
    let value = match inner {
        Some(s) => {
            let e = parse(s)?;
            (truthy(&evaluate(&e, c)?), calls_status(&e))
        }
        None if source.contains("${{") => {
            // text around an expression: the text's truth, as GitHub's
            let filled = interpolate(source, c)?;
            (!filled.is_empty(), false)
        }
        None => {
            let e = parse(source)?;
            (truthy(&evaluate(&e, c)?), calls_status(&e))
        }
    };
    Ok(value.0 && (value.1 || (c.status.success && !c.status.cancelled)))
}

/// The pieces of a string: text, and the inside of each `${{ }}`
fn pieces(s: &str) -> Result<Vec<(bool, &str)>, String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(start) = rest.find("${{") {
        out.push((false, &rest[..start]));
        let inside = &rest[start + 3..];
        // `}}` inside a quoted string does not end the expression
        let mut quoted = false;
        let mut end = None;
        let bytes = inside.as_bytes();
        for i in 0..bytes.len() {
            match bytes[i] {
                b'\'' => quoted = !quoted,
                b'}' if !quoted && bytes.get(i + 1) == Some(&b'}') => {
                    end = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let end = end.ok_or("unclosed ${{")?;
        out.push((true, &inside[..end]));
        rest = &inside[end + 2..];
    }
    out.push((false, rest));
    Ok(out)
}

/// Every `${{ }}` of `s` evaluated
pub fn interpolate(s: &str, c: &Contexts) -> Result<String, String> {
    let mut out = String::new();
    for (expression, piece) in pieces(s)? {
        if expression {
            out.push_str(&text(&evaluate(&parse(piece)?, c)?));
        } else {
            out.push_str(piece);
        }
        if out.len() > LONGEST_RESULT {
            return Err("too long".into());
        }
    }
    Ok(out)
}

/// A string holding one expression and nothing else keeps its value's type
/// (`matrix: ${{ fromJSON(...) }}`); any other is interpolated
pub fn value_of(s: &str, c: &Contexts) -> Result<Value, String> {
    let p = pieces(s)?;
    match p.as_slice() {
        [(false, a), (true, e), (false, b)] if a.trim().is_empty() && b.trim().is_empty() => evaluate(&parse(e)?, c),
        _ => Ok(Value::String(interpolate(s, c)?)),
    }
}

/// A value written back as expression source
fn literal(v: &Value) -> Result<String, String> {
    Ok(match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            inert(s)?;
            format!("'{}'", s.replace('\'', "''"))
        }
        Value::Array(_) | Value::Object(_) => {
            let json = serde_json::to_string(v).map_err(|e| e.to_string())?;
            format!("fromJSON({})", literal(&Value::String(spaced(&json)))?)
        }
    })
}

/// JSON with no two closing braces side by side, which would read as the end
/// of the expression holding it
fn spaced(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    let mut quoted = false;
    let mut escaped = false;
    for ch in json.chars() {
        if quoted {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
        } else if ch == '"' {
            quoted = true;
        } else if ch == '}' && out.ends_with('}') {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

/// A filled-in value is data: one that could start or end an expression in
/// the engine (which would then evaluate it, secrets and all) is refused
fn inert(s: &str) -> Result<(), String> {
    if s.contains("${{") || s.contains("}}") {
        Err("a value filled into the job holds ${{ or }}".into())
    } else {
        Ok(())
    }
}

/// Source for `e` with everything known now replaced by its value
fn rewrite(e: &Expr, k: Known, c: &Contexts) -> Result<String, String> {
    if k.missing_secret(e) {
        return Ok("''".into());
    }
    if reads(e, k) && only(e, k) {
        return literal(&evaluate(e, c)?);
    }
    Ok(match e {
        Expr::Literal(v) => literal(v)?,
        Expr::Context(n) => n.clone(),
        Expr::Member(of, key) => format!("{}[{}]", rewrite(of, k, c)?, rewrite(key, k, c)?),
        Expr::Star(of) => format!("{}.*", rewrite(of, k, c)?),
        Expr::Not(inner) => format!("!({})", rewrite(inner, k, c)?),
        Expr::Binary(a, op, b) => format!("({} {} {})", rewrite(a, k, c)?, op.text(), rewrite(b, k, c)?),
        Expr::Call(name, args) => {
            let args: Result<Vec<String>, String> = args.iter().map(|a| rewrite(a, k, c)).collect();
            format!("{name}({})", args?.join(", "))
        }
    })
}

/// Whether everything `e` reads is known (and it asks no status and no
/// file), so its whole value is known now
fn only(e: &Expr, k: Known) -> bool {
    if k.missing_secret(e) {
        return true;
    }
    match e {
        Expr::Literal(_) => true,
        Expr::Context(n) => k.root(n),
        Expr::Member(a, b) => only(a, k) && only(b, k),
        Expr::Star(a) | Expr::Not(a) => only(a, k),
        Expr::Binary(a, _, b) => only(a, k) && only(b, k),
        Expr::Call(n, args) => {
            !["success", "failure", "cancelled", "always", "hashfiles"].iter().any(|s| n.eq_ignore_ascii_case(s))
                && args.iter().all(|a| only(a, k))
        }
    }
}

/// `s` with what only the dispatcher knows filled in; everything else is left
/// for the engine. An expression that reads nothing but what is known becomes
/// its value.
pub fn fill(s: &str, k: Known, c: &Contexts) -> Result<String, String> {
    let mut out = String::new();
    for (expression, piece) in pieces(s)? {
        if !expression {
            out.push_str(piece);
            continue;
        }
        // an expression this cannot read (a function only the engine has) is
        // the engine's to read, unless it names something to be filled
        let e = match parse(piece) {
            Ok(e) if reads(&e, k) => e,
            Ok(_) => {
                out.push_str("${{");
                out.push_str(piece);
                out.push_str("}}");
                continue;
            }
            Err(e) => return Err(e),
        };
        if only(&e, k) {
            let value = text(&evaluate(&e, c)?);
            inert(&value)?;
            out.push_str(&value);
        } else {
            out.push_str(&format!("${{{{ {} }}}}", rewrite(&e, k, c)?));
        }
    }
    Ok(out)
}

/// The same for a bare `if:` expression
pub fn fill_condition(s: &str, k: Known, c: &Contexts) -> Result<String, String> {
    if s.contains("${{") {
        return fill(s, k, c);
    }
    let e = parse(s)?;
    if reads(&e, k) {
        rewrite(&e, k, c)
    } else {
        Ok(s.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn contexts() -> Contexts {
        let mut c = Contexts { status: Status { success: true, ..Default::default() }, ..Default::default() };
        c.set("github", json!({"ref": "refs/heads/main", "event_name": "workflow_dispatch", "event": {"number": 7}}));
        c.set("needs", json!({
            "changes": {"result": "success", "outputs": {"app": "true", "bundles": "[{\"os\":\"ubuntu-24.04\"}]", "empty": ""}},
            "linux": {"result": "skipped", "outputs": {}}
        }));
        c.set("inputs", json!({"base": ""}));
        c.set("secrets", json!({}));
        c
    }

    fn value(s: &str) -> Value {
        evaluate(&parse(s).unwrap(), &contexts()).unwrap()
    }

    #[test]
    fn operators_and_coercions_as_githubs() {
        assert_eq!(value("github.ref == 'REFS/heads/main'"), json!(true));
        assert_eq!(value("needs.changes.outputs.app == 'true'"), json!(true));
        assert_eq!(value("needs.changes.outputs.app == true"), json!(false));
        assert_eq!(value("null == 0"), json!(true));
        assert_eq!(value("'' == false"), json!(true));
        assert_eq!(value("github.event.number > 6 && 'yes' || 'no'"), json!("yes"));
        assert_eq!(value("needs.changes.outputs.empty || 'all'"), json!("all"));
        assert_eq!(value("!startsWith(github.ref, 'refs/tags/')"), json!(true));
        assert_eq!(value("github['event']['number']"), json!(7));
        assert_eq!(value("needs.nothing.outputs.x"), Value::Null);
        assert_eq!(value("join(needs.*.result, ' ')"), json!("success skipped"));
        assert_eq!(value("format('{0}-{1} {{}}', 'a', 2)"), json!("a-2 {}"));
        assert_eq!(value("fromJSON(needs.changes.outputs.bundles)[0].os"), json!("ubuntu-24.04"));
        assert_eq!(value("contains(needs.*.result, 'skipped')"), json!(true));
        assert_eq!(value("'it''s'"), json!("it's"));
    }

    #[test]
    fn an_if_without_a_status_function_needs_success() {
        let mut c = contexts();
        assert!(condition("needs.changes.outputs.app == 'true'", &c).unwrap());
        assert!(condition("${{ !startsWith(github.ref, 'refs/heads/queue/') }}", &c).unwrap());
        c.status = Status { success: false, failure: true, cancelled: false };
        assert!(!condition("needs.changes.outputs.app == 'true'", &c).unwrap());
        assert!(condition("always()", &c).unwrap());
        assert!(condition("!cancelled() && needs.changes.outputs.app == 'true'", &c).unwrap());
        assert!(condition("failure()", &c).unwrap());
        c.status.cancelled = true;
        assert!(!condition("!cancelled()", &c).unwrap());
    }

    #[test]
    fn hostile_expressions_are_refused_not_run() {
        for bad in ["", "a(", "(", "'x", "1 +", "github..ref", "nothing", "secrets.X }} ${{ 1"] {
            assert!(parse(bad).and_then(|e| evaluate(&e, &contexts())).is_err(), "{bad}");
        }
        assert!(parse(&"(".repeat(100_000)).is_err());
        assert!(parse(&"!".repeat(4000)).is_err());
        assert!(parse(&"a.".repeat(1000)).is_err());
        assert!(parse(&format!("1{}", " || 1".repeat(1000))).is_err());
    }

    #[test]
    fn filling_leaves_the_engines_own_expressions() {
        let c = contexts();
        let k = Known { roots: &["needs", "inputs"], given_secrets: &["GIVEN"] };
        let f = |s: &str| fill(s, k, &c).unwrap();
        assert_eq!(f("echo ${{ github.sha }} ${{ env.X }}"), "echo ${{ github.sha }} ${{ env.X }}");
        assert_eq!(f("u=${{ needs.changes.outputs.app }};"), "u=true;");
        assert_eq!(f("${{ secrets.QUEUE_TOKEN }}"), "");
        assert_eq!(f("${{ secrets.GIVEN }}"), "${{ secrets.GIVEN }}");
        assert_eq!(f("${{ secrets['given'] || secrets.none }}"), "${{ (secrets['given'] || '') }}");
        assert_eq!(f("${{ github.event_name == 'x' && inputs.base || 'n' }}"), "${{ (((github['event_name'] == 'x') && '') || 'n') }}");
        assert_eq!(fill_condition("env.MODE == 'test' && needs.linux.result == 'skipped'", k, &c).unwrap(), "((env['MODE'] == 'test') && true)");
        // what the engine would evaluate is the same as what we would
        let rewritten = fill_condition("github.event_name == 'workflow_dispatch' && needs.changes.outputs.app == 'true'", k, &c).unwrap();
        assert!(condition(&rewritten, &c).unwrap(), "{rewritten}");
    }

    // an output is data: one that would become an expression in the engine,
    // reading this job's secrets, is refused
    #[test]
    fn a_filled_value_never_becomes_an_expression() {
        let mut c = contexts();
        c.set("needs", json!({"a": {"outputs": {"x": "${{ secrets.KEY }}", "y": "}} ${{ secrets.KEY"}}}));
        for s in ["${{ needs.a.outputs.x }}", "${{ needs.a.outputs.y }}", "${{ needs.a.outputs.x == github.ref }}", "${{ toJSON(needs) }}"] {
            assert!(fill(s, Known { roots: &["needs"], given_secrets: &[] }, &c).is_err(), "{s}");
        }
    }
}
