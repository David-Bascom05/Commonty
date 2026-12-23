//! STAND-IN for W1's grammar builder (monty.md, The grammar): GBNF built from
//! one message's code table, so a place, routine, action or item that is not
//! in this message's lists cannot be written. `recognize` is a small matcher
//! for exactly the subset written here, so tests can prove every alternative
//! parses and bad output is refused without a model.

use crate::codes::CodeTable;
use crate::registry::{ParamType, Registry};
use std::collections::BTreeMap;

fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}
/// a JSON string literal, quoted for GBNF
fn jq(s: &str) -> String {
    q(&format!("\"{s}\""))
}

/// a rule name llama.cpp accepts: letters, digits and dashes only
fn ident(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

fn alts(v: &[String]) -> String {
    if v.is_empty() {
        // matches nothing
        "[^\\x00-\\U0010FFFF]".to_string()
    } else {
        v.join(" | ")
    }
}

pub fn build(reg: &Registry, table: &CodeTable) -> String {
    let mut g = String::new();
    let place = alts(&table.places.iter().map(|(c, _)| jq(c)).collect::<Vec<_>>());
    let item = alts(&table.items.iter().map(|(c, _)| jq(c)).collect::<Vec<_>>());
    let routine = alts(&table.routines.iter().map(|(c, _)| jq(c)).collect::<Vec<_>>());
    let mut kinds: Vec<&str> = table.items.iter().map(|(_, i)| i.kind.as_str()).collect();
    kinds.sort();
    kinds.dedup();
    let mut texts: Vec<usize> = vec![600, 400];

    // actions that can be filled: every item parameter has an item of its kind shown
    let mut do_rules = Vec::new();
    let mut alt_rules = Vec::new();
    let mut extra = String::new();
    let mut ints: Vec<String> = Vec::new();
    for (code, id) in &table.actions {
        let a = reg.action(id).expect("action of the table");
        let mut args = Vec::new();
        let mut ok = true;
        for p in &a.params {
            args.push(match &p.ty {
                ParamType::Item { kind } => {
                    if !kinds.contains(&kind.as_str()) {
                        ok = false;
                    }
                    format!("item-{}", ident(kind))
                }
                ParamType::Text { max } => {
                    if !texts.contains(max) {
                        texts.push(*max);
                    }
                    format!("text{max}")
                }
                ParamType::Bool => "bool".to_string(),
                ParamType::Int { lo, hi } => {
                    if hi - lo <= 100 {
                        let vals: Vec<String> = (*lo..=*hi).map(|n| q(&n.to_string())).collect();
                        let name = format!("int-{}-{}", lo.to_string().replace('-', "m"), hi);
                        if !ints.contains(&name) {
                            extra.push_str(&format!("{name} ::= {}\n", vals.join(" | ")));
                            ints.push(name.clone());
                        }
                        name
                    } else {
                        "intany".to_string()
                    }
                }
                ParamType::Enum { values } => {
                    let name = format!("enum-{}-{}", code, ident(&p.name));
                    extra.push_str(&format!("{name} ::= {}\n", alts(&values.iter().map(|v| jq(v)).collect::<Vec<_>>())));
                    name
                }
            });
        }
        if !ok {
            continue;
        }
        let list = if args.is_empty() { q("[]") } else { format!("\"[\" {} \"]\"", args.join(" \",\" ")) };
        do_rules.push(format!("do-{code}"));
        alt_rules.push(format!("alt-{code}"));
        extra.push_str(&format!("do-{code} ::= {} {list}\n", q(&format!("{{\"k\":\"do\",\"a\":\"{code}\",\"x\":"))));
        extra.push_str(&format!("alt-{code} ::= {} {list} \"}}\"\n", q(&format!("{{\"a\":\"{code}\",\"x\":"))));
    }
    for kind in &kinds {
        let vals: Vec<String> =
            table.items.iter().filter(|(_, i)| &i.kind == kind).map(|(c, _)| jq(c)).collect();
        extra.push_str(&format!("item-{} ::= {}\n", ident(kind), alts(&vals)));
    }
    for n in &texts {
        extra.push_str(&format!("text{n} ::= \"\\\"\" tc{{0,{n}}} \"\\\"\"\n"));
    }
    let tools: Vec<String> = table.services.iter().map(|s| jq(s)).collect();

    g.push_str(&format!(
        "root ::= say | go | run | do | hand{}\n",
        if table.routine_paused { " | ctl" } else { "" }
    ));
    g.push_str(&format!("say ::= {} text600 \"}}\"\n", q("{\"k\":\"say\",\"t\":")));
    g.push_str(&format!(
        "go ::= {} place ( \",\\\"i\\\":\" item )? ( \",\\\"alt\\\":\" altgo )? \"}}\"\n",
        q("{\"k\":\"go\",\"p\":")
    ));
    g.push_str(&format!("altgo ::= {} place ( \",\\\"i\\\":\" item )? \"}}\"\n", q("{\"p\":")));
    g.push_str(&format!("run ::= {} routine \"}}\"\n", q("{\"k\":\"run\",\"r\":")));
    if do_rules.is_empty() {
        g.push_str("do ::= [^\\x00-\\U0010FFFF]\n");
    } else {
        g.push_str(&format!("do ::= ( {} ) ( \",\\\"alt\\\":\" altdo )? \"}}\"\n", do_rules.join(" | ")));
        g.push_str(&format!("altdo ::= {}\n", alt_rules.join(" | ")));
    }
    g.push_str(&format!(
        "hand ::= {} text400 \",\\\"z\\\":\" ( {} | {} ) \",\\\"tools\\\":\" toolset \"}}\"\n",
        q("{\"k\":\"hand\",\"n\":"),
        jq("mid"),
        jq("big")
    ));
    g.push_str(&format!("toolset ::= \"[]\" | \"[\" tool ( \",\" tool )* \"]\"\ntool ::= {}\n", alts(&tools)));
    if table.routine_paused {
        let c: Vec<String> = ["continue", "stop", "skip", "back"].iter().map(|s| jq(s)).collect();
        g.push_str(&format!("ctl ::= {} ( {} ) \"}}\"\n", q("{\"k\":\"ctl\",\"c\":"), c.join(" | ")));
    }
    g.push_str(&format!("place ::= {place}\nitem ::= {item}\nroutine ::= {routine}\n"));
    g.push_str("bool ::= \"true\" | \"false\"\nintany ::= \"-\"? [0-9]{1,9}\n");
    g.push_str("tc ::= [^\"\\\\\\x00-\\x1f] | \"\\\\\" [\"\\\\nrt]\n");
    g.push_str(&extra);
    g
}

// ---- a matcher for the subset above ----

#[derive(Debug, Clone)]
enum Ex {
    Lit(String),
    Class { neg: bool, ranges: Vec<(char, char)> },
    Rule(String),
    Alt(Vec<Ex>),
    Seq(Vec<Ex>),
    Rep(Box<Ex>, usize, usize),
}

struct P<'a> {
    s: &'a [char],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && (self.s[self.i] == ' ' || self.s[self.i] == '\t') {
            self.i += 1;
        }
    }
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn alt(&mut self) -> Result<Ex, String> {
        let mut v = vec![self.seq()?];
        loop {
            self.ws();
            if self.peek() == Some('|') {
                self.i += 1;
                v.push(self.seq()?);
            } else {
                break;
            }
        }
        Ok(if v.len() == 1 { v.pop().unwrap() } else { Ex::Alt(v) })
    }
    fn seq(&mut self) -> Result<Ex, String> {
        let mut v = Vec::new();
        loop {
            self.ws();
            match self.peek() {
                None | Some('|') | Some(')') => break,
                _ => v.push(self.suffix()?),
            }
        }
        Ok(Ex::Seq(v))
    }
    fn suffix(&mut self) -> Result<Ex, String> {
        let mut a = self.atom()?;
        loop {
            match self.peek() {
                Some('?') => {
                    self.i += 1;
                    a = Ex::Rep(Box::new(a), 0, 1);
                }
                Some('*') => {
                    self.i += 1;
                    a = Ex::Rep(Box::new(a), 0, usize::MAX);
                }
                Some('+') => {
                    self.i += 1;
                    a = Ex::Rep(Box::new(a), 1, usize::MAX);
                }
                Some('{') => {
                    self.i += 1;
                    let num = |p: &mut P| {
                        let st = p.i;
                        while p.peek().is_some_and(|c| c.is_ascii_digit()) {
                            p.i += 1;
                        }
                        p.s[st..p.i].iter().collect::<String>().parse::<usize>().map_err(|e| e.to_string())
                    };
                    let lo = num(self)?;
                    let hi = if self.peek() == Some(',') {
                        self.i += 1;
                        num(self)?
                    } else {
                        lo
                    };
                    if self.peek() != Some('}') {
                        return Err("unclosed {".into());
                    }
                    self.i += 1;
                    a = Ex::Rep(Box::new(a), lo, hi);
                }
                _ => break,
            }
        }
        Ok(a)
    }
    fn esc(&mut self) -> Result<char, String> {
        // after a backslash
        let c = self.peek().ok_or("dangling backslash")?;
        self.i += 1;
        Ok(match c {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            // llama.cpp's escapes: \xNN, \uNNNN, \UNNNNNNNN (not \x{...})
            'x' | 'u' | 'U' => {
                let digits = match c {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let mut v = 0u32;
                for _ in 0..digits {
                    v = v * 16 + self.peek().ok_or("short hex escape")?.to_digit(16).ok_or("bad hex")?;
                    self.i += 1;
                }
                char::from_u32(v).ok_or("bad code point")?
            }
            c => c,
        })
    }
    fn atom(&mut self) -> Result<Ex, String> {
        match self.peek().ok_or("end")? {
            '"' => {
                self.i += 1;
                let mut s = String::new();
                loop {
                    let c = self.peek().ok_or("unclosed string")?;
                    self.i += 1;
                    match c {
                        '"' => break,
                        '\\' => s.push(self.esc()?),
                        c => s.push(c),
                    }
                }
                Ok(Ex::Lit(s))
            }
            '[' => {
                self.i += 1;
                let neg = self.peek() == Some('^');
                if neg {
                    self.i += 1;
                }
                let mut ranges = Vec::new();
                loop {
                    let c = self.peek().ok_or("unclosed class")?;
                    self.i += 1;
                    let lo = match c {
                        ']' => break,
                        '\\' => self.esc()?,
                        c => c,
                    };
                    if self.peek() == Some('-') && self.s.get(self.i + 1) != Some(&']') {
                        self.i += 1;
                        let c = self.peek().ok_or("range")?;
                        self.i += 1;
                        let hi = if c == '\\' { self.esc()? } else { c };
                        ranges.push((lo, hi));
                    } else {
                        ranges.push((lo, lo));
                    }
                }
                Ok(Ex::Class { neg, ranges })
            }
            '(' => {
                self.i += 1;
                let e = self.alt()?;
                self.ws();
                if self.peek() != Some(')') {
                    return Err("unclosed (".into());
                }
                self.i += 1;
                Ok(e)
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let st = self.i;
                while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                    self.i += 1;
                }
                Ok(Ex::Rule(self.s[st..self.i].iter().collect()))
            }
            c => Err(format!("unexpected {c:?}")),
        }
    }
}

pub struct Grammar {
    rules: BTreeMap<String, Ex>,
}

impl Grammar {
    pub fn parse(text: &str) -> Result<Grammar, String> {
        let mut rules = BTreeMap::new();
        for (n, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let (name, body) = line.split_once("::=").ok_or_else(|| format!("line {}: no ::=", n + 1))?;
            let chars: Vec<char> = body.chars().collect();
            let mut p = P { s: &chars, i: 0 };
            let e = p.alt().map_err(|e| format!("line {}: {e}", n + 1))?;
            p.ws();
            if p.i != chars.len() {
                return Err(format!("line {}: trailing text at {}", n + 1, p.i));
            }
            if rules.insert(name.trim().to_string(), e).is_some() {
                return Err(format!("rule {} defined twice", name.trim()));
            }
        }
        let g = Grammar { rules };
        g.check_refs()?;
        if !g.rules.contains_key("root") {
            return Err("no root".into());
        }
        Ok(g)
    }

    fn check_refs(&self) -> Result<(), String> {
        fn walk(e: &Ex, rules: &BTreeMap<String, Ex>) -> Result<(), String> {
            match e {
                Ex::Rule(r) if !rules.contains_key(r) => Err(format!("rule {r} is not defined")),
                Ex::Alt(v) | Ex::Seq(v) => v.iter().try_for_each(|x| walk(x, rules)),
                Ex::Rep(x, ..) => walk(x, rules),
                _ => Ok(()),
            }
        }
        self.rules.values().try_for_each(|e| walk(e, &self.rules))
    }

    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    fn m(&self, e: &Ex, s: &[char], at: usize) -> Vec<usize> {
        match e {
            Ex::Lit(l) => {
                let l: Vec<char> = l.chars().collect();
                if s.len() >= at + l.len() && s[at..at + l.len()] == l[..] {
                    vec![at + l.len()]
                } else {
                    vec![]
                }
            }
            Ex::Class { neg, ranges } => match s.get(at) {
                Some(c) if ranges.iter().any(|(lo, hi)| lo <= c && c <= hi) != *neg => vec![at + 1],
                _ => vec![],
            },
            Ex::Rule(r) => self.m(&self.rules[r], s, at),
            Ex::Alt(v) => {
                let mut out: Vec<usize> = v.iter().flat_map(|x| self.m(x, s, at)).collect();
                out.sort();
                out.dedup();
                out
            }
            Ex::Seq(v) => {
                let mut cur = vec![at];
                for x in v {
                    let mut next: Vec<usize> = cur.iter().flat_map(|&p| self.m(x, s, p)).collect();
                    next.sort();
                    next.dedup();
                    cur = next;
                    if cur.is_empty() {
                        break;
                    }
                }
                cur
            }
            Ex::Rep(x, lo, hi) => {
                let mut result = Vec::new();
                let mut cur = vec![at];
                let mut n = 0usize;
                if *lo == 0 {
                    result.push(at);
                }
                while n < *hi && !cur.is_empty() && n < s.len() + 1 {
                    let mut next: Vec<usize> = cur.iter().flat_map(|&p| self.m(x, s, p)).collect();
                    next.sort();
                    next.dedup();
                    n += 1;
                    if n >= *lo {
                        result.extend(next.iter().copied());
                    }
                    cur = next;
                }
                result.sort();
                result.dedup();
                result
            }
        }
    }

    /// does the whole text derive from `root`?
    pub fn recognize(&self, text: &str) -> bool {
        let s: Vec<char> = text.chars().collect();
        self.m(&self.rules["root"], &s, 0).contains(&s.len())
    }
}
